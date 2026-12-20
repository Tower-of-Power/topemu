// SPDX-License-Identifier: MPL-2.0
//! Capcom Cx4 (`HG51B169`) cartridge board descriptors, canonical `snes-cx4-data`
//! firmware inventory (`corpus/firmware/snes-inventory.toml`), 24-bit data-ROM
//! word packing, and LLE-only admission diagnostics (`cx4.rs` note 3).

use alloc::vec::Vec;
use core::fmt;

use super::Mapper;

/// Canonical Cx4 internal data ROM size in bytes (`1024 × 24`-bit packed words).
pub const CX4_DATA_ROM_BYTES: usize = 3072;
/// Number of 24-bit lookup words in the Cx4 internal data ROM.
pub const CX4_DATA_ROM_WORDS: usize = 1024;
/// Size of the Cx4 shared volatile data RAM in bytes (3 KiB).
pub const CX4_RAM_BYTES: usize = 3072;
/// Size of the Cx4 two-page program cache RAM in bytes (`2 × 256 × 16`-bit words).
pub const CX4_PRAM_BYTES: usize = 1024;

/// Single-ROM retail PRG capacity (`SHVC-1DC0N-01` / `SHVC-DC4N`, Mega Man X3: 2 MiB).
pub const CX4_SINGLE_ROM_MAX_BYTES: usize = 0x20_0000;
/// Two-ROM retail PRG size (`SHVC-2DC0N-01` / `SHVC-2DC4N`, Mega Man X2: 1.5 MiB = 1 MiB + 512 KiB).
pub const CX4_DUAL_ROM_BYTES: usize = 0x18_0000;

/// Expected firmware role identity for a Cx4 data ROM image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cx4FirmwareSpec {
    pub role_id: &'static str,
    pub bytes: usize,
    pub sha1: [u8; 20],
    pub sha256: [u8; 32],
}

/// Canonical `snes-cx4-data` firmware specification from `corpus/firmware/snes-inventory.toml`.
pub const CANONICAL_CX4_DATA: Cx4FirmwareSpec = Cx4FirmwareSpec {
    role_id: "snes-cx4-data",
    bytes: CX4_DATA_ROM_BYTES,
    sha1: [
        0xa0, 0x02, 0xf4, 0xef, 0xba, 0x42, 0x77, 0x5a, 0x31, 0x18, 0x5d, 0x44, 0x3f, 0x3e, 0xd1,
        0x79, 0x0b, 0x0e, 0x94, 0x9a,
    ],
    sha256: [
        0xae, 0x8d, 0x4d, 0x19, 0x61, 0xb9, 0x34, 0x21, 0xff, 0x00, 0xb3, 0xca, 0xa1, 0xd0, 0xf0,
        0xce, 0x77, 0x83, 0xe7, 0x49, 0x77, 0x2a, 0x33, 0x69, 0xc3, 0x6b, 0x3d, 0xbf, 0x0d, 0x37,
        0xef, 0x18,
    ],
};

/// Cx4 cartridge board population (`SHVC-1DC0N-01` single-ROM vs `SHVC-2DC0N-01` two-ROM).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cx4BoardSpec {
    /// `false` for single-ROM (`SHVC-1DC0N-01` / `SHVC-DC4N`), `true` for two-ROM
    /// (`SHVC-2DC0N-01` / `SHVC-2DC4N`).
    pub two_rom: bool,
    /// Optional PCB label for boot identity diagnostics.
    pub pcb: Option<&'static str>,
}

impl Cx4BoardSpec {
    /// Single-ROM `SHVC-1DC0N-01` / `SHVC-DC4N` board profile (Mega Man X3).
    pub const SINGLE_ROM: Self = Self {
        two_rom: false,
        pcb: Some("SHVC-1DC0N-01"),
    };

    /// Two-ROM `SHVC-2DC0N-01` / `SHVC-2DC4N` board profile (Mega Man X2).
    pub const DUAL_ROM: Self = Self {
        two_rom: true,
        pcb: Some("SHVC-2DC0N-01"),
    };

    /// Corresponding [`Mapper`] wiring for this Cx4 board.
    #[must_use]
    pub const fn mapper(self) -> Mapper {
        Mapper::Cx4 {
            two_rom: self.two_rom,
        }
    }

