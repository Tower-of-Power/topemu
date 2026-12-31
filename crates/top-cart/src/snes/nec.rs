// SPDX-License-Identifier: MPL-2.0
//! NEC `uPD7725` / `uPD96050` board attachment, canonical firmware inventory
//! (14 component roles from `corpus/firmware/snes-inventory.toml`), word-order
//! normalization, and LLE-only admission diagnostics (`nec_dsp.rs` notes 1, 9, 10).

use alloc::{vec, vec::Vec};
use core::fmt;
use top_state::pod_enum;

use super::{BoardProfile, Mapper};

/// Canonical packed little-endian program ROM size for `uPD7725` (2048 × 24 bits).
pub const UPD7725_PROG_BYTES: usize = 6144;
/// Canonical packed little-endian data ROM size for `uPD7725` (1024 × 16 bits).
pub const UPD7725_DATA_BYTES: usize = 2048;
/// Padded big-endian program ROM size for `uPD7725` (2048 × 32-bit MAME slots).
pub const UPD7725_PADDED_PROG_BYTES: usize = 8192;
/// Data RAM size for `uPD7725` (256 × 16-bit volatile words).
pub const UPD7725_RAM_BYTES: usize = 512;

/// Canonical packed little-endian program ROM size for `uPD96050` (16384 × 24 bits).
pub const UPD96050_PROG_BYTES: usize = 49_152;
/// Canonical packed little-endian data ROM size for `uPD96050` (2048 × 16 bits).
pub const UPD96050_DATA_BYTES: usize = 4096;
/// Padded big-endian program ROM size for `uPD96050` (16384 × 32-bit MAME slots).
pub const UPD96050_PADDED_PROG_BYTES: usize = 65_536;
/// Shared battery-backed Data RAM size for `uPD96050` (2048 × 16-bit words).
pub const UPD96050_RAM_BYTES: usize = 4096;

/// NEC enhancement silicon revision carried on a SNES cartridge board.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum NecChip {
    #[default]
    Dsp1 = 0,
    Dsp1a = 1,
    Dsp1b = 2,
    Dsp2 = 3,
    Dsp3 = 4,
    Dsp4 = 5,
    St010 = 6,
    St011 = 7,
}

pod_enum!(NecChip: u8 {
    Dsp1 = 0,
    Dsp1a = 1,
    Dsp1b = 2,
    Dsp2 = 3,
    Dsp3 = 4,
    Dsp4 = 5,
    St010 = 6,
    St011 = 7,
});

impl NecChip {
    /// Whether this chip uses the larger `uPD96050` geometry (ST010 / ST011).
    #[must_use]
    pub const fn is_upd96050(self) -> bool {
        matches!(self, Self::St010 | Self::St011)
    }

    /// Reference instruction clock rate in Hz (`nec_dsp.rs` note 8).
    #[must_use]
    pub const fn clock_hz(self) -> u32 {
        match self {
            Self::St010 => 11_000_000,
            Self::St011 => 22_000_000,
            Self::Dsp1 | Self::Dsp1a | Self::Dsp1b | Self::Dsp2 | Self::Dsp3 | Self::Dsp4 => {
                7_600_000
            }
        }
    }

    /// Canonical packed little-endian program ROM length in bytes.
    #[must_use]
    pub const fn prog_bytes(self) -> usize {
        if self.is_upd96050() {
            UPD96050_PROG_BYTES
        } else {
            UPD7725_PROG_BYTES
        }
    }

    /// Canonical packed little-endian data ROM length in bytes.
    #[must_use]
    pub const fn data_bytes(self) -> usize {
        if self.is_upd96050() {
            UPD96050_DATA_BYTES
        } else {
            UPD7725_DATA_BYTES
        }
    }

    /// Padded big-endian (MAME 4-byte slot) program ROM length in bytes.
    #[must_use]
    pub const fn padded_prog_bytes(self) -> usize {
        if self.is_upd96050() {
            UPD96050_PADDED_PROG_BYTES
        } else {
            UPD7725_PADDED_PROG_BYTES
        }
    }

    /// Data RAM capacity in bytes (volatile for DSP-n, battery-backed for `ST01x`).
    #[must_use]
    pub const fn ram_bytes(self) -> usize {
        if self.is_upd96050() {
            UPD96050_RAM_BYTES
        } else {
            UPD7725_RAM_BYTES
        }
    }

    /// Canonical human-readable part name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Dsp1 => "DSP-1",
            Self::Dsp1a => "DSP-1A",
            Self::Dsp1b => "DSP-1B",
            Self::Dsp2 => "DSP-2",
            Self::Dsp3 => "DSP-3",
            Self::Dsp4 => "DSP-4",
            Self::St010 => "ST010",
            Self::St011 => "ST011",
        }
    }

    /// Stable discriminant tag for machine identity hashing.
    #[must_use]
    pub const fn identity(self) -> u8 {
        match self {
            Self::Dsp1 => 0,
            Self::Dsp1a => 1,
            Self::Dsp1b => 2,
            Self::Dsp2 => 3,
            Self::Dsp3 => 4,
            Self::Dsp4 => 5,
            Self::St010 => 6,
            Self::St011 => 7,
        }
    }

    /// Canonical verified firmware role pair from `corpus/firmware/snes-inventory.toml`.
    ///
    /// `DSP-1A` aliases the canonical `snes-dsp1-program` / `snes-dsp1-data` pair
    /// (identical mask ROM die shrink) while preserving `NecChip::Dsp1a` identity.
    #[must_use]
    pub const fn canonical_pair(self) -> &'static NecFirmwarePair {
        match self {
            Self::Dsp1 | Self::Dsp1a => &PAIR_DSP1,
            Self::Dsp1b => &PAIR_DSP1B,
            Self::Dsp2 => &PAIR_DSP2,
            Self::Dsp3 => &PAIR_DSP3,
            Self::Dsp4 => &PAIR_DSP4,
            Self::St010 => &PAIR_ST010,
            Self::St011 => &PAIR_ST011,
        }
    }
}

