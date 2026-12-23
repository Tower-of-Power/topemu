// SPDX-License-Identifier: MPL-2.0
//! RP2A03 and RP2A07 CPU snapshots and disassembly.

use alloc::{string::String, sync::Arc};
use top_core::nes::{NesCpuRegisters, NesDebugState, NesDebugView, NesMemory};
use top_host_api::ListingLine;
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
    /// Read a physical register using the llvm-mos DWARF numbering.
    /// Returns `None` for registers outside the NES CPU's physical set.
    /// See <https://llvm-mos.org/wiki/DWARF_specification>.
    #[must_use]
    pub fn dwarf_register(self, register: u32) -> Option<u16> {
        let regs = self.registers;
        Some(match register {
            0 => u16::from(regs.a),
            1 => u16::from(regs.x),
            2 => u16::from(regs.y),
            3 => u16::from(regs.p),
            4 => u16::from(regs.s),
            5 => regs.pc,
            _ => return None,
        })
    }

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
    /// Name at the opcode, with the offset within an explicit label range.
    pub label: Option<(Arc<str>, u32)>,
    pub comment: Option<Arc<str>>,
    /// Name at a static branch or memory operand, when available.
    pub operand_label: Option<(Arc<str>, u32)>,
}

impl NesListingRow {
    pub(crate) fn at(view: NesDebugView<'_>, pc: u16) -> Option<Self> {
        let bytes = instruction_bytes(view, pc);
        let row = mos6502::decode(pc, &bytes)?;
        Self::from_decoded(&row, bytes)
    }

    pub(super) fn from_decoded(row: &mos6502::Row<'_>, bytes: [u8; 3]) -> Option<Self> {
        Some(Self {
            pc: row.pc,
            bytes,
            len: u8::try_from(row.bytes.len()).ok()?,
            text: row.marked_text(),
            documented: row.documented,
            label: None,
            comment: None,
            operand_label: None,
        })
    }
}

impl From<NesListingRow> for ListingLine {
    fn from(row: NesListingRow) -> Self {
        let name = |label: Option<(Arc<str>, u32)>| {
            label.map(|(name, offset)| (String::from(&*name), offset))
        };
        Self {
            pc: u32::from(row.pc),
            bytes: row.bytes[..usize::from(row.len)].to_vec(),
            label: name(row.label),
            text: row.text,
            target: name(row.operand_label),
        }
    }
}

pub(crate) fn instruction_bytes(view: NesDebugView<'_>, pc: u16) -> [u8; 3] {
    [0, 1, 2].map(|delta| {
        view.peek(NesMemory::CpuBus, usize::from(pc.wrapping_add(delta)))
            .unwrap_or(0)
    })
}
