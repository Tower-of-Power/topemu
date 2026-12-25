// SPDX-License-Identifier: MPL-2.0
//! Host events to the switches of the console and its two hand controllers.
//!
//! Every switch belongs to a declared device ([`HAND`], [`CONSOLE`]) and
//! arrives as `Device`; `Pad` is refused (ADR-0065 §12). The machine holds the
//! switches, so `device_state` answers after a load.
//!
//! | Path | Device |
//! | --- | --- |
//! | port 0 | right hand controller |
//! | port 1 | left hand controller |
//! | console | the four buttons of the panel, and reset |
//!
//! A hand controller has eight switches: its grip moves in four directions,
//! turns both ways, and is pulled up or pushed down.

use alloc::vec::Vec;

use top_core::channelf::{ChannelFExt, Panel, button, switch};
use top_host_api::{
    ControlError, DeviceControls, DeviceInput, DevicePath, EventError, PortDevice, PortSet, Time,
    controls::{ControlKind, ControlSpec, Hint, admit_device},
};

use super::ChannelFSession;

/// The only unit: no other device was made for the controller ports.
pub const CHANNELF_HAND: u32 = 1;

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

/// A button that chooses and starts a game. The firmware asks for one at its
/// first prompt, and nearly every cartridge asks for a game number.
const fn starts(key: &'static str, label: &'static str, bit: u8) -> ControlSpec {
    control(key, label, bit, Hint::Starts(bit))
}

/// The switches of a hand controller.
pub const HAND: DeviceControls = DeviceControls {
    key: "channelf-hand",
    controls: &[
        pad("forward", "Forward", 4),
        pad("back", "Back", 5),
        pad("left", "Left", 6),
        pad("right", "Right", 7),
        control("twist-left", "Twist left", 16, Hint::Pad(10)),
        control("twist-right", "Twist right", 17, Hint::Pad(11)),
        control("pull", "Pull up", 18, Hint::Pad(8)),
        control("push", "Push down", 19, Hint::Pad(0)),
    ],
    motors: &[],
};

/// The buttons of the panel. The first player's pad reaches the four that
/// choose and start a game with buttons no hand controller uses.
pub const CONSOLE: DeviceControls = DeviceControls {
    key: "channelf-console",
    controls: &[
        starts("time", "Time (1)", 1),
        starts("mode", "Mode (2)", 9),
        starts("hold", "Hold (3)", 2),
        starts("start", "Start (4)", 3),
        control("reset", "Reset", 16, Hint::None),
    ],
    motors: &[],
};

/// Action bits of [`HAND`] and the switches they close.
const SWITCHES: [(u8, u8); 8] = [
    (4, switch::FORWARD),
    (5, switch::BACK),
    (6, switch::LEFT),
    (7, switch::RIGHT),
    (16, switch::TWIST_COUNTER_CLOCKWISE),
    (17, switch::TWIST_CLOCKWISE),
    (18, switch::PULL),
    (19, switch::PUSH),
];

/// Action bits of [`CONSOLE`] and the buttons they press.
const BUTTONS: [(u8, u8); 5] = [
    (1, button::TIME),
    (9, button::MODE),
    (2, button::HOLD),
    (3, button::START),
    (16, button::RESET),
];

fn closed(map: &[(u8, u8)], actions: u32) -> u8 {
    map.iter()
        .filter(|(bit, _)| actions & (1 << bit) != 0)
        .fold(0, |closed, (_, switch)| closed | switch)
}

fn sample(map: &[(u8, u8)], closed: u8) -> DeviceInput {
    DeviceInput {
        actions: map
            .iter()
            .filter(|(_, switch)| closed & switch != 0)
            .fold(0, |actions, (bit, _)| actions | 1 << bit),
        ..DeviceInput::default()
    }
}

/// A place with a declared device.
#[derive(Clone, Copy)]
enum Place {
    Right,
    Left,
    Console,
}

fn place(path: DevicePath) -> Option<Place> {
    [
        (DevicePath::port(0), Place::Right),
        (DevicePath::port(1), Place::Left),
        (DevicePath::CONSOLE, Place::Console),
    ]
    .into_iter()
    .find_map(|(at, place)| (at == path).then_some(place))
}

pub(super) fn devices() -> Vec<PortDevice> {
    [PortDevice {
        id: CHANNELF_HAND,
        label: "Hand Controller".into(),
    }]
    .into()
}

impl ChannelFSession {
    pub(super) fn device_event(
        &mut self,
        at: Option<Time>,
        path: DevicePath,
        input: &DeviceInput,
    ) -> Result<(), EventError> {
        admit_device(self, self.cut(), at, path, input)?;
        let mut panel: Panel = self.system.machine().panel();
        match place(path).ok_or(EventError::Unsupported)? {
            Place::Right => panel.right = closed(&SWITCHES, input.actions),
            Place::Left => panel.left = closed(&SWITCHES, input.actions),
            Place::Console => panel.buttons = closed(&BUTTONS, input.actions),
        }
        self.system
            .channelf_set_panel(panel)
            .map_err(|_| EventError::Refused)
    }
}

impl PortSet for ChannelFSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port < 2 { &self.devices } else { &[] }
    }

    fn device(&self, port: u32) -> Option<u32> {
        (port < 2).then_some(CHANNELF_HAND)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if port < 2 && device == CHANNELF_HAND {
            Ok(())
        } else {
            Err(ControlError::Invalid)
        }
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        place(path).map(|place| match place {
            Place::Right | Place::Left => &HAND,
            Place::Console => &CONSOLE,
        })
    }

    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        let panel = self.system.machine().panel();
        place(path).map(|place| match place {
            Place::Right => sample(&SWITCHES, panel.right),
            Place::Left => sample(&SWITCHES, panel.left),
            Place::Console => sample(&BUTTONS, panel.buttons),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_control_is_one_switch() {
        for (device, map, all) in [(HAND, &SWITCHES[..], 0xff), (CONSOLE, &BUTTONS[..], 0x1f)] {
            assert_eq!(device.validate(), Ok(()));
            assert_eq!(device.controls.len(), map.len());
            let mut seen = 0;
            for control in device.controls {
                let ControlKind::Action { bit, .. } = control.kind else {
                    panic!("{} is not a switch", control.key);
                };
                let switch = closed(map, 1 << bit);
                assert_eq!(switch.count_ones(), 1, "{}", control.key);
                assert_eq!(sample(map, switch).actions, 1 << bit, "{}", control.key);
                seen |= switch;
            }
            assert_eq!(seen, all, "{}", device.key);
        }
    }
}
