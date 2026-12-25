// SPDX-License-Identifier: MPL-2.0
//! Starting a Game.com cartridge (ADR-0052). The console needs its two own
//! ROM images; a launch without them is refused and names what is missing.
//! The model is read when the game starts, the colours apply at once.

use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use top_content::{Family, FamilyResolution, MediumId, Profile, Source};
use top_host_api::{OptionCategory, OptionDef};
use top_i18n::t;
use top_runtime::{
    Clock, Runtime, RuntimeOptions,
    attachment::{Attachment, Change, Placed, image_medium, read_image, slot_stem},
    config::Config,
    launch::gamecom::{self as rt, model},
    save_media::SaveFolder,
};
use top_session::gamecom::{Cartridge, CartridgeError, EXTENDED_RAM_LEN, Model};
use top_session::{
    GAMECOM_MODEL_KEY, GAMECOM_PALETTE_KEY, GamecomFirmware, GamecomPalette, gamecom_option_schema,
};
use top_ui::settings::DataFolder;

use super::{
    BoardStatus, Launch, Refusal, Staged,
    unfit_save::{self, UnfitSave},
};
use crate::{
    attached::{self, Slot},
    diagnostic_log::Firmware,
    folders::{Folders, GameFiles},
    load_error::{self, Problem},
};

const GENERAL: &str = "general";

/// The role of the game's own cartridge.
const FIRST: &str = "cartridge";

/// The first slot holds the game itself. The Pocket Pro has no second one.
pub(crate) const SLOTS: &[Slot] = &[Slot {
    family: Family::Gamecom,
    role: "cartridge.2",
    label: "library-slot-gamecom-second",
}];

/// Read one setting, the game's own value before the value for all games.
fn option<'a>(config: &'a Config, key: &str, name: &str) -> Option<&'a str> {
    config
        .game_options
        .get(key)
        .and_then(|game| game.get(name))
        .or_else(|| config.options.get(name))
        .map(String::as_str)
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
    paths: [PathBuf; 2],
    /// The cartridge the player put in the second slot.
    second: Option<Arc<[u8]>>,
    pub(super) unfit: Option<UnfitSave>,
}

impl GamecomStart {
    #[allow(clippy::result_large_err)] // Cold launch-error path.
    fn new(
        config: &Config,
        key: &str,
        bios_dir: &Path,
        second: Option<Arc<[u8]>>,
    ) -> Result<Self, Problem> {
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
            second,
            unfit: None,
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

    /// Switches the console on. `saves` is the folder of save files. Without one
    /// its memory is new and nothing is saved.
    fn boot(&self, bytes: &[u8], saves: Option<SaveFolder>) -> io::Result<rt::Console> {
        let second = self.second.as_deref().map(Into::into);
        let media = self.firmware.clone().media([Some(bytes.into()), second]);
        let media = media.map_err(|error| io::Error::other(error.to_string()))?;
        rt::open(self.model, media, self.palette, saves)
    }

    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        saves: Option<PathBuf>,
        options: RuntimeOptions,
        bytes: Vec<u8>,
    ) -> io::Result<(Runtime, top_runtime::FrameReceiver)> {
        let start = self.clone();
        let saves = saves.map(|path| unfit_save::folder(path, self.unfit.as_ref()));
        Runtime::spawn_with(clock, None, options, move |_| start.boot(&bytes, saves))
    }
}

#[allow(clippy::result_large_err)] // Cold launch-error path.
pub(crate) fn check_cartridge(bytes: &[u8]) -> Result<(), Problem> {
    match Cartridge::new(bytes.into()) {
        Ok(_) => Ok(()),
        Err(error) => Err(Problem::gamecom_cartridge(error)),
    }
}

