// SPDX-License-Identifier: MPL-2.0
//! SNES Catapult XBAND firmware verification, regional aperture profiles,
//! pass-through board compatibility, and header fingerprint utilities
//! (`crates/top-core/src/snes/xband.rs` notes 1, 4, 8, 10).

use alloc::boxed::Box;
use core::fmt;

use super::{Mapper, NecBusMap, NecChip};
use crate::xband_asic;

/// Canonical size of the USA v1.0.1 SNES XBAND program ROM (1 MiB).
pub const XBAND_US_V101_BYTES: usize = 0x10_0000;
/// Canonical size of the Japan SNES XBAND program ROM (2 MiB).
pub const XBAND_JP_BYTES: usize = 0x20_0000;
/// Capacity of the battery-backed SNES XBAND SRAM (64 KiB, two 32 KiB chips).
pub const XBAND_SRAM_BYTES: usize = xband_asic::SRAM_BYTES;

/// Canonical inventory role identifier for USA v1.0.1 SNES XBAND firmware.
pub const XBAND_US_V101_ROLE_ID: &str = "snes-xband-us-v101";
/// Canonical inventory role identifier for Japan SNES XBAND firmware.
pub const XBAND_JP_ROLE_ID: &str = "snes-xband-jp";

/// Verified stock USA v1.0.1 SNES XBAND firmware (`corpus/firmware/snes-inventory.toml`).
pub const XBAND_US_V101: XbandFirmwareSpec = XbandFirmwareSpec {
    role_id: XBAND_US_V101_ROLE_ID,
    bytes: XBAND_US_V101_BYTES,
    sha1: [
        0x3f, 0x56, 0xb1, 0x09, 0xa0, 0x50, 0x97, 0xf0, 0x9f, 0xd8, 0x85, 0x92, 0x05, 0xea, 0x63,
        0x54, 0x53, 0xd1, 0xcb, 0x45,
    ],
    sha256: [
        0x6b, 0xf7, 0x30, 0xcc, 0x8c, 0x70, 0xd0, 0x86, 0xfd, 0x09, 0xe3, 0x42, 0x09, 0xe0, 0x79,
        0xff, 0x81, 0x7f, 0x04, 0xb9, 0x0e, 0x4d, 0xa6, 0x74, 0x2b, 0x77, 0xd7, 0x51, 0xaa, 0x1f,
        0xf3, 0xd9,
    ],
    profile: XbandFirmwareProfile::UsaV101,
};

/// Verified stock Japan SNES XBAND firmware (`corpus/firmware/snes-inventory.toml`).
pub const XBAND_JP: XbandFirmwareSpec = XbandFirmwareSpec {
    role_id: XBAND_JP_ROLE_ID,
    bytes: XBAND_JP_BYTES,
    sha1: [
        0x0e, 0xa7, 0xc9, 0x7f, 0x82, 0xde, 0xba, 0xef, 0x88, 0xf2, 0x7c, 0x44, 0x6a, 0x45, 0xde,
        0x78, 0x4e, 0xfb, 0x14, 0x5f,
    ],
    sha256: [
        0xcb, 0x80, 0x4a, 0x83, 0x2a, 0xa2, 0x5a, 0xac, 0x23, 0xce, 0xae, 0xe2, 0x4b, 0x1c, 0x21,
        0xc2, 0x69, 0x48, 0xde, 0x2a, 0xe0, 0xc3, 0x40, 0x78, 0x09, 0xc8, 0x3a, 0xa8, 0xfb, 0x92,
        0x10, 0x17,
    ],
    profile: XbandFirmwareProfile::Japan,
};

/// Regional SNES XBAND cartridge ROM aperture profile (`xband.rs` header table).
///
/// The Japan image is 2 MiB (twice the 1 MiB USA image) and resolves its own
/// 2 MiB execution aperture (`$C0:0000..=$DF:FFFF`) rather than truncating to
/// the 1 MiB USA window (`$D0:0000..=$DF:FFFF`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum XbandFirmwareProfile {
    /// USA Cyclone board (`FredIIH`): 1 MiB program window at `$D0:0000..=$DF:FFFF`.
    #[default]
    UsaV101 = 0,
    /// Japan Tornado board (`FRED5S`): 2 MiB program window at `$C0:0000..=$DF:FFFF`.
    Japan = 1,
}

