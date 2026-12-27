// SPDX-License-Identifier: MPL-2.0
//! # Pippin processor debugger (P-6 through P-9)
//!
//! ## Overview and register map
//!
//! The probe shows the 603 at a published cut. GPRs are the visible bank,
//! including the four temporary registers during a refill. SHADOW0–3 are
//! the other bank. FPRs and the time base are raw 64-bit values. The rest
//! of the register names and widths follow the 603 register map \[1].
//!
//! ## Behaviour and quirks
//!
//! 1. The instruction and data views follow IR and DR independently. A
//!    BAT hit wins over the segment path. The probe asks a private copy
//!    of the CPU to translate, so a lookup cannot touch the live victim
//!    way or the miss registers. A miss reports the software refill
//!    inputs. No page table walk is performed \[1, 2] (official).
//! 2. Memory inspection follows the physical decoder, including RAM
//!    aliases \[3] (model). It reads backing storage only. A hole or
//!    device refuses the whole request, with no bus traffic (choice).
//! 3. Breakpoints select the next effective PC or its physical fetch
//!    address before the next round of DMA and interrupt sampling \[4].
//!    A step ends at the next instruction boundary, including exception
//!    entry. Continuation parts of a load or store have no breakpoint
//!    of their own \[1, 4] (debugger policy).
//!
//! ## Known unknowns
//!
//! U-5003 covers TLB replacement, U-5022 RAM aliases and U-5025 unanswered
//! accesses. Inspection follows the model wherever it supplies a mapping.
//!
//! ## References
//!
//! - \[1] `crates/top-ppc/src/lib.rs:21-111`, `crates/top-ppc/src/exec.rs:60-68`.
//! - \[2] `crates/top-ppc/src/mmu.rs:2-28`, `crates/top-ppc/src/exec.rs:559-675`.
//! - \[3] `crates/top-pippin/src/map.rs:120-176`.
//! - \[4] `docs/adr/0058-pippin-family.md:156-192`, tie revision 1.

use alloc::{string::String, vec::Vec};

use top_core::pippin::{
    Machine,
    observe::{
        Access, Cpu, Event, EventKind, Exception, Fault, History, Region, Size, bat_lookup,
        disassemble, isi, msr,
    },
};
use top_host_api::{
    AccessKind, AddressSpace, DebugCpu, DebugError, LastWriter, ListingLine, Location, PIPPIN_CPU,
    PIPPIN_DATA, PIPPIN_INSTRUCTION, PIPPIN_PHYSICAL, PippinDataFault, PippinDevices, PippinFault,
    PippinMac, PippinMacTrap, PippinMacZone, PippinPath, PippinProbeExt, PippinTrace,
    PippinTraceEvent, PippinTraceKind, PippinTranslation, Probe, Register, Rule, RuleId,
    RuleStatus, SourceId, StepUnit, Time,
};

use super::PippinSession;

mod breaks;
mod devices;
mod mac;
mod registers;

pub(super) use breaks::Debugger;

const CPU: DebugCpu = DebugCpu {
    source: PIPPIN_CPU,
    name: "PowerPC 603",
    address_digits: 8,
    space: PIPPIN_INSTRUCTION,
    ram_start: 0,
};

fn check_cpu(master: SourceId) -> Result<(), DebugError> {
    (master == PIPPIN_CPU)
        .then_some(())
        .ok_or(DebugError::InvalidTarget)
}

fn check_pc(pc: u32) -> Result<(), DebugError> {
    (pc.trailing_zeros() >= 2)
        .then_some(())
        .ok_or(DebugError::InvalidTarget)
}

