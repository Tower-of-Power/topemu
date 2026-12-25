// SPDX-License-Identifier: MPL-2.0
//! PlayStation digital pad.
//!
//! # Used in
//!
//! - The pad sold with the first consoles, and every later pad while its
//!   analog mode is off.
//!
//! # Overview
//!
//! Fourteen buttons behind a small shift register. The program selects the
//! port, sends the address of a controller and the read command, and gets an
//! identification and the buttons \[1].
//!
//! Evidence label: `doc (psx-spx)` \[1] unless a line says otherwise.
//!
//! # Register / port map
//!
//! | Byte | Sent | Answer |
//! |---|---|---|
//! | 0 | `0x01`, address | nothing drives the line |
//! | 1 | `0x42`, read | `0x41` |
//! | 2 | ignored | `0x5a` |
//! | 3 | ignored | buttons 7..0, zero while pressed |
//! | 4 | ignored | buttons 15..8, zero while pressed |
//!
//! # Behaviour and quirks
//!
//! 1. The pad acknowledges every byte but the last. After another address or
//!    another command it stays silent until the port is selected again. It
//!    still answers `0x41` to the other command
//!    (`single-source (Mednafen)` \[2]).
//! 2. The buttons are taken when the read command has arrived
//!    (`single-source (Mednafen)` \[2]).
//! 3. Bits 1 and 2 belong to the sticks of an analog pad and are never
//!    pressed here.
//!
//! # Known unknowns
//!
//! - U-4550: the time of the acknowledge.
//!
//! # References
//!
//! 1. `psx-spx`, "Controllers and Memory Cards",
//!    <https://psx-spx.consoledev.net/controllersandmemorycards/>. Community
//!    specification.
//! 2. Mednafen `psx`:
//!    `ref: beetle-psx-libretro@afb665d0b73fe47baac70106baf85802ac0f57a2:mednafen/psx/frontio.c:1521-1633`.
//!    Read for behaviour.

use top_state::pod_struct;

use crate::sockets::Answer;

/// Bits of the button word. A one is a pressed button.
pub mod button {
    pub const SELECT: u16 = 1 << 0;
    pub const START: u16 = 1 << 3;
    pub const UP: u16 = 1 << 4;
    pub const RIGHT: u16 = 1 << 5;
    pub const DOWN: u16 = 1 << 6;
    pub const LEFT: u16 = 1 << 7;
    pub const L2: u16 = 1 << 8;
    pub const R2: u16 = 1 << 9;
    pub const L1: u16 = 1 << 10;
    pub const R1: u16 = 1 << 11;
    pub const TRIANGLE: u16 = 1 << 12;
    pub const CIRCLE: u16 = 1 << 13;
    pub const CROSS: u16 = 1 << 14;
    pub const SQUARE: u16 = 1 << 15;
    /// Every button of a digital pad (note 3).
    pub const ALL: u16 = !0x0006;
}

const ADDRESS: u8 = 0x01;
const READ: u8 = 0x42;
/// Clocks from the end of a byte to the acknowledge. The document gives a
/// time for memory cards only; the pad gets the same (`choice`, U-4550).
const ACKNOWLEDGE_DELAY: u32 = 412;
/// The phase of a pad that is silent until it is selected again.
const SILENT: u8 = 5;

/// A digital pad.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DigitalPad {
    buttons: u16,
    latched: u16,
    /// The number of the next byte.
    phase: u8,
}

pod_struct!(DigitalPad {
    1 => buttons: u16, 2 => latched: u16, 3 => phase: u8 => 0 .. 6,
});

impl DigitalPad {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            buttons: 0,
            latched: 0,
            phase: 0,
        }
    }

    /// Sets the pressed buttons, as [`button`] bits.
    pub const fn set_buttons(&mut self, pressed: u16) {
        self.buttons = pressed & button::ALL;
    }

    /// The pressed buttons, as [`button`] bits.
    #[must_use]
    pub const fn buttons(&self) -> u16 {
        self.buttons
    }

    /// The port was selected: the next byte is an address.
    pub const fn select(&mut self) {
        self.phase = 0;
    }

    /// Exchanges one byte.
    pub const fn exchange(&mut self, sent: u8) -> Answer {
        let released = (!self.latched).to_le_bytes();
        let data = match self.phase {
            1 => 0x41,
            2 => 0x5a,
            3 => released[0],
            4 => released[1],
            _ => return self.first(sent),
        };
        let goes_on = match self.phase {
            1 => sent == READ,
            4 => false,
            _ => true,
        };
        if self.phase == 1 {
            self.latched = self.buttons;
        }
        self.phase = if goes_on { self.phase + 1 } else { SILENT };
        Answer {
            data,
            acknowledge: if goes_on {
                Some(ACKNOWLEDGE_DELAY)
            } else {
                None
            },
        }
    }

    const fn first(&mut self, sent: u8) -> Answer {
        if self.phase != 0 || sent != ADDRESS {
            self.phase = SILENT;
            return Answer::NONE;
        }
        self.phase = 1;
        Answer {
            data: 0xff,
            acknowledge: Some(ACKNOWLEDGE_DELAY),
        }
    }
}
