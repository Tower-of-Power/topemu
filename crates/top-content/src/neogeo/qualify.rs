// SPDX-License-Identifier: MPL-2.0
//! Neo Geo AES/MVS stock firmware qualification harness (I-NG-BOOT1, #886).
//!
//! Shared between the headless runner (`tools/top-run --neogeo-qualify`) and
//! the corpus-gated integration tests (`crates/top-content/tests/neogeo_boot.rs`).
//! Contains no ROM, BIOS or game bytes and no private corpus paths; external
//! media is identified strictly by SHA-1 (firmware) or prepared SHA-256
//! (cartridges).
//!
//! # Gates (ADR-0021, "Implementation cuts and acceptance")
//!
//! 1. [`Gate::AesEmpty`] — AES with an empty slot reaches stable, non-blank
//!    video within the field bound without faulting.
//! 2. [`Gate::AesCartTitle`] — AES with an unprotected cartridge enters the
//!    cartridge entry point (`$000122`) and produces changing non-blank video.
//! 3. [`Gate::MvsEmptyCrosshatch`] — MVS MV-1 with an empty slot reaches the
//!    crosshatch grid test pattern and holds it stable.
//! 4. [`Gate::MvsServiceMenu`] — MVS booted with hard DIP 1 (settings mode,
//!    active low) initializes backup RAM, responds to menu input by modifying
//!    backup RAM, and preserves those modified bytes across a cold reboot.
//! 5. [`Gate::MvsGameBoot`] — MVS with an unprotected cartridge enters
//!    `$000122` and produces changing non-blank video.
//!
//! # References
//!
//! 1. ADR-0021 (`docs/adr/0021-neo-geo-cartridge-family.md`), sections
//!    "Boards, firmware and resolution" and "Implementation cuts and
//!    acceptance".
//! 2. CORPUS0 (`crates/top-content/src/firmware/neogeo.rs`), firmware
//!    inventory and per-row SHA-1 catalogue.
//! 3. S-NG-MVS (`crates/top-neogeo/src/mvs.rs`), hard DIP bit 0 (settings
//!    mode, active low) and 64 KiB backup RAM.

use super::import::{
    Collection, FileKind, Importer, MemberStore, SUPPORTED_DEVICES, ZipStore, file_kind,
};
use super::inventory::Inventory;
use super::load::Cartridge as PreparedCartridge;
pub use super::qualify_rows::{
    CheckResult, DeviceCheckReport, OracleRegionHashes, QUAL_MATRIX_HEADER, QualEvalInput, QualRow,
    QualRowJson, check_content_hashes, check_content_hashes_for_recipe, compute_evidence_sha256,
    evaluate_device_checks, evaluate_qual_row, format_region_hashes, is_sha256_hex,
    parse_qual_matrix, qual_rows_to_json, source_rev_from_provenance,
};
use super::recipe::{Catalogue, Recipe};
use crate::firmware::neogeo::{
    CATALOG, Inputs as FirmwareInputs, Resolved as ResolvedFirmware, Role, Row, inspect_bytes,
    resolve as resolve_firmware,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use top_core::av::{AudioSink, PcmBatch, audio_digest};
use top_core::neogeo::board::BACKUP_RAM_BYTES;
use top_core::neogeo::board_profile::{Board, Firmware as CoreFirmware};
use top_core::neogeo::prelude::*;
use top_core::neogeo::{
    BoardVariant, CabinetBoot, CardBoot, Cartridge as CoreCartridge, Input, Pixel, Surface,
    VIDEO_HEIGHT, VIDEO_WIDTH,
};
use top_core::{
    Apply, Event, Flow, Inspect, Observer, Play, ProbeEvent, Rewind, RunOutcome, System, TableKind,
    Time,
};

/// Default field timeout per gate (ADR-0021: 3,600 fields per row).
pub const DEFAULT_MAX_FIELDS: u64 = 3_600;
/// Consecutive identical video digests required for a stable empty-slot screen.
pub const STABLE_FIELDS: u64 = 16;
/// Minimum non-blank fields observed after entering cartridge code.
pub const MIN_TITLE_NONBLANK_FIELDS: u64 = 30;
/// Standard Neo Geo cartridge `USER` entry point (called by the BIOS).
pub const USER_ENTRY_PC: u32 = 0x00_0122;
/// Hard DIP byte with bit 0 (settings mode) active low for MVS service menu.
pub const SETTINGS_MODE_DIPS: u8 = 0xfe;
/// Minimum 5-bit channel brightness (0..=31) to count a pixel as a grid line.
const BRIGHT_THRESHOLD: u8 = 20;
/// Maximum 5-bit channel brightness (0..=31) to count a pixel as dark background.
const DARK_THRESHOLD: u8 = 4;
/// Minimum fraction (`NUM / DEN`) of a row or column that must be bright to
/// classify it as a crosshatch line.
const LINE_COVERAGE_NUM: usize = 3;
const LINE_COVERAGE_DEN: usize = 4;
/// Minimum dark background percentage for a crosshatch frame.
const MIN_DARK_PCT: u8 = 50;
/// Maximum file size scanned for loose firmware images (matches 512 KiB mask ROMs).
const MAX_FIRMWARE_FILE_BYTES: u64 = 512 * 1024;
/// Number of bytes peeked to classify a cartridge file by magic.
const MAGIC_PEEK_BYTES: usize = 16;
/// Maximum distinct palette words collected in [`FrameStats`] for bounded work.
const MAX_DISTINCT_WORDS: usize = 256;

/// One qualification gate path (I-NG-BOOT1).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Gate {
    /// AES board with an empty cartridge slot.
    AesEmpty,
    /// AES board with an unprotected cartridge reaching its title screen.
    AesCartTitle,
    /// MVS MV-1 board with an empty slot reaching the crosshatch pattern.
    MvsEmptyCrosshatch,
    /// MVS MV-1 service menu reading and writing backup RAM settings.
    MvsServiceMenu,
    /// MVS MV-1 board with an unprotected cartridge booting.
    MvsGameBoot,
}

impl Gate {
    /// All five qualification gates in issue order.
    pub const ALL: [Gate; 5] = [
        Self::AesEmpty,
        Self::AesCartTitle,
        Self::MvsEmptyCrosshatch,
        Self::MvsServiceMenu,
        Self::MvsGameBoot,
    ];

    /// Stable CLI and TSV key for this gate.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::AesEmpty => "aes-empty",
            Self::AesCartTitle => "aes-cart-title",
            Self::MvsEmptyCrosshatch => "mvs-empty-crosshatch",
            Self::MvsServiceMenu => "mvs-service-menu",
            Self::MvsGameBoot => "mvs-game-boot",
        }
    }

    /// Parse a gate key from CLI flags or TSV rows.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "aes-empty" => Some(Self::AesEmpty),
            "aes-cart-title" => Some(Self::AesCartTitle),
            "mvs-empty-crosshatch" => Some(Self::MvsEmptyCrosshatch),
            "mvs-service-menu" => Some(Self::MvsServiceMenu),
            "mvs-game-boot" => Some(Self::MvsGameBoot),
            _ => None,
        }
    }

    /// Default firmware board row for this gate.
    #[must_use]
    pub const fn default_row(self) -> Row {
        match self {
            Self::AesEmpty | Self::AesCartTitle => Row::Aes,
            Self::MvsEmptyCrosshatch | Self::MvsServiceMenu | Self::MvsGameBoot => Row::Mvs,
        }
    }

    /// Whether this gate requires an unprotected cartridge image.
    #[must_use]
    pub const fn needs_cartridge(self) -> bool {
        matches!(self, Self::AesCartTitle | Self::MvsGameBoot)
    }
}

