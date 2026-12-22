// SPDX-License-Identifier: MPL-2.0
//! PC Engine controller profiles and the mapping from held host controls to
//! core inputs.
//!
//! The one socket takes a single device or a `TurboTap`, described by
//! [`PceController`]. Bindings are kept per device type under
//! [`PceDeviceProfile::option_key`]. Tap socket `n` uses action
//! `16 * n + action` and logical gamepad `n`, like the other multitaps.

use std::collections::{BTreeMap, BTreeSet};

use top_core::pce::{
    PceButtons, PceController, PceDevice, PceDeviceInput, PceHostInput, PcePad3Switch, PcePad6Mode,
    PceTurbo,
};

use super::{Binding, Button, Control, Port, TrackballInput};

/// Saved bindings by device and action. `None` unbinds the action.
pub type PceBindings = BTreeMap<PceDeviceProfile, BTreeMap<u16, Option<Control>>>;

/// A device the settings can put in the socket or in a tap socket.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum PceDeviceProfile {
    Pad,
    AvenuePad3,
    AvenuePad6,
    Mouse,
}

/// Host control name, core button and `RetroPad` position of each pad action.
/// The action id is the position's bit.
const PAD: [(&str, u16, Button); 12] = [
    ("Up", PceButtons::UP, Button::Up),
    ("Down", PceButtons::DOWN, Button::Down),
    ("Left", PceButtons::LEFT, Button::Left),
    ("Right", PceButtons::RIGHT, Button::Right),
    ("I", PceButtons::I, Button::A),
    ("II", PceButtons::II, Button::B),
    ("Select", PceButtons::SELECT, Button::Select),
    ("Run", PceButtons::RUN, Button::Start),
    ("III", PceButtons::III, Button::Y),
    ("IV", PceButtons::IV, Button::L),
    ("V", PceButtons::V, Button::X),
    ("VI", PceButtons::VI, Button::R),
];

/// Mouse actions: left (I) and right (II).
const MOUSE: [(&str, Button); 2] = [("Left button", Button::A), ("Right button", Button::B)];

impl PceDeviceProfile {
    pub const ALL: [Self; 4] = [Self::Pad, Self::AvenuePad3, Self::AvenuePad6, Self::Mouse];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Pad => "PC Engine pad",
            Self::AvenuePad3 => "Avenue Pad 3",
            Self::AvenuePad6 => "Avenue Pad 6",
            Self::Mouse => "PC Engine mouse",
        }
    }

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Pad => "pce-pad",
            Self::AvenuePad3 => "pce-avenue3",
            Self::AvenuePad6 => "pce-avenue6",
            Self::Mouse => "pce-mouse",
        }
    }

    #[must_use]
    pub const fn device(self) -> PceDevice {
        match self {
            Self::Pad => PceDevice::Pad,
            Self::AvenuePad3 => PceDevice::AvenuePad3,
            Self::AvenuePad6 => PceDevice::AvenuePad6,
            Self::Mouse => PceDevice::Mouse,
        }
    }

    #[must_use]
    pub const fn of(device: PceDevice) -> Option<Self> {
        match device {
            PceDevice::Empty => None,
            PceDevice::Pad => Some(Self::Pad),
            PceDevice::AvenuePad3 => Some(Self::AvenuePad3),
            PceDevice::AvenuePad6 => Some(Self::AvenuePad6),
            PceDevice::Mouse => Some(Self::Mouse),
        }
    }

    /// How many of the pad rows the device has.
    const fn pad_rows(self) -> usize {
        match self {
            Self::Pad => 8,
            Self::AvenuePad3 => 9,
            Self::AvenuePad6 => 12,
            Self::Mouse => 0,
        }
    }

    /// Stable action ids and their labels.
    #[must_use]
    pub fn actions(self) -> Vec<(u16, &'static str)> {
        if self == Self::Mouse {
            return (0..).zip(MOUSE).map(|(id, (name, _))| (id, name)).collect();
        }
        PAD.iter()
            .take(self.pad_rows())
            .map(|&(name, _, button)| (button as u16, name))
            .collect()
    }

    #[must_use]
    pub fn option_key(self, socket: u8, action: u16) -> String {
        format!("input.{}.0.{}", self.key(), 16 * u16::from(socket) + action)
    }
}

/// Positions of one device's physical switches, a setting and not a binding.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PceSwitches {
    pub turbo_i: PceTurbo,
    pub turbo_ii: PceTurbo,
    pub pad3: PcePad3Switch,
    pub pad6: PcePad6Mode,
}

/// The inputs that put the fitted devices' switches in position, for session
/// start and for a settings change. The CORE1 pad has none.
#[must_use]
pub fn switch_inputs(controller: PceController, switches: [PceSwitches; 5]) -> Vec<PceHostInput> {
    let mut inputs = Vec::new();
    for ((slot, device), position) in (0..).zip(sockets(controller)).zip(switches) {
        let mut push = |input| inputs.push(PceHostInput::Device { slot, input });
        if matches!(
            device,
            PceDevice::Pad | PceDevice::AvenuePad3 | PceDevice::AvenuePad6
        ) {
            push(PceDeviceInput::Turbo {
                one: position.turbo_i,
                two: position.turbo_ii,
            });
        }
        if device == PceDevice::AvenuePad3 {
            push(PceDeviceInput::Pad3Switch(position.pad3));
        }
        if device == PceDevice::AvenuePad6 {
            push(PceDeviceInput::Pad6Mode(position.pad6));
        }
    }
    inputs
}

