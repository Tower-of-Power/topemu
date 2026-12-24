// SPDX-License-Identifier: MPL-2.0
//! Starting the Atari XEGS.
//!
//! On the desktop the console starts a cartridge, its built-in game or BASIC.
//! The two console starts have no file: their source carries one of
//! [`BUILT_IN_GAME`] and [`BASIC`], so recent games, retries and settings
//! treat them like any other. A cartridge is read once; when more than one
//! cartridge type fits it the player chooses, and the choice is saved for the
//! game. The television standard is fixed at start. The port devices, the
//! keyboard and the picture change while the game runs.
//!
//! Scripts and MCP use [`prepare`], the explicit headless launch.

use std::{
    fmt, io,
    path::{Path, PathBuf},
};

use top_content::{
    Family, FamilyProvenance, FamilyResolution, Source,
    a8::{self as cart, Scheme},
    firmware::{Folder, Slot},
};
use top_host_api::{
    CoreSession as _, EnhancementClass, HostEvent, HostEventKind, OptionCategory, OptionDef,
    OptionValue,
};
use top_i18n::t;
use top_runtime::{
    Clock, Runtime, RuntimeOptions,
    config::Config,
    input::{A8_EMPTY, A8_JOYSTICK, A8_LIGHT_GUN, A8_PADDLES},
    launch::a8::{
        FrameDigest, Images, LaunchError, Options, Setup, Sidecars, Start, ToolLaunchError,
        boot_desktop,
    },
};
use top_session::{A8_ASPECT_KEY, A8_CROP_KEY, A8_RUN_AHEAD_KEY, A8Session};
use top_ui::settings::DataFolder;

use super::{BoardSource, BoardStatus, Launch, Refusal, Staged, a5200::option};
use crate::{
    folders::{Folders, GameFiles},
    load_error::{self, Problem},
};

/// The television standard: `ntsc` or `pal`. Read at start.
pub(crate) const VIDEO_KEY: &str = "a8.video";
/// The device in each controller port.
pub(crate) const PORT_KEYS: [&str; 2] = ["a8.port1", "a8.port2"];
/// The keyboard peripheral: `auto`, `attached` or `detached`.
pub(crate) const KEYBOARD_KEY: &str = "a8.keyboard";

/// The source names of the two starts that have no cartridge.
pub(crate) const BUILT_IN_GAME: &str = "Atari XEGS (built-in game)";
pub(crate) const BASIC: &str = "Atari XEGS (BASIC)";
/// Their settings keys.
pub(crate) const BUILT_IN_GAME_KEY: &str = "a8-empty";
pub(crate) const BASIC_KEY: &str = "a8-basic";

/// Whether `path` names a start with no cartridge, and if so whether it is
/// BASIC.
pub(crate) fn console_start(path: &Path) -> Option<bool> {
    match path.to_str()? {
        BUILT_IN_GAME => Some(false),
        BASIC => Some(true),
        _ => None,
    }
}

/// Whether `key` is the settings key of a start with no cartridge.
pub(crate) fn console_key(key: &str) -> bool {
    [BUILT_IN_GAME_KEY, BASIC_KEY].contains(&key)
}

/// Cartridge types that fit the file, waiting for the player to choose.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TypeChoice {
    pub key: String,
    /// CART type numbers.
    pub candidates: Vec<u32>,
}

/// The cartridge type the player chose for this game, if any.
pub(crate) fn chosen_type(config: &Config, key: &str) -> Option<u32> {
    config
        .game_boards
        .get(key)
        .and_then(|id| id.parse().ok())
        .filter(|&id| Scheme::from_cart_type(id).is_some())
}

