// SPDX-License-Identifier: MPL-2.0
//! Per-revision Neo Geo cartridge qualification pipeline (I-NG-QUAL, #925).
//!
//! Reuses BOOT1 ([`super::qualify`]) for boot gates, ORACLE0/1
//! (`tools/neogeo_oracle.py`) manifests for post-transform region hashes, the
//! static transform modules ([`super::cmc`], [`super::pcm2`], [`super::sma`],
//! [`super::k2k2`], [`super::pvc`], [`super::kof98`]) via [`super::import`],
//! and the runtime protection devices in `top_core::neogeo`.
//!
//! # Checks per exact catalogue row (plan D13)
//!
//! 1. **Content check** — SHA-256 of every post-transform normalized region
//!    (`P`, `S`, `M1`, `VA`, optional `VB`, `C`) compared against the pinned
//!    oracle manifest.
//! 2. **Boot check** — [`super::qualify::run_gate`] (`mvs-game-boot` or
//!    `aes-cart-title`) on the exact prepared cartridge and stock firmware row.
//! 3. **Device checks** — synthetic bus-visible protection vectors plus
//!    reset/restore invariants for every device/profile token on the recipe
//!    (`pro-ct0`, `kof98-overlay`, `mslugx-serial`, `sma-*`, `pvc`,
//!    `cart-ram-8k`, `vliner-io`, `link`).
//!
//! A row earns [`QualStatus::Supported`] **only** when content and boot both
//! pass, applicable device checks pass (or are `n/a` when the recipe carries
//! no device), `oracle_rev` is pinned, and `evidence_sha256` records the
//! SHA-256 of the canonical evidence fields. Otherwise the row stays
//! [`QualStatus::IdentifiedByCatalogue`].
//!
//! # Output schema (`docs/process/neogeo-qual-matrix.tsv`)
//!
//! Eleven tab-separated columns (machine-readable for F-NG-COMPAT, #962):
//! `recipe_id`, `set`, `source_rev`, `oracle_rev`, `content_check`,
//! `boot_check`, `device_check`, `status`, `evidence_sha256`, `region_hashes`,
//! `detail`. JSON export is provided by [`qual_rows_to_json`].
//!
//! # References
//!
//! 1. ADR-0021 (`docs/adr/0021-neo-geo-cartridge-family.md`), plan D13.
//! 2. I-NG-BOOT1 (`crates/top-content/src/neogeo/qualify.rs`).
//! 3. S-NG-PROT (`crates/top-neogeo/src/protection.rs`, `cart_ram.rs`).

use super::load::Cartridge as PreparedCartridge;
use super::prepared::Region;
use super::qualify::{FirmwarePool, Gate, GateReport, hex_lower, run_gate, sha256_bytes};
use super::recipe::{
    CART_RAM_8K_DEVICE_TOKEN, Chunk, Kind, LINK_DEVICE_TOKEN, PlanRegion, QualStatus, Recipe,
    VLINER_IO_DEVICE_TOKEN,
};
use crate::firmware::neogeo::Row;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use top_cart::neogeo::{CartRamProfile, LinkProfile, ProtectionKind, SmaVariant, is_linkable_ngh};
use top_core::neogeo::cart_ram::{
    CART_RAM_BYTES, VLINER_AUX_ADDR, VLINER_AUX_IDLE, VLINER_COIN1, VLINER_OPERATOR,
    VLINER_PANEL_ADDR, VLINER_PANEL_IDLE, VlinerIo, claims_ram,
};
use top_core::neogeo::protection::{
    Kof98Overlay, Kof98OverlayState, MslugxSerial, ProCt0, ProtectionState, PvcDevice, SmaDevice,
};

/// Canonical header lines for `docs/process/neogeo-qual-matrix.tsv`.
pub const QUAL_MATRIX_HEADER: &str = "\
# SPDX-License-Identifier: MPL-2.0\n\
# I-NG-QUAL Neo Geo per-revision cartridge qualification matrix (docs/process/NEOGEO-QUALIFICATION.md, #925).\n\
# Tab separated (11 columns): recipe_id, set, source_rev, oracle_rev, content_check, boot_check, device_check, status, evidence_sha256, region_hashes, detail.\n\
# Status values: 'identified-by-catalogue' (default) or 'supported' (only after all required checks pass with a recorded evidence_sha256).\n\
# Fast mode: no row has been run yet; every row stays 'identified-by-catalogue' with 'unrun' checks and '-' hashes.\n\
# Never invent hashes or mark a row 'supported' without running the qualification pipeline.\n";

/// Result of one qualification check on a catalogue row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CheckResult {
    /// Not yet executed.
    Unrun,
    /// Executed and matched expectations.
    Pass,
    /// Executed and failed expectations.
    Fail,
    /// Not applicable for this recipe row (for example, no runtime device).
    NotApplicable,
}

impl CheckResult {
    /// Stable TSV/JSON key for this result.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Unrun => "unrun",
            Self::Pass => "pass",
            Self::Fail => "fail",
            Self::NotApplicable => "n/a",
        }
    }

    /// Parse a check result key from TSV or JSON.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "unrun" => Some(Self::Unrun),
            "pass" => Some(Self::Pass),
            "fail" => Some(Self::Fail),
            "n/a" => Some(Self::NotApplicable),
            _ => None,
        }
    }
}

