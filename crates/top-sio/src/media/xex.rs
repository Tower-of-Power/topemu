// SPDX-License-Identifier: MPL-2.0
//! Atari 8-bit executable parsing and the versioned D1 boot disk recipe.
//!
//! The parser keeps the payloads in file order. The disk builder serializes
//! those payloads as ordered records; the guest loader owns the live RUNAD and
//! INITAD vectors, including changes made by INIT code.
//!
//! # Address limits
//!
//! Recipe 1 allows destinations in $0800–$BFFF and the four vector bytes
//! $02E0–$02E3. Low OS workspace, the loader and its buffer ($0600–$07FF),
//! and ROM/I/O at $C000 and above are excluded. Check the actual copied bytes
//! of a short segment. Launch must also provide writable RAM at the selected
//! destinations, including disabling BASIC if it would cover a destination.
//! These are loader limits, independent of which XEX byte streams parse.
//!
//! # References
//!
//! - [Parent module](super), XEX rules 28–31 and references 5 and 11.
//! - ADR-0039 §§4, 6 and 8, virtual disk, identity and guest trace requirements.
//! - U-3346, launch state.

use alloc::{vec, vec::Vec};

use sha2::{Digest, Sha256};

use super::{DiskImage, MediaError, parse_atr};

pub const RUNAD: u16 = 0x02e0;
pub const INITAD: u16 = 0x02e2;

pub const LOADER_RECIPE: &str = "a8-xex-atr";
pub const LOADER_VERSION: u16 = 1;

const SECTOR_SIZE: usize = 128;
const BOOT_BYTES: usize = 3 * SECTOR_SIZE;
const DISK_SECTORS: u16 = 720;
const ATR_HEADER: usize = 16;
const ATR_PARAGRAPHS: u16 = DISK_SECTORS * 8;
const BOOT: [u8; BOOT_BYTES] = include!("../../../../firmware/a8-xex-loader/boot_bytes.rs");

/// One contiguous load operation. Overlapping segments stay independent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct XexSegment<'a> {
    pub start: u16,
    pub data: &'a [u8],
}

/// A parsed executable borrowing its original data.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XexProgram<'a> {
    source: &'a [u8],
    segments: Vec<XexSegment<'a>>,
}

impl<'a> XexProgram<'a> {
    #[must_use]
    pub fn segments(&self) -> &[XexSegment<'a>] {
        &self.segments
    }

    /// Builds a read-only D1 disk using recipe 1.
    ///
    /// # Errors
    /// Returns [`MediaError::XexAddressLimit`] for excluded destinations or
    /// [`MediaError::TooLarge`] when the stream exceeds the disk capacity.
    pub fn build_disk(&self) -> Result<XexDisk, MediaError> {
        let disk_len = ATR_HEADER + usize::from(DISK_SECTORS) * SECTOR_SIZE;
        let mut bytes = vec![0; ATR_HEADER];
        bytes[..2].copy_from_slice(&[0x96, 0x02]);
        bytes[2..4].copy_from_slice(&ATR_PARAGRAPHS.to_le_bytes());
        bytes[4] = 128;
        bytes[15] = 1;
        bytes.extend_from_slice(&BOOT);

        for (index, segment) in self.segments.iter().enumerate() {
            let end = usize::from(segment.start) + segment.data.len() - 1;
            let end = u16::try_from(end).map_err(|_| MediaError::TooLarge)?;
            if !(segment.start >= 0x0800 && end <= 0xbfff
                || segment.start >= RUNAD && end <= INITAD + 1)
            {
                return Err(MediaError::XexAddressLimit {
                    start: segment.start,
                    end,
                });
            }
            if bytes.len() + 5 + segment.data.len() > disk_len {
                return Err(MediaError::TooLarge);
            }
            bytes.extend_from_slice(&segment.start.to_le_bytes());
            bytes.extend_from_slice(&end.to_le_bytes());
            bytes.push(u8::from(index + 1 == self.segments.len()));
            bytes.extend_from_slice(segment.data);
        }
        bytes.resize(disk_len, 0);

        let identity = XexIdentity {
            source_sha256: Sha256::digest(self.source).into(),
            disk_sha256: Sha256::digest(&bytes).into(),
            loader_sha256: Sha256::digest(BOOT).into(),
            recipe: LOADER_RECIPE,
            version: LOADER_VERSION,
        };
        Ok(XexDisk { bytes, identity })
    }
}

