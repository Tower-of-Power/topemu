// SPDX-License-Identifier: MPL-2.0
//! Immutable MSU-1 revision 2 (FXPAK profile) manifest, PCM validation,
//! board coexistence rules, and `#![no_std]` media source contract
//! (`crates/top-core/src/snes/cart.rs` §§4–8, U-1580..U-1584).

use alloc::{boxed::Box, vec::Vec};
use core::fmt;

use super::{Mapper, NecBusMap, NecChip};

/// MSU-1 FXPAK status register revision field (`$2000` bits 2:0).
pub const MSU1_REVISION: u8 = 2;
/// Constant signature read from `$2002..=$2007`.
pub const MSU1_SIGNATURE: [u8; 6] = *b"S-MSU1";
/// ASCII magic prefix of every MSU-1 stereo PCM track file.
pub const MSU1_PCM_MAGIC: [u8; 4] = *b"MSU1";
/// Fixed header length of a `.pcm` track file (`"MSU1"` + LE `u32` loop frame).
pub const MSU1_PCM_HEADER_LEN: u64 = 8;
/// Bytes per stereo PCM frame (interleaved signed 16-bit LE left and right).
pub const MSU1_BYTES_PER_FRAME: u64 = 4;
/// Native MSU-1 PCM sample rate in Hz.
pub const MSU1_SAMPLE_RATE: u32 = 44_100;
/// Maximum `.msu` data object extent (`2^32` bytes, `cart.rs` §4).
pub const MSU1_MAX_DATA_LEN: u64 = 1u64 << 32;
/// Canonical SHA-256 of an empty byte slice (audio-only `.msu` data object).
pub const MSU1_EMPTY_SHA256: [u8; 32] = [
    0xe3, 0xb0, 0xc4, 0x42, 0x98, 0xfc, 0x1c, 0x14, 0x9a, 0xfb, 0xf4, 0xc8, 0x99, 0x6f, 0xb9, 0x24,
    0x27, 0xae, 0x41, 0xe4, 0x64, 0x9b, 0x93, 0x4c, 0xa4, 0x95, 0x99, 0x1b, 0x78, 0x52, 0xb8, 0x55,
];

/// Validation error for an MSU-1 `.pcm` track header or extent (`cart.rs` §4, U-1582).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Msu1PcmError {
    /// File is shorter than the 8-byte `MSU1` header.
    TooShort { len: u64 },
    /// First four bytes are not ASCII `MSU1`.
    BadMagic([u8; 4]),
    /// Header is valid, but zero stereo frames follow it.
    EmptyAudio,
    /// Payload length after the 8-byte header is not a multiple of 4 bytes.
    UnalignedPayload { payload_bytes: u64 },
    /// Loop frame index is at or beyond `frame_count` (rejected at manifest validation).
    LoopOutOfRange { loop_frame: u32, frame_count: u64 },
}

impl fmt::Display for Msu1PcmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort { len } => {
                write!(f, "MSU-1 PCM track is shorter than 8-byte header ({len} B)")
            }
            Self::BadMagic(magic) => {
                write!(f, "MSU-1 PCM track has invalid magic {magic:02x?}")
            }
            Self::EmptyAudio => write!(f, "MSU-1 PCM track contains zero stereo frames"),
            Self::UnalignedPayload { payload_bytes } => write!(
                f,
                "MSU-1 PCM payload length ({payload_bytes} B) is not a whole number of 4-byte stereo frames"
            ),
            Self::LoopOutOfRange {
                loop_frame,
                frame_count,
            } => write!(
                f,
                "MSU-1 PCM loop frame {loop_frame} is at or beyond track frame count {frame_count}"
            ),
        }
    }
}

/// Validated metadata decoded from an MSU-1 `.pcm` track header and byte length.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Msu1PcmHeader {
    /// Loop restart frame index (`< frame_count`).
    pub loop_frame: u32,
    /// Total stereo sample frames in the track (`>= 1`).
    pub frame_count: u64,
}

impl Msu1PcmHeader {
    /// Byte offset of the loop restart frame within the `.pcm` file (`8 + 4 * loop_frame`).
    #[must_use]
    pub const fn loop_byte_offset(self) -> u64 {
        let [b0, b1, b2, b3] = self.loop_frame.to_le_bytes();
        let frame = u64::from_le_bytes([b0, b1, b2, b3, 0, 0, 0, 0]);
        MSU1_PCM_HEADER_LEN + frame * MSU1_BYTES_PER_FRAME
    }
}

