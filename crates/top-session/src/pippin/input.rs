// SPDX-License-Identifier: MPL-2.0
//! ADB controls (ADR-0065 and ADR-0067). Buttons use the host pad numbering.
//! Motion is relative, in device counts. The machine retains
//! the levels and unreported motion. Attachment is a launch choice.

use alloc::{vec, vec::Vec};

use top_core::pippin::{
    PippinExt,
    applejack::{COUNTS_PER_INCH, Input, MOUSE_COUNTS_PER_INCH, Unit, switch},
};
use top_host_api::{
    ControlError, DeviceControls, DeviceInput, DeviceKeys, DevicePath, EventError, KeySet,
    PortDevice, PortSet, Time,
    controls::{Axis, ControlKind, ControlSpec, Hint, admit_device},
    keys::admit_keys,
};

use super::{KEYBOARD, PippinSession};

pub const APPLEJACK: u32 = 1;
pub const EMPTY: u32 = 0;
pub const ADB_KEYBOARD: u32 = 2;
pub const ADB_MOUSE: u32 = 3;

/// Host action bit, corresponding switch, stable key, English label.
const BUTTONS: [(u8, u32, &str, &str); 13] = [
    (0, switch::RED, "red", "Red"),
    (1, switch::YELLOW, "yellow", "Yellow"),
    (2, switch::SQUARE, "square", "Square"),
    (3, switch::CIRCLE, "circle", "Circle"),
    (4, switch::UP, "up", "Up"),
    (5, switch::DOWN, "down", "Down"),
    (6, switch::LEFT, "left", "Left"),
    (7, switch::RIGHT, "right", "Right"),
    (8, switch::GREEN, "green", "Green"),
    (9, switch::BLUE, "blue", "Blue"),
    (10, switch::LEFT_TRIGGER, "left-trigger", "Left trigger"),
    (11, switch::RIGHT_TRIGGER, "right-trigger", "Right trigger"),
    (16, switch::TRIANGLE, "triangle", "Triangle"),
];

const fn trackball(key: &'static str, label: &'static str, slot: u8, axis: Axis) -> ControlSpec {
    ControlSpec {
        key,
        label,
        kind: ControlKind::Relative {
            slot,
            per_turn: COUNTS_PER_INCH,
        },
        hint: Hint::Stick { index: 0, axis },
    }
}

const SPECS: [ControlSpec; BUTTONS.len() + 2] = {
    let x = trackball("ball-x", "Trackball left and right", 0, Axis::X);
    let mut specs = [x; BUTTONS.len() + 2];
    let mut i = 0;
    while i < BUTTONS.len() {
        let (bit, _, key, label) = BUTTONS[i];
        specs[i] = ControlSpec {
            key,
            label,
            kind: ControlKind::Action {
                bit,
                latching: false,
            },
            hint: if bit < 16 { Hint::Pad(bit) } else { Hint::None },
        };
        i += 1;
    }
    specs[i + 1] = trackball("ball-y", "Trackball up and down", 1, Axis::Y);
    specs
};

pub const CONTROLS: DeviceControls = DeviceControls {
    key: "applejack",
    controls: &SPECS,
    motors: &[],
};

pub const MOUSE: DeviceControls = DeviceControls {
    key: "adb-mouse",
    controls: &[
        ControlSpec {
            key: "button",
            label: "Button",
            kind: ControlKind::Action {
                bit: 0,
                latching: false,
            },
            hint: Hint::Pad(0),
        },
        ControlSpec {
            key: "x",
            label: "Left and right",
            kind: ControlKind::Relative {
                slot: 0,
                per_turn: MOUSE_COUNTS_PER_INCH,
            },
            hint: Hint::None,
        },
        ControlSpec {
            key: "y",
            label: "Up and down",
            kind: ControlKind::Relative {
                slot: 1,
                per_turn: MOUSE_COUNTS_PER_INCH,
            },
            hint: Hint::None,
        },
    ],
    motors: &[],
};

