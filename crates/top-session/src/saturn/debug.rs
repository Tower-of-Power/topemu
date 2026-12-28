// SPDX-License-Identifier: MPL-2.0
//! Passive Sega Saturn debugger probe at a published cut (DBG-01).
//!
//! # Overview
//!
//! Exposes side-effect-free inspection of all three Saturn processors (master
//! SH7604, slave SH7604, 68EC000 sound processor), their logical address buses,
//! and every physical memory region wired in `top-machine-saturn`. All
//! Saturn-specific views live behind [`SaturnProbeExt`]; [`Probe`] carries only
//! cross-system inspection methods.
//!
//! # Behaviour and quirks
//!
//! 1. Logical SH-2 peeks (`SATURN_SH2_MASTER_BUS` / `SATURN_SH2_SLAVE_BUS`)
//!    inspect each processor's own cache without updating LRU, and read chip
//!    registers without clearing `PPAF` flags, advancing `PDA`, latching VDP2
//!    counters, clearing `TVSTAT` latch flags, or acknowledging CD block
//!    responses.
//! 2. Physical memory spaces start at offset zero without mirroring or
//!    odd-byte interleaving (internal backup RAM is exposed as 32 KiB compact
//!    cells; VDP1 draw and display frame buffers are exposed separately).
//! 3. While the slave SH-2 or 68EC000 is held in reset (or the 68EC000 is
//!    still fetching its reset vectors), [`Probe::location`] returns
//!    [`DebugError::Unavailable`] and [`SaturnM68kView::pc`] is `None`.
//! 4. Writes, stepping, watchpoints and breakpoints are unsupported in DBG-01.
//!
//! # Known unknowns
//!
//! Open-bus reads, write-only register readback, mirror extents, and 68EC000
//! bus gaps follow `U-4801` and `U-4844`.
//!
//! # References
//!
//! 1. `docs/research/saturn/plan.md`: D17 and DBG-01.
//! 2. `crates/top-machine-saturn/src/inspect.rs`: passive machine inspection.
//! 3. Hitachi, *SH7604 Hardware Manual*, ADE-602-085C Rev. 4.0, §§2.2.2, 8.3.1.
//! 4. Motorola, *M68000 Family Programmer's Reference Manual*, §1.1.3.

use alloc::{string::String, vec::Vec};

use top_core::saturn::machine::Machine;
use top_host_api::{
    AddressSpace, BeamPosition, DebugCpu, DebugError, LastWriter, ListingLine, Location, Probe,
    Register, RegisterFlag, Rule, RuleId, SATURN_BACKUP_RAM, SATURN_BOOT_ROM, SATURN_M68K,
    SATURN_M68K_BUS, SATURN_MASTER_CACHE_RAM, SATURN_SH2_MASTER, SATURN_SH2_MASTER_BUS,
    SATURN_SH2_SLAVE, SATURN_SH2_SLAVE_BUS, SATURN_SLAVE_CACHE_RAM, SATURN_SOUND_RAM,
    SATURN_VDP1_DISPLAY_FB, SATURN_VDP1_DRAW_FB, SATURN_VDP1_VRAM, SATURN_VDP2_CRAM,
    SATURN_VDP2_VRAM, SATURN_WORK_RAM_HIGH, SATURN_WORK_RAM_LOW, SaturnBusView, SaturnClockMode,
    SaturnM68kView, SaturnMemoryRegion, SaturnProbeExt, SaturnSh2Role, SaturnSh2View, SaturnView,
    SourceId, StepUnit, Time,
};
use top_probe::listing::{self, Cpu, sh2};
use top_time::SaturnClock;

use super::SaturnSession;

const SH2_BUS_BYTES: u64 = 1 << 32;
const M68K_BUS_BYTES: u64 = 1 << 24;
const M68K_MAX_BYTES: usize = 10;