/// Validate the 8-byte `MSU1` header and whole-frame extent of a `.pcm` track (`cart.rs` §4).
///
/// # Errors
/// Returns [`Msu1PcmError`] if the magic is wrong, the payload has fewer than one
/// full 4-byte stereo frame or trailing partial bytes, or `loop_frame >= frame_count`.
pub fn parse_msu1_pcm_header(header: &[u8], total_len: u64) -> Result<Msu1PcmHeader, Msu1PcmError> {
    if total_len < MSU1_PCM_HEADER_LEN {
        return Err(Msu1PcmError::TooShort { len: total_len });
    }
    let Some((&[m0, m1, m2, m3, l0, l1, l2, l3], _)) = header.split_first_chunk::<8>() else {
        return Err(Msu1PcmError::TooShort { len: total_len });
    };
    let magic = [m0, m1, m2, m3];
    if magic != MSU1_PCM_MAGIC {
        return Err(Msu1PcmError::BadMagic(magic));
    }
    let payload_bytes = total_len - MSU1_PCM_HEADER_LEN;
    if payload_bytes == 0 {
        return Err(Msu1PcmError::EmptyAudio);
    }
    if payload_bytes % MSU1_BYTES_PER_FRAME != 0 {
        return Err(Msu1PcmError::UnalignedPayload { payload_bytes });
    }
    let frame_count = payload_bytes / MSU1_BYTES_PER_FRAME;
    let loop_frame = u32::from_le_bytes([l0, l1, l2, l3]);
    if u64::from(loop_frame) >= frame_count {
        return Err(Msu1PcmError::LoopOutOfRange {
            loop_frame,
            frame_count,
        });
    }
    Ok(Msu1PcmHeader {
        loop_frame,
        frame_count,
    })
}

/// Immutable content identity of the `.msu` data object.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Msu1DataDescriptor {
    /// SHA-256 of the `.msu` byte stream (`MSU1_EMPTY_SHA256` when `len == 0`).
    pub sha256: [u8; 32],
    /// Exact length in bytes (`0..=2^32`).
    pub len: u64,
}

impl Msu1DataDescriptor {
    /// Audio-only empty data stream descriptor (`len == 0`).
    pub const EMPTY: Self = Self {
        sha256: MSU1_EMPTY_SHA256,
        len: 0,
    };
}

/// Immutable content identity and loop geometry of one bound `.pcm` track.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Msu1TrackDescriptor {
    /// Unsigned 16-bit track selector number.
    pub track: u16,
    /// SHA-256 of the complete `.pcm` file (including its 8-byte `MSU1` header).
    pub sha256: [u8; 32],
    /// Number of 44,100 Hz stereo frames (`>= 1`).
    pub frame_count: u64,
    /// Validated loop restart frame index (`< frame_count`).
    pub loop_frame: u32,
}

impl Msu1TrackDescriptor {
    /// Total `.pcm` byte length (`8 + 4 * frame_count`).
    #[must_use]
    pub const fn file_bytes(self) -> u64 {
        MSU1_PCM_HEADER_LEN.saturating_add(self.frame_count.saturating_mul(MSU1_BYTES_PER_FRAME))
    }

    /// Loop byte offset within the `.pcm` file (`8 + 4 * loop_frame`).
    #[must_use]
    pub const fn loop_byte_offset(self) -> u64 {
        let [b0, b1, b2, b3] = self.loop_frame.to_le_bytes();
        let frame = u64::from_le_bytes([b0, b1, b2, b3, 0, 0, 0, 0]);
        MSU1_PCM_HEADER_LEN + frame * MSU1_BYTES_PER_FRAME
    }
}

/// Typed admission or rebinding failure for an MSU-1 pack or cartridge profile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Msu1ManifestError {
    /// `.msu` data stream exceeds the 4 GiB (`2^32` byte) addressable limit.
    DataTooLarge { len: u64 },
    /// Two bound entries declared the same 16-bit track number.
    DuplicateTrack(u16),
    /// A bound track failed header, extent, or loop validation.
    InvalidTrack { track: u16, error: Msu1PcmError },
    /// Cartridge board / coprocessor combination is unsupported or unverified (U-1584).
    UnsupportedBoardCombination,
    /// Rebound host media source does not match the machine's immutable manifest.
    ManifestMismatch,
}