    /// Check whether `rom_len` is an admissible PRG ROM extent for this board.
    #[must_use]
    pub const fn valid_geometry(self, rom_len: usize) -> bool {
        self.mapper().accepts(rom_len, 0)
    }
}

/// User-supplied Cx4 data ROM input passed to LLE admission.
#[derive(Clone, Copy, Debug)]
pub enum Cx4FirmwareInput<'a> {
    /// No `snes-cx4-data` role was provided.
    Missing,
    /// A single candidate `snes-cx4-data` image.
    Single(&'a [u8]),
    /// Multiple candidate images discovered for `snes-cx4-data`.
    Candidates(&'a [&'a [u8]]),
}

/// Verified canonical Cx4 internal data ROM ready to mount into the core.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifiedCx4Firmware {
    pub role_id: &'static str,
    pub data_le: Vec<u8>,
    pub sha1: [u8; 20],
    pub sha256: [u8; 32],
}

/// Typed LLE-only admission diagnostic for `snes-cx4-data` (`cx4.rs` note 3).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cx4FirmwareError {
    MissingRole {
        role_id: &'static str,
        expected_bytes: usize,
    },
    InvalidSize {
        role_id: &'static str,
        expected_bytes: usize,
        actual_bytes: usize,
    },
    InvalidDigest {
        role_id: &'static str,
        expected_sha1: [u8; 20],
        expected_sha256: [u8; 32],
        actual_sha1: [u8; 20],
        actual_sha256: [u8; 32],
    },
    AmbiguousRole {
        role_id: &'static str,
        candidate_count: usize,
    },
}

impl fmt::Display for Cx4FirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingRole {
                role_id,
                expected_bytes,
            } => write!(
                f,
                "Missing required Cx4 firmware role '{role_id}' ({expected_bytes} bytes)."
            ),
            Self::InvalidSize {
                role_id,
                expected_bytes,
                actual_bytes,
            } => write!(
                f,
                "Invalid size for Cx4 firmware role '{role_id}': expected {expected_bytes} bytes, got {actual_bytes} bytes."
            ),
            Self::InvalidDigest { role_id, .. } => {
                write!(f, "Digest mismatch for Cx4 firmware role '{role_id}'.")
            }
            Self::AmbiguousRole {
                role_id,
                candidate_count,
            } => write!(
                f,
                "Ambiguous Cx4 firmware role '{role_id}': {candidate_count} candidate images supplied."
            ),
        }
    }
}

/// Pack a 24-bit Cx4 data-ROM word into 3 little-endian bytes (`low, mid, high`).
#[must_use]
pub const fn pack_data_rom_word(word: u32) -> [u8; 3] {
    let [b0, b1, b2, _] = word.to_le_bytes();
    [b0, b1, b2]
}

/// Unpack 3 little-endian bytes (`low, mid, high`) into a 24-bit Cx4 data-ROM word.
#[must_use]
pub const fn unpack_data_rom_word(bytes: [u8; 3]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0])
}

/// Verify a user-supplied Cx4 data ROM against `spec` using caller-provided
/// SHA-1 and SHA-256 digests (`cx4.rs` note 3, D6).
///
/// # Errors
/// Returns [`Cx4FirmwareError::MissingRole`], [`Cx4FirmwareError::AmbiguousRole`],
/// [`Cx4FirmwareError::InvalidSize`], or [`Cx4FirmwareError::InvalidDigest`] before
/// any device state is constructed.
pub fn verify_cx4_firmware_with_hasher<F>(
    spec: &Cx4FirmwareSpec,
    input: Cx4FirmwareInput<'_>,
    mut hash: F,
) -> Result<VerifiedCx4Firmware, Cx4FirmwareError>
where
    F: FnMut(&[u8]) -> ([u8; 20], [u8; 32]),
{
    let bytes = match input {
        Cx4FirmwareInput::Missing => {
            return Err(Cx4FirmwareError::MissingRole {
                role_id: spec.role_id,
                expected_bytes: spec.bytes,
            });
        }
        Cx4FirmwareInput::Single(slice) => slice,
        Cx4FirmwareInput::Candidates(list) => match list {
            [] => {
                return Err(Cx4FirmwareError::MissingRole {
                    role_id: spec.role_id,
                    expected_bytes: spec.bytes,
                });
            }
            [only] => *only,
            many => {
                return Err(Cx4FirmwareError::AmbiguousRole {
                    role_id: spec.role_id,
                    candidate_count: many.len(),
                });
            }
        },
    };
    if bytes.len() != spec.bytes {
        return Err(Cx4FirmwareError::InvalidSize {
            role_id: spec.role_id,
            expected_bytes: spec.bytes,
            actual_bytes: bytes.len(),
        });
    }
    let (actual_sha1, actual_sha256) = hash(bytes);
    if actual_sha1 != spec.sha1 || actual_sha256 != spec.sha256 {
        return Err(Cx4FirmwareError::InvalidDigest {
            role_id: spec.role_id,
            expected_sha1: spec.sha1,
            expected_sha256: spec.sha256,
            actual_sha1,
            actual_sha256,
        });
    }
    Ok(VerifiedCx4Firmware {
        role_id: spec.role_id,
        data_le: bytes.to_vec(),
        sha1: actual_sha1,
        sha256: actual_sha256,
    })
}