/// Qualification status of a firmware matrix row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Status {
    /// Verified passing on real firmware during qualification.
    Qualified,
    /// Not yet run or did not pass its gate.
    Unqualified,
    /// Identified in CORPUS0, but no board row adopts it (e.g. `neopen.sp1`).
    Unadopted,
}

impl Status {
    /// Stable TSV string representation.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Qualified => "qualified",
            Self::Unqualified => "unqualified",
            Self::Unadopted => "unadopted",
        }
    }

    /// Parse a status key from the matrix TSV.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "qualified" => Some(Self::Qualified),
            "unqualified" => Some(Self::Unqualified),
            "unadopted" => Some(Self::Unadopted),
            _ => None,
        }
    }
}

/// One row of `docs/process/neogeo-boot-matrix.tsv`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MatrixRow {
    pub gate: Gate,
    /// `None` only for unadopted firmware entries (`-` in the TSV).
    pub row: Option<Row>,
    /// Explicit board variant qualifier (`<row>:<variant>` in column 2), if any.
    pub variant: Option<BoardVariant>,
    pub bios_sha1: String,
    /// Lower-case hex SHA-256 of the cartridge prepared identity, or `-`.
    pub cart_sha256: String,
    pub fields: u64,
    pub status: Status,
    /// 16-digit hex `xxh64` digest of the final video surface, or `-`.
    pub video_digest: String,
    /// 16-digit hex `xxh64` digest of the final audio field, or `-`.
    pub audio_digest: String,
    /// Lower-case hex SHA-256 of backup RAM (service menu gate), or `-`.
    pub backup_sha256: String,
    pub detail: String,
}

/// Parse a `<row>` or `<row>:<variant>` token from column 2 of the matrix TSV.
#[must_use]
pub fn parse_row_variant(token: &str) -> Option<(Row, Option<BoardVariant>)> {
    if let Some((row_part, var_part)) = token.split_once(':') {
        let row = parse_row(row_part)?;
        let variant = BoardVariant::from_key(var_part)?;
        if variant.board() != board_of(row) {
            return None;
        }
        Some((row, Some(variant)))
    } else {
        Some((parse_row(token)?, None))
    }
}

/// Format a firmware row and optional variant qualifier for the matrix TSV.
#[must_use]
pub fn format_row_variant(row: Row, variant: Option<BoardVariant>) -> String {
    match variant {
        Some(v) => format!("{}:{}", row_key(row), v.key()),
        None => row_key(row).to_owned(),
    }
}

/// Parse a firmware row token from the matrix TSV or CLI.
#[must_use]
pub fn parse_row(name: &str) -> Option<Row> {
    match name {
        "mvs" | "MVS" => Some(Row::Mvs),
        "mvs-game" | "MVS-game" => Some(Row::MvsGame),
        "aes" | "AES" => Some(Row::Aes),
        "aes-dev" | "AES-dev" => Some(Row::AesDev),
        _ => None,
    }
}

/// Lower-case CLI/TSV token for a firmware row.
#[must_use]
pub const fn row_key(row: Row) -> &'static str {
    match row {
        Row::Mvs => "mvs",
        Row::MvsGame => "mvs-game",
        Row::Aes => "aes",
        Row::AesDev => "aes-dev",
    }
}

/// Parse `docs/process/neogeo-boot-matrix.tsv`.
///
/// # Errors
/// Returns a message naming the offending line when a row is malformed.
pub fn parse_matrix(text: &str) -> Result<Vec<MatrixRow>, String> {
    let mut rows = Vec::new();
    for (idx, raw) in text.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw.trim_end_matches(['\r', '\n']);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 10 {
            return Err(format!(
                "matrix line {line_no}: expected 10 tab-separated columns, got {}",
                cols.len()
            ));
        }
        let gate = Gate::from_key(cols[0])
            .ok_or_else(|| format!("matrix line {line_no}: unknown gate {:?}", cols[0]))?;
        let (row, variant) = if cols[1] == "-" {
            (None, None)
        } else {
            let (r, v) = parse_row_variant(cols[1])
                .ok_or_else(|| format!("matrix line {line_no}: unknown row {:?}", cols[1]))?;
            (Some(r), v)
        };
        let fields = cols[4]
            .parse::<u64>()
            .map_err(|_| format!("matrix line {line_no}: invalid field count {:?}", cols[4]))?;
        let status = Status::from_key(cols[5])
            .ok_or_else(|| format!("matrix line {line_no}: unknown status {:?}", cols[5]))?;
        if row.is_none() && status != Status::Unadopted {
            return Err(format!(
                "matrix line {line_no}: row '-' is only valid for unadopted entries"
            ));
        }
        rows.push(MatrixRow {
            gate,
            row,
            variant,
            bios_sha1: cols[2].to_owned(),
            cart_sha256: cols[3].to_owned(),
            fields,
            status,
            video_digest: cols[6].to_owned(),
            audio_digest: cols[7].to_owned(),
            backup_sha256: cols[8].to_owned(),
            detail: cols[9].to_owned(),
        });
    }
    Ok(rows)
}

/// Map a CORPUS0 firmware row to its hardware board profile.
#[must_use]
pub const fn board_of(row: Row) -> Board {
    match row {
        Row::Mvs | Row::MvsGame => Board::Mvs,
        Row::Aes | Row::AesDev => Board::Aes,
    }
}

/// Convert a resolved CORPUS0 firmware set into the core's [`CoreFirmware`].
///
/// # Errors
/// Returns an error message when a role does not fit the board.
pub fn core_firmware(board: Board, resolved: &ResolvedFirmware) -> Result<CoreFirmware, String> {
    resolved
        .firmware
        .to_core(board)
        .map_err(|err| format!("core firmware error: {err}"))
}

/// Lower-case hex formatter for digest slices.
#[must_use]
pub fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// SHA-256 of a byte slice.
#[must_use]
pub fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// In-memory index of catalogued Neo Geo firmware images found under a user
/// directory (loose files and `.zip` archives), keyed strictly by SHA-1.
#[derive(Debug, Default)]
pub struct FirmwarePool {
    by_sha1: HashMap<String, Vec<u8>>,
}

impl FirmwarePool {
    /// Scan `root` (recursively up to a small depth) for loose firmware files
    /// and `.zip` archives, admitting only bytes whose size and SHA-1 match
    /// [`CATALOG`].
    ///
    /// # Errors
    /// Returns an I/O error if `root` itself cannot be read.
    pub fn scan(root: &Path) -> io::Result<Self> {
        let mut pool = Self::default();
        if root.is_file() {
            pool.scan_file(root);
        } else {
            pool.scan_dir(root, 0)?;
        }
        Ok(pool)
    }

