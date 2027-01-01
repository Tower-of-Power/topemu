// SPDX-License-Identifier: MPL-2.0
//! Desktop admission of Jaguar cartridges and Jaguar CD discs: settings rows,
//! firmware slots, save paths, and the explicit `--jaguar` command line.
//!
//! Library launches find firmware by SHA-1 in the BIOS folder (or the files
//! chosen in Settings → BIOS). The hashes are the rows
//! `top_core::jag::Firmware::resolve` accepts.
//!
//! An executable starts from a development boot ROM as `--sideload` does. The
//! library finds that ROM and its ready PC by hash, and refuses the launch
//! without one.
//!
//! A cartridge image without its boot header takes the same path when such a
//! ROM is at hand. Otherwise the boot ROM that TopEmu carries starts it as a
//! cartridge whose header is blank, so the player needs no other file than for
//! any cartridge (ADR-0035). Hardcore mode refuses it on either path.
//!
//! A whole cartridge starts from the carried boot ROM too when no boot ROM is
//! chosen or found, and the player is told. A disc, a boot ROM the player named
//! or chose, and Hardcore mode never fall back.

use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs,
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::Arc,
};

use sha1::{Digest as _, Sha1};
use sha2::Sha256;
use top_content::{
    FamilyResolution, ResidentDisc, Source,
    firmware::{identity::local_first, images},
    jaguar::{self, Media},
};
use top_host_api::{EnhancementClass, OptionCategory, OptionDef, OptionValue};
use top_i18n::t;
use top_runtime::{
    Clock, FrameReceiver, Runtime, RuntimeOptions,
    config::Config,
    content_key,
    launch::jag::{
        Board, BootError, Cartridge, CartridgeBoard, CartridgeFormat, CdMedia, CdSpeed, ClockScale,
        Console, Executable, ExecutableFormat, ExecutionProfile, Expansion, Firmware, JagLaunch,
        JagOptions, JagStandard, MAX_EXECUTABLE_LEN, MemoryTrack, OPEN_BOOT_SHA1, Profile, Role,
        Sideload, SideloadError,
        replay::{RecordedFirmware, cartridge_of_movie, from_movie},
    },
    movie::BenchMovie,
};
use top_session::jag::{CARTRIDGE_BOARD_KEY, EXECUTION_PROFILE_KEY};
use top_ui::{
    game_list::System,
    settings::{BiosRow, DataFolder},
};

use super::{
    BoardSource, BoardStatus, GameRuntime, Launch, Problem, Refusal, Staged,
    ngcd::option,
    replay::{Replays, refused},
};
use crate::{
    bios,
    folders::{Folders, GameFiles},
    load_trace::Trace,
};

/// The device row of each controller port; a change applies to the running
/// game.
pub(crate) const PORTS: [&str; 2] = ["jag_port_1", "jag_port_2"];
const REGION: &str = "jag_region";
const BOOT: &str = "jag_boot_rom";
const CD_UNIT: &str = "jag_cd_unit";
const MEMORY_TRACK: &str = "jag_memory_track_chip";
const CATEGORY: &str = "jag_machine";

/// Port choices with their controller codes. The mice are read on port 2 only.
const DEVICES: [(&str, &str, u32); 8] = [
    ("none", "Nothing connected", 0),
    ("pad", "Jaguar Control Pad", 1),
    ("tap", "Team Tap", 2),
    ("rotary", "Rotary controller", 3),
    ("rotary_id", "Rotary controller (detectable)", 4),
    ("mouse_st", "Atari ST mouse", 5),
    ("mouse_amiga", "Amiga mouse", 6),
    ("mouse_amiga_st", "Amiga mouse on ST adapter", 7),
];
const FIRST_MOUSE: u32 = 5;

/// Option value, name, image and SHA-1.
type BootRom = (&'static str, &'static str, Console, &'static str);
/// Console boot ROMs.
const BOOT_ROMS: [BootRom; 4] = [
    (
        "k",
        "Series K",
        Console::SeriesK,
        "f8991b0c385f4e5002fa2a7e2f5e61e8c5213356",
    ),
    (
        "m",
        "Model M",
        Console::ModelM,
        "af643900fea84234e08b616a6d27f03f0a61db96",
    ),
    (
        "stub93",
        "Stubulator '93",
        Console::Stubulator93,
        "8377ff6c6527721e2e7f8458314d782925ce4590",
    ),
    (
        "stub94",
        "Stubulator '94",
        Console::Stubulator94,
        "4f87982b6e16072e58a5653a3f763c8b4b3bffcc",
    ),
];
/// The boot ROM that TopEmu carries. It starts cartridges only: when the player
/// asks for it, for an image without its boot header, and when there is no other
/// boot ROM (ADR-0035).
const TOPEMU_ROM: BootRom = (
    "topemu",
    "TopEmu open boot ROM",
    Console::TopEmu,
    OPEN_BOOT_SHA1,
);
const WAVE_SHA1: &str = "58117e11fd6478c521fbd3fdbe157f39567552f0";
const CD_RETAIL_SHA1: &str = "73883e7a6e9b132452436f7ab1aeaeb0776428e5";
const CD_DEVELOPER_SHA1: &str = "d61b7b5912118f114ef00cf44966a5ef62e455a5";
const BOOT_LEN: u64 = 0x2_0000;
const WAVE_LEN: u64 = 0x1000;
const CD_LEN: u64 = 0x4_0000;
/// The board choice that also connects a computer for the program's text.
const SKUNKBOARD_CONSOLE: &str = "skunkboard_console";
const SKUNKBOARD_FILES: &str = "skunkboard_files";
const GAMEDRIVE_CARD: &str = "gamedrive_card";

const SKUNKBOARD_LEN: u64 = jaguar::BOOT_HEADER_LEN as u64;
/// Skunkboard firmware 3.0.2, 3.0.1 and 2.0.5, for the board revisions that
/// `top_cart::skunkboard` models.
const SKUNKBOARD_SHA1: [&str; 3] = [
    "322162663c4f2e992d30680f2eb45fa479815c9d",
    "0218b1fff9099a4c602383d8884d50ac793d967e",
    "ad090719a1dc9284a56170ddc7c235b8bbd10e37",
];
/// The largest unbanked cartridge plus a copier header.
const MAX_CARTRIDGE: u64 = 6 * 1024 * 1024 + 512;

/// A Jaguar CD session's key, from the library or the command line.
pub(crate) fn cd_game_key(key: &str) -> bool {
    content_key::is_jag_cd(key)
}

fn media(bytes: &[u8], path: &Path) -> Media {
    let extension = path.extension().and_then(|extension| extension.to_str());
    jaguar::classify_declared(extension, bytes, bytes.len() as u64)
}

/// The upload an image starts as; `None` for a cartridge the console boots.
fn upload(bytes: &[u8], path: &Path) -> Option<Result<Executable, SideloadError>> {
    match media(bytes, path) {
        Media::Cartridge => None,
        Media::Headerless => Some(Executable::headerless(bytes)),
        Media::Executable => Some(Executable::parse(bytes)),
    }
}

/// The board a game's cartridge image is put on.
fn cartridge_board(config: &Config, game: &str) -> CartridgeBoard {
    match option(config, game, CARTRIDGE_BOARD_KEY) {
        Some("skunkboard" | SKUNKBOARD_CONSOLE | SKUNKBOARD_FILES) => CartridgeBoard::Skunkboard,
        Some("gamedrive" | GAMEDRIVE_CARD) => CartridgeBoard::GameDrive,
        _ => CartridgeBoard::Standard,
    }
}

/// The bytes from `$802000` that a game set to the Skunkboard has in its flash,
/// as after a flash upload. The board's firmware takes the place of the boot
/// header, so an image without one needs no development boot ROM. `None` for
/// another board, and for an executable, which stays an upload.
fn skunkboard_program(
    config: &Config,
    game: &str,
    bytes: &[u8],
    path: &Path,
) -> Option<Result<Vec<u8>, String>> {
    if cartridge_board(config, game) != CartridgeBoard::Skunkboard {
        return None;
    }
    match media(bytes, path) {
        Media::Executable => None,
        Media::Headerless => Some(Ok(bytes.to_vec())),
        Media::Cartridge => Some(
            Cartridge::parse(bytes, format_of(path))
                .map(|cartridge| {
                    let program = cartridge.bytes().get(jaguar::BOOT_HEADER_LEN..);
                    program.unwrap_or_default().to_vec()
                })
                .map_err(|error| error.to_string()),
        ),
    }
}

/// The cartridge the console boots, on the board the game's setting names. The
/// Skunkboard starts its own firmware instead, see [`skunkboard_program`].
fn boot_cartridge(
    config: &Config,
    game: &str,
    bytes: &[u8],
    path: &Path,
) -> Result<Cartridge, String> {
    match cartridge_board(config, game) {
        CartridgeBoard::GameDrive => Cartridge::gamedrive(bytes),
        _ => Cartridge::parse(bytes, format_of(path)),
    }
    .map_err(|error| error.to_string())
}

fn upload_status(executable: &Executable) -> String {
    let format = match executable.format() {
        ExecutableFormat::Abs => "ABS",
        ExecutableFormat::Coff => "COFF",
        ExecutableFormat::JagServer => "JagServer",
        ExecutableFormat::Headerless => {
            let len = executable.image().len() + jaguar::BOOT_HEADER_LEN;
            #[allow(clippy::cast_precision_loss)] // At most 6 MiB.
            let size = len as f64 / (1024. * 1024.);
            // Half a megabyte is a common size, a stray byte is not worth one.
            let size = format!("{size:.1}");
            let size = size.strip_suffix(".0").unwrap_or(&size);
            return t!("jaguar-headerless-size", size = size.to_owned());
        }
    };
    t!("jaguar-executable", format = format)
}

/// What a cartridge's settings page says about the image, and whether it is a
/// problem.
pub(crate) fn cartridge_status(
    config: &Config,
    game: &str,
    bytes: &[u8],
    source: &Source,
) -> (String, bool) {
    match upload(bytes, source.game_path()) {
        Some(Ok(executable)) => return (upload_status(&executable), false),
        Some(Err(error)) => return (sideload_message(error), true),
        None => {}
    }
    match boot_cartridge(config, game, bytes, source.game_path()) {
        Ok(cartridge) => {
            #[allow(clippy::cast_precision_loss)] // At most 16 MiB.
            let size = cartridge.bytes().len() as f64 / (1024. * 1024.);
            (
                t!("jaguar-cartridge-size", size = format!("{size:.0}")),
                false,
            )
        }
        Err(_) => (t!("jaguar-cartridge-invalid"), true),
    }
}

pub(crate) fn disc_key(disc: &ResidentDisc) -> String {
    content_key::jag_disc(disc.fingerprint())
}

/// The bytes a cartridge's EEPROM keeps; `None` for one without, or for a
/// file that is no cartridge.
#[allow(clippy::redundant_closure_for_method_calls)]
pub(crate) fn eeprom_len(
    config: &Config,
    game: &str,
    bytes: &[u8],
    source: &Source,
) -> Option<usize> {
    let path = source.game_path();
    if skunkboard_program(config, game, bytes, path).is_some() {
        return None;
    }
    let cartridge = match upload(bytes, path) {
        Some(executable) => executable.ok()?.cartridge()?,
        None => boot_cartridge(config, game, bytes, path).ok()?,
    };
    cartridge.profile().eeprom.map(|part| part.bytes())
}

/// The Jaguar CD stores, in slot order: the Memory Track cartridge's EEPROM,
/// the CD unit's EEPROM and the Memory Track flash. They belong to the CD
/// hardware, so the video standard does not name them: a player who changes
/// it keeps the saves.
pub(crate) fn cd_save_paths(config: &Config, folders: &Folders, game: &str) -> [PathBuf; 3] {
    let part = memory_track_part(config, game).unwrap_or(MemoryTrack::At29c010);
    let saves = folders.path(DataFolder::Saves, config);
    [
        saves.join("jag-memory-track-cart-eeprom.srm"),
        saves.join("jag-cd-butch2-eeprom.srm"),
        saves.join(format!(
            "jag-cd-butch2-memory-track-{}.srm",
            part.save_suffix()
        )),
    ]
}

/// Whether a disc game would start with the Memory Track fitted: the setting
/// allows it and its cartridge image is chosen.
pub(crate) fn memory_track_fitted(config: &Config, game: &str) -> bool {
    memory_track_part(config, game).is_some()
        && bios::path(config, Slot::MemoryTrack.key()).is_some()
}

/// The devices of both ports, as controller codes.
pub(crate) fn ports(config: &Config, game: &str) -> [u32; 2] {
    [0, 1].map(|port| device(option(config, game, PORTS[port]), port))
}

/// The controller code a port row's value selects on `port`.
pub(crate) fn device(value: Option<&str>, port: usize) -> u32 {
    value
        .and_then(|value| DEVICES.iter().find(|&&(id, _, _)| id == value))
        .filter(|&&(_, _, code)| port == 1 || code < FIRST_MOUSE)
        .map_or(1, |&(_, _, code)| code)
}

pub(crate) fn run_ahead(config: &Config, game: &str) -> u8 {
    option(config, game, "jag_run_ahead")
        .and_then(|value| value.parse().ok())
        .filter(|&fields| fields <= 2)
        .unwrap_or(0)
}

fn machine_options(config: &Config, game: &str) -> JagOptions {
    JagOptions {
        // No CD firmware row is qualified for a fixed speed (ADR-0035).
        cd_speed: CdSpeed::Native,
        clock_scale: if option(config, game, "jag_clock_scale") == Some("5/4") {
            ClockScale::FiveFour
        } else {
            ClockScale::Stock
        },
        idle_loop_skip: option(config, game, "jag_idle_loop_skip") == Some("on"),
        execution: execution_profile(config, game),
    }
}

fn execution_profile(config: &Config, game: &str) -> ExecutionProfile {
    let system = if cd_game_key(game) {
        System::JaguarCd
    } else {
        System::Jaguar
    };
    match config.launch_profile(system, game) {
        top_host_api::ExecutionProfile::Fast => ExecutionProfile::Play,
        _ => ExecutionProfile::Exact,
    }
}

fn slot_profile(profile: ExecutionProfile) -> Option<&'static str> {
    (profile == ExecutionProfile::Play).then_some("jag-play")
}