/// Cartridge PCB address decode class for NEC DSP host ports and SETA RAM
/// (`nec_dsp.rs` note 1).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum NecBusMap {
    /// `LoROM` upper: `$30–3F/$B0–BF`, `DR = $8000–BFFF`, `SR = $C000–FFFF`
    /// (`1B0N`, Mesen2 baseline for `1B3B`/`1B5B`).
    #[default]
    LoRomUpper = 0,
    /// `LoROM` upper+SRAM wide decode: `$20–3F/$A0–BF`, `DR = $8000–BFFF`,
    /// `SR = $C000–FFFF` (`1B5B`/`1B3B` extended evidence).
    LoRomUpperWide = 1,
    /// `LoROM` lower: `$60–6F/$E0–EF`, `DR = $0000–3FFF`, `SR = $4000–7FFF`
    /// (`2B3B-01`).
    LoRomLower = 2,
    /// Mesen2 dual `LoROM` compatibility decode: both `LoRomUpper` and
    /// `LoRomLower` windows active simultaneously.
    LoRomMesenDual = 3,
    /// `HiROM`: `$00–1F/$80–9F`, `DR = $6000–6FFF`, `SR = $7000–7FFF`
    /// (`1K0N`, `1K1B`, `1K1X`, `2K0N`, `2K3X`).
    HiRom = 4,
    /// SETA `1DS0B`: `$60/$E0:$0000–0FFF` even=`DR`/odd=`SR`,
    /// `$68–6F/$E8–EF:$0000–0FFF` shared 4096-byte battery RAM.
    Seta = 5,
}

pod_enum!(NecBusMap: u8 {
    LoRomUpper = 0,
    LoRomUpperWide = 1,
    LoRomLower = 2,
    LoRomMesenDual = 3,
    HiRom = 4,
    Seta = 5,
});

/// Target selected by an S-CPU A-bus transaction hitting a NEC DSP window.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NecBusTarget {
    /// Parallel data register (`DR`).
    Dr,
    /// Parallel status register (`SR`).
    Sr,
    /// Shared SETA battery-backed RAM byte offset (`0..4096`).
    SetaRam(usize),
}

impl NecBusMap {
    /// Stable discriminant tag for machine identity hashing.
    #[must_use]
    pub const fn identity(self) -> u8 {
        match self {
            Self::LoRomUpper => 0,
            Self::LoRomUpperWide => 1,
            Self::LoRomLower => 2,
            Self::LoRomMesenDual => 3,
            Self::HiRom => 4,
            Self::Seta => 5,
        }
    }

    /// Whether this bus map is valid for `chip` and base `mapper`.
    #[must_use]
    pub const fn compatible_with(self, chip: NecChip, mapper: Mapper) -> bool {
        match self {
            Self::Seta => chip.is_upd96050() && matches!(mapper, Mapper::LoRom { .. }),
            Self::LoRomUpper | Self::LoRomUpperWide | Self::LoRomLower | Self::LoRomMesenDual => {
                !chip.is_upd96050() && matches!(mapper, Mapper::LoRom { .. })
            }
            Self::HiRom => !chip.is_upd96050() && matches!(mapper, Mapper::HiRom),
        }
    }

    /// Decode a 24-bit S-CPU address against this board's NEC DSP aperture.
    #[must_use]
    pub fn decode(self, address: u32) -> Option<NecBusTarget> {
        let [lo, hi, bank, _] = address.to_le_bytes();
        let offset = u16::from_le_bytes([lo, hi]);
        match self {
            Self::LoRomUpper => decode_lorom_upper(bank, offset, false),
            Self::LoRomUpperWide => decode_lorom_upper(bank, offset, true),
            Self::LoRomLower => decode_lorom_lower(bank, offset),
            Self::LoRomMesenDual => {
                decode_lorom_upper(bank, offset, false).or_else(|| decode_lorom_lower(bank, offset))
            }
            Self::HiRom => {
                if (bank & 0x60) == 0x00 {
                    match offset {
                        0x6000..=0x6FFF => Some(NecBusTarget::Dr),
                        0x7000..=0x7FFF => Some(NecBusTarget::Sr),
                        _ => None,
                    }
                } else {
                    None
                }
            }
            Self::Seta => {
                if offset <= 0x0FFF {
                    if matches!(bank, 0x60 | 0xE0) {
                        if offset & 1 == 0 {
                            Some(NecBusTarget::Dr)
                        } else {
                            Some(NecBusTarget::Sr)
                        }
                    } else if matches!(bank, 0x68..=0x6F | 0xE8..=0xEF) {
                        Some(NecBusTarget::SetaRam(usize::from(offset & 0x0FFF)))
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
        }
    }
}

const fn decode_lorom_upper(bank: u8, offset: u16, wide: bool) -> Option<NecBusTarget> {
    let bank_match = if wide {
        (bank & 0x60) == 0x20
    } else {
        (bank & 0x70) == 0x30
    };
    if !bank_match {
        return None;
    }
    match offset {
        0x8000..=0xBFFF => Some(NecBusTarget::Dr),
        0xC000..=0xFFFF => Some(NecBusTarget::Sr),
        _ => None,
    }
}

const fn decode_lorom_lower(bank: u8, offset: u16) -> Option<NecBusTarget> {
    if (bank & 0x70) != 0x60 {
        return None;
    }
    match offset {
        0x0000..=0x3FFF => Some(NecBusTarget::Dr),
        0x4000..=0x7FFF => Some(NecBusTarget::Sr),
        _ => None,
    }
}

/// The NEC DSP of a resolved cartridge: the part and where its ports are.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NecPart {
    pub chip: NecChip,
    pub bus_map: NecBusMap,
}

impl NecPart {
    pub(super) const fn same(self, other: Self) -> bool {
        self.chip.identity() == other.chip.identity()
            && self.bus_map.identity() == other.bus_map.identity()
    }

    /// The board that this part and `profile` make.
    #[must_use]
    pub const fn board(self, profile: BoardProfile) -> NecBoardSpec {
        NecBoardSpec {
            chip: self.chip,
            bus_map: self.bus_map,
            mapper: profile.mapper,
            sram_bytes: profile.sram.bytes(),
            pcb: profile.pcb,
        }
    }
}

/// Complete board wiring specification for a NEC DSP cartridge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NecBoardSpec {
    pub chip: NecChip,
    pub bus_map: NecBusMap,
    pub mapper: Mapper,
    /// External SRAM size in bytes for DSP-n, or `4096` for SETA shared battery RAM.
    pub sram_bytes: usize,
    /// Optional documented PCB identifier (e.g. `"SHVC-1K1B-01"`, `"SHVC-1DS0B-10"`).
    pub pcb: Option<&'static str>,
}

impl NecBoardSpec {
    /// Validate that chip, bus map, base mapper, and SRAM geometry are coherent.
    #[must_use]
    pub const fn valid_geometry(self, rom_len: usize) -> bool {
        if !self.bus_map.compatible_with(self.chip, self.mapper) {
            return false;
        }
        if matches!(self.bus_map, NecBusMap::Seta) && self.sram_bytes != UPD96050_RAM_BYTES {
            return false;
        }
        self.mapper.accepts(rom_len, self.sram_bytes)
    }
}

/// Expected canonical component digest pair for one NEC DSP microcode revision.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NecFirmwarePair {
    pub stem: &'static str,
    pub program_role_id: &'static str,
    pub data_role_id: &'static str,
    pub program_bytes: usize,
    pub data_bytes: usize,
    pub program_sha1: [u8; 20],
    pub program_sha256: [u8; 32],
    pub data_sha1: [u8; 20],
    pub data_sha256: [u8; 32],
    pub concat_sha1: [u8; 20],
    pub concat_sha256: [u8; 32],
}

