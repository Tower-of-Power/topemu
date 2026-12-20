// SPDX-License-Identifier: MPL-2.0
//! Satellaview (BS-X) base cartridge firmware verification, Memory Pack media
//! roles, pack header parsing, deterministic UTC clock seed math, and offline
//! broadcast-dependency classification (`bsx_st.rs` notes 1, 5–8, 12).

use alloc::boxed::Box;
use core::fmt;

/// Canonical size of the stock BS-X base cartridge ROM (1 MiB).
pub const BSX_BASE_ROM_BYTES: usize = 0x10_0000;
/// Capacity of the volatile BS-X base-cartridge PSRAM (512 KiB).
pub const BSX_PSRAM_BYTES: usize = 0x8_0000;
/// Capacity of the battery-backed BS-X town SRAM (32 KiB).
pub const BSX_TOWN_SRAM_BYTES: usize = 0x8000;
/// Physical capacity of an 8 Mbit Type 1 Memory Pack flash array (1 MiB).
pub const BSX_FLASH_BYTES: usize = 0x10_0000;
/// Erase block size of an 8 Mbit Type 1 Memory Pack (64 KiB, 16 blocks).
pub const BSX_FLASH_BLOCK_BYTES: usize = 0x1_0000;

/// Canonical inventory role identifier for the Japan Rev 1 BS-X base ROM.
pub const BSX_BASE_JP_REV1_ROLE_ID: &str = "snes-bsx-jp-rev1";

/// Verified stock BS-X Japan Rev 1 base cartridge ROM (`corpus/firmware/snes-inventory.toml`).
pub const BSX_BASE_JP_REV1: BsxBaseRomSpec = BsxBaseRomSpec {
    role_id: BSX_BASE_JP_REV1_ROLE_ID,
    bytes: BSX_BASE_ROM_BYTES,
    sha1: [
        0x60, 0x45, 0x56, 0xb2, 0xe6, 0x28, 0x60, 0xaf, 0x18, 0xdb, 0x5a, 0x77, 0xf2, 0x95, 0x6e,
        0xbc, 0x75, 0x45, 0x00, 0x20,
    ],
    sha256: [
        0x3c, 0xe3, 0x21, 0x49, 0x6e, 0xdc, 0x5d, 0x77, 0x03, 0x8d, 0xe2, 0x03, 0x4e, 0xb3, 0xfb,
        0x35, 0x4d, 0x77, 0x24, 0xaf, 0xd0, 0xbc, 0x7f, 0xd0, 0x31, 0x9f, 0x3e, 0xb5, 0xd5, 0x7b,
        0x98, 0x4d,
    ],
};

/// Expected identity specification for a BS-X base cartridge ROM role.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BsxBaseRomSpec {
    pub role_id: &'static str,
    pub bytes: usize,
    pub sha1: [u8; 20],
    pub sha256: [u8; 32],
}

/// Caller-supplied BS-X base ROM input before verification.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BsxBaseRomInput<'a> {
    /// No base cartridge ROM was provided.
    Missing,
    /// User-supplied base ROM tagged with its explicit firmware role identifier.
    Image {
        role_id: &'static str,
        bytes: &'a [u8],
    },
}

/// Typed refusal produced when BS-X base ROM verification fails (note 12).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BsxBaseRomError {
    MissingFirmware {
        role_id: &'static str,
        expected_bytes: usize,
        expected_sha1: [u8; 20],
        expected_sha256: [u8; 32],
    },
    WrongRole {
        expected_role: &'static str,
        actual_role: &'static str,
    },
    LengthMismatch {
        role_id: &'static str,
        expected: usize,
        actual: usize,
    },
    DigestMismatch {
        role_id: &'static str,
        expected_sha1: [u8; 20],
        actual_sha1: [u8; 20],
        expected_sha256: [u8; 32],
        actual_sha256: [u8; 32],
    },
}

impl fmt::Display for BsxBaseRomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingFirmware {
                role_id,
                expected_bytes,
                ..
            } => write!(
                f,
                "Missing BS-X base ROM firmware role `{role_id}` ({expected_bytes} bytes)."
            ),
            Self::WrongRole {
                expected_role,
                actual_role,
            } => write!(
                f,
                "Wrong BS-X firmware role: expected `{expected_role}`, got `{actual_role}`."
            ),
            Self::LengthMismatch {
                role_id,
                expected,
                actual,
            } => write!(
                f,
                "BS-X base ROM `{role_id}` length mismatch: expected {expected} bytes, got {actual}."
            ),
            Self::DigestMismatch { role_id, .. } => {
                write!(f, "BS-X base ROM `{role_id}` digest mismatch.")
            }
        }
    }
}