/// A cartridge type in the words of the box: its board and its size.
pub(crate) fn type_label(type_id: u32) -> String {
    let Some(scheme) = Scheme::from_cart_type(type_id) else {
        return t!("a8-type-other", number = type_id);
    };
    let size = (scheme.geometry().bytes / 1024).to_string();
    let size = size.as_str();
    let named = |board: &str| t!("a8-type-named", board = board, size = size);
    match scheme {
        Scheme::Standard2 | Scheme::Standard4 | Scheme::Standard8 | Scheme::Standard16 => {
            t!("a8-type-standard", size = size)
        }
        Scheme::Low8 => t!("a8-type-low", size = size),
        Scheme::Xegs32
        | Scheme::Xegs64
        | Scheme::Xegs128
        | Scheme::Xegs256
        | Scheme::Xegs512
        | Scheme::Xegs1024 => t!("a8-type-banked", size = size),
        Scheme::Xegs64Alternate => t!("a8-type-banked-alternate", size = size),
        Scheme::SwitchableXegs32
        | Scheme::SwitchableXegs64
        | Scheme::SwitchableXegs128
        | Scheme::SwitchableXegs256
        | Scheme::SwitchableXegs512
        | Scheme::SwitchableXegs1024 => t!("a8-type-banked-switchable", size = size),
        Scheme::Oss034M => named("OSS 034M"),
        Scheme::OssM091 => named("OSS M091"),
        Scheme::Oss043M => named("OSS 043M"),
        Scheme::Oss8 => named("OSS"),
        Scheme::Db32 => named("DB"),
        Scheme::Williams16 | Scheme::Williams32 | Scheme::Williams64 => named("Williams"),
        Scheme::Express => named("Express"),
        Scheme::Diamond => named("Diamond"),
        Scheme::SpartaDosX64 | Scheme::SpartaDosX128 => named("SpartaDOS X"),
        Scheme::AtraxDecoded => named("Atrax"),
        Scheme::AtraxRaw => t!("a8-type-raw", board = "Atrax", size = size),
        Scheme::AtraxSdx64 | Scheme::AtraxSdx128 => named("Atrax SDX"),
        Scheme::Mega16
        | Scheme::Mega32
        | Scheme::Mega64
        | Scheme::Mega128
        | Scheme::Mega256
        | Scheme::Mega512
        | Scheme::Mega1024
        | Scheme::Mega2048 => named("MegaCart"),
        Scheme::Phoenix => named("Phoenix"),
        Scheme::Blizzard4 | Scheme::Blizzard16 | Scheme::Blizzard32 => named("Blizzard"),
    }
}

/// The cartridge types of the file's size, for the cartridge settings page.
pub(crate) fn type_choices(bytes: &[u8]) -> impl Iterator<Item = (String, String)> {
    let len = match cart::resolve(bytes, None, &[]) {
        Ok(resolved) => Some(resolved.payload.len()),
        Err(
            cart::ResolveError::AmbiguousScheme { payload_len, .. }
            | cart::ResolveError::InvalidPayloadSize { payload_len, .. },
        ) => Some(payload_len),
        Err(_) => None,
    };
    Scheme::ALL
        .iter()
        .filter(move |scheme| Some(scheme.geometry().bytes) == len)
        .map(|scheme| {
            (
                scheme.cart_type().to_string(),
                type_label(scheme.cart_type()),
            )
        })
}

/// Cartridge summary for the Game settings page.
pub(crate) fn cartridge_status(config: &Config, key: &str, bytes: &[u8]) -> (String, bool) {
    match cart::resolve(bytes, chosen_type(config, key), &[]) {
        Ok(resolved) => (type_label(resolved.scheme.cart_type()), false),
        Err(error) => (Problem::a8_cartridge(error).summary, true),
    }
}

/// The device id a port setting names.
pub(crate) fn port_device(value: Option<&str>) -> u32 {
    match value {
        Some("empty") => A8_EMPTY,
        Some("paddles") => A8_PADDLES,
        Some("lightgun") => A8_LIGHT_GUN,
        _ => A8_JOYSTICK,
    }
}

pub(crate) fn ports(config: &Config, game: Option<&str>) -> [u32; 2] {
    PORT_KEYS.map(|port| {
        let value = game
            .and_then(|key| option(config, key, port))
            .or_else(|| config.options.get(port).map(String::as_str));
        port_device(value)
    })
}

/// Whether the keyboard is attached. Left on Automatic, only BASIC gets one.
pub(crate) fn keyboard(config: &Config, key: &str) -> bool {
    match option(config, key, KEYBOARD_KEY) {
        Some("attached") => true,
        Some("detached") => false,
        _ => key == BASIC_KEY,
    }
}

fn setup(config: &Config, key: &str, start: Start) -> Setup {
    Setup {
        pal: option(config, key, VIDEO_KEY) == Some("pal"),
        ports: ports(config, Some(key)),
        keyboard: keyboard(config, key),
        start,
    }
}

/// One verified firmware image and the file it came from.
#[derive(Clone)]
struct Rom {
    slot: Slot,
    path: PathBuf,
    bytes: Vec<u8>,
}

