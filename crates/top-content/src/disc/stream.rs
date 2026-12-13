// SPDX-License-Identifier: MPL-2.0
//! Host-only bounded frame cache and speculative I/O. No cache or worker state
//! is visible to the core, its identity, or its savestates.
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
    let track = built
        .tracks
        .iter()
        .rfind(|t| t.start <= absolute)
        .filter(|_| absolute < built.lead_out)?;
    Some(cue_track_evidence(track, widths, absolute))
}

pub(crate) fn cue_track_evidence(
    track: &BuiltTrack,
    widths: &[u32],
    absolute: u32,
) -> SectorEvidence {
    let stored =
        absolute >= track.start + track.pregap && absolute < track.index_one + track.program;
    let main = if !stored {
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

/// Compute the NGCD evidence digest over `0..built.lead_out` for a CUE/BIN/ISO layout.
pub(crate) fn cue_evidence_digest(built: &BuiltDisc, widths: &[u32]) -> [u8; 32] {
    let mut hasher = EvidenceHasher::new(built.lead_out);
    for track in &built.tracks {
        let end = built
            .tracks
            .iter()
            .find(|other| other.number == track.number + 1)
            .map_or(built.lead_out, |next| next.start);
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
        }
    }
    pub fn with_subcode(mut self, subcode: Option<FileRange>) -> Self {
        self.subcode = subcode;
        self
    }

    fn fault(&self, frame: u32, reason: &(impl ToString + ?Sized)) -> MediaFault {
        let track = self.built.tracks.iter().rfind(|t| t.start <= frame);
        let mut container = "CUE/BIN/ISO";
        let path = track
            .and_then(|t| self.members.get(t.file_index))
            .and_then(|m| match m {
                Member::Binary { path, .. } => Some(path.display().to_string()),
                Member::Range { path, .. } => {
                    container = "MMI";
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
        let track = self
            .built
            .tracks
            .iter()
            .rfind(|t| t.start <= absolute)
            .filter(|_| absolute < self.built.lead_out)
            .ok_or_else(|| self.fault(absolute, "frame outside timeline"))?;
        let stored_start = track.start + track.pregap;
        let stored_end = track.index_one + track.program;
        let raw = if absolute < stored_start || absolute >= stored_end {
            if track.data {
                coding::virtual_data(absolute).map_err(|e| self.fault(absolute, &e))?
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
        Ok(Frame {
            raw,
            subcode: self.subcode(absolute)?,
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
        *out = match self.storage.block(block) {
            Ok(frames) => frames[(frame - block) as usize].clone(),
            Err(_) => self.storage.frame(frame)?,
        };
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
                stored_gap: 0,
                program: count,
                postgap: 0,
                file_index: 0,
                stored_frame: 0,
            }],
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
