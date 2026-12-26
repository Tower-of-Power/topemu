// SPDX-License-Identifier: MPL-2.0
//! Host-only bounded frame cache and speculative I/O for streaming raw disc
//! members. No cache or worker state is visible to the core, its identity,
//! or its savestates.
//!
//! # Used in
//!
//! Streaming CUE/BIN, cooked ISO and CHD (`chd.rs`) media behind the
//! core's `FrameSource` interface (`crates/top-disc/src/media.rs`).
//! Decoded compressed audio members keep the resident path and its
//! ceiling (`budget.rs`).
//!
//! # Overview
//!
//! The core reads a frame when the drive needs it and keeps a one-frame
//! cache that is not state; a load or cut refetches it. Host timing never
//! moves guest time — a slow read blocks the host thread and pacing shows
//! a stall; no sector is skipped, delayed or zero-filled because the host
//! was slow. Read-ahead is host-only (prefetch next hunks/blocks on a
//! worker): output, state and digests are bit-identical with prefetch on
//! or off while media remains available. The canonical fingerprint and
//! `media_digest` are computed in one full pass at import (worker,
//! streaming through a hasher, never resident) and cached together under
//! the app's data root; the library default disables disk caching and
//! reads no environment variables.
//!
//! # Behaviour and quirks
//!
//! ### 2.3 Determinism contract
//!
//! - **Host timing never moves guest time.** A slow read blocks the host
//!   thread. Emulated time does not advance during the block, and pacing
//!   shows a stall. No sector is skipped, delayed or zero-filled because the
//!   host was slow.
//! - **Read-ahead is host-only.** `top-content` may prefetch the next hunks
//!   on a worker thread from the head position and direction. The core
//!   never sees whether a read hit the cache. Output, state and digests are
//!   bit-identical with prefetch on or off whenever the media remains available.
//!   That comparison is a gate test. If a host file vanishes, cached or in-flight
//!   reads may still succeed, so the first fault can differ with read-ahead on/off.
//! - **No speculative fill.** The core never fabricates frame bytes for a
//!   missing or failed read.
//!
//!
//! ### 2.4 Faults
//!
//! A read that fails, or a CHD hunk whose CRC does not match, raises a
//! **media stop**. It works like the existing `Unknown` stops:
//!
//! - The machine stops **before** the drive edge that needed the frame. The
//!   cut is valid, and state has no partial effect.
//! - The run reports `MediaFault { frame, container, path, reason }`. It is
//!   not guest-visible and not part of state.
//! - Retrying after the host problem is fixed (file restored, disk
//!   remounted) continues identically from the cut. If the media changed,
//!   the identity check (§2.5) refuses instead.
//! - Once a host file vanishes or becomes unreadable, a previously cached frame
//!   may remain available. Read-ahead on/off can therefore fault at different
//!   frames; this host availability exception does not change results while all
//!   media is available. Speculative failures are discarded; demand retries them.
//! - Both profiles, strict and non-strict, stop. Emulating a drive read
//!   error to the guest (CDC error status, retry behaviour) is a separate,
//!   future model and never a substitute for a host fault.
//!
//!
//! ### 2.5 Identity and fingerprint
//!
//! - The **canonical fingerprint** (DC `disc-canon-v1`) stays the media
//!   identity. Streaming does not change its definition.
//! - It needs one full pass over the timeline. Compute it at first import,
//!   on a worker with progress and cancellation, streaming through a hasher,
//!   never resident. Cache it in the data folder, keyed by:
//!   - CHD: file size + header SHA-1 + SHA-256 over the raw metadata entries
//!     and the raw map bytes + the parsed layout (track formats, gaps, frame
//!     counts, CONTROL) + `CANON_SCHEMA`. The header SHA-1 alone is not enough:
//!     the reader never verifies it, and an uncompressed map has no CRC, so an
//!     edited metadata entry or map could otherwise reuse a stale identity.
//!   - CUE/ISO: CUE bytes hash + each member's resolved path, size and
//!     modification time + `CANON_SCHEMA`. Unix also binds ctime (nanoseconds),
//!     device and inode. Windows volume/file-index identifiers are not collected
//!     by this importer; other hosts currently use path/size/mtime.
//!     Preserved-mtime edits on those hosts require a full re-hash.
//! - `media_digest` is SHA-256 of every normalized frame's 2,352 raw bytes
//!   followed by its 96 packed subcode bytes, in absolute timeline order. The
//!   host computes it alongside `disc-canon-v1` in the same full pass. The
//!   verified source publishes both hashes; `CdMedia::with_frame_source` does
//!   not accept a separate caller-supplied digest. Both hashes are cached together.
//! - A cache miss recomputes the fingerprint. CUE/ISO cache entries also bind the
//!   resolved member paths to avoid reusing equal size/mtime tuples from another
//!   directory, and the PCM/decoder policy versions. ISO uses its equivalent
//!   single-track CUE description plus the same member metadata. An unavailable
//!   or pre-epoch mtime disables caching, without refusing the disc. Each entry
//!   carries a SHA-256 integrity hash over its lookup key and payload; a mismatch
//!   recomputes both identities. `with_frame_source` trusts the provider hashes;
//!   a metadata cache hit does not verify the current bytes with a full pass.
//! - The application explicitly supplies the identity cache directory under its
//!   configured data Root; the library default disables disk caching and reads no
//!   environment variables. Empty and relative cache paths are ignored. Headless
//!   imports currently disable this optional cache. Entries are bounded to 16 MiB,
//!   evicting the oldest written entries (hits refresh them). At import startup,
//!   abandoned `.pid-n.tmp` files older than 24 hours are cleaned; fresh temporary
//!   files are retained for concurrent imports. A successful write also enforces
//!   the bound. Cache housekeeping is best effort and never refuses media.
//! - At open time, re-check member sizes. A CHD's header SHA-1, raw metadata
//!   and raw map must match the cached key. A mismatch recomputes before launch and never silently
//!   reuses an old fingerprint.
//! - During play, CHD hunk CRCs catch corruption (§2.4). A BIN changed in
//!   place after fingerprinting is not detected per sector. Size and mtime
//!   are checked at open. `StreamOptions::bypass_cache` forces a full re-hash for
//!   a future "Verify disc" action and refreshes the cache after success.
//!   State the per-sector limitation in the session status.
//!
//!
//! ### 2.6 Memory bounds
//!
//! ```text
//! | Item | Bound |
//! | Optional game preload | Up to 2 GiB of extra backing bytes shared across discs, overlay spools and uncompressed MMI members. See `preload.rs`. A failed member and the rest of the set stream normally. |
//! | Decoded hunk/frame cache | **32 MiB** default payload, LRU by hunk (CHD) or 64-frame block (BIN). Metadata, at most two in-flight 64-frame output blocks (demand + worker), and one raw 64-frame input buffer per reader are extra bounded overhead. A setting, not identity. |
//! | Read-ahead window | At most 16 hunks / 128 frames ahead of the head. BIN queues one next 64-frame block (at most 127 ahead); completed blocks share the cache bound, in-flight blocks use the overhead above. A worker already reading an older request may finish it after a head move. |
//! | Resident audio tracks (WAV/FLAC/MP3 members) | Keep DC's resident path and 256 MiB admission ceiling for **decoded PCM** only (including the existing metadata/staging allowances). Raw disc members (BINARY, ISO, CHD) no longer count against this cap. |
//! | MD+ cartridge packs | Explicit exception: `import_mdplus_cue` admits the entire WAV or raw BINARY pack as resident PCM under the resident admission ceiling. `install_megasd_audio` refuses source-backed media. MD+ per-sample playback therefore performs no host I/O. |
//! | Timeline metadata | DC metadata bounds unchanged. |
//! ```
//!
//! A CUE that mixes raw BINARY data with FLAC/MP3 audio (MSU-style) streams
//! the raw part and keeps the decoded audio resident. Its identity is still
//! the one canonical fingerprint.
//!
//!
//! # Known unknowns
//!
//! - U-0571 — CHD RW vs `RW_RAW` subcode layouts feed this stream (`chd.rs`).
//!
//! # References
//!
//! 1. Core/host interface contract: `crates/top-disc/src/media.rs` (`CdMedia`, `FrameSource`, `MediaFault`).
//! 2. Canonical fingerprint definition: `crates/top-content/src/disc/model.rs` (`disc-canon-v1`, `media_digest`).
//! 3. **G** — Genesis Plus GX at `2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0` (libretro eject/image-index behaviour for tray events, in `top_mcd::cdd`).
use std::collections::{BTreeMap, VecDeque};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};

