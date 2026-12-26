// SPDX-License-Identifier: MPL-2.0
//! Starting a `ColecoVision` cartridge (ADR-0045).
//!
//! The board follows from the image's size and header position. The console's
//! ROM is always needed.

use std::{io, num::NonZeroU64, path::Path};

use top_content::{Family, FamilyResolution, Source, firmware::Slot};
use top_i18n::t;
use top_runtime::{
    Clock, Runtime, RuntimeOptions,
    config::Config,
    launch::coleco::{self as rt, BoardKind, SelectedFirmware},
};
use top_session::ColecoSession;
use top_ui::settings::DataFolder;

use super::{BoardStatus, Launch, Refusal, Staged};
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

/// The cartridge board in plain words, or why the image fits none.
#[allow(clippy::result_large_err)] // Cold launch-error path.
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
    firmware: SelectedFirmware,
}

impl ColecoStart {
    pub(super) fn diagnostic_firmware(&self) -> crate::diagnostic_log::Firmware {
        crate::diagnostic_log::Firmware::File("ColecoVision BIOS", self.firmware.path.clone())
    }

    fn boot(&self, image: &[u8]) -> io::Result<ColecoSession> {
        rt::boot_session(image, &self.firmware, NonZeroU64::MIN)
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
    let files = super::own_save_files(folders, config, Family::Coleco, &key);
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
        family: resolution.family,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Coleco(Box::new(start)),
        // The EEPROM of one board is not kept in a file yet.
        save_enabled: false,
        bytes,
    })
}

/// A headless session with the same firmware and settings.
///
/// # Errors
/// Returns cartridge, firmware or boot errors.
pub(crate) fn headless(config: &Config, image: &[u8]) -> io::Result<ColecoSession> {
    let bios_dir = crate::bios::path(config, crate::bios::FOLDER).unwrap_or(Path::new(""));
    let firmware = firmware(config, &crate::game_key(image), bios_dir)
        .map_err(|problem| io::Error::other(problem.summary))?;
    ColecoStart { firmware }.boot(image)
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