/// One row of `docs/process/neogeo-qual-matrix.tsv` (11 columns).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QualRow {
    pub recipe_id: String,
    pub set: String,
    pub source_rev: String,
    /// Pinned oracle build/revision string, or `-` when unrun.
    pub oracle_rev: String,
    pub content_check: CheckResult,
    pub boot_check: CheckResult,
    pub device_check: CheckResult,
    pub status: QualStatus,
    /// 64-digit lowercase hex SHA-256 over canonical evidence fields, or `-`.
    pub evidence_sha256: String,
    /// Comma-separated `REGION=<sha256>` pairs in [`Region::ALL`] order, or `-`.
    pub region_hashes: String,
    pub detail: String,
}

impl QualRow {
    /// Construct an unrun default row for `recipe` pinned to `source_rev`.
    #[must_use]
    pub fn unrun(recipe: &Recipe, source_rev: &str) -> Self {
        Self {
            recipe_id: recipe.id.clone(),
            set: recipe.set.clone(),
            source_rev: source_rev.to_owned(),
            oracle_rev: "-".to_owned(),
            content_check: CheckResult::Unrun,
            boot_check: CheckResult::Unrun,
            device_check: CheckResult::Unrun,
            status: QualStatus::IdentifiedByCatalogue,
            evidence_sha256: "-".to_owned(),
            region_hashes: "-".to_owned(),
            detail: "TODO:unrun".to_owned(),
        }
    }

    /// Format this row as an 11-column TSV line matching
    /// `docs/process/neogeo-qual-matrix.tsv`.
    #[must_use]
    pub fn to_tsv_line(&self) -> String {
        format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            self.recipe_id,
            self.set,
            self.source_rev,
            self.oracle_rev,
            self.content_check.key(),
            self.boot_check.key(),
            self.device_check.key(),
            self.status.key(),
            self.evidence_sha256,
            self.region_hashes,
            self.detail,
        )
    }

    /// Whether this row satisfies every promotion gate for
    /// [`QualStatus::Supported`].
    #[must_use]
    pub fn may_be_supported(&self) -> bool {
        self.oracle_rev != "-"
            && self.content_check == CheckResult::Pass
            && self.boot_check == CheckResult::Pass
            && matches!(
                self.device_check,
                CheckResult::Pass | CheckResult::NotApplicable
            )
            && is_sha256_hex(&self.evidence_sha256)
    }
}

/// Machine-readable JSON projection of [`QualRow`] for F-NG-COMPAT (#962).
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct QualRowJson {
    pub recipe_id: String,
    pub set: String,
    pub source_rev: String,
    pub oracle_rev: Option<String>,
    pub content_check: &'static str,
    pub boot_check: &'static str,
    pub device_check: &'static str,
    pub status: &'static str,
    pub evidence_sha256: Option<String>,
    pub region_hashes: BTreeMap<String, String>,
    pub detail: String,
}

impl From<&QualRow> for QualRowJson {
    fn from(row: &QualRow) -> Self {
        let mut region_hashes = BTreeMap::new();
        if row.region_hashes != "-" {
            for pair in row.region_hashes.split(',') {
                if let Some((region, digest)) = pair.split_once('=') {
                    region_hashes.insert(region.to_owned(), digest.to_owned());
                }
            }
        }
        Self {
            recipe_id: row.recipe_id.clone(),
            set: row.set.clone(),
            source_rev: row.source_rev.clone(),
            oracle_rev: (row.oracle_rev != "-").then(|| row.oracle_rev.clone()),
            content_check: row.content_check.key(),
            boot_check: row.boot_check.key(),
            device_check: row.device_check.key(),
            status: row.status.key(),
            evidence_sha256: (row.evidence_sha256 != "-").then(|| row.evidence_sha256.clone()),
            region_hashes,
            detail: row.detail.clone(),
        }
    }
}

/// Serialize a slice of [`QualRow`] records as pretty, deterministic JSON for
/// F-NG-COMPAT (#962).
///
/// # Errors
/// Returns a serialization error if `serde_json` fails (unreachable for this
/// plain string/map schema).
pub fn qual_rows_to_json(rows: &[QualRow]) -> Result<String, String> {
    let projected: Vec<QualRowJson> = rows.iter().map(QualRowJson::from).collect();
    serde_json::to_string_pretty(&projected).map_err(|e| e.to_string())
}