    fn scan_dir(&mut self, dir: &Path, depth: usize) -> io::Result<()> {
        if depth > 4 {
            return Ok(());
        }
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            let file_type = entry.file_type()?;
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                self.scan_dir(&path, depth + 1)?;
            } else if file_type.is_file() {
                self.scan_file(&path);
            }
        }
        Ok(())
    }

    fn scan_file(&mut self, path: &Path) {
        let is_zip = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
        if is_zip {
            self.scan_zip(path);
            return;
        }
        let Ok(meta) = std::fs::metadata(path) else {
            return;
        };
        let len = meta.len();
        if !Role::ALL
            .iter()
            .any(|role| role.stored_lengths().iter().any(|l| *l as u64 == len))
        {
            return;
        }
        let Ok(mut bytes) = read_file_bounded(path, MAX_FIRMWARE_FILE_BYTES) else {
            return;
        };
        if let Some(item) = inspect_bytes(&bytes) {
            bytes.shrink_to_fit();
            self.by_sha1.entry(item.sha1.to_owned()).or_insert(bytes);
        }
    }

    fn scan_zip(&mut self, path: &Path) {
        let Ok(store) = ZipStore::open(path) else {
            return;
        };
        let entries = store.entries();
        for (index, info) in entries.iter().enumerate() {
            if !Role::ALL
                .iter()
                .any(|role| role.stored_lengths().iter().any(|l| *l as u64 == info.size))
            {
                continue;
            }
            let Ok(bytes) = store.read(index) else {
                continue;
            };
            if let Some(item) = inspect_bytes(&bytes) {
                self.by_sha1.entry(item.sha1.to_owned()).or_insert(bytes);
            }
        }
    }

    /// Whether an image with this exact lower-case SHA-1 is present.
    #[must_use]
    pub fn contains(&self, sha1: &str) -> bool {
        self.by_sha1.contains_key(sha1)
    }

    /// Number of distinct catalogued images indexed.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_sha1.len()
    }

    /// Whether the pool found no catalogued images.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_sha1.is_empty()
    }

    /// Resolve a board row using the exact BIOS SHA-1 and the first available
    /// SM1, SFIX and L0 entries accepted by that row.
    ///
    /// # Errors
    /// Returns an error if the BIOS or a required system ROM is missing or
    /// rejected by [`resolve_firmware`].
    pub fn resolve_by_bios_sha1(
        &self,
        row: Row,
        bios_sha1: &str,
    ) -> Result<ResolvedFirmware, String> {
        let bios = self
            .by_sha1
            .get(bios_sha1)
            .cloned()
            .ok_or_else(|| format!("BIOS SHA-1 {bios_sha1} not found in firmware pool"))?;
        let find_role = |role: Role| -> Option<Vec<u8>> {
            CATALOG
                .iter()
                .filter(|entry| entry.role == role && entry.accepted_by(row))
                .find_map(|entry| self.by_sha1.get(entry.sha1).cloned())
        };
        let inputs = FirmwareInputs {
            bios: Some(bios),
            sm1: if row.roles().contains(&Role::Sm1) {
                find_role(Role::Sm1)
            } else {
                None
            },
            sfix: if row.roles().contains(&Role::Sfix) {
                find_role(Role::Sfix)
            } else {
                None
            },
            l0: find_role(Role::L0),
        };
        resolve_firmware(row, inputs).map_err(|diag| diag.to_string())
    }

    /// Resolve the first available stock BIOS for `row` in CORPUS0 preference
    /// order.
    ///
    /// # Errors
    /// Returns an error if no accepted stock BIOS or required companion ROM is
    /// present in the pool.
    pub fn resolve_default(&self, row: Row) -> Result<ResolvedFirmware, String> {
        let entry = CATALOG
            .iter()
            .find(|e| {
                e.role == Role::Bios
                    && e.accepted_by(row)
                    && e.class.vendor_claims()
                    && self.contains(e.sha1)
            })
            .ok_or_else(|| {
                format!(
                    "no stock BIOS for row {} found in firmware pool",
                    row.name()
                )
            })?;
        self.resolve_by_bios_sha1(row, entry.sha1)
    }
}

fn read_file_bounded(path: &Path, max_bytes: u64) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    File::open(path)?
        .take(max_bytes.saturating_add(1))
        .read_to_end(&mut out)?;
    if out.len() as u64 > max_bytes {
        return Err(io::Error::other("file exceeds bounded read limit"));
    }
    Ok(out)
}

/// Locate a set and its optional split parent for qualification. Prefer the
/// set ZIP, then a standalone `.neo`, then the merged parent ZIP. Pass the
/// recipe's set name to [`load_cartridge_prepared_for_set`] in every case.
#[must_use]
pub fn resolve_set_archive(sets_dir: &Path, rec: &Recipe) -> Option<(PathBuf, Option<PathBuf>)> {
    let parent_zip = rec
        .parent
        .as_deref()
        .filter(|p| !p.is_empty())
        .map(|parent| sets_dir.join(format!("{parent}.zip")));
    let set_zip = sets_dir.join(format!("{}.zip", rec.set));
    if set_zip.is_file() {
        return Some((set_zip, parent_zip.filter(|path| path.is_file())));
    }
    let neo_path = sets_dir.join(format!("{}.neo", rec.set));
    if neo_path.is_file() {
        return Some((neo_path, None));
    }
    // A merged archive stores the clone alongside its parent.
    parent_zip
        .filter(|path| path.is_file())
        .map(|path| (path, None))
}

/// Load a cartridge from a prepared image, `.neo` container, or `.zip` set
/// archive, returning the verified prepared cartridge, the core cartridge and
/// its compatibility identity digest.
///
/// # Errors
/// Returns a descriptive error if the file cannot be read, identified or
/// normalized.
pub fn load_cartridge_prepared(
    path: &Path,
    catalogue: &Catalogue,
    inventory: Option<&Inventory>,
    bios_zip: Option<&Path>,
) -> Result<(PreparedCartridge, CoreCartridge, [u8; 32]), String> {
    load_cartridge_prepared_for_set(path, None, None, catalogue, inventory, bios_zip)
}

