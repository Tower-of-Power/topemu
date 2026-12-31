// SPDX-License-Identifier: MPL-2.0
//! Starting a Nintendo 64 cartridge (ADR-0059). The console starts from its
//! boot ROM if the player has the image, and without it if the cartridge
//! allows that. A refusal names the image by its size and digest.

use std::{
    io,
    path::{Path, PathBuf},
};

use top_content::{Family, FamilyResolution, Source, firmware::Slot};
use top_host_api::{OptionCategory, OptionDef};
use top_i18n::t;
use top_runtime::{
    Clock, Runtime, RuntimeOptions,
    config::Config,
    launch::n64::{
        Boot, Cartridge, LaunchError, N64Game, Refusal as BootRefusal, Standard,
        cartridge_save_names, resolve_boot,
    },
};
use top_session::n64::{N64BootError, OPTION_KEYS, n64_option_schema};
use top_ui::settings::DataFolder;

use super::{Launch, Refusal, Staged};
use crate::{
    diagnostic_log::Firmware,
    folders::{Folders, GameFiles},
    load_error::{self, Problem},
};

const PAGE: &str = "general";

/// The rows of the Nintendo 64 settings page.
pub(crate) fn options() -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let category = OptionCategory {
        key: PAGE.into(),
        label: "General".into(),
        description: "Controller ports, video standard, memory and cartridge saves.".into(),
    };
    let mut rows = n64_option_schema();
    for row in &mut rows {
        row.category = Some(PAGE.into());
    }
    (vec![category], rows)
}

/// Why the console does not start with a cartridge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BootProblem {
    /// The image of this slot starts it.
    NeedsBootRom(Slot),
    UnknownBootCode,
    /// The length of a file that is too short.
    CartridgeSize(usize),
}

impl BootProblem {
    pub(crate) const fn needs_boot_rom(self) -> bool {
        matches!(self, Self::NeedsBootRom(_))
    }
}

/// The words for a console that does not start.
pub(crate) fn problem_text(locale: &top_i18n::LocaleSnapshot, problem: BootProblem) -> String {
    match problem {
        BootProblem::NeedsBootRom(slot) => {
            let image = load_error::n64_image(locale, slot);
            t!(locale => "error-n64-boot-rom-needed", image = image)
        }
        BootProblem::UnknownBootCode => t!(locale => "error-n64-boot-code"),
        BootProblem::CartridgeSize(size) => {
            t!(locale => "error-n64-cart-size", size = size.to_string())
        }
    }
}

/// Everything a start needs beyond the file.
#[derive(Clone)]
pub(crate) struct N64Start {
    /// The game's own value before the value for all games.
    options: Vec<(String, String)>,
    standard: Standard,
    boot: Boot,
    /// The file of the boot ROM.
    path: Option<PathBuf>,
    saves: Option<PathBuf>,
}

fn chosen(config: &Config, key: &str) -> Vec<(String, String)> {
    let game = config.game_options.get(key);
    OPTION_KEYS
        .into_iter()
        .filter_map(|name| {
            let value = game
                .and_then(|game| game.get(name))
                .or_else(|| config.options.get(name))?;
            Some((name.to_owned(), value.clone()))
        })
        .collect()
}

fn cartridge(bytes: &[u8], options: &[(String, String)]) -> Cartridge {
    let options = options.iter().map(|(key, value)| (&**key, &**value));
    Cartridge::new(bytes, options)
}

impl N64Start {
    #[allow(clippy::result_large_err)] // Cold launch-error path.
    fn new(
        config: &Config,
        key: &str,
        bytes: &[u8],
        bios_dir: &Path,
        saves: Option<PathBuf>,
    ) -> Result<Self, Problem> {
        let options = chosen(config, key);
        let standard = cartridge(bytes, &options).standard();
        let explicit = |slot: Slot| crate::bios::path(config, slot.key());
        let (boot, path) =
            resolve_boot(standard, explicit, bios_dir).map_err(Problem::n64_firmware)?;
        Ok(Self {
            options,
            standard,
            boot,
            path,
            saves,
        })
    }

    pub(super) fn diagnostic_firmware(&self) -> Option<Firmware> {
        let path = self.path.clone()?;
        Some(Firmware::File("Nintendo 64 boot ROM", path))
    }

