// SPDX-License-Identifier: MPL-2.0
//! Host events to the controllers, their paks and the reset button.
//!
//! Every place is a declared device and takes `Device`; `Pad` is refused
//! (ADR-0065). The machine holds the controls, so `device_state` answers after
//! a load.
//!
//! | Path | Device |
//! | --- | --- |
//! | ports 0 to 3 | nothing, or the controller |
//! | socket 1 of a port | the pak in the controller. Only a Rumble Pak has something to declare: its motor |
//! | console | the reset button |
//!
//! `Attach` changes a port or a connector while the machine runs. It does not
//! fit a Transfer Pak with a cartridge, which takes `Insert`, or plug a
//! Controller Pak in: that has data, and `Insert` for it waits until a
//! pak of this console is a unit with a tag (ADR-0070 §2.4). The option of the
//! port plugs in the pak of that port, as the setting of the game does.

use alloc::vec::Vec;

use top_core::n64::{CONNECTOR, N64Ext, button};
use top_host_api::{
    ControlError, DeviceControls, DeviceInput, DevicePath, EventError, Level, PortDevice, PortSet,
    RumbleMotor, Time,
    controls::{Axis, ControlKind, ControlSpec, Direction, Hint, Rest, admit_device},
};

use super::N64Session;

/// Controller ports.
pub const PORTS: u32 = 4;
/// An empty port.
pub const N64_NOTHING: u32 = 0;
/// The standard controller.
pub const N64_CONTROLLER: u32 = 1;

/// An empty connector.
pub const N64_NO_PAK: u32 = 0;
/// 32 KiB for saves.
pub const N64_CONTROLLER_PAK: u32 = 1;
/// A pak with a motor.
pub const N64_RUMBLE_PAK: u32 = 2;
/// A Transfer Pak with a Game Boy cartridge, fitted by `Insert`.
pub const N64_TRANSFER_PAK: u32 = 3;

/// A port with what the controller in it holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PortChoice {
    Nothing,
    Controller,
    ControllerPak,
    RumblePak,
}

/// How far a stick goes from the centre in each direction: two thirds of what
/// its byte can hold (`top_joybus::Controller`).
const STICK: i32 = 85;

const fn control(key: &'static str, label: &'static str, bit: u8, hint: Hint) -> ControlSpec {
    ControlSpec {
        key,
        label,
        kind: ControlKind::Action {
            bit,
            latching: false,
        },
        hint,
    }
}

/// The bit is the pad button of the same place.
const fn pad(key: &'static str, label: &'static str, bit: u8) -> ControlSpec {
    control(key, label, bit, Hint::Pad(bit))
}

const fn yellow(key: &'static str, label: &'static str, bit: u8, to: Direction) -> ControlSpec {
    control(key, label, bit, Hint::SecondPad(to))
}

const fn stick(key: &'static str, label: &'static str, axis: Axis) -> ControlSpec {
    // The device counts up as positive and the declaration starts at the top.
    let (slot, low) = match axis {
        Axis::X => (0, -STICK),
        Axis::Y => (1, STICK),
    };
    ControlSpec {
        key,
        label,
        kind: ControlKind::Absolute {
            slot,
            low,
            high: -low,
            rest: Rest::Springs(0),
            travel: None,
        },
        hint: Hint::Stick { index: 0, axis },
    }
}

/// The standard controller.
pub const CONTROLLER: DeviceControls = DeviceControls {
    key: "n64-controller",
    controls: &[
        stick("stick-x", "Stick, left and right", Axis::X),
        stick("stick-y", "Stick, up and down", Axis::Y),
        pad("a", "A", 0),
        pad("b", "B", 1),
        pad("z", "Z", 12),
        pad("start", "Start", 3),
        pad("l", "L", 10),
        pad("r", "R", 11),
        yellow("c-up", "C up", 16, Direction::Up),
        yellow("c-down", "C down", 17, Direction::Down),
        yellow("c-left", "C left", 18, Direction::Left),
        yellow("c-right", "C right", 19, Direction::Right),
        pad("up", "Control pad up", 4),
        pad("down", "Control pad down", 5),
        pad("left", "Control pad left", 6),
        pad("right", "Control pad right", 7),
    ],
    motors: &[],
};

