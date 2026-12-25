// SPDX-License-Identifier: MPL-2.0
//! Starting an Odyssey² or Videopac cartridge (ADR-0048).

use std::{io, path::Path, sync::Arc};

use top_content::{Family, FamilyResolution, Source, firmware::Slot};
use top_runtime::{
    Clock, Runtime, RuntimeOptions,
    attachment::{Attachment, read_image},
    config::Config,
    launch::odyssey2::{
        self as rt, ODYSSEY2_MODEL_KEY, ODYSSEY2_VOICE_KEY, Odyssey2CartridgeError,
        Odyssey2FirmwareError, Odyssey2Launch,
    },
};
use top_session::{Odyssey2Session, odyssey2::ODYSSEY2_SWAP_JOYSTICKS_KEY};
use top_ui::{game_list::NameRegion, settings::DataFolder};

use super::{BoardStatus, Launch, Refusal, Staged};
use crate::{
    attached::{self, Slot as AttachedSlot},
    folders::{Folders, GameFiles},
    load_error::{self, Problem},
};

/// The cartridge's own serial speech ROM for The Voice (ADR-0066 role
/// `speech`, issue #4195).
pub(crate) const SLOTS: &[AttachedSlot] = &[AttachedSlot {
    family: Family::Odyssey2,
    role: top_content::odyssey2::SPEECH_ROLE,
    label: "library-slot-odyssey2-speech",
}];

/// A console ready to start.
#[derive(Clone)]
pub(crate) struct Odyssey2Start {
    launch: Odyssey2Launch,
    speech: Option<Arc<[u8]>>,
}

impl Odyssey2Start {
    fn new(
        config: &Config,
        key: &str,
        bios_dir: &Path,
        speech: Option<Arc<[u8]>>,
    ) -> Result<Self, Odyssey2FirmwareError> {
        Odyssey2Launch::new(
            rt::model(option(config, key, ODYSSEY2_MODEL_KEY)),
            option(config, key, ODYSSEY2_SWAP_JOYSTICKS_KEY) == Some("on"),
            option(config, key, ODYSSEY2_VOICE_KEY) == Some("on"),
            |slot| crate::bios::path(config, slot.key()),
            bios_dir,
        )
        .map(|launch| Self { launch, speech })
    }

    pub(super) fn model_name(&self) -> &'static str {
        rt::model_name(self.launch.model())
    }

    /// The ROMs are identified by content, so a log names them the
    /// same way.
    pub(super) fn diagnostic_firmware(&self) -> Vec<crate::diagnostic_log::Firmware> {
        let mut slots = vec![
            top_content::firmware::odyssey2::firmware_slot(self.launch.model()),
            Slot::Odyssey2Characters,
        ];
        if self.launch.has_voice() {
            slots.extend(top_content::firmware::odyssey2::VOICE_SLOTS);
        }
        let known = |slot| {
            crate::diagnostic_log::Firmware::Known(
                crate::bios::slot_label(slot).0.into(),
                format!(
                    "SHA-1 {}",
                    top_content::firmware::odyssey2::sha1(slot).unwrap_or("")
                ),
            )
        };
        slots.into_iter().map(known).collect()
    }

    fn boot(&self, bytes: &[u8]) -> io::Result<Odyssey2Session> {
        self.launch.boot_with_speech(bytes, self.speech.as_deref())
    }

    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        bytes: Vec<u8>,
    ) -> io::Result<(Runtime, top_runtime::FrameReceiver)> {
        let start = self.clone();
        Runtime::spawn_with(clock, None, options, move |_| start.boot(&bytes))
    }
}

/// Checks that an attached speech ROM file fits the serial window.
#[allow(clippy::result_large_err)] // Cold launch-error path.
pub(crate) fn check_speech(bytes: &[u8]) -> Result<(), Problem> {
    if bytes.is_empty() || bytes.len() > top_core::odyssey2::CARTRIDGE_SPEECH_MAX_LEN {
        return Err(Problem::odyssey2_speech_size(bytes.len()));
    }
    Ok(())
}

