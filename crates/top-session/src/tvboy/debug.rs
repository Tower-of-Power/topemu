// SPDX-License-Identifier: MPL-2.0
//! Passive inspection of the TV Boy at a published cut (ADR-0081).
//!
//! 1. Logical reads follow the mode-6 decoder, P4 pull-ups and current
//!    port levels. Physical reads bypass decode, even with RAM disabled.
//! 2. A status read must never arm an acknowledgement. Only the board's
//!    peek path (a private copy of the MCU) or shared references are used.
//! 3. Raster coordinates name the next dot. The last displayed field is
//!    borrowed from the session and is never reconstructed by running it.
//!
//! Model references (high confidence for the implemented behaviour, subject
//! to the hardware uncertainties Q1–Q9 in the board specification):
//! - `crates/top-tvboy/src/lib.rs:21-87` and `crates/top-tvboy/src/board.rs:241-273`.
//! - `crates/top-m6801/src/lib.rs:23-111` and `crates/top-mc6847/src/vdg.rs:295-364`.

use alloc::{string::String, vec::Vec};

use top_core::tvboy::{Board, Variant, cpu};
use top_host_api::{
    AddressSpace, BeamPosition, DebugCpu, DebugError, Field, LastWriter, ListingLine, Location,
    Probe, Register, RegisterFlag, Rule, RuleId, SourceId, StepUnit, TVBOY_BUS, TVBOY_CPU,
    TVBOY_PROGRAM, TVBOY_RAM, TVBOY_VRAM, Time, TvBoyProbeExt,
};

use super::TvBoySession;

mod disasm;
mod view;

const U4: DebugCpu = DebugCpu {
    source: TVBOY_CPU,
    name: "MC6801U4",
    address_digits: 4,
    space: TVBOY_BUS,
    ram_start: Variant::Mc6801U4.ram_start() as u32,
};
const V0P: DebugCpu = DebugCpu {
    name: "HD6801V0P",
    ram_start: Variant::Hd6801V0P.ram_start() as u32,
    ..U4
};

fn check_cpu(master: SourceId) -> Result<(), DebugError> {
    (master == TVBOY_CPU)
        .then_some(())
        .ok_or(DebugError::InvalidTarget)
}

impl TvBoySession {
    fn board(&self) -> &Board {
        self.system.machine().board()
    }

    fn storage(&self, space: AddressSpace) -> Option<&[u8]> {
        let board = self.board();
        match space {
            TVBOY_RAM => Some(board.mcu().ram()),
            TVBOY_VRAM => Some(board.vram()),
            TVBOY_PROGRAM => Some(board.program()),
            _ => None,
        }
    }
}

impl Probe for TvBoySession {
    fn tvboy_ext(&self) -> Option<&dyn TvBoyProbeExt> {
        Some(self)
    }

    fn tvboy_ext_mut(&mut self) -> Option<&mut dyn TvBoyProbeExt> {
        Some(self)
    }

    fn cpus(&self) -> &[DebugCpu] {
        match self.board().mcu().variant() {
            Variant::Mc6801U4 => &[U4],
            Variant::Hd6801V0P => &[V0P],
            Variant::Mc6803 => &[],
        }
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        match self.board().mcu().variant() {
            Variant::Mc6801U4 => &[(TVBOY_CPU, U4.name)],
            Variant::Hd6801V0P => &[(TVBOY_CPU, V0P.name)],
            Variant::Mc6803 => &[],
        }
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &[
            (TVBOY_BUS, "CPU bus"),
            (TVBOY_RAM, "MCU RAM"),
            (TVBOY_VRAM, "6116 video RAM"),
            (TVBOY_PROGRAM, "Cartridge program"),
        ]
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        if space == TVBOY_BUS {
            Some(0x1_0000)
        } else {
            Some(self.storage(space)?.len() as u64)
        }
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        Vec::new()
    }

    fn searchable_spaces(&self) -> Vec<AddressSpace> {
        [TVBOY_RAM, TVBOY_VRAM, TVBOY_PROGRAM].into()
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        if space == TVBOY_BUS {
            let start = u16::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
            if out.len() > 0x1_0000 - usize::from(start) {
                return Err(DebugError::InvalidTarget);
            }
            for (byte, at) in out.iter_mut().zip(start..=u16::MAX) {
                *byte = self.board().peek(at);
            }
        } else {
            let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
            let bytes = self
                .storage(space)
                .and_then(|bytes| bytes.get(start..))
                .and_then(|rest| rest.get(..out.len()))
                .ok_or(DebugError::InvalidTarget)?;
            out.copy_from_slice(bytes);
        }
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        check_cpu(master)?;
        let r = self.board().mcu().registers();
        Ok([
            ("PC", r.pc, 16),
            ("SP", r.sp, 16),
            ("X", r.x, 16),
            ("D", r.d(), 16),
            ("A", u16::from(r.a), 8),
            ("B", u16::from(r.b), 8),
            ("CC", u16::from(r.cc), 8),
        ]
        .map(|(name, value, bits)| Register {
            name,
            value: u64::from(value),
            bits,
        })
        .into())
    }

    fn register_flags(&self, master: SourceId, register: &str) -> &'static [RegisterFlag] {
        if master != TVBOY_CPU || register != "CC" {
            return &[];
        }
        &[
            RegisterFlag { name: "H", bit: 5 },
            RegisterFlag { name: "I", bit: 4 },
            RegisterFlag { name: "N", bit: 3 },
            RegisterFlag { name: "Z", bit: 2 },
            RegisterFlag { name: "V", bit: 1 },
            RegisterFlag { name: "C", bit: 0 },
        ]
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        check_cpu(master)?;
        let mcu = self.board().mcu();
        // PC can point into an operand or past the instruction at a field cut.
        if mcu.execution() != cpu::Execution::Fetch {
            return Err(DebugError::Unavailable);
        }
        let row = disasm::row(self.board(), mcu.registers().pc);
        Ok(Location {
            pc: row.pc,
            bytes: row.bytes,
            complete: true,
            label: None,
        })
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        check_cpu(master).ok()?;
        disasm::decode(u16::try_from(pc).ok()?, bytes).map(|(text, _)| text)
    }

    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        check_cpu(master)?;
        let mut pc = u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)?;
        let mut lines = Vec::new();
        for _ in 0..rows {
            let row = disasm::row(self.board(), pc);
            let next = pc.checked_add(u16::try_from(row.bytes.len()).unwrap());
            lines.push(row);
            let Some(next) = next else { break };
            pc = next;
        }
        Ok(lines)
    }

    fn beam(&self) -> Option<BeamPosition> {
        Some(view::beam(self.board()))
    }

    fn field(&self) -> Option<Field<'_>> {
        self.capture.field()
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
