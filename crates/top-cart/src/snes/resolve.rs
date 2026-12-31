// SPDX-License-Identifier: MPL-2.0
//! Pure `#![no_std]` SNES D8 layout normalization, copier-header parsing,
//! deinterleaving, internal header scoring, and four-tier board resolution
//! (`crates/top-cart/src/snes/mod.rs` §§1–7).

use alloc::{vec, vec::Vec};
use core::fmt;

use super::{
    CX4_DUAL_ROM_BYTES, GsuRevision, Mapper, NecBusMap, NecChip, NecPart, UPD96050_RAM_BYTES,
};

/// Size of a recognized SNES copier header prefix in bytes.
pub const COPIER_HEADER_LEN: usize = 512;
/// Size of one `LoROM` 32 KiB block in bytes.
pub const BLOCK_32K: usize = 0x8000;
/// Size of one `HiROM` 64 KiB bank in bytes.
pub const BANK_64K: usize = 0x1_0000;
/// Maximum plain `LoROM` / `HiROM` cartridge extent (4 MiB).
pub const MAX_PLAIN_ROM: usize = 0x40_0000;
/// Maximum `ExHiROM` cartridge extent (8 MiB).
pub const MAX_EXHIROM: usize = 0x80_0000;
/// Largest program ROM of a MARIO CHIP 1 or GSU-1 board (1 MiB, note 10).
const MAX_GSU1_ROM: usize = 0x10_0000;
/// Game Pak RAM of the MARIO CHIP 1 board (32 KiB, note 10).
const MARIO_CHIP_RAM: usize = 0x8000;
/// Game Pak RAM of a later Super FX board whose header declares none (64 KiB, note 10).
const DEFAULT_GSU_RAM: usize = 0x1_0000;
/// Largest ROM of a DSP-n `LoROM` board whose ports are in the upper banks (1 MiB, note 11).
const MAX_UPPER_DSP_ROM: usize = 0x10_0000;

/// Recognized 512-byte copier header formats (§2).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CopierHeaderKind {
    None,
    Zero512,
    FfeSwc { hirom_hint: bool },
    Fig { hirom_hint: bool },
    GameDoctorSf3,
    SuperUfo,
    Explicit512,
}

impl CopierHeaderKind {
    /// Whether this representation carries a 512-byte copier prefix before payload.
    #[must_use]
    pub const fn has_prefix(self) -> bool {
        !matches!(self, Self::None)
    }
}

/// Supported payload block-interleave permutations (§3).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Interleave {
    Linear,
    SplitHalves,
    GameDoctor24Mbit,
    GameDoctorExtended,
    SuperFxType2,
}

/// Explicit or source-hash-bound layout declaration (§1, §3).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExplicitLayout {
    pub copier_512: bool,
    pub interleave: Interleave,
}

/// Durable or volatile cartridge RAM geometry resolved for a board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SramKind {
    None,
    Volatile(usize),
    Battery(usize),
}

impl SramKind {
    /// Installed cartridge RAM extent in bytes (`0` when absent).
    #[must_use]
    pub const fn bytes(self) -> usize {
        match self {
            Self::None => 0,
            Self::Volatile(len) | Self::Battery(len) => len,
        }
    }

    /// Whether external RAM is battery-backed and persists across power cycles.
    #[must_use]
    pub const fn is_battery(self) -> bool {
        matches!(self, Self::Battery(len) if len > 0)
    }
}

/// Slot media role requiring a named host composition (§7).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlotMediaRole {
    BsxMemoryPack,
    SufamiTurboSlot,
}

/// Winning resolution tier in the four-tier board precedence (§5).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BoardTier {
    Explicit,
    Manifest,
    HashCatalogue,
    HeaderFallback,
}

/// Resolved cartridge board profile passed into machine construction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BoardProfile {
    pub mapper: Mapper,
    /// The NEC DSP beside `mapper`, and where its ports are (notes 8, 11).
    pub nec: Option<NecPart>,
    pub sram: SramKind,
    pub fast_rom: bool,
    pub pcb: Option<&'static str>,
    pub provenance: BoardTier,
}

impl BoardProfile {
    fn accepts(self, rom_len: usize) -> bool {
        self.mapper.accepts(rom_len, self.sram.bytes())
            && self
                .nec
                .is_none_or(|part| part.board(self).valid_geometry(rom_len))
            && match self.mapper {
                Mapper::SuperFx { battery, .. } => battery == self.sram.is_battery(),
                Mapper::Sdd1 => matches!(self.sram, SramKind::None | SramKind::Battery(_)),
                Mapper::Obc1 { .. } | Mapper::Spc7110 { .. } | Mapper::SharpRtc | Mapper::St018 => {
                    self.sram.is_battery()
                }
                Mapper::LoRom { .. }
                | Mapper::HiRom
                | Mapper::ExHiRom
                | Mapper::Sa1 { .. }
                | Mapper::Cx4 { .. }
                | Mapper::Bsx { .. }
                | Mapper::SufamiTurbo { .. }
                | Mapper::Sgb { .. } => true,
            }
    }

    /// On-disk battery extent, including boards that persist internal SA-1 RAM.
    #[must_use]
    pub const fn battery_bytes(self) -> usize {
        match (self.mapper, self.sram) {
            (Mapper::Sa1 { battery: true }, ram) => {
                if ram.bytes() == 0 {
                    0x800
                } else {
                    ram.bytes()
                }
            }
            (Mapper::Sa1 { battery: false }, _) => 0,
            (_, SramKind::Battery(len)) => len,
            _ => 0,
        }
    }

    /// Whether two profiles agree on the complete machine-visible hardware wiring.
    #[must_use]
    pub const fn same_hardware(self, other: Self) -> bool {
        let same_nec = match (self.nec, other.nec) {
            (None, None) => true,
            (Some(a), Some(b)) => a.same(b),
            _ => false,
        };
        same_nec
            && self.mapper.identity() == other.mapper.identity()
            && self.sram.bytes() == other.sram.bytes()
            && self.battery_bytes() == other.battery_bytes()
            && self.fast_rom == other.fast_rom
    }
}

/// Verified manifest board binding (tier 2, §5).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ManifestBoard {
    pub expected_sha256: [u8; 32],
    pub expected_len: usize,
    pub profile: BoardProfile,
    /// When `true`, a verified manifest explicitly retains the base board for a
    /// patched image whose final digest is not separately listed.
    pub retain_for_patch: bool,
}

/// Verified canonical hash catalogue entry (tier 3, §5).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HashBoardEntry {
    pub canonical_sha256: [u8; 32],
    pub canonical_len: usize,
    pub profile: BoardProfile,
}

/// Internal SNES header location inspected by the fallback scorer (§4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HeaderLocation {
    LoRom,
    HiRom,
    ExHiRom,
    ExLoRom,
}

impl HeaderLocation {
    /// Normalized file offset of the 21-byte internal title.
    #[must_use]
    pub const fn title_offset(self) -> usize {
        match self {
            Self::LoRom => 0x00_7FC0,
            Self::HiRom => 0x00_FFC0,
            Self::ExHiRom => 0x40_FFC0,
            Self::ExLoRom => 0x40_7FC0,
        }
    }

    fn reset_opcode_offset(self, reset_vector: u16) -> Option<usize> {
        if reset_vector < 0x8000 {
            return None;
        }
        let reset = usize::from(reset_vector);
        match self {
            Self::LoRom => Some(reset - 0x8000),
            Self::HiRom => Some(reset),
            Self::ExHiRom => Some(0x40_0000 + reset),
            Self::ExLoRom => Some(0x40_0000 + (reset - 0x8000)),
        }
    }
}

