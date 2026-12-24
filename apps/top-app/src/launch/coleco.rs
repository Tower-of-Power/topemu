// SPDX-License-Identifier: MPL-2.0
//! Starting a `ColecoVision` cartridge (ADR-0045).
//!
//! The board follows from the image's size and header position. The console's
//! ROM is always needed. The controllers can change while the game runs.

use std::{io, num::NonZeroU64, path::Path, sync::Arc};

use top_content::{FamilyResolution, Source, firmware::Slot};
use top_i18n::t;
pub(crate) use top_runtime::launch::coleco::{PORT_KEYS, option_schema, visible_when};
use top_runtime::{
    Clock, Runtime, RuntimeOptions,
    config::Config,
    launch::coleco::{self as rt, BoardKind, SelectedFirmware},
};
use top_session::ColecoSession;
use top_ui::settings::DataFolder;

use super::{BoardStatus, Launch, Refusal, Staged};
use crate::{
    folders::{Folders, GameFiles},
    load_error::{self, Problem},
};

/// Read one setting, the game's own value before the value for all games.
fn option<'a>(config: &'a Config, key: &str, name: &str) -> Option<&'a str> {
    config
        .game_options
        .get(key)
        .and_then(|game| game.get(name))
        .or_else(|| config.options.get(name))
        .map(String::as_str)
}

/// The device ids of the two connectors.
pub(crate) fn devices(config: &Config, key: &str) -> [u32; 2] {
    rt::devices(PORT_KEYS.map(|name| option(config, key, name)))
}

fn firmware(config: &Config, bios_dir: &Path) -> Result<SelectedFirmware, Problem> {
    rt::firmware(crate::bios::path(config, Slot::ColecoBios.key()), bios_dir)
        .map_err(Problem::coleco_firmware)
}

/// The cartridge board in plain words, or why the image fits none.
fn board_label(image: &[u8]) -> Result<String, Problem> {
    let board = rt::cartridge(image).map_err(Problem::coleco_cartridge)?;
    let size = image.len().div_ceil(1024).to_string();
    Ok(match board.kind() {
        Some(BoardKind::MegaCart) => t!("coleco-board-megacart", size = size.as_str()),
        Some(BoardKind::Activision) => t!("coleco-board-activision", size = size.as_str()),
        Some(BoardKind::Standard) | None => t!("coleco-board-standard", size = size.as_str()),
    })
}

/// Cartridge summary for the Game settings page.
pub(crate) fn cartridge_status(image: &[u8]) -> (String, bool) {
    match board_label(image) {
        Ok(label) => (label, false),
        Err(problem) => (problem.summary, true),
    }
}

/// Everything a start needs beyond the file.
#[derive(Clone)]
pub(crate) struct ColecoStart {
    devices: [u32; 2],
    firmware: SelectedFirmware,
}

impl ColecoStart {
    pub(super) fn diagnostic_firmware(&self) -> crate::diagnostic_log::Firmware {
        crate::diagnostic_log::Firmware::File("ColecoVision BIOS", self.firmware.path.clone())
    }

    fn boot(&self, image: &[u8]) -> io::Result<ColecoSession> {
        rt::boot_session(
            image,
            Arc::clone(&self.firmware.bytes),
            self.devices,
            NonZeroU64::MIN,
        )
    }

    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        image: Vec<u8>,
    ) -> io::Result<(Runtime, top_runtime::FrameReceiver)> {
        let start = self.clone();
        Runtime::spawn_with(clock, None, options, move |_| start.boot(&image))
    }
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
    let label = board_label(&bytes).map_err(refuse)?;
    let start = ColecoStart {
        devices: devices(config, &key),
        firmware: firmware(config, &folders.path(DataFolder::Bios, config)).map_err(refuse)?,
    };
    // A trial boot, so that a refusal leaves the running game alone.
    start
        .boot(&bytes)
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;
    folders
        .game(config, &key, Some(&source.title()))
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;
    let files = save_files(folders, config, &key);
    Ok(Staged {
        trace: crate::load_trace::Trace::default(),
        discovery: None,
        mdplus: None,
        mdplus_off: None,
        patch_title: None,
        content: Vec::new(),
        source,
        key,
        files,
        board: BoardStatus {
            short: label.clone(),
            full: label,
            ..super::system_status(resolution)
        },
        svp_cartridge_boot: false,
        family: resolution.family,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Coleco(Box::new(start)),
        // The EEPROM of one board is not kept in a file yet.
        save_enabled: false,
        bytes,
    })
}

/// Savestate paths of one game. The save path is never written.
pub(crate) fn save_files(folders: &Folders, config: &Config, key: &str) -> GameFiles {
    let saves = folders.path(DataFolder::Saves, config);
    let states = folders.path(DataFolder::States, config);
    GameFiles {
        save: saves.join(format!("coleco-{key}.sav")),
        slots: std::array::from_fn(|i| states.join(format!("coleco-{key}.slot{}.state", i + 1))),
        notice: None,
    }
}

/// A headless session with the same firmware and settings.
///
/// # Errors
/// Returns cartridge, firmware or boot errors.
pub(crate) fn headless(config: &Config, key: &str, image: &[u8]) -> io::Result<ColecoSession> {
    let bios_dir = crate::bios::path(config, crate::bios::FOLDER).unwrap_or(Path::new(""));
    let firmware =
        firmware(config, bios_dir).map_err(|problem| io::Error::other(problem.summary))?;
    ColecoStart {
        devices: devices(config, key),
        firmware,
    }
    .boot(image)
}

#[cfg(test)]
mod tests {
    use top_content::{Family, FamilyProvenance};
    use top_ui::game_list::System;

    use super::*;
    use crate::load_error::ProblemKind;

    fn stage_file(dir: &Path, bytes: Vec<u8>) -> Refusal {
        let path = dir.join("cart.col");
        std::fs::write(&path, &bytes).unwrap();
        stage(
            &Config::default(),
            &Folders::legacy(dir.to_path_buf()),
            Source::file(&path),
            crate::game_key(&bytes),
            bytes,
            FamilyResolution {
                family: Family::ColecoVision,
                provenance: FamilyProvenance::Extension,
                conflicting_hints: false,
            },
        )
        .err()
        .expect("nothing starts without the console's ROM")
    }

    #[test]
    fn a_cartridge_without_the_console_rom_points_to_its_bios_row() {
        let dir = tempfile::tempdir().unwrap();
        let mut image = vec![0; 0x2000];
        image[..2].copy_from_slice(&[0xaa, 0x55]);
        let refusal = stage_file(dir.path(), image);
        assert_eq!(refusal.problem.firmware_system, Some(System::ColecoVision));
        assert!(matches!(
            refusal.problem.kind,
            ProblemKind::ColecoFirmware(rt::FirmwareError::Missing)
        ));
    }

    #[test]
    fn an_image_without_a_board_is_refused_before_the_firmware_check() {
        let dir = tempfile::tempdir().unwrap();
        let refusal = stage_file(dir.path(), vec![0; 0xc001]);
        assert!(!refusal.problem.firmware);
        assert!(matches!(
            refusal.problem.kind,
            ProblemKind::ColecoCartridge(_)
        ));
    }

    #[test]
    fn a_games_own_controllers_win_over_the_shared_ones() {
        let mut config = Config::default();
        config.options.insert(PORT_KEYS[0].into(), "driving".into());
        let shared = devices(&config, "game");
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(PORT_KEYS[0].into(), "none".into());
        assert_ne!(devices(&config, "game"), shared);
        assert_eq!(devices(&config, "other"), shared);
    }
}
