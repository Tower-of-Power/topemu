// SPDX-License-Identifier: MPL-2.0
//! Atari Lynx desktop launch, firmware validation, geometry encoding,
//! presentation controls, separate save filename helpers, and movie manifest
//! recipe helpers (ADR-0027 §§6.2, 9.1, 10, 11.1–11.2; ADR-0042 §2.4).
//!
//! Manifest keys are part of the movie format once written and must stay stable:
//!
//! | Part | Content |
//! | --- | --- |
//! | `media` `cartridge` | SHA-256 and byte length of the resolved cartridge payload |
//! | `firmware` `boot` | SHA-256 and byte length (`512`) of the boot ROM when booted with one; absent for BLL direct load |
//! | `durable` `eeprom` | initial Microwire `.e2p` EEPROM bytes when supplied at boot |
//! | `durable` `nvram` | initial Bank-1 / `LNX2` persistent RAM bytes when supplied at boot |
//! | `boot` `model` | 1 byte: `0` Lynx I, `1` Lynx II |
//! | `boot` `format` | 1 byte: `0` `lnx`, `1` `lnx2`, `2` `lyx`, `3` `bll` |
//! | `boot` `stock_boot` | 1 byte: `0` synthetic, BLL, or HLE, `1` verified stock boot ROM |
//! | `boot` `hle_boot` | optional 1 byte: `1` when optional clean-room HLE boot is active |
//! | `boot` `bll_direct_load` | 1 byte: `0` strict, `1` `HACK-0029` enabled |
//! | `boot` `eeprom` | 1 byte: `0` none, otherwise `chip.lnx_code() \| org.lnx_code()` |
//! | `boot` `nvram_blank_fill` | 1 byte: `$00` legacy or `$FF` `LNX2` |
//! | `boot` `geometry` | 36 bytes: four banks of `[kind: u8, page_size: u16 BE, blocks: u16 BE, rom_offset: u32 BE]` |
//! | `boot` `seed` | 8 bytes: big-endian power-on seed (`u64`) |
//! | `boot` `bll_load` | optional 4 bytes: big-endian `load_addr: u16`, `payload_len: u16` for BLL direct load |
//! | `boot` `link_anchor` | optional 1 byte: `LynxSeat as u8` on console 0 of a fused `ComLynx` seat |

use std::{
    fmt::{self, Write as _},
    fs, io,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use sha1::{Digest, Sha1};
use sha2::Sha256;
use top_content::{
    firmware::{Folder, Slot, images},
    lynx::{
        BOOT_ROM_LEN, BOOT_ROM_SHA1, Bank, BankKind, Eeprom, Geometry, Model, ResolveOptions,
        Resolved, Rotation, resolve,
    },
};
pub use top_core::lynx::LynxModel;
use top_core::{
    cartridge::lynx::{EepromChip, EepromOrg, Format, ResolveError},
    lynx::{LynxBoot, LynxConfig},
};
use top_host_api::{EnhancementClass, OptionCategory, OptionDef, OptionValue};
pub use top_session::LynxPresentation;
use top_session::{
    LYNX_FRAME_CUT, LynxInitialSaves, LynxLaunchError, LynxLinkLaunchError, LynxLinkSeatBoot,
    LynxLinkSession, LynxManifestData, LynxSaveStore, LynxSeat, LynxSession,
    lynx_link_save_filename, lynx_seat_label,
};
use top_workbench::{
    BenchMovie, Console, DigestScheme, DurableImage, Manifest, Medium, ReplayLaw, SeatManifest,
};

use crate::movie::{self, BadManifest, Mismatch};

/// Hardware model choice (`auto`, `lynx1`, `lynx2`).
pub const LYNX_MODEL_KEY: &str = "lynx.model";
/// Display rotation override (`auto`, `none`, `cw90`, `ccw90`).
pub const LYNX_ROTATION_KEY: &str = "lynx.rotation";
/// Integer fixed-point LCD ghosting switch (`off`, `on`).
pub const LYNX_GHOSTING_KEY: &str = "lynx.lcd.ghosting";
/// Colour DAC profile (`linear`, provisional rev 1 per ADR-0027 §11.1 / U-2268).
pub const LYNX_DAC_PROFILE_KEY: &str = "lynx.lcd.dac_profile";
/// Opt-in Follow the flip (`DISPCTL.1` + D-pad reversal) (`off`, `on`).
pub const LYNX_FOLLOW_FLIP_KEY: &str = "lynx.lcd.follow_flip";
/// Lynx II LCD backlight switch (`on`, `off`).
pub const LYNX_BACKLIGHT_KEY: &str = "lynx.lcd.backlight";
/// BLL `.o` (`BS93`) direct DRAM load toggle (`HACK-0029`, refused under claims) (`on`, `off`).
pub const LYNX_BLL_DIRECT_LOAD_KEY: &str = "lynx.bll_direct_load";
/// Optional clean-room HLE boot alternative for users without `lynx-boot` (`off`, `on`).
pub const LYNX_HLE_BOOT_KEY: &str = top_session::LYNX_HLE_BOOT_KEY;
/// Per-game explicit geometry override stored after resolving `AmbiguousRawGeometry`.
pub const LYNX_GEOMETRY_KEY: &str = "lynx.geometry";

/// Verified 512-byte stock Atari Lynx boot ROM loaded from the `lynx-boot` slot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedLynxBoot {
    pub path: PathBuf,
    pub bytes: [u8; 512],
    pub sha1: String,
    pub revision: &'static str,
}

/// Typed Atari Lynx boot ROM refusal diagnostics pointing to Settings -> BIOS.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LynxFirmwareError {
    Missing,
    WrongLength { path: PathBuf, found: u64 },
    UnknownDigest { path: PathBuf, sha1: String },
    Unreadable { path: PathBuf, message: String },
}

impl fmt::Display for LynxFirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str(
                "Atari Lynx boot ROM (512 bytes) was not found. Choose it in Settings -> BIOS.",
            ),
            Self::WrongLength { path, found } => write!(
                f,
                "{} is {found} bytes; the Atari Lynx boot ROM must be {BOOT_ROM_LEN} bytes. Choose the matching image in Settings -> BIOS.",
                path.display()
            ),
            Self::UnknownDigest { path, sha1 } => write!(
                f,
                "{} (SHA-1 {sha1}) does not match a verified Atari Lynx boot ROM digest. Choose a verified image in Settings -> BIOS.",
                path.display()
            ),
            Self::Unreadable { path, message } => write!(
                f,
                "Could not read Atari Lynx boot ROM {}: {message}. Check the file in Settings -> BIOS.",
                path.display()
            ),
        }
    }
}

impl std::error::Error for LynxFirmwareError {}

