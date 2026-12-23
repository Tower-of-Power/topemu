// SPDX-License-Identifier: MPL-2.0
//! The Virtual Boy game pad port.
//!
//! # Overview
//!
//! The controller holds a 16-bit shift register. The board reads it
//! serially at 31.25 kHz, 640 processor clocks per bit, so a hardware
//! read takes 512 µs, 10,240 clocks \[1].
//!
//! # Register / port map
//!
//! | Register | Bits |
//! |---|---|
//! | SDLR (read) | 7 right pad Right, 6 right pad Up, 5 L, 4 R, 3 B, 2 A, 1 signature (always 1), 0 low battery |
//! | SDHR (read) | 7 right pad Down, 6 right pad Left, 5 Select, 4 Start, 3 left pad Up, 2 left pad Down, 1 left pad Left, 0 left pad Right |
//! | SCR | 7 K-Int-Inh, 5 Para/Si, 4 Soft-Ck, 2 HW-Si (write), 1 Si-Stat (read), 0 S-Abt-Dis |
//!
//! # Behaviour and quirks
//!
//! All `doc-recalled` \[1]; ticket VB-PAD re-reads the section.
//!
//! 1. Writing HW-Si with S-Abt-Dis clear starts a hardware read. Si-Stat
//!    reads set until it ends, 10,240 clocks later, when SDLR and SDHR
//!    take the buttons held at that instant.
//! 2. Writing S-Abt-Dis set cancels a read in progress.
//! 3. The software read through Para/Si and Soft-Ck is not written: the
//!    number of Soft-Ck writes it needs is disputed (U-4125).
//! 4. The key-input interrupt (level 0) is not modelled: its condition
//!    involves the signature bit, which the standard pad always sets, and
//!    is taken from the re-read. This type has no interrupt output and
//!    the board holds the level 0 line low until then.
//!
//! # Known unknowns
//!
//! - U-4125: software read.
//!
//! # References
//!
//! 1. Guy Perfect, *Virtual Boy Sacred Tech Scroll*, section "Game Pad".

use top_state::pod_struct;

/// Processor clocks of a hardware read.
pub const READ_CLOCKS: u16 = 10_240;

/// Button bits of the 16-bit pad word, SDHR in the high byte.
pub mod button {
    pub const LOW_BATTERY: u16 = 1 << 0;
    /// Always set by the standard pad.
    pub const SIGNATURE: u16 = 1 << 1;
    pub const A: u16 = 1 << 2;
    pub const B: u16 = 1 << 3;
    pub const R: u16 = 1 << 4;
    pub const L: u16 = 1 << 5;
    pub const RIGHT_PAD_UP: u16 = 1 << 6;
    pub const RIGHT_PAD_RIGHT: u16 = 1 << 7;
    pub const LEFT_PAD_RIGHT: u16 = 1 << 8;
    pub const LEFT_PAD_LEFT: u16 = 1 << 9;
    pub const LEFT_PAD_DOWN: u16 = 1 << 10;
    pub const LEFT_PAD_UP: u16 = 1 << 11;
    pub const START: u16 = 1 << 12;
    pub const SELECT: u16 = 1 << 13;
    pub const RIGHT_PAD_LEFT: u16 = 1 << 14;
    pub const RIGHT_PAD_DOWN: u16 = 1 << 15;
}

/// SCR bit 0: abort and disable hardware reads.
pub const ABORT: u8 = 1 << 0;
/// SCR bit 1, read: a hardware read is running.
pub const BUSY: u8 = 1 << 1;
/// SCR bit 2, write: start a hardware read.
pub const START_READ: u8 = 1 << 2;
/// SCR bit 4: the software clock level.
pub const SOFT_CLOCK: u8 = 1 << 4;
/// SCR bit 5: software read select.
pub const SOFT_SELECT: u8 = 1 << 5;
/// SCR bit 7: inhibit the key-input interrupt.
pub const INTERRUPT_INHIBIT: u8 = 1 << 7;

const STORED: u8 = ABORT | SOFT_CLOCK | SOFT_SELECT | INTERRUPT_INHIBIT;

/// The port and the data latched from the controller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pad {
    /// The stored bits of SCR.
    control: u8,
    /// SDHR:SDLR.
    data: u16,
    /// Processor clocks left of a hardware read; zero when idle.
    left: u16,
}

pod_struct!(Pad {
    1 => control: u8,
    2 => data: u16,
    3 => left: u16 => 0..10_241,
});

impl Default for Pad {
    fn default() -> Self {
        Self::RESET
    }
}

impl Pad {
    /// Reset state: no read in progress, no data latched.
    pub const RESET: Self = Self {
        control: 0,
        data: 0,
        left: 0,
    };

    /// SDLR.
    #[must_use]
    pub const fn read_low(self) -> u8 {
        self.data.to_le_bytes()[0]
    }

    /// SDHR.
    #[must_use]
    pub const fn read_high(self) -> u8 {
        self.data.to_le_bytes()[1]
    }

    /// SCR.
    #[must_use]
    pub const fn read_control(self) -> u8 {
        self.control | if self.left != 0 { BUSY } else { 0 }
    }

    /// A write to SCR (behaviours 1 and 2).
    pub fn write_control(&mut self, value: u8) {
        self.control = value & STORED;
        if value & ABORT != 0 {
            self.left = 0;
        } else if value & START_READ != 0 && self.left == 0 {
            self.left = READ_CLOCKS;
        }
    }

    /// Processor clocks until a running read ends.
    #[must_use]
    pub const fn clocks_to_end(self) -> Option<u16> {
        if self.left == 0 {
            None
        } else {
            Some(self.left)
        }
    }

    /// Advance by processor clocks. `held` is the pad word of the buttons
    /// held now; the signature bit is forced.
    pub fn advance(&mut self, clocks: u32, held: u16) {
        if self.left == 0 {
            return;
        }
        if clocks >= u32::from(self.left) {
            self.left = 0;
            self.data = held | button::SIGNATURE;
        } else {
            // `clocks` is below `left` here, so it fits.
            self.left -= u16::try_from(clocks).unwrap_or(0);
        }
    }
}
