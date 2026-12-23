// SPDX-License-Identifier: MPL-2.0
//! Neo Geo AES / MVS cartridge desktop profile, firmware resolution, persistence
//! adapter, and launch path (ADR-0021, F-NG-DESK #906).
//!
//! Modelled on `apps/top-app/src/launch/ngcd.rs` and `apps/top-app/src/launch/ngp.rs`.
//!
//! - Board Auto resolves to `MV-1` (world/Europe BIOS `sp-s2.sp1` first), or
//!   `AES` when the cartridge recipe declares an AES-only set (plan D7).
//! - Explicit board selection uses the 18 [`NeoGeoBoardVariant`] rows from
//!   I-NG-VARIANTS (PR #1229); unavailable rows refuse launch with their exact
//!   spec reason.
//! - Firmware is resolved per role (`BIOS`, `SM1`, `SFIX`, `L0`). AES rows
//!   never load or require `SM1`/`SFIX`.
//! - Durable storage (64 KiB MVS backup RAM, uPD4990A battery snapshot, 2 KiB
//!   JEIDA memory cards) uses `top_session::neogeo_persist` (PR #1218) under
//!   `<saves>/neogeo/`.

use std::{
    fs,
    io::{self, Read, Write},
    num::NonZeroU8,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};
use top_content::{
    Family, FamilyResolution, Source,
    firmware::neogeo::{self as fw, Cause, Class, Diagnostic, Entry, Paths, Role, Row},
    neogeo::{
        self as ng_content, Collection, DirStore, FileKind, Importer, ZipStore, file_kind,
        inventory, recipe,
    },
};
use top_runtime::{
    Clock, NEOGEO_BIOS_KEY, NEOGEO_BOARD_KEY, NEOGEO_CONTROLLER_KEY, NEOGEO_CROP_304_KEY,
    NEOGEO_DIP_CHUTES_KEY, NEOGEO_DIP_COMM_ID_KEY, NEOGEO_DIP_CONTROLLER_KEY,
    NEOGEO_DIP_FREE_PLAY_KEY, NEOGEO_DIP_FREEZE_KEY, NEOGEO_DIP_LINK_KEY, NEOGEO_DIP_SETTING_KEY,
    NEOGEO_REGION_KEY, NEOGEO_RTC_KEY, NEOGEO_RUN_AHEAD_KEY, NeoGeoBoard, NeoGeoBoardVariant,
    NeoGeoCalendar, NeoGeoControllerKind, NeoGeoFirmware, NeoGeoFirmwareClass, NeoGeoRtcChoice,
    NeoGeoRtcOrigin, NeoGeoSession, ResolvedNeoGeoSettings, Runtime, RuntimeOptions,
    config::Config,
};
use top_session::neogeo_persist::{BiosChangePolicy, CabinetId, CardId, FileError, Files, Store};
use top_ui::{
    settings::{BiosRow, DataFolder},
    shell::BoardSource,
};

use super::{BoardStatus, Launch, Refusal, Staged};
use crate::{GameRuntime, folders::Folders, load_error::Problem};

pub(crate) const NAME: &str = "Neo Geo";
pub(crate) const BIOS_KEY: &str = "neogeo-bios";
pub(crate) const SM1_KEY: &str = "neogeo-sm1";
pub(crate) const SFIX_KEY: &str = "neogeo-sfix";
pub(crate) const L0_KEY: &str = "neogeo-lo";

/// Default host-assigned MVS cabinet instance ID (`cabinet-000...001`).
pub(crate) const DEFAULT_CABINET_ID: CabinetId =
    CabinetId([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
/// Default memory card user object ID (`card-000...001`).
pub(crate) const DEFAULT_CARD_ID: CardId = CardId([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);

/// Fixed calendar used when the user selects "Fixed calendar" (2026-01-01 00:00:00 UTC).
const FIXED_CALENDAR_UNIX: u64 = 1_767_225_600;

/// BIOS images known to support the `NEO-FTC1B` four-player splitter
/// (S-NG-MVS quirk 18: `sp-45.sp1` and `japan-j3.bin`).
const KIZUNA4P_BIOS_SHA1: [&str; 2] = [
    "cdf1f49e3ff2bac528c21ed28449cf35b7957dc1",
    "e92910e20092577a4523a6b39d578a71d4de7085",
];

/// Resolve the configured MVS special-controller wiring.
#[allow(clippy::result_large_err)] // Cold launch-error path.
pub(crate) fn resolve_controller(
    config: &Config,
    game_key: &str,
) -> Result<NeoGeoControllerKind, Problem> {
    let raw = option(config, game_key, NEOGEO_CONTROLLER_KEY).unwrap_or("standard");
    NeoGeoControllerKind::from_key(raw).ok_or_else(|| {
        Problem::new(
            format!(
                "Unknown Neo Geo controller wiring \u{201c}{raw}\u{201d}. Choose Standard or a listed peripheral in Settings."
            ),
            format!("unrecognized NeoGeoControllerKind key {raw:?}"),
        )
    })
}

/// Map a Settings → BIOS key to a Neo Geo firmware role.
pub(crate) fn bios_role(key: &str) -> Option<Role> {
    match key {
        BIOS_KEY => Some(Role::Bios),
        SM1_KEY => Some(Role::Sm1),
        SFIX_KEY => Some(Role::Sfix),
        L0_KEY => Some(Role::L0),
        _ => None,
    }
}

pub(crate) const fn bios_key(role: Role) -> &'static str {
    match role {
        Role::Bios => BIOS_KEY,
        Role::Sm1 => SM1_KEY,
        Role::Sfix => SFIX_KEY,
        Role::L0 => L0_KEY,
    }
}

const fn role_label(role: Role) -> &'static str {
    match role {
        Role::Bios => "Neo Geo · System BIOS",
        Role::Sm1 => "Neo Geo · Z80 System ROM (SM1)",
        Role::Sfix => "Neo Geo · Fix ROM (SFIX)",
        Role::L0 => "Neo Geo · Zoom ROM (L0)",
    }
}

const fn role_files(role: Role) -> &'static str {
    match role {
        Role::Bios => {
            "128 KiB (or 512 KiB MV-1C) BIOS — e.g. sp-s2.sp1 (MVS), neo-epo.bin (AES), or uni-bios_4_0.rom. Identified by SHA-1."
        }
        Role::Sm1 => "sm1.sm1 (128 KiB). Required for MVS only; AES does not use it.",
        Role::Sfix => "sfix.sfix (128 KiB). Required for MVS only; AES does not use it.",
        Role::L0 => "000-lo.lo (128 KiB). Required for both MVS and AES.",
    }
}

/// A game's value of one Neo Geo option: per-game override, else global default.
pub(crate) fn option<'a>(config: &'a Config, key: &str, name: &str) -> Option<&'a str> {
    config
        .game_options
        .get(key)
        .and_then(|options| options.get(name))
        .or_else(|| config.options.get(name))
        .map(String::as_str)
}

/// Whether the presentation-only 304-px horizontal crop is enabled (ADR-0005).
pub(crate) fn crop_304_enabled(config: &Config, game: Option<&str>) -> bool {
    game.and_then(|key| option(config, key, NEOGEO_CROP_304_KEY))
        .or_else(|| config.options.get(NEOGEO_CROP_304_KEY).map(String::as_str))
        == Some("on")
}

/// Board picker entries for Settings → Cartridge / Game Details (I-NG-VARIANTS).
pub(crate) fn board_choices() -> Vec<(String, String)> {
    let mut out = Vec::with_capacity(NeoGeoBoardVariant::ALL.len() + 1);
    out.push((
        "auto".into(),
        "Auto (MV-1, or AES for AES-only sets)".into(),
    ));
    for variant in NeoGeoBoardVariant::ALL {
        let label = match variant.unavailable_reason() {
            Some(_) => format!("{} (Unavailable)", variant.name()),
            None => format!(
                "{} ({})",
                variant.name(),
                match variant.board() {
                    NeoGeoBoard::Mvs => "MVS",
                    NeoGeoBoard::Aes => "AES",
                }
            ),
        };
        out.push((variant.key().into(), label));
    }
    out
}

