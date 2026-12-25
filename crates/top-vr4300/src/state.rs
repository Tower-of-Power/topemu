// SPDX-License-Identifier: MPL-2.0
//! Programmer-visible register state outside CP0.

use top_state::{pod_enum, pod_struct};

/// Branch state carried from one instruction to the next.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Delay {
    /// The next instruction is not a delay slot.
    #[default]
    None = 0,
    /// The next instruction is a delay slot and the branch is taken:
    /// execution continues at [`Registers::branch_target`] after it.
    Taken = 1,
    /// The next instruction is a delay slot and the branch is not taken.
    NotTaken = 2,
}

/// General, multiply/divide and floating-point registers.
///
/// Floating-point registers hold raw bits. With `Status.FR` clear only the
/// even registers are addressable as 64-bit values (`official` \[1]
/// p. 210); that view is applied by the execution code, not stored here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Registers {
    /// General registers. Index 0 is kept at zero by [`Registers::set`].
    pub gpr: [u64; 32],
    pub pc: u64,
    pub hi: u64,
    pub lo: u64,
    pub fpr: [u64; 32],
    /// Floating-point control and status register (`FCR31`).
    pub fcr31: u32,
    /// The link bit of the linked-load and conditional-store pair.
    pub ll_bit: bool,
    pub delay: Delay,
    pub branch_target: u64,
}

impl Default for Registers {
    fn default() -> Self {
        Self::blank()
    }
}

impl Registers {
    /// The value before anything has happened.
    pub(crate) const fn blank() -> Self {
        Self {
            gpr: [0; 32],
            pc: 0,
            hi: 0,
            lo: 0,
            fpr: [0; 32],
            fcr31: 0,
            ll_bit: false,
            delay: Delay::None,
            branch_target: 0,
        }
    }
}

impl Registers {
    /// Reads a general register.
    #[must_use]
    pub const fn get(&self, index: u32) -> u64 {
        self.gpr[(index & 31) as usize]
    }

    /// Writes a general register. Writes to register 0 are discarded.
    pub fn set(&mut self, index: u32, value: u64) {
        let index = (index & 31) as usize;
        if index != 0 {
            self.gpr[index] = value;
        }
    }

    /// Writes the sign extension of a 32-bit result (quirk 1).
    pub fn set_word(&mut self, index: u32, value: u32) {
        self.set(index, i64::from(value as i32) as u64);
    }
}

pod_enum!(Delay: u8 { None = 0, Taken = 1, NotTaken = 2 });
pod_struct!(Registers {
    1 => gpr: [u64; 32], 2 => pc: u64, 3 => hi: u64, 4 => lo: u64, 5 => fpr: [u64; 32],
    6 => fcr31: u32, 7 => ll_bit: bool, 8 => delay: Delay, 9 => branch_target: u64,
});
