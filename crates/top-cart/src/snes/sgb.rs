// SPDX-License-Identifier: MPL-2.0
//! Super Game Boy / Super Game Boy 2 SNES adapter BIOS verification and model
//! metadata (`corpus/firmware/snes-inventory.toml`, `crates/top-core/src/snes/chips/sgb.rs`).

use alloc::boxed::Box;
use core::fmt;

use super::Mapper;

/// Canonical size of stock Super Game Boy (SGB1) SNES BIOS ROMs (256 KiB).
pub const SGB1_BIOS_BYTES: usize = 0x4_0000;
/// Canonical size of stock Super Game Boy 2 (SGB2) SNES BIOS ROM (512 KiB).
pub const SGB2_BIOS_BYTES: usize = 0x8_0000;

/// Inventory role ID for Super Game Boy SNES BIOS Japan v1.0.
pub const SGB1_V10_ROLE_ID: &str = "snes-sgb1-v10";
/// Inventory role ID for Super Game Boy SNES BIOS Japan/USA v1.1.
pub const SGB1_V11_ROLE_ID: &str = "snes-sgb1-v11";
/// Inventory role ID for Super Game Boy SNES BIOS World v1.2.
pub const SGB1_V12_ROLE_ID: &str = "snes-sgb1-v12";
/// Inventory role ID for Super Game Boy 2 SNES BIOS Japan v1.0 (`SYS-SGB2-10`).
pub const SGB2_V10_ROLE_ID: &str = "snes-sgb2-v10";

/// Super Game Boy hardware generation selected by the verified SNES BIOS role.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum SgbModel {
    /// Super Game Boy (1994, SGB-N-10 / SGB-R-10, host-clocked, 256 KiB BIOS).
    Sgb1 = 0,
    /// Super Game Boy 2 (1998, SHVC-SGB2-01, 20.971520 MHz crystal, 512 KiB BIOS).
    Sgb2 = 1,
}

impl SgbModel {
    /// Whether this adapter is a Super Game Boy 2 (`SHVC-SGB2-01`).
    #[must_use]
    pub const fn is_sgb2(self) -> bool {
        matches!(self, Self::Sgb2)
    }

    /// Corresponding SNES cartridge mapper variant (`0x80` SGB1, `0x81` SGB2).
    #[must_use]
    pub const fn mapper(self) -> Mapper {
        Mapper::Sgb {
            sgb2: self.is_sgb2(),
        }
    }

    /// Canonical stock SNES BIOS byte count for this model.
    #[must_use]
    pub const fn expected_bios_bytes(self) -> usize {
        match self {
            Self::Sgb1 => SGB1_BIOS_BYTES,
            Self::Sgb2 => SGB2_BIOS_BYTES,
        }
    }

    /// Stable identity tag for machine fingerprinting.
    #[must_use]
    pub const fn identity(self) -> u8 {
        self as u8
    }
}

/// Expected identity specification for an SGB1 or SGB2 SNES BIOS image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SgbBiosSpec {
    pub role_id: &'static str,
    pub model: SgbModel,
    pub bytes: usize,
    pub sha1: [u8; 20],
    pub sha256: [u8; 32],
}

/// Stock Super Game Boy SNES BIOS Japan v1.0 (`corpus/firmware/snes-inventory.toml`).
pub const SGB1_BIOS_V10: SgbBiosSpec = SgbBiosSpec {
    role_id: SGB1_V10_ROLE_ID,
    model: SgbModel::Sgb1,
    bytes: SGB1_BIOS_BYTES,
    sha1: [
        0x6e, 0xd5, 0x5c, 0x43, 0x68, 0x33, 0x3b, 0x57, 0xf6, 0xa2, 0xf8, 0xbb, 0xd7, 0x0c, 0xcd,
        0x87, 0xed, 0x48, 0x05, 0x8e,
    ],
    sha256: [
        0xbb, 0xa9, 0xc2, 0x69, 0x27, 0x3b, 0xed, 0xb9, 0xb3, 0x8b, 0xd5, 0xeb, 0x23, 0xbf, 0xaa,
        0x6e, 0x50, 0x9b, 0x8d, 0xec, 0xc7, 0xcb, 0x80, 0xbb, 0x55, 0x13, 0x90, 0x5a, 0xf0, 0x4f,
        0x4c, 0xeb,
    ],
};

/// Stock Super Game Boy SNES BIOS Japan/USA v1.1 (`corpus/firmware/snes-inventory.toml`).
pub const SGB1_BIOS_V11: SgbBiosSpec = SgbBiosSpec {
    role_id: SGB1_V11_ROLE_ID,
    model: SgbModel::Sgb1,
    bytes: SGB1_BIOS_BYTES,
    sha1: [
        0x63, 0x80, 0xa5, 0x91, 0x3a, 0xce, 0x30, 0x41, 0xa3, 0x05, 0xfb, 0xaf, 0x82, 0x2b, 0x5a,
        0x88, 0x47, 0xfe, 0xa7, 0xed,
    ],
    sha256: [
        0xc6, 0xc4, 0xda, 0xab, 0x5c, 0x89, 0x9b, 0x69, 0x90, 0x0c, 0x46, 0x07, 0x87, 0xde, 0x60,
        0x89, 0xed, 0xab, 0xe9, 0x4b, 0x76, 0x0f, 0x96, 0xd9, 0xf5, 0x83, 0xd3, 0x0c, 0xc0, 0xa5,
        0xbb, 0x30,
    ],
};