/// The first of `slots` that has a file: a file chosen for a slot wins over
/// what the BIOS folder holds.
#[allow(clippy::result_large_err)] // Cold launch-error path.
fn rom(config: &Config, folder: &Folder, slots: &[Slot]) -> Result<Option<Rom>, Problem> {
    let chosen = slots.iter().find_map(|&slot| {
        crate::bios::path(config, slot.key()).map(|path| (slot, path.to_path_buf()))
    });
    let found = chosen.or_else(|| {
        slots
            .iter()
            .find_map(|&slot| folder.detected(slot).map(|dump| (slot, dump.path.clone())))
    });
    found
        .map(|(slot, path)| {
            slot.read(&path)
                .map(|bytes| Rom { slot, path, bytes })
                .map_err(|error| Problem::a8_firmware_unusable(slot, &error))
        })
        .transpose()
}

/// The stock images of one start.
#[derive(Clone)]
struct Roms {
    os: Rom,
    basic: Option<Rom>,
    game: Option<Rom>,
}

/// The images the start needs, and the others the console has on board when
/// the player has them. The 32 KiB image holds all three.
#[allow(clippy::result_large_err)] // Cold launch-error path.
fn roms(config: &Config, bios_dir: &Path, start: Start) -> Result<Roms, Problem> {
    let folder = match Folder::scan(bios_dir) {
        Ok(folder) => folder,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Folder::default(),
        Err(error) => return Err(Problem::a8_firmware_unusable(Slot::A8XegsOs, &error)),
    };
    let os = rom(config, &folder, &[Slot::A8XegsCombined, Slot::A8XegsOs])?
        .ok_or_else(|| Problem::a8_firmware_missing(Slot::A8XegsOs))?;
    let combined = os.slot == Slot::A8XegsCombined;
    let (basic, game) = if combined {
        (None, None)
    } else {
        (
            rom(config, &folder, &[Slot::A8Basic])?,
            rom(config, &folder, &[Slot::A8XegsGame])?,
        )
    };
    if !combined && start == Start::Basic && basic.is_none() {
        return Err(Problem::a8_firmware_missing(Slot::A8Basic));
    }
    if !combined && start == Start::BuiltInGame && game.is_none() {
        return Err(Problem::a8_firmware_missing(Slot::A8XegsGame));
    }
    Ok(Roms { os, basic, game })
}

/// Everything a start needs beyond the file.
#[derive(Clone)]
pub(crate) struct A8Start {
    setup: Setup,
    roms: Roms,
    pub(super) sidecars: Sidecars,
    /// The live picture options, applied before the first field.
    options: Vec<(&'static str, String)>,
}

impl A8Start {
    fn new(config: &Config, key: &str, setup: Setup, roms: Roms) -> Self {
        let options = [A8_CROP_KEY, A8_ASPECT_KEY, A8_RUN_AHEAD_KEY]
            .into_iter()
            .filter_map(|name| option(config, key, name).map(|value| (name, value.to_owned())))
            .collect();
        Self {
            setup,
            roms,
            sidecars: Sidecars::default(),
            options,
        }
    }

    pub(super) const fn region(&self) -> &'static str {
        if self.setup.pal { "PAL" } else { "NTSC" }
    }

    pub(super) fn diagnostic_firmware(&self) -> Vec<crate::diagnostic_log::Firmware> {
        [
            Some(&self.roms.os),
            self.roms.basic.as_ref(),
            self.roms.game.as_ref(),
        ]
        .into_iter()
        .flatten()
        .map(|rom| {
            crate::diagnostic_log::Firmware::File(
                crate::bios::slot_label(rom.slot).0,
                rom.path.clone(),
            )
        })
        .collect()
    }

    fn boot(&self, bytes: &[u8]) -> Result<A8Session, LaunchError> {
        let image = |rom: &Option<Rom>| rom.as_ref().map(|rom| rom.bytes.clone());
        let (basic, game) = (image(&self.roms.basic), image(&self.roms.game));
        let cartridge = matches!(self.setup.start, Start::Cartridge { .. }).then_some(bytes);
        let mut session = boot_desktop(
            self.setup,
            Images {
                os: Some(&self.roms.os.bytes),
                basic: basic.as_deref(),
                built_in_game: game.as_deref(),
            },
            cartridge,
        )?;
        for (key, value) in &self.options {
            session
                .push_event(HostEvent {
                    at: None,
                    kind: HostEventKind::Option {
                        key: (*key).into(),
                        value: value.clone(),
                    },
                })
                .map_err(LaunchError::PowerOnInput)?;
        }
        Ok(session)
    }

    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        bytes: Vec<u8>,
    ) -> io::Result<(Runtime, top_runtime::FrameReceiver)> {
        let start = self.clone();
        Runtime::spawn_with(clock, None, options, move |_| {
            let mut session = start.boot(&bytes).map_err(io::Error::other)?;
            start.sidecars.install(&mut session);
            Ok(session)
        })
    }
}

