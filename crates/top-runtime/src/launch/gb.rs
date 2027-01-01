// SPDX-License-Identifier: MPL-2.0
//! Game Boy / Game Boy Color desktop launch, model selection, firmware
//! resolution, presentation controls, save persistence, and movie manifest
//! launch (ADR-0025 §§1, 5, 6, 7; ADR-0042 §2.4).
//!
//! ## Movie manifest row
//!
//! | Part | Content |
//! | --- | --- |
//! | `media` | `cartridge`: SHA-256 of the cartridge ROM bytes as loaded |
//! | `firmware` | `boot`: SHA-256 of the boot ROM bytes; empty for deterministic handover |
//! | `durable` | `save`: encoded battery bytes when imported or modified; empty when pristine or batteryless |
//! | `boot` `profile` | [`GbProfile`] discriminant (1 byte) |
//! | `boot` `seed` | cold-boot RAM seed (big-endian `u64`, 8 bytes) |
//! | `boot` `boot_class` | [`BootClass`] discriminant (1 byte) |
//! | `boot` `cart_config` | resolved `GbCartConfig` (10 bytes: mapper, BE `rom_banks`, BE `ram_bytes`, flags, `cgb_flag`, `header_checksum`) |
//! | `boot` `barcode_boy` | `1` when a Barcode Boy is attached at the start; no key without one |
//! | `boot` `clock.*` | [`ClockStart::to_boot`] pairs when the cartridge has a clock (ADR-0069 §6 M1) |
//!
//! Sessions built via `GbSession::from_system` without boot ROM bytes for a
//! non-handover boot return `None` from `manifest_consoles`.
//!
//! Card swipes and sonar profiles are host events 47 and 48. A reader that is
//! attached or detached during a movie is not (`top_session`,
//! `gb/peripherals.rs`).
//!
//! Linked consoles have a row each, with more keys: [`link`].

pub mod link;

use std::{
    fmt, io,
    num::NonZeroU64,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use sha2::{Digest as _, Sha256};
use top_content::{
    Family,
    firmware::{gb as firmware, identity::local_first, images, snes as firmware_snes},
};
pub use top_core::cartridge::gb::{ResolveError, UnsupportedMapper};
pub use top_core::gb::{BootClass, BootSource, GbProfile};
pub use top_core::snes::SgbModel;
pub use top_session::gb::{GbLcdCorrection, GbPalette, GbPresentation, GbScreen};

use top_core::{
    System,
    cartridge::gb::{
        self as cart, BoardProfile, CgbSupport, Image, LibraryLabel, MapperKind, Options,
        PreferredModel, Resolution,
    },
    gb::{CartError, DurableImport, Gb, GbCart, GbCartConfig, GbConfig, GbExt, GbPowerOnError},
};
use top_host_api::{
    AvInfo, CoreInfo, CoreSession, DebugError, EnhancementClass, EventError, FrameOutputs,
    HostEvent, HostEventKind, IntegrityReport, LayerTap, Level, MediaControl, MemoryMap,
    OptionCategory, OptionDef, OptionSet, OptionValue, PortSet, Probe, ResetKind, RunControl,
    RunOutcome, SessionCaps, StateContext, StateError, StateSink, StateSource, StateToken, Time,
    clock::{CivilTime, ClockChoice, ClockReading, ClockStart},
};
use top_session::{
    VerifyGate, VerifyHold, WriteAck,
    gb::{GbBootFirmware, GbSession},
};

/// Default deterministic cold-boot power-on seed (ADR-0025 §6).
pub const DEFAULT_SEED: u64 = GbConfig::DEFAULT_SEED;

use top_workbench::{
    BenchMovie, Console, DigestScheme, DurableImage, Manifest, Medium, ReplayLaw, SeatManifest,
};

use crate::{
    family::clock_start_option,
    movie::{self, BadManifest, Mismatch},
    session::{FieldCadence, FixedVsyncField, RuntimeRewind, RuntimeSession},
};

/// Names in the manifest of a Game Boy or Game Boy Color. They are part of the
/// movie format.
pub const CARTRIDGE: &str = "cartridge";
pub const BOOT_ROM: &str = "boot";
pub const SAVE: &str = "save";
pub const PROFILE: &str = "profile";
pub const SEED: &str = "seed";
pub const BOOT_CLASS: &str = "boot_class";
pub const CART_CONFIG: &str = "cart_config";
pub const BARCODE_BOY: &str = "barcode_boy";

/// The files the host found for a Game Boy movie. An image that the movie does
/// not name is not used.
#[derive(Clone, Copy, Default)]
pub struct GbMedia<'a> {
    /// The cartridge ROM image.
    pub cartridge: &'a [u8],
    /// The boot ROM image, when the movie did not use deterministic handover.
    pub boot: &'a [u8],
}

/// Reason a Game Boy movie manifest could not rebuild its session.
#[derive(Debug)]
pub enum ReplayLaunchError {
    /// The row does not describe what the launcher builds: one Game Boy, a
    /// linked pair or a four-player adapter.
    Unsupported,
    PowerOn(GbPowerOnError),
    SaveImport(CartError),
    /// The manifest disagrees with itself.
    Manifest(BadManifest),
    /// The console was built and is not the movie's.
    Mismatch(Mismatch),
}

impl fmt::Display for ReplayLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("the movie does not describe such a Game Boy session"),
            Self::PowerOn(error) => write!(f, "the movie's console does not start: {error}"),
            Self::SaveImport(error) => write!(f, "the movie's save does not load: {error:?}"),
            Self::Manifest(error) => error.fmt(f),
            Self::Mismatch(mismatch) => mismatch.fmt(f),
        }
    }
}

impl std::error::Error for ReplayLaunchError {}

pub(crate) fn replay_law(session: &GbSession) -> ReplayLaw {
    ReplayLaw {
        core: "gb".into(),
        profile: "exact".into(),
        epoch: session.behaviour_epoch(),
        schema: session.schema_digest(),
        field_cut: top_session::gb::GB_FRAME_CONVENTION,
    }
}

pub(crate) fn console(session: &GbSession) -> Option<Console> {
    let system = session.system();
    let save = session.manifest_durable_bytes();
    let mut row = console_row(
        (
            system.gb_profile(),
            system.gb_seed(),
            system.gb_firmware().1,
        ),
        session.boot_firmware(),
        system.gb_cart(),
        save.as_deref(),
    )?;
    if session.barcode_boy_attached() {
        row.boot.push((BARCODE_BOY.into(), vec![1]));
    }
    if let Some(clock) = session.clock_start() {
        row.boot.extend(clock.to_boot());
    }
    Some(row)
}

/// The part of the row that every Game Boy has. `None` if nobody knows which
/// boot ROM ran.
fn console_row(
    (profile, seed, boot_class): (GbProfile, u64, BootClass),
    firmware: GbBootFirmware,
    cart: &GbCart,
    save: Option<&[u8]>,
) -> Option<Console> {
    let firmware = match firmware {
        GbBootFirmware::Unknown => return None,
        GbBootFirmware::None => Vec::new(),
        GbBootFirmware::Image { sha256, bytes } => vec![Medium {
            role: BOOT_ROM.into(),
            scheme: DigestScheme::Sha256,
            digest: sha256,
            size: bytes,
        }],
    };
    let rom = cart.rom();
    let durable = save.map(|bytes| DurableImage {
        role: SAVE.into(),
        sha256: Sha256::digest(bytes).into(),
        bytes: bytes.into(),
    });
    Some(Console {
        name: "gb".into(),
        media: vec![Medium {
            role: CARTRIDGE.into(),
            scheme: DigestScheme::Sha256,
            digest: Sha256::digest(rom).into(),
            size: rom.len() as u64,
        }],
        firmware,
        durable: durable.into_iter().collect(),
        boot: vec![
            (PROFILE.into(), vec![profile as u8]),
            (SEED.into(), seed.to_be_bytes().into()),
            (BOOT_CLASS.into(), vec![boot_class as u8]),
            (CART_CONFIG.into(), encode_cart_config(cart.config())),
        ],
        ports: Vec::new(),
    })
}

/// Power on the Game Boy console that `movie` was made on, once its manifest
/// agrees with itself. See [`from_manifest`].
///
/// # Errors
/// Refuses a movie without a manifest or of several machines, a damaged
/// manifest, and whatever [`from_manifest`] refuses.
pub fn from_movie(movie: &BenchMovie, media: GbMedia<'_>) -> Result<GbSession, ReplayLaunchError> {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let [row] = &seats[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    movie::check_digests(&movie.manifest).map_err(ReplayLaunchError::Manifest)?;
    from_manifest(row, media)
}

/// Power on the Game Boy console that `row` describes.
///
/// The caller has checked the row with [`movie::check_digests`].
///
/// # Errors
/// Refuses a row of another shape, missing or wrong boot firmware, content the
/// loader refuses, and a console that is not the movie's in the end, naming
/// the first difference.
pub fn from_manifest(
    row: &SeatManifest,
    media: GbMedia<'_>,
) -> Result<GbSession, ReplayLaunchError> {
    let [console] = &row.consoles[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let PoweredOn {
        system,
        firmware,
        save,
        clock,
    } = power_on(console, media)?;
    let mut session = GbSession::from_system(system);
    session.record_boot_firmware(firmware);
    match boot_value(console, BARCODE_BOY) {
        None => {}
        Some([1]) => session
            .attach_barcode_boy()
            .map_err(|_| ReplayLaunchError::Unsupported)?,
        Some(_) => return Err(ReplayLaunchError::Unsupported),
    }
    match (clock, save) {
        (Some(start), save) => session
            .restore_clock_start(save, start)
            .map_err(ReplayLaunchError::SaveImport)?,
        (None, Some(save)) => {
            session
                .import_save(save, FIXED_CLOCK)
                .map_err(ReplayLaunchError::SaveImport)?;
        }
        (None, None) => {}
    }
    let live = movie::seat_manifest(&mut session, &row.system, &[])
        .ok_or(ReplayLaunchError::Unsupported)?;
    movie::compare(row, &live).map_err(ReplayLaunchError::Mismatch)?;
    Ok(session)
}

/// A console at its first cut, and what is left to do before it runs.
struct PoweredOn<'a> {
    system: System<Gb>,
    firmware: GbBootFirmware,
    save: Option<&'a [u8]>,
    clock: Option<ClockStart>,
}

