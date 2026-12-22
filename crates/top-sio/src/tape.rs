// SPDX-License-Identifier: MPL-2.0
//! A tape of the session manifest: its immutable sources, the fixed working
//! block that holds what is recorded, and the two host forms of the result
//! (crate header, quirks 49-52).
//!
//! A tape is its own physical unit. Its contents stay with it while it is out
//! of the recorder, and a savestate carries its [`TapeState`] and its block,
//! never the host forms. The recorder in `top_a8::recorder` moves it.
//!
//! A position is one tape sample of 56 slots. Sources are the CAS data track
//! and, for an audio-capable tape, one signed program audio sample per
//! position, resampled by whoever imports it.
//!
//! # Working block
//!
//! A writable tape has one media-backed block, fixed at launch. `N` is the
//! capacity in positions divided by 8, rounded up:
//!
//! ```text
//! 0   N   data track, one bit a position from bit 0: 1 = space
//! N   N   only with program audio: 1 = the audio here was overwritten
//! ```
//!
//! Positions never written read as mark. A write-protected tape, and one
//! longer than [`MAX_CAPACITY`], has no block and is played from its sources.
//!
//! # Saved revision, version 1
//!
//! The exact durable form (quirk 52), little-endian:
//!
//! ```text
//! 0   4   'A8TR'
//! 4   2   version (1)
//! 6   32  identity of the original media, chosen by the caller
//! 38  8   logical length in positions
//! 46  8   revision
//! 54  1   1 when the tape has program audio
//! 55  M   levels, M = length / 8 rounded up, packed as in the block
//! ..  M   overwritten audio bits, only with program audio
//! ```
//!
//! Bits past the length are zero.
//!
//! # CAS export
//!
//! [`Tape::export_cas`] writes the data track as `FUJI` and `fsk ` chunks
//! (quirk 50). Edges are quantized to 100 us, so it is not the durable form.

use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};

use top_state::{MemBlock, MemId, StateError, pod_struct};

use crate::{delta::DeltaError, media::TapeImage};

/// Largest writable tape in positions: the CAS reader's sample limit less the
/// two-second mark trailer it appends.
pub const MAX_CAPACITY: u64 = 536_806_990;

/// The capacity of a tape no longer than this: 30 minutes, one side of a
/// C-60 (a project choice).
pub const SIDE_CAPACITY: u64 = 57_528_402;

const MAGIC: [u8; 4] = *b"A8TR";
const VERSION: u16 = 1;
const HEADER: usize = 55;

/// Durations in one exported `fsk ` chunk; twice this must fit a `u16`.
const CHUNK_DURATIONS: usize = 32_767;
/// 100 us units per sample are `UNIT_NUM / UNIT_DEN`.
const UNIT_NUM: u64 = 1_120_000;
const UNIT_DEN: u64 = 3_579_545;

/// The scalar state of one tape, saved beside its block.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TapeState {
    /// Logical length in positions.
    len: u64,
    /// Recording effects since the tape was mounted: the dirty generation.
    revision: u64,
}

pod_struct!(TapeState {
    1 => len: u64,
    2 => revision: u64,
});

/// One tape of the manifest.
pub struct Tape {
    image: Option<TapeImage>,
    audio: Option<Arc<[i16]>>,
    /// Absent on a read-only tape.
    block: Option<MemBlock>,
    capacity: u64,
    state: TapeState,
}

impl Tape {
    /// Mounts a tape; `image` is `None` for blank media. Its capacity is the
    /// larger of the image's length and [`SIDE_CAPACITY`] (quirk 52). `id`
    /// names the block.
    #[must_use]
    pub fn new(
        id: MemId,
        image: Option<TapeImage>,
        audio: Option<Arc<[i16]>>,
        write_protected: bool,
    ) -> Self {
        Self::with_capacity(id, image, audio, SIDE_CAPACITY, write_protected)
    }