pub(crate) fn library_slot_profile(config: &Config, key: &str) -> Option<&'static str> {
    slot_profile(execution_profile(config, key))
}

/// Resolve the same slots for library thumbnails and game launches.
pub(crate) fn library_save_files(
    folders: &Folders,
    config: &Config,
    key: &str,
) -> Option<GameFiles> {
    let files = folders.library_save_files(config, key)?;
    profiled_files(folders, config, key, execution_profile(config, key), files).ok()
}

fn profiled_files(
    folders: &Folders,
    config: &Config,
    key: &str,
    profile: ExecutionProfile,
    files: GameFiles,
) -> io::Result<GameFiles> {
    files.with_slot_profile(
        &folders.path(DataFolder::States, config),
        key,
        slot_profile(profile),
    )
}

fn direct_files(
    folders: &Folders,
    config: &Config,
    key: &str,
    profile: ExecutionProfile,
    save: PathBuf,
) -> io::Result<GameFiles> {
    let states = folders.path(DataFolder::States, config);
    let slots = match slot_profile(profile) {
        Some(tag) => GameFiles::profile_slots(&states, key, tag)?,
        None => GameFiles::numbered_slots(&states, key),
    };
    Ok(GameFiles {
        save,
        slots,
        notice: None,
    })
}

fn cartridge_board_source(config: &Config, key: &str, resolution: FamilyResolution) -> BoardSource {
    if option(config, key, CARTRIDGE_BOARD_KEY).is_some() {
        BoardSource::Explicit
    } else {
        super::system_status(resolution).source
    }
}

fn board_status(
    config: &Config,
    name: &str,
    detail: &str,
    profile: ExecutionProfile,
    source: BoardSource,
) -> BoardStatus {
    let execution = super::launch_locale(config).t(match profile {
        ExecutionProfile::Exact => "option-jag-execution-profile-exact",
        ExecutionProfile::Play => "option-jag-execution-profile-play",
    });
    BoardStatus {
        short: format!("{name} · {execution}"),
        full: format!("{detail} · {execution}"),
        source,
        sms_profile: None,
    }
}

fn region(config: &Config, game: &str) -> JagStandard {
    if option(config, game, REGION) == Some("pal") {
        JagStandard::Pal
    } else {
        JagStandard::Ntsc
    }
}

const fn region_name(region: JagStandard) -> &'static str {
    match region {
        JagStandard::Ntsc => "NTSC",
        JagStandard::Pal => "PAL",
    }
}

fn expansion(config: &Config, game: &str) -> Expansion {
    if option(config, game, CD_UNIT) == Some("developer") {
        Expansion::Developer
    } else {
        Expansion::Retail
    }
}

fn memory_track_part(config: &Config, game: &str) -> Option<MemoryTrack> {
    match option(config, game, MEMORY_TRACK) {
        Some("off") => None,
        Some("amd") => Some(MemoryTrack::Am29f010),
        _ => Some(MemoryTrack::At29c010),
    }
}

/// The names the session shows for the port devices, by controller code.
fn device_labels() -> [String; 8] {
    [
        t!("jaguar-port-empty"),
        t!("jaguar-standard-pad"),
        t!("jaguar-team-tap"),
        t!("jaguar-rotary"),
        t!("jaguar-rotary-identified"),
        t!("jaguar-mouse-st"),
        t!("jaguar-mouse-amiga"),
        t!("jaguar-mouse-amiga-st-adapter"),
    ]
}

/// The rows of the Jaguar settings pages. `cd` adds the Jaguar CD rows.
pub(crate) fn options(cd: bool) -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let (categories, rows) = top_session::jag::option_schema(cd);
    let row =
        |key: &str, label: &str, description: &str, values: &[(&str, &str)], default: &str| {
            OptionDef {
                key: key.into(),
                label: label.into(),
                description: description.into(),
                category: Some(CATEGORY.into()),
                values: values
                    .iter()
                    .map(|&(key, label)| OptionValue {
                        key: key.into(),
                        label: label.into(),
                    })
                    .collect(),
                default: default.into(),
                takes_effect_on_load: !PORTS.contains(&key),
                enhancement: Some(EnhancementClass::Configuration),
            }
        };
    let boot: Vec<_> = core::iter::once(("auto", "Automatic"))
        .chain(BOOT_ROMS.iter().map(|&(key, name, ..)| (key, name)))
        .chain((!cd).then_some((TOPEMU_ROM.0, TOPEMU_ROM.1)))
        .collect();
    let mut all = vec![
        row(
            REGION,
            "Video standard",
            "The television standard the console is built for.",
            &[("ntsc", "NTSC (60 Hz)"), ("pal", "PAL (50 Hz)")],
            "ntsc",
        ),
        row(
            BOOT,
            "Boot ROM",
            "Automatic uses the file chosen in Settings → BIOS, else Series K, then Model M. \
             The TopEmu open boot ROM needs no file, skips the original startup check and starts cartridges only. For a cartridge, Automatic uses it when no boot ROM is found and Hardcore mode is off, and for a file without a boot header when no Stubulator is found. Some games may not work with it. Savestates and movies only load with the boot ROM they were made with.",
            &boot,
            "auto",
        ),
    ];
    if cd {
        all.push(row(
            CD_UNIT,
            "CD BIOS",
            "The developer BIOS is needed by the Stubulator boot ROMs.",
            &[("retail", "Retail"), ("developer", "Developer")],
            "retail",
        ));
        all.push(row(
            MEMORY_TRACK,
            "Memory Track",
            "Fitted when its cartridge image is chosen in Settings → BIOS.",
            &[
                ("atmel", "Atmel flash"),
                ("amd", "AMD flash"),
                ("off", "Not fitted"),
            ],
            "atmel",
        ));
    } else {
        let mut board = row(
            CARTRIDGE_BOARD_KEY,
            "Cartridge board",
            "Skunkboard needs firmware in Settings → BIOS. On the green screen press Up, or A and Up above 4 MB. GameDrive takes images up to 16 MB. Both boards can print to the debugger’s text console. The files and memory card choices load an optional .jag.zip named after the game’s save from the Saves folder. Use the text console to export changes or send Skunkboard input. Unavailable in Hardcore mode.",
            &[
                ("standard", "Standard"),
                ("skunkboard", "Skunkboard"),
                (SKUNKBOARD_CONSOLE, "Skunkboard with text console"),
                (SKUNKBOARD_FILES, "Skunkboard with files and input"),
                ("gamedrive", "GameDrive"),
                (GAMEDRIVE_CARD, "GameDrive with memory card"),
            ],
            "standard",
        );
        board.enhancement = Some(EnhancementClass::MachineAltering);
        all.push(board);
    }
    all.extend(
        rows.into_iter()
            .filter(|row| row.key != EXECUTION_PROFILE_KEY),
    );
    for (port, key) in PORTS.into_iter().enumerate() {
        let values: Vec<_> = DEVICES
            .iter()
            .filter(|&&(_, _, code)| port == 1 || code < FIRST_MOUSE)
            .map(|&(key, label, _)| (key, label))
            .collect();
        all.push(row(
            key,
            ["Controller port 1", "Controller port 2"][port],
            "The controller plugged into this port.",
            &values,
            "pad",
        ));
    }
    (categories, all)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Slot {
    Boot,
    Wave,
    CdRetail,
    CdDeveloper,
    MemoryTrack,
    Skunkboard,
}

impl Slot {
    const ALL: [Self; 6] = [
        Self::Boot,
        Self::Wave,
        Self::CdRetail,
        Self::CdDeveloper,
        Self::MemoryTrack,
        Self::Skunkboard,
    ];

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|slot| slot.key() == key)
    }

    /// Whether the slot belongs on the cartridge system's BIOS page too.
    pub(crate) const fn cartridge(self) -> bool {
        matches!(self, Self::Boot | Self::Wave | Self::Skunkboard)
    }

    /// Whether the slot belongs on the CD system's BIOS page.
    pub(crate) const fn disc(self) -> bool {
        !matches!(self, Self::Skunkboard)
    }

    /// Whether games start without this file.
    const fn optional(self) -> bool {
        matches!(self, Self::MemoryTrack | Self::Skunkboard)
    }

    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Boot => "jag_boot",
            Self::Wave => "jag_wave",
            Self::CdRetail => "jag_cd_bios",
            Self::CdDeveloper => "jag_cd_bios_developer",
            Self::MemoryTrack => "jag_memory_track",
            Self::Skunkboard => "jag_skunkboard",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Boot => "Jaguar boot ROM",
            Self::Wave => "Jaguar DSP wave ROM",
            Self::CdRetail => "Jaguar CD BIOS · Retail",
            Self::CdDeveloper => "Jaguar CD BIOS · Developer",
            Self::MemoryTrack => "Jaguar Memory Track cartridge",
            Self::Skunkboard => "Jaguar Skunkboard firmware",
        }
    }

    /// The slot's name in the interface language, as the BIOS page shows it.
    fn title(self) -> String {
        match self {
            Self::Boot => t!("settings-bios-slot-jag-boot"),
            Self::Wave => t!("settings-bios-slot-jag-wave"),
            Self::CdRetail => t!("settings-bios-slot-jag-cd-bios"),
            Self::CdDeveloper => t!("settings-bios-slot-jag-cd-bios-developer"),
            Self::MemoryTrack => t!("settings-bios-slot-jag-memory-track"),
            Self::Skunkboard => t!("settings-bios-slot-jag-skunkboard"),
        }
    }

    fn detail(self) -> String {
        match self {
            Self::Boot => t!("jaguar-bios-boot-detail"),
            Self::Wave => t!("jaguar-bios-wave-detail"),
            Self::CdRetail => t!("jaguar-bios-cd-detail"),
            Self::CdDeveloper => t!("jaguar-bios-cd-developer-detail"),
            Self::MemoryTrack => t!("jaguar-bios-memory-track-detail"),
            Self::Skunkboard => t!("jaguar-bios-skunkboard-detail"),
        }
    }

    /// The image length and accepted SHA-1 values; `None` for the Memory
    /// Track cartridge, which has no listed dump.
    fn accepted(self) -> Option<(u64, Vec<&'static str>)> {
        match self {
            Self::Boot => Some((BOOT_LEN, BOOT_ROMS.iter().map(|rom| rom.3).collect())),
            Self::Wave => Some((WAVE_LEN, vec![WAVE_SHA1])),
            Self::CdRetail => Some((CD_LEN, vec![CD_RETAIL_SHA1])),
            Self::CdDeveloper => Some((CD_LEN, vec![CD_DEVELOPER_SHA1])),
            Self::MemoryTrack => None,
            Self::Skunkboard => Some((SKUNKBOARD_LEN, SKUNKBOARD_SHA1.to_vec())),
        }
    }

    /// # Errors
    /// Rejects an unreadable file and an image this slot does not take.
    pub(crate) fn inspect(self, path: &Path) -> io::Result<()> {
        let fits = match self.accepted() {
            // A dump of a real board carries that board's serial number.
            Some((len, _)) if self == Self::Skunkboard => {
                images::size(path)? == len
                    && images::fact(path, "jag-skunkboard", |bytes| {
                        skunkboard_image(bytes).to_string()
                    })? == "true"
            }
            Some((len, hashes)) => {
                images::size(path)? == len
                    && hashes.contains(&images::identify(path)?.sha1_hex().as_str())
            }
            None => Cartridge::parse(&read_bounded(path, MAX_CARTRIDGE)?, format_of(path)).is_ok(),
        };
        if fits {
            Ok(())
        } else {
            Err(io::Error::other(t!(
                "jaguar-bios-invalid",
                role = self.title()
            )))
        }
    }

    fn row(self, config: &Config, dumps: &[Dump]) -> BiosRow {
        let chosen = bios::path(config, self.key());
        let found = chosen.map(Path::to_owned).or_else(|| {
            let (_, hashes) = self.accepted()?;
            hashes.into_iter().find_map(|hash| find(dumps, hash))
        });
        // An empty slot that is not optional stops a game, except that a
        // cartridge can start without a console boot ROM.
        let warning = match &found {
            Some(path) => chosen.is_some() && self.inspect(path).is_err(),
            None => !self.optional(),
        };
        let status = found.map_or_else(
            || {
                if self.optional() {
                    t!("jaguar-bios-optional")
                } else {
                    t!("jaguar-bios-not-found")
                }
            },
            |path| path.display().to_string(),
        );
        BiosRow {
            key: self.key(),
            label: self.label(),
            status,
            detail: self.detail(),
            overridden: chosen.is_some(),
            warning,
            alternative_boot: None,
            candidates: Vec::new(),
        }
    }
}

