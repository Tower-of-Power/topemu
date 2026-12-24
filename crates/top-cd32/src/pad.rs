// SPDX-License-Identifier: MPL-2.0
//! The CD32 controller pad.
//!
//! # Overview
//!
//! A d-pad on the four direction pins and seven buttons behind an 8-bit
//! parallel-load shift register. The console selects between two modes
//! with pin 5. (Consensus \[5]; `lowlevel.library` documentation.)
//!
//! ```text
//! pin 1-4  up, down, left, right          low when pressed
//! pin 5    load / shift select            driven by the console (POTGO)
//! pin 6    red button, or shift clock     pad output, or console output
//! pin 7    +5 V        pin 8  ground
//! pin 9    blue button, or serial data    pad output
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. With pin 5 high (the idle level) the register loads continuously
//!    and the pad looks like a two-button joystick: pin 6 follows the red
//!    button and pin 9 the blue button. (Consensus \[5].)
//! 2. With pin 5 low the register shifts on each rising edge of pin 6,
//!    which the console now drives, and pin 9 carries the serial output:
//!    blue, red, yellow, green, right shoulder, left shoulder, play /
//!    pause. A pressed button reads low. (Consensus \[5].)
//! 3. After the seven buttons the line reads high once and then low:
//!    the eighth register input is tied high and the serial input low.
//!    Sources disagree on the bits after the buttons (`U-4930`); this is
//!    the model chosen until it is settled. `WinUAE` and MAME, at the pinned
//!    revisions, return the same bits, and the pad driver of AROS accepts
//!    a pad only with them.
//! 4. Those two emulators shift on the falling edge of pin 6, the pin
//!    description on the rising edge. A program that reads between whole
//!    pulses sees the same bits either way (`U-4930`).
//!
//! # Known unknowns
//!
//! - `U-4930`: identification bits, clock edge and highest clock rate.

use top_state::pod_struct;

/// The seven buttons; a set bit is a pressed button. The bit order is the
/// shift order, first out in bit 7.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Buttons(pub u8);

impl Buttons {
    /// Blue (also the second joystick button).
    pub const BLUE: u8 = 0x80;
    /// Red (also the joystick fire button).
    pub const RED: u8 = 0x40;
    /// Yellow.
    pub const YELLOW: u8 = 0x20;
    /// Green.
    pub const GREEN: u8 = 0x10;
    /// Right shoulder (forward).
    pub const RIGHT_SHOULDER: u8 = 0x08;
    /// Left shoulder (reverse).
    pub const LEFT_SHOULDER: u8 = 0x04;
    /// Play / pause.
    pub const PLAY: u8 = 0x02;
    /// The seven button bits.
    pub const ALL: u8 = 0xFE;

    /// The levels the register loads: low for a pressed button, and the
    /// eighth input high (quirk 3).
    #[must_use]
    pub const fn load_value(self) -> u8 {
        !(self.0 & Self::ALL)
    }
}

/// Levels the pad puts on its two output pins.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PadLines {
    /// Pin 6 as driven by the pad. Meaningful only in joystick mode; in
    /// shift mode the console drives the pin.
    pub fire: bool,
    /// Pin 9.
    pub data: bool,
}

/// The shift register and the last clock level seen.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pad {
    /// Register contents as line levels; bit 7 is on the serial output.
    pub register: u8,
    /// Level of pin 6 at the previous update.
    pub clock: bool,
}

pod_struct!(Pad {
    1 => register: u8,
    2 => clock: bool,
});

impl Pad {
    /// A pad with nothing pressed and the clock line high.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            register: 0xFF,
            clock: true,
        }
    }

    /// Applies the console's levels on pin 5 (`select_high`) and pin 6
    /// (`clock`) with the current buttons, and returns the pad's outputs.
    pub const fn update(&mut self, buttons: Buttons, select_high: bool, clock: bool) -> PadLines {
        if select_high {
            self.register = buttons.load_value();
        } else if clock && !self.clock {
            self.register <<= 1;
        }
        self.clock = clock;
        PadLines {
            fire: buttons.0 & Buttons::RED == 0,
            data: self.register & 0x80 != 0,
        }
    }
}

impl Default for Pad {
    fn default() -> Self {
        Self::new()
    }
}