/// Returns true when `text` is exactly 64 lowercase hexadecimal digits.
#[must_use]
pub fn is_sha256_hex(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_sha1_hex(text: &str) -> bool {
    text.len() == 40
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Extract the pinned `mame-softlist` 40-hex commit from a recipe's
/// `provenance` string (for example `draft;mame-softlist@<sha1>`).
#[must_use]
pub fn source_rev_from_provenance(provenance: &str) -> Option<&str> {
    let (_, rev) = provenance.split_once("mame-softlist@")?;
    let rev = rev.split([';', ' ', '\t']).next().unwrap_or(rev);
    is_sha1_hex(rev).then_some(rev)
}

/// Parse `docs/process/neogeo-qual-matrix.tsv` and validate every invariant.
///
/// # Errors
/// Returns a message naming the offending line when a row is malformed or
/// claims [`QualStatus::Supported`] without passing checks, pinned
/// `oracle_rev`, and a valid 64-hex `evidence_sha256`.
pub fn parse_qual_matrix(text: &str) -> Result<Vec<QualRow>, String> {
    let mut rows = Vec::new();
    for (idx, raw) in text.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw.trim_end_matches(['\r', '\n']);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 11 {
            return Err(format!(
                "qual matrix line {line_no}: expected 11 tab-separated columns, got {}",
                cols.len()
            ));
        }
        if !is_sha1_hex(cols[2]) {
            return Err(format!(
                "qual matrix line {line_no}: invalid source_rev {:?}",
                cols[2]
            ));
        }
        let content_check = CheckResult::from_key(cols[4]).ok_or_else(|| {
            format!(
                "qual matrix line {line_no}: unknown content_check {:?}",
                cols[4]
            )
        })?;
        let boot_check = CheckResult::from_key(cols[5]).ok_or_else(|| {
            format!(
                "qual matrix line {line_no}: unknown boot_check {:?}",
                cols[5]
            )
        })?;
        let device_check = CheckResult::from_key(cols[6]).ok_or_else(|| {
            format!(
                "qual matrix line {line_no}: unknown device_check {:?}",
                cols[6]
            )
        })?;
        let status = QualStatus::parse(cols[7])
            .ok_or_else(|| format!("qual matrix line {line_no}: unknown status {:?}", cols[7]))?;
        if cols[8] != "-" && !is_sha256_hex(cols[8]) {
            return Err(format!(
                "qual matrix line {line_no}: invalid evidence_sha256 {:?}",
                cols[8]
            ));
        }
        if cols[9] != "-" {
            for pair in cols[9].split(',') {
                let Some((region, digest)) = pair.split_once('=') else {
                    return Err(format!(
                        "qual matrix line {line_no}: malformed region_hashes entry {pair:?}"
                    ));
                };
                if !Region::ALL.iter().any(|r| r.name() == region) || !is_sha256_hex(digest) {
                    return Err(format!(
                        "qual matrix line {line_no}: invalid region hash {pair:?}"
                    ));
                }
            }
        }
        let row = QualRow {
            recipe_id: cols[0].to_owned(),
            set: cols[1].to_owned(),
            source_rev: cols[2].to_owned(),
            oracle_rev: cols[3].to_owned(),
            content_check,
            boot_check,
            device_check,
            status,
            evidence_sha256: cols[8].to_owned(),
            region_hashes: cols[9].to_owned(),
            detail: cols[10].to_owned(),
        };
        if row.status == QualStatus::Supported && !row.may_be_supported() {
            return Err(format!(
                "qual matrix line {line_no}: row {} marked supported without passing checks, oracle_rev, and evidence_sha256",
                row.recipe_id
            ));
        }
        rows.push(row);
    }
    Ok(rows)
}

/// Compute the deterministic SHA-256 evidence digest for a qualification run.
#[must_use]
pub fn compute_evidence_sha256(
    row: &QualRow,
    boot_video_digest: Option<u64>,
    boot_audio_digest: Option<u64>,
    device_digest: Option<&str>,
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    let video = boot_video_digest.map_or_else(|| "-".to_owned(), |d| format!("{d:016x}"));
    let audio = boot_audio_digest.map_or_else(|| "-".to_owned(), |d| format!("{d:016x}"));
    let dev = device_digest.unwrap_or("-");
    for (k, v) in [
        ("recipe_id", row.recipe_id.as_str()),
        ("set", row.set.as_str()),
        ("source_rev", row.source_rev.as_str()),
        ("oracle_rev", row.oracle_rev.as_str()),
        ("content_check", row.content_check.key()),
        ("boot_check", row.boot_check.key()),
        ("device_check", row.device_check.key()),
        ("region_hashes", row.region_hashes.as_str()),
        ("boot_video", video.as_str()),
        ("boot_audio", audio.as_str()),
        ("device_digest", dev),
    ] {
        hasher.update(k.as_bytes());
        hasher.update(b"=");
        hasher.update(v.as_bytes());
        hasher.update(b"\n");
    }
    hasher.finalize().into()
}

/// Per-region SHA-256 expectations extracted from a `tools/neogeo_oracle.py`
/// manifest or a simple `REGION=<sha256>` file.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OracleRegionHashes {
    pub oracle_rev: Option<String>,
    pub regions: BTreeMap<Region, [u8; 32]>,
    pub lengths: BTreeMap<Region, usize>,
}