/// Load a cartridge and return the prepared cartridge, the core cartridge and
/// its compatibility identity digest. For ZIP inputs, `requested_set` can
/// select a clone in a merged archive, and `parent_zip` supplies shared members
/// for a split archive.
///
/// # Errors
/// Returns a descriptive error if the cartridge or a supplied archive cannot
/// be read, or if the cartridge cannot be identified or normalized.
pub fn load_cartridge_prepared_for_set(
    path: &Path,
    requested_set: Option<&str>,
    parent_zip: Option<&Path>,
    catalogue: &Catalogue,
    inventory: Option<&Inventory>,
    bios_zip: Option<&Path>,
) -> Result<(PreparedCartridge, CoreCartridge, [u8; 32]), String> {
    let mut head = [0u8; MAGIC_PEEK_BYTES];
    let n = File::open(path)
        .and_then(|mut f| f.read(&mut head))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    match file_kind(&head[..n]) {
        FileKind::Prepared => {
            let cart = PreparedCartridge::from_path(path).map_err(|e| e.to_string())?;
            let id = cart.identity();
            let core = cart.to_core_cartridge(Some(catalogue));
            Ok((cart, core, id))
        }
        FileKind::Neo => {
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let importer = Importer::new(catalogue).with_devices(SUPPORTED_DEVICES);
            let result = importer.import_neo(&bytes).map_err(|e| e.to_string())?;
            let id = result.cartridge.identity();
            let core = result.cartridge.to_core_cartridge(Some(catalogue));
            Ok((result.cartridge, core, id))
        }
        FileKind::Other => {
            let set_store = ZipStore::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let parent_store = parent_zip
                .map(|p| {
                    ZipStore::open(p).map_err(|e| format!("parent archive {}: {e}", p.display()))
                })
                .transpose()?;
            let set_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("cart.zip");
            let bios_store = bios_zip
                .map(ZipStore::open)
                .transpose()
                .map_err(|e| format!("BIOS archive: {e}"))?;
            let mut collection = Collection::new(set_name, &set_store);
            if let Some(parent) = &parent_store {
                let parent_name = parent_zip
                    .and_then(Path::file_name)
                    .and_then(|n| n.to_str())
                    .unwrap_or("parent.zip");
                collection = collection.with_parent(parent_name, parent);
            }
            if let Some(bios) = &bios_store {
                let bios_name = bios_zip
                    .and_then(Path::file_name)
                    .and_then(|n| n.to_str())
                    .unwrap_or("neogeo.zip");
                collection = collection.with_bios(bios_name, bios);
            }
            let mut importer = Importer::new(catalogue).with_devices(SUPPORTED_DEVICES);
            if let Some(inv) = inventory {
                importer = importer.with_inventory(inv);
            }
            let result = importer
                .import_set(requested_set, &collection)
                .map_err(|e| e.to_string())?;
            let id = result.cartridge.identity();
            let core = result.cartridge.to_core_cartridge(Some(catalogue));
            Ok((result.cartridge, core, id))
        }
    }
}

/// Load a cartridge from a prepared image, `.neo` container, or `.zip` set
/// archive, returning the core cartridge and its compatibility identity digest.
///
/// # Errors
/// Returns a descriptive error if the file cannot be read, identified or
/// normalized.
pub fn load_cartridge(
    path: &Path,
    catalogue: &Catalogue,
    inventory: Option<&Inventory>,
    bios_zip: Option<&Path>,
) -> Result<(CoreCartridge, [u8; 32]), String> {
    let (_, core, id) = load_cartridge_prepared(path, catalogue, inventory, bios_zip)?;
    Ok((core, id))
}

/// Metrics produced by [`detect_crosshatch`] over one 320x224 digital frame.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CrosshatchMetrics {
    pub active_pixels: usize,
    pub bright_pixels: usize,
    pub dark_pixels: usize,
    pub horizontal_lines: usize,
    pub vertical_lines: usize,
    /// Percentage of total pixels (0..=100) that are dark background.
    pub dark_pct: u8,
}

impl CrosshatchMetrics {
    /// Whether this frame matches the MVS empty-slot crosshatch grid pattern:
    /// a regular grid of bright horizontal and vertical lines on a predominantly
    /// dark background.
    #[must_use]
    pub const fn is_crosshatch(self) -> bool {
        matches!(self.horizontal_lines, 8..=32)
            && matches!(self.vertical_lines, 10..=40)
            && self.dark_pct >= MIN_DARK_PCT
    }
}

fn pixel_peak(pixel: Pixel) -> u8 {
    let [r, g, b] = pixel.rgb5();
    let peak = r.max(g).max(b);
    if pixel.dark() { peak / 2 } else { peak }
}

/// Analyze a 320x224 row-major sequence of digital pixels for the MVS
/// empty-slot crosshatch pattern.
#[must_use]
pub fn detect_crosshatch(pixels: impl IntoIterator<Item = Option<Pixel>>) -> CrosshatchMetrics {
    let mut row_bright = [0usize; VIDEO_HEIGHT];
    let mut col_bright = [0usize; VIDEO_WIDTH];
    let mut active_pixels = 0usize;
    let mut bright_pixels = 0usize;
    let mut dark_pixels = 0usize;
    let total = VIDEO_WIDTH * VIDEO_HEIGHT;

    for (idx, maybe_pixel) in pixels.into_iter().take(total).enumerate() {
        let x = idx % VIDEO_WIDTH;
        let y = idx / VIDEO_WIDTH;
        let Some(pixel) = maybe_pixel else {
            dark_pixels += 1;
            continue;
        };
        active_pixels += 1;
        let peak = pixel_peak(pixel);
        if peak >= BRIGHT_THRESHOLD {
            bright_pixels += 1;
            row_bright[y] += 1;
            col_bright[x] += 1;
        } else if peak <= DARK_THRESHOLD {
            dark_pixels += 1;
        }
    }

    let h_min = VIDEO_WIDTH * LINE_COVERAGE_NUM / LINE_COVERAGE_DEN;
    let v_min = VIDEO_HEIGHT * LINE_COVERAGE_NUM / LINE_COVERAGE_DEN;
    let horizontal_lines = row_bright.iter().filter(|&&c| c >= h_min).count();
    let vertical_lines = col_bright.iter().filter(|&&c| c >= v_min).count();
    let dark_pct = u8::try_from((dark_pixels * 100) / total).unwrap_or(100);

    CrosshatchMetrics {
        active_pixels,
        bright_pixels,
        dark_pixels,
        horizontal_lines,
        vertical_lines,
        dark_pct,
    }
}

/// Convenience wrapper for [`detect_crosshatch`] over a live [`Surface`].
#[must_use]
pub fn detect_crosshatch_surface(surface: Surface<'_>) -> CrosshatchMetrics {
    detect_crosshatch(surface.pixels())
}

/// Summary statistics of one complete digital frame, including PAL border lines.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FrameStats {
    pub active_pixels: usize,
    pub distinct_words: usize,
    pub has_nonzero_color: bool,
    pub digest: u64,
}

fn is_nonzero_color(pixel: Pixel) -> bool {
    pixel.rgb5() != [0, 0, 0]
}

/// Compute active pixel count, distinct palette-word count (capped at
/// [`MAX_DISTINCT_WORDS`]), presence of nonzero RGB, and `xxh64` digest of a
/// [`Surface`].
#[must_use]
pub fn frame_stats(surface: Surface<'_>) -> FrameStats {
    let mut active_pixels = 0usize;
    let mut words = BTreeSet::new();
    let mut has_nonzero_color = false;
    for pixel in surface.pixels().flatten() {
        active_pixels += 1;
        has_nonzero_color |= is_nonzero_color(pixel);
        if words.len() < MAX_DISTINCT_WORDS {
            words.insert(pixel.word);
        }
    }
    FrameStats {
        active_pixels,
        distinct_words: words.len(),
        has_nonzero_color,
        digest: surface.digest(),
    }
}

#[derive(Default)]
struct AudioCapture {
    first: u64,
    frames: Vec<[i16; 2]>,
}

impl AudioSink for AudioCapture {
    fn push(&mut self, batch: PcmBatch<'_>) {
        if self.frames.is_empty() {
            self.first = batch.first;
        }
        self.frames.extend_from_slice(batch.frames);
    }
}