/// SHA-256 inputs for machine identity, plus the disk recipe and version.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct XexIdentity {
    pub source_sha256: [u8; 32],
    pub disk_sha256: [u8; 32],
    pub loader_sha256: [u8; 32],
    pub recipe: &'static str,
    pub version: u16,
}

/// A generated ATR and its identity. Mount the disk write-protected on D1.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XexDisk {
    bytes: Vec<u8>,
    identity: XexIdentity,
}

impl XexDisk {
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    #[must_use]
    pub fn identity(&self) -> XexIdentity {
        self.identity
    }

    /// Returns the image for a drive to mount on D1 with write protection.
    ///
    /// # Errors
    /// Returns a typed ATR parsing error if the generated envelope is invalid.
    pub fn image(&self) -> Result<DiskImage, MediaError> {
        parse_atr(&self.bytes)
    }
}

/// Parses bytes already identified as XEX, following media rules 28 and 29.
///
/// # Errors
/// Returns [`MediaError::NotAtariExecutable`] for a rejected executable
/// signature, or [`MediaError::NoSegments`] if no payload bytes can load.
pub fn parse_xex(source: &[u8]) -> Result<XexProgram<'_>, MediaError> {
    if source.starts_with(&[0xfa, 0xff])
        || source.starts_with(&[0xfe, 0xff])
        || (source.len() > 28
            && source.starts_with(b"MZ")
            && u16::from_le_bytes([source[2], source[3]]) <= 512)
    {
        return Err(MediaError::NotAtariExecutable);
    }

    let mut remaining = source;
    let mut segments = Vec::new();
    while let Some(header) = remaining.first_chunk::<2>() {
        let start = u16::from_le_bytes(*header);
        remaining = &remaining[2..];
        if start == 0xffff {
            continue;
        }
        let Some(end) = remaining
            .first_chunk::<2>()
            .copied()
            .map(u16::from_le_bytes)
        else {
            break;
        };
        remaining = &remaining[2..];
        if end < start || remaining.is_empty() {
            break;
        }
        let len = (usize::from(end - start) + 1).min(remaining.len());
        let (data, tail) = remaining.split_at(len);
        segments.push(XexSegment { start, data });
        remaining = tail;
    }
    if segments.is_empty() {
        return Err(MediaError::NoSegments);
    }
    Ok(XexProgram { source, segments })
}

#[cfg(test)]
mod tests {
    use alloc::format;

    use super::*;

    fn records(disk: &XexDisk) -> &[u8] {
        &disk.bytes()[ATR_HEADER + BOOT_BYTES..]
    }

    #[test]
    fn segments_stay_in_file_order_and_can_overlap() {
        let bytes = [
            0xff, 0xff, 0x02, 0x20, 0x03, 0x20, 0xaa, 0xbb, 0xff, 0xff, 0xff, 0xff, 0x00, 0x20,
            0x02, 0x20, 0xcc, 0xdd, 0xee, 0x02, 0x20, 0x02, 0x20, 0x42,
        ];
        let program = parse_xex(&bytes).unwrap();
        assert_eq!(
            program.segments(),
            &[
                XexSegment {
                    start: 0x2002,
                    data: &[0xaa, 0xbb]
                },
                XexSegment {
                    start: 0x2000,
                    data: &[0xcc, 0xdd, 0xee]
                },
                XexSegment {
                    start: 0x2002,
                    data: &[0x42]
                },
            ]
        );
    }