/// Parsed internal SNES header and its deterministic plausibility score (§4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InternalHeader {
    pub location: HeaderLocation,
    pub title: [u8; 21],
    pub map_mode: u8,
    pub cart_type: u8,
    pub rom_exp: u8,
    pub sram_exp: u8,
    pub destination: u8,
    pub old_licensee: u8,
    pub mask_version: u8,
    pub complement: u16,
    pub checksum: u16,
    pub reset_vector: u16,
    pub first_opcode: u8,
    pub score: i32,
}

impl InternalHeader {
    /// Whether the checksum and complement are nonzero and sum to `$FFFF`.
    #[must_use]
    pub const fn valid_checksum(self) -> bool {
        self.checksum != 0 && self.checksum.wrapping_add(self.complement) == 0xFFFF
    }

    /// Map mode byte with `FastROM` bit 4 cleared.
    #[must_use]
    pub const fn mode_base(self) -> u8 {
        self.map_mode & !0x10
    }

    /// Whether the header advertises `FastROM` capability (bit 4 set).
    #[must_use]
    pub const fn fast_rom(self) -> bool {
        self.map_mode & 0x10 != 0
    }
}

/// Diagnostic explaining why a candidate layout passed or failed during automatic
/// representation inference (§1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LayoutCandidateDiagnostic {
    pub copier: CopierHeaderKind,
    pub interleave: Interleave,
    pub admitted: bool,
    pub reason: &'static str,
}

