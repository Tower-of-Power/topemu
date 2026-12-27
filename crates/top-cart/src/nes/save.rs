// SPDX-License-Identifier: MPL-2.0
//! Confirmed PRG-NVRAM persistence policy, `S-NES-BOARD` §4 and ADR-0029 §7.

#![deny(clippy::float_arithmetic)]

use alloc::{boxed::Box, vec};
use core::fmt;
use sha2::{Digest, Sha256};

/// Save namespace and exact SRAM geometry. All byte counts refer to chip storage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SaveKey {
    pub payload_sha256: [u8; 32],
    pub mapper: u16,
    pub submapper: u8,
    pub aperture_start: u16,
    pub aperture_bytes: u16,
    pub bytes: usize,
}

/// A resolved durable PRG-RAM region. Volatile and ambiguous RAM have no region.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BatteryRam(SaveKey);

impl BatteryRam {
    pub(super) const fn new(key: SaveKey) -> Self {
        Self(key)
    }

    /// The filename-independent identity for this region.
    #[must_use]
    pub const fn key(self) -> SaveKey {
        self.0
    }

    /// Cold-boot image. Serial EEPROMs start erased, other saves use version 1 zero-fill.
    #[must_use]
    pub fn fresh(self) -> Box<[u8]> {
        let fill = if self.0.mapper == 157
            || (matches!(self.0.mapper, 164 | 558) && self.0.bytes == 512)
        {
            0xff
        } else {
            0
        };
        vec![fill; self.0.bytes].into_boxed_slice()
    }

    /// Validate the raw `.sav` format with optional separately recorded SHA-256.
    ///
    /// # Errors
    /// Rejects an incorrect size or checksum before any machine RAM is touched.
    pub fn validate(self, bytes: &[u8], checksum: Option<[u8; 32]>) -> Result<(), SaveError> {
        if bytes.len() != self.0.bytes {
            return Err(SaveError::Length {
                expected: self.0.bytes,
                actual: bytes.len(),
            });
        }
        if checksum.is_some_and(|digest| digest != save_checksum(bytes)) {
            return Err(SaveError::Checksum);
        }
        Ok(())
    }

    /// Validate a snapshot supplied by the session at a confirmed boundary.
    ///
    /// # Errors
    /// Rejects bytes that do not fill the resolved PRG-NVRAM region exactly.
    pub fn confirmed(self, bytes: &[u8]) -> Result<ConfirmedSave<'_>, SaveError> {
        self.validate(bytes, None)?;
        Ok(ConfirmedSave {
            region: self,
            bytes,
        })
    }
}

/// A validated snapshot for a confirmed write. The session owns confirmation.
#[derive(Clone, Copy, Debug)]
pub struct ConfirmedSave<'a> {
    region: BatteryRam,
    bytes: &'a [u8],
}

impl<'a> ConfirmedSave<'a> {
    /// The save region these bytes belong to.
    #[must_use]
    pub const fn region(self) -> BatteryRam {
        self.region
    }

    /// Raw `.sav` bytes in physical chip order.
    #[must_use]
    pub const fn bytes(self) -> &'a [u8] {
        self.bytes
    }
}

/// Validation failure for a raw battery save.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SaveError {
    Length { expected: usize, actual: usize },
    Checksum,
}

impl fmt::Display for SaveError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Length { expected, actual } => {
                write!(out, "NES save has {actual} bytes, expected {expected}")
            }
            Self::Checksum => out.write_str("NES save checksum mismatch"),
        }
    }
}

impl core::error::Error for SaveError {}

/// SHA-256 for a host manifest or integrity check. The raw `.sav` has no footer.
#[must_use]
pub fn save_checksum(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}