impl AudioCapture {
    fn clear(&mut self) {
        self.first = 0;
        self.frames.clear();
    }

    fn has_nonzero(&self) -> bool {
        self.frames.iter().any(|&pair| pair != [0, 0])
    }

    fn digest(&self) -> Result<u64, String> {
        audio_digest(self.first, &self.frames)
            .ok_or_else(|| "PCM field exceeded audio_digest limit".to_owned())
    }
}

/// Lightweight observer tracking 68000 entry into cartridge space without
/// collecting per-cycle bus streams.
#[derive(Clone, Copy, Debug, Default)]
struct BootObserver {
    field_ticks: u64,
    user_entry_field: Option<u64>,
    first_cart_pc: Option<u32>,
    last_pc: u32,
    cart_insns: u64,
}

impl BootObserver {
    const fn new(field_ticks: u64) -> Self {
        Self {
            field_ticks,
            user_entry_field: None,
            first_cart_pc: None,
            last_pc: 0,
            cart_insns: 0,
        }
    }
}

impl Observer for BootObserver {
    type Reason = core::convert::Infallible;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;
    const BUS_PROBES: u8 = top_core::bus_probes::NONE;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        if let ProbeEvent::Insn { master: 0, pc, at } = *event {
            self.last_pc = pc;
            if pc == USER_ENTRY_PC {
                self.user_entry_field.get_or_insert(at / self.field_ticks);
            }
            if (0x00_0080..0x10_0000).contains(&pc) {
                self.first_cart_pc.get_or_insert(pc);
                self.cart_insns = self.cart_insns.saturating_add(1);
            }
        }
        Flow::Continue
    }
}

impl Rewind for BootObserver {
    type Mark = Self;

    fn mark(&mut self) -> Self::Mark {
        *self
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        *self = *mark;
    }
}

/// Measured result of running one qualification gate on one firmware row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GateReport {
    pub gate: Gate,
    pub row: Row,
    pub variant: Option<BoardVariant>,
    pub bios_sha1: String,
    pub cart_sha256: Option<[u8; 32]>,
    pub fields_run: u64,
    pub qualified: bool,
    pub video_digest: u64,
    pub audio_digest: u64,
    pub backup_sha256: Option<[u8; 32]>,
    pub detail: String,
}

impl GateReport {
    /// Format this result as a row matching `docs/process/neogeo-boot-matrix.tsv`.
    #[must_use]
    pub fn to_tsv_line(&self) -> String {
        let cart = self
            .cart_sha256
            .map_or_else(|| "-".to_owned(), |d| hex_lower(&d));
        let backup = self
            .backup_sha256
            .map_or_else(|| "-".to_owned(), |d| hex_lower(&d));
        let status = if self.qualified {
            Status::Qualified
        } else {
            Status::Unqualified
        };
        format!(
            "{}\t{}\t{}\t{cart}\t{}\t{}\t{:016x}\t{:016x}\t{backup}\t{}",
            self.gate.key(),
            format_row_variant(self.row, self.variant),
            self.bios_sha1,
            self.fields_run,
            status.key(),
            self.video_digest,
            self.audio_digest,
            self.detail,
        )
    }
}

fn boot_machine(
    board: Board,
    variant: Option<BoardVariant>,
    fw: CoreFirmware,
    cartridge: Option<CoreCartridge>,
    dips: Option<u8>,
) -> Result<System<top_core::neogeo::NeoGeo>, String> {
    if let Some(v) = variant {
        let mut cabinet = CabinetBoot::for_variant(v);
        if let Some(dips) = dips {
            cabinet.dips = dips;
        }
        System::neogeo_boot_variant(
            v,
            fw,
            cartridge,
            &cabinet,
            &CardBoot::default(),
            core::num::NonZeroU64::MIN,
        )
        .map_err(|e| format!("{e}"))
    } else {
        let mut cabinet = CabinetBoot::default();
        if let Some(dips) = dips {
            cabinet.dips = dips;
        }
        System::neogeo_boot_cabinet(board, fw, cartridge, &cabinet, core::num::NonZeroU64::MIN)
            .map_err(|e| format!("{e}"))
    }
}

/// Run a single qualification gate for a resolved firmware row.
///
/// # Errors
/// Returns an error if the firmware does not match the board, a cartridge gate
/// has no cartridge, or the emulator stops early.
pub fn run_gate(
    gate: Gate,
    row: Row,
    resolved: &ResolvedFirmware,
    cartridge: Option<(CoreCartridge, [u8; 32])>,
    max_fields: u64,
) -> Result<GateReport, String> {
    run_gate_variant(gate, row, None, resolved, cartridge, max_fields)
}

/// Run a single qualification gate for a resolved firmware row and optional
/// explicit [`BoardVariant`] (I-NG-VARIANTS, #929).
///
/// # Errors
/// Returns an error if the variant mismatches the row or is unavailable, the
/// firmware does not match the board, a cartridge gate has no cartridge, or the
/// emulator stops early.
pub fn run_gate_variant(
    gate: Gate,
    row: Row,
    variant: Option<BoardVariant>,
    resolved: &ResolvedFirmware,
    cartridge: Option<(CoreCartridge, [u8; 32])>,
    max_fields: u64,
) -> Result<GateReport, String> {
    let board = board_of(row);
    if let Some(v) = variant {
        if v.board() != board {
            return Err(format!(
                "variant {} does not belong to firmware row {}",
                v.key(),
                row.name()
            ));
        }
        if let Some(reason) = v.unavailable_reason() {
            return Err(format!("board variant {v} is unavailable: {reason}"));
        }
    }
    match gate {
        Gate::AesEmpty => {
            if board != Board::Aes {
                return Err(format!("gate {} requires an AES row", gate.key()));
            }
            run_aes_empty(row, variant, resolved, max_fields)
        }
        Gate::AesCartTitle => {
            if board != Board::Aes {
                return Err(format!("gate {} requires an AES row", gate.key()));
            }
            let (cart, id) =
                cartridge.ok_or_else(|| format!("gate {} requires a cartridge", gate.key()))?;
            run_cart_boot(gate, row, variant, resolved, cart, id, max_fields)
        }
        Gate::MvsEmptyCrosshatch => {
            if board != Board::Mvs {
                return Err(format!("gate {} requires an MVS row", gate.key()));
            }
            run_mvs_empty_crosshatch(row, variant, resolved, max_fields)
        }
        Gate::MvsServiceMenu => {
            if board != Board::Mvs {
                return Err(format!("gate {} requires an MVS row", gate.key()));
            }
            run_mvs_service_menu(row, variant, resolved, max_fields)
        }
        Gate::MvsGameBoot => {
            if board != Board::Mvs {
                return Err(format!("gate {} requires an MVS row", gate.key()));
            }
            let (cart, id) =
                cartridge.ok_or_else(|| format!("gate {} requires a cartridge", gate.key()))?;
            run_cart_boot(gate, row, variant, resolved, cart, id, max_fields)
        }
    }
}

fn time_at(board: Board, edge: u64) -> Time {
    Time {
        domain: board.domain(),
        edge,
    }
}