pub(super) fn translate(cpu: &Cpu, ea: u32, access: AccessKind) -> PippinTranslation {
    let (enable, bats) = match access {
        AccessKind::Execute => (msr::IR, &cpu.reg.ibat),
        AccessKind::Read | AccessKind::Write => (msr::DR, &cpu.reg.dbat),
    };
    let mut view = PippinTranslation {
        effective: ea,
        access,
        path: PippinPath::Real,
        physical: Ok(ea),
    };
    if cpu.reg.msr & enable == 0 {
        return view;
    }
    view.path = if bat_lookup(bats, ea, cpu.reg.supervisor()).is_some() {
        PippinPath::Block
    } else {
        PippinPath::Segment(cpu.reg.sr[(ea >> 28) as usize])
    };
    let mut copy = cpu.clone();
    let result = match access {
        AccessKind::Execute => copy.fetch_address(ea),
        AccessKind::Read => copy.translate(ea, Access::Read),
        AccessKind::Write => copy.translate(ea, Access::Write),
    };
    view.physical = result.map_err(|fault| match fault {
        Fault::Exception(exception @ Exception::TlbMiss(miss)) => PippinFault::Miss {
            vector: exception.vector(),
            way: miss.way,
            compare: if miss.instruction {
                copy.reg.icmp
            } else {
                copy.reg.dcmp
            },
            hashes: [copy.reg.hash1, copy.reg.hash2],
        },
        Fault::Exception(Exception::Isi {
            srr1: isi::NO_EXECUTE,
        }) => PippinFault::NoExecute,
        Fault::Exception(Exception::Dsi { .. } | Exception::Isi { .. }) => PippinFault::Protection,
        Fault::DirectStore => PippinFault::DirectStore,
        _ => unreachable!("translation alone cannot raise a bus or instruction fault"),
    });
    view
}

fn trace_event(event: &Event) -> PippinTraceEvent {
    let kind = match event.kind {
        EventKind::Exception {
            cause,
            handler,
            srr0,
            srr1,
        } => PippinTraceKind::Exception {
            vector: cause.vector(),
            handler,
            srr0,
            srr1,
            data: match cause {
                Exception::Dsi { dar, dsisr } | Exception::Alignment { dar, dsisr } => {
                    Some(PippinDataFault { dar, dsisr })
                }
                _ => None,
            },
        },
        EventKind::Level { source, active } => PippinTraceKind::Level { source, active },
        EventKind::Mask { before, after } => PippinTraceKind::Mask { before, after },
        EventKind::Clear { value } => PippinTraceKind::Clear { value },
    };
    PippinTraceEvent { at: event.at, kind }
}

impl PippinProbeExt for PippinSession {
    fn pippin_translation(&self, effective: u32, access: AccessKind) -> PippinTranslation {
        translate(self.system.machine().cpu(), effective, access)
    }

    fn pippin_devices(&self) -> PippinDevices<'_> {
        devices::snapshot(self)
    }

    fn pippin_trace(&self) -> PippinTrace {
        let history = &self.debugger.history;
        PippinTrace {
            cut: self.cut(),
            capacity: History::CAPACITY,
            dropped: history.dropped(),
            entries: history.events().map(trace_event).collect(),
        }
    }

    fn clear_pippin_trace(&mut self) {
        self.debugger.history.clear();
    }

    fn pippin_mac(&self) -> PippinMac {
        mac::snapshot(self)
    }

    fn pippin_mac_trap(&self, trap_word: u16) -> Result<PippinMacTrap, DebugError> {
        mac::trap(self, trap_word)
    }

    fn pippin_mac_zone(&self, address: u32, max_blocks: usize) -> PippinMacZone {
        mac::zone(self, address, max_blocks)
    }
}

/// A translation and a storage mapping are contiguous up to the next
/// 4 KiB boundary, including inside the RAM sizing aliases \[2, 3].
fn page(machine: &Machine, space: AddressSpace, address: u32) -> Result<&[u8], DebugError> {
    let physical = match space {
        PIPPIN_INSTRUCTION => translate(machine.cpu(), address, AccessKind::Execute).physical,
        PIPPIN_DATA => translate(machine.cpu(), address, AccessKind::Read).physical,
        PIPPIN_PHYSICAL => Ok(address),
        _ => return Err(DebugError::InvalidTarget),
    }
    .map_err(|_| DebugError::Unavailable)?;
    let memory = machine.board().memory();
    let (bytes, offset) = match memory.region(physical, Size::Byte) {
        Region::Ram(offset) => (memory.ram().bytes(), offset),
        Region::FrameBuffer(offset) => (memory.frame_buffer().bytes(), offset),
        Region::Rom(offset) => (memory.rom(), offset),
        _ => return Err(DebugError::Unavailable),
    };
    let start = offset as usize;
    let len = 4096 - (physical as usize & 4095);
    bytes.get(start..start + len).ok_or(DebugError::Unavailable)
}