    /// [`Tape::new`] with `capacity` in place of [`SIDE_CAPACITY`], for a
    /// fixture that needs a small block.
    #[must_use]
    pub fn with_capacity(
        id: MemId,
        image: Option<TapeImage>,
        audio: Option<Arc<[i16]>>,
        capacity: u64,
        write_protected: bool,
    ) -> Self {
        let len = image.as_ref().map_or(0, TapeImage::samples);
        let writable = !write_protected && len <= MAX_CAPACITY;
        let capacity = if writable {
            capacity.max(len).min(MAX_CAPACITY)
        } else {
            len
        };
        let block = writable.then(|| {
            let track = bytes(capacity);
            let size = track * if audio.is_some() { 2 } else { 1 };
            let mut base = vec![0; size];
            if let Some(image) = &image {
                for position in 0..len {
                    if !image.level(position) {
                        let (at, bit) = bit(position);
                        base[at] |= bit;
                    }
                }
            }
            MemBlock::media_backed(id, Box::from(base))
        });
        Self {
            image,
            audio,
            block,
            capacity,
            state: TapeState { len, revision: 0 },
        }
    }

    /// The logical length in positions.
    #[must_use]
    pub const fn len(&self) -> u64 {
        self.state.len
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.state.len == 0
    }

    #[must_use]
    pub const fn capacity(&self) -> u64 {
        self.capacity
    }

    #[must_use]
    pub const fn writable(&self) -> bool {
        self.block.is_some()
    }

    /// The level of the data track, `true` for mark. Past the end is mark.
    #[must_use]
    pub fn level(&self, position: u64) -> bool {
        if position >= self.state.len {
            return true;
        }
        match &self.block {
            Some(block) => !stored(block.bytes(), position),
            None => self
                .image
                .as_ref()
                .is_none_or(|image| image.level(position)),
        }
    }

    /// The program audio at `position`: zero without a source, past its end
    /// and where the tape was recorded over.
    #[must_use]
    pub fn audio(&self, position: u64) -> i16 {
        let Some(audio) = &self.audio else {
            return 0;
        };
        let overwritten = self.block.as_ref().is_some_and(|block| {
            position < self.capacity && stored(&block.bytes()[bytes(self.capacity)..], position)
        });
        if overwritten {
            return 0;
        }
        usize::try_from(position)
            .ok()
            .and_then(|at| audio.get(at))
            .copied()
            .unwrap_or(0)
    }

    /// The record head passes `position`: the tape grows to cover it and its
    /// program audio is gone. Returns `false`, changing nothing, for a
    /// read-only tape or a position past the capacity.
    #[must_use]
    pub fn traverse(&mut self, position: u64) -> bool {
        if position >= self.capacity {
            return false;
        }
        let audio = self.audio.is_some();
        let track = bytes(self.capacity);
        let Some(block) = &mut self.block else {
            return false;
        };
        if audio {
            let (at, mask) = bit(position);
            let value = block.bytes()[track + at] | mask;
            if !block.set(track + at, value) {
                return false;
            }
        }
        self.state.len = self.state.len.max(position + 1);
        self.state.revision += 1;
        true
    }

    /// Writes one level of the data track. Returns `false`, changing nothing,
    /// for a read-only tape or a position past the capacity.
    #[must_use]
    pub fn write(&mut self, position: u64, mark: bool) -> bool {
        if position >= self.capacity {
            return false;
        }
        let Some(block) = &mut self.block else {
            return false;
        };
        let (at, space) = bit(position);
        let old = block.bytes()[at];
        let value = if mark { old & !space } else { old | space };
        if !block.set(at, value) {
            return false;
        }
        self.state.len = self.state.len.max(position + 1);
        self.state.revision += 1;
        true
    }

    #[must_use]
    pub const fn block(&self) -> Option<&MemBlock> {
        self.block.as_ref()
    }

