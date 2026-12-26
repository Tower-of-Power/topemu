// SPDX-License-Identifier: MPL-2.0
//! The Odyssey² family on the desktop (ADR-0048).

use std::collections::BTreeMap;

use top_content::{
    Family,
    firmware::{Slot as FirmwareSlot, odyssey2::VOICE_SLOTS},
};
use top_host_api::achievements::AchievementConsole;
use top_i18n::{LocaleSnapshot, t};
use top_runtime::{
    config::Config,
    family::odyssey2::{
        Board, Model, ODYSSEY2_MODEL_KEY, ODYSSEY2_VOICE_KEY, Odyssey2CartridgeError,
        SpeechRomError, SpeechSizeError, cartridge, model,
    },
    start::{Content, FirmwareFault, Medium, StartError},
};
use top_ui::game_list::NameRegion;

use super::FamilyDesktop;
use crate::{attached::Slot, load_error::slot_name};

pub(crate) static DESKTOP: &dyn FamilyDesktop = &Odyssey2;

/// The cartridge's own serial speech ROM for The Voice (ADR-0066 role
/// `speech`, issue #4195).
const SLOTS: &[Slot] = &[Slot {
    family: Family::Odyssey2,
    role: top_content::odyssey2::SPEECH_ROLE,
    label: "library-slot-odyssey2-speech",
}];

struct Odyssey2;

impl FamilyDesktop for Odyssey2 {
    fn slots(&self) -> &'static [Slot] {
        SLOTS
    }

    fn medium_line(
        &self,
        _config: &Config,
        _key: &str,
        content: &Content,
    ) -> Option<(String, bool)> {
        let Medium::Bytes(dump) = content.medium("cartridge")?;
        Some(match cartridge(dump) {
            Ok(cartridge) => {
                let board = match cartridge.board() {
                    Board::Standard => "Standard cartridge",
                    Board::DecodesA10 | Board::DecodesA10Padded => "3 KiB bank cartridge",
                    Board::DataReadable => "Data-readable cartridge",
                    Board::Latched => "Latched cartridge",
                };
                (format!("{board} · {} KiB", dump.len() / 1024), false)
            }
            Err(error) => (error.to_string(), true),
        })
    }

    /// The ROMs of The Voice, unless it is plugged in for every game or for one.
    fn unused_firmware(&self, config: &Config) -> &'static [FirmwareSlot] {
        let on = |options: &BTreeMap<String, String>| {
            options
                .get(ODYSSEY2_VOICE_KEY)
                .is_some_and(|value| value == "on")
        };
        if on(&config.options) || config.game_options.values().any(on) {
            &[]
        } else {
            &VOICE_SLOTS
        }
    }

    fn achievements(&self) -> Option<AchievementConsole> {
        Some(AchievementConsole::Odyssey2)
    }

    fn name_regions(&self, config: &Config, key: &str) -> &'static [NameRegion] {
        use NameRegion::{Brazil, Europe, France, Usa};
        let chosen = config
            .game_options
            .get(key)
            .and_then(|game| game.get(ODYSSEY2_MODEL_KEY))
            .or_else(|| config.options.get(ODYSSEY2_MODEL_KEY))
            .map(String::as_str);
        match model(chosen) {
            Model::Odyssey2 => &[Usa, Europe],
            Model::VideopacG7000 => &[Europe, Usa],
            Model::PhilipsC52 => &[France, Europe, Usa],
            Model::OdysseyBrazil => &[Brazil, Usa, Europe],
        }
    }

    fn problem(&self, error: &StartError, locale: &LocaleSnapshot) -> Option<String> {
        match error {
            StartError::Firmware(error) => firmware_text(locale, &error.fault),
            StartError::Content(error) => {
                if let Some(SpeechSizeError(size)) = error.downcast_ref() {
                    return Some(
                        t!(locale => "error-odyssey2-speech-size", size = size.to_string()),
                    );
                }
                if let Some(Odyssey2CartridgeError::Speech(speech)) = error.downcast_ref() {
                    return Some(speech_text(locale, speech));
                }
                Some(error.to_string())
            }
            StartError::NoSlot { .. } | StartError::Start(_) => None,
        }
    }
}

/// The cartridge speech ROM is named by its role, length and content, never
/// by a file.
fn speech_text(locale: &LocaleSnapshot, error: &SpeechRomError) -> String {
    let slot = locale.t(SLOTS[0].label);
    let bytes = error.expected_len.to_string();
    match &error.found {
        None => t!(
            locale => "error-odyssey2-speech-missing",
            slot = slot.as_str(),
            role = error.role,
            bytes = bytes,
            sha1 = error.expected_sha1
        ),
        Some((found, sha1)) => t!(
            locale => "error-odyssey2-speech-wrong",
            slot = slot.as_str(),
            role = error.role,
            bytes = bytes,
            sha1 = error.expected_sha1,
            found = found.to_string(),
            found_sha1 = sha1.as_str()
        ),
    }
}

fn firmware_text(locale: &LocaleSnapshot, fault: &FirmwareFault) -> Option<String> {
    let image = match fault {
        // The first one alone is asked for.
        FirmwareFault::Missing(images) => images.first()?,
        FirmwareFault::Wrong { image, .. } | FirmwareFault::Unusable { image, .. } => image,
    };
    let slot = slot_name(locale, image.slot);
    let bytes = image.len.to_string();
    Some(match fault {
        FirmwareFault::Missing(_) => t!(
            locale => "error-odyssey2-firmware-missing",
            slot = slot.as_str(),
            bytes = bytes,
            sha1 = image.sha1
        ),
        FirmwareFault::Wrong { found, sha1, .. } => t!(
            locale => "error-odyssey2-firmware-wrong",
            slot = slot.as_str(),
            bytes = bytes,
            sha1 = image.sha1,
            found = found.to_string(),
            found_sha1 = sha1.as_str()
        ),
        FirmwareFault::Unusable { detail, .. } => t!(
            locale => "error-odyssey2-firmware-unreadable",
            slot = slot.as_str(),
            detail = detail.as_str()
        ),
    })
}