/// The Rumble Pak. It has nothing to press.
pub const RUMBLE_PAK: DeviceControls = DeviceControls {
    key: "n64-rumble-pak",
    controls: &[],
    motors: &[RumbleMotor::Strong],
};

const RESET: u8 = 16;

/// The front of the console.
pub const CONSOLE: DeviceControls = DeviceControls {
    key: "n64-console",
    controls: &[control("reset", "Reset", RESET, Hint::None)],
    motors: &[],
};

/// Action bits of [`CONTROLLER`] and the controller's own bits.
const BUTTONS: [(u8, u16); 14] = [
    (0, button::A),
    (1, button::B),
    (12, button::Z),
    (3, button::START),
    (10, button::L),
    (11, button::R),
    (16, button::C_UP),
    (17, button::C_DOWN),
    (18, button::C_LEFT),
    (19, button::C_RIGHT),
    (4, button::D_UP),
    (5, button::D_DOWN),
    (6, button::D_LEFT),
    (7, button::D_RIGHT),
];

fn word(actions: u32) -> u16 {
    BUTTONS
        .iter()
        .filter(|(bit, _)| actions & (1 << bit) != 0)
        .fold(0, |word, (_, button)| word | button)
}

fn actions(word: u16) -> u32 {
    BUTTONS
        .iter()
        .filter(|(_, button)| word & button != 0)
        .fold(0, |actions, (bit, _)| actions | 1 << bit)
}

/// The connector of the controller in a port.
pub(super) const fn connector(port: u32) -> DevicePath {
    DevicePath {
        port,
        sockets: [CONNECTOR, 0, 0],
    }
}

pub(super) fn devices() -> Vec<PortDevice> {
    [
        PortDevice {
            id: N64_NOTHING,
            label: "Disconnected".into(),
        },
        PortDevice {
            id: N64_CONTROLLER,
            label: "Controller".into(),
        },
    ]
    .into()
}

/// What the connector of a controller takes.
pub(super) fn paks() -> Vec<PortDevice> {
    [
        (N64_NO_PAK, "Nothing"),
        (N64_CONTROLLER_PAK, "Controller Pak"),
        (N64_RUMBLE_PAK, "Rumble Pak"),
        (N64_TRANSFER_PAK, "Transfer Pak"),
    ]
    .map(|(id, label)| PortDevice {
        id,
        label: label.into(),
    })
    .into()
}

impl N64Session {
    pub(super) fn device_event(
        &mut self,
        at: Option<Time>,
        path: DevicePath,
        input: &DeviceInput,
    ) -> Result<(), EventError> {
        admit_device(self, self.cut(), at, path, input)?;
        let done = if path == DevicePath::CONSOLE {
            self.system.n64_set_reset(input.actions != 0)
        } else if path == DevicePath::port(path.port) {
            let [x, y, ..] = input.axes;
            // The declaration keeps both in the range of a byte.
            let stick = [x, y].map(|axis| i8::try_from(axis).unwrap_or(0));
            self.system
                .n64_set_controls(path, word(input.actions), stick)
        } else {
            Ok(())
        };
        done.map_err(|_| EventError::Refused)
    }

    /// Changes what is in a port or in the connector of its controller. What is
    /// there already stays.
    pub(super) fn attach(&mut self, path: DevicePath, device: u32) -> Result<(), EventError> {
        let port = path.port;
        if port >= PORTS {
            return Err(EventError::Unsupported);
        }
        let done = if path == DevicePath::port(port) {
            if !matches!(device, N64_NOTHING | N64_CONTROLLER) {
                return Err(EventError::Unsupported);
            }
            self.set_device(port, device)
        } else {
            self.socket_device(path).ok_or(EventError::Unsupported)?;
            let choice = match device {
                N64_NO_PAK => PortChoice::Controller,
                N64_RUMBLE_PAK => PortChoice::RumblePak,
                _ => return Err(EventError::Unsupported),
            };
            self.choose(port, choice)
        };
        done.map_err(|_| EventError::Refused)
    }