/// The device behind each addressable slot. The CORE1 pad takes no switches,
/// so it is mapped by [`field_inputs`] alone.
fn sockets(controller: PceController) -> [PceDevice; 5] {
    let none = PceDevice::Empty;
    match controller {
        PceController::Digital => [none; 5],
        PceController::Socket(device) => [device, none, none, none, none],
        PceController::TurboTap(devices) => devices,
    }
}

/// One field's button levels and mouse movement for every fitted device.
/// `pointer` is the host mouse sample, whose Y delta is up-positive. All mice
/// behind a tap share it.
#[must_use]
pub fn field_inputs(
    controller: PceController,
    bindings: &PceBindings,
    held: &BTreeSet<Control>,
    pointer: TrackballInput,
) -> Vec<PceHostInput> {
    let pressed = |profile: PceDeviceProfile, socket: u8, button: Button| {
        let action = 16 * u16::from(socket) + button as u16;
        bindings
            .get(&profile)
            .and_then(|rows| rows.get(&action))
            .copied()
            .unwrap_or(Some(Control::Gamepad(socket, button)))
            .is_some_and(|control| held.contains(&control))
    };
    let pad = |profile: PceDeviceProfile, socket: u8| {
        PceButtons(
            PAD.iter()
                .take(profile.pad_rows())
                .filter(|&&(_, _, button)| pressed(profile, socket, button))
                .fold(0, |levels, &(_, bit, _)| levels | bit),
        )
    };
    if controller == PceController::Digital {
        return vec![PceHostInput::Pad(pad(PceDeviceProfile::Pad, 0))];
    }
    let mut inputs = Vec::new();
    for (slot, device) in (0..).zip(sockets(controller)) {
        let Some(profile) = PceDeviceProfile::of(device) else {
            continue;
        };
        let input = if profile == PceDeviceProfile::Mouse {
            // Bound controls add to the host mouse's own two buttons.
            let mut buttons = pointer.buttons & 3;
            for (action, (_, button)) in (0_u16..).zip(MOUSE) {
                let control = bindings
                    .get(&profile)
                    .and_then(|rows| rows.get(&(16 * u16::from(slot) + action)))
                    .copied()
                    .unwrap_or(Some(Control::Gamepad(slot, button)));
                if control.is_some_and(|control| held.contains(&control)) {
                    buttons |= 1 << action;
                }
            }
            PceDeviceInput::Mouse {
                dx: pointer.delta[0],
                dy: pointer.delta[1].saturating_neg(),
                buttons,
            }
        } else {
            PceDeviceInput::Buttons(pad(profile, slot))
        };
        inputs.push(PceHostInput::Device { slot, input });
    }
    inputs
}

/// Keyboard and gamepad rows for the first pad. Further tap sockets default to
/// their own logical gamepads through [`field_inputs`].
#[must_use]
pub fn default_pce_bindings() -> Vec<Binding> {
    // Arrows, X for I, Z for II, Right Shift and Enter, then A, S, D, C.
    let keys = [
        0x52, 0x51, 0x50, 0x4f, 0x1b, 0x1d, 0xe5, 0x28, 0x04, 0x16, 0x07, 0x06,
    ];
    PAD.iter()
        .zip(keys)
        .flat_map(|(&(_, _, button), key)| {
            [
                Binding::new(Control::Gamepad(0, button), Port::One, button),
                Binding::new(Control::Key(key), Port::One, button),
            ]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_inputs_follow_each_device_profile() {
        let controller = PceController::TurboTap([
            PceDevice::Pad,
            PceDevice::AvenuePad6,
            PceDevice::Mouse,
            PceDevice::Empty,
            PceDevice::Empty,
        ]);
        let held = BTreeSet::from([
            Control::Gamepad(0, Button::A),
            Control::Gamepad(0, Button::Y),
            Control::Gamepad(1, Button::R),
            Control::Gamepad(2, Button::B),
        ]);
        let pointer = TrackballInput {
            delta: [3, 4],
            buttons: 1,
        };
        let inputs = field_inputs(controller, &PceBindings::new(), &held, pointer);
        let device = |slot, input| PceHostInput::Device { slot, input };
        assert_eq!(
            inputs,
            [
                device(0, PceDeviceInput::Buttons(PceButtons(PceButtons::I))),
                device(1, PceDeviceInput::Buttons(PceButtons(PceButtons::VI))),
                device(
                    2,
                    PceDeviceInput::Mouse {
                        dx: 3,
                        dy: -4,
                        buttons: 3
                    }
                ),
            ]
        );
    }

    #[test]
    fn saved_rows_override_the_socket_default() {
        let bindings = PceBindings::from([(
            PceDeviceProfile::Pad,
            BTreeMap::from([(Button::A as u16, Some(Control::Key(4)))]),
        )]);
        let held = BTreeSet::from([Control::Key(4)]);
        assert_eq!(
            field_inputs(
                PceController::Digital,
                &bindings,
                &held,
                TrackballInput::default()
            ),
            [PceHostInput::Pad(PceButtons(PceButtons::I))]
        );
    }
}