const CPUS: [DebugCpu; 3] = [
    DebugCpu {
        source: SATURN_SH2_MASTER,
        name: "Master SH-2",
        address_digits: 8,
        space: SATURN_SH2_MASTER_BUS,
        ram_start: 0x0600_0000,
    },
    DebugCpu {
        source: SATURN_SH2_SLAVE,
        name: "Slave SH-2",
        address_digits: 8,
        space: SATURN_SH2_SLAVE_BUS,
        ram_start: 0x0600_0000,
    },
    DebugCpu {
        source: SATURN_M68K,
        name: "Sound 68EC000",
        address_digits: 6,
        space: SATURN_M68K_BUS,
        ram_start: 0x0000_0000,
    },
];

const SOURCES: [(SourceId, &str); 3] = [
    (SATURN_SH2_MASTER, "Master SH-2"),
    (SATURN_SH2_SLAVE, "Slave SH-2"),
    (SATURN_M68K, "Sound 68EC000"),
];

const SPACES: [(AddressSpace, &str); 15] = [
    (SATURN_SH2_MASTER_BUS, "Master SH-2 bus"),
    (SATURN_SH2_SLAVE_BUS, "Slave SH-2 bus"),
    (SATURN_M68K_BUS, "Sound 68EC000 bus"),
    (SATURN_BOOT_ROM, "Boot ROM"),
    (SATURN_WORK_RAM_LOW, "Work RAM Low"),
    (SATURN_WORK_RAM_HIGH, "Work RAM High"),
    (SATURN_BACKUP_RAM, "Internal Backup RAM"),
    (SATURN_SOUND_RAM, "Sound RAM"),
    (SATURN_VDP1_VRAM, "VDP1 VRAM"),
    (SATURN_VDP1_DRAW_FB, "VDP1 Draw Frame Buffer"),
    (SATURN_VDP1_DISPLAY_FB, "VDP1 Display Frame Buffer"),
    (SATURN_VDP2_VRAM, "VDP2 VRAM"),
    (SATURN_VDP2_CRAM, "VDP2 Colour RAM"),
    (SATURN_MASTER_CACHE_RAM, "Master SH-2 Cache RAM"),
    (SATURN_SLAVE_CACHE_RAM, "Slave SH-2 Cache RAM"),
];