/// Typed diagnostics produced by SNES content and board resolution (D8).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SnesResolveError {
    Empty,
    CompositionRequired(SlotMediaRole),
    InvalidCopierHeader(&'static str),
    UnsupportedInterleave(&'static str),
    AmbiguousLayout(Vec<LayoutCandidateDiagnostic>),
    UnsupportedMapper(&'static str),
    InconsistentHeader(&'static str),
    AmbiguousBoard,
    InvalidExplicitBoard(&'static str),
    ManifestMismatch(&'static str),
    InvalidExtent,
}

impl fmt::Display for SnesResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("The SNES cartridge image is empty."),
            Self::CompositionRequired(SlotMediaRole::BsxMemoryPack) => {
                f.write_str("A .bs memory pack requires a BS-X host cartridge composition.")
            }
            Self::CompositionRequired(SlotMediaRole::SufamiTurboSlot) => {
                f.write_str("A .st cartridge requires a Sufami Turbo adapter composition.")
            }
            Self::InvalidCopierHeader(msg) => write!(f, "Invalid SNES copier header: {msg}."),
            Self::UnsupportedInterleave(msg) => write!(f, "Unsupported SNES interleave: {msg}."),
            Self::AmbiguousLayout(list) => {
                write!(
                    f,
                    "Ambiguous SNES image layout ({} candidate(s) evaluated).",
                    list.len()
                )
            }
            Self::UnsupportedMapper(msg) => write!(f, "Unsupported SNES mapper: {msg}."),
            Self::InconsistentHeader(msg) => write!(f, "Inconsistent SNES internal header: {msg}."),
            Self::AmbiguousBoard => {
                f.write_str("Ambiguous SNES board: multiple candidates tied or conflicted.")
            }
            Self::InvalidExplicitBoard(msg) => write!(f, "Invalid explicit SNES board: {msg}."),
            Self::ManifestMismatch(msg) => write!(f, "SNES manifest mismatch: {msg}."),
            Self::InvalidExtent => f.write_str("Invalid SNES cartridge image length."),
        }
    }
}

impl core::error::Error for SnesResolveError {}

/// Check whether a filename extension designates bare slot media (`.bs` / `.st`)
/// that requires an explicit host composition (§7).
#[must_use]
pub fn slot_media_role(extension: Option<&str>) -> Option<SlotMediaRole> {
    let ext = extension?;
    if ext.eq_ignore_ascii_case("bs") {
        Some(SlotMediaRole::BsxMemoryPack)
    } else if ext.eq_ignore_ascii_case("st") {
        Some(SlotMediaRole::SufamiTurboSlot)
    } else {
        None
    }
}

/// Apply one of the verified block-interleave permutations (§3) to `payload`
/// (bytes after any 512-byte copier header).
///
/// # Errors
/// Rejects payloads whose length violates the selected permutation's bank or
/// block bounds.
pub fn deinterleave(payload: &[u8], interleave: Interleave) -> Result<Vec<u8>, SnesResolveError> {
    match interleave {
        Interleave::Linear => Ok(payload.to_vec()),
        Interleave::SplitHalves => deinterleave_split_halves(payload),
        Interleave::GameDoctor24Mbit => {
            if payload.len() != 0x30_0000 {
                return Err(SnesResolveError::UnsupportedInterleave(
                    "Game Doctor 24 Mbit layout requires exactly 3 MiB",
                ));
            }
            let mut out = deinterleave_split_halves(&payload[..0x20_0000])?;
            let tail = deinterleave_split_halves(&payload[0x20_0000..])?;
            out.extend_from_slice(&tail);
            Ok(out)
        }
        Interleave::GameDoctorExtended => {
            if payload.len() <= MAX_PLAIN_ROM || payload.len() % BANK_64K != 0 {
                return Err(SnesResolveError::UnsupportedInterleave(
                    "Game Doctor extended layout requires > 4 MiB in whole 64 KiB banks",
                ));
            }
            let upper_len = payload.len() - MAX_PLAIN_ROM;
            let mut out = deinterleave_split_halves(&payload[upper_len..])?;
            let upper = deinterleave_split_halves(&payload[..upper_len])?;
            out.extend_from_slice(&upper);
            Ok(out)
        }
        Interleave::SuperFxType2 => deinterleave_superfx_type2(payload),
    }
}

fn deinterleave_split_halves(payload: &[u8]) -> Result<Vec<u8>, SnesResolveError> {
    if payload.is_empty() || payload.len() % BANK_64K != 0 {
        return Err(SnesResolveError::UnsupportedInterleave(
            "split-halves interleave requires positive whole 64 KiB banks",
        ));
    }
    let banks = payload.len() / BANK_64K;
    let mut out = vec![0u8; payload.len()];
    for bank in 0..banks {
        let lower_block = (banks + bank) * BLOCK_32K;
        let upper_block = bank * BLOCK_32K;
        let dst = bank * BANK_64K;
        out[dst..dst + BLOCK_32K].copy_from_slice(&payload[lower_block..lower_block + BLOCK_32K]);
        out[dst + BLOCK_32K..dst + BANK_64K]
            .copy_from_slice(&payload[upper_block..upper_block + BLOCK_32K]);
    }
    Ok(out)
}

fn deinterleave_superfx_type2(payload: &[u8]) -> Result<Vec<u8>, SnesResolveError> {
    if payload.is_empty() || payload.len() % BANK_64K != 0 {
        return Err(SnesResolveError::UnsupportedInterleave(
            "Super FX type 2 interleave requires positive whole 64 KiB banks",
        ));
    }
    let blocks = payload.len() / BLOCK_32K;
    let mut out = vec![0u8; payload.len()];
    for block in 0..blocks {
        // Swap bit pairs [4:3] and [2:1], preserving bit 0 and bits >= 5.
        let src_block = (block & !0x1E) | ((block & 0x18) >> 2) | ((block & 0x06) << 2);
        if src_block >= blocks {
            return Err(SnesResolveError::UnsupportedInterleave(
                "Super FX type 2 block permutation falls outside image bounds",
            ));
        }
        let src = src_block * BLOCK_32K;
        let dst = block * BLOCK_32K;
        out[dst..dst + BLOCK_32K].copy_from_slice(&payload[src..src + BLOCK_32K]);
    }
    Ok(out)
}

/// Inspect and score all fitting internal header candidates on canonical PRG
/// bytes (§4).
#[must_use]
pub fn score_headers(canonical: &[u8]) -> Vec<InternalHeader> {
    let mut out = Vec::new();
    for location in [
        HeaderLocation::LoRom,
        HeaderLocation::HiRom,
        HeaderLocation::ExHiRom,
        HeaderLocation::ExLoRom,
    ] {
        if let Some(header) = score_header_at(canonical, location) {
            out.push(header);
        }
    }
    out
}

fn score_header_at(canonical: &[u8], location: HeaderLocation) -> Option<InternalHeader> {
    let base = location.title_offset();
    let end = base.checked_add(0x40)?;
    let slice = canonical.get(base..end)?;
    let reset_vector = u16::from_le_bytes([slice[0x3C], slice[0x3D]]);
    let opcode_offset = location.reset_opcode_offset(reset_vector)?;
    let first_opcode = *canonical.get(opcode_offset)?;

    let mut title = [0u8; 21];
    title.copy_from_slice(&slice[0x00..0x15]);
    let map_mode = slice[0x15];
    let cart_type = slice[0x16];
    let rom_exp = slice[0x17];
    let sram_exp = slice[0x18];
    let destination = slice[0x19];
    let old_licensee = slice[0x1A];
    let mask_version = slice[0x1B];
    let complement = u16::from_le_bytes([slice[0x1C], slice[0x1D]]);
    let checksum = u16::from_le_bytes([slice[0x1E], slice[0x1F]]);

    let mode_base = map_mode & !0x10;
    let mut score: i32 = 0;
    let mode_matches = match location {
        HeaderLocation::LoRom => matches!(mode_base, 0x20 | 0x22 | 0x23),
        HeaderLocation::ExLoRom => matches!(mode_base, 0x20 | 0x22),
        HeaderLocation::HiRom => matches!(mode_base, 0x21 | 0x25 | 0x2a),
        HeaderLocation::ExHiRom => matches!(mode_base, 0x21 | 0x25),
    };
    if mode_matches {
        score += 1;
    }
    if (location == HeaderLocation::LoRom
        && map_mode == 0x30
        && cart_type == 0xf5
        && canonical.get(base - 1) == Some(&0x02))
        || cart_type < 0x08
        || matches!(
            (mode_base, cart_type),
            (0x23, 0x34 | 0x35)
                | (0x22, 0x43 | 0x45)
                | (0x20, 0x25)
                | (0x2a, 0xf5 | 0xf9)
                | (0x25, 0x55)
        )
        || (location == HeaderLocation::LoRom
            && mode_base == 0x20
            && matches!(cart_type, 0x13..=0x15 | 0x1a | 0xf3 | 0xf6))
    {
        score += 1;
    }
    if rom_exp < 0x10 {
        score += 1;
    }
    if sram_exp < 0x08 {
        score += 1;
    }
    if checksum != 0 && checksum.wrapping_add(complement) == 0xFFFF {
        score += 8;
    }
    match first_opcode {
        0x18 | 0x78 | 0x4C | 0x5C | 0x20 | 0x22 | 0x9C => score += 8,
        0xC2 | 0xE2 | 0xA9 | 0xA2 | 0xA0 => score += 4,
        0x00 | 0xFF | 0xCC => score -= 8,
        _ => {}
    }
    if score < 0 {
        score = 0;
    }

    Some(InternalHeader {
        location,
        title,
        map_mode,
        cart_type,
        rom_exp,
        sram_exp,
        destination,
        old_licensee,
        mask_version,
        complement,
        checksum,
        reset_vector,
        first_opcode,
        score,
    })
}

/// Resolve a supported board profile from canonical PRG bytes using internal header
/// fallback scoring (§4).
///
/// # Errors
/// Rejects tied or non-positive scores (`AmbiguousBoard`), `ExLoROM` or chip
/// headers for unsupported chips (`UnsupportedMapper`), and inconsistent RAM/extent declarations
/// (`InconsistentHeader`).
pub fn resolve_header_fallback(
    canonical: &[u8],
) -> Result<(BoardProfile, InternalHeader), SnesResolveError> {
    let candidates = score_headers(canonical);
    let best_score = candidates.iter().map(|h| h.score).max().unwrap_or(0);
    if best_score <= 0 {
        return Err(SnesResolveError::AmbiguousBoard);
    }
    let winners: Vec<InternalHeader> = candidates
        .into_iter()
        .filter(|h| h.score == best_score)
        .collect();
    if winners.len() != 1 {
        return Err(SnesResolveError::AmbiguousBoard);
    }
    let winner = winners[0];
    let nec = nec_from_header(winner, canonical);
    let mapper = mapper_from_header(winner, canonical, nec)?;
    let sram = match mapper {
        _ if nec.is_some() => nec_ram_from_header(winner)?,
        Mapper::SuperFx { battery, .. } => {
            let bytes = gsu_ram_bytes(winner, canonical);
            if battery {
                SramKind::Battery(bytes)
            } else {
                SramKind::Volatile(bytes)
            }
        }
        // The Cx4 board carries no RAM outside the chip.
        Mapper::Cx4 { .. } => SramKind::None,
        _ => sram_from_header(winner)?,
    };
    let board = BoardProfile {
        mapper,
        nec,
        sram,
        fast_rom: winner.fast_rom(),
        pcb: None,
        provenance: BoardTier::HeaderFallback,
    };
    if !board.accepts(canonical.len()) {
        return Err(SnesResolveError::InconsistentHeader(
            "Resolved mapper rejects cartridge ROM/SRAM extents",
        ));
    }
    Ok((board, winner))
}

/// The NEC DSP of a cartridge (note 11). The type byte says that there is one.
/// The title says which, because the header has no field for it.
fn nec_from_header(winner: InternalHeader, rom: &[u8]) -> Option<NecPart> {
    let title = winner.title.trim_ascii_end();
    let dsp = |bus_map| {
        let chip = match title {
            b"PILOTWINGS" => NecChip::Dsp1,
            b"DUNGEON MASTER" => NecChip::Dsp2,
            // "SD Gundam GX", in half-width katakana.
            b"SD\xb6\xde\xdd\xc0\xde\xd1GX" => NecChip::Dsp3,
            b"PLANETS CHAMP TG3000" | b"TOP GEAR 3000" => NecChip::Dsp4,
            _ => NecChip::Dsp1b,
        };
        Some(NecPart { chip, bus_map })
    };
    match (winner.location, winner.mode_base(), winner.cart_type) {
        (HeaderLocation::LoRom, 0x20, 0x03..=0x05) => dsp(if rom.len() > MAX_UPPER_DSP_ROM {
            NecBusMap::LoRomLower
        } else if winner.sram_exp != 0 {
            NecBusMap::LoRomUpperWide
        } else {
            NecBusMap::LoRomUpper
        }),
        (HeaderLocation::HiRom, 0x21, 0x03..=0x05) => dsp(NecBusMap::HiRom),
        (HeaderLocation::LoRom, 0x20, 0xf6)
            if rom.get(winner.location.title_offset() - 1) == Some(&0x01) =>
        {
            Some(NecPart {
                chip: if title == b"2DAN MORITA SHOUGI" {
                    NecChip::St011
                } else {
                    NecChip::St010
                },
                bus_map: NecBusMap::Seta,
            })
        }
        _ => None,
    }
}

/// RAM beside a NEC DSP (note 11). The size field decides whether there is
/// any, and type $05 that it has a battery.
fn nec_ram_from_header(winner: InternalHeader) -> Result<SramKind, SnesResolveError> {
    match (winner.cart_type, winner.sram_exp) {
        // The battery keeps the data RAM of the chip.
        (0xf6, _) => Ok(SramKind::Battery(UPD96050_RAM_BYTES)),
        (_, 0) => Ok(SramKind::None),
        (0x05, exponent @ 1..=7) => Ok(SramKind::Battery(1024 << exponent)),
        (_, exponent @ 1..=7) => Ok(SramKind::Volatile(1024 << exponent)),
        _ => Err(SnesResolveError::InconsistentHeader(
            "RAM cartridge type declares invalid SRAM size exponent",
        )),
    }
}

/// Game Pak RAM of a Super FX board (note 10). The ordinary RAM exponent is
/// zero on these cartridges; the extended header has a field of its own.
fn gsu_ram_bytes(winner: InternalHeader, rom: &[u8]) -> usize {
    match rom.get(winner.location.title_offset() - 3) {
        Some(&exponent @ 1..=7) => 1024 << exponent,
        _ if winner.cart_type == 0x13 => MARIO_CHIP_RAM,
        _ => DEFAULT_GSU_RAM,
    }
}

/// Super FX wiring (note 10). The header does not name the package: the ROM
/// extent separates the GSU-2, and the ROM-only type byte the MARIO CHIP 1.
fn super_fx_from_header(winner: InternalHeader, rom: &[u8]) -> Mapper {
    let revision = if rom.len() > MAX_GSU1_ROM {
        GsuRevision::Gsu2
    } else if winner.cart_type == 0x13 && gsu_ram_bytes(winner, rom) == MARIO_CHIP_RAM {
        GsuRevision::MarioChip1
    } else {
        GsuRevision::Gsu1
    };
    Mapper::SuperFx {
        revision,
        battery: matches!(winner.cart_type, 0x15 | 0x1a),
    }
}

/// What to tell the player about a chip the header declares and no rule above
/// resolves.
fn unsupported_chip(winner: InternalHeader, rom: &[u8]) -> &'static str {
    let subtype = rom.get(winner.location.title_offset() - 1);
    match (winner.cart_type, subtype) {
        (0x03..=0x05, _) => "the cartridge has a NEC DSP chip on an unknown board",
        (0xf6, Some(0x01)) => "the cartridge has a SETA ST010 or ST011 chip on an unknown board",
        (0x13..=0x1f, _) => "the cartridge has a Super FX chip on an unknown board",
        (0xf3, Some(0x10)) => "the cartridge has a Cx4 chip on an unknown board",
        (0x23..=0x2f, _) => "the cartridge has an OBC1 chip on an unknown board",
        (0x33..=0x3f, _) => "the cartridge has an SA-1 chip on an unknown board",
        (0x43..=0x4f, _) => "the cartridge has an S-DD1 chip on an unknown board",
        (0x53..=0x5f, _) => "the cartridge has an S-RTC chip on an unknown board",
        (0xf0..=0xff, _) => "the cartridge has a custom chip that its header does not identify",
        _ => "the header declares an unknown cartridge type",
    }
}

fn mapper_from_header(
    winner: InternalHeader,
    rom: &[u8],
    nec: Option<NecPart>,
) -> Result<Mapper, SnesResolveError> {
    let len = rom.len();
    if winner.location == HeaderLocation::LoRom
        && winner.map_mode == 0x30
        && winner.cart_type == 0xf5
        && rom.get(winner.location.title_offset() - 1) == Some(&0x02)
    {
        return Ok(Mapper::St018);
    }
    if winner.location == HeaderLocation::ExLoRom
        || (winner.mode_base() == 0x22
            && !(winner.location == HeaderLocation::LoRom
                && matches!(winner.cart_type, 0x43 | 0x45)))
    {
        return Err(SnesResolveError::UnsupportedMapper(
            "ExLoROM boards are not supported",
        ));
    }
    if winner.location == HeaderLocation::LoRom
        && winner.mode_base() == 0x23
        && matches!(winner.cart_type, 0x34 | 0x35)
    {
        return Ok(Mapper::Sa1 {
            battery: winner.cart_type == 0x35,
        });
    }
    match (winner.location, winner.mode_base(), winner.cart_type) {
        (HeaderLocation::LoRom, 0x22, 0x43 | 0x45) => return Ok(Mapper::Sdd1),
        (HeaderLocation::LoRom, 0x20, 0x25) => return Ok(Mapper::Obc1 { mirrors: true }),
        (HeaderLocation::HiRom, 0x2a, 0xf5 | 0xf9) => {
            return Ok(Mapper::Spc7110 {
                rtc: winner.cart_type == 0xf9,
            });
        }
        (HeaderLocation::ExHiRom, 0x25, 0x55) => return Ok(Mapper::SharpRtc),
        (HeaderLocation::LoRom, 0x20, 0x13..=0x15 | 0x1a) => {
            return Ok(super_fx_from_header(winner, rom));
        }
        (HeaderLocation::LoRom, 0x20, 0xf3)
            if rom.get(winner.location.title_offset() - 1) == Some(&0x10) =>
        {
            return Ok(Mapper::Cx4 {
                two_rom: len == CX4_DUAL_ROM_BYTES,
            });
        }
        _ => {}
    }
    if winner.cart_type >= 0x03 && nec.is_none() {
        return Err(SnesResolveError::UnsupportedMapper(unsupported_chip(
            winner, rom,
        )));
    }
    match (winner.location, winner.mode_base()) {
        (HeaderLocation::LoRom, 0x20) => {
            if len > MAX_PLAIN_ROM {
                return Err(SnesResolveError::InconsistentHeader(
                    "LoROM fallback exceeds 4 MiB",
                ));
            }
            Ok(Mapper::LoRom {
                lower_rom: false,
                full_sram: len < 0x20_0000,
            })
        }
        (HeaderLocation::HiRom, 0x21) => {
            if len > MAX_PLAIN_ROM {
                return Err(SnesResolveError::InconsistentHeader(
                    "HiROM fallback exceeds 4 MiB",
                ));
            }
            Ok(Mapper::HiRom)
        }
        (HeaderLocation::ExHiRom, 0x25) => {
            if len <= MAX_PLAIN_ROM || len > MAX_EXHIROM {
                return Err(SnesResolveError::InconsistentHeader(
                    "ExHiROM fallback requires > 4 MiB and <= 8 MiB",
                ));
            }
            Ok(Mapper::ExHiRom)
        }
        _ => Err(SnesResolveError::InconsistentHeader(
            "Map mode byte does not match winning header location",
        )),
    }
}

fn sram_from_header(winner: InternalHeader) -> Result<SramKind, SnesResolveError> {
    match winner.cart_type {
        0x00 | 0x43 => {
            if winner.sram_exp != 0 {
                return Err(SnesResolveError::InconsistentHeader(
                    "ROM-only cartridge type declares nonzero SRAM exponent",
                ));
            }
            Ok(SramKind::None)
        }
        0x34 | 0x35 if winner.mode_base() == 0x23 => {
            let bytes = match winner.sram_exp {
                0 => 0,
                1..=8 => 1024usize << winner.sram_exp,
                _ => {
                    return Err(SnesResolveError::InconsistentHeader(
                        "Invalid SA-1 BW-RAM size",
                    ));
                }
            };
            Ok(if winner.cart_type == 0x35 {
                SramKind::Battery(bytes)
            } else if bytes != 0 {
                SramKind::Volatile(bytes)
            } else {
                SramKind::None
            })
        }
        0x01 | 0x02 | 0x25 | 0x45 | 0x55 | 0xf5 | 0xf9 => {
            if winner.sram_exp == 0 || winner.sram_exp >= 0x08 {
                return Err(SnesResolveError::InconsistentHeader(
                    "RAM cartridge type declares invalid SRAM size exponent",
                ));
            }
            let bytes = 1024usize << usize::from(winner.sram_exp);
            if winner.cart_type == 0x01 {
                Ok(SramKind::Volatile(bytes))
            } else {
                Ok(SramKind::Battery(bytes))
            }
        }
        _ => Err(SnesResolveError::UnsupportedMapper(
            "the header declares an unknown cartridge type",
        )),
    }
}

/// Resolve board wiring from canonical PRG bytes and its SHA-256 digest using
/// the four-tier precedence: explicit -> manifest -> hash catalogue -> header
/// fallback (§5).
///
/// # Errors
/// Reports invalid explicit choices, manifest mismatches, conflicting hash rows,
/// or fallback failures without silently falling through an invalid higher tier.
pub fn resolve_board(
    canonical: &[u8],
    canonical_sha256: [u8; 32],
    base_sha256: Option<([u8; 32], usize)>,
    explicit_board: Option<BoardProfile>,
    manifest: Option<&ManifestBoard>,
    catalogue: &[HashBoardEntry],
) -> Result<BoardProfile, SnesResolveError> {
    if canonical.is_empty() {
        return Err(SnesResolveError::Empty);
    }

    // Tier 1: Explicit board choice.
    if let Some(mut profile) = explicit_board {
        if !profile.accepts(canonical.len()) {
            return Err(SnesResolveError::InvalidExplicitBoard(
                "Explicit board mapper rejects cartridge ROM or SRAM extent",
            ));
        }
        profile.provenance = BoardTier::Explicit;
        return Ok(profile);
    }

    // Tier 2: Verified manifest.
    if let Some(manifest) = manifest {
        let matches_final = manifest.expected_sha256 == canonical_sha256
            && manifest.expected_len == canonical.len();
        let matches_base = manifest.retain_for_patch
            && base_sha256.is_some_and(|(hash, len)| {
                manifest.expected_sha256 == hash && manifest.expected_len == len
            });
        if !matches_final && !matches_base {
            return Err(SnesResolveError::ManifestMismatch(
                "Manifest digest or length does not match canonical PRG",
            ));
        }
        if !manifest.profile.accepts(canonical.len()) {
            return Err(SnesResolveError::ManifestMismatch(
                "Manifest board rejects canonical PRG or SRAM extent",
            ));
        }
        let mut profile = manifest.profile;
        profile.provenance = BoardTier::Manifest;
        return Ok(profile);
    }

    // Tier 3: Verified canonical hash catalogue.
    let matches: Vec<&HashBoardEntry> = catalogue
        .iter()
        .filter(|row| {
            row.canonical_sha256 == canonical_sha256 && row.canonical_len == canonical.len()
        })
        .collect();
    #[cfg(any(feature = "board-exceptions", feature = "identify"))]
    if canonical.len() == super::ST018_CART_ROM_BYTES {
        use sha1::{Digest, Sha1};
        let digest: [u8; 20] = Sha1::digest(canonical).into();
        if digest == super::st018::ST018_CART_SHA1 {
            let profile = super::St018BoardSpec.profile(BoardTier::HashCatalogue);
            if matches
                .iter()
                .any(|entry| !entry.profile.same_hardware(profile))
            {
                return Err(SnesResolveError::AmbiguousBoard);
            }
            return Ok(profile);
        }
    }
    if let Some(first) = matches.first() {
        if matches
            .iter()
            .skip(1)
            .any(|other| !first.profile.same_hardware(other.profile))
        {
            return Err(SnesResolveError::AmbiguousBoard);
        }
        if !first.profile.accepts(canonical.len()) {
            return Err(SnesResolveError::InvalidExtent);
        }
        let mut profile = first.profile;
        profile.provenance = BoardTier::HashCatalogue;
        return Ok(profile);
    }

    // Tier 4: Internal header fallback.
    resolve_header_fallback(canonical).map(|(profile, _)| profile)
}

/// Inspect a 512-byte prefix for a recognized copier header signature (§2).
///
/// Returns `Ok(Some(kind))` for FFE, FIG, Game Doctor SF 3, Super UFO, or an
/// all-zero 512-byte prefix; `Ok(None)` when no recognized signature matches;
/// and `Err(InvalidCopierHeader)` when a recognized descriptor has an invalid
/// length, multipart flag, or unsupported FFE type.
///
/// # Errors
/// Reports invalid lengths or multipart flags on recognized copier envelopes.
pub fn inspect_copier_prefix(
    bytes: &[u8],
    extension: Option<&str>,
) -> Result<Option<CopierHeaderKind>, SnesResolveError> {
    if bytes.len() <= COPIER_HEADER_LEN {
        return Ok(None);
    }
    let header = &bytes[..COPIER_HEADER_LEN];
    let payload_len = bytes.len() - COPIER_HEADER_LEN;

    // 1. Game Doctor SF 3 envelope.
    if header.starts_with(b"GAME DOCTOR SF 3") {
        if payload_len % BLOCK_32K != 0 {
            return Err(SnesResolveError::InvalidCopierHeader(
                "Game Doctor SF 3 payload is not a multiple of 32 KiB",
            ));
        }
        return Ok(Some(CopierHeaderKind::GameDoctorSf3));
    }

    // 2. Super UFO envelope.
    if &header[8..16] == b"SUPERUFO" {
        if payload_len % BLOCK_32K != 0 {
            return Err(SnesResolveError::InvalidCopierHeader(
                "Super UFO payload is not a multiple of 32 KiB",
            ));
        }
        return Ok(Some(CopierHeaderKind::SuperUfo));
    }

    // 3. Super Wild Card / Super Magicom (FFE) magic `AA BB 04` at bytes 8..11.
    if header[8] == 0xAA && header[9] == 0xBB {
        if header[10] != 0x04 {
            return Err(SnesResolveError::InvalidCopierHeader(
                "FFE file type is not an eligible SNES ROM image",
            ));
        }
        if header[2] & 0x40 != 0 {
            return Err(SnesResolveError::InvalidCopierHeader(
                "FFE multipart flag is set",
            ));
        }
        let blocks_8k = usize::from(u16::from_le_bytes([header[0], header[1]]));
        let declared_len =
            blocks_8k
                .checked_mul(8192)
                .ok_or(SnesResolveError::InvalidCopierHeader(
                    "FFE declared length overflow",
                ))?;
        if declared_len == 0 || declared_len != payload_len {
            return Err(SnesResolveError::InvalidCopierHeader(
                "FFE declared length does not match payload",
            ));
        }
        let hirom_hint = header[2] & 0x10 != 0;
        return Ok(Some(CopierHeaderKind::FfeSwc { hirom_hint }));
    }

    // 4. Bare all-zero 512-byte prefix (requires payload multiple of 32 KiB).
    if header.iter().all(|&b| b == 0) {
        if payload_len % BLOCK_32K == 0 {
            return Ok(Some(CopierHeaderKind::Zero512));
        }
        return Ok(None);
    }

    // 5. Super Pro Fighter (FIG): no magic, bytes 6..512 all zero, known bytes 3..6.
    if header[6..COPIER_HEADER_LEN].iter().all(|&b| b == 0)
        && let Some(hirom_hint) = fig_hirom_hint(header[3], header[4], header[5])
    {
        if header[2] != 0 {
            return Err(SnesResolveError::InvalidCopierHeader(
                "FIG multipart flag is set",
            ));
        }
        let blocks_8k = usize::from(u16::from_le_bytes([header[0], header[1]]));
        let declared_len =
            blocks_8k
                .checked_mul(8192)
                .ok_or(SnesResolveError::InvalidCopierHeader(
                    "FIG declared length overflow",
                ))?;
        if declared_len == 0 || declared_len != payload_len {
            if extension.is_some_and(|e| e.eq_ignore_ascii_case("fig")) {
                return Err(SnesResolveError::InvalidCopierHeader(
                    "FIG declared length does not match payload",
                ));
            }
            return Ok(None);
        }
        return Ok(Some(CopierHeaderKind::Fig { hirom_hint }));
    }

    Ok(None)
}

const fn fig_hirom_hint(b3: u8, b4: u8, b5: u8) -> Option<bool> {
    match (b3, b4, b5) {
        (0x00, 0x77 | 0x47, 0x83) | (0x00, 0x00, 0x80 | 0x00) | (0x00, 0x11, 0x02) => Some(false),
        (0x80, 0x77 | 0xF7, 0x83) | (0x80, 0xDD | 0xFD, 0x82) | (0x80, 0xDD, 0x02) => Some(true),
        _ => None,
    }
}

/// Normalized SNES PRG bytes and the layout metadata that produced them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NormalizedLayout {
    pub prg: Vec<u8>,
    pub copier: CopierHeaderKind,
    pub interleave: Interleave,
}

