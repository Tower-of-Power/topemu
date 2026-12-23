// SPDX-License-Identifier: MPL-2.0
//! Boot ROM of the unit: the 128 KiB image, its regional slot, its model class
//! and the identity bound to it. The boot contract, the identity rule and the
//! references are in `crates/top-core/src/mcd/bios.rs`, with the machine
//! configurations; the host catalog is `crates/top-content/src/firmware.rs`.
use alloc::{boxed::Box, sync::Arc};
use sha2::{Digest, Sha256};

/// Expected byte length of an unmodified 128 KiB Mega CD / Sega CD boot ROM.
pub const CD_BIOS_LEN: usize = 131_072;

/// Regional Mega CD / Sega CD hardware slot corresponding to the MD board straps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum CdRegion {
    Japan = 0,
    Usa = 1,
    Europe = 2,
}

impl CdRegion {
    /// Regional persistence key; shared by every boot mode and content image.
    #[must_use]
    pub const fn bram_filename(self) -> &'static str {
        match self {
            Self::Japan => "mega-cd-japan.brm",
            Self::Usa => "mega-cd-usa.brm",
            Self::Europe => "mega-cd-europe.brm",
        }
    }
}

/// Hardware class profile for the attached Mega CD unit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum CdModel {
    #[default]
    Model1 = 0,
    Model2 = 1,
}

/// Physical board fitted to the Mega CD attachment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CdBoard {
    #[default]
    MegaCd,
    SegaPac,
}

/// Catalog provenance of a supplied CD BIOS image.
/// Unknown-hash, size-valid images stay explicit candidates rather than
/// verified regional/model certifications.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum CdBiosStatus {
    #[default]
    Candidate = 0,
    Verified = 1,
}

/// Identity bound to a user-supplied 128 KiB Mega CD boot ROM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CdBiosIdentity {
    pub region: CdRegion,
    pub model: CdModel,
    pub status: CdBiosStatus,
    pub sha256: [u8; 32],
}

impl CdBiosIdentity {
    // M1d: provenance and BIOS class are metadata. Bind the actual board
    // profile (currently always Model 1), region slot and immutable image.
    pub fn identity_bytes(self) -> [u8; 34] {
        let mut out = [0; 34];
        out[0] = self.region as u8;
        out[1] = CdModel::Model1 as u8;
        out[2..].copy_from_slice(&self.sha256);
        out
    }
}

/// Why a CD BIOS image or its declared identity was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CdBiosError {
    InvalidLength {
        actual: usize,
        expected: usize,
    },
    HashMismatch {
        expected: [u8; 32],
        actual: [u8; 32],
    },
}

/// Validated, immutable 128 KiB Mega CD boot ROM plus its bound identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CdBios {
    bytes: Arc<[u8]>,
    identity: CdBiosIdentity,
}

impl CdBios {
    /// Validate an unmodified 128 KiB CD BIOS image and compute its SHA-256 identity.
    ///
    /// # Errors
    /// Rejects any image whose length is not [`CD_BIOS_LEN`] (131,072 bytes).
    pub fn new(
        bytes: Box<[u8]>,
        region: CdRegion,
        model: CdModel,
        status: CdBiosStatus,
    ) -> Result<Self, CdBiosError> {
        if bytes.len() != CD_BIOS_LEN {
            return Err(CdBiosError::InvalidLength {
                actual: bytes.len(),
                expected: CD_BIOS_LEN,
            });
        }
        let sha256: [u8; 32] = Sha256::digest(&bytes).into();
        Ok(Self {
            bytes: Arc::from(bytes),
            identity: CdBiosIdentity {
                region,
                model,
                status,
                sha256,
            },
        })
    }

    /// Validate a 128 KiB CD BIOS image against an explicit declared identity.
    ///
    /// # Errors
    /// Rejects a wrong byte length or a SHA-256 digest mismatch.
    pub fn with_identity(bytes: Box<[u8]>, identity: CdBiosIdentity) -> Result<Self, CdBiosError> {
        if bytes.len() != CD_BIOS_LEN {
            return Err(CdBiosError::InvalidLength {
                actual: bytes.len(),
                expected: CD_BIOS_LEN,
            });
        }
        let actual: [u8; 32] = Sha256::digest(&bytes).into();
        if actual != identity.sha256 {
            return Err(CdBiosError::HashMismatch {
                expected: identity.sha256,
                actual,
            });
        }
        Ok(Self {
            bytes: Arc::from(bytes),
            identity,
        })
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    #[must_use]
    pub fn shared_bytes(&self) -> Arc<[u8]> {
        Arc::clone(&self.bytes)
    }

    #[must_use]
    pub const fn identity(&self) -> CdBiosIdentity {
        self.identity
    }

    /// Read a big-endian 16-bit word from the 128 KiB boot ROM aperture.
    #[must_use]
    pub fn word(&self, address: u32) -> u16 {
        let offset = (address as usize & (CD_BIOS_LEN - 1)) & !1;
        u16::from_be_bytes([self.bytes[offset], self.bytes[offset + 1]])
    }
}
