// SPDX-License-Identifier: MPL-2.0
//! Starting a Channel F cartridge (ADR-0049 §8). The console needs its two
//! firmware chips; a launch without them is refused and names what is missing.
//! With an empty slot the firmware runs its own two games, a title of the
//! build (ADR-0066 §2.8, B8).

use std::{
    io,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::Arc,
};

use top_content::{
    BuiltInId, ContentId, Family, FamilyResolution, Locator, Profile, Source,
    channelf::{Firmware as Chips, ImageError, Model, load_cartridge},
};
use top_i18n::t;
use top_runtime::{
    Clock, FrameReceiver, Runtime, RuntimeOptions,
    config::Config,
    content_key::CHANNELF_EMPTY,
    family::channelf::{MODEL_KEY, model, model_name},
    launch::channelf as rt,
    movie::BenchMovie,
};
use top_session::channelf::{ChannelFBoot, ChannelFSession};
use top_ui::{settings::DataFolder, shell::BoardSource};

use super::{BoardStatus, Launch, Refusal, Staged, replay::Replays};
use crate::{
    diagnostic_log::Firmware,
    folders::{Folders, GameFiles},
    library::built_in::Entry,
    load_error::{self, Problem},
};

/// Everything a start needs beyond the file.
#[derive(Clone)]
pub(crate) struct ChannelfStart {
    model: Model,
    pub(super) cartridge_ram: Option<std::ops::Range<u32>>,
    firmware: Chips,
    bios_dir: PathBuf,
    /// The files of the first and the second chip.
    paths: [PathBuf; 2],
    /// Nothing is in the cartridge slot.
    empty_slot: bool,
}

impl ChannelfStart {
    #[allow(clippy::result_large_err)] // Cold launch-error path.
    fn new(config: &Config, bios_dir: &Path, key: &str) -> Result<Self, Problem> {
        let value = config
            .game_options
            .get(key)
            .and_then(|options| options.get(MODEL_KEY))
            .or_else(|| config.options.get(MODEL_KEY));
        let model = model(value.map(String::as_str));
        let explicit = |slot: top_content::firmware::Slot| crate::bios::path(config, slot.key());
        let (firmware, paths) =
            rt::resolve_firmware(model, explicit, bios_dir).map_err(Problem::channelf_firmware)?;
        Ok(Self {
            model,
            cartridge_ram: None,
            firmware,
            paths,
            bios_dir: bios_dir.to_owned(),
            empty_slot: false,
        })
    }

    /// Take the console and the firmware of `movie`.
    pub(super) fn fit_movie(&mut self, movie: &BenchMovie) -> io::Result<()> {
        let (model, firmware, first) =
            rt::from_movie(movie, &self.firmware, &self.paths[0], &self.bios_dir)?;
        self.model = model;
        self.firmware = firmware;
        self.paths[0] = first;
        Ok(())
    }