impl NecFirmwarePair {
    /// Build a role expectation descriptor for the program ROM component.
    #[must_use]
    pub const fn program_expectation(&self) -> NecRoleExpectation {
        NecRoleExpectation {
            role_id: self.program_role_id,
            kind: NecRoleKind::Program,
            expected_bytes: self.program_bytes,
            accepted_sha1: self.program_sha1,
            accepted_sha256: self.program_sha256,
        }
    }

    /// Build a role expectation descriptor for the data ROM component.
    #[must_use]
    pub const fn data_expectation(&self) -> NecRoleExpectation {
        NecRoleExpectation {
            role_id: self.data_role_id,
            kind: NecRoleKind::Data,
            expected_bytes: self.data_bytes,
            accepted_sha1: self.data_sha1,
            accepted_sha256: self.data_sha256,
        }
    }

    /// Build a role expectation descriptor for a packed concatenation container.
    #[must_use]
    pub const fn combined_expectation(&self, expected_bytes: usize) -> NecRoleExpectation {
        NecRoleExpectation {
            role_id: self.stem,
            kind: NecRoleKind::Combined,
            expected_bytes,
            accepted_sha1: self.concat_sha1,
            accepted_sha256: self.concat_sha256,
        }
    }

    /// Padded big-endian program byte count corresponding to this pair's geometry.
    #[must_use]
    pub const fn padded_program_bytes(&self) -> usize {
        (self.program_bytes / 3) * 4
    }
}

/// Which firmware component failed admission.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NecRoleKind {
    Program,
    Data,
    Combined,
}

/// Typed description of an expected firmware role for user-facing diagnostics.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NecRoleExpectation {
    pub role_id: &'static str,
    pub kind: NecRoleKind,
    pub expected_bytes: usize,
    pub accepted_sha1: [u8; 20],
    pub accepted_sha256: [u8; 32],
}

/// Declared byte layout of a program ROM input slice (`nec_dsp.rs` note 10).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NecProgramEncoding {
    /// Canonical packed little-endian 24-bit words (`3` bytes/word).
    PackedLe,
    /// Packed big-endian 24-bit words (`3` bytes/word, reversed per word).
    PackedBe,
    /// MAME padded big-endian (`4` bytes/word; first 3 bytes are MSB..LSB, 4th byte ignored).
    PaddedBe,
}

/// Declared byte layout of a data ROM input slice (`nec_dsp.rs` note 10).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NecDataEncoding {
    /// Canonical packed little-endian 16-bit words (`2` bytes/word).
    PackedLe,
    /// Packed big-endian 16-bit words (`2` bytes/word, reversed per word).
    PackedBe,
}

/// Declared container format for concatenated or appended NEC firmware.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NecContainerEncoding {
    /// Program (`PackedLe`) followed by Data (`PackedLe`).
    PackedLe,
    /// Program (`PackedBe`) followed by Data (`PackedBe`).
    PackedBe,
    /// Program (`PaddedBe`) followed by Data (`PackedBe`), matching MAME dumps.
    PaddedBe,
}

/// User-supplied firmware input passed to LLE admission.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NecFirmwareInput<'a> {
    /// Separate program and data roles with independently declared word orders.
    Split {
        program: Option<&'a [u8]>,
        program_encoding: NecProgramEncoding,
        data: Option<&'a [u8]>,
        data_encoding: NecDataEncoding,
    },
    /// Single concatenated program-then-data firmware image with declared layout.
    Concatenated {
        bytes: &'a [u8],
        encoding: NecContainerEncoding,
    },
    /// Main ROM with an explicitly declared firmware tail starting at `main_rom_len`.
    Appended {
        combined_rom: &'a [u8],
        main_rom_len: usize,
        encoding: NecContainerEncoding,
    },
}

/// Verified, normalized canonical little-endian firmware images ready to mount.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifiedNecFirmware {
    pub program_le: Vec<u8>,
    pub data_le: Vec<u8>,
    pub program_role_id: &'static str,
    pub data_role_id: &'static str,
    pub program_sha1: [u8; 20],
    pub program_sha256: [u8; 32],
    pub data_sha1: [u8; 20],
    pub data_sha256: [u8; 32],
    /// Present when admitted from [`NecFirmwareInput::Appended`]: the stripped main ROM length.
    pub stripped_main_rom_len: Option<usize>,
}

/// Typed LLE-only firmware admission diagnostic (`nec_dsp.rs` notes 9–10).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NecFirmwareError {
    MissingRole(NecRoleExpectation),
    InvalidSize {
        expected: NecRoleExpectation,
        actual_bytes: usize,
    },
    InvalidDigest {
        expected: NecRoleExpectation,
        actual_sha1: [u8; 20],
        actual_sha256: [u8; 32],
    },
    InvalidAppendedSplit {
        main_rom_len: usize,
        expected_tail_bytes: usize,
        actual_total_bytes: usize,
    },
    AmbiguousRevision {
        /// Bitmask of candidate [`NecChip`] discriminants (`1 << chip.identity()`).
        candidates_mask: u8,
    },
    GeometryMismatch {
        chip: NecChip,
        bus_map: NecBusMap,
    },
}

impl NecFirmwareError {
    /// Expand [`Self::AmbiguousRevision`] into its ordered candidate chips.
    #[must_use]
    pub fn ambiguous_candidates(self) -> Vec<NecChip> {
        let Self::AmbiguousRevision { candidates_mask } = self else {
            return Vec::new();
        };
        let all = [
            NecChip::Dsp1,
            NecChip::Dsp1a,
            NecChip::Dsp1b,
            NecChip::Dsp2,
            NecChip::Dsp3,
            NecChip::Dsp4,
            NecChip::St010,
            NecChip::St011,
        ];
        all.into_iter()
            .filter(|chip| (candidates_mask & (1u8 << chip.identity())) != 0)
            .collect()
    }
}

