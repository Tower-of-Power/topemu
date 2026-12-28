// SPDX-License-Identifier: MPL-2.0
//! Presentation and the sound jack (ADR-0051 §§6, 8).
//!
//! A single lit direction icon requests a turn. With neither or both lit,
//! use the launch orientation. This host rule gives the same answer at a
//! restored cut without saving a history of turns. The override stays on
//! the host. The headphone connection is visible to software at port 0x91
//! and is already part of the sound unit's state.

use top_core::wswan::{WswanExt, debug::video::LcdIcons};
use top_host_api::{
    EnhancementClass, EventError, IconRow, MachineStatus, OptionDef, OptionValue, PanelIcons,
    ScreenOrientation, ScreenRotation,
    wswan::{Orientation, Output, Panel},
};

use super::WswanSession;

pub const ORIENTATION_KEY: &str = "wswan.orientation";
pub const OUTPUT_KEY: &str = "wswan.output";

#[must_use]
pub fn orientation_option() -> OptionDef {
    OptionDef {
        key: ORIENTATION_KEY.into(),
        label: "Orientation".into(),
        description: "Turn the screen and controls together. Automatic follows the game.".into(),
        category: None,
        values: [
            ("auto", "Automatic"),
            ("horizontal", "Horizontal"),
            ("vertical", "Vertical"),
        ]
        .map(|(key, label)| OptionValue {
            key: key.into(),
            label: label.into(),
        })
        .into(),
        default: "auto".into(),
        takes_effect_on_load: false,
        enhancement: Some(EnhancementClass::FinalPresentation),
    }
}

#[must_use]
pub fn output_option() -> OptionDef {
    OptionDef {
        key: OUTPUT_KEY.into(),
        label: "Sound output".into(),
        description: "Use stereo headphones or the console's mono speaker.".into(),
        category: None,
        values: [("headphones", "Headphones"), ("speaker", "Speaker")]
            .map(|(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .into(),
        default: "headphones".into(),
        takes_effect_on_load: false,
        enhancement: Some(EnhancementClass::Configuration),
    }
}

impl WswanSession {
    pub(super) fn set_option(&mut self, key: &str, value: &str) -> Result<(), EventError> {
        match (key, value) {
            (ORIENTATION_KEY, "auto") => self.orientation = None,
            (ORIENTATION_KEY, "horizontal") => self.orientation = Some(Orientation::Horizontal),
            (ORIENTATION_KEY, "vertical") => self.orientation = Some(Orientation::Vertical),
            (OUTPUT_KEY, "headphones" | "speaker") => {
                if value != self.output_key() {
                    self.system
                        .wswan_set_headphones(value == "headphones")
                        .map_err(|_| EventError::Refused)?;
                }
            }
            _ => return Err(EventError::Unsupported),
        }
        Ok(())
    }

    pub(super) fn output_key(&self) -> &'static str {
        if self.system.machine().board.sound.headphones {
            "headphones"
        } else {
            "speaker"
        }
    }

    fn icons(&self) -> LcdIcons {
        LcdIcons(self.system.machine().board.ports[0x15])
    }

    #[must_use]
    pub fn orientation(&self) -> Orientation {
        let icons = self.icons();
        self.orientation
            .unwrap_or(match (icons.vertical(), icons.horizontal()) {
                (true, false) => Orientation::Vertical,
                (false, true) => Orientation::Horizontal,
                _ if self.vertical_start => Orientation::Vertical,
                _ => Orientation::Horizontal,
            })
    }

    #[must_use]
    pub fn panel(&self) -> Panel {
        let board = &self.system.machine().board;
        let icons = self.icons();
        let status = board.icon_status();
        Panel {
            orientation: self.orientation(),
            output: if board.sound.headphones {
                Output::Headphones
            } else {
                Output::Speaker
            },
            sleep: icons.sleep(),
            vertical: icons.vertical(),
            horizontal: icons.horizontal(),
            circles: icons.circles(),
            cartridge: status & 0x20 != 0,
            speaker: status & 0x10 != 0,
            headphones: status & 2 != 0,
            volume_segments: (status >> 2) & 3,
            volume: board.sound.main_volume(),
        }
    }

    pub(super) fn panel_status(&self) -> MachineStatus {
        let panel = self.panel();
        let turn = match panel.orientation {
            Orientation::Horizontal => ScreenRotation::R0,
            Orientation::Vertical => ScreenRotation::R90,
        };
        MachineStatus {
            orientation: Some(if self.orientation.is_some() {
                ScreenOrientation::Fixed(turn)
            } else {
                ScreenOrientation::Dynamic(turn)
            }),
            icons: PanelIcons {
                sleep: Some(panel.sleep),
                horizontal: Some(panel.horizontal),
                vertical: Some(panel.vertical),
                headphones: Some(panel.headphones),
                speaker: Some(panel.speaker),
                cartridge: Some(panel.cartridge),
                volume_segments: IconRow::new(0b11, u32::from(panel.volume_segments)),
                user: IconRow::new(0b111, u32::from(panel.circles)),
                ..PanelIcons::default()
            },
            volume: Some(panel.volume),
        }
    }
}