/// An image of the BIOS folder with a Jaguar firmware length.
struct Dump {
    path: PathBuf,
    sha1: String,
}

fn scan(folder: &Path) -> Vec<Dump> {
    images::scan(
        folder,
        |len| [BOOT_LEN, WAVE_LEN, CD_LEN, SKUNKBOARD_LEN].contains(&len),
        |image| Some(image.identity.sha1_hex()),
    )
    .into_iter()
    .map(|(sha1, path)| Dump { path, sha1 })
    .collect()
}

/// [`scan`] for a start: cloud-only files are read only when the others are
/// not enough.
fn launch_scan(folder: &Path, is_enough: impl Fn(&[Dump]) -> bool) -> Vec<Dump> {
    local_first(|| scan(folder), |dumps| is_enough(dumps))
}

fn find(dumps: &[Dump], sha1: &str) -> Option<PathBuf> {
    dumps
        .iter()
        .find(|dump| dump.sha1 == sha1)
        .map(|dump| dump.path.clone())
}

fn sha1_hex(bytes: &[u8]) -> String {
    format!(
        "{:x}",
        sha1::digest::Output::<Sha1>::from(Sha1::digest(bytes))
    )
}

/// Whether an image looks like the board's firmware: its length, and the
/// configuration word of a 16-bit cartridge that no game uses.
fn skunkboard_image(bytes: &[u8]) -> bool {
    bytes.len() == jaguar::BOOT_HEADER_LEN && bytes.get(0x400..0x404) == Some(&[2; 4])
}

/// The Skunkboard firmware chosen in Settings → BIOS, or the newest one in the
/// BIOS folder.
fn skunkboard_firmware(config: &Config, folder: &Path) -> Result<Vec<u8>, Box<Problem>> {
    let slot = Slot::Skunkboard;
    let path = bios::path(config, slot.key())
        .map(Path::to_owned)
        .or_else(|| {
            let newest = |dumps: &[Dump]| SKUNKBOARD_SHA1.iter().find_map(|sha1| find(dumps, sha1));
            newest(&launch_scan(folder, |dumps| newest(dumps).is_some()))
        })
        .ok_or_else(|| {
            let folder = folder.display().to_string();
            firmware_problem(
                System::Jaguar,
                t!("jaguar-need-skunkboard", folder = folder.clone()),
                folder,
            )
        })?;
    slot.inspect(&path)
        .and_then(|()| read_bounded(&path, SKUNKBOARD_LEN))
        .map_err(|error| {
            firmware_problem(
                System::Jaguar,
                t!("jaguar-bios-unreadable", role = slot.title()),
                format!("{}: {error}", path.display()),
            )
        })
}

fn read_bounded(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    // One byte past the limit keeps an oversized file from matching.
    images::read(path, limit + 1).map(|(bytes, _)| bytes)
}

fn format_of(path: &Path) -> CartridgeFormat {
    match path.extension() {
        Some(extension) if extension.eq_ignore_ascii_case("j64") => CartridgeFormat::J64,
        _ => CartridgeFormat::Raw,
    }
}

pub(crate) fn bios_rows(config: &Config, folder: &Path) -> [BiosRow; 6] {
    let dumps = scan(folder);
    Slot::ALL.map(|slot| slot.row(config, &dumps))
}

/// What a library launch builds the console from.
struct Machine {
    firmware: Firmware,
    boot: &'static str,
    boot_sha1: &'static str,
    console: Console,
    boot_fallback: Option<BootFallback>,
    /// The Memory Track's program cartridge, when it is fitted.
    memory_track: Option<Cartridge>,
}

/// Why the carried boot ROM starts a game without the player asking for it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BootFallback {
    /// The cartridge image has no boot header.
    NoHeader,
    /// No boot ROM is chosen or found.
    NoBootRom,
}

impl BootFallback {
    /// The notice shown when the game starts.
    pub(crate) fn notice(self) -> String {
        match self {
            Self::NoHeader => t!("shell-notice-jag-open-boot"),
            Self::NoBootRom => t!("shell-notice-jag-no-boot-rom"),
        }
    }
}

fn firmware_problem(system: System, summary: String, detail: String) -> Box<Problem> {
    let mut problem = Problem::new(summary, detail);
    problem.firmware = true;
    problem.firmware_system = Some(system);
    Box::new(problem)
}

/// The user's boot ROM that a cartridge or a disc starts from.
fn console_rom(wanted: Option<&str>, chosen: Option<&str>, dumps: &[Dump]) -> BootRom {
    BOOT_ROMS
        .into_iter()
        .find(|&(key, ..)| Some(key) == wanted)
        .unwrap_or_else(|| {
            // Automatic: the chosen file says which ROM it is.
            BOOT_ROMS
                .into_iter()
                .find(|&(.., sha1)| match chosen {
                    Some(chosen) => chosen == sha1,
                    None => find(dumps, sha1).is_some(),
                })
                .unwrap_or(BOOT_ROMS[0])
        })
}

/// The game's Boot ROM setting. A name this build does not know, from a newer
/// build or an edited file, is refused: taken as Automatic, it would start
/// another ROM than the one asked for.
fn boot_setting<'a>(config: &'a Config, game: &str) -> Result<Option<&'a str>, Box<Problem>> {
    let wanted = option(config, game, BOOT);
    match wanted {
        None | Some("auto") => Ok(wanted),
        Some(name) if name == TOPEMU_ROM.0 || BOOT_ROMS.iter().any(|rom| rom.0 == name) => {
            Ok(wanted)
        }
        Some(name) => Err(Box::new(Problem::new(
            t!("jaguar-unknown-boot-rom", value = name),
            format!("{BOOT} = {name:?}"),
        ))),
    }
}

/// The boot ROM a whole cartridge starts from: the user's, or the one TopEmu
/// carries when the game's setting names it, or when that is Automatic and
/// there is no other. Hardcore mode refuses the carried ROM, so there the
/// missing file is reported instead.
fn cartridge_rom(
    wanted: Option<&str>,
    chosen: Option<&str>,
    dumps: &[Dump],
    hardcore: bool,
) -> BootRom {
    let automatic = matches!(wanted, None | Some("auto"));
    let none = chosen.is_none() && BOOT_ROMS.iter().all(|rom| find(dumps, rom.3).is_none());
    if wanted == Some(TOPEMU_ROM.0) || (none && automatic && !hardcore) {
        return TOPEMU_ROM;
    }
    console_rom(wanted, chosen, dumps)
}

/// The development boot ROM an upload starts from: the one the game's setting
/// names, then the file `chosen` in Settings → BIOS, then the newest at hand.
/// A retail ROM never takes its place.
fn development_rom(
    wanted: Option<&str>,
    chosen: Option<&str>,
    available: impl Fn(&str) -> bool,
) -> Option<BootRom> {
    let pick = |fits: &dyn Fn(&BootRom) -> bool| {
        BOOT_ROMS.into_iter().rev().find(|rom| {
            matches!(rom.2, Console::Stubulator93 | Console::Stubulator94)
                && available(rom.3)
                && fits(rom)
        })
    };
    pick(&|rom| Some(rom.0) == wanted)
        .or_else(|| pick(&|rom| Some(rom.3) == chosen))
        .or_else(|| pick(&|_| true))
}

fn need_development_rom(folder: &Path) -> Box<Problem> {
    let named = |console: Console| {
        BOOT_ROMS
            .iter()
            .find(|rom| rom.2 == console)
            .map(|(_, name, _, sha1)| format!("{name} (SHA-1 {}…)", &sha1[..8]))
            .unwrap_or_default()
    };
    let folder = folder.display().to_string();
    firmware_problem(
        System::Jaguar,
        t!(
            "jaguar-need-development-boot",
            newer = named(Console::Stubulator94),
            older = named(Console::Stubulator93),
            folder = folder.clone()
        ),
        folder,
    )
}

/// What the boot ROM has to start.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Program {
    /// A disc, or a cartridge with its boot header.
    Media,
    /// A cartridge image without its boot header.
    Headerless,
    /// A program file, which only a development boot ROM takes.
    Executable,
}

impl Program {
    fn of(executable: Option<&Executable>) -> Self {
        match executable.map(Executable::format) {
            None => Self::Media,
            Some(ExecutableFormat::Headerless) => Self::Headerless,
            Some(_) => Self::Executable,
        }
    }
}

/// The boot ROM an image without its boot header starts from: the one TopEmu
/// carries when the game's setting names it, then a development boot ROM as for
/// an executable, then the carried one. No retail ROM can start it.
fn headerless_rom(
    wanted: Option<&str>,
    chosen: Option<&str>,
    available: impl Fn(&str) -> bool,
) -> BootRom {
    if wanted == Some(TOPEMU_ROM.0) {
        return TOPEMU_ROM;
    }
    development_rom(wanted, chosen, available).unwrap_or(TOPEMU_ROM)
}

/// The boot ROM for `program`, and why it is the carried one if the game's
/// setting did not ask for that. `None`: an executable without its ROM.
fn select_rom(
    program: Program,
    cd: bool,
    wanted: Option<&str>,
    chosen: Option<&str>,
    dumps: &[Dump],
    hardcore: bool,
) -> Option<(BootRom, Option<BootFallback>)> {
    let at_hand = |sha1: &str| chosen == Some(sha1) || find(dumps, sha1).is_some();
    let (rom, reason) = match program {
        Program::Headerless => (
            headerless_rom(wanted, chosen, at_hand),
            BootFallback::NoHeader,
        ),
        Program::Executable => return Some((development_rom(wanted, chosen, at_hand)?, None)),
        Program::Media if cd => return Some((console_rom(wanted, chosen, dumps), None)),
        Program::Media => (
            cartridge_rom(wanted, chosen, dumps, hardcore),
            BootFallback::NoBootRom,
        ),
    };
    let unasked = rom.2 == Console::TopEmu && wanted != Some(TOPEMU_ROM.0);
    Some((rom, unasked.then_some(reason)))
}

/// The Memory Track cartridge beside a disc.
fn read_memory_track(path: &Path) -> Result<Cartridge, Box<Problem>> {
    read_bounded(path, MAX_CARTRIDGE)
        .map_err(|error| error.to_string())
        .and_then(|bytes| {
            Cartridge::parse(&bytes, format_of(path)).map_err(|error| error.to_string())
        })
        .map_err(|error| {
            firmware_problem(
                System::JaguarCd,
                t!("jaguar-bios-unreadable", role = Slot::MemoryTrack.title()),
                format!("{}: {error}", path.display()),
            )
        })
}

fn machine(
    config: &Config,
    folder: &Path,
    game: &str,
    board: Board,
    program: Program,
) -> Result<Machine, Box<Problem>> {
    let cd = board == Board::Cd;
    let system = if cd { System::JaguarCd } else { System::Jaguar };
    let image = |slot: Slot, path: Option<PathBuf>, len: u64| {
        path.map(|path| {
            read_bounded(&path, len).map_err(|error| {
                firmware_problem(
                    system,
                    t!("jaguar-bios-unreadable", role = slot.title()),
                    format!("{}: {error}", path.display()),
                )
            })
        })
        .transpose()
    };
    let chosen = |slot: Slot| bios::path(config, slot.key()).map(Path::to_owned);

    let wanted = boot_setting(config, game)?;
    let chosen_boot = image(Slot::Boot, chosen(Slot::Boot), BOOT_LEN)?;
    let chosen_sha1 = chosen_boot.as_deref().map(sha1_hex);
    let unit = if cd {
        expansion(config, game)
    } else {
        Expansion::Retail
    };
    let cd_image = match unit {
        Expansion::Retail => (Slot::CdRetail, CD_RETAIL_SHA1),
        Expansion::Developer => (Slot::CdDeveloper, CD_DEVELOPER_SHA1),
    };
    let hardcore = hardcore(config);
    let select =
        |dumps: &[Dump]| select_rom(program, cd, wanted, chosen_sha1.as_deref(), dumps, hardcore);
    let dumps = launch_scan(folder, |dumps| {
        let has = |sha1: &str| find(dumps, sha1).is_some();
        let boot = select(dumps).is_some_and(|((key, _, console, sha1), fallback)| {
            fallback.is_none()
                && wanted.is_none_or(|wanted| wanted == "auto" || wanted == key)
                && (console == Console::TopEmu || chosen_sha1.as_deref() == Some(sha1) || has(sha1))
        });
        boot && (chosen(Slot::Wave).is_some() || has(WAVE_SHA1))
            && (!cd || chosen(cd_image.0).is_some() || has(cd_image.1))
    });
    let ((_, boot_name, console, boot_sha1), boot_fallback) =
        select(&dumps).ok_or_else(|| need_development_rom(folder))?;
    // An upload may need another ROM than the one chosen for cartridges.
    let boot_bytes = match chosen_boot {
        _ if console == Console::TopEmu => None,
        Some(bytes) if program == Program::Media || chosen_sha1.as_deref() == Some(boot_sha1) => {
            Some(bytes)
        }
        _ => image(Slot::Boot, find(&dumps, boot_sha1), BOOT_LEN)?,
    };
    let wave_bytes = image(
        Slot::Wave,
        chosen(Slot::Wave).or_else(|| find(&dumps, WAVE_SHA1)),
        WAVE_LEN,
    )?;
    let cd_bytes = if cd {
        let (slot, sha1) = cd_image;
        image(slot, chosen(slot).or_else(|| find(&dumps, sha1)), CD_LEN)?
    } else {
        None
    };
    let profile = Profile {
        board,
        region: region(config, game),
    };
    let mut firmware = Firmware::resolve(
        profile,
        console,
        unit,
        boot_bytes.as_deref(),
        wave_bytes.as_deref(),
        cd_bytes.as_deref(),
    )
    .map_err(|error| {
        let detail = format!("{error}\n{}", folder.display());
        firmware_problem(system, firmware_summary(&error), detail)
    })?;

    let mut memory_track = None;
    if cd
        && let Some(part) = memory_track_part(config, game)
        && let Some(path) = chosen(Slot::MemoryTrack)
    {
        memory_track = Some(read_memory_track(&path)?);
        firmware = firmware.with_memory_track(part);
    }
    Ok(Machine {
        firmware,
        boot: boot_name,
        boot_sha1,
        console,
        boot_fallback,
        memory_track,
    })
}

