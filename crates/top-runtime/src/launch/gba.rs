// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance launch shared by the desktop and the headless runner:
//! settings, firmware selection, board identity, the battery and cartridge
//! clock files, and the runtime session (ADR-0034).
//!
//! Both frontends call [`resolve_firmware`], [`inspect_cartridge`] and
//! [`GbaDesktop::open`], so one configuration builds one machine.

use std::{
    fmt::{self, Write as _},
    fs,
    io::{self, Read as _},
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use sha1::{Digest, Sha1};
use top_cheats::gba::Program;
use top_content::{
    Family,
    firmware::{Folder, Slot, gba::BIOS_LEN, images},
    gba::{BoardProfile, FlashId, Overrides, SaveHardware, SaveSource, SaveStatus, catalog_record},
};
use top_core::gba::{
    BiosImage, GBA_BEHAVIOR_EPOCH, GbaCheatError, GbaConsole, GbaCut, GbaTimebase, cart::RtcSeed,
    resolve_gba_firmware,
};
pub use top_core::gba::{GbaBoot, GbaEntry, GbaFirmwareSource};
use top_host_api::clock::{
    CivilTime, ClockAct, ClockBase, ClockChoice, ClockOrigin, ClockReading, ClockSource,
    ClockStart, resolve,
};
use top_host_api::{
    AchievementMemory, AvInfo, CoreInfo, CoreSession, DebugError, DevicePath, EnhancementClass,
    EventError, FrameOutputs, HostEvent, HostEventKind, IntegrityReport, LayerTap, Level,
    MediaControl, MemoryMap, OptionCategory, OptionDef, OptionSet, OptionValue, PortSet, Probe,
    ResetKind, RunControl, RunOutcome, SessionCaps, StateContext, StateError, StateSink,
    StateSource, StateToken, Time,
};
pub use top_session::gba::{GbaPresentation, GbaScreen};
use top_session::{
    VerifyGate, VerifyHold, WriteAck,
    gba::{
        GbaCartInputs, GbaFirmware, GbaGamePak, GbaMultibootImage, GbaSession,
        cards::{self, CardFormat, Swipe},
        saves::{CLOCK_ROLE, GbaSaveKey, GbaSaves, RtcTrailer, cold_clock},
    },
};
use top_workbench::{Console, ReplayLaw};

use super::gb::now_unix_seconds;
use crate::{
    family::clock_start_option,
    session::{FieldCadence, FixedVsyncField, RuntimeRewind, RuntimeSession},
};

mod link;
pub mod replay;

pub use link::{
    GBA_LINK_AUDIO_FOCUS_KEY, GBA_LINK_SEATS, GbaLinkDesktop, GbaLinkSeatLaunch,
    gba_link_picture_size, gba_link_seat_rect,
};

/// BIOS choice (`auto`, `stock`, `open`).
pub const GBA_BIOS_KEY: &str = "gba.bios";
/// Boot path (`intro`, `direct`).
pub const GBA_BOOT_KEY: &str = "gba.boot";
/// Save chip override (`auto`, `none`, `sram`, `flash64`, `flash128`,
/// `eeprom512`, `eeprom8k`).
pub const GBA_SAVE_TYPE_KEY: &str = "gba.save_type";
/// Cartridge clock override (`auto`, `on`, `off`).
pub const GBA_CLOCK_KEY: &str = "gba.clock";
/// Clock start time (`host`, `fixed`).
pub const GBA_RTC_KEY: &str = "gba.rtc";
/// The start of a clock under the option `fixed`: 2000-01-01 00:00:00,
/// identical on every launch and never stored.
pub const GBA_FIXED_CLOCK: ClockChoice = ClockChoice::Fixed(CivilTime::Y2000);
/// Developer log ports (`off`, `on`), part of the machine identity.
pub const GBA_LOG_PORTS_KEY: &str = "gba.log_ports";
/// Screen model (`agb`, `ags001`, `ags101`, `oxy`, `gbp`).
pub const GBA_SCREEN_KEY: &str = "gba.screen";
/// Frame blending weight (`off`, `quarter`, `half`, `three_quarters`).
pub const GBA_BLEND_KEY: &str = "gba.blend";

const TICKS_PER_SECOND: NonZeroU64 = NonZeroU64::new(GbaTimebase::TICKS_PER_SECOND).unwrap();
/// Edges in one 280,896-cycle field.
const FIELD_EDGES: u64 = 280_896 * GbaTimebase::MASTER_CYCLE;
/// Bytes of the cartridge clock record.
const RTC_RECORD: usize = 16;

/// The desktop's GBA settings. The BIOS, boot path, save type, clock, clock
/// start and log ports are read at boot; the screen model and blending apply at once.
#[must_use]
#[allow(clippy::too_many_lines)] // Declarative schema matching option_text keys.
pub fn gba_option_schema() -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let category = |key: &str, label: &str| OptionCategory {
        key: key.into(),
        label: label.into(),
        description: String::new(),
    };
    let row = |key: &str, label: &str, description: &str, values: &[(&str, &str)]| OptionDef {
        key: key.into(),
        label: label.into(),
        description: description.into(),
        category: Some("general".into()),
        values: values
            .iter()
            .map(|&(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: values
            .first()
            .map_or_else(String::new, |&(key, _)| key.into()),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    };
    let live = |mut def: OptionDef| {
        def.category = Some("video".into());
        def.takes_effect_on_load = false;
        def.enhancement = Some(EnhancementClass::FinalPresentation);
        def
    };
    let rows = vec![
        row(
            GBA_BIOS_KEY,
            "BIOS",
            "Auto uses your BIOS dump when Settings → BIOS has one, and the built-in open BIOS otherwise.",
            &[
                ("auto", "Auto"),
                ("stock", "Stock BIOS"),
                ("open", "Open BIOS"),
            ],
        ),
        row(
            GBA_BOOT_KEY,
            "Boot path",
            "Intro plays the BIOS startup before the game. Direct starts at the cartridge.",
            &[("intro", "Intro"), ("direct", "Direct")],
        ),
        row(
            GBA_SAVE_TYPE_KEY,
            "Save type",
            "Change only when a game does not keep its save. The game must restart to use it.",
            &[
                ("auto", "Auto (detected)"),
                ("none", "No save"),
                ("sram", "SRAM 32 KiB"),
                ("flash64", "Flash 64 KiB"),
                ("flash128", "Flash 128 KiB"),
                ("eeprom512", "EEPROM 512 B"),
                ("eeprom8k", "EEPROM 8 KiB"),
            ],
        ),
        row(
            GBA_CLOCK_KEY,
            "Cartridge clock",
            "Turn on for a game with a real-time clock that Auto does not recognise.",
            &[("auto", "Auto"), ("on", "Present"), ("off", "Absent")],
        ),
        clock_start_option(GBA_RTC_KEY, Family::GameBoyAdvance),
        OptionDef {
            enhancement: Some(EnhancementClass::MachineAltering),
            ..row(
                GBA_LOG_PORTS_KEY,
                "Homebrew debug log",
                "Adds the mGBA and no$gba log ports, which the console does not have; messages show in the debugger console. The game must restart to use it.",
                &[("off", "Off"), ("on", "On")],
            )
        },
        live(row(
            GBA_SCREEN_KEY,
            "Screen model",
            "The panel the picture imitates. Every model shows unfiltered colours for now: measured panel profiles are not available yet.",
            &[
                ("agb", "Game Boy Advance (AGB)"),
                ("ags001", "GBA SP (AGS-001)"),
                ("ags101", "GBA SP (AGS-101)"),
                ("oxy", "Game Boy Micro (OXY)"),
                ("gbp", "Game Boy Player"),
            ],
        )),
        live(row(
            GBA_BLEND_KEY,
            "Frame blending",
            "Mix each frame with the one before, as the slow LCD did. Games that flicker on purpose need it.",
            &[
                ("off", "Off"),
                ("quarter", "25%"),
                ("half", "50%"),
                ("three_quarters", "75%"),
            ],
        )),
    ];
    (
        vec![category("general", "General"), category("video", "Video")],
        rows,
    )
}

/// Resolve a stored `gba.bios` value.
#[must_use]
pub fn firmware_source(choice: Option<&str>) -> GbaFirmwareSource {
    match choice {
        Some("stock") => GbaFirmwareSource::Stock,
        Some("open") => GbaFirmwareSource::Open,
        _ => GbaFirmwareSource::Auto,
    }
}

/// Resolve a stored `gba.boot` value.
#[must_use]
pub fn boot_entry(choice: Option<&str>) -> GbaEntry {
    match choice {
        Some("direct") => GbaEntry::DirectCart,
        _ => GbaEntry::Intro,
    }
}

/// The board properties the user decided for this game.
#[must_use]
pub fn overrides(save_type: Option<&str>, clock: Option<&str>) -> Overrides {
    Overrides {
        save: match save_type {
            Some("none") => Some(SaveHardware::None),
            Some("sram") => Some(SaveHardware::Sram32K),
            Some("flash64") => Some(SaveHardware::Flash64K(FlashId::SST_512K)),
            Some("flash128") => Some(SaveHardware::Flash128K(FlashId::MACRONIX_1M)),
            Some("eeprom512") => Some(SaveHardware::Eeprom512B),
            Some("eeprom8k") => Some(SaveHardware::Eeprom8K),
            _ => None,
        },
        mirroring: None,
        rtc: match clock {
            Some("on") => Some(true),
            Some("off") => Some(false),
            _ => None,
        },
        // The hash catalog alone selects an e-Reader board.
        ereader: None,
    }
}

/// Resolve the live picture settings.
#[must_use]
pub fn resolve_presentation(screen: Option<&str>, blend: Option<&str>) -> GbaPresentation {
    GbaPresentation {
        screen: resolve_screen(screen),
        blend: resolve_blend(blend),
    }
}

fn resolve_screen(choice: Option<&str>) -> GbaScreen {
    match choice {
        Some("ags001") => GbaScreen::Ags001,
        Some("ags101") => GbaScreen::Ags101,
        Some("oxy") => GbaScreen::Oxy,
        Some("gbp") => GbaScreen::GameBoyPlayer,
        _ => GbaScreen::Agb,
    }
}

fn resolve_blend(choice: Option<&str>) -> u8 {
    match choice {
        Some("quarter") => 64,
        Some("half") => 128,
        Some("three_quarters") => 192,
        _ => 0,
    }
}

/// Why the chosen BIOS cannot be used. An unused stock slot is not an error
/// under `auto`: the project's open BIOS runs instead.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GbaBiosError {
    /// `stock` was chosen and no dump is installed.
    Missing,
    WrongLength {
        path: PathBuf,
        found: u64,
    },
    UnknownDigest {
        path: PathBuf,
        sha1: String,
    },
    Unreadable {
        path: PathBuf,
        message: String,
    },
}

impl fmt::Display for GbaBiosError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => write!(
                f,
                "The Game Boy Advance BIOS ({BIOS_LEN} bytes) was not found. Choose it in Settings → BIOS, or set the GBA BIOS to Auto to use the built-in open BIOS."
            ),
            Self::WrongLength { path, found } => write!(
                f,
                "{} is {found} bytes; the Game Boy Advance BIOS must be {BIOS_LEN} bytes. Choose the matching file in Settings → BIOS.",
                path.display()
            ),
            Self::UnknownDigest { path, sha1 } => write!(
                f,
                "{} (SHA-1 {sha1}) is not the verified Game Boy Advance BIOS. Choose a verified file in Settings → BIOS, or set the GBA BIOS to Open.",
                path.display()
            ),
            Self::Unreadable { path, message } => write!(
                f,
                "Could not read the Game Boy Advance BIOS {}: {message}. Check the file in Settings → BIOS.",
                path.display()
            ),
        }
    }
}

