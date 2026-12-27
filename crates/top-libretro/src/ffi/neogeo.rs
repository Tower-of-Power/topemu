// SPDX-License-Identifier: MPL-2.0
//! Neo Geo AES and MVS cartridge adapter for the libretro core (`tower_neogeo`,
//! issue #968, ADR-0021).
//!
//! # Overview
//!
//! Reuses `top-libretro`'s shared ABI plumbing (`Environment`, `Audio`,
//! `Delivery`, `Deinterlacer`, `state`, `memory::Mirror`, `options`, `message`,
//! `ext`) without forking a separate copy. Until the repository splits its
//! libretro target into per-system binaries (`tower_ngcd`, `tower_ngp`,
//! `tower_nes`, `tower_neogeo`), Neo Geo AES/MVS rides inside `top-libretro`
//! alongside Mega Drive, 32X, Master System/Game Gear/SG-1000/SC-3000, and
//! Neo Geo CD; `crates/top-libretro/info/tower_neogeo.info` carries the
//! per-system core metadata.
//!
//! # Core options
//!
//! Options reuse [`top_session::neogeo_option_schema`] so keys, labels,
//! descriptions, defaults, and DIP classes match the desktop frontend
//! (F-NG-DESK, PR #1252):
//!
//! - `top_neogeo_system`: `auto` | `neogeo` (allows empty-console boot when
//!   set to `neogeo` with no content, matching `top_ngcd_system`).
//! - `neogeo_board`: `auto` | all 18 [`BoardVariant`] rows (MV-1 default, or
//!   AES for AES-only recipes; unavailable rows refuse launch with their spec
//!   reason).
//! - `neogeo_region`: `auto` | `europe` | `usa` | `japan` | `asia`.
//! - `neogeo_bios`: `auto` | `stock` | `universe` | `debug` (advertised with
//!   `EnhancementClass::MachineAltering` at the libretro option layer so
//!   Universe/debug choices stay outside Hardcore, matching `top_ngcd_bios`).
//! - `neogeo_rtc`: `host` | `fixed` (where the MVS calendar starts; ignored on
//!   AES). This library knows no time zone, so a new cabinet starts at UTC.
//! - Boot-class MVS DIPs (next load): `neogeo_dip_setting` (SW1),
//!   `neogeo_dip_chutes` (SW2), `neogeo_dip_controller` (SW3),
//!   `neogeo_dip_comm_id` (SW4–5), `neogeo_dip_link` (SW6).
//! - Live-class MVS DIPs (applied immediately): `neogeo_dip_free_play` (SW7),
//!   `neogeo_dip_freeze` (SW8).
//! - `neogeo_run_ahead`: `0` | `1` | `2` (refused under an active integrity
//!   claim).
//! - `neogeo_crop_304`: `off` | `on` (presentation-only 304-pixel horizontal
//!   crop trimming 8 px per side; core raster, timing, and digests stay
//!   unchanged per ADR-0005).
//!
//! # Save interfaces and memory maps
//!
//! - `RETRO_MEMORY_SYSTEM_RAM` (id 2, 64 KiB, export-only): 68000 work RAM
//!   (`$100000..=$10FFFF`), populated through the side-effect-free
//!   [`NeoGeoSession::read_achievement_memory`] path (`addrspace: null`,
//!   `RETRO_MEMDESC_SYSTEM_RAM | RETRO_MEMDESC_BIGENDIAN | RETRO_MEMDESC_CONST`).
//! - `RETRO_MEMORY_SAVE_RAM` (id 0, 2 KiB on boards with a card slot): JEIDA
//!   memory card (`addrspace: "SRAM"`, `start: 0`, `len: 2048`). Host writes
//!   import into the session unless persistence is detached (foreign restore
//!   or store conflict). Empty (0 bytes) on boards without a card slot.
//! - [`BACKUP_RAM_ID`] (id `0x102`, 64 KiB, MVS only): battery-backed cabinet
//!   RAM (`addrspace: "BACKUP"`, `start: 0xD00000`, `len: 65536`,
//!   `RETRO_MEMDESC_SAVE_RAM | RETRO_MEMDESC_CONST`).
//! - When the frontend supplies a save directory, the transactional
//!   [`top_session::neogeo_persist`] store under `<save_dir>/neogeo/` persists
//!   the MVS backup RAM, uPD4990A battery snapshot, 2 KiB memory card, and
//!   cartridge battery RAM from confirmed retained cuts only.
//!
//! # Behaviour and quirks
//!
//! 1. **NGCD content override preserved.** `top-libretro-host`'s NGCD test
//!    asserts that `RETRO_ENVIRONMENT_SET_CONTENT_INFO_OVERRIDE` publishes
//!    exactly `[cue|chd|iso, null]` and that `retro_get_system_info`'s
//!    `valid_extensions` keeps its existing string (`f_sms_lr1.rs`). Neo Geo
//!    content is therefore detected inside `load_content` by option, `.neo` /
//!    `.zip` extension, or `NEO\x01` / `TOPNGPI\0` magic without altering those
//!    pinned tables until the per-system core split.
//! 2. **AES firmware roles.** AES rows load `BIOS` and `L0` only and never open
//!    or require `SM1` or `SFIX` (S-NG-SYS quirk 12).
//! 3. **Tightly packed crop buffer.** When `neogeo_crop_304` is enabled, the
//!    middle 304 pixels of each line are copied into a contiguous `304 * 4` pitch buffer
//!    so frontends that read `height * pitch` linearly never overrun the frame
//!    slice.
//! 4. **`RC_CONSOLE_ARCADE` (27) has no built-in region table in `rcheevos`
//!    v12.5.0.** `RetroAchievements` byte order for published arcade sets
//!    remains unconfirmed; `Work` stays raw ascending guest big-endian bytes,
//!    matching `crates/top-session/src/neogeo/achievements.rs`.
//! 5. **Combined MVS coin mask.** Both ports' `L` buttons are merged into a
//!    single `Input::Coins` event per frame so port 1 never overwrites port 0's
//!    coin bit.
//!
//! # Known unknowns
//!
//! - `U-2408` — System-type and slot-count sense bits
//! - `U-2410` — BIOS role matrix per board and 512 KiB MV-1C BIOS
//! - `U-2412` — Debug DIPs and the development BIOS
//! - `U-2440` — Missing MV-1T / MV-1ACH specs and MV-6F details
//!
//! # References
//!
//! 1. `docs/adr/0021-neo-geo-cartridge-family.md` (family, firmware, grids,
//!    persistence, and integrity contracts).
//! 2. `crates/top-session/src/neogeo.rs:80-417` (option schema, keys, DIP
//!    classes, and session API, PR #1241 / PR #1252).
//! 3. `crates/top-session/src/neogeo_persist/mod.rs:1-140` (transactional
//!    durable store, PR #1218).
//! 4. `apps/top-app/src/launch/neogeo.rs:51-645,758-960` (board resolution,
//!    firmware scanning, `FsFiles`, DIP byte, and content import, PR #1252).
//! 5. `crates/top-libretro/src/ffi/ngcd.rs:1-773` (shared libretro adapter
//!    precedent inside `top-libretro`).

