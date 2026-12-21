// SPDX-License-Identifier: MPL-2.0
//! Container normalization and base-bound save envelopes. See S-NES-FDS §6.

use alloc::{boxed::Box, vec::Vec};
use core::{fmt, ops::Range};

#[cfg(any(feature = "identify", feature = "board-exceptions"))]
use sha2::{Digest, Sha256};
#[cfg(any(feature = "identify", feature = "board-exceptions"))]
use top_state::MemId;
use top_state::{MemBlock, xxh64};

use super::super::container::DiskKind;
#[cfg(any(feature = "identify", feature = "board-exceptions"))]
use super::{
    super::container::{self, Container, OtherMedia},
    crc_byte,
};

/// Exact length of firmware in the `fds-bios` slot.
pub const FDS_BIOS_LEN: usize = 0x2000;
/// Verified SHA-256 digest of the retail `RP2C33A-01A` (`HVC-023`) FDS BIOS ROM.
pub const FDS_BIOS_SHA256: [u8; 32] = [
    0x99, 0xc1, 0x84, 0x90, 0xed, 0x90, 0x02, 0xd9, 0xc6, 0xd9, 0x99, 0xb9, 0xd8, 0xd1, 0x5b, 0xe5,
    0xc0, 0x51, 0xbd, 0xfa, 0x7c, 0xc7, 0xe7, 0x33, 0x18, 0x05, 0x3c, 0x9a, 0x99, 0x4b, 0x01, 0x78,
];
#[cfg(any(feature = "identify", feature = "board-exceptions"))]
pub(super) const BIOS_SHA256: [u8; 32] = FDS_BIOS_SHA256;
#[cfg(any(feature = "identify", feature = "board-exceptions"))]
const START: u8 = 0x80;
#[cfg(any(feature = "identify", feature = "board-exceptions"))]
const LEAD_IN: usize = 3537;
#[cfg(any(feature = "identify", feature = "board-exceptions"))]
const GAP: usize = 122;
const DELTA_MAGIC: &[u8; 5] = b"FDSD\x01";

/// Failure to preflight FDS firmware, disk geometry or a sidecar.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FdsLoadError {
    MissingBios,
    BiosSize,
    UnverifiedBios,
    InvalidDisk,
    InvalidDelta,
}

impl fmt::Display for FdsLoadError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::MissingBios => "FDS requires firmware in the fds-bios slot (8192 bytes)",
            Self::BiosSize => "FDS firmware in the fds-bios slot must be 8192 bytes",
            Self::UnverifiedBios => "FDS firmware in the fds-bios slot has an unverified SHA-256",
            Self::InvalidDisk => "invalid FDS disk container, side, or block",
            Self::InvalidDelta => "invalid FDS delta or mismatched base disk",
        })
    }
}

impl core::error::Error for FdsLoadError {}

pub(super) struct VerifiedBios {
    bytes: Box<[u8; FDS_BIOS_LEN]>,
    digest: [u8; 32],
}

impl VerifiedBios {
    #[cfg(any(feature = "identify", feature = "board-exceptions"))]
    pub(super) fn verify(bios: Option<&[u8]>, expected: [u8; 32]) -> Result<Self, FdsLoadError> {
        let bytes: &[u8; FDS_BIOS_LEN] = bios
            .ok_or(FdsLoadError::MissingBios)?
            .try_into()
            .map_err(|_| FdsLoadError::BiosSize)?;
        let digest: [u8; 32] = Sha256::digest(bytes).into();
        if digest != expected {
            return Err(FdsLoadError::UnverifiedBios);
        }
        Ok(Self {
            bytes: Box::new(*bytes),
            digest,
        })
    }

    pub(super) fn bytes(&self) -> &[u8; FDS_BIOS_LEN] {
        &self.bytes
    }

    pub(super) const fn digest(&self) -> &[u8; 32] {
        &self.digest
    }
}

pub(super) struct Disk {
    pub(super) block: MemBlock,
    pub(super) write_protected: bool,
    kind: DiskKind,
    ends: Box<[u32]>,
    side_hashes: Box<[[u8; 32]]>,
    image_hash: [u8; 32],
    pub(super) image_len: u64,
}