/// Normalize raw SNES cartridge bytes according to D8 rules (§1–§3).
///
/// When `explicit` is `Some`, strips/deinterleaves exactly as declared (and
/// allows nonstandard lengths). Otherwise applies only verified copier-header
/// and interleave rules, refusing size-residue guessing with `AmbiguousLayout`.
///
/// The `has_known_board` callback lets the caller (e.g. `top-content`) signal
/// whether a candidate canonical PRG matches a verified manifest or hash row
/// during automatic layout disambiguation.
///
/// # Errors
/// Returns typed D8 layout or copier diagnostics on invalid or ambiguous inputs.
pub fn normalize_layout(
    bytes: &[u8],
    extension: Option<&str>,
    explicit: Option<ExplicitLayout>,
    mut has_known_board: impl FnMut(&[u8]) -> Option<Mapper>,
) -> Result<NormalizedLayout, SnesResolveError> {
    if let Some(role) = slot_media_role(extension) {
        return Err(SnesResolveError::CompositionRequired(role));
    }
    if bytes.is_empty() {
        return Err(SnesResolveError::Empty);
    }

    if let Some(layout) = explicit {
        let (payload, copier) = if layout.copier_512 {
            let payload = bytes
                .get(COPIER_HEADER_LEN..)
                .filter(|p| !p.is_empty())
                .ok_or(SnesResolveError::InvalidCopierHeader(
                    "Explicit 512-byte copier header exceeds input length",
                ))?;
            (payload, CopierHeaderKind::Explicit512)
        } else {
            (bytes, CopierHeaderKind::None)
        };
        let prg = deinterleave(payload, layout.interleave)?;
        return Ok(NormalizedLayout {
            prg,
            copier,
            interleave: layout.interleave,
        });
    }

    let copier = inspect_copier_prefix(bytes, extension)?;
    let raw_linear_eligible = bytes.len() % BLOCK_32K == 0;
    let residue_512 =
        bytes.len() > COPIER_HEADER_LEN && bytes.len() % BLOCK_32K == COPIER_HEADER_LEN;

    // Recognize signed/structured copier headers first.
    if let Some(kind) = copier
        && let Some(resolved) =
            normalize_copier_layout(bytes, kind, raw_linear_eligible, &mut has_known_board)?
    {
        return Ok(resolved);
    }

    if raw_linear_eligible {
        return Ok(NormalizedLayout {
            prg: bytes.to_vec(),
            copier: CopierHeaderKind::None,
            interleave: Interleave::Linear,
        });
    }

    if residue_512 {
        return Err(SnesResolveError::AmbiguousLayout(vec![
            LayoutCandidateDiagnostic {
                copier: CopierHeaderKind::None,
                interleave: Interleave::Linear,
                admitted: false,
                reason: "size residue of 512 bytes without recognized copier metadata",
            },
        ]));
    }

    Err(SnesResolveError::InvalidExtent)
}

