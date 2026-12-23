// SPDX-License-Identifier: MPL-2.0
//! MIPS interface: the interrupt controller of the RCP (`doc-recalled`
//! \[1]). Registers at `0x0430_0000`: mode, version, interrupt, mask.

use top_state::pod_struct;

/// Interrupt source. The discriminant is the bit number in the interrupt
/// and mask registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Source {
    Sp = 0,
    Si = 1,
    Ai = 2,
    Vi = 3,
    Pi = 4,
    Dp = 5,
}

impl Source {
    /// The bit of the source in the interrupt and mask registers.
    #[must_use]
    pub const fn bit(self) -> u32 {
        1 << (self as u32)
    }
}

/// All six source bits.
pub const SOURCES: u32 = 0x3f;

/// Bits of the mode register as written.
pub mod mode {
    /// Length used by the RDRAM initialisation mode, bits 6..0.
    pub const INIT_LENGTH: u32 = 0x7f;
    pub const CLEAR_INIT: u32 = 1 << 7;
    pub const SET_INIT: u32 = 1 << 8;
    pub const CLEAR_EBUS_TEST: u32 = 1 << 9;
    pub const SET_EBUS_TEST: u32 = 1 << 10;
    /// Acknowledges the display processor interrupt.
    pub const CLEAR_DP_INTERRUPT: u32 = 1 << 11;
    pub const CLEAR_RDRAM_REGISTER: u32 = 1 << 12;
    pub const SET_RDRAM_REGISTER: u32 = 1 << 13;
}

/// Interrupt controller state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Mi {
    pub mode: u32,
    pub interrupt: u32,
    pub mask: u32,
}

impl Mi {
    /// Latches a source.
    pub fn raise(&mut self, source: Source) {
        self.interrupt |= source.bit();
    }

    /// Releases a source. Each source is released through its own
    /// interface, except the display processor's, which the mode register
    /// releases.
    pub fn lower(&mut self, source: Source) {
        self.interrupt &= !source.bit();
    }

    /// Whether the processor's interrupt line is asserted (quirk 3).
    #[must_use]
    pub const fn line(&self) -> bool {
        self.interrupt & self.mask & SOURCES != 0
    }

    /// A write to the mask register: for source `n`, bit `2n` clears its
    /// mask bit and bit `2n + 1` sets it. Both together leave it unchanged.
    pub fn write_mask(&mut self, value: u32) {
        for source in 0..6u32 {
            let clear = value & (1 << (2 * source)) != 0;
            let set = value & (1 << (2 * source + 1)) != 0;
            if clear && !set {
                self.mask &= !(1 << source);
            } else if set && !clear {
                self.mask |= 1 << source;
            }
        }
    }
}

pod_struct!(Mi { 1 => mode: u32, 2 => interrupt: u32, 3 => mask: u32 });