fn boot_value<'a>(console: &'a Console, key: &str) -> Option<&'a [u8]> {
    let mut boot = console.boot.iter();
    let (_, value) = boot.find(|(name, _)| name == key)?;
    Some(value)
}

fn power_on<'a>(
    console: &'a Console,
    media: GbMedia<'_>,
) -> Result<PoweredOn<'a>, ReplayLaunchError> {
    let save = match &console.durable[..] {
        [] => None,
        [image] if image.role == SAVE => Some(image.bytes.as_slice()),
        _ => return Err(ReplayLaunchError::Unsupported),
    };
    let profile = boot_value(console, PROFILE)
        .and_then(|bytes| match bytes {
            [value] => profile_from_u8(*value),
            _ => None,
        })
        .ok_or(ReplayLaunchError::Unsupported)?;
    let seed = boot_value(console, SEED)
        .and_then(|bytes| bytes.try_into().ok().map(u64::from_be_bytes))
        .ok_or(ReplayLaunchError::Unsupported)?;
    let boot_class = boot_value(console, BOOT_CLASS)
        .and_then(|bytes| match bytes {
            [value] => boot_class_from_u8(*value),
            _ => None,
        })
        .ok_or(ReplayLaunchError::Unsupported)?;
    let cart_config = boot_value(console, CART_CONFIG)
        .and_then(decode_cart_config)
        .ok_or(ReplayLaunchError::Unsupported)?;
    let boot = decode_boot_source(boot_class, &console.firmware, media.boot)?;
    let firmware = GbSession::boot_firmware_of(&boot);
    let system = System::gb_power_on_with_cart_config(
        GbConfig {
            profile,
            seed,
            boot,
        },
        cart_config,
        media.cartridge.into(),
        None,
        NonZeroU64::MIN,
    )
    .map_err(ReplayLaunchError::PowerOn)?;
    let clock = ClockStart::from_boot(&console.boot)
        .map_err(|bad| ReplayLaunchError::Mismatch(Mismatch::Boot(bad.0)))?;
    Ok(PoweredOn {
        system,
        firmware,
        save,
        clock,
    })
}

fn decode_boot_source(
    boot_class: BootClass,
    firmware: &[Medium],
    image: &[u8],
) -> Result<BootSource, ReplayLaunchError> {
    let make = match boot_class {
        BootClass::DeterministicHandover => {
            return if firmware.is_empty() {
                Ok(BootSource::DeterministicHandover)
            } else {
                Err(ReplayLaunchError::Unsupported)
            };
        }
        BootClass::Official => BootSource::Official,
        BootClass::Open => BootSource::Open,
        BootClass::TestStub => BootSource::TestStub,
    };
    let [fw] = firmware else {
        return Err(ReplayLaunchError::Unsupported);
    };
    if fw.role != BOOT_ROM || fw.scheme != DigestScheme::Sha256 {
        return Err(ReplayLaunchError::Unsupported);
    }
    let digest: [u8; 32] = Sha256::digest(image).into();
    if digest != fw.digest || image.len() as u64 != fw.size {
        return Err(ReplayLaunchError::Mismatch(Mismatch::Firmware(
            BOOT_ROM.into(),
        )));
    }
    Ok(make(image.into()))
}

fn encode_cart_config(config: GbCartConfig) -> Vec<u8> {
    let mut out = Vec::with_capacity(10);
    out.push(config.mapper as u8);
    out.extend_from_slice(&config.rom_banks.to_be_bytes());
    let ram = u32::try_from(config.ram_bytes).unwrap_or(u32::MAX);
    out.extend_from_slice(&ram.to_be_bytes());
    out.push(u8::from(config.battery) | (u8::from(config.menu_at_start) << 1));
    out.push(config.cgb_flag);
    out.push(config.header_checksum);
    out
}

fn decode_cart_config(bytes: &[u8]) -> Option<GbCartConfig> {
    let [
        mapper,
        rom_hi,
        rom_lo,
        ram0,
        ram1,
        ram2,
        ram3,
        flags,
        cgb_flag,
        checksum,
    ] = *bytes
    else {
        return None;
    };
    if flags & !0x03 != 0 {
        return None;
    }
    let ram_bytes = usize::try_from(u32::from_be_bytes([ram0, ram1, ram2, ram3])).ok()?;
    Some(GbCartConfig {
        mapper: mapper_from_u8(mapper)?,
        rom_banks: u16::from_be_bytes([rom_hi, rom_lo]),
        ram_bytes,
        battery: flags & 0x01 != 0,
        cgb_flag,
        header_checksum: checksum,
        menu_at_start: flags & 0x02 != 0,
    })
}

const fn profile_from_u8(byte: u8) -> Option<GbProfile> {
    Some(match byte {
        0 => GbProfile::Dmg0,
        1 => GbProfile::DmgA,
        2 => GbProfile::DmgB,
        3 => GbProfile::DmgC,
        4 => GbProfile::Mgb,
        5 => GbProfile::Cgb0,
        6 => GbProfile::CgbA,
        7 => GbProfile::CgbB,
        8 => GbProfile::CgbC,
        9 => GbProfile::CgbD,
        10 => GbProfile::CgbE,
        11 => GbProfile::Agb,
        12 => GbProfile::Sgb,
        13 => GbProfile::Sgb2,
        _ => return None,
    })
}

const fn boot_class_from_u8(byte: u8) -> Option<BootClass> {
    Some(match byte {
        0 => BootClass::Official,
        1 => BootClass::TestStub,
        2 => BootClass::DeterministicHandover,
        3 => BootClass::Open,
        _ => return None,
    })
}

const fn mapper_from_u8(byte: u8) -> Option<MapperKind> {
    Some(match byte {
        0 => MapperKind::RomOnly,
        1 => MapperKind::RomRam,
        2 => MapperKind::Mbc1,
        3 => MapperKind::Mbc1m,
        4 => MapperKind::Mbc2,
        5 => MapperKind::Mbc3,
        6 => MapperKind::Mbc3Rtc,
        7 => MapperKind::Mbc30,
        8 => MapperKind::Mbc30Rtc,
        9 => MapperKind::Mbc5,
        10 => MapperKind::Mbc5Rumble,
        11 => MapperKind::Mbc6,
        12 => MapperKind::Mbc7,
        13 => MapperKind::Mbc7Wide,
        14 => MapperKind::Camera,
        15 => MapperKind::Huc1,
        16 => MapperKind::Huc3,
        17 => MapperKind::Tama5,
        18 => MapperKind::Mmm01,
        19 => MapperKind::WisdomTree,
        20 => MapperKind::SachenMmc1,
        21 => MapperKind::SachenMmc2,
        22 => MapperKind::LiCheng,
        23 => MapperKind::Bbd,
        24 => MapperKind::Hitek,
        25 => MapperKind::NtOld1,
        26 => MapperKind::NtOld2,
        27 => MapperKind::NtNew,
        28 => MapperKind::Sintax,
        29 => MapperKind::M161,
        30 => MapperKind::Mbc4,
        31 => MapperKind::Tpp1,
        32 => MapperKind::Rocket,
        33 => MapperKind::Rock8,
        34 => MapperKind::Ggb81,
        35 => MapperKind::Pkjd,
        36 => MapperKind::Vf001,
        37 => MapperKind::Liebao,
        38 => MapperKind::Yong,
        39 => MapperKind::Chong,
        40 => MapperKind::SlMulti,
        41 => MapperKind::Lasama,
        42 => MapperKind::Sm3Sp,
        43 => MapperKind::Gbck003,
        44 => MapperKind::NewGbChk,
        45 => MapperKind::Ems,
        46 => MapperKind::Bung,
        47 => MapperKind::TfBoot,
        48 => MapperKind::PocketSonar,
        _ => return None,
    })
}

/// Hardware model choice (`auto`, `dmg`, `mgb`, `sgb`, `sgb2`, `cgb`, `agb`, `dmg0`, `cgb0`).
pub const GB_MODEL_KEY: &str = "gb.model";
/// Run the cartridge as on a Game Boy Advance (`off`, `on`); overrides `gb.model`.
pub const GB_ON_GBA_KEY: &str = "gb.on_gba";
/// Global preference to run DMG-only cartridges on Game Boy Color when `gb.model` is `auto`.
pub const GB_PREFER_CGB_KEY: &str = "gb.prefer_cgb";
/// Boot ROM selection policy (`auto`, `official`, `open`, `fast`).
pub const GB_BOOT_MODE_KEY: &str = "gb.boot_mode";
/// Developer cold-boot RAM randomisation switch (`off`, `on`).
pub const GB_POWER_ON_RANDOM_KEY: &str = "gb.power_on_random";
/// Monochrome DMG/MGB palette choice (`auto`, `green`, `pocket`, `amber`, `classic`, `custom`).
pub const GB_PALETTE_KEY: &str = "gb.palette";
/// Four comma-separated `#RRGGBB` shades (light to dark) used when `gb.palette` is `custom`.
pub const GB_CUSTOM_PALETTE_KEY: &str = "gb.palette.custom";
/// Colour LCD correction matrix (`off`, `cgb`, `agb`).
pub const GB_CORRECTION_KEY: &str = "gb.lcd.correction";
/// Integer frame blending weight (`off`, `quarter`, `half`, `three_quarters`).
pub const GB_BLEND_KEY: &str = "gb.lcd.blend";
/// How the clock of the cartridge starts (`host`, `fixed`).
pub const GB_RTC_KEY: &str = "gb.rtc";
/// Speculative run-ahead depth (`0`, `1`, `2`).
pub const GB_RUN_AHEAD_KEY: &str = "gb.run_ahead";

