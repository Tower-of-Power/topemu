// SPDX-License-Identifier: MPL-2.0
//! Starting an Odyssey² family console: which of the four models, its ROMs,
//! The Voice and its cartridge (ADR-0048).
//!
//! A ROM is taken by content. A refusal names the ROM that is missing by its
//! length and SHA-1 and never names a file, because the file is the player's
//! own choice and the ROM is what they have to find.

use std::{fmt, io, num::NonZeroU64, path::Path};

use top_content::{
    firmware::{
        Folder, Slot, images,
        odyssey2::{self as firmware, firmware_slot},
    },
    odyssey2,
};
pub use top_core::odyssey2::{Board, Key, Model};
use top_core::odyssey2::{Cartridge, LaunchError};
use top_host_api::{
    CoreSession, EnhancementClass, HostEvent, HostEventKind, OptionCategory, OptionDef, OptionValue,
};
use top_session::{
    Odyssey2Session,
    odyssey2::{
        ODYSSEY2_SWAP_JOYSTICKS_KEY, Odyssey2Boot, Odyssey2Rom, Odyssey2RomError, option_schema,
    },
};

/// Which console runs the cartridges.
pub const ODYSSEY2_MODEL_KEY: &str = "odyssey2.model";
/// Whether The Voice is plugged in at power-on: `off` or `on`.
pub const ODYSSEY2_VOICE_KEY: &str = "odyssey2.voice";

const MODELS: [(Model, &str, &str); 4] = [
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
        "Philips Odyssey (NTSC, Brazil)",
    ),
];

/// The model an option value names; the Odyssey² without one.
#[must_use]
pub fn model(value: Option<&str>) -> Model {
    MODELS
        .into_iter()
        .find(|&(_, key, _)| value == Some(key))
        .map_or(Model::Odyssey2, |(model, ..)| model)
}

/// The full name of a model.
#[must_use]
pub fn model_name(model: Model) -> &'static str {
    MODELS
        .into_iter()
        .find(|&(other, ..)| other == model)
        .map_or("", |(.., name)| name)
}

/// The rows of the settings page.
#[must_use]
pub fn odyssey2_option_schema() -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let general = OptionCategory {
        key: "general".into(),
        label: "General".into(),
        description: String::new(),
    };
    let mut rows = vec![OptionDef {
        key: ODYSSEY2_MODEL_KEY.into(),
        label: "Console".into(),
        description: "The console that runs the cartridge. The C52 has its own firmware.".into(),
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
    }];
    rows.push(OptionDef {
        key: ODYSSEY2_VOICE_KEY.into(),
        label: "The Voice".into(),
        description: "The speech module between the console and the cartridge. A change needs a new power-on. The module needs its two ROMs.".into(),
        category: None,
        values: [("off", "Off"), ("on", "On")]
            .map(|(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .into(),
        default: "off".into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    });
    rows.extend(option_schema());
    for row in &mut rows {
        row.category = Some("general".into());
    }
    (vec![general], rows)
}

/// Why a console ROM cannot be used.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RomProblem {
    Missing,
    /// Length and SHA-1 of the image chosen instead.
    Wrong {
        found: u64,
        sha1: String,
    },
    Unreadable(io::ErrorKind),
}

/// A ROM that a launch needs and does not have.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Odyssey2FirmwareError {
    pub slot: Slot,
    pub problem: RomProblem,
}

impl Odyssey2FirmwareError {
    /// SHA-1 of the ROM the slot needs.
    #[must_use]
    pub fn sha1(&self) -> &'static str {
        firmware::sha1(self.slot).unwrap_or("")
    }
}

impl fmt::Display for Odyssey2FirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} needs {} bytes with SHA-1 {}: ",
            self.slot.key(),
            self.slot.size(),
            self.sha1()
        )?;
        match &self.problem {
            RomProblem::Missing => f.write_str("not found"),
            RomProblem::Wrong { found, sha1 } => {
                write!(f, "the chosen image has {found} bytes, SHA-1 {sha1}")
            }
            RomProblem::Unreadable(kind) => write!(f, "the chosen image cannot be read ({kind})"),
        }
    }
}

impl std::error::Error for Odyssey2FirmwareError {}

/// A console with its ROMs, ready to take a cartridge.
#[derive(Clone)]
pub struct Odyssey2Launch {
    boot: Odyssey2Boot,
    swap_joysticks: bool,
}