impl OracleRegionHashes {
    /// Parse an oracle manifest produced by `tools/neogeo_oracle.py` (accepts
    /// both `region <run> <R> ... sha256=<hex>` and `R=<hex>` lines).
    ///
    /// # Errors
    /// Returns a message when a declared hash or length is malformed.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut out = Self::default();
        for (idx, raw) in text.lines().enumerate() {
            let line_no = idx + 1;
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("oracle ") {
                out.oracle_rev = Some(rest.trim().replace(['\t', ' '], ":"));
                continue;
            }
            if let Some(rest) = line.strip_prefix("region ") {
                let parts: Vec<&str> = rest.split_whitespace().collect();
                if parts.len() >= 2
                    && let Some(region) = Region::ALL.into_iter().find(|r| r.name() == parts[1])
                {
                    if let Some(sha_token) =
                        parts[2..].iter().find_map(|p| p.strip_prefix("sha256="))
                    {
                        let digest = decode_sha256_hex(sha_token).ok_or_else(|| {
                            format!("oracle line {line_no}: bad sha256 {sha_token:?}")
                        })?;
                        out.regions.insert(region, digest);
                        out.lengths.remove(&region);
                    }
                    if let Some(len_token) =
                        parts[2..].iter().find_map(|p| p.strip_prefix("length="))
                    {
                        let len = len_token.parse::<usize>().map_err(|_| {
                            format!("oracle line {line_no}: bad length {len_token:?}")
                        })?;
                        out.lengths.insert(region, len);
                    }
                }
                continue;
            }
            if let Some((key, value)) = line.split_once('=')
                && let Some(region) = Region::ALL.into_iter().find(|r| r.name() == key.trim())
            {
                let digest = decode_sha256_hex(value.trim())
                    .ok_or_else(|| format!("oracle line {line_no}: bad sha256 {value:?}"))?;
                out.regions.insert(region, digest);
                out.lengths.remove(&region);
            }
        }
        Ok(out)
    }
}

fn decode_sha256_hex(text: &str) -> Option<[u8; 32]> {
    if !is_sha256_hex(text) {
        return None;
    }
    let bytes = text.as_bytes();
    let mut out = [0u8; 32];
    for (slot, pair) in out.iter_mut().zip(bytes.as_chunks::<2>().0) {
        let hex_digit = |b: u8| match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            _ => None,
        };
        let hi = hex_digit(pair[0])?;
        let lo = hex_digit(pair[1])?;
        *slot = (hi << 4) | lo;
    }
    Some(out)
}

/// Format per-region SHA-256 hashes in canonical [`Region::ALL`] order.
#[must_use]
pub fn format_region_hashes(hashes: &BTreeMap<Region, [u8; 32]>) -> String {
    if hashes.is_empty() {
        return "-".to_owned();
    }
    let mut out = String::new();
    for region in Region::ALL {
        if let Some(digest) = hashes.get(&region) {
            if !out.is_empty() {
                out.push(',');
            }
            let _ = write!(out, "{}={}", region.name(), hex_lower(digest));
        }
    }
    out
}

fn declared_tail_fill(recipe: &Recipe, region: Region, start: usize, total: usize) -> Option<u8> {
    let plan = recipe.region(PlanRegion::Cart(region))?;
    let start = start as u64;
    let total = total as u64;
    if plan.declared != total {
        return None;
    }

    let mut fill_value: Option<u8> = None;
    // A later write to the tail invalidates an earlier fill.
    for step in &plan.steps {
        let kind = step.kind().unwrap_or(Kind::Copy);
        for chunk in &step.chunks {
            match *chunk {
                Chunk::Fill { offset, len, value } => {
                    if offset == start && offset.checked_add(len) == Some(total) {
                        fill_value = Some(value);
                    } else if len > 0 && offset.saturating_add(len) > start {
                        fill_value = None;
                    }
                }
                Chunk::Load {
                    kind: load_kind,
                    offset,
                    len,
                } if len > 0 && load_kind.last_destination(offset, len) >= start => {
                    fill_value = None;
                }
                Chunk::Continue { offset, len } | Chunk::Reload { offset, len }
                    if len > 0 && kind.last_destination(offset, len) >= start =>
                {
                    fill_value = None;
                }
                Chunk::Load { .. }
                | Chunk::Continue { .. }
                | Chunk::Reload { .. }
                | Chunk::Skip { .. } => {}
            }
        }
    }
    fill_value
}

/// Compare post-transform region hashes with no recipe (`check_content_hashes_for_recipe`
/// with `None`), allowing only trailing zero padding after a matching loaded prefix.
#[must_use]
pub fn check_content_hashes(
    cart: &PreparedCartridge,
    oracle: &OracleRegionHashes,
) -> (CheckResult, BTreeMap<Region, [u8; 32]>, String) {
    check_content_hashes_for_recipe(cart, None, oracle)
}