/// Default user-customizable 4-shade monochrome palette (light to dark RGB888).
pub const DEFAULT_CUSTOM_PALETTE: [[u8; 3]; 4] = [
    [0xe0, 0xf8, 0xd0],
    [0x88, 0xc0, 0x70],
    [0x34, 0x68, 0x56],
    [0x08, 0x18, 0x20],
];

const AMBER_PALETTE: [[u8; 3]; 4] = [
    [0xff, 0xe8, 0xa8],
    [0xd8, 0x9c, 0x44],
    [0x88, 0x4c, 0x18],
    [0x28, 0x14, 0x08],
];

const CLASSIC_OLIVE_PALETTE: [[u8; 3]; 4] = [
    [0xca, 0xdc, 0x9f],
    [0x8b, 0xac, 0x0f],
    [0x30, 0x62, 0x30],
    [0x0f, 0x38, 0x0f],
];

/// Boot ROM selection policy for a Game Boy launch.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BootMode {
    /// Use an official dump for the resolved role if installed, otherwise
    /// fall back to the open boot ROM / deterministic handover so no dump is required.
    #[default]
    Auto,
    /// Require an official boot ROM matching the resolved role by exact SHA-1.
    Official,
    /// Use the open boot ROM (if installed) or deterministic handover, ignoring official dumps.
    Open,
    /// Skip boot ROM execution and start directly at the deterministic handover cut (`$0100`).
    Fast,
}

impl BootMode {
    /// Parse a stored `gb.boot_mode` setting value.
    #[must_use]
    pub fn from_key(value: Option<&str>) -> Self {
        match value {
            Some("official") => Self::Official,
            Some("open") => Self::Open,
            Some("fast") => Self::Fast,
            _ => Self::Auto,
        }
    }
}

/// Resolved CGB header capability summary for desktop presentation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbCgbMode {
    DmgOnly,
    Dual,
    CgbOnly,
    NonStandard(u8),
}

/// Resolved hardware preference from the cartridge header/fact table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbPreferredModel {
    Dmg,
    Sgb,
    Cgb,
    CgbDual,
}

/// Fast prefix metadata collected during library scanning (bounded to 32 KiB).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbPrefixInfo {
    pub header_name: Option<String>,
    pub sgb_enhanced: bool,
    pub cgb_mode: GbCgbMode,
    pub library_label_color: bool,
}

/// Full-image cartridge summary produced before power-on.
#[derive(Clone, Debug, Eq, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent cartridge hardware capability flags"
)]
pub struct GbCartridgeSummary {
    pub title: Option<String>,
    pub cgb_mode: GbCgbMode,
    pub sgb_enhanced: bool,
    pub mapper_label: &'static str,
    pub rom_bytes: usize,
    pub ram_bytes: usize,
    pub battery: bool,
    pub has_rtc: bool,
    pub has_rumble: bool,
    pub preferred_model: GbPreferredModel,
    pub library_label_color: bool,
    pub bad_header_checksum: bool,
    pub nonstandard_cgb: bool,
    board: BoardProfile,
}

impl GbCartridgeSummary {
    /// The resolved hardware board profile used at power-on.
    #[must_use]
    pub const fn board_profile(&self) -> BoardProfile {
        self.board
    }
}

/// Typed firmware failure naming the exact Game Boy boot ROM role and cause.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GbFirmwareErrorKind {
    /// Official boot ROM was explicitly required and no file was found.
    MissingOfficial,
    /// File byte count does not match the role's exact stored length
    /// (for example a packed 2,048-byte colour dump instead of 2,304 bytes).
    WrongLength { expected: usize, found: usize },
    /// File length matched, but the SHA-1 is not in the catalogue.
    UnknownDigest { sha1: String },
    /// Verified image belongs to a different Game Boy boot ROM role.
    WrongRole { found: firmware::Role },
    /// Verified project open boot ROM was supplied when Official was explicitly required.
    OpenWhenOfficialRequired { sha1: String },
    /// The selected firmware path could not be read from disk.
    Unreadable { path: PathBuf, message: String },
}

/// Structured missing or invalid boot ROM error for desktop UI and logs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbFirmwareError {
    pub role: firmware::Role,
    pub kind: GbFirmwareErrorKind,
    pub expected_official_sha1: &'static str,
    pub has_open_fallback: bool,
}

impl fmt::Display for GbFirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let role = role_display_name(self.role);
        let id = self.role.id();
        let expected = self.expected_official_sha1;
        match &self.kind {
            GbFirmwareErrorKind::MissingOfficial => write!(
                f,
                "Missing official {role} ({id}); expected SHA-1 {expected}"
            ),
            GbFirmwareErrorKind::WrongLength { expected, found } => write!(
                f,
                "Wrong size for {role} ({id}): expected {expected} bytes, found {found}"
            ),
            GbFirmwareErrorKind::UnknownDigest { sha1 } => write!(
                f,
                "Unrecognized {role} ({id}): SHA-1 {sha1}, expected {expected}"
            ),
            GbFirmwareErrorKind::WrongRole { found } => write!(
                f,
                "Wrong role for {role} ({id}): file is {} ({})",
                role_display_name(*found),
                found.id()
            ),
            GbFirmwareErrorKind::OpenWhenOfficialRequired { sha1 } => write!(
                f,
                "Open boot ROM ({sha1}) selected for {role} ({id}), but Official boot ROM mode is required"
            ),
            GbFirmwareErrorKind::Unreadable { path, message } => write!(
                f,
                "Could not read {role} ({id}) at {}: {message}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for GbFirmwareError {}

/// Typed error returned when preparing or booting a Game Boy desktop session.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GbLaunchError {
    Cartridge(ResolveError),
    Firmware(GbFirmwareError),
    PowerOn(String),
    SaveImport(String),
}

impl fmt::Display for GbLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cartridge(error) => write!(f, "Game Boy cartridge resolution failed: {error:?}"),
            Self::Firmware(error) => write!(f, "{error}"),
            Self::PowerOn(message) => write!(f, "Game Boy power-on failed: {message}"),
            Self::SaveImport(message) => write!(f, "Game Boy save import failed: {message}"),
        }
    }
}

impl std::error::Error for GbLaunchError {}

/// Provenance of the boot source selected for one Game Boy launch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedBoot {
    pub role: firmware::Role,
    pub source: BootSource,
    pub class: BootClass,
    pub sha1: Option<&'static str>,
    pub path: Option<PathBuf>,
}

/// Human-readable display name for each of the eight ADR-0025 boot ROM roles.
#[must_use]
pub const fn role_display_name(role: firmware::Role) -> &'static str {
    match role {
        firmware::Role::Dmg0 => "Game Boy (DMG-0) boot ROM",
        firmware::Role::Dmg => "Game Boy (DMG) boot ROM",
        firmware::Role::Mgb => "Game Boy Pocket (MGB) boot ROM",
        firmware::Role::Sgb => "Super Game Boy (SGB) boot ROM",
        firmware::Role::Sgb2 => "Super Game Boy 2 (SGB2) boot ROM",
        firmware::Role::Cgb0 => "Game Boy Color (CGB-0) boot ROM",
        firmware::Role::Cgb => "Game Boy Color (CGB) boot ROM",
        firmware::Role::Agb => "Game Boy Advance (AGB) boot ROM",
    }
}

/// Official catalogued SHA-1 digest for `role`.
#[must_use]
pub const fn official_sha1(role: firmware::Role) -> &'static str {
    let mut i = 0;
    while i < firmware::CATALOG.len() {
        let entry = firmware::CATALOG[i];
        if entry.role as u8 == role as u8 && matches!(entry.class, firmware::Class::Official) {
            return entry.sha1;
        }
        i += 1;
    }
    ""
}

/// Map a silicon profile to its ADR-0025 firmware role.
#[must_use]
pub const fn profile_role(profile: GbProfile) -> firmware::Role {
    match profile {
        GbProfile::Dmg0 => firmware::Role::Dmg0,
        GbProfile::DmgA | GbProfile::DmgB | GbProfile::DmgC => firmware::Role::Dmg,
        GbProfile::Mgb => firmware::Role::Mgb,
        GbProfile::Sgb => firmware::Role::Sgb,
        GbProfile::Sgb2 => firmware::Role::Sgb2,
        GbProfile::Cgb0 => firmware::Role::Cgb0,
        GbProfile::CgbA | GbProfile::CgbB | GbProfile::CgbC | GbProfile::CgbD | GbProfile::CgbE => {
            firmware::Role::Cgb
        }
        GbProfile::Agb => firmware::Role::Agb,
    }
}

/// Short hardware label shown in status chips and diagnostics.
#[must_use]
pub const fn profile_short_name(profile: GbProfile) -> &'static str {
    match profile {
        GbProfile::Dmg0 => "DMG-0",
        GbProfile::DmgA | GbProfile::DmgB | GbProfile::DmgC => "DMG",
        GbProfile::Mgb => "MGB",
        GbProfile::Cgb0 => "CGB-0",
        GbProfile::CgbA | GbProfile::CgbB | GbProfile::CgbC | GbProfile::CgbD | GbProfile::CgbE => {
            "CGB"
        }
        GbProfile::Agb => "AGB",
        GbProfile::Sgb => "SGB",
        GbProfile::Sgb2 => "SGB2",
    }
}