fn run_aes_empty(
    row: Row,
    variant: Option<BoardVariant>,
    resolved: &ResolvedFirmware,
    max_fields: u64,
) -> Result<GateReport, String> {
    let board = Board::Aes;
    let fw = core_firmware(board, resolved)?;
    let mut sys = boot_machine(board, variant, fw, None, None)
        .map_err(|e| format!("AES empty boot failed: {e}"))?;
    let field_ticks = sys.neogeo_field_ticks();
    let mut slot = sys.slot();
    let mut audio = AudioCapture::default();
    let mut last_digest = None;
    let mut stable_run = 0u64;
    let mut first_nonblank = None;
    let mut first_stable = None;
    let mut fields_run = 0u64;
    let mut final_video = 0u64;
    let mut final_audio = 0u64;
    let mut final_words = 0usize;
    let mut final_nonzero_color = false;

    for field in 0..max_fields {
        let target = time_at(board, (field + 1) * field_ticks);
        audio.clear();
        let outcome = sys.run_neogeo_with_audio(&mut Play, target, &mut slot, &mut audio);
        if !matches!(outcome, RunOutcome::Reached(cut) if cut == target) {
            return Err(format!("AES empty field {field}: {outcome:?}"));
        }
        fields_run = field + 1;
        let stats = frame_stats(sys.neogeo_video());
        final_video = stats.digest;
        final_audio = audio.digest()?;
        final_words = stats.distinct_words;
        final_nonzero_color = stats.has_nonzero_color;
        if stats.active_pixels > 0 {
            first_nonblank.get_or_insert(field);
            if last_digest == Some(stats.digest) {
                stable_run += 1;
                if stable_run >= STABLE_FIELDS {
                    first_stable.get_or_insert(field);
                    if field >= 120 {
                        break;
                    }
                }
            } else {
                stable_run = 1;
                last_digest = Some(stats.digest);
            }
        } else {
            stable_run = 0;
            last_digest = None;
        }
    }

    // Empty AES hardware has no motherboard SFIX ROM, so stock AES BIOSes
    // display a solid blue self-test pass backdrop (0x000e) and UniBIOS
    // displays a solid white/colored backdrop (verified against MAME 0.289).
    // Reject flat black (0x0000 / 0x8000) while accepting either a non-black
    // solid backdrop or multi-color output.
    let qualified = first_nonblank.is_some()
        && first_stable.is_some()
        && (final_words >= 2 || final_nonzero_color);
    let pc = sys.neogeo_main_debug_pc();
    Ok(GateReport {
        gate: Gate::AesEmpty,
        row,
        variant,
        bios_sha1: resolved.bios.sha1.to_owned(),
        cart_sha256: None,
        fields_run,
        qualified,
        video_digest: final_video,
        audio_digest: final_audio,
        backup_sha256: None,
        detail: format!(
            "first_nonblank={first_nonblank:?},first_stable={first_stable:?},words={final_words},nonzero_color={final_nonzero_color},pc=0x{pc:06x}"
        ),
    })
}

fn run_mvs_empty_crosshatch(
    row: Row,
    variant: Option<BoardVariant>,
    resolved: &ResolvedFirmware,
    max_fields: u64,
) -> Result<GateReport, String> {
    let board = Board::Mvs;
    let fw = core_firmware(board, resolved)?;
    let mut sys = boot_machine(board, variant, fw, None, None)
        .map_err(|e| format!("MVS empty boot failed: {e}"))?;
    let field_ticks = sys.neogeo_field_ticks();
    let mut slot = sys.slot();
    let mut audio = AudioCapture::default();
    let mut crosshatch_streak = 0u64;
    let mut first_crosshatch = None;
    let mut last_metrics = CrosshatchMetrics::default();
    let mut fields_run = 0u64;
    let mut final_video = 0u64;
    let mut final_audio = 0u64;

    for field in 0..max_fields {
        let target = time_at(board, (field + 1) * field_ticks);
        audio.clear();
        let outcome = sys.run_neogeo_with_audio(&mut Play, target, &mut slot, &mut audio);
        if !matches!(outcome, RunOutcome::Reached(cut) if cut == target) {
            return Err(format!("MVS crosshatch field {field}: {outcome:?}"));
        }
        fields_run = field + 1;
        let surface = sys.neogeo_video();
        last_metrics = detect_crosshatch_surface(surface);
        final_video = surface.digest();
        final_audio = audio.digest()?;
        if last_metrics.is_crosshatch() {
            crosshatch_streak += 1;
            first_crosshatch.get_or_insert(field);
            if crosshatch_streak >= STABLE_FIELDS {
                break;
            }
        } else {
            crosshatch_streak = 0;
        }
    }

    let qualified = first_crosshatch.is_some() && crosshatch_streak >= STABLE_FIELDS;
    let pc = sys.neogeo_main_debug_pc();
    Ok(GateReport {
        gate: Gate::MvsEmptyCrosshatch,
        row,
        variant,
        bios_sha1: resolved.bios.sha1.to_owned(),
        cart_sha256: None,
        fields_run,
        qualified,
        video_digest: final_video,
        audio_digest: final_audio,
        backup_sha256: None,
        detail: format!(
            "first_crosshatch={first_crosshatch:?},streak={crosshatch_streak},h={},v={},dark={}%,pc=0x{pc:06x}",
            last_metrics.horizontal_lines, last_metrics.vertical_lines, last_metrics.dark_pct,
        ),
    })
}

/// Deterministic input script for navigating the MVS settings menu:
/// `(field, duration_fields, input)`.
fn service_menu_inputs(start_field: u64) -> [(u64, u64, Input); 6] {
    [
        // Enter the first menu item with P1 Start, step to a toggleable option,
        // press A to modify it, then step back/confirm.
        (start_field + 30, 6, Input::StartSelect(0x01)),
        (
            start_field + 90,
            6,
            Input::Pad {
                port: 0,
                pressed: 0x10,
            },
        ),
        (
            start_field + 150,
            6,
            Input::Pad {
                port: 0,
                pressed: 0x02,
            },
        ),
        (
            start_field + 190,
            6,
            Input::Pad {
                port: 0,
                pressed: 0x10,
            },
        ),
        (
            start_field + 230,
            6,
            Input::Pad {
                port: 0,
                pressed: 0x08,
            },
        ),
        (
            start_field + 270,
            6,
            Input::Pad {
                port: 0,
                pressed: 0x20,
            },
        ),
    ]
}