/// Stock Super Game Boy SNES BIOS World v1.2 (`corpus/firmware/snes-inventory.toml`).
pub const SGB1_BIOS_V12: SgbBiosSpec = SgbBiosSpec {
    role_id: SGB1_V12_ROLE_ID,
    model: SgbModel::Sgb1,
    bytes: SGB1_BIOS_BYTES,
    sha1: [
        0x97, 0x3e, 0x10, 0x84, 0x0d, 0xb6, 0x83, 0xcf, 0x3f, 0xaf, 0x61, 0xbd, 0x44, 0x30, 0x90,
        0x78, 0x6b, 0x3a, 0x9f, 0x04,
    ],
    sha256: [
        0xa7, 0x51, 0x60, 0xf7, 0xb8, 0x9b, 0x1f, 0x0e, 0x20, 0xfd, 0x2f, 0x64, 0x41, 0xbb, 0x86,
        0x28, 0x5c, 0x73, 0x78, 0xdb, 0x50, 0x35, 0xef, 0x68, 0x85, 0x48, 0x5e, 0xaf, 0xf6, 0x05,
        0x93, 0x76,
    ],
};

/// Stock Super Game Boy 2 SNES BIOS Japan v1.0 (`corpus/firmware/snes-inventory.toml`).
pub const SGB2_BIOS_V10: SgbBiosSpec = SgbBiosSpec {
    role_id: SGB2_V10_ROLE_ID,
    model: SgbModel::Sgb2,
    bytes: SGB2_BIOS_BYTES,
    sha1: [
        0xe5, 0xb2, 0x92, 0x2c, 0xa1, 0x37, 0x05, 0x10, 0x59, 0xe4, 0x26, 0x9b, 0x23, 0x6d, 0x07,
        0xa2, 0x2c, 0x07, 0xbc, 0x84,
    ],
    sha256: [
        0xc1, 0x72, 0x49, 0x8a, 0x23, 0xd1, 0x17, 0x66, 0x72, 0x93, 0x1b, 0xab, 0x33, 0xb6, 0x29,
        0xc7, 0xd2, 0x8f, 0x91, 0x4a, 0x43, 0xdc, 0xa9, 0xe5, 0x40, 0xb8, 0xaf, 0x1b, 0x37, 0xcc,
        0xf2, 0xc6,
    ],
};

/// All four verified stock Super Game Boy / Super Game Boy 2 SNES BIOS roles.
pub const STOCK_SGB_BIOSES: [SgbBiosSpec; 4] =
    [SGB1_BIOS_V10, SGB1_BIOS_V11, SGB1_BIOS_V12, SGB2_BIOS_V10];

/// Look up one of the four stock SNES SGB BIOS specifications by inventory role ID.
#[must_use]
pub fn stock_sgb_bios_spec(role_id: &str) -> Option<&'static SgbBiosSpec> {
    STOCK_SGB_BIOSES.iter().find(|spec| spec.role_id == role_id)
}

/// Caller-supplied SNES SGB BIOS input before verification.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SgbBiosInput<'a> {
    /// No SNES SGB BIOS was provided.
    Missing,
    /// User-supplied BIOS image tagged with its explicit firmware role identifier.
    Image {
        role_id: &'static str,
        bytes: &'a [u8],
    },
}

/// Typed refusal produced when SNES SGB BIOS verification fails.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SgbBiosError {
    MissingFirmware {
        role_id: &'static str,
        expected_bytes: usize,
        expected_sha1: [u8; 20],
        expected_sha256: [u8; 32],
    },
    UnknownRole {
        actual_role: &'static str,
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

impl fmt::Display for SgbBiosError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingFirmware {
                role_id,
                expected_bytes,
                ..
            } => write!(
                f,
                "Missing Super Game Boy SNES BIOS firmware role `{role_id}` ({expected_bytes} bytes)."
            ),
            Self::UnknownRole { actual_role } => write!(
                f,
                "Unknown Super Game Boy SNES BIOS firmware role `{actual_role}`."
            ),
            Self::WrongRole {
                expected_role,
                actual_role,
            } => write!(
                f,
                "Wrong Super Game Boy SNES BIOS role: expected `{expected_role}`, got `{actual_role}`."
            ),
            Self::LengthMismatch {
                role_id,
                expected,
                actual,
            } => write!(
                f,
                "Super Game Boy SNES BIOS `{role_id}` length mismatch: expected {expected} bytes, got {actual}."
            ),
            Self::DigestMismatch { role_id, .. } => {
                write!(f, "Super Game Boy SNES BIOS `{role_id}` digest mismatch.")
            }
        }
    }
}