impl Odyssey2Launch {
    /// Find the ROMs of `model`, and those of The Voice if it is plugged in.
    /// `chosen` gives the image the player set for
    /// a slot; without one the BIOS folder is searched.
    ///
    /// # Errors
    /// Names the first ROM that is missing, unreadable or another one.
    pub fn new<'a>(
        model: Model,
        swap_joysticks: bool,
        voice: bool,
        chosen: impl Fn(Slot) -> Option<&'a Path>,
        bios_dir: &Path,
    ) -> Result<Self, Odyssey2FirmwareError> {
        let folder = Folder::scan(bios_dir).unwrap_or_default();
        let processor = firmware_slot(model);
        let read = |slot| rom(slot, &folder, chosen(slot));
        let mut boot = Odyssey2Boot::original(
            model,
            read(processor)?.as_deref(),
            read(Slot::Odyssey2Characters)?.as_deref(),
            None,
        )
        .map_err(|error| firmware_error(processor, &error))?;
        if voice {
            boot = boot
                .with_voice(
                    read(Slot::VoiceInternal)?.as_deref(),
                    read(Slot::VoiceSpeech)?.as_deref(),
                )
                .map_err(|error| firmware_error(processor, &error))?;
        }
        Ok(Self {
            boot,
            swap_joysticks,
        })
    }

    #[must_use]
    pub const fn model(&self) -> Model {
        self.boot.model
    }

    /// Whether The Voice is plugged in.
    #[must_use]
    pub const fn has_voice(&self) -> bool {
        self.boot.voice.is_some()
    }

    /// Switch the console on with `dump` in its slot.
    ///
    /// # Errors
    /// Refuses a dump no cartridge board explains.
    pub fn boot(&self, dump: &[u8]) -> io::Result<Odyssey2Session> {
        let mut boot = self.boot.clone();
        boot.cartridge = Some(cartridge(dump)?);
        let mut session = Odyssey2Session::boot(boot, NonZeroU64::MIN)
            .map_err(|error| io::Error::other(format!("Odyssey² power-on: {error:?}")))?;
        if self.swap_joysticks {
            session
                .push_event(HostEvent {
                    at: None,
                    kind: HostEventKind::Option {
                        key: ODYSSEY2_SWAP_JOYSTICKS_KEY.into(),
                        value: "on".into(),
                    },
                })
                .map_err(|error| io::Error::other(format!("Odyssey² joysticks: {error:?}")))?;
        }
        Ok(session)
    }
}

/// The cartridge of a dump, with the board that is on record for it or else
/// the one its length suggests.
///
/// # Errors
/// Refuses a length that no board has, and a cartridge that needs a module
/// this emulator does not have.
pub fn cartridge(dump: &[u8]) -> io::Result<Cartridge> {
    with_record(dump, odyssey2::identify(dump))
}

fn with_record(dump: &[u8], record: Option<odyssey2::Cartridge>) -> io::Result<Cartridge> {
    let cartridge = match record {
        None => Cartridge::from_dump(dump.to_vec()),
        Some(odyssey2::Cartridge::Board(board)) => Cartridge::new(board, dump.to_vec()),
        Some(odyssey2::Cartridge::Module(module)) => {
            let name = match module {
                odyssey2::Module::Chess => "C7010 chess module",
                odyssey2::Module::HomeComputer => "C7420 home computer module",
            };
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("This is the {name}. Its own processor is not emulated yet."),
            ));
        }
    };
    cartridge.map_err(|LaunchError::CartridgeLength(len)| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("No Odyssey² or Videopac cartridge has {len} bytes."),
        )
    })
}

fn rom(
    slot: Slot,
    folder: &Folder,
    chosen: Option<&Path>,
) -> Result<Option<Vec<u8>>, Odyssey2FirmwareError> {
    let Some(path) = folder.resolve(slot, chosen, None) else {
        return Ok(None);
    };
    // Eight times the size is enough to identify a wrong image by content.
    match images::read(&path, slot.size() * 8) {
        Ok((bytes, _)) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Odyssey2FirmwareError {
            slot,
            problem: RomProblem::Unreadable(error.kind()),
        }),
    }
}