    pub(super) const fn standard_label(&self) -> &'static str {
        match self.standard {
            Standard::Ntsc => "NTSC",
            Standard::Pal => "PAL",
            Standard::Mpal => "PAL-M",
        }
    }

    fn start(&self, bytes: &[u8]) -> io::Result<N64Game> {
        N64Game::start(
            cartridge(bytes, &self.options),
            self.boot.clone(),
            self.saves.as_deref(),
            self.options.clone(),
        )
    }

    /// `source` is the file of the cartridge.
    fn refused(&self, error: &io::Error, source: &Path) -> Problem {
        let inner = error.get_ref().and_then(|inner| inner.downcast_ref());
        let problem = match inner {
            Some(N64BootError::Launch(LaunchError::Boot(BootRefusal::NeedsBootRom))) => {
                BootProblem::NeedsBootRom(top_content::firmware::n64::slot(self.standard))
            }
            Some(N64BootError::Launch(LaunchError::Boot(BootRefusal::UnknownBootCode))) => {
                BootProblem::UnknownBootCode
            }
            Some(N64BootError::Launch(LaunchError::CartridgeSize(size))) => {
                BootProblem::CartridgeSize(*size)
            }
            _ => return load_error::from_start(error, source),
        };
        Problem::n64_boot(problem, format!("Nintendo 64: {error}"))
    }

    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        bytes: Vec<u8>,
    ) -> io::Result<(Runtime, top_runtime::FrameReceiver)> {
        let start = self.clone();
        // The save files are the game's own (ADR-0070), not the runtime's.
        Runtime::spawn_with(clock, None, options, move |_| start.start(&bytes))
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
    let bios_dir = folders.path(DataFolder::Bios, config);
    let saves = folders.path(DataFolder::Saves, config);
    let start = N64Start::new(config, &key, &bytes, &bios_dir, Some(saves)).map_err(refuse)?;
    // A trial start, so that a refusal leaves the running game alone.
    start
        .start(&bytes)
        .map_err(|error| refuse(start.refused(&error, &source.path)))?;
    folders
        .game(config, &key, Some(&source.title()))
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;

    let mut files = save_files(folders, config, &key);
    if let Some(name) = cartridge(&bytes, &start.options).save_name() {
        files.save.set_file_name(name);
    }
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
        board: super::system_status(resolution),
        svp_cartridge_boot: false,
        movie: None,
        family: resolution.family,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::N64(Box::new(start)),
        // The session has its own save files.
        save_enabled: false,
        bytes,
    })
}

/// The cartridge's save memory and the savestates of one game. The kind of
/// memory is not in the key, so this is the file that exists, or else the name
/// that the most common kind would have.
pub(crate) fn save_files(folders: &Folders, config: &Config, key: &str) -> GameFiles {
    let mut files = super::own_save_files(folders, config, Family::N64, key);
    let names = cartridge_save_names(key);
    let found = names
        .iter()
        .map(|name| files.save.with_file_name(name))
        .find(|path| path.is_file());
    files.save = found.unwrap_or_else(|| files.save.with_extension("eep"));
    files
}

/// A headless game with the same options and boot ROM, and no save files.
///
/// # Errors
/// Returns cartridge, firmware or boot errors.
pub(crate) fn headless(config: &Config, key: &str, rom: &[u8]) -> io::Result<N64Game> {
    let bios_dir = crate::bios::path(config, crate::bios::FOLDER).unwrap_or(Path::new(""));
    N64Start::new(config, key, rom, bios_dir, None)
        .map_err(|problem| io::Error::other(problem.summary))?
        .start(rom)
}

#[cfg(test)]
mod tests {
    use top_content::{FamilyProvenance, firmware::n64::sha1};
    use top_session::n64::{N64_PORT_KEYS, N64_SAVE_KEY, N64_STANDARD_KEY};
    use top_ui::game_list::System;

    use super::*;

    fn stage_file(config: &Config, dir: &Path, bytes: Vec<u8>) -> Problem {
        let path = dir.join("cart.z64");
        std::fs::write(&path, &bytes).unwrap();
        let key = crate::game_key(&bytes);
        let resolution = FamilyResolution {
            family: Family::N64,
            provenance: FamilyProvenance::Header,
            conflicting_hints: false,
        };
        let folders = Folders::legacy(dir.to_path_buf());
        let source = Source::file(&path);
        let refusal = stage(config, &folders, source, key, bytes, resolution);
        *refusal.err().expect("no cartridge").problem
    }

