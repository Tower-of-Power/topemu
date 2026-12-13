// SPDX-License-Identifier: MPL-2.0
//! Admission check for one immutable disc: the hard resident budget.
//!
//! # Used in
//!
//! Resident import (`import.rs`) and explicitly resident imports (MD+
//! cartridge packs, `mdplus.rs`). Streaming raw BINARY/ISO/CHD members do
//! not enter the resident term (`stream.rs`); decoded compressed audio
//! (WAV/FLAC/MP3 members) stays under this ceiling even in a streaming
//! disc.
//!
//! # Overview
//!
//! The total is sector bytes plus a conservative metadata bound plus the
//! staging ceiling, computed from the parsed timeline with checked
//! arithmetic before the sector allocation. Nothing here tracks live
//! allocations or follows a `CdToc` clone; the ceiling bounds one disc's
//! admission, not the app's entire RSS. Cue text is size-checked before it
//! is read, and UTF-16 is length-checked before conversion, so a failed
//! check does not allocate the expanded text. Allocation failure and
//! cancellation are handled, staging is dropped promptly on every exit,
//! and no decoder is retained after a successful import.
//!
//! # Behaviour and quirks
//!
//! ## Hard resident budget
//!
//! **256 MiB = 268435456 bytes** is the admission ceiling for one immutable disc.
//! Compute it from the parsed timeline, with checked arithmetic, before the sector
//! allocation. WAVE/BINARY are admitted before their member payload is read.
//! Compressed members have unknown decoded length and use this additional C2 rule:
//!
//! **Running admission, no counting decode:** before appending each decoded packet's
//! normalized output, compute its exact projected normalized count from the retained
//! input count, including pending FIR tail samples, and apply the same sector,
//! metadata and staging formula. Include known FILE extents, all virtual gaps and
//! synthesized indices; not-yet-decoded FILEs contribute no program sectors until
//! observed. Recheck the complete assembled timeline before final publication.
//! Any overrun drops the unpublished result. This is not a bitrate/STREAMINFO-based
//! allocation. The MPEG frame validation pass is structural, not a second decode.
//!
//! Compressed output goes directly into a single sector vector in FILE order,
//! with at most one partial-sector tail and a bounded FIR window. Once exact lengths
//! are known, grow that same vector and place compressed sectors backwards into
//! their final timeline positions; fill WAVE/BINARY and virtual sectors afterwards.
//! No complete normalized byte copy is retained beside the resident sectors.
//! The vector's spare growth is bounded to 64 sectors inside the staging reserve.
//! The formula is:
//!
//! - sector storage is lead-out × (2352 + 96), counting materialized virtual sectors;
//! - a conservative metadata bound is a fixed allowance per track, per represented
//!   index and per FILE (including contextual import warnings), plus the stored
//!   cue text. That metadata term itself must
//!   fit in the **4 MiB** metadata ceiling;
//! - the **16 MiB** staging ceiling is added in full. Those 16 MiB and 4 MiB are
//!   the **20 MiB** reserve. They are not a second live counter, and the 4 MiB
//!   ceiling is not nested inside the 16 MiB ceiling.
//!
//! Over that sum, or over the 4 MiB metadata ceiling: fail closed, publish nothing,
//! and leave the running session untouched. This is a ceiling on one disc's
//! admission, not on the app's entire RSS, and not a process-wide reservation that
//! follows a retained disc. Cue text is size-checked before it is read. UTF-16 is
//! length-checked before it is converted. Both stay within 1 MiB; a failed check
//! does not allocate the expanded text.
//!
//! Decode one FILE at a time. Bounded metadata readers must skip artwork rather
//! than allocate it. C2 hashes and skips all native FLAC metadata after the first
//! 34-byte STREAMINFO, exposing only that STREAMINFO and audio to the pinned
//! backend (its FLAC reader otherwise retains artwork/application/cue payloads).
//! Require decoded FLAC packet byte lengths to cover the complete encoded audio,
//! including when STREAMINFO has an unknown sample count; decoder resynchronization
//! or an incomplete final packet must not silently shorten the result. Check FLAC
//! frame CRCs through the backend and enable its decoded MD5 verification when a
//! STREAMINFO checksum is supplied. Prefixes, skipped metadata and trailing tags
//! remain part of the original encoded source hash. Do not load compressed members
//! wholesale, mmap an unaccounted source, retain a second soundtrack or spill to a hidden runtime disk cache.
//! Exclude unrelated ROM/BIOS, machine RAM, render/audio output queues, the
//! executable/allocator baseline and OS page cache; measure total process peak RSS
//! separately, so a budget claim cannot masquerade as an RSS measurement.
//!
//! When the metadata term is charged at its full 4 MiB ceiling, exact 2448-byte
//! sector storage fits at most floor((256-20)*1048576/2448)=101088 sectors. A
//! smaller metadata term leaves the unused part of that ceiling inside the 256 MiB
//! sum, so the sector term can grow by that unused amount and still cannot push
//! the sum over 256 MiB. 101088 sectors is under 22 min 28 s including gaps/data,
//! not album-length support. Four minutes of audio alone is 42336000 PCM bytes
//! plus 1728000 subcode bytes = 44064000 bytes (~42.02 MiB); an hour is 660960000
//! bytes (~630.34 MiB) including subcode, before metadata. The cap supports useful
//! short packs while limiting one media import to a quarter GiB; larger packs
//! need C3. It deliberately trades coverage for bounded first delivery.
//!
//! A size declaration is a bound to validate, not permission to allocate beyond
//! the budget. Handle allocation failure and cancellation, drop staging promptly
//! on every exit and retain no decoder after successful import. Measure import
//! duration on generated inputs in C1/C2; R0 supplies arithmetic only.
//!
//!
//! # Known unknowns
//!
//!
//! # References
//!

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