impl std::error::Error for GbaBiosError {}

/// The exception image and entry one launch boots from.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedGbaBios {
    pub boot: GbaBoot,
    pub bytes: Box<[u8]>,
    /// The stock dump in use. `None` when the open BIOS runs.
    pub path: Option<PathBuf>,
}

impl ResolvedGbaBios {
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.path.is_none()
    }
}

/// Select the BIOS from the user's file (`explicit`) or the BIOS folder.
///
/// # Errors
/// A selected file that is not the approved dump is reported even under
/// `auto`; `stock` also reports an empty slot.
pub fn resolve_firmware(
    source: GbaFirmwareSource,
    entry: GbaEntry,
    explicit: Option<&Path>,
    bios_dir: &Path,
) -> Result<ResolvedGbaBios, GbaBiosError> {
    let stock_path = match source {
        GbaFirmwareSource::Open => None,
        GbaFirmwareSource::Auto | GbaFirmwareSource::Stock => {
            explicit.map(Path::to_path_buf).or_else(|| {
                Folder::scan_for(bios_dir, &[Slot::GbaBios])
                    .ok()
                    .and_then(|folder| folder.detected(Slot::GbaBios).map(|dump| dump.path.clone()))
            })
        }
    };
    let stock = stock_path
        .as_deref()
        .map(read_stock)
        .transpose()?
        .map(|bytes| (bytes, stock_path.clone()));
    let (boot, bytes) =
        resolve_gba_firmware(source, entry, stock.as_ref().map(|(bytes, _)| &bytes[..])).map_err(
            |_| match &stock {
                Some((bytes, Some(path))) => GbaBiosError::UnknownDigest {
                    path: path.clone(),
                    sha1: hex_sha1(bytes),
                },
                _ => GbaBiosError::Missing,
            },
        )?;
    let is_stock = matches!(
        boot,
        GbaBoot::StockIntro(_)
            | GbaBoot::DirectCart {
                vectors: BiosImage::Stock(_),
                ..
            }
            | GbaBoot::DirectMultiboot {
                vectors: BiosImage::Stock(_),
                ..
            }
    );
    // `auto` falls back to the open BIOS for an unapproved image, so a chosen
    // file that was not used is an error rather than a silent substitution.
    if !is_stock && let Some((bytes, Some(path))) = &stock {
        return Err(GbaBiosError::UnknownDigest {
            path: path.clone(),
            sha1: hex_sha1(bytes),
        });
    }
    Ok(ResolvedGbaBios {
        boot,
        bytes,
        path: stock.and_then(|(_, path)| path),
    })
}