/// Resolve the board variant from config + recipe AES-only flag (plan D7).
#[allow(clippy::result_large_err)] // Cold launch-error path.
pub(crate) fn resolve_variant(
    config: &Config,
    game_key: &str,
    aes_only: bool,
) -> Result<(NeoGeoBoardVariant, bool), Problem> {
    resolve_variant_for_controller(config, game_key, aes_only, NeoGeoControllerKind::Standard)
}

/// Resolve the board variant, defaulting to MV-1B when an 8-pin header
/// peripheral (Irritating Maze or `kizuna4p`) is chosen with Auto board.
#[allow(clippy::result_large_err)] // Cold launch-error path.
pub(crate) fn resolve_variant_for_controller(
    config: &Config,
    game_key: &str,
    aes_only: bool,
    controller: NeoGeoControllerKind,
) -> Result<(NeoGeoBoardVariant, bool), Problem> {
    let raw = config
        .game_boards
        .get(game_key)
        .map(String::as_str)
        .or_else(|| option(config, game_key, NEOGEO_BOARD_KEY))
        .unwrap_or("auto");
    if raw == "auto" {
        let variant = if controller.requires_8pin_header() {
            NeoGeoBoardVariant::Mv1B
        } else if aes_only {
            NeoGeoBoardVariant::Aes
        } else {
            NeoGeoBoardVariant::Mv1
        };
        return Ok((variant, true));
    }
    let Some(variant) = NeoGeoBoardVariant::from_key(raw) else {
        return Err(Problem::new(
            format!(
                "Unknown Neo Geo board variant \u{201c}{raw}\u{201d}. Choose Auto or a listed board in Settings."
            ),
            format!("unrecognized NeoGeoBoardVariant key {raw:?}"),
        ));
    };
    if let Some(reason) = variant.unavailable_reason() {
        return Err(Problem::new(
            format!("Board {} is not available yet: {reason}.", variant.name()),
            format!("variant {} unavailable: {reason}", variant.key()),
        ));
    }
    if controller != NeoGeoControllerKind::Standard {
        if variant.board() != NeoGeoBoard::Mvs {
            return Err(Problem::new(
                format!(
                    "{} requires an MVS board, not {}.",
                    controller.name(),
                    variant.name()
                ),
                format!(
                    "controller {} incompatible with AES variant {}",
                    controller.key(),
                    variant.key()
                ),
            ));
        }
        if controller.requires_8pin_header() && !variant.spec().header_8pin() {
            return Err(Problem::new(
                format!(
                    "{} requires an MV-1B or MV-1C board with an 8-pin header, not {}.",
                    controller.name(),
                    variant.name()
                ),
                format!("controller {} requires 8-pin header", controller.key()),
            ));
        }
        if controller.requires_mahjong_port() && variant.spec().mahjong_ports == 0 {
            return Err(Problem::new(
                format!(
                    "{} requires a board with 15-pin mahjong ports, not {}.",
                    controller.name(),
                    variant.name()
                ),
                format!("controller {} requires mahjong port", controller.key()),
            ));
        }
    }
    Ok((variant, false))
}

fn firmware_row_for_controller(
    board: NeoGeoBoard,
    bios_pref: &str,
    controller: NeoGeoControllerKind,
) -> Row {
    match (board, bios_pref, controller) {
        (NeoGeoBoard::Aes, "debug", _) => Row::AesDev,
        (NeoGeoBoard::Aes, _, _) => Row::Aes,
        (NeoGeoBoard::Mvs, _, NeoGeoControllerKind::IrrMaze) => Row::MvsGame,
        (NeoGeoBoard::Mvs, _, _) => Row::Mvs,
    }
}

/// Check whether a catalogue recipe declares an AES-only set.
pub(crate) fn recipe_is_aes_only(board_token: &str) -> bool {
    let lower = board_token.to_ascii_lowercase();
    lower.contains("aes-only") || lower == "aes"
}

/// Build the active-low MVS hard DIP byte from config (0 = switch ON, 1 = OFF).
pub(crate) fn dip_byte(config: &Config, game_key: &str) -> u8 {
    dip_byte_for_controller(config, game_key, NeoGeoControllerKind::Standard)
}

/// Build the active-low MVS hard DIP byte, defaulting DIP 3 ON for mahjong
/// panels and DIP 2 ON for `kizuna4p` when those options are not overridden.
pub(crate) fn dip_byte_for_controller(
    config: &Config,
    game_key: &str,
    controller: NeoGeoControllerKind,
) -> u8 {
    use top_session::{
        NEOGEO_DIP_CABINET, NEOGEO_DIP_FREE_PLAY, NEOGEO_DIP_FREEZE, NEOGEO_DIP_LINK_ENABLE,
        NEOGEO_DIP_LINK_ID, NEOGEO_DIP_MAHJONG, NEOGEO_DIP_SETTING_MODE,
    };
    let mut byte = 0xFFu8;
    let on = |name| option(config, game_key, name) == Some("on");
    if on(NEOGEO_DIP_SETTING_KEY) {
        byte &= !NEOGEO_DIP_SETTING_MODE;
    }
    let chutes_on = match option(config, game_key, NEOGEO_DIP_CHUTES_KEY) {
        Some(v) => v == "on",
        None => controller == NeoGeoControllerKind::Kizuna4p,
    };
    if chutes_on {
        byte &= !NEOGEO_DIP_CABINET;
    }
    let mahjong_on = match option(config, game_key, NEOGEO_DIP_CONTROLLER_KEY) {
        Some(v) => v == "on",
        None => controller == NeoGeoControllerKind::Mahjong,
    };
    if mahjong_on {
        byte &= !NEOGEO_DIP_MAHJONG;
    }
    let comm_id = option(config, game_key, NEOGEO_DIP_COMM_ID_KEY)
        .and_then(|s| s.parse::<u8>().ok())
        .unwrap_or(0)
        & 0x03;
    // Active-low 2-bit ID in bits 3..=4.
    let inv_id = (!comm_id & 0x03) << 3;
    byte = (byte & !NEOGEO_DIP_LINK_ID) | inv_id;
    if on(NEOGEO_DIP_LINK_KEY) {
        byte &= !NEOGEO_DIP_LINK_ENABLE;
    }
    if on(NEOGEO_DIP_FREE_PLAY_KEY) {
        byte &= !NEOGEO_DIP_FREE_PLAY;
    }
    if on(NEOGEO_DIP_FREEZE_KEY) {
        byte &= !NEOGEO_DIP_FREEZE;
    }
    byte
}

fn filename(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// Scan regular files in `folder` for catalogued Neo Geo firmware images.
fn scan_folder(folder: &Path) -> Vec<(Entry, PathBuf)> {
    let mut found: Vec<(Entry, PathBuf)> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let kind = entry.file_type().ok()?;
            if !(kind.is_file() || kind.is_symlink()) {
                return None;
            }
            let path = entry.path();
            Some((fw::inspect(&path).ok()??, path))
        })
        .collect();
    found.sort_by(|(_, ap), (_, bp)| ap.cmp(bp));
    found
}

fn region_matches(entry: Entry, region: &str) -> bool {
    let name = entry.name;
    match region {
        "europe" => name.contains("sp-s") || name == "neo-epo.bin" || name.starts_with("uni-bios"),
        "usa" => name.contains("sp-u") || name.contains("sp-e") || name.contains("sp1-u"),
        "japan" => {
            name.contains("sp-j")
                || name.contains("japan")
                || name.contains("jipan")
                || name.contains("sp1-j")
                || name == "neo-po.bin"
                || name.starts_with("vs-bios")
        }
        "asia" => name == "sp-45.sp1" || name == "sp-s3.sp1" || name == "neo-epo.bin",
        _ => true,
    }
}

fn bios_matches(entry: Entry, bios_pref: &str) -> bool {
    match bios_pref {
        "auto" => entry.class != Class::Unadopted,
        "stock" => matches!(entry.class, Class::Stock | Class::GameCarried),
        "universe" => entry.class == Class::Universe,
        "debug" => entry.class == Class::Development,
        _ => true,
    }
}

