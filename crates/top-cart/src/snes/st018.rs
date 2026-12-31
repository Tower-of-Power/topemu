// SPDX-License-Identifier: MPL-2.0
//! ST018 board wiring and LLE firmware admission (ST018 spec notes 4 and 8).

use alloc::boxed::Box;
use core::fmt;

use super::{BoardProfile, BoardTier, Mapper, SramKind};

/// Size of the internal ARM program ROM (128 KiB).
pub const ST018_PROGRAM_ROM_BYTES: usize = 0x2_0000;
/// Size of the internal ARM data ROM (32 KiB).
pub const ST018_DATA_ROM_BYTES: usize = 0x8000;
/// Size of an explicitly combined ST018 firmware input.
pub const ST018_COMBINED_ROM_BYTES: usize = ST018_PROGRAM_ROM_BYTES + ST018_DATA_ROM_BYTES;
/// Size of the battery-backed cartridge SRAM.
pub const ST018_SRAM_BYTES: usize = 0x2000;
/// Size of the cartridge `LoROM`.
pub const ST018_CART_ROM_BYTES: usize = 0x8_0000;

/// Wiring of the `SHVC-1DE3B-01` board.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct St018BoardSpec;

impl St018BoardSpec {
    /// Resolve the board at the given discovery tier.
    #[must_use]
    pub const fn profile(self, provenance: BoardTier) -> BoardProfile {
        BoardProfile {
            mapper: Mapper::St018,
            nec: None,
            sram: SramKind::Battery(ST018_SRAM_BYTES),
            fast_rom: true,
            pcb: Some("SHVC-1DE3B-01"),
            provenance,
        }
    }
}

/// Independent SHA-1 and SHA-256 expectations for one firmware role.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct St018RomDigests {
    pub sha1: [u8; 20],
    pub sha256: [u8; 32],
}

impl St018RomDigests {
    /// Compute the two inventory digests of a firmware image.
    #[cfg(any(feature = "board-exceptions", feature = "identify"))]
    #[must_use]
    pub fn compute(bytes: &[u8]) -> Self {
        use sha2::Digest;
        Self {
            sha1: sha1::Sha1::digest(bytes).into(),
            sha256: sha2::Sha256::digest(bytes).into(),
        }
    }
}

/// Expected identity of both ST018 mask ROMs. Extents are fixed by the hardware.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct St018FirmwareSpec {
    pub program: St018RomDigests,
    pub data: St018RomDigests,
}

/// Inventory identity of the retail ST018 firmware.
pub const CANONICAL_ST018_FIRMWARE: St018FirmwareSpec = St018FirmwareSpec {
    program: St018RomDigests {
        sha1: [
            0x38, 0x8e, 0x37, 0x21, 0xb9, 0x4c, 0xd0, 0x74, 0xd6, 0xba, 0x0e, 0xca, 0x86, 0x16,
            0x52, 0x3d, 0x21, 0x18, 0xa6, 0xc3,
        ],
        sha256: [
            0x6c, 0xce, 0xff, 0x3c, 0x69, 0x45, 0xbb, 0x26, 0x72, 0x04, 0x00, 0x66, 0xd2, 0x18,
            0xef, 0xcd, 0x2f, 0x31, 0x49, 0x2f, 0x3f, 0x5c, 0x28, 0x91, 0x6c, 0x8e, 0x53, 0x43,
            0x5c, 0x2c, 0x88, 0x7e,
        ],
    },
    data: St018RomDigests {
        sha1: [
            0xb1, 0x9c, 0x0f, 0x8f, 0x20, 0x7d, 0x62, 0xfd, 0xab, 0xf4, 0xbf, 0x71, 0x44, 0x28,
            0x26, 0x06, 0x3b, 0xcc, 0xc6, 0x26,
        ],
        sha256: [
            0xc6, 0x70, 0x32, 0x23, 0x8b, 0x71, 0x82, 0x69, 0x6c, 0xb8, 0x0c, 0xf4, 0x1b, 0x61,
            0xba, 0xcd, 0xa9, 0x1a, 0xdb, 0x21, 0x20, 0xb5, 0x37, 0x0b, 0xea, 0x20, 0xc9, 0xdb,
            0xf5, 0xcc, 0x79, 0xb8,
        ],
    },
};

/// Canonical PRG identity of the retail ST018 cartridge.
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub(super) const ST018_CART_SHA1: [u8; 20] = [
    0xb2, 0x91, 0xad, 0xa8, 0x70, 0xb9, 0xec, 0x09, 0x32, 0x6c, 0xd2, 0xf9, 0x47, 0x0e, 0xa1, 0x51,
    0x9c, 0xba, 0xa2, 0xe9,
];

/// Explicit ST018 firmware binding. A split role must resolve to one candidate.
#[derive(Clone, Copy, Debug)]
pub enum St018FirmwareInput<'a> {
    Split {
        program: &'a [&'a [u8]],
        data: &'a [&'a [u8]],
    },
    /// A declared 160 KiB container with the program ROM preceding the data ROM.
    Combined(&'a [u8]),
}

