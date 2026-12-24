// SPDX-License-Identifier: MPL-2.0
//! A register write one slot ahead of the DMA access that uses the register.
//!
//! Alice takes the pointer and the modulo of an access one slot before the
//! access and stores the moved pointer after it. A write by the Copper or
//! the processor in the slot between comes too late:
//!
//! ```text
//! slot n     write to a pointer or a modulo
//! slot n+1   DMA with that pointer: uses the old value, and stores the old
//!            value plus the increment. The write to a pointer is lost; a
//!            write to a modulo works from the next access.
//! slot n+2   DMA with that pointer: uses the new value
//! ```
//!
//! Each half of a pointer is a write of its own, so the low half can be lost
//! and the high half not. (Consensus \[9] `custom.cpp:9558-9596, 12586-12588`,
//! where the pointer is copied before the write of the same slot, and \[10]
//! `AgnusRegs.cpp:730-780, 826-838`, where a write works after two slots and
//! is dropped when the slot between used the pointer. \[11]
//! `agnus_bitplanedma.v:215-265` drops it in the same way for bit planes and
//! has no such rule for sprites.) \[10] has a switch that turns the rule off,
//! and no reference cites a measurement: `U-4968`.
//!
//! References are numbered in the crate header.

use top_state::pod_struct;

/// The last register write, for as long as it can be too late.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LateWrite {
    /// The value before the write.
    pub before: u32,
    /// Which register, in the numbering of the owner.
    pub index: u8,
    /// 2 in the slot of the write, 1 in the next, then 0.
    pub age: u8,
}

pod_struct!(LateWrite {
    1 => before: u32,
    2 => index: u8,
    3 => age: u8 => 0..3,
});

impl LateWrite {
    /// The state after reset.
    pub const RESET: Self = Self {
        before: 0,
        index: 0,
        age: 0,
    };
}

impl Default for LateWrite {
    fn default() -> Self {
        Self::RESET
    }
}

impl LateWrite {
    /// Moves to the next slot.
    pub fn step(&mut self) {
        self.age = self.age.saturating_sub(1);
    }

    /// Records a write in the current slot to register `index`, which held
    /// `before`. A slot has at most one register write.
    pub fn record(&mut self, index: u8, before: u32) {
        *self = Self {
            before,
            index,
            age: 2,
        };
    }

    /// The value an access in this slot uses for register `index` instead of
    /// the one in the register, if a write came too late.
    #[must_use]
    pub fn overrides(&self, index: u8) -> Option<u32> {
        (self.age == 1 && self.index == index).then_some(self.before)
    }
}

/// A pointer after a write to its high half.
#[must_use]
pub(crate) fn with_high(pointer: u32, value: u16) -> u32 {
    (u32::from(value) << 16) | (pointer & 0xFFFF)
}

/// A pointer after a write to its low half.
#[must_use]
pub(crate) fn with_low(pointer: u32, value: u16) -> u32 {
    (pointer & 0xFFFF_0000) | u32::from(value)
}