/// Human-readable hardware console name for `profile`.
#[must_use]
pub const fn profile_display_name(profile: GbProfile) -> &'static str {
    match profile {
        GbProfile::Dmg0 => "Game Boy (DMG-0)",
        GbProfile::DmgA | GbProfile::DmgB | GbProfile::DmgC => "Game Boy (DMG)",
        GbProfile::Mgb => "Game Boy Pocket (MGB)",
        GbProfile::Cgb0 => "Game Boy Color (CGB-0)",
        GbProfile::CgbA | GbProfile::CgbB | GbProfile::CgbC | GbProfile::CgbD | GbProfile::CgbE => {
            "Game Boy Color (CGB)"
        }
        GbProfile::Agb => "Game Boy Advance (AGB)",
        GbProfile::Sgb => "Super Game Boy (SGB)",
        GbProfile::Sgb2 => "Super Game Boy 2 (SGB2)",
    }
}

/// Human-readable mapper label for library details, status bars, and settings.
#[must_use]
pub const fn mapper_label(mapper: MapperKind) -> &'static str {
    match mapper {
        MapperKind::RomOnly => "ROM only",
        MapperKind::RomRam => "ROM + RAM",
        MapperKind::Mbc1 => "MBC1",
        MapperKind::Mbc1m => "MBC1M",
        MapperKind::Mbc2 => "MBC2",
        MapperKind::Mbc3 => "MBC3",
        MapperKind::Mbc3Rtc => "MBC3 + RTC",
        MapperKind::Mbc30 => "MBC30",
        MapperKind::Mbc30Rtc => "MBC30 + RTC",
        MapperKind::Mbc5 => "MBC5",
        MapperKind::Mbc5Rumble => "MBC5 + Rumble",
        MapperKind::Mbc6 => "MBC6",
        MapperKind::Mbc7 | MapperKind::Mbc7Wide => "MBC7",
        MapperKind::Camera => "Pocket Camera",
        MapperKind::Huc1 => "HuC1",
        MapperKind::Huc3 => "HuC3",
        MapperKind::Tama5 => "TAMA5",
        MapperKind::Mmm01 => "MMM01",
        MapperKind::WisdomTree => "Wisdom Tree",
        MapperKind::SachenMmc1 => "Sachen MMC1",
        MapperKind::SachenMmc2 => "Sachen MMC2",
        MapperKind::LiCheng => "Li Cheng",
        MapperKind::Bbd => "BBD",
        MapperKind::Hitek => "Hitek",
        MapperKind::NtOld1 => "NT Old 1",
        MapperKind::NtOld2 => "NT Old 2",
        MapperKind::NtNew => "NT New",
        MapperKind::Sintax => "Sintax",
        MapperKind::M161 => "M161",
        MapperKind::Mbc4 => "MBC4",
        MapperKind::Tpp1 => "TPP1",
        MapperKind::Rocket => "Rocket",
        MapperKind::Rock8 => "Rock8",
        MapperKind::Ggb81 => "GGB81",
        MapperKind::Pkjd => "PKJD",
        MapperKind::Vf001 => "VF001",
        MapperKind::Liebao => "Liebao",
        MapperKind::Yong => "Yong",
        MapperKind::Chong => "Chong",
        MapperKind::SlMulti => "SL Multi",
        MapperKind::Lasama => "Lasama",
        MapperKind::Sm3Sp => "SM3SP",
        MapperKind::Gbck003 => "GBCK003",
        MapperKind::NewGbChk => "NewGBChk",
        MapperKind::Ems => "EMS",
        MapperKind::Bung => "Bung",
        MapperKind::TfBoot => "TFBoot",
        MapperKind::PocketSonar => "Pocket Sonar",
    }
}

/// Extract clean ASCII title bytes from a Game Boy cartridge header (`$0134..`).
#[must_use]
pub fn header_title(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 0x150 {
        return None;
    }
    let end = if bytes[0x143] & 0x80 != 0 {
        0x13f
    } else {
        0x144
    };
    let slice = &bytes[0x134..end];
    let stop = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    let text = std::str::from_utf8(&slice[..stop]).ok()?.trim();
    (!text.is_empty() && text.bytes().all(|b| (0x20..=0x7e).contains(&b))).then(|| text.to_owned())
}

/// Fast bounded prefix inspection for library scanning (never reads past 32 KiB).
#[must_use]
pub fn inspect_prefix(head: &[u8], len: u64, extension: Option<&str>) -> Option<GbPrefixInfo> {
    let len = usize::try_from(len).ok()?;
    let resolution = cart::resolve(
        Image::Prefix {
            head,
            len,
            tail_header: None,
            footer: None,
        },
        Options {
            extension,
            assume_gb: false,
            board_override: None,
        },
    )
    .ok()?;
    Some(GbPrefixInfo {
        header_name: header_title(head),
        sgb_enhanced: resolution.capabilities.sgb,
        cgb_mode: map_cgb_support(resolution.capabilities.cgb),
        library_label_color: resolution.label == LibraryLabel::GameBoyColor,
    })
}

/// Authoritative full-image cartridge inspection for launch and game settings.
///
/// # Errors
/// Returns typed `ResolveError` for empty, foreign, truncated, oversized, or
/// unsupported-mapper images.
pub fn inspect_cartridge(
    bytes: &[u8],
    extension: Option<&str>,
    assume_gb: bool,
) -> Result<GbCartridgeSummary, ResolveError> {
    let resolution = cart::resolve(
        Image::Full(bytes),
        Options {
            extension,
            assume_gb,
            board_override: None,
        },
    )?;
    Ok(summarize_resolution(bytes, resolution))
}

fn summarize_resolution(bytes: &[u8], resolution: Resolution) -> GbCartridgeSummary {
    GbCartridgeSummary {
        title: header_title(bytes),
        cgb_mode: map_cgb_support(resolution.capabilities.cgb),
        sgb_enhanced: resolution.capabilities.sgb,
        mapper_label: mapper_label(resolution.profile.mapper),
        rom_bytes: resolution.profile.rom_bytes,
        ram_bytes: resolution.profile.ram_bytes,
        battery: resolution.profile.battery,
        has_rtc: resolution.capabilities.rtc.is_some(),
        has_rumble: resolution.capabilities.peripherals.rumble,
        preferred_model: map_preferred_model(resolution.profile.preferred_model),
        library_label_color: resolution.label == LibraryLabel::GameBoyColor,
        bad_header_checksum: resolution.diagnostics.bad_header_checksum,
        nonstandard_cgb: resolution.diagnostics.nonstandard_cgb,
        board: resolution.profile,
    }
}

const fn map_cgb_support(cgb: CgbSupport) -> GbCgbMode {
    match cgb {
        CgbSupport::DmgOnly => GbCgbMode::DmgOnly,
        CgbSupport::Dual => GbCgbMode::Dual,
        CgbSupport::CgbOnly => GbCgbMode::CgbOnly,
        CgbSupport::NonStandardBit7(raw) => GbCgbMode::NonStandard(raw),
    }
}

const fn map_preferred_model(model: PreferredModel) -> GbPreferredModel {
    match model {
        PreferredModel::Dmg => GbPreferredModel::Dmg,
        PreferredModel::Sgb => GbPreferredModel::Sgb,
        PreferredModel::Cgb => GbPreferredModel::Cgb,
        PreferredModel::CgbDual => GbPreferredModel::CgbDual,
    }
}

/// Resolve the physical silicon profile for a launch (ADR-0025 §§1, 7).
///
/// Precedence:
/// 1. Explicit `gb.model` override (`dmg`, `mgb`, `sgb`, `sgb2`, `cgb`, `agb`, `dmg0`, `cgb0`).
/// 2. Automatic: CGB-only and dual-mode cartridges -> CGB-E; DMG-only and
///    SGB-enhanced monochrome cartridges -> CGB-E when `prefer_cgb` is true,
///    else DMG-B (`SGB Enhanced` is metadata only, never an automatic launch).
#[must_use]
pub fn resolve_profile(
    summary: &GbCartridgeSummary,
    model_choice: Option<&str>,
    prefer_cgb: bool,
) -> GbProfile {
    match model_choice {
        Some("dmg") => GbProfile::DEFAULT_DMG,
        Some("dmg0") => GbProfile::Dmg0,
        Some("mgb") => GbProfile::Mgb,
        Some("sgb") => GbProfile::Sgb,
        Some("sgb2") => GbProfile::Sgb2,
        Some("cgb") => GbProfile::DEFAULT_CGB,
        Some("cgb0") => GbProfile::Cgb0,
        Some("agb") => GbProfile::Agb,
        _ => match summary.preferred_model {
            GbPreferredModel::Cgb | GbPreferredModel::CgbDual => GbProfile::DEFAULT_CGB,
            GbPreferredModel::Dmg | GbPreferredModel::Sgb => {
                if prefer_cgb {
                    GbProfile::DEFAULT_CGB
                } else {
                    GbProfile::DEFAULT_DMG
                }
            }
        },
    }
}

/// Verified dual-firmware bundle required to run a Game Boy cartridge on
/// Super Game Boy (SGB1 or SGB2) in LLE via the SNES ICD2 device.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedSgbFirmware {
    pub model: SgbModel,
    pub program: firmware_snes::SgbProgramBios,
    pub boot_rom: ResolvedBoot,
}

/// Structured firmware failure reporting both SGB components independently so
/// the caller sees every missing or invalid file in one refusal.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SgbFirmwareResolutionError {
    pub model: SgbModel,
    pub program: Option<firmware_snes::SgbProgramBiosError>,
    pub boot_rom: Option<GbFirmwareError>,
}

impl fmt::Display for SgbFirmwareResolutionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut wrote = false;
        if let Some(error) = &self.program {
            write!(f, "{error}")?;
            wrote = true;
        }
        if let Some(error) = &self.boot_rom {
            if wrote {
                write!(f, " ")?;
            }
            write!(f, "{error}")?;
        }
        Ok(())
    }
}

