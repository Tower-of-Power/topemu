// SPDX-License-Identifier: MPL-2.0
//! Host events to the controllers in the four ports and their memory units.
//!
//! Both devices take `Device` at their own paths (ADR-0065). The machine
//! holds what is plugged in and every level, so both are right after a load.
//! See [`super::vmu`] for the docked button map and references.

use alloc::vec::Vec;

use top_core::dc::{ControllerCondition, DcExt, VmuButtons};
use top_host_api::{
    ControlError, DeviceControls, DeviceInput, DevicePath, EventError, PortDevice, PortSet, Time,
    controls::{AXES, Axis, ControlKind, ControlSpec, Hint, Rest, Side, admit_device},
};

use super::DcSession;

/// Nothing in the port.
pub const EMPTY: u32 = 0;
/// The controller sold with the console.
pub const CONTROLLER: u32 = 1;
/// Visual Memory Unit, in the socket device list.
pub const VMU: u32 = 1;

const PORTS: u32 = 4;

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

const fn docked(key: &'static str, label: &'static str, bit: u8) -> ControlSpec {
    ControlSpec {
        hint: Hint::None,
        ..button(key, label, bit)
    }
}

/// The six buttons readable by a docked unit, without implicit pad bindings.
pub const VMU_CONTROLS: DeviceControls = DeviceControls {
    key: "dreamcast-vmu",
    controls: &[
        docked("up", "Up", 4),
        docked("down", "Down", 5),
        docked("left", "Left", 6),
        docked("right", "Right", 7),
        docked("a", "A", 0),
        docked("b", "B", 8),
    ],
    motors: &[],
};

const VMU_BUTTONS: [(u8, u8); 6] = [
    (4, VmuButtons::UP),
    (5, VmuButtons::DOWN),
    (6, VmuButtons::LEFT),
    (7, VmuButtons::RIGHT),
    (0, VmuButtons::A),
    (8, VmuButtons::B),
];

const fn axis(
    key: &'static str,
    label: &'static str,
    slot: usize,
    rest: i32,
    hint: Hint,
) -> ControlSpec {
    ControlSpec {
        key,
        label,
        kind: ControlKind::Absolute {
            slot: slot.to_le_bytes()[0],
            low: 0,
            high: 255,
            rest: Rest::Springs(rest),
            travel: None,
        },
        hint,
    }
}

const fn stick(axis: Axis) -> Hint {
    Hint::Stick { index: 0, axis }
}

const STICK_X: usize = 0;
const STICK_Y: usize = 1;
const LEFT: usize = 2;
const RIGHT: usize = 3;
const CENTRE: i32 = 0x80;

/// The controller. Position 0 of the stick is left and up, and a trigger at 0
/// is released.
pub const CONTROLS: DeviceControls = DeviceControls {
    key: "dreamcast-controller",
    controls: &[
        button("up", "Up", 4),
        button("down", "Down", 5),
        button("left", "Left", 6),
        button("right", "Right", 7),
        button("a", "A", 0),
        button("b", "B", 8),
        button("x", "X", 1),
        button("y", "Y", 9),
        button("start", "Start", 3),
        axis("stick-x", "Stick, across", STICK_X, CENTRE, stick(Axis::X)),
        axis("stick-y", "Stick, down", STICK_Y, CENTRE, stick(Axis::Y)),
        axis("l", "L trigger", LEFT, 0, Hint::Trigger(Side::Left)),
        axis("r", "R trigger", RIGHT, 0, Hint::Trigger(Side::Right)),
    ],
    motors: &[],
};

/// Action bits of [`CONTROLS`] and those of the controller.
const BUTTONS: [(u8, u16); 9] = [
    (4, ControllerCondition::UP),
    (5, ControllerCondition::DOWN),
    (6, ControllerCondition::LEFT),
    (7, ControllerCondition::RIGHT),
    (0, ControllerCondition::A),
    (8, ControllerCondition::B),
    (1, ControllerCondition::X),
    (9, ControllerCondition::Y),
    (3, ControllerCondition::START),
];

/// The condition for a sample that [`CONTROLS`] allows.
fn condition(input: &DeviceInput) -> ControllerCondition {
    let level = |slot: usize| u8::try_from(input.axes[slot]).unwrap_or_default();
    let pressed = BUTTONS
        .iter()
        .filter(|(bit, _)| input.actions & (1 << bit) != 0)
        .fold(0, |word, (_, button)| word | button);
    let mut condition = ControllerCondition::idle();
    condition.buttons &= !pressed;
    condition.triggers = [level(RIGHT), level(LEFT)];
    condition.axes[..2].copy_from_slice(&[level(STICK_X), level(STICK_Y)]);
    condition
}