const MEMORY_REGIONS: [SaturnMemoryRegion; 12] = [
    SaturnMemoryRegion {
        space: SATURN_BOOT_ROM,
        name: "Boot ROM",
        bus_start: Some(0x0000_0000),
        bus_end: Some(0x000F_FFFF),
        size: 0x0008_0000,
        writable: false,
        bus_width_bits: 16,
    },
    SaturnMemoryRegion {
        space: SATURN_WORK_RAM_LOW,
        name: "Work RAM Low",
        bus_start: Some(0x0020_0000),
        bus_end: Some(0x002F_FFFF),
        size: 0x0010_0000,
        writable: true,
        bus_width_bits: 16,
    },
    SaturnMemoryRegion {
        space: SATURN_WORK_RAM_HIGH,
        name: "Work RAM High",
        bus_start: Some(0x0600_0000),
        bus_end: Some(0x07FF_FFFF),
        size: 0x0010_0000,
        writable: true,
        bus_width_bits: 32,
    },
    SaturnMemoryRegion {
        space: SATURN_BACKUP_RAM,
        name: "Internal Backup RAM",
        bus_start: Some(0x0018_0000),
        bus_end: Some(0x001F_FFFF),
        size: 0x0000_8000,
        writable: true,
        bus_width_bits: 8,
    },
    SaturnMemoryRegion {
        space: SATURN_SOUND_RAM,
        name: "Sound RAM",
        bus_start: Some(0x05A0_0000),
        bus_end: Some(0x05AF_FFFF),
        size: 0x0008_0000,
        writable: true,
        bus_width_bits: 16,
    },
    SaturnMemoryRegion {
        space: SATURN_VDP1_VRAM,
        name: "VDP1 VRAM",
        bus_start: Some(0x05C0_0000),
        bus_end: Some(0x05C7_FFFF),
        size: 0x0008_0000,
        writable: true,
        bus_width_bits: 16,
    },
    SaturnMemoryRegion {
        space: SATURN_VDP1_DRAW_FB,
        name: "VDP1 Draw Frame Buffer",
        bus_start: Some(0x05C8_0000),
        bus_end: Some(0x05CF_FFFF),
        size: 0x0004_0000,
        writable: true,
        bus_width_bits: 16,
    },
    SaturnMemoryRegion {
        space: SATURN_VDP1_DISPLAY_FB,
        name: "VDP1 Display Frame Buffer",
        bus_start: None,
        bus_end: None,
        size: 0x0004_0000,
        writable: false,
        bus_width_bits: 16,
    },
    SaturnMemoryRegion {
        space: SATURN_VDP2_VRAM,
        name: "VDP2 VRAM",
        bus_start: Some(0x05E0_0000),
        bus_end: Some(0x05EF_FFFF),
        size: 0x0008_0000,
        writable: true,
        bus_width_bits: 16,
    },
    SaturnMemoryRegion {
        space: SATURN_VDP2_CRAM,
        name: "VDP2 Colour RAM",
        bus_start: Some(0x05F0_0000),
        bus_end: Some(0x05F7_FFFF),
        size: 0x0000_1000,
        writable: true,
        bus_width_bits: 16,
    },
    SaturnMemoryRegion {
        space: SATURN_MASTER_CACHE_RAM,
        name: "Master SH-2 Cache RAM",
        bus_start: None,
        bus_end: None,
        size: 0x0000_1000,
        writable: true,
        bus_width_bits: 32,
    },
    SaturnMemoryRegion {
        space: SATURN_SLAVE_CACHE_RAM,
        name: "Slave SH-2 Cache RAM",
        bus_start: None,
        bus_end: None,
        size: 0x0000_1000,
        writable: true,
        bus_width_bits: 32,
    },
];

const SH2_REG_NAMES: [&str; 16] = [
    "R0", "R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "R9", "R10", "R11", "R12", "R13", "R14",
    "R15",
];

const fn flag(name: &'static str, bit: u8) -> RegisterFlag {
    RegisterFlag { name, bit }
}

const SH2_SR_FLAGS: &[RegisterFlag] = &[
    flag("M", 9),
    flag("Q", 8),
    flag("I3", 7),
    flag("I2", 6),
    flag("I1", 5),
    flag("I0", 4),
    flag("S", 1),
    flag("T", 0),
];

const SH2_CCR_FLAGS: &[RegisterFlag] = &[
    flag("W1", 7),
    flag("W0", 6),
    flag("CP", 4),
    flag("TW", 3),
    flag("OD", 2),
    flag("ID", 1),
    flag("CE", 0),
];

const M68K_SR_FLAGS: &[RegisterFlag] = &[
    flag("T", 15),
    flag("S", 13),
    flag("I2", 10),
    flag("I1", 9),
    flag("I0", 8),
    flag("X", 4),
    flag("N", 3),
    flag("Z", 2),
    flag("V", 1),
    flag("C", 0),
];

fn physical(machine: &Machine, space: AddressSpace) -> Option<&[u8]> {
    match space {
        SATURN_BOOT_ROM => Some(machine.boot_rom()),
        SATURN_WORK_RAM_LOW => Some(machine.work_ram_low()),
        SATURN_WORK_RAM_HIGH => Some(machine.work_ram_high()),
        SATURN_BACKUP_RAM => Some(machine.backup()),
        SATURN_SOUND_RAM => Some(machine.sound_ram()),
        SATURN_VDP1_VRAM => Some(machine.vdp1_vram()),
        SATURN_VDP1_DRAW_FB => Some(machine.vdp1_draw_buffer()),
        SATURN_VDP1_DISPLAY_FB => Some(machine.vdp1_display_buffer()),
        SATURN_VDP2_VRAM => Some(machine.vdp2_vram()),
        SATURN_VDP2_CRAM => Some(machine.vdp2_colour_ram()),
        SATURN_MASTER_CACHE_RAM => Some(machine.sh2_cache_ram(false)),
        SATURN_SLAVE_CACHE_RAM => Some(machine.sh2_cache_ram(true)),
        _ => None,
    }
}

