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
//! | `Keys`, `DevicePath::CONSOLE` | matrix and RESET (48), including Videopac+ RETURN (64) |
//! | `ScKeyboard` (frozen, legacy recordings) | base rows 0..6 and RESET, extra rows released |
//! | `Reset(Soft)` | RESET key |
//!
//! `Keys` is the declared keyboard event (ADR-0067 §10). `ScKeyboard` remains
//! accepted so existing Odyssey² recordings replay to the same state hash.
//!
//! The joysticks of the first consoles are wired in and games differ in the
//! one they give to a single player, so [`ODYSSEY2_SWAP_JOYSTICKS_KEY`]
//! exchanges the two host ports. It is not part of the machine or its states.

use alloc::{vec, vec::Vec};

use top_core::odyssey2::{ConsoleModel, Key, Model, Odyssey2Ext, PlusModel, stick};
use top_host_api::{
    ControlError, DeviceKeys, DevicePath, EnhancementClass, EventError, HostEventKind, KeySet,
    OptionCategory, OptionDef, OptionSet, OptionValue, PortDevice, PortSet, Time, keys::admit_keys,
};

use super::{
    Odyssey2Session,
    keys::{ODYSSEY2_RESET, PLUS_KEYS},
};

/// Which console runs the cartridges.
pub const ODYSSEY2_MODEL_KEY: &str = "odyssey2.model";
pub const MODELS: [(Model, &str, &str); 4] = [
    (Model::Odyssey2, "odyssey2", "Magnavox Odyssey² (NTSC)"),
    (
        Model::VideopacG7000,
        "g7000",
        "Philips Videopac G7000 (PAL)",
    ),
    (Model::PhilipsC52, "c52", "Philips C52 (PAL, France)"),
    (
        Model::OdysseyBrazil,
        "brazil",
        "Philips Odyssey (PAL-M, Brazil)",
    ),
];

/// The launcher and the base consoles share these power-on choices.
#[must_use]
pub fn model_option() -> OptionDef {
    OptionDef {
        key: ODYSSEY2_MODEL_KEY.into(),
        label: "Console".into(),
        description: "The library prefers titles from the console's region. The Brazilian Odyssey uses Odyssey² timing and firmware. The C52 has its own firmware."
            .into(),
        category: None,
        values: MODELS
            .into_iter()
            .map(|(_, key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: "odyssey2".into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    }
}

/// Only a session started with the extra character ROM can report a Plus
/// model. Keep the two-ROM launcher's choices limited to the base boards.
const fn plus_identity(model: PlusModel) -> (&'static str, &'static str) {
    match model {
        PlusModel::VideopacG7400 => ("g7400", "Philips Videopac+ G7400 (PAL)"),
        PlusModel::Jopac => ("jopac", "Brandt Jopac JO7400 (PAL)"),
    }
}

pub(super) fn session_options(model: ConsoleModel) -> Vec<OptionDef> {
    let mut options = option_schema();
    let mut console = model_option();
    if let ConsoleModel::Plus(board) = model {
        let (key, label) = plus_identity(board);
        console.values.push(OptionValue {
            key: key.into(),
            label: label.into(),
        });
    }
    options.push(console);
    options
}

/// The only device of both ports.
pub const ODYSSEY2_JOYSTICK: u32 = 1;
/// Exchanges the two joysticks: `off` or `on`.
pub const ODYSSEY2_SWAP_JOYSTICKS_KEY: &str = "odyssey2.swap_joysticks";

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
    pub(super) reset: bool,
}

pub(super) fn devices() -> Vec<PortDevice> {
    vec![PortDevice {
        id: ODYSSEY2_JOYSTICK,
        label: "Joystick".into(),
    }]
}

const SWITCH: [(&str, &str); 2] = [("off", "Off"), ("on", "On")];

/// Options that can change while the session runs.
#[must_use]
pub fn option_schema() -> Vec<OptionDef> {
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

    pub(super) fn keys_event(
        &mut self,
        at: Option<Time>,
        path: DevicePath,
        down: KeySet,
    ) -> Result<(), EventError> {
        admit_keys(&*self, self.cut(), at, path, &down)?;
        self.apply_keys(down)
    }

    fn apply_keys(&mut self, down: KeySet) -> Result<(), EventError> {
        for key in Key::ALL {
            self.system
                .odyssey2_set_key(key, down.contains(key.code()))
                .map_err(|_| EventError::Refused)?;
        }
        if self.system.machine().plus_board().is_some() {
            for &(contact, spec) in &PLUS_KEYS {
                self.system
                    .odyssey2_set_plus_key(contact, down.contains(spec.code))
                    .map_err(|_| EventError::Refused)?;
            }
        }
        let reset = down.contains(ODYSSEY2_RESET);
        // The key acts when it goes down.
        if reset && !self.held.reset {
            self.press_reset()?;
        }
        self.held.reset = reset;
        Ok(())
    }

    fn keyboard(&mut self, rows: &[u16; 7], reset: bool) -> Result<(), EventError> {
        let mut wired = [0; 7];
        let mut down = KeySet::EMPTY;
        for key in Key::ALL {
            let row = usize::from(key.row());
            let bit = 1 << key.column();
            wired[row] |= bit;
            if rows[row] & bit != 0 {
                down = down.with(key.code());
            }
        }
        if rows.iter().zip(wired).any(|(row, keys)| row & !keys != 0) {
            return Err(EventError::Unsupported);
        }
        if reset {
            down = down.with(ODYSSEY2_RESET);
        }
        self.apply_keys(down)
    }

    pub(super) fn press_reset(&mut self) -> Result<(), EventError> {
        self.system
            .odyssey2_reset()
            .map_err(|_| EventError::Refused)
    }

    fn set_option(&mut self, key: &str, value: &str) -> Result<(), EventError> {
        if key != ODYSSEY2_SWAP_JOYSTICKS_KEY {
            return Err(EventError::Unsupported);
        }
        self.swapped = match value {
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

    fn keys(&self, path: DevicePath) -> Option<&'static DeviceKeys> {
        if path != DevicePath::CONSOLE {
            return None;
        }
        if self.system.machine().plus_board().is_some() {
            Some(&super::PLUS_KEYBOARD)
        } else {
            Some(&super::KEYBOARD)
        }
    }

    fn key_state(&self, path: DevicePath) -> Option<KeySet> {
        self.keys(path)?;
        let keyboard = self.system.machine().keyboard();
        let mut set = KeySet::EMPTY;
        for key in Key::ALL {
            if keyboard.pressed(key) {
                set = set.with(key.code());
            }
        }
        if let Some(board) = self.system.machine().plus_board() {
            for &(contact, spec) in &PLUS_KEYS {
                if board.pressed(contact) {
                    set = set.with(spec.code);
                }
            }
        }
        if self.held.reset {
            set = set.with(ODYSSEY2_RESET);
        }
        Some(set)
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
        if key == ODYSSEY2_MODEL_KEY {
            return match self.system.machine().model() {
                ConsoleModel::Base(board) => MODELS
                    .iter()
                    .find(|(model, ..)| *model == board)
                    .map(|&(_, name, _)| name),
                ConsoleModel::Plus(board) => Some(plus_identity(board).0),
            };
        }
        (key == ODYSSEY2_SWAP_JOYSTICKS_KEY).then_some(SWITCH[usize::from(self.swapped)].0)
    }
}
