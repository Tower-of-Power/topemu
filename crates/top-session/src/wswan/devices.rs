// SPDX-License-Identifier: MPL-2.0
//! The two devices of ADR-0051 §8. Rotation belongs to the host.

use top_core::wswan::{Button, Held};
use top_host_api::{
    ControlError, DeviceControls, DeviceInput, DevicePath, PortDevice, PortSet,
    controls::{ControlKind, ControlSpec, Direction, Hint},
    wswan::Orientation,
};

use super::WswanSession;

pub const KEYS_ID: u32 = 1;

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

const KEYS: [(u8, Button); 11] = [
    (4, Button::X1),
    (5, Button::X3),
    (6, Button::X4),
    (7, Button::X2),
    (16, Button::Y1),
    (17, Button::Y3),
    (18, Button::Y4),
    (19, Button::Y2),
    (8, Button::A),
    (0, Button::B),
    (3, Button::Start),
];

const fn keys(orientation: Orientation) -> [ControlSpec; 11] {
    let mut keys = [
        action("x1", "X1", 4, Hint::Pad(4)),
        action("x3", "X3", 5, Hint::Pad(5)),
        action("x4", "X4", 6, Hint::Pad(6)),
        action("x2", "X2", 7, Hint::Pad(7)),
        action("y1", "Y1", 16, Hint::SecondPad(Direction::Up)),
        action("y3", "Y3", 17, Hint::SecondPad(Direction::Down)),
        action("y4", "Y4", 18, Hint::SecondPad(Direction::Left)),
        action("y2", "Y2", 19, Hint::SecondPad(Direction::Right)),
        action("a", "A", 8, Hint::Pad(8)),
        action("b", "B", 0, Hint::Pad(0)),
        action("start", "Start", 3, Hint::Pad(3)),
    ];
    if matches!(orientation, Orientation::Vertical) {
        // After a left turn, 1 points left and 2 points up. Y is under
        // the left thumb and X under the right. Explicit bindings stay
        // with the printed keys in both grips.
        keys[0].hint = Hint::SecondPad(Direction::Left);
        keys[1].hint = Hint::SecondPad(Direction::Right);
        keys[2].hint = Hint::SecondPad(Direction::Down);
        keys[3].hint = Hint::SecondPad(Direction::Up);
        keys[4].hint = Hint::Pad(6);
        keys[5].hint = Hint::Pad(7);
        keys[6].hint = Hint::Pad(5);
        keys[7].hint = Hint::Pad(4);
    }
    keys
}

pub static PAD: DeviceControls = DeviceControls {
    key: "wswan-keys",
    controls: &keys(Orientation::Horizontal),
    motors: &[],
};

pub static VERTICAL: DeviceControls = DeviceControls {
    controls: &keys(Orientation::Vertical),
    ..PAD
};

pub static CONSOLE: DeviceControls = DeviceControls {
    key: "wswan-console",
    controls: &[action("sound", "Sound", 0, Hint::None)],
    motors: &[],
};

pub(super) fn held(actions: u32) -> Held {
    let mut keys = Held::default();
    for (bit, button) in KEYS {
        keys.set(button, actions & (1 << bit) != 0);
    }
    keys
}

impl PortSet for WswanSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port == 0 { &self.ports } else { &[] }
    }

    fn device(&self, port: u32) -> Option<u32> {
        (port == 0).then_some(KEYS_ID)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.device(port) == Some(device) {
            Ok(())
        } else {
            Err(ControlError::Unsupported)
        }
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        if path == DevicePath::CONSOLE {
            Some(&CONSOLE)
        } else {
            (path == DevicePath::port(0)).then_some(&PAD)
        }
    }

    fn binding_controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        if path == DevicePath::port(0) && self.orientation() == Orientation::Vertical {
            Some(&VERTICAL)
        } else {
            self.controls(path)
        }
    }

    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        self.controls(path)?;
        let actions = if path == DevicePath::CONSOLE {
            u32::from(self.sound_down)
        } else {
            let held = self.system.machine().board.held;
            KEYS.iter()
                .filter(|(_, key)| held.is_down(*key))
                .fold(0, |bits, (bit, _)| bits | 1 << bit)
        };
        Some(DeviceInput {
            actions,
            ..DeviceInput::default()
        })
    }
}
