// SPDX-License-Identifier: MPL-2.0
//! RP2A03 and RP2A07 CPU snapshots and disassembly.

use alloc::string::String;
use top_core::nes::{NesCpuRegisters, NesDebugState, NesDebugView, NesMemory};
use top_probe::mos6502;

/// CPU and PPU state at a debugger cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesCpuView {
    pub registers: NesCpuRegisters,
    pub cpu_cycle: u64,
    pub jammed: bool,
    pub ppu: NesDebugState,
}

impl NesCpuView {
    pub(crate) fn at(view: NesDebugView<'_>) -> Self {
        Self {
            registers: view.registers(),
            cpu_cycle: view.cpu_cycle(),
            jammed: view.jammed(),
            ppu: view.state(),
        }
    }
}

/// One decoded instruction from the current CPU mapping.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NesListingRow {
    pub pc: u16,
    pub bytes: [u8; 3],
    pub len: u8,
    pub text: String,
    pub documented: bool,
}

impl NesListingRow {
    pub(crate) fn at(view: NesDebugView<'_>, pc: u16) -> Option<Self> {
        let bytes = instruction_bytes(view, pc);
        let row = mos6502::decode(pc, &bytes)?;
        Some(Self {
            pc,
            bytes,
            len: u8::try_from(row.bytes.len()).ok()?,
            text: row.marked_text(),
            documented: row.documented,
        })
    }
}

pub(super) fn instruction_bytes(view: NesDebugView<'_>, pc: u16) -> [u8; 3] {
    [0, 1, 2].map(|delta| {
        view.peek(NesMemory::CpuBus, usize::from(pc.wrapping_add(delta)))
            .unwrap_or(0)
    })
}