/// The player's sentence for a firmware refusal of a library launch.
fn firmware_summary(error: &BootError) -> String {
    match error {
        BootError::Pairing { .. } => t!("jaguar-need-developer-bios"),
        BootError::Image { role, found, .. } => {
            let supplied = found.is_some();
            match (role, supplied) {
                (Role::Console, false) => t!("jaguar-need-boot"),
                (Role::Console, true) => t!("jaguar-wrong-boot"),
                (Role::Wave, false) => t!("jaguar-need-wave"),
                (Role::Wave, true) => t!("jaguar-wrong-wave"),
                (Role::Expansion, false) => t!("jaguar-need-cd-bios"),
                (Role::Expansion, true) => t!("jaguar-wrong-cd-bios"),
            }
        }
    }
}

/// The image with this SHA-256 among the file chosen in Settings → BIOS and
/// those of the BIOS folder. A movie can need another boot ROM than the one the
/// settings name.
fn recorded_image(
    config: &Config,
    dumps: &[Dump],
    (slot, len): (Slot, u64),
    sha256: [u8; 32],
) -> Option<Vec<u8>> {
    let chosen = bios::path(config, slot.key());
    let found = dumps.iter().map(|dump| dump.path.as_path());
    let mut images = chosen
        .into_iter()
        .chain(found)
        .filter_map(|path| read_bounded(path, len).ok());
    images.find(|bytes| Sha256::digest(bytes)[..] == sha256)
}

/// The firmware that a movie ran, from the files of the player.
///
/// # Errors
/// The player has no such image. The text names its digest.
fn recorded_firmware(
    recorded: &RecordedFirmware,
    config: &Config,
    folders: &Folders,
) -> io::Result<Firmware> {
    let resolve = || {
        let dumps = scan(&folders.path(DataFolder::Bios, config));
        let image = |slot, sha256| recorded_image(config, &dumps, slot, sha256);
        let boot_rom = recorded
            .needs_boot_rom()
            .then(|| image((Slot::Boot, BOOT_LEN), recorded.boot_rom))
            .flatten();
        let wave_rom = image((Slot::Wave, WAVE_LEN), recorded.wave_rom);
        recorded.resolve(boot_rom.as_deref(), wave_rom.as_deref())
    };
    local_first(resolve, Result::is_ok).map_err(|error| {
        // Only a replacement boot ROM has no known SHA-1.
        let boot_rom = crate::diagnostic_log::hex(&recorded.boot_rom);
        firmware_refusal(error, Some(format!("SHA-256 {boot_rom}")))
    })
}

/// A checked Jaguar session ready to start.
#[derive(Clone)]
pub(crate) struct Start {
    pub(super) launch: JagLaunch,
    discs: Arc<[CdMedia]>,
    /// Name and SHA-1 of the boot ROM of a library launch.
    boot: Option<(&'static str, &'static str)>,
    /// Set when the carried boot ROM was used without the player asking for it.
    boot_fallback: Option<BootFallback>,
}

impl Start {
    pub(super) const fn boot_fallback(&self) -> Option<BootFallback> {
        self.boot_fallback
    }

    /// The boot ROM, for the diagnostic log.
    pub(super) fn diagnostic_firmware(&self) -> Option<crate::diagnostic_log::Firmware> {
        self.boot.map(|(name, sha1)| {
            crate::diagnostic_log::Firmware::Known(name.into(), format!("SHA-1 {sha1}"))
        })
    }

    /// The cartridge image or the uploaded program; empty for a disc.
    pub(super) fn program_bytes(&self) -> &[u8] {
        match (&self.launch.cartridge, &self.launch.sideload) {
            (Some(cartridge), _) => cartridge.bytes(),
            (None, Some(sideload)) => sideload.executable().image(),
            (None, None) => &[],
        }
    }

    /// The image without its boot header that an upload is made from. In a
    /// movie it is a cartridge.
    fn headerless(&self) -> Option<Cartridge> {
        let executable = self.launch.sideload.as_ref()?.executable();
        match executable.format() {
            ExecutableFormat::Headerless => executable.cartridge(),
            _ => None,
        }
    }

    /// A cartridge on its own board. What else no movie holds, the runtime
    /// names when it is asked to record.
    pub(super) fn replays(&self) -> bool {
        let standard = |cartridge: &Cartridge| cartridge.board() == CartridgeBoard::Standard;
        self.discs.is_empty()
            && self.launch.machine_options.execution == ExecutionProfile::Exact
            && match &self.launch.cartridge {
                Some(cartridge) => standard(cartridge),
                None => self.headerless().is_some(),
            }
    }

    /// Take the boot ROM, the wave ROM and the form of the cartridge that
    /// `movie` ran, whatever the settings and the name of the file say.
    ///
    /// # Errors
    /// The host has no such image. The text names it.
    pub(super) fn fit_movie(
        &mut self,
        movie: &BenchMovie,
        config: &Config,
        folders: &Folders,
    ) -> io::Result<()> {
        // The name of a file can decide how it is fitted for play.
        let recorded = cartridge_of_movie(movie, self.program_bytes());
        if let Some(cartridge) = recorded.or_else(|| self.headerless()) {
            self.launch.cartridge = Some(cartridge);
            self.launch.sideload = None;
        }
        // The launch refuses a movie of another machine.
        let Some(recorded) = RecordedFirmware::of_movie(movie) else {
            return Ok(());
        };
        if !recorded.matches(&self.launch.firmware) {
            self.launch.firmware = recorded_firmware(&recorded, config, folders)?;
        }
        self.boot = (BOOT_ROMS.into_iter().chain([TOPEMU_ROM]))
            .find(|rom| rom.2 == recorded.console)
            .map(|(_, name, _, sha1)| (name, sha1));
        // The movie asks for its boot ROM.
        self.boot_fallback = None;
        Ok(())
    }

    /// # Errors
    /// The core, a save store or the runtime refused startup.
    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
    ) -> io::Result<GameRuntime> {
        let (runtime, frames) =
            self.launch
                .clone()
                .spawn_with_discs(Arc::clone(&self.discs), clock, options)?;
        Ok(GameRuntime::new((runtime, frames)))
    }
}

impl<C: Clock + Send + 'static> Replays<C> for Start {
    fn replay(
        &self,
        movie: Arc<BenchMovie>,
        clock: C,
        options: RuntimeOptions,
        _bytes: Vec<u8>,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        let launch = self.launch.clone();
        Runtime::spawn_with(clock, None, options, move |_| {
            from_movie(&movie, launch).map_err(refused)
        })
    }
}

struct Staging {
    source: Source,
    key: String,
    files: GameFiles,
    name: String,
    machine: Machine,
    cartridge: Option<Cartridge>,
    sideload: Option<Sideload>,
    save_paths: [PathBuf; 3],
    discs: Arc<[CdMedia]>,
    board_source: BoardSource,
}

fn staged(config: &Config, folders: &Folders, staging: Staging) -> Result<Staged, Refusal> {
    let Staging {
        source,
        key,
        files,
        name,
        machine,
        cartridge,
        sideload,
        save_paths,
        discs,
        board_source,
    } = staging;
    let standard = region(config, &key);
    let full = t!(
        "jaguar-board-full",
        console = name.clone(),
        region = region_name(standard),
        boot = machine.boot
    );
    let boot = (machine.boot, machine.boot_sha1);
    let boot_fallback = machine.boot_fallback;
    let machine_options = machine_options(config, &key);
    let files = profiled_files(folders, config, &key, machine_options.execution, files).map_err(
        |error| {
            let problem = crate::load_error::from_start(&error, source.game_path());
            Refusal::new(&source, Some(key.clone()), problem)
        },
    )?;
    let launch = JagLaunch {
        firmware: machine.firmware,
        machine_options,
        cartridge,
        sideload,
        save_paths,
        label: name.clone(),
        device_labels: device_labels(),
        ports: ports(config, &key),
        run_ahead: run_ahead(config, &key),
        object_resolution: option(config, &key, top_session::jag::OBJECT_RESOLUTION_KEY)
            .and_then(top_session::jag::ObjectResolution::parse)
            .unwrap_or_default(),
    };
    Ok(Staged {
        trace: Trace::start(),
        discovery: None,
        mdplus_off: None,
        mdplus: None,
        patch_title: None,
        content: Vec::new(),
        locator: source.into(),
        key,
        files,
        board: board_status(
            config,
            &name,
            &full,
            machine_options.execution,
            board_source,
        ),
        svp_cartridge_boot: false,
        movie: None,
        family: top_content::Family::Jaguar,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Jag(Box::new(Start {
            launch,
            discs,
            boot: Some(boot),
            boot_fallback,
        })),
        save_enabled: false,
        bytes: Vec::new(),
    })
}

fn unusable(error: SideloadError) -> Box<Problem> {
    Box::new(Problem::new(sideload_message(error), error.to_string()))
}

/// What a game file starts as: the cartridge the console boots, or an upload.
fn program(
    config: &Config,
    folder: &Path,
    game: &str,
    bytes: &[u8],
    path: &Path,
) -> Result<(Option<Cartridge>, Option<Executable>), Box<Problem>> {
    let invalid = |error: String| Box::new(Problem::new(t!("jaguar-cartridge-invalid"), error));
    if let Some(program) = skunkboard_program(config, game, bytes, path) {
        let program = program.map_err(invalid)?;
        let mut flash = skunkboard_firmware(config, folder)?;
        flash.extend_from_slice(&program);
        let mut cartridge =
            Cartridge::skunkboard(&flash).map_err(|error| invalid(error.to_string()))?;
        if option(config, game, CARTRIDGE_BOARD_KEY) == Some(SKUNKBOARD_CONSOLE) {
            cartridge = cartridge.with_host_console();
        }
        return Ok((Some(cartridge), None));
    }
    if let Some(executable) = upload(bytes, path) {
        return Ok((None, Some(executable.map_err(unusable)?)));
    }
    let cartridge = boot_cartridge(config, game, bytes, path).map_err(invalid)?;
    Ok((Some(cartridge), None))
}

/// The session's name, refusing development tools while Hardcore mode is on.
fn cartridge_session(
    sideload: bool,
    board: CartridgeBoard,
    config: &Config,
) -> Result<String, Box<Problem>> {
    let name = session_name(Board::Cart, sideload, config).map_err(|error| {
        Box::new(Problem::new(
            error.to_string(),
            "a development upload cannot run in Hardcore mode",
        ))
    })?;
    let board = match board {
        CartridgeBoard::Standard => return Ok(name),
        CartridgeBoard::Skunkboard => "Skunkboard",
        CartridgeBoard::GameDrive => "GameDrive",
    };
    if hardcore(config) {
        return Err(Box::new(Problem::new(
            t!("jaguar-board-hardcore", board = board),
            "a development cartridge cannot run in Hardcore mode",
        )));
    }
    Ok(format!("{name} · {board}"))
}

