// SPDX-License-Identifier: MPL-2.0
//! Register file and the serializable processor state.

use top_state::{Pod, StateError};

use crate::Lines;

/// Sign flag, in the position `GSWD` stores it.
pub const FLAG_S: u8 = 0x80;
/// Zero flag, in the position `GSWD` stores it.
pub const FLAG_Z: u8 = 0x40;
/// Overflow flag, in the position `GSWD` stores it.
pub const FLAG_O: u8 = 0x20;
/// Carry flag, in the position `GSWD` stores it.
pub const FLAG_C: u8 = 0x10;
/// Index of the stack pointer, R6.
pub const SP: usize = 6;
/// Index of the program counter, R7.
pub const PC: usize = 7;

pub(crate) const FLAGS_MASK: u8 = FLAG_S | FLAG_Z | FLAG_O | FLAG_C;

/// The programmer-visible state.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct Registers {
    /// R0 to R7.
    #[id(1)]
    pub r: [u16; 8],
    /// S, Z, O and C in bits 7:4. Bits 3:0 are always zero.
    #[id(2)]
    pub flags: u8,
    /// Interrupt enable latch (`EIS`, `DIS`, the jump group).
    #[id(3)]
    pub interrupt_enable: bool,
    /// Double-byte data latch, set by `SDBD` for the next instruction.
    #[id(4)]
    pub double_byte: bool,
}

impl Registers {
    /// All registers and latches zero.
    pub const ZERO: Self = Self {
        r: [0; 8],
        flags: 0,
        interrupt_enable: false,
        double_byte: false,
    };

    /// Whether every flag in `mask` is set.
    #[must_use]
    pub const fn flag(&self, mask: u8) -> bool {
        self.flags & mask == mask
    }

    pub(crate) fn set_flag(&mut self, mask: u8, on: bool) {
        if on {
            self.flags |= mask;
        } else {
            self.flags &= !mask;
        }
    }

    pub(crate) fn set_sign_zero(&mut self, value: u16) {
        self.set_flag(FLAG_S, value & 0x8000 != 0);
        self.set_flag(FLAG_Z, value == 0);
    }
}

/// The processor half of a machine state, at an instruction boundary.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent processor latches"
)]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct Snapshot {
    #[id(1)]
    pub registers: Registers,
    /// `HLT` was executed and no reset has happened since.
    #[id(2)]
    pub halted: bool,
    /// The last instruction allows an interrupt or a bus grant after it.
    #[id(3)]
    pub interruptible: bool,
    /// Request levels seen at the previous boundary, for edge detection.
    #[id(4)]
    pub seen: Lines,
    /// A maskable request edge was latched, not yet taken, and the request
    /// is still asserted.
    #[id(5)]
    pub intrm_pending: bool,
    /// A non-maskable request edge was latched and not yet taken.
    #[id(6)]
    pub intr_pending: bool,
}

impl Snapshot {
    /// The state before the first reset.
    pub const COLD: Self = Self {
        registers: Registers::ZERO,
        halted: false,
        interruptible: false,
        seen: Lines {
            intrm: false,
            intr: false,
            busrq: false,
        },
        intrm_pending: false,
        intr_pending: false,
    };

    /// Checks the invariants a restored state must satisfy.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] when the unused flag bits are set.
    pub const fn validate(&self) -> Result<(), StateError> {
        if self.registers.flags & !FLAGS_MASK != 0 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}
