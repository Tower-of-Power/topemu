// SPDX-License-Identifier: MPL-2.0
//! `AppleJack` controls (ADR-0065). Buttons use the host pad numbering.
//! Motion is relative, in the trackball's own counts. The machine retains
//! the levels and unreported motion. Attachment is a launch choice.

use alloc::{vec, vec::Vec};

use top_core::pippin::{
    PippinExt,
    applejack::{COUNTS_PER_INCH, Input, Unit, switch},
};
use top_host_api::{
    ControlError, DeviceControls, DeviceInput, DevicePath, EventError, PortDevice, PortSet, Time,
    controls::{Axis, ControlKind, ControlSpec, Hint, admit_device},
};

use super::PippinSession;

pub const APPLEJACK: u32 = 1;
pub const EMPTY: u32 = 0;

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

pub(super) fn devices() -> Vec<PortDevice> {
    vec![
        PortDevice {
            id: APPLEJACK,
            label: "AppleJack".into(),
        },
        PortDevice {
            id: EMPTY,
            label: "Nothing".into(),
        },
    ]
}

impl PippinSession {
    pub(super) fn device_event(
        &mut self,
        at: Option<Time>,
        path: DevicePath,
        input: &DeviceInput,
    ) -> Result<(), EventError> {
        admit_device(self, self.cut(), at, path, input)?;
        let mut switches = 0;
        for (bit, switch, _, _) in BUTTONS {
            if input.actions & (1 << bit) != 0 {
                switches |= switch;
            }
        }
        let [right, down, ..] = input.axes;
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
        })
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        let unit = match device {
            APPLEJACK => Unit::AppleJack,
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
        (path == DevicePath::port(path.port) && self.device(path.port) == Some(APPLEJACK))
            .then_some(&CONTROLS)
    }

    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        self.controls(path)?;
        let ports = self.system.machine().board().desktop().ports();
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