use top_core::{
    CdSector, EvidenceHasher, Frame, FrameSource, IndexEvidence, MainChannelEvidence, MediaFault,
    SectorEvidence, SectorEvidenceSource, SectorKind, SubcodeEvidence,
};

use sha1::Sha1;
use sha2::{Digest, Sha256};

use super::model::{BuiltDisc, BuiltTrack};
use super::{FileRange, coding};

#[derive(Clone, Copy, Default)]
pub(super) struct DataTrackHashes {
    pub user_sha256: Option<[u8; 32]>,
    pub raw_sha1: Option<[u8; 20]>,
}

pub(super) struct DataTrackHasher {
    user: Sha256,
    raw: Option<Sha1>,
}

impl DataTrackHasher {
    pub fn new() -> Self {
        Self {
            user: Sha256::new(),
            raw: Some(Sha1::new()),
        }
    }

    pub fn push(&mut self, sector: &[u8; 2352], main: MainChannelEvidence) {
        self.user.update(&sector[16..2064]);
        if main == MainChannelEvidence::SuppliedRaw {
            if let Some(raw) = &mut self.raw {
                raw.update(sector);
            }
        } else {
            self.raw = None;
        }
    }

    pub fn finish(self) -> DataTrackHashes {
        DataTrackHashes {
            user_sha256: Some(self.user.finalize().into()),
            raw_sha1: self.raw.map(|raw| raw.finalize().into()),
        }
    }
}

