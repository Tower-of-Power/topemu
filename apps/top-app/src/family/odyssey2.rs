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

fn setting<'a>(config: &'a Config, key: &str, name: &str) -> Option<&'a str> {
    config
        .game_options
        .get(key)
        .and_then(|game| game.get(name))
        .or_else(|| config.options.get(name))
        .map(String::as_str)
}

/// The console shown in Details and the order for release names belong to
/// the same model, regardless of the interface language (ADR-0066 §2.14).
fn product(config: &Config, key: &str) -> (&'static str, &'static [NameRegion]) {
    use NameRegion::{Brazil, Europe, France, Usa};
    match model(setting(config, key, ODYSSEY2_MODEL_KEY)) {
        Model::Odyssey2 => ("option-odyssey2-model-odyssey2", &[Usa, Europe]),
        Model::VideopacG7000 => ("option-odyssey2-model-g7000", &[Europe, Usa]),
        Model::PhilipsC52 => ("option-odyssey2-model-c52", &[France, Europe, Usa]),
        Model::OdysseyBrazil => ("option-odyssey2-model-brazil", &[Brazil, Usa, Europe]),
    }
}

/// Show the configured slot order even without firmware or a database record.
pub(crate) fn library_board(config: &Config, key: &str, dump: &[u8]) -> String {
    let (board, problem) = board_line(dump);
    if problem {
        return board;
    }
    let console = t!(product(config, key).0);
    if setting(config, key, ODYSSEY2_VOICE_KEY) == Some("on") {
        let voice = t!("option-odyssey2-voice");
        format!("{console} · {voice} · {board}")
    } else {
        format!("{console} · {board}")
    }
}

fn board_line(dump: &[u8]) -> (String, bool) {
    match cartridge(dump) {
        Ok(cartridge) => {
            let board = match cartridge.board() {
                Board::Standard => t!("odyssey2-board-standard"),
                Board::DecodesA10 | Board::DecodesA10Padded => t!("odyssey2-board-a10"),
                Board::DataReadable => t!("odyssey2-board-data"),
                Board::Latched => t!("odyssey2-board-latched"),
            };
            (format!("{board} · {} KiB", dump.len() / 1024), false)
        }
        Err(error) => (error.to_string(), true),
    }
}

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
        Some(board_line(dump))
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
        product(config, key).1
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
        FirmwareFault::Catalogue(_) => return None,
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
        FirmwareFault::Catalogue(_) => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brazilian_library_uses_the_games_console_and_voice_in_every_locale() {
        use NameRegion::{Brazil, Europe, Usa};
        let mut config = Config::default();
        config
            .options
            .insert(ODYSSEY2_MODEL_KEY.into(), "g7000".into());
        let game = config.game_options.entry("game".into()).or_default();
        game.insert(ODYSSEY2_MODEL_KEY.into(), "brazil".into());
        game.insert(ODYSSEY2_VOICE_KEY.into(), "on".into());
        assert_eq!(
            DESKTOP.name_regions(&config, "game"),
            &[Brazil, Usa, Europe]
        );
        assert_eq!(DESKTOP.name_regions(&config, "other"), &[Europe, Usa]);
        let (error, problem) = board_line(&[0; 1]);
        assert!(problem);
        assert_eq!(library_board(&config, "game", &[0; 1]), error);

        for tag in ["en-US", "pt-BR", "es", "de", "ja"] {
            let locale = LocaleSnapshot::for_tag(tag);
            let () = top_i18n::with_locale(&locale, || {
                let line = library_board(&config, "game", &[0; 2048]);
                let console = t!("option-odyssey2-model-brazil");
                assert!(console.starts_with("Philips Odyssey (PAL-M"), "{tag}");
                let board = t!("odyssey2-board-standard");
                assert_eq!(line, format!("{console} · The Voice · {board} · 2 KiB"));
                let other = library_board(&config, "other", &[0; 2048]);
                assert!(other.starts_with("Philips Videopac G7000"));
                assert!(!other.contains("The Voice"));
            });
        }
    }
}