/// The speech ROM the player attached to the cartridge, read and checked.
#[allow(clippy::result_large_err)] // Cold launch-error path.
fn speech_rom(config: &Config, key: &str) -> Result<Option<Arc<[u8]>>, Problem> {
    let Some(found) = attached::read(config, key, Family::Odyssey2)?.pop() else {
        return Ok(None);
    };
    check_speech(&found.payload)?;
    Ok(Some(found.payload.into()))
}

/// A setting of one game, or of every game.
fn option<'a>(config: &'a Config, key: &str, name: &str) -> Option<&'a str> {
    config
        .game_options
        .get(key)
        .and_then(|game| game.get(name))
        .or_else(|| config.options.get(name))
        .map(String::as_str)
}

/// The regions whose name a game shows, from the console it is set to
/// (ADR-0066 rule N2).
pub(crate) fn name_regions(config: &Config, key: &str) -> &'static [NameRegion] {
    use NameRegion::{Brazil, Europe, France, Usa};
    match rt::model(option(config, key, ODYSSEY2_MODEL_KEY)) {
        rt::Model::Odyssey2 => &[Usa, Europe],
        rt::Model::VideopacG7000 => &[Europe, Usa],
        rt::Model::PhilipsC52 => &[France, Europe, Usa],
        rt::Model::OdysseyBrazil => &[Brazil, Usa, Europe],
    }
}

/// Whether The Voice is plugged in for every game or for one.
pub(crate) fn voice_in_use(config: &Config) -> bool {
    let on = |options: &std::collections::BTreeMap<String, String>| {
        options
            .get(ODYSSEY2_VOICE_KEY)
            .is_some_and(|value| value == "on")
    };
    on(&config.options) || config.game_options.values().any(on)
}

/// Stage a cartridge before touching any running game.
pub(super) fn stage(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    resolution: FamilyResolution,
) -> Result<Staged, Refusal> {
    let refuse = |problem| Refusal::new(&source, Some(key.clone()), problem);
    let speech = speech_rom(config, &key).map_err(&refuse)?;
    let voice = option(config, &key, ODYSSEY2_VOICE_KEY) == Some("on");
    // A dump that fits no board, or a missing/mismatching speech ROM, is
    // refused before the console ROMs are asked for: they would not help.
    rt::cartridge_with_speech(&bytes, speech.as_deref(), voice).map_err(|error| {
        refuse(match error {
            Odyssey2CartridgeError::Cartridge(error) => {
                Problem::new(error.to_string(), "Odyssey² cartridge")
            }
            Odyssey2CartridgeError::Speech(error) => Problem::odyssey2_speech(error),
        })
    })?;
    let start = Odyssey2Start::new(
        config,
        &key,
        &folders.path(DataFolder::Bios, config),
        speech,
    )
    .map_err(|error| refuse(Problem::odyssey2_firmware(error)))?;
    // A trial boot, so that a refusal leaves the running game alone.
    start
        .boot(&bytes)
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;
    folders
        .game(config, &key, Some(&source.title()))
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;

    let files = state_files(folders, config, &rt::slot_stem(config, &key, &bytes));
    let board = BoardStatus {
        short: cartridge_status(&bytes).0,
        full: format!(
            "{}{} · {}",
            start.model_name(),
            if start.launch.has_voice() {
                " · The Voice"
            } else {
                ""
            },
            cartridge_status(&bytes).0
        ),
        ..super::system_status(resolution)
    };
    Ok(Staged {
        trace: crate::load_trace::Trace::default(),
        discovery: None,
        mdplus: None,
        mdplus_off: None,
        patch_title: None,
        content: Vec::new(),
        locator: source.into(),
        key,
        files,
        board,
        svp_cartridge_boot: false,
        family: resolution.family,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Odyssey2(Box::new(start)),
        // No cartridge of this family keeps a save.
        save_enabled: false,
        bytes,
    })
}