    pub const fn block_mut(&mut self) -> Option<&mut MemBlock> {
        self.block.as_mut()
    }

    #[must_use]
    pub const fn state(&self) -> TapeState {
        self.state
    }

    /// Restores the scalars saved from this tape.
    ///
    /// # Errors
    /// Rejects a state of a tape this one cannot be, and leaves it unchanged.
    pub fn restore_state(&mut self, state: TapeState) -> Result<(), StateError> {
        let base = self.image.as_ref().map_or(0, TapeImage::samples);
        let possible = if self.block.is_some() {
            (base..=self.capacity).contains(&state.len)
        } else {
            state.len == base && state.revision == 0
        };
        if !possible {
            return Err(StateError::InvalidScalar);
        }
        self.state = state;
        Ok(())
    }

    /// The exact contents for the host to persist, bound to `identity`.
    /// `None` for a read-only tape.
    #[must_use]
    pub fn save(&self, identity: &[u8; 32]) -> Option<Vec<u8>> {
        let block = self.block.as_ref()?.bytes();
        let mut out = Vec::new();
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&VERSION.to_le_bytes());
        out.extend_from_slice(identity);
        out.extend_from_slice(&self.state.len.to_le_bytes());
        out.extend_from_slice(&self.state.revision.to_le_bytes());
        out.push(u8::from(self.audio.is_some()));
        let used = bytes(self.state.len);
        let tracks = if self.audio.is_some() { 2 } else { 1 };
        for track in 0..tracks {
            let start = track * bytes(self.capacity);
            out.extend_from_slice(&block[start..start + used]);
        }
        Some(out)
    }

    /// Applies a saved revision to a tape just mounted, before power-on.
    ///
    /// # Errors
    /// Rejects malformed bytes, a revision of other media and one this tape
    /// cannot hold, and leaves the tape unchanged.
    pub fn load(&mut self, identity: &[u8; 32], saved: &[u8]) -> Result<(), DeltaError> {
        let (header, body) = saved
            .split_first_chunk::<HEADER>()
            .ok_or(DeltaError::Malformed)?;
        if header[..4] != MAGIC {
            return Err(DeltaError::Malformed);
        }
        let version = u16::from_le_bytes([header[4], header[5]]);
        if version != VERSION {
            return Err(DeltaError::Version(version));
        }
        if header[6..38] != *identity {
            return Err(DeltaError::IdentityMismatch);
        }
        let number = |at: usize| u64::from_le_bytes(core::array::from_fn(|i| header[at + i]));
        let (len, revision) = (number(38), number(46));
        let audio = self.audio.is_some();
        if header[54] != u8::from(audio) {
            return Err(DeltaError::IdentityMismatch);
        }
        let base = self.image.as_ref().map_or(0, TapeImage::samples);
        let track = bytes(self.capacity);
        let Some(block) = &mut self.block else {
            return Err(DeltaError::Malformed);
        };
        if !(base..=self.capacity).contains(&len) {
            return Err(DeltaError::Malformed);
        }
        let used = bytes(len);
        let tracks = if audio { 2 } else { 1 };
        if body.len() != used * tracks
            || (len % 8 != 0
                && body
                    .chunks_exact(used.max(1))
                    .any(|part| part[used - 1] >> (len % 8) != 0))
        {
            return Err(DeltaError::Malformed);
        }
        for (index, part) in body.chunks_exact(used.max(1)).enumerate() {
            let stored = block.write(index * track, part);
            debug_assert!(stored, "the length is within the capacity");
        }
        self.state = TapeState { len, revision };
        Ok(())
    }

    /// The data track as a CAS file the reader in [`crate::media`] parses. It
    /// appends its own two-second mark trailer.
    #[must_use]
    pub fn export_cas(&self) -> Vec<u8> {
        let mut file = b"FUJI\0\0\0\0".to_vec();
        let mut chunk = Chunk::default();
        let mut position = 0;
        while position < self.state.len {
            let mark = self.level(position);
            let start = position;
            while position < self.state.len && self.level(position) == mark {
                position += 1;
            }
            chunk.run(&mut file, mark, position - start);
        }
        chunk.finish(&mut file);
        file
    }
}