impl core::error::Error for BsxBaseRomError {}

/// Verified BS-X base cartridge ROM ready for machine construction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifiedBsxBaseRom {
    pub role_id: &'static str,
    pub sha1: [u8; 20],
    pub sha256: [u8; 32],
    pub stock: bool,
    pub bytes: Box<[u8]>,
}

/// Verify a caller-supplied BS-X base ROM against `expected` using `hash`.
///
/// # Errors
/// Returns a typed [`BsxBaseRomError`] if the image is missing, bound to the
/// wrong role, has the wrong byte count, or fails SHA-1 / SHA-256 verification.
pub fn verify_bsx_base_rom_with_hasher(
    expected: &BsxBaseRomSpec,
    stock: bool,
    input: BsxBaseRomInput<'_>,
    hash: impl FnOnce(&[u8]) -> ([u8; 20], [u8; 32]),
) -> Result<VerifiedBsxBaseRom, BsxBaseRomError> {
    let (role_id, bytes) = match input {
        BsxBaseRomInput::Missing => {
            return Err(BsxBaseRomError::MissingFirmware {
                role_id: expected.role_id,
                expected_bytes: expected.bytes,
                expected_sha1: expected.sha1,
                expected_sha256: expected.sha256,
            });
        }
        BsxBaseRomInput::Image { role_id, bytes } => (role_id, bytes),
    };
    if role_id != expected.role_id {
        return Err(BsxBaseRomError::WrongRole {
            expected_role: expected.role_id,
            actual_role: role_id,
        });
    }
    if bytes.len() != expected.bytes {
        return Err(BsxBaseRomError::LengthMismatch {
            role_id: expected.role_id,
            expected: expected.bytes,
            actual: bytes.len(),
        });
    }
    let (actual_sha1, actual_sha256) = hash(bytes);
    if actual_sha1 != expected.sha1 || actual_sha256 != expected.sha256 {
        return Err(BsxBaseRomError::DigestMismatch {
            role_id: expected.role_id,
            expected_sha1: expected.sha1,
            actual_sha1,
            expected_sha256: expected.sha256,
            actual_sha256,
        });
    }
    Ok(VerifiedBsxBaseRom {
        role_id: expected.role_id,
        sha1: actual_sha1,
        sha256: actual_sha256,
        stock,
        bytes: bytes.to_vec().into_boxed_slice(),
    })
}

/// Verify a caller-supplied BS-X base ROM using SHA-1 and SHA-256.
///
/// # Errors
/// See [`verify_bsx_base_rom_with_hasher`].
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub fn verify_bsx_base_rom(
    expected: &BsxBaseRomSpec,
    stock: bool,
    input: BsxBaseRomInput<'_>,
) -> Result<VerifiedBsxBaseRom, BsxBaseRomError> {
    use sha1::Sha1;
    use sha2::{Digest, Sha256};

    verify_bsx_base_rom_with_hasher(expected, stock, input, |bytes| {
        (Sha1::digest(bytes).into(), Sha256::digest(bytes).into())
    })
}

/// Technology installed in the BS-X Memory Pack socket (note 1).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum BsxPackKind {
    #[default]
    Empty = 0,
    FlashType1 = 1,
    MaskRom = 2,
}

impl BsxPackKind {
    /// Stable identity byte for machine fingerprinting.
    #[must_use]
    pub const fn identity(self) -> u8 {
        match self {
            Self::Empty => 0,
            Self::FlashType1 => 1,
            Self::MaskRom => 2,
        }
    }
}

/// Explicit durable writable backing for a Type 1 flash Memory Pack (note 6).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BsxDurableFlash<'a> {
    /// Separate pack save key independent of the base cartridge town SRAM key.
    pub save_key: [u8; 32],
    /// Optional 1 MiB previously persisted flash bytes overriding the runtime
    /// array while leaving the imported source image immutable.
    pub initial_bytes: Option<&'a [u8]>,
}