/// Check the file we actually opened before reading any of its contents.
fn open_host_archive(path: &Path) -> io::Result<Option<fs::File>> {
    let before = match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    if !before.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut options = fs::File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    let opened = file.metadata()?;
    if !opened.is_file() || opened.len() > top_content::jag_host::MAX_ARCHIVE_BYTES as u64 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if (opened.dev(), opened.ino()) != (before.dev(), before.ino()) {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    Ok(Some(file))
}

/// Resolve the optional ZIP once. The guest only sees a bounded copy.
fn attach_host(
    cartridge: Cartridge,
    choice: Option<&str>,
    save: &Path,
) -> Result<Cartridge, Box<Problem>> {
    use top_content::jag_host::{HostFileImage, MAX_ARCHIVE_BYTES, decode};

    if !matches!(
        (cartridge.board(), choice),
        (CartridgeBoard::Skunkboard, Some(SKUNKBOARD_FILES))
            | (CartridgeBoard::GameDrive, Some(GAMEDRIVE_CARD))
    ) {
        return Ok(cartridge);
    }
    let path = save.with_extension("jag.zip");
    let load = || -> io::Result<HostFileImage> {
        let Some(file) = open_host_archive(&path)? else {
            return Ok(HostFileImage::empty());
        };
        let mut bytes = Vec::new();
        file.take(MAX_ARCHIVE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        decode(&bytes)
    };
    let files = load().map_err(|error| {
        Box::new(Problem::new(
            t!("jaguar-host-invalid", path = path.display().to_string()),
            error.to_string(),
        ))
    })?;
    Ok(cartridge.with_host_files(files))
}

pub(super) fn stage_cartridge(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    bytes: &[u8],
    resolution: FamilyResolution,
) -> Result<Staged, Refusal> {
    let refuse = |problem: Box<Problem>| Refusal::new(&source, Some(key.clone()), *problem);
    let bios = folders.path(DataFolder::Bios, config);
    let (mut cartridge, mut executable) =
        program(config, &bios, &key, bytes, source.game_path()).map_err(refuse)?;
    let board = cartridge
        .as_ref()
        .map_or(CartridgeBoard::Standard, Cartridge::board);
    let kind = Program::of(executable.as_ref());
    let mut name = cartridge_session(executable.is_some(), board, config).map_err(refuse)?;
    let machine = machine(config, &bios, &key, Board::Cart, kind).map_err(refuse)?;
    if kind == Program::Headerless && machine.console == Console::TopEmu {
        // It boots as a cartridge with a blank header, not as an upload.
        cartridge = executable.take().and_then(|image| image.cartridge());
        name = label(Board::Cart);
    }
    let sideload = executable
        .map(|executable| Sideload::qualified(&machine.firmware, executable))
        .transpose()
        .map_err(|error| refuse(unusable(error)))?;
    let mut files = folders
        .game(config, &key, Some(&source.title()))
        .map_err(|error| {
            refuse(Box::new(crate::load_error::from_start(
                &error,
                source.game_path(),
            )))
        })?;
    if let Some(cart) = cartridge {
        let choice = option(config, &key, CARTRIDGE_BOARD_KEY);
        cartridge = Some(attach_host(cart, choice, &files.save).map_err(refuse)?);
    }
    if board == CartridgeBoard::Skunkboard {
        // The whole flash is saved, which is no image of the game's EEPROM.
        files.save.set_extension("skunkboard.srm");
    }
    let saves = folders.path(DataFolder::Saves, config);
    // The CD slots stay unused on a cartridge board.
    let save_paths = [
        files.save.clone(),
        saves.join("jag-cd-butch2-eeprom.srm"),
        saves.join("jag-cd-butch2-memory-track-absent.srm"),
    ];
    debug_assert_eq!(resolution.family, top_content::Family::Jaguar);
    let board_source = cartridge_board_source(config, &key, resolution);
    staged(
        config,
        folders,
        Staging {
            source,
            key,
            files,
            name,
            machine,
            cartridge,
            sideload,
            save_paths,
            discs: Arc::from([]),
            board_source,
        },
    )
}

pub(super) fn stage_disc(
    config: &Config,
    folders: &Folders,
    source: &Source,
    disc: ResidentDisc,
) -> Result<Staged, Refusal> {
    let key = disc_key(&disc);
    let refuse = |problem: Box<Problem>| Refusal::new(source, Some(key.clone()), *problem);
    let mut machine = machine(
        config,
        &folders.path(DataFolder::Bios, config),
        &key,
        Board::Cd,
        Program::Media,
    )
    .map_err(refuse)?;
    let mut files = folders
        .game(config, &key, Some(&source.title()))
        .map_err(|error| {
            refuse(Box::new(crate::load_error::from_start(
                &error,
                source.game_path(),
            )))
        })?;
    // Without its cartridge no Memory Track store is opened.
    let cartridge = machine.memory_track.take();
    let save_paths = cd_save_paths(config, folders, &key);
    // One CD unit keeps its saves for every disc.
    files.save.clone_from(&save_paths[1]);
    let discs = Arc::from([disc.into_parts().0]);
    staged(
        config,
        folders,
        Staging {
            source: source.clone(),
            key,
            files,
            name: label(Board::Cd),
            machine,
            cartridge,
            sideload: None,
            save_paths,
            discs,
            board_source: BoardSource::Detected,
        },
    )
}

#[derive(Default)]
pub(crate) struct Args {
    console: Option<PathBuf>,
    wave: Option<PathBuf>,
    cd: Option<PathBuf>,
    cd_eeprom: Option<PathBuf>,
    cart: Option<PathBuf>,
    /// An upload with a declared ready PC, on any development boot ROM.
    sideload: Option<PathBuf>,
    ready_pc: Option<u32>,
    memory_track: Option<MemoryTrack>,
    console_kind: Console,
    expansion: Expansion,
    pal: bool,
    explicit_execution: bool,
    machine_options: JagOptions,
}

impl Args {
    pub(crate) fn parse(args: &[OsString]) -> io::Result<Self> {
        let mut launch = Self::default();
        let mut execution = None;
        let mut seen = BTreeSet::new();
        for pair in args.chunks(2) {
            let [flag, value] = pair else {
                return Err(usage_error());
            };
            let flag = flag.to_str().ok_or_else(usage_error)?;
            if !seen.insert(flag) || value.to_string_lossy().starts_with("--") {
                return Err(usage_error());
            }
            match flag {
                "--console" => launch.console = Some(value.into()),
                "--wave" => launch.wave = Some(value.into()),
                "--cd" => launch.cd = Some(value.into()),
                "--cd-eeprom" => launch.cd_eeprom = Some(value.into()),
                "--cart" => launch.cart = Some(value.into()),
                "--sideload" => launch.sideload = Some(value.into()),
                "--sideload-ready" => {
                    launch.ready_pc = Some(
                        value
                            .to_str()
                            .and_then(|text| text.strip_prefix("0x"))
                            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                            .ok_or_else(usage_error)?,
                    );
                }
                "--memory-track" => {
                    launch.memory_track = Some(match value.to_str() {
                        Some("atmel") => MemoryTrack::At29c010,
                        Some("amd") => MemoryTrack::Am29f010,
                        _ => return Err(usage_error()),
                    });
                }
                "--boot" => {
                    launch.console_kind = match value.to_str() {
                        Some("k") => Console::SeriesK,
                        Some("m") => Console::ModelM,
                        Some("stub93") => Console::Stubulator93,
                        Some("stub94") => Console::Stubulator94,
                        Some("open") => Console::Open,
                        Some("topemu") => Console::TopEmu,
                        _ => return Err(usage_error()),
                    }
                }
                "--cd-boot" => {
                    launch.expansion = match value.to_str() {
                        Some("retail") => Expansion::Retail,
                        Some("developer") => Expansion::Developer,
                        _ => return Err(usage_error()),
                    }
                }
                "--cd-speed" => {
                    launch.machine_options.cd_speed = match value.to_str() {
                        Some("native") => CdSpeed::Native,
                        Some("1x") => CdSpeed::X1,
                        Some("2x") => CdSpeed::X2,
                        _ => return Err(usage_error()),
                    };
                }
                "--clock-scale" => {
                    launch.machine_options.clock_scale = match value.to_str() {
                        Some("1/1") => ClockScale::Stock,
                        Some("5/4") => ClockScale::FiveFour,
                        _ => return Err(usage_error()),
                    };
                }
                "--idle-loop-skip" => {
                    launch.machine_options.idle_loop_skip = match value.to_str() {
                        Some("off") => false,
                        Some("on") => true,
                        _ => return Err(usage_error()),
                    };
                }
                "--execution-profile" => execution = Some(value.to_str().ok_or_else(usage_error)?),
                "--region" => {
                    launch.pal = match value.to_str() {
                        Some("pal") => true,
                        Some("ntsc") => false,
                        _ => return Err(usage_error()),
                    }
                }
                _ => return Err(usage_error()),
            }
        }
        if launch.sideload.is_some() != launch.ready_pc.is_some()
            || (launch.sideload.is_some() && launch.cart.is_some())
            || (launch.cd.is_none()
                && (launch.cd_eeprom.is_some() || launch.memory_track.is_some()))
            || launch.memory_track.is_some() && launch.cart.is_none()
        {
            return Err(usage_error());
        }
        if let Some(key) = execution {
            launch.explicit_execution = true;
            launch.machine_options.execution = launch.requested_execution(key)?;
        }
        Ok(launch)
    }

    fn requested_execution(&self, key: &str) -> io::Result<ExecutionProfile> {
        let system = if self.cd.is_some() {
            System::JaguarCd
        } else {
            System::Jaguar
        };
        match top_runtime::execution::requested(
            system,
            top_runtime::execution::launch_limit(system),
            key,
        ) {
            Some(top_host_api::ExecutionProfile::Exact) => Ok(ExecutionProfile::Exact),
            Some(top_host_api::ExecutionProfile::Fast) => Ok(ExecutionProfile::Play),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                t!(
                    "execution-unavailable",
                    profile = top_ui::settings::profile_key_label(key)
                ),
            )),
        }
    }

    fn configure_storage(&self, mut firmware: Firmware) -> io::Result<Firmware> {
        if let Some(part) = self.memory_track {
            firmware = firmware.with_memory_track(part);
        }
        if let Some(bytes) = read(self.cd_eeprom.as_ref(), "jag-cd-eeprom")? {
            let seed = bytes.try_into().map_err(|_: Vec<u8>| {
                io::Error::new(io::ErrorKind::InvalidData, t!("jaguar-cd-eeprom-size"))
            })?;
            firmware = firmware.with_cd_eeprom_seed(seed);
        }
        Ok(firmware)
    }

    #[allow(clippy::too_many_lines)]
    pub(crate) fn stage(mut self, folders: &Folders, config: &Config) -> io::Result<Staged> {
        let profile = Profile {
            board: if self.cd.is_some() {
                Board::Cd
            } else {
                Board::Cart
            },
            region: if self.pal {
                JagStandard::Pal
            } else {
                JagStandard::Ntsc
            },
        };
        let name = session_name(profile.board, self.sideload.is_some(), config)?;
        let console = read(self.console.as_ref(), Role::Console.name())?;
        let wave = read(self.wave.as_ref(), Role::Wave.name())?;
        let expansion = read(self.cd.as_ref(), Role::Expansion.name())?;
        let firmware = Firmware::resolve(
            profile,
            self.console_kind,
            self.expansion,
            console.as_deref(),
            wave.as_deref(),
            expansion.as_deref(),
        )
        .map_err(firmware_error)?;
        if self.machine_options.cd_speed != CdSpeed::Native
            && !JagOptions::cd_override_available(&firmware)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                t!("jaguar-cd-speed-unqualified"),
            ));
        }
        let firmware = self.configure_storage(firmware)?;
        let cartridge = load_cartridge(self.cart.as_ref())?;
        let sideload = load_sideload(self.sideload.as_deref(), self.ready_pc, &firmware)?;
        let cart_id = media_id(cartridge.as_ref(), sideload.as_ref());
        let region = if self.pal { "pal" } else { "ntsc" };
        let board_id = if profile.board == Board::Cd {
            "cd"
        } else {
            "cart"
        };
        let key = content_key::jag_direct(board_id, region, &cart_id);
        if !self.explicit_execution {
            self.machine_options.execution = execution_profile(config, &key);
        }
        let saves = folders.path(DataFolder::Saves, config);
        let memory_track = self.memory_track.map_or("absent", MemoryTrack::save_suffix);
        let save_paths = [
            saves.join(format!("jag-{board_id}-{region}-{cart_id}-eeprom.srm")),
            saves.join(format!("jag-cd-butch2-{region}-eeprom.srm")),
            saves.join(format!(
                "jag-cd-butch2-{region}-memory-track-{memory_track}.srm"
            )),
        ];
        let files = direct_files(
            folders,
            config,
            &key,
            self.machine_options.execution,
            save_paths[0].clone(),
        )?;
        let source = Source::file(
            self.cart
                .or(self.sideload)
                .unwrap_or_else(|| PathBuf::from(&name)),
        );
        Ok(Staged {
            trace: crate::load_trace::Trace::start(),
            discovery: None,
            mdplus_off: None,
            mdplus: None,
            patch_title: None,
            content: Vec::new(),
            locator: source.into(),
            key,
            files,
            board: board_status(
                config,
                &name,
                &format!("{name} · {}", region.to_ascii_uppercase()),
                self.machine_options.execution,
                BoardSource::Explicit,
            ),
            svp_cartridge_boot: false,
            movie: None,
            family: top_content::Family::Jaguar,
            disc_targets: Vec::new(),
            machine_key: None,
            launch: Launch::Jag(Box::new(Start {
                launch: JagLaunch {
                    firmware,
                    machine_options: self.machine_options,
                    cartridge,
                    sideload,
                    save_paths,
                    label: name,
                    device_labels: device_labels(),
                    ports: [1, 1],
                    run_ahead: 0,
                    object_resolution: top_session::jag::ObjectResolution::Native,
                },
                discs: Arc::from([]),
                boot: None,
                boot_fallback: None,
            })),
            save_enabled: false,
            bytes: Vec::new(),
        })
    }
}

fn load_cartridge(path: Option<&PathBuf>) -> io::Result<Option<Cartridge>> {
    let format = match path.and_then(|path| path.extension()) {
        Some(extension) if extension.eq_ignore_ascii_case("j64") => CartridgeFormat::J64,
        _ => CartridgeFormat::Raw,
    };
    read(path, "jag-cartridge")?
        .map(|bytes| Cartridge::parse(&bytes, format))
        .transpose()
        .map_err(io::Error::other)
}