fn pick_firmware_path(
    config: &Config,
    inventory: &[(Entry, PathBuf)],
    row: Row,
    role: Role,
    region: &str,
    bios_pref: &str,
    controller: NeoGeoControllerKind,
) -> Option<PathBuf> {
    if let Some(explicit) = crate::bios::path(config, bios_key(role)) {
        return Some(explicit.to_owned());
    }
    let accepted = fw::accepted(row, role);
    if role == Role::Bios {
        // Walk catalogue preference order so `sp-s2.sp1` wins for MVS Auto
        // and `neo-epo.bin` wins for AES Auto (ADR-0021 / plan D7).
        // For `kizuna4p`, prefer the two BIOS images documented for NEO-FTC1B
        // (S-NG-MVS quirk 18).
        for want in &accepted {
            if !bios_matches(*want, bios_pref) || !region_matches(*want, region) {
                continue;
            }
            if controller == NeoGeoControllerKind::Kizuna4p
                && matches!(bios_pref, "auto" | "stock")
                && !KIZUNA4P_BIOS_SHA1.contains(&want.sha1)
            {
                continue;
            }
            if let Some((_, path)) = inventory
                .iter()
                .find(|(entry, _)| entry.sha1 == want.sha1 && entry.role == role)
            {
                return Some(path.clone());
            }
        }
        None
    } else {
        for want in &accepted {
            if let Some((_, path)) = inventory
                .iter()
                .find(|(entry, _)| entry.sha1 == want.sha1 && entry.role == role)
            {
                return Some(path.clone());
            }
        }
        None
    }
}

/// Settings → BIOS rows for all four Neo Geo firmware roles.
pub(crate) fn bios_rows(config: &Config, folder: &Path) -> [BiosRow; 4] {
    let found = scan_folder(folder);
    Role::ALL.map(|role| {
        let key = bios_key(role);
        let explicit = crate::bios::path(config, key);
        let picked = explicit.map(Path::to_owned).or_else(|| {
            found
                .iter()
                .find(|(entry, _)| entry.role == role && entry.class != Class::Unadopted)
                .map(|(_, path)| path.clone())
        });
        let (status, warning) = match picked.as_deref().map(|path| (path, fw::inspect(path))) {
            Some((path, Ok(Some(entry)))) if entry.role == role => {
                let note = match entry.class {
                    Class::Stock => "Verified stock",
                    Class::GameCarried => "Game-carried BIOS",
                    Class::Universe => "Universe BIOS (refused by integrity claims)",
                    Class::Development => "Development BIOS (diagnostic)",
                    Class::Unadopted => "Unadopted image",
                };
                (
                    format!("{} · {note} ({})", filename(path), entry.name),
                    !entry.class.vendor_claims(),
                )
            }
            Some((path, Ok(Some(entry)))) => (
                format!(
                    "{} is a {} image, not {}.",
                    filename(path),
                    entry.role.name(),
                    role.name()
                ),
                true,
            ),
            Some((path, Ok(None))) => (
                format!(
                    "{} · Not a recognized Neo Geo {} image.",
                    filename(path),
                    role.name()
                ),
                true,
            ),
            Some((path, Err(error))) => (format!("{} · {error}", filename(path)), true),
            None => (format!("Missing · {}", role_files(role)), true),
        };
        BiosRow {
            key,
            label: role_label(role),
            status,
            detail: role_files(role).into(),
            overridden: explicit.is_some(),
            warning,
            alternative_boot: None,
            candidates: Vec::new(),
        }
    })
}

/// Validate a file selected in Settings → BIOS for one Neo Geo role.
pub(crate) fn inspect_bios(role: Role, path: &Path) -> io::Result<()> {
    match fw::inspect(path)? {
        Some(entry) if entry.role == role => Ok(()),
        Some(entry) => Err(io::Error::other(format!(
            "This file is a Neo Geo {} image ({}), not {}.",
            entry.role.name(),
            entry.name,
            role.name()
        ))),
        None => Err(io::Error::other(format!(
            "This file does not match any catalogued Neo Geo {} image. {}",
            role.name(),
            role_files(role)
        ))),
    }
}

fn firmware_problem(diagnostic: &Diagnostic, path: Option<&Path>) -> Problem {
    let cause = match &diagnostic.cause {
        Cause::Missing => format!(
            "Missing {} image for {}.",
            diagnostic.role.name(),
            diagnostic.row.name()
        ),
        Cause::WrongLength { observed_len } => format!(
            "The file is {observed_len} bytes, which is not a valid {} size.",
            diagnostic.role.name()
        ),
        Cause::UnknownHash { observed_sha1, .. } => {
            format!(
                "Unrecognized SHA-1 {observed_sha1} for {}.",
                diagnostic.role.name()
            )
        }
        Cause::WrongRole { observed } => format!(
            "This file is {} ({}), not {}.",
            observed.role.name(),
            observed.name,
            diagnostic.role.name()
        ),
        Cause::IncompatibleBoard { observed } => format!(
            "{} ({}) cannot be used on {}.",
            observed.name,
            observed.role.name(),
            diagnostic.row.name()
        ),
        Cause::Io(error) => error.to_string(),
    };
    let accepted = diagnostic
        .accepted
        .iter()
        .take(4)
        .map(|entry| format!("{} ({})", entry.name, entry.sha1))
        .collect::<Vec<_>>()
        .join(", ");
    let path_note = path.map_or_else(String::new, |p| format!("\nFile: {}", p.display()));
    let mut problem = Problem::new(
        format!(
            "Choose a Neo Geo {} image in Settings → BIOS ({}).",
            diagnostic.role.name(),
            diagnostic.row.name()
        ),
        format!(
            "{cause}{path_note}\nAccepted examples: {accepted}\n{}",
            role_files(diagnostic.role)
        ),
    );
    problem.firmware = true;
    problem.firmware_system = Some(top_ui::game_list::System::NeoGeo);
    problem
}

/// Convert the resolved set for `board`.
fn to_core_firmware(board: NeoGeoBoard, resolved: &fw::Firmware) -> io::Result<NeoGeoFirmware> {
    resolved
        .to_core(board)
        .map_err(|error| io::Error::other(format!("Invalid Neo Geo firmware set: {error}.")))
}

fn firmware_class(entry: Entry) -> NeoGeoFirmwareClass {
    match entry.class {
        Class::Stock | Class::GameCarried => NeoGeoFirmwareClass::Stock,
        Class::Universe => NeoGeoFirmwareClass::Universe,
        Class::Development => NeoGeoFirmwareClass::DiagnosticOverride,
        Class::Unadopted => NeoGeoFirmwareClass::Unqualified,
    }
}

/// Host filesystem adapter implementing `top_session::neogeo_persist::Files`.
pub(crate) struct FsFiles {
    dir: PathBuf,
}

impl FsFiles {
    pub(crate) fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
}

impl Files for FsFiles {
    fn lock(&mut self) -> Result<(), FileError> {
        fs::create_dir_all(&self.dir).map_err(|e| FileError::new(e.to_string()))
    }

    fn unlock(&mut self) {}

    fn read(&mut self, name: &str) -> Result<Option<Vec<u8>>, FileError> {
        match fs::read(self.path(name)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(FileError::new(error.to_string())),
        }
    }

    fn replace(&mut self, name: &str, bytes: &[u8]) -> Result<(), FileError> {
        fs::create_dir_all(&self.dir).map_err(|e| FileError::new(e.to_string()))?;
        let target = self.path(name);
        let temp = self.dir.join(format!("{name}.tmp"));
        {
            let mut file = fs::File::create(&temp).map_err(|e| FileError::new(e.to_string()))?;
            file.write_all(bytes)
                .map_err(|e| FileError::new(e.to_string()))?;
            file.sync_all().map_err(|e| FileError::new(e.to_string()))?;
        }
        fs::rename(&temp, &target).map_err(|e| FileError::new(e.to_string()))?;
        Ok(())
    }

    fn remove(&mut self, name: &str) -> Result<(), FileError> {
        match fs::remove_file(self.path(name)) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(FileError::new(error.to_string())),
        }
    }

    fn list(&mut self) -> Result<Vec<String>, FileError> {
        let mut names = Vec::new();
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Ok(names);
        };
        for entry in entries.flatten() {
            if let Ok(name) = entry.file_name().into_string() {
                names.push(name);
            }
        }
        names.sort();
        Ok(names)
    }
}