/// Stage a cartridge before touching any running game.
pub(super) fn stage(
    config: &Config,
    folders: &Folders,
    source: &Source,
    key: &str,
    bytes: Vec<u8>,
    resolution: FamilyResolution,
) -> Result<Staged, Refusal> {
    let refuse = |problem| Refusal::new(source, Some(key.to_owned()), problem);
    let chosen = chosen_type(config, key);
    let type_id = match cart::resolve(&bytes, chosen, &[]) {
        Ok(resolved) => resolved.scheme.cart_type(),
        Err(error) => {
            let candidates = match &error {
                cart::ResolveError::AmbiguousScheme { candidates, .. } => Some(candidates.clone()),
                _ => None,
            };
            let mut refusal = refuse(Problem::a8_cartridge(error));
            refusal.a8_type = candidates.map(|candidates| {
                Box::new(TypeChoice {
                    key: key.to_owned(),
                    candidates,
                })
            });
            return Err(refusal);
        }
    };
    let setup = setup(config, key, Start::Cartridge { chosen });
    let label = type_label(type_id);
    ready(
        config, folders, source, key, setup, bytes, label, resolution,
    )
}

/// Stage the console with no cartridge: its built-in game or BASIC.
pub(crate) fn stage_console(
    config: &Config,
    folders: &Folders,
    source: &Source,
    basic: bool,
) -> Result<Staged, Refusal> {
    let (key, start, label) = if basic {
        (BASIC_KEY, Start::Basic, t!("a8-start-basic-name"))
    } else {
        (
            BUILT_IN_GAME_KEY,
            Start::BuiltInGame,
            t!("a8-start-game-name"),
        )
    };
    let resolution = FamilyResolution {
        family: Family::Atari8Bit,
        provenance: FamilyProvenance::Extension,
        conflicting_hints: false,
    };
    ready(
        config,
        folders,
        source,
        key,
        setup(config, key, start),
        Vec::new(),
        label,
        resolution,
    )
}

/// Check the firmware and the machine, so that a refusal leaves the running
/// game alone.
#[allow(clippy::too_many_arguments)]
fn ready(
    config: &Config,
    folders: &Folders,
    source: &Source,
    key: &str,
    setup: Setup,
    bytes: Vec<u8>,
    label: String,
    resolution: FamilyResolution,
) -> Result<Staged, Refusal> {
    let refuse = |problem| Refusal::new(source, Some(key.to_owned()), problem);
    let roms =
        roms(config, &folders.path(DataFolder::Bios, config), setup.start).map_err(&refuse)?;
    let mut start = A8Start::new(config, key, setup, roms);
    start.boot(&bytes).map_err(|error| {
        refuse(load_error::from_start(
            &io::Error::other(error),
            &source.path,
        ))
    })?;
    if matches!(setup.start, Start::Cartridge { .. }) && source.member.is_none() {
        start.sidecars = Sidecars::discover(&source.path);
    }
    let files = save_files(folders, config, key);
    let board = BoardStatus {
        short: label.clone(),
        full: label,
        source: BoardSource::Explicit,
        ..super::system_status(resolution)
    };
    Ok(Staged {
        trace: crate::load_trace::Trace::default(),
        discovery: None,
        mdplus: None,
        mdplus_off: None,
        patch_title: None,
        content: Vec::new(),
        locator: source.clone().into(),
        key: key.to_owned(),
        files,
        board,
        svp_cartridge_boot: false,
        family: resolution.family,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::A8(Box::new(start)),
        // No cartridge of this console keeps a save.
        save_enabled: false,
        bytes,
    })
}

/// Savestate paths of one game (ADR-0066 §2.5): `a8-<key>` for a cartridge,
/// and the key itself for a start with no cartridge. The console has no
/// cartridge saves, so the save path is never written.
pub(crate) fn save_files(folders: &Folders, config: &Config, key: &str) -> GameFiles {
    let saves = folders.path(DataFolder::Saves, config);
    let states = folders.path(DataFolder::States, config);
    let stem = if console_key(key) {
        key.to_owned()
    } else {
        format!("a8-{key}")
    };
    GameFiles {
        save: saves.join(format!("{stem}.sav")),
        slots: std::array::from_fn(|i| states.join(format!("{stem}.slot{}.state", i + 1))),
        notice: None,
    }
}