impl fmt::Display for Msu1ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DataTooLarge { len } => write!(
                f,
                "MSU-1 data object length ({len} B) exceeds 4 GiB (2^32 B) limit"
            ),
            Self::DuplicateTrack(track) => {
                write!(f, "MSU-1 manifest contains duplicate track {track}")
            }
            Self::InvalidTrack { track, error } => {
                write!(f, "MSU-1 track {track} is invalid: {error}")
            }
            Self::UnsupportedBoardCombination => write!(
                f,
                "MSU-1 cannot be combined with this unverified cartridge board/coprocessor profile (U-1584)"
            ),
            Self::ManifestMismatch => write!(
                f,
                "MSU-1 media source manifest does not match the active machine identity"
            ),
        }
    }
}

/// Immutable MSU-1 pack manifest bound into SNES machine and savestate identity.
///
/// Paths, filenames, and host caches are excluded from [`Self::digest`]; only
/// the data extent/digest and sorted per-track numbers, extents, loop points,
/// and digests contribute.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Msu1Manifest {
    data: Msu1DataDescriptor,
    tracks: Box<[Msu1TrackDescriptor]>,
    digest: [u8; 32],
}

impl Msu1Manifest {
    /// Validate descriptors, sort tracks by number, and compute the canonical
    /// manifest SHA-256 using `hash`.
    ///
    /// # Errors
    /// Rejects oversized data streams, duplicate track numbers, zero-frame
    /// tracks, or loop offsets at or beyond `frame_count`.
    pub fn new_with_hasher<F>(
        data: Msu1DataDescriptor,
        mut tracks: Vec<Msu1TrackDescriptor>,
        mut hash: F,
    ) -> Result<Self, Msu1ManifestError>
    where
        F: FnMut(&[u8]) -> [u8; 32],
    {
        if data.len > MSU1_MAX_DATA_LEN {
            return Err(Msu1ManifestError::DataTooLarge { len: data.len });
        }
        tracks.sort_unstable_by_key(|entry| entry.track);
        let mut prev_track: Option<u16> = None;
        for entry in &tracks {
            if prev_track == Some(entry.track) {
                return Err(Msu1ManifestError::DuplicateTrack(entry.track));
            }
            prev_track = Some(entry.track);
            if entry.frame_count == 0 {
                return Err(Msu1ManifestError::InvalidTrack {
                    track: entry.track,
                    error: Msu1PcmError::EmptyAudio,
                });
            }
            if u64::from(entry.loop_frame) >= entry.frame_count {
                return Err(Msu1ManifestError::InvalidTrack {
                    track: entry.track,
                    error: Msu1PcmError::LoopOutOfRange {
                        loop_frame: entry.loop_frame,
                        frame_count: entry.frame_count,
                    },
                });
            }
        }
        let encoded = encode_manifest_identity(data, &tracks);
        let digest = hash(&encoded);
        Ok(Self {
            data,
            tracks: tracks.into_boxed_slice(),
            digest,
        })
    }

    /// Construct a validated manifest using SHA-256.
    ///
    /// # Errors
    /// Same validation errors as [`Self::new_with_hasher`].
    #[cfg(any(feature = "board-exceptions", feature = "identify"))]
    pub fn new(
        data: Msu1DataDescriptor,
        tracks: Vec<Msu1TrackDescriptor>,
    ) -> Result<Self, Msu1ManifestError> {
        Self::new_with_hasher(data, tracks, sha256)
    }

    /// Construct an empty manifest (zero-byte `.msu` data, zero bound tracks).
    #[cfg(any(feature = "board-exceptions", feature = "identify"))]
    #[must_use]
    pub fn empty() -> Self {
        Self::new(Msu1DataDescriptor::EMPTY, Vec::new()).unwrap_or_else(|_| Self {
            data: Msu1DataDescriptor::EMPTY,
            tracks: Box::new([]),
            digest: [0; 32],
        })
    }