/// Compute the NGCD sector evidence for a CUE/BIN/ISO frame where no raw
/// subcode channel is supplied.
pub(crate) fn cue_frame_evidence(
    built: &BuiltDisc,
    widths: &[u32],
    absolute: u32,
) -> Option<SectorEvidence> {
    if built.gap_at(absolute) {
        return Some(session_gap_evidence());
    }
    built
        .track_at(absolute)
        .map(|track| cue_track_evidence(track, widths, absolute))
}

pub(crate) fn cue_track_evidence(
    track: &BuiltTrack,
    widths: &[u32],
    absolute: u32,
) -> SectorEvidence {
    let stored =
        absolute >= track.start + track.pregap && absolute < track.index_one + track.program;
    let main = if absolute < track.start + track.pregap
        && track.virtual_status == top_core::CdRawStatus::Unavailable
    {
        MainChannelEvidence::Unknown
    } else if !stored {
        MainChannelEvidence::VirtualGap
    } else if track.data && widths.get(track.file_index).copied() == Some(2048) {
        MainChannelEvidence::ReconstructedCooked
    } else {
        MainChannelEvidence::SuppliedRaw
    };
    let index = if stored {
        let number = track
            .indices
            .iter()
            .rfind(|point| point.absolute <= absolute)
            .map_or(u8::from(absolute >= track.index_one), |point| point.number);
        IndexEvidence::AuthoredLayout(number)
    } else {
        IndexEvidence::Synthesized(u8::from(absolute >= track.index_one))
    };
    SectorEvidence {
        main,
        subcode: SubcodeEvidence::Synthesized,
        index,
    }
}

pub(super) const fn session_gap_evidence() -> SectorEvidence {
    SectorEvidence {
        main: MainChannelEvidence::VirtualGap,
        subcode: SubcodeEvidence::Unavailable,
        index: IndexEvidence::Unavailable,
    }
}

/// Compute the NGCD evidence digest over `0..built.lead_out` for a CUE/BIN/ISO layout.
pub(crate) fn cue_evidence_digest(built: &BuiltDisc, widths: &[u32]) -> [u8; 32] {
    let mut hasher = EvidenceHasher::new(built.lead_out);
    let mut end = 0;
    for track in &built.tracks {
        for _ in end..track.start {
            hasher.push(session_gap_evidence());
        }
        end = track.start + track.sectors();
        for absolute in track.start..end {
            hasher.push(cue_track_evidence(track, widths, absolute));
        }
    }
    hasher.finish()
}

