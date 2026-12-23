// SPDX-License-Identifier: MPL-2.0
//! Live final presentation and local prediction options.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU8;
use top_core::{
    a7800::{A7800Ext, A7800TimingProfile},
    cartridge::a7800::Controller,
};
use top_host_api::{
    EnhancementClass, EventError, OptionCategory, OptionDef, OptionSet, OptionValue,
};

use super::{A7800Artifact, A7800Session, Crop, Presentation};

pub const CROP_KEY: &str = "a7800_crop";
pub const RUN_AHEAD_KEY: &str = "a7800_run_ahead";
pub const PALETTE_KEY: &str = "a7800_palette";
pub const ARTIFACT_KEY: &str = "a7800_artifact";
/// The left and right jacks. A change applies at once.
pub const A7800_PORT_KEYS: [&str; 2] = ["a7800_port_1", "a7800_port_2"];

/// The stored values of the jack options.
const CONTROLLERS: [(Controller, &str, &str); 12] = [
    (Controller::ProLine, "proline", "ProLine pad"),
    (Controller::Joystick, "joystick", "Atari joystick"),
    (Controller::Paddles, "paddles", "Atari paddles"),
    (Controller::LightGun, "lightgun", "XG-1 light gun"),
    (Controller::Driving, "driving", "Driving controller"),
    (Controller::Keypad, "keypad", "Atari keypad"),
    (Controller::Trackball, "trackball", "Trak-Ball"),
    (Controller::StMouse, "st-mouse", "Atari ST mouse"),
    (Controller::AmigaMouse, "amiga-mouse", "Amiga mouse"),
    (Controller::Snes2Atari, "snes2atari", "SNES2Atari adapter"),
    (Controller::AtariVox, "atarivox", "SaveKey / AtariVox"),
    (Controller::None, "none", "Nothing"),
];

/// The controller a jack option value names; `None` for "From the game" and
/// unknown values.
#[must_use]
pub fn a7800_controller_choice(value: &str) -> Option<Controller> {
    CONTROLLERS
        .iter()
        .find(|&&(_, key, _)| key == value)
        .map(|&(controller, ..)| controller)
}

fn controller_value(controller: Controller) -> Option<&'static str> {
    CONTROLLERS
        .iter()
        .find(|&&(candidate, ..)| candidate == controller)
        .map(|&(_, key, _)| key)
}

/// The jack rows: "From the game" and every controller the jack takes. The
/// save device only works in the right jack.
fn jack_values(port: usize) -> Vec<(&'static str, &'static str)> {
    core::iter::once(("auto", "From the game"))
        .chain(
            CONTROLLERS
                .iter()
                .filter(|&&(controller, ..)| port == 1 || controller != Controller::AtariVox)
                .map(|&(_, key, label)| (key, label)),
        )
        .collect()
}

pub(super) fn schema() -> Vec<OptionDef> {
    let option = |key: &str, label: &str, values: &[(&str, &str)], enhancement| OptionDef {
        key: key.into(),
        label: label.into(),
        description: alloc::string::String::new(),
        category: None,
        values: values
            .iter()
            .map(|(key, label)| OptionValue {
                key: (*key).into(),
                label: (*label).into(),
            })
            .collect(),
        default: values[0].0.into(),
        takes_effect_on_load: false,
        enhancement: Some(enhancement),
    };
    let jack = |port: usize, label| {
        option(
            A7800_PORT_KEYS[port],
            label,
            &jack_values(port),
            EnhancementClass::Configuration,
        )
    };
    vec![
        jack(0, "Left jack"),
        jack(1, "Right jack"),
        option(
            PALETTE_KEY,
            "Palette",
            &[
                ("auto", "Console standard"),
                ("ntsc", "NTSC"),
                ("pal", "PAL"),
            ],
            EnhancementClass::FinalPresentation,
        ),
        option(
            ARTIFACT_KEY,
            "Artifact colors",
            &[
                ("off", "Off"),
                ("normal", "On"),
                ("reversed", "On, colors swapped"),
            ],
            EnhancementClass::FinalPresentation,
        ),
        option(
            CROP_KEY,
            "Atari 7800 crop",
            &[
                ("stock", "Stock"),
                ("safe", "Safe TV"),
                ("full", "Full raster"),
            ],
            EnhancementClass::FinalPresentation,
        ),
        option(
            RUN_AHEAD_KEY,
            "Run-ahead",
            &[("0", "Off"), ("1", "One frame"), ("2", "Two frames")],
            EnhancementClass::InformedPresentation,
        ),
    ]
}