fn sample(condition: ControllerCondition) -> DeviceInput {
    let actions = BUTTONS
        .iter()
        .filter(|(_, button)| condition.buttons & button == 0)
        .fold(0, |actions, (bit, _)| actions | 1 << bit);
    let mut axes = [0; AXES];
    let [right, left] = condition.triggers;
    axes[STICK_X] = condition.axes[0].into();
    axes[STICK_Y] = condition.axes[1].into();
    axes[LEFT] = left.into();
    axes[RIGHT] = right.into();
    DeviceInput { actions, axes }
}

pub(super) fn devices(id: u32, label: &str) -> Vec<PortDevice> {
    [(EMPTY, "Nothing"), (id, label)]
        .map(|(id, label)| PortDevice {
            id,
            label: label.into(),
        })
        .into()
}

impl DcSession {
    /// The input of the controller at this path, if there is one.
    fn controller(&self, path: DevicePath) -> Option<ControllerCondition> {
        let port = usize::try_from(path.port).ok()?;
        (path == DevicePath::port(path.port))
            .then(|| self.system.machine().controller(port))
            .flatten()
    }

    pub(super) fn device_event(
        &mut self,
        at: Option<Time>,
        path: DevicePath,
        input: &DeviceInput,
    ) -> Result<(), EventError> {
        admit_device(self, self.cut(), at, path, input)?;
        if path.sockets[0] != 0 {
            let pressed = VMU_BUTTONS
                .iter()
                .filter(|(bit, _)| input.actions & (1 << bit) != 0)
                .fold(0, |word, (_, button)| word | button);
            return self
                .system
                .dc_set_vmu_buttons(path, VmuButtons(!pressed))
                .map_err(|_| EventError::Refused);
        }
        self.system
            .dc_set_controller(path, Some(condition(input)))
            .map_err(|_| EventError::Refused)
    }
}

impl PortSet for DcSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port < PORTS { &self.devices } else { &[] }
    }

    fn device(&self, port: u32) -> Option<u32> {
        (port < PORTS).then(|| match self.controller(DevicePath::port(port)) {
            Some(_) => CONTROLLER,
            None => EMPTY,
        })
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.device(port).ok_or(ControlError::Invalid)? == device {
            return Ok(());
        }
        let input = match device {
            // A launch unit owns its image for this session. Unplugging its
            // controller would strand it without a reachable Maple address.
            EMPTY if self.has_vmu(port) => return Err(ControlError::Refused),
            EMPTY => None,
            CONTROLLER => Some(ControllerCondition::idle()),
            _ => return Err(ControlError::Invalid),
        };
        self.system
            .dc_set_controller(DevicePath::port(port), input)
            .map_err(|_| ControlError::Refused)
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        if self.vmu(path).is_some() {
            return Some(&VMU_CONTROLS);
        }
        self.controller(path).map(|_| &CONTROLS)
    }

    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        if let Some(unit) = self.vmu(path) {
            let released = unit.buttons().wire_byte();
            let actions = VMU_BUTTONS
                .iter()
                .filter(|(_, button)| released & button == 0)
                .fold(0, |bits, (bit, _)| bits | 1 << bit);
            return Some(DeviceInput {
                actions,
                axes: [0; AXES],
            });
        }
        self.controller(path).map(sample)
    }

    fn socket_devices(&self, path: DevicePath) -> &[PortDevice] {
        if self.socket_device(path).is_some() {
            &self.socket_devices
        } else {
            &[]
        }
    }

    fn socket_device(&self, path: DevicePath) -> Option<u32> {
        self.socket(path)?;
        Some(if self.vmu(path).is_some() { VMU } else { EMPTY })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_control_is_one_part_of_the_controller() {
        assert_eq!(CONTROLS.validate(), Ok(()));
        let rest = sample(ControllerCondition::idle());
        assert_eq!(CONTROLS.check(&rest), Ok(()));
        assert_eq!(condition(&rest), ControllerCondition::idle());
        let mut seen = Vec::new();
        for control in CONTROLS.controls {
            let mut input = rest;
            match control.kind {
                ControlKind::Action { bit, .. } => input.actions = 1 << bit,
                ControlKind::Absolute { slot, .. } => input.axes[usize::from(slot)] = 255,
                _ => panic!("{} is of no known kind", control.key),
            }
            let condition = condition(&input);
            assert_eq!(sample(condition), input, "{}", control.key);
            assert_ne!(condition, ControllerCondition::idle());
            assert!(!seen.contains(&condition), "{}", control.key);
            seen.push(condition);
        }
        assert_eq!(seen.len(), BUTTONS.len() + 4);
    }

    #[test]
    fn the_places_are_those_of_the_controller() {
        let mut input = sample(ControllerCondition::idle());
        input.actions = 1 << 0 | 1 << 3 | 1 << 4;
        input.axes[..4].copy_from_slice(&[1, 2, 3, 4]);
        let pressed = ControllerCondition::A | ControllerCondition::START | ControllerCondition::UP;
        let expected = ControllerCondition {
            buttons: !pressed,
            triggers: [4, 3],
            axes: [1, 2, 0x80, 0x80],
        };
        assert_eq!(condition(&input), expected);
    }
}