/// Resolve and verify the 512-byte stock Atari Lynx boot ROM from an explicit
/// override path or the BIOS folder (`Slot::LynxBoot`).
///
/// # Errors
/// Returns [`LynxFirmwareError`] if the image is absent, unreadable, wrong
/// length, or does not match one of the verified stock SHA-1 digests.
pub fn resolve_firmware(
    explicit: Option<&Path>,
    bios_dir: &Path,
) -> Result<ResolvedLynxBoot, LynxFirmwareError> {
    if let Some(path) = explicit {
        return load_verified_boot_file(path);
    }
    let detected = Folder::scan_for(bios_dir, &[Slot::LynxBoot])
        .ok()
        .and_then(|folder| {
            folder
                .detected(Slot::LynxBoot)
                .map(|dump| dump.path.clone())
        });
    match detected {
        Some(path) => load_verified_boot_file(&path),
        None => Err(LynxFirmwareError::Missing),
    }
}

fn load_verified_boot_file(path: &Path) -> Result<ResolvedLynxBoot, LynxFirmwareError> {
    let (bytes, file_len) =
        images::read(path, BOOT_ROM_LEN * 8).map_err(|error| LynxFirmwareError::Unreadable {
            path: path.to_path_buf(),
            message: error.to_string(),
        })?;
    if file_len != BOOT_ROM_LEN || bytes.len() != usize::try_from(BOOT_ROM_LEN).unwrap_or(512) {
        return Err(LynxFirmwareError::WrongLength {
            path: path.to_path_buf(),
            found: file_len,
        });
    }
    let mut fixed = [0u8; 512];
    fixed.copy_from_slice(&bytes);
    let sha1 = hex_sha1(&fixed);
    let revision = match sha1.as_str() {
        s if s == BOOT_ROM_SHA1[0] => "Stock",
        s if s == BOOT_ROM_SHA1[1] => "Stock (alternate dump)",
        _ => {
            return Err(LynxFirmwareError::UnknownDigest {
                path: path.to_path_buf(),
                sha1,
            });
        }
    };
    // Cross-check with the core's own slot validator so host and core cannot disagree.
    LynxBoot::from_slot(Some(&fixed)).map_err(|_| LynxFirmwareError::UnknownDigest {
        path: path.to_path_buf(),
        sha1: sha1.clone(),
    })?;
    Ok(ResolvedLynxBoot {
        path: path.to_path_buf(),
        bytes: fixed,
        sha1,
        revision,
    })
}

fn hex_sha1(bytes: &[u8]) -> String {
    let digest = Sha1::digest(bytes);
    let mut out = String::with_capacity(40);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Resolved launch parameters passed from desktop staging to the core thread.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LynxLaunchParams {
    pub model: LynxModel,
    pub bll_direct_load: bool,
    pub hle_boot: bool,
    pub boot_bytes: Option<[u8; 512]>,
    pub geometry: Option<Geometry>,
    pub presentation: LynxPresentation,
}

/// Human-readable hardware model label.
#[must_use]
pub const fn model_display_name(model: LynxModel) -> &'static str {
    match model {
        LynxModel::LynxI => "Atari Lynx I",
        LynxModel::LynxII => "Atari Lynx II",
    }
}

/// Short hardware model label for status chips.
#[must_use]
pub const fn model_short_name(model: LynxModel) -> &'static str {
    match model {
        LynxModel::LynxI => "Lynx I",
        LynxModel::LynxII => "Lynx II",
    }
}

/// Resolve and boot a [`LynxSession`] from validated launch parameters and
/// optional initial `.e2p` / Bank-1 NVRAM save bytes.
///
/// # Errors
/// Returns an I/O error describing cartridge resolution, boot ROM, hardware,
/// or save-import refusals.
pub fn boot_session(
    params: &LynxLaunchParams,
    image: &[u8],
    initial: LynxInitialSaves<'_>,
) -> io::Result<LynxSession> {
    let resolved = resolve(
        image,
        ResolveOptions {
            geometry: params.geometry,
            ..ResolveOptions::default()
        },
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let boot =
        match &params.boot_bytes {
            Some(bytes) => Some(LynxBoot::from_slot(Some(bytes)).map_err(|error| {
                io::Error::new(io::ErrorKind::InvalidData, format!("{error:?}"))
            })?),
            None => None,
        };
    let config = LynxConfig {
        model: params.model,
        bll_direct_load: params.bll_direct_load,
        hle_boot: params.hle_boot,
        ..LynxConfig::default()
    };
    let mut session = LynxSession::boot(&resolved, config, boot, initial, None, NonZeroU64::MIN)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, format_launch_error(&error)))?;
    session.set_presentation(params.presentation);
    Ok(session)
}

/// Cold launch bundle for one seat of a linked `ComLynx` session (`2..=8` seats).
#[derive(Clone)]
pub struct LynxLinkSeatLaunch {
    pub image: Vec<u8>,
    pub image_sha256: [u8; 32],
    pub params: LynxLaunchParams,
}

/// Boot a linked Atari Lynx `ComLynx` session (`2..=8` seats) using each seat's
/// resolved cartridge, verified boot ROM, presentation and isolated save files.
///
/// # Errors
/// Returns topology, cartridge resolution, firmware, save I/O, or boot errors.
pub fn boot_link_session(
    seats: &[LynxLinkSeatLaunch],
    anchor: LynxSeat,
    focus: LynxSeat,
    saves_dir: &Path,
) -> io::Result<LynxLinkSession> {
    type InitialSavesList = Vec<(Option<Vec<u8>>, Option<Vec<u8>>)>;

    if !(2..=LynxSeat::ALL.len()).contains(&seats.len())
        || anchor.index() >= seats.len()
        || focus.index() >= seats.len()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "ComLynx requires between 2 and 8 seats with valid anchor and audio focus.",
        ));
    }

    let mut resolved_carts = Vec::with_capacity(seats.len());
    let mut boots = Vec::with_capacity(seats.len());
    let mut initial_saves: InitialSavesList = Vec::with_capacity(seats.len());
    for (seat, launch) in LynxSeat::ALL.into_iter().zip(seats) {
        let label = lynx_seat_label(seat);
        let cart = resolve(
            &launch.image,
            ResolveOptions {
                geometry: launch.params.geometry,
                ..ResolveOptions::default()
            },
        )
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, format!("{label}: {error}")))?;
        let boot = match &launch.params.boot_bytes {
            Some(bytes) => Some(LynxBoot::from_slot(Some(bytes)).map_err(|error| {
                io::Error::new(io::ErrorKind::InvalidData, format!("{label}: {error:?}"))
            })?),
            None => None,
        };
        let read_optional = |store| -> io::Result<Option<Vec<u8>>> {
            let path = saves_dir.join(lynx_link_save_filename(launch.image_sha256, seat, store));
            match fs::read(&path) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(io::Error::other(format!(
                    "{label}: could not read {}: {error}",
                    path.display()
                ))),
            }
        };
        let eeprom = read_optional(LynxSaveStore::Eeprom)?;
        let nvram = read_optional(LynxSaveStore::Nvram)?;
        resolved_carts.push(cart);
        boots.push(boot);
        initial_saves.push((eeprom, nvram));
    }
    let seat_boots: Vec<_> = seats
        .iter()
        .zip(&resolved_carts)
        .zip(boots)
        .zip(&initial_saves)
        .map(
            |(((launch, cart), boot), (eeprom, nvram))| LynxLinkSeatBoot {
                cart,
                image_sha256: launch.image_sha256,
                config: LynxConfig {
                    model: launch.params.model,
                    bll_direct_load: launch.params.bll_direct_load,
                    hle_boot: launch.params.hle_boot,
                    ..LynxConfig::default()
                },
                boot,
                initial: LynxInitialSaves {
                    eeprom: eeprom.as_deref(),
                    nvram: nvram.as_deref(),
                },
            },
        )
        .collect();
    let mut session =
        LynxLinkSession::boot(seat_boots, anchor, None, NonZeroU64::MIN).map_err(|error| {
            io::Error::new(io::ErrorKind::InvalidData, format_link_launch_error(&error))
        })?;
    for (seat, launch) in LynxSeat::ALL.into_iter().zip(seats) {
        let _ = session.set_presentation(seat, launch.params.presentation);
    }
    let _ = session.set_audio_focus(focus);
    Ok(session)
}

