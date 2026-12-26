// SPDX-License-Identifier: MPL-2.0
//! The two digital pads and the console reset button (ADR-0065 §§2–3).
//! Each event replaces the held levels of one device. The board resolves
//! opposite directions and the SMPC samples reset at vertical blank.

use top_core::saturn::{SaturnExt, switch};
use top_host_api::{
    ControlError, DeviceControls, DeviceInput, DevicePath, EventError, HostEvent, HostEventKind,
    PortDevice, PortSet,
    controls::{ControlKind, ControlSpec, Hint, admit_device},
};

use super::SaturnSession;

/// A pad plugged directly into either controller port.
pub const DIGITAL_PAD: u32 = 1;
const RESET: u8 = 16;

const fn button(key: &'static str, label: &'static str, bit: u8, hint: Hint) -> ControlSpec {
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

const fn pad(key: &'static str, label: &'static str, bit: u8) -> ControlSpec {
    button(key, label, bit, Hint::Pad(bit))
}

/// The two rows of three use the same positions as a six-button Sega pad.
/// The shoulders take L2 and R2. There is no Select switch.
pub const PAD_CONTROLS: DeviceControls = DeviceControls {
    key: "saturn-pad",
    controls: &[
        pad("up", "Up", 4),
        pad("down", "Down", 5),
        pad("left", "Left", 6),
        pad("right", "Right", 7),
        pad("a", "A", 1),
        pad("b", "B", 0),
        pad("c", "C", 8),
        pad("x", "X", 10),
        pad("y", "Y", 9),
        pad("z", "Z", 11),
        pad("l", "L", 12),
        pad("r", "R", 13),
        button("start", "Start", 3, Hint::Starts(3)),
    ],
    motors: &[],
};

/// A momentary switch, reported separately from the pad in either port.
pub const CONSOLE_CONTROLS: DeviceControls = DeviceControls {
    key: "saturn-console",
    controls: &[button("reset", "Reset", RESET, Hint::None)],
    motors: &[],
};

/// SMPC switch masks indexed by the host joypad bit.
const SWITCHES: [u16; 14] = [
    switch::B,
    switch::A,
    0,
    switch::START,
    switch::UP,
    switch::DOWN,
    switch::LEFT,
    switch::RIGHT,
    switch::C,
    switch::Y,
    switch::X,
    switch::Z,
    switch::L,
    switch::R,
];

fn switches(actions: u32) -> u16 {
    let mut pressed = 0;
    for (bit, mask) in SWITCHES.into_iter().enumerate() {
        if actions & (1 << bit) != 0 {
            pressed |= mask;
        }
    }
    pressed
}

fn actions(pressed: u16) -> u32 {
    let mut bits = 0;
    for (bit, mask) in SWITCHES.into_iter().enumerate() {
        if pressed & mask != 0 {
            bits |= 1 << bit;
        }
    }
    bits
}

fn connector(path: DevicePath) -> Option<usize> {
    [DevicePath::port(0), DevicePath::port(1)]
        .iter()
        .position(|&port| port == path)
}

impl SaturnSession {
    /// Apply a complete device sample at the current cut. Repeating the
    /// same sample leaves the machine and its history unchanged.
    ///
    /// # Errors
    /// Rejects other events, devices, timestamps and undeclared controls
    /// before touching the board. A provisional machine refuses input.
    pub fn push_event(&mut self, event: HostEvent) -> Result<(), EventError> {
        let HostEventKind::Device { path, input } = event.kind else {
            return Err(EventError::Unsupported);
        };
        admit_device(self, self.cut(), event.at, path, &input)?;
        match connector(path) {
            Some(port) => self.system.saturn_set_pad(port, switches(input.actions)),
            None if path == DevicePath::CONSOLE => self
                .system
                .saturn_set_reset_button(input.actions & (1 << RESET) != 0),
            None => return Err(EventError::Unsupported),
        }
        .map_err(|_| EventError::Refused)
    }
}

impl PortSet for SaturnSession {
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
        if path == DevicePath::CONSOLE {
            Some(&CONSOLE_CONTROLS)
        } else {
            connector(path).map(|_| &PAD_CONTROLS)
        }
    }

    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        let machine = self.system.machine();
        let actions = if path == DevicePath::CONSOLE {
            u32::from(machine.reset_button()) << RESET
        } else {
            actions(machine.pad(connector(path)?)?)
        };
        Some(DeviceInput {
            actions,
            ..DeviceInput::default()
        })
    }
}
