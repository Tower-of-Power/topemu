// SPDX-License-Identifier: MPL-2.0
//! Admission check for one immutable disc.
//!
//! The total is sector bytes plus a conservative metadata bound plus the
//! staging ceiling. It is computed from the parsed timeline and rejected
//! before the sector allocation. Nothing here tracks live allocations or
//! follows a `CdToc` clone.

use super::error::{DiscError, ErrorKind};

/// 256 MiB admission ceiling for resident PCM (or explicit resident imports).
/// Streaming raw BINARY/ISO members do not enter this term.
pub const RESIDENT_CAP: u64 = 256 * 1024 * 1024;
/// Staging ceiling inside [`RESIDENT_CAP`]. Added in full, not as a live counter.
pub const SCRATCH_CAP: u64 = 16 * 1024 * 1024;
/// Metadata ceiling inside [`RESIDENT_CAP`], not inside the staging ceiling.
pub const METADATA_CAP: u64 = 4 * 1024 * 1024;
/// Raw sector plus packed subcode.
pub const SECTOR_BYTES: u64 = 2352 + 96;
/// Conservative metadata allowance per track.
pub const TRACK_META_BOUND: u64 = 256;
/// Conservative metadata allowance per represented index.
pub const INDEX_META_BOUND: u64 = 64;
/// Conservative metadata allowance per FILE, including a contextual import
/// warning with a maximum-length 1024-byte CUE member path.
pub const FILE_META_BOUND: u64 = 256 + 1200;

/// Reject when `lead_out` sectors, the metadata term, and the staging ceiling
/// exceed [`RESIDENT_CAP`], or when the metadata term itself exceeds
/// [`METADATA_CAP`].
///
/// # Errors
///
/// Returns [`ErrorKind::ResidentLimit`] when the admission total or the
/// metadata term is over its ceiling, and [`ErrorKind::ArithmeticOverflow`]
/// when the sum does not fit in `u64`.
pub(crate) fn admit(
    lead_out: u32,
    tracks: u32,
    indices: u32,
    files: u32,
    text_bytes: u64,
) -> Result<u64, DiscError> {
    admit_capped(lead_out, tracks, indices, files, text_bytes, RESIDENT_CAP)
}

/// Same total as [`admit`], compared with `cap` instead of [`RESIDENT_CAP`].
///
/// The production path passes [`RESIDENT_CAP`], so the error text stays the
/// same. A crate test uses a smaller cap to fail a compressed decode without
/// allocating a full disc.
pub(crate) fn admit_capped(
    lead_out: u32,
    tracks: u32,
    indices: u32,
    files: u32,
    text_bytes: u64,
    cap: u64,
) -> Result<u64, DiscError> {
    let sectors = u64::from(lead_out)
        .checked_mul(SECTOR_BYTES)
        .ok_or_else(|| overflow("sector bytes"))?;
    let metadata = metadata_bound(tracks, indices, files, text_bytes)?;
    let staging = SCRATCH_CAP;
    if metadata > METADATA_CAP {
        return Err(limit(sectors, metadata, staging, cap));
    }
    let total = sectors
        .checked_add(metadata)
        .and_then(|sum| sum.checked_add(staging))
        .ok_or_else(|| overflow("resident total"))?;
    if total > cap {
        return Err(limit(sectors, metadata, staging, cap));
    }
    Ok(total)
}

fn metadata_bound(
    tracks: u32,
    indices: u32,
    files: u32,
    text_bytes: u64,
) -> Result<u64, DiscError> {
    let tracks = u64::from(tracks)
        .checked_mul(TRACK_META_BOUND)
        .ok_or_else(|| overflow("track metadata"))?;
    let indices = u64::from(indices)
        .checked_mul(INDEX_META_BOUND)
        .ok_or_else(|| overflow("index metadata"))?;
    let files = u64::from(files)
        .checked_mul(FILE_META_BOUND)
        .ok_or_else(|| overflow("file metadata"))?;
    tracks
        .checked_add(indices)
        .and_then(|sum| sum.checked_add(files))
        .and_then(|sum| sum.checked_add(text_bytes))
        .ok_or_else(|| overflow("metadata bytes"))
}

fn limit(sectors: u64, metadata: u64, staging: u64, cap: u64) -> DiscError {
    let total = sectors.saturating_add(metadata).saturating_add(staging);
    DiscError::new(
        ErrorKind::ResidentLimit,
        format!(
            "requested {total} bytes, limit {cap} bytes, sectors {sectors}, metadata {metadata}, staging {staging}, metadata ceiling {METADATA_CAP}"
        ),
    )
}

fn overflow(stage: &str) -> DiscError {
    DiscError::new(
        ErrorKind::ArithmeticOverflow,
        format!("budget overflow during {stage}"),
    )
}
