// SPDX-License-Identifier: MPL-2.0
//! Starting an Intellivision cartridge (ADR-0050). The console needs the
//! Executive of its model and the graphics ROM. Only a console with the
//! Intellivoice plugged in also asks for the SP0256-012 resident ROM.
//!
//! A plain image does not say where its parts sit in memory. The map comes
//! from the `.cfg` file next to it, or from the table of known images, or it
//! is the common one, and the board status says so.
//!
//! Homebrew that does not call the Executive also starts on this project's
//! open boot firmware (ADR-0050). The board status says that too.

use std::{
    io,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use top_content::{
    Family, FamilyResolution, Source,
    intv::{
        BoardProfile, Cartridge, Content, ContentError, MapSource, Use, cartridge, description_path,
    },
};
use top_host_api::{OptionCategory, OptionDef};
use top_i18n::t;
use top_runtime::{Clock, Runtime, RuntimeOptions, config::Config, launch::intv as rt};
use top_session::{
    IntvSession,
    intv::{
        INTV_FIRMWARE_KEY, INTV_FIRMWARE_OPEN, INTV_MODEL_KEY, INTV_VOICE_KEY, IntvBoot, Units,
        intv_option_schema, model_from_key, model_label,
    },
};
use top_ui::settings::DataFolder;

use super::{
    BoardStatus, Launch, Refusal, Staged,
    unfit_save::{self, UnfitSave},
};
use crate::{
    diagnostic_log::Firmware,
    folders::Folders,
    load_error::{self, Problem},
};

const GENERAL: &str = "general";

/// The value of a setting. A game's choice wins over the value for all games,
/// including an explicit choice to unplug a unit.
fn option<'a>(config: &'a Config, key: &str, name: &str) -> Option<&'a str> {
    config
        .game_options
        .get(key)
        .and_then(|options| options.get(name))
        .or_else(|| config.options.get(name))
        .map(String::as_str)
}

fn profile(config: &Config, key: &str) -> BoardProfile {
    let option = |name| option(config, key, name);
    BoardProfile {
        model: option(INTV_MODEL_KEY)
            .and_then(model_from_key)
            .unwrap_or_default(),
        voice: option(INTV_VOICE_KEY) == Some("on"),
        ..BoardProfile::default()
    }
}

/// The rows of the Intellivision settings page.
pub(crate) fn options() -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let mut rows = intv_option_schema();
    for row in &mut rows {
        row.category = Some(GENERAL.into());
    }
    let general = OptionCategory {
        key: GENERAL.into(),
        label: "General".into(),
        description: String::new(),
    };
    (vec![general], rows)
}

/// The `.cfg` file next to a loose cartridge file. A file inside an archive
/// has none.
fn description(source: &Source) -> io::Result<Option<Vec<u8>>> {
    let Some(path) = description_path(source) else {
        return Ok(None);
    };
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Everything a start needs beyond the file.
#[derive(Clone)]
pub(crate) struct IntvStart {
    profile: BoardProfile,
    firmware: rt::ResolvedFirmware,
    description: Option<Vec<u8>>,
    pub(super) unfit: Option<UnfitSave>,
}

impl IntvStart {
    #[allow(clippy::result_large_err)] // Cold launch-error path.
    fn new(
        config: &Config,
        key: &str,
        bios_dir: &Path,
        description: Option<Vec<u8>>,
        cartridge: &Cartridge,
    ) -> Result<Self, Problem> {
        let profile = profile(config, key);
        let choice = if option(config, key, INTV_FIRMWARE_KEY) == Some(INTV_FIRMWARE_OPEN) {
            rt::FirmwareChoice::Open
        } else {
            rt::FirmwareChoice::Automatic
        };
        let firmware = rt::resolve_for_cartridge(
            profile,
            choice,
            cartridge,
            |slot| crate::bios::path(config, slot.key()),
            bios_dir,
        )
        .map_err(Problem::intv_firmware)?;
        Ok(Self {
            profile,
            firmware,
            description,
            unfit: None,
        })
    }

    pub(super) fn model_label(&self) -> &'static str {
        model_label(self.profile.model)
    }

    pub(super) fn diagnostic_firmware(&self) -> impl Iterator<Item = Firmware> {
        self.firmware
            .paths
            .iter()
            .map(|(slot, path)| Firmware::File(crate::bios::slot_label(*slot).0, path.clone()))
            .chain(
                self.firmware
                    .bundled
                    .iter()
                    .map(|(name, hash)| Firmware::sha256(*name, hash)),
            )
    }

    fn boot(&self, bytes: &[u8]) -> io::Result<IntvSession> {
        let content = cartridge(bytes, self.description.as_deref()).map_err(io::Error::other)?;
        IntvSession::boot(
            IntvBoot {
                profile: self.profile,
                firmware: self.firmware.console.clone(),
                units: Units {
                    cartridge: Some(content.cartridge),
                    speech_rom: self.firmware.speech_rom.clone(),
                },
            },
            NonZeroU64::MIN,
        )
        .map_err(|error| io::Error::other(format!("Intellivision: {error:?}")))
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
        Runtime::spawn_with(clock, None, options, move |_| {
            rt::open(
                start.profile,
                start.firmware.console.clone(),
                start.firmware.speech_rom.clone(),
                &bytes,
                start.description.as_deref(),
                saves,
            )
        })
    }
}

