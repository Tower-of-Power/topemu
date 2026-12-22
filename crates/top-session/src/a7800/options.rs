// SPDX-License-Identifier: MPL-2.0
//! Live final presentation and local prediction options.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU8;
use top_core::a7800::A7800TimingProfile;
use top_host_api::{
    EnhancementClass, EventError, OptionCategory, OptionDef, OptionSet, OptionValue,
};

use super::{A7800Artifact, A7800Session, Crop, Presentation};

pub const CROP_KEY: &str = "a7800_crop";
pub const RUN_AHEAD_KEY: &str = "a7800_run_ahead";
pub const PALETTE_KEY: &str = "a7800_palette";
pub const ARTIFACT_KEY: &str = "a7800_artifact";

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
    vec![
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
            EnhancementClass::MachineAltering,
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