impl A7800Session {
    pub fn set_presentation(&mut self, presentation: Presentation) {
        self.presentation = presentation;
        self.picture.render(&self.presentation, self.region());
        self.predicted = None;
    }

    pub fn set_run_ahead(&mut self, depth: Option<NonZeroU8>) {
        if depth.is_none() || self.can_predict() {
            self.run_ahead = depth;
        }
    }

    fn can_predict(&self) -> bool {
        !self.integrity_gate.forced && !self.debug_active()
    }

    pub(super) fn set_option(&mut self, key: &str, value: &str) -> Result<(), EventError> {
        match (key, value) {
            (CROP_KEY, "stock" | "safe" | "full") => {
                let mut settings = self.presentation.clone();
                settings.crop = match value {
                    "stock" => Crop::Stock,
                    "safe" => Crop::SafeTv,
                    _ => Crop::Full,
                };
                self.set_presentation(settings);
            }
            (PALETTE_KEY, "auto" | "ntsc" | "pal") => {
                let mut settings = self.presentation.clone();
                settings.palette_region = match value {
                    "ntsc" => Some(A7800TimingProfile::Ntsc),
                    "pal" => Some(A7800TimingProfile::Pal),
                    _ => None,
                };
                self.set_presentation(settings);
            }
            (ARTIFACT_KEY, "off" | "normal" | "reversed") => {
                let mut settings = self.presentation.clone();
                settings.artifact = match value {
                    "normal" => A7800Artifact::Normal,
                    "reversed" => A7800Artifact::Reversed,
                    _ => A7800Artifact::Off,
                };
                self.set_presentation(settings);
            }
            (key, value) if A7800_PORT_KEYS.contains(&key) => {
                let port = usize::from(key == A7800_PORT_KEYS[1]);
                let controller = match value {
                    "auto" => self.authored[port],
                    _ => a7800_controller_choice(value).ok_or(EventError::Unsupported)?,
                };
                if controller == Controller::AtariVox {
                    if port == 0 {
                        return Err(EventError::Unsupported);
                    }
                    // Its store is opened at power-on, so a game that started
                    // without one takes it at the next start.
                    if self.system.a7800_eeprom().is_none() {
                        return Ok(());
                    }
                }
                self.attach(port, controller)?;
            }
            (RUN_AHEAD_KEY, "1" | "2") if !self.can_predict() => {
                return Err(EventError::Refused);
            }
            (RUN_AHEAD_KEY, "0" | "1" | "2") => {
                self.set_run_ahead(value.parse().ok());
            }
            _ => return Err(EventError::Unsupported),
        }
        Ok(())
    }
}

impl OptionSet for A7800Session {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }
    fn schema(&self) -> &[OptionDef] {
        &self.options
    }
    fn value(&self, key: &str) -> Option<&str> {
        if let Some(port) = A7800_PORT_KEYS.iter().position(|&jack| jack == key) {
            return controller_value(self.system.a7800_controllers()[port]);
        }
        match key {
            CROP_KEY => Some(match self.presentation.crop {
                Crop::Stock => "stock",
                Crop::SafeTv => "safe",
                Crop::Full => "full",
            }),
            PALETTE_KEY => Some(match self.presentation.palette_region {
                None => "auto",
                Some(A7800TimingProfile::Ntsc) => "ntsc",
                Some(A7800TimingProfile::Pal) => "pal",
            }),
            ARTIFACT_KEY => Some(match self.presentation.artifact {
                A7800Artifact::Off => "off",
                A7800Artifact::Normal => "normal",
                A7800Artifact::Reversed => "reversed",
            }),
            RUN_AHEAD_KEY => match self.run_ahead.map(NonZeroU8::get) {
                None => Some("0"),
                Some(1) => Some("1"),
                Some(2) => Some("2"),
                _ => None,
            },
            _ => None,
        }
    }
}
