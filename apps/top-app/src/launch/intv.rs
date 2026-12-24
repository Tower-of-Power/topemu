// SPDX-License-Identifier: MPL-2.0
//! Starting an Intellivision cartridge (ADR-0050). The console needs the
//! Executive of its model and the graphics ROM; a launch without them is
//! refused and names what is missing.
//!
//! A plain image does not say where its parts sit in memory. The map comes
//! from the `.cfg` file next to it, or from the table of known images, or it
//! is the common one, and the board status says so.

use std::{
    io,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use top_content::{
    FamilyResolution, Source,
    intv::{
        BoardProfile, Content, ContentError, MapSource, Model, Use, cartridge, description_path,
    },
};
use top_host_api::{OptionCategory, OptionDef};
use top_i18n::t;
use top_runtime::{Clock, Runtime, RuntimeOptions, config::Config, launch::intv as rt};
use top_session::{
    IntvSession,
    intv::{INTV_MODEL_KEY, IntvBoot, intv_option_schema, model_from_key, model_label},
};
use top_ui::settings::DataFolder;

use super::{BoardStatus, Launch, Refusal, Staged};
use crate::{
    diagnostic_log::Firmware,
    folders::{Folders, GameFiles},
    load_error::{self, Problem},
};

const GENERAL: &str = "general";

/// The setting, the game's own value before the value for all games.
fn model(config: &Config, key: &str) -> Model {
    config
        .game_options
        .get(key)
        .and_then(|game| game.get(INTV_MODEL_KEY))
        .or_else(|| config.options.get(INTV_MODEL_KEY))
        .and_then(|value| model_from_key(value))
        .unwrap_or_default()
}

/// The rows of the Intellivision settings page.
pub(crate) fn options() -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let mut rows = intv_option_schema();
    for row in &mut rows {
        row.category = Some(GENERAL.into());
        "The console that runs the game. Each one needs its own Executive ROM. It changes the next time the game starts."
            .clone_into(&mut row.description);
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
    model: Model,
    firmware: top_content::intv::Firmware,
    /// The files of the Executive and the graphics ROM.
    paths: Vec<PathBuf>,
    description: Option<Vec<u8>>,
}

impl IntvStart {
    #[allow(clippy::result_large_err)] // Cold launch-error path.
    fn new(
        config: &Config,
        key: &str,
        bios_dir: &Path,
        description: Option<Vec<u8>>,
    ) -> Result<Self, Problem> {
        let model = model(config, key);
        let (firmware, paths) = rt::resolve_firmware(
            model,
            |slot| crate::bios::path(config, slot.key()),
            bios_dir,
        )
        .map_err(Problem::intv_firmware)?;
        Ok(Self {
            model,
            firmware,
            paths,
            description,
        })
    }

    pub(super) fn model_label(&self) -> &'static str {
        model_label(self.model)
    }

    pub(super) fn diagnostic_firmware(&self) -> impl Iterator<Item = Firmware> {
        ["Intellivision Executive ROM", "Intellivision graphics ROM"]
            .into_iter()
            .zip(self.paths.clone())
            .map(|(name, path)| Firmware::File(name, path))
    }

    fn boot(&self, bytes: &[u8]) -> io::Result<IntvSession> {
        let content = cartridge(bytes, self.description.as_deref()).map_err(io::Error::other)?;
        IntvSession::boot(
            IntvBoot {
                profile: BoardProfile {
                    model: self.model,
                    ..BoardProfile::default()
                },
                firmware: self.firmware.clone(),
                cartridge: Some(content.cartridge),
            },
            NonZeroU64::MIN,
        )
        .map_err(|error| io::Error::other(format!("Intellivision: {error:?}")))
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

/// What the player should know about the cartridge before blaming the game.
fn remarks(content: &Content) -> Vec<&'static str> {
    let mut remarks = Vec::new();
    if content.map == MapSource::Default {
        remarks.push(
            "This cartridge is not in the list of known ones, so it runs with the most common memory map. If it does not start, put its .cfg file next to it.",
        );
    }
    if content.features.ecs == Use::Required {
        remarks.push(
            "This cartridge needs the Entertainment Computer System, which is not emulated yet.",
        );
    }
    if content.features.voice != Use::No {
        remarks.push(
            "This cartridge uses the Intellivoice, which is not emulated yet: there is no speech.",
        );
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
    let start = IntvStart::new(config, &key, &bios_dir, description).map_err(refuse)?;
    // A trial boot, so that a refusal leaves the running game alone.
    start.boot(&bytes).map_err(from_start)?;
    folders
        .game(config, &key, Some(&source.title()))
        .map_err(from_start)?;

    let files = save_files(folders, config, &key);
    let label = start.model_label();
    let full = std::iter::once(label)
        .chain(remarks(&content))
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
        family: resolution.family,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Intv(Box::new(start)),
        // Neither the console nor its cartridges keep anything without power.
        save_enabled: false,
        bytes,
    })
}

/// Savestate paths of one game. The save path is never written.
pub(crate) fn save_files(folders: &Folders, config: &Config, key: &str) -> GameFiles {
    let saves = folders.path(DataFolder::Saves, config);
    let states = folders.path(DataFolder::States, config);
    GameFiles {
        save: saves.join(format!("intv-{key}.sav")),
        slots: std::array::from_fn(|i| states.join(format!("intv-{key}.slot{}.state", i + 1))),
        notice: None,
    }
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
    let bios_dir = crate::bios::path(config, crate::bios::FOLDER).unwrap_or(Path::new(""));
    IntvStart::new(config, key, bios_dir, description(source)?)
        .map_err(|problem| io::Error::other(problem.summary))?
        .boot(rom)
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
        ContentError::JlpBoard => t!(locale => "error-intv-cart-jlp"),
    }
}

#[cfg(test)]
mod tests {
    use top_content::{
        Family, FamilyProvenance,
        firmware::intv::{image, slots},
    };
    use top_ui::game_list::System;

    use super::*;

    fn stage_file(config: &Config, dir: &Path, bytes: Vec<u8>) -> Problem {
        let path = dir.join("cart.int");
        std::fs::write(&path, &bytes).unwrap();
        let key = crate::game_key(&bytes);
        let resolution = FamilyResolution {
            family: Family::Intellivision,
            provenance: FamilyProvenance::Extension,
            conflicting_hints: false,
        };
        let folders = Folders::legacy(dir.to_path_buf());
        let refusal = stage(
            config,
            &folders,
            Source::file(&path),
            key,
            bytes,
            resolution,
        )
        .err()
        .expect("refused without firmware");
        *refusal.problem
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
        assert_eq!(model(&config, "game"), Model::MasterComponent);
        config.options.insert(INTV_MODEL_KEY.into(), "sears".into());
        assert_eq!(model(&config, "game"), Model::Sears);
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(INTV_MODEL_KEY.into(), "intellivision_2".into());
        assert_eq!(model(&config, "game"), Model::IntellivisionII);
        assert_eq!(model(&config, "other"), Model::Sears);
    }

    #[test]
    fn an_unknown_plain_image_says_that_its_map_is_a_guess() {
        let content = cartridge(&[1, 2].repeat(0x800), None).unwrap();
        assert!(remarks(&content)[0].contains(".cfg"));
        let text = b"[mapping]\n$0000 - $07FF = $5000\n";
        let content = cartridge(&[1, 2].repeat(0x800), Some(text)).unwrap();
        assert!(remarks(&content).is_empty());
    }
}