/// Name saves and slots after the program the session runs.
fn media_id(cartridge: Option<&Cartridge>, sideload: Option<&Sideload>) -> String {
    match (cartridge, sideload) {
        (Some(cartridge), _) => crate::game_key(cartridge.bytes()),
        (None, Some(sideload)) => format!(
            "sideload-{}",
            crate::game_key(&sideload.executable().file_hash())
        ),
        (None, None) => "empty".into(),
    }
}

/// A session started from the command line, which the library leaves out.
pub(crate) fn game_key(key: &str) -> bool {
    content_key::is_jag_direct(key)
}

fn label(board: Board) -> String {
    match board {
        Board::Cart => t!("jaguar-console"),
        Board::Cd => t!("jaguar-cd-console"),
    }
}

fn read(path: Option<&PathBuf>, role: &str) -> io::Result<Option<Vec<u8>>> {
    path.map(|path| {
        fs::read(path).map_err(|error| {
            io::Error::new(
                error.kind(),
                t!(
                    "jaguar-launch-read",
                    role = role,
                    path = path.display().to_string(),
                    error = error.to_string()
                ),
            )
        })
    })
    .transpose()
}

fn hardcore(config: &Config) -> bool {
    let achievements = &config.retroachievements;
    achievements.enabled && achievements.hardcore
}

/// The console label, refusing an upload while Hardcore mode is on.
fn session_name(board: Board, sideload: bool, config: &Config) -> io::Result<String> {
    let name = label(board);
    if !sideload {
        return Ok(name);
    }
    if hardcore(config) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            t!("jaguar-sideload-integrity"),
        ));
    }
    Ok(t!("jaguar-sideload-session", console = name))
}

fn load_sideload(
    path: Option<&Path>,
    ready_pc: Option<u32>,
    firmware: &Firmware,
) -> io::Result<Option<Sideload>> {
    path.zip(ready_pc)
        .map(|(path, ready_pc)| {
            let bytes = read_executable(path)?;
            let executable = upload(&bytes, path)
                .unwrap_or_else(|| Executable::parse(&bytes))
                .map_err(sideload_error)?;
            Sideload::new(firmware, executable, ready_pc).map_err(sideload_error)
        })
        .transpose()
}

/// Read an untrusted executable without allocating past the accepted size.
fn read_executable(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| {
            file.take(MAX_EXECUTABLE_LEN as u64 + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|error| {
            io::Error::new(
                error.kind(),
                t!(
                    "jaguar-launch-read",
                    role = "jag-executable",
                    path = path.display().to_string(),
                    error = error.to_string()
                ),
            )
        })?;
    Ok(bytes)
}

fn sideload_error(error: SideloadError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, sideload_message(error))
}

fn sideload_message(error: SideloadError) -> String {
    match error {
        SideloadError::TooLarge => t!("jaguar-sideload-too-large"),
        SideloadError::Unrecognized => t!("jaguar-sideload-unrecognized"),
        SideloadError::Truncated => t!("jaguar-sideload-truncated"),
        SideloadError::Layout => t!("jaguar-sideload-layout"),
        SideloadError::Range => t!("jaguar-sideload-range"),
        SideloadError::Entry => t!("jaguar-sideload-entry"),
        SideloadError::Firmware => t!("jaguar-sideload-firmware"),
        SideloadError::ReadyPc => t!("jaguar-sideload-ready-pc"),
    }
}

pub(crate) fn usage() -> String {
    use top_runtime::execution::{launch_limit, requested};

    // One usage line covers both cartridge and CD launches.
    if [System::Jaguar, System::JaguarCd]
        .into_iter()
        .all(|system| requested(system, launch_limit(system), "fast").is_some())
    {
        t!("jaguar-launch-usage")
    } else {
        t!("jaguar-launch-usage.exact-only")
    }
}

fn usage_error() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, usage())
}

fn firmware_error(error: BootError) -> io::Error {
    firmware_refusal(error, None)
}

