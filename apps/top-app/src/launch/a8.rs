// SPDX-License-Identifier: MPL-2.0
//! Starting the Atari XEGS.
//!
//! On the desktop the console starts a cartridge, its built-in game or BASIC.
//! The two console starts are built-in library entries (ADR-0066 §2.8).
//! A cartridge is read once. When more than one cartridge type fits, the
//! player's choice is saved for the game. The television standard is fixed
//! at start. The port devices, keyboard and picture change while the game runs.
//!
//! Scripts and MCP use [`prepare`], the explicit headless launch.

use std::{
    fmt, io,
    path::{Path, PathBuf},
};

use top_content::{
    BuiltInId, ContentId, Family, FamilyProvenance, FamilyResolution, Locator, Profile, Source,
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
    content_key::{A8_BASIC, A8_BUILT_IN_GAME, is_a8_console},
    input::{A8_EMPTY, A8_JOYSTICK, A8_LIGHT_GUN, A8_PADDLES},
    launch::a8::{
        FrameDigest, Images, LaunchError, Options, Setup, Sidecars, Start, ToolLaunchError,
        boot_desktop,
    },
};
use top_session::{A8_ASPECT_KEY, A8_CROP_KEY, A8_RUN_AHEAD_KEY, A8Session};
use top_ui::{game_list::System, settings::DataFolder};

use super::{BoardSource, BoardStatus, Launch, Refusal, Staged, a5200::option};
use crate::{
    folders::{Folders, GameFiles},
    library::built_in::Entry,
    load_error::{self, Problem},
};

/// The television standard: `ntsc` or `pal`. Read at start.
pub(crate) const VIDEO_KEY: &str = "a8.video";
/// The device in each controller port.
pub(crate) const PORT_KEYS: [&str; 2] = ["a8.port1", "a8.port2"];
/// The keyboard peripheral: `auto`, `attached` or `detached`.
pub(crate) const KEYBOARD_KEY: &str = "a8.keyboard";

/// Permanent ids used by the library to store a player's marks.
pub(crate) const BUILT_IN_GAME_ID: BuiltInId = BuiltInId::new("a8/built-in-game");
pub(crate) const BASIC_ID: BuiltInId = BuiltInId::new("a8/basic");