/// The cartridge line of the settings page and the library, and whether it
/// states a problem.
pub(crate) fn cartridge_status(bytes: &[u8]) -> (String, bool) {
    use rt::Board;
    match rt::cartridge(bytes) {
        Ok(cartridge) => {
            let board = match cartridge.board() {
                Board::Standard => "Standard cartridge",
                Board::DecodesA10 | Board::DecodesA10Padded => "3 KiB bank cartridge",
                Board::DataReadable => "Data-readable cartridge",
                Board::Latched => "Latched cartridge",
            };
            (format!("{board} · {} KiB", bytes.len() / 1024), false)
        }
        Err(error) => (error.to_string(), true),
    }
}

/// The states of a game in the library. With a speech ROM attached their stem
/// also needs the size of the program dump, so this may read the file.
pub(crate) fn library_files(
    folders: &Folders,
    config: &Config,
    key: &str,
    source: Option<&Source>,
) -> GameFiles {
    let speech = Attachment::stored(config, key, SLOTS[0].role);
    let program = source
        .filter(|_| matches!(speech, Ok(Some(_))))
        .and_then(|source| read_image("cartridge", source).ok());
    match program {
        Some(program) => state_files(
            folders,
            config,
            &rt::slot_stem(config, key, &program.payload),
        ),
        None => super::own_save_files(folders, config, Family::Odyssey2, key),
    }
}

/// The files under a stem, which starts with the family's key.
fn state_files(folders: &Folders, config: &Config, stem: &str) -> GameFiles {
    let game = stem.strip_prefix("odyssey2-").unwrap_or(stem);
    super::own_save_files(folders, config, Family::Odyssey2, game)
}