/// What the player should know about the cartridge before blaming the game.
fn remarks(content: &Content, voice: bool, open_firmware: bool) -> Vec<String> {
    let mut remarks = Vec::new();
    if open_firmware {
        remarks.push(t!("intv-open-firmware"));
    }
    if content.map == MapSource::Default {
        remarks.push(
            "This cartridge is not in the list of known ones, so it runs with the most common memory map. If it does not start, put its .cfg file next to it.".into(),
        );
    }
    if content.features.ecs == Use::Required {
        remarks.push(
            "This cartridge needs the Entertainment Computer System, which is not emulated yet."
                .into(),
        );
    }
    if voice {
        remarks.push(t!("intv-voice-connected"));
    } else if content.features.voice != Use::No {
        remarks.push(t!("intv-voice-disconnected"));
    }
    remarks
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
    let from_start = |error: io::Error| refuse(load_error::from_start(&error, &source.path));
    let description = description(&source).map_err(from_start)?;
    let content = cartridge(&bytes, description.as_deref())
        .map_err(|error| refuse(Problem::intv_cartridge(error)))?;
    let bios_dir = folders.path(DataFolder::Bios, config);
    let mut start =
        IntvStart::new(config, &key, &bios_dir, description, &content.cartridge).map_err(refuse)?;
    // A trial boot, so that a refusal leaves the running game alone.
    start.boot(&bytes).map_err(from_start)?;
    folders
        .game(config, &key, Some(&source.title()))
        .map_err(from_start)?;

    let mut files = super::own_save_files(folders, config, Family::Intellivision, &key);
    let flash_bytes = content.cartridge.flash_bytes();
    if flash_bytes > 0 {
        let save_dir = folders.path(DataFolder::Saves, config);
        files.save = save_dir.join(rt::jlp_save_filename(&bytes));
        start.unfit = UnfitSave::find(&files.save, flash_bytes)
            .map_err(|error| refuse(load_error::from_start(&error, &files.save)))?;
    }
    let label = start.model_label();
    let full = std::iter::once(label.to_owned())
        .chain(remarks(
            &content,
            start.profile.voice,
            start.firmware.console.is_open(),
        ))
        .collect::<Vec<_>>()
        .join("\n");
    let board = BoardStatus {
        short: label.into(),
        full,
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
        movie: None,
        family: resolution.family,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Intv(Box::new(start)),
        save_enabled: flash_bytes > 0,
        bytes,
    })
}

