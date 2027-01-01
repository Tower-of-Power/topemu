// SPDX-License-Identifier: MPL-2.0
//! What each Atari 5200 controller has, as data, and its two events
//! (ADR-0065 §13, step 10; ADR-0067, step 13).
//!
//! | Unit | Contacts | Axes |
//! | --- | --- | --- |
//! | CX52, Wico Command Control | lower fire (bit 0), upper fire (8) | stick across (0) and down (1), 0 to 255, 128 at rest |
//! | Masterplay Interface | the same, and the joystick's directions (4 to 7) | |
//! | CX53 Trak-Ball | the same two buttons | ball across (0) and down (1) |
//!
//! Every unit has the keypad of [`A5200_KEYPAD`]. `Device` leaves the keys
//! alone and `Keys` the rest. The older `Atari5200` event sets both, and
//! `Trackball` the ball and its buttons; they stay as they were.
//!
//! The ball's motion holds a voltage on the pot lines until the next report. A
//! `Device` sample says how far the ball went in one field, so its motion ends
//! with the field: the end is queued in the machine together with the start.
//!
//! # Known unknowns
//!
//! - U-1949: how far the real ball drives its lines.

use alloc::{string::String, vec::Vec};

use top_core::a5200::{Controller, Device, Input, prelude::*};
use top_host_api::{
    ControlError, DeviceControls, DeviceInput, DeviceKeys, DevicePath, EventError, KeySet,
    PortDevice, PortSet, Time,
    a5200::digital_axis,
    controls::{Axis, ControlKind, ControlSpec, Hint, Rest, admit_device},
    keys::admit_keys,
};

use super::{A5200_KEYPAD, A5200Session, input_error};

/// Action bits, which are also the joypad ids of the default buttons.
mod bit {
    pub const LOWER: u8 = 0;
    pub const UP: u8 = 4;
    pub const DOWN: u8 = 5;
    pub const LEFT: u8 = 6;
    pub const RIGHT: u8 = 7;
    pub const UPPER: u8 = 8;
}

/// The most motion that moves the ramp either way.
const MOST_MOTION: i32 = 75;
/// Motion of one turn of the ball: a host stick at its end gives
/// [`MOST_MOTION`] in each field. A round trip of a real ball is not known.
const BALL_PER_TURN: u16 = 2250;

const fn contact(key: &'static str, label: &'static str, bit: u8) -> ControlSpec {
    ControlSpec {
        key,
        label,
        kind: ControlKind::Action {
            bit,
            latching: false,
        },
        hint: Hint::Pad(bit),
    }
}

const fn stick(key: &'static str, label: &'static str, slot: u8, axis: Axis) -> ControlSpec {
    ControlSpec {
        key,
        label,
        kind: ControlKind::Absolute {
            slot,
            low: 0,
            high: 255,
            rest: Rest::Springs(128),
            travel: None,
        },
        hint: Hint::Stick { index: 0, axis },
    }
}

const fn ball(key: &'static str, label: &'static str, slot: u8, axis: Axis) -> ControlSpec {
    ControlSpec {
        key,
        label,
        kind: ControlKind::Relative {
            slot,
            per_turn: BALL_PER_TURN,
        },
        hint: Hint::Stick { index: 0, axis },
    }
}

const LOWER: ControlSpec = contact("lower-fire", "Lower fire button", bit::LOWER);
const UPPER: ControlSpec = contact("upper-fire", "Upper fire button", bit::UPPER);

/// The CX52 and the Wico stick, which puts the same signals on the jack.
pub const A5200_STICK: DeviceControls = DeviceControls {
    key: "a5200-stick",
    controls: &[
        stick("stick-x", "Stick, left and right", 0, Axis::X),
        stick("stick-y", "Stick, up and down", 1, Axis::Y),
        LOWER,
        UPPER,
    ],
    motors: &[],
};

pub const A5200_MASTERPLAY: DeviceControls = DeviceControls {
    key: "a5200-masterplay",
    controls: &[
        contact("up", "Up", bit::UP),
        contact("down", "Down", bit::DOWN),
        contact("left", "Left", bit::LEFT),
        contact("right", "Right", bit::RIGHT),
        LOWER,
        UPPER,
    ],
    motors: &[],
};

pub const A5200_TRAKBALL: DeviceControls = DeviceControls {
    key: "a5200-trakball",
    controls: &[
        ball("ball-x", "Ball, left and right", 0, Axis::X),
        ball("ball-y", "Ball, up and down", 1, Axis::Y),
        LOWER,
        UPPER,
    ],
    motors: &[],
};

const fn declared(device: Device) -> Option<&'static DeviceControls> {
    match device {
        Device::Disconnected => None,
        Device::Cx52 | Device::Wico => Some(&A5200_STICK),
        Device::Trackball => Some(&A5200_TRAKBALL),
        Device::Masterplay => Some(&A5200_MASTERPLAY),
    }
}

/// The units that a jack takes, with the codes of [`Device`].
pub(super) fn units() -> Vec<PortDevice> {
    [
        (Device::Cx52, "CX52 Controller"),
        (Device::Trackball, "CX53 Trak-Ball"),
        (Device::Wico, "Wico Command Control"),
        (Device::Masterplay, "Masterplay Interface"),
        (Device::Disconnected, "Disconnected"),
    ]
    .map(|(device, label)| PortDevice {
        id: device as u32,
        label: String::from(label),
    })
    .into()
}