/// Explicit Memory Pack media attached to the BS-X cartridge socket (notes 1, 6).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BsxPackInput<'a> {
    /// Empty socket: contributes no memory responder (reads open bus).
    Empty,
    /// Explicitly inserted erased 8 Mbit Type 1 flash pack (all `$FF`).
    ErasedFlash {
        durable: Option<BsxDurableFlash<'a>>,
    },
    /// 8 Mbit Type 1 rewritable flash pack seeded from an immutable source image.
    FlashType1 {
        source: &'a [u8],
        durable: Option<BsxDurableFlash<'a>>,
    },
    /// Read-only mask-ROM Data Pack (mirrors to populated ROM, ignores flash commands).
    MaskRom(&'a [u8]),
}

/// Map mode declared by a BS-X Memory Pack header at `$xFD8` low nibble (note 8).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum BsxPackMapMode {
    LoRom = 0,
    HiRom = 1,
}

impl BsxPackMapMode {
    /// Header base offset (`$7FB0` for `LoROM`, `$FFB0` for `HiROM`).
    #[must_use]
    pub const fn header_offset(self) -> usize {
        match self {
            Self::LoRom => 0x7FB0,
            Self::HiRom => 0xFFB0,
        }
    }

    /// Stable identity byte for machine fingerprinting.
    #[must_use]
    pub const fn identity(self) -> u8 {
        match self {
            Self::LoRom => 0,
            Self::HiRom => 1,
        }
    }
}

/// Execution target declared by `$xFD9` bits D6–D5 (note 8).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BsxExecutionTarget {
    /// Value `0`: execute directly from Memory Pack flash/ROM.
    Flash,
    /// Value `1`: copy to 512 KiB PSRAM for execution.
    Psram,
    /// Values `2` or `3`: invalid per BS-X header specification.
    Invalid(u8),
}

impl BsxExecutionTarget {
    /// Stable identity byte for machine fingerprinting.
    #[must_use]
    pub const fn identity(self) -> u8 {
        match self {
            Self::Flash => 0,
            Self::Psram => 1,
            Self::Invalid(v) => 0x80 | (v & 3),
        }
    }
}

/// Parsed BS-X Memory Pack header metadata at `$7FB0` (`LoROM`) or `$FFB0` (`HiROM`) (note 8).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BsxPackHeader {
    pub map_mode: BsxPackMapMode,
    pub title: [u8; 16],
    pub allocation: [u8; 4],
    pub limited_starts: u16,
    pub download_date_raw: u16,
    pub map_speed_byte: u8,
    pub execution_byte: u8,
    pub execution_target: BsxExecutionTarget,
    pub mute_soundlink: bool,
    pub skip_intro: bool,
    pub reserved_flags: u8,
    pub complement: u16,
    pub checksum: u16,
    pub reset_vector: u16,
}

impl BsxPackHeader {
    /// Whether the checksum and complement are nonzero and sum to `$FFFF`.
    #[must_use]
    pub const fn valid_checksum(self) -> bool {
        self.checksum != 0 && self.checksum.wrapping_add(self.complement) == 0xFFFF
    }

    /// Download month nibble from `$xFD6` bits 7–4 (pack metadata, separate from receiver clock).
    #[must_use]
    pub const fn download_month(self) -> u8 {
        self.download_date_raw.to_le_bytes()[0] >> 4
    }

    /// Download day field from `$xFD7` bits 7–3 (pack metadata, separate from receiver clock).
    #[must_use]
    pub const fn download_day(self) -> u8 {
        self.download_date_raw.to_le_bytes()[1] >> 3
    }
}

