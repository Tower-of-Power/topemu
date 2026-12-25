// SPDX-License-Identifier: MPL-2.0
//! MIPS interface: the interrupt controller of the RCP and the mode of
//! processor writes to RDRAM (`doc-verified` \[1], *MIPS Interface*).
//! Four registers at `0x0430_0000`, repeated every 16 bytes: mode, version,
//! interrupt, mask. Writes to version and interrupt have no effect.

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

/// What a register write or a transfer asks of an interrupt source.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Interrupt {
    #[default]
    Unchanged,
    Raise,
    Clear,
}

/// All six source bits.
pub const SOURCES: u32 = 0x3f;

/// Bits of the mode register as written. A clear bit and its set bit
/// together change nothing.
pub mod mode {
    /// Number of bytes minus one that a repeated write covers, bits 6..0.
    pub const LENGTH: u32 = 0x7f;
    pub const CLEAR_REPEAT: u32 = 1 << 7;
    pub const SET_REPEAT: u32 = 1 << 8;
    pub const CLEAR_EBUS: u32 = 1 << 9;
    pub const SET_EBUS: u32 = 1 << 10;
    /// Acknowledges the display processor interrupt.
    pub const CLEAR_DP_INTERRUPT: u32 = 1 << 11;
    pub const CLEAR_UPPER: u32 = 1 << 12;
    pub const SET_UPPER: u32 = 1 << 13;
}

/// Bits of the mode register as read, above the length field.
pub mod state {
    /// The next write to RDRAM is repeated; see [`super::Mi::take_repeat`].
    pub const REPEAT: u32 = 1 << 7;
    /// The processor sees the ninth bits of RDRAM.
    pub const EBUS: u32 = 1 << 8;
    /// 32-bit transfers always use the upper half of the 64-bit bus.
    pub const UPPER: u32 = 1 << 9;
}

/// Version register of most consoles (`doc-verified`, *MIPS Interface*).
/// The page knows no full list by board revision.
pub const VERSION: u32 = 0x0202_0102;

/// Applies a clear bit and a set bit to a flag.
const fn apply(current: u32, value: u32, clear: u32, set: u32, flag: u32) -> u32 {
    match (value & clear != 0, value & set != 0) {
        (true, false) => current & !flag,
        (false, true) => current | flag,
        _ => current,
    }
}

/// Interrupt controller state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mi {
    /// The mode register as read: length and [`state`] bits.
    pub mode: u32,
    pub interrupt: u32,
    pub mask: u32,
}

impl Default for Mi {
    fn default() -> Self {
        Self::blank()
    }
}

impl Mi {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            mode: 0,
            interrupt: 0,
            mask: 0,
        }
    }
}

impl Mi {
    /// Reads a register; `address` is any address of the interface.
    #[must_use]
    pub const fn read(&self, address: u32) -> u32 {
        match (address >> 2) & 3 {
            0 => self.mode,
            1 => VERSION,
            2 => self.interrupt,
            _ => self.mask,
        }
    }

    /// Writes a register; `address` is any address of the interface.
    pub fn write(&mut self, address: u32, value: u32) {
        match (address >> 2) & 3 {
            0 => self.write_mode(value),
            3 => self.write_mask(value),
            _ => {}
        }
    }

    fn write_mode(&mut self, value: u32) {
        let mut next = (self.mode & !mode::LENGTH) | (value & mode::LENGTH);
        for (clear, set, flag) in [
            (mode::CLEAR_REPEAT, mode::SET_REPEAT, state::REPEAT),
            (mode::CLEAR_EBUS, mode::SET_EBUS, state::EBUS),
            (mode::CLEAR_UPPER, mode::SET_UPPER, state::UPPER),
        ] {
            next = apply(next, value, clear, set, flag);
        }
        self.mode = next;
        if value & mode::CLEAR_DP_INTERRUPT != 0 {
            self.lower(Source::Dp);
        }
    }

    /// Consumes the repeat mode for a write to RDRAM at `address`. Returns
    /// the number of bytes that the write covers from `address` on, or
    /// `None` when the mode is off.
    ///
    /// The position of the address in its 8-byte unit is taken off the
    /// length, because the carry between the units is lost
    /// (`hardware-verified`, n64-systemtest `src/tests/mi/repeat.rs`). The
    /// value repeats every 8 bytes, aligned to 8 bytes, and the write wraps
    /// inside its 2 KiB page of RDRAM.
    pub fn take_repeat(&mut self, address: u32) -> Option<u32> {
        if self.mode & state::REPEAT == 0 {
            return None;
        }
        self.mode &= !state::REPEAT;
        Some(((self.mode & mode::LENGTH) + 1).saturating_sub(address & 7))
    }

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

    /// Applies what an interface asked for its source.
    pub fn signal(&mut self, source: Source, request: Interrupt) {
        match request {
            Interrupt::Unchanged => {}
            Interrupt::Raise => self.raise(source),
            Interrupt::Clear => self.lower(source),
        }
    }

    /// Whether a source is latched. The peripheral and the serial interface
    /// show their own in their status register.
    #[must_use]
    pub const fn pending(&self, source: Source) -> bool {
        self.interrupt & source.bit() != 0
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
            let clear = 1 << (2 * source);
            self.mask = apply(self.mask, value, clear, clear << 1, 1 << source);
        }
    }
}

pod_struct!(Mi { 1 => mode: u32, 2 => interrupt: u32, 3 => mask: u32 });