    /// Immutable `.msu` data stream descriptor.
    #[must_use]
    pub const fn data(&self) -> Msu1DataDescriptor {
        self.data
    }

    /// Bound PCM tracks in ascending track-number order.
    #[must_use]
    pub fn tracks(&self) -> &[Msu1TrackDescriptor] {
        &self.tracks
    }

    /// Look up one bound track by 16-bit track number in `O(log n)`.
    #[must_use]
    pub fn track(&self, number: u16) -> Option<&Msu1TrackDescriptor> {
        self.tracks
            .binary_search_by_key(&number, |entry| entry.track)
            .ok()
            .and_then(|idx| self.tracks.get(idx))
    }

    /// Whether `number` is present and valid in this manifest.
    #[must_use]
    pub fn has_track(&self, number: u16) -> bool {
        self.track(number).is_some()
    }

    /// Canonical SHA-256 identity binding data and all tracks.
    #[must_use]
    pub const fn digest(&self) -> [u8; 32] {
        self.digest
    }

    /// Re-verify all structural invariants of this manifest.
    ///
    /// # Errors
    /// Returns [`Msu1ManifestError`] if any extent or loop invariant fails.
    pub fn validate(&self) -> Result<(), Msu1ManifestError> {
        if self.data.len > MSU1_MAX_DATA_LEN {
            return Err(Msu1ManifestError::DataTooLarge { len: self.data.len });
        }
        let mut prev: Option<u16> = None;
        for entry in &self.tracks {
            if let Some(p) = prev
                && entry.track <= p
            {
                return Err(Msu1ManifestError::DuplicateTrack(entry.track));
            }
            prev = Some(entry.track);
            if entry.frame_count == 0 {
                return Err(Msu1ManifestError::InvalidTrack {
                    track: entry.track,
                    error: Msu1PcmError::EmptyAudio,
                });
            }
            if u64::from(entry.loop_frame) >= entry.frame_count {
                return Err(Msu1ManifestError::InvalidTrack {
                    track: entry.track,
                    error: Msu1PcmError::LoopOutOfRange {
                        loop_frame: entry.loop_frame,
                        frame_count: entry.frame_count,
                    },
                });
            }
        }
        Ok(())
    }
}

fn encode_manifest_identity(data: Msu1DataDescriptor, tracks: &[Msu1TrackDescriptor]) -> Vec<u8> {
    let mut out = Vec::with_capacity(72 + tracks.len() * 46);
    out.extend_from_slice(b"TopEmu SNES MSU-1 manifest v1\0");
    out.extend_from_slice(&data.len.to_le_bytes());
    out.extend_from_slice(&data.sha256);
    let count = u32::try_from(tracks.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&count.to_le_bytes());
    for entry in tracks {
        out.extend_from_slice(&entry.track.to_le_bytes());
        out.extend_from_slice(&entry.frame_count.to_le_bytes());
        out.extend_from_slice(&entry.loop_frame.to_le_bytes());
        out.extend_from_slice(&entry.sha256);
    }
    out
}

#[cfg(any(feature = "board-exceptions", feature = "identify"))]
fn sha256(bytes: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).into()
}

/// Whether `mapper` has verified, non-conflicting address selects for FXPAK MSU-1
/// (`$2000–$2007` in banks `$00–$3F`/`$80–$BF`; `cart.rs` §7, U-1584).
#[must_use]
pub const fn msu1_compatible_mapper(mapper: Mapper) -> bool {
    matches!(
        mapper,
        Mapper::LoRom { .. }
            | Mapper::HiRom
            | Mapper::ExHiRom
            | Mapper::Sa1 { .. }
            | Mapper::SuperFx { .. }
    )
}

/// Whether a verified NEC DSP board profile can coexist with FXPAK MSU-1
/// (`cart.rs` §7, U-1584).
///
/// Known FXPAK combinations include `DSP-1`/`1A`/`1B`/`2`/`3`/`4` with verified
/// firmware and compatible selects; unverified combinations such as `ST010`/`ST011`
/// are refused before launch.
#[must_use]
pub const fn msu1_compatible_nec(chip: NecChip, bus_map: NecBusMap, mapper: Mapper) -> bool {
    matches!(
        chip,
        NecChip::Dsp1
            | NecChip::Dsp1a
            | NecChip::Dsp1b
            | NecChip::Dsp2
            | NecChip::Dsp3
            | NecChip::Dsp4
    ) && bus_map.compatible_with(chip, mapper)
}