fn sh2_view(machine: &Machine, role: SaturnSh2Role) -> SaturnSh2View {
    let slave = role == SaturnSh2Role::Slave;
    let cpu = machine.sh2(slave);
    let state = cpu.state();
    let regs = state.regs;
    SaturnSh2View {
        role,
        r: regs.r,
        pc: regs.pc,
        sr: regs.sr,
        pr: regs.pr,
        gbr: regs.gbr,
        vbr: regs.vbr,
        mach: regs.mach,
        macl: regs.macl,
        ccr: state.cache.ccr,
        retired: cpu.retired(),
        local_tick: machine.sh2_clock_tick(slave),
        reset_held: machine.sh2_reset_held(slave),
        halted: machine.sh2_halted(slave),
        irl: machine.sh2_irl(slave),
        nmi_high: machine.sh2_nmi_high(slave),
        waiting_address: machine.sh2_waiting_address(slave),
        dma_waiting_address: machine.sh2_dma_waiting_address(slave),
    }
}

fn m68k_view(machine: &Machine) -> SaturnM68kView {
    let regs = machine.sound_cpu().registers();
    SaturnM68kView {
        d: regs.d,
        a: regs.a,
        usp: regs.usp,
        ssp: regs.ssp,
        sr: regs.sr,
        au: regs.au,
        ird: regs.ird,
        irc: regs.irc,
        pc: machine.sound_cpu_pc(),
        local_tick: machine.sound_clock_tick(),
        reset_held: machine.sound_reset_held(),
        hung: machine.sound_hung(),
        ipl: machine.sound_ipl(),
    }
}

fn bus_view(machine: &Machine) -> SaturnBusView {
    SaturnBusView {
        clock_mode: match machine.clock_setting() {
            SaturnClock::Dots320 => SaturnClockMode::Dots320,
            SaturnClock::Dots352 => SaturnClockMode::Dots352,
        },
        ticks_per_system_clock: machine.ticks_per_system_clock(),
        system_clock: machine.system_clock(),
        bus_free_clock: machine.bus_free_clock(),
        scu_free_clock: machine.scu_free_clock(),
        scu_dma_active: machine.scu().dma_active(),
        scu_dma_on_cpu_bus: machine.scu().dma_on_cpu_bus(),
        cd_on: machine.cd_on(),
        last_bus_data: machine.last_bus_data(),
    }
}

fn sh2_register_list(view: &SaturnSh2View) -> Vec<Register> {
    let mut regs = Vec::with_capacity(25);
    for (name, value) in SH2_REG_NAMES.into_iter().zip(view.r).chain([
        ("PC", view.pc),
        ("SR", view.sr),
        ("PR", view.pr),
        ("GBR", view.gbr),
        ("VBR", view.vbr),
        ("MACH", view.mach),
        ("MACL", view.macl),
    ]) {
        regs.push(Register {
            name,
            value: u64::from(value),
            bits: 32,
        });
    }
    regs.push(Register {
        name: "CCR",
        value: u64::from(view.ccr),
        bits: 8,
    });
    regs.push(Register {
        name: "Local tick",
        value: view.local_tick,
        bits: 64,
    });
    regs
}