fn read_stock(path: &Path) -> Result<Vec<u8>, GbaBiosError> {
    let unreadable = |error: io::Error| GbaBiosError::Unreadable {
        path: path.to_path_buf(),
        message: error.to_string(),
    };
    let (bytes, found) = images::read(path, BIOS_LEN).map_err(unreadable)?;
    if found != BIOS_LEN {
        return Err(GbaBiosError::WrongLength {
            path: path.to_path_buf(),
            found,
        });
    }
    Ok(bytes)
}

fn hex_sha1(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(40);
    for byte in Sha1::digest(bytes) {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// The board one image runs on and the files it persists to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbaCartridge {
    pub profile: BoardProfile,
    /// `None` without a writable backup chip.
    pub save_filename: Option<String>,
    /// `None` without a cartridge clock.
    pub rtc_filename: Option<String>,
}

fn resolve_pak(rom: Box<[u8]>, overrides: Overrides) -> io::Result<GbaGamePak> {
    let digest: [u8; 32] = sha2::Sha256::digest(&rom).into();
    GbaGamePak::resolve(rom, overrides, catalog_record(&digest)).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("This is not a usable Game Boy Advance cartridge image: {error:?}"),
        )
    })
}

/// How the clock of one board starts.
#[derive(Clone, Default)]
struct StartedClock {
    cold: RtcSeed,
    /// The start as a movie keeps it. `None` without a clock.
    start: Option<ClockStart>,
    /// The host's time if the session is to store a record. A board without a
    /// clock and a fixed clock keep nothing.
    keep: Option<u64>,
    /// `None` without a clock.
    origin: Option<ClockOrigin>,
}

fn seed_clock(
    choice: ClockChoice,
    has_clock: bool,
    key: &GbaSaveKey,
    record: Option<&[u8]>,
) -> io::Result<StartedClock> {
    let invalid = |message: String| io::Error::new(io::ErrorKind::InvalidData, message);
    if !has_clock {
        return Ok(StartedClock::default());
    }
    let utc = match choice {
        ClockChoice::Fixed(date) => {
            let start = ClockStart {
                source: ClockSource::Fixed,
                now: date,
                away: Vec::new(),
            };
            return Ok(StartedClock {
                cold: RtcSeed::from_civil(date),
                keep: None,
                origin: Some(ClockOrigin::of(&start, &[], CLOCK_ROLE)),
                start: Some(start),
            });
        }
        ClockChoice::Host(host) => host.utc,
        ClockChoice::Entered(_) => {
            now_unix_seconds().ok_or_else(|| invalid("The host clock is before 1970.".into()))?
        }
    };
    let stored = record
        .map(|bytes| {
            <[u8; RTC_RECORD]>::try_from(bytes)
                .map(RtcTrailer::decode)
                .map_err(|_| {
                    invalid(format!(
                        "{} is {} bytes; a cartridge clock record is {RTC_RECORD} bytes.",
                        key.rtc_filename(),
                        bytes.len()
                    ))
                })
        })
        .transpose()?;
    // A record without a possible calendar counts as none.
    let kept = stored.and_then(|record| Some((record.clock()?, record.unix_seconds)));
    let rows: Vec<_> = kept
        .iter()
        .map(|&(_, stamp)| (CLOCK_ROLE, Some(stamp)))
        .collect();
    let (start, notices) =
        resolve(choice, &rows).map_err(|twice| invalid(format!("Two clocks: {}.", twice.0)))?;
    Ok(StartedClock {
        cold: cold_clock(&start, kept.map(|(clock, _)| clock)),
        keep: Some(utc),
        origin: Some(ClockOrigin::of(&start, &notices, CLOCK_ROLE)),
        start: Some(start),
    })
}

/// Identify the board of an effective (patched) image.
///
/// # Errors
/// Refuses an empty image and one above the cartridge limit.
pub fn inspect_cartridge(rom: &[u8], overrides: Overrides) -> io::Result<GbaCartridge> {
    let pak = resolve_pak(rom.into(), overrides)?;
    let key = pak.save_key();
    let profile = pak.profile().clone();
    Ok(GbaCartridge {
        save_filename: key.filename(),
        rtc_filename: profile.rtc.then(|| key.rtc_filename()),
        profile,
    })
}

/// Player-readable name of the backup chip.
#[must_use]
pub const fn save_label(hardware: SaveHardware) -> &'static str {
    match hardware {
        SaveHardware::None => "No save",
        SaveHardware::Sram32K => "SRAM 32 KiB",
        SaveHardware::Flash64K(_) => "Flash 64 KiB",
        SaveHardware::Flash128K(_) => "Flash 128 KiB",
        SaveHardware::Eeprom512B => "EEPROM 512 B",
        SaveHardware::Eeprom8K => "EEPROM 8 KiB",
        SaveHardware::EepromUnresolved => "EEPROM (size unknown)",
    }
}