impl XbandFirmwareProfile {
    /// Stable identity byte for machine fingerprinting and save namespaces.
    #[must_use]
    pub const fn identity(self) -> u8 {
        match self {
            Self::UsaV101 => 0,
            Self::Japan => 1,
        }
    }

    /// First bank of the direct low execution window (`$D0` for USA, `$C0` for Japan).
    #[must_use]
    pub const fn direct_low_start_bank(self) -> u8 {
        match self {
            Self::UsaV101 => 0xd0,
            Self::Japan => 0xc0,
        }
    }

    /// Canonical program ROM extent in bytes for this profile.
    #[must_use]
    pub const fn rom_bytes(self) -> usize {
        match self {
            Self::UsaV101 => XBAND_US_V101_BYTES,
            Self::Japan => XBAND_JP_BYTES,
        }
    }
}

/// Expected identity specification for an SNES XBAND firmware image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct XbandFirmwareSpec {
    pub role_id: &'static str,
    pub bytes: usize,
    pub sha1: [u8; 20],
    pub sha256: [u8; 32],
    pub profile: XbandFirmwareProfile,
}

/// Caller-supplied SNES XBAND firmware input before verification.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum XbandFirmwareInput<'a> {
    /// No XBAND firmware ROM was supplied.
    Missing,
    /// User-supplied firmware tagged with its explicit role identifier.
    Image {
        role_id: &'static str,
        bytes: &'a [u8],
    },
    /// User-supplied stock firmware matched automatically against `XBAND_US_V101`
    /// and `XBAND_JP` by exact byte count and SHA-1/SHA-256 digests.
    StockBytes(&'a [u8]),
}

/// Typed refusal produced when SNES XBAND firmware or game composition fails.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum XbandFirmwareError {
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
    UnrecognizedStockFirmware {
        actual_bytes: usize,
        actual_sha1: [u8; 20],
        actual_sha256: [u8; 32],
    },
    UnsupportedGameBoard,
    GameExtent,
}

impl fmt::Display for XbandFirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingFirmware {
                role_id,
                expected_bytes,
                ..
            } => write!(
                f,
                "Missing SNES XBAND firmware role `{role_id}` ({expected_bytes} bytes)."
            ),
            Self::WrongRole {
                expected_role,
                actual_role,
            } => write!(
                f,
                "Wrong SNES XBAND firmware role: expected `{expected_role}`, got `{actual_role}`."
            ),
            Self::LengthMismatch {
                role_id,
                expected,
                actual,
            } => write!(
                f,
                "SNES XBAND firmware `{role_id}` length mismatch: expected {expected} bytes, got {actual}."
            ),
            Self::DigestMismatch { role_id, .. } => {
                write!(f, "SNES XBAND firmware `{role_id}` digest mismatch.")
            }
            Self::UnrecognizedStockFirmware { actual_bytes, .. } => write!(
                f,
                "Unrecognized SNES XBAND stock firmware ({actual_bytes} bytes); expected verified `{XBAND_US_V101_ROLE_ID}` (1 MiB) or `{XBAND_JP_ROLE_ID}` (2 MiB)."
            ),
            Self::UnsupportedGameBoard => write!(
                f,
                "The fitted pass-through game uses a cartridge board unsupported under SNES XBAND."
            ),
            Self::GameExtent => write!(
                f,
                "The fitted pass-through game ROM or SRAM extent is invalid for its board."
            ),
        }
    }
}

/// Verified immutable SNES XBAND firmware image ready to mount in `top-core`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifiedXbandFirmware {
    pub role_id: &'static str,
    pub profile: XbandFirmwareProfile,
    pub stock: bool,
    pub sha1: [u8; 20],
    pub sha256: [u8; 32],
    pub bytes: Box<[u8]>,
}

/// Whether `mapper` is supported as the underlying pass-through game board
/// beneath an SNES XBAND cartridge (`LoROM`, `HiROM`, or `ExHiROM`).
#[must_use]
pub const fn xband_compatible_game_mapper(mapper: Mapper) -> bool {
    matches!(
        mapper,
        Mapper::LoRom { .. } | Mapper::HiRom | Mapper::ExHiRom
    )
}