/// The `fsk ` chunk being built: the running edge time of each duration, in
/// 100 us units from the chunk's start.
#[derive(Default)]
struct Chunk {
    edges: Vec<u64>,
    samples: u64,
}

impl Chunk {
    /// Appends `len` samples of one level. Even durations are space.
    fn run(&mut self, file: &mut Vec<u8>, mark: bool, len: u64) {
        let mut previous = self.edges.last().copied().unwrap_or(0);
        let end = units(self.samples + len);
        // A skipped level, then pairs that continue a long one.
        let needed = 2 + 2 * ((end - previous) / u64::from(u16::MAX));
        if self.edges.len() as u64 + needed > CHUNK_DURATIONS as u64 {
            self.finish(file);
            return self.run(file, mark, len);
        }
        if self.edges.len() % 2 != usize::from(mark) {
            self.edges.push(previous);
        }
        self.samples += len;
        while end - previous > u64::from(u16::MAX) {
            previous += u64::from(u16::MAX);
            self.edges.push(previous);
            self.edges.push(previous);
        }
        self.edges.push(end);
    }

    /// Writes the chunk, keeping its decoded length within its samples.
    fn finish(&mut self, file: &mut Vec<u8>) {
        if !self.edges.is_empty() {
            // The reader ends at `(units * UNIT_DEN + UNIT_NUM / 2) / UNIT_NUM`.
            let cap = ((self.samples + 1) * UNIT_NUM - UNIT_NUM / 2 - 1) / UNIT_DEN;
            file.extend_from_slice(b"fsk ");
            let len = u16::try_from(2 * self.edges.len()).unwrap_or(u16::MAX);
            file.extend_from_slice(&len.to_le_bytes());
            file.extend_from_slice(&[0, 0]);
            let mut previous = 0;
            for &edge in &self.edges {
                let edge = edge.min(cap);
                let duration = u16::try_from(edge - previous).unwrap_or(u16::MAX);
                file.extend_from_slice(&duration.to_le_bytes());
                previous = edge;
            }
        }
        self.edges.clear();
        self.samples = 0;
    }
}

/// Samples to 100 us units, half up.
const fn units(samples: u64) -> u64 {
    (2 * samples * UNIT_NUM + UNIT_DEN) / (2 * UNIT_DEN)
}

/// Bytes that hold one bit for each of `positions`.
fn bytes(positions: u64) -> usize {
    // At most `MAX_CAPACITY` for every caller.
    usize::try_from(positions.div_ceil(8)).unwrap_or(usize::MAX)
}

fn bit(position: u64) -> (usize, u8) {
    (
        usize::try_from(position / 8).unwrap_or(usize::MAX),
        1 << (position % 8),
    )
}