/// One status line about the board: the chip, how it was identified, the
/// clock, and what the user has to decide.
#[must_use]
pub fn board_label(profile: &BoardProfile) -> String {
    let mut label = save_label(profile.save.hardware).to_owned();
    label.push_str(match profile.save.source {
        SaveSource::Explicit => " (chosen)",
        SaveSource::Catalog => " (catalog)",
        SaveSource::SdkMarker => " (detected)",
        SaveSource::Unidentified => " (not identified)",
    });
    if profile.rtc {
        label.push_str(if profile.rtc_detected {
            " · clock (detected)"
        } else {
            " · clock"
        });
    }
    if profile.video_pak {
        label.push_str(" · Video");
    }
    if profile.save.hardware.status() == SaveStatus::Unresolved {
        label.push_str(" · choose the EEPROM size to keep saves");
    }
    label
}

/// Everything a launch needs besides the image and its stored files.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbaLaunchParams {
    pub bios: ResolvedGbaBios,
    pub overrides: Overrides,
    /// Where a cartridge clock starts.
    pub clock: ClockChoice,
    pub presentation: GbaPresentation,
    /// Mount the developer log ports ([`GbaSession::launch_with_log_ports`]).
    pub log_ports: bool,
}

/// The stored record of a running cartridge clock.
struct ClockRecord {
    /// Counts the writes.
    id: u64,
    /// Only the player moves it, with a date: the chip takes none from the
    /// guest, and a session that loaded a state or rewound writes no record any
    /// more ([`GbaSession::confirmed_save`]).
    base: ClockBase,
}

impl ClockRecord {
    fn new(utc: u64, cut: GbaCut) -> Self {
        Self {
            id: 0,
            base: ClockBase::new(utc, cut.into(), 0),
        }
    }

    /// The player set the date at `cut` (ADR-0069 K3).
    fn set(&mut self, cut: GbaCut) {
        if let Some(utc) = now_unix_seconds() {
            self.base = ClockBase::new(utc, cut.into(), 0);
        }
    }

    /// The record of `clock` at `cut`, written now.
    fn encode(&self, clock: RtcSeed, cut: GbaCut) -> Option<[u8; RTC_RECORD]> {
        Some(self.encode_at(clock, cut, now_unix_seconds()?))
    }

    fn encode_at(&self, clock: RtcSeed, cut: GbaCut, utc: u64) -> [u8; RTC_RECORD] {
        let stamp = self.base.stamp(utc, cut.into(), TICKS_PER_SECOND);
        RtcTrailer::capture(clock, stamp).encode()
    }
}

const fn is_clock_set(kind: &HostEventKind) -> bool {
    matches!(
        kind,
        HostEventKind::Clock {
            act: ClockAct::Set(_),
            ..
        }
    )
}

/// Far above any card: the largest RAW strip is under 3 KiB.
const CARD_FILE_MAX: u64 = 1 << 20;

/// The strips of one e-Reader card file, in the order the file holds them.
///
/// # Errors
/// Gives `InvalidData` for a file that is no card, and the errors of the read.
pub fn read_card(path: &Path) -> io::Result<Vec<Swipe>> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "this file is no e-Reader card");
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(CARD_FILE_MAX + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > CARD_FILE_MAX {
        return Err(invalid());
    }
    let strips = cards::import(&bytes, CardFormat::Auto).map_err(|_| invalid())?;
    Ok(strips.iter().map(|strip| strip.swipe().clone()).collect())
}

/// The runtime session: the machine, its battery and its clock record.
pub struct GbaDesktop {
    /// On the heap: a launch passes the desktop up by value through several
    /// callers, and each unoptimized frame would hold a copy of the machine.
    session: Box<GbaSession>,
    saves: Option<GbaSaves>,
    /// The host's cheat list, in effect or waiting for the next field.
    cheats: Program,
    /// `None` when nothing is stored.
    clock_record: Option<ClockRecord>,
    clock_origin: Option<ClockOrigin>,
    /// How the clock started, for the manifest of a movie.
    clock_start: Option<ClockStart>,
}

fn power_on_error(error: &dyn fmt::Debug) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("Game Boy Advance power-on failed: {error:?}"),
    )
}

/// Power on the console with a Game Pak.
fn power_on(
    firmware: GbaFirmware,
    pak: GbaGamePak,
    cold: GbaCartInputs,
    log_ports: bool,
) -> io::Result<Box<GbaSession>> {
    let launch = if log_ports {
        GbaSession::launch_with_log_ports
    } else {
        GbaSession::launch
    };
    launch(
        GbaConsole::Agb001,
        NonZeroU64::MIN,
        firmware,
        Some(pak),
        cold,
    )
    .map(Box::new)
    .map_err(|error| power_on_error(&error))
}

/// Power on the console at the entry of a multiboot program, without a Game Pak.
fn power_on_multiboot(image: Vec<u8>, open: bool, bios: &[u8]) -> io::Result<Box<GbaSession>> {
    let image = GbaMultibootImage::new(image.into_boxed_slice()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "A multiboot image must be 200 bytes to 256 KiB.",
        )
    })?;
    let source = if open {
        GbaFirmwareSource::Open
    } else {
        GbaFirmwareSource::Stock
    };
    GbaSession::launch_multiboot_direct(
        GbaConsole::Agb001,
        NonZeroU64::MIN,
        &image,
        source,
        Some(bios),
    )
    .map(Box::new)
    .map_err(|error| power_on_error(&error))
}

impl GbaDesktop {
    /// Power on from the effective image and the stored files.
    ///
    /// # Errors
    /// Refuses an unusable image, a save or clock file of the wrong size and
    /// a machine the core cannot construct.
    pub fn open(
        params: GbaLaunchParams,
        rom: Vec<u8>,
        save: Option<&[u8]>,
        rtc: Option<&[u8]>,
    ) -> io::Result<Self> {
        let invalid = |message: String| io::Error::new(io::ErrorKind::InvalidData, message);
        if matches!(params.bios.boot, GbaBoot::DirectMultiboot { .. }) {
            return Self::open_multiboot(&params, rom);
        }
        let pak = resolve_pak(rom.into_boxed_slice(), params.overrides)?;
        let has_clock = pak.profile().rtc;
        let key = pak.save_key();
        let saves = key
            .filename()
            .map(|name| {
                GbaSaves::open(key, save)
                    .map_err(|error| invalid(format!("Cannot use the save file {name}: {error:?}")))
            })
            .transpose()?;
        let clock = seed_clock(params.clock, has_clock, &key, rtc)?;
        let session = power_on(
            GbaFirmware {
                boot: params.bios.boot,
                bytes: params.bios.bytes,
            },
            pak,
            GbaCartInputs {
                save: saves.as_ref().map(|saves| saves.image().into()),
                rtc: clock.cold,
            },
            params.log_ports,
        )?;
        let clock_record = clock.keep.map(|utc| ClockRecord::new(utc, session.cut()));
        let mut desktop = Self {
            saves,
            clock_record,
            clock_origin: clock.origin,
            ..Self::without_store(session, clock.start)
        };
        desktop.session.set_presentation(params.presentation);
        desktop.session.set_guest_diagnostics(true);
        Ok(desktop)
    }

