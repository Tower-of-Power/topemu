// SPDX-License-Identifier: MPL-2.0
//! Bandai Sufami Turbo (`PT-923`) adapter BIOS verification, mini-cartridge
//! Slot A/B header parsing, SRAM geometry resolution, and durable save binding
//! (`bsx_st.rs` notes 9–12).

use alloc::boxed::Box;
use core::fmt;

/// Canonical size of the stock Japanese Sufami Turbo adapter BIOS (256 KiB).
pub const SUFAMI_BIOS_BYTES: usize = 0x4_0000;
/// Size of one 32 KiB ROM bank page in the Sufami Turbo memory map (note 9).
pub const SUFAMI_ROM_PAGE_BYTES: usize = 0x8000;
/// Maximum ROM extent addressable by a single Sufami Turbo slot (`32 × 32 KiB = 1 MiB`).
pub const SUFAMI_SLOT_MAX_ROM_BYTES: usize = 0x10_0000;
/// Unit size for the mini-cartridge SRAM count at file offset `$37` (2 KiB, note 11).
pub const SUFAMI_SLOT_SRAM_UNIT_BYTES: usize = 0x800;
/// Maximum SRAM extent addressable by a single Sufami Turbo slot (`4 × 32 KiB = 128 KiB`).
pub const SUFAMI_SLOT_MAX_SRAM_BYTES: usize = 0x2_0000;
/// File offset of the mini-cartridge SRAM unit count (2 KiB units, note 11).
pub const SUFAMI_HEADER_SRAM_UNITS_OFFSET: usize = 0x37;
/// Minimum mini-cartridge byte length required to cover the `$37` SRAM field.
pub const SUFAMI_MINI_HEADER_LEN: usize = 0x38;

/// Canonical inventory role identifier for the Japanese Sufami Turbo adapter BIOS.
pub const SUFAMI_BIOS_JP_ROLE_ID: &str = "snes-sufami-turbo-jp";

/// Verified stock Japanese Sufami Turbo adapter BIOS (`corpus/firmware/snes-inventory.toml`).
pub const SUFAMI_BIOS_JP: SufamiBiosSpec = SufamiBiosSpec {
    role_id: SUFAMI_BIOS_JP_ROLE_ID,
    bytes: SUFAMI_BIOS_BYTES,
    sha1: [
        0xef, 0x86, 0xea, 0x19, 0x2e, 0xed, 0x03, 0xd5, 0xc4, 0x13, 0xfd, 0xbb, 0xfd, 0x46, 0x04,
        0x3b, 0xe1, 0xd7, 0xa1, 0x27,
    ],
    sha256: [
        0xed, 0xac, 0xb4, 0x53, 0xda, 0x14, 0xf8, 0x25, 0xf0, 0x5d, 0x11, 0x34, 0xd6, 0x03, 0x5f,
        0x4b, 0xf0, 0x34, 0xe5, 0x5f, 0x7c, 0xfb, 0x97, 0xc7, 0x0c, 0x4e, 0xe1, 0x07, 0xea, 0xbc,
        0x73, 0x42,
    ],
};

/// Expected identity specification for a Sufami Turbo adapter BIOS role.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SufamiBiosSpec {
    pub role_id: &'static str,
    pub bytes: usize,
    pub sha1: [u8; 20],
    pub sha256: [u8; 32],
}

/// Caller-supplied Sufami Turbo adapter BIOS input before verification.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SufamiBiosInput<'a> {
    /// No adapter BIOS was provided.
    Missing,
    /// User-supplied BIOS image tagged with its explicit firmware role identifier.
    Image {
        role_id: &'static str,
        bytes: &'a [u8],
    },
}

/// Typed refusal produced when Sufami Turbo adapter BIOS verification fails (note 12).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SufamiBiosError {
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

