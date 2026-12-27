// SPDX-License-Identifier: MPL-2.0
//! Two pad sockets. The machine owns the units, held buttons and any mouse
//! motion the guest has yet to read, including across a state load.

use alloc::vec::Vec;

use top_core::marty::{Buttons, MartyExt, Mouse, Unit};
use top_host_api::{
    ControlError, DeviceControls, DeviceInput, DevicePath, EventError, PortDevice, PortSet, Time,
    controls::{Axis, ControlKind, ControlSpec, Hint, admit_device},
};

use super::MartySession;

pub const EMPTY: u32 = 0;
pub const PAD: u32 = 1;
pub const SIX_BUTTON: u32 = 2;
pub const MOUSE: u32 = 3;

const fn button(key: &'static str, label: &'static str, bit: u8) -> ControlSpec {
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

const fn motion(key: &'static str, label: &'static str, slot: u8, axis: Axis) -> ControlSpec {
    ControlSpec {
        key,
        label,
        kind: ControlKind::Relative {
            slot,
            per_turn: 200,
        },
        hint: Hint::Stick { index: 0, axis },
    }
}

const UP: ControlSpec = button("up", "Up", 4);
const DOWN: ControlSpec = button("down", "Down", 5);
const LEFT: ControlSpec = button("left", "Left", 6);
const RIGHT: ControlSpec = button("right", "Right", 7);
const A: ControlSpec = button("a", "A", 0);
const B: ControlSpec = button("b", "B", 8);
const RUN: ControlSpec = button("run", "Run", 3);
const SELECT: ControlSpec = button("select", "Select", 2);

pub const PAD_CONTROLS: DeviceControls = DeviceControls {
    key: "marty-pad",
    controls: &[
        UP,
        DOWN,
        LEFT,
        RIGHT,
        A,
        B,
        RUN,
        SELECT,
        button("zoom", "Zoom", 12),
    ],
    motors: &[],
};

pub const SIX_CONTROLS: DeviceControls = DeviceControls {
    key: "marty-six",
    controls: &[
        UP,
        DOWN,
        LEFT,
        RIGHT,
        A,
        B,
        RUN,
        SELECT,
        button("c", "C", 11),
        button("x", "X", 1),
        button("y", "Y", 9),
        button("z", "Z", 10),
    ],
    motors: &[],
};

pub const MOUSE_CONTROLS: DeviceControls = DeviceControls {
    key: "marty-mouse",
    controls: &[
        motion("move-x", "Move left and right", 0, Axis::X),
        motion("move-y", "Move up and down", 1, Axis::Y),
        button("left", "Left", 0),
        button("right", "Right", 8),
    ],
    motors: &[],
};

/// Action bits in the declarations above.
const BUTTONS: [Buttons; 13] = [
    Buttons::A,
    Buttons::X,
    Buttons::SELECT,
    Buttons::RUN,
    Buttons::UP,
    Buttons::DOWN,
    Buttons::LEFT,
    Buttons::RIGHT,
    Buttons::B,
    Buttons::Y,
    Buttons::Z,
    Buttons::C,
    Buttons::ZOOM,
];

pub(super) fn devices() -> Vec<PortDevice> {
    [
        (EMPTY, "Empty"),
        (PAD, "Marty pad"),
        (SIX_BUTTON, "Six-button pad"),
        (MOUSE, "Mouse"),
    ]
    .into_iter()
    .map(|(id, label)| PortDevice {
        id,
        label: label.into(),
    })
    .collect()
}

fn port(path: DevicePath) -> Option<u32> {
    (0..2).find(|&index| path == DevicePath::port(index))
}

impl MartySession {
    pub(super) fn device_event(
        &mut self,
        at: Option<Time>,
        path: DevicePath,
        input: &DeviceInput,
    ) -> Result<(), EventError> {
        admit_device(self, self.cut(), at, path, input)?;
        let port = port(path).ok_or(EventError::Unsupported)?;
        let mut buttons = Buttons::NONE;
        for (bit, button) in BUTTONS.into_iter().enumerate() {
            if input.actions & (1 << bit) != 0 {
                buttons = buttons.with(button);
            }
        }
        self.system
            .marty_change_unit(port as usize, |unit| match unit {
                Unit::Empty => {}
                Unit::Console(held) | Unit::SixButton(held) => *held = buttons,
                Unit::Mouse(mouse) => {
                    mouse.buttons = buttons;
                    mouse.move_by(input.axes[0], input.axes[1]);
                }
            })
            .map_err(|_| EventError::Refused)
    }

    pub(super) fn apply_port_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        let current = self.device(port).ok_or(ControlError::Invalid)?;
        if device == current {
            return Ok(());
        }
        let next = match device {
            EMPTY => Unit::Empty,
            PAD => Unit::Console(Buttons::NONE),
            SIX_BUTTON => Unit::SixButton(Buttons::NONE),
            MOUSE => Unit::Mouse(Mouse::IDLE),
            _ => return Err(ControlError::Invalid),
        };
        self.system
            .marty_change_unit(port as usize, |unit| *unit = next)
            .map_err(|_| ControlError::Refused)
    }
}

impl PortSet for MartySession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port < 2 { &self.devices } else { &[] }
    }

    fn device(&self, port: u32) -> Option<u32> {
        Some(match self.system.machine().units().get(port as usize)? {
            Unit::Empty => EMPTY,
            Unit::Console(_) => PAD,
            Unit::SixButton(_) => SIX_BUTTON,
            Unit::Mouse(_) => MOUSE,
        })
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        crate::verify::check_live_port(self.gate.active_claim())?;
        self.apply_port_device(port, device)
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        match self.device(port(path)?)? {
            PAD => Some(&PAD_CONTROLS),
            SIX_BUTTON => Some(&SIX_CONTROLS),
            MOUSE => Some(&MOUSE_CONTROLS),
            _ => None,
        }
    }

    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        let held = match self.system.machine().units()[port(path)? as usize] {
            Unit::Empty => return None,
            Unit::Console(held) | Unit::SixButton(held) => held,
            Unit::Mouse(mouse) => mouse.buttons,
        };
        let mut input = DeviceInput::default();
        for (bit, button) in BUTTONS.into_iter().enumerate() {
            input.actions |= u32::from(held.any(button)) << bit;
        }
        Some(input)
    }
}
