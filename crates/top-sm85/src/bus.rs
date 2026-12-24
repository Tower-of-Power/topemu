// SPDX-License-Identifier: MPL-2.0
//! What the core asks of the board: one byte per access, in program order.

/// The role of an access in the instruction, independent of its address.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
#[repr(u8)]
pub enum Access {
    /// The first byte of an instruction.
    Opcode = 0,
    /// A later byte of the instruction stream.
    Operand = 1,
    /// A general register, reached through the register pointer. The
    /// address is the RAM cell. Below `0080h` that cell is behind the
    /// register file, so the board must not answer with a control or
    /// peripheral register.
    Register = 2,
    /// The register file or the RAM page reached by an `R` or `RR` operand.
    File = 3,
    /// Memory reached by an indirect, indexed or direct operand.
    Data = 4,
    /// The stack.
    Stack = 5,
    /// An interrupt vector byte.
    Vector = 6,
}

/// The 64 KiB address space as the core sees it (crate header, quirk 2).
///
/// The core's own control registers never reach this trait: the core
/// answers them from its state at the addresses in [`crate::Layout`].
pub trait Bus {
    /// Read one byte.
    fn read(&mut self, address: u16, access: Access) -> u8;
    /// Write one byte.
    fn write(&mut self, address: u16, value: u8, access: Access);
}
