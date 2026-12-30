// SPDX-License-Identifier: MPL-2.0
//! Host events to the pointing devices.
//!
//! A socket has one of three declared devices (ADR-0065). All of them refuse
//! `Pad`.
//!
//! | Device | Class on the line | Stands for |
//! | --- | --- | --- |
//! | [`POINTER`] | relative | a mouse, a trackball, a thumbstick, a pad |
//! | [`TABLET`] | absolute | a graphics tablet |
//! | [`SCREEN`] | absolute screen | a touch screen, a light pen, a light gun |
//!
//! | Event | [`POINTER`] | [`TABLET`] and [`SCREEN`] |
//! | --- | --- | --- |
//! | `Device` axes 0 and 1 | movement since the last event, right and down | refused |
//! | `Device` bit 0 | button 1 | refused |
//! | `Device` bit 8 | button 2 | button 2 |
//! | `Gun` position | unsupported | position, 0 to 1023 from the top left |
//! | `Gun` bit 0 | unsupported | button 1 |
//!
//! 1. **Surface.** The 1024 by 1024 counts of an absolute device lie over the
//!    whole picture. The host scales its pointer to them. The machine takes a
//!    larger count as 1023.
//! 2. **Off the surface.** The device keeps its last position and reports that
//!    the pen is up. Over the surface the pen counts as down with or without
//!    a button, because a device with its pen up is silent and the pointer on
//!    the picture would not follow (a choice, U-4661).
//! 3. **State.** The machine holds the position and the buttons, so
//!    `device_state` answers after a load. Movement that the player has not
//!    looked at yet is a part of the state.
//! 4. **Sockets.** Whether a socket has a device is chosen at launch. Which of
//!    the three it is can change at a cut, with `set_device` or `Attach`. The
//!    new device starts with no button down. The player hears of that with the
//!    first report of the new device; until then it keeps the last report of
//!    the old one (U-4661).

use alloc::vec::Vec;

use top_core::cdi::{ABSOLUTE_MAX, CdiExt, DeviceClass, Pointer, PointerPort};
use top_host_api::{
    ControlError, DeviceControls, DeviceInput, DevicePath, EventError, PointerInput, PortDevice,
    PortSet, Time,
    controls::{Axis, ControlKind, ControlSpec, Hint, PointerRole, Surface, admit_device},
};

use super::CdiSession;

/// A relative pointing device in a socket.
pub const CDI_POINTER: u32 = 1;
/// A graphics tablet in a socket.
pub const CDI_TABLET: u32 = 2;
/// A device that points at the screen in a socket.
pub const CDI_SCREEN: u32 = 3;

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

/// The position, with the first button in the same sample.
const POSITION: ControlSpec = ControlSpec {
    key: "position",
    label: "Position",
    kind: ControlKind::Pointer {
        index: 0,
        role: PointerRole::Position,
        surface: Surface::Own {
            width: ABSOLUTE_MAX + 1,
            height: ABSOLUTE_MAX + 1,
        },
    },
    hint: Hint::Pad(BUTTONS[0]),
};

const ABSOLUTE: &[ControlSpec] = &[POSITION, button("button-2", "Button 2", BUTTONS[1])];

const fn absolute(key: &'static str) -> DeviceControls {
    DeviceControls {
        key,
        controls: ABSOLUTE,
        motors: &[],
    }
}

/// A position on a tablet and the two buttons.
pub const TABLET: DeviceControls = absolute("cdi-tablet");
/// A position on the screen and the two buttons.
pub const SCREEN: DeviceControls = absolute("cdi-screen");

pub(super) fn devices() -> Vec<PortDevice> {
    [
        (CDI_POINTER, "Pointing device"),
        (CDI_TABLET, "Graphics tablet"),
        (CDI_SCREEN, "Screen pointer"),
    ]
    .map(|(id, label)| PortDevice {
        id,
        label: label.into(),
    })
    .into()
}

