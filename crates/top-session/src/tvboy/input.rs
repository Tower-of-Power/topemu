// SPDX-License-Identifier: MPL-2.0
//! One integral stick and the separate Pause switch on the console.
//! Start and B share one contact. Pause is readable while the game runs.
//! See crates/top-tvboy/src/lib.rs:25–33,49–52 (single-source wiring).

use top_core::tvboy::{Button, TvBoyExt};
use top_host_api::{
    ControlError, DeviceControls, DeviceInput, DevicePath, EventError, PortDevice, PortSet, Time,
    controls::{ControlKind, ControlSpec, Hint, admit_device},
};

use super::TvBoySession;

pub const STICK_ID: u32 = 1;
pub const STICK_LABEL: &str = "TV Boy stick";

const CONTACTS: [(u8, Button); 6] = [
    (4, Button::Up),
    (5, Button::Down),
    (6, Button::Left),
    (7, Button::Right),
    (8, Button::A),
    (3, Button::StartB),
];
const PAUSE: [(u8, Button); 1] = [(2, Button::Pause)];

const fn action(key: &'static str, label: &'static str, bit: u8, hint: Hint) -> ControlSpec {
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

const fn stick(index: usize, key: &'static str, label: &'static str) -> ControlSpec {
    let bit = CONTACTS[index].0;
    action(key, label, bit, Hint::Pad(bit))
}

pub static STICK: DeviceControls = DeviceControls {
    key: "tvboy-stick",
    controls: &[
        stick(0, "up", "Up"),
        stick(1, "down", "Down"),
        stick(2, "left", "Left"),
        stick(3, "right", "Right"),
        stick(4, "a", "A"),
        action("start-b", "Start/B", CONTACTS[5].0, Hint::Starts(3)),
    ],
    motors: &[],
};

pub static PANEL: DeviceControls = DeviceControls {
    key: "tvboy-panel",
    controls: &[action("pause", "Pause", PAUSE[0].0, Hint::Pad(2))],
    motors: &[],
};

fn contacts(path: DevicePath) -> Option<&'static [(u8, Button)]> {
    if path == DevicePath::port(0) {
        Some(&CONTACTS)
    } else if path == DevicePath::CONSOLE {
        Some(&PAUSE)
    } else {
        None
    }
}

impl TvBoySession {
    pub(super) fn input(
        &mut self,
        at: Option<Time>,
        path: DevicePath,
        input: &DeviceInput,
    ) -> Result<(), EventError> {
        admit_device(self, self.cut(), at, path, input)?;
        let held = self.system.machine().board().inputs;
        for &(bit, button) in contacts(path).ok_or(EventError::Unsupported)? {
            let down = input.actions & (1 << bit) != 0;
            if held.pressed(button) != down {
                self.system
                    .tvboy_set_button(button, down)
                    .map_err(|_| EventError::Refused)?;
            }
        }
        Ok(())
    }
}

impl PortSet for TvBoySession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port == 0 { &self.devices } else { &[] }
    }

    fn device(&self, port: u32) -> Option<u32> {
        (port == 0).then_some(STICK_ID)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.device(port) == Some(device) {
            Ok(())
        } else {
            Err(ControlError::Invalid)
        }
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        if path == DevicePath::port(0) {
            Some(&STICK)
        } else {
            (path == DevicePath::CONSOLE).then_some(&PANEL)
        }
    }

    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        let held = self.system.machine().board().inputs;
        let mut sample = DeviceInput::default();
        for &(bit, button) in contacts(path)? {
            sample.actions |= u32::from(held.pressed(button)) << bit;
        }
        Some(sample)
    }
}