/// Parse a BS-X Memory Pack header at `$7FB0` (`LoRom`) or `$FFB0` (`HiRom`) (note 8).
///
/// Returns `None` if `bytes` does not cover the header and emulation reset vector,
/// or if `$xFD8` low nibble does not match `map_mode`.
///
/// # Panics
/// Never panics by construction: `slice` is bounds-checked to `0x50` bytes before indexing.
#[must_use]
pub fn parse_bsx_pack_header(bytes: &[u8], map_mode: BsxPackMapMode) -> Option<BsxPackHeader> {
    let base = map_mode.header_offset();
    let end = base.checked_add(0x50)?;
    let slice = bytes.get(base..end)?;
    let map_speed_byte = slice[0x28]; // $xFD8
    let expected_nibble = match map_mode {
        BsxPackMapMode::LoRom => 0,
        BsxPackMapMode::HiRom => 1,
    };
    if (map_speed_byte & 0x0F) != expected_nibble {
        return None;
    }
    let mut title = [0u8; 16];
    title.copy_from_slice(&slice[0x10..0x20]); // $xFC0..$xFD0
    let mut allocation = [0u8; 4];
    allocation.copy_from_slice(&slice[0x20..0x24]); // $xFD0..$xFD4
    let limited_starts = u16::from_le_bytes([slice[0x24], slice[0x25]]); // $xFD4..$xFD6
    let download_date_raw = u16::from_le_bytes([slice[0x26], slice[0x27]]); // $xFD6..$xFD8
    let execution_byte = slice[0x29]; // $xFD9
    let execution_target = match (execution_byte >> 5) & 3 {
        0 => BsxExecutionTarget::Flash,
        1 => BsxExecutionTarget::Psram,
        other => BsxExecutionTarget::Invalid(other),
    };
    let complement = u16::from_le_bytes([slice[0x2C], slice[0x2D]]); // $xFDC..$xFDE
    let checksum = u16::from_le_bytes([slice[0x2E], slice[0x2F]]); // $xFDE..$xFE0
    let reset_vector = u16::from_le_bytes([slice[0x4C], slice[0x4D]]); // $xFFC..$xFFE
    Some(BsxPackHeader {
        map_mode,
        title,
        allocation,
        limited_starts,
        download_date_raw,
        map_speed_byte,
        execution_byte,
        execution_target,
        mute_soundlink: (execution_byte & 0x10) != 0,
        skip_intro: (execution_byte & 0x80) != 0,
        reserved_flags: execution_byte & 0x0F,
        complement,
        checksum,
        reset_vector,
    })
}

/// Verified native direct-boot descriptor for an independently bootable pack (note 8).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BsxDirectEntry {
    pub map_mode: BsxPackMapMode,
    pub reset_vector: u16,
    pub execution_target: BsxExecutionTarget,
}

/// Explicit BS-X startup mode (note 8).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BsxBootProfile {
    /// Town boot: start at the verified BS-X base ROM reset vector.
    #[default]
    Town,
    /// Direct boot: requires a verified declared native entry (`None` yields a typed failure).
    Direct(Option<BsxDirectEntry>),
}

/// Immutable UTC calendar seed bound before BS-X machine construction (note 7).
///
/// Advances strictly by elapsed emulated SNES master cycles.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BsxClockSeed {
    /// Whole seconds since `1970-01-01T00:00:00Z`.
    pub utc_seconds: u64,
}

/// Gregorian UTC calendar fields formatted into the 22-byte BS-X clock reply (note 7).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BsxUtcDateTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    /// Weekday with Sunday = 1 through Saturday = 7 (note 7).
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

const MAX_BSX_UTC_SECONDS: u64 = 253_402_300_799; // 9999-12-31T23:59:59Z

impl BsxClockSeed {
    /// Construct a deterministic UTC clock seed from Gregorian calendar fields.
    ///
    /// Returns `None` for out-of-range dates or years outside `1970..=9999`.
    #[must_use]
    pub fn from_utc(
        year: u16,
        month: u8,
        day: u8,
        hour: u8,
        minute: u8,
        second: u8,
    ) -> Option<Self> {
        if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) {
            return None;
        }
        let max_day = days_in_month(year, month);
        if !(1..=max_day).contains(&day) || hour > 23 || minute > 59 || second > 59 {
            return None;
        }
        let days = days_from_civil(year, month, day);
        let secs =
            days * 86_400 + u64::from(hour) * 3_600 + u64::from(minute) * 60 + u64::from(second);
        Some(Self { utc_seconds: secs })
    }

    /// Whether this seed falls in the supported Gregorian range `1970..=9999`.
    #[must_use]
    pub const fn valid(self) -> bool {
        self.utc_seconds <= MAX_BSX_UTC_SECONDS
    }

    /// Advance this seed by `master_cycles` elapsed emulated SNES master clocks.
    #[must_use]
    pub fn advance_master(self, master_cycles: u64, pal: bool) -> Self {
        let elapsed_secs = if pal {
            master_cycles / 21_281_370
        } else {
            u64::try_from((u128::from(master_cycles) * 11) / 236_250_000).unwrap_or(u64::MAX)
        };
        Self {
            utc_seconds: self.utc_seconds.saturating_add(elapsed_secs),
        }
    }

    /// Convert this seed into Gregorian UTC calendar fields (Sunday = 1).
    #[must_use]
    pub fn to_utc(self) -> Option<BsxUtcDateTime> {
        if !self.valid() {
            return None;
        }
        let days = self.utc_seconds / 86_400;
        let rem = self.utc_seconds % 86_400;
        let hour = u8::try_from(rem / 3_600).unwrap_or(0);
        let minute = u8::try_from((rem % 3_600) / 60).unwrap_or(0);
        let second = u8::try_from(rem % 60).unwrap_or(0);
        let weekday = u8::try_from(((days + 4) % 7) + 1).unwrap_or(1);
        let (year, month, day) = civil_from_days(days);
        Some(BsxUtcDateTime {
            year,
            month,
            day,
            weekday,
            hour,
            minute,
            second,
        })
    }
}