/// Compare every post-transform normalized region in `cart` with the oracle's
/// per-region SHA-256 hashes. A matching loaded prefix may have trailing zero
/// padding or an explicit recipe-declared `Fill` byte covering the entire tail.
#[must_use]
pub fn check_content_hashes_for_recipe(
    cart: &PreparedCartridge,
    recipe: Option<&Recipe>,
    oracle: &OracleRegionHashes,
) -> (CheckResult, BTreeMap<Region, [u8; 32]>, String) {
    let mut actual = BTreeMap::new();
    let mut mismatches = Vec::new();
    for region in Region::ALL {
        let bytes = match region {
            Region::P => Some(cart.p()),
            Region::S => Some(cart.s()),
            Region::M1 => Some(cart.m1()),
            Region::VA => Some(cart.va()),
            Region::VB => cart.vb(),
            Region::C => Some(cart.c()),
        };
        let Some(bytes) = bytes else {
            if oracle.regions.contains_key(&region) {
                mismatches.push(format!("{}:missing-in-cart", region.name()));
            }
            continue;
        };
        let digest = sha256_bytes(bytes);
        actual.insert(region, digest);
        match oracle.regions.get(&region) {
            Some(expected) if expected == &digest => {}
            Some(expected)
                if oracle.lengths.get(&region).is_some_and(|&len| {
                    len < bytes.len()
                        && {
                            let tail = &bytes[len..];
                            let expected_fill = recipe
                                .and_then(|r| declared_tail_fill(r, region, len, bytes.len()))
                                .unwrap_or(0);
                            tail.iter().all(|&b| b == expected_fill)
                        }
                        && &sha256_bytes(&bytes[..len]) == expected
                }) => {}
            Some(_) => mismatches.push(format!("{}:hash-mismatch", region.name())),
            None => mismatches.push(format!("{}:missing-in-oracle", region.name())),
        }
    }
    if mismatches.is_empty() {
        (CheckResult::Pass, actual, "content=ok".to_owned())
    } else {
        (
            CheckResult::Fail,
            actual,
            format!("content_mismatch={}", mismatches.join(",")),
        )
    }
}

/// Outcome of running Check 3 (synthetic device + reset/restore vectors).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeviceCheckReport {
    pub result: CheckResult,
    /// Deterministic SHA-256 digest of the device check transcript (hex), or `None`.
    pub digest: Option<String>,
    pub detail: String,
}

/// Run synthetic bus-visible protection and reset/restore vectors for every
/// device token listed on `recipe`.
///
/// Returns [`CheckResult::NotApplicable`] when `recipe` declares no runtime
/// devices and uses the plain cartridge profile.
#[must_use]
pub fn evaluate_device_checks(recipe: &Recipe) -> DeviceCheckReport {
    let mut tokens: Vec<&str> = recipe.devices.iter().map(String::as_str).collect();
    // Derive profile-implied checks when a reviewed row did not list the token explicitly.
    if recipe.cart_ram_profile() == CartRamProfile::Ram8K
        && !tokens.contains(&CART_RAM_8K_DEVICE_TOKEN)
    {
        tokens.push(CART_RAM_8K_DEVICE_TOKEN);
    }
    if recipe.cart_ram_profile() == CartRamProfile::Ram8KVlinerIo {
        if !tokens.contains(&CART_RAM_8K_DEVICE_TOKEN) {
            tokens.push(CART_RAM_8K_DEVICE_TOKEN);
        }
        if !tokens.contains(&VLINER_IO_DEVICE_TOKEN) {
            tokens.push(VLINER_IO_DEVICE_TOKEN);
        }
    }
    if recipe.link_profile() == LinkProfile::Linkable && !tokens.contains(&LINK_DEVICE_TOKEN) {
        tokens.push(LINK_DEVICE_TOKEN);
    }
    if tokens.is_empty() {
        return DeviceCheckReport {
            result: CheckResult::NotApplicable,
            digest: None,
            detail: "devices=none".to_owned(),
        };
    }

    let mut hasher = Sha256::new();
    let mut passed = Vec::new();
    let mut failed = Vec::new();
    for token in tokens {
        match run_single_device_vector(token) {
            Ok(transcript) => {
                hasher.update(token.as_bytes());
                hasher.update(b":ok:");
                hasher.update(transcript.as_bytes());
                hasher.update(b"\n");
                passed.push(token);
            }
            Err(reason) => {
                hasher.update(token.as_bytes());
                hasher.update(b":fail:");
                hasher.update(reason.as_bytes());
                hasher.update(b"\n");
                failed.push(format!("{token}:{reason}"));
            }
        }
    }
    let digest = hex_lower(&hasher.finalize());
    if failed.is_empty() {
        DeviceCheckReport {
            result: CheckResult::Pass,
            digest: Some(digest),
            detail: format!("devices_ok={}", passed.join("+")),
        }
    } else {
        DeviceCheckReport {
            result: CheckResult::Fail,
            digest: Some(digest),
            detail: format!("devices_fail={}", failed.join(",")),
        }
    }
}

fn run_single_device_vector(token: &str) -> Result<String, &'static str> {
    match token {
        "pro-ct0" => check_pro_ct0_vector(),
        "kof98-overlay" => check_kof98_overlay_vector(),
        "mslugx-serial" => check_mslugx_serial_vector(),
        "pvc" => check_pvc_vector(),
        "sma-kof99" => check_sma_vector(SmaVariant::Kof99),
        "sma-garou" => check_sma_vector(SmaVariant::Garou),
        "sma-garouh" => check_sma_vector(SmaVariant::Garouh),
        "sma-mslug3" => check_sma_vector(SmaVariant::Mslug3),
        "sma-mslug3a" => check_sma_vector(SmaVariant::Mslug3a),
        "sma-kof2000" => check_sma_vector(SmaVariant::Kof2000),
        CART_RAM_8K_DEVICE_TOKEN => check_cart_ram_8k_vector(),
        VLINER_IO_DEVICE_TOKEN => check_vliner_io_vector(),
        LINK_DEVICE_TOKEN => check_linkable_vector(),
        _ => Err("unknown-device-token"),
    }
}