    /// A multiboot image has no Game Pak, so no battery or clock. The app
    /// starts it through the direct EWRAM preset.
    fn open_multiboot(params: &GbaLaunchParams, rom: Vec<u8>) -> io::Result<Self> {
        let mut session = power_on_multiboot(rom, params.bios.is_open(), &params.bios.bytes)?;
        session.set_presentation(params.presentation);
        Ok(Self::without_store(session, None))
    }

    /// The desktop of a machine that keeps its save and its clock to itself.
    fn without_store(session: Box<GbaSession>, clock_start: Option<ClockStart>) -> Self {
        Self {
            session,
            saves: None,
            cheats: Program::default(),
            clock_record: None,
            clock_origin: clock_start
                .as_ref()
                .map(|start| ClockOrigin::of(start, &[], CLOCK_ROLE)),
            clock_start,
        }
    }

    #[must_use]
    pub const fn session(&self) -> &GbaSession {
        &self.session
    }

    #[must_use]
    pub fn session_mut(&mut self) -> &mut GbaSession {
        &mut self.session
    }

    fn queue_cheats(&mut self, program: &Program) -> Result<(), GbaCheatError> {
        let at = self.session.cut();
        self.session.set_live_cheat_program(at, program)
    }

    fn apply_live_option(&mut self, key: &str, value: &str) -> Result<(), EventError> {
        let mut presentation = self.session.presentation();
        match key {
            GBA_SCREEN_KEY => presentation.screen = resolve_screen(Some(value)),
            GBA_BLEND_KEY => presentation.blend = resolve_blend(Some(value)),
            _ => return Err(EventError::Unsupported),
        }
        self.session.set_presentation(presentation);
        Ok(())
    }
}

impl CoreSession for GbaDesktop {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        self.session.execution()
    }

    fn info(&self) -> &CoreInfo {
        self.session.info()
    }

    fn caps(&self) -> &SessionCaps {
        self.session.caps()
    }

    fn av_info(&self) -> AvInfo {
        self.session.av_info()
    }

    fn options(&mut self) -> &mut dyn OptionSet {
        self.session.options()
    }

    fn ports(&mut self) -> &mut dyn PortSet {
        self.session.ports()
    }

    fn media(&mut self) -> Option<&mut dyn MediaControl> {
        self.session.media()
    }

    fn memory(&self) -> &dyn MemoryMap {
        self.session.memory()
    }

    fn levels(&self) -> Option<&[Level]> {
        self.session.levels()
    }

    fn push_event(&mut self, event: HostEvent) -> Result<(), EventError> {
        if let HostEventKind::Option { key, value } = &event.kind {
            return self.apply_live_option(key, value);
        }
        let set = is_clock_set(&event.kind);
        self.session.push_event(event)?;
        if let Some(record) = self.clock_record.as_mut().filter(|_| set) {
            record.set(self.session.cut());
        }
        Ok(())
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        self.session.run_frame(ctl, out)
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        self.session.save_state(ctx, sink)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        self.session.load_state(ctx, src)
    }

    fn release_state(&mut self, token: StateToken) {
        self.session.release_state(token);
    }

    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        self.session.reset(kind)
    }

    fn take_guest_diagnostics(&mut self) -> Vec<top_host_api::guest::GuestDiagnostic> {
        self.session.take_guest_diagnostics()
    }

    fn integrity(&self) -> IntegrityReport {
        self.session.integrity()
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        self.session.probe()
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        self.session.layers()
    }
}

/// The options have their own keys here, as in [`CoreSession::push_event`].
impl VerifyGate for GbaDesktop {
    fn enter_verify(&mut self) -> Result<VerifyHold, DebugError> {
        self.session.enter_verify()
    }

    fn feed_verified(&mut self, hold: &VerifyHold, event: HostEvent) -> Result<(), EventError> {
        if self.holds_verify() && matches!(event.kind, HostEventKind::Option { .. }) {
            return self.push_event(event);
        }
        self.session.feed_verified(hold, event)
    }

    fn leave_verify(&mut self, hold: VerifyHold) {
        self.session.leave_verify(hold);
    }

    fn holds_verify(&self) -> bool {
        self.session.holds_verify()
    }
}

impl RuntimeRewind for GbaDesktop {
    fn integrity_mode(&self) -> bool {
        self.session.active_integrity_claim().is_some()
    }

    fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        self.session.configure_rewind(bytes, fields)
    }

    fn disable_rewind(&mut self) {
        self.session.disable_rewind();
    }

    fn rewind_available(&self) -> usize {
        self.session.rewind_available()
    }

    fn rewind_storage(&self) -> (usize, usize, bool) {
        self.session.rewind_storage()
    }

    fn capture_rewind(&mut self) -> Result<Option<top_session::RewindCapture>, StateError> {
        self.session.capture_rewind()
    }

    fn accept_rewind(&mut self, result: top_session::RewindResult) -> bool {
        self.session.accept_rewind(result)
    }

    fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.session.rewind(fields)
    }
}

impl RuntimeSession for GbaDesktop {
    fn clock_readings(&self) -> Vec<ClockReading> {
        let value = self.session.clock_value();
        let reading = value.map(|value| ClockReading {
            path: DevicePath::CONSOLE,
            origin: self.clock_origin,
            value,
        });
        reading.into_iter().collect()
    }

    fn achievement_memory(&self) -> Option<&dyn AchievementMemory> {
        Some(self.session())
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.session.set_integrity_mode(enabled).map_err(Into::into)
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        self.session.state_hash()
    }

    fn replay_law(&mut self) -> Option<ReplayLaw> {
        Some(replay::replay_law(&self.session))
    }

    fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
        replay::console(&self.session, self.clock_start.as_ref()).map(|console| vec![console])
    }

    fn verify_gate(&mut self) -> Option<&mut dyn VerifyGate> {
        Some(self)
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (
            self.session.integrity_mode(),
            self.session.outside_writes() != 0,
        )
    }

    fn set_gba_cheats(&mut self, program: &Program) -> Result<(), DebugError> {
        // Installing nothing over nothing would still end the cold boot.
        if program.operations().len() == 0 && !self.session.live_cheats() {
            self.cheats = Program::default();
            return Ok(());
        }
        match self.queue_cheats(program) {
            Err(GbaCheatError::TooMany) => return Err(DebugError::QueueFull),
            Err(GbaCheatError::List(error)) => {
                return Err(DebugError::RefusedBecause(error.reason));
            }
            Err(_) => return Err(DebugError::Refused),
            Ok(()) => (),
        }
        self.cheats = program.clone();
        Ok(())
    }

    fn cheat_texts(&self) -> Vec<String> {
        self.cheats.operations().map(|op| op.to_string()).collect()
    }

    fn follow_gba_cheats(&mut self, program: &Program) {
        self.cheats = program.clone();
    }

    fn attach_gba_card(&mut self, card: &Swipe) -> Result<(), DebugError> {
        self.session
            .attach_card(card.id(), card.bytes().into())
            .map_err(|_| DebugError::Unsupported)
    }

    fn gba_card_waiting(&self) -> bool {
        self.session.card_waiting()
    }

    fn gdb_target(&mut self) -> Option<&mut dyn crate::gdb::GdbTarget> {
        Some(self.session_mut())
    }

    fn diagnostic_epoch(&self) -> Option<u32> {
        Some(GBA_BEHAVIOR_EPOCH)
    }

    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    /// The whole console runs as one accounted stage.
    fn performance_root(&self) -> crate::performance::Stage {
        crate::performance::Stage::Scheduler
    }

    fn cut(&self) -> Time {
        self.session.cut().into()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        TICKS_PER_SECOND
    }

    fn fixed_vsync_field(&self) -> Option<FixedVsyncField> {
        Some(FixedVsyncField {
            ticks: FIELD_EDGES,
            tolerance: 0,
        })
    }

    fn take_field_cadence(&mut self) -> Option<FieldCadence> {
        let (ticks, aligned) = self.session.take_field_cadence()?;
        Some(FieldCadence { ticks, aligned })
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.session.retained_picture()
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(self)
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        let evidence = self.session.field_evidence();
        Some(top_session::FrameDigests {
            vid2: evidence.video?,
            aud1: evidence.audio?,
        })
    }

    fn port_one_device(&self) -> Option<u32> {
        Some(1)
    }

    fn active_lines(&self) -> Option<u32> {
        Some(160)
    }

    fn save_ram_write(&mut self) -> Option<(u64, Vec<u8>)> {
        let saves = self.saves.as_mut()?;
        // A session that loaded a state no longer owns the battery file.
        if let Some((bytes, _)) = self.session.confirmed_save() {
            // The chip geometry is fixed at launch, so the size always fits.
            let _ = saves.confirm(bytes);
        }
        let (write, base) = saves.offer_with_base()?;
        Some(crate::session::save_image(write, base))
    }

    fn take_save_notice(&mut self) -> Option<top_host_api::Effect> {
        self.session.take_save_notice()
    }

    fn acknowledge_save_ram(&mut self, id: u64, ack: WriteAck) {
        if let Some(saves) = &mut self.saves {
            saves.acknowledge(id, ack);
        }
    }

    fn gba_rtc_write(&mut self, force: bool) -> Option<(u64, Vec<u8>)> {
        if !force {
            return None;
        }
        let record = self.clock_record.as_mut()?;
        let (_, clock) = self.session.confirmed_save()?;
        let bytes = record.encode(clock?, self.session.cut())?;
        record.id += 1;
        Some((record.id, bytes.to_vec()))
    }
}

#[cfg(test)]
mod tests {
    use top_core::gba::CardId;
    use top_host_api::clock::HostInstant;

    use super::*;

    struct Discard;

    impl top_host_api::AudioSink for Discard {
        fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
    }

    impl top_host_api::EffectSink for Discard {
        fn stage(&mut self, _: top_host_api::Effect) {}
    }

    /// A cartridge image carrying one SDK save marker and no real code.
    fn image(marker: &[u8]) -> Vec<u8> {
        let mut rom = vec![0; 0x400];
        rom[0x200..0x200 + marker.len()].copy_from_slice(marker);
        rom
    }

    fn params(overrides: Overrides, clock: ClockChoice) -> GbaLaunchParams {
        let dir = Path::new("/nonexistent");
        GbaLaunchParams {
            bios: resolve_firmware(GbaFirmwareSource::Open, GbaEntry::DirectCart, None, dir)
                .unwrap(),
            overrides,
            clock,
            presentation: GbaPresentation::default(),
            log_ports: false,
        }
    }

    #[test]
    fn settings_values_resolve_with_auto_defaults() {
        assert_eq!(firmware_source(None), GbaFirmwareSource::Auto);
        assert_eq!(firmware_source(Some("stock")), GbaFirmwareSource::Stock);
        assert_eq!(firmware_source(Some("open")), GbaFirmwareSource::Open);
        assert_eq!(boot_entry(None), GbaEntry::Intro);
        assert_eq!(boot_entry(Some("direct")), GbaEntry::DirectCart);
        assert_eq!(overrides(None, None), Overrides::default());
        let chosen = overrides(Some("flash128"), Some("on"));
        assert_eq!(
            chosen.save,
            Some(SaveHardware::Flash128K(FlashId::MACRONIX_1M))
        );
        assert_eq!(chosen.rtc, Some(true));
        assert_eq!(
            resolve_presentation(Some("gbp"), Some("half")),
            GbaPresentation {
                screen: GbaScreen::GameBoyPlayer,
                blend: 128
            }
        );
    }

    #[test]
    fn the_schema_separates_boot_inputs_from_live_presentation() {
        let (categories, rows) = gba_option_schema();
        assert_eq!(categories.len(), 2);
        let live: Vec<_> = rows
            .iter()
            .filter(|row| !row.takes_effect_on_load)
            .map(|row| row.key.as_str())
            .collect();
        assert_eq!(live, [GBA_SCREEN_KEY, GBA_BLEND_KEY]);
        let defaults: Vec<_> = rows
            .iter()
            .map(|row| (row.key.as_str(), row.default.as_str()))
            .collect();
        assert_eq!(
            defaults,
            [
                (GBA_BIOS_KEY, "auto"),
                (GBA_BOOT_KEY, "intro"),
                (GBA_SAVE_TYPE_KEY, "auto"),
                (GBA_CLOCK_KEY, "auto"),
                (GBA_RTC_KEY, "host"),
                (GBA_LOG_PORTS_KEY, "off"),
                (GBA_SCREEN_KEY, "agb"),
                (GBA_BLEND_KEY, "off"),
            ]
        );
    }