/// Default LRU payload bound; metadata and at most two in-flight blocks are extra.
pub const FRAME_CACHE_BYTES: usize = 32 * 1024 * 1024;
const BLOCK: u32 = 64;
const FRAME_BYTES: usize = core::mem::size_of::<Frame>();

pub(super) enum Member {
    Binary {
        path: PathBuf,
        len: u64,
        width: u32,
    },
    Range {
        container: &'static str,
        path: PathBuf,
        data: FileRange,
        width: u32,
    },
    Pcm(Arc<Vec<CdSector>>),
    #[cfg(test)]
    Generated,
}

impl Member {
    fn width(&self) -> u32 {
        match self {
            Self::Binary { width, .. } | Self::Range { width, .. } => *width,
            Self::Pcm(_) => 2352,
            #[cfg(test)]
            Self::Generated => 2352,
        }
    }
}

pub(super) struct Storage {
    pub built: BuiltDisc,
    pub members: Vec<Member>,
    cache: Mutex<Cache>,
    subcode: Option<FileRange>,
    sidecar: Option<Arc<top_disc::subchannel::Sidecar>>,
}

/// One sequential fingerprint pass or block fill opens each needed member once.
/// Descriptors are host scratch and disappear when the pass/block is finished.
pub(super) struct Reader<'a> {
    storage: &'a Storage,
    files: Vec<Option<File>>,
    raw: RawBlock,
}
impl Reader<'_> {
    pub fn frame(&mut self, absolute: u32) -> Result<Frame, MediaFault> {
        self.storage
            .frame_with(absolute, &mut self.files, &mut self.raw)
    }
}

// One reusable input chunk per reader, including the sequential hash pass.
#[derive(Default)]
struct RawBlock {
    member: usize,
    start: u64,
    bytes: Vec<u8>,
}

impl RawBlock {
    fn read(
        &mut self,
        member: usize,
        frame: u32,
        len: u64,
        width: u32,
        read: impl FnOnce(u64, &mut [u8]) -> std::io::Result<()>,
    ) -> std::io::Result<[u8; 2352]> {
        let width = u64::from(width);
        let byte = u64::from(frame) * width;
        let count =
            usize::try_from(len.saturating_sub(byte).min(width)).map_err(std::io::Error::other)?;
        if count == 0 {
            return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof));
        }
        if self.member != member
            || byte < self.start
            || byte + count as u64 > self.start + self.bytes.len() as u64
        {
            let start = u64::from(frame / BLOCK * BLOCK) * width;
            let length = usize::try_from(len.saturating_sub(start).min(u64::from(BLOCK) * width))
                .map_err(std::io::Error::other)?;
            self.bytes.clear();
            self.bytes.reserve_exact(length);
            self.bytes.resize(length, 0);
            if let Err(error) = read(start, &mut self.bytes) {
                self.bytes.clear();
                return Err(error);
            }
            self.member = member;
            self.start = start;
        }
        let at = usize::try_from(byte - self.start).map_err(std::io::Error::other)?;
        let mut raw = [0; 2352];
        raw[..count].copy_from_slice(&self.bytes[at..at + count]);
        Ok(raw)
    }
}

#[derive(Default)]
struct Cache {
    blocks: BTreeMap<u32, Arc<Vec<Frame>>>,
    lru: VecDeque<u32>,
    bytes: usize,
}
impl Cache {
    fn get(&mut self, block: u32) -> Option<Arc<Vec<Frame>>> {
        let frames = self.blocks.get(&block)?.clone();
        if self.lru.back() != Some(&block) {
            self.lru.retain(|&key| key != block);
            self.lru.push_back(block);
        }
        Some(frames)
    }
    fn insert(&mut self, block: u32, frames: Arc<Vec<Frame>>) -> Arc<Vec<Frame>> {
        if let Some(present) = self.get(block) {
            return present;
        }
        let bytes = frames.capacity() * FRAME_BYTES;
        while self.bytes + bytes > FRAME_CACHE_BYTES {
            let oldest = self.lru.pop_front().expect("nonempty bounded cache");
            self.bytes -= self.blocks.remove(&oldest).expect("LRU key").capacity() * FRAME_BYTES;
        }
        self.bytes += bytes;
        self.blocks.insert(block, frames.clone());
        self.lru.push_back(block);
        frames
    }
}
impl Storage {
    pub fn new(built: BuiltDisc, members: Vec<Member>) -> Self {
        Self {
            built,
            members,
            cache: Mutex::new(Cache::default()),
            subcode: None,
            sidecar: None,
        }
    }
    pub fn with_subcode(mut self, subcode: Option<FileRange>) -> Self {
        self.subcode = subcode;
        self
    }