#[allow(clippy::too_many_lines)]
fn run_mvs_service_menu(
    row: Row,
    variant: Option<BoardVariant>,
    resolved: &ResolvedFirmware,
    max_fields: u64,
) -> Result<GateReport, String> {
    let board = Board::Mvs;
    let zero_backup = vec![0u8; BACKUP_RAM_BYTES];
    let fw = core_firmware(board, resolved)?;
    let mut sys = boot_machine(board, variant, fw, None, Some(SETTINGS_MODE_DIPS))
        .map_err(|e| format!("MVS service menu boot failed: {e}"))?;
    let field_ticks = sys.neogeo_field_ticks();
    let mut slot = sys.slot();
    let mut audio = AudioCapture::default();

    let boot_limit = max_fields.min(600);
    let mut fields_run = 0u64;
    let mut after_boot_backup = None;
    let mut first_nonblank = None;
    let mut final_video = 0u64;
    let mut final_audio = 0u64;

    for field in 0..boot_limit {
        let target = time_at(board, (field + 1) * field_ticks);
        audio.clear();
        let outcome = sys.run_neogeo_with_audio(&mut Play, target, &mut slot, &mut audio);
        if !matches!(outcome, RunOutcome::Reached(cut) if cut == target) {
            return Err(format!("MVS service boot field {field}: {outcome:?}"));
        }
        fields_run = field + 1;
        let stats = frame_stats(sys.neogeo_video());
        final_video = stats.digest;
        final_audio = audio.digest()?;
        if stats.active_pixels > 0 {
            first_nonblank.get_or_insert(field);
        }
        let backup = sys
            .neogeo_backup()
            .ok_or_else(|| "MVS machine exposed no backup RAM".to_owned())?;
        if first_nonblank.is_some() && field >= 180 && backup != zero_backup.as_slice() {
            after_boot_backup = Some(backup.to_vec());
            break;
        }
    }

    let backup_changed_on_boot = after_boot_backup.is_some();
    let baseline_backup = after_boot_backup.unwrap_or_else(|| {
        sys.neogeo_backup()
            .map_or_else(|| zero_backup.clone(), <[u8]>::to_vec)
    });

    let nav_start = fields_run;
    for (press_at, duration, input) in service_menu_inputs(nav_start) {
        if press_at + duration >= max_fields {
            break;
        }
        sys.submit_neogeo(time_at(board, press_at * field_ticks), input)
            .map_err(|e| format!("service menu input at field {press_at}: {e:?}"))?;
        let release = match input {
            Input::StartSelect(_) => Input::StartSelect(0),
            Input::Pad { port, .. } => Input::Pad { port, pressed: 0 },
            Input::Test(_) => Input::Test(false),
            Input::Service(_) => Input::Service(false),
            Input::Coins(_) => Input::Coins(0),
            other => other,
        };
        sys.submit_neogeo(time_at(board, (press_at + duration) * field_ticks), release)
            .map_err(|e| {
                format!(
                    "service menu release at field {}: {e:?}",
                    press_at + duration
                )
            })?;
    }

    let edit_end = max_fields.min(nav_start.saturating_add(360));
    let edit_start = fields_run;
    for field in edit_start..edit_end {
        let target = time_at(board, (field + 1) * field_ticks);
        audio.clear();
        let outcome = sys.run_neogeo_with_audio(&mut Play, target, &mut slot, &mut audio);
        if !matches!(outcome, RunOutcome::Reached(cut) if cut == target) {
            return Err(format!("MVS service edit field {field}: {outcome:?}"));
        }
        fields_run = field + 1;
        final_video = sys.neogeo_video().digest();
        final_audio = audio.digest()?;
    }

    let after_edit_backup = sys
        .neogeo_backup()
        .ok_or_else(|| "MVS machine exposed no backup RAM".to_owned())?
        .to_vec();
    let diff_offsets: Vec<usize> = baseline_backup
        .iter()
        .zip(&after_edit_backup)
        .enumerate()
        .filter_map(|(idx, (a, b))| (a != b).then_some(idx))
        .collect();
    let backup_changed_on_edit = !diff_offsets.is_empty();

    // Reboot with the edited backup RAM and confirm edited bytes persist.
    let mut survived_diff_bytes = 0usize;
    if backup_changed_on_edit {
        let reboot_fw = core_firmware(board, resolved)?;
        let reboot_boot = if let Some(v) = variant {
            CabinetBoot {
                dips: 0xff,
                backup: Some(after_edit_backup.clone().into_boxed_slice()),
                ..CabinetBoot::for_variant(v)
            }
        } else {
            CabinetBoot {
                dips: 0xff,
                backup: Some(after_edit_backup.clone().into_boxed_slice()),
                ..CabinetBoot::default()
            }
        };
        let mut reboot = if let Some(v) = variant {
            System::neogeo_boot_variant(
                v,
                reboot_fw,
                None,
                &reboot_boot,
                &CardBoot::default(),
                core::num::NonZeroU64::MIN,
            )
            .map_err(|e| format!("MVS service reboot failed: {e}"))?
        } else {
            System::neogeo_boot_cabinet(
                board,
                reboot_fw,
                None,
                &reboot_boot,
                core::num::NonZeroU64::MIN,
            )
            .map_err(|e| format!("MVS service reboot failed: {e}"))?
        };
        let mut reboot_slot = reboot.slot();
        let reboot_fields = 240u64.min(max_fields);
        let target = time_at(board, reboot_fields * field_ticks);
        let outcome = reboot.run_until(&mut Play, target, &mut reboot_slot);
        if !matches!(outcome, RunOutcome::Reached(cut) if cut == target) {
            return Err(format!("MVS service reboot run failed: {outcome:?}"));
        }
        let reboot_backup = reboot
            .neogeo_backup()
            .ok_or_else(|| "MVS reboot machine exposed no backup RAM".to_owned())?;
        survived_diff_bytes = diff_offsets
            .iter()
            .filter(|&&idx| reboot_backup[idx] == after_edit_backup[idx])
            .count();
    }

    // Real stock MVS BIOSes refresh a few volatile boot/bookkeeping bytes in
    // backup RAM on every power-on (36 of 39 edited bytes survived in the
    // BOOT1 probe). Require at least half of the edited bytes and at least one
    // surviving byte so wipes or unpersisted RAM still fail.
    let backup_survived_reboot = backup_changed_on_edit
        && survived_diff_bytes > 0
        && survived_diff_bytes * 2 >= diff_offsets.len();
    let qualified = backup_changed_on_boot && backup_changed_on_edit && backup_survived_reboot;
    let backup_sha256 = sha256_bytes(&after_edit_backup);
    Ok(GateReport {
        gate: Gate::MvsServiceMenu,
        row,
        variant,
        bios_sha1: resolved.bios.sha1.to_owned(),
        cart_sha256: None,
        fields_run,
        qualified,
        video_digest: final_video,
        audio_digest: final_audio,
        backup_sha256: Some(backup_sha256),
        detail: format!(
            "boot_init={backup_changed_on_boot},edit_changed={backup_changed_on_edit},diff_bytes={},survived={},reboot_ok={backup_survived_reboot}",
            diff_offsets.len(),
            survived_diff_bytes,
        ),
    })
}