/// Identifies the firmware role implicated in an admission failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum St018FirmwareRole {
    Program,
    Data,
    Combined,
}

impl St018FirmwareRole {
    /// Logical role identifier (or the explicit combined container).
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Program => "snes-st018-program",
            Self::Data => "snes-st018-data",
            Self::Combined => "ST018 combined container",
        }
    }

    /// Exact size of this role or container.
    #[must_use]
    pub const fn bytes(self) -> usize {
        match self {
            Self::Program => ST018_PROGRAM_ROM_BYTES,
            Self::Data => ST018_DATA_ROM_BYTES,
            Self::Combined => ST018_COMBINED_ROM_BYTES,
        }
    }
}

/// Firmware admission errors carrying the affected role.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum St018FirmwareError {
    MissingRole(St018FirmwareRole),
    AmbiguousRole {
        role: St018FirmwareRole,
        candidates: usize,
    },
    InvalidSize {
        role: St018FirmwareRole,
        actual: usize,
    },
    InvalidDigest(St018FirmwareRole),
}

impl fmt::Display for St018FirmwareError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::MissingRole(role) => write!(out, "Missing ST018 firmware role {}", role.id()),
            Self::AmbiguousRole { role, candidates } => {
                write!(out, "{} has {candidates} firmware candidates", role.id())
            }
            Self::InvalidSize { role, actual } => write!(
                out,
                "{} requires {} bytes, got {actual}",
                role.id(),
                role.bytes()
            ),
            Self::InvalidDigest(role) => write!(out, "Invalid digest for {}", role.id()),
        }
    }
}

impl core::error::Error for St018FirmwareError {}

/// Verified immutable ROMs and their matching firmware identity.
#[derive(Clone, Debug)]
pub struct VerifiedSt018Firmware {
    program: Box<[u8]>,
    data: Box<[u8]>,
    spec: St018FirmwareSpec,
}

impl VerifiedSt018Firmware {
    /// Transfer the verified images and their digest identity to the device.
    #[must_use]
    pub fn into_parts(self) -> (Box<[u8]>, Box<[u8]>, St018FirmwareSpec) {
        (self.program, self.data, self.spec)
    }
}

fn one<'a>(
    role: St018FirmwareRole,
    candidates: &[&'a [u8]],
) -> Result<&'a [u8], St018FirmwareError> {
    match candidates {
        [] => Err(St018FirmwareError::MissingRole(role)),
        [bytes] => Ok(bytes),
        _ => Err(St018FirmwareError::AmbiguousRole {
            role,
            candidates: candidates.len(),
        }),
    }
}

fn check_size(role: St018FirmwareRole, input: &[u8]) -> Result<(), St018FirmwareError> {
    if input.len() != role.bytes() {
        return Err(St018FirmwareError::InvalidSize {
            role,
            actual: input.len(),
        });
    }
    Ok(())
}

/// Verify and own the two ST018 firmware images using caller-provided digest calculation.
///
/// # Errors
/// Returns a role-specific diagnostic for missing, ambiguous, wrong-size or corrupt inputs.
///
/// # Panics
/// The combined split cannot panic because its total length is checked first.
#[must_use = "firmware must be verified before constructing the device"]
pub fn verify_st018_firmware_with_hasher(
    spec: &St018FirmwareSpec,
    input: St018FirmwareInput<'_>,
    mut digest: impl FnMut(&[u8]) -> St018RomDigests,
) -> Result<VerifiedSt018Firmware, St018FirmwareError> {
    use St018FirmwareRole::{Combined, Data, Program};
    let (program, data) = match input {
        St018FirmwareInput::Split { program, data } => (one(Program, program)?, one(Data, data)?),
        St018FirmwareInput::Combined(image) => {
            check_size(Combined, image)?;
            image.split_at(ST018_PROGRAM_ROM_BYTES)
        }
    };
    check_size(Program, program)?;
    check_size(Data, data)?;
    for (role, bytes, expected) in [(Program, program, spec.program), (Data, data, spec.data)] {
        if digest(bytes) != expected {
            return Err(St018FirmwareError::InvalidDigest(role));
        }
    }
    Ok(VerifiedSt018Firmware {
        program: program.into(),
        data: data.into(),
        spec: *spec,
    })
}

/// Verify and own the two ST018 firmware images using SHA-1 and SHA-256.
///
/// # Errors
/// Returns a role-specific diagnostic for missing, ambiguous, wrong-size or corrupt inputs.
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
#[must_use = "firmware must be verified before constructing the device"]
pub fn verify_st018_firmware(
    spec: &St018FirmwareSpec,
    input: St018FirmwareInput<'_>,
) -> Result<VerifiedSt018Firmware, St018FirmwareError> {
    verify_st018_firmware_with_hasher(spec, input, St018RomDigests::compute)
}