fn normalize_copier_layout(
    bytes: &[u8],
    kind: CopierHeaderKind,
    raw_linear_eligible: bool,
    has_known_board: &mut impl FnMut(&[u8]) -> Option<Mapper>,
) -> Result<Option<NormalizedLayout>, SnesResolveError> {
    let payload = &bytes[COPIER_HEADER_LEN..];
    match kind {
        CopierHeaderKind::FfeSwc { hirom_hint } => {
            let _ = check_linear_hint(payload, hirom_hint, has_known_board)?;
            Ok(Some(NormalizedLayout {
                prg: payload.to_vec(),
                copier: kind,
                interleave: Interleave::Linear,
            }))
        }
        CopierHeaderKind::Fig { hirom_hint } => {
            if raw_linear_eligible
                && (has_known_board(bytes).is_some() || resolve_header_fallback(bytes).is_ok())
            {
                return Err(SnesResolveError::AmbiguousLayout(vec![
                    LayoutCandidateDiagnostic {
                        copier: CopierHeaderKind::None,
                        interleave: Interleave::Linear,
                        admitted: true,
                        reason: "linear raw candidate also has valid board identification",
                    },
                    LayoutCandidateDiagnostic {
                        copier: kind,
                        interleave: Interleave::Linear,
                        admitted: true,
                        reason: "FIG prefix candidate matched header fields",
                    },
                ]));
            }
            let _ = check_linear_hint(payload, hirom_hint, has_known_board)?;
            Ok(Some(NormalizedLayout {
                prg: payload.to_vec(),
                copier: kind,
                interleave: Interleave::Linear,
            }))
        }
        CopierHeaderKind::Zero512 => {
            if has_known_board(payload).is_some() || resolve_header_fallback(payload).is_ok() {
                Ok(Some(NormalizedLayout {
                    prg: payload.to_vec(),
                    copier: kind,
                    interleave: Interleave::Linear,
                }))
            } else {
                Err(SnesResolveError::AmbiguousLayout(vec![
                    LayoutCandidateDiagnostic {
                        copier: kind,
                        interleave: Interleave::Linear,
                        admitted: false,
                        reason: "all-zero 512-byte prefix remainder failed board identification",
                    },
                ]))
            }
        }
        CopierHeaderKind::GameDoctorSf3 | CopierHeaderKind::SuperUfo => {
            resolve_envelope_interleave(payload, kind, has_known_board).map(Some)
        }
        CopierHeaderKind::None | CopierHeaderKind::Explicit512 => Ok(None),
    }
}