/// Names in the manifest of an Atari Lynx. They are part of the movie format.
pub const CARTRIDGE: &str = "cartridge";
pub const BOOT: &str = "boot";
pub const EEPROM: &str = "eeprom";
pub const NVRAM: &str = "nvram";
pub const MODEL: &str = "model";
pub const FORMAT: &str = "format";
pub const STOCK_BOOT: &str = "stock_boot";
pub const HLE_BOOT: &str = "hle_boot";
pub const BLL_DIRECT_LOAD: &str = "bll_direct_load";
pub const EEPROM_CODE: &str = "eeprom";
pub const NVRAM_BLANK_FILL: &str = "nvram_blank_fill";
pub const GEOMETRY: &str = "geometry";
pub const SEED: &str = "seed";
pub const BLL_LOAD: &str = "bll_load";
pub const LINK_ANCHOR: &str = "link_anchor";

/// The files the host found for one Atari Lynx console in a movie.
#[derive(Clone, Copy, Default)]
pub struct LynxMedia<'a> {
    /// The cartridge image (`.lnx`, `LNX2`, `.lyx`, or BLL `.o`).
    pub cartridge: &'a [u8],
    /// The 512-byte boot ROM image, when the movie names one under `firmware`.
    pub boot: Option<&'a [u8]>,
}

#[derive(Debug)]
pub enum ReplayLaunchError {
    /// The row does not describe a launchable Atari Lynx seat.
    Unsupported,
    /// Cartridge resolution failed against the manifest recipe.
    Cartridge(ResolveError),
    /// Standalone console launch failed.
    Launch(LynxLaunchError),
    /// Fused `ComLynx` launch failed.
    LinkLaunch(LynxLinkLaunchError),
    /// The manifest disagrees with itself.
    Manifest(BadManifest),
    /// The console was built and is not the movie's.
    Mismatch(Mismatch),
}

impl fmt::Display for ReplayLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("the movie is not of an Atari Lynx"),
            Self::Cartridge(error) => write!(f, "Atari Lynx cartridge: {error}"),
            Self::Launch(error) => f.write_str(&format_launch_error(error)),
            Self::LinkLaunch(error) => f.write_str(&format_link_launch_error(error)),
            Self::Manifest(error) => error.fmt(f),
            Self::Mismatch(mismatch) => mismatch.fmt(f),
        }
    }
}

impl std::error::Error for ReplayLaunchError {}

pub(crate) fn replay_law(session: &LynxSession) -> ReplayLaw {
    ReplayLaw {
        core: "lynx".into(),
        profile: "exact".into(),
        epoch: session.behaviour_epoch(),
        schema: session.schema_digest(),
        field_cut: LYNX_FRAME_CUT,
    }
}

pub(crate) fn link_replay_law(link: &LynxLinkSession) -> ReplayLaw {
    ReplayLaw {
        core: "lynx-link".into(),
        profile: "exact".into(),
        epoch: link.behaviour_epoch(),
        schema: link.schema_digest(),
        field_cut: LYNX_FRAME_CUT,
    }
}

pub(crate) fn console_row(data: &LynxManifestData, ports: Vec<u32>, anchor: Option<u8>) -> Console {
    let media = vec![Medium {
        role: CARTRIDGE.into(),
        scheme: DigestScheme::Sha256,
        digest: data.payload_sha256,
        size: data.payload_len,
    }];
    let firmware = data
        .boot_rom_sha256
        .map(|digest| Medium {
            role: BOOT.into(),
            scheme: DigestScheme::Sha256,
            digest,
            size: BOOT_ROM_LEN,
        })
        .into_iter()
        .collect();
    let mut durable = Vec::new();
    if let Some(bytes) = &data.initial_eeprom {
        durable.push(DurableImage {
            role: EEPROM.into(),
            sha256: Sha256::digest(bytes).into(),
            bytes: bytes.clone(),
        });
    }
    if let Some(bytes) = &data.initial_nvram {
        durable.push(DurableImage {
            role: NVRAM.into(),
            sha256: Sha256::digest(bytes).into(),
            bytes: bytes.clone(),
        });
    }
    let mut boot = vec![
        (MODEL.into(), vec![data.config.model as u8]),
        (FORMAT.into(), vec![encode_format(data.format)]),
        (STOCK_BOOT.into(), vec![u8::from(data.stock_boot)]),
        (
            BLL_DIRECT_LOAD.into(),
            vec![u8::from(data.config.bll_direct_load)],
        ),
        (EEPROM_CODE.into(), vec![encode_eeprom(data.eeprom)]),
        (NVRAM_BLANK_FILL.into(), vec![data.nvram_blank_fill]),
        (
            GEOMETRY.into(),
            encode_geometry_boot(data.geometry, data.rom_offsets),
        ),
        (SEED.into(), data.config.seed.to_be_bytes().to_vec()),
    ];
    if data.hle_boot {
        boot.push((HLE_BOOT.into(), vec![1]));
    }
    if let Some((load_addr, payload_len)) = data.bll_load {
        let mut bll = Vec::with_capacity(4);
        bll.extend_from_slice(&load_addr.to_be_bytes());
        bll.extend_from_slice(&payload_len.to_be_bytes());
        boot.push((BLL_LOAD.into(), bll));
    }
    if let Some(anchor) = anchor {
        boot.push((LINK_ANCHOR.into(), vec![anchor]));
    }
    Console {
        name: "lynx".into(),
        media,
        firmware,
        durable,
        boot,
        ports,
    }
}

pub(crate) fn link_manifest_consoles(link: &LynxLinkSession) -> Vec<Console> {
    let anchor = link.anchor() as u8;
    LynxSeat::ALL
        .into_iter()
        .take(link.seat_count())
        .enumerate()
        .filter_map(|(index, seat)| {
            let data = link.seat_manifest_data(seat)?;
            let port = u32::try_from(index).ok()?;
            Some(console_row(
                data,
                vec![port],
                (index == 0).then_some(anchor),
            ))
        })
        .collect()
}