    #[test]
    fn a_cartridge_that_needs_the_boot_rom_names_the_image_of_its_standard() {
        for (value, slot) in [("ntsc", Slot::N64PifNtsc), ("pal", Slot::N64PifPal)] {
            let mut config = Config::default();
            config.options.insert(N64_STANDARD_KEY.into(), value.into());
            let bios = Path::new("");
            let start = N64Start::new(&config, "game", &[0; 0x1000], bios, None)
                .unwrap_or_else(|problem| panic!("{}", problem.summary));
            let refusal = N64BootError::Launch(LaunchError::Boot(BootRefusal::NeedsBootRom));
            let problem = start.refused(&io::Error::other(refusal), Path::new("private.z64"));
            assert!(problem.firmware);
            assert_eq!(problem.firmware_system, Some(System::N64));
            for part in [sha1(slot).unwrap(), "1984"] {
                assert!(problem.summary.contains(part), "{}", problem.summary);
            }
            assert!(!problem.summary.contains("private"));
        }
    }

    #[test]
    fn a_file_that_cannot_start_is_refused_with_its_reason() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::default();
        let short = stage_file(&config, dir.path(), vec![0x80, 0x37, 0x12, 0x40]);
        assert!(short.summary.contains('4'), "{}", short.summary);
        let unknown = stage_file(&config, dir.path(), vec![0; 0x1000]);
        assert_ne!(short.summary, unknown.summary);
        // The boot ROM would not start either of them.
        assert!(!short.firmware && !unknown.firmware);
    }

    #[test]
    fn an_explicit_pif_mismatch_stops_before_opening_saves() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("private-name.bin");
        std::fs::write(&image, [0; 1984]).unwrap();
        let mut config = Config::default();
        let slot = Slot::N64PifNtsc;
        config
            .bios
            .insert(slot.key().into(), image.to_str().unwrap().into());
        let wrong = stage_file(&config, dir.path(), vec![0; 0x1000]);
        let saves = Folders::legacy(dir.path().to_owned()).path(DataFolder::Saves, &config);
        crate::load_error::assert_catalogue(
            &wrong,
            Family::N64,
            &[
                "machine-n64",
                "model-n64-console",
                "region-n64-ntsc",
                "role-n64-n64-pif-ntsc",
                "revision-n64-stock",
            ],
        );
        assert!(!saves.exists());

        assert!(wrong.summary.contains(sha1(slot).unwrap()));
        assert!(!wrong.summary.contains("private-name"));
    }

    #[test]
    fn a_games_own_option_wins_over_the_general_one() {
        let mut config = Config::default();
        assert!(chosen(&config, "game").is_empty());
        let general = [(N64_SAVE_KEY, "sram"), (N64_PORT_KEYS[1], "rumble-pak")];
        for (key, value) in general {
            config.options.insert(key.into(), value.into());
        }
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(N64_SAVE_KEY.into(), "flash".into());
        let own = |value: &str| (N64_SAVE_KEY.to_owned(), value.to_owned());
        assert!(chosen(&config, "game").contains(&own("flash")));
        assert!(chosen(&config, "other").contains(&own("sram")));
        assert_eq!(chosen(&config, "game").len(), 2);
    }

    #[test]
    fn a_game_shows_the_save_file_that_it_has() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_path_buf());
        let config = Config::default();
        let key = crate::game_key(b"game");
        let name = |files: GameFiles| {
            let name = files.save.file_name().unwrap();
            name.to_str().unwrap().to_owned()
        };
        let names = cartridge_save_names(&key);
        assert_eq!(name(save_files(&folders, &config, &key)), names[0]);
        let saves = folders.path(DataFolder::Saves, &config);
        std::fs::create_dir_all(&saves).unwrap();
        std::fs::write(saves.join(&names[2]), [0]).unwrap();
        assert_eq!(name(save_files(&folders, &config, &key)), names[2]);
    }

    #[test]
    fn only_the_ports_apply_without_a_new_start() {
        let (_, rows) = options();
        for row in rows {
            let port = N64_PORT_KEYS.contains(&row.key.as_str());
            assert_eq!(row.takes_effect_on_load, !port, "{}", row.key);
        }
    }
}