/// Verify a user-supplied Cx4 data ROM against `spec` using built-in SHA-1 and SHA-256.
///
/// # Errors
/// See [`verify_cx4_firmware_with_hasher`].
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub fn verify_cx4_firmware(
    spec: &Cx4FirmwareSpec,
    input: Cx4FirmwareInput<'_>,
) -> Result<VerifiedCx4Firmware, Cx4FirmwareError> {
    use sha1::Sha1;
    use sha2::{Digest, Sha256};

    verify_cx4_firmware_with_hasher(spec, input, |bytes| {
        (Sha1::digest(bytes).into(), Sha256::digest(bytes).into())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn pack_and_unpack_data_rom_word_order() {
        let packed = pack_data_rom_word(0x0012_3456);
        assert_eq!(packed, [0x56, 0x34, 0x12]);
        assert_eq!(unpack_data_rom_word(packed), 0x0012_3456);
    }

    #[test]
    fn admission_rejects_missing_wrong_size_ambiguous_and_bad_digest() {
        let mut good = vec![0u8; CX4_DATA_ROM_BYTES];
        good[0..3].copy_from_slice(&pack_data_rom_word(0x00AB_CDEF));
        let spec = Cx4FirmwareSpec {
            role_id: "snes-cx4-data-test",
            bytes: CX4_DATA_ROM_BYTES,
            sha1: [0x11; 20],
            sha256: [0x22; 32],
        };
        let hasher = |b: &[u8]| {
            if b == good.as_slice() {
                ([0x11; 20], [0x22; 32])
            } else {
                ([0x33; 20], [0x44; 32])
            }
        };

        assert_eq!(
            verify_cx4_firmware_with_hasher(&spec, Cx4FirmwareInput::Missing, hasher),
            Err(Cx4FirmwareError::MissingRole {
                role_id: spec.role_id,
                expected_bytes: CX4_DATA_ROM_BYTES,
            })
        );
        assert_eq!(
            verify_cx4_firmware_with_hasher(
                &spec,
                Cx4FirmwareInput::Single(&good[..CX4_DATA_ROM_BYTES - 1]),
                hasher
            ),
            Err(Cx4FirmwareError::InvalidSize {
                role_id: spec.role_id,
                expected_bytes: CX4_DATA_ROM_BYTES,
                actual_bytes: CX4_DATA_ROM_BYTES - 1,
            })
        );
        let candidates = [good.as_slice(), good.as_slice()];
        assert_eq!(
            verify_cx4_firmware_with_hasher(
                &spec,
                Cx4FirmwareInput::Candidates(&candidates),
                hasher
            ),
            Err(Cx4FirmwareError::AmbiguousRole {
                role_id: spec.role_id,
                candidate_count: 2,
            })
        );

        let mut flipped = good.clone();
        flipped[10] ^= 1;
        assert!(matches!(
            verify_cx4_firmware_with_hasher(&spec, Cx4FirmwareInput::Single(&flipped), hasher),
            Err(Cx4FirmwareError::InvalidDigest { .. })
        ));

        let ok = verify_cx4_firmware_with_hasher(&spec, Cx4FirmwareInput::Single(&good), hasher)
            .expect("valid synthetic data ROM");
        assert_eq!(ok.data_le.len(), CX4_DATA_ROM_BYTES);
    }
}
