// SPDX-License-Identifier: MPL-2.0
//! Host events to keys and joysticks.
//!
//! No event of its own. When the shared contracts for keyboards (#3341) and
//! named controls (#3334) exist, [`Odyssey2Session::control_event`] is the
//! only function that changes.
//!
//! | Event | Console |
//! | --- | --- |
//! | `Pad`, port 0 | left joystick: directions, and B or A for the button |
//! | `Pad`, port 1 | right joystick |
//! | `ScKeyboard` rows 0 to 5, bits 0 to 7 | matrix rows and columns |
//! | `ScKeyboard` RESET, `Reset(Soft)` | RESET key |
//!
//! `ScKeyboard` is the one event that carries the levels of a whole matrix
//! and a RESET key beside it. It names the SC-3000 only in its label; here
//! each bit is the matrix position of `top-odyssey2` note 2.
//!
//! The joysticks of the first consoles are wired in and games differ in the
//! one they give to a single player, so [`ODYSSEY2_SWAP_JOYSTICKS_KEY`]
//! exchanges the two host ports. It is not part of the machine or its states.

use alloc::{string::String, vec, vec::Vec};

use top_core::odyssey2::{Key, Odyssey2Ext, stick};
use top_host_api::{
    ControlError, EnhancementClass, EventError, HostEventKind, OptionCategory, OptionDef,
    OptionSet, OptionValue, PortDevice, PortSet,
};

use super::Odyssey2Session;

/// The only device of both ports.
pub const ODYSSEY2_JOYSTICK: u32 = 1;
/// Exchanges the two joysticks: `off` or `on`.
pub const ODYSSEY2_SWAP_JOYSTICKS_KEY: &str = "odyssey2.swap_joysticks";

/// Rows of the matrix and keys per row.
const ROWS: usize = 6;
const ROW_MASK: u16 = 0x00ff;

/// Contacts in the bits of `HostEventKind::Pad`.
const PAD: [(u16, u8); 6] = [
    (1 << 0, stick::BUTTON),
    (1 << 4, stick::UP),
    (1 << 5, stick::DOWN),
    (1 << 6, stick::LEFT),
    (1 << 7, stick::RIGHT),
    (1 << 8, stick::BUTTON),
];

/// What the player holds.
#[derive(Clone, Copy, Default)]
pub(super) struct Held {
    /// Closed contacts by host port.
    sticks: [u8; 2],
    reset: bool,
}

pub(super) fn devices() -> Vec<PortDevice> {
    vec![PortDevice {
        id: ODYSSEY2_JOYSTICK,
        label: "Joystick".into(),
    }]
}

const SWITCH: [(&str, &str); 2] = [("off", "Off"), ("on", "On")];

pub(super) fn options() -> Vec<OptionDef> {
    vec![OptionDef {
        key: ODYSSEY2_SWAP_JOYSTICKS_KEY.into(),
        label: "Swap joysticks".into(),
        description: "Exchange the left and the right joystick.".into(),
        category: None,
        values: SWITCH
            .map(|(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .into(),
        default: "off".into(),
        takes_effect_on_load: false,
        enhancement: Some(EnhancementClass::Configuration),
    }]
}

impl Odyssey2Session {
    pub(super) fn control_event(&mut self, kind: &HostEventKind) -> Result<(), EventError> {
        match kind {
            HostEventKind::Pad { port, buttons } => {
                let port = usize::try_from(*port).unwrap_or(usize::MAX);
                let held = self
                    .held
                    .sticks
                    .get_mut(port)
                    .ok_or(EventError::Unsupported)?;
                *held = PAD
                    .iter()
                    .filter(|(mask, _)| buttons & mask != 0)
                    .fold(0, |closed, (_, contact)| closed | contact);
                self.hold_sticks()
            }
            HostEventKind::ScKeyboard { rows, reset } => self.keyboard(rows, *reset),
            HostEventKind::Option { key, value } => self.set_option(key, value),
            _ => Err(EventError::Unsupported),
        }
    }

    fn keyboard(&mut self, rows: &[u16; 7], reset: bool) -> Result<(), EventError> {
        let (matrix, rest) = rows.split_at(ROWS);
        if matrix.iter().any(|row| row & !ROW_MASK != 0) || rest.iter().any(|&row| row != 0) {
            return Err(EventError::Unsupported);
        }
        for key in Key::ALL {
            let down = matrix[usize::from(key.row())] & (1 << key.column()) != 0;
            self.system
                .odyssey2_set_key(key, down)
                .map_err(|_| EventError::Refused)?;
        }
        // The key acts when it goes down.
        if reset && !self.held.reset {
            self.press_reset()?;
        }
        self.held.reset = reset;
        Ok(())
    }

    pub(super) fn press_reset(&mut self) -> Result<(), EventError> {
        self.system
            .odyssey2_reset()
            .map_err(|_| EventError::Refused)
    }

    fn set_option(&mut self, key: &str, value: &String) -> Result<(), EventError> {
        if key != ODYSSEY2_SWAP_JOYSTICKS_KEY {
            return Err(EventError::Unsupported);
        }
        self.swapped = match value.as_str() {
            "off" => false,
            "on" => true,
            _ => return Err(EventError::Unsupported),
        };
        self.hold_sticks()
    }

    /// Puts what the player holds on the joysticks it belongs to.
    fn hold_sticks(&mut self) -> Result<(), EventError> {
        for (port, closed) in self.held.sticks.into_iter().enumerate() {
            let joystick = port ^ usize::from(self.swapped);
            self.system
                .odyssey2_set_joystick(joystick, closed)
                .map_err(|_| EventError::Refused)?;
        }
        Ok(())
    }
}

impl PortSet for Odyssey2Session {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port < 2 { &self.devices } else { &[] }
    }

    fn device(&self, port: u32) -> Option<u32> {
        (port < 2).then_some(ODYSSEY2_JOYSTICK)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if port < 2 && device == ODYSSEY2_JOYSTICK {
            Ok(())
        } else {
            Err(ControlError::Invalid)
        }
    }
}

impl OptionSet for Odyssey2Session {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }

    fn schema(&self) -> &[OptionDef] {
        &self.options
    }

    fn value(&self, key: &str) -> Option<&str> {
        (key == ODYSSEY2_SWAP_JOYSTICKS_KEY).then_some(SWITCH[usize::from(self.swapped)].0)
    }
}