/// A headless session with the same settings and firmware choice.
///
/// # Errors
/// Returns cartridge, firmware or boot errors.
pub(crate) fn headless(
    config: &Config,
    key: &str,
    rom: &[u8],
    source: &Source,
) -> io::Result<IntvSession> {
    // The desktop's folder, so that both find the same stock images.
    let bios_dir = match crate::bios::path(config, crate::bios::FOLDER) {
        Some(folder) => folder.to_owned(),
        None => crate::folders::headless_folders()?.path(DataFolder::Bios, config),
    };
    let description = description(source)?;
    let content = cartridge(rom, description.as_deref()).map_err(io::Error::other)?;
    let start = IntvStart::new(config, key, &bios_dir, description, &content.cartridge)
        .map_err(|problem| io::Error::other(problem.summary))?;
    for (name, hash) in &start.firmware.bundled {
        let hash = crate::diagnostic_log::hex(hash);
        eprintln!("topemu: {name} in use (SHA-256 {hash})");
    }
    start.boot(rom)
}

/// The words for a cartridge that cannot be plugged in.
pub(crate) fn cartridge_text(locale: &top_i18n::LocaleSnapshot, error: ContentError) -> String {
    match error {
        ContentError::Length(size) => {
            t!(locale => "error-intv-cart-size", size = size.to_string())
        }
        ContentError::Container(_) => t!(locale => "error-intv-cart-damaged"),
        ContentError::Description(_) => t!(locale => "error-intv-cart-description"),
        ContentError::Map(_) => t!(locale => "error-intv-cart-map"),
    }
}

#[cfg(test)]
mod tests {
    use top_content::{
        Family, FamilyProvenance,
        firmware::{
            Slot,
            intv::{image, slots},
        },
        intv::Model,
    };
    use top_host_api::CoreSession as _;
    use top_ui::game_list::System;

    use super::*;

    fn try_stage(config: &Config, dir: &Path, bytes: Vec<u8>) -> Result<Staged, Refusal> {
        let path = dir.join("cart.int");
        std::fs::write(&path, &bytes).unwrap();
        let key = crate::game_key(&bytes);
        let resolution = FamilyResolution {
            family: Family::Intellivision,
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

    fn stage_file(config: &Config, dir: &Path, bytes: Vec<u8>) -> Problem {
        let refusal = try_stage(config, dir, bytes)
            .err()
            .expect("refused without firmware");
        *refusal.problem
    }

    #[test]
    fn homebrew_starts_without_firmware_and_the_status_says_how() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        // An empty folder, and never the one of whoever runs the test.
        let bios = dir.path().join("empty");
        std::fs::create_dir(&bios).unwrap();
        crate::bios::set_path(&mut config, crate::bios::FOLDER, bios.to_str());
        // Title at $5014, code after it: DECR R7, a loop.
        let mut words = vec![0_u16; 0x1000];
        words[0xa..0xd].copy_from_slice(&[0x14, 0x50, 0x80]);
        words[0x16] = 0x17;
        let homebrew: Vec<u8> = words.into_iter().flat_map(u16::to_be_bytes).collect();
        let open = |config: &Config, bytes: &[u8]| {
            let staged = try_stage(config, dir.path(), bytes.to_vec());
            let staged = staged.expect("started");
            assert!(staged.board.full.contains("Hardcore"));
            let Launch::Intv(start) = &staged.launch else {
                panic!("another family");
            };
            assert_eq!(start.diagnostic_firmware().count(), 2);
            let source = Source::file(dir.path().join("cart.int"));
            let mut session = headless(config, &staged.key, bytes, &source).unwrap();
            assert_eq!(
                session.options().value(INTV_FIRMWARE_KEY),
                Some(INTV_FIRMWARE_OPEN)
            );
        };
        open(&config, &homebrew);

        // Another cartridge needs the choice of the player, for all games or
        // for this one.
        let other = vec![0; 0x2000];
        assert!(stage_file(&config, dir.path(), other.clone()).firmware);
        config
            .options
            .insert(INTV_FIRMWARE_KEY.into(), INTV_FIRMWARE_OPEN.into());
        open(&config, &other);
        config
            .game_options
            .entry(crate::game_key(&other))
            .or_default()
            .insert(INTV_FIRMWARE_KEY.into(), "auto".into());
        assert!(stage_file(&config, dir.path(), other).firmware);
    }

    #[test]
    fn a_launch_without_firmware_names_the_images_of_the_chosen_model() {
        let dir = tempfile::tempdir().unwrap();
        for option in &intv_option_schema()[0].values {
            let mut config = Config::default();
            config
                .options
                .insert(INTV_MODEL_KEY.into(), option.key.clone());
            let problem = stage_file(&config, dir.path(), vec![0; 0x2000]);
            assert!(problem.firmware);
            assert_eq!(problem.firmware_system, Some(System::Intellivision));
            for slot in slots(model_from_key(&option.key).unwrap()) {
                let image = image(slot).unwrap();
                assert!(problem.summary.contains(image.sha1), "{}", problem.summary);
                assert!(problem.summary.contains(&image.bytes.to_string()));
            }
            let folder = dir.path().to_string_lossy();
            assert!(!problem.summary.contains(&*folder));
        }
    }

    #[test]
    fn an_unusable_cartridge_is_refused_before_the_firmware() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::default();
        let problem = stage_file(&config, dir.path(), vec![0; 0x2001]);
        assert!(!problem.firmware);
        assert!(problem.summary.contains("8193"));
        // The description next to the file counts.
        std::fs::write(dir.path().join("cart.cfg"), "[mapping]\nnothing\n").unwrap();
        let problem = stage_file(&config, dir.path(), vec![0; 0x2000]);
        assert!(!problem.firmware);
        assert!(problem.summary.contains(".cfg"), "{}", problem.summary);
    }