impl fmt::Display for SufamiBiosError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingFirmware {
                role_id,
                expected_bytes,
                ..
            } => write!(
                f,
                "Missing Sufami Turbo adapter BIOS firmware role `{role_id}` ({expected_bytes} bytes)."
            ),
            Self::WrongRole {
                expected_role,
                actual_role,
            } => write!(
                f,
                "Wrong Sufami Turbo firmware role: expected `{expected_role}`, got `{actual_role}`."
            ),
            Self::LengthMismatch {
                role_id,
                expected,
                actual,
            } => write!(
                f,
                "Sufami Turbo BIOS `{role_id}` length mismatch: expected {expected} bytes, got {actual}."
            ),
            Self::DigestMismatch { role_id, .. } => {
                write!(f, "Sufami Turbo BIOS `{role_id}` digest mismatch.")
            }
        }
    }
}

impl core::error::Error for SufamiBiosError {}

/// Verified Sufami Turbo adapter BIOS ready for machine construction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifiedSufamiBios {
    pub role_id: &'static str,
    pub sha1: [u8; 20],
    pub sha256: [u8; 32],
    pub stock: bool,
    pub bytes: Box<[u8]>,
}

/// Verify a caller-supplied Sufami Turbo BIOS against `expected` using `hash`.
///
/// # Errors
/// Returns a typed [`SufamiBiosError`] if the BIOS is missing, bound to the
/// wrong role, has the wrong byte count, or fails SHA-1 / SHA-256 verification.
pub fn verify_sufami_bios_with_hasher(
    expected: &SufamiBiosSpec,
    stock: bool,
    input: SufamiBiosInput<'_>,
    hash: impl FnOnce(&[u8]) -> ([u8; 20], [u8; 32]),
) -> Result<VerifiedSufamiBios, SufamiBiosError> {
    let (role_id, bytes) = match input {
        SufamiBiosInput::Missing => {
            return Err(SufamiBiosError::MissingFirmware {
                role_id: expected.role_id,
                expected_bytes: expected.bytes,
                expected_sha1: expected.sha1,
                expected_sha256: expected.sha256,
            });
        }
        SufamiBiosInput::Image { role_id, bytes } => (role_id, bytes),
    };
    if role_id != expected.role_id {
        return Err(SufamiBiosError::WrongRole {
            expected_role: expected.role_id,
            actual_role: role_id,
        });
    }
    if bytes.len() != expected.bytes {
        return Err(SufamiBiosError::LengthMismatch {
            role_id: expected.role_id,
            expected: expected.bytes,
            actual: bytes.len(),
        });
    }
    let (actual_sha1, actual_sha256) = hash(bytes);
    if actual_sha1 != expected.sha1 || actual_sha256 != expected.sha256 {
        return Err(SufamiBiosError::DigestMismatch {
            role_id: expected.role_id,
            expected_sha1: expected.sha1,
            actual_sha1,
            expected_sha256: expected.sha256,
            actual_sha256,
        });
    }
    Ok(VerifiedSufamiBios {
        role_id: expected.role_id,
        sha1: actual_sha1,
        sha256: actual_sha256,
        stock,
        bytes: bytes.to_vec().into_boxed_slice(),
    })
}

/// Verify a caller-supplied Sufami Turbo BIOS using SHA-1 and SHA-256.
///
/// # Errors
/// See [`verify_sufami_bios_with_hasher`].
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub fn verify_sufami_bios(
    expected: &SufamiBiosSpec,
    stock: bool,
    input: SufamiBiosInput<'_>,
) -> Result<VerifiedSufamiBios, SufamiBiosError> {
    use sha1::Sha1;
    use sha2::{Digest, Sha256};

    verify_sufami_bios_with_hasher(expected, stock, input, |bytes| {
        (Sha1::digest(bytes).into(), Sha256::digest(bytes).into())
    })
}

/// Ordered mini-cartridge socket selector on the Sufami Turbo adapter (notes 9–10).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum SufamiSlotId {
    /// Primary mini-cartridge socket (ROM `$20–$3F` / `$A0–$BF`, SRAM `$60–$63` / `$E0–$E3`).
    SlotA = 0,
    /// Secondary mini-cartridge socket (ROM `$40–$5F` / `$C0–$DF`, SRAM `$70–$73` / `$F0–$F3`).
    SlotB = 1,
}

impl SufamiSlotId {
    /// Stable identity byte for machine fingerprinting.
    #[must_use]
    pub const fn identity(self) -> u8 {
        match self {
            Self::SlotA => 0,
            Self::SlotB => 1,
        }
    }

