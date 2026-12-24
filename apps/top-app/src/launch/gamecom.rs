// SPDX-License-Identifier: MPL-2.0
//! Starting a Game.com cartridge (ADR-0052). The console needs its two own
//! ROM images; a launch without them is refused and names what is missing.
//! The model is read when the game starts, the colours apply at once.

use std::{io, num::NonZeroU64, path::Path};

use top_content::{FamilyResolution, Source};
use top_host_api::{OptionCategory, OptionDef};
use top_i18n::t;
use top_runtime::{Clock, Runtime, RuntimeOptions, config::Config, launch::gamecom as rt};
use top_session::gamecom::{Cartridge, CartridgeError, Model};
use top_session::{
    GAMECOM_MODEL_KEY, GAMECOM_PALETTE_KEY, GamecomFirmware, GamecomPalette, GamecomSession,
    gamecom_option_schema,
};
use top_ui::settings::DataFolder;

use super::{BoardStatus, Launch, Refusal, Staged};
use crate::{
    diagnostic_log::Firmware,
    folders::{Folders, GameFiles},
    load_error::{self, Problem},
};

const GENERAL: &str = "general";

/// Read one setting, the game's own value before the value for all games.
fn option<'a>(config: &'a Config, key: &str, name: &str) -> Option<&'a str> {
    config
        .game_options
        .get(key)
        .and_then(|game| game.get(name))
        .or_else(|| config.options.get(name))
        .map(String::as_str)
}

fn model(config: &Config, key: &str) -> Model {
    match option(config, key, GAMECOM_MODEL_KEY) {
        Some("pocket_pro") => Model::PocketPro,
        _ => Model::Original,
    }
}

const fn model_label(model: Model) -> &'static str {
    match model {
        Model::Original => "Game.com",
        Model::PocketPro => "Game.com Pocket Pro",
    }
}

/// The rows of the Game.com settings page.
pub(crate) fn options() -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let mut rows = gamecom_option_schema();
    for row in &mut rows {
        let (page, help) = if row.key == GAMECOM_MODEL_KEY {
            (
                GENERAL,
                "The console that runs the game. It changes the next time the game starts.",
            )
        } else {
            ("video", "The colors of the five shades of the screen.")
        };
        row.category = Some(page.into());
        help.clone_into(&mut row.description);
    }
    let general = OptionCategory {
        key: GENERAL.into(),
        label: "General".into(),
        description: String::new(),
    };
    (vec![general], rows)
}

/// Everything a start needs beyond the file.
#[derive(Clone)]
pub(crate) struct GamecomStart {
    model: Model,
    palette: GamecomPalette,
    firmware: GamecomFirmware,
    /// The files of the internal ROM and the system ROM.
    paths: [std::path::PathBuf; 2],
}

impl GamecomStart {
    #[allow(clippy::result_large_err)] // Cold launch-error path.
    fn new(config: &Config, key: &str, bios_dir: &Path) -> Result<Self, Problem> {
        let (firmware, paths) =
            rt::resolve_firmware(|slot| crate::bios::path(config, slot.key()), bios_dir)
                .map_err(Problem::gamecom_firmware)?;
        Ok(Self {
            model: model(config, key),
            palette: option(config, key, GAMECOM_PALETTE_KEY)
                .and_then(GamecomPalette::from_key)
                .unwrap_or_default(),
            firmware,
            paths,
        })
    }