    #[test]
    fn a_games_own_model_wins_over_the_general_one() {
        let mut config = Config::default();
        assert_eq!(profile(&config, "game"), BoardProfile::default());
        config.options.insert(INTV_MODEL_KEY.into(), "sears".into());
        assert_eq!(profile(&config, "game").model, Model::Sears);
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(INTV_MODEL_KEY.into(), "intellivision_2".into());
        assert_eq!(profile(&config, "game").model, Model::IntellivisionII);
        assert_eq!(profile(&config, "other").model, Model::Sears);
    }

    #[test]
    fn intellivoice_is_a_per_game_choice_on_every_console() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        crate::bios::set_path(&mut config, crate::bios::FOLDER, dir.path().to_str());
        let slot = Slot::IntvSpeech;
        let digest = image(slot).unwrap().sha1;
        let bytes = vec![0; 0x2000];
        let key = crate::game_key(&bytes);
        assert!(crate::family::unused_firmware(&config).contains(&slot));
        config
            .game_options
            .entry(key.clone())
            .or_default()
            .insert(INTV_VOICE_KEY.into(), "on".into());
        assert!(!crate::family::unused_firmware(&config).contains(&slot));
        for option in &intv_option_schema()[0].values {
            config
                .options
                .insert(INTV_MODEL_KEY.into(), option.key.clone());
            assert!(profile(&config, &key).voice);
            assert!(!profile(&config, "other").voice);
            let problem = stage_file(&config, dir.path(), bytes.clone());
            assert!(problem.summary.contains(digest), "{}", problem.summary);
            let source = Source::file(dir.path().join("cart.int"));
            let failure = headless(&config, &key, &bytes, &source).err().unwrap();
            assert!(failure.to_string().contains(digest));
        }
        config.options.insert(INTV_VOICE_KEY.into(), "on".into());
        config
            .game_options
            .entry(key.clone())
            .or_default()
            .insert(INTV_VOICE_KEY.into(), "off".into());
        assert!(profile(&config, "other").voice);
        assert!(!profile(&config, &key).voice);
        let problem = stage_file(&config, dir.path(), bytes);
        assert!(!problem.summary.contains(digest));
    }

    #[test]
    fn an_unknown_plain_image_says_that_its_map_is_a_guess() {
        let content = cartridge(&[1, 2].repeat(0x800), None).unwrap();
        assert!(remarks(&content, false, false)[0].contains(".cfg"));
        let text = b"[mapping]\n$0000 - $07FF = $5000\n";
        let content = cartridge(&[1, 2].repeat(0x800), Some(text)).unwrap();
        assert!(remarks(&content, false, false).is_empty());
        let open = remarks(&content, false, true);
        assert!(open[0].contains("Hardcore"), "{open:?}");
    }
}