impl fmt::Display for NecFirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingRole(exp) => write!(
                f,
                "Missing required NEC DSP firmware role '{}' ({} bytes).",
                exp.role_id, exp.expected_bytes
            ),
            Self::InvalidSize {
                expected,
                actual_bytes,
            } => write!(
                f,
                "Invalid size for NEC DSP firmware role '{}': expected {} bytes, got {} bytes.",
                expected.role_id, expected.expected_bytes, actual_bytes
            ),
            Self::InvalidDigest { expected, .. } => write!(
                f,
                "Digest mismatch for NEC DSP firmware role '{}' ({} bytes).",
                expected.role_id, expected.expected_bytes
            ),
            Self::InvalidAppendedSplit {
                main_rom_len,
                expected_tail_bytes,
                actual_total_bytes,
            } => write!(
                f,
                "Invalid appended NEC DSP firmware split: expected {main_rom_len} + {expected_tail_bytes} bytes, got {actual_total_bytes} bytes."
            ),
            Self::AmbiguousRevision { candidates_mask } => write!(
                f,
                "Ambiguous NEC DSP silicon revision ({} candidate(s)); explicit chip or firmware binding required.",
                candidates_mask.count_ones()
            ),
            Self::GeometryMismatch { chip, bus_map } => write!(
                f,
                "NEC DSP geometry mismatch: {} is incompatible with bus map {bus_map:?}.",
                chip.name()
            ),
        }
    }
}

impl core::error::Error for NecFirmwareError {}

/// Resolve an unambiguous NEC chip revision when multiple DSP revisions can
/// share an identical main ROM (e.g. Super Mario Kart on DSP-1 vs DSP-1B).
///
/// Takes no default: the title rule of a header is `resolve_header_fallback`'s
/// (`mod.rs` note 11).
///
/// # Errors
/// Returns [`NecFirmwareError::AmbiguousRevision`] when more than one distinct
/// candidate remains without an explicit choice, or when no candidates exist.
#[allow(clippy::result_large_err)] // Public error carries expected role & digest metadata.
pub fn resolve_nec_revision(
    candidates: &[NecChip],
    explicit_chip: Option<NecChip>,
) -> Result<NecChip, NecFirmwareError> {
    if let Some(chip) = explicit_chip {
        return Ok(chip);
    }
    let mut mask = 0u8;
    let mut first = None;
    for &chip in candidates {
        let bit = 1u8 << chip.identity();
        if mask & bit == 0 {
            mask |= bit;
            if first.is_none() {
                first = Some(chip);
            }
        }
    }
    match (mask.count_ones(), first) {
        (1, Some(chip)) => Ok(chip),
        _ => Err(NecFirmwareError::AmbiguousRevision {
            candidates_mask: mask,
        }),
    }
}

/// Normalize a program ROM slice from `encoding` into canonical little-endian
/// packed 24-bit words (`3` bytes/word).
///
/// # Errors
/// Returns [`NecFirmwareError::InvalidSize`] when the input byte length does
/// not match the declared encoding and geometry.
#[allow(clippy::result_large_err)] // Public error carries expected role & digest metadata.
pub fn normalize_program(
    raw: &[u8],
    encoding: NecProgramEncoding,
    expected: &NecFirmwarePair,
) -> Result<Vec<u8>, NecFirmwareError> {
    match encoding {
        NecProgramEncoding::PackedLe => {
            if raw.len() != expected.program_bytes {
                return Err(NecFirmwareError::InvalidSize {
                    expected: expected.program_expectation(),
                    actual_bytes: raw.len(),
                });
            }
            Ok(raw.to_vec())
        }
        NecProgramEncoding::PackedBe => {
            if raw.len() != expected.program_bytes {
                return Err(NecFirmwareError::InvalidSize {
                    expected: expected.program_expectation(),
                    actual_bytes: raw.len(),
                });
            }
            let mut out = vec![0u8; expected.program_bytes];
            for (src, dst) in raw.chunks_exact(3).zip(out.chunks_exact_mut(3)) {
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
            }
            Ok(out)
        }
        NecProgramEncoding::PaddedBe => {
            let padded_bytes = expected.padded_program_bytes();
            if raw.len() != padded_bytes {
                let mut exp = expected.program_expectation();
                exp.expected_bytes = padded_bytes;
                return Err(NecFirmwareError::InvalidSize {
                    expected: exp,
                    actual_bytes: raw.len(),
                });
            }
            let mut out = vec![0u8; expected.program_bytes];
            for (src, dst) in raw.chunks_exact(4).zip(out.chunks_exact_mut(3)) {
                // Take the three most significant bytes (src[0..3]), ignore pad src[3],
                // and reverse to canonical little-endian word order.
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
            }
            Ok(out)
        }
    }
}

/// Normalize a data ROM slice from `encoding` into canonical little-endian
/// packed 16-bit words (`2` bytes/word).
///
/// # Errors
/// Returns [`NecFirmwareError::InvalidSize`] when the input byte length does
/// not match the declared geometry.
#[allow(clippy::result_large_err)] // Public error carries expected role & digest metadata.
pub fn normalize_data(
    raw: &[u8],
    encoding: NecDataEncoding,
    expected: &NecFirmwarePair,
) -> Result<Vec<u8>, NecFirmwareError> {
    if raw.len() != expected.data_bytes {
        return Err(NecFirmwareError::InvalidSize {
            expected: expected.data_expectation(),
            actual_bytes: raw.len(),
        });
    }
    match encoding {
        NecDataEncoding::PackedLe => Ok(raw.to_vec()),
        NecDataEncoding::PackedBe => {
            let mut out = vec![0u8; expected.data_bytes];
            for (src, dst) in raw.chunks_exact(2).zip(out.chunks_exact_mut(2)) {
                dst[0] = src[1];
                dst[1] = src[0];
            }
            Ok(out)
        }
    }
}

/// Expected raw byte lengths `(program_bytes, data_bytes)` for a container encoding.
#[must_use]
pub const fn container_split_bytes(
    expected: &NecFirmwarePair,
    encoding: NecContainerEncoding,
) -> (usize, usize) {
    match encoding {
        NecContainerEncoding::PackedLe | NecContainerEncoding::PackedBe => {
            (expected.program_bytes, expected.data_bytes)
        }
        NecContainerEncoding::PaddedBe => (expected.padded_program_bytes(), expected.data_bytes),
    }
}