    pub fn with_sidecar(mut self, sidecar: Option<Arc<top_disc::subchannel::Sidecar>>) -> Self {
        self.sidecar = sidecar;
        self
    }

    fn fault(&self, frame: u32, reason: &(impl ToString + ?Sized)) -> MediaFault {
        let track = self.built.tracks.iter().rfind(|t| t.start <= frame);
        let mut container = "CUE/BIN/ISO";
        let path = track
            .and_then(|t| self.members.get(t.file_index))
            .and_then(|m| match m {
                Member::Binary { path, .. } => Some(path.display().to_string()),
                Member::Range {
                    path,
                    container: kind,
                    ..
                } => {
                    container = kind;
                    Some(path.display().to_string())
                }
                Member::Pcm(_) => None,
                #[cfg(test)]
                Member::Generated => None,
            })
            .unwrap_or_default();
        MediaFault {
            frame,
            container: container.into(),
            path,
            code: 1,
            reason: reason.to_string(),
        }
    }
    pub fn reader(&self) -> Reader<'_> {
        Reader {
            storage: self,
            files: (0..self.members.len()).map(|_| None).collect(),
            raw: RawBlock::default(),
        }
    }
    /// A failed speculative block must not fail an earlier requested frame.
    pub fn frame(&self, absolute: u32) -> Result<Frame, MediaFault> {
        self.reader().frame(absolute)
    }
    fn frame_with(
        &self,
        absolute: u32,
        files: &mut [Option<File>],
        chunk: &mut RawBlock,
    ) -> Result<Frame, MediaFault> {
        if self.built.gap_at(absolute) {
            return Ok(Frame::default());
        }
        let track = self
            .built
            .track_at(absolute)
            .ok_or_else(|| self.fault(absolute, "frame outside timeline"))?;
        let stored_start = track.start + track.pregap;
        let stored_end = track.index_one + track.program;
        let raw = if absolute < stored_start || absolute >= stored_end {
            if track.data {
                coding::virtual_data(absolute, track.mode2).map_err(|e| self.fault(absolute, &e))?
            } else {
                [0; 2352]
            }
        } else {
            let offset = track.stored_frame + absolute - stored_start;
            match &self.members[track.file_index] {
                #[cfg(test)]
                Member::Generated => {
                    let mut raw = [0; 2352];
                    raw[..4].copy_from_slice(&offset.to_le_bytes());
                    raw
                }
                Member::Pcm(frames) => {
                    frames
                        .get(offset as usize)
                        .ok_or_else(|| self.fault(absolute, "PCM extent"))?
                        .raw
                }
                Member::Binary { path, len, width } => {
                    let slot = &mut files[track.file_index];
                    if slot.is_none() {
                        let file = File::open(path).map_err(|e| self.fault(absolute, &e))?;
                        if file.metadata().map_err(|e| self.fault(absolute, &e))?.len() != *len {
                            return Err(self.fault(absolute, "member size changed since admission"));
                        }
                        *slot = Some(file);
                    }
                    let file = slot.as_mut().expect("opened binary member");
                    chunk
                        .read(track.file_index, offset, *len, *width, |start, bytes| {
                            file.seek(SeekFrom::Start(start))?;
                            file.read_exact(bytes)
                        })
                        .map_err(|e| self.fault(absolute, &e))?
                }
                Member::Range { data, width, .. } => chunk
                    .read(
                        track.file_index,
                        offset,
                        data.len(),
                        *width,
                        |start, bytes| data.read_exact_at(start, bytes),
                    )
                    .map_err(|e| self.fault(absolute, &e))?,
            }
        };
        let stored_width = self.members[track.file_index].width();
        let raw = if stored_width == 2048 && (stored_start..stored_end).contains(&absolute) {
            coding::cook_mode1(&raw[..2048], absolute).map_err(|e| self.fault(absolute, &e))?
        } else {
            raw
        };
        let mut subcode = self.subcode(absolute)?;
        if let Some(sidecar) = &self.sidecar {
            sidecar.apply(absolute, &mut subcode);
        }
        Ok(Frame {
            raw,
            subcode,
            kind: if track.data {
                SectorKind::Mode1
            } else {
                SectorKind::Audio
            },
        })
    }
    fn subcode(&self, absolute: u32) -> Result<[u8; 96], MediaFault> {
        if let (Some(source), Some(lba)) = (&self.subcode, absolute.checked_sub(150))
            && u64::from(lba) < source.len() / 96
        {
            let mut channel_major = [0; 96];
            source
                .read_exact_at(u64::from(lba) * 96, &mut channel_major)
                .map_err(|e| self.fault(absolute, &format!(".sub overlay: {e}")))?;
            // Eight 12-byte channels, P through W, each MSB first.
            let mut packed = [0; 96];
            for (symbol, output) in packed.iter_mut().enumerate() {
                for (channel, stream) in channel_major.as_chunks::<12>().0.iter().enumerate() {
                    let bit = (stream[symbol / 8] >> (7 - symbol % 8)) & 1;
                    *output |= bit << (7 - channel);
                }
            }
            return Ok(packed);
        }
        coding::subcode(&self.built.tracks, absolute).map_err(|e| self.fault(absolute, &e))
    }

    fn block(&self, block: u32) -> Result<Arc<Vec<Frame>>, MediaFault> {
        if let Some(frames) = self.cache.lock().expect("cache mutex").get(block) {
            return Ok(frames);
        }
        let mut reader = self.reader();
        let frames = (block..(block + BLOCK).min(self.built.lead_out))
            .map(|frame| reader.frame(frame))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(self
            .cache
            .lock()
            .expect("cache mutex")
            .insert(block, Arc::new(frames)))
    }
}