/// The cartridge the player put in the second slot, read and checked.
#[allow(clippy::result_large_err)] // Cold launch-error path.
fn second_cartridge(config: &Config, key: &str) -> Result<Option<Arc<[u8]>>, Problem> {
    let Some(found) = attached::read(config, key, Family::Gamecom)?.pop() else {
        return Ok(None);
    };
    if model(config, key).slots() < 2 {
        return Err(Problem::gamecom_no_slot(&SLOTS[0]));
    }
    check_cartridge(&found.payload)?;
    Ok(Some(found.payload.into()))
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
    let second = second_cartridge(config, &key).map_err(&refuse)?;
    let bios_dir = folders.path(DataFolder::Bios, config);
    let mut start = GamecomStart::new(config, &key, &bios_dir, second).map_err(&refuse)?;
    // A trial boot, so that a refusal leaves the running game alone.
    start
        .boot(&bytes, None)
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;
    folders
        .game(config, &key, Some(&source.title()))
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;

    start.unfit = unfit_memory(&folders.path(DataFolder::Saves, config), start.model)
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;

    let files = state_files(
        folders,
        config,
        &stem(config, &key, image_medium(FIRST, &bytes)),
    );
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
        // The console's own memory: one file for each model (U-4451).
        save_enabled: true,
        bytes,
    })
}

/// The memory file of the console, if it does not fit.
fn unfit_memory(saves: &Path, model: Model) -> io::Result<Option<UnfitSave>> {
    let Some(name) = rt::memory_files(model)?.memory else {
        return Ok(None);
    };
    UnfitSave::find(&saves.join(name), EXTENDED_RAM_LEN)
}

/// The stem of a game's states (ADR-0066 §3.3). `first` is its own cartridge.
fn stem(config: &Config, key: &str, first: MediumId) -> String {
    let plain = format!("gamecom-{key}");
    // A start has refused a value that is not readable before it comes here.
    let Ok(Some(second)) = Attachment::stored(config, key, SLOTS[0].role) else {
        return plain;
    };
    let media = [
        Placed {
            medium: first,
            attached: None,
        },
        Placed {
            medium: second.medium,
            attached: Some(Change::PowerOn),
        },
    ];
    let profile = Profile::from_key("tiger.gamecom").expect("a system of the library");
    slot_stem(plain, "gamecom", profile, &media)
}

/// The states of a game in the library. With a second cartridge their name also
/// needs the size of the first, so this may read the file.
pub(crate) fn library_files(
    folders: &Folders,
    config: &Config,
    key: &str,
    source: Option<&Source>,
) -> GameFiles {
    let second = Attachment::stored(config, key, SLOTS[0].role);
    let first = source
        .filter(|_| matches!(second, Ok(Some(_))))
        .and_then(|source| read_image(FIRST, source).ok());
    match first {
        Some(first) => state_files(folders, config, &stem(config, key, first.medium)),
        None => super::own_save_files(folders, config, Family::Gamecom, key),
    }
}

/// The files under a stem, which starts with the family's key.
fn state_files(folders: &Folders, config: &Config, stem: &str) -> GameFiles {
    let game = stem.strip_prefix("gamecom-").unwrap_or(stem);
    super::own_save_files(folders, config, Family::Gamecom, game)
}

