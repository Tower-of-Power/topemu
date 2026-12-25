// SPDX-License-Identifier: MPL-2.0
//! Host events to the two pointing devices.
//!
//! Every CD-i pointing device sends the player the same: how far it moved and
//! which of its two buttons are down. The one declared device [`POINTER`]
//! therefore stands for a mouse, a trackball, a thumbstick and a pad. It takes
//! `Device`; `Pad` is refused (ADR-0065).
//!
//! | Event | Pointing device |
//! | --- | --- |
//! | `Device` axes 0 and 1 | movement since the last event, right and down |
//! | `Device` bits 0 and 8 | button 1 and button 2 |
//!
//! The machine holds the buttons, so `device_state` answers after a load.
//! Movement that the player has not looked at yet is a part of the state.
//! Whether a socket has a device is chosen at launch.

use alloc::vec::Vec;

use top_core::cdi::{CdiExt, PointerPort};
use top_host_api::{
    ControlError, DeviceControls, DeviceInput, DevicePath, EventError, PortDevice, PortSet, Time,
    controls::{Axis, ControlKind, ControlSpec, Hint, admit_device},
};

use super::CdiSession;

/// A pointing device in a socket.
pub const CDI_POINTER: u32 = 1;

/// Counts of an inch of a mouse. A choice: the pointer crosses the 768
/// positions of the picture in about four inches.
const PER_INCH: u16 = 200;

const BUTTONS: [u8; 2] = [0, 8];

const fn motion(key: &'static str, label: &'static str, slot: u8, axis: Axis) -> ControlSpec {
    ControlSpec {
        key,
        label,
        kind: ControlKind::Relative {
            slot,
            per_turn: PER_INCH,
        },
        hint: Hint::Stick { index: 0, axis },
    }
}

/// The bit is the pad button of the same place.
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

/// The movement and the two buttons.
pub const POINTER: DeviceControls = DeviceControls {
    key: "cdi-pointer",
    controls: &[
        motion("move-x", "Move left and right", 0, Axis::X),
        motion("move-y", "Move up and down", 1, Axis::Y),
        button("button-1", "Button 1", BUTTONS[0]),
        button("button-2", "Button 2", BUTTONS[1]),
    ],
    motors: &[],
};

pub(super) fn devices() -> Vec<PortDevice> {
    [PortDevice {
        id: CDI_POINTER,
        label: "Pointing device".into(),
    }]
    .into()
}

const fn socket(port: u32) -> Option<PointerPort> {
    match port {
        0 => Some(PointerPort::One),
        1 => Some(PointerPort::Two),
        _ => None,
    }
}

fn counts(motion: i32) -> i16 {
    i16::try_from(motion.clamp(i16::MIN.into(), i16::MAX.into())).unwrap_or_default()
}

impl CdiSession {
    pub(super) fn device_event(
        &mut self,
        at: Option<Time>,
        path: DevicePath,
        input: &DeviceInput,
    ) -> Result<(), EventError> {
        admit_device(self, self.cut(), at, path, input)?;
        let port = self.pointer_at(path).ok_or(EventError::Unsupported)?;
        let [x, y, ..] = input.axes;
        let buttons = BUTTONS.map(|bit| input.actions & (1 << bit) != 0);
        self.system
            .cdi_move_pointer(port, [counts(x), counts(y)], buttons)
            .map_err(|_| EventError::Refused)
    }

    /// The socket at a path, if it has a device.
    fn pointer_at(&self, path: DevicePath) -> Option<PointerPort> {
        let port = [0, 1]
            .into_iter()
            .find(|&port| path == DevicePath::port(port))?;
        self.plugged(port)
    }

    fn plugged(&self, port: u32) -> Option<PointerPort> {
        socket(port).filter(|&port| self.system.machine().board().pointer(port).connected)
    }
}

impl PortSet for CdiSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if self.plugged(port).is_some() {
            &self.devices
        } else {
            &[]
        }
    }

    fn device(&self, port: u32) -> Option<u32> {
        self.plugged(port).map(|_| CDI_POINTER)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if device == CDI_POINTER && self.plugged(port).is_some() {
            Ok(())
        } else {
            Err(ControlError::Invalid)
        }
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        self.pointer_at(path).map(|_| &POINTER)
    }

    /// The buttons that are down. Movement is not a level, so it is 0.
    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        let pointer = self
            .system
            .machine()
            .board()
            .pointer(self.pointer_at(path)?);
        let held = [pointer.button_1, pointer.button_2];
        Some(DeviceInput {
            actions: BUTTONS
                .iter()
                .zip(held)
                .fold(0, |all, (bit, held)| all | u32::from(held) << bit),
            ..DeviceInput::default()
        })
    }
}
