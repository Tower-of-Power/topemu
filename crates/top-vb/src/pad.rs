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
//! | SCR | 7 K-Int-Inh, 5 Para/Si, 4 Soft-Ck, 2 HW-Si (write), 1 Si-Stat (read), 0 S-Abt/Dis; bits 6, 3 and 2 read as set |
//!
//! # Behaviour and quirks
//!
//! From \[1]:
//!
//! 1. Writing HW-Si starts a hardware read; while one runs it has no
//!    effect. Si-Stat reads set until it ends, 10,240 clocks later, when
//!    SDLR and SDHR take the button word.
//! 2. Writing S-Abt/Dis set cancels a hardware read. The project choice is
//!    that the bit also keeps a new one from starting.
//! 3. Para/Si set latches the buttons and restarts the pad's shift
//!    register. Soft-Ck drives the pad clock inverted, and the pad needs a 0
//!    followed by a 1 for each button. This model takes one bit when Soft-Ck
//!    goes from 1 to 0 with Para/Si clear, and fills the data registers at
//!    the sixteenth. Their content before that is undefined in \[1]; here it
//!    is the previous word.
//! 4. The end of a hardware read with K-Int-Inh clear requests interrupt
//!    level 0 if any of bits 15..4 is set and none of bits 3..1 is. The
//!    standard pad always sets bit 1, so it cannot request it. Setting
//!    K-Int-Inh releases the request.
//!
//! # Known unknowns
//!
//! - U-4125: the number of Soft-Ck writes of a software read; \[1] says 16
//!   and 33.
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

/// Bits that always read as set.
const READ_SET: u8 = 0x48 | START_READ;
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
    /// The word the controller latched for a software read.
    latched: u16,
    /// Bits clocked since the latch, 0..16.
    shifted: u8,
    /// The key-input interrupt request.
    request: bool,
}

pod_struct!(Pad {
    1 => control: u8,
    2 => data: u16,
    3 => left: u16 => 0..10_241,
    4 => latched: u16,
    5 => shifted: u8 => 0..17,
    6 => request: bool,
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
        latched: 0,
        shifted: 0,
        request: false,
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
        self.control | READ_SET | if self.left != 0 { BUSY } else { 0 }
    }

    /// The level of the interrupt request line (behaviour 4).
    #[must_use]
    pub const fn interrupt(self) -> bool {
        self.request
    }

    /// The 16-bit button word currently latched in SDHR:SDLR, for the debugger.
    #[must_use]
    pub const fn data(self) -> u16 {
        self.data
    }

    /// The 16-bit word latched for a software read, for the debugger.
    #[must_use]
    pub const fn latched(self) -> u16 {
        self.latched
    }

    /// Bits clocked since the software latch (0..16), for the debugger.
    #[must_use]
    pub const fn shifted(self) -> u8 {
        self.shifted
    }

    /// A write to SCR (behaviours 1 to 4).
    pub fn write_control(&mut self, value: u8) {
        let falls = self.control & SOFT_CLOCK != 0 && value & SOFT_CLOCK == 0;
        self.control = value & STORED;
        if value & INTERRUPT_INHIBIT != 0 {
            self.request = false;
        }
        if value & ABORT != 0 {
            self.left = 0;
        } else if value & START_READ != 0 && self.left == 0 {
            self.left = READ_CLOCKS;
        }
        if value & SOFT_SELECT != 0 {
            self.shifted = 0;
        } else if falls && self.shifted < 16 {
            self.shifted += 1;
            if self.shifted == 16 {
                self.data = self.latched;
            }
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

    /// Advance by processor clocks. `word` is what the controller would
    /// shift out now, with its signature bit.
    pub fn advance(&mut self, clocks: u32, word: u16) {
        if self.control & SOFT_SELECT != 0 {
            self.latched = word;
        }
        if self.left == 0 {
            return;
        }
        if clocks < u32::from(self.left) {
            // `clocks` is below `left` here, so it fits.
            self.left -= u16::try_from(clocks).unwrap_or(0);
            return;
        }
        self.left = 0;
        self.data = word;
        let pressed = word & 0xfff0 != 0 && word & 0x000e == 0;
        if pressed && self.control & INTERRUPT_INHIBIT == 0 {
            self.request = true;
        }
    }
}