fn check_linear_hint(
    payload: &[u8],
    hirom_hint: bool,
    has_known_board: &mut impl FnMut(&[u8]) -> Option<Mapper>,
) -> Result<Mapper, SnesResolveError> {
    let mapper = if let Some(mapper) = has_known_board(payload) {
        mapper
    } else {
        resolve_header_fallback(payload)
            .map_err(|_| {
                SnesResolveError::InvalidCopierHeader(
                    "Copier payload lacks valid board identification",
                )
            })?
            .0
            .mapper
    };
    let is_hi = mapper.hirom_family();
    if is_hi != hirom_hint {
        return Err(SnesResolveError::InvalidCopierHeader(
            "Copier low/high map flag conflicts with cartridge board",
        ));
    }
    Ok(mapper)
}

fn resolve_envelope_interleave(
    payload: &[u8],
    copier: CopierHeaderKind,
    has_known_board: &mut impl FnMut(&[u8]) -> Option<Mapper>,
) -> Result<NormalizedLayout, SnesResolveError> {
    let mut order = vec![Interleave::Linear];
    if payload.len() % BANK_64K == 0 {
        order.push(Interleave::SplitHalves);
        if copier == CopierHeaderKind::GameDoctorSf3 && payload.len() == 0x30_0000 {
            order.push(Interleave::GameDoctor24Mbit);
        }
        if copier == CopierHeaderKind::GameDoctorSf3 && payload.len() > MAX_PLAIN_ROM {
            order.push(Interleave::GameDoctorExtended);
        }
    }

    let mut diagnostics = Vec::with_capacity(order.len());
    let mut winners: Vec<(Interleave, Vec<u8>, bool)> = Vec::new();
    for interleave in order {
        let Ok(candidate) = deinterleave(payload, interleave) else {
            diagnostics.push(LayoutCandidateDiagnostic {
                copier,
                interleave,
                admitted: false,
                reason: "interleave transform rejected payload length",
            });
            continue;
        };
        let (valid, known_board) = if let Some(mapper) = has_known_board(&candidate) {
            (
                interleave == Interleave::Linear || mapper.hirom_family(),
                true,
            )
        } else {
            match resolve_header_fallback(&candidate) {
                Ok((profile, header)) => {
                    if interleave == Interleave::Linear {
                        (true, false)
                    } else {
                        (
                            profile.mapper.hirom_family() && header.valid_checksum(),
                            false,
                        )
                    }
                }
                Err(_) => (false, false),
            }
        };
        if valid {
            diagnostics.push(LayoutCandidateDiagnostic {
                copier,
                interleave,
                admitted: true,
                reason: "candidate passed board and header verification",
            });
            winners.push((interleave, candidate, known_board));
        } else {
            diagnostics.push(LayoutCandidateDiagnostic {
                copier,
                interleave,
                admitted: false,
                reason: "candidate failed canonical board or HiROM/ExHiROM checksum verification",
            });
        }
    }

    if winners.iter().any(|&(_, _, known)| known) {
        winners.retain(|&(_, _, known)| known);
    } else if copier == CopierHeaderKind::GameDoctorSf3
        && payload.len() == 0x30_0000
        && winners.len() == 2
        && winners
            .iter()
            .any(|&(il, _, _)| il == Interleave::SplitHalves)
        && winners
            .iter()
            .any(|&(il, _, _)| il == Interleave::GameDoctor24Mbit)
    {
        // Bank 0 upper 32 KiB and the permutation-invariant checksum agree under
        // both layouts for 3 MiB HiROM; SF3 24 Mbit splits 16 Mbit + 8 Mbit.
        winners.retain(|&(il, _, _)| il == Interleave::GameDoctor24Mbit);
    }

    if winners.len() == 1
        && let Some((interleave, prg, _)) = winners.pop()
    {
        Ok(NormalizedLayout {
            prg,
            copier,
            interleave,
        })
    } else {
        Err(SnesResolveError::AmbiguousLayout(diagnostics))
    }
}