/// Verify and normalize user-supplied NEC firmware against `expected` using a
/// caller-supplied `(sha1, sha256)` hash function.
///
/// Works under `--no-default-features` in `top-cart` and is wrapped by
/// `top-core` (and `verify_nec_firmware` when hashing features are enabled).
///
/// # Errors
/// Reports missing roles, wrong sizes, wrong appended splits, or digest
/// mismatches on either normalized component with zero HLE fallback.
#[allow(clippy::result_large_err)] // Public error carries expected role & digest metadata.
pub fn verify_nec_firmware_with_hasher(
    expected: &NecFirmwarePair,
    input: NecFirmwareInput<'_>,
    mut hash: impl FnMut(&[u8]) -> ([u8; 20], [u8; 32]),
) -> Result<VerifiedNecFirmware, NecFirmwareError> {
    let (prog_raw, prog_enc, data_raw, data_enc, stripped_main_rom_len) = match input {
        NecFirmwareInput::Split {
            program,
            program_encoding,
            data,
            data_encoding,
        } => {
            let prog = program
                .ok_or_else(|| NecFirmwareError::MissingRole(expected.program_expectation()))?;
            let dat =
                data.ok_or_else(|| NecFirmwareError::MissingRole(expected.data_expectation()))?;
            (prog, program_encoding, dat, data_encoding, None)
        }
        NecFirmwareInput::Concatenated { bytes, encoding } => {
            let (prog_len, data_len) = container_split_bytes(expected, encoding);
            let total = prog_len + data_len;
            if bytes.len() != total {
                return Err(NecFirmwareError::InvalidSize {
                    expected: expected.combined_expectation(total),
                    actual_bytes: bytes.len(),
                });
            }
            let (prog_enc, data_enc) = container_encodings(encoding);
            (
                &bytes[..prog_len],
                prog_enc,
                &bytes[prog_len..],
                data_enc,
                None,
            )
        }
        NecFirmwareInput::Appended {
            combined_rom,
            main_rom_len,
            encoding,
        } => {
            let (prog_len, data_len) = container_split_bytes(expected, encoding);
            let tail_len = prog_len + data_len;
            let expected_total = main_rom_len.checked_add(tail_len);
            if main_rom_len == 0 || expected_total != Some(combined_rom.len()) {
                return Err(NecFirmwareError::InvalidAppendedSplit {
                    main_rom_len,
                    expected_tail_bytes: tail_len,
                    actual_total_bytes: combined_rom.len(),
                });
            }
            let tail = &combined_rom[main_rom_len..];
            let (prog_enc, data_enc) = container_encodings(encoding);
            (
                &tail[..prog_len],
                prog_enc,
                &tail[prog_len..],
                data_enc,
                Some(main_rom_len),
            )
        }
    };

    let program_le = normalize_program(prog_raw, prog_enc, expected)?;
    let data_le = normalize_data(data_raw, data_enc, expected)?;

    let (program_sha1, program_sha256) = hash(&program_le);
    if program_sha1 != expected.program_sha1 || program_sha256 != expected.program_sha256 {
        return Err(NecFirmwareError::InvalidDigest {
            expected: expected.program_expectation(),
            actual_sha1: program_sha1,
            actual_sha256: program_sha256,
        });
    }

    let (data_sha1, data_sha256) = hash(&data_le);
    if data_sha1 != expected.data_sha1 || data_sha256 != expected.data_sha256 {
        return Err(NecFirmwareError::InvalidDigest {
            expected: expected.data_expectation(),
            actual_sha1: data_sha1,
            actual_sha256: data_sha256,
        });
    }

    Ok(VerifiedNecFirmware {
        program_le,
        data_le,
        program_role_id: expected.program_role_id,
        data_role_id: expected.data_role_id,
        program_sha1,
        program_sha256,
        data_sha1,
        data_sha256,
        stripped_main_rom_len,
    })
}

/// Verify and normalize user-supplied NEC firmware using SHA-1 and SHA-256.
///
/// # Errors
/// See [`verify_nec_firmware_with_hasher`].
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
#[allow(clippy::result_large_err)] // Public error carries expected role & digest metadata.
pub fn verify_nec_firmware(
    expected: &NecFirmwarePair,
    input: NecFirmwareInput<'_>,
) -> Result<VerifiedNecFirmware, NecFirmwareError> {
    use sha1::Sha1;
    use sha2::{Digest, Sha256};

    verify_nec_firmware_with_hasher(expected, input, |bytes| {
        (Sha1::digest(bytes).into(), Sha256::digest(bytes).into())
    })
}

const fn container_encodings(
    encoding: NecContainerEncoding,
) -> (NecProgramEncoding, NecDataEncoding) {
    match encoding {
        NecContainerEncoding::PackedLe => (NecProgramEncoding::PackedLe, NecDataEncoding::PackedLe),
        NecContainerEncoding::PackedBe => (NecProgramEncoding::PackedBe, NecDataEncoding::PackedBe),
        NecContainerEncoding::PaddedBe => (NecProgramEncoding::PaddedBe, NecDataEncoding::PackedBe),
    }
}

/// All 7 canonical NEC DSP firmware pairs (14 distinct component roles) from
/// `corpus/firmware/snes-inventory.toml`.
pub const CANONICAL_NEC_PAIRS: [&NecFirmwarePair; 7] = [
    &PAIR_DSP1,
    &PAIR_DSP1B,
    &PAIR_DSP2,
    &PAIR_DSP3,
    &PAIR_DSP4,
    &PAIR_ST010,
    &PAIR_ST011,
];

