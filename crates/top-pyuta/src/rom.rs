// SPDX-License-Identifier: MPL-2.0
//! Immutable sockets. The content layer computes digests over the original
//! images. The 8 KiB alias exists only on the address pins.

use alloc::sync::Arc;

pub const FIRMWARE_LEN: usize = 0x4000;
pub const FIRMWARE_SHA1: [u8; 20] = [
    0xee, 0xbd, 0xc5, 0xc3, 0x7d, 0x3b, 0x53, 0x2e, 0xdd, 0x5e, 0x5c, 0xa6, 0x5e, 0xb7, 0x85, 0x26,
    0x9e, 0xbd, 0x1a, 0xc0,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MediaError {
    MissingFirmware,
    FirmwareSize(usize),
    UnknownFirmware([u8; 20]),
    UnsupportedSize(usize),
    AmbiguousBoard,
    BoardSize { expected: Geometry, actual: usize },
}

#[derive(Clone)]
pub struct Firmware(Arc<[u8; FIRMWARE_LEN]>);

impl Firmware {
    /// Resolve a system image and its SHA-1 supplied by the content layer.
    ///
    /// # Errors
    /// Distinguishes an empty socket, wrong length and unlisted digest.
    pub fn resolve(image: Option<(Arc<[u8]>, [u8; 20])>) -> Result<Self, MediaError> {
        let (bytes, digest) = image.ok_or(MediaError::MissingFirmware)?;
        let rom = bytes
            .try_into()
            .map_err(|bytes: Arc<[u8]>| MediaError::FirmwareSize(bytes.len()))?;
        if digest != FIRMWARE_SHA1 {
            return Err(MediaError::UnknownFirmware(digest));
        }
        Ok(Self(rom))
    }

    /// The original socket contents for the launch identity.
    #[must_use]
    pub fn image(&self) -> &[u8] {
        self.0.as_slice()
    }

    #[cfg(test)]
    pub(crate) fn synthetic(bytes: &[u8; FIRMWARE_LEN]) -> Self {
        Self(Arc::new(*bytes))
    }

    pub(crate) fn read(&self, offset: u16) -> u8 {
        self.0[usize::from(offset)]
    }
}

/// Stock cartridges. The base console has no bank latch or cartridge RAM.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Geometry {
    Rom8K,
    Rom16K,
    Rom32K,
}

impl Geometry {
    #[must_use]
    pub const fn bytes(self) -> usize {
        match self {
            Self::Rom8K => 0x2000,
            Self::Rom16K => 0x4000,
            Self::Rom32K => 0x8000,
        }
    }

    /// Byte offset in the original file, if the slot drives this address.
    #[must_use]
    pub const fn offset(self, address: u16) -> Option<u16> {
        match (self, address) {
            (Self::Rom8K, 0x8000..=0xbfff) => Some(address & 0x1fff),
            (Self::Rom16K, 0x8000..=0xbfff) => Some(address - 0x8000),
            (Self::Rom32K, 0x4000..=0xbfff) => Some(address - 0x4000),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub struct Cartridge {
    geometry: Geometry,
    image: Arc<[u8]>,
}

impl Cartridge {
    /// Fit a selected cartridge. An empty evidence list uses exact file
    /// length. An empty slot is represented by `None` on the board.
    ///
    /// # Errors
    /// Rejects conflicting board evidence, a file smaller or larger than
    /// its identified ROM and unsupported raw lengths. Never pads or trims.
    pub fn new(image: Arc<[u8]>, evidence: &[Geometry]) -> Result<Self, MediaError> {
        let actual = image.len();
        let geometry = if let Some(&expected) = evidence.first() {
            if evidence.iter().any(|&board| board != expected) {
                return Err(MediaError::AmbiguousBoard);
            }
            if actual != expected.bytes() {
                return Err(MediaError::BoardSize { expected, actual });
            }
            expected
        } else {
            match actual {
                0x2000 => Geometry::Rom8K,
                0x4000 => Geometry::Rom16K,
                0x8000 => Geometry::Rom32K,
                _ => return Err(MediaError::UnsupportedSize(actual)),
            }
        };
        Ok(Self { geometry, image })
    }

    #[must_use]
    pub const fn geometry(&self) -> Geometry {
        self.geometry
    }

    #[must_use]
    pub fn image(&self) -> &[u8] {
        &self.image
    }
}