/// The id and the declaration of a class. A maneuvering device sends the same
/// packets as a relative one.
const fn declared(class: DeviceClass) -> (u32, &'static DeviceControls) {
    match class {
        DeviceClass::Relative | DeviceClass::Maneuvering => (CDI_POINTER, &POINTER),
        DeviceClass::Absolute => (CDI_TABLET, &TABLET),
        DeviceClass::AbsoluteScreen => (CDI_SCREEN, &SCREEN),
    }
}

const fn class(device: u32) -> Option<DeviceClass> {
    match device {
        CDI_POINTER => Some(DeviceClass::Relative),
        CDI_TABLET => Some(DeviceClass::Absolute),
        CDI_SCREEN => Some(DeviceClass::AbsoluteScreen),
        _ => None,
    }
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
        let (port, held) = self.pointer_at(path).ok_or(EventError::Unsupported)?;
        let buttons = BUTTONS.map(|bit| input.actions & (1 << bit) != 0);
        let done = if held.class.is_absolute() {
            // The rest of the device comes with the pointer.
            self.system.cdi_set_absolute_pointer(
                port,
                [held.x, held.y],
                held.pen_down(),
                [held.button_1, buttons[1]],
            )
        } else {
            let [x, y, ..] = input.axes;
            self.system
                .cdi_move_pointer(port, [counts(x), counts(y)], buttons)
        };
        done.map_err(|_| EventError::Refused)
    }

    /// A sample of the host pointer for an absolute device (notes 1 and 2).
    pub(super) fn pointer_event(
        &mut self,
        port: u32,
        input: PointerInput,
    ) -> Result<(), EventError> {
        let (port, held) = self
            .plugged(port)
            .filter(|(_, held)| held.class.is_absolute())
            .ok_or(EventError::Unsupported)?;
        let position = if input.offscreen {
            [held.x, held.y]
        } else {
            [input.x, input.y]
        };
        self.system
            .cdi_set_absolute_pointer(
                port,
                position,
                !input.offscreen,
                [input.buttons & 1 != 0, held.button_2],
            )
            .map_err(|_| EventError::Refused)
    }

    /// Another device in a socket that has one (note 4).
    pub(super) fn attach(&mut self, path: DevicePath, device: u32) -> Result<(), EventError> {
        if self.pointer_at(path).is_none() || class(device).is_none() {
            return Err(EventError::Unsupported);
        }
        self.set_device(path.port, device)
            .map_err(|_| EventError::Refused)
    }

    /// The socket at a path and its device, if it has one.
    fn pointer_at(&self, path: DevicePath) -> Option<(PointerPort, Pointer)> {
        (path == DevicePath::port(path.port))
            .then(|| self.plugged(path.port))
            .flatten()
    }

    fn plugged(&self, port: u32) -> Option<(PointerPort, Pointer)> {
        let port = socket(port)?;
        let pointer = *self.system.machine().board().pointer(port);
        pointer.connected.then_some((port, pointer))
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
        self.plugged(port).map(|(_, held)| declared(held.class).0)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        let class = class(device).ok_or(ControlError::Invalid)?;
        let (port, held) = self.plugged(port).ok_or(ControlError::Invalid)?;
        if declared(held.class).0 == device {
            return Ok(());
        }
        self.system
            .cdi_connect_pointer(port, Some(class))
            .map_err(|_| ControlError::Refused)
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        self.pointer_at(path)
            .map(|(_, held)| declared(held.class).1)
    }

    /// The buttons that are down. Movement is not a level, so it is 0. The
    /// first button of an absolute device comes with the pointer and is not
    /// here.
    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        let (_, pointer) = self.pointer_at(path)?;
        let held = [
            pointer.button_1 && !pointer.class.is_absolute(),
            pointer.button_2,
        ];
        Some(DeviceInput {
            actions: BUTTONS
                .iter()
                .zip(held)
                .fold(0, |all, (bit, held)| all | u32::from(held) << bit),
            ..DeviceInput::default()
        })
    }
}