/// Canonical DSP-1 / DSP-1A firmware pair (`snes-dsp1-program` + `snes-dsp1-data`).
pub const PAIR_DSP1: NecFirmwarePair = NecFirmwarePair {
    stem: "snes-dsp1",
    program_role_id: "snes-dsp1-program",
    data_role_id: "snes-dsp1-data",
    program_bytes: UPD7725_PROG_BYTES,
    data_bytes: UPD7725_DATA_BYTES,
    program_sha1: [
        0xc5, 0xd2, 0x83, 0x60, 0x4b, 0xee, 0xbb, 0x3d, 0x83, 0x2f, 0x15, 0xa0, 0xb3, 0xfc, 0x60,
        0xd1, 0x0d, 0xd4, 0xbd, 0xdc,
    ],
    program_sha256: [
        0x26, 0x95, 0x84, 0xb3, 0x47, 0xa2, 0x29, 0x53, 0xa2, 0x98, 0x94, 0x94, 0xc8, 0x50, 0xa7,
        0xc1, 0xc0, 0x27, 0xf4, 0xca, 0x5a, 0xdd, 0x51, 0x7a, 0x60, 0xe0, 0xc7, 0xd8, 0x83, 0x3d,
        0x0f, 0xac,
    ],
    data_sha1: [
        0x58, 0x9c, 0x15, 0x86, 0x85, 0xfe, 0x3c, 0xf8, 0x8c, 0x7c, 0xa7, 0x7c, 0xb6, 0x08, 0x3f,
        0x0e, 0x4d, 0xe9, 0xc7, 0xc3,
    ],
    data_sha256: [
        0x0b, 0x5d, 0xa6, 0x53, 0x3e, 0x55, 0x85, 0x2e, 0xe8, 0xfc, 0x39, 0x79, 0x77, 0xec, 0x55,
        0x76, 0xc5, 0xb9, 0xf1, 0xfb, 0x2e, 0x05, 0x65, 0x6d, 0x8f, 0x87, 0x12, 0x3a, 0x12, 0x1b,
        0x07, 0x6e,
    ],
    concat_sha1: [
        0x18, 0x8d, 0x47, 0x1f, 0xef, 0xea, 0x71, 0xeb, 0x53, 0xf0, 0xee, 0x70, 0x64, 0x69, 0x7f,
        0xf0, 0x97, 0x1b, 0x10, 0x14,
    ],
    concat_sha256: [
        0x91, 0xe8, 0x7d, 0x11, 0xe1, 0xc3, 0x0d, 0x17, 0x25, 0x56, 0xbe, 0xd2, 0x21, 0x1c, 0xce,
        0x2e, 0xfa, 0x94, 0xba, 0x59, 0x5f, 0x58, 0xc5, 0xd2, 0x64, 0x80, 0x9e, 0xf4, 0xd3, 0x63,
        0xa9, 0x7b,
    ],
};

/// Canonical DSP-1B firmware pair (`snes-dsp1b-program` + `snes-dsp1b-data`).
pub const PAIR_DSP1B: NecFirmwarePair = NecFirmwarePair {
    stem: "snes-dsp1b",
    program_role_id: "snes-dsp1b-program",
    data_role_id: "snes-dsp1b-data",
    program_bytes: UPD7725_PROG_BYTES,
    data_bytes: UPD7725_DATA_BYTES,
    program_sha1: [
        0x03, 0xc6, 0xc0, 0xbd, 0xb4, 0x08, 0x46, 0xc4, 0x2a, 0xef, 0xf6, 0xb7, 0x16, 0xe1, 0xea,
        0x0e, 0x00, 0x1c, 0x3a, 0xe3,
    ],
    program_sha256: [
        0x2e, 0xcc, 0xb5, 0x4a, 0x8f, 0x89, 0x37, 0x49, 0x11, 0xf7, 0xe2, 0xdb, 0x48, 0xf1, 0xb4,
        0xcd, 0xe8, 0x55, 0x65, 0x5e, 0x28, 0x10, 0x3f, 0x7b, 0xda, 0x29, 0x82, 0xa5, 0xb4, 0x18,
        0xa1, 0x87,
    ],
    data_sha1: [
        0x19, 0xd5, 0xe8, 0x22, 0xfe, 0x15, 0xee, 0x69, 0x42, 0xe9, 0x92, 0x1c, 0x3d, 0x82, 0x75,
        0xa7, 0x61, 0xa9, 0x69, 0xdf,
    ],
    data_sha256: [
        0x85, 0x46, 0xcb, 0xac, 0x53, 0x08, 0x30, 0x44, 0x6b, 0xb8, 0xa2, 0x77, 0xf6, 0xb1, 0x39,
        0xd4, 0xad, 0x64, 0xd6, 0x50, 0xbd, 0xba, 0xc7, 0xe4, 0xe1, 0x50, 0xe2, 0xf0, 0x95, 0x66,
        0x50, 0x49,
    ],
    concat_sha1: [
        0x78, 0xb7, 0x24, 0x81, 0x1f, 0x5f, 0x18, 0xd8, 0xc6, 0x76, 0x69, 0xd9, 0x39, 0x03, 0x97,
        0xeb, 0x1a, 0x47, 0xa5, 0xe2,
    ],
    concat_sha256: [
        0xd7, 0x89, 0xcb, 0x3c, 0x36, 0xb0, 0x5c, 0x0b, 0x23, 0xb6, 0xc6, 0xf2, 0x3b, 0xe7, 0xaa,
        0x37, 0xc6, 0xe7, 0x8b, 0x6e, 0xe9, 0xce, 0xac, 0x8d, 0x2d, 0x2a, 0xa9, 0xd8, 0xc4, 0xd3,
        0x5f, 0xa9,
    ],
};