impl std::error::Error for SgbFirmwareResolutionError {}

/// Resolve and strictly verify both firmware components required for LLE Super
/// Game Boy (`Sgb1` or `Sgb2`): the SNES-side SGB program BIOS and the
/// official 256-byte Game Boy SGB boot ROM.
///
/// Always enforces [`BootMode::Official`] for the Game Boy boot ROM (ignoring
/// open/fast boot preferences — no HLE fallback exists).
///
/// # Errors
/// Returns [`SgbFirmwareResolutionError`] naming every missing or invalid
/// component.
#[expect(
    clippy::result_large_err,
    reason = "Cold firmware-resolution error path."
)]
pub fn resolve_sgb_firmware(
    model: SgbModel,
    explicit_program: Option<&Path>,
    explicit_gb_boot: Option<&Path>,
    folder: &Path,
) -> Result<ResolvedSgbFirmware, SgbFirmwareResolutionError> {
    let (scanned, scan_err) = if folder.as_os_str().is_empty() {
        (top_content::firmware::Folder::default(), None)
    } else {
        let program = match model {
            SgbModel::Sgb1 => top_content::firmware::Slot::SgbBios,
            SgbModel::Sgb2 => top_content::firmware::Slot::Sgb2Bios,
        };
        match top_content::firmware::Folder::scan_for(folder, &[program]) {
            Ok(found) => (found, None),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                (top_content::firmware::Folder::default(), None)
            }
            Err(error) => (
                top_content::firmware::Folder::default(),
                Some(error.to_string()),
            ),
        }
    };
    let program = if explicit_program.is_none()
        && let Some(message) = scan_err
    {
        Err(firmware_snes::SgbProgramBiosError::Unreadable {
            path: folder.to_path_buf(),
            message,
        })
    } else {
        firmware_snes::resolve_sgb_program_bios(model, &scanned, explicit_program)
    };
    let profile = match model {
        SgbModel::Sgb1 => GbProfile::Sgb,
        SgbModel::Sgb2 => GbProfile::Sgb2,
    };
    let boot_rom = resolve_firmware(profile, BootMode::Official, explicit_gb_boot, folder);
    match (program, boot_rom) {
        (Ok(program), Ok(boot_rom)) => Ok(ResolvedSgbFirmware {
            model,
            program,
            boot_rom,
        }),
        (program, boot_rom) => Err(SgbFirmwareResolutionError {
            model,
            program: program.err(),
            boot_rom: boot_rom.err(),
        }),
    }
}

/// Parse a custom 4-shade palette string (`#RRGGBB,#RRGGBB,#RRGGBB,#RRGGBB`).
#[must_use]
pub fn parse_custom_palette(text: &str) -> Option<[[u8; 3]; 4]> {
    let mut out = [[0u8; 3]; 4];
    let mut parts = text.split(',').map(str::trim);
    for slot in &mut out {
        let hex = parts.next()?.strip_prefix('#').unwrap_or("");
        if hex.len() != 6 {
            return None;
        }
        slot[0] = u8::from_str_radix(&hex[0..2], 16).ok()?;
        slot[1] = u8::from_str_radix(&hex[2..4], 16).ok()?;
        slot[2] = u8::from_str_radix(&hex[4..6], 16).ok()?;
    }
    if parts.next().is_some() {
        return None;
    }
    Some(out)
}

/// Resolve a stored `gb.palette` key (and optional custom palette string) into a
/// concrete [`GbPalette`] for `profile`.
#[must_use]
pub fn resolve_palette(
    profile: GbProfile,
    choice: Option<&str>,
    custom: Option<&str>,
) -> GbPalette {
    match choice {
        Some("green") => GbPalette::Green,
        Some("pocket") => GbPalette::PocketGrey,
        Some("amber") => GbPalette::Custom(AMBER_PALETTE),
        Some("classic") => GbPalette::Custom(CLASSIC_OLIVE_PALETTE),
        Some("custom") => GbPalette::Custom(
            custom
                .and_then(parse_custom_palette)
                .unwrap_or(DEFAULT_CUSTOM_PALETTE),
        ),
        _ => {
            if profile.is_mgb() {
                GbPalette::PocketGrey
            } else {
                GbPalette::Green
            }
        }
    }
}

/// Resolve a stored `gb.lcd.correction` value.
#[must_use]
pub fn resolve_correction(choice: Option<&str>) -> GbLcdCorrection {
    match choice {
        Some("cgb") => GbLcdCorrection::Cgb,
        Some("agb") => GbLcdCorrection::Agb,
        _ => GbLcdCorrection::Off,
    }
}

/// Resolve a stored `gb.lcd.blend` value to its Q8 integer blending weight.
#[must_use]
pub fn resolve_blend(choice: Option<&str>) -> u8 {
    match choice {
        Some("quarter") => 64,
        Some("half") => 128,
        Some("three_quarters") => 192,
        _ => 0,
    }
}

fn read_firmware_bytes(path: &Path) -> io::Result<(Vec<u8>, u64)> {
    // Cap reads well above COLOR_BIOS_LEN while returning the true file length for diagnostics.
    images::read(path, firmware::COLOR_BIOS_LEN as u64 * 8)
}

/// Scan `folder` for catalogued Game Boy boot ROM images matching `role`,
/// returning `(official, open)` paths in [`images::visit`] order. Cloud-only files
/// are read only if the others have no image of the class `wanted`.
#[must_use]
pub fn scan_role_in_folder(
    folder: &Path,
    role: firmware::Role,
    wanted: firmware::Class,
) -> (Option<PathBuf>, Option<PathBuf>) {
    let find = || {
        let mut official = None;
        let mut open = None;
        for (entry, path) in firmware::scan(folder) {
            if entry.role == role {
                match entry.class {
                    firmware::Class::Official if official.is_none() => official = Some(path),
                    firmware::Class::Open if open.is_none() => open = Some(path),
                    _ => {}
                }
            }
        }
        (official, open)
    };
    local_first(find, |(official, open)| match wanted {
        firmware::Class::Official => official.is_some(),
        firmware::Class::Open => open.is_some(),
    })
}

fn make_firmware_error(role: firmware::Role, kind: GbFirmwareErrorKind) -> GbFirmwareError {
    GbFirmwareError {
        role,
        kind,
        expected_official_sha1: official_sha1(role),
        has_open_fallback: firmware::open_entry(role).is_some(),
    }
}

fn map_diagnostic_error(role: firmware::Role, diagnostic: firmware::Diagnostic) -> GbFirmwareError {
    let kind = match diagnostic.cause {
        firmware::Cause::Missing => GbFirmwareErrorKind::MissingOfficial,
        firmware::Cause::WrongLength { expected, found } => {
            GbFirmwareErrorKind::WrongLength { expected, found }
        }
        firmware::Cause::Unknown(sha1) => GbFirmwareErrorKind::UnknownDigest { sha1 },
        firmware::Cause::WrongRole(entry) => GbFirmwareErrorKind::WrongRole { found: entry.role },
    };
    make_firmware_error(role, kind)
}

fn load_verified_file(
    role: firmware::Role,
    path: &Path,
    require_official: bool,
) -> Result<ResolvedBoot, GbFirmwareError> {
    let (bytes, file_len) = read_firmware_bytes(path).map_err(|error| {
        make_firmware_error(
            role,
            GbFirmwareErrorKind::Unreadable {
                path: path.to_path_buf(),
                message: error.to_string(),
            },
        )
    })?;
    if u64::try_from(bytes.len()).is_ok_and(|read_len| file_len > read_len) {
        return Err(make_firmware_error(
            role,
            GbFirmwareErrorKind::WrongLength {
                expected: role.expected_len(),
                found: usize::try_from(file_len).unwrap_or(usize::MAX),
            },
        ));
    }
    let entry = firmware::resolve(role, Some(&bytes))
        .map_err(|diagnostic| map_diagnostic_error(role, diagnostic))?;
    if require_official && entry.class != firmware::Class::Official {
        return Err(make_firmware_error(
            role,
            GbFirmwareErrorKind::OpenWhenOfficialRequired {
                sha1: entry.sha1.to_owned(),
            },
        ));
    }
    let (source, class) = match entry.class {
        firmware::Class::Official => (
            BootSource::Official(bytes.into_boxed_slice()),
            BootClass::Official,
        ),
        firmware::Class::Open => (BootSource::Open(bytes.into_boxed_slice()), BootClass::Open),
    };
    Ok(ResolvedBoot {
        role,
        source,
        class,
        sha1: Some(entry.sha1),
        path: Some(path.to_path_buf()),
    })
}

