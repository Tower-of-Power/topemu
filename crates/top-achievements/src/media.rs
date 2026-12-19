// SPDX-License-Identifier: MPL-2.0
//! Cartridge and disc hashing adapters over `top-rcheevos` and `top-content`.
//!
//! - Cartridges always hash their **resolved** bytes (patched ROMs hash as the
//!   patched bytes, never the unpatched base; ADR-0005 §10.5).
//! - Discs (Sega CD, 32X CD as console 9 per `U-0084`, and Neo Geo CD) use a
//!   [`DiscCdReader`] adapter over [`top_content::ResidentDisc`], supporting
//!   CUE/BIN, cooked ISO, and CHD transparently without naming `top-core`.

use std::path::Path;

use sha2::{Digest, Sha256};
use top_content::{ImportOptions, ResidentDisc, StreamOptions, stream_disc};
use top_host_api::achievements::AchievementConsole;
use top_rcheevos::hash::{
    CdReader, TrackHandle, cd_track, hash_from_buffer, hash_from_buffer_with_path,
    hash_from_file_with_readers,
};

use crate::error::AchievementsError;

/// Standard ECMA-130 12-byte sync prefix for raw 2,352-byte data sectors.
const CD_SYNC_HEADER: [u8; 12] = [
    0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00,
];

/// Resolved content identity metadata checked by [`crate::EligibilityPolicy`]
/// before loading an achievement set (ADR-0005 §10.5).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentIdentity {
    /// Human-readable entry label (never used as a cache key or credential).
    pub label: String,
    /// SHA-256 digest of the resolved content bytes, when available.
    pub sha256: Option<[u8; 32]>,
    /// True when the entry is virtual or applies soft patches/overlays over a
    /// base image.
    pub is_virtual_or_patched: bool,
    /// True when the resolved output bytes are available for hashing.
    pub has_resolved_bytes: bool,
}

impl ContentIdentity {
    /// Builds a [`ContentIdentity`] from resolved bytes and computes their
    /// SHA-256 digest.
    #[must_use]
    pub fn from_resolved_bytes(
        label: impl Into<String>,
        bytes: &[u8],
        is_virtual_or_patched: bool,
    ) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        let digest: [u8; 32] = hasher.finalize().into();
        Self {
            label: label.into(),
            sha256: Some(digest),
            is_virtual_or_patched,
            has_resolved_bytes: !bytes.is_empty(),
        }
    }

    /// Builds a [`ContentIdentity`] from an admitted [`ResidentDisc`]'s
    /// canonical `disc-canon-v1` fingerprint.
    #[must_use]
    pub fn from_resident_disc(label: impl Into<String>, disc: &ResidentDisc) -> Self {
        Self {
            label: label.into(),
            sha256: Some(disc.fingerprint()),
            is_virtual_or_patched: false,
            has_resolved_bytes: true,
        }
    }

    /// Marks an unhashed virtual/patched entry that must refuse achievement
    /// sets per ADR-0005 §10.5.
    #[must_use]
    pub fn unhashed_virtual(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            sha256: None,
            is_virtual_or_patched: true,
            has_resolved_bytes: false,
        }
    }
}

/// Cartridge bytes ready for `RetroAchievements` hashing.
///
/// For patched/virtual entries, `bytes` must be the fully resolved output
/// bytes, never the unpatched base image.
#[derive(Clone, Copy, Debug)]
pub struct CartridgeMedia<'a> {
    /// Resolved ROM bytes to hash.
    pub bytes: &'a [u8],
    /// Optional virtual filename hint (for example `.sms`, `.gg`, `.md`).
    pub path_hint: Option<&'a str>,
    /// Whether `bytes` represents a patched or virtual library entry.
    pub is_patched: bool,
}