impl Disk {
    #[cfg(any(feature = "identify", feature = "board-exceptions"))]
    pub(super) fn load(
        image: &[u8],
        patch: Option<&[u8]>,
        write_protected: bool,
    ) -> Result<Self, FdsLoadError> {
        let Container::Other(OtherMedia::Disk { kind, sides }) =
            container::parse(image).map_err(|_| FdsLoadError::InvalidDisk)?
        else {
            return Err(FdsLoadError::InvalidDisk);
        };
        if sides > usize::from(u8::MAX) + 1 {
            return Err(FdsLoadError::InvalidDisk);
        }
        let (payload, qd, stride) = match kind {
            DiskKind::FwNesHeadered => (&image[16..], false, 65_500),
            DiskKind::FwNesHeaderless => (image, false, 65_500),
            DiskKind::Qd => (image, true, 65_536),
        };
        let mut timed = Vec::with_capacity(payload.len());
        let mut ends = Vec::with_capacity(sides);
        let mut side_hashes = Vec::with_capacity(sides);
        for raw in payload.chunks_exact(stride) {
            let start = timed.len();
            normalize(raw, qd, &mut timed)?;
            side_hashes.push(Sha256::digest(&timed[start..]).into());
            ends.push(u32::try_from(timed.len()).map_err(|_| FdsLoadError::InvalidDisk)?);
        }
        let mut disk = Self {
            block: media_block(timed.into_boxed_slice()),
            write_protected,
            kind,
            ends: ends.into_boxed_slice(),
            side_hashes: side_hashes.into_boxed_slice(),
            image_hash: Sha256::digest(image).into(),
            image_len: image.len() as u64,
        };
        if let Some(patch) = patch {
            disk.import_delta(patch)?;
        }
        Ok(disk)
    }

    pub(super) fn side_count(&self) -> u32 {
        u32::try_from(self.ends.len()).unwrap_or(0)
    }

    pub(super) fn side(&self, index: u8) -> Option<Range<u32>> {
        let index = usize::from(index);
        let end = *self.ends.get(index)?;
        let start = index
            .checked_sub(1)
            .and_then(|previous| self.ends.get(previous))
            .copied()
            .unwrap_or(0);
        Some(start..end)
    }

    pub(super) const fn image_hash(&self) -> [u8; 32] {
        self.image_hash
    }

    const fn kind_byte(&self) -> u8 {
        match self.kind {
            DiskKind::FwNesHeadered => 1,
            DiskKind::FwNesHeaderless => 2,
            DiskKind::Qd => 3,
        }
    }

    pub(super) fn identity(&self, bios: &[u8; 32]) -> Box<[u8]> {
        let mut identity = Vec::from(&b"FDS/RP2C33/drive-v1"[..]);
        identity.extend_from_slice(&[self.kind_byte(), u8::from(self.write_protected)]);
        identity.extend_from_slice(bios);
        identity.extend_from_slice(self.side_hashes.as_flattened());
        identity.into_boxed_slice()
    }

    fn delta_header(&self) -> [u8; 38] {
        let mut header = [0; 38];
        header[..5].copy_from_slice(DELTA_MAGIC);
        header[5] = self.kind_byte();
        header[6..].copy_from_slice(&self.image_hash);
        header
    }

    pub(super) fn export_delta(&self) -> Option<Vec<u8>> {
        let patch = self.block.export_media_patch()?;
        // The positional codec pads its bitmap and XOR cells with zeroes.
        // The sidecar omits the zero suffix and recovers its length from the base.
        let len = patch
            .iter()
            .rposition(|&byte| byte != 0)
            .map_or(0, |last| last + 1);
        let patch = &patch[..len];
        let mut bytes = Vec::from(self.delta_header());
        bytes.extend_from_slice(&xxh64(0, patch).to_be_bytes());
        bytes.extend_from_slice(patch);
        Some(bytes)
    }