/// Resolve the boot ROM image or open handover for `profile`.
///
/// - [`BootMode::Fast`]: skips boot ROM execution (`DeterministicHandover`).
/// - [`BootMode::Open`]: uses a verified open boot ROM from `explicit` or `folder`
///   if present, otherwise falls back to `DeterministicHandover`.
/// - [`BootMode::Auto`]: uses `explicit` if set (failing loudly if invalid), else
///   prefers a verified official image in `folder`, else a verified open image in
///   `folder`, else `DeterministicHandover` so no boot ROM dump is required to play.
/// - [`BootMode::Official`]: requires a verified official image for `role` and
///   returns a typed [`GbFirmwareError`] naming the missing/invalid role if absent.
///
/// # Errors
/// Returns a typed [`GbFirmwareError`] when an explicit file is invalid or when
/// `Official` mode is selected without a verified official dump for `profile`.
pub fn resolve_firmware(
    profile: GbProfile,
    mode: BootMode,
    explicit: Option<&Path>,
    folder: &Path,
) -> Result<ResolvedBoot, GbFirmwareError> {
    let role = profile_role(profile);
    let handover = || ResolvedBoot {
        role,
        source: BootSource::DeterministicHandover,
        class: BootClass::DeterministicHandover,
        sha1: None,
        path: None,
    };
    match mode {
        BootMode::Fast => Ok(handover()),
        BootMode::Open => {
            if let Some(path) = explicit
                && let Ok(resolved) = load_verified_file(role, path, false)
                && resolved.class == BootClass::Open
            {
                return Ok(resolved);
            }
            let (_, open) = scan_role_in_folder(folder, role, firmware::Class::Open);
            if let Some(path) = open
                && let Ok(resolved) = load_verified_file(role, &path, false)
            {
                return Ok(resolved);
            }
            Ok(handover())
        }
        BootMode::Auto => {
            if let Some(path) = explicit {
                return load_verified_file(role, path, false);
            }
            let (official, open) = scan_role_in_folder(folder, role, firmware::Class::Official);
            if let Some(path) = official {
                return load_verified_file(role, &path, true);
            }
            if let Some(path) = open {
                return load_verified_file(role, &path, false);
            }
            Ok(handover())
        }
        BootMode::Official => {
            if let Some(path) = explicit {
                return load_verified_file(role, path, true);
            }
            let (official, _) = scan_role_in_folder(folder, role, firmware::Class::Official);
            match official {
                Some(path) => load_verified_file(role, &path, true),
                None => Err(make_firmware_error(
                    role,
                    GbFirmwareErrorKind::MissingOfficial,
                )),
            }
        }
    }
}

/// Complete option schema for Game Boy and Game Boy Color settings tabs.
#[must_use]
#[allow(clippy::too_many_lines)] // Declarative schema matching option_text keys.
pub fn gb_option_schema() -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let val = |key: &str, label: &str| OptionValue {
        key: key.into(),
        label: label.into(),
    };
    let categories = vec![
        OptionCategory {
            key: "general".into(),
            label: "General".into(),
            description: String::new(),
        },
        OptionCategory {
            key: "video".into(),
            label: "Video".into(),
            description: String::new(),
        },
    ];
    let rows = vec![
        OptionDef {
            key: GB_MODEL_KEY.into(),
            label: "Hardware model".into(),
            description: "Auto runs Game Boy Color and dual-mode games on CGB and monochrome games on DMG.".into(),
            category: Some("general".into()),
            values: vec![
                val("auto", "Auto"),
                val("dmg", "Game Boy (DMG-B)"),
                val("mgb", "Game Boy Pocket (MGB)"),
                val("sgb", "Super Game Boy (SGB)"),
                val("sgb2", "Super Game Boy 2 (SGB2)"),
                val("cgb", "Game Boy Color (CGB-E)"),
                val("agb", "Game Boy Advance (AGB)"),
                val("dmg0", "Game Boy (DMG-0, early)"),
                val("cgb0", "Game Boy Color (CGB-0, early)"),
            ],
            default: "auto".into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        },
        OptionDef {
            key: GB_ON_GBA_KEY.into(),
            label: "Run as on a GBA".into(),
            description: "Play on a Game Boy Advance, whatever the hardware model. L or R switches between a centred and a stretched picture, and colours follow the GBA screen model.".into(),
            category: Some("general".into()),
            values: vec![val("off", "Off"), val("on", "On")],
            default: "off".into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        },
        OptionDef {
            key: GB_PREFER_CGB_KEY.into(),
            label: "Prefer Game Boy Color".into(),
            description: "When Hardware model is Auto, run monochrome Game Boy games on Game Boy Color with DMG colourisation.".into(),
            category: Some("general".into()),
            values: vec![val("off", "Off"), val("on", "On")],
            default: "off".into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        },
        OptionDef {
            key: GB_BOOT_MODE_KEY.into(),
            label: "Boot ROM".into(),
            description: "Auto uses a verified official boot ROM if installed, otherwise plays with the open boot ROM or handover.".into(),
            category: Some("general".into()),
            values: vec![
                val("auto", "Auto (official if installed, else open)"),
                val("official", "Official boot ROM required"),
                val("open", "Open boot ROM"),
                val("fast", "Fast boot (skip splash)"),
            ],
            default: "auto".into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        },
        OptionDef {
            key: GB_POWER_ON_RANDOM_KEY.into(),
            label: "Power-on randomisation".into(),
            description: "Developer option: use a fresh random seed for uninitialised RAM on each cold boot instead of the deterministic default.".into(),
            category: Some("general".into()),
            values: vec![val("off", "Off"), val("on", "On")],
            default: "off".into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        },
        clock_start_option(GB_RTC_KEY, Family::GameBoy),
        OptionDef {
            key: GB_RUN_AHEAD_KEY.into(),
            label: "Run-ahead".into(),
            description: "Reduce input latency by speculatively advancing one or two frames. Disabled in Hardcore mode.".into(),
            category: Some("general".into()),
            values: vec![val("0", "Off"), val("1", "One frame"), val("2", "Two frames")],
            default: "0".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::InformedPresentation),
        },
        OptionDef {
            key: GB_PALETTE_KEY.into(),
            label: "DMG palette".into(),
            description: "Colour palette used for monochrome Game Boy shade output.".into(),
            category: Some("video".into()),
            values: vec![
                val("auto", "Auto (by console)"),
                val("green", "Classic DMG green"),
                val("pocket", "Pocket grey"),
                val("amber", "Warm amber"),
                val("classic", "Classic olive"),
                val("custom", "User palette"),
            ],
            default: "auto".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::FinalPresentation),
        },
        OptionDef {
            key: GB_CORRECTION_KEY.into(),
            label: "LCD colour correction".into(),
            description: "Integer colour matrix matching reflective Game Boy Color or Game Boy Advance screens.".into(),
            category: Some("video".into()),
            values: vec![
                val("off", "Off"),
                val("cgb", "Game Boy Color"),
                val("agb", "Game Boy Advance"),
            ],
            default: "off".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::FinalPresentation),
        },
        OptionDef {
            key: GB_BLEND_KEY.into(),
            label: "Frame blending".into(),
            description: "Integer fixed-point LCD frame blending to smooth flicker effects without host floats.".into(),
            category: Some("video".into()),
            values: vec![
                val("off", "Off"),
                val("quarter", "25%"),
                val("half", "50%"),
                val("three_quarters", "75%"),
            ],
            default: "off".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::FinalPresentation),
        },
    ];
    (categories, rows)
}

/// Parameters required to power on a [`GbDesktop`] session on the core thread.
#[derive(Clone, Debug)]
pub struct GbLaunchParams {
    pub profile: GbProfile,
    pub seed: u64,
    pub boot: BootSource,
    pub board: BoardProfile,
    pub presentation: GbPresentation,
    pub custom_palette: [[u8; 3]; 4],
    pub palette_auto: bool,
    pub run_ahead: u8,
}

/// The start of a fixed clock, and of a program without a host clock.
pub const FIXED_CLOCK: ClockChoice = ClockChoice::Fixed(CivilTime::Y2000);

/// Desktop Game Boy runtime wrapper owning [`GbSession`], custom user palette
/// presentation overrides, host RTC epoch updates, and movie helpers.
pub struct GbDesktop {
    session: GbSession,
    presentation: GbPresentation,
    custom_palette: [[u8; 3]; 4],
    palette_auto: bool,
    last_import: Option<DurableImport>,
}

impl GbDesktop {
    /// Power on a Game Boy session from validated launch parameters and an
    /// optional existing battery save image read by the runtime. `clock` says
    /// where the clock of the cartridge starts.
    ///
    /// # Errors
    /// Returns [`GbLaunchError::PowerOn`] or [`GbLaunchError::SaveImport`] if
    /// the core or save codec rejects the launch.
    pub fn open(
        params: GbLaunchParams,
        mut rom: Vec<u8>,
        initial_save: Option<&[u8]>,
        clock: ClockChoice,
    ) -> Result<Self, GbLaunchError> {
        rom.truncate(params.board.rom_bytes);
        let config = GbConfig {
            profile: params.profile,
            seed: params.seed,
            boot: params.boot,
        };
        let boot_firmware = GbSession::boot_firmware_of(&config.boot);
        let system = System::gb_power_on_resolved(
            config,
            params.board,
            rom.into_boxed_slice(),
            None,
            NonZeroU64::MIN,
        )
        .map_err(|error| GbLaunchError::PowerOn(error.to_string()))?;
        let mut session = GbSession::from_system(system);
        session.record_boot_firmware(boot_firmware);
        let last_import = match initial_save {
            Some(bytes) => session.import_save(bytes, clock).map(Some),
            None => session.start_clock(clock).map(|()| None),
        }
        .map_err(|error| GbLaunchError::SaveImport(format!("{error:?}")))?;
        session.set_save_epoch(now_unix_seconds());
        Ok(Self::present(
            session,
            params.presentation,
            params.custom_palette,
            params.palette_auto,
            params.run_ahead,
            last_import,
        ))
    }

    /// Power on the machine of `movie`. Its battery and its clock come from
    /// the movie; `params` gives the boot ROM image and the picture.
    ///
    /// # Errors
    /// Refuses what [`from_movie`] refuses.
    pub fn replay(
        movie: &BenchMovie,
        params: &GbLaunchParams,
        rom: &[u8],
    ) -> Result<Self, ReplayLaunchError> {
        let boot: &[u8] = match &params.boot {
            BootSource::Official(bytes) | BootSource::Open(bytes) | BootSource::TestStub(bytes) => {
                bytes
            }
            BootSource::DeterministicHandover => &[],
        };
        let media = GbMedia {
            cartridge: rom,
            boot,
        };
        Ok(Self::present(
            from_movie(movie, media)?,
            params.presentation,
            params.custom_palette,
            params.palette_auto,
            params.run_ahead,
            None,
        ))
    }