#[cfg(test)]
mod misc_mapper_tests {
    use alloc::string::ToString;

    use super::*;

    #[test]
    fn header_fallback_identifies_misc_chip_wiring() {
        for (location, mode, kind, exp, size_mib, expected) in [
            (HeaderLocation::LoRom, 0x32, 0x43, 0, 4, Mapper::Sdd1),
            (HeaderLocation::LoRom, 0x32, 0x45, 3, 6, Mapper::Sdd1),
            (
                HeaderLocation::LoRom,
                0x30,
                0x25,
                3,
                2,
                Mapper::Obc1 { mirrors: true },
            ),
            (
                HeaderLocation::HiRom,
                0x3a,
                0xf5,
                3,
                2,
                Mapper::Spc7110 { rtc: false },
            ),
            (
                HeaderLocation::HiRom,
                0x3a,
                0xf9,
                3,
                5,
                Mapper::Spc7110 { rtc: true },
            ),
            (HeaderLocation::ExHiRom, 0x35, 0x55, 3, 5, Mapper::SharpRtc),
        ] {
            let mut rom = vec![0; size_mib * 0x10_0000];
            let base = location.title_offset();
            let entry = location.reset_opcode_offset(0x8000).unwrap();
            rom[entry] = 0x78;
            rom[base + 0x15..base + 0x19].copy_from_slice(&[mode, kind, 12, exp]);
            rom[base + 0x1c..base + 0x20].copy_from_slice(&[0x55, 0xaa, 0xaa, 0x55]);
            rom[base + 0x3c..base + 0x3e].copy_from_slice(&0x8000u16.to_le_bytes());
            let (board, header) = resolve_header_fallback(&rom).unwrap();
            assert_eq!(header.location, location);
            assert_eq!(board.mapper, expected);
            assert_eq!(board.battery_bytes(), if exp == 0 { 0 } else { 0x2000 });
        }
    }

    fn lorom(len: usize, kind: u8, expansion_ram: u8, subtype: u8) -> Vec<u8> {
        let mut rom = vec![0; len];
        rom[0] = 0x78;
        let base = HeaderLocation::LoRom.title_offset();
        rom[base - 3] = expansion_ram;
        rom[base - 1] = subtype;
        rom[base + 0x15..base + 0x19].copy_from_slice(&[0x20, kind, 10, 0]);
        rom[base + 0x1c..base + 0x20].copy_from_slice(&[0x55, 0xaa, 0xaa, 0x55]);
        rom[base + 0x3c..base + 0x3e].copy_from_slice(&0x8000u16.to_le_bytes());
        rom
    }

