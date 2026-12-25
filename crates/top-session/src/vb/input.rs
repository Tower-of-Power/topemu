// SPDX-License-Identifier: MPL-2.0
//! Host events to the buttons of the controller.
//!
//! The controller is the declared device [`PAD`] and takes `Device`; `Pad` is
//! refused (ADR-0065). It has two direction pads, and both are declared as
//! that. The machine holds the buttons, so `device_state` answers after a load.

use alloc::vec::Vec;

use top_core::vb::{VirtualBoyExt, button};
use top_host_api::{
    ControlError, DeviceControls, DeviceInput, DevicePath, EventError, PortDevice, PortSet, Time,
    controls::{ControlKind, ControlSpec, Direction, Hint, admit_device},
};

use super::VbSession;

/// The only unit: the controller is wired to the console.
pub const VB_PAD: u32 = 1;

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

const fn second(key: &'static str, label: &'static str, bit: u8, to: Direction) -> ControlSpec {
    control(key, label, bit, Hint::SecondPad(to))
}

/// The fourteen buttons.
pub const PAD: DeviceControls = DeviceControls {
    key: "vb-pad",
    controls: &[
        pad("left-up", "Left pad up", 4),
        pad("left-down", "Left pad down", 5),
        pad("left-left", "Left pad left", 6),
        pad("left-right", "Left pad right", 7),
        second("right-up", "Right pad up", 16, Direction::Up),
        second("right-down", "Right pad down", 17, Direction::Down),
        second("right-left", "Right pad left", 18, Direction::Left),
        second("right-right", "Right pad right", 19, Direction::Right),
        pad("a", "A", 8),
        pad("b", "B", 0),
        pad("l", "L", 10),
        pad("r", "R", 11),
        pad("select", "Select", 2),
        pad("start", "Start", 3),
    ],
    motors: &[],
};

/// Action bits of [`PAD`] and the pad word's bits.
const BUTTONS: [(u8, u16); 14] = [
    (4, button::LEFT_PAD_UP),
    (5, button::LEFT_PAD_DOWN),
    (6, button::LEFT_PAD_LEFT),
    (7, button::LEFT_PAD_RIGHT),
    (16, button::RIGHT_PAD_UP),
    (17, button::RIGHT_PAD_DOWN),
    (18, button::RIGHT_PAD_LEFT),
    (19, button::RIGHT_PAD_RIGHT),
    (8, button::A),
    (0, button::B),
    (10, button::L),
    (11, button::R),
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
        id: VB_PAD,
        label: "Controller".into(),
    }]
    .into()
}

impl VbSession {
    pub(super) fn device_event(
        &mut self,
        at: Option<Time>,
        path: DevicePath,
        input: &DeviceInput,
    ) -> Result<(), EventError> {
        admit_device(self, self.cut(), at, path, input)?;
        // Keep the debugger's low-battery switch across controller updates.
        let low_battery = self.system.machine().buttons() & button::LOW_BATTERY;
        self.system
            .vb_set_buttons(word(input.actions) | low_battery)
            .map_err(|_| EventError::Refused)
    }
}

impl PortSet for VbSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port == 0 { &self.devices } else { &[] }
    }

    fn device(&self, port: u32) -> Option<u32> {
        (port == 0).then_some(VB_PAD)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if port == 0 && device == VB_PAD {
            Ok(())
        } else {
            Err(ControlError::Invalid)
        }
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        (path == DevicePath::port(0)).then_some(&PAD)
    }

    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        (path == DevicePath::port(0)).then(|| DeviceInput {
            actions: actions(self.system.machine().buttons()),
            ..DeviceInput::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_control_is_one_button_of_the_pad() {
        assert_eq!(PAD.validate(), Ok(()));
        assert_eq!(PAD.controls.len(), BUTTONS.len());
        let mut all = 0;
        for control in PAD.controls {
            let ControlKind::Action { bit, .. } = control.kind else {
                panic!("{} is not a button", control.key);
            };
            let word = word(1 << bit);
            assert_eq!(word.count_ones(), 1, "{}", control.key);
            assert_eq!(actions(word), 1 << bit, "{}", control.key);
            all |= word;
        }
        // The battery flag and the signature are not buttons.
        assert_eq!(all, !(button::LOW_BATTERY | button::SIGNATURE));
    }
}