/// Directory storing Neo Geo cabinet, card, and cartridge RAM envelopes.
pub(crate) fn store_dir(saves_dir: &Path) -> PathBuf {
    saves_dir.join("neogeo")
}

/// File storing desktop-built multi-slot MVS cabinet definitions under `<saves>/neogeo/`.
const CABINETS_FILE: &str = "cabinets.toml";

/// One user-built multi-slot MVS cabinet definition (I-NG-SLOTS1, #927).
///
/// Each cabinet gets its own 16-byte [`CabinetId`], so it owns a single
/// 64 KiB backup-RAM image in the PR #1218 [`Store`].
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub(crate) struct SavedCabinet {
    pub id: [u8; 16],
    pub name: String,
    pub variant: String,
    /// Ordered game paths for slots `0..slot_count` (`None` = empty slot).
    #[serde(with = "optional_slot_paths")]
    pub slots: Vec<Option<String>>,
}

/// TOML has no `null` value, so encode empty cabinet slots as `""` and map
/// empty strings back to `None` on load.
mod optional_slot_paths {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub(super) fn serialize<S>(slots: &[Option<String>], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let encoded: Vec<&str> = slots
            .iter()
            .map(|slot| slot.as_deref().unwrap_or(""))
            .collect();
        encoded.serialize(serializer)
    }

    pub(super) fn deserialize<'de, D>(deserializer: D) -> Result<Vec<Option<String>>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = Vec::<String>::deserialize(deserializer)?;
        Ok(raw
            .into_iter()
            .map(|slot| (!slot.is_empty()).then_some(slot))
            .collect())
    }
}

#[derive(Default, serde::Deserialize, serde::Serialize)]
struct CabinetsToml {
    #[serde(default)]
    cabinets: Vec<SavedCabinet>,
}

/// Format a 16-byte [`CabinetId`] as lowercase hex.
pub(crate) fn cabinet_hex(id: &[u8; 16]) -> String {
    let mut hex = String::with_capacity(32);
    for byte in id {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// Load saved multi-slot cabinet definitions from `<saves>/neogeo/cabinets.toml`.
pub(crate) fn load_cabinets(store_dir: &Path) -> Vec<SavedCabinet> {
    let path = store_dir.join(CABINETS_FILE);
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    toml::from_str::<CabinetsToml>(&text)
        .map(|doc| doc.cabinets)
        .unwrap_or_default()
}

/// Atomically persist multi-slot cabinet definitions to `<saves>/neogeo/cabinets.toml`.
pub(crate) fn save_cabinets(store_dir: &Path, cabinets: &[SavedCabinet]) -> io::Result<()> {
    fs::create_dir_all(store_dir)?;
    let doc = CabinetsToml {
        cabinets: cabinets.to_vec(),
    };
    let text = toml::to_string(&doc)
        .map_err(|e| io::Error::other(format!("Could not serialize cabinets: {e}")))?;
    let target = store_dir.join(CABINETS_FILE);
    let temp = store_dir.join(format!("{CABINETS_FILE}.tmp"));
    {
        let mut file = fs::File::create(&temp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
    }
    fs::rename(&temp, &target)
}

/// Allocate the next deterministic [`CabinetId`] (never collides with
/// [`DEFAULT_CABINET_ID`] = 1 or any existing cabinet in the store or config).
pub(crate) fn next_cabinet_id(store_dir: &Path, existing: &[SavedCabinet]) -> CabinetId {
    let mut max_id = u128::from_be_bytes(DEFAULT_CABINET_ID.0);
    for cab in existing {
        max_id = max_id.max(u128::from_be_bytes(cab.id));
    }
    let mut store = Store::new(FsFiles::new(store_dir.to_path_buf()));
    if let Ok(ids) = store.list_cabinets() {
        for id in ids {
            max_id = max_id.max(u128::from_be_bytes(id.0));
        }
    }
    CabinetId(max_id.saturating_add(1).to_be_bytes())
}

/// Staged launch payload for one Neo Geo AES/MVS cartridge session (single- or multi-slot).
pub(crate) struct NeoGeoStart {
    pub variant: NeoGeoBoardVariant,
    pub cabinet_id: CabinetId,
    pub controller: NeoGeoControllerKind,
    pub firmware: NeoGeoFirmware,
    pub bios_entry: Entry,
    pub bios_sha256: [u8; 32],
    pub cartridge: Option<ng_content::Cartridge>,
    /// Optional cartridges for slots `1..slot_count` on multi-slot MVS cabinets.
    pub extra_cartridges: Vec<Option<ng_content::Cartridge>>,
    pub dips: u8,
    pub fixed_clock: bool,
    pub run_ahead: Option<NonZeroU8>,
    pub store_dir: PathBuf,
    pub region_label: String,
    pub recipe_supported: bool,
    pub bios_policy: BiosChangePolicy,
}

impl NeoGeoStart {
    /// The 68000 program of the one game this start runs, which names its
    /// cheats: they write that program's work RAM. `None` with no cartridge,
    /// and in a cabinet with several games, where a code written for one
    /// would also run in the others.
    pub(crate) fn cheat_program(&self) -> Option<&[u8]> {
        let mut cartridges = self
            .cartridge
            .iter()
            .chain(self.extra_cartridges.iter().flatten());
        let only = cartridges.next()?;
        cartridges.next().is_none().then(|| only.p())
    }

    pub(crate) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
    ) -> io::Result<GameRuntime> {
        let variant = self.variant;
        let controller = self.controller;
        let board = variant.board();
        let cab_id = self.cabinet_id;
        let firmware = self.firmware.clone();
        let cat = recipe::builtin().ok();
        let core_cart = self.cartridge.as_ref().map(|c| c.to_core_cartridge(cat));
        let extra_carts: Vec<Option<_>> = self
            .extra_cartridges
            .iter()
            .map(|slot| slot.as_ref().map(|c| c.to_core_cartridge(cat)))
            .collect();
        let bios_sha256 = self.bios_sha256;
        let dips = self.dips;
        let fixed_clock = self.fixed_clock;
        let run_ahead = self.run_ahead;
        let dir = self.store_dir.clone();
        let bios_policy = self.bios_policy;
        let fw_class = firmware_class(self.bios_entry);
        let recipe_supported = self.recipe_supported;
        Runtime::spawn_neogeo(clock, options, move || {
            let mut store = Store::new(FsFiles::new(dir));
            let cabinet_id = (board == NeoGeoBoard::Mvs).then_some(cab_id);
            let card_id = variant.has_card_slot().then_some(DEFAULT_CARD_ID);
            let loaded = store.load(cabinet_id, card_id, &[]).map_err(|e| {
                io::Error::other(format!("Failed to load Neo Geo save store: {e:?}"))
            })?;
            let now_secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(FIXED_CALENDAR_UNIX, |d| d.as_secs());
            let rtc = if fixed_clock {
                NeoGeoRtcChoice::Fixed(NeoGeoCalendar::from_unix(FIXED_CALENDAR_UNIX))
            } else {
                NeoGeoRtcChoice::Host {
                    now: now_secs,
                    calendar: NeoGeoCalendar::from_unix(now_secs),
                }
            };
            let request = top_runtime::NeoGeoOpenRequest {
                board,
                bios_sha256,
                cabinet_id,
                card_id,
                loaded: &loaded,
                rtc,
                bios_policy,
                fit: variant.fit(),
                dips,
            };
            let start = top_runtime::neogeo_open_saves(&request)
                .map_err(|e| io::Error::other(format!("Failed to open Neo Geo saves: {e:?}")))?;
            let settings = ResolvedNeoGeoSettings {
                board,
                firmware_class: fw_class,
                rtc_origin: NeoGeoRtcOrigin::Default,
                recipe_supported,
                enhanced_options: false,
            };
            let mut session = if variant.spec().slots > 1 || !extra_carts.is_empty() {
                let mut all_carts = Vec::with_capacity(1 + extra_carts.len());
                all_carts.push(core_cart);
                all_carts.extend(extra_carts);
                NeoGeoSession::boot_slots_with_saves(
                    variant,
                    firmware,
                    &all_carts,
                    start,
                    &[],
                    settings,
                )
            } else {
                NeoGeoSession::boot_variant_with_controller_and_saves(
                    variant, controller, firmware, core_cart, start, settings,
                )
            }
            .map_err(|error| io::Error::other(error.to_string()))?;
            session.set_run_ahead(run_ahead);
            Ok(session)
        })
        .map(GameRuntime::new)
    }

    pub(crate) fn diagnostic_media(&self) -> crate::diagnostic_log::Media {
        use crate::diagnostic_log::{Firmware, Media};
        Media {
            system: NAME,
            region: Some(self.region_label.clone()),
            firmware: vec![Firmware::Known(
                format!("Neo Geo BIOS ({})", self.bios_entry.name),
                format!("SHA-1 {}", self.bios_entry.sha1),
            )],
            ..Media::default()
        }
    }
}

/// Pure bounded library probe for `.neo`, prepared images (`TOPNGPI\0`), or `.zip` archives.
pub(crate) struct ScanInfo {
    pub set: String,
    pub parent: Option<String>,
    pub support: String,
    pub aes_only: bool,
    pub title: String,
    pub year: Option<u16>,
    pub publisher: Option<String>,
}

/// The key a set's settings and saves are stored under.
pub(crate) fn settings_key(scan: &ScanInfo) -> String {
    format!("neogeo-{}", scan.set)
}

/// Identify a Neo Geo cartridge file for the library scanner without reading member ROM bytes.
pub(crate) fn scan_file(path: &Path) -> Option<ScanInfo> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)?;
    if ext == "neo" {
        let mut head = [0u8; 4096];
        let mut file = fs::File::open(path).ok()?;
        let n = file.read(&mut head).ok()?;
        if file_kind(&head[..n]) != FileKind::Neo {
            return None;
        }
        let stem = path.file_stem()?.to_string_lossy().into_owned();
        return Some(ScanInfo {
            set: stem.clone(),
            parent: None,
            support: "Identified".into(),
            aes_only: false,
            title: stem,
            year: None,
            publisher: None,
        });
    }
    if ext != "zip" {
        let mut head = [0u8; 8];
        let mut file = fs::File::open(path).ok()?;
        let n = file.read(&mut head).ok()?;
        if file_kind(&head[..n]) != FileKind::Prepared {
            return None;
        }
        let stem = path.file_stem()?.to_string_lossy().into_owned();
        return Some(ScanInfo {
            set: stem.clone(),
            parent: None,
            support: "Runnable".into(),
            aes_only: false,
            title: stem,
            year: None,
            publisher: None,
        });
    }
    let cat = recipe::builtin().ok()?;
    let inv = inventory::builtin().ok();
    let store = ZipStore::open(path).ok()?;
    let name = path.file_name()?.to_string_lossy();
    let collection = Collection::new(&name, &store);
    let mut loader = Importer::new(cat).with_devices(ng_content::SUPPORTED_DEVICES);
    if let Some(inv) = inv {
        loader = loader.with_inventory(inv);
    }
    if let Ok(resolved) = loader.identify(None, &collection) {
        let r = resolved.recipe;
        let inv_row = inv.and_then(|inv| inv.sets().iter().find(|s| s.set == r.set));
        let support = match r.support {
            recipe::Support::Runnable => "Runnable",
            recipe::Support::ListedOnly => "Listed only",
            recipe::Support::Refused => "Refused",
        };
        Some(ScanInfo {
            set: r.set.clone(),
            parent: r.parent.clone(),
            support: support.into(),
            aes_only: recipe_is_aes_only(&r.board),
            title: inv_row.map_or_else(|| r.set.clone(), |s| s.title.clone()),
            year: inv_row.and_then(|s| s.year.parse::<u16>().ok()),
            publisher: inv_row
                .filter(|s| !s.manufacturer.is_empty())
                .map(|s| s.manufacturer.clone()),
        })
    } else {
        // Only fall back to the inventory row when at least one archive entry
        // matches a catalogued member's size+CRC32 (avoids misclassifying
        // unrelated zips that happen to share a set stem name).
        let stem = path.file_stem()?.to_string_lossy().to_ascii_lowercase();
        let inv_row = inv?.sets().iter().find(|s| s.set == stem)?;
        let entries = ng_content::MemberStore::entries(&store);
        let matches_member = inv_row.members.iter().any(|member| {
            entries
                .iter()
                .any(|entry| entry.size == member.size && member.crc32 == Some(entry.crc32))
        });
        if !matches_member {
            return None;
        }
        Some(ScanInfo {
            set: inv_row.set.clone(),
            parent: inv_row.parent.clone(),
            support: "Listed only".into(),
            aes_only: false,
            title: inv_row.title.clone(),
            year: inv_row.year.parse::<u16>().ok(),
            publisher: (!inv_row.manufacturer.is_empty()).then(|| inv_row.manufacturer.clone()),
        })
    }
}

