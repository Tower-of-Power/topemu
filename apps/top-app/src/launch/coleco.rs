// SPDX-License-Identifier: MPL-2.0
//! Starting a `ColecoVision` cartridge (ADR-0045).
//!
//! The board follows from the image's size and header position. The console's
//! ROM is always needed.

use std::{
    io,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use top_content::{Family, FamilyResolution, Source, firmware::Slot};
use top_i18n::t;
use top_runtime::{
    Clock, Runtime, RuntimeOptions,
    config::Config,
    launch::coleco::{self as rt, BoardKind, SelectedFirmware},
};
use top_session::ColecoSession;
use top_ui::settings::DataFolder;

use super::{
    BoardStatus, Launch, Refusal, Staged,
    unfit_save::{self, UnfitSave},
};
use crate::{
    folders::Folders,
    load_error::{self, Problem},
};

#[allow(clippy::result_large_err)] // Cold launch-error path.
fn firmware(config: &Config, key: &str, bios_dir: &Path) -> Result<SelectedFirmware, Problem> {
    let profile = rt::profile(super::pbc_option(config, key, rt::VIDEO_KEY));
    let slot = Slot::for_coleco(profile.video());
    rt::firmware(profile, crate::bios::path(config, slot.key()), bios_dir)
        .map_err(Problem::coleco_firmware)
}

fn hardware(config: &Config, key: &str) -> rt::Hardware {
    rt::Hardware::from_options(|name| super::pbc_option(config, key, name))
}

/// The cartridge board in plain words.
fn board_label(board: &rt::Cartridge, len: usize) -> String {
    let size = len.div_ceil(1024).to_string();
    match board.kind() {
        Some(BoardKind::MegaCart) => t!("coleco-board-megacart", size = size.as_str()),
        Some(BoardKind::Activision) => t!("coleco-board-activision", size = size.as_str()),
        Some(BoardKind::Standard) | None => t!("coleco-board-standard", size = size.as_str()),
    }
}

/// Cartridge summary for the Game settings page.
pub(crate) fn cartridge_status(config: &Config, key: &str, image: &[u8]) -> (String, bool) {
    match hardware(config, key).cartridge(image) {
        Ok(board) => (board_label(&board, image.len()), false),
        Err(error) => (Problem::coleco_cartridge(error).summary, true),
    }
}

/// Everything a start needs beyond the file.
#[derive(Clone)]
pub(crate) struct ColecoStart {
    firmware: SelectedFirmware,
    hardware: rt::Hardware,
    pub(super) unfit: Option<UnfitSave>,
}

impl ColecoStart {
    pub(super) fn diagnostic_firmware(&self) -> crate::diagnostic_log::Firmware {
        crate::diagnostic_log::Firmware::File("ColecoVision BIOS", self.firmware.path.clone())
    }

    fn boot(&self, image: &[u8]) -> io::Result<ColecoSession> {
        Ok(rt::open(image, &self.firmware, self.hardware, None, NonZeroU64::MIN)?.session)
    }

    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        saves: Option<PathBuf>,
        options: RuntimeOptions,
        image: Vec<u8>,
    ) -> io::Result<(Runtime, top_runtime::FrameReceiver)> {
        let start = self.clone();
        let saves = saves.map(|path| unfit_save::folder(path, self.unfit.as_ref()));
        Runtime::spawn_with(clock, None, options, move |_| {
            rt::open(
                &image,
                &start.firmware,
                start.hardware,
                saves,
                NonZeroU64::MIN,
            )
        })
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
    let hardware = hardware(config, &key);
    let board = hardware
        .cartridge(&bytes)
        .map_err(|error| refuse(Problem::coleco_cartridge(error)))?;
    let label = board_label(&board, bytes.len());
    let part = board.eeprom();
    let files = super::own_save_files(folders, config, Family::Coleco, &key);
    let start = ColecoStart {
        hardware,
        unfit: match part {
            Some(part) => UnfitSave::find(&files.save, part.capacity())
                .map_err(|error| refuse(load_error::from_start(&error, &files.save)))?,
            None => None,
        },
        firmware: firmware(config, &key, &folders.path(DataFolder::Bios, config))
            .map_err(refuse)?,
    };
    // A trial boot, so that a refusal leaves the running game alone.
    start
        .boot(&bytes)
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;
    folders
        .game(config, &key, Some(&source.title()))
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;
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
        board: BoardStatus {
            short: label.clone(),
            full: label,
            ..super::system_status(resolution)
        },
        svp_cartridge_boot: false,
        movie: None,
        family: resolution.family,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Coleco(Box::new(start)),
        save_enabled: part.is_some(),
        bytes,
    })
}

/// A headless session with the same firmware and settings.
///
/// # Errors
/// Returns cartridge, firmware or boot errors.
pub(crate) fn headless(config: &Config, image: &[u8]) -> io::Result<ColecoSession> {
    let bios_dir = crate::bios::path(config, crate::bios::FOLDER).unwrap_or(Path::new(""));
    let key = crate::game_key(image);
    let firmware =
        firmware(config, &key, bios_dir).map_err(|problem| io::Error::other(problem.summary))?;
    Ok(rt::open(
        image,
        &firmware,
        hardware(config, &key),
        None,
        NonZeroU64::MIN,
    )?
    .session)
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
                family: Family::Coleco,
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
        assert_eq!(refusal.problem.firmware_system, Some(System::Coleco));
        assert!(matches!(
            refusal.problem.kind,
            ProblemKind::ColecoFirmware(rt::FirmwareError::Missing(Slot::ColecoBios))
        ));
    }

    #[test]
    fn game_profile_selects_its_own_bios_before_the_console_default() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wrong.bin");
        std::fs::write(&path, [0; 8192]).unwrap();
        let mut config = Config::default();
        config.options.insert(rt::VIDEO_KEY.into(), "pal".into());
        crate::bios::set_path(&mut config, Slot::ColecoPalBios.key(), path.to_str());
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(rt::VIDEO_KEY.into(), "ntsc".into());
        assert!(matches!(
            firmware(&config, "other", dir.path()).unwrap_err().kind,
            ProblemKind::ColecoFirmware(rt::FirmwareError::Unusable(Slot::ColecoPalBios, _))
        ));
        assert!(matches!(
            firmware(&config, "game", dir.path()).unwrap_err().kind,
            ProblemKind::ColecoFirmware(rt::FirmwareError::Missing(Slot::ColecoBios))
        ));
    }

    #[test]
    fn game_board_override_leaves_other_cartridges_on_automatic() {
        let mut config = Config::default();
        config.options.insert(rt::BOARD_KEY.into(), "auto".into());
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(rt::BOARD_KEY.into(), "24c08".into());
        let mut image = vec![0; 65536];
        image[..2].copy_from_slice(&[0x55, 0xaa]);
        let board = |key| hardware(&config, key).cartridge(&image).unwrap();
        assert_eq!(board("game").eeprom().unwrap().capacity(), 1024);
        assert!(board("other").eeprom().is_none());
        assert!(cartridge_status(&config, "game", &image[..8192]).1);
        assert!(!cartridge_status(&config, "other", &image[..8192]).1);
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
}
