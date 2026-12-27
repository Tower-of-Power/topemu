// SPDX-License-Identifier: MPL-2.0
//! Host events to the pads, the reset button and the lid.
//!
//! The pads and the button are declared devices and take `Device`; `Pad` is
//! refused (ADR-0065). The machine holds every level, so `device_state`
//! answers after a load.

use alloc::vec::Vec;

use top_core::psx::{LidAction, PsxExt, button};
use top_host_api::{
    ControlError, DeviceControls, DeviceInput, DevicePath, EventError, MediaControl, PortDevice,
    PortSet, Time,
    controls::{ControlKind, ControlSpec, Hint, admit_device},
};

use super::PsxSession;

/// The digital pad, the only controller so far.
pub const DIGITAL_PAD: u32 = 1;

const RESET: u8 = 0;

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

/// The fourteen buttons.
pub const PAD_CONTROLS: DeviceControls = DeviceControls {
    key: "psx-pad",
    controls: &[
        pad("up", "Up", 4),
        pad("down", "Down", 5),
        pad("left", "Left", 6),
        pad("right", "Right", 7),
        pad("triangle", "Triangle", 9),
        pad("circle", "Circle", 8),
        pad("cross", "Cross", 0),
        pad("square", "Square", 1),
        pad("l1", "L1", 10),
        pad("r1", "R1", 11),
        pad("l2", "L2", 12),
        pad("r2", "R2", 13),
        pad("select", "Select", 2),
        pad("start", "Start", 3),
    ],
    motors: &[],
};

/// The buttons of the console that the program can feel. The lid is not one
/// of them: it is `DiscEjected`.
pub const CONSOLE_CONTROLS: DeviceControls = DeviceControls {
    key: "psx-console",
    controls: &[control("reset", "Reset", RESET, Hint::None)],
    motors: &[],
};

/// Action bits of [`PAD_CONTROLS`] and the pad word's bits.
const BUTTONS: [(u8, u16); 14] = [
    (4, button::UP),
    (5, button::DOWN),
    (6, button::LEFT),
    (7, button::RIGHT),
    (9, button::TRIANGLE),
    (8, button::CIRCLE),
    (0, button::CROSS),
    (1, button::SQUARE),
    (10, button::L1),
    (11, button::R1),
    (12, button::L2),
    (13, button::R2),
    (2, button::SELECT),
    (3, button::START),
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

pub(super) fn devices() -> Vec<PortDevice> {
    [PortDevice {
        id: DIGITAL_PAD,
        label: "Digital pad".into(),
    }]
    .into()
}

/// The controller connector at this path.
fn connector(path: DevicePath) -> Option<usize> {
    [0, 1]
        .iter()
        .position(|&port| path == DevicePath::port(port))
}

impl PsxSession {
    pub(super) fn device_event(
        &mut self,
        at: Option<Time>,
        path: DevicePath,
        input: &DeviceInput,
    ) -> Result<(), EventError> {
        admit_device(self, self.cut(), at, path, input)?;
        if let Some(port) = connector(path) {
            self.system
                .psx_set_buttons(port, word(input.actions))
                .map_err(|_| EventError::Refused)
        } else {
            let down = input.actions & 1 << RESET != 0;
            let pressed = down && !self.system.machine().reset_button();
            self.system
                .psx_set_reset_button(down, &mut ())
                .map_err(|_| EventError::Refused)?;
            if pressed {
                self.partial = None;
                self.debugger.end_step();
            }
            Ok(())
        }
    }

    fn move_lid(&mut self, action: LidAction) -> Result<(), ControlError> {
        let observe = self.debugger.observe_lid(self.system.machine());
        match self.system.psx_move_lid(action) {
            Ok(Ok(())) => {
                if observe {
                    self.debugger.lid_response(self.system.machine());
                }
                Ok(())
            }
            Ok(Err(_)) | Err(_) => Err(ControlError::Refused),
        }
    }
}

impl PortSet for PsxSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port < 2 { &self.devices } else { &[] }
    }

    fn device(&self, port: u32) -> Option<u32> {
        (port < 2).then_some(DIGITAL_PAD)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.device(port) == Some(device) {
            Ok(())
        } else {
            Err(ControlError::Invalid)
        }
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        if connector(path).is_some() {
            Some(&PAD_CONTROLS)
        } else {
            (path == DevicePath::CONSOLE).then_some(&CONSOLE_CONTROLS)
        }
    }

    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        let machine = self.system.machine();
        let actions = match connector(path) {
            Some(port) => actions(machine.buttons(port)?),
            None if path == DevicePath::CONSOLE => u32::from(machine.reset_button()) << RESET,
            None => return None,
        };
        Some(DeviceInput {
            actions,
            ..DeviceInput::default()
        })
    }
}

/// Every disc of the launch is in the list. A disc goes in while the lid is
/// open, in place of the one that is there.
impl MediaControl for PsxSession {
    fn ejected(&self) -> bool {
        self.system.machine().lid().0
    }

    fn image_count(&self) -> u32 {
        self.discs
    }

    fn image_index(&self) -> u32 {
        self.system.machine().lid().1.map_or(0, u32::from)
    }

    fn set_ejected(&mut self, ejected: bool) -> Result<(), ControlError> {
        self.move_lid(if ejected {
            LidAction::Open
        } else {
            LidAction::Close
        })
    }

    fn set_image_index(&mut self, index: u32) -> Result<(), ControlError> {
        let disc = u8::try_from(index)
            .ok()
            .filter(|_| index < self.discs)
            .ok_or(ControlError::Invalid)?;
        if self.system.machine().lid().1 == Some(disc) {
            return Ok(());
        }
        self.move_lid(LidAction::Insert(disc))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_control_is_one_button_of_the_pad() {
        assert_eq!(PAD_CONTROLS.validate(), Ok(()));
        assert_eq!(CONSOLE_CONTROLS.validate(), Ok(()));
        assert_eq!(PAD_CONTROLS.controls.len(), BUTTONS.len());
        let mut all = 0;
        for control in PAD_CONTROLS.controls {
            let ControlKind::Action { bit, .. } = control.kind else {
                panic!("{} is not a button", control.key);
            };
            let word = word(1 << bit);
            assert_eq!(word.count_ones(), 1, "{}", control.key);
            assert_eq!(actions(word), 1 << bit, "{}", control.key);
            all |= word;
        }
        assert_eq!(all, button::ALL);
    }
}
