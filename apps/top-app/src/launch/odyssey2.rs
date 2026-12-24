// SPDX-License-Identifier: MPL-2.0
//! Starting an Odyssey² or Videopac cartridge (ADR-0048).

use std::{io, path::Path};

use top_content::{FamilyResolution, Source, firmware::Slot};
use top_runtime::{
    Clock, Runtime, RuntimeOptions,
    config::Config,
    launch::odyssey2::{self as rt, ODYSSEY2_MODEL_KEY, Odyssey2FirmwareError, Odyssey2Launch},
};
use top_session::{Odyssey2Session, odyssey2::ODYSSEY2_SWAP_JOYSTICKS_KEY};
use top_ui::settings::DataFolder;

use super::{BoardStatus, Launch, Refusal, Staged};
use crate::{
    folders::{Folders, GameFiles},
    load_error::{self, Problem},
};

/// A console ready to start.
#[derive(Clone)]
pub(crate) struct Odyssey2Start(Odyssey2Launch);

impl Odyssey2Start {
    fn new(config: &Config, key: &str, bios_dir: &Path) -> Result<Self, Odyssey2FirmwareError> {
        Odyssey2Launch::new(
            rt::model(option(config, key, ODYSSEY2_MODEL_KEY)),
            option(config, key, ODYSSEY2_SWAP_JOYSTICKS_KEY) == Some("on"),
            |slot| crate::bios::path(config, slot.key()),
            bios_dir,
        )
        .map(Self)
    }

    pub(super) fn model_name(&self) -> &'static str {
        rt::model_name(self.0.model())
    }

    /// The console ROMs are identified by content, so a log names them the
    /// same way.
    pub(super) fn diagnostic_firmware(&self) -> [crate::diagnostic_log::Firmware; 2] {
        [
            top_content::firmware::odyssey2::firmware_slot(self.0.model()),
            Slot::Odyssey2Characters,
        ]
        .map(|slot| {
            crate::diagnostic_log::Firmware::Known(
                crate::bios::slot_label(slot).0.into(),
                format!(
                    "SHA-1 {}",
                    top_content::firmware::odyssey2::sha1(slot).unwrap_or("")
                ),
            )
        })
    }

    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        bytes: Vec<u8>,
    ) -> io::Result<(Runtime, top_runtime::FrameReceiver)> {
        let start = self.clone();
        Runtime::spawn_with(clock, None, options, move |_| start.0.boot(&bytes))
    }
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
    // A dump that fits no board is refused before the console ROMs are asked
    // for: they would not help.
    rt::cartridge(&bytes)
        .map_err(|error| refuse(Problem::new(error.to_string(), "Odyssey² cartridge length")))?;
    let start = Odyssey2Start::new(config, &key, &folders.path(DataFolder::Bios, config))
        .map_err(|error| refuse(Problem::odyssey2_firmware(error)))?;
    // A trial boot, so that a refusal leaves the running game alone.
    start
        .0
        .boot(&bytes)
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;
    folders
        .game(config, &key, Some(&source.title()))
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;

    let files = save_files(folders, config, &key);
    let board = BoardStatus {
        short: cartridge_status(&bytes).0,
        full: format!("{} · {}", start.model_name(), cartridge_status(&bytes).0),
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

/// Savestate paths of one game. No cartridge saves, so the save path is never
/// written.
pub(crate) fn save_files(folders: &Folders, config: &Config, key: &str) -> GameFiles {
    let saves = folders.path(DataFolder::Saves, config);
    let states = folders.path(DataFolder::States, config);
    GameFiles {
        save: saves.join(format!("odyssey2-{key}.sav")),
        slots: std::array::from_fn(|i| states.join(format!("odyssey2-{key}.slot{}.state", i + 1))),
        notice: None,
    }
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

/// A headless session with the same settings and ROMs.
///
/// # Errors
/// Returns console ROM or cartridge errors.
pub(crate) fn headless(config: &Config, key: &str, rom: &[u8]) -> io::Result<Odyssey2Session> {
    let bios_dir = crate::bios::path(config, crate::bios::FOLDER).unwrap_or(Path::new(""));
    Odyssey2Start::new(config, key, bios_dir)
        .map_err(io::Error::other)?
        .0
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
    fn a_dump_of_another_length_is_refused_before_the_console_rom() {
        let problem = refused(&Config::default(), vec![0; 1000]);
        assert!(!problem.firmware && problem.summary.contains("1000"));
    }
}