    pub(super) const fn model_label(&self) -> &'static str {
        model_label(self.model)
    }

    pub(super) fn diagnostic_firmware(&self) -> [Firmware; 2] {
        let [internal, system] = self.paths.clone();
        [
            Firmware::File("Game.com internal ROM", internal),
            Firmware::File("Game.com system ROM", system),
        ]
    }

    fn boot(&self, bytes: &[u8]) -> io::Result<GamecomSession> {
        GamecomSession::boot(
            self.model,
            self.firmware.clone(),
            Some(bytes.into()),
            self.palette,
            NonZeroU64::MIN,
        )
        .map_err(|error| io::Error::other(error.to_string()))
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

#[allow(clippy::result_large_err)] // Cold launch-error path.
fn check_cartridge(bytes: &[u8]) -> Result<(), Problem> {
    match Cartridge::new(bytes.into()) {
        Ok(_) => Ok(()),
        Err(error) => Err(Problem::gamecom_cartridge(error)),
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
    check_cartridge(&bytes).map_err(&refuse)?;
    let start = GamecomStart::new(config, &key, &folders.path(DataFolder::Bios, config))
        .map_err(&refuse)?;
    // A trial boot, so that a refusal leaves the running game alone.
    start
        .boot(&bytes)
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;
    folders
        .game(config, &key, Some(&source.title()))
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;

    let files = save_files(folders, config, &key);
    let label = start.model_label();
    let board = BoardStatus {
        short: label.into(),
        full: label.into(),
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
        launch: Launch::Gamecom(Box::new(start)),
        // The console's own memory lives in the saved state (U-4451).
        save_enabled: false,
        bytes,
    })
}

/// Savestate paths of one game. No cartridge of this console keeps a save, so
/// the save path is never written.
pub(crate) fn save_files(folders: &Folders, config: &Config, key: &str) -> GameFiles {
    let saves = folders.path(DataFolder::Saves, config);
    let states = folders.path(DataFolder::States, config);
    GameFiles {
        save: saves.join(format!("gamecom-{key}.sav")),
        slots: std::array::from_fn(|i| states.join(format!("gamecom-{key}.slot{}.state", i + 1))),
        notice: None,
    }
}

/// A headless session with the same settings and firmware choice.
///
/// # Errors
/// Returns cartridge, firmware or boot errors.
pub(crate) fn headless(config: &Config, key: &str, rom: &[u8]) -> io::Result<GamecomSession> {
    let refused = |problem: Problem| io::Error::other(problem.summary);
    check_cartridge(rom).map_err(refused)?;
    let bios_dir = crate::bios::path(config, crate::bios::FOLDER).unwrap_or(Path::new(""));
    GamecomStart::new(config, key, bios_dir)
        .map_err(refused)?
        .boot(rom)
}

/// The words for a cartridge image the slot cannot hold.
pub(crate) fn cartridge_text(locale: &top_i18n::LocaleSnapshot, error: CartridgeError) -> String {
    match error {
        CartridgeError::Empty => t!(locale => "error-gamecom-cart-empty"),
        CartridgeError::TooLarge(len) | CartridgeError::NotPowerOfTwo(len) => {
            t!(locale => "error-gamecom-cart-size", size = len.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use top_content::{Family, FamilyProvenance, firmware::gamecom::IMAGES};
    use top_ui::game_list::System;

    use super::*;

    fn stage_file(config: &Config, dir: &Path, bytes: Vec<u8>) -> Result<Staged, Refusal> {
        let path = dir.join("cart.tgc");
        std::fs::write(&path, &bytes).unwrap();
        let key = crate::game_key(&bytes);
        let resolution = FamilyResolution {
            family: Family::Gamecom,
            provenance: FamilyProvenance::Extension,
            conflicting_hints: false,
        };
        let folders = Folders::legacy(dir.to_path_buf());
        stage(
            config,
            &folders,
            Source::file(&path),
            key,
            bytes,
            resolution,
        )
    }

    #[test]
    fn a_launch_without_firmware_names_both_images() {
        let dir = tempfile::tempdir().unwrap();
        let refusal = stage_file(&Config::default(), dir.path(), vec![0; 0x8000])
            .err()
            .expect("no firmware in an empty folder");
        let problem = refusal.problem;
        assert!(problem.firmware);
        assert_eq!(problem.firmware_system, Some(System::Gamecom));
        for (_, image) in IMAGES {
            assert!(problem.summary.contains(image.sha1), "{}", problem.summary);
            assert!(problem.summary.contains(&image.len.to_string()));
        }
        let folder = dir.path().to_string_lossy();
        assert!(!problem.summary.contains(&*folder));
    }

    #[test]
    fn an_odd_sized_cartridge_is_refused_before_the_firmware() {
        let dir = tempfile::tempdir().unwrap();
        let refusal = stage_file(&Config::default(), dir.path(), vec![0; 0x8001])
            .err()
            .expect("not a cartridge size");
        assert!(!refusal.problem.firmware);
        assert!(refusal.problem.summary.contains("32769"));
    }

    #[test]
    fn a_games_own_model_wins_over_the_general_one() {
        let mut config = Config::default();
        assert_eq!(model(&config, "game"), Model::Original);
        config
            .options
            .insert(GAMECOM_MODEL_KEY.into(), "pocket_pro".into());
        assert_eq!(model(&config, "game"), Model::PocketPro);
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(GAMECOM_MODEL_KEY.into(), "original".into());
        assert_eq!(model(&config, "game"), Model::Original);
        assert_eq!(model(&config, "other"), Model::PocketPro);
    }
}
