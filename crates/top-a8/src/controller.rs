// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS controller jack and its peripherals.
//!
//! The connector carries active-low Up, Down, Left and Right on bits 0–3,
//! an active-low trigger, and two independent potentiometer inputs.
//!
//! 1. An empty jack and a digital joystick leave the POT inputs open.
//! 2. Paddle buttons pull Left and Right low in paddle order. Neither
//!    paddle closes the trigger contact.
//! 3. Paddle rotation uses the ADR's calibrated 1–228 slow-tick range.
//! 4. Every digital contact is a switch to ground (open collector). It can
//!    pull a line low and never drives it high. A PIA pin configured as an
//!    output reads low while its contact is closed, and a pin that the
//!    program drives low reads low with the contact open (`top-pia` note 1).
//! 5. A device swap releases every contact and POT line of the old device.
//!    The new one starts released, with paddle knobs at mid travel. Levels
//!    for a device that is not fitted are dropped.
//! 6. A paddle turned during a scan changes its charge rate within one
//!    half-clock of that edge. Accumulated charge and completed `POTn`
//!    latches stay (`top-pokey` note 9). Unplugging stops the charge current
//!    in the same way.
//! 7. A light gun holds its trigger on Up and its sensor on pin 6. The jack
//!    keeps the aim and the contact. The board that sees the picture keeps the
//!    sensor and joins it to the device (controller peripherals §2).
//!
//! References: ADR-0039 §3 and the PORTB inputs and controllers note in
//! `top-machine-a8/src/lib.rs`.

use top_state::{StateError, pod_enum, pod_struct};

use crate::controller_peripherals::{
    trackball::Trackball,
    xg1::{Xg1, Xg1Levels, Xg1Sensor},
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
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Joystick {
    directions: u8,
    trigger_pressed: bool,
}

pod_struct!(Joystick {
    1 => directions: u8 => 0..16,
    2 => trigger_pressed: bool,
});

impl Default for Joystick {
    fn default() -> Self {
        Self::RELEASED
    }
}

impl Joystick {
    /// Every contact open.
    const RELEASED: Self = Self {
        directions: 0,
        trigger_pressed: false,
    };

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

pod_struct!(Paddle {
    1 => position: u8,
    2 => pressed: bool,
});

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
            Self::Xg1(unit) => unit.direction_levels(),
        }
    }

    /// Electrical level of pin 6. True is inactive, including for the XG-1 sensor.
    #[must_use]
    pub const fn trigger_level(self) -> bool {
        match self {
            Self::Joystick(stick) => !stick.trigger_pressed,
            Self::Trackball(unit) => unit.trigger_level(),
            Self::Xg1(unit) => unit.trigger_level(),
            Self::Empty | Self::Paddles(_) => true,
        }
    }

    /// POT drives in jack order, for the two consecutive comparator inputs.
    #[must_use]
    pub const fn pot_drives(self) -> [PotDrive; 2] {
        match self {
            Self::Empty | Self::Joystick(_) | Self::Trackball(_) | Self::Xg1(_) => {
                [PotDrive::Open; 2]
            }
            Self::Paddles([first, second]) => [first.pot_drive(), second.pot_drive()],
        }
    }
}

/// The devices that a timed controller event can fit to a jack.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum ControllerKind {
    #[default]
    Empty = 0,
    Joystick = 1,
    Paddles = 2,
    /// Atari XG-1.
    LightGun = 3,
}

pod_enum!(ControllerKind: u8 { Empty = 0, Joystick = 1, Paddles = 2, LightGun = 3 });

/// The fitted device of one jack and its held levels, in a fixed layout for
/// saved state. Fields that the fitted device lacks hold their zero value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ControllerPort {
    kind: ControllerKind,
    stick: Joystick,
    paddles: [Paddle; 2],
    gun: Xg1Levels,
}

pod_struct!(ControllerPort {
    1 => kind: ControllerKind,
    2 => stick: Joystick,
    3 => paddles: [Paddle; 2],
    4 => gun: Xg1Levels,
});

const NO_PADDLE: Paddle = Paddle {
    position: 0,
    pressed: false,
};