    pub(super) fn model_label(&self) -> &'static str {
        model_name(self.model)
    }

    pub(super) fn diagnostic_firmware(&self) -> impl Iterator<Item = Firmware> {
        [
            self.firmware
                .first()
                .map_or("Channel F first firmware ROM", |image| image.name),
            "SL31254",
        ]
        .into_iter()
        .zip(self.paths.clone())
        .map(|(name, path)| Firmware::File(name, path))
    }

    fn boot(&self, bytes: &[u8]) -> io::Result<ChannelFSession> {
        let cartridge = if self.empty_slot {
            None
        } else {
            Some(load_cartridge(bytes).map_err(io::Error::other)?)
        };
        ChannelFSession::boot(
            ChannelFBoot {
                model: self.model,
                firmware: self.firmware.clone(),
                cartridge,
            },
            NonZeroU64::MIN,
        )
        .map_err(|error| io::Error::other(format!("Channel F: {error:?}")))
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

impl<C: Clock + Send + 'static> Replays<C> for ChannelfStart {
    fn replay(
        &self,
        _: Arc<BenchMovie>,
        clock: C,
        options: RuntimeOptions,
        bytes: Vec<u8>,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        // The movie has already been fitted.
        self.spawn(clock, options, bytes)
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
    load_cartridge(&bytes).map_err(|error| refuse(Problem::channelf_cartridge(error)))?;
    let bios_dir = folders.path(DataFolder::Bios, config);
    let start = ChannelfStart::new(config, &bios_dir, &key).map_err(refuse)?;
    stage_start(config, folders, source, key, bytes, resolution, start)
}

/// Stage a cartridge with the firmware already chosen.
fn stage_start(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    resolution: FamilyResolution,
    mut start: ChannelfStart,
) -> Result<Staged, Refusal> {
    let refuse = |problem| Refusal::new(&source, Some(key.clone()), problem);
    let from_start = |error: io::Error| refuse(load_error::from_start(&error, &source.path));
    // A trial boot, so that a refusal leaves the running game alone.
    start.cartridge_ram = start
        .boot(&bytes)
        .map_err(from_start)?
        .cartridge_ram_codes();
    folders
        .game(config, &key, Some(&source.title()))
        .map_err(from_start)?;

    let files = save_files(folders, config, &key);
    let board = super::system_status(resolution);
    Ok(staged(source.into(), key, files, board, bytes, start))
}

fn staged(
    locator: Locator,
    key: String,
    files: GameFiles,
    board: BoardStatus,
    bytes: Vec<u8>,
    start: ChannelfStart,
) -> Staged {
    Staged {
        trace: crate::load_trace::Trace::default(),
        discovery: None,
        mdplus: None,
        mdplus_off: None,
        patch_title: None,
        content: Vec::new(),
        locator,
        key,
        files,
        board,
        svp_cartridge_boot: false,
        movie: None,
        family: Family::Channelf,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Channelf(Box::new(start)),
        // Neither the console nor its cartridges keep anything without power.
        save_enabled: false,
        bytes,
    }
}

/// The titles this family has in the build: the firmware's own games.
///
/// # Panics
/// Never: the system is in the list.
pub(crate) fn entries() -> Vec<Entry> {
    vec![Entry {
        // Permanent: the player's marks are stored under it.
        id: BuiltInId::new("channelf/empty"),
        name: "game-channelf-empty",
        names: &[],
        box_contents: None,
        content: ContentId {
            profile: Profile::from_key("fairchild.channelf").expect("a system of the library"),
            media: Vec::new(),
        },
        key: CHANNELF_EMPTY.into(),
        start: stage_entry,
    }]
}

/// Prepare a console with an empty slot before the running game is touched.
#[allow(clippy::result_large_err)] // Cold launch-error path.
fn stage_entry(config: &Config, folders: &Folders, entry: &Entry) -> Result<Staged, Refusal> {
    let bios_dir = folders.path(DataFolder::Bios, config);
    let start = ChannelfStart::new(config, &bios_dir, &entry.key)
        .map_err(|problem| Refusal::of(entry.id.into(), Some(entry.key.clone()), problem))?;
    stage_empty(config, folders, entry, start)
}

/// The same with the firmware already chosen.
#[allow(clippy::result_large_err)] // Cold launch-error path.
fn stage_empty(
    config: &Config,
    folders: &Folders,
    entry: &Entry,
    start: ChannelfStart,
) -> Result<Staged, Refusal> {
    let start = ChannelfStart {
        empty_slot: true,
        ..start
    };
    let key = entry.key.clone();
    start.boot(&[]).map_err(|error| {
        let problem = Problem::new("The Channel F could not start.", error.to_string());
        Refusal::of(entry.id.into(), Some(key.clone()), problem)
    })?;
    let label = Family::Channelf.label();
    let board = BoardStatus {
        short: label.into(),
        full: label.into(),
        source: BoardSource::Catalogue,
        sms_profile: None,
    };
    let files = save_files(folders, config, &key);
    let locator = entry.id.into();
    Ok(staged(locator, key, files, board, Vec::new(), start))
}

/// Savestate paths of one game (ADR-0066 §2.5): `channelf-<key>` for a
/// cartridge, and the key itself for an empty slot. The save path is never
/// written.
pub(crate) fn save_files(folders: &Folders, config: &Config, key: &str) -> GameFiles {
    if key != CHANNELF_EMPTY {
        return super::own_save_files(folders, config, Family::Channelf, key);
    }
    let saves = folders.path(DataFolder::Saves, config);
    let states = folders.path(DataFolder::States, config);
    GameFiles {
        save: saves.join(format!("{key}.sav")),
        slots: std::array::from_fn(|i| states.join(format!("{key}.slot{}.state", i + 1))),
        notice: None,
    }
}

/// A headless session with the same firmware choice.
///
/// # Errors
/// Returns cartridge, firmware or boot errors.
pub(crate) fn headless(config: &Config, rom: &[u8]) -> io::Result<ChannelFSession> {
    let bios_dir = crate::bios::path(config, crate::bios::FOLDER).unwrap_or(Path::new(""));
    ChannelfStart::new(config, bios_dir, &crate::game_key(rom))
        .map_err(|problem| io::Error::other(problem.summary))?
        .boot(rom)
}

/// The words for a cartridge that cannot be plugged in.
pub(crate) fn cartridge_text(locale: &top_i18n::LocaleSnapshot, error: ImageError) -> String {
    match error {
        ImageError::Empty => t!(locale => "error-channelf-cart-empty"),
        ImageError::TooLong => t!(locale => "error-channelf-cart-size"),
        ImageError::Version(_)
        | ImageError::HardwareType(_)
        | ImageError::ChipType(_)
        | ImageError::Unsupported => t!(locale => "error-channelf-cart-board"),
        ImageError::Truncated
        | ImageError::HeaderLength
        | ImageError::PacketSignature
        | ImageError::PacketLength
        | ImageError::Address
        | ImageError::Overlap
        | ImageError::MissingRam => t!(locale => "error-channelf-cart-damaged"),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use top_content::FamilyProvenance;
    use top_ui::game_list::System;

    use super::*;

    const RESOLUTION: FamilyResolution = FamilyResolution {
        family: Family::Channelf,
        provenance: FamilyProvenance::Extension,
        conflicting_hints: false,
    };

    /// A program of this project, a branch to itself, in place of the
    /// firmware.
    fn authored() -> ChannelfStart {
        ChannelfStart {
            model: Model::FirstNtsc,
            cartridge_ram: None,
            firmware: Chips::authored(&[0x90, 0xff]),
            paths: Default::default(),
            bios_dir: PathBuf::new(),
            empty_slot: false,
        }
    }

    /// The console with an empty slot, with [`authored`] in place of the
    /// firmware.
    pub(crate) fn start_authored(
        config: &Config,
        folders: &Folders,
        entry: &Entry,
    ) -> Result<Staged, Refusal> {
        stage_empty(config, folders, entry, authored())
    }

    /// Stage a cartridge file with [`authored`] in place of the firmware.
    pub(crate) fn stage_authored(
        config: &Config,
        folders: &Folders,
        path: &Path,
    ) -> Result<Staged, Refusal> {
        let bytes = std::fs::read(path).unwrap();
        let key = crate::game_key(&bytes);
        let source = Source::file(path);
        stage_start(config, folders, source, key, bytes, RESOLUTION, authored())
    }

    fn stage_file(dir: &Path, bytes: Vec<u8>) -> Problem {
        let path = dir.join("cart.chf");
        std::fs::write(&path, &bytes).unwrap();
        let key = crate::game_key(&bytes);
        let folders = Folders::legacy(dir.to_path_buf());
        let source = Source::file(&path);
        let config = Config::default();
        let refusal = stage(&config, &folders, source, key, bytes, RESOLUTION);
        *refusal.err().expect("refused without firmware").problem
    }

    #[test]
    fn channelf_desktop_launch_exposes_the_f8_workspace() {
        use top_host_api::{
            CHANNELF_CPU, ChannelFCommand, CoreSession, FamilyCommand, Probe, WorkspaceCommand,
        };
        use top_ui::debugger::{Command, Debugger, DebuggerPreset};

        let mut session = authored().boot(&[0x2b]).unwrap();
        let probe = session.probe().unwrap();
        let mut workspace = Debugger::default();
        let mut view = workspace.view_request().capture(probe);
        assert_eq!(workspace.selected_cpu(&view), Some(CHANNELF_CPU));
        assert_eq!(view.cpus()[0].address_digits, 4);
        workspace.accept_tools(&mut view);
        for preset in [DebuggerPreset::Graphics, DebuggerPreset::Audio] {
            workspace.apply_preset(preset);
            let mut view = workspace.view_request().capture(probe);
            workspace.accept_tools(&mut view);
            assert_eq!(workspace.preset(), Some(preset));
        }
        let trace =
            WorkspaceCommand::Family(FamilyCommand::ChannelF(ChannelFCommand::Record(true)));
        workspace
            .dispatch(probe, &Command::Workspace(trace))
            .unwrap();
        assert!(probe.channelf_ext().unwrap().channelf_trace().recording);
    }

    #[test]
    fn missing_pair_names_the_preferred_board_before_saves() {
        let dir = tempfile::tempdir().unwrap();
        let problem = stage_file(dir.path(), vec![0; 0x800]);
        let saves =
            Folders::legacy(dir.path().to_owned()).path(DataFolder::Saves, &Config::default());
        crate::load_error::assert_catalogue(
            &problem,
            Family::Channelf,
            &[
                "machine-channelf",
                "model-channelf-original",
                "region-channelf-ntsc",
                "role-channelf-channelf-1",
                "revision-channelf-sl31253",
            ],
        );
        assert!(!saves.exists());
    }

    #[test]
    fn a_game_model_override_selects_system_ii_firmware_for_the_empty_slot() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_path_buf());
        let entry = &entries()[0];
        let mut config = Config::default();
        config.options.insert(MODEL_KEY.into(), "pal".into());
        config
            .game_options
            .entry(entry.key.clone())
            .or_default()
            .insert(MODEL_KEY.into(), "system2".into());
        let refusal = stage_entry(&config, &folders, entry).err().unwrap();
        let text = &refusal.problem.summary;
        assert!(text.contains("SL90025") && text.contains("SL31254"));
        assert!(!text.contains("SL31253"));
    }

    #[test]
    fn an_empty_slot_needs_the_same_firmware() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_path_buf());
        let entry = &entries()[0];
        let refusal = stage_entry(&Config::default(), &folders, entry);
        let refusal = refusal.err().expect("refused without firmware");
        assert_eq!(*refusal.locator, Locator::BuiltIn(entry.id));
        assert_eq!(refusal.problem.firmware_system, Some(System::Channelf));
        assert!(refusal.problem.summary.contains("SL31253 + SL31254"));
    }

    #[test]
    fn an_unusable_cartridge_is_refused_before_the_firmware() {
        let dir = tempfile::tempdir().unwrap();
        let mut newer = vec![0; 0x40];
        newer[..16].copy_from_slice(b"CHANNEL F       ");
        let files = [Vec::new(), vec![0; 0xf801], newer];
        let texts = files.map(|bytes| {
            let problem = stage_file(dir.path(), bytes);
            assert!(!problem.firmware);
            problem.summary
        });
        assert!(texts[0] != texts[1] && texts[1] != texts[2] && texts[0] != texts[2]);
    }
}
