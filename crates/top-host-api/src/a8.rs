// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS guest input levels (ADR-0039 §3).

#[path = "a8_keyboard.rs"]
pub mod keyboard;

/// A keyboard switch as seen by the `POKEY` keyboard connector.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Key {
    Matrix(MatrixContact),
    Control,
    Shift,
    Break,
}

/// A position on the eight-row, eight-column keyboard matrix.
///
/// The board profile determines whether there is a switch at this position.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MatrixContact(u8);

impl MatrixContact {
    /// Build a contact from a six-bit scan code, with the column in bits 0–2.
    #[must_use]
    pub const fn from_scan_code(code: u8) -> Option<Self> {
        if code < 64 { Some(Self(code)) } else { None }
    }

    #[must_use]
    pub const fn scan_code(self) -> u8 {
        self.0
    }
}

/// A `GTIA` `CONSOL` input. Reset uses the common reset event.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConsoleKey {
    Start,
    Select,
    Option,
}

/// Calibrated positions and button levels for the two paddles on one jack.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PaddleInput {
    /// Zero-based physical jack. The board decides which jacks are fitted.
    pub port: u8,
    /// Position of each paddle, 0 at the minimum POT count and 255 at maximum.
    pub positions: [u8; 2],
    /// In paddle order. The first pulls Left low and the second pulls Right low.
    pub buttons: [bool; 2],
}

/// The device to fit to a controller jack.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Controller {
    Empty,
    Joystick,
    Paddles,
    /// Atari XG-1.
    LightGun,
}

/// Aim and trigger of the light gun on one jack.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LightGunInput {
    /// Zero-based physical jack. The board decides which jacks are fitted.
    pub port: u8,
    /// `GTIA` color clock, 34 to 222.
    pub x: u8,
    /// Physical scanline, 8 to 248. The gun samples a window centered three
    /// lines lower.
    pub y: u8,
    /// Whether the gun points away from the screen. `x` and `y` are then ignored.
    pub offscreen: bool,
    pub trigger: bool,
}

/// Contact levels of the joystick on one jack, true while closed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "five independent switch contacts"
)]
pub struct JoystickInput {
    /// Zero-based physical jack. The board decides which jacks are fitted.
    pub port: u8,
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    pub trigger: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Input {
    Key {
        key: Key,
        pressed: bool,
    },
    Console {
        key: ConsoleKey,
        pressed: bool,
    },
    KeyboardConnected(bool),
    Paddles(PaddleInput),
    Joystick(JoystickInput),
    LightGun(LightGunInput),
    /// Swap the device on a jack at the event tick. The new one starts
    /// released. Levels for a device that is not fitted have no effect.
    Attach {
        port: u8,
        device: Controller,
    },
}

#[cfg(test)]
mod tests {
    use super::MatrixContact;

    #[test]
    fn contact_codes_keep_all_six_scan_bits() {
        for code in 0..64 {
            assert_eq!(
                MatrixContact::from_scan_code(code).unwrap().scan_code(),
                code
            );
        }
        assert_eq!(MatrixContact::from_scan_code(64), None);
        assert_eq!(MatrixContact::from_scan_code(255), None);
    }
}