impl core::error::Error for SgbBiosError {}

/// Verified Super Game Boy SNES BIOS ready for machine construction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifiedSgbBios {
    pub role_id: &'static str,
    pub model: SgbModel,
    pub sha1: [u8; 20],
    pub sha256: [u8; 32],
    pub stock: bool,
    pub bytes: Box<[u8]>,
}

/// Verify a caller-supplied SNES SGB BIOS against `expected` using `hash`.
///
/// # Errors
/// Returns a typed [`SgbBiosError`] if the BIOS is missing, bound to the wrong
/// role, has the wrong byte count, or fails SHA-1 / SHA-256 verification.
pub fn verify_sgb_bios_with_hasher(
    expected: &SgbBiosSpec,
    stock: bool,
    input: SgbBiosInput<'_>,
    hash: impl FnOnce(&[u8]) -> ([u8; 20], [u8; 32]),
) -> Result<VerifiedSgbBios, SgbBiosError> {
    let (role_id, bytes) = match input {
        SgbBiosInput::Missing => {
            return Err(SgbBiosError::MissingFirmware {
                role_id: expected.role_id,
                expected_bytes: expected.bytes,
                expected_sha1: expected.sha1,
                expected_sha256: expected.sha256,
            });
        }
        SgbBiosInput::Image { role_id, bytes } => (role_id, bytes),
    };
    if role_id != expected.role_id {
        return Err(SgbBiosError::WrongRole {
            expected_role: expected.role_id,
            actual_role: role_id,
        });
    }
    if bytes.len() != expected.bytes {
        return Err(SgbBiosError::LengthMismatch {
            role_id: expected.role_id,
            expected: expected.bytes,
            actual: bytes.len(),
        });
    }
    let (actual_sha1, actual_sha256) = hash(bytes);
    if actual_sha1 != expected.sha1 || actual_sha256 != expected.sha256 {
        return Err(SgbBiosError::DigestMismatch {
            role_id: expected.role_id,
            expected_sha1: expected.sha1,
            actual_sha1,
            expected_sha256: expected.sha256,
            actual_sha256,
        });
    }
    Ok(VerifiedSgbBios {
        role_id: expected.role_id,
        model: expected.model,
        sha1: actual_sha1,
        sha256: actual_sha256,
        stock,
        bytes: bytes.to_vec().into_boxed_slice(),
    })
}

/// Verify a caller-supplied SNES SGB BIOS against the four stock inventory roles.
///
/// # Errors
/// Returns [`SgbBiosError::MissingFirmware`] (citing `snes-sgb1-v12` as default),
/// [`SgbBiosError::UnknownRole`], [`SgbBiosError::LengthMismatch`], or
/// [`SgbBiosError::DigestMismatch`].
pub fn verify_stock_sgb_bios_with_hasher(
    input: SgbBiosInput<'_>,
    hash: impl FnOnce(&[u8]) -> ([u8; 20], [u8; 32]),
) -> Result<VerifiedSgbBios, SgbBiosError> {
    let role_id = match input {
        SgbBiosInput::Missing => {
            return Err(SgbBiosError::MissingFirmware {
                role_id: SGB1_BIOS_V12.role_id,
                expected_bytes: SGB1_BIOS_V12.bytes,
                expected_sha1: SGB1_BIOS_V12.sha1,
                expected_sha256: SGB1_BIOS_V12.sha256,
            });
        }
        SgbBiosInput::Image { role_id, .. } => role_id,
    };
    let expected = stock_sgb_bios_spec(role_id).ok_or(SgbBiosError::UnknownRole {
        actual_role: role_id,
    })?;
    verify_sgb_bios_with_hasher(expected, true, input, hash)
}

/// Verify a caller-supplied SNES SGB BIOS against `expected` using SHA-1 and SHA-256.
///
/// # Errors
/// See [`verify_sgb_bios_with_hasher`].
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub fn verify_sgb_bios(
    expected: &SgbBiosSpec,
    stock: bool,
    input: SgbBiosInput<'_>,
) -> Result<VerifiedSgbBios, SgbBiosError> {
    use sha1::Sha1;
    use sha2::{Digest, Sha256};

    verify_sgb_bios_with_hasher(expected, stock, input, |bytes| {
        (Sha1::digest(bytes).into(), Sha256::digest(bytes).into())
    })
}

/// Verify a caller-supplied SNES SGB BIOS against the four stock inventory roles
/// using SHA-1 and SHA-256.
///
/// # Errors
/// See [`verify_stock_sgb_bios_with_hasher`].
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub fn verify_stock_sgb_bios(input: SgbBiosInput<'_>) -> Result<VerifiedSgbBios, SgbBiosError> {
    use sha1::Sha1;
    use sha2::{Digest, Sha256};

    verify_stock_sgb_bios_with_hasher(input, |bytes| {
        (Sha1::digest(bytes).into(), Sha256::digest(bytes).into())
    })
}