/// Whether an NEC DSP child board (`DSP-1/1A/1B/2/3/4` on LoROM/HiROM, such as
/// Super Mario Kart `SHVC-1K1B-01`) is supported beneath SNES XBAND (`xband.rs`
/// note 4).
#[must_use]
pub const fn xband_compatible_nec(chip: NecChip, bus_map: NecBusMap, mapper: Mapper) -> bool {
    !chip.is_upd96050() && bus_map.compatible_with(chip, mapper)
}

/// Identify a normalized SNES XBAND firmware image against the verified USA
/// v1.0.1 and Japan inventory specifications by exact length and SHA-256.
#[must_use]
pub fn identify_snes_xband_sha256(
    byte_len: usize,
    sha256: [u8; 32],
) -> Option<&'static XbandFirmwareSpec> {
    if byte_len == XBAND_US_V101.bytes && sha256 == XBAND_US_V101.sha256 {
        Some(&XBAND_US_V101)
    } else if byte_len == XBAND_JP.bytes && sha256 == XBAND_JP.sha256 {
        Some(&XBAND_JP)
    } else {
        None
    }
}

/// Verify a caller-supplied SNES XBAND firmware image against an explicit
/// specification using a caller-provided `(SHA-1, SHA-256)` hasher.
///
/// # Errors
/// Returns a typed [`XbandFirmwareError`] on missing firmware, role mismatch,
/// wrong byte count, or digest mismatch.
pub fn verify_xband_firmware_with_hasher<H>(
    expected: &XbandFirmwareSpec,
    stock: bool,
    input: XbandFirmwareInput<'_>,
    hash: H,
) -> Result<VerifiedXbandFirmware, XbandFirmwareError>
where
    H: FnOnce(&[u8]) -> ([u8; 20], [u8; 32]),
{
    let (role_id, bytes) = match input {
        XbandFirmwareInput::Missing => {
            return Err(XbandFirmwareError::MissingFirmware {
                role_id: expected.role_id,
                expected_bytes: expected.bytes,
                expected_sha1: expected.sha1,
                expected_sha256: expected.sha256,
            });
        }
        XbandFirmwareInput::Image { role_id, bytes } => (role_id, bytes),
        XbandFirmwareInput::StockBytes(bytes) => (expected.role_id, bytes),
    };
    if role_id != expected.role_id {
        return Err(XbandFirmwareError::WrongRole {
            expected_role: expected.role_id,
            actual_role: role_id,
        });
    }
    if bytes.len() != expected.bytes {
        return Err(XbandFirmwareError::LengthMismatch {
            role_id: expected.role_id,
            expected: expected.bytes,
            actual: bytes.len(),
        });
    }
    let (actual_sha1, actual_sha256) = hash(bytes);
    if actual_sha1 != expected.sha1 || actual_sha256 != expected.sha256 {
        return Err(XbandFirmwareError::DigestMismatch {
            role_id: expected.role_id,
            expected_sha1: expected.sha1,
            actual_sha1,
            expected_sha256: expected.sha256,
            actual_sha256,
        });
    }
    Ok(VerifiedXbandFirmware {
        role_id: expected.role_id,
        profile: expected.profile,
        stock,
        sha1: actual_sha1,
        sha256: actual_sha256,
        bytes: bytes.to_vec().into_boxed_slice(),
    })
}