fn m68k_listing(machine: &Machine, pc: u32, rows: usize) -> Vec<ListingLine> {
    let mut lines = Vec::with_capacity(rows);
    let mut current = pc & 0x00FF_FFFE;
    for _ in 0..rows {
        let mut raw = [0_u8; M68K_MAX_BYTES];
        for (index, byte) in raw.iter_mut().enumerate() {
            let offset = u32::try_from(index).unwrap_or(0);
            *byte = machine.peek_sound_byte(current.wrapping_add(offset));
        }
        let Some(row) = listing::decode(Cpu::M68k, current, &raw) else {
            break;
        };
        let len = u32::try_from(row.bytes.len()).unwrap_or(2);
        lines.push(ListingLine {
            pc: current,
            bytes: row.bytes.to_vec(),
            text: row.instruction,
            label: None,
            target: None,
        });
        let Some(next) = current.checked_add(len).filter(|&addr| addr < 0x0100_0000) else {
            break;
        };
        current = next;
    }
    lines
}

impl SaturnSession {
    fn beam_position(&self) -> BeamPosition {
        let vdp2 = self.system.machine().vdp2().state();
        BeamPosition {
            frame: self.next_field,
            line: vdp2.line,
            clock: vdp2.dot,
            held: false,
        }
    }
}

impl SaturnProbeExt for SaturnSession {
    fn saturn_view(&self) -> SaturnView {
        let machine = self.system.machine();
        SaturnView {
            at: self.cut(),
            ticks_per_second: self.ticks_per_second().get(),
            master: sh2_view(machine, SaturnSh2Role::Master),
            slave: sh2_view(machine, SaturnSh2Role::Slave),
            sound_cpu: m68k_view(machine),
            bus: bus_view(machine),
            beam: self.beam_position(),
        }
    }

    fn saturn_sh2(&self, role: SaturnSh2Role) -> SaturnSh2View {
        sh2_view(self.system.machine(), role)
    }

    fn saturn_m68k(&self) -> SaturnM68kView {
        m68k_view(self.system.machine())
    }

    fn saturn_memory_regions(&self) -> &'static [SaturnMemoryRegion] {
        &MEMORY_REGIONS
    }
}

impl Probe for SaturnSession {
    fn saturn_ext(&self) -> Option<&dyn SaturnProbeExt> {
        Some(self)
    }

    fn saturn_ext_mut(&mut self) -> Option<&mut dyn SaturnProbeExt> {
        Some(self)
    }

    fn cpus(&self) -> &[DebugCpu] {
        &CPUS
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &SOURCES
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &SPACES
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        match space {
            SATURN_SH2_MASTER_BUS | SATURN_SH2_SLAVE_BUS => Some(SH2_BUS_BYTES),
            SATURN_M68K_BUS => Some(M68K_BUS_BYTES),
            _ => physical(self.system.machine(), space).map(|bytes| bytes.len() as u64),
        }
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        Vec::new()
    }

    fn searchable_spaces(&self) -> Vec<AddressSpace> {
        MEMORY_REGIONS.iter().map(|region| region.space).collect()
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        let machine = self.system.machine();
        if let Some(memory) = physical(machine, space) {
            let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
            let bytes = memory
                .get(start..)
                .and_then(|tail| tail.get(..out.len()))
                .ok_or(DebugError::InvalidTarget)?;
            out.copy_from_slice(bytes);
            return Ok(());
        }
        match space {
            SATURN_SH2_MASTER_BUS | SATURN_SH2_SLAVE_BUS => {
                if address > SH2_BUS_BYTES || out.len() as u64 > SH2_BUS_BYTES - address {
                    return Err(DebugError::InvalidTarget);
                }
                if !out.is_empty() {
                    let start = u32::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
                    machine.peek_sh2_bus(space == SATURN_SH2_SLAVE_BUS, start, out);
                }
                Ok(())
            }
            SATURN_M68K_BUS => {
                if address > M68K_BUS_BYTES || out.len() as u64 > M68K_BUS_BYTES - address {
                    return Err(DebugError::InvalidTarget);
                }
                if !out.is_empty() {
                    let start = u32::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
                    machine.peek_sound_bus(start, out);
                }
                Ok(())
            }
            _ => Err(DebugError::InvalidTarget),
        }
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        match master {
            SATURN_SH2_MASTER => Ok(sh2_register_list(&self.saturn_sh2(SaturnSh2Role::Master))),
            SATURN_SH2_SLAVE => Ok(sh2_register_list(&self.saturn_sh2(SaturnSh2Role::Slave))),
            SATURN_M68K => {
                let machine = self.system.machine();
                Ok(crate::debug::m68k_registers(
                    machine.sound_cpu().registers(),
                    machine.sound_cpu_pc(),
                ))
            }
            _ => Err(DebugError::InvalidTarget),
        }
    }