fn firmware_error(processor: Slot, error: &Odyssey2RomError) -> Odyssey2FirmwareError {
    Odyssey2FirmwareError {
        slot: match error.rom {
            Odyssey2Rom::Firmware => processor,
            Odyssey2Rom::Characters => Slot::Odyssey2Characters,
            Odyssey2Rom::VoiceInternal => Slot::VoiceInternal,
            Odyssey2Rom::VoiceSpeech => Slot::VoiceSpeech,
        },
        problem: match error.found {
            None => RomProblem::Missing,
            Some((found, sha1)) => RomProblem::Wrong {
                found: found as u64,
                sha1: top_content::neogeo::qualify::hex_lower(&sha1),
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(model: Model, chosen: Option<&Path>, dir: &Path) -> Odyssey2FirmwareError {
        Odyssey2Launch::new(
            model,
            false,
            true,
            |slot| chosen.filter(|_| slot != Slot::Odyssey2Characters),
            dir,
        )
        .err()
        .expect("no console ROM here")
    }

    #[test]
    fn a_missing_rom_is_named_by_length_and_content() {
        let dir = tempfile::tempdir().unwrap();
        for (model, slot) in [
            (Model::Odyssey2, Slot::Odyssey2Firmware),
            (Model::OdysseyBrazil, Slot::Odyssey2Firmware),
            (Model::PhilipsC52, Slot::C52Firmware),
        ] {
            let error = launch(model, None, dir.path());
            assert_eq!((error.slot, &error.problem), (slot, &RomProblem::Missing));
            let text = error.to_string();
            assert!(text.contains("1024 bytes") && text.contains(model.firmware().sha1()));
        }
    }

    #[test]
    fn a_missing_rom_of_the_voice_is_named_by_its_own_slot() {
        for (rom, slot, len) in [
            (Odyssey2Rom::VoiceInternal, Slot::VoiceInternal, 2_048),
            (Odyssey2Rom::VoiceSpeech, Slot::VoiceSpeech, 16_384),
        ] {
            let sha1 = firmware::sha1(slot).unwrap();
            let refusal = Odyssey2RomError {
                rom,
                sha1,
                len,
                found: None,
            };
            assert!(refusal.to_string().starts_with("The Voice needs"));
            let error = firmware_error(Slot::Odyssey2Firmware, &refusal);
            assert_eq!((error.slot, &error.problem), (slot, &RomProblem::Missing));
            let text = error.to_string();
            assert!(text.contains(&format!("{len} bytes")) && text.contains(sha1));
        }
    }

    #[test]
    fn a_wrong_image_is_named_by_content_and_not_by_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("my-rom.img");
        std::fs::write(&path, [0; 1024]).unwrap();
        let error = launch(Model::VideopacG7000, Some(&path), dir.path());
        assert!(matches!(
            error.problem,
            RomProblem::Wrong { found: 1024, .. }
        ));
        assert!(!error.to_string().contains("my-rom"));
        // A file that is gone is a missing ROM.
        std::fs::remove_file(&path).unwrap();
        let error = launch(Model::VideopacG7000, Some(&path), dir.path());
        assert_eq!(error.problem, RomProblem::Missing);
    }

    #[test]
    fn the_options_name_the_models_and_the_voice() {
        assert_eq!(model(None), Model::Odyssey2);
        assert_eq!(model(Some("newer")), Model::Odyssey2);
        let (_, rows) = odyssey2_option_schema();
        for value in &rows[0].values {
            assert_eq!(model_name(model(Some(&value.key))), value.label);
        }
        assert_eq!(
            (rows[1].key.as_str(), rows[1].default.as_str()),
            (ODYSSEY2_VOICE_KEY, "off")
        );
        assert!(rows[1].takes_effect_on_load);
        assert_eq!(rows[2].key, ODYSSEY2_SWAP_JOYSTICKS_KEY);
    }

    #[test]
    fn a_dump_needs_the_length_of_a_board() {
        assert!(cartridge(&[0; 2048]).is_ok());
        assert!(cartridge(&[0; 2049]).is_err());
    }

    #[test]
    fn a_record_goes_before_the_length() {
        let board = |dump: &[u8], record| with_record(dump, record).unwrap().board();
        let dump = [0; 0x1000];
        let record = odyssey2::Cartridge::Board(Board::DataReadable);
        assert_eq!(board(&dump, None), Board::Standard);
        assert_eq!(board(&dump, Some(record)), Board::DataReadable);
        for module in [odyssey2::Module::Chess, odyssey2::Module::HomeComputer] {
            let record = odyssey2::Cartridge::Module(module);
            let error = with_record(&dump, Some(record)).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::Unsupported);
        }
    }
}