    #[test]
    fn missing_bios_runs_the_open_bios_unless_stock_is_required() {
        let dir = Path::new("/nonexistent");
        let auto = resolve_firmware(GbaFirmwareSource::Auto, GbaEntry::Intro, None, dir).unwrap();
        assert!(auto.is_open());
        assert!(matches!(auto.boot, GbaBoot::OpenIntro(_)));
        assert_eq!(auto.bytes.len(), 16_384);
        assert_eq!(
            resolve_firmware(GbaFirmwareSource::Stock, GbaEntry::Intro, None, dir),
            Err(GbaBiosError::Missing)
        );
    }

    #[test]
    fn a_chosen_file_that_is_not_the_dump_is_refused_under_auto() {
        let dir = std::env::temp_dir().join(format!("topemu-gba-bios-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let wrong = dir.join("wrong.bin");
        fs::write(&wrong, vec![0u8; 16_384]).unwrap();
        assert!(matches!(
            resolve_firmware(GbaFirmwareSource::Auto, GbaEntry::Intro, Some(&wrong), &dir),
            Err(GbaBiosError::UnknownDigest { .. })
        ));
        assert!(
            resolve_firmware(GbaFirmwareSource::Open, GbaEntry::Intro, Some(&wrong), &dir)
                .unwrap()
                .is_open()
        );
        fs::write(&wrong, vec![0u8; 100]).unwrap();
        assert!(matches!(
            resolve_firmware(
                GbaFirmwareSource::Stock,
                GbaEntry::Intro,
                Some(&wrong),
                &dir
            ),
            Err(GbaBiosError::WrongLength { found: 100, .. })
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_and_clock_files_follow_the_board_and_the_override() {
        let rom = image(b"FLASH1M_V103");
        let detected = inspect_cartridge(&rom, Overrides::default()).unwrap();
        assert!(
            detected
                .save_filename
                .unwrap()
                .ends_with("-s0-flash128k-c209.sav")
        );
        assert_eq!(detected.rtc_filename, None);
        let chosen = inspect_cartridge(&rom, overrides(Some("sram"), Some("on"))).unwrap();
        assert!(chosen.save_filename.unwrap().ends_with("-s0-sram32k.sav"));
        assert!(chosen.rtc_filename.unwrap().ends_with("-s0.rtc"));
        assert!(board_label(&chosen.profile).contains("SRAM 32 KiB (chosen) · clock"));
        let marked = inspect_cartridge(&image(b"SIIRTC_V001"), Overrides::default()).unwrap();
        assert!(marked.rtc_filename.unwrap().ends_with("-s0.rtc"));
        assert!(board_label(&marked.profile).ends_with(" · clock (detected)"));
        let unsized_eeprom =
            inspect_cartridge(&image(b"EEPROM_V124"), Overrides::default()).unwrap();
        assert_eq!(unsized_eeprom.save_filename, None);
        assert!(board_label(&unsized_eeprom.profile).contains("choose the EEPROM size"));
    }

    #[test]
    fn a_save_of_the_wrong_size_refuses_and_an_untouched_game_writes_nothing() {
        let rom = image(b"SRAM_V113");
        let fixed = params(Overrides::default(), GBA_FIXED_CLOCK);
        assert!(GbaDesktop::open(fixed.clone(), rom.clone(), Some(&[0; 100]), None).is_err());
        let mut desktop = GbaDesktop::open(fixed, rom, None, None).unwrap();
        assert_eq!(desktop.save_ram_write(), None);
        // A fixed clock is never stored.
        assert_eq!(desktop.gba_rtc_write(true), None);
    }

    #[test]
    fn a_fresh_desktop_batches_memory_accesses_and_still_reports_faults() {
        // A misaligned load, then an endless loop of IWRAM stores and loads.
        let code: [u32; 8] = [
            0xe3a0_1403, // MOV R1, #0x03000000
            0xe581_1000, // STR R1, [R1]
            0xe591_2001, // LDR R2, [R1, #1]
            0xe3a0_0000, // MOV R0, #0
            0xe280_0001, // ADD R0, R0, #1
            0xe581_0000, // STR R0, [R1]
            0xe591_2000, // LDR R2, [R1]
            0xeaff_fffb, // B to the ADD
        ];
        let rom = code.iter().flat_map(|word| word.to_le_bytes()).collect();
        let fixed = params(Overrides::default(), GBA_FIXED_CLOCK);
        let mut desktop = GbaDesktop::open(fixed, rom, None, None).unwrap();
        let cut = desktop.session().cut();
        let target = top_core::gba::GbaCut::new(cut.edge() + 200_000 * GbaTimebase::MASTER_CYCLE);
        while desktop.session().cut() < target {
            let mut out = FrameOutputs {
                video: top_host_api::VideoOut::None,
                audio: &mut Discard,
                effects: &mut Discard,
            };
            let ctl = RunControl {
                video: true,
                audio: true,
                audio_never_needed: false,
                phase: top_host_api::ExecutionPhase::Retained,
            };
            assert_eq!(desktop.run_frame(ctl, &mut out), RunOutcome::FrameDone);
        }
        let session = desktop.session();
        let loops = session
            .debug_peek(session.cut(), 0x0300_0000, top_bus::Size::Long)
            .unwrap();
        let stepped = session.stepped_ram_accesses().unwrap();
        assert!(loops > 1000, "{loops}");
        assert!(
            stepped < u64::from(loops) / 10,
            "{stepped} of {loops} loops"
        );
        let found = desktop.take_guest_diagnostics();
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].kind,
            top_host_api::guest::GuestDiagnosticKind::GbaMisalignedWord
        );
    }

    #[test]
    fn hardcore_needs_the_stock_intro_and_achievements_read_the_work_ram() {
        let fixed = params(Overrides::default(), GBA_FIXED_CLOCK);
        let mut desktop = GbaDesktop::open(fixed, image(b"SRAM_V113"), None, None).unwrap();
        // The open BIOS in these parameters never qualifies.
        assert!(desktop.session().claim_refusal().is_some());
        assert!(matches!(
            desktop.set_integrity_mode(true),
            Err(DebugError::IntegrityOption(_))
        ));
        let memory = desktop.achievement_memory().unwrap();
        assert_eq!(
            memory.achievement_console(),
            Some(top_host_api::AchievementConsole::GameBoyAdvance)
        );
        let mut bytes = [0xaa; 4];
        // The last IWRAM and first EWRAM bytes, then the 32 KiB SRAM's end.
        assert_eq!(memory.read_achievement_memory(0x7ffe, &mut bytes), 4);
        assert_eq!(memory.read_achievement_memory(0x4_fffe, &mut bytes), 2);
    }

    #[test]
    fn a_cheat_list_toggled_twice_before_a_field_keeps_the_newest() {
        use top_cheats::{Kind, gba::decode_list};
        let fixed = params(Overrides::default(), GBA_FIXED_CLOCK);
        let mut desktop = GbaDesktop::open(fixed, image(b"SRAM_V113"), None, None).unwrap();
        // Nothing over nothing leaves the cold boot alone.
        desktop.set_gba_cheats(&Program::default()).unwrap();
        assert!(!desktop.session().live_cheats());
        let first = decode_list(Kind::Ram, "02000000:01").unwrap();
        let second = decode_list(Kind::Ram, "02000000:02").unwrap();
        desktop.set_gba_cheats(&first).unwrap();
        desktop.set_gba_cheats(&second).unwrap();
        assert!(desktop.session().live_cheats());
        assert_eq!(desktop.cheat_texts(), ["gba:1200000000000002"]);
        // The machine holds the second list alone, as if the first had never
        // been there.
        let once = params(Overrides::default(), GBA_FIXED_CLOCK);
        let mut once = GbaDesktop::open(once, image(b"SRAM_V113"), None, None).unwrap();
        once.set_gba_cheats(&second).unwrap();
        assert_eq!(desktop.state_hash().unwrap(), once.state_hash().unwrap());
        desktop.set_gba_cheats(&Program::default()).unwrap();
        assert!(desktop.cheat_texts().is_empty());
    }

    #[test]
    fn card_strips_queue_on_a_reader_and_nowhere_else() {
        use top_core::gba::cart::EReader;
        let strip = top_session::gba::cards::import(&legacy_card(), CardFormat::Auto)
            .unwrap()
            .remove(0);
        let CardId { len, sha256 } = strip.swipe().id();
        let swipe = |desktop: &mut GbaDesktop| {
            let seat = 0;
            let kind = HostEventKind::GbaCardSwipe { seat, len, sha256 };
            desktop.push_event(HostEvent { at: None, kind })
        };
        let rom = image(b"SRAM_V113");
        let plain = params(Overrides::default(), GBA_FIXED_CLOCK);
        let mut desktop = GbaDesktop::open(plain, rom, None, None).unwrap();
        assert_eq!(
            desktop.attach_gba_card(strip.swipe()),
            Err(DebugError::Unsupported)
        );
        assert_eq!(swipe(&mut desktop), Err(EventError::Unsupported));
        let reader = Overrides {
            ereader: Some(EReader::NorthAmerica),
            ..Overrides::default()
        };
        let mut rom = vec![0; 0x80_0000];
        rom[0xb2] = 0x96;
        let mut desktop =
            GbaDesktop::open(params(reader, GBA_FIXED_CLOCK), rom, None, None).unwrap();
        assert_eq!(swipe(&mut desktop), Err(EventError::Unsupported));
        assert!(!desktop.gba_card_waiting());
        assert_eq!(desktop.attach_gba_card(strip.swipe()), Ok(()));
        assert!(!desktop.gba_card_waiting());
        assert_eq!(swipe(&mut desktop), Ok(()));
        assert!(desktop.gba_card_waiting());
    }

    #[test]
    fn a_card_file_yields_its_strips_and_anything_else_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let card = dir.path().join("card.bin");
        fs::write(&card, legacy_card()).unwrap();
        assert_eq!(read_card(&card).unwrap().len(), 1);
        for contents in [
            vec![0; 17],
            vec![0; usize::try_from(CARD_FILE_MAX).unwrap() + 1],
        ] {
            fs::write(&card, contents).unwrap();
            assert_eq!(
                read_card(&card).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
    }

    /// The smallest reduced-header card file: one short strip of zero data.
    fn legacy_card() -> Vec<u8> {
        let mut card = vec![0; 1308];
        card[..12].copy_from_slice(&[0, 0, 0, 0, 0x22, 4, 0, 2, 2, 0, 0, 0]);
        card
    }

    const fn host_at(utc: u64) -> ClockChoice {
        ClockChoice::Host(HostInstant {
            utc,
            offset_seconds: 0,
        })
    }

    #[test]
    fn a_pause_is_made_up_for_at_the_next_start() {
        const START: u64 = 1_709_211_909;
        let at = |seconds: u64| GbaCut::new(seconds * GbaTimebase::TICKS_PER_SECOND);
        let key = resolve_pak(image(b"SRAM_V113").into(), Overrides::default())
            .unwrap()
            .save_key();
        let start = |utc, record: Option<&[u8]>| seed_clock(host_at(utc), true, &key, record);
        let first = start(START, None).unwrap();
        let clock = first.cold;
        let record = ClockRecord::new(first.keep.unwrap(), at(0));
        // Ten minutes of play and two hours of pause.
        let closed = START + 600 + 7200;
        let bytes = record.encode_at(clock.advanced_by(600), at(600), closed);
        let next = start(closed + 50, Some(&bytes)).unwrap();
        assert_eq!(next.origin.unwrap().away, Some(7200 + 50));
        assert_eq!(next.cold, clock.advanced_by(600 + 7200 + 50));
        // Fast-forward: the clock is ahead, and it does not go back.
        let bytes = record.encode_at(clock.advanced_by(600), at(600), START + 60);
        let next = start(START + 60, Some(&bytes)).unwrap();
        assert_eq!(next.cold, clock.advanced_by(600));
    }

    #[test]
    fn a_host_clock_is_recorded_at_a_commit_only() {
        let chosen = overrides(None, Some("on"));
        let host = params(chosen, host_at(1_709_211_909));
        let mut desktop = GbaDesktop::open(host.clone(), image(b"SRAM_V113"), None, None).unwrap();
        assert_eq!(desktop.gba_rtc_write(false), None);
        let (_, record) = desktop.gba_rtc_write(true).unwrap();
        assert_eq!(record.len(), 16);
        assert!(GbaDesktop::open(host, image(b"SRAM_V113"), None, Some(&record[..8])).is_err());
        // A loaded state brings its own clock, which must not reach the record.
        let session = desktop.session_mut();
        let state = session.save_bytes(StateContext::File).unwrap();
        session.load_bytes(StateContext::File, &state).unwrap();
        assert_eq!(desktop.gba_rtc_write(true), None);
    }
}