const fn encode_format(format: Format) -> u8 {
    match format {
        Format::Lnx => 0,
        Format::Lnx2 => 1,
        Format::Lyx => 2,
        Format::Bll => 3,
    }
}

const fn decode_format(byte: u8) -> Option<Format> {
    match byte {
        0 => Some(Format::Lnx),
        1 => Some(Format::Lnx2),
        2 => Some(Format::Lyx),
        3 => Some(Format::Bll),
        _ => None,
    }
}

const fn encode_eeprom(eeprom: Eeprom) -> u8 {
    match eeprom {
        Eeprom::None => 0,
        Eeprom::Microwire(chip, org) => chip.lnx_code() | org.lnx_code(),
    }
}

const fn decode_eeprom(byte: u8) -> Option<Eeprom> {
    if byte == 0 {
        return Some(Eeprom::None);
    }
    let org = if byte & 0x80 != 0 {
        EepromOrg::X8
    } else {
        EepromOrg::X16
    };
    let chip = match byte & 0x7f {
        1 => EepromChip::C46,
        2 => EepromChip::C56,
        3 => EepromChip::C66,
        4 => EepromChip::C76,
        5 => EepromChip::C86,
        _ => return None,
    };
    Some(Eeprom::Microwire(chip, org))
}

const fn encode_bank_kind(kind: BankKind) -> u8 {
    match kind {
        BankKind::Unused => 0,
        BankKind::Rom => 1,
        BankKind::Ram => 2,
        BankKind::PersistentRam => 3,
    }
}

const fn decode_bank_kind(byte: u8) -> Option<BankKind> {
    match byte {
        0 => Some(BankKind::Unused),
        1 => Some(BankKind::Rom),
        2 => Some(BankKind::Ram),
        3 => Some(BankKind::PersistentRam),
        _ => None,
    }
}

fn encode_geometry_boot(geometry: Geometry, rom_offsets: [usize; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity(36);
    for (bank, offset) in geometry.banks.into_iter().zip(rom_offsets) {
        out.push(encode_bank_kind(bank.kind));
        out.extend_from_slice(&bank.page_size.to_be_bytes());
        out.extend_from_slice(&bank.blocks.to_be_bytes());
        let offset = u32::try_from(offset).unwrap_or(u32::MAX);
        out.extend_from_slice(&offset.to_be_bytes());
    }
    out
}

fn decode_geometry_boot(bytes: &[u8]) -> Option<Geometry> {
    if bytes.len() != 36 {
        return None;
    }
    let mut banks = [Bank::default(); 4];
    for (slot, chunk) in banks.iter_mut().zip(bytes.chunks_exact(9)) {
        let kind = decode_bank_kind(chunk[0])?;
        let page_size = u16::from_be_bytes([chunk[1], chunk[2]]);
        let blocks = u16::from_be_bytes([chunk[3], chunk[4]]);
        *slot = Bank {
            kind,
            blocks,
            page_size,
        };
    }
    Some(Geometry { banks })
}

struct ConsoleRecipe<'a> {
    format: Format,
    geometry: Geometry,
    eeprom: Eeprom,
    config: LynxConfig,
    boot: Option<LynxBoot>,
    eeprom_save: Option<&'a [u8]>,
    nvram_save: Option<&'a [u8]>,
    cart_digest: [u8; 32],
    cart_size: u64,
}

fn boot_value<'a>(console: &'a Console, key: &str) -> Option<&'a [u8]> {
    console
        .boot
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_slice())
}

fn boot_byte(console: &Console, key: &str) -> Option<u8> {
    let [byte] = *boot_value(console, key)? else {
        return None;
    };
    Some(byte)
}

fn parse_console_recipe<'a>(
    console: &'a Console,
    media: LynxMedia<'_>,
) -> Result<ConsoleRecipe<'a>, ReplayLaunchError> {
    if console.name != "lynx" {
        return Err(ReplayLaunchError::Unsupported);
    }
    let [cart_medium] = &console.media[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    if cart_medium.role != CARTRIDGE || cart_medium.scheme != DigestScheme::Sha256 {
        return Err(ReplayLaunchError::Unsupported);
    }
    let model = match boot_byte(console, MODEL) {
        Some(0) => LynxModel::LynxI,
        Some(1) => LynxModel::LynxII,
        _ => return Err(ReplayLaunchError::Unsupported),
    };
    let format = boot_byte(console, FORMAT)
        .and_then(decode_format)
        .ok_or(ReplayLaunchError::Unsupported)?;
    let stock_boot = match boot_byte(console, STOCK_BOOT) {
        Some(0) => false,
        Some(1) => true,
        _ => return Err(ReplayLaunchError::Unsupported),
    };
    let hle_boot = match boot_byte(console, HLE_BOOT) {
        None | Some(0) => false,
        Some(1) => true,
        _ => return Err(ReplayLaunchError::Unsupported),
    };
    let bll_direct_load = match boot_byte(console, BLL_DIRECT_LOAD) {
        Some(0) => false,
        Some(1) => true,
        _ => return Err(ReplayLaunchError::Unsupported),
    };
    let eeprom = boot_byte(console, EEPROM_CODE)
        .and_then(decode_eeprom)
        .ok_or(ReplayLaunchError::Unsupported)?;
    let geometry = boot_value(console, GEOMETRY)
        .and_then(decode_geometry_boot)
        .ok_or(ReplayLaunchError::Unsupported)?;
    let seed = boot_value(console, SEED)
        .and_then(|bytes| <[u8; 8]>::try_from(bytes).ok())
        .map(u64::from_be_bytes)
        .ok_or(ReplayLaunchError::Unsupported)?;
    let boot = match &console.firmware[..] {
        [] => None,
        [fw] if fw.role == BOOT && fw.scheme == DigestScheme::Sha256 && fw.size == BOOT_ROM_LEN => {
            let bytes = media
                .boot
                .ok_or_else(|| ReplayLaunchError::Mismatch(Mismatch::Firmware(BOOT.into())))?;
            let fixed: [u8; 512] = bytes
                .try_into()
                .map_err(|_| ReplayLaunchError::Mismatch(Mismatch::Firmware(BOOT.into())))?;
            if <[u8; 32]>::from(Sha256::digest(fixed)) != fw.digest {
                return Err(ReplayLaunchError::Mismatch(Mismatch::Firmware(BOOT.into())));
            }
            if stock_boot {
                Some(
                    LynxBoot::from_slot(Some(&fixed)).map_err(|_| {
                        ReplayLaunchError::Mismatch(Mismatch::Firmware(BOOT.into()))
                    })?,
                )
            } else {
                Some(LynxBoot::synthetic(fixed))
            }
        }
        _ => return Err(ReplayLaunchError::Unsupported),
    };
    let mut eeprom_save = None;
    let mut nvram_save = None;
    for image in &console.durable {
        match image.role.as_str() {
            EEPROM if eeprom_save.is_none() => eeprom_save = Some(image.bytes.as_slice()),
            NVRAM if nvram_save.is_none() => nvram_save = Some(image.bytes.as_slice()),
            _ => return Err(ReplayLaunchError::Unsupported),
        }
    }
    Ok(ConsoleRecipe {
        format,
        geometry,
        eeprom,
        config: LynxConfig {
            model,
            seed,
            bll_direct_load,
            hle_boot,
        },
        boot,
        eeprom_save,
        nvram_save,
        cart_digest: cart_medium.digest,
        cart_size: cart_medium.size,
    })
}