fn stored(track: &[u8], position: u64) -> bool {
    let (at, mask) = bit(position);
    track.get(at).is_some_and(|byte| byte & mask != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: MemId = MemId {
        path: *b"TAPE",
        key: 1,
    };

    fn blank(capacity: u64) -> Tape {
        Tape::with_capacity(ID, None, None, capacity, false)
    }

    fn fill(tape: &mut Tape, range: core::ops::Range<u64>, mark: bool) {
        for position in range {
            assert!(tape.write(position, mark));
        }
    }

    #[test]
    fn fsk_vector_of_the_recorder_header() {
        let file = b"FUJI\0\0\0\0fsk \x08\0\0\0\0\0\x64\0\x11\0\x11\0";
        let image = TapeImage::parse(file).unwrap();
        for (range, mark) in [(0..320, true), (320..374, false), (374..500, true)] {
            assert!(range.into_iter().all(|p| image.level(p) == mark));
        }
    }

    #[test]
    fn overwrite_extension_and_capacity() {
        let mut tape = blank(204);
        fill(&mut tape, 0..200, true);
        fill(&mut tape, 50..100, false);
        assert!((0..200).all(|p| tape.level(p) != (50..100).contains(&p)));
        assert_eq!(tape.len(), 200);
        for position in 190..210 {
            assert_eq!(tape.write(position, false), position < 204);
        }
        assert_eq!(tape.len(), 204);

        let mut tape = blank(1_000);
        fill(&mut tape, 0..200, true);
        fill(&mut tape, 190..210, false);
        assert_eq!(tape.len(), 210);
        assert!(tape.traverse(299));
        assert_eq!(tape.len(), 300);
        assert!((210..300).all(|p| tape.level(p)));
    }

    #[test]
    fn the_launch_capacity_is_a_side_or_the_source() {
        let positions = (1_800 * UNIT_DEN).div_ceil(112);
        assert_eq!(SIDE_CAPACITY, positions);
        assert_eq!(bytes(SIDE_CAPACITY), 7_191_051);
    }

    #[test]
    fn read_only_tapes_have_no_block() {
        let image = TapeImage::parse(b"FUJI\0\0\0\0").unwrap();
        let mut tape = Tape::new(ID, Some(image), None, true);
        assert!(!tape.writable());
        assert!(!tape.write(0, false));
        assert!(!tape.traverse(0));
        assert_eq!(tape.save(&[0; 32]), None);
        assert_eq!(tape.export_cas(), {
            // Two seconds of mark.
            let mut file = b"FUJI\0\0\0\0".to_vec();
            let mut chunk = Chunk::default();
            chunk.run(&mut file, true, 63_920);
            chunk.finish(&mut file);
            file
        });
    }

    #[test]
    fn saved_revisions_are_exact_and_bound() {
        let audio: Arc<[i16]> = vec![8192; 100].into();
        let mount = || Tape::with_capacity(ID, None, Some(audio.clone()), 1_000, false);
        let mut tape = mount();
        fill(&mut tape, 0..21, false);
        assert!(tape.traverse(3));
        let saved = tape.save(&[7; 32]).unwrap();
        let mut loaded = mount();
        loaded.load(&[7; 32], &saved).unwrap();
        assert_eq!(loaded.state(), tape.state());
        assert_eq!((loaded.audio(3), loaded.audio(4)), (0, 8192));
        assert!((0..21).all(|p| !loaded.level(p)));
        assert_eq!(
            mount().load(&[8; 32], &saved),
            Err(DeltaError::IdentityMismatch)
        );
        assert_eq!(
            mount().load(&[7; 32], &saved[..saved.len() - 1]),
            Err(DeltaError::Malformed)
        );
    }

    #[test]
    fn export_keeps_long_runs_and_never_grows() {
        // A run past one u16 duration, and many short ones past one chunk.
        let mut tape = blank(400_000);
        fill(&mut tape, 0..250_000, true);
        for position in 250_000..400_000 {
            assert!(tape.write(position, position / 4 % 2 == 0));
        }
        let image = TapeImage::parse(&tape.export_cas()).unwrap();
        assert!(image.samples() <= 400_000 + 63_920);
        assert!((0..249_990).all(|p| image.level(p)));
    }

    #[test]
    fn a_tape_starting_in_mark_reads_back() {
        let mut tape = blank(2_000);
        fill(&mut tape, 0..1_000, true);
        fill(&mut tape, 1_000..1_100, false);
        fill(&mut tape, 1_100..2_000, true);
        let image = TapeImage::parse(&tape.export_cas()).unwrap();
        assert!((2..998).all(|p| image.level(p)));
        assert!((1_002..1_098).all(|p| !image.level(p)));
        assert!((1_102..1_998).all(|p| image.level(p)));
    }
}