    /// The options that do not bind a movie.
    fn present(
        mut session: GbSession,
        presentation: GbPresentation,
        custom_palette: [[u8; 3]; 4],
        palette_auto: bool,
        run_ahead: u8,
        last_import: Option<DurableImport>,
    ) -> Self {
        let _ = session.set_presentation(presentation);
        if run_ahead > 0 {
            let _ = session.set_run_ahead(run_ahead.min(2));
        }
        Self {
            session,
            presentation,
            custom_palette,
            palette_auto,
            last_import,
        }
    }

    /// Borrow the underlying [`GbSession`].
    #[must_use]
    pub const fn session(&self) -> &GbSession {
        &self.session
    }

    /// Mutably borrow the underlying [`GbSession`].
    #[must_use]
    pub fn session_mut(&mut self) -> &mut GbSession {
        &mut self.session
    }

    /// Save import report from power-on, if a save file was present.
    #[must_use]
    pub const fn last_import(&self) -> Option<DurableImport> {
        self.last_import
    }

    /// Current live presentation settings.
    #[must_use]
    pub const fn presentation(&self) -> GbPresentation {
        let mut presentation = self.presentation;
        presentation.screen = self.session.presentation().screen;
        presentation
    }

    fn apply_live_option(&mut self, key: &str, value: &str) -> Result<(), EventError> {
        let profile = self.session.system().gb_profile();
        // `L`/`R` switch the GBA view inside the session; keep that choice.
        self.presentation.screen = self.session.presentation().screen;
        match key {
            GB_PALETTE_KEY => {
                self.palette_auto = value == "auto";
                self.presentation.palette = match value {
                    "custom" => GbPalette::Custom(self.custom_palette),
                    other => resolve_palette(profile, Some(other), None),
                };
                self.session.set_presentation(self.presentation)
            }
            GB_CUSTOM_PALETTE_KEY => {
                let parsed = parse_custom_palette(value).ok_or(EventError::Unsupported)?;
                self.custom_palette = parsed;
                if matches!(self.presentation.palette, GbPalette::Custom(_)) && !self.palette_auto {
                    self.presentation.palette = GbPalette::Custom(parsed);
                    self.session.set_presentation(self.presentation)?;
                }
                Ok(())
            }
            GB_CORRECTION_KEY => {
                self.presentation.correction = resolve_correction(Some(value));
                self.session.set_presentation(self.presentation)
            }
            GB_BLEND_KEY => {
                self.presentation.blend = resolve_blend(Some(value));
                self.session.set_presentation(self.presentation)
            }
            GB_RUN_AHEAD_KEY => {
                let depth = value.parse::<u8>().map_err(|_| EventError::Unsupported)?;
                self.session.set_run_ahead(depth)
            }
            _ => Err(EventError::Unsupported),
        }
    }
}

pub(crate) fn now_unix_seconds() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|elapsed| elapsed.as_secs())
}

impl CoreSession for GbDesktop {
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
            if let Some(at) = event.at
                && at != self.session.cut()
            {
                return Err(EventError::Unsupported);
            }
            return self.apply_live_option(key, value);
        }
        self.session.push_event(event)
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

    fn integrity(&self) -> IntegrityReport {
        self.session.integrity()
    }

    fn take_guest_diagnostics(&mut self) -> Vec<top_host_api::guest::GuestDiagnostic> {
        self.session.take_guest_diagnostics()
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        if !self.session.debugger_attached() && self.session.attach_debugger().is_ok() {
            // The desktop workspace edits and freezes memory at the player's
            // request, like the debuggers of the other systems.
            let _ = self.session.set_mutation_allowed(true);
            let _ = self.session.set_freeze_allowed(true);
        }
        self.session.probe()
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        self.session.layers()
    }
}