/// Load a Neo Geo cartridge from a prepared image, `.neo`, or `.zip` archive.
#[allow(clippy::result_large_err)] // Cold launch-error path.
fn load_cartridge(
    source: &Source,
    bios_dir: &Path,
) -> Result<(ng_content::Cartridge, bool, bool), Problem> {
    let path = &source.path;
    let cat = recipe::builtin().map_err(|e| {
        Problem::new(
            "Built-in Neo Geo recipe catalogue failed to load.",
            e.to_string(),
        )
    })?;
    let inv = inventory::builtin().ok();
    let mut loader = Importer::new(cat).with_devices(ng_content::SUPPORTED_DEVICES);
    if let Some(inv) = inv {
        loader = loader.with_inventory(inv);
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if ext == "zip" {
        let store = ZipStore::open(path).map_err(|e| {
            Problem::new(
                format!("Could not open {}: {e}", filename(path)),
                e.to_string(),
            )
        })?;
        let name = filename(path);
        let mut collection = Collection::new(&name, &store);
        let bios_zip = bios_dir.join("neogeo.zip");
        let bios_store = if bios_zip.is_file() {
            ZipStore::open(&bios_zip).ok()
        } else {
            None
        };
        let bios_dir_store = if bios_store.is_none() && bios_dir.is_dir() {
            DirStore::open(bios_dir).ok()
        } else {
            None
        };
        if let Some(ref zip) = bios_store {
            collection = collection.with_bios("neogeo.zip", zip);
        } else if let Some(ref dir) = bios_dir_store {
            collection = collection.with_bios("bios", dir);
        }
        let imported = loader.import_set(None, &collection).map_err(|e| {
            Problem::new(
                format!("Could not import {}: {e}", filename(path)),
                format!("{e:?}"),
            )
        })?;
        let (aes_only, supported) =
            cat.recipe(imported.cartridge.recipe())
                .map_or((false, false), |r| {
                    (
                        recipe_is_aes_only(&r.board),
                        r.support == recipe::Support::Runnable,
                    )
                });
        Ok((imported.cartridge, aes_only, supported))
    } else {
        let max_bytes = ng_content::MAX_IMAGE_BYTES + ng_content::neo_format::HEADER_BYTES as u64;
        let file = fs::File::open(path).map_err(|e| {
            Problem::new(
                format!("Could not read {}: {e}", filename(path)),
                e.to_string(),
            )
        })?;
        let mut bytes = Vec::new();
        file.take(max_bytes + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| {
                Problem::new(
                    format!("Could not read {}: {e}", filename(path)),
                    e.to_string(),
                )
            })?;
        if bytes.len() as u64 > max_bytes {
            return Err(Problem::new(
                format!(
                    "{} is too large to be a Neo Geo cartridge image.",
                    filename(path)
                ),
                format!("exceeds maximum image size of {max_bytes} bytes"),
            ));
        }
        let imported = loader.import_file(&bytes).map_err(|e| {
            Problem::new(
                format!("Could not import {}: {e}", filename(path)),
                format!("{e:?}"),
            )
        })?;
        let (aes_only, supported) =
            cat.recipe(imported.cartridge.recipe())
                .map_or((false, true), |r| {
                    (
                        recipe_is_aes_only(&r.board),
                        r.support == recipe::Support::Runnable,
                    )
                });
        Ok((imported.cartridge, aes_only, supported))
    }
}

/// Normalized audio-only cartridge regions for the Music tab (F-NG-MUSIC #956).
/// Contains `M1`, `V-A` and optional `V-B` only — no BIOS and no 68000 image.
pub(crate) struct CartridgeAudio {
    pub set: String,
    pub aes_only: bool,
    pub m1: std::sync::Arc<[u8]>,
    pub va: std::sync::Arc<[u8]>,
    pub vb: Option<std::sync::Arc<[u8]>>,
}

/// Extract normalized `M1 + V` audio regions from a Neo Geo cartridge without
/// loading any BIOS firmware or 68000/video data into the sound player.
#[allow(clippy::result_large_err)] // Cold launch-error path.
pub(crate) fn load_cartridge_audio(
    source: &Source,
    bios_dir: &Path,
) -> Result<CartridgeAudio, Problem> {
    let (cartridge, aes_only, _) = load_cartridge(source, bios_dir)?;
    let set = recipe::builtin()
        .ok()
        .and_then(|cat| cat.recipe(cartridge.recipe()).map(|r| r.set.clone()))
        .or_else(|| {
            source
                .path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "neogeo".into());
    Ok(CartridgeAudio {
        set,
        aes_only,
        m1: std::sync::Arc::from(cartridge.m1()),
        va: std::sync::Arc::from(cartridge.va()),
        vb: cartridge.vb().map(std::sync::Arc::from),
    })
}

/// Stage a Neo Geo AES/MVS cartridge for launch (modelled on `ngcd::stage`).
#[allow(clippy::too_many_lines)] // Stage firmware, media and saves for one cartridge launch.
pub(super) fn stage(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    _resolution: FamilyResolution,
) -> Result<Staged, Refusal> {
    let refuse = |problem| Refusal {
        source: Box::new(source.clone()),
        key: Some(key.clone()),
        choose_system: false,
        disc_choice: None,
        lynx_geometry: None,
        libretro_choice: None,
        a5200_scheme: None,
        nes_board: None,
        pce_order: None,
        a7800_board: None,
        problem: Box::new(problem),
    };
    let bios_dir = folders.path(DataFolder::Bios, config);
    let (cartridge, aes_only, recipe_supported) =
        load_cartridge(&source, &bios_dir).map_err(refuse)?;
    let controller = resolve_controller(config, &key).map_err(refuse)?;
    let (variant, is_auto) =
        resolve_variant_for_controller(config, &key, aes_only, controller).map_err(refuse)?;
    let board = variant.board();
    let bios_pref = option(config, &key, NEOGEO_BIOS_KEY).unwrap_or("auto");
    let region_pref = option(config, &key, NEOGEO_REGION_KEY).unwrap_or("auto");
    let row = firmware_row_for_controller(board, bios_pref, controller);
    let inventory = scan_folder(&bios_dir);
    let bios_path = pick_firmware_path(
        config,
        &inventory,
        row,
        Role::Bios,
        region_pref,
        bios_pref,
        controller,
    );
    let sm1_path = if board == NeoGeoBoard::Mvs {
        pick_firmware_path(
            config,
            &inventory,
            row,
            Role::Sm1,
            region_pref,
            bios_pref,
            controller,
        )
    } else {
        None
    };
    let sfix_path = if board == NeoGeoBoard::Mvs {
        pick_firmware_path(
            config,
            &inventory,
            row,
            Role::Sfix,
            region_pref,
            bios_pref,
            controller,
        )
    } else {
        None
    };
    let l0_path = pick_firmware_path(
        config,
        &inventory,
        row,
        Role::L0,
        region_pref,
        bios_pref,
        controller,
    );
    let resolved_fw = fw::load(
        row,
        Paths {
            bios: bios_path.as_deref(),
            sm1: sm1_path.as_deref(),
            sfix: sfix_path.as_deref(),
            l0: l0_path.as_deref(),
        },
    )
    .map_err(|diag| {
        let failing_path = match diag.role {
            Role::Bios => bios_path.as_deref(),
            Role::Sm1 => sm1_path.as_deref(),
            Role::Sfix => sfix_path.as_deref(),
            Role::L0 => l0_path.as_deref(),
        };
        refuse(firmware_problem(&diag, failing_path))
    })?;
    let core_fw = to_core_firmware(board, &resolved_fw.firmware)
        .map_err(|e| refuse(Problem::new(e.to_string(), "firmware conversion")))?;
    let bios_sha256: [u8; 32] = Sha256::digest(resolved_fw.firmware.bios()).into();
    let dips = dip_byte_for_controller(config, &key, controller);
    let fixed_clock = option(config, &key, NEOGEO_RTC_KEY) == Some("fixed");
    let run_ahead = option(config, &key, NEOGEO_RUN_AHEAD_KEY)
        .and_then(|v| v.parse::<u8>().ok())
        .and_then(NonZeroU8::new)
        .filter(|d| d.get() <= 2);
    let saves = folders.path(DataFolder::Saves, config);
    let store = store_dir(&saves);
    let region_label = match region_pref {
        "europe" => "Europe",
        "usa" => "USA",
        "japan" => "Japan",
        "asia" => "Asia",
        _ => "Auto (World / Europe)",
    }
    .to_owned();
    let state_stem = format!("neogeo-{key}");
    let files = crate::folders::GameFiles {
        save: store.clone(),
        slots: std::array::from_fn(|i| {
            folders
                .path(DataFolder::States, config)
                .join(format!("{state_stem}.slot{}.state", i + 1))
        }),
        notice: None,
    };
    let board_status = BoardStatus {
        short: variant.name().into(),
        full: format!(
            "Neo Geo {} ({}) · {} · {}.",
            variant.name(),
            match board {
                NeoGeoBoard::Mvs => "MVS",
                NeoGeoBoard::Aes => "AES",
            },
            resolved_fw.bios.name,
            region_label,
        ),
        source: if is_auto {
            BoardSource::Catalogue
        } else {
            BoardSource::Explicit
        },
        sms_profile: None,
    };
    let start = NeoGeoStart {
        variant,
        cabinet_id: DEFAULT_CABINET_ID,
        controller,
        firmware: core_fw,
        bios_entry: resolved_fw.bios,
        bios_sha256,
        cartridge: Some(cartridge),
        extra_cartridges: Vec::new(),
        dips,
        fixed_clock,
        run_ahead,
        store_dir: store,
        region_label,
        recipe_supported,
        bios_policy: BiosChangePolicy::Keep,
    };
    Ok(Staged {
        trace: crate::load_trace::Trace::default(),
        discovery: None,
        mdplus: None,
        mdplus_off: None,
        patch_title: None,
        source,
        key,
        files,
        board: board_status,
        family: Family::NeoGeo,
        svp_cartridge_boot: false,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::NeoGeo(Box::new(start)),
        save_enabled: false,
        bytes: Vec::new(),
    })
}

/// Stage a user-built multi-slot MVS cabinet (up to 6 games, one backup-RAM image per cabinet).
#[allow(clippy::too_many_lines)] // Stage all cabinet slots with their shared boot configuration.
pub(crate) fn stage_cabinet(
    config: &Config,
    folders: &Folders,
    cabinet: &SavedCabinet,
) -> Result<Staged, Refusal> {
    let key = format!("cabinet-{}", cabinet_hex(&cabinet.id));
    let source = cabinet
        .slots
        .iter()
        .find_map(Option::as_deref)
        .filter(|p| !p.is_empty())
        .map_or_else(
            || Source::file(Path::new(&format!("<empty-cabinet:{}>", cabinet.name))),
            |p| Source::file(Path::new(p)),
        );
    let refuse = |problem| Refusal {
        source: Box::new(source.clone()),
        key: Some(key.clone()),
        choose_system: false,
        disc_choice: None,
        lynx_geometry: None,
        libretro_choice: None,
        a5200_scheme: None,
        nes_board: None,
        pce_order: None,
        a7800_board: None,
        problem: Box::new(problem),
    };
    let Some(variant) = NeoGeoBoardVariant::from_key(&cabinet.variant) else {
        return Err(refuse(Problem::new(
            format!(
                "Unknown Neo Geo board variant \u{201c}{}\u{201d}.",
                cabinet.variant
            ),
            format!("unrecognized NeoGeoBoardVariant key {:?}", cabinet.variant),
        )));
    };
    if let Some(reason) = variant.unavailable_reason() {
        return Err(refuse(Problem::new(
            format!("Board {} is not available yet: {reason}.", variant.name()),
            format!("variant {} unavailable: {reason}", variant.key()),
        )));
    }
    if variant.board() != NeoGeoBoard::Mvs {
        return Err(refuse(Problem::new(
            "Only MVS boards can be used for multi-slot cabinets.",
            format!("expected MVS variant, got {}", variant.key()),
        )));
    }
    let slot_count = usize::from(variant.spec().slots);
    if cabinet.slots.len() > slot_count {
        return Err(refuse(Problem::new(
            format!(
                "Cabinet \u{201c}{}\u{201d} lists {} slots, but {} only has {slot_count}.",
                cabinet.name,
                cabinet.slots.len(),
                variant.name()
            ),
            "cabinet slot count exceeds board slot count",
        )));
    }
    let bios_dir = folders.path(DataFolder::Bios, config);
    let mut loaded_slots: Vec<Option<ng_content::Cartridge>> = Vec::with_capacity(slot_count);
    let mut all_supported = true;
    for slot_path in &cabinet.slots {
        match slot_path {
            None => loaded_slots.push(None),
            Some(p) if p.is_empty() => loaded_slots.push(None),
            Some(p) => {
                let (cart, _, supported) =
                    load_cartridge(&Source::file(Path::new(p)), &bios_dir).map_err(refuse)?;
                all_supported &= supported;
                loaded_slots.push(Some(cart));
            }
        }
    }
    while loaded_slots.len() < slot_count {
        loaded_slots.push(None);
    }
    let mut iter = loaded_slots.into_iter();
    let slot0 = iter.next().flatten();
    let extra_cartridges: Vec<Option<ng_content::Cartridge>> = iter.collect();
    let bios_pref = option(config, &key, NEOGEO_BIOS_KEY).unwrap_or("auto");
    let region_pref = option(config, &key, NEOGEO_REGION_KEY).unwrap_or("auto");
    let inventory = scan_folder(&bios_dir);
    let controller = NeoGeoControllerKind::Standard;
    let bios_path = pick_firmware_path(
        config,
        &inventory,
        Row::Mvs,
        Role::Bios,
        region_pref,
        bios_pref,
        controller,
    );
    let sm1_path = pick_firmware_path(
        config,
        &inventory,
        Row::Mvs,
        Role::Sm1,
        region_pref,
        bios_pref,
        controller,
    );
    let sfix_path = pick_firmware_path(
        config,
        &inventory,
        Row::Mvs,
        Role::Sfix,
        region_pref,
        bios_pref,
        controller,
    );
    let l0_path = pick_firmware_path(
        config,
        &inventory,
        Row::Mvs,
        Role::L0,
        region_pref,
        bios_pref,
        controller,
    );
    let resolved_fw = fw::load(
        Row::Mvs,
        Paths {
            bios: bios_path.as_deref(),
            sm1: sm1_path.as_deref(),
            sfix: sfix_path.as_deref(),
            l0: l0_path.as_deref(),
        },
    )
    .map_err(|diag| {
        let failing_path = match diag.role {
            Role::Bios => bios_path.as_deref(),
            Role::Sm1 => sm1_path.as_deref(),
            Role::Sfix => sfix_path.as_deref(),
            Role::L0 => l0_path.as_deref(),
        };
        refuse(firmware_problem(&diag, failing_path))
    })?;
    let core_fw = to_core_firmware(NeoGeoBoard::Mvs, &resolved_fw.firmware)
        .map_err(|e| refuse(Problem::new(e.to_string(), "firmware conversion")))?;
    let bios_sha256: [u8; 32] = Sha256::digest(resolved_fw.firmware.bios()).into();
    let dips = dip_byte(config, &key);
    let fixed_clock = option(config, &key, NEOGEO_RTC_KEY) == Some("fixed");
    let run_ahead = option(config, &key, NEOGEO_RUN_AHEAD_KEY)
        .and_then(|v| v.parse::<u8>().ok())
        .and_then(NonZeroU8::new)
        .filter(|d| d.get() <= 2);
    let saves = folders.path(DataFolder::Saves, config);
    let store = store_dir(&saves);
    let region_label = match region_pref {
        "europe" => "Europe",
        "usa" => "USA",
        "japan" => "Japan",
        "asia" => "Asia",
        _ => "Auto (World / Europe)",
    }
    .to_owned();
    let state_stem = format!("neogeo-{key}");
    let files = crate::folders::GameFiles {
        save: store.clone(),
        slots: std::array::from_fn(|i| {
            folders
                .path(DataFolder::States, config)
                .join(format!("{state_stem}.slot{}.state", i + 1))
        }),
        notice: None,
    };
    let board_status = BoardStatus {
        short: format!("{} · {}", cabinet.name, variant.name()),
        full: format!(
            "Neo Geo {} ({slot_count}-slot MVS) · {} · {}.",
            variant.name(),
            resolved_fw.bios.name,
            region_label,
        ),
        source: BoardSource::Explicit,
        sms_profile: None,
    };
    let start = NeoGeoStart {
        variant,
        cabinet_id: CabinetId(cabinet.id),
        controller,
        firmware: core_fw,
        bios_entry: resolved_fw.bios,
        bios_sha256,
        cartridge: slot0,
        extra_cartridges,
        dips,
        fixed_clock,
        run_ahead,
        store_dir: store,
        region_label,
        recipe_supported: all_supported,
        bios_policy: BiosChangePolicy::Keep,
    };
    Ok(Staged {
        trace: crate::load_trace::Trace::default(),
        discovery: None,
        mdplus: None,
        mdplus_off: None,
        patch_title: None,
        source,
        key,
        files,
        board: board_status,
        family: Family::NeoGeo,
        svp_cartridge_boot: false,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::NeoGeo(Box::new(start)),
        save_enabled: false,
        bytes: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_auto_selects_mv1_or_aes_for_aes_only_and_refuses_unavailable() {
        let mut config = Config::default();
        assert_eq!(
            resolve_variant(&config, "game", false).unwrap(),
            (NeoGeoBoardVariant::Mv1, true)
        );
        assert_eq!(
            resolve_variant(&config, "game", true).unwrap(),
            (NeoGeoBoardVariant::Aes, true)
        );
        config.game_boards.insert("game".into(), "aes-pal".into());
        let problem = resolve_variant(&config, "game", false).unwrap_err();
        assert!(problem.summary.contains("AES-PAL"));
        assert!(problem.summary.contains("not available"));
    }

    #[test]
    fn dip_byte_encodes_active_low_switches() {
        let mut config = Config::default();
        assert_eq!(dip_byte(&config, "game"), 0xFF);
        config
            .options
            .insert(NEOGEO_DIP_FREE_PLAY_KEY.into(), "on".into());
        assert_eq!(dip_byte(&config, "game"), !0x40);
        config
            .options
            .insert(NEOGEO_DIP_SETTING_KEY.into(), "on".into());
        assert_eq!(dip_byte(&config, "game"), !0x41);
    }

    #[test]
    fn bios_keys_round_trip_all_four_roles() {
        for role in Role::ALL {
            assert_eq!(bios_role(bios_key(role)), Some(role));
        }
        assert_eq!(bios_role("unknown"), None);
    }

    #[test]
    fn crop_304_defaults_off_and_honors_per_game_override() {
        let mut config = Config::default();
        assert!(!crop_304_enabled(&config, Some("game")));
        config
            .options
            .insert(NEOGEO_CROP_304_KEY.into(), "on".into());
        assert!(crop_304_enabled(&config, Some("game")));
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(NEOGEO_CROP_304_KEY.into(), "off".into());
        assert!(!crop_304_enabled(&config, Some("game")));
    }

    #[test]
    fn saved_cabinets_round_trip_and_allocate_monotonic_ids() {
        let dir = tempfile::tempdir().unwrap();
        let store_path = dir.path().join("neogeo");
        assert!(load_cabinets(&store_path).is_empty());
        let id1 = next_cabinet_id(&store_path, &[]);
        assert_eq!(u128::from_be_bytes(id1.0), 2);
        let cab1 = SavedCabinet {
            id: id1.0,
            name: "4-slot demo".into(),
            variant: "mv-4f".into(),
            slots: vec![Some("/games/a.zip".into()), None, None, None],
        };
        save_cabinets(&store_path, std::slice::from_ref(&cab1)).unwrap();
        let loaded = load_cabinets(&store_path);
        assert_eq!(loaded, vec![cab1]);
        let id2 = next_cabinet_id(&store_path, &loaded);
        assert_eq!(u128::from_be_bytes(id2.0), 3);
        let cab_full = SavedCabinet {
            id: id2.0,
            name: "2-slot full".into(),
            variant: "mv-2f".into(),
            slots: vec![Some("/games/a.zip".into()), Some("/games/b.zip".into())],
        };
        let cab_empty = SavedCabinet {
            id: next_cabinet_id(&store_path, &[loaded[0].clone(), cab_full.clone()]).0,
            name: "4-slot empty".into(),
            variant: "mv-4f".into(),
            slots: vec![None, None, None, None],
        };
        let all = vec![loaded[0].clone(), cab_full, cab_empty];
        save_cabinets(&store_path, &all).unwrap();
        assert_eq!(load_cabinets(&store_path), all);
    }

    #[test]
    fn special_controllers_resolve_auto_board_firmware_row_and_default_dips() {
        let mut config = Config::default();
        assert_eq!(
            resolve_controller(&config, "g").unwrap(),
            NeoGeoControllerKind::Standard
        );
        config
            .options
            .insert(NEOGEO_CONTROLLER_KEY.into(), "irrmaze".into());
        let irr = resolve_controller(&config, "g").unwrap();
        assert_eq!(irr, NeoGeoControllerKind::IrrMaze);
        assert_eq!(
            resolve_variant_for_controller(&config, "g", false, irr).unwrap(),
            (NeoGeoBoardVariant::Mv1B, true)
        );
        assert_eq!(
            firmware_row_for_controller(NeoGeoBoard::Mvs, "auto", irr),
            Row::MvsGame
        );
        config.game_boards.insert("g".into(), "mv-1".into());
        assert!(resolve_variant_for_controller(&config, "g", false, irr).is_err());

        config.game_boards.clear();
        config
            .options
            .insert(NEOGEO_CONTROLLER_KEY.into(), "kizuna4p".into());
        let kiz = resolve_controller(&config, "g").unwrap();
        assert_eq!(
            resolve_variant_for_controller(&config, "g", false, kiz).unwrap(),
            (NeoGeoBoardVariant::Mv1B, true)
        );
        assert_eq!(
            dip_byte_for_controller(&config, "g", kiz),
            !top_session::NEOGEO_DIP_CABINET
        );

        config
            .options
            .insert(NEOGEO_CONTROLLER_KEY.into(), "mahjong".into());
        let mj = resolve_controller(&config, "g").unwrap();
        assert_eq!(
            dip_byte_for_controller(&config, "g", mj),
            !top_session::NEOGEO_DIP_MAHJONG
        );
        config.game_boards.insert("g".into(), "mv-1fz".into());
        assert!(resolve_variant_for_controller(&config, "g", false, mj).is_err());
    }

    /// Draw the presenter's picture into a 640 x 448 screenshot.
    fn draw_picture(presenter: &mut crate::presenter::Presenter<top_gfx::reference::Reference>) {
        let ui = top_ui::UiBridge::default().run(
            top_ui::UiInput {
                size: [640, 448],
                scale: 1.,
                time: 0.,
                focused: true,
            },
            [],
            |_| {},
        );
        let rect = Some(top_gfx::Rect {
            x: 0,
            y: 0,
            width: 640,
            height: 448,
        });
        presenter
            .draw([640, 448], rect, ui, top_gfx::Vsync::Off, None, None)
            .unwrap();
    }

    /// The desktop launch path with real media: stage, spawn and run fields on an
    /// MVS and on an AES, without a window or a playback device.
    ///
    /// `TOP_NEOGEO_BIOS_DIR` is a folder with the loose firmware images and
    /// `TOP_NEOGEO_IMAGE` a `.neo` file. `TOP_NEOGEO_FIELDS` sets the run length.
    /// `TOP_NEOGEO_DUMP` is a folder that receives one PNG picture every 100 fields.
    #[test]
    #[ignore = "requires private media in TOP_NEOGEO_BIOS_DIR and TOP_NEOGEO_IMAGE"]
    fn a_real_cartridge_launches_and_runs_on_both_boards() {
        use std::collections::BTreeSet;
        use top_runtime::{Command, Event};

        let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
        let bios = var("TOP_NEOGEO_BIOS_DIR").expect("TOP_NEOGEO_BIOS_DIR");
        let image = var("TOP_NEOGEO_IMAGE").expect("TOP_NEOGEO_IMAGE");
        let dump = var("TOP_NEOGEO_DUMP");
        let fields: u32 = std::env::var("TOP_NEOGEO_FIELDS")
            .map_or(600, |value| value.parse().expect("TOP_NEOGEO_FIELDS"));
        let set = scan_file(&image).expect("a Neo Geo image").set;
        for choice in ["mv-1", "aes"] {
            let root = tempfile::tempdir().unwrap();
            let mut config = Config::default();
            config.bios.insert(
                "folder".into(),
                toml::Value::String(bios.display().to_string()),
            );
            config
                .game_boards
                .insert(format!("neogeo-{set}"), choice.into());
            let staged =
                crate::launch::stage(&config, root.path(), &image).unwrap_or_else(|refusal| {
                    panic!(
                        "{choice}: {} {}",
                        refusal.problem.summary, refusal.problem.detail
                    )
                });
            println!("{choice}: {}", staged.board.full);
            let mut game = staged
                .spawn(
                    top_runtime::MonotonicClock::default(),
                    RuntimeOptions::default(),
                )
                .unwrap_or_else(|refusal| {
                    panic!(
                        "{choice}: {} {}",
                        refusal.problem.summary, refusal.problem.detail
                    )
                });
            let mut presenter =
                crate::presenter::Presenter::new(top_gfx::reference::Reference::default());
            let mut pictures = BTreeSet::new();
            let mut most_colours = 0;
            let mut events = Vec::new();
            for field in 1..=fields {
                let before = game.runtime.status().cut.edge;
                crate::launch::tests::command(&mut game, Command::RunField);
                game.drain(&mut events);
                for event in events.drain(..) {
                    if let Event::Stopped(reason) = event {
                        panic!("{choice}: stopped at field {field}: {reason:?}");
                    }
                }
                assert!(game.runtime.status().cut.edge > before, "{choice} {field}");
                presenter.take(&mut game.frames);
                let Some(picture) = &presenter.picture else {
                    continue;
                };
                let frame = picture.as_frame();
                pictures.insert(Sha256::digest(frame.pixels).to_vec());
                if field % 100 == 0 {
                    let step = match frame.format {
                        top_host_api::PixelFormat::Xrgb8888 => 4,
                        _ => 2,
                    };
                    let colours: BTreeSet<_> = frame.pixels.chunks_exact(step).collect();
                    most_colours = most_colours.max(colours.len());
                    println!(
                        "{choice}: field {field}, {}x{}, {} colours, {} pictures",
                        frame.width,
                        frame.height,
                        colours.len(),
                        pictures.len()
                    );
                    if let Some(dump) = &dump {
                        draw_picture(&mut presenter);
                        fs::write(
                            dump.join(format!("{choice}-{field:05}.png")),
                            presenter.screenshot_png().unwrap(),
                        )
                        .unwrap();
                    }
                }
            }
            println!("{choice}: digests {:?}", game.runtime.status().digests);
            game.runtime.shutdown().unwrap();
            assert!(pictures.len() > 10, "{choice}: the picture never changes");
            assert!(most_colours > 4, "{choice}: only {most_colours} colours");
        }
    }
}