/// The jack at a path. Nothing sits behind a controller.
fn jack(path: DevicePath) -> Option<u8> {
    u8::try_from(path.port)
        .ok()
        .filter(|&port| port < 4 && path.sockets == [0; 3])
}

fn byte(value: i32) -> u8 {
    u8::try_from(value.clamp(0, 255)).unwrap_or_default()
}

fn motion(counts: i32) -> i16 {
    i16::try_from(counts.clamp(-MOST_MOTION, MOST_MOTION)).unwrap_or_default()
}

impl A5200Session {
    /// The levels of a jack at the cut, with the events that wait for it.
    fn levels(&self, port: u8) -> Controller {
        self.system.a5200_controller(port)
    }

    pub(super) fn device_event(
        &mut self,
        at: Option<Time>,
        path: DevicePath,
        input: &DeviceInput,
    ) -> Result<(), EventError> {
        let cut = self.cut();
        admit_device(&*self, cut, at, path, input)?;
        let port = jack(path).ok_or(EventError::Unsupported)?;
        let on = |bit: u8| input.actions & (1 << bit) != 0;
        let mut levels = self.levels(port);
        levels.lower_fire = on(bit::LOWER);
        levels.upper_fire = on(bit::UPPER);
        match self.system.a5200_device(port) {
            Device::Cx52 | Device::Wico => {
                levels.axes = [byte(input.axes[0]), byte(input.axes[1])];
            }
            Device::Masterplay => {
                levels.axes = [
                    digital_axis(on(bit::LEFT), on(bit::RIGHT)),
                    digital_axis(on(bit::UP), on(bit::DOWN)),
                ];
            }
            Device::Trackball => {
                let delta = [motion(input.axes[0]), motion(input.axes[1])];
                if delta != [0; 2] {
                    return self.roll(cut, port, delta, [levels.lower_fire, levels.upper_fire]);
                }
            }
            Device::Disconnected => {}
        }
        self.submit(cut, Input::Controller(levels))
    }

    /// Hold exactly these keys.
    pub(super) fn keys_event(
        &mut self,
        at: Option<Time>,
        path: DevicePath,
        down: KeySet,
    ) -> Result<(), EventError> {
        let cut = self.cut();
        admit_keys(&*self, cut, at, path, &down)?;
        let port = jack(path).ok_or(EventError::Unsupported)?;
        let mut levels = self.levels(port);
        levels.keys = down
            .0
            .first()
            .and_then(|&keys| u16::try_from(keys).ok())
            .ok_or(EventError::Refused)?;
        self.submit(cut, Input::Controller(levels))
    }

    /// Roll the ball for the field that starts at the cut. After `Full` the
    /// host sends the sample again, and the same start changes nothing.
    fn roll(
        &mut self,
        cut: Time,
        port: u8,
        delta: [i16; 2],
        fire: [bool; 2],
    ) -> Result<(), EventError> {
        let end = self
            .system
            .a5200_predict_field()
            .ok_or(EventError::Unsupported)?
            .target;
        self.system
            .a5200_trackball_report(cut, port, delta, fire)
            .map_err(|error| input_error(cut, cut, error))?;
        if cut.edge == 0 {
            self.integrity_gate.invalidate_cold_boot();
        }
        let delta = [0; 2];
        self.submit(end, Input::Trackball { port, delta })
    }
}

impl PortSet for A5200Session {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port < 4 { &self.staging.units } else { &[] }
    }

    fn device(&self, port: u32) -> Option<u32> {
        let port = jack(DevicePath::port(port))?;
        Some(self.system.a5200_device(port) as u32)
    }

    /// The jacks are fixed at cold entry.
    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.device(port) == Some(device) {
            Ok(())
        } else {
            Err(ControlError::Refused)
        }
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        declared(self.system.a5200_device(jack(path)?))
    }

    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        let port = jack(path)?;
        let device = self.system.a5200_device(port);
        declared(device)?;
        let Controller {
            axes: [x, y],
            lower_fire,
            upper_fire,
            ..
        } = self.levels(port);
        let mut state = DeviceInput::default();
        let mut close = |on: bool, bit: u8| state.actions |= u32::from(on) << bit;
        close(lower_fire, bit::LOWER);
        close(upper_fire, bit::UPPER);
        match device {
            Device::Masterplay => {
                close(y == 0, bit::UP);
                close(y == 255, bit::DOWN);
                close(x == 0, bit::LEFT);
                close(x == 255, bit::RIGHT);
            }
            Device::Cx52 | Device::Wico => {
                state.axes[0] = x.into();
                state.axes[1] = y.into();
            }
            Device::Trackball | Device::Disconnected => {}
        }
        Some(state)
    }

    fn keys(&self, path: DevicePath) -> Option<&'static DeviceKeys> {
        self.controls(path).map(|_| &A5200_KEYPAD)
    }

    fn key_state(&self, path: DevicePath) -> Option<KeySet> {
        self.keys(path)?;
        let mut keys = KeySet::EMPTY;
        keys.0[0] = self.levels(jack(path)?).keys.into();
        Some(keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_unit_of_the_5200_is_declared_soundly() {
        for unit in [&A5200_STICK, &A5200_MASTERPLAY, &A5200_TRAKBALL] {
            assert_eq!(unit.validate(), Ok(()), "{}", unit.key);
        }
        assert_eq!(units().len(), 5);
    }
}