/// `digest` names an image that has no known SHA-1.
fn firmware_refusal(error: BootError, digest: Option<String>) -> io::Error {
    let message = match error {
        BootError::Pairing {
            profile,
            console,
            expansion,
        } => {
            t!(
                "jaguar-firmware-pairing",
                profile = label(profile.board),
                console = format!("{console:?}"),
                expansion = format!("{expansion:?}")
            )
        }
        BootError::Image {
            profile,
            role,
            requested,
            expected_len,
            expected_sha1,
            found,
        } => {
            let expected = t!(
                "jaguar-firmware-expected",
                profile = label(profile.board),
                role = role.name(),
                image = requested,
                length = expected_len.to_string()
            );
            let digest = expected_sha1.map(|hash| format!("SHA-1 {hash}")).or(digest);
            let expected = match digest {
                Some(digest) => format!("{expected} · {digest}"),
                None => expected,
            };
            found.map_or_else(
                || t!("jaguar-firmware-missing", expected = expected.clone()),
                |(len, hash)| {
                    t!(
                        "jaguar-firmware-mismatch",
                        expected = expected.clone(),
                        length = len.to_string(),
                        hash = hash
                    )
                },
            )
        }
    };
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A program of this project behind a blank boot header: a jump to itself.
    pub(crate) fn authored_cartridge() -> Vec<u8> {
        let mut image = vec![0xff; 0x8_0000];
        image[0x400..0x404].fill(4);
        image[0x404..0x408].copy_from_slice(&0x0080_2000_u32.to_be_bytes());
        image[0x2000..0x2006].copy_from_slice(&[0x4e, 0xf9, 0x00, 0x80, 0x20, 0x00]);
        image
    }

    /// Stage a cartridge file on the boot ROM that TopEmu carries, with a blank
    /// wave ROM. The real one is never in the tree. A `.rom` has no boot header.
    pub(crate) fn stage_authored(
        config: &Config,
        folders: &Folders,
        path: &Path,
    ) -> Result<Staged, Refusal> {
        let bytes = std::fs::read(path).unwrap();
        let key = crate::game_key(&bytes);
        let source = Source::file(path);
        let files = folders.game(config, &key, None).unwrap();
        let saves = folders.path(DataFolder::Saves, config);
        let (_, boot, console, boot_sha1) = TOPEMU_ROM;
        let cartridge = if path.extension().is_some_and(|name| name == "rom") {
            Executable::headerless(&bytes).unwrap().cartridge().unwrap()
        } else {
            Cartridge::parse(&bytes, format_of(path)).unwrap()
        };
        let staging = Staging {
            source,
            name: label(Board::Cart),
            machine: Machine {
                firmware: Firmware::synthetic_topemu(region(config, &key)),
                boot,
                boot_sha1,
                console,
                boot_fallback: Some(BootFallback::NoBootRom),
                memory_track: None,
            },
            cartridge: Some(cartridge),
            sideload: None,
            save_paths: [
                files.save.clone(),
                saves.join("jag-cd-butch2-eeprom.srm"),
                saves.join("jag-cd-butch2-memory-track-absent.srm"),
            ],
            files,
            key,
            discs: Arc::from([]),
            board_source: BoardSource::Catalogue,
        };
        staged(config, folders, staging)
    }

    #[test]
    fn a_missing_image_of_a_movie_is_named_by_its_digest() {
        let root = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(root.path().into());
        for (console, digest) in [
            (Console::Open, format!("SHA-256 {}", "ab".repeat(32))),
            (Console::SeriesK, format!("SHA-1 {}", BOOT_ROMS[0].3)),
            (Console::TopEmu, format!("SHA-1 {WAVE_SHA1}")),
        ] {
            let recorded = RecordedFirmware {
                console,
                standard: JagStandard::Ntsc,
                boot_rom: [0xab; 32],
                wave_rom: [0xcd; 32],
            };
            let refused = recorded_firmware(&recorded, &Config::default(), &folders);
            let text = refused.err().expect("no such image").to_string();
            assert!(text.contains(&digest), "{console:?}: {text}");
        }
    }

    #[test]
    fn port_rows_offer_mice_on_port_two_only_and_default_to_pads() {
        let (_, rows) = options(false);
        let values = |key: &str| {
            rows.iter()
                .find(|row| row.key == key)
                .unwrap()
                .values
                .iter()
                .map(|value| value.key.clone())
                .collect::<Vec<_>>()
        };
        assert!(
            !values(PORTS[0])
                .iter()
                .any(|value| value.starts_with("mouse"))
        );
        assert!(values(PORTS[1]).iter().any(|value| value == "mouse_st"));
        assert_eq!(ports(&Config::default(), "game"), [1, 1]);
        assert_eq!(device(Some("mouse_st"), 0), 1);
        assert_eq!(device(Some("mouse_st"), 1), 5);
        assert!(!rows.iter().any(|row| row.key == CD_UNIT));
        assert!(options(true).1.iter().any(|row| row.key == MEMORY_TRACK));
    }

    #[test]
    fn library_launch_names_the_missing_boot_rom_and_its_system() {
        let dir = tempfile::tempdir().unwrap();
        let config = |boot: Option<&str>, hardcore: bool| {
            let mut config = Config::default();
            if let Some(boot) = boot {
                config
                    .game_options
                    .entry("game".into())
                    .or_default()
                    .insert(BOOT.into(), boot.into());
            }
            config.retroachievements.enabled = hardcore;
            config.retroachievements.hardcore = hardcore;
            config
        };
        for (config, board, system, summary) in [
            // The carried boot ROM starts a cartridge; only the wave ROM is missing.
            (
                config(None, false),
                Board::Cart,
                System::Jaguar,
                t!("jaguar-need-wave"),
            ),
            // A named ROM, Hardcore mode and a disc still need the user's file.
            (
                config(Some("k"), false),
                Board::Cart,
                System::Jaguar,
                t!("jaguar-need-boot"),
            ),
            (
                config(None, true),
                Board::Cart,
                System::Jaguar,
                t!("jaguar-need-boot"),
            ),
            (
                config(None, false),
                Board::Cd,
                System::JaguarCd,
                t!("jaguar-need-boot"),
            ),
        ] {
            let Err(problem) = machine(&config, dir.path(), "game", board, Program::Media) else {
                panic!("an empty BIOS folder cannot start a Jaguar");
            };
            assert!(problem.firmware);
            assert_eq!(problem.firmware_system, Some(system));
            assert_eq!(problem.summary, summary);
        }
    }

    #[test]
    fn a_chosen_boot_rom_that_is_wrong_is_reported_and_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wrong.rom");
        std::fs::write(&path, vec![0; usize::try_from(BOOT_LEN).unwrap()]).unwrap();
        let mut config = Config::default();
        config.bios.insert(
            Slot::Boot.key().into(),
            toml::Value::String(path.display().to_string()),
        );
        let Err(problem) = machine(&config, dir.path(), "game", Board::Cart, Program::Media) else {
            panic!("an unknown boot ROM cannot start a Jaguar");
        };
        assert_eq!(problem.summary, t!("jaguar-wrong-boot"));
    }

    #[test]
    fn an_upload_names_the_missing_development_rom_and_never_takes_a_retail_one() {
        let dir = tempfile::tempdir().unwrap();
        let Err(problem) = machine(
            &Config::default(),
            dir.path(),
            "game",
            Board::Cart,
            Program::Executable,
        ) else {
            panic!("an empty BIOS folder cannot start an upload");
        };
        assert!(problem.firmware);
        assert_eq!(problem.firmware_system, Some(System::Jaguar));
        let folder = dir.path().display().to_string();
        for part in [
            "Stubulator '94",
            "4f87982b",
            "Stubulator '93",
            "8377ff6c",
            &folder,
        ] {
            assert!(problem.summary.contains(part), "{part}");
        }

        let [k, m, stub93, stub94] = BOOT_ROMS;
        let retail = |sha1: &str| [k.3, m.3].contains(&sha1);
        assert!(development_rom(Some("k"), Some(k.3), retail).is_none());
        let all = |_: &str| true;
        let key = |rom: Option<BootRom>| rom.unwrap().0;
        assert_eq!(key(development_rom(None, None, all)), stub94.0);
        assert_eq!(key(development_rom(Some("k"), Some(k.3), all)), stub94.0);
        assert_eq!(key(development_rom(None, Some(stub93.3), all)), stub93.0);
        assert_eq!(
            key(development_rom(Some("stub93"), Some(stub94.3), all)),
            stub93.0
        );
        let only93 = |sha1: &str| sha1 == stub93.3;
        assert_eq!(key(development_rom(Some("stub94"), None, only93)), stub93.0);
    }

    #[test]
    fn the_topemu_boot_rom_is_for_cartridges_and_automatic_only_without_another() {
        let offers = |cd| {
            let (_, rows) = options(cd);
            let row = rows.into_iter().find(|row| row.key == BOOT).unwrap();
            assert_eq!(row.default, "auto");
            row.values.iter().any(|value| value.key == TOPEMU_ROM.0)
        };
        assert!(offers(false));
        assert!(!offers(true));
        let [k, m, ..] = BOOT_ROMS;
        // No boot ROM at all: the carried one, but not for a ROM named by the
        // game's setting and not in Hardcore mode.
        for (wanted, hardcore, rom) in [
            (None, false, TOPEMU_ROM),
            (Some("auto"), false, TOPEMU_ROM),
            (Some("m"), false, m),
            (Some("unknown"), false, k),
            (None, true, k),
            (Some(TOPEMU_ROM.0), true, TOPEMU_ROM),
        ] {
            assert_eq!(cartridge_rom(wanted, None, &[], hardcore).0, rom.0);
        }
        // A chosen file keeps its place, also when no boot ROM has its hash.
        assert_eq!(cartridge_rom(None, Some(m.3), &[], false).0, m.0);
        assert_eq!(cartridge_rom(None, Some("unknown"), &[], false).0, k.0);
        assert_eq!(
            cartridge_rom(Some(TOPEMU_ROM.0), Some(m.3), &[], false).0,
            TOPEMU_ROM.0
        );
        assert_eq!(console_rom(Some(TOPEMU_ROM.0), None, &[]).0, k.0);
        // Any catalogued ROM in the folder comes before the carried one.
        for rom in BOOT_ROMS {
            let dumps = [Dump {
                path: PathBuf::from("boot.rom"),
                sha1: rom.3.into(),
            }];
            assert_eq!(cartridge_rom(None, None, &dumps, false).0, rom.0);
            let picked = select_rom(Program::Media, false, None, None, &dumps, false).unwrap();
            assert_eq!((picked.0.0, picked.1), (rom.0, None));
        }

        // Only an unasked-for start is a fallback, with the notice for its cause.
        let fallback =
            |program, cd, wanted| select_rom(program, cd, wanted, None, &[], false).unwrap().1;
        for (program, reason, notice) in [
            (
                Program::Media,
                BootFallback::NoBootRom,
                t!("shell-notice-jag-no-boot-rom"),
            ),
            (
                Program::Headerless,
                BootFallback::NoHeader,
                t!("shell-notice-jag-open-boot"),
            ),
        ] {
            assert_eq!(fallback(program, false, None), Some(reason));
            assert_eq!(fallback(program, false, Some(TOPEMU_ROM.0)), None);
            assert_eq!(reason.notice(), notice);
        }
        assert_eq!(fallback(Program::Media, true, None), None);
        let args = Args::parse(&["--boot", "topemu"].map(OsString::from)).unwrap();
        assert_eq!(args.console_kind, Console::TopEmu);
    }

    #[test]
    fn an_unknown_boot_rom_setting_is_refused_and_starts_no_other() {
        let dir = tempfile::tempdir().unwrap();
        let refusal = |config: &Config, program| {
            machine(config, dir.path(), "game", Board::Cart, program)
                .err()
                .expect("the folder is empty")
                .summary
        };
        let mut config = Config::default();
        config.options.insert(BOOT.into(), "series-x".into());
        for program in [Program::Media, Program::Headerless, Program::Executable] {
            assert_eq!(
                refusal(&config, program),
                t!("jaguar-unknown-boot-rom", value = "series-x")
            );
        }
        // The game's own setting comes first, and Automatic is a known one: the
        // carried ROM then lacks only the wave ROM.
        for known in ["auto", TOPEMU_ROM.0] {
            config
                .game_options
                .entry("game".into())
                .or_default()
                .insert(BOOT.into(), known.into());
            assert_eq!(refusal(&config, Program::Media), t!("jaguar-need-wave"));
        }
        for rom in BOOT_ROMS {
            config.options.insert(BOOT.into(), rom.0.into());
            assert_eq!(boot_setting(&config, "other").unwrap(), Some(rom.0));
        }
    }

    #[test]
    fn an_image_without_its_boot_header_always_finds_a_boot_rom() {
        let [k, _, stub93, stub94] = BOOT_ROMS;
        let retail = |sha1: &str| sha1 == k.3;
        let all = |_: &str| true;
        // No development ROM: the carried one, whatever retail ROM is chosen.
        for wanted in [
            None,
            Some("auto"),
            Some("k"),
            Some("stub94"),
            Some("topemu"),
        ] {
            let rom = headerless_rom(wanted, Some(k.3), retail);
            assert_eq!(rom.0, TOPEMU_ROM.0, "{wanted:?}");
        }
        // One at hand comes first, unless the game asks for the carried ROM.
        assert_eq!(headerless_rom(None, Some(k.3), all).0, stub94.0);
        assert_eq!(headerless_rom(Some("stub93"), None, all).0, stub93.0);
        assert_eq!(headerless_rom(Some("topemu"), None, all).0, TOPEMU_ROM.0);

        // An empty BIOS folder lacks only the wave ROM, as for a cartridge.
        let dir = tempfile::tempdir().unwrap();
        let config = Config::default();
        let Err(problem) = machine(
            &config,
            dir.path(),
            "game",
            Board::Cart,
            Program::Headerless,
        ) else {
            panic!("the wave ROM is required");
        };
        assert_eq!(problem.summary, t!("jaguar-need-wave"));
    }

    #[test]
    fn headerless_images_are_told_apart_by_content_and_name() {
        let mut image = vec![0; 0x8_0000 - 0x2000];
        image[..6].copy_from_slice(&[0x4e, 0xf9, 0x00, 0x80, 0x20, 0x10]);
        let mut whole = vec![0xff; 0x8_0000];
        whole[0x400..0x404].fill(4);
        whole[0x404..0x408].copy_from_slice(&0x0080_2000_u32.to_be_bytes());
        whole[0x2000..].copy_from_slice(&image);
        let program = |bytes: &[u8]| {
            let config = Config::default();
            let path = Path::new("demo.rom");
            program(&config, Path::new(""), "game", bytes, path).unwrap()
        };

        let (cartridge, executable) = program(&whole);
        assert!(cartridge.is_some());
        assert_eq!(Program::of(executable.as_ref()), Program::Media);
        let (cartridge, executable) = program(&image);
        assert!(cartridge.is_none());
        assert_eq!(Program::of(executable.as_ref()), Program::Headerless);
        // Fitted as a cartridge, it is the whole image but for the header.
        let fitted = executable.unwrap().cartridge().unwrap();
        assert_eq!(fitted.bytes()[0x2000..], whole[0x2000..]);

        let mut hardcore = Config::default();
        hardcore.retroachievements.enabled = true;
        hardcore.retroachievements.hardcore = true;
        assert!(cartridge_session(true, CartridgeBoard::Standard, &hardcore).is_err());
    }

    /// `TOP_JAG_BIOS_DIR` is a folder with the wave ROM and a Stubulator.
    #[test]
    #[ignore = "requires private media in TOP_JAG_BIOS_DIR"]
    fn a_headerless_image_is_staged_as_a_cartridge_or_an_upload() {
        let bios = PathBuf::from(std::env::var_os("TOP_JAG_BIOS_DIR").expect("TOP_JAG_BIOS_DIR"));
        let wave = find(&scan(&bios), WAVE_SHA1).expect("the wave ROM");
        let root = tempfile::tempdir().unwrap();
        let bare = root.path().join("wave-only");
        std::fs::create_dir(&bare).unwrap();
        // The scan also finds images inside a ZIP.
        let wave = read_bounded(&wave, WAVE_LEN).unwrap();
        std::fs::write(bare.join("wave.rom"), wave).unwrap();
        let mut code = vec![0; 0x8_0000 - 0x2000];
        code[..6].copy_from_slice(&[0x4e, 0xf9, 0x00, 0x80, 0x20, 0x10]);
        let image = root.path().join("demo.rom");
        std::fs::write(&image, &code).unwrap();

        for (folder, carried) in [(&bare, true), (&bios, false)] {
            let mut config = Config::default();
            config.bios.insert(
                "folder".into(),
                toml::Value::String(folder.display().to_string()),
            );
            let staged =
                crate::launch::stage(&config, root.path(), &image).unwrap_or_else(|refusal| {
                    panic!("{} {}", refusal.problem.summary, refusal.problem.detail)
                });
            assert_eq!(
                staged.jag_boot_fallback(),
                carried.then_some(BootFallback::NoHeader)
            );
            assert_eq!(staged.board.full.contains(TOPEMU_ROM.1), carried);
            let Launch::Jag(start) = &staged.launch else {
                panic!("a Jaguar launch");
            };
            assert_eq!(start.launch.cartridge.is_some(), carried);
            assert_eq!(start.launch.sideload.is_some(), !carried);
            assert_eq!(start.boot == Some((TOPEMU_ROM.1, TOPEMU_ROM.3)), carried);
        }
    }

    #[test]
    #[ignore = "requires private media in TOP_JAG_BIOS_DIR"]
    fn a_whole_cartridge_starts_from_the_carried_rom_with_only_the_wave_rom() {
        let bios = PathBuf::from(std::env::var_os("TOP_JAG_BIOS_DIR").expect("TOP_JAG_BIOS_DIR"));
        let wave = find(&scan(&bios), WAVE_SHA1).expect("the wave ROM");
        let root = tempfile::tempdir().unwrap();
        let bare = root.path().join("wave-only");
        std::fs::create_dir(&bare).unwrap();
        // The scan also finds images inside a ZIP.
        let wave = read_bounded(&wave, WAVE_LEN).unwrap();
        std::fs::write(bare.join("wave.rom"), wave).unwrap();
        let whole = authored_cartridge();
        let image = root.path().join("game.j64");
        std::fs::write(&image, &whole).unwrap();
        let mut config = Config::default();
        config.bios.insert(
            "folder".into(),
            toml::Value::String(bare.display().to_string()),
        );

        let staged = crate::launch::stage(&config, root.path(), &image).unwrap_or_else(|refusal| {
            panic!("{} {}", refusal.problem.summary, refusal.problem.detail)
        });
        assert_eq!(staged.jag_boot_fallback(), Some(BootFallback::NoBootRom));
        assert!(staged.board.full.contains(TOPEMU_ROM.1));
        let Launch::Jag(start) = &staged.launch else {
            panic!("a Jaguar launch");
        };
        assert!(start.launch.cartridge.is_some());
        assert_eq!(start.boot, Some((TOPEMU_ROM.1, TOPEMU_ROM.3)));
    }

    #[test]
    fn details_tell_a_cartridge_from_an_executable() {
        let status = |name: &str, bytes: &[u8]| {
            let source = Source::file(PathBuf::from(name));
            let config = Config::default();
            (
                cartridge_status(&config, "game", bytes, &source),
                eeprom_len(&config, "game", bytes, &source),
            )
        };
        let mut abs = vec![0; 0x24 + 0x40];
        abs[..2].copy_from_slice(&[0x60, 0x1b]);
        abs[0x05] = 0x40;
        abs[0x18] = 0x40; // Load address $4000.
        assert_eq!(
            status("demo.abs", &abs),
            ((t!("jaguar-executable", format = "ABS"), false), None)
        );
        let ((text, problem), eeprom) = status("demo.abs", &[0; 0x100]);
        assert_eq!(text, t!("jaguar-sideload-unrecognized"));
        assert!(problem && eeprom.is_none());

        let mut image = vec![0; 0x8_0000 - 0x2000];
        image[..6].copy_from_slice(&[0x4e, 0xf9, 0x00, 0x80, 0x20, 0x10]);
        assert_eq!(
            status("demo.rom", &image),
            (
                (t!("jaguar-headerless-size", size = "0.5"), false),
                Some(128)
            )
        );
        assert_eq!(status("demo.j64", &vec![0; 0x10_0000]).1, Some(128));
    }

    #[test]
    fn jaguar_board_labels_use_the_configured_language_on_both_boards() {
        let config = Config {
            language: "es".into(),
            ..Config::default()
        };
        let locale = top_i18n::LocaleSnapshot::for_tag("es");
        for name in ["Jaguar", "Jaguar CD"] {
            for (native, key) in [
                (ExecutionProfile::Exact, "execution-exact"),
                (ExecutionProfile::Play, "execution-fast"),
            ] {
                let board = board_status(&config, name, name, native, BoardSource::Detected);
                assert!(board.short.ends_with(&locale.t(key)));
                assert!(board.full.ends_with(&locale.t(key)));
            }
        }
    }

    #[test]
    fn board_source_follows_how_the_board_was_resolved() {
        let header = FamilyResolution {
            family: top_content::Family::Jaguar,
            provenance: top_content::FamilyProvenance::Header,
            conflicting_hints: false,
        };
        let explicit = FamilyResolution {
            family: top_content::Family::Jaguar,
            provenance: top_content::FamilyProvenance::Explicit,
            conflicting_hints: false,
        };
        let mut config = Config::default();
        assert_eq!(
            cartridge_board_source(&config, "game", header),
            BoardSource::Header
        );
        assert_eq!(
            cartridge_board_source(&config, "game", explicit),
            BoardSource::Explicit
        );
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(CARTRIDGE_BOARD_KEY.into(), "gamedrive".into());
        assert_eq!(
            cartridge_board_source(&config, "game", header),
            BoardSource::Explicit
        );
        assert_eq!(
            cartridge_board_source(&config, "other", header),
            BoardSource::Header
        );
        config.language = "de".into();
        for (profile, source, label) in [
            (ExecutionProfile::Exact, BoardSource::Detected, "Präzise"),
            (
                ExecutionProfile::Play,
                BoardSource::Explicit,
                "Am schnellsten",
            ),
        ] {
            let board = board_status(&config, "Jaguar", "Jaguar · PAL", profile, source);
            assert_eq!(board.source, source);
            assert_eq!(board.short, format!("Jaguar · {label}"));
            assert_eq!(board.full, format!("Jaguar · PAL · {label}"));
        }
    }

    #[test]
    fn skunkboard_files_and_gamedrive_card_only_read_the_selected_launch_archive() {
        let dir = tempfile::tempdir().unwrap();
        let save = dir.path().join("Demo.sav");
        let archive = dir.path().join("Demo.jag.zip");
        for (board, plain, attached) in [
            (
                Cartridge::skunkboard(&[0; 0x2000]),
                SKUNKBOARD_CONSOLE,
                SKUNKBOARD_FILES,
            ),
            (
                Cartridge::gamedrive(&[0; 0x2000]),
                "gamedrive",
                GAMEDRIVE_CARD,
            ),
        ] {
            let cart = board.unwrap();
            let start = |choice| attach_host(cart.clone(), Some(choice), &save);
            assert!(start(attached).ok().unwrap().has_host_files());
            fs::write(&archive, b"broken").unwrap();
            assert!(!start(plain).ok().unwrap().has_host_files());
            assert!(start(attached).is_err());
            let zip = top_content::jag_host::encode(&[("test".into(), b"hello".to_vec())]).unwrap();
            fs::write(&archive, zip).unwrap();
            let launched = start(attached).ok().unwrap();
            fs::remove_file(&archive).unwrap();
            assert!(launched.has_host_files());
            assert_eq!(launched.has_host_console(), attached == SKUNKBOARD_FILES);
        }
    }

    #[cfg(unix)]
    #[test]
    fn gamedrive_card_refuses_a_link_out_of_the_save_folder() {
        let dir = tempfile::tempdir().unwrap();
        let saves = dir.path().join("Saves");
        fs::create_dir(&saves).unwrap();
        let outside = dir.path().join("other.zip");
        fs::write(&outside, top_content::jag_host::encode(&[]).unwrap()).unwrap();
        std::os::unix::fs::symlink(outside, saves.join("Demo.jag.zip")).unwrap();
        let cart = Cartridge::gamedrive(&[0; 0x2000]).unwrap();
        assert!(attach_host(cart, Some(GAMEDRIVE_CARD), &saves.join("Demo.sav")).is_err());
    }

    #[test]
    fn only_a_game_set_to_the_gamedrive_takes_a_banked_image() {
        let mut config = Config::default();
        config
            .game_options
            .entry("banked".into())
            .or_default()
            .insert(CARTRIDGE_BOARD_KEY.into(), "gamedrive".into());
        let image = vec![0; 0x80_0000];
        let path = Path::new("demo.j64");
        let cartridge = boot_cartridge(&config, "banked", &image, path).unwrap();
        assert_eq!(cartridge.board(), CartridgeBoard::GameDrive);
        assert!(boot_cartridge(&config, "other", &image, path).is_err());
        assert!(options(false).1.iter().any(|row| {
            row.key == CARTRIDGE_BOARD_KEY
                && row.enhancement == Some(EnhancementClass::MachineAltering)
        }));
        assert!(
            !options(true)
                .1
                .iter()
                .any(|row| row.key == CARTRIDGE_BOARD_KEY)
        );
    }

    #[test]
    fn a_skunkboard_game_follows_the_board_firmware_in_flash() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(CARTRIDGE_BOARD_KEY.into(), "skunkboard".into());
        let mut image = vec![0x5a; 0x10_0000];
        image[..0x2000].fill(0);
        let path = Path::new("demo.j64");
        let missing = program(&config, dir.path(), "game", &image, path)
            .err()
            .unwrap();
        assert!(missing.firmware);

        // A board's own dump, whose serial number no list can hold.
        let mut firmware = vec![0x11; 0x2000];
        firmware[0x400..0x404].fill(2);
        let dump = dir.path().join("board.bin");
        fs::write(&dump, &firmware).unwrap();
        config
            .bios
            .insert(Slot::Skunkboard.key().into(), dump.to_str().unwrap().into());
        let start = |bytes: &[u8], path: &Path| {
            let (cartridge, executable) = program(&config, dir.path(), "game", bytes, path)
                .ok()
                .unwrap();
            assert!(executable.is_none());
            cartridge.unwrap()
        };
        let cartridge = start(&image, path);
        assert_eq!(cartridge.board(), CartridgeBoard::Skunkboard);
        assert!(!cartridge.has_host_console());
        assert_eq!(&cartridge.bytes()[..0x2000], &firmware[..]);
        assert_eq!(&cartridge.bytes()[0x2000..], &image[0x2000..]);
        let source = Source::file(path);
        assert_eq!(eeprom_len(&config, "game", &image, &source), None);

        // An image without its boot header gives the same flash.
        let mut headerless = vec![0x5a; 0x8_0000 - 0x2000];
        headerless[..6].copy_from_slice(&[0x4e, 0xf9, 0x00, 0x80, 0x20, 0x10]);
        let cartridge = start(&headerless, Path::new("demo.rom"));
        assert_eq!(&cartridge.bytes()[0x2000..], &headerless[..]);

        config
            .game_options
            .get_mut("game")
            .unwrap()
            .insert(CARTRIDGE_BOARD_KEY.into(), SKUNKBOARD_CONSOLE.into());
        let (cartridge, _) = program(&config, dir.path(), "game", &image, path)
            .ok()
            .unwrap();
        assert!(cartridge.unwrap().has_host_console());
    }

    #[test]
    fn cd_saves_stay_put_when_the_video_standard_changes() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().into());
        let ntsc = Config::default();
        let mut pal = Config::default();
        pal.options.insert("jag_region".into(), "pal".into());
        assert_eq!(
            cd_save_paths(&ntsc, &folders, "game"),
            cd_save_paths(&pal, &folders, "game")
        );
        assert!(!memory_track_fitted(&ntsc, "game"));
    }

    #[test]
    fn bios_rows_warn_for_required_slots_only() {
        let dir = tempfile::tempdir().unwrap();
        let rows = bios_rows(&Config::default(), dir.path());
        let warnings = rows.map(|row| row.warning);
        assert_eq!(warnings, [true, true, true, true, false, false]);
    }

    #[test]
    fn jaguar_cli_usage_matches_the_profiles_the_parser_accepts() {
        for tag in ["en-US", "de", "es", "ja", "pt-BR"] {
            let locale = top_i18n::LocaleSnapshot::for_tag(tag);
            let help = top_i18n::with_locale(&locale, usage);
            assert!(help.contains("[--sideload "), "{tag}");
            assert!(help.contains("--sideload-ready 0xPC]"), "{tag}");
            let (_, choices) = help.split_once("[--execution-profile ").unwrap();
            let (choices, _) = choices.split_once(']').unwrap();
            for key in ["exact", "play", "fast"] {
                let accepted = ["--cart", "--cd"].into_iter().all(|medium| {
                    let args = [medium, "game", "--execution-profile", key].map(OsString::from);
                    Args::parse(&args).is_ok()
                });
                assert_eq!(
                    choices.split('|').any(|choice| choice == key),
                    accepted,
                    "{tag}: {key}"
                );
            }
        }
    }

    #[test]
    fn jaguar_cli_resolves_stock_and_machine_options() {
        assert_eq!(
            Args::parse(&[]).unwrap().machine_options,
            JagOptions::default()
        );
        let args = [
            "--cd-speed",
            "2x",
            "--clock-scale",
            "5/4",
            "--idle-loop-skip",
            "on",
            "--execution-profile",
            "exact",
        ]
        .map(OsString::from);
        assert_eq!(
            Args::parse(&args).unwrap().machine_options,
            JagOptions {
                cd_speed: CdSpeed::X2,
                clock_scale: ClockScale::FiveFour,
                idle_loop_skip: true,
                execution: ExecutionProfile::Exact,
            },
        );
        for args in [
            vec!["--execution-profile", "fast"],
            vec!["--execution-profile", "fast", "--cd", "disc.cue"],
        ] {
            let args = args.into_iter().map(OsString::from).collect::<Vec<_>>();
            assert_eq!(
                Args::parse(&args).unwrap().machine_options.execution,
                ExecutionProfile::Play
            );
        }
        for pair in [
            ["--cd-speed", "4x"],
            ["--clock-scale", "2/1"],
            ["--idle-loop-skip", "yes"],
            ["--execution-profile", "unknown"],
            ["--execution-profile", "play"],
        ] {
            assert!(Args::parse(&pair.map(OsString::from)).is_err());
        }
    }

    #[test]
    fn jaguar_game_options_override_the_global_execution_profile() {
        let mut config = Config::default();
        assert_eq!(
            machine_options(&config, "game").execution,
            ExecutionProfile::Exact
        );
        config
            .options
            .insert(EXECUTION_PROFILE_KEY.into(), "play".into());
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(EXECUTION_PROFILE_KEY.into(), "exact".into());
        assert_eq!(
            machine_options(&config, "game").execution,
            ExecutionProfile::Exact
        );
        assert_eq!(
            machine_options(&config, "other").execution,
            ExecutionProfile::Exact
        );
        config
            .game_options
            .get_mut("game")
            .unwrap()
            .insert(EXECUTION_PROFILE_KEY.into(), "fast".into());
        assert_eq!(
            machine_options(&config, "game").execution,
            ExecutionProfile::Exact
        );
    }

    #[test]
    fn play_slots_preserve_exact_states_and_share_durable_saves() {
        let scratch = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(scratch.path().to_owned());
        let mut config = Config::default();
        let key = "a".repeat(64);
        let exact = folders.game(&config, &key, Some("Fixture")).unwrap();
        fs::create_dir_all(exact.slots[0].parent().unwrap()).unwrap();
        fs::write(&exact.slots[0], b"exact checkpoint").unwrap();

        config
            .options
            .insert(EXECUTION_PROFILE_KEY.into(), "play".into());
        let play = profiled_files(
            &folders,
            &config,
            &key,
            ExecutionProfile::Play,
            exact.clone(),
        )
        .unwrap();
        let library = library_save_files(&folders, &config, &key).unwrap();
        assert_eq!(library.slots, exact.slots);
        assert_eq!(play.save, exact.save);
        assert_ne!(play.slots, exact.slots);
        fs::create_dir_all(play.slots[0].parent().unwrap()).unwrap();
        fs::write(&play.slots[0], b"play checkpoint").unwrap();
        assert_eq!(
            fs::read(&library_save_files(&folders, &config, &key).unwrap().slots[0]).unwrap(),
            b"exact checkpoint"
        );

        config
            .options
            .insert(EXECUTION_PROFILE_KEY.into(), "exact".into());
        assert_eq!(
            library_save_files(&folders, &config, &key).unwrap().slots,
            exact.slots
        );
        assert_eq!(fs::read(&exact.slots[0]).unwrap(), b"exact checkpoint");
    }

    #[test]
    fn fast_opens_only_the_compatible_jaguar_cartridge_or_disc_slots() {
        use top_host_api::ExecutionProfile::Fast;
        let scratch = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(scratch.path().to_owned());
        for (system, key) in [
            (System::Jaguar, "a".repeat(64)),
            (
                System::JaguarCd,
                top_runtime::content_key::jag_disc([7; 32]),
            ),
        ] {
            let mut config = Config::default();
            let exact = library_save_files(&folders, &config, &key).unwrap();
            assert!(config.set_launch_profile(system, None, Fast, Some(Fast)));
            assert_eq!(execution_profile(&config, &key), ExecutionProfile::Play);
            let fast = library_save_files(&folders, &config, &key).unwrap();
            assert_eq!(fast.save, exact.save);
            assert_ne!(fast.slots, exact.slots);
            assert!(fast.slots[0].parent().unwrap().ends_with("jag-play"));
        }
    }

    #[test]
    fn play_slot_paths_reject_invalid_keys() {
        let scratch = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(scratch.path().to_owned());
        let config = Config::default();
        let files = folders.game(&config, &"a".repeat(64), None).unwrap();
        let key = "../invalid";
        let profile = ExecutionProfile::Play;
        assert_eq!(
            profiled_files(&folders, &config, key, profile, files.clone())
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            direct_files(&folders, &config, key, profile, files.save)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
    }

    #[test]
    fn explicit_jaguar_launch_can_select_open_boot_and_a_raw_cart() {
        let args = [
            "--boot",
            "open",
            "--console",
            "boot.bin",
            "--wave",
            "wave.bin",
            "--cart",
            "fixture.j64",
        ]
        .map(OsString::from);
        let args = Args::parse(&args).unwrap();
        assert_eq!(args.console_kind, Console::Open);
        assert_eq!(args.cart, Some(PathBuf::from("fixture.j64")));
        assert!(args.cd.is_none());
        assert!(!args.pal);
        assert!(Args::parse(&["--cart", "a", "--cart", "b"].map(OsString::from)).is_err());
    }

    #[test]
    fn jaguar_sideload_needs_its_own_flags() {
        let parse =
            |args: &[&str]| Args::parse(&args.iter().map(OsString::from).collect::<Vec<_>>());
        let args = parse(&["--sideload", "demo.abs", "--sideload-ready", "0xE00100"]).unwrap();
        assert_eq!(args.sideload, Some(PathBuf::from("demo.abs")));
        assert_eq!(args.ready_pc, Some(0x00e0_0100));
        assert!(parse(&["--cart", "demo.abs"]).unwrap().sideload.is_none());
        assert!(parse(&["--sideload", "demo.abs"]).is_err());
        assert!(parse(&["--sideload-ready", "0xE00100"]).is_err());
        assert!(
            parse(&[
                "--sideload",
                "demo.abs",
                "--sideload-ready",
                "0xE00100",
                "--cart",
                "a.j64"
            ])
            .is_err()
        );
    }
}