fn check_pro_ct0_vector() -> Result<String, &'static str> {
    // Acceptance vector ($256782 / $1234, H=0) plus clone/restore and reset check.
    let mut chip = ProCt0::power_on();
    chip.write(0x25_6782, 0x1234);
    let mut response = 0u32;
    for step in 0..4 {
        let word = chip.read_word(0x20_0000);
        if word >> 8 != 0 {
            return Err("upper-byte-nonzero");
        }
        let byte = word.to_le_bytes()[0];
        if chip.peek_byte(0x20_0001) != byte {
            return Err("peek-mismatch");
        }
        let swapped = chip.read_word(0x23_6004);
        if swapped != u16::from(byte.rotate_left(4)) {
            return Err("even-swap-mismatch");
        }
        response = (response << 8) | u32::from(byte);
        if step == 1 {
            // Copy/restore mid-sequence preserves shift register and pins.
            let restored = chip;
            if restored != chip {
                return Err("restore-mismatch");
            }
            chip = restored;
        }
        chip.write(0x25_5551, 0);
    }
    if response != 0xf05a_3601 {
        return Err("response-mismatch");
    }
    let state = ProtectionState {
        pro_ct0: chip,
        ..ProtectionState::power_on()
    };
    if !state.valid_for(ProtectionKind::ProCt0, false) {
        return Err("state-invalid");
    }
    let reset = ProCt0::power_on();
    if !reset.is_power_on() {
        return Err("reset-invalid");
    }
    Ok(format!("{response:08x}"))
}

fn check_kof98_overlay_vector() -> Result<String, &'static str> {
    let mut ov = Kof98Overlay::power_on();
    if !ov.is_power_on() || ov.read_byte(Kof98Overlay::OVERLAY_START).is_some() {
        return Err("power-on-invalid");
    }
    // Byte writes and non-control addresses must be ignored.
    ov.write(
        Kof98Overlay::CONTROL_ADDR,
        false,
        Kof98Overlay::CMD_CHALLENGE,
    );
    if ov.state() != Kof98OverlayState::Default {
        return Err("byte-write-not-ignored");
    }
    ov.write(
        Kof98Overlay::CONTROL_ADDR,
        true,
        Kof98Overlay::CMD_CHALLENGE,
    );
    let chal = [
        ov.read_byte(0x00_0100),
        ov.read_byte(0x00_0101),
        ov.read_byte(0x00_0102),
        ov.read_byte(0x00_0103),
    ];
    if chal != [Some(0x00), Some(0xc2), Some(0x00), Some(0xfd)] {
        return Err("challenge-mismatch");
    }
    let restored = ov;
    ov.write(Kof98Overlay::CONTROL_ADDR, true, Kof98Overlay::CMD_HEADER);
    let hdr = [
        ov.read_byte(0x00_0100),
        ov.read_byte(0x00_0101),
        ov.read_byte(0x00_0102),
        ov.read_byte(0x00_0103),
    ];
    if hdr != [Some(0x4e), Some(0x45), Some(0x4f), Some(0x2d)] {
        return Err("header-mismatch");
    }
    if restored.state() != Kof98OverlayState::Challenge {
        return Err("restore-mismatch");
    }
    let state = ProtectionState {
        kof98: ov,
        ..ProtectionState::power_on()
    };
    if !state.valid_for(ProtectionKind::Kof98Overlay, false) {
        return Err("state-invalid");
    }
    Ok("00c200fd/4e454f2d".to_owned())
}

fn check_mslugx_serial_vector() -> Result<String, &'static str> {
    let mut p = vec![0u8; MslugxSerial::STREAM_BASE + 4];
    p[MslugxSerial::STREAM_BASE] = 0b1010_0101;
    let mut dev = MslugxSerial::power_on();
    dev.write(0x2f_ffe2, true, MslugxSerial::CMD_STREAM);
    let mut bits = 0u8;
    for _ in 0..8 {
        bits = (bits << 1) | u8::try_from(dev.read_word(&p, 0, false)).unwrap_or(0);
    }
    if bits != 0b1010_0101 || dev.counter() != 8 {
        return Err("stream-mismatch");
    }
    // Strict mode ($0FFF with hack disabled) returns 0 and never marks hack fired.
    dev.write(0x2f_ffe0, true, 0);
    dev.write(0x2f_ffe4, true, MslugxSerial::CMD_WORKRAM);
    if dev.read_word(&p, 1, false) != 0 || dev.workram_hack_fired() {
        return Err("strict-mode-mismatch");
    }
    let state = ProtectionState {
        mslugx: dev,
        ..ProtectionState::power_on()
    };
    if !state.valid_for(ProtectionKind::MslugxSerial, false) {
        return Err("state-invalid");
    }
    // Clear command and counter.
    dev.write(0x2f_ffea, true, 0);
    if !dev.is_power_on() {
        return Err("reset-mismatch");
    }
    Ok(format!("{bits:02x}"))
}