/// The rows of the Atari XEGS settings page. The television standard is read
/// at start; the rest applies at once.
pub(crate) fn option_schema() -> (Vec<OptionCategory>, Vec<OptionDef>) {
    use EnhancementClass::{Configuration, FinalPresentation, InformedPresentation};

    let category = |key: &str, label: &str| OptionCategory {
        key: key.into(),
        label: label.into(),
        description: String::new(),
    };
    let row = |area: &str,
               key: &str,
               label: &str,
               description: &str,
               values: &[(&str, &str)],
               enhancement| OptionDef {
        key: key.into(),
        label: label.into(),
        description: description.into(),
        category: Some(area.into()),
        values: values
            .iter()
            .map(|&(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: values[0].0.into(),
        takes_effect_on_load: key == VIDEO_KEY,
        enhancement: Some(enhancement),
    };
    let port = |key, label| {
        row(
            "controls",
            key,
            label,
            "What is plugged into this port of the console.",
            &[
                ("joystick", "Joystick"),
                ("paddles", "Paddles"),
                ("lightgun", "XG-1 light gun"),
                ("empty", "Nothing"),
            ],
            Configuration,
        )
    };
    let rows = vec![
        row(
            "general",
            VIDEO_KEY,
            "Television standard",
            "NTSC consoles were sold in the Americas, PAL consoles in Europe.",
            &[("ntsc", "NTSC"), ("pal", "PAL")],
            Configuration,
        ),
        row(
            "general",
            A8_RUN_AHEAD_KEY,
            "Run-ahead",
            "Shows the next frames early to hide input lag.",
            &[("0", "Off"), ("1", "One frame"), ("2", "Two frames")],
            InformedPresentation,
        ),
        port(PORT_KEYS[0], "Port 1"),
        port(PORT_KEYS[1], "Port 2"),
        row(
            "controls",
            KEYBOARD_KEY,
            "Keyboard",
            "The XEGS keyboard plugs into the console. Automatic attaches it for BASIC.",
            &[
                ("auto", "Automatic"),
                ("attached", "Attached"),
                ("detached", "Detached"),
            ],
            Configuration,
        ),
        row(
            "video",
            A8_CROP_KEY,
            "Borders",
            "Hide the borders around the picture or show all of it.",
            &[("active", "Hidden"), ("full", "Shown")],
            FinalPresentation,
        ),
        row(
            "video",
            A8_ASPECT_KEY,
            "Aspect ratio",
            "The shape of the picture.",
            &[("television", "TV"), ("square", "Square pixels")],
            FinalPresentation,
        ),
    ];
    (
        vec![
            category("general", "General"),
            category("controls", "Controls"),
            category("video", "Video"),
        ],
        rows,
    )
}

pub(crate) fn prepare(
    mut options: Options,
    base: &Path,
    config: &Config,
    emit: impl FnMut(FrameDigest),
) -> io::Result<A8Session> {
    if options.bios_dir.is_none() && options.bios.is_none() && options.testboot.is_none() {
        let folder = crate::folders::headless_folders()?.path(DataFolder::Bios, config);
        if folder.is_dir() {
            options.bios_dir = Some(folder);
        }
    }
    let mut session = options.start(base).map_err(error)?;
    options.run(&mut session, base, emit).map_err(error)?;
    Ok(session)
}

pub(crate) fn error(error: ToolLaunchError) -> io::Error {
    io::Error::other(ToolProblem(error))
}

#[derive(Debug)]
struct ToolProblem(ToolLaunchError);

impl fmt::Display for ToolProblem {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let detail = self.0.to_string();
        let message = match &self.0 {
            ToolLaunchError::InvalidPort { port, value } => t!(
                "a8-invalid-port",
                port = u32::from(*port),
                device = value.as_str()
            ),
            ToolLaunchError::Launch(LaunchError::Cartridge(_)) => {
                t!("a8-cartridge-help", detail = detail.as_str())
            }
            ToolLaunchError::Launch(LaunchError::WrongCartridgeFamily) => t!("a8-cartridge-family"),
            ToolLaunchError::Launch(
                LaunchError::Firmware(_)
                | LaunchError::FirmwareHashMissing { .. }
                | LaunchError::FirmwareHashMismatch { .. }
                | LaunchError::FirmwareRead { .. },
            ) => t!("a8-firmware-help", detail = detail.as_str()),
            _ => detail,
        };
        out.write_str(&message)
    }
}

impl std::error::Error for ToolProblem {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_ui::game_list::System;

    fn stage_cart(config: &Config, dir: &Path, bytes: Vec<u8>) -> Result<Staged, Refusal> {
        let path = dir.join("cart.car");
        std::fs::write(&path, &bytes).unwrap();
        let key = crate::game_key(&bytes);
        stage(
            config,
            &Folders::legacy(dir.to_path_buf()),
            &Source::file(&path),
            &key,
            bytes,
            FamilyResolution {
                family: Family::Atari8Bit,
                provenance: FamilyProvenance::Header,
                conflicting_hints: false,
            },
        )
    }

    #[test]
    fn a_file_that_fits_several_cartridge_types_asks_for_one() {
        let dir = tempfile::tempdir().unwrap();
        let refusal = stage_cart(&Config::default(), dir.path(), vec![0x42; 8 * 1024])
            .err()
            .expect("an 8 KiB image has several types");
        let choice = refusal.a8_type.expect("the candidates");
        assert_eq!(choice.candidates, [1, 39, 44, 53]);
        // Every candidate is named apart from the others.
        let labels: Vec<_> = choice.candidates.iter().map(|&id| type_label(id)).collect();
        for (i, label) in labels.iter().enumerate() {
            assert!(!labels[i + 1..].contains(label), "{labels:?}");
        }
    }

    #[test]
    fn a_saved_type_reaches_the_firmware_check() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = vec![0x42; 8 * 1024];
        let mut config = Config::default();
        config
            .game_boards
            .insert(crate::game_key(&bytes), "1".into());
        let refusal = stage_cart(&config, dir.path(), bytes)
            .err()
            .expect("no firmware in an empty folder");
        assert!(refusal.a8_type.is_none());
        assert!(refusal.problem.firmware);
        assert_eq!(refusal.problem.firmware_system, Some(System::Atari8Bit));
    }

    #[test]
    fn a_console_start_without_firmware_says_which_rom_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        for (name, basic) in [(BUILT_IN_GAME, false), (BASIC, true)] {
            let source = Source::file(name);
            assert_eq!(console_start(&source.path), Some(basic));
            assert_eq!(source.title(), name);
            let refusal = stage_console(
                &Config::default(),
                &Folders::legacy(dir.path().to_path_buf()),
                &source,
                basic,
            )
            .err()
            .expect("no firmware in an empty folder");
            assert!(refusal.problem.firmware);
            assert!(
                refusal.problem.summary.contains("32 KB"),
                "{}",
                refusal.problem.summary
            );
        }
        assert_eq!(console_start(Path::new("game.car")), None);
    }

    #[test]
    fn settings_choose_the_television_the_ports_and_the_keyboard() {
        let mut config = Config::default();
        let start = Start::Cartridge { chosen: None };
        assert_eq!(
            setup(&config, "game", start),
            Setup {
                pal: false,
                ports: [A8_JOYSTICK; 2],
                keyboard: false,
                start,
            }
        );
        // Left on Automatic, BASIC has a keyboard.
        assert!(keyboard(&config, BASIC_KEY));
        assert!(!keyboard(&config, BUILT_IN_GAME_KEY));

        config.options.insert(VIDEO_KEY.into(), "pal".into());
        config.options.insert(PORT_KEYS[0].into(), "paddles".into());
        config
            .options
            .insert(PORT_KEYS[1].into(), "lightgun".into());
        config
            .game_options
            .entry(BASIC_KEY.into())
            .or_default()
            .insert(KEYBOARD_KEY.into(), "detached".into());
        let set = setup(&config, BASIC_KEY, Start::Basic);
        assert!(set.pal);
        assert_eq!(set.ports, [A8_PADDLES, A8_LIGHT_GUN]);
        assert!(!set.keyboard);
    }

    #[test]
    fn every_setting_has_a_default_among_its_choices() {
        let (categories, rows) = option_schema();
        for row in &rows {
            assert!(row.values.iter().any(|value| value.key == row.default));
            assert!(
                categories
                    .iter()
                    .any(|category| Some(&category.key) == row.category.as_ref()),
                "{}",
                row.key
            );
            assert_eq!(
                row.takes_effect_on_load,
                row.key == VIDEO_KEY,
                "{}",
                row.key
            );
        }
    }
}