use std::{
    fs,
    io::{self, Read, Write},
    num::NonZeroU8,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};
use top_content::{
    firmware::neogeo::{self as fw, Cause, Class, Diagnostic, Entry, Paths, Role, Row},
    neogeo::{
        self as ng_content, Collection, DirStore, FileKind, Importer, ZipStore, file_kind,
        inventory, recipe,
    },
};
use top_core::neogeo::prelude::*;
use top_core::{
    System,
    neogeo::{
        Board, BoardVariant, CabinetBoot, CardBoot, Firmware, VIDEO_HEIGHT, VIDEO_PAL_HEIGHT,
        VIDEO_WIDTH, mvs::BACKUP_RAM_BASE,
    },
};
use top_host_api::clock::{ClockChoice, HostInstant};
use top_host_api::{
    CoreSession, EffectKind, EnhancementClass, FrameRef, HostEvent, HostEventKind, OptionDef,
    OptionValue,
};
use top_session::neogeo_persist::{
    BiosChangePolicy, CabinetId, CardId, FileError, Files, Pumped, Store,
};
use top_session::{
    NEOGEO_ACHIEVEMENT_GUEST_BASE, NEOGEO_ACHIEVEMENT_LEN, NEOGEO_BIOS_KEY, NEOGEO_BOARD_KEY,
    NEOGEO_CROP_304_KEY, NEOGEO_DIP_CABINET, NEOGEO_DIP_CHUTES_KEY, NEOGEO_DIP_COMM_ID_KEY,
    NEOGEO_DIP_CONTROLLER_KEY, NEOGEO_DIP_FREE_PLAY, NEOGEO_DIP_FREE_PLAY_KEY, NEOGEO_DIP_FREEZE,
    NEOGEO_DIP_FREEZE_KEY, NEOGEO_DIP_LINK_ENABLE, NEOGEO_DIP_LINK_ID, NEOGEO_DIP_LINK_KEY,
    NEOGEO_DIP_MAHJONG, NEOGEO_DIP_SETTING_KEY, NEOGEO_DIP_SETTING_MODE, NEOGEO_FIXED_CLOCK,
    NEOGEO_REGION_KEY, NEOGEO_RTC_KEY, NEOGEO_RUN_AHEAD_KEY, NeoGeoFirmwareClass,
    NeoGeoOpenRequest, NeoGeoRtcSeed, NeoGeoSession, ResolvedNeoGeoSettings, neogeo_open_saves,
    neogeo_option_schema,
};

use super::{Core, Environment, Session, abi, message, ngcd, options};

/// Explicit system selector key (mirrors `top_ngcd_system`).
pub(super) const SYSTEM: &str = "top_neogeo_system";
/// Custom libretro memory ID for 64 KiB MVS battery-backed RAM (adjacent to
/// `xband::GAME_SAVE_ID = 0x101`).
pub(super) const BACKUP_RAM_ID: u32 = 0x102;
/// Canonical 68000 work RAM base (`$100000..=$10FFFF`).
pub(super) const WORK_RAM_START: usize = NEOGEO_ACHIEVEMENT_GUEST_BASE as usize;
/// Canonical 68000 work RAM length (64 KiB).
pub(super) const WORK_RAM_LEN: usize = NEOGEO_ACHIEVEMENT_LEN as usize;
/// MVS battery-backed cabinet RAM base (`$D00000..=$D0FFFF`).
pub(super) const BACKUP_RAM_START: usize = BACKUP_RAM_BASE as usize;
/// Presentation-only 304-px horizontal crop width (trims 8 px per side).
const CROP_WIDTH: usize = 304;
const CROP_MARGIN_PX: usize = (VIDEO_WIDTH - CROP_WIDTH) / 2;