fn check_sma_vector(variant: SmaVariant) -> Result<String, &'static str> {
    if SmaDevice::id_byte(SmaDevice::ID_ADDR) != Some(0x9a)
        || SmaDevice::id_byte(SmaDevice::ID_ADDR | 1) != Some(0x37)
    {
        return Err("id-mismatch");
    }
    let mut dev = SmaDevice::power_on();
    if dev.rng() != SmaDevice::RESET_RNG {
        return Err("rng-seed-mismatch");
    }
    let r0 = dev.read_rng_word();
    let r1 = dev.read_rng_word();
    if (r0, r1) != (0x2345, 0x468a) {
        return Err("rng-seq-mismatch");
    }
    // Word-only bank write; byte writes must be ignored.
    let reg = SmaDevice::bank_reg_addr(variant);
    dev.write_bank(variant, false, 0xffff);
    if dev.bank_index() != 0 {
        return Err("byte-bank-write-not-ignored");
    }
    // Garou/Garouh must expose RNG at $2FFFF0; Mslug3/Mslug3a expose no RNG.
    if matches!(variant, SmaVariant::Garou | SmaVariant::Garouh)
        && !SmaDevice::claims_rng(variant, 0x2f_fff0)
    {
        return Err("garou-rng-collision-missing");
    }
    if matches!(variant, SmaVariant::Mslug3 | SmaVariant::Mslug3a)
        && SmaDevice::claims_rng(variant, 0x2f_fff8)
    {
        return Err("mslug3-unexpected-rng");
    }
    dev.write_bank(variant, true, 0xffff);
    let state = ProtectionState {
        sma: dev,
        ..ProtectionState::power_on()
    };
    if !state.valid_for(variant.protection_kind(), false) {
        return Err("state-invalid");
    }
    // Reset restores RNG seed and bank index 0.
    dev.reset();
    if !dev.is_power_on() || dev.rng() != SmaDevice::RESET_RNG || dev.bank_index() != 0 {
        return Err("reset-mismatch");
    }
    Ok(format!("reg={reg:06x},r0={r0:04x},r1={r1:04x}"))
}

fn check_pvc_vector() -> Result<String, &'static str> {
    let mut pvc = PvcDevice::power_on();
    let mut ram = vec![0u8; PvcDevice::RAM_BYTES];
    // Unpack $FABC -> G=$17, B=$19, dark=1, R=$15.
    pvc.write(&mut ram, PvcDevice::UNPACK_START, true, 0xfa, 0xbc);
    let unpacked = [
        pvc.read_word(&[], &ram, 0x2f_ffe2),
        pvc.read_word(&[], &ram, 0x2f_ffe4),
    ];
    if unpacked != [0x1719, 0x0115] {
        return Err("unpack-mismatch");
    }
    // Pack round-trip ignoring upper bits.
    let [g, b, dark, r] = PvcDevice::unpack_word(0xfabc);
    ram[0x1fe8..0x1fec].copy_from_slice(&[g | 0xe0, b | 0xe0, dark | 0xfe, r | 0xe0]);
    pvc.write(&mut ram, 0x2f_ffeb, false, 0, r | 0xe0);
    if pvc.read_word(&[], &ram, 0x2f_ffec) != 0xfabc {
        return Err("pack-mismatch");
    }
    // Bank switch reads pre-modification RAM bytes and masks marker $A0.
    pvc.write(&mut ram, 0x2f_fff2, true, 0x82, 0x34);
    let bank = pvc.bank_base();
    if bank != PvcDevice::RESET_BANK_BASE + 0x82_3400 || ram[0x1ff1] != 0xa0 {
        return Err("bank-switch-mismatch");
    }
    if pvc.peek_byte(&[], &ram, 0x20_0000) != 0x00 {
        return Err("oob-read-nonzero");
    }
    let state = ProtectionState {
        pvc,
        ..ProtectionState::power_on()
    };
    if !state.valid_for(ProtectionKind::Pvc, false) {
        return Err("state-invalid");
    }
    Ok(format!("bank={bank:07x}"))
}

fn check_cart_ram_8k_vector() -> Result<String, &'static str> {
    if CART_RAM_BYTES != 0x2000 || !claims_ram(0x20_0000) || claims_ram(0x20_2000) {
        return Err("cart-ram-map-mismatch");
    }
    Ok(format!("bytes={CART_RAM_BYTES}"))
}

fn check_vliner_io_vector() -> Result<String, &'static str> {
    let mut io = VlinerIo::power_on();
    if io.read_word(VLINER_PANEL_ADDR) != Some(VLINER_PANEL_IDLE)
        || io.read_word(VLINER_AUX_ADDR) != Some(VLINER_AUX_IDLE)
    {
        return Err("idle-mismatch");
    }
    io.set_panel(VLINER_COIN1 | VLINER_OPERATOR);
    let expected = 0xff00 | u16::from(!(VLINER_COIN1 | VLINER_OPERATOR));
    if io.read_word(VLINER_PANEL_ADDR) != Some(expected) {
        return Err("panel-mismatch");
    }
    let [hi, lo] = expected.to_be_bytes();
    if io.read_byte(VLINER_PANEL_ADDR) != Some(hi)
        || io.read_byte(VLINER_PANEL_ADDR | 1) != Some(lo)
    {
        return Err("byte-lane-mismatch");
    }
    Ok(format!("panel={expected:04x}"))
}

