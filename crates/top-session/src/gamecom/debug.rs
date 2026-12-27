// SPDX-License-Identifier: MPL-2.0
//! Passive Tiger Game.com inspection at a published cut (ADR-0052).
//!
//! 1. Logical CPU bus reads follow the active SM85CPU register window,
//!    control registers, parallel port sense lines and MMU bank mapping
//!    without clearing UART status flags or mutating `boot_prefetch`.
//! 2. Physical storage spaces start at offset zero and stay readable even
//!    when CPU reads are masked (video RAM, internal RAM behind the register
//!    file, internal mask ROM after an `MMU0` switch, and unmapped cartridge
//!    slots).
//! 3. Writes, execution rules and stepping remain unsupported in DBG0.
//!
//! # Known unknowns
//!
//! - `U-4422`: opcodes `2Dh` and `3Dh` are listed as `DB` data rows.
//! - `U-4428`: port interrupt trigger is not modelled.
//! - `U-4430`: nominal session field cadence vs programmed LCD timing.
//! - `U-4433`: DMA copies execute instantaneously in `HALT`.
//! - `U-4441`: noise channel registers are exposed without audio output.
//! - `U-4445`, `U-4446`: touch panel edges and simultaneous key selects.
//!
//! # References
//!
//! - `crates/top-sm85/src/state.rs:150-245` and `crates/top-sm85/src/disasm.rs:94-125`.
//! - `crates/top-sm8521/src/file.rs:196-254` and `crates/top-gamecom/src/board.rs:76-156`.

use alloc::{string::String, vec::Vec};

use top_core::gamecom::{Board, Model};
use top_host_api::{
    AddressSpace, BeamPosition, DebugCpu, DebugError, GAMECOM_BUS, GAMECOM_CPU, GAMECOM_EXT_RAM,
    GAMECOM_INTERNAL_ROM, GAMECOM_RAM, GAMECOM_SLOT1_ROM, GAMECOM_SLOT2_ROM, GAMECOM_SYSTEM_ROM,
    GAMECOM_VRAM, GamecomProbeExt, LastWriter, ListingLine, Location, Probe, Register,
    RegisterFlag, Rule, RuleId, SourceId, StepUnit, Time,
};

use super::GamecomSession;

mod disasm;
mod view;

const SM8521: DebugCpu = DebugCpu {
    source: GAMECOM_CPU,
    name: "SM8521",
    address_digits: 4,
    space: GAMECOM_BUS,
    ram_start: 0x0080,
};

const SPACES: &[(AddressSpace, &str)] = &[
    (GAMECOM_BUS, "CPU bus"),
    (GAMECOM_RAM, "Internal RAM"),
    (GAMECOM_VRAM, "Video RAM"),
    (GAMECOM_EXT_RAM, "Extended RAM"),
    (GAMECOM_INTERNAL_ROM, "Internal ROM"),
    (GAMECOM_SYSTEM_ROM, "System ROM"),
    (GAMECOM_SLOT1_ROM, "Cartridge slot 1"),
    (GAMECOM_SLOT2_ROM, "Cartridge slot 2"),
];

const REGISTER_NAMES: [&str; 16] = [
    "R0", "R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "R9", "R10", "R11", "R12", "R13", "R14",
    "R15",
];

fn check_cpu(master: SourceId) -> Result<(), DebugError> {
    (master == GAMECOM_CPU)
        .then_some(())
        .ok_or(DebugError::InvalidTarget)
}

impl GamecomSession {
    fn board(&self) -> &Board {
        self.system.machine().board()
    }

    fn storage(&self, space: AddressSpace) -> Option<&[u8]> {
        let memory = &self.board().memory;
        match space {
            GAMECOM_RAM => Some(memory.ram.bytes()),
            GAMECOM_VRAM => Some(memory.video.bytes()),
            GAMECOM_EXT_RAM => Some(memory.extended.bytes()),
            GAMECOM_INTERNAL_ROM => Some(memory.internal_rom().as_slice()),
            GAMECOM_SYSTEM_ROM => Some(memory.system_rom()),
            GAMECOM_SLOT1_ROM => memory.cartridge(0).map(top_core::gamecom::Cartridge::rom),
            GAMECOM_SLOT2_ROM => memory.cartridge(1).map(top_core::gamecom::Cartridge::rom),
            _ => None,
        }
    }
}