/// Refuses unhashed virtual/patched content entries per ADR-0005 §10.5.
///
/// # Errors
///
/// Returns [`AchievementsError::VirtualContentRefused`] if the entry is
/// virtual or patched without resolved bytes.
pub fn validate_content_for_achievements(
    identity: &ContentIdentity,
) -> Result<(), AchievementsError> {
    if identity.is_virtual_or_patched && !identity.has_resolved_bytes {
        return Err(AchievementsError::VirtualContentRefused {
            reason: format!(
                "entry '{}' is virtual or patched without resolved output bytes",
                identity.label
            ),
        });
    }
    Ok(())
}

/// Hashes resolved cartridge bytes for `console`.
///
/// # Errors
///
/// Returns [`AchievementsError::VirtualContentRefused`] if `media.bytes` is
/// empty for a patched entry, or [`AchievementsError::Hash`] if `rcheevos`
/// rejects the input.
pub fn hash_cartridge(
    console: AchievementConsole,
    media: &CartridgeMedia<'_>,
) -> Result<String, AchievementsError> {
    if media.is_patched && media.bytes.is_empty() {
        return Err(AchievementsError::VirtualContentRefused {
            reason: "patched cartridge entry supplied empty resolved bytes".to_owned(),
        });
    }
    let hash = match media.path_hint {
        Some(path) => {
            hash_from_buffer_with_path(console.console_id(), path, media.bytes, None, None)?
        }
        None => hash_from_buffer(console.console_id(), media.bytes)?,
    };
    Ok(hash)
}

#[derive(Clone, Copy)]
struct OpenTrack {
    /// Track start sector relative to `disc_origin` (track 1's `INDEX 01`).
    first_sector: u32,
    is_data: bool,
}

/// [`CdReader`] adapter backed by `top-content`'s normalized
/// [`ResidentDisc`].
///
/// Because `ResidentDisc::toc()` unifies CUE/BIN, cooked ISO, and CHD v5 into
/// one timeline (with track 1's `INDEX 01` at frame 150), this adapter shifts
/// sectors by `disc_origin = tracks[0].index_one` so `rcheevos` sees track 1's
/// first program sector at sector `0` (matching both `rc_hash_sega_cd` and
/// `rc_hash_neogeo_cd`).
pub struct DiscCdReader<'a> {
    disc: &'a ResidentDisc,
    disc_origin: u32,
    open_tracks: Vec<Option<OpenTrack>>,
}

impl<'a> DiscCdReader<'a> {
    /// Creates a new [`DiscCdReader`] borrowing an admitted [`ResidentDisc`].
    #[must_use]
    pub fn new(disc: &'a ResidentDisc) -> Self {
        let disc_origin = disc.toc().tracks().first().map_or(0, |t| t.index_one);
        Self {
            disc,
            disc_origin,
            open_tracks: Vec::new(),
        }
    }

    fn resolve_track_index(&self, selector: u32) -> Option<usize> {
        let tracks = self.disc.toc().tracks();
        if tracks.is_empty() {
            return None;
        }
        match selector {
            cd_track::FIRST_DATA => tracks.iter().position(|t| t.data),
            cd_track::LAST => tracks.len().checked_sub(1),
            cd_track::LARGEST => {
                let lead_out = self.disc.toc().lead_out();
                tracks
                    .iter()
                    .enumerate()
                    .max_by_key(|(idx, track)| {
                        let end = tracks.get(idx + 1).map_or(lead_out, |next| next.start);
                        end.saturating_sub(track.start)
                    })
                    .map(|(idx, _)| idx)
            }
            cd_track::FIRST_OF_SECOND_SESSION => None,
            track_num => {
                let zero_based = track_num.checked_sub(1)?;
                let idx = usize::try_from(zero_based).ok()?;
                (idx < tracks.len()).then_some(idx)
            }
        }
    }
}