    fn register_flags(&self, master: SourceId, register: &str) -> &'static [RegisterFlag] {
        match (master, register) {
            (SATURN_SH2_MASTER | SATURN_SH2_SLAVE, "SR") => SH2_SR_FLAGS,
            (SATURN_SH2_MASTER | SATURN_SH2_SLAVE, "CCR") => SH2_CCR_FLAGS,
            (SATURN_M68K, "SR") => M68K_SR_FLAGS,
            _ => &[],
        }
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        let machine = self.system.machine();
        match master {
            SATURN_SH2_MASTER | SATURN_SH2_SLAVE => {
                let slave = master == SATURN_SH2_SLAVE;
                if machine.sh2_reset_held(slave) {
                    return Err(DebugError::Unavailable);
                }
                let pc = machine.sh2(slave).state().regs.pc;
                if pc.checked_add(1).is_none() {
                    return Err(DebugError::Unavailable);
                }
                let mut bytes = [0_u8; 2];
                machine.peek_sh2_bus(slave, pc, &mut bytes);
                Ok(Location {
                    pc,
                    bytes: bytes.to_vec(),
                    complete: true,
                    label: None,
                })
            }
            SATURN_M68K => {
                let pc = machine.sound_cpu_pc().ok_or(DebugError::Unavailable)?;
                Ok(crate::debug::decode_location(Cpu::M68k, pc, |at| {
                    Some(machine.peek_sound_byte(at))
                }))
            }
            _ => Err(DebugError::InvalidTarget),
        }
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        match master {
            SATURN_SH2_MASTER | SATURN_SH2_SLAVE => {
                let word = u16::from_be_bytes(bytes.get(..2)?.try_into().ok()?);
                Some(sh2::instruction(pc, word))
            }
            SATURN_M68K => listing::decode(Cpu::M68k, pc, bytes).map(|row| row.instruction),
            _ => None,
        }
    }

    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        let machine = self.system.machine();
        match master {
            SATURN_SH2_MASTER | SATURN_SH2_SLAVE => {
                let slave = master == SATURN_SH2_SLAVE;
                // The logical bus includes registers and open bus. Use it
                // only for the requested opcodes, never for pool values.
                Ok(sh2::listing(
                    pc & !1,
                    rows,
                    sh2::Context::Ordinary,
                    |at| Some(machine.peek_sh2_byte(slave, at)),
                    |_| None,
                )
                .map(|row| ListingLine {
                    pc: row.pc,
                    bytes: row.bytes.to_vec(),
                    text: row.instruction,
                    label: None,
                    target: None,
                })
                .collect())
            }
            SATURN_M68K => {
                if pc >= 0x0100_0000 {
                    return Err(DebugError::InvalidTarget);
                }
                Ok(m68k_listing(machine, pc, rows))
            }
            _ => Err(DebugError::InvalidTarget),
        }
    }

    fn beam(&self) -> Option<BeamPosition> {
        Some(self.beam_position())
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        Ok(self.cut())
    }

    fn steps_fields(&self) -> bool {
        false
    }

    fn step(&mut self, _: StepUnit) -> Result<RuleId, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn set_rule(&mut self, _: Rule) -> Result<RuleId, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn clear_rule(&mut self, _: RuleId) -> Result<(), DebugError> {
        Err(DebugError::UnknownRule)
    }

    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}