    /// The contents of the Controller Pak in a port, if there is one.
    #[must_use]
    pub fn controller_pak(&self, port: u32) -> Option<&[u8]> {
        self.system.machine().pak(connector(port))
    }

    /// Reads the motors at the cut. A program that wants a weaker motor
    /// switches it on and off from frame to frame, and the host does the same.
    pub(super) fn read_motors(&mut self) {
        self.levels.clear();
        let machine = self.system.machine();
        self.levels.extend((0..PORTS).filter_map(|port| {
            let on = machine.motor(connector(port))?;
            Some(Level::Rumble {
                at: connector(port),
                motor: RumbleMotor::Strong,
                strength: if on { u16::MAX } else { 0 },
            })
        }));
    }
}

impl PortSet for N64Session {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port < PORTS { &self.devices } else { &[] }
    }

    fn device(&self, port: u32) -> Option<u32> {
        let controller = self.system.machine().controller(DevicePath::port(port));
        (port < PORTS).then_some(match controller {
            Some(_) => N64_CONTROLLER,
            None => N64_NOTHING,
        })
    }

    /// The device that is there already stays, with its pak.
    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        let before = self.device(port).ok_or(ControlError::Invalid)?;
        if !matches!(device, N64_NOTHING | N64_CONTROLLER) {
            return Err(ControlError::Invalid);
        }
        if device != before {
            let had_card = self.controller_pak(port).is_some();
            self.collect_cards();
            self.remove_transfer(port)?;
            self.system
                .n64_set_controller(DevicePath::port(port), device == N64_CONTROLLER)
                .map_err(|_| ControlError::Invalid)?;
            if had_card {
                self.forget_rewind();
            }
            self.read_motors();
        }
        Ok(())
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        let machine = self.system.machine();
        if path == DevicePath::CONSOLE {
            machine.has_reset_button().then_some(&CONSOLE)
        } else if machine.controller(path).is_some() {
            Some(&CONTROLLER)
        } else {
            machine.motor(path).map(|_| &RUMBLE_PAK)
        }
    }

    fn socket_devices(&self, path: DevicePath) -> &[PortDevice] {
        let controller = self.device(path.port) == Some(N64_CONTROLLER);
        if controller && path == connector(path.port) {
            &self.paks
        } else {
            &[]
        }
    }

    fn socket_device(&self, path: DevicePath) -> Option<u32> {
        if path.port >= PORTS || path != connector(path.port) {
            return None;
        }
        if self.system.machine().has_transfer_pak(path) {
            return Some(N64_TRANSFER_PAK);
        }
        match self.choice(path.port) {
            PortChoice::Nothing => None,
            PortChoice::Controller => Some(N64_NO_PAK),
            PortChoice::ControllerPak => Some(N64_CONTROLLER_PAK),
            PortChoice::RumblePak => Some(N64_RUMBLE_PAK),
        }
    }

    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        self.controls(path)?;
        let machine = self.system.machine();
        let mut input = DeviceInput::default();
        if path == DevicePath::CONSOLE {
            input.actions = u32::from(machine.board().pif.button()) << RESET;
        } else if let Some(controller) = machine.controller(path) {
            input.actions = actions(controller.buttons);
            let [x, y] = [controller.stick_x, controller.stick_y]
                .map(|axis| i32::from(i8::from_ne_bytes([axis])));
            [input.axes[0], input.axes[1]] = [x, y];
        }
        Some(input)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_button_has_one_control() {
        for device in [CONTROLLER, RUMBLE_PAK, CONSOLE] {
            assert_eq!(device.validate(), Ok(()), "{}", device.key);
        }
        let mut all = 0;
        let bits = CONTROLLER
            .controls
            .iter()
            .filter_map(|control| match control.kind {
                ControlKind::Action { bit, .. } => Some(bit),
                _ => None,
            });
        for bit in bits {
            let word = word(1 << bit);
            assert_eq!(word.count_ones(), 1, "{bit}");
            assert_eq!(actions(word), 1 << bit, "{bit}");
            assert_eq!(all & word, 0, "{bit}");
            all |= word;
        }
        // The controller sets the reset bit by itself, and one bit is unused.
        assert_eq!(all, !(button::RESET | 1 << 6));
    }
}