    #[test]
    fn header_fallback_reads_the_super_fx_board() {
        use GsuRevision::{Gsu1, Gsu2, MarioChip1};
        for (len, kind, expansion_ram, revision, sram) in [
            // No extended header: the size byte is whatever fills the area.
            (
                0x10_0000,
                0x13,
                0xff,
                MarioChip1,
                SramKind::Volatile(0x8000),
            ),
            (0x10_0000, 0x13, 0, MarioChip1, SramKind::Volatile(0x8000)),
            (0x08_0000, 0x13, 6, Gsu1, SramKind::Volatile(0x1_0000)),
            (0x08_0000, 0x14, 5, Gsu1, SramKind::Volatile(0x8000)),
            (0x10_0000, 0x1a, 6, Gsu1, SramKind::Battery(0x1_0000)),
            (0x10_0000, 0x15, 0, Gsu1, SramKind::Battery(0x1_0000)),
            (0x20_0000, 0x15, 5, Gsu2, SramKind::Battery(0x8000)),
            (0x20_0000, 0x14, 6, Gsu2, SramKind::Volatile(0x1_0000)),
            (0x20_0000, 0x15, 7, Gsu2, SramKind::Battery(0x2_0000)),
        ] {
            let (board, _) = resolve_header_fallback(&lorom(len, kind, expansion_ram, 0)).unwrap();
            assert_eq!(
                board.mapper,
                Mapper::SuperFx {
                    revision,
                    battery: sram.is_battery(),
                },
                "type {kind:02X}, {len:#X} bytes"
            );
            assert_eq!(board.sram, sram, "type {kind:02X}, {len:#X} bytes");
            assert!(board.accepts(len));
        }
        // A board the chip does not have: 128 KiB of RAM beside a GSU-1.
        assert!(matches!(
            resolve_header_fallback(&lorom(0x10_0000, 0x15, 7, 0)),
            Err(SnesResolveError::InconsistentHeader(_))
        ));
    }

    #[test]
    fn header_fallback_reads_the_cx4_board() {
        for (len, two_rom) in [(0x18_0000, true), (0x20_0000, false)] {
            let (board, _) = resolve_header_fallback(&lorom(len, 0xf3, 0, 0x10)).unwrap();
            assert_eq!(board.mapper, Mapper::Cx4 { two_rom });
            assert_eq!(board.sram, SramKind::None);
        }
        // Type $F3 with another subtype is not a Cx4.
        assert!(matches!(
            resolve_header_fallback(&lorom(0x20_0000, 0xf3, 0, 0)),
            Err(SnesResolveError::UnsupportedMapper(_))
        ));
    }

    #[test]
    fn a_chip_without_a_rule_is_refused_by_name() {
        for (kind, name) in [(0x36, "SA-1"), (0x56, "S-RTC"), (0xf6, "custom chip")] {
            let error = resolve_header_fallback(&lorom(0x10_0000, kind, 0, 0)).unwrap_err();
            assert!(error.to_string().contains(name), "{kind:02X}: {error}");
        }
    }

    fn titled(mut rom: Vec<u8>, title: &[u8], exponent: u8) -> Vec<u8> {
        let base = HeaderLocation::LoRom.title_offset();
        rom[base..base + 21].fill(b' ');
        rom[base..base + title.len()].copy_from_slice(title);
        rom[base + 0x18] = exponent;
        rom
    }

    #[test]
    fn header_fallback_names_the_dsp_by_its_title() {
        for (title, chip) in [
            (&b"PILOTWINGS"[..], NecChip::Dsp1),
            (b"DUNGEON MASTER", NecChip::Dsp2),
            (b"SD\xb6\xde\xdd\xc0\xde\xd1GX", NecChip::Dsp3),
            (b"PLANETS CHAMP TG3000", NecChip::Dsp4),
            (b"TOP GEAR 3000", NecChip::Dsp4),
            (b"TOP GEAR 3000 II", NecChip::Dsp1b),
            (b"ANY OTHER GAME", NecChip::Dsp1b),
        ] {
            let rom = titled(lorom(0x08_0000, 0x03, 0, 0), title, 0);
            let (board, _) = resolve_header_fallback(&rom).unwrap();
            assert_eq!(board.nec.unwrap().chip, chip, "{title:?}");
        }
    }

    #[test]
    fn header_fallback_reads_the_dsp_board() {
        use NecBusMap::{LoRomLower, LoRomUpper, LoRomUpperWide};
        for (len, kind, exponent, bus_map, sram) in [
            (0x08_0000, 0x03, 0, LoRomUpper, SramKind::None),
            (
                0x10_0000,
                0x04,
                3,
                LoRomUpperWide,
                SramKind::Volatile(0x2000),
            ),
            (
                0x10_0000,
                0x05,
                5,
                LoRomUpperWide,
                SramKind::Battery(0x8000),
            ),
            // The size field decides, not the type byte.
            (0x10_0000, 0x05, 0, LoRomUpper, SramKind::None),
            (0x10_8000, 0x03, 0, LoRomLower, SramKind::None),
            (0x20_0000, 0x05, 3, LoRomLower, SramKind::Battery(0x2000)),
        ] {
            let rom = titled(lorom(len, kind, 0, 0), b"GAME", exponent);
            let (board, _) = resolve_header_fallback(&rom).unwrap();
            assert!(matches!(board.mapper, Mapper::LoRom { .. }));
            assert_eq!(board.nec.unwrap().bus_map, bus_map, "{len:#X} {kind:02X}");
            assert_eq!(board.sram, sram, "{len:#X} {kind:02X}");
        }
        // A size that no board has.
        assert!(matches!(
            resolve_header_fallback(&titled(lorom(0x10_0000, 0x05, 0, 0), b"GAME", 9)),
            Err(SnesResolveError::InconsistentHeader(_))
        ));
    }

    #[test]
    fn header_fallback_reads_the_dsp_board_of_a_hirom_cartridge() {
        let mut rom = vec![0; 0x08_0000];
        let base = HeaderLocation::HiRom.title_offset();
        rom[0x8000] = 0x78;
        rom[base + 0x15..base + 0x19].copy_from_slice(&[0x31, 0x05, 9, 1]);
        rom[base + 0x1c..base + 0x20].copy_from_slice(&[0x55, 0xaa, 0xaa, 0x55]);
        rom[base + 0x3c..base + 0x3e].copy_from_slice(&0x8000u16.to_le_bytes());
        let (board, _) = resolve_header_fallback(&rom).unwrap();
        assert_eq!(board.mapper, Mapper::HiRom);
        assert_eq!(
            board.nec,
            Some(NecPart {
                chip: NecChip::Dsp1b,
                bus_map: NecBusMap::HiRom,
            })
        );
        assert_eq!(board.sram, SramKind::Battery(0x800));
    }

    #[test]
    fn header_fallback_reads_the_seta_board() {
        for (title, chip) in [
            (&b"2DAN MORITA SHOUGI"[..], NecChip::St011),
            (b"EXHAUST HEAT2", NecChip::St010),
            (b"F1 ROC II", NecChip::St010),
        ] {
            let rom = titled(lorom(0x10_0000, 0xf6, 0, 0x01), title, 0);
            let (board, _) = resolve_header_fallback(&rom).unwrap();
            assert_eq!(
                board.nec,
                Some(NecPart {
                    chip,
                    bus_map: NecBusMap::Seta,
                })
            );
            assert_eq!(board.battery_bytes(), 0x1000);
        }
    }

    #[test]
    fn two_boards_with_different_chips_are_different_hardware() {
        let rom = titled(lorom(0x08_0000, 0x03, 0, 0), b"GAME", 0);
        let (board, _) = resolve_header_fallback(&rom).unwrap();
        let part = board.nec.unwrap();
        for nec in [
            None,
            Some(NecPart {
                chip: NecChip::Dsp1,
                ..part
            }),
            Some(NecPart {
                bus_map: NecBusMap::LoRomLower,
                ..part
            }),
        ] {
            assert!(!board.same_hardware(BoardProfile { nec, ..board }));
        }
        assert!(board.same_hardware(board));
    }
}