impl Probe for GamecomSession {
    fn gamecom_ext(&self) -> Option<&dyn GamecomProbeExt> {
        Some(self)
    }

    fn gamecom_ext_mut(&mut self) -> Option<&mut dyn GamecomProbeExt> {
        Some(self)
    }

    fn cpus(&self) -> &[DebugCpu] {
        &[SM8521]
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(GAMECOM_CPU, SM8521.name)]
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        match self.model() {
            Model::Original => SPACES,
            Model::PocketPro => &SPACES[..7],
        }
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        if space == GAMECOM_BUS {
            Some(0x1_0000)
        } else {
            Some(self.storage(space)?.len() as u64)
        }
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        Vec::new()
    }

    fn searchable_spaces(&self) -> Vec<AddressSpace> {
        [
            GAMECOM_RAM,
            GAMECOM_VRAM,
            GAMECOM_EXT_RAM,
            GAMECOM_INTERNAL_ROM,
            GAMECOM_SYSTEM_ROM,
            GAMECOM_SLOT1_ROM,
            GAMECOM_SLOT2_ROM,
        ]
        .into_iter()
        .filter(|&space| self.storage(space).is_some())
        .collect()
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        if space == GAMECOM_BUS {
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
        let board = self.board();
        let regs = board.cpu.registers();
        let base = usize::from(regs.ps0 & top_core::gamecom::cpu::state::PS0_RP);
        let ram = board.memory.ram.bytes();
        let mut out = Vec::with_capacity(7 + REGISTER_NAMES.len());
        for (name, value, bits) in [
            ("PC", regs.pc, 16),
            ("SP", board.cpu.stack_pointer(), 16),
            ("SPH", u16::from(regs.sph), 8),
            ("SPL", u16::from(regs.spl), 8),
            ("PS0", u16::from(regs.ps0), 8),
            ("PS1", u16::from(regs.ps1), 8),
            ("SYS", u16::from(regs.sys), 8),
        ] {
            out.push(Register {
                name,
                value: u64::from(value),
                bits,
            });
        }
        for (index, name) in REGISTER_NAMES.into_iter().enumerate() {
            out.push(Register {
                name,
                value: u64::from(ram[base + index]),
                bits: 8,
            });
        }
        Ok(out)
    }

    fn register_flags(&self, master: SourceId, register: &str) -> &'static [RegisterFlag] {
        if master != GAMECOM_CPU {
            return &[];
        }
        match register {
            "PS1" => &[
                RegisterFlag { name: "C", bit: 7 },
                RegisterFlag { name: "Z", bit: 6 },
                RegisterFlag { name: "S", bit: 5 },
                RegisterFlag { name: "V", bit: 4 },
                RegisterFlag { name: "D", bit: 3 },
                RegisterFlag { name: "H", bit: 2 },
                RegisterFlag { name: "B", bit: 1 },
                RegisterFlag { name: "I", bit: 0 },
            ],
            "SYS" => &[RegisterFlag {
                name: "SPC",
                bit: 6,
            }],
            _ => &[],
        }
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        check_cpu(master)?;
        let (row, _) = disasm::row(self.board(), self.board().cpu.registers().pc);
        Ok(Location {
            pc: row.pc,
            bytes: row.bytes,
            complete: true,
            label: None,
        })
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        check_cpu(master).ok()?;
        disasm::decode(u16::try_from(pc).ok()?, bytes)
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
            let (row, len) = disasm::row(self.board(), pc);
            let next = pc.checked_add(u16::from(len));
            lines.push(row);
            let Some(next) = next else { break };
            pc = next;
        }
        Ok(lines)
    }

    fn beam(&self) -> Option<BeamPosition> {
        Some(view::beam(self.system.machine()))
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