impl ControllerPort {
    /// A jack with nothing plugged in.
    pub const EMPTY: Self = Self {
        kind: ControllerKind::Empty,
        stick: Joystick::RELEASED,
        paddles: [NO_PADDLE; 2],
        gun: Xg1Levels::RELEASED,
    };

    /// A newly plugged device, with every contact open.
    #[must_use]
    pub const fn fitted(kind: ControllerKind) -> Self {
        let mut port = Self::EMPTY;
        port.kind = kind;
        if matches!(kind, ControllerKind::Paddles) {
            port.paddles = [Paddle {
                position: 128,
                pressed: false,
            }; 2];
        }
        port
    }

    #[must_use]
    pub const fn kind(self) -> ControllerKind {
        self.kind
    }

    /// Where the fitted light gun points, if it sees the screen.
    #[must_use]
    pub const fn gun_aim(self) -> Option<[u8; 2]> {
        self.gun.aim()
    }

    /// The physical device that drives the jack's pins. A light gun comes
    /// with an idle sensor.
    #[must_use]
    pub const fn device(self) -> ControllerDevice {
        match self.kind {
            ControllerKind::Empty => ControllerDevice::Empty,
            ControllerKind::Joystick => ControllerDevice::Joystick(self.stick),
            ControllerKind::Paddles => ControllerDevice::Paddles(self.paddles),
            ControllerKind::LightGun => ControllerDevice::Xg1(Xg1 {
                levels: self.gun,
                sensor: Xg1Sensor::IDLE,
            }),
        }
    }

    /// Take a change. New levels reach only the kind of device they name.
    pub fn apply(&mut self, change: ControllerChange) {
        if change.swap || change.port.kind == self.kind {
            *self = change.port;
        }
    }