pub(crate) fn entries() -> Vec<Entry> {
    let profile = Profile::from_key(System::Atari8Bit.info().key).expect("Atari XEGS profile");
    [
        (BUILT_IN_GAME_ID, A8_BUILT_IN_GAME, "a8-start-game-name"),
        (BASIC_ID, A8_BASIC, "a8-start-basic-name"),
    ]
    .into_iter()
    .map(|(id, key, name)| Entry {
        id,
        key: key.into(),
        name,
        names: &[],
        box_contents: None,
        content: ContentId {
            profile,
            media: Vec::new(),
        },
        start: stage_console,
    })
    .collect()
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
        _ => key == A8_BASIC,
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

/// The stock images of one start. Only cartridges can omit the OS file.
#[derive(Clone)]
struct Roms {
    os: Option<Rom>,
    basic: Option<Rom>,
    game: Option<Rom>,
}

impl Roms {
    fn missing_firmware(&self, start: Start) -> Option<Problem> {
        if self.os.is_none() && !matches!(start, Start::Cartridge { .. }) {
            return Some(Problem::a8_firmware_missing(Slot::A8XegsOs));
        }
        if self.combined() {
            return None;
        }
        match start {
            Start::Basic if self.basic.is_none() => {
                Some(Problem::a8_firmware_missing(Slot::A8Basic))
            }
            Start::BuiltInGame if self.game.is_none() => {
                Some(Problem::a8_firmware_missing(Slot::A8XegsGame))
            }
            _ => None,
        }
    }

    fn combined(&self) -> bool {
        self.os
            .as_ref()
            .is_some_and(|rom| rom.slot == Slot::A8XegsCombined)
    }
}

/// The images the start needs, and the others the console has on board when
/// the player has them. The 32 KiB image holds all three.
#[allow(clippy::result_large_err)] // Cold launch-error path.
fn roms(config: &Config, bios_dir: &Path, start: Start) -> Result<Roms, Problem> {
    let folder = match Folder::scan_for(
        bios_dir,
        &[
            Slot::A8XegsCombined,
            Slot::A8XegsOs,
            Slot::A8Basic,
            Slot::A8XegsGame,
        ],
    ) {
        Ok(folder) => folder,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Folder::default(),
        Err(error) => return Err(Problem::a8_firmware_unusable(Slot::A8XegsOs, &error)),
    };
    let mut images = Roms {
        os: rom(config, &folder, &[Slot::A8XegsCombined, Slot::A8XegsOs])?,
        basic: None,
        game: None,
    };
    if !images.combined() && (images.os.is_some() || matches!(start, Start::Cartridge { .. })) {
        images.basic = rom(config, &folder, &[Slot::A8Basic])?;
        images.game = rom(config, &folder, &[Slot::A8XegsGame])?;
    }
    if let Some(problem) = images.missing_firmware(start) {
        return Err(problem);
    }
    Ok(images)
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
        use crate::diagnostic_log::Firmware;
        use sha2::{Digest, Sha256};

        let file =
            |rom: &Rom| Firmware::File(crate::bios::slot_label(rom.slot).0, rom.path.clone());
        let os = self.roms.os.as_ref().map_or_else(
            || {
                let hash = Sha256::digest(top_content::firmware::a8::OPEN_OS.as_slice());
                Firmware::sha256("TopEmu XEGS cartridge OS", &hash.into())
            },
            file,
        );
        std::iter::once(os)
            .chain(self.roms.basic.iter().map(file))
            .chain(self.roms.game.iter().map(file))
            .collect()
    }

    fn boot(&self, bytes: &[u8]) -> Result<A8Session, LaunchError> {
        let cartridge = matches!(self.setup.start, Start::Cartridge { .. }).then_some(bytes);
        let mut session = boot_desktop(
            self.setup,
            Images {
                os: self.roms.os.as_ref().map(|rom| rom.bytes.as_slice()),
                basic: self.roms.basic.as_ref().map(|rom| rom.bytes.as_slice()),
                built_in_game: self.roms.game.as_ref().map(|rom| rom.bytes.as_slice()),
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

const fn board_source(provenance: cart::Provenance) -> BoardSource {
    match provenance {
        cart::Provenance::Override => BoardSource::Explicit,
        cart::Provenance::Hash => BoardSource::Catalogue,
        cart::Provenance::Header => BoardSource::Header,
        cart::Provenance::Heuristic => BoardSource::Detected,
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
    let (type_id, source_kind) = match cart::resolve(&bytes, chosen, &[]) {
        Ok(resolved) => (
            resolved.scheme.cart_type(),
            board_source(resolved.provenance),
        ),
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
        config,
        folders,
        source.into(),
        key,
        setup,
        bytes,
        label,
        resolution,
        source_kind,
    )
}

fn start_for_id(id: BuiltInId) -> Option<Start> {
    match id {
        BUILT_IN_GAME_ID => Some(Start::BuiltInGame),
        BASIC_ID => Some(Start::Basic),
        _ => None,
    }
}

/// Stage the console with no cartridge: its built-in game or BASIC.
fn stage_console(config: &Config, folders: &Folders, entry: &Entry) -> Result<Staged, Refusal> {
    let locator = entry.id.into();
    let Some(start) = start_for_id(entry.id) else {
        let problem = Problem::new("This version does not have this title.", entry.id.as_str());
        return Err(Refusal::of(locator, None, problem));
    };
    let key = entry.key.as_str();
    let resolution = FamilyResolution {
        family: Family::Atari8Bit,
        provenance: FamilyProvenance::Declaration,
        conflicting_hints: false,
    };
    let source = super::system_status(resolution).source;
    ready(
        config,
        folders,
        locator,
        key,
        setup(config, key, start),
        Vec::new(),
        t!(entry.name),
        resolution,
        source,
    )
}

/// Check the firmware and the machine, so that a refusal leaves the running
/// game alone.
#[allow(clippy::too_many_arguments)]
fn ready(
    config: &Config,
    folders: &Folders,
    locator: Locator,
    key: &str,
    setup: Setup,
    bytes: Vec<u8>,
    label: String,
    resolution: FamilyResolution,
    board_source: BoardSource,
) -> Result<Staged, Refusal> {
    let refuse = |problem| Refusal::of(locator.clone(), Some(key.to_owned()), problem);
    let roms =
        roms(config, &folders.path(DataFolder::Bios, config), setup.start).map_err(&refuse)?;
    let mut start = A8Start::new(config, key, setup, roms);
    let files = save_files(folders, config, key);
    let file = locator.file();
    let error_path = file.map_or(files.save.as_path(), |source| source.path.as_path());
    start
        .boot(&bytes)
        .map_err(|error| refuse(load_error::from_start(&io::Error::other(error), error_path)))?;
    if let Some(source) = file.filter(|source| source.member.is_none()) {
        start.sidecars = Sidecars::discover(&source.path);
    }
    let board = BoardStatus {
        short: label.clone(),
        full: label,
        source: board_source,
        ..super::system_status(resolution)
    };
    Ok(Staged {
        trace: crate::load_trace::Trace::default(),
        discovery: None,
        mdplus: None,
        mdplus_off: None,
        patch_title: None,
        content: Vec::new(),
        locator,
        key: key.to_owned(),
        files,
        board,
        svp_cartridge_boot: false,
        movie: None,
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
    let stem = if is_a8_console(key) {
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
    fn a_saved_type_starts_with_the_bundled_cartridge_os() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = vec![0x42; 8 * 1024];
        let mut config = Config::default();
        config
            .game_boards
            .insert(crate::game_key(&bytes), "1".into());
        let staged = stage_cart(&config, dir.path(), bytes).unwrap();
        let Launch::A8(start) = staged.launch else {
            panic!("expected an XEGS cartridge");
        };
        assert!(matches!(
            start.diagnostic_firmware().as_slice(),
            [crate::diagnostic_log::Firmware::Known(_, hash)] if hash.starts_with("SHA-256 ")
        ));
        let session = start.boot(&staged.bytes).unwrap();
        assert_eq!(
            session.boot_identity().firmware_origin,
            top_session::a8::A8FirmwareOrigin::Open
        );
    }

    #[test]
    fn a_bad_selected_xegs_os_cannot_fall_back_to_the_bundled_one() {
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("invalid.bin");
        let start = Start::Cartridge { chosen: Some(1) };
        for slot in [Slot::A8XegsOs, Slot::A8XegsCombined] {
            std::fs::write(&bad, vec![0; usize::try_from(slot.size()).unwrap()]).unwrap();
            let mut config = Config::default();
            crate::bios::set_path(&mut config, slot.key(), bad.to_str());
            let problem = roms(&config, dir.path(), start).err().unwrap();
            assert!(problem.firmware);
            assert_eq!(problem.firmware_system, Some(System::Atari8Bit));
        }
    }

    #[test]
    fn the_console_entries_keep_their_ids_keys_and_starts() {
        let entries = entries();
        let declared: Vec<_> = entries
            .iter()
            .map(|entry| {
                (
                    entry.id.as_str(),
                    entry.key.as_str(),
                    start_for_id(entry.id),
                )
            })
            .collect();
        assert_eq!(
            declared,
            [
                ("a8/built-in-game", "a8-empty", Some(Start::BuiltInGame)),
                ("a8/basic", "a8-basic", Some(Start::Basic)),
            ]
        );
        assert_eq!(entries[0].content, entries[1].content);
        assert!(entries[0].content.media.is_empty());
        assert_eq!(start_for_id(BuiltInId::new("a8/unknown")), None);
    }

    #[test]
    fn a_console_start_without_firmware_says_which_rom_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let expected = Problem::a8_firmware_missing(Slot::A8XegsOs);
        for entry in entries() {
            let refusal = super::super::stage_located(
                &Config::default(),
                &Folders::legacy(dir.path().to_path_buf()),
                &entry.id.into(),
                Some(&entry),
                None,
                &crate::load_trace::Trace::default(),
            )
            .err()
            .expect("no firmware in an empty folder");
            assert_eq!(*refusal.locator, Locator::BuiltIn(entry.id));
            assert_eq!(refusal.key.as_deref(), Some(entry.key.as_str()));
            assert!(refusal.problem.firmware);
            assert_eq!(refusal.problem.firmware_system, Some(System::Atari8Bit));
            assert_eq!(*refusal.problem, expected);
        }
    }

    #[test]
    fn xegs_console_starts_name_only_the_missing_firmware_socket() {
        // After inventory verification the slot alone identifies a socket.
        let image = |slot| Rom {
            slot,
            path: PathBuf::new(),
            bytes: Vec::new(),
        };
        let mut images = Roms {
            os: Some(image(Slot::A8XegsOs)),
            basic: None,
            game: Some(image(Slot::A8XegsGame)),
        };
        let cartridge = Start::Cartridge { chosen: None };
        let basic = images.missing_firmware(Start::Basic).unwrap();
        assert_eq!(basic, Problem::a8_firmware_missing(Slot::A8Basic));
        assert!(images.missing_firmware(Start::BuiltInGame).is_none());
        assert!(images.missing_firmware(cartridge).is_none());

        images.basic = Some(image(Slot::A8Basic));
        images.game = None;
        let game = images.missing_firmware(Start::BuiltInGame).unwrap();
        assert_eq!(game, Problem::a8_firmware_missing(Slot::A8XegsGame));
        assert_ne!(game.summary, basic.summary);
        assert!(images.missing_firmware(Start::Basic).is_none());
        assert!(images.missing_firmware(cartridge).is_none());

        images.os = Some(image(Slot::A8XegsCombined));
        images.basic = None;
        assert!(images.missing_firmware(Start::Basic).is_none());
        assert!(images.missing_firmware(Start::BuiltInGame).is_none());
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
        assert!(keyboard(&config, A8_BASIC));
        assert!(!keyboard(&config, A8_BUILT_IN_GAME));

        config.options.insert(VIDEO_KEY.into(), "pal".into());
        config.options.insert(PORT_KEYS[0].into(), "paddles".into());
        config
            .options
            .insert(PORT_KEYS[1].into(), "lightgun".into());
        config
            .game_options
            .entry(A8_BASIC.into())
            .or_default()
            .insert(KEYBOARD_KEY.into(), "detached".into());
        let set = setup(&config, A8_BASIC, Start::Basic);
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

    #[test]
    fn board_source_follows_resolution_provenance() {
        assert_eq!(
            board_source(cart::Provenance::Override),
            BoardSource::Explicit
        );
        assert_eq!(board_source(cart::Provenance::Hash), BoardSource::Catalogue);
        assert_eq!(board_source(cart::Provenance::Header), BoardSource::Header);
        assert_eq!(
            board_source(cart::Provenance::Heuristic),
            BoardSource::Detected
        );
        let declared = FamilyResolution {
            family: Family::Atari8Bit,
            provenance: FamilyProvenance::Declaration,
            conflicting_hints: false,
        };
        assert_eq!(
            super::super::system_status(declared).source,
            BoardSource::Explicit
        );
    }
}