    /// Human-readable socket label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::SlotA => "Slot A",
            Self::SlotB => "Slot B",
        }
    }
}

/// Parsed Sufami Turbo mini-cartridge header metadata covering file offset `$37` (note 11).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SufamiSlotHeader {
    /// Declared SRAM capacity in 2 KiB (`0x800`) units from file offset `$37`.
    pub sram_units: u8,
}

impl SufamiSlotHeader {
    /// Declared SRAM byte count (`sram_units * 2 KiB`), or `0` for battery-less media.
    #[must_use]
    pub fn declared_sram_bytes(self) -> usize {
        usize::from(self.sram_units) * SUFAMI_SLOT_SRAM_UNIT_BYTES
    }

    /// Whether the declared SRAM byte count is valid for the Sufami Turbo SRAM window.
    #[must_use]
    pub fn valid_sram_extent(self) -> bool {
        is_valid_sufami_sram_len(self.declared_sram_bytes())
    }
}

/// Parse Sufami Turbo mini-cartridge header metadata at file offset `$37` (note 11).
///
/// Returns `None` if `bytes` is shorter than [`SUFAMI_MINI_HEADER_LEN`].
#[must_use]
pub fn parse_sufami_slot_header(bytes: &[u8]) -> Option<SufamiSlotHeader> {
    let sram_units = *bytes.get(SUFAMI_HEADER_SRAM_UNITS_OFFSET)?;
    Some(SufamiSlotHeader { sram_units })
}

/// Whether `len` is a valid physical SRAM extent for one Sufami Turbo socket:
/// either `0` (battery-less) or a power of two within `2 KiB..=128 KiB`.
#[must_use]
pub const fn is_valid_sufami_sram_len(len: usize) -> bool {
    len == 0
        || (len.is_power_of_two()
            && len >= SUFAMI_SLOT_SRAM_UNIT_BYTES
            && len <= SUFAMI_SLOT_MAX_SRAM_BYTES)
}

/// Whether `len` is a valid normalized ROM extent for one Sufami Turbo socket:
/// a positive multiple of 32 KiB up to 1 MiB.
#[must_use]
pub const fn is_valid_sufami_rom_len(len: usize) -> bool {
    len > 0 && len <= SUFAMI_SLOT_MAX_ROM_BYTES && len % SUFAMI_ROM_PAGE_BYTES == 0
}

/// How a populated Sufami Turbo mini-cartridge's SRAM capacity is determined (note 11).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SufamiSramPolicy {
    /// Read the 2 KiB unit count at file offset `$37` from the mini-cartridge header.
    #[default]
    FromHeader,
    /// Use an explicit verified board-fact SRAM capacity in bytes (`0` or a power of two
    /// in `2 KiB..=128 KiB`, e.g. `0x800` or `0x2000`).
    Explicit(usize),
}

/// Explicit durable save identity and optional pre-existing save bytes for one
/// Sufami Turbo mini-cartridge (note 11).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SufamiSlotSave<'a> {
    /// Cartridge-and-layout-qualified save key. Independent of Slot A vs Slot B so a
    /// cartridge's save can follow it between sockets; two simultaneous instances of the
    /// same ROM carry distinct keys.
    pub save_key: [u8; 32],
    /// Optional durable SRAM image loaded at cold power-on.
    pub initial_bytes: Option<&'a [u8]>,
}

/// Explicit media mounted in one Sufami Turbo socket (notes 9–11).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SufamiSlotInput<'a> {
    /// Empty socket: contributes neither ROM nor SRAM responder and ignores writes.
    #[default]
    Empty,
    /// Populated mini-cartridge ROM with explicit SRAM sizing policy and optional durable save.
    Cartridge {
        rom: &'a [u8],
        sram: SufamiSramPolicy,
        save: Option<SufamiSlotSave<'a>>,
    },
}