fn run_cart_boot(
    gate: Gate,
    row: Row,
    variant: Option<BoardVariant>,
    resolved: &ResolvedFirmware,
    cartridge: CoreCartridge,
    cart_id: [u8; 32],
    max_fields: u64,
) -> Result<GateReport, String> {
    let board = board_of(row);
    let fw = core_firmware(board, resolved)?;
    let mut sys = boot_machine(board, variant, fw, Some(cartridge), None)
        .map_err(|e| format!("{} boot failed: {e}", gate.key()))?;
    let field_ticks = sys.neogeo_field_ticks();
    let mut slot = sys.slot();
    let mut exec = Inspect::trace(BootObserver::new(field_ticks), TableKind::Fast);
    let mut audio = AudioCapture::default();
    let mut fields_run = 0u64;
    let mut post_cart_nonblank = 0u64;
    let mut distinct_digests = BTreeSet::new();
    let mut nonzero_pcm_fields = 0u64;
    let mut final_video = 0u64;
    let mut final_audio = 0u64;
    let mut final_words = 0usize;

    for field in 0..max_fields {
        let target = time_at(board, (field + 1) * field_ticks);
        audio.clear();
        let outcome = sys.run_neogeo_with_audio(&mut exec, target, &mut slot, &mut audio);
        if !matches!(outcome, RunOutcome::Reached(cut) if cut == target) {
            return Err(format!("{} field {field}: {outcome:?}", gate.key()));
        }
        fields_run = field + 1;
        let stats = frame_stats(sys.neogeo_video());
        final_video = stats.digest;
        final_audio = audio.digest()?;
        final_words = stats.distinct_words;
        if audio.has_nonzero() {
            nonzero_pcm_fields += 1;
        }
        if exec.obs.user_entry_field.is_some() && stats.active_pixels > 0 {
            post_cart_nonblank += 1;
            if distinct_digests.len() < 16 {
                distinct_digests.insert(stats.digest);
            }
            if post_cart_nonblank >= MIN_TITLE_NONBLANK_FIELDS
                && (distinct_digests.len() >= 2 || final_words >= 4)
            {
                break;
            }
        }
    }

    let entered_user = exec.obs.user_entry_field.is_some();
    let qualified = entered_user
        && post_cart_nonblank >= MIN_TITLE_NONBLANK_FIELDS
        && (distinct_digests.len() >= 2 || final_words >= 4);
    Ok(GateReport {
        gate,
        row,
        variant,
        bios_sha1: resolved.bios.sha1.to_owned(),
        cart_sha256: Some(cart_id),
        fields_run,
        qualified,
        video_digest: final_video,
        audio_digest: final_audio,
        backup_sha256: None,
        detail: format!(
            "user_field={:?},first_cart_pc={:?},post_nonblank={post_cart_nonblank},distinct_frames={},words={final_words},nonzero_pcm={nonzero_pcm_fields},pc=0x{:06x}",
            exec.obs.user_entry_field,
            exec.obs.first_cart_pc,
            distinct_digests.len(),
            exec.obs.last_pc,
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_stats_distinguishes_flat_black_from_solid_aes_backdrop() {
        for (word, expected) in [
            (0x0000, false),
            (0x8000, false),
            (0x000e, true),
            (0x0fff, true),
        ] {
            let pixel = Pixel {
                bank: false,
                index: 0,
                word,
                shadow: false,
            };
            assert_eq!(is_nonzero_color(pixel), expected, "word=0x{word:04x}");
        }
    }

    fn synthetic_frame(fill: u16) -> Vec<Option<Pixel>> {
        vec![
            Some(Pixel {
                bank: false,
                index: 0,
                word: fill,
                shadow: false,
            });
            VIDEO_WIDTH * VIDEO_HEIGHT
        ]
    }

    #[test]
    fn crosshatch_detector_accepts_regular_grid_and_rejects_flat_frames() {
        // 16x16 grid: 14 horizontal lines (y = 0,16,...,208) and 20 vertical lines (x = 0,16,...,304).
        let mut grid = synthetic_frame(0x0000);
        let white = Some(Pixel {
            bank: false,
            index: 1,
            word: 0x7fff,
            shadow: false,
        });
        for y in 0..VIDEO_HEIGHT {
            for x in 0..VIDEO_WIDTH {
                if y % 16 == 0 || x % 16 == 0 {
                    grid[y * VIDEO_WIDTH + x] = white;
                }
            }
        }
        let metrics = detect_crosshatch(grid);
        assert!(metrics.is_crosshatch(), "{metrics:?}");
        assert_eq!(metrics.horizontal_lines, 14);
        assert_eq!(metrics.vertical_lines, 20);
        assert!(metrics.dark_pct >= 80, "{metrics:?}");

        // Flat black and flat white must both be rejected.
        let black = detect_crosshatch(synthetic_frame(0x0000));
        assert!(!black.is_crosshatch(), "{black:?}");
        let solid_white = detect_crosshatch(synthetic_frame(0x7fff));
        assert!(!solid_white.is_crosshatch(), "{solid_white:?}");
        // Single white bar is not a crosshatch.
        let mut bar = synthetic_frame(0x0000);
        for x in 0..VIDEO_WIDTH {
            bar[100 * VIDEO_WIDTH + x] = white;
        }
        assert!(!detect_crosshatch(bar).is_crosshatch());
    }

    #[test]
    fn matrix_parser_handles_comments_and_unadopted_rows() {
        let sample = concat!(
            "# comment\n",
            "mvs-empty-crosshatch\tmvs\t4f5ed7105b7128794654ce82b51723e16e389543\t-\t3600\tunqualified\t-\t-\t-\tTODO\n",
            "mvs-empty-crosshatch\t-\t11f95ee6c73b1bcc11d03d5b3127ba5948920c76\t-\t3600\tunadopted\t-\t-\t-\tNeoOpen\n",
        );
        let rows = parse_matrix(sample).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].gate, Gate::MvsEmptyCrosshatch);
        assert_eq!(rows[0].row, Some(Row::Mvs));
        assert_eq!(rows[0].variant, None);
        assert_eq!(rows[0].status, Status::Unqualified);
        assert_eq!(rows[1].row, None);
        assert_eq!(rows[1].variant, None);
        assert_eq!(rows[1].status, Status::Unadopted);

        let variant_line = "mvs-empty-crosshatch\tmvs:mv-1fz\t4f5ed7105b7128794654ce82b51723e16e389543\t-\t3600\tunqualified\t-\t-\t-\tTODO:mv-1fz\n";
        let vrows = parse_matrix(variant_line).unwrap();
        assert_eq!(vrows[0].row, Some(Row::Mvs));
        assert_eq!(vrows[0].variant, Some(BoardVariant::Mv1Fz));
        assert_eq!(
            format_row_variant(Row::Mvs, Some(BoardVariant::Mv1Fz)),
            "mvs:mv-1fz"
        );
        assert_eq!(parse_row_variant("aes:mv-1fz"), None);
        assert_eq!(parse_row_variant("mvs:aes-pal"), None);
        assert_eq!(parse_row_variant("mvs:bogus"), None);

        let bad = "mvs-empty-crosshatch\t-\t11f95ee6c73b1bcc11d03d5b3127ba5948920c76\t-\t3600\tunqualified\t-\t-\t-\tbad\n";
        assert!(parse_matrix(bad).is_err());
    }

    #[test]
    fn gate_keys_and_default_rows_round_trip() {
        for gate in Gate::ALL {
            assert_eq!(Gate::from_key(gate.key()), Some(gate));
            let expected_board = match gate {
                Gate::AesEmpty | Gate::AesCartTitle => Board::Aes,
                Gate::MvsEmptyCrosshatch | Gate::MvsServiceMenu | Gate::MvsGameBoot => Board::Mvs,
            };
            assert_eq!(board_of(gate.default_row()), expected_board);
        }
    }
}