fn resolve_recipe<'a>(
    recipe: &ConsoleRecipe<'_>,
    cartridge: &'a [u8],
) -> Result<Resolved<'a>, ReplayLaunchError> {
    let model = match recipe.config.model {
        LynxModel::LynxI => Model::LynxI,
        LynxModel::LynxII => Model::LynxII,
    };
    let resolved = resolve(
        cartridge,
        ResolveOptions {
            format: Some(recipe.format),
            geometry: Some(recipe.geometry),
            eeprom: Some(recipe.eeprom),
            model: Some(model),
            ..ResolveOptions::default()
        },
    )
    .map_err(ReplayLaunchError::Cartridge)?;
    if resolved.payload_sha256() != recipe.cart_digest
        || resolved.payload().len() as u64 != recipe.cart_size
    {
        return Err(ReplayLaunchError::Mismatch(Mismatch::Medium(
            CARTRIDGE.into(),
        )));
    }
    Ok(resolved)
}

/// Power on the standalone Atari Lynx console that `movie` was made on, once
/// its manifest agrees with itself. See [`from_manifest`].
///
/// # Errors
/// Refuses a movie without a manifest or of several seats, a damaged manifest,
/// and whatever [`from_manifest`] refuses.
pub fn from_movie(
    movie: &BenchMovie,
    media: LynxMedia<'_>,
    presentation: Option<LynxPresentation>,
) -> Result<LynxSession, ReplayLaunchError> {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let [row] = &seats[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    movie::check_digests(&movie.manifest).map_err(ReplayLaunchError::Manifest)?;
    from_manifest(row, media, presentation)
}

/// Power on the standalone Atari Lynx console that `row` describes.
///
/// The caller has checked the row with [`movie::check_digests`].
///
/// A movie holds the buttons of the player, and the rotation and the followed
/// flip decide which contacts they press. Both come from the movie always.
/// `presentation` gives only the picture settings, and without it these also
/// are the movie's.
///
/// # Errors
/// Refuses a row of another shape, content that the loader refuses, and a
/// console that is not the movie's in the end, naming the first difference.
pub fn from_manifest(
    row: &SeatManifest,
    media: LynxMedia<'_>,
    presentation: Option<LynxPresentation>,
) -> Result<LynxSession, ReplayLaunchError> {
    let [console] = &row.consoles[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let recipe = parse_console_recipe(console, media)?;
    let resolved = resolve_recipe(&recipe, media.cartridge)?;
    let initial = LynxInitialSaves {
        eeprom: recipe.eeprom_save,
        nvram: recipe.nvram_save,
    };
    let mut session = LynxSession::boot(
        &resolved,
        recipe.config,
        recipe.boot,
        initial,
        None,
        NonZeroU64::MIN,
    )
    .map_err(ReplayLaunchError::Launch)?;
    let recorded = resolve_presentation(&resolved, |key| {
        let entry = row.entries.iter().find(|entry| entry.id == key)?;
        Some(entry.value.as_str())
    });
    session.set_presentation(presentation.map_or(recorded, |user| LynxPresentation {
        rotation: recorded.rotation,
        follow_flip: recorded.follow_flip,
        ..user
    }));
    let live = movie::seat_manifest(&mut session, &row.system, &[])
        .ok_or(ReplayLaunchError::Unsupported)?;
    movie::compare(row, &live).map_err(ReplayLaunchError::Mismatch)?;
    Ok(session)
}

/// Power on the fused `ComLynx` session that `movie` was made on, once its
/// manifest agrees with itself. See [`from_link_manifest`].
///
/// # Errors
/// Refuses a movie without a manifest, a damaged manifest, and whatever
/// [`from_link_manifest`] refuses.
pub fn from_link_movie(
    movie: &BenchMovie,
    media: &[LynxMedia<'_>],
) -> Result<LynxLinkSession, ReplayLaunchError> {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let [row] = &seats[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    movie::check_digests(&movie.manifest).map_err(ReplayLaunchError::Manifest)?;
    from_link_manifest(row, media)
}

/// Power on the fused `ComLynx` session that `row` describes (`2..=8` consoles).
///
/// The caller has checked the row with [`movie::check_digests`].
///
/// Each console has the rotation of its cartridge. The session has no option
/// for a rotation or a followed flip that the player set before the recording,
/// so the manifest does not hold them.
///
/// # Errors
/// Refuses a row of another shape, mismatched media count/digests, invalid
/// ports/anchor, or a session that is not the movie's in the end.
pub fn from_link_manifest(
    row: &SeatManifest,
    media: &[LynxMedia<'_>],
) -> Result<LynxLinkSession, ReplayLaunchError> {
    let count = row.consoles.len();
    if !(2..=LynxSeat::ALL.len()).contains(&count) || media.len() != count {
        return Err(ReplayLaunchError::Unsupported);
    }
    let anchor = boot_byte(&row.consoles[0], LINK_ANCHOR)
        .and_then(|index| LynxSeat::ALL.get(usize::from(index)).copied())
        .filter(|seat| seat.index() < count)
        .ok_or(ReplayLaunchError::Unsupported)?;
    let mut recipes = Vec::with_capacity(count);
    let mut resolved = Vec::with_capacity(count);
    for (index, (console, &seat_media)) in row.consoles.iter().zip(media).enumerate() {
        let port = u32::try_from(index).map_err(|_| ReplayLaunchError::Unsupported)?;
        if console.ports != [port] {
            return Err(ReplayLaunchError::Unsupported);
        }
        let recipe = parse_console_recipe(console, seat_media)?;
        let cart = resolve_recipe(&recipe, seat_media.cartridge)?;
        recipes.push(recipe);
        resolved.push(cart);
    }
    let boots: Vec<_> = recipes
        .into_iter()
        .zip(&resolved)
        .zip(media)
        .map(|((recipe, cart), seat_media)| LynxLinkSeatBoot {
            cart,
            image_sha256: Sha256::digest(seat_media.cartridge).into(),
            config: recipe.config,
            boot: recipe.boot,
            initial: LynxInitialSaves {
                eeprom: recipe.eeprom_save,
                nvram: recipe.nvram_save,
            },
        })
        .collect();
    let link = LynxLinkSession::boot(boots, anchor, None, NonZeroU64::MIN)
        .map_err(ReplayLaunchError::LinkLaunch)?;
    let mut wrapped = crate::session::linked_lynx(link);
    let live = movie::seat_manifest(&mut wrapped, &row.system, &[])
        .ok_or(ReplayLaunchError::Unsupported)?;
    movie::compare(row, &live).map_err(ReplayLaunchError::Mismatch)?;
    Ok(wrapped.into_link())
}

fn format_link_launch_error(error: &LynxLinkLaunchError) -> String {
    match error {
        LynxLinkLaunchError::Topology => "Invalid ComLynx seat topology.".into(),
        LynxLinkLaunchError::Seat { seat, error } => {
            format!("{}: {}", lynx_seat_label(*seat), format_launch_error(error))
        }
        LynxLinkLaunchError::State(inner) => format!("Could not join ComLynx seats: {inner:?}"),
    }
}

fn format_launch_error(error: &LynxLaunchError) -> String {
    match error {
        LynxLaunchError::Machine(inner) => format!("Atari Lynx boot refused: {inner:?}"),
        LynxLaunchError::Integrity(inner) => format!("Integrity claim refused: {inner:?}"),
        LynxLaunchError::Save(inner) => {
            format!("Atari Lynx save file could not be loaded: {inner:?}")
        }
    }
}

/// Resolve the console hardware model (`Lynx I` or `Lynx II`, defaulting to
/// `Lynx II` while honoring cartridge `LNX2` model preferences under `auto`).
#[must_use]
pub fn resolve_model(resolved: &Resolved<'_>, choice: Option<&str>) -> LynxModel {
    match choice {
        Some("lynx1") => LynxModel::LynxI,
        Some("lynx2") => LynxModel::LynxII,
        _ => match resolved.model() {
            Some(Model::LynxI) => LynxModel::LynxI,
            Some(Model::LynxII) | None => LynxModel::LynxII,
        },
    }
}

/// Whether BLL `.o` direct DRAM loading (`HACK-0029`) is permitted by the user option.
#[must_use]
pub fn bll_direct_load_enabled(choice: Option<&str>) -> bool {
    choice != Some("off")
}

/// Whether the optional clean-room HLE boot alternative (`lynx.hle_boot`) is
/// explicitly enabled by the user. Defaults to `false`.
#[must_use]
pub fn hle_boot_enabled(choice: Option<&str>) -> bool {
    choice == Some("on")
}

/// Resolve desktop presentation options for a Lynx session.
#[must_use]
pub fn resolve_presentation<'a>(
    resolved: &Resolved<'_>,
    get: impl Fn(&str) -> Option<&'a str>,
) -> LynxPresentation {
    let rotation = match get(LYNX_ROTATION_KEY) {
        Some("none") => Rotation::None,
        Some("cw90") => Rotation::Cw90,
        Some("ccw90") => Rotation::Ccw90,
        _ => resolved.rotation(),
    };
    let ghosting = get(LYNX_GHOSTING_KEY) == Some("on");
    let follow_flip = get(LYNX_FOLLOW_FLIP_KEY) == Some("on");
    let backlight = get(LYNX_BACKLIGHT_KEY) != Some("off");
    LynxPresentation {
        rotation,
        ghosting,
        follow_flip,
        backlight,
    }
}

/// Separate durable `.e2p` filename for cartridges with a Microwire serial EEPROM.
#[must_use]
pub fn eeprom_save_filename(key: &str, resolved: &Resolved<'_>) -> Option<String> {
    (resolved.board().eeprom != Eeprom::None).then(|| format!("lynx-{key}.e2p"))
}

/// Separate durable Bank-1 NVRAM filename for cartridges with persistent RAM banks.
#[must_use]
pub fn nvram_save_filename(key: &str, resolved: &Resolved<'_>) -> Option<String> {
    resolved
        .board()
        .geometry
        .banks
        .iter()
        .any(|bank| bank.kind == BankKind::PersistentRam)
        .then(|| format!("lynx-{key}.nvram"))
}

/// Encode a resolved cartridge [`Geometry`] into a compact stable string for
/// `game_options["lynx.geometry"]`.
#[must_use]
pub fn encode_geometry(geometry: Geometry) -> String {
    let mut out = String::new();
    for (index, bank) in geometry.banks.into_iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let kind = match bank.kind {
            BankKind::Unused => 'u',
            BankKind::Rom => 'r',
            BankKind::Ram => 'w',
            BankKind::PersistentRam => 'p',
        };
        let _ = write!(out, "{kind}:{}x{}", bank.blocks, bank.page_size);
    }
    out
}

/// Decode a stored `lynx.geometry` string back into a [`Geometry`].
#[must_use]
pub fn decode_geometry(text: &str) -> Option<Geometry> {
    let mut banks = [Bank::default(); 4];
    let mut parts = text.split(',');
    for slot in &mut banks {
        let part = parts.next()?.trim();
        let (kind, dims) = part.split_once(':')?;
        let (blocks, page_size) = dims.split_once('x')?;
        let kind = match kind {
            "u" => BankKind::Unused,
            "r" => BankKind::Rom,
            "w" => BankKind::Ram,
            "p" => BankKind::PersistentRam,
            _ => return None,
        };
        let blocks = blocks.parse::<u16>().ok()?;
        let page_size = page_size.parse::<u16>().ok()?;
        *slot = Bank {
            kind,
            blocks,
            page_size,
        };
    }
    if parts.next().is_some() {
        return None;
    }
    Some(Geometry { banks })
}

/// Player-readable summary of a candidate [`Geometry`] for the explicit-geometry dialog.
#[must_use]
pub fn describe_geometry(geometry: Geometry) -> String {
    let [b0, b0a, b1, b1a] = geometry.banks;
    if b0.kind == BankKind::Rom
        && b0a.kind == BankKind::Unused
        && b1.kind == BankKind::Unused
        && b1a.kind == BankKind::Unused
    {
        return format!(
            "Single ROM bank ({}, {} × {} B pages)",
            format_kib(b0.capacity()),
            b0.blocks,
            b0.page_size
        );
    }
    if b0.kind == BankKind::Rom
        && b0a == b0
        && b1.kind == BankKind::Unused
        && b1a.kind == BankKind::Unused
    {
        return format!(
            "AUDIN dual ROM banks (2 × {}, {} B pages)",
            format_kib(b0.capacity()),
            b0.page_size
        );
    }
    let labels = ["Bank 0", "Bank 0A", "Bank 1", "Bank 1A"];
    let mut parts = Vec::new();
    for (label, bank) in labels.into_iter().zip(geometry.banks) {
        if bank.kind == BankKind::Unused {
            continue;
        }
        let kind = match bank.kind {
            BankKind::Rom => "ROM",
            BankKind::Ram => "RAM",
            BankKind::PersistentRam => "NVRAM",
            BankKind::Unused => continue,
        };
        parts.push(format!(
            "{label}: {} {kind} ({} × {} B)",
            format_kib(bank.capacity()),
            bank.blocks,
            bank.page_size
        ));
    }
    if parts.is_empty() {
        "Empty cartridge slot".into()
    } else {
        parts.join(" · ")
    }
}

fn format_kib(bytes: usize) -> String {
    if bytes >= 1024 && bytes % 1024 == 0 {
        format!("{} KiB", bytes / 1024)
    } else {
        format!("{bytes} B")
    }
}

/// Complete option schema for Atari Lynx desktop settings tabs.
#[must_use]
#[allow(clippy::too_many_lines)] // Declarative schema matching option_text keys.
pub fn lynx_option_schema() -> (Vec<OptionCategory>, Vec<OptionDef>) {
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
            key: LYNX_MODEL_KEY.into(),
            label: "Hardware model".into(),
            description: "Auto uses Lynx II unless a cartridge declares Lynx I.".into(),
            category: Some("general".into()),
            values: vec![
                val("auto", "Auto (Lynx II)"),
                val("lynx1", "Atari Lynx I"),
                val("lynx2", "Atari Lynx II"),
            ],
            default: "auto".into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        },
        OptionDef {
            key: LYNX_BLL_DIRECT_LOAD_KEY.into(),
            label: "BLL direct load (HACK-0029)".into(),
            description: "Load BS93 .o executables directly into DRAM without a stock boot ROM. Refused under integrity claims.".into(),
            category: Some("general".into()),
            values: vec![val("off", "Off"), val("on", "On")],
            default: "on".into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::MachineAltering),
        },
        OptionDef {
            key: LYNX_HLE_BOOT_KEY.into(),
            label: "HLE boot".into(),
            description: "Boot cartridges without a stock 512-byte Atari Lynx boot ROM by initializing Mikey and loading the cartridge directory entry directly. Off by default. Known limits: skips the boot ROM screen and RSA loader, so titles with custom boot loaders may require the stock boot ROM. Refused under Hardcore, Ranked and Verify.".into(),
            category: Some("general".into()),
            values: vec![val("off", "Off"), val("on", "On")],
            default: "off".into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::MachineAltering),
        },
        OptionDef {
            key: LYNX_ROTATION_KEY.into(),
            label: "Display rotation".into(),
            description: "Auto follows the cartridge header or catalogue orientation.".into(),
            category: Some("video".into()),
            values: vec![
                val("auto", "Auto"),
                val("none", "Landscape"),
                val("cw90", "Clockwise (90°)"),
                val("ccw90", "Counterclockwise (90°)"),
            ],
            default: "auto".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::FinalPresentation),
        },
        OptionDef {
            key: LYNX_GHOSTING_KEY.into(),
            label: "LCD ghosting".into(),
            description: "Integer fixed-point frame persistence matching passive-matrix LCD response.".into(),
            category: Some("video".into()),
            values: vec![val("off", "Off"), val("on", "On")],
            default: "off".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::FinalPresentation),
        },
        OptionDef {
            key: LYNX_DAC_PROFILE_KEY.into(),
            label: "Palette / DAC profile".into(),
            description: "Colour conversion profile for the 12-bit Mikey palette.".into(),
            category: Some("video".into()),
            values: vec![val("linear", "Linear 4-to-8-bit (rev 1)")],
            default: "linear".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::FinalPresentation),
        },
        OptionDef {
            key: LYNX_FOLLOW_FLIP_KEY.into(),
            label: "Follow the flip".into(),
            description: "Rotate the picture and D-pad automatically when a game toggles left-handed flip mode.".into(),
            category: Some("video".into()),
            values: vec![val("off", "Off"), val("on", "On")],
            default: "off".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::FinalPresentation),
        },
        OptionDef {
            key: LYNX_BACKLIGHT_KEY.into(),
            label: "Lynx II backlight".into(),
            description: "Toggle the Lynx II LCD backlight switch. No effect on Lynx I.".into(),
            category: Some("video".into()),
            values: vec![val("off", "Off"), val("on", "On")],
            default: "on".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::FinalPresentation),
        },
    ];
    (categories, rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_encode_decode_roundtrips_standard_audin_and_nvram() {
        let samples = [
            Geometry::standard(512, 0, false),
            Geometry::standard(1024, 0, true),
            Geometry::standard(2048, 0, false),
            Geometry {
                banks: [
                    Bank {
                        kind: BankKind::Rom,
                        blocks: 256,
                        page_size: 2048,
                    },
                    Bank::default(),
                    Bank {
                        kind: BankKind::PersistentRam,
                        blocks: 256,
                        page_size: 32,
                    },
                    Bank::default(),
                ],
            },
        ];
        for geometry in samples {
            let encoded = encode_geometry(geometry);
            assert_eq!(decode_geometry(&encoded), Some(geometry));
            assert!(!describe_geometry(geometry).is_empty());
        }
        assert_eq!(decode_geometry("bad"), None);
        assert_eq!(decode_geometry("r:256x1024,u:0x0,u:0x0"), None);
    }

    #[test]
    fn firmware_resolution_reports_missing_wrong_length_and_unknown_digest() {
        let dir = std::env::temp_dir().join(format!("topemu-lynx-fw-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        assert_eq!(
            resolve_firmware(None, &dir),
            Err(LynxFirmwareError::Missing)
        );

        let short = dir.join("short.img");
        fs::write(&short, [0u8; 256]).unwrap();
        assert_eq!(
            resolve_firmware(Some(&short), &dir),
            Err(LynxFirmwareError::WrongLength {
                path: short,
                found: 256,
            })
        );

        let wrong = dir.join("wrong.img");
        fs::write(&wrong, [0u8; 512]).unwrap();
        assert!(matches!(
            resolve_firmware(Some(&wrong), &dir),
            Err(LynxFirmwareError::UnknownDigest { path, .. }) if path == wrong
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn eeprom_and_nvram_save_filenames_stay_separate() {
        let mut header = [0u8; 64];
        header[0..4].copy_from_slice(b"LYNX");
        header[4..6].copy_from_slice(&256u16.to_le_bytes());
        header[6..8].copy_from_slice(&32u16.to_le_bytes());
        header[8..10].copy_from_slice(&1u16.to_le_bytes());
        header[0x3c] = 1; // 93C46 x16 EEPROM
        let mut image = header.to_vec();
        image.resize(header.len() + 64 * 1024, 0xea);
        let resolved = resolve(&image, ResolveOptions::default()).unwrap();
        let e2p = eeprom_save_filename("deadbeef", &resolved).unwrap();
        let nvram = nvram_save_filename("deadbeef", &resolved).unwrap();
        assert_eq!(e2p, "lynx-deadbeef.e2p");
        assert_eq!(nvram, "lynx-deadbeef.nvram");
        assert_ne!(e2p, nvram);
    }

    #[test]
    fn lynx_option_schema_covers_all_required_desktop_controls() {
        let (categories, rows) = lynx_option_schema();
        assert_eq!(categories.len(), 2);
        let keys: Vec<_> = rows.iter().map(|row| row.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                LYNX_MODEL_KEY,
                LYNX_BLL_DIRECT_LOAD_KEY,
                LYNX_HLE_BOOT_KEY,
                LYNX_ROTATION_KEY,
                LYNX_GHOSTING_KEY,
                LYNX_DAC_PROFILE_KEY,
                LYNX_FOLLOW_FLIP_KEY,
                LYNX_BACKLIGHT_KEY,
            ]
        );
        let hle = rows
            .iter()
            .find(|row| row.key == LYNX_HLE_BOOT_KEY)
            .expect("lynx.hle_boot is present");
        assert_eq!(hle.default, "off");
        assert!(hle.takes_effect_on_load);
        assert_eq!(hle.enhancement, Some(EnhancementClass::MachineAltering));
        assert!(!hle.allowed_in_integrity_mode());
    }

    fn bll_image() -> Vec<u8> {
        let code = [0x80u8, 0xfe];
        let len = u16::try_from(10 + code.len()).unwrap().to_be_bytes();
        let mut image = vec![0x80, 8, 2, 0, len[0], len[1], b'B', b'S', b'9', b'3'];
        image.extend_from_slice(&code);
        image
    }

    #[test]
    fn manifest_roundtrips_bll_and_refuses_mismatch() {
        let image = bll_image();
        let params = LynxLaunchParams {
            model: LynxModel::LynxI,
            bll_direct_load: true,
            hle_boot: false,
            boot_bytes: None,
            geometry: None,
            presentation: LynxPresentation::default(),
        };
        let mut session = boot_session(&params, &image, LynxInitialSaves::default()).unwrap();
        let row = movie::seat_manifest(&mut session, "lynx", &[]).unwrap();
        let console = &row.consoles[0];
        assert_eq!(console.media[0].role, CARTRIDGE);
        assert!(console.firmware.is_empty());
        assert!(console.durable.is_empty());
        assert_eq!(boot_byte(console, MODEL), Some(0));
        assert_eq!(boot_byte(console, STOCK_BOOT), Some(0));
        assert!(boot_value(console, BLL_LOAD).is_some());

        let rebuilt = from_manifest(
            &row,
            LynxMedia {
                cartridge: &image,
                boot: None,
            },
            None,
        )
        .unwrap();
        assert_eq!(rebuilt.manifest_data(), session.manifest_data());

        let mut wrong_image = image.clone();
        wrong_image[10] ^= 0xff;
        assert!(matches!(
            from_manifest(
                &row,
                LynxMedia {
                    cartridge: &wrong_image,
                    boot: None,
                },
                None,
            ),
            Err(ReplayLaunchError::Mismatch(Mismatch::Medium(role))) if role == CARTRIDGE
        ));

        let mut lynx_ii_row = row.clone();
        let model = lynx_ii_row.consoles[0]
            .boot
            .iter_mut()
            .find(|(key, _)| key == MODEL)
            .unwrap();
        model.1 = vec![1];
        let rebuilt_ii = from_manifest(
            &lynx_ii_row,
            LynxMedia {
                cartridge: &image,
                boot: None,
            },
            None,
        )
        .unwrap();
        assert_eq!(rebuilt_ii.manifest_data().config.model, LynxModel::LynxII);

        let mut wrong_fill = row;
        let fill = wrong_fill.consoles[0]
            .boot
            .iter_mut()
            .find(|(key, _)| key == NVRAM_BLANK_FILL)
            .unwrap();
        fill.1[0] ^= 0xff;
        assert!(matches!(
            from_manifest(
                &wrong_fill,
                LynxMedia {
                    cartridge: &image,
                    boot: None,
                },
                None,
            ),
            Err(ReplayLaunchError::Mismatch(Mismatch::Boot(key))) if key == NVRAM_BLANK_FILL
        ));
    }

    #[test]
    fn eeprom_and_geometry_boot_codes_roundtrip() {
        for eeprom in [
            Eeprom::None,
            Eeprom::Microwire(EepromChip::C46, EepromOrg::X16),
            Eeprom::Microwire(EepromChip::C86, EepromOrg::X8),
        ] {
            assert_eq!(decode_eeprom(encode_eeprom(eeprom)), Some(eeprom));
        }
        assert_eq!(decode_eeprom(0x7f), None);
        for format in [Format::Lnx, Format::Lnx2, Format::Lyx, Format::Bll] {
            assert_eq!(decode_format(encode_format(format)), Some(format));
        }
        let geometry = Geometry::standard(1024, 0, true);
        let encoded = encode_geometry_boot(geometry, [0, 1024, 0, 0]);
        assert_eq!(encoded.len(), 36);
        assert_eq!(decode_geometry_boot(&encoded), Some(geometry));
    }

    fn cc65_hle_lnx() -> Vec<u8> {
        let code = [0xa9u8, 0x42, 0x85, 0x80, 0x80, 0xfe];
        let mut header = [0u8; 64];
        header[0..4].copy_from_slice(b"LYNX");
        header[4..6].copy_from_slice(&1024u16.to_le_bytes());
        header[8..10].copy_from_slice(&1u16.to_le_bytes());
        let mut bank0 = vec![0u8; 1024];
        bank0[0] = 0xff;
        bank0[0x00cb] = 0;
        bank0[0x00cc..0x00ce].copy_from_slice(&0x00d3u16.to_le_bytes());
        bank0[0x00ce] = 0x88;
        bank0[0x00cf..0x00d1].copy_from_slice(&0x0200u16.to_le_bytes());
        let len = u16::try_from(code.len()).unwrap();
        bank0[0x00d1..0x00d3].copy_from_slice(&len.to_le_bytes());
        bank0[0x00d3..0x00d3 + code.len()].copy_from_slice(&code);
        let mut image = header.to_vec();
        image.extend_from_slice(&bank0);
        image
    }

    #[test]
    fn manifest_roundtrips_hle_boot_and_refuses_mismatch() {
        let image = cc65_hle_lnx();
        assert!(!hle_boot_enabled(None));
        assert!(!hle_boot_enabled(Some("off")));
        assert!(hle_boot_enabled(Some("on")));

        let params = LynxLaunchParams {
            model: LynxModel::LynxII,
            bll_direct_load: true,
            hle_boot: true,
            boot_bytes: None,
            geometry: None,
            presentation: LynxPresentation::default(),
        };
        let mut session = boot_session(&params, &image, LynxInitialSaves::default()).unwrap();
        let row = movie::seat_manifest(&mut session, "lynx", &[]).unwrap();
        let console = &row.consoles[0];
        assert!(console.firmware.is_empty());
        assert_eq!(boot_byte(console, STOCK_BOOT), Some(0));
        assert_eq!(boot_byte(console, HLE_BOOT), Some(1));

        let rebuilt = from_manifest(
            &row,
            LynxMedia {
                cartridge: &image,
                boot: None,
            },
            None,
        )
        .unwrap();
        assert_eq!(rebuilt.manifest_data(), session.manifest_data());
        assert!(rebuilt.manifest_data().hle_boot);

        // Clearing the HLE_BOOT flag without firmware must fail to launch.
        let mut no_hle_row = row;
        no_hle_row.consoles[0]
            .boot
            .retain(|(key, _)| key != HLE_BOOT);
        assert!(matches!(
            from_manifest(
                &no_hle_row,
                LynxMedia {
                    cartridge: &image,
                    boot: None,
                },
                None,
            ),
            Err(ReplayLaunchError::Launch(LynxLaunchError::Machine(_)))
        ));
    }
}