/// Canonical DSP-2 firmware pair (`snes-dsp2-program` + `snes-dsp2-data`).
pub const PAIR_DSP2: NecFirmwarePair = NecFirmwarePair {
    stem: "snes-dsp2",
    program_role_id: "snes-dsp2-program",
    data_role_id: "snes-dsp2-data",
    program_bytes: UPD7725_PROG_BYTES,
    data_bytes: UPD7725_DATA_BYTES,
    program_sha1: [
        0x51, 0xa2, 0x74, 0x95, 0x5e, 0xf4, 0x93, 0xcf, 0xcf, 0x2e, 0xfa, 0xd7, 0xe2, 0xee, 0x54,
        0x73, 0x8c, 0x81, 0xeb, 0x15,
    ],
    program_sha256: [
        0x62, 0xa2, 0xef, 0x8d, 0x2d, 0x7d, 0xb6, 0x38, 0xf4, 0xec, 0x0f, 0xbc, 0xeb, 0xf0, 0xe5,
        0xbf, 0x18, 0xa7, 0x5e, 0xe9, 0x5b, 0xe0, 0x6e, 0x88, 0x5d, 0x95, 0x19, 0xa1, 0x04, 0x87,
        0xf0, 0xda,
    ],
    data_sha1: [
        0xae, 0xd9, 0x16, 0x7c, 0xc2, 0x89, 0x7c, 0xd8, 0xd0, 0x43, 0x2f, 0x0b, 0x8f, 0x71, 0x3f,
        0xab, 0xbc, 0x48, 0xf5, 0xc4,
    ],
    data_sha256: [
        0x3b, 0xee, 0xf9, 0xbf, 0xfd, 0xc1, 0xe8, 0x4c, 0x9f, 0x99, 0xf3, 0x30, 0x1d, 0x8b, 0xd3,
        0xe5, 0x20, 0xd2, 0xe6, 0x29, 0x09, 0xa9, 0x95, 0x32, 0x0f, 0x9f, 0xae, 0xae, 0x8f, 0x46,
        0xec, 0x11,
    ],
    concat_sha1: [
        0x19, 0x8c, 0x4b, 0x1c, 0x3b, 0xfc, 0x6d, 0x69, 0xe7, 0x34, 0xc5, 0x95, 0x7a, 0xf3, 0xdb,
        0xfa, 0x26, 0x23, 0x8d, 0xfb,
    ],
    concat_sha256: [
        0x03, 0xef, 0x4e, 0xf2, 0x6c, 0x9f, 0x70, 0x13, 0x46, 0x70, 0x8c, 0xb5, 0xd0, 0x78, 0x47,
        0xb5, 0x20, 0x3c, 0xf1, 0xb0, 0x81, 0x8b, 0xf2, 0x93, 0x0a, 0xcd, 0x34, 0x51, 0x0f, 0xfd,
        0xd7, 0x17,
    ],
};

/// Canonical DSP-3 firmware pair (`snes-dsp3-program` + `snes-dsp3-data`).
pub const PAIR_DSP3: NecFirmwarePair = NecFirmwarePair {
    stem: "snes-dsp3",
    program_role_id: "snes-dsp3-program",
    data_role_id: "snes-dsp3-data",
    program_bytes: UPD7725_PROG_BYTES,
    data_bytes: UPD7725_DATA_BYTES,
    program_sha1: [
        0x11, 0xb7, 0xba, 0x35, 0x01, 0xa8, 0x54, 0x2a, 0xf4, 0xcd, 0xfd, 0xbd, 0x1c, 0x97, 0x02,
        0xae, 0x0a, 0x0e, 0x3f, 0xae,
    ],
    program_sha256: [
        0xae, 0xa7, 0xb6, 0x22, 0xe7, 0xc1, 0xde, 0x34, 0x6c, 0xb1, 0x5d, 0x16, 0xaf, 0xcb, 0xed,
        0xf9, 0x2b, 0x67, 0x98, 0x50, 0x7e, 0x17, 0x9f, 0x83, 0xed, 0x2a, 0x4c, 0xff, 0x40, 0xd0,
        0xe6, 0x63,
    ],
    data_sha1: [
        0xe7, 0xec, 0x3d, 0xa2, 0x03, 0xa4, 0xed, 0xba, 0x2b, 0x17, 0xc0, 0x6d, 0x93, 0x84, 0x78,
        0x73, 0x04, 0xa0, 0x25, 0xa0,
    ],
    data_sha256: [
        0x7f, 0xe5, 0x17, 0x96, 0xe9, 0xc9, 0x7f, 0xee, 0x1f, 0xa2, 0xaa, 0xb4, 0x05, 0x92, 0xb7,
        0xc7, 0x89, 0x97, 0xf6, 0x7d, 0xd0, 0x03, 0x33, 0xe6, 0x9d, 0x0f, 0x79, 0xa1, 0x2f, 0x3c,
        0xb6, 0x9f,
    ],
    concat_sha1: [
        0x55, 0x8d, 0xa7, 0xcb, 0x3b, 0xd3, 0x87, 0x6a, 0x6c, 0xa6, 0x93, 0x66, 0x1f, 0xfc, 0x6c,
        0x11, 0x0e, 0x94, 0x8c, 0xf9,
    ],
    concat_sha256: [
        0x09, 0x71, 0xb0, 0x8f, 0x39, 0x6c, 0x32, 0xe6, 0x19, 0x89, 0xd1, 0x06, 0x7d, 0xdd, 0xf8,
        0xe4, 0xb1, 0x46, 0x49, 0xd5, 0x48, 0xb2, 0x18, 0x8f, 0x7c, 0x54, 0x1b, 0x03, 0xd7, 0xc6,
        0x9e, 0x4e,
    ],
};

/// Canonical DSP-4 firmware pair (`snes-dsp4-program` + `snes-dsp4-data`).
pub const PAIR_DSP4: NecFirmwarePair = NecFirmwarePair {
    stem: "snes-dsp4",
    program_role_id: "snes-dsp4-program",
    data_role_id: "snes-dsp4-data",
    program_bytes: UPD7725_PROG_BYTES,
    data_bytes: UPD7725_DATA_BYTES,
    program_sha1: [
        0x1a, 0xbe, 0xe5, 0x28, 0xa5, 0x92, 0x38, 0xfd, 0x56, 0x68, 0xfd, 0xcf, 0xfd, 0x59, 0x8d,
        0x07, 0x9c, 0xb0, 0x56, 0xc2,
    ],
    program_sha256: [
        0x89, 0xb1, 0x82, 0x6e, 0x60, 0x38, 0xbe, 0x3a, 0x0e, 0xa0, 0xf9, 0x23, 0xe8, 0x5d, 0x58,
        0x9f, 0xf6, 0xf0, 0x2d, 0xc1, 0xa1, 0x81, 0x9f, 0xb2, 0xec, 0x8c, 0x0c, 0xea, 0x5b, 0x33,
        0x3d, 0xcd,
    ],
    data_sha1: [
        0x8f, 0x2f, 0xfb, 0x9c, 0x17, 0x02, 0xaa, 0x2f, 0x76, 0x19, 0x1e, 0x98, 0xf3, 0xfe, 0xf4,
        0x3f, 0x73, 0xe5, 0xaa, 0xb7,
    ],
    data_sha256: [
        0xef, 0x3f, 0xfb, 0x42, 0x56, 0xdd, 0x89, 0x6a, 0x60, 0x21, 0x32, 0x69, 0xb4, 0xe2, 0xd3,
        0xbd, 0xd1, 0x20, 0xc9, 0x7e, 0x2f, 0xd6, 0x23, 0xbd, 0xda, 0xbb, 0xf4, 0x3c, 0x2b, 0xe4,
        0x22, 0xaf,
    ],
    concat_sha1: [
        0xaf, 0x64, 0x78, 0xae, 0xcb, 0x6f, 0x1b, 0x67, 0x17, 0x7e, 0x79, 0xc8, 0x2c, 0xa0, 0x4c,
        0x56, 0x25, 0x0a, 0x8c, 0x72,
    ],
    concat_sha256: [
        0x75, 0x2d, 0x03, 0xb2, 0xd7, 0x44, 0x41, 0xe4, 0x30, 0xb7, 0xf7, 0x13, 0x00, 0x1f, 0xa2,
        0x41, 0xf8, 0xbb, 0xcf, 0xc1, 0xa0, 0xd8, 0x90, 0xed, 0x41, 0x43, 0xf1, 0x74, 0xdb, 0xe0,
        0x31, 0xda,
    ],
};