pub(super) struct StreamSource {
    storage: Arc<Storage>,
    identity: [u8; 32],
    digest: [u8; 32],
    evidence_digest: [u8; 32],
    data_track: DataTrackHashes,
    widths: Vec<u32>,
    ahead: Option<mpsc::SyncSender<u32>>,
}
impl StreamSource {
    pub fn new(
        storage: Storage,
        identity: [u8; 32],
        digest: [u8; 32],
        evidence_digest: [u8; 32],
        data_track: DataTrackHashes,
        read_ahead: bool,
    ) -> Self {
        let widths = storage.members.iter().map(Member::width).collect();
        let storage = Arc::new(storage);
        let ahead = if read_ahead {
            let (send, receive) = mpsc::sync_channel::<u32>(1);
            let shared = storage.clone();
            let worker = std::thread::Builder::new()
                .name("disc read-ahead".into())
                .spawn(move || {
                    while let Ok(mut next) = receive.recv() {
                        while let Ok(newer) = receive.try_recv() {
                            next = newer;
                        }
                        if next < shared.built.lead_out {
                            // Speculation never publishes an error. The demand read
                            // retries independently and reports only its own failure.
                            let _ = shared.block(next);
                        }
                    }
                });
            // Dropping a JoinHandle detaches. Source teardown must never wait
            // for a worker blocked in host I/O. Closing the sender ends it once
            // that read returns. A spawn refusal simply disables speculation.
            worker.ok().map(|_detached| send)
        } else {
            None
        };
        Self {
            storage,
            identity,
            digest,
            evidence_digest,
            data_track,
            widths,
            ahead,
        }
    }
}
impl SectorEvidenceSource for StreamSource {
    fn evidence_digest(&self) -> [u8; 32] {
        self.evidence_digest
    }

    fn data_track_user_sha256(&self) -> Option<[u8; 32]> {
        self.data_track.user_sha256
    }

    fn data_track_raw_sha1(&self) -> Option<[u8; 20]> {
        self.data_track.raw_sha1
    }