    #[cfg(any(feature = "identify", feature = "board-exceptions"))]
    fn import_delta(&mut self, bytes: &[u8]) -> Result<(), FdsLoadError> {
        let patch = bytes
            .strip_prefix(self.delta_header().as_slice())
            .ok_or(FdsLoadError::InvalidDelta)?;
        let (digest, patch) = patch
            .split_first_chunk::<8>()
            .ok_or(FdsLoadError::InvalidDelta)?;
        if u64::from_be_bytes(*digest) != xxh64(0, patch) || patch.last() == Some(&0) {
            return Err(FdsLoadError::InvalidDelta);
        }
        let mut padded = self
            .block
            .export_media_patch()
            .ok_or(FdsLoadError::InvalidDelta)?;
        padded.fill(0);
        padded
            .get_mut(..patch.len())
            .ok_or(FdsLoadError::InvalidDelta)?
            .copy_from_slice(patch);
        self.block
            .import_media_patch(&padded)
            .map_err(|_| FdsLoadError::InvalidDelta)
    }
}

#[cfg(any(feature = "identify", feature = "board-exceptions"))]
fn media_block(bytes: Box<[u8]>) -> MemBlock {
    MemBlock::media_backed(
        MemId {
            path: [3, 0, 0, 0],
            key: 4,
        },
        bytes,
    )
}

#[cfg(any(feature = "identify", feature = "board-exceptions"))]
fn normalize(raw: &[u8], qd: bool, out: &mut Vec<u8>) -> Result<(), FdsLoadError> {
    let invalid = FdsLoadError::InvalidDisk;
    let start = out.len();
    out.resize(start + LEAD_IN, 0);
    if !raw.starts_with(b"\x01*NINTENDO-HVC*") {
        return Err(invalid);
    }
    let raw = append_block(raw, 1, 56, qd, out)?;
    let count = *raw.get(1).ok_or(invalid)?;
    let mut raw = append_block(raw, 2, 2, qd, out)?;
    for _ in 0..count {
        raw = append_file(raw, qd, out)?;
    }
    // Additional complete header/data pairs may follow the declared file count.
    // Preserve unrecognized trailing data as a single raw byte stream.
    while raw.first() == Some(&3) {
        raw = append_file(raw, qd, out)?;
    }
    if raw.iter().any(|&byte| byte != 0) {
        out.push(START);
        out.extend_from_slice(raw);
    }
    out.resize(out.len().max(start + if qd { 65_536 } else { 65_500 }), 0);
    Ok(())
}

#[cfg(any(feature = "identify", feature = "board-exceptions"))]
fn append_file<'a>(raw: &'a [u8], qd: bool, out: &mut Vec<u8>) -> Result<&'a [u8], FdsLoadError> {
    let size = raw.get(13..15).ok_or(FdsLoadError::InvalidDisk)?;
    let size = u16::from_le_bytes([size[0], size[1]]);
    let raw = append_block(raw, 3, 16, qd, out)?;
    append_block(raw, 4, 1 + usize::from(size), qd, out)
}

#[cfg(any(feature = "identify", feature = "board-exceptions"))]
fn append_block<'a>(
    raw: &'a [u8],
    kind: u8,
    len: usize,
    qd: bool,
    out: &mut Vec<u8>,
) -> Result<&'a [u8], FdsLoadError> {
    let (block, tail) = raw.split_at_checked(len).ok_or(FdsLoadError::InvalidDisk)?;
    if block.first() != Some(&kind) {
        return Err(FdsLoadError::InvalidDisk);
    }
    out.push(START);
    out.extend_from_slice(block);
    let tail = if qd {
        let (crc, tail) = tail.split_at_checked(2).ok_or(FdsLoadError::InvalidDisk)?;
        out.extend_from_slice(crc);
        tail
    } else {
        let crc = block.iter().copied().fold(crc_byte(0, START), crc_byte);
        out.extend_from_slice(&crc.to_le_bytes());
        tail
    };
    out.resize(out.len() + GAP, 0);
    Ok(tail)
}