    #[test]
    fn init_vector_write_stays_between_segments_and_run_is_left_to_guest() {
        let bytes = [
            0x00, 0x20, 0x00, 0x20, 0x60, // First address is the default RUN.
            0xe2, 0x02, 0xe3, 0x02, 0x00, 0x20, // INIT to the RTS just loaded.
            0x00, 0x20, 0x00, 0x20, 0xea, // Replace RTS after INIT returns.
        ];
        let disk = parse_xex(&bytes).unwrap().build_disk().unwrap();
        assert_eq!(
            &records(&disk)[..17],
            &[
                0x00, 0x20, 0x00, 0x20, 0, 0x60, 0xe2, 0x02, 0xe3, 0x02, 0, 0x00, 0x20, 0x00, 0x20,
                0x00, 0x20, // Final marker and payload checked below.
            ]
        );
        assert_eq!(&records(&disk)[17..19], &[1, 0xea]);

        let with_run = [bytes.as_slice(), &[0xe0, 0x02, 0xe1, 0x02, 0x34, 0x12]].concat();
        let disk = parse_xex(&with_run).unwrap().build_disk().unwrap();
        assert_eq!(records(&disk)[17], 0);
        assert_eq!(
            &records(&disk)[19..26],
            &[0xe0, 0x02, 0xe1, 0x02, 1, 0x34, 0x12]
        );
    }

    #[test]
    fn short_final_segment_uses_its_actual_inclusive_end() {
        let bytes = [0xff, 0xbf, 0x01, 0xc0, 0x60];
        let disk = parse_xex(&bytes).unwrap().build_disk().unwrap();
        assert_eq!(&records(&disk)[..6], &[0xff, 0xbf, 0xff, 0xbf, 1, 0x60]);
    }

    #[test]
    fn invalid_headers_stop_parsing_and_foreign_formats_are_rejected() {
        for tail in [&[0xff, 0xff, 0x01][..], &[0x00, 0x21, 0xff, 0x20, 0xaa]] {
            let bytes = [&[0x00, 0x20, 0x00, 0x20, 0x60], tail].concat();
            assert_eq!(parse_xex(&bytes).unwrap().segments().len(), 1);
        }
        assert_eq!(parse_xex(&[0xff, 0xff]), Err(MediaError::NoSegments));
        for prefix in [[0xfa, 0xff], [0xfe, 0xff], *b"MZ"] {
            let mut bytes = [0; 29];
            bytes[..2].copy_from_slice(&prefix);
            assert_eq!(parse_xex(&bytes), Err(MediaError::NotAtariExecutable));
        }
    }

    #[test]
    fn address_limits_are_typed() {
        for start in [
            0x02df_u16, 0x02e4, 0x0600, 0x077f, 0x0780, 0x07ff, 0xc000, 0xd000,
        ] {
            let [lo, hi] = start.to_le_bytes();
            let bytes = [lo, hi, lo, hi, 0];
            assert_eq!(
                parse_xex(&bytes).unwrap().build_disk(),
                Err(MediaError::XexAddressLimit { start, end: start })
            );
        }
    }

    #[test]
    fn disk_and_identity_are_deterministic() {
        let mut bytes = vec![0x00, 0x20, 0x80, 0x20];
        bytes.extend(0..=128);
        let first = parse_xex(&bytes).unwrap().build_disk().unwrap();
        let second = parse_xex(&bytes).unwrap().build_disk().unwrap();
        assert_eq!(first.bytes(), second.bytes());
        assert_eq!(first.identity(), second.identity());

        let image = first.image().unwrap();
        assert_eq!(image.geometry().sectors, DISK_SECTORS);
        assert_eq!(&image.copies(1).next().unwrap().data[..4], &[0, 3, 0, 6]);
        assert_eq!(
            image.copies(5).next().unwrap().data[..6],
            [123, 124, 125, 126, 127, 128]
        );

        let loader_hash = include_str!("../../../../firmware/a8-xex-loader/sha256");
        let digest = Sha256::digest(BOOT);
        assert_eq!(format!("{digest:x}"), loader_hash.trim());
        assert_eq!(first.identity().loader_sha256, <[u8; 32]>::from(digest));

        // Marker differences affect source identity without changing disk identity.
        bytes.splice(..0, [0xff, 0xff]);
        let marked = parse_xex(&bytes).unwrap().build_disk().unwrap();
        assert_ne!(
            first.identity().source_sha256,
            marked.identity().source_sha256
        );
        assert_eq!(first.identity().disk_sha256, marked.identity().disk_sha256);
    }
}