impl CdReader for DiscCdReader<'_> {
    fn open_track(&mut self, _path_utf8: &str, track: u32) -> Option<TrackHandle> {
        let idx = self.resolve_track_index(track)?;
        let entry = self.disc.toc().tracks().get(idx)?;
        let opened = OpenTrack {
            first_sector: entry.index_one.saturating_sub(self.disc_origin),
            is_data: entry.data,
        };
        if let Some((slot, slot_ref)) = self
            .open_tracks
            .iter_mut()
            .enumerate()
            .find(|(_, item)| item.is_none())
        {
            *slot_ref = Some(opened);
            return Some(TrackHandle(slot));
        }
        let slot = self.open_tracks.len();
        self.open_tracks.push(Some(opened));
        Some(TrackHandle(slot))
    }

    fn read_sector(&mut self, handle: TrackHandle, sector: u32, buf: &mut [u8]) -> usize {
        let Some(open) = self.open_tracks.get(handle.0).copied().flatten() else {
            return 0;
        };
        if buf.is_empty() {
            return 0;
        }
        let mut written = 0usize;
        let mut current_sector = sector;
        // Type-inferred normalized frame avoids adding a `top-core` dependency.
        #[allow(clippy::default_trait_access)]
        let mut frame = Default::default();
        while written < buf.len() {
            let Some(abs_frame) = self.disc_origin.checked_add(current_sector) else {
                break;
            };
            if self
                .disc
                .toc()
                .read_normalized(abs_frame, &mut frame)
                .is_err()
            {
                break;
            }
            let payload = sector_payload(&frame.raw, open.is_data);
            let count = (buf.len() - written).min(payload.len());
            buf[written..written + count].copy_from_slice(&payload[..count]);
            written += count;
            if written >= buf.len() {
                break;
            }
            let Some(next) = current_sector.checked_add(1) else {
                break;
            };
            current_sector = next;
        }
        written
    }

    fn close_track(&mut self, handle: TrackHandle) {
        if let Some(slot) = self.open_tracks.get_mut(handle.0) {
            *slot = None;
        }
    }

    fn first_track_sector(&mut self, handle: TrackHandle) -> u32 {
        self.open_tracks
            .get(handle.0)
            .copied()
            .flatten()
            .map_or(0, |open| open.first_sector)
    }
}

/// Extracts the user-data bytes of a normalized 2,352-byte sector.
fn sector_payload(raw: &[u8; 2352], is_data: bool) -> &[u8] {
    if !is_data {
        return raw.as_slice();
    }
    if raw[..12] == CD_SYNC_HEADER {
        match raw[15] {
            0x02 => &raw[24..24 + 2048],
            // Mode 1 (0x01) and fallback both carry user data at byte offset 16.
            _ => &raw[16..16 + 2048],
        }
    } else {
        &raw[16..16 + 2048]
    }
}

/// Hashes an already-imported [`ResidentDisc`] for `console` (Sega CD, 32X CD
/// as console 9, or Neo Geo CD).
///
/// # Errors
///
/// Returns [`AchievementsError::Hash`] if `rcheevos` cannot identify the disc.
pub fn hash_resident_disc(
    console: AchievementConsole,
    disc: &ResidentDisc,
) -> Result<String, AchievementsError> {
    let mut reader = DiscCdReader::new(disc);
    let hash =
        hash_from_file_with_readers(console.console_id(), "disc.cue", None, Some(&mut reader))?;
    Ok(hash)
}

/// Streams a CUE/BIN, cooked ISO, or CHD file via `top-content` and computes its
/// `RetroAchievements` MD5 hash.
///
/// # Errors
///
/// Returns [`AchievementsError::Disc`] if `top-content` rejects or cannot read
/// the container, or [`AchievementsError::Hash`] if `rcheevos` cannot hash it.
pub fn hash_disc_path(
    console: AchievementConsole,
    path: &Path,
) -> Result<(String, ContentIdentity), AchievementsError> {
    let disc = stream_disc(path, &ImportOptions::default(), &StreamOptions::default())
        .map_err(|err| AchievementsError::Disc(err.to_string()))?;
    let label = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("disc")
        .to_owned();
    let identity = ContentIdentity::from_resident_disc(label, &disc);
    let hash = hash_resident_disc(console, &disc)?;
    Ok((hash, identity))
}