/// Host cache-miss stall or I/O failure reported by an [`Msu1Source`].
///
/// Under the cache-miss determinism contract (`cart.rs` §5, ADR-0028 §7), a
/// host miss pauses host progress before the guest effect commits or fails
/// deterministically. It never sets guest busy bits, drops PCM, or moves a
/// guest deadline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Msu1ReadError {
    /// Host cache does not hold the `.msu` byte at `offset`; pause and retry after prefetch.
    DataCacheMiss { offset: u64 },
    /// Host cache does not hold the stereo PCM frame; pause and retry after prefetch.
    AudioCacheMiss { track: u16, frame: u64 },
    /// Deterministic unrecoverable host I/O error reading `.msu` data.
    DataIoError { offset: u64 },
    /// Deterministic unrecoverable host I/O error reading `.pcm` track audio.
    AudioIoError { track: u16, frame: u64 },
}

impl Msu1ReadError {
    /// Whether this error is a transient host cache miss that can resume once warmed.
    #[must_use]
    pub const fn is_cache_miss(self) -> bool {
        matches!(
            self,
            Self::DataCacheMiss { .. } | Self::AudioCacheMiss { .. }
        )
    }
}

impl fmt::Display for Msu1ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DataCacheMiss { offset } => {
                write!(
                    f,
                    "MSU-1 host cache miss for data byte at offset {offset:#x}"
                )
            }
            Self::AudioCacheMiss { track, frame } => write!(
                f,
                "MSU-1 host cache miss for track {track} PCM frame {frame}"
            ),
            Self::DataIoError { offset } => {
                write!(
                    f,
                    "MSU-1 host I/O error reading data byte at offset {offset:#x}"
                )
            }
            Self::AudioIoError { track, frame } => {
                write!(
                    f,
                    "MSU-1 host I/O error reading track {track} PCM frame {frame}"
                )
            }
        }
    }
}

/// Immutable host-supplied media provider for an attached MSU-1 device.
///
/// All implementations must return exact bytes/frames matching [`Self::manifest`].
/// Cache misses pause host progress via [`Msu1ReadError::DataCacheMiss`] or
/// [`Msu1ReadError::AudioCacheMiss`] without mutating guest state.
pub trait Msu1Source: Send + Sync {
    /// Immutable verified manifest bound to machine and savestate identity.
    fn manifest(&self) -> &Msu1Manifest;

    /// Read one byte from the `.msu` data stream at `offset < manifest().data().len`.
    ///
    /// # Errors
    /// Returns [`Msu1ReadError::DataCacheMiss`] when the host must prefetch before
    /// the guest transaction retires, or [`Msu1ReadError::DataIoError`] on I/O failure.
    fn read_data_byte(&self, offset: u64) -> Result<u8, Msu1ReadError>;

    /// Read one signed 16-bit stereo PCM frame `[left, right]` from `track` at
    /// `frame < track_desc.frame_count`.
    ///
    /// # Errors
    /// Returns [`Msu1ReadError::AudioCacheMiss`] when the host must prefetch before
    /// the 44,100 Hz sample edge retires, or [`Msu1ReadError::AudioIoError`] on I/O failure.
    fn read_pcm_frame(&self, track: u16, frame: u64) -> Result<[i16; 2], Msu1ReadError>;
}

type TrackFrames = (u16, Box<[[i16; 2]]>);

/// Resident in-memory [`Msu1Source`] holding validated data and decoded PCM frames.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResidentMsu1Source {
    manifest: Msu1Manifest,
    data: Box<[u8]>,
    tracks: Box<[TrackFrames]>,
}