    fn sector_evidence(&self, frame: u32) -> Result<SectorEvidence, MediaFault> {
        cue_frame_evidence(&self.storage.built, &self.widths, frame)
            .ok_or_else(|| self.storage.fault(frame, "frame outside timeline"))
    }
}
impl FrameSource for StreamSource {
    fn identity(&self) -> [u8; 32] {
        self.identity
    }
    fn media_digest(&self) -> [u8; 32] {
        self.digest
    }
    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        if frame >= self.storage.built.lead_out {
            return Err(self.storage.fault(frame, "frame outside timeline"));
        }
        let block = frame / BLOCK * BLOCK;
        // If a later frame in the block is unavailable, the requested frame
        // still succeeds. Cache only complete blocks, never speculative zeros.
        *out = crate::disc::read_time::timed(|| match self.storage.block(block) {
            Ok(frames) => Ok(frames[(frame - block) as usize].clone()),
            Err(_) => self.storage.frame(frame),
        })?;
        if let Some(ahead) = &self.ahead {
            let _ = ahead.try_send(block + BLOCK);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disc::model::{BuiltTrack, IndexPoint};

    #[test]
    fn dropping_source_does_not_wait_for_a_blocked_read_ahead_worker() {
        let source = StreamSource::new(
            Storage::new(
                BuiltDisc {
                    tracks: Vec::new(),
                    lead_out: 64,
                    ..BuiltDisc::default()
                },
                Vec::new(),
            ),
            [0; 32],
            [0; 32],
            [0; 32],
            DataTrackHashes::default(),
            true,
        );
        let storage = source.storage.clone();
        let blocked = storage.cache.lock().unwrap();
        source.ahead.as_ref().unwrap().send(0).unwrap();
        let (finished, result) = mpsc::channel();
        let dropper = std::thread::spawn(move || {
            drop(source);
            finished.send(()).unwrap();
        });
        let detached = result
            .recv_timeout(std::time::Duration::from_secs(2))
            .is_ok();
        // Always unblock before asserting, so a regression cannot leave a hung
        // worker (or hang the test runner while joining the dropper).
        drop(blocked);
        dropper.join().unwrap();
        assert!(detached, "teardown waited for the read-ahead worker");
    }

    #[test]
    fn s5_generated_700_mib_stays_inside_lru_bound_with_prefetch() {
        // Generated on demand: no 700 MiB file, Vec or corpus fixture exists.
        let count = u32::try_from((700_u64 * 1024 * 1024).div_ceil(2352)).unwrap();
        let built = BuiltDisc {
            lead_out: count + 150,
            tracks: vec![BuiltTrack {
                number: 1,
                control: 0,
                data: false,
                mode2: false,
                start: 0,
                index_one: 150,
                indices: vec![
                    IndexPoint {
                        number: 0,
                        absolute: 0,
                    },
                    IndexPoint {
                        number: 1,
                        absolute: 150,
                    },
                ],
                pregap: 150,
                declared_pregap: None,
                virtual_status: top_core::CdRawStatus::Synthesized,
                stored_gap: 0,
                program: count,
                postgap: 0,
                file_index: 0,
                stored_frame: 0,
            }],
            ..BuiltDisc::default()
        };
        let source = StreamSource::new(
            Storage::new(built, vec![Member::Generated]),
            [0; 32],
            [0; 32],
            [0; 32],
            DataTrackHashes::default(),
            true,
        );
        let mut frame = Frame::default();
        for absolute in 0..count + 150 {
            source.read(absolute, &mut frame).unwrap();
            if absolute >= 150 {
                assert_eq!(frame.raw[..4], (absolute - 150).to_le_bytes());
            }
            if absolute % BLOCK == 0 {
                let cache = source.storage.cache.lock().unwrap();
                assert!(cache.bytes <= FRAME_CACHE_BYTES);
                assert!(
                    cache.blocks.len() <= FRAME_CACHE_BYTES / (BLOCK as usize * FRAME_BYTES) + 1
                );
            }
        }
        // Old blocks were evicted, then re-created exactly. Both demand and
        // speculative paths retain at most one in-flight 64-frame block each.
        source.read(150, &mut frame).unwrap();
        assert_eq!(frame.raw[..4], 0_u32.to_le_bytes());
        let cache = source.storage.cache.lock().unwrap();
        assert!(cache.bytes + 2 * BLOCK as usize * FRAME_BYTES < FRAME_CACHE_BYTES + 1024 * 1024);
        assert!(cache.blocks.contains_key(&(150 / BLOCK * BLOCK)));
    }
}