/// Canonical ST010 firmware pair (`snes-st010-program` + `snes-st010-data`).
pub const PAIR_ST010: NecFirmwarePair = NecFirmwarePair {
    stem: "snes-st010",
    program_role_id: "snes-st010-program",
    data_role_id: "snes-st010-data",
    program_bytes: UPD96050_PROG_BYTES,
    data_bytes: UPD96050_DATA_BYTES,
    program_sha1: [
        0x2d, 0x0f, 0x34, 0x07, 0x4e, 0xd3, 0xc6, 0xdf, 0xd6, 0x1f, 0x76, 0x7e, 0xe8, 0xb1, 0x8e,
        0x69, 0x9b, 0x97, 0x69, 0xac,
    ],
    program_sha256: [
        0x2c, 0x1f, 0x74, 0xbb, 0x5f, 0x46, 0x6d, 0x81, 0xc6, 0x4c, 0x32, 0x6e, 0x71, 0xac, 0x05,
        0x44, 0x89, 0xef, 0xe1, 0xab, 0xc9, 0xa5, 0xd6, 0xf9, 0x1a, 0xac, 0x77, 0x47, 0xf2, 0xdd,
        0xab, 0x67,
    ],
    data_sha1: [
        0xbd, 0x11, 0x65, 0x01, 0xec, 0x41, 0xc4, 0x38, 0xff, 0xf2, 0x10, 0xfd, 0x03, 0x23, 0x3c,
        0x6c, 0x9d, 0x15, 0xa5, 0x14,
    ],
    data_sha256: [
        0xdc, 0x70, 0x56, 0xa5, 0x1b, 0x53, 0x99, 0x3d, 0x7a, 0x8b, 0xa5, 0xba, 0xcf, 0x95, 0x01,
        0xf7, 0x85, 0xd2, 0xfc, 0xe5, 0xe5, 0xbe, 0x74, 0x8e, 0x9f, 0xf2, 0x73, 0x7c, 0x59, 0x38,
        0xd4, 0xa5,
    ],
    concat_sha1: [
        0x64, 0x72, 0x82, 0x84, 0x03, 0xde, 0x35, 0x89, 0x43, 0x3a, 0x90, 0x6e, 0x2c, 0x3f, 0x3d,
        0x27, 0x4c, 0x0f, 0xf0, 0x08,
    ],
    concat_sha256: [
        0xfa, 0x9b, 0xce, 0xd8, 0x38, 0xfe, 0xde, 0xa1, 0x1c, 0x6f, 0x6a, 0xce, 0x33, 0xd1, 0x87,
        0x80, 0x24, 0xbd, 0xd0, 0xd0, 0x2c, 0xc9, 0x48, 0x58, 0x99, 0xd0, 0xbd, 0xd4, 0x01, 0x5e,
        0xc2, 0x4c,
    ],
};

/// Canonical ST011 firmware pair (`snes-st011-program` + `snes-st011-data`).
pub const PAIR_ST011: NecFirmwarePair = NecFirmwarePair {
    stem: "snes-st011",
    program_role_id: "snes-st011-program",
    data_role_id: "snes-st011-data",
    program_bytes: UPD96050_PROG_BYTES,
    data_bytes: UPD96050_DATA_BYTES,
    program_sha1: [
        0x37, 0x5e, 0xca, 0x92, 0x59, 0x26, 0x21, 0xe8, 0x38, 0x81, 0xf3, 0xa9, 0xd7, 0xfd, 0x5e,
        0xa3, 0xe5, 0xb3, 0x06, 0xdc,
    ],
    program_sha256: [
        0xd9, 0x0a, 0x5c, 0xda, 0x38, 0x0e, 0x81, 0xcb, 0x9b, 0xa1, 0x1a, 0x9d, 0xa7, 0x53, 0x9b,
        0x17, 0x3c, 0x49, 0xb3, 0x1b, 0xed, 0xc7, 0xa3, 0xac, 0x9c, 0x3c, 0x8b, 0x3f, 0x97, 0xe8,
        0x9e, 0x14,
    ],
    data_sha1: [
        0x79, 0x8a, 0xb8, 0x41, 0x10, 0xca, 0x93, 0xa6, 0xe7, 0x3a, 0x54, 0x0f, 0x41, 0x46, 0xd2,
        0x1f, 0x8d, 0x9e, 0x14, 0x42,
    ],
    data_sha256: [
        0xb5, 0x37, 0x7d, 0x1b, 0xeb, 0xe8, 0xad, 0xc5, 0x07, 0xa0, 0x24, 0xb6, 0xe2, 0xb9, 0xb8,
        0xfd, 0xf4, 0x87, 0x7e, 0x45, 0x1d, 0xa8, 0x4f, 0xba, 0xd0, 0x5d, 0xff, 0x4e, 0x4a, 0x70,
        0x31, 0x1e,
    ],
    concat_sha1: [
        0xfe, 0xcb, 0xae, 0x2c, 0xec, 0x76, 0xc7, 0x10, 0x42, 0x24, 0x86, 0xba, 0xa1, 0x86, 0xff,
        0xa7, 0xca, 0x1c, 0xf9, 0x25,
    ],
    concat_sha256: [
        0x8b, 0x2b, 0x3f, 0x3f, 0x3e, 0x6e, 0x29, 0xf4, 0xd2, 0x1d, 0x8b, 0xc7, 0x36, 0xb4, 0x00,
        0xbc, 0x98, 0x8b, 0x7d, 0x22, 0x14, 0xeb, 0xee, 0x15, 0x64, 0x3f, 0x01, 0xc1, 0xfe, 0xe2,
        0xf3, 0x64,
    ],
};