impl ResidentMsu1Source {
    /// Validate raw `.msu` data and raw `.pcm` track buffers (each starting with
    /// the 8-byte `MSU1` header), build the immutable manifest using `hash`, and
    /// decode PCM into resident stereo frames.
    ///
    /// # Errors
    /// Rejects oversized data, duplicate track numbers, or any malformed `.pcm` header/extent.
    ///
    /// # Panics
    /// Never panics by construction: `chunks_exact(4)` yields slices of length 4 before indexing `0..=3`.
    pub fn from_raw_with_hasher<F>(
        data: Box<[u8]>,
        pcm_tracks: Vec<(u16, Box<[u8]>)>,
        mut hash: F,
    ) -> Result<Self, Msu1ManifestError>
    where
        F: FnMut(&[u8]) -> [u8; 32],
    {
        let data_len = u64::try_from(data.len()).unwrap_or(u64::MAX);
        if data_len > MSU1_MAX_DATA_LEN {
            return Err(Msu1ManifestError::DataTooLarge { len: data_len });
        }
        let data_desc = if data.is_empty() {
            Msu1DataDescriptor::EMPTY
        } else {
            Msu1DataDescriptor {
                sha256: hash(&data),
                len: data_len,
            }
        };

        let mut descriptors = Vec::with_capacity(pcm_tracks.len());
        let mut decoded_tracks: Vec<(u16, Box<[[i16; 2]]>)> = Vec::with_capacity(pcm_tracks.len());

        for (track_num, raw_pcm) in pcm_tracks {
            let total_len = u64::try_from(raw_pcm.len()).unwrap_or(u64::MAX);
            let header = parse_msu1_pcm_header(&raw_pcm, total_len).map_err(|error| {
                Msu1ManifestError::InvalidTrack {
                    track: track_num,
                    error,
                }
            })?;
            let pcm_sha256 = hash(&raw_pcm);
            let payload = raw_pcm.get(8..).unwrap_or(&[]);
            let frame_count_usize = usize::try_from(header.frame_count).unwrap_or(0);
            let mut frames = Vec::with_capacity(frame_count_usize);
            for chunk in payload.chunks_exact(4) {
                let left = i16::from_le_bytes([chunk[0], chunk[1]]);
                let right = i16::from_le_bytes([chunk[2], chunk[3]]);
                frames.push([left, right]);
            }
            descriptors.push(Msu1TrackDescriptor {
                track: track_num,
                sha256: pcm_sha256,
                frame_count: header.frame_count,
                loop_frame: header.loop_frame,
            });
            decoded_tracks.push((track_num, frames.into_boxed_slice()));
        }

        let manifest = Msu1Manifest::new_with_hasher(data_desc, descriptors, hash)?;
        decoded_tracks.sort_unstable_by_key(|(num, _)| *num);
        Ok(Self {
            manifest,
            data,
            tracks: decoded_tracks.into_boxed_slice(),
        })
    }

    /// Validate raw `.msu` and `.pcm` buffers using SHA-256 and construct a
    /// resident [`Msu1Source`].
    ///
    /// # Errors
    /// Same validation errors as [`Self::from_raw_with_hasher`].
    #[cfg(any(feature = "board-exceptions", feature = "identify"))]
    pub fn from_raw(
        data: Box<[u8]>,
        pcm_tracks: Vec<(u16, Box<[u8]>)>,
    ) -> Result<Self, Msu1ManifestError> {
        Self::from_raw_with_hasher(data, pcm_tracks, sha256)
    }

    /// Resident `.msu` data bytes.
    #[must_use]
    pub fn data_bytes(&self) -> &[u8] {
        &self.data
    }
}

impl Msu1Source for ResidentMsu1Source {
    fn manifest(&self) -> &Msu1Manifest {
        &self.manifest
    }

    fn read_data_byte(&self, offset: u64) -> Result<u8, Msu1ReadError> {
        let idx = usize::try_from(offset).map_err(|_| Msu1ReadError::DataIoError { offset })?;
        self.data
            .get(idx)
            .copied()
            .ok_or(Msu1ReadError::DataIoError { offset })
    }

    fn read_pcm_frame(&self, track: u16, frame: u64) -> Result<[i16; 2], Msu1ReadError> {
        let pos = self
            .tracks
            .binary_search_by_key(&track, |(num, _)| *num)
            .map_err(|_| Msu1ReadError::AudioIoError { track, frame })?;
        let idx =
            usize::try_from(frame).map_err(|_| Msu1ReadError::AudioIoError { track, frame })?;
        self.tracks
            .get(pos)
            .and_then(|(_, frames)| frames.get(idx).copied())
            .ok_or(Msu1ReadError::AudioIoError { track, frame })
    }
}