fn instruction(machine: &Machine, pc: u32) -> Option<[u8; 4]> {
    page(machine, PIPPIN_INSTRUCTION, pc)
        .ok()?
        .first_chunk()
        .copied()
}

fn decode(pc: u32, bytes: [u8; 4]) -> String {
    let mut text = String::new();
    disassemble(u32::from_be_bytes(bytes), pc, &mut text).expect("writing to a string");
    text
}

fn location(machine: &Machine) -> Location {
    let pc = machine.cpu().reg.pc;
    let bytes = machine
        .cpu()
        .open_word()
        .map(u32::to_be_bytes)
        .or_else(|| instruction(machine, pc));
    Location {
        pc,
        complete: bytes.is_some(),
        bytes: bytes.map_or_else(Vec::new, Vec::from),
        label: None,
    }
}

impl Probe for PippinSession {
    fn pippin_ext(&self) -> Option<&dyn PippinProbeExt> {
        Some(self)
    }

    fn pippin_ext_mut(&mut self) -> Option<&mut dyn PippinProbeExt> {
        Some(self)
    }

    fn cpus(&self) -> &[DebugCpu] {
        &[CPU]
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(PIPPIN_CPU, CPU.name)]
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &[
            (PIPPIN_INSTRUCTION, "Instruction"),
            (PIPPIN_DATA, "Data"),
            (PIPPIN_PHYSICAL, "Physical"),
        ]
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        matches!(space, PIPPIN_INSTRUCTION | PIPPIN_DATA | PIPPIN_PHYSICAL).then_some(1 << 32)
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        Vec::new()
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        let size = self.memory_len(space).ok_or(DebugError::InvalidTarget)?;
        if address >= size || out.len() as u64 > size - address {
            return Err(DebugError::InvalidTarget);
        }
        // Validate every page before copying. Keep references into the
        // immutable snapshot so a fault cannot leave a partial result.
        let mut pages = Vec::new();
        let mut offset = 0;
        while offset < out.len() {
            let ea =
                u32::try_from(address + offset as u64).map_err(|_| DebugError::InvalidTarget)?;
            let bytes = page(self.system.machine(), space, ea)?;
            let count = bytes.len().min(out.len() - offset);
            pages.push(&bytes[..count]);
            offset += count;
        }
        let mut rest = out;
        for bytes in pages {
            let (dest, next) = rest.split_at_mut(bytes.len());
            dest.copy_from_slice(bytes);
            rest = next;
        }
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        check_cpu(master)?;
        Ok(registers::snapshot(self.system.machine().cpu()))
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        check_cpu(master)?;
        Ok(location(self.system.machine()))
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        check_cpu(master).ok()?;
        check_pc(pc).ok()?;
        Some(decode(pc, *bytes.first_chunk()?))
    }

    fn listing(
        &self,
        master: SourceId,
        mut pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        check_cpu(master)?;
        check_pc(pc)?;
        let mut lines = Vec::new();
        for _ in 0..rows.min(4096) {
            let Some(bytes) = instruction(self.system.machine(), pc) else {
                if lines.is_empty() {
                    return Err(DebugError::Unavailable);
                }
                break;
            };
            lines.push(ListingLine {
                pc,
                bytes: bytes.to_vec(),
                text: decode(pc, bytes),
                label: None,
                target: None,
            });
            let Some(next) = pc.checked_add(4) else {
                break;
            };
            pc = next;
        }
        Ok(lines)
    }

    fn armed(&self) -> bool {
        self.debugger.armed()
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.debugger.install(None, rule)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.debugger.install(Some(id), rule)
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.debugger.clear(id)
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.debugger.rules()
    }

    fn rule_status(&self, id: RuleId) -> Option<RuleStatus> {
        self.debugger.status(id)
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        self.debugger.step(unit, self.system.machine())
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.debugger.cancel_step();
        Ok(self.cut())
    }

    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}