/// The options have their own keys here, as in [`CoreSession::push_event`].
impl VerifyGate for GbDesktop {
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

impl RuntimeRewind for GbDesktop {
    fn integrity_mode(&self) -> bool {
        self.session.integrity_mode()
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

impl RuntimeSession for GbDesktop {
    fn clock_readings(&self) -> Vec<ClockReading> {
        self.session.clock_reading().into_iter().collect()
    }

    fn diagnostic_epoch(&self) -> Option<u32> {
        Some(self.session.behaviour_epoch())
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        self.session.state_hash()
    }

    fn replay_law(&mut self) -> Option<ReplayLaw> {
        Some(replay_law(&self.session))
    }

    fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
        Some(vec![console(&self.session)?])
    }

    fn verify_gate(&mut self) -> Option<&mut dyn VerifyGate> {
        Some(self)
    }

    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn cut(&self) -> Time {
        self.session.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        GbSession::ticks_per_second()
    }

    fn slot_ready(&self) -> bool {
        self.session.system().gb_video_start().is_complete()
    }

    fn fixed_vsync_field(&self) -> Option<FixedVsyncField> {
        Some(FixedVsyncField {
            ticks: 280_896,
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
        self.session.digests()
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        if self.session.set_patches(patches).is_ok() {
            top_cheats::Support::FULL
        } else {
            top_cheats::Support::NONE
        }
    }

    fn port_one_device(&self) -> Option<u32> {
        Some(1)
    }

    fn active_lines(&self) -> Option<u32> {
        Some(match self.session.presentation().screen {
            GbScreen::Native => 144,
            GbScreen::Centred | GbScreen::Stretched => 160,
        })
    }

    fn save_ram_write(&mut self) -> Option<(u64, Vec<u8>)> {
        self.session.set_save_epoch(now_unix_seconds());
        let write = self.session.take_save_write()?;
        Some((write.id(), write.into_bytes()))
    }

    fn save_clock_at(&mut self, _seat: top_session::GgSeat) {
        self.session.set_save_epoch(now_unix_seconds());
        self.session.save_clock();
    }

    fn take_save_notice(&mut self) -> Option<top_host_api::Effect> {
        self.session.take_save_notice()
    }

    fn acknowledge_save_ram(&mut self, id: u64, ack: WriteAck) {
        self.session.acknowledge_save(id, ack);
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.session.set_integrity_mode(enabled);
        Ok(())
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (self.session.integrity_mode(), false)
    }
}

/// Compute the deterministic save filename for a resolved Game Boy cartridge
/// and silicon profile, matching [`GbSession::save_filename`].
#[must_use]
pub fn save_filename(rom: &[u8], board: &BoardProfile, profile: GbProfile) -> Option<String> {
    use std::fmt::Write as _;
    if !board.battery {
        return None;
    }
    let body = &rom[..rom.len().min(board.rom_bytes)];
    let digest = top_core::cartridge::gb::resolve(
        Image::Full(body),
        Options {
            assume_gb: true,
            ..Options::default()
        },
    )
    .ok()
    .and_then(|res| res.digests)?;
    let mut stem = String::with_capacity(80);
    for byte in digest.sha256 {
        let _ = write!(stem, "{byte:02x}");
    }
    let profile_id = profile as u8;
    let mapper_id = board.mapper as u8;
    let ram = board.ram_bytes;
    let _ = write!(stem, "-{profile_id:02x}-{mapper_id:02x}-{ram:x}.sav");
    Some(stem)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;
    use top_host_api::{AudioSink, EffectSink, ExecutionPhase, PcmBatch, VideoOut};

    struct Discard;
    impl AudioSink for Discard {
        fn push(&mut self, _: PcmBatch<'_>) {}
    }
    impl EffectSink for Discard {
        fn stage(&mut self, _: top_host_api::Effect) {}
    }

    pub(crate) fn synthetic_rom(
        title: &str,
        cgb_flag: u8,
        sgb_enhanced: bool,
        cart_type: u8,
        ram: u8,
    ) -> Vec<u8> {
        // Valid Nintendo logo so header recognition succeeds without assume_gb.
        const LOGO: [u8; 48] = [
            0xce, 0xed, 0x66, 0x66, 0xcc, 0x0d, 0x00, 0x0b, 0x03, 0x73, 0x00, 0x83, 0x00, 0x0c,
            0x00, 0x0d, 0x00, 0x08, 0x11, 0x1f, 0x88, 0x89, 0x00, 0x0e, 0xdc, 0xcc, 0x6e, 0xe6,
            0xdd, 0xdd, 0xd9, 0x99, 0xbb, 0xbb, 0x67, 0x63, 0x6e, 0x0e, 0xec, 0xcc, 0xdd, 0xdc,
            0x99, 0x9f, 0xbb, 0xb9, 0x33, 0x3e,
        ];
        let mut rom = vec![0u8; 0x8000];
        rom[0x100..0x102].copy_from_slice(&[0x18, 0xfe]); // JR -2
        rom[0x104..0x134].copy_from_slice(&LOGO);
        let bytes = title.as_bytes();
        let len = bytes.len().min(11);
        rom[0x134..0x134 + len].copy_from_slice(&bytes[..len]);
        rom[0x143] = cgb_flag;
        if sgb_enhanced {
            rom[0x146] = 0x03;
            rom[0x14b] = 0x33;
        }
        rom[0x147] = cart_type;
        rom[0x149] = ram;
        let mut sum = 0u8;
        for &b in &rom[0x134..0x14d] {
            sum = sum.wrapping_sub(b).wrapping_sub(1);
        }
        rom[0x14d] = sum;
        rom
    }

    #[test]
    fn model_selection_respects_cgb_dual_dmg_prefer_cgb_and_override() {
        let dmg = inspect_cartridge(
            &synthetic_rom("DMGONLY", 0x00, false, 0x00, 0x00),
            Some("gb"),
            false,
        )
        .unwrap();
        let dual = inspect_cartridge(
            &synthetic_rom("DUAL", 0x80, true, 0x00, 0x00),
            Some("gbc"),
            false,
        )
        .unwrap();
        let cgb = inspect_cartridge(
            &synthetic_rom("CGBONLY", 0xc0, false, 0x00, 0x00),
            Some("gbc"),
            false,
        )
        .unwrap();

        assert!(!dmg.library_label_color);
        assert!(dual.library_label_color);
        assert!(dual.sgb_enhanced);
        assert!(cgb.library_label_color);

        assert_eq!(resolve_profile(&dmg, None, false), GbProfile::DEFAULT_DMG);
        assert_eq!(resolve_profile(&dmg, None, true), GbProfile::DEFAULT_CGB);
        assert_eq!(resolve_profile(&dual, None, false), GbProfile::DEFAULT_CGB);
        assert_eq!(resolve_profile(&cgb, None, false), GbProfile::DEFAULT_CGB);
        assert_eq!(resolve_profile(&dmg, Some("mgb"), true), GbProfile::Mgb);
        assert_eq!(resolve_profile(&cgb, Some("agb"), false), GbProfile::Agb);

        // SGB Enhanced metadata never triggers SGB automatically; explicit choice does.
        let sgb_mono = inspect_cartridge(
            &synthetic_rom("SGBMONO", 0x00, true, 0x00, 0x00),
            Some("gb"),
            false,
        )
        .unwrap();
        assert!(sgb_mono.sgb_enhanced);
        assert_eq!(
            resolve_profile(&sgb_mono, None, false),
            GbProfile::DEFAULT_DMG
        );
        assert_eq!(
            resolve_profile(&sgb_mono, Some("auto"), false),
            GbProfile::DEFAULT_DMG
        );
        assert_eq!(
            resolve_profile(&sgb_mono, Some("auto"), true),
            GbProfile::DEFAULT_CGB
        );
        assert_eq!(
            resolve_profile(&sgb_mono, Some("sgb"), false),
            GbProfile::Sgb
        );
        assert_eq!(
            resolve_profile(&sgb_mono, Some("sgb2"), false),
            GbProfile::Sgb2
        );
    }

    #[test]
    fn sgb_firmware_resolution_reports_both_components_independently() {
        let dir = tempfile::tempdir().unwrap();
        let both = resolve_sgb_firmware(SgbModel::Sgb1, None, None, dir.path()).unwrap_err();
        assert_eq!(both.model, SgbModel::Sgb1);
        assert_eq!(
            both.program,
            Some(firmware_snes::SgbProgramBiosError::Missing {
                model: SgbModel::Sgb1
            })
        );
        assert_eq!(
            both.boot_rom.as_ref().map(|e| (e.role, e.kind.clone())),
            Some((firmware::Role::Sgb, GbFirmwareErrorKind::MissingOfficial))
        );
        let msg = both.to_string();
        assert!(msg.contains("snes-sgb-bios"), "{msg}");
        assert!(msg.contains("gb-sgb"), "{msg}");

        let bad_prog = dir.path().join("bad-sgb2.sfc");
        fs::write(&bad_prog, vec![0u8; 4096]).unwrap();
        let bad_boot = dir.path().join("bad-boot.rom");
        fs::write(&bad_boot, vec![0u8; 128]).unwrap();
        let err =
            resolve_sgb_firmware(SgbModel::Sgb2, Some(&bad_prog), Some(&bad_boot), dir.path())
                .unwrap_err();
        assert!(matches!(
            err.program,
            Some(firmware_snes::SgbProgramBiosError::WrongSize {
                model: SgbModel::Sgb2,
                found: 4096,
                ..
            })
        ));
        assert!(matches!(
            err.boot_rom.as_ref().map(|e| (&e.role, &e.kind)),
            Some((
                firmware::Role::Sgb2,
                GbFirmwareErrorKind::WrongLength {
                    expected: 256,
                    found: 128
                }
            ))
        ));
    }

    #[test]
    fn firmware_resolution_plays_without_dumps_and_reports_typed_missing_official() {
        let empty = tempfile::tempdir().unwrap();
        let auto =
            resolve_firmware(GbProfile::DEFAULT_CGB, BootMode::Auto, None, empty.path()).unwrap();
        assert_eq!(auto.class, BootClass::DeterministicHandover);
        assert_eq!(auto.role, firmware::Role::Cgb);

        let missing = resolve_firmware(
            GbProfile::DEFAULT_CGB,
            BootMode::Official,
            None,
            empty.path(),
        )
        .unwrap_err();
        assert_eq!(missing.role, firmware::Role::Cgb);
        assert_eq!(missing.kind, GbFirmwareErrorKind::MissingOfficial);
        assert!(missing.has_open_fallback);
        assert_eq!(
            missing.expected_official_sha1,
            official_sha1(firmware::Role::Cgb)
        );

        let packed_path = empty.path().join("packed-cgb.bin");
        fs::write(&packed_path, vec![0u8; 2048]).unwrap();
        let wrong_len = resolve_firmware(
            GbProfile::DEFAULT_CGB,
            BootMode::Official,
            Some(&packed_path),
            empty.path(),
        )
        .unwrap_err();
        assert_eq!(
            wrong_len.kind,
            GbFirmwareErrorKind::WrongLength {
                expected: firmware::COLOR_BIOS_LEN,
                found: 2048,
            }
        );

        let oversized_path = empty.path().join("oversized-cgb.bin");
        fs::write(&oversized_path, vec![0u8; 32_768]).unwrap();
        let oversized = resolve_firmware(
            GbProfile::DEFAULT_CGB,
            BootMode::Official,
            Some(&oversized_path),
            empty.path(),
        )
        .unwrap_err();
        assert_eq!(
            oversized.kind,
            GbFirmwareErrorKind::WrongLength {
                expected: firmware::COLOR_BIOS_LEN,
                found: 32_768,
            }
        );
    }

    #[test]
    fn custom_palette_parses_hex_shades_and_rejects_short_lists() {
        let parsed = parse_custom_palette("#e0f8d0, #88c070, #346856, #081820").unwrap();
        assert_eq!(parsed, DEFAULT_CUSTOM_PALETTE);
        assert!(parse_custom_palette("#123456,#abcdef").is_none());
    }

    #[test]
    fn from_manifest_round_trips_and_names_mismatches() {
        let rom = synthetic_rom("MANIFEST", 0x80, false, 0x03, 0x02);
        let save = vec![0x5a; 8192];
        let config = GbConfig {
            profile: GbProfile::DEFAULT_CGB,
            seed: 0x1122_3344_5566_7788,
            boot: BootSource::DeterministicHandover,
        };
        let mut session = GbSession::boot(config, rom.clone().into(), NonZeroU64::MIN).unwrap();
        session.import_save(&save, FIXED_CLOCK).unwrap();
        let row = movie::seat_manifest(&mut session, "gb", &[]).unwrap();
        assert_eq!(row.consoles[0].durable[0].bytes, save);
        assert!(row.consoles[0].firmware.is_empty());

        let media = GbMedia {
            cartridge: &rom,
            boot: &[],
        };
        let rebuilt = from_manifest(&row, media).unwrap();
        assert_eq!(rebuilt.system().gb_profile(), GbProfile::DEFAULT_CGB);
        assert_eq!(rebuilt.system().gb_seed(), 0x1122_3344_5566_7788);
        assert_eq!(rebuilt.system().gb_cart().ram_bytes(), save.as_slice());

        let mut other_rom = rom.clone();
        other_rom[0x155] ^= 1;
        let err = from_manifest(
            &row,
            GbMedia {
                cartridge: &other_rom,
                boot: &[],
            },
        )
        .err()
        .unwrap();
        assert!(matches!(
            err,
            ReplayLaunchError::Mismatch(Mismatch::Medium(role)) if role == CARTRIDGE
        ));

        let mut damaged = row;
        damaged.consoles[0].boot.clear();
        assert!(matches!(
            from_manifest(&damaged, media),
            Err(ReplayLaunchError::Unsupported)
        ));
    }

    #[test]
    fn desktop_probe_attaches_full_debugger_outside_integrity_mode() {
        let rom = synthetic_rom("DBGTEST", 0x80, false, 0x03, 0x02);
        let summary = inspect_cartridge(&rom, Some("gbc"), true).unwrap();
        let params = GbLaunchParams {
            profile: GbProfile::DEFAULT_CGB,
            seed: top_core::gb::GbConfig::cgb_handover().seed,
            boot: BootSource::DeterministicHandover,
            board: summary.board_profile(),
            presentation: GbPresentation::default(),
            custom_palette: DEFAULT_CUSTOM_PALETTE,
            palette_auto: true,
            run_ahead: 0,
        };
        let mut desktop = GbDesktop::open(params.clone(), rom.clone(), None, FIXED_CLOCK).unwrap();
        {
            let probe = desktop.probe().expect("full GB debugger probe");
            assert!(probe.gb_ppu_view().is_ok());
            assert!(probe.gb_apu_view().is_ok());
            assert_eq!(
                probe.gb_faults_view().unwrap_err(),
                top_host_api::DebugError::Unavailable
            );
            probe.set_gb_faults(true).expect("enable fault detectors");
            assert!(probe.gb_faults_view().is_ok());
            assert!(probe.pause().is_ok());
            let master = probe.cpus()[0].source;
            probe
                .step(top_host_api::StepUnit::Instruction { master })
                .expect("arm single-instruction step");
        }
        let mut audio = Discard;
        let mut effects = Discard;
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut audio,
            effects: &mut effects,
        };
        assert!(matches!(
            desktop.run_frame(
                RunControl {
                    video: true,
                    audio: true,
                    audio_never_needed: false,
                    phase: ExecutionPhase::Retained,
                },
                &mut out,
            ),
            RunOutcome::Stopped(_)
        ));

        let mut locked = GbDesktop::open(params, rom, None, FIXED_CLOCK).unwrap();
        locked.session_mut().set_integrity_mode(true);
        assert!(locked.probe().is_none());
    }
}