/// Typed validation error for a Sufami Turbo mini-cartridge slot (notes 10–12).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SufamiSlotError {
    /// ROM is empty, not a multiple of 32 KiB, or exceeds the 1 MiB slot aperture.
    InvalidRomExtent { slot: SufamiSlotId, bytes: usize },
    /// Resolved SRAM capacity is not `0` or a power of two within `2 KiB..=128 KiB`.
    InvalidSramExtent { slot: SufamiSlotId, bytes: usize },
    /// A durable save binding was provided for a battery-less cartridge (`0` SRAM bytes).
    UnexpectedSaveForBatteryless { slot: SufamiSlotId },
    /// Initial durable SRAM bytes do not match the cartridge's resolved SRAM capacity.
    SaveLengthMismatch {
        slot: SufamiSlotId,
        expected: usize,
        actual: usize,
    },
    /// Slot A and Slot B supplied the same durable save key (note 11 requires distinct
    /// writable save identities even when the same ROM is mounted in both sockets).
    DuplicateSaveKey,
}

impl fmt::Display for SufamiSlotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRomExtent { slot, bytes } => write!(
                f,
                "Sufami Turbo {} ROM extent ({bytes} bytes) must be a positive multiple of 32 KiB up to 1 MiB.",
                slot.label()
            ),
            Self::InvalidSramExtent { slot, bytes } => write!(
                f,
                "Sufami Turbo {} SRAM extent ({bytes} bytes) must be 0 or a power of two from 2 KiB to 128 KiB.",
                slot.label()
            ),
            Self::UnexpectedSaveForBatteryless { slot } => write!(
                f,
                "Sufami Turbo {} is battery-less and cannot bind durable SRAM.",
                slot.label()
            ),
            Self::SaveLengthMismatch {
                slot,
                expected,
                actual,
            } => write!(
                f,
                "Sufami Turbo {} durable save length mismatch: expected {expected} bytes, got {actual}.",
                slot.label()
            ),
            Self::DuplicateSaveKey => f.write_str(
                "Sufami Turbo Slot A and Slot B cannot share the same durable save key.",
            ),
        }
    }
}

impl core::error::Error for SufamiSlotError {}

/// Validated geometry and optional initial save reference for one populated slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ValidatedSufamiSlot<'a> {
    pub rom: &'a [u8],
    pub sram_bytes: usize,
    pub save_key: Option<[u8; 32]>,
    pub initial_sram: Option<&'a [u8]>,
}

/// Validate one Sufami Turbo slot input and resolve its physical SRAM extent (notes 10–11).
///
/// Returns `Ok(None)` for [`SufamiSlotInput::Empty`].
///
/// # Errors
/// Rejects invalid ROM lengths, invalid header/explicit SRAM extents, save bindings on
/// battery-less cartridges, and mismatched initial SRAM lengths.
pub fn validate_sufami_slot<'a>(
    slot: SufamiSlotId,
    input: SufamiSlotInput<'a>,
) -> Result<Option<ValidatedSufamiSlot<'a>>, SufamiSlotError> {
    let SufamiSlotInput::Cartridge { rom, sram, save } = input else {
        return Ok(None);
    };
    if !is_valid_sufami_rom_len(rom.len()) {
        return Err(SufamiSlotError::InvalidRomExtent {
            slot,
            bytes: rom.len(),
        });
    }
    let sram_bytes = match sram {
        SufamiSramPolicy::FromHeader => {
            let header =
                parse_sufami_slot_header(rom).ok_or(SufamiSlotError::InvalidRomExtent {
                    slot,
                    bytes: rom.len(),
                })?;
            header.declared_sram_bytes()
        }
        SufamiSramPolicy::Explicit(bytes) => bytes,
    };
    if !is_valid_sufami_sram_len(sram_bytes) {
        return Err(SufamiSlotError::InvalidSramExtent {
            slot,
            bytes: sram_bytes,
        });
    }
    let (save_key, initial_sram) = match save {
        None => (None, None),
        Some(binding) => {
            if sram_bytes == 0 {
                return Err(SufamiSlotError::UnexpectedSaveForBatteryless { slot });
            }
            if let Some(initial) = binding.initial_bytes
                && initial.len() != sram_bytes
            {
                return Err(SufamiSlotError::SaveLengthMismatch {
                    slot,
                    expected: sram_bytes,
                    actual: initial.len(),
                });
            }
            (Some(binding.save_key), binding.initial_bytes)
        }
    };
    Ok(Some(ValidatedSufamiSlot {
        rom,
        sram_bytes,
        save_key,
        initial_sram,
    }))
}