/// A headless session with the same settings and firmware choice.
///
/// # Errors
/// Returns cartridge, firmware or boot errors.
pub(crate) fn headless(config: &Config, key: &str, rom: &[u8]) -> io::Result<rt::Console> {
    let refused = |problem: Problem| io::Error::other(problem.summary);
    check_cartridge(rom).map_err(refused)?;
    let second = second_cartridge(config, key).map_err(refused)?;
    let bios_dir = crate::bios::path(config, crate::bios::FOLDER).unwrap_or(Path::new(""));
    GamecomStart::new(config, key, bios_dir, second)
        .map_err(refused)?
        .boot(rom, None)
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
    use top_content::{FamilyProvenance, firmware::gamecom::IMAGES};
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
    fn only_the_memory_of_the_chosen_console_has_to_fit() {
        let dir = tempfile::tempdir().unwrap();
        let unfit = |model| unfit_memory(dir.path(), model).unwrap().is_some();
        assert!(!unfit(Model::Original), "no file yet");
        let file = dir.path().join("gamecom-extended-ram-original.sav");
        std::fs::write(&file, [0; 12]).unwrap();
        assert!(unfit(Model::Original));
        assert!(!unfit(Model::PocketPro));
        std::fs::write(&file, [0; EXTENDED_RAM_LEN]).unwrap();
        assert!(!unfit(Model::Original));
    }

    /// Synthetic cartridges: the slots read no program here.
    fn two_images() -> [Vec<u8>; 2] {
        [0xa1_u8, 0xb2].map(|byte| vec![byte; 0x8000])
    }

    fn attach(config: &mut Config, dir: &Path, first: &[u8], second: &[u8]) -> std::path::PathBuf {
        let path = dir.join("second.tgc");
        std::fs::write(&path, second).unwrap();
        let found = read_image(SLOTS[0].role, &Source::file(&path)).unwrap();
        Attachment::new(found.medium, &found.source).store(config, &crate::game_key(first));
        path
    }

    fn file_name(files: &GameFiles) -> String {
        files.slots[0].file_name().unwrap().to_str().unwrap().into()
    }

    /// ADR-0066 §3.3: a game alone keeps its key and its slots. A second
    /// cartridge gives other slots under the same key, so the same settings.
    #[test]
    fn a_second_cartridge_has_its_own_slots() {
        let [one, two] = two_images();
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_path_buf());
        let mut config = Config::default();
        let [a, b] = [&one, &two].map(|bytes| crate::game_key(bytes));
        let first = dir.path().join("first.tgc");
        std::fs::write(&first, &one).unwrap();
        let source = Source::file(&first);
        let of = |config: &Config| file_name(&library_files(&folders, config, &a, Some(&source)));
        assert_eq!(of(&config), format!("gamecom-{a}.slot1.state"));
        assert_eq!(
            stem(&config, &a, image_medium(FIRST, &one)),
            format!("gamecom-{a}")
        );

        attach(&mut config, dir.path(), &one, &two);
        let with_b = stem(&config, &a, image_medium(FIRST, &one));
        let set = with_b.strip_prefix("gamecom-set-").expect("a set");
        assert_eq!(set.len(), 64);
        assert_eq!(of(&config), format!("{with_b}.slot1.state"));

        // The same two the other way round are another machine.
        attach(&mut config, dir.path(), &two, &one);
        assert_ne!(stem(&config, &b, image_medium(FIRST, &two)), with_b);
        // And without it the first slots are back.
        assert!(Attachment::remove(&mut config, &a, SLOTS[0].role));
        assert_eq!(of(&config), format!("gamecom-{a}.slot1.state"));
    }

    /// Rule B7: the slot, the size and the hash, and no path.
    #[test]
    fn another_file_in_the_place_of_the_second_cartridge_is_refused() {
        let [one, two] = two_images();
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        let path = attach(&mut config, dir.path(), &one, &two);
        let refused = |config: &Config| {
            let refusal = stage_file(config, dir.path(), one.clone()).err().unwrap();
            assert_eq!(refusal.key, Some(crate::game_key(&one)));
            refusal.problem
        };
        // It is there, so the next thing that is missing is the firmware.
        assert!(refused(&config).firmware);

        std::fs::write(&path, &one).unwrap();
        let problem = refused(&config);
        assert!(!problem.firmware);
        assert_eq!(problem.attached_slots(), [&SLOTS[0]]);
        assert!(problem.attached_file_helps());
        let digest = crate::game_key(&two);
        for part in ["Second cartridge slot", "32768", "SHA-256", &digest] {
            assert!(problem.summary.contains(part), "{}", problem.summary);
        }
        let folder = dir.path().to_string_lossy();
        assert!(!problem.summary.contains(&*folder));
        assert!(!problem.detail.contains(&*folder));
    }

    #[test]
    fn a_console_with_one_slot_refuses_a_second_cartridge() {
        let [one, two] = two_images();
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        attach(&mut config, dir.path(), &one, &two);
        config
            .options
            .insert(GAMECOM_MODEL_KEY.into(), "pocket_pro".into());
        let problem = stage_file(&config, dir.path(), one.clone())
            .err()
            .unwrap()
            .problem;
        assert!(problem.summary.contains("Second cartridge slot"));
        assert_eq!(problem.attached_slots(), [&SLOTS[0]]);
        assert!(!problem.attached_file_helps());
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
