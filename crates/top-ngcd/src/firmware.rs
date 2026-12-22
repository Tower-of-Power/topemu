// SPDX-License-Identifier: MPL-2.0
use alloc::boxed::Box;
use sha2::{Digest, Sha256};

pub const SYSTEM_ROM_LEN: usize = 512 * 1024;
pub const ZOOM_ROM_LEN: usize = 128 * 1024;
pub const CARD_LEN: usize = 8 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Board {
    Front,
    EarlyTop,
    LateTop,
    Cdz,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Region {
    #[default]
    Japan,
    Usa,
    Europe,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Profile {
    pub board: Board,
    pub region: Region,
}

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
    system: Box<[u8]>,
    zoom: Box<[u8]>,
    identity: FirmwareIdentity,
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

    /// Guest-ordered system ROM.
    #[must_use]
    pub fn system(&self) -> &[u8] {
        &self.system
    }

    /// Guest-ordered zoom ROM.
    #[must_use]
    pub fn zoom(&self) -> &[u8] {
        &self.zoom
    }

    #[must_use]
    pub const fn identity(&self) -> FirmwareIdentity {
        self.identity
    }
}