pub(super) fn devices() -> Vec<PortDevice> {
    vec![
        PortDevice {
            id: APPLEJACK,
            label: "AppleJack".into(),
        },
        PortDevice {
            id: ADB_KEYBOARD,
            label: "ADB keyboard".into(),
        },
        PortDevice {
            id: ADB_MOUSE,
            label: "ADB mouse".into(),
        },
        PortDevice {
            id: EMPTY,
            label: "Nothing".into(),
        },
    ]
}

impl PippinSession {
    pub(super) fn keys_event(
        &mut self,
        at: Option<Time>,
        path: DevicePath,
        down: KeySet,
    ) -> Result<(), EventError> {
        admit_keys(self, self.cut(), at, path, &down)?;
        let [low, high, ..] = down.0;
        self.system
            .pippin_keys(path.port as usize, [low, high])
            .map_err(|_| EventError::Refused)?
            .then_some(())
            .ok_or(EventError::Full)
    }

    pub(super) fn device_event(
        &mut self,
        at: Option<Time>,
        path: DevicePath,
        input: &DeviceInput,
    ) -> Result<(), EventError> {
        admit_device(self, self.cut(), at, path, input)?;
        let [right, down, ..] = input.axes;
        if self.device(path.port) == Some(ADB_MOUSE) {
            return self
                .system
                .pippin_mouse(path.port as usize, input.actions & 1 != 0, right, down)
                .map_err(|_| EventError::Refused)?
                .then_some(())
                .ok_or(EventError::Unsupported);
        }
        let mut switches = 0;
        for (bit, switch, _, _) in BUTTONS {
            if input.actions & (1 << bit) != 0 {
                switches |= switch;
            }
        }
        let sample = Input {
            switches,
            right,
            down,
        };
        self.system
            .pippin_input(path.port as usize, sample)
            .map_err(|_| EventError::Refused)?
            .then_some(())
            .ok_or(EventError::Unsupported)
    }
}

impl PortSet for PippinSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port < 2 { &self.devices } else { &[] }
    }

    fn device(&self, port: u32) -> Option<u32> {
        let ports = self.system.machine().board().desktop().ports();
        Some(match ports.unit(port as usize)? {
            Unit::Empty => EMPTY,
            Unit::AppleJack => APPLEJACK,
            Unit::Mouse => ADB_MOUSE,
            Unit::Keyboard => ADB_KEYBOARD,
        })
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        let unit = match device {
            APPLEJACK => Unit::AppleJack,
            ADB_MOUSE => Unit::Mouse,
            ADB_KEYBOARD => Unit::Keyboard,
            EMPTY => Unit::Empty,
            _ => return Err(ControlError::Invalid),
        };
        if self.device(port) == Some(device) {
            return Ok(());
        }
        if port >= 2 {
            return Err(ControlError::Invalid);
        }
        if self.cut().edge != 0 {
            return Err(ControlError::Refused);
        }
        self.system
            .pippin_plug(port as usize, unit)
            .map_err(|_| ControlError::Refused)?;
        Ok(())
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        if path != DevicePath::port(path.port) {
            return None;
        }
        match self.device(path.port)? {
            APPLEJACK => Some(&CONTROLS),
            ADB_MOUSE => Some(&MOUSE),
            _ => None,
        }
    }

    fn keys(&self, path: DevicePath) -> Option<&'static DeviceKeys> {
        (path == DevicePath::port(path.port) && self.device(path.port) == Some(ADB_KEYBOARD))
            .then_some(&KEYBOARD)
    }

    fn key_state(&self, path: DevicePath) -> Option<KeySet> {
        self.keys(path)?;
        let ports = self.system.machine().board().desktop().ports();
        let [low, high] = ports.keys(path.port as usize)?;
        Some(KeySet([low, high, 0, 0]))
    }

    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        self.controls(path)?;
        let ports = self.system.machine().board().desktop().ports();
        if let Some(pressed) = ports.mouse_button(path.port as usize) {
            return Some(DeviceInput {
                actions: u32::from(pressed),
                ..DeviceInput::default()
            });
        }
        let held = ports.switches(path.port as usize)?;
        let mut input = DeviceInput::default();
        for (bit, switch, _, _) in BUTTONS {
            if held & switch != 0 {
                input.actions |= 1 << bit;
            }
        }
        Some(input)
    }
}