    /// Refuse levels that the fitted device cannot hold.
    ///
    /// # Errors
    ///
    /// Refuses held levels of a device other than the fitted one.
    pub fn validate(self) -> Result<(), StateError> {
        let stick_clear = self.stick == Self::EMPTY.stick;
        let paddles_clear = self.paddles == Self::EMPTY.paddles;
        let gun_clear = self.gun == Self::EMPTY.gun;
        let canonical = self.stick.directions < 16
            && self.gun.valid()
            && match self.kind {
                ControllerKind::Empty => stick_clear && paddles_clear && gun_clear,
                ControllerKind::Joystick => paddles_clear && gun_clear,
                ControllerKind::Paddles => stick_clear && gun_clear,
                ControllerKind::LightGun => stick_clear && paddles_clear,
            };
        if canonical {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

/// One change at a jack: a device swap, or new levels of the fitted device.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ControllerChange {
    swap: bool,
    port: ControllerPort,
}

pod_struct!(ControllerChange {
    1 => swap: bool,
    2 => port: ControllerPort,
});

impl ControllerChange {
    /// No change. Fills unused saved queue slots.
    pub const NONE: Self = Self {
        swap: false,
        port: ControllerPort::EMPTY,
    };

    /// Unplug the present device and fit a released one of `kind`.
    #[must_use]
    pub const fn attach(kind: ControllerKind) -> Self {
        Self {
            swap: true,
            port: ControllerPort::fitted(kind),
        }
    }

    /// Set the contacts of the fitted joystick.
    #[must_use]
    pub const fn joystick(stick: Joystick) -> Self {
        let mut port = ControllerPort::fitted(ControllerKind::Joystick);
        port.stick = stick;
        Self { swap: false, port }
    }

    /// Set the positions and buttons of the fitted paddle pair.
    #[must_use]
    pub const fn paddles(paddles: [Paddle; 2]) -> Self {
        let mut port = ControllerPort::fitted(ControllerKind::Paddles);
        port.paddles = paddles;
        Self { swap: false, port }
    }

    /// Set the aim and trigger of the fitted light gun.
    #[must_use]
    pub const fn light_gun(levels: Xg1Levels) -> Self {
        let mut port = ControllerPort::fitted(ControllerKind::LightGun);
        port.gun = levels;
        Self { swap: false, port }
    }

    /// Whether this change replaces the device.
    #[must_use]
    pub const fn swaps(self) -> bool {
        self.swap
    }

    /// Refuse a change that no constructor can build.
    ///
    /// # Errors
    ///
    /// Refuses noncanonical levels, a swap that holds contacts, or new levels
    /// for an empty jack.
    pub fn validate(self) -> Result<(), StateError> {
        self.port.validate()?;
        let buildable = if self.swap {
            self.port == ControllerPort::fitted(self.port.kind)
        } else {
            self.port.kind != ControllerKind::Empty
        };
        if buildable {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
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

    fn held_stick() -> Joystick {
        let mut stick = Joystick::default();
        stick.set_direction(Direction::Up, true);
        stick.set_direction(Direction::Left, true);
        stick.set_trigger(true);
        stick
    }

    #[test]
    fn a_swap_releases_held_contacts_and_levels_need_their_device() {
        let pair = [Paddle {
            position: 9,
            pressed: true,
        }; 2];
        let mut port = ControllerPort::EMPTY;
        port.apply(ControllerChange::joystick(held_stick()));
        assert_eq!(port, ControllerPort::EMPTY);

        port.apply(ControllerChange::attach(ControllerKind::Joystick));
        port.apply(ControllerChange::paddles(pair));
        assert_eq!(port.device().direction_levels(), 0b1111);
        port.apply(ControllerChange::joystick(held_stick()));
        assert_eq!(port.device().direction_levels(), 0b1010);
        assert!(!port.device().trigger_level());

        for (kind, levels) in [
            (ControllerKind::Empty, 0b1111),
            (ControllerKind::Joystick, 0b1111),
            (ControllerKind::Paddles, 0b1111),
            (ControllerKind::LightGun, 0b1110), // Its trigger opens when pulled.
        ] {
            let mut swapped = port;
            swapped.apply(ControllerChange::attach(kind));
            assert_eq!(swapped, ControllerPort::fitted(kind));
            assert_eq!(swapped.device().direction_levels(), levels);
            assert!(swapped.device().trigger_level());
        }

        port.apply(ControllerChange::attach(ControllerKind::Paddles));
        assert_eq!(
            port.device().pot_drives(),
            [PotDrive::Position(115 << 16); 2]
        );
        port.apply(ControllerChange::joystick(held_stick()));
        port.apply(ControllerChange::paddles(pair));
        assert_eq!(port.device().direction_levels(), 0b0011);
        port.apply(ControllerChange::attach(ControllerKind::Empty));
        assert_eq!(port.device().direction_levels(), 0b1111);
        assert_eq!(port.device().pot_drives(), [PotDrive::Open; 2]);
    }

    #[test]
    fn saved_levels_of_an_unfitted_device_are_refused() {
        let joystick = ControllerChange::joystick(held_stick()).port;
        let paddles = ControllerPort::fitted(ControllerKind::Paddles);
        let aimed = Xg1Levels::new(Some([128, 128]), true).unwrap();
        let gun = ControllerChange::light_gun(aimed).port;
        for good in [ControllerPort::EMPTY, joystick, paddles, gun] {
            assert!(good.validate().is_ok());
        }
        let mut hostile = [ControllerPort::EMPTY; 6];
        hostile[0].stick = held_stick();
        hostile[1].paddles = paddles.paddles;
        hostile[2] = joystick;
        hostile[2].paddles = paddles.paddles;
        hostile[3] = paddles;
        hostile[3].stick = held_stick();
        hostile[4].gun = aimed;
        hostile[5] = gun;
        hostile[5].stick = held_stick();
        for port in hostile {
            assert!(port.validate().is_err(), "{port:?}");
        }

        for good in [
            ControllerChange::NONE.port,
            ControllerPort::fitted(ControllerKind::Joystick),
        ] {
            assert!(
                ControllerChange {
                    swap: true,
                    port: good
                }
                .validate()
                .is_ok()
            );
        }
        for bad in [
            ControllerChange {
                swap: true,
                port: joystick,
            },
            ControllerChange::NONE,
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
    }
}