/// Verify a caller-supplied stock SNES XBAND image against either
/// [`XBAND_US_V101`] or [`XBAND_JP`].
///
/// # Errors
/// Returns [`XbandFirmwareError`] if missing, mismatched, or unrecognized.
pub fn verify_stock_xband_firmware_with_hasher<H>(
    input: XbandFirmwareInput<'_>,
    hash: H,
) -> Result<VerifiedXbandFirmware, XbandFirmwareError>
where
    H: FnOnce(&[u8]) -> ([u8; 20], [u8; 32]),
{
    match input {
        XbandFirmwareInput::Missing => Err(XbandFirmwareError::MissingFirmware {
            role_id: XBAND_US_V101.role_id,
            expected_bytes: XBAND_US_V101.bytes,
            expected_sha1: XBAND_US_V101.sha1,
            expected_sha256: XBAND_US_V101.sha256,
        }),
        XbandFirmwareInput::Image { role_id, bytes } => {
            let expected = if role_id == XBAND_US_V101_ROLE_ID {
                &XBAND_US_V101
            } else if role_id == XBAND_JP_ROLE_ID {
                &XBAND_JP
            } else {
                return Err(XbandFirmwareError::WrongRole {
                    expected_role: XBAND_US_V101_ROLE_ID,
                    actual_role: role_id,
                });
            };
            verify_xband_firmware_with_hasher(
                expected,
                true,
                XbandFirmwareInput::Image { role_id, bytes },
                hash,
            )
        }
        XbandFirmwareInput::StockBytes(bytes) => {
            let (actual_sha1, actual_sha256) = hash(bytes);
            if bytes.len() == XBAND_US_V101.bytes
                && actual_sha1 == XBAND_US_V101.sha1
                && actual_sha256 == XBAND_US_V101.sha256
            {
                Ok(VerifiedXbandFirmware {
                    role_id: XBAND_US_V101.role_id,
                    profile: XBAND_US_V101.profile,
                    stock: true,
                    sha1: actual_sha1,
                    sha256: actual_sha256,
                    bytes: bytes.to_vec().into_boxed_slice(),
                })
            } else if bytes.len() == XBAND_JP.bytes
                && actual_sha1 == XBAND_JP.sha1
                && actual_sha256 == XBAND_JP.sha256
            {
                Ok(VerifiedXbandFirmware {
                    role_id: XBAND_JP.role_id,
                    profile: XBAND_JP.profile,
                    stock: true,
                    sha1: actual_sha1,
                    sha256: actual_sha256,
                    bytes: bytes.to_vec().into_boxed_slice(),
                })
            } else {
                Err(XbandFirmwareError::UnrecognizedStockFirmware {
                    actual_bytes: bytes.len(),
                    actual_sha1,
                    actual_sha256,
                })
            }
        }
    }
}

/// Verify a caller-supplied SNES XBAND firmware image using SHA-1 and SHA-256.
///
/// # Errors
/// See [`verify_xband_firmware_with_hasher`].
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub fn verify_xband_firmware(
    expected: &XbandFirmwareSpec,
    stock: bool,
    input: XbandFirmwareInput<'_>,
) -> Result<VerifiedXbandFirmware, XbandFirmwareError> {
    use sha1::Sha1;
    use sha2::{Digest, Sha256};

    verify_xband_firmware_with_hasher(expected, stock, input, |bytes| {
        (Sha1::digest(bytes).into(), Sha256::digest(bytes).into())
    })
}

/// Verify a stock USA v1.0.1 or Japan SNES XBAND firmware image using SHA-1 and
/// SHA-256.
///
/// # Errors
/// See [`verify_stock_xband_firmware_with_hasher`].
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub fn verify_stock_xband_firmware(
    input: XbandFirmwareInput<'_>,
) -> Result<VerifiedXbandFirmware, XbandFirmwareError> {
    use sha1::Sha1;
    use sha2::{Digest, Sha256};

    verify_stock_xband_firmware_with_hasher(input, |bytes| {
        (Sha1::digest(bytes).into(), Sha256::digest(bytes).into())
    })
}

/// Compute the guest-style two-field SNES header fingerprint (`xband.rs` note 8):
/// `(stored_le_checksum, crc16_ccitt)` over the 44 header bytes at `$FFB0..=$FFDB`
/// (`$7FB0..=$7FDB` for `LoROM`, `$FFB0..=$FFDB` for `HiROM`) and stored checksum at
/// `$FFDE..=$FFDF` (`$7FDE..=$7FDF` for `LoROM`).
///
/// Pure diagnostic/fixture helper; never used as a host allowlist (note 9).
#[must_use]
pub fn snes_xband_header_fingerprint(rom: &[u8], hirom: bool) -> Option<(u16, u16)> {
    let base = if hirom { 0xffb0 } else { 0x7fb0 };
    let slice = rom.get(base..base + 44)?;
    let &[lo, hi] = rom.get(base + 0x2e..base + 0x30)? else {
        return None;
    };
    let stored_checksum = u16::from_le_bytes([lo, hi]);
    let mut crc: u16 = 0xffff;
    for &byte in slice {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            if crc & 0x8000 != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    Some((stored_checksum, crc))
}
