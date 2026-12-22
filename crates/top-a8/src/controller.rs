// SPDX-License-Identifier: MPL-2.0
//! Atari 8-bit controller jack and its peripherals.
//!
//! The connector carries active-low Up, Down, Left and Right on bits 0–3,
//! an active-low trigger, and two independent potentiometer inputs.
//!
//! 1. An empty jack and a digital joystick leave the POT inputs open.
//! 2. Paddle buttons pull Left and Right low in paddle order. Neither
//!    paddle closes the trigger contact.
//! 3. Paddle rotation uses the ADR's calibrated 1–228 slow-tick range.
//!
//! References: ADR-0039 §3 and the PORTB inputs and controllers note in
//! `top-machine-a8/src/lib.rs`.

use crate::controller_peripherals::{
    amiga_mouse::AmigaMouse, cx85::Cx85, koalapad::KoalaPad, st_mouse::StMouse,
    trackball::Trackball, xg1::Xg1,
};

/// Digital joystick direction and its bit position.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Direction {
    Up = 0,
    Down = 1,
    Left = 2,
    Right = 3,
}

/// Digital stick connected to one controller jack.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Joystick {
    directions: u8,
    trigger_pressed: bool,
}

impl Joystick {
    /// Set one direction contact. Multiple contacts may close together.
    pub fn set_direction(&mut self, direction: Direction, pressed: bool) {
        let mask = 1 << (direction as u8);
        self.directions = (self.directions & !mask) | (u8::from(pressed) * mask);
    }

    /// Set the trigger contact.
    pub fn set_trigger(&mut self, pressed: bool) {
        self.trigger_pressed = pressed;
    }
}

/// One paddle's calibrated position and held button.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Paddle {
    /// Calibrated rotation, with 0 at the minimum conversion count.
    pub position: u8,
    /// Whether its button contact is closed.
    pub pressed: bool,
}

/// Electrical drive on one POT line of a fitted jack.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PotDrive {
    /// No charging current.
    Open,
    /// Position in Q16 slow ticks, for `top_pokey::PotInput::from_position`.
    Position(u32),
}

impl Paddle {
    const fn pot_drive(self) -> PotDrive {
        // Adding half the divisor rounds the positive ratio to the nearest tick.
        let slow_ticks = 1 + (227 * self.position as u32 + 127) / 255;
        PotDrive::Position(slow_ticks << 16)
    }
}

/// Physical device fitted to a controller jack.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ControllerDevice {
    #[default]
    Empty,
    Joystick(Joystick),
    /// Lower-numbered paddle first, in POT and Left/Right button order.
    Paddles([Paddle; 2]),
    Trackball(Trackball),
    StMouse(StMouse),
    AmigaMouse(AmigaMouse),
    Cx85(Cx85),
    KoalaPad(KoalaPad),
    Xg1(Xg1),
}

impl ControllerDevice {
    /// Electrical levels of pins 1 through 4, in bits 0 through 3.
    #[must_use]
    pub const fn direction_levels(self) -> u8 {
        match self {
            Self::Empty => 15,
            Self::Joystick(stick) => !stick.directions & 15,
            Self::Paddles([first, second]) => {
                15 ^ ((first.pressed as u8) << (Direction::Left as u8))
                    ^ ((second.pressed as u8) << (Direction::Right as u8))
            }
            Self::Trackball(unit) => unit.direction_levels(),
            Self::StMouse(unit) => unit.direction_levels(),
            Self::AmigaMouse(unit) => unit.direction_levels(),
            Self::Cx85(unit) => unit.direction_levels(),
            Self::KoalaPad(unit) => unit.direction_levels(),
            Self::Xg1(unit) => unit.direction_levels(),
        }
    }

    /// Electrical level of pin 6. True is inactive, including for the XG-1 sensor.
    #[must_use]
    pub const fn trigger_level(self) -> bool {
        match self {
            Self::Joystick(stick) => !stick.trigger_pressed,
            Self::Trackball(unit) => unit.trigger_level(),
            Self::StMouse(unit) => unit.trigger_level(),
            Self::AmigaMouse(unit) => unit.trigger_level(),
            Self::Cx85(unit) => unit.trigger_level(),
            Self::Xg1(unit) => unit.trigger_level(),
            Self::Empty | Self::Paddles(_) | Self::KoalaPad(_) => true,
        }
    }

    /// POT drives in jack order, for the two consecutive comparator inputs.
    #[must_use]
    pub const fn pot_drives(self) -> [PotDrive; 2] {
        match self {
            Self::Empty | Self::Joystick(_) | Self::Trackball(_) | Self::Xg1(_) => {
                [PotDrive::Open; 2]
            }
            Self::StMouse(unit) => unit.pot_drives(),
            Self::AmigaMouse(unit) => unit.pot_drives(),
            Self::Cx85(unit) => unit.pot_drives(),
            Self::KoalaPad(unit) => unit.pot_drives(),
            Self::Paddles([first, second]) => [first.pot_drive(), second.pot_drive()],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joystick_contacts_are_active_low_and_independent() {
        let empty = ControllerDevice::Empty;
        assert_eq!(empty.direction_levels(), 0b1111);
        assert!(empty.trigger_level());
        assert_eq!(empty.pot_drives(), [PotDrive::Open; 2]);

        let mut stick = Joystick::default();
        for (direction, levels) in [
            (Direction::Up, 0b1110),
            (Direction::Down, 0b1100),
            (Direction::Left, 0b1000),
            (Direction::Right, 0b0000),
        ] {
            stick.set_direction(direction, true);
            assert_eq!(ControllerDevice::Joystick(stick).direction_levels(), levels);
        }
        stick.set_direction(Direction::Down, false);
        stick.set_trigger(true);
        let device = ControllerDevice::Joystick(stick);
        assert_eq!(device.direction_levels(), 0b0010);
        assert!(!device.trigger_level());
        assert_eq!(device.pot_drives(), [PotDrive::Open; 2]);
        stick.set_trigger(false);
        assert!(ControllerDevice::Joystick(stick).trigger_level());
    }

    #[test]
    fn paddles_use_left_and_right_contacts_and_calibrated_pot_drives() {
        for (first, second, levels) in [
            (false, false, 0b1111),
            (true, false, 0b1011),
            (false, true, 0b0111),
            (true, true, 0b0011),
        ] {
            let device = ControllerDevice::Paddles([
                Paddle {
                    position: 0,
                    pressed: first,
                },
                Paddle {
                    position: 255,
                    pressed: second,
                },
            ]);
            assert_eq!(device.direction_levels(), levels);
            assert!(device.trigger_level());
            assert_eq!(
                device.pot_drives(),
                [PotDrive::Position(1 << 16), PotDrive::Position(228 << 16)]
            );
        }

        let device = ControllerDevice::Paddles([
            Paddle {
                position: 127,
                pressed: false,
            },
            Paddle {
                position: 128,
                pressed: false,
            },
        ]);
        assert_eq!(
            device.pot_drives(),
            [PotDrive::Position(114 << 16), PotDrive::Position(115 << 16)]
        );
    }
}