/// A headless session with the same settings and ROMs.
///
/// # Errors
/// Returns console ROM, speech ROM or cartridge errors.
pub(crate) fn headless(config: &Config, key: &str, rom: &[u8]) -> io::Result<Odyssey2Session> {
    let speech = speech_rom(config, key).map_err(|problem| io::Error::other(problem.summary))?;
    let bios_dir = crate::bios::path(config, crate::bios::FOLDER).unwrap_or(Path::new(""));
    Odyssey2Start::new(config, key, bios_dir, speech)
        .map_err(io::Error::other)?
        .boot(rom)
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_content::{Family, FamilyProvenance};
    use top_ui::game_list::System;

    fn refused(config: &Config, bytes: Vec<u8>) -> Problem {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cart.o2");
        std::fs::write(&path, &bytes).unwrap();
        let resolution = FamilyResolution {
            family: Family::Odyssey2,
            provenance: FamilyProvenance::Extension,
            conflicting_hints: false,
        };
        let folders = Folders::legacy(dir.path().to_path_buf());
        let source = Source::file(&path);
        *stage(config, &folders, source, "key".into(), bytes, resolution)
            .err()
            .expect("no console ROM here")
            .problem
    }

    #[test]
    fn a_launch_without_the_console_rom_names_it_and_points_to_the_settings() {
        let mut config = Config::default();
        let problem = refused(&config, vec![0; 2048]);
        assert!(problem.firmware);
        assert_eq!(problem.firmware_system, Some(System::Odyssey2));
        let sha1 = |slot| top_content::firmware::odyssey2::sha1(slot).unwrap();
        let text = problem.message();
        assert!(text.contains(sha1(Slot::Odyssey2Firmware)), "{text}");
        assert!(text.contains("1024") || text.contains("1,024"), "{text}");

        config
            .options
            .insert(ODYSSEY2_MODEL_KEY.into(), "c52".into());
        let problem = refused(&config, vec![0; 2048]);
        assert!(problem.message().contains(sha1(Slot::C52Firmware)));
    }

    #[test]
    fn the_roms_of_the_voice_are_shown_only_while_a_game_has_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        let shown = |config: &Config, system| {
            let page = crate::bios::page(config, dir.path());
            crate::bios::shown_page(&page, system, config)
                .rows
                .iter()
                .filter(|row| row.key.starts_with("odyssey2-voice"))
                .count()
        };
        assert_eq!(shown(&config, None), 0);
        assert_eq!(shown(&config, Some(System::Odyssey2)), 0);
        let game = config.game_options.entry("key".into()).or_default();
        game.insert(ODYSSEY2_VOICE_KEY.into(), "on".into());
        assert_eq!(shown(&config, None), 2);
        assert_eq!(shown(&config, Some(System::Odyssey2)), 2);
        assert_eq!(shown(&config, Some(System::Lynx)), 0);

        config.game_options.clear();
        config
            .options
            .insert(ODYSSEY2_VOICE_KEY.into(), "on".into());
        assert_eq!(shown(&config, None), 2);
    }

    #[test]
    fn check_speech_rejects_empty_and_oversized_files() {
        use crate::load_error::ProblemKind;
        let max = top_core::odyssey2::CARTRIDGE_SPEECH_MAX_LEN;
        assert!(matches!(
            check_speech(&[]).unwrap_err().kind,
            ProblemKind::Odyssey2SpeechSize(0)
        ));
        assert!(matches!(
            check_speech(&vec![0; max + 1]).unwrap_err().kind,
            ProblemKind::Odyssey2SpeechSize(len) if len == max + 1
        ));
        assert!(check_speech(&vec![0; top_core::odyssey2::CARTRIDGE_SPEECH_LEN]).is_ok());
    }

    #[test]
    fn speech_refusal_names_role_length_and_sha1_without_a_path() {
        let missing = Problem::odyssey2_speech(rt::SpeechRomError {
            role: top_content::odyssey2::SPEECH_ROLE,
            expected_len: 16_384,
            expected_sha1: "37f33d79ffd1739d7c2f226b010a1eac28d74ca0",
            found: None,
        });
        let text = missing.message();
        assert!(
            text.contains("speech")
                && text.contains("16384 bytes")
                && text.contains("37f33d79ffd1739d7c2f226b010a1eac28d74ca0"),
            "{text}"
        );

        let wrong = Problem::odyssey2_speech(rt::SpeechRomError {
            role: top_content::odyssey2::SPEECH_ROLE,
            expected_len: 16_384,
            expected_sha1: "37f33d79ffd1739d7c2f226b010a1eac28d74ca0",
            found: Some((16, "060423bcda89ed565177ce4c0ec5b1e57bc284ed".into())),
        });
        let text = wrong.message();
        assert!(
            text.contains("speech")
                && text.contains("16384 bytes")
                && text.contains("37f33d79ffd1739d7c2f226b010a1eac28d74ca0")
                && text.contains("16 bytes")
                && text.contains("060423bcda89ed565177ce4c0ec5b1e57bc284ed"),
            "{text}"
        );
    }

    #[test]
    fn library_files_follow_the_speech_attachment() {
        let file_name = |files: &GameFiles| {
            files.slots[0]
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned()
        };
        let dir = tempfile::tempdir().unwrap();
        let program = vec![0xa1; 0x1000];
        let speech = vec![0xb2; 0x4000];
        let program_path = dir.path().join("cart.o2");
        let speech_path = dir.path().join("speech.bin");
        std::fs::write(&program_path, &program).unwrap();
        std::fs::write(&speech_path, &speech).unwrap();
        let source = Source::file(&program_path);
        let key = crate::game_key(&program);
        let folders = Folders::legacy(dir.path().to_path_buf());
        let mut config = Config::default();

        let plain = file_name(&library_files(&folders, &config, &key, Some(&source)));
        assert_eq!(plain, format!("odyssey2-{key}.slot1.state"));

        let found = read_image(SLOTS[0].role, &Source::file(&speech_path)).unwrap();
        assert!(Attachment::new(found.medium, &found.source).store(&mut config, &key));
        let attached = file_name(&library_files(&folders, &config, &key, Some(&source)));
        assert_ne!(attached, plain);
        assert!(attached.starts_with("odyssey2-set-"), "{attached}");
    }

    #[test]
    fn a_dump_of_another_length_is_refused_before_the_console_rom() {
        let problem = refused(&Config::default(), vec![0; 1000]);
        assert!(!problem.firmware && problem.summary.contains("1000"));
    }
}
