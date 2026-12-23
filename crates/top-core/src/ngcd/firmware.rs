// SPDX-License-Identifier: MPL-2.0
use alloc::boxed::Box;
use sha2::{Digest, Sha256};

use top_ngcd::profile::{SYSTEM_ROM_LEN, ZOOM_ROM_LEN};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirmwareIdentity {
    pub system_sha256: [u8; 32],
    pub zoom_sha256: [u8; 32],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirmwareSize {
    System { observed: usize },
    Zoom { observed: usize },
}

/// Guest-ordered bytes from the host catalogue. The core accepts normalized
/// inputs and computes their canonical identity without doing host I/O.
#[derive(Clone)]
pub struct Firmware {
    pub(super) system: Box<[u8]>,
    pub(super) zoom: Box<[u8]>,
    pub(super) identity: FirmwareIdentity,
}

impl Firmware {
    /// # Errors
    /// Rejects either role if it has the wrong length.
    pub fn from_normalized(system: Box<[u8]>, zoom: Box<[u8]>) -> Result<Self, FirmwareSize> {
        if system.len() != SYSTEM_ROM_LEN {
            return Err(FirmwareSize::System {
                observed: system.len(),
            });
        }
        if zoom.len() != ZOOM_ROM_LEN {
            return Err(FirmwareSize::Zoom {
                observed: zoom.len(),
            });
        }
        let identity = FirmwareIdentity {
            system_sha256: Sha256::digest(&system).into(),
            zoom_sha256: Sha256::digest(&zoom).into(),
        };
        Ok(Self {
            system,
            zoom,
            identity,
        })
    }

    #[must_use]
    pub const fn identity(&self) -> FirmwareIdentity {
        self.identity
    }
}
