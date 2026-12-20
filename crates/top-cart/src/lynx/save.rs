// SPDX-License-Identifier: MPL-2.0
//! Durable save import/export helpers for Atari Lynx Microwire EEPROMs (`.e2p`),
//! Bank-1 NVRAM (8 KiB *Eye of the Beholder*), and `LNX2` volatile/persistent RAM.

use alloc::{vec, vec::Vec};
use core::fmt;

use super::{EepromChip, EepromOrg};

/// Non-fatal diagnostic emitted when importing a short durable save image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveWarning {
    /// Input was shorter than the chip/bank capacity and was padded with the
    /// hardware blank fill (`$FF` for EEPROM / `LNX2` RAM, `$00` for Bank-1 NVRAM).
    ShortFile { expected: usize, found: usize },
}

/// Fatal durable save validation error (refuses silent truncation).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveError {
    /// Input exceeded the chip/bank capacity; silent truncation is refused.
    Oversized { expected: usize, found: usize },
}

impl fmt::Display for SaveError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Oversized { expected, found } => write!(
                out,
                "Lynx save image is oversized ({found} bytes exceeds {expected}-byte capacity)"
            ),
        }
    }
}

impl core::error::Error for SaveError {}

/// Normalized durable save buffer ready for mounting into `top-core`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveImport {
    pub bytes: Vec<u8>,
    pub warning: Option<SaveWarning>,
}

/// Normalize an optional raw save file against `expected_len` using `blank_fill`.
///
/// - `None`: initializes all `expected_len` bytes to `blank_fill` with no warning.
/// - `Some(data)` shorter than `expected_len`: copies `data`, pads the tail with
///   `blank_fill`, and reports [`SaveWarning::ShortFile`].
/// - `Some(data)` equal to `expected_len`: copies verbatim with no warning.
/// - `Some(data)` longer than `expected_len`: refuses silent truncation with
///   [`SaveError::Oversized`].
///
/// # Errors
/// Returns [`SaveError::Oversized`] when `raw` exceeds `expected_len`.
pub fn import_save_bytes(
    raw: Option<&[u8]>,
    expected_len: usize,
    blank_fill: u8,
) -> Result<SaveImport, SaveError> {
    let Some(data) = raw else {
        return Ok(SaveImport {
            bytes: vec![blank_fill; expected_len],
            warning: None,
        });
    };
    if data.len() > expected_len {
        return Err(SaveError::Oversized {
            expected: expected_len,
            found: data.len(),
        });
    }
    let mut bytes = vec![blank_fill; expected_len];
    bytes[..data.len()].copy_from_slice(data);
    let warning = (data.len() < expected_len).then_some(SaveWarning::ShortFile {
        expected: expected_len,
        found: data.len(),
    });
    Ok(SaveImport { bytes, warning })
}

/// Import a raw `.e2p` image for `93C46`–`93C86` (`x16` contiguous little-endian
/// `u16` words; `x8` linear bytes). Missing or trailing cells default to `$FF`.
///
/// # Errors
/// Returns [`SaveError::Oversized`] if `raw` exceeds `chip.byte_len()`.
pub fn import_e2p(
    chip: EepromChip,
    _org: EepromOrg,
    raw: Option<&[u8]>,
) -> Result<SaveImport, SaveError> {
    import_save_bytes(raw, chip.byte_len(), 0xff)
}

/// Export a raw `.e2p` byte vector matching `chip.byte_len()`.
///
/// Internal Lynx EEPROM storage stores 16-bit (`ORG = VCC`) words as contiguous
/// little-endian `u16` pairs and 8-bit (`ORG = VSS`) cells as linear bytes,
/// matching `RetroHQ` `LynxSD` / `GameDrive` `.e2p` interoperability.
///
/// # Errors
/// Returns [`SaveError::Oversized`] if `bytes` exceeds `chip.byte_len()`.
pub fn export_e2p(chip: EepromChip, _org: EepromOrg, bytes: &[u8]) -> Result<Vec<u8>, SaveError> {
    let expected = chip.byte_len();
    if bytes.len() > expected {
        return Err(SaveError::Oversized {
            expected,
            found: bytes.len(),
        });
    }
    let mut out = vec![0xff; expected];
    out[..bytes.len()].copy_from_slice(bytes);
    Ok(out)
}

/// Read one little-endian 16-bit word from a raw `.e2p` image (`ORG = VCC`).
#[must_use]
pub fn e2p_read_word_le(bytes: &[u8], word_addr: usize) -> Option<u16> {
    let offset = word_addr.checked_mul(2)?;
    let pair = bytes.get(offset..offset + 2)?;
    Some(u16::from_le_bytes([pair[0], pair[1]]))
}

/// Write one little-endian 16-bit word into a raw `.e2p` image (`ORG = VCC`).
pub fn e2p_write_word_le(bytes: &mut [u8], word_addr: usize, word: u16) -> bool {
    let Some(offset) = word_addr.checked_mul(2) else {
        return false;
    };
    let Some(pair) = bytes.get_mut(offset..offset + 2) else {
        return false;
    };
    pair.copy_from_slice(&word.to_le_bytes());
    true
}

/// Import a legacy Bank-1 NVRAM save image (e.g. *Eye of the Beholder* 8 KiB).
/// Missing or trailing bytes initialize to `$00`.
///
/// # Errors
/// Returns [`SaveError::Oversized`] if `raw` exceeds `expected_len`.
pub fn import_bank1_nvram(
    expected_len: usize,
    raw: Option<&[u8]>,
) -> Result<SaveImport, SaveError> {
    import_save_bytes(raw, expected_len, 0x00)
}

/// Import an `LNX2` volatile or persistent RAM bank save image.
/// Missing or trailing bytes initialize to `$FF`.
///
/// # Errors
/// Returns [`SaveError::Oversized`] if `raw` exceeds `expected_len`.
pub fn import_lnx2_ram(expected_len: usize, raw: Option<&[u8]>) -> Result<SaveImport, SaveError> {
    import_save_bytes(raw, expected_len, 0xff)
}