const fn is_leap_year(year: u16) -> bool {
    (year % 4 == 0) && (year % 100 != 0 || year % 400 == 0)
}

const fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Howard Hinnant's proleptic Gregorian days-since-1970-01-01 conversion.
fn days_from_civil(year: u16, month: u8, day: u8) -> u64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = u64::try_from(y - era * 400).unwrap_or(0);
    let m = u64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + u64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    u64::try_from(era * 146_097 + i64::try_from(doe).unwrap_or(0) - 719_468).unwrap_or(0)
}

/// Howard Hinnant's inverse Gregorian conversion from days since 1970-01-01.
fn civil_from_days(days: u64) -> (u16, u8, u8) {
    let z = i64::try_from(days).unwrap_or(0) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = u64::try_from(z - era * 146_097).unwrap_or(0);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = i64::try_from(yoe).unwrap_or(0) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = u8::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
    let month = u8::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
    let year = u16::try_from(y + i64::from(month <= 2)).unwrap_or(1970);
    (year, month, day)
}

/// Evidenced broadcast requirement explaining why a stock edition cannot
/// reproduce its original session offline (note 8, U-3051).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BsxBroadcastRequirement {
    pub title: &'static str,
    pub needs_soundlink: bool,
    pub needs_live_psram_data: bool,
    pub needs_timed_broadcast: bool,
    pub reason: &'static str,
}

/// Offline broadcast-dependence classification for a BS-X Memory Pack (note 8).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BsxBroadcastStatus {
    /// Verified offline-playable edition (e.g. practice edition, restoration,
    /// standalone download, or synthetic test fixture).
    OfflinePlayable,
    /// Labeled **requires broadcast for the original session** — a local pack
    /// and offline clock alone cannot reproduce the original broadcast session.
    RequiresBroadcast(BsxBroadcastRequirement),
    /// Unclassified pack identity with unknown broadcast dependence.
    Unknown,
}

impl BsxBroadcastStatus {
    /// Whether this pack is explicitly marked as requiring broadcast data.
    #[must_use]
    pub const fn requires_broadcast(self) -> bool {
        matches!(self, Self::RequiresBroadcast(_))
    }

    /// Human-readable classification label matching note 8.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::OfflinePlayable => "offline playable",
            Self::RequiresBroadcast(_) => "requires broadcast for the original session",
            Self::Unknown => "unknown broadcast dependence",
        }
    }
}

/// Exact-identity catalog row classifying a BS-X pack digest (note 8).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BsxCatalogEntry {
    pub sha256: [u8; 32],
    pub bytes: usize,
    pub status: BsxBroadcastStatus,
}

/// Classify a Memory Pack by exact SHA-256 digest and byte count against `catalog`.
///
/// Unlisted images return [`BsxBroadcastStatus::Unknown`]; title strings never
/// override exact identity (note 8).
#[must_use]
pub fn classify_bsx_broadcast(
    pack_sha256: [u8; 32],
    pack_bytes: usize,
    catalog: &[BsxCatalogEntry],
) -> BsxBroadcastStatus {
    for entry in catalog {
        if entry.sha256 == pack_sha256 && entry.bytes == pack_bytes {
            return entry.status;
        }
    }
    BsxBroadcastStatus::Unknown
}

/// Stock `SoundLink` and live-data broadcast requirements documented in `bsx_st.rs` note 8.
pub const BSX_REQ_ZELDA_MAPS: BsxBroadcastRequirement = BsxBroadcastRequirement {
    title: "BS The Legend of Zelda (Maps 1 and 2)",
    needs_soundlink: true,
    needs_live_psram_data: false,
    needs_timed_broadcast: true,
    reason: "Requires live SoundLink audio and broadcast intro/ending material.",
};