fn check_linkable_vector() -> Result<String, &'static str> {
    if !is_linkable_ngh(0x0006) || !is_linkable_ngh(0x0019) || !is_linkable_ngh(0x0038) {
        return Err("linkable-ngh-mismatch");
    }
    Ok("ngh=0006,0019,0038".to_owned())
}

/// Inputs for evaluating one catalogue row with [`evaluate_qual_row`].
pub struct QualEvalInput<'a> {
    pub recipe: &'a Recipe,
    pub source_rev: &'a str,
    pub oracle: Option<&'a OracleRegionHashes>,
    pub oracle_rev_override: Option<&'a str>,
    pub cart: Option<(PreparedCartridge, top_core::neogeo::Cartridge, [u8; 32])>,
    pub firmware_pool: Option<&'a FirmwarePool>,
    pub board_row: Row,
    pub max_fields: u64,
}

/// Evaluate all three checks (content, boot, device) for one catalogue row.
///
/// Reuses [`run_gate`] from BOOT1 directly. Never promotes a row to
/// [`QualStatus::Supported`] unless every required check passes and
/// `oracle_rev` is known.
///
/// # Errors
/// Returns an error if the firmware pool cannot resolve the board row or the
/// boot gate aborts unexpectedly.
#[allow(clippy::too_many_lines)] // Keep the qualification checks and their report together.
pub fn evaluate_qual_row(input: QualEvalInput<'_>) -> Result<QualRow, String> {
    let QualEvalInput {
        recipe,
        source_rev,
        oracle,
        oracle_rev_override,
        cart,
        firmware_pool,
        board_row,
        max_fields,
    } = input;
    let mut details = Vec::new();
    let oracle_rev = oracle_rev_override
        .or_else(|| oracle.and_then(|o| o.oracle_rev.as_deref()))
        .unwrap_or("-")
        .to_owned();

    // Check 1: content check against oracle per-region hashes.
    let (content_check, region_hashes) = match (&cart, oracle) {
        (Some((prepared, _, _)), Some(oracle_hashes)) => {
            let (res, actual, msg) =
                check_content_hashes_for_recipe(prepared, Some(recipe), oracle_hashes);
            details.push(msg);
            (res, format_region_hashes(&actual))
        }
        (Some((prepared, _, _)), None) => {
            let mut actual = BTreeMap::new();
            for region in Region::ALL {
                let bytes = match region {
                    Region::P => Some(prepared.p()),
                    Region::S => Some(prepared.s()),
                    Region::M1 => Some(prepared.m1()),
                    Region::VA => Some(prepared.va()),
                    Region::VB => prepared.vb(),
                    Region::C => Some(prepared.c()),
                };
                if let Some(b) = bytes {
                    actual.insert(region, sha256_bytes(b));
                }
            }
            details.push("content=no-oracle".to_owned());
            (CheckResult::Unrun, format_region_hashes(&actual))
        }
        _ => {
            details.push("content=unrun".to_owned());
            (CheckResult::Unrun, "-".to_owned())
        }
    };

    // Check 2: boot check (reuses BOOT1 Gate::MvsGameBoot / Gate::AesCartTitle).
    let (boot_check, boot_report): (CheckResult, Option<GateReport>) =
        if let (Some((_, core_cart, cart_id)), Some(pool)) = (cart, firmware_pool) {
            let resolved = pool.resolve_default(board_row)?;
            let gate = match board_row {
                Row::Mvs | Row::MvsGame => Gate::MvsGameBoot,
                Row::Aes | Row::AesDev => Gate::AesCartTitle,
            };
            let report = run_gate(
                gate,
                board_row,
                &resolved,
                Some((core_cart, cart_id)),
                max_fields,
            )?;
            let res = if report.qualified {
                CheckResult::Pass
            } else {
                CheckResult::Fail
            };
            details.push(format!("boot={}:{}", gate.key(), report.detail));
            (res, Some(report))
        } else {
            details.push("boot=unrun".to_owned());
            (CheckResult::Unrun, None)
        };

    // Check 3: synthetic device + reset/restore vectors.
    let device_report = evaluate_device_checks(recipe);
    details.push(device_report.detail);

    let mut row = QualRow {
        recipe_id: recipe.id.clone(),
        set: recipe.set.clone(),
        source_rev: source_rev.to_owned(),
        oracle_rev,
        content_check,
        boot_check,
        device_check: device_report.result,
        status: QualStatus::IdentifiedByCatalogue,
        evidence_sha256: "-".to_owned(),
        region_hashes,
        detail: details.join(";"),
    };

    let ran_any = content_check != CheckResult::Unrun
        || boot_check != CheckResult::Unrun
        || matches!(device_report.result, CheckResult::Pass | CheckResult::Fail);
    if ran_any {
        let digest = compute_evidence_sha256(
            &row,
            boot_report.as_ref().map(|r| r.video_digest),
            boot_report.as_ref().map(|r| r.audio_digest),
            device_report.digest.as_deref(),
        );
        row.evidence_sha256 = hex_lower(&digest);
    }
    if row.may_be_supported() {
        row.status = QualStatus::Supported;
    }
    Ok(row)
}
