// SPDX-License-Identifier: MPL-2.0
//! Atari Lynx desktop launch, firmware validation, geometry encoding,
//! presentation controls, and separate save filename helpers
//! (ADR-0027 §§6.2, 9.1, 10, 11.1–11.2).

use std::{
    fmt::{self, Write as _},
    fs,
    io::{self, Read},
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use sha1::{Digest, Sha1};
use top_content::{
    firmware::{Folder, Slot},
    lynx::{
        BOOT_ROM_LEN, BOOT_ROM_SHA1, Bank, BankKind, Eeprom, Geometry, Model, ResolveOptions,
        Resolved, Rotation, resolve,
    },
};
pub use top_core::lynx::LynxModel;
use top_core::lynx::{LynxBoot, LynxConfig};
use top_host_api::{EnhancementClass, OptionCategory, OptionDef, OptionValue};
pub use top_session::LynxPresentation;
use top_session::{
    LynxInitialSaves, LynxLaunchError, LynxLinkLaunchError, LynxLinkSeatBoot, LynxLinkSession,
    LynxSaveStore, LynxSeat, LynxSession, lynx_link_save_filename, lynx_seat_label,
};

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
    let detected = Folder::scan(bios_dir).ok().and_then(|folder| {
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
        read_boot_bytes(path).map_err(|error| LynxFirmwareError::Unreadable {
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

fn read_boot_bytes(path: &Path) -> io::Result<(Vec<u8>, u64)> {
    let file = fs::File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::other("Choose a regular file."));
    }
    let file_len = meta.len();
    let cap = BOOT_ROM_LEN.saturating_mul(8);
    let mut bytes = Vec::new();
    file.take(cap).read_to_end(&mut bytes)?;
    Ok((bytes, file_len))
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
                LYNX_ROTATION_KEY,
                LYNX_GHOSTING_KEY,
                LYNX_DAC_PROFILE_KEY,
                LYNX_FOLLOW_FLIP_KEY,
                LYNX_BACKLIGHT_KEY,
            ]
        );
    }
}