pub const BSX_REQ_ZELDA_AST: BsxBroadcastRequirement = BsxBroadcastRequirement {
    title: "BS Zelda: Ancient Stone Tablets (all weeks)",
    needs_soundlink: true,
    needs_live_psram_data: true,
    needs_timed_broadcast: true,
    reason: "Requires live SoundLink audio and live PSRAM data for stock gameplay.",
};

pub const BSX_REQ_FZERO_GP: BsxBroadcastRequirement = BsxBroadcastRequirement {
    title: "BS F-Zero Grand Prix (four leagues)",
    needs_soundlink: true,
    needs_live_psram_data: false,
    needs_timed_broadcast: true,
    reason: "Requires live SoundLink audio and timed broadcast material.",
};

pub const BSX_REQ_FZERO_GP2: BsxBroadcastRequirement = BsxBroadcastRequirement {
    title: "BS F-Zero Grand Prix 2 (broadcast episodes)",
    needs_soundlink: true,
    needs_live_psram_data: false,
    needs_timed_broadcast: true,
    reason: "Requires live SoundLink audio and timed broadcast material (excludes Practice edition).",
};

pub const BSX_REQ_FIRE_EMBLEM: BsxBroadcastRequirement = BsxBroadcastRequirement {
    title: "BS Fire Emblem: Archanea Saga",
    needs_soundlink: true,
    needs_live_psram_data: false,
    needs_timed_broadcast: true,
    reason: "SoundLink edition; missing original broadcast audio and cues offline.",
};

pub const BSX_REQ_MARIO_USA: BsxBroadcastRequirement = BsxBroadcastRequirement {
    title: "BS Super Mario USA Power Challenge",
    needs_soundlink: true,
    needs_live_psram_data: false,
    needs_timed_broadcast: true,
    reason: "SoundLink edition; missing original broadcast audio and cues offline.",
};

pub const BSX_REQ_MARIO_COLLECTION: BsxBroadcastRequirement = BsxBroadcastRequirement {
    title: "BS Super Mario Collection",
    needs_soundlink: true,
    needs_live_psram_data: false,
    needs_timed_broadcast: true,
    reason: "SoundLink edition; missing original broadcast audio and cues offline.",
};

pub const BSX_REQ_MARVELOUS: BsxBroadcastRequirement = BsxBroadcastRequirement {
    title: "BS Marvelous (Camp Arnold and Time Athletic)",
    needs_soundlink: true,
    needs_live_psram_data: false,
    needs_timed_broadcast: true,
    reason: "SoundLink edition; missing original broadcast audio and cues offline.",
};

pub const BSX_REQ_DRAGON_QUEST: BsxBroadcastRequirement = BsxBroadcastRequirement {
    title: "BS Dragon Quest I",
    needs_soundlink: true,
    needs_live_psram_data: false,
    needs_timed_broadcast: true,
    reason: "SoundLink edition; missing original broadcast audio and cues offline.",
};

pub const BSX_REQ_EXCITEBIKE: BsxBroadcastRequirement = BsxBroadcastRequirement {
    title: "Excitebike: Bunbun Mario Battle",
    needs_soundlink: true,
    needs_live_psram_data: false,
    needs_timed_broadcast: true,
    reason: "SoundLink edition; missing original broadcast audio and cues offline.",
};

pub const BSX_REQ_WAIWAI_DE_Q: BsxBroadcastRequirement = BsxBroadcastRequirement {
    title: "Waiwai de Q / Satella-Q",
    needs_soundlink: false,
    needs_live_psram_data: true,
    needs_timed_broadcast: true,
    reason: "Uses live PSRAM content with no complete Memory Pack program to start offline.",
};

/// All evidenced broadcast-dependent stock Satellaview editions from `bsx_st.rs` note 8.
pub const STOCK_BROADCAST_TITLES: &[BsxBroadcastRequirement] = &[
    BSX_REQ_ZELDA_MAPS,
    BSX_REQ_ZELDA_AST,
    BSX_REQ_FZERO_GP,
    BSX_REQ_FZERO_GP2,
    BSX_REQ_FIRE_EMBLEM,
    BSX_REQ_MARIO_USA,
    BSX_REQ_MARIO_COLLECTION,
    BSX_REQ_MARVELOUS,
    BSX_REQ_DRAGON_QUEST,
    BSX_REQ_EXCITEBIKE,
    BSX_REQ_WAIWAI_DE_Q,
];