/// Default host-assigned MVS cabinet instance ID (matches DESK PR #1252).
const DEFAULT_CABINET_ID: CabinetId = CabinetId([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
/// Default memory card user object ID (matches DESK PR #1252).
const DEFAULT_CARD_ID: CardId = CardId([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);

/// Transactional persistence store rooted at `<save_dir>/neogeo/`.
pub(super) type PersistStore = Store<FsFiles>;

/// Host filesystem adapter implementing `top_session::neogeo_persist::Files`.
pub(super) struct FsFiles {
    dir: PathBuf,
}

impl FsFiles {
    fn new(dir: PathBuf) -> Self {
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

/// Core option definitions exported for Neo Geo AES/MVS.
pub(super) fn definitions() -> Vec<OptionDef> {
    let mut board_values = Vec::with_capacity(BoardVariant::ALL.len() + 1);
    board_values.push(OptionValue {
        key: "auto".into(),
        label: "Auto (MV-1, or AES for AES-only sets)".into(),
    });
    for variant in BoardVariant::ALL {
        let label = match variant.unavailable_reason() {
            Some(_) => format!("{} (Unavailable)", variant.name()),
            None => format!(
                "{} ({})",
                variant.name(),
                match variant.board() {
                    Board::Mvs => "MVS",
                    Board::Aes => "AES",
                }
            ),
        };
        board_values.push(OptionValue {
            key: variant.key().into(),
            label,
        });
    }
    let mut defs = vec![
        OptionDef {
            key: SYSTEM.into(),
            label: "Neo Geo cartridge system".into(),
            description: "Set to Neo Geo AES/MVS to boot an empty console or force Neo Geo import."
                .into(),
            category: Some("general".into()),
            values: vec![
                OptionValue {
                    key: "auto".into(),
                    label: "Auto".into(),
                },
                OptionValue {
                    key: "neogeo".into(),
                    label: "Neo Geo AES/MVS".into(),
                },
            ],
            default: "auto".into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        },
        OptionDef {
            key: NEOGEO_BOARD_KEY.into(),
            label: "Neo Geo board".into(),
            description: "Hardware board variant. Auto picks MV-1, or AES for AES-only sets."
                .into(),
            category: Some("general".into()),
            values: board_values,
            default: "auto".into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        },
    ];
    let (_, mut session_defs) = neogeo_option_schema();
    for def in &mut session_defs {
        // Universe/debug choices are refused under Hardcore (ADR-0022 §4),
        // matching `top_ngcd_bios`.
        if def.key == NEOGEO_BIOS_KEY {
            def.enhancement = Some(EnhancementClass::MachineAltering);
        }
    }
    defs.extend(session_defs);
    defs
}

/// Whether `content` should be dispatched to the Neo Geo AES/MVS loader.
///
/// `.zip` archives are only claimed when a readable path identifies against
/// the built-in Neo Geo catalogue or inventory (so unrelated zipped content
/// still falls through to `identify_family`). When `top_neogeo_system` is set
/// to `neogeo`, `ngcd.rs` routes directly to `load_neogeo` regardless.
pub(super) fn is_neogeo_content(content: &ngcd::Content<'_>) -> bool {
    let ext = content
        .extension
        .as_deref()
        .or_else(|| content.path.as_deref()?.extension()?.to_str())
        .unwrap_or_default();
    if ext.eq_ignore_ascii_case("neo") {
        return true;
    }
    if matches!(
        file_kind(&content.bytes[..content.bytes.len().min(8)]),
        FileKind::Neo | FileKind::Prepared
    ) {
        return true;
    }
    if ext.eq_ignore_ascii_case("zip")
        && let Some(path) = content.path.as_deref().filter(|p| p.is_file())
    {
        return is_neogeo_zip(path);
    }
    false
}

fn is_neogeo_zip(path: &Path) -> bool {
    let Ok(cat) = recipe::builtin() else {
        return false;
    };
    let Ok(store) = ZipStore::open(path) else {
        return false;
    };
    let name = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy();
    let collection = Collection::new(&name, &store);
    let mut loader = Importer::new(cat).with_devices(ng_content::SUPPORTED_DEVICES);
    if let Ok(inv) = inventory::builtin() {
        loader = loader.with_inventory(inv);
    }
    !matches!(
        loader.identify(None, &collection),
        Err(ng_content::ImportError::NotIdentified)
    )
}

/// Whether the presentation-only 304-px horizontal crop is enabled.
pub(super) fn crop_304_enabled(environment: Environment) -> bool {
    options::variable(environment, NEOGEO_CROP_304_KEY).as_deref() == Some("on")
}

/// Pack the middle 304 pixels of every NTSC or PAL line into `scratch`.
/// Leave frames with an unexpected layout untouched.
pub(super) fn crop_304<'a>(frame: FrameRef<'a>, scratch: &'a mut Vec<u8>) -> FrameRef<'a> {
    let height = frame.height as usize;
    if frame.width as usize != VIDEO_WIDTH
        || !matches!(height, VIDEO_HEIGHT | VIDEO_PAL_HEIGHT)
        || frame.format != top_host_api::PixelFormat::Xrgb8888
    {
        return frame;
    }
    let src_pitch = frame.pitch as usize;
    let dst_pitch = CROP_WIDTH * 4;
    let x_offset = CROP_MARGIN_PX * 4;
    let required = height.saturating_mul(src_pitch);
    if frame.pixels.len() < required || src_pitch < x_offset + dst_pitch {
        return frame;
    }
    scratch.resize(height * dst_pitch, 0);
    for (row_idx, dst_row) in scratch.chunks_exact_mut(dst_pitch).enumerate() {
        let src_start = row_idx * src_pitch + x_offset;
        dst_row.copy_from_slice(&frame.pixels[src_start..src_start + dst_pitch]);
    }
    FrameRef {
        pixels: scratch.as_slice(),
        #[allow(clippy::cast_possible_truncation)] // CROP_WIDTH is 304.
        width: CROP_WIDTH as u32,
        pitch: u32::try_from(dst_pitch).unwrap_or(frame.pitch),
        ..frame
    }
}

/// Build the active-low MVS hard DIP byte from libretro core options
/// (0 = switch ON, 1 = OFF; mirrors `apps/top-app/src/launch/neogeo.rs`).
pub(super) fn dip_byte(environment: Environment) -> u8 {
    let on = |key| options::variable(environment, key).as_deref() == Some("on");
    let mut byte = 0xffu8;
    if on(NEOGEO_DIP_SETTING_KEY) {
        byte &= !NEOGEO_DIP_SETTING_MODE;
    }
    if on(NEOGEO_DIP_CHUTES_KEY) {
        byte &= !NEOGEO_DIP_CABINET;
    }
    if on(NEOGEO_DIP_CONTROLLER_KEY) {
        byte &= !NEOGEO_DIP_MAHJONG;
    }
    let comm_id = options::variable(environment, NEOGEO_DIP_COMM_ID_KEY)
        .and_then(|s| s.parse::<u8>().ok())
        .unwrap_or(0)
        & 0x03;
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

fn recipe_is_aes_only(board_token: &str) -> bool {
    let lower = board_token.to_ascii_lowercase();
    lower.contains("aes-only") || lower == "aes"
}

fn resolve_variant(raw: Option<&str>, aes_only: bool) -> Result<BoardVariant, String> {
    let raw = raw.unwrap_or("auto");
    if raw == "auto" {
        return Ok(if aes_only {
            BoardVariant::Aes
        } else {
            BoardVariant::Mv1
        });
    }
    let Some(variant) = BoardVariant::from_key(raw) else {
        return Err(format!(
            "Unknown Neo Geo board variant '{raw}'. Choose Auto or a listed board in Core Options."
        ));
    };
    if let Some(reason) = variant.unavailable_reason() {
        return Err(format!(
            "Neo Geo board {} is not available yet: {reason}.",
            variant.name()
        ));
    }
    Ok(variant)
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

fn pick_firmware_path(
    inventory: &[(Entry, PathBuf)],
    row: Row,
    role: Role,
    region: &str,
    bios_pref: &str,
) -> Option<PathBuf> {
    let accepted = fw::accepted(row, role);
    for want in &accepted {
        if role == Role::Bios && (!bios_matches(*want, bios_pref) || !region_matches(*want, region))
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
}

fn format_firmware_diagnostic(diagnostic: &Diagnostic) -> String {
    let cause = match &diagnostic.cause {
        Cause::Missing => format!(
            "Missing Neo Geo {} image for {}.",
            diagnostic.role.name(),
            diagnostic.row.name()
        ),
        Cause::WrongLength { observed_len } => format!(
            "Neo Geo {} image is {observed_len} bytes, which is not a valid size.",
            diagnostic.role.name()
        ),
        Cause::UnknownHash { observed_sha1, .. } => format!(
            "Unrecognized SHA-1 {observed_sha1} for Neo Geo {}.",
            diagnostic.role.name()
        ),
        Cause::WrongRole { observed } => format!(
            "File is Neo Geo {} ({}), not {}.",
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
    format!(
        "{cause} Place matching firmware in the libretro system directory. Accepted examples: {accepted}."
    )
}

fn firmware_class(entry: Entry) -> NeoGeoFirmwareClass {
    match entry.class {
        Class::Stock | Class::GameCarried => NeoGeoFirmwareClass::Stock,
        Class::Universe => NeoGeoFirmwareClass::Universe,
        Class::Development => NeoGeoFirmwareClass::DiagnosticOverride,
        Class::Unadopted => NeoGeoFirmwareClass::Unqualified,
    }
}

fn load_firmware(
    environment: Environment,
    board: Board,
    region_pref: &str,
    bios_pref: &str,
) -> Result<(Firmware, Entry, [u8; 32]), String> {
    let system_dir =
        super::frontend_directory(environment, abi::RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY)
            .map_err(|error| format!("Cannot read the libretro system directory: {error}"))?
            .ok_or_else(|| {
                "Neo Geo firmware requires a configured libretro system directory.".to_owned()
            })?;
    let row = match (board, bios_pref) {
        (Board::Aes, "debug") => Row::AesDev,
        (Board::Aes, _) => Row::Aes,
        (Board::Mvs, _) => Row::Mvs,
    };
    let inventory = scan_folder(&system_dir);
    let bios_path = pick_firmware_path(&inventory, row, Role::Bios, region_pref, bios_pref);
    let sm1_path = if board == Board::Mvs {
        pick_firmware_path(&inventory, row, Role::Sm1, region_pref, bios_pref)
    } else {
        None
    };
    let sfix_path = if board == Board::Mvs {
        pick_firmware_path(&inventory, row, Role::Sfix, region_pref, bios_pref)
    } else {
        None
    };
    let l0_path = pick_firmware_path(&inventory, row, Role::L0, region_pref, bios_pref);
    let resolved = fw::load(
        row,
        Paths {
            bios: bios_path.as_deref(),
            sm1: sm1_path.as_deref(),
            sfix: sfix_path.as_deref(),
            l0: l0_path.as_deref(),
        },
    )
    .map_err(|diag| format_firmware_diagnostic(&diag))?;
    let firmware = resolved
        .firmware
        .to_core(board)
        .map_err(|error| format!("Invalid Neo Geo firmware set: {error}"))?;
    let bios_sha256: [u8; 32] = Sha256::digest(resolved.firmware.bios()).into();
    Ok((firmware, resolved.bios, bios_sha256))
}

#[allow(clippy::too_many_lines)] // Keep the content loading paths and fallback order together.
fn load_cartridge(
    environment: Environment,
    content: &ngcd::Content<'_>,
) -> Result<(ng_content::Cartridge, bool, bool), String> {
    let cat = recipe::builtin()
        .map_err(|e| format!("Built-in Neo Geo recipe catalogue failed to load: {e}"))?;
    let inv = inventory::builtin().ok();
    let mut loader = Importer::new(cat).with_devices(ng_content::SUPPORTED_DEVICES);
    if let Some(inv) = inv {
        loader = loader.with_inventory(inv);
    }

    let kind = file_kind(&content.bytes[..content.bytes.len().min(8)]);
    if !content.bytes.is_empty() && matches!(kind, FileKind::Neo | FileKind::Prepared) {
        let imported = loader
            .import_file(content.bytes)
            .map_err(|e| format!("Could not import Neo Geo image: {e}"))?;
        let (aes_only, supported) =
            cat.recipe(imported.cartridge.recipe())
                .map_or((false, true), |r| {
                    (
                        recipe_is_aes_only(&r.board),
                        r.support == recipe::Support::Runnable,
                    )
                });
        return Ok((imported.cartridge, aes_only, supported));
    }

    let path = content.path.as_deref().filter(|p| p.is_file());
    let ext = content
        .extension
        .as_deref()
        .or_else(|| path?.extension()?.to_str())
        .unwrap_or_default();
    if ext.eq_ignore_ascii_case("zip") {
        let Some(path) = path else {
            return Err(
                "A readable file path is required to load Neo Geo ZIP sets and their parent/BIOS archives."
                    .into(),
            );
        };
        let store =
            ZipStore::open(path).map_err(|e| format!("Could not open {}: {e}", path.display()))?;
        let archive_name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy();
        let archive_dir = path.parent();
        let system_dir =
            super::frontend_directory(environment, abi::RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY)
                .ok()
                .flatten();

        let bios_zip = system_dir
            .as_deref()
            .map(|d| d.join("neogeo.zip"))
            .filter(|p| p.is_file())
            .or_else(|| {
                archive_dir
                    .map(|d| d.join("neogeo.zip"))
                    .filter(|p| p.is_file())
            });
        let bios_zip_store = bios_zip.as_deref().and_then(|p| ZipStore::open(p).ok());
        let bios_dir_store = if bios_zip_store.is_none() {
            system_dir
                .as_deref()
                .filter(|d| d.is_dir())
                .and_then(|d| DirStore::open(d).ok())
        } else {
            None
        };

        let mut collection = Collection::new(&archive_name, &store);
        if let Some(ref zip) = bios_zip_store {
            collection = collection.with_bios("neogeo.zip", zip);
        } else if let Some(ref dir) = bios_dir_store {
            collection = collection.with_bios("bios", dir);
        }

        let parent_zip = loader
            .identify(None, &collection)
            .ok()
            .and_then(|resolved| resolved.recipe.parent.clone())
            .and_then(|parent| {
                let name = format!("{parent}.zip");
                let candidate = archive_dir?.join(&name);
                candidate.is_file().then_some((name, candidate))
            });
        let parent_store = parent_zip
            .as_ref()
            .and_then(|(_, path)| ZipStore::open(path).ok());
        if let (Some((parent_name, _)), Some(parent_store)) = (&parent_zip, &parent_store) {
            collection = collection.with_parent(parent_name, parent_store);
        }

        let imported = loader
            .import_set(None, &collection)
            .map_err(|e| format!("Could not import {}: {e}", path.display()))?;
        let (aes_only, supported) =
            cat.recipe(imported.cartridge.recipe())
                .map_or((false, false), |r| {
                    (
                        recipe_is_aes_only(&r.board),
                        r.support == recipe::Support::Runnable,
                    )
                });
        return Ok((imported.cartridge, aes_only, supported));
    }

    let Some(path) = path else {
        return Err("Open a Neo Geo .zip set, .neo cartridge, or prepared image (TOPNGPI).".into());
    };
    let max_bytes = ng_content::MAX_IMAGE_BYTES + ng_content::neo_format::HEADER_BYTES as u64;
    let file =
        fs::File::open(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    if bytes.len() as u64 > max_bytes {
        return Err(format!(
            "{} exceeds the maximum Neo Geo cartridge image size ({max_bytes} bytes).",
            path.display()
        ));
    }
    let imported = loader
        .import_file(&bytes)
        .map_err(|e| format!("Could not import {}: {e}", path.display()))?;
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

fn parse_run_ahead(value: Option<&str>) -> Option<NonZeroU8> {
    value
        .and_then(|v| v.parse::<u8>().ok())
        .and_then(NonZeroU8::new)
        .filter(|d| d.get() <= 2)
}

/// The host's time in seconds since the Unix epoch, or 0 if it is not known.
fn host_unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Apply live core option changes during `retro_run` and return the current
/// presentation-only 304-px crop flag.
pub(super) fn update_options(environment: Environment, session: &mut NeoGeoSession) -> bool {
    let mut changed = false;
    if environment.call(abi::RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE, &mut changed) && changed {
        if session.board() == Board::Mvs {
            for key in [NEOGEO_DIP_FREE_PLAY_KEY, NEOGEO_DIP_FREEZE_KEY] {
                if let Some(value) = options::variable(environment, key) {
                    let _ = session.push_event(HostEvent {
                        at: None,
                        kind: HostEventKind::Option {
                            key: key.into(),
                            value,
                        },
                    });
                }
            }
        }
        if let Some(value) = options::variable(environment, NEOGEO_RUN_AHEAD_KEY) {
            let _ = session.push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: NEOGEO_RUN_AHEAD_KEY.into(),
                    value,
                },
            });
        }
        if let Some(value) = options::variable(environment, NEOGEO_CROP_304_KEY) {
            let _ = session.push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: NEOGEO_CROP_304_KEY.into(),
                    value,
                },
            });
        }
    }
    crop_304_enabled(environment)
}

/// Give the session the host's time. The field that runs next confirms its
/// images with it, so a frontend's pause must not come between.
pub(super) fn set_time(session: &mut NeoGeoSession) {
    session.set_save_anchor(host_unix_now());
}

/// Flush confirmed persistence jobs into the `<save_dir>/neogeo/` store.
pub(super) fn pump_saves(
    environment: Environment,
    session: &mut NeoGeoSession,
    store: &mut PersistStore,
) {
    let result = {
        let Some(saves) = session.saves_mut() else {
            return;
        };
        saves.writer().pump(store)
    };
    match result {
        Ok(Pumped::Idle | Pumped::Committed) => {}
        Ok(Pumped::Detached) => {
            if let Some(effect) = session.take_save_notice()
                && let EffectKind::Message(msg) = effect.kind
            {
                message::notify(environment, &msg.text);
            }
        }
        Err(error) => {
            message::notify(
                environment,
                &format!("Neo Geo save write failed (will retry): {}", error.detail),
            );
        }
    }
}

impl Core {
    pub(super) fn load_neogeo(
        &mut self,
        content: Option<&ngcd::Content<'_>>,
        _explicit: bool,
    ) -> bool {
        match self.resolve_neogeo(content) {
            Ok((session, store, crop_304)) => {
                if !self.install_session(Session::NeoGeo(Box::new(session)), true) {
                    return false;
                }
                if let Some(loaded) = &mut self.loaded {
                    loaded.neogeo_store = store;
                    loaded.neogeo_crop_304 = crop_304;
                }
                true
            }
            Err(error) => {
                self.diagnostic(abi::LogLevel::Error, &error);
                false
            }
        }
    }

    #[allow(clippy::too_many_lines)] // Keep firmware and persistence setup together for a boot.
    fn resolve_neogeo(
        &self,
        content: Option<&ngcd::Content<'_>>,
    ) -> Result<(NeoGeoSession, Option<PersistStore>, bool), String> {
        let cart_result = content
            .map(|item| load_cartridge(self.environment, item))
            .transpose()?;
        let (core_cart, aes_only, recipe_supported) = match cart_result {
            Some((cart, aes_only, supported)) => (
                Some(cart.to_core_cartridge(recipe::builtin().ok())),
                aes_only,
                supported,
            ),
            None => (None, false, true),
        };
        let board_opt = options::variable(self.environment, NEOGEO_BOARD_KEY);
        let variant = resolve_variant(board_opt.as_deref(), aes_only)?;
        let board = variant.board();
        let region_opt = options::variable(self.environment, NEOGEO_REGION_KEY);
        let region_pref = region_opt.as_deref().unwrap_or("auto");
        let bios_opt = options::variable(self.environment, NEOGEO_BIOS_KEY);
        let bios_pref = bios_opt.as_deref().unwrap_or("auto");
        let (firmware, bios_entry, bios_sha256) =
            load_firmware(self.environment, board, region_pref, bios_pref)?;
        let dips = dip_byte(self.environment);
        let now = host_unix_now();
        let clock =
            if options::variable(self.environment, NEOGEO_RTC_KEY).as_deref() == Some("fixed") {
                NEOGEO_FIXED_CLOCK
            } else {
                // A library has no local zone to add.
                ClockChoice::Host(HostInstant {
                    utc: now,
                    offset_seconds: 0,
                })
            };
        let run_ahead =
            parse_run_ahead(options::variable(self.environment, NEOGEO_RUN_AHEAD_KEY).as_deref());
        let crop_304 = crop_304_enabled(self.environment);
        let settings = ResolvedNeoGeoSettings {
            board,
            firmware_class: firmware_class(bios_entry),
            recipe_supported,
            enhanced_options: false,
        };
        let save_dir =
            super::frontend_directory(self.environment, abi::RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY)
                .ok()
                .flatten();
        let (mut session, store) = if let Some(save_dir) = save_dir {
            let mut store = Store::new(FsFiles::new(save_dir.join("neogeo")));
            let cabinet_id = (board == Board::Mvs).then_some(DEFAULT_CABINET_ID);
            let card_id = variant.has_card_slot().then_some(DEFAULT_CARD_ID);
            let loaded = store
                .load(cabinet_id, card_id, &[])
                .map_err(|e| format!("Failed to load Neo Geo save store: {e:?}"))?;
            let request = NeoGeoOpenRequest {
                board,
                bios_sha256,
                cabinet_id,
                card_id,
                loaded: &loaded,
                clock,
                bios_policy: BiosChangePolicy::Keep,
                fit: variant.fit(),
                dips,
            };
            let start = neogeo_open_saves(&request)
                .map_err(|e| format!("Failed to open Neo Geo saves: {e:?}"))?;
            let mut session = NeoGeoSession::boot_variant_with_saves(
                variant, firmware, core_cart, start, settings,
            )
            .map_err(|e| e.to_string())?;
            session.set_save_anchor(now);
            (session, Some(store))
        } else {
            let (cabinet, rtc_seed) = if board == Board::Mvs {
                let seed = NeoGeoRtcSeed::new(clock);
                (
                    CabinetBoot {
                        fit: variant.fit(),
                        dips,
                        rtc: seed.rtc,
                        backup: None,
                    },
                    Some(seed),
                )
            } else {
                (CabinetBoot::default(), None)
            };
            let card = CardBoot {
                inserted: variant.has_card_slot(),
                write_protected: false,
                image: None,
            };
            let system = System::neogeo_boot_variant(
                variant,
                firmware,
                core_cart,
                &cabinet,
                &card,
                NonZeroU64::MIN,
            )
            .map_err(|e| e.to_string())?;
            let session = NeoGeoSession::from_neogeo_system_with_saves(
                system, None, None, rtc_seed, settings,
            );
            (session, None)
        };
        session.set_run_ahead(run_ahead);
        if session.bios_change().is_some() {
            message::notify(
                self.environment,
                "Neo Geo MVS BIOS changed; keeping existing cabinet backup RAM.",
            );
        }
        Ok((session, store, crop_304))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::ffi::{CStr, c_void};
    use std::ptr;
    use top_core::neogeo::board::{BACKUP_RAM_BYTES, MEMCARD_BYTES};

    thread_local! {
        static VARS: RefCell<Vec<(&'static str, &'static CStr)>> = const { RefCell::new(Vec::new()) };
    }

    unsafe extern "C" fn env_callback(command: u32, data: *mut c_void) -> bool {
        if command != abi::RETRO_ENVIRONMENT_GET_VARIABLE {
            return false;
        }
        // SAFETY: GET_VARIABLE lends one live Variable with a NUL-terminated key.
        let variable = unsafe { &mut *data.cast::<abi::Variable>() };
        let key = unsafe { CStr::from_ptr(variable.key) };
        let value = VARS.with(|vars| {
            vars.borrow()
                .iter()
                .find_map(|&(k, v)| (k.as_bytes() == key.to_bytes()).then_some(v))
        });
        variable.value = value.map_or(ptr::null(), CStr::as_ptr);
        value.is_some()
    }

    fn synthetic_firmware(board: Board) -> Firmware {
        let mut bios = vec![0u8; 0x2_0000];
        bios[0..8].copy_from_slice(&[0x00, 0x10, 0x00, 0x00, 0x00, 0xc0, 0x00, 0x80]);
        bios[0x80..0x82].copy_from_slice(&[0x60, 0xfe]); // BRA.S .
        let l0 = vec![0u8; 0x1_0000].into_boxed_slice(); // ZOOM_BYTES (64 KiB)
        let (sm1, sfix) = if board == Board::Mvs {
            (
                Some(vec![0u8; 0x2_0000].into_boxed_slice()),
                Some(vec![0u8; 0x2_0000].into_boxed_slice()),
            )
        } else {
            (None, None)
        };
        Firmware::new(board, bios.into_boxed_slice(), sm1, sfix, l0).expect("synthetic firmware")
    }

    #[test]
    fn option_definitions_match_schema_and_enhancement_policy() {
        let defs = definitions();
        assert!(defs.len() >= 14);
        let board = defs.iter().find(|d| d.key == NEOGEO_BOARD_KEY).unwrap();
        assert_eq!(board.default, "auto");
        assert_eq!(board.values.len(), BoardVariant::ALL.len() + 1);
        assert!(board.values.len() <= abi::RETRO_NUM_CORE_OPTION_VALUES_MAX);

        for def in &defs {
            match def.key.as_str() {
                NEOGEO_BIOS_KEY => {
                    assert_eq!(def.enhancement, Some(EnhancementClass::MachineAltering));
                    assert!(!def.allowed_in_integrity_mode());
                }
                NEOGEO_RUN_AHEAD_KEY => {
                    assert_eq!(
                        def.enhancement,
                        Some(EnhancementClass::InformedPresentation)
                    );
                }
                NEOGEO_CROP_304_KEY => {
                    assert_eq!(def.enhancement, Some(EnhancementClass::FinalPresentation));
                }
                _ => assert_eq!(def.enhancement, Some(EnhancementClass::Configuration)),
            }
        }
    }

    #[test]
    fn dip_byte_encodes_all_active_low_switches() {
        VARS.with(|vars| {
            vars.borrow_mut().clear();
        });
        let env = Environment(Some(env_callback));
        assert_eq!(dip_byte(env), 0xff);

        VARS.with(|vars| {
            *vars.borrow_mut() = vec![
                (NEOGEO_DIP_SETTING_KEY, c"on"),
                (NEOGEO_DIP_CHUTES_KEY, c"on"),
                (NEOGEO_DIP_CONTROLLER_KEY, c"on"),
                (NEOGEO_DIP_COMM_ID_KEY, c"2"),
                (NEOGEO_DIP_LINK_KEY, c"on"),
                (NEOGEO_DIP_FREE_PLAY_KEY, c"on"),
                (NEOGEO_DIP_FREEZE_KEY, c"on"),
            ];
        });
        let byte = dip_byte(env);
        assert_eq!(byte & NEOGEO_DIP_SETTING_MODE, 0);
        assert_eq!(byte & NEOGEO_DIP_CABINET, 0);
        assert_eq!(byte & NEOGEO_DIP_MAHJONG, 0);
        // Active-low comm ID 2 (0b10) => inverted bits 3..=4 are 0b01 << 3.
        assert_eq!(byte & NEOGEO_DIP_LINK_ID, 0b01 << 3);
        assert_eq!(byte & NEOGEO_DIP_LINK_ENABLE, 0);
        assert_eq!(byte & NEOGEO_DIP_FREE_PLAY, 0);
        assert_eq!(byte & NEOGEO_DIP_FREEZE, 0);
        VARS.with(|vars| vars.borrow_mut().clear());
    }

    #[test]
    fn variant_resolution_handles_auto_and_unavailable_rows() {
        assert_eq!(resolve_variant(None, false).unwrap(), BoardVariant::Mv1);
        assert_eq!(
            resolve_variant(Some("auto"), true).unwrap(),
            BoardVariant::Aes
        );
        assert_eq!(
            resolve_variant(Some("mv-1c"), false).unwrap(),
            BoardVariant::Mv1C
        );
        assert_eq!(
            resolve_variant(Some("aes-pal"), false).unwrap(),
            BoardVariant::AesPal
        );
        assert_eq!(
            resolve_variant(Some("mv-2f"), false).unwrap(),
            BoardVariant::Mv2F
        );
        assert!(resolve_variant(Some("mv-1t"), false).is_err());
        assert!(resolve_variant(Some("bogus"), false).is_err());
    }

    #[test]
    fn content_classifier_matches_neo_and_prepared_without_hijacking_unknown_zip() {
        let neo = ngcd::Content {
            path: None,
            extension: None,
            bytes: b"NEO\x01rest",
        };
        assert!(is_neogeo_content(&neo));
        let prepared = ngcd::Content {
            path: None,
            extension: None,
            bytes: b"TOPNGPI\0",
        };
        assert!(is_neogeo_content(&prepared));
        let pathless_zip = ngcd::Content {
            path: None,
            extension: Some("ZIP".into()),
            bytes: &[],
        };
        assert!(!is_neogeo_content(&pathless_zip));
        let md = ngcd::Content {
            path: None,
            extension: Some("md".into()),
            bytes: b"SEGA",
        };
        assert!(!is_neogeo_content(&md));
    }

    #[test]
    fn crop_304_packs_middle_columns_without_overrun() {
        let mut pixels = vec![0u8; VIDEO_PAL_HEIGHT * VIDEO_WIDTH * 4];
        for y in 0..VIDEO_PAL_HEIGHT {
            for x in 0..VIDEO_WIDTH {
                let off = (y * VIDEO_WIDTH + x) * 4;
                pixels[off] = u8::try_from(x & 0xff).unwrap();
                pixels[off + 1] = u8::try_from(y & 0xff).unwrap();
            }
        }
        let frame = FrameRef {
            pixels: &pixels,
            #[allow(clippy::cast_possible_truncation)]
            width: VIDEO_WIDTH as u32,
            #[allow(clippy::cast_possible_truncation)]
            height: VIDEO_HEIGHT as u32,
            #[allow(clippy::cast_possible_truncation)]
            pitch: (VIDEO_WIDTH * 4) as u32,
            format: top_host_api::PixelFormat::Xrgb8888,
            aspect: top_host_api::Ratio {
                numerator: 4,
                denominator: NonZeroU64::new(3).unwrap(),
            },
            field: None,
        };
        let mut scratch = Vec::new();
        for height in [256, 224] {
            let cropped = crop_304(FrameRef { height, ..frame }, &mut scratch);
            assert_eq!(cropped.width, 304);
            assert_eq!(cropped.height, height);
            assert_eq!(cropped.pitch, 304 * 4);
            assert_eq!(cropped.pixels.len(), height as usize * 304 * 4);
            assert_eq!(&cropped.pixels[..2], &[8, 0]);
            let last = cropped.pixels.len() - 4;
            assert_eq!(
                &cropped.pixels[last..last + 2],
                &[55, u8::try_from(height - 1).unwrap()]
            );
        }
    }

    #[test]
    fn session_mirrors_and_savestate_round_trip_for_mvs_and_aes() {
        for (variant, expected_card, expected_backup, expected_fps) in [
            (
                BoardVariant::Mv1,
                MEMCARD_BYTES,
                BACKUP_RAM_BYTES,
                15_625.0_f64 / 264.0,
            ),
            (
                BoardVariant::Aes,
                MEMCARD_BYTES,
                0,
                8_055_943.0_f64 / 135_168.0,
            ),
            (
                BoardVariant::AesPal,
                MEMCARD_BYTES,
                0,
                8_055_943.0_f64 / 159_744.0,
            ),
            (
                BoardVariant::Mv1Fz,
                0,
                BACKUP_RAM_BYTES,
                15_625.0_f64 / 264.0,
            ),
        ] {
            let board = variant.board();
            let firmware = synthetic_firmware(board);
            let card = CardBoot {
                inserted: variant.has_card_slot(),
                write_protected: false,
                image: None,
            };
            let cabinet = if board == Board::Mvs {
                CabinetBoot {
                    fit: variant.fit(),
                    dips: 0xff,
                    rtc: NeoGeoRtcSeed::new(NEOGEO_FIXED_CLOCK).rtc,
                    backup: None,
                }
            } else {
                CabinetBoot::default()
            };
            let system = System::neogeo_boot_variant(
                variant,
                firmware,
                None,
                &cabinet,
                &card,
                NonZeroU64::MIN,
            )
            .expect("boot synthetic Neo Geo");
            let settings = ResolvedNeoGeoSettings::new(board, NeoGeoFirmwareClass::Stock);
            let session =
                NeoGeoSession::from_neogeo_system_with_saves(system, None, None, None, settings);
            let mut core = Core {
                initialized: true,
                ..Core::new()
            };
            assert!(core.install_session(Session::NeoGeo(Box::new(session)), true));
            let loaded = core.loaded.as_ref().unwrap();
            assert!((loaded.av.timing.fps - expected_fps).abs() < 1e-10);
            let (height, region) = if variant == BoardVariant::AesPal {
                (256, abi::RETRO_REGION_PAL)
            } else {
                (224, abi::RETRO_REGION_NTSC)
            };
            assert_eq!(loaded.session.region(), region);
            assert_eq!(loaded.av.geometry.base_height, height);
            assert_eq!(loaded.av.geometry.max_height, height);
            assert_eq!(
                loaded.mirrors.size(abi::RETRO_MEMORY_SYSTEM_RAM),
                WORK_RAM_LEN
            );
            assert_eq!(
                loaded.mirrors.size(abi::RETRO_MEMORY_SAVE_RAM),
                expected_card
            );
            assert_eq!(loaded.mirrors.size(BACKUP_RAM_ID), expected_backup);

            core.run();
            let size = core.loaded.as_ref().unwrap().state_size;
            let mut state = vec![0u8; size];
            // SAFETY: buffer covers the advertised serialization size.
            assert!(unsafe { core.serialize(state.as_mut_ptr().cast(), state.len()) });
            assert!(core.unserialize(&state));
            core.unload();
        }
    }
}
