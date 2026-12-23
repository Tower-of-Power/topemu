// SPDX-License-Identifier: MPL-2.0
//! The music data: one sample pack, one instrument pack and up to 32 songs.
//! The formats are described in the parent module.

use alloc::{boxed::Box, vec::Vec};
use core::fmt;

use sha2::{Digest, Sha256};

use super::pitch;

pub const SONGS: usize = 32;
pub const TRACKS: usize = 16;

const MAX_SAMPLES: u32 = 256;
const MAX_SAMPLE_LEN: u32 = 32_768;
const HEADER: usize = 8;
const SAMPLE_ENTRY: usize = 16;
const INSTRUMENT_ENTRY: usize = 12;
const TRACK_ENTRY: usize = 5;

/// The board that carries the device. It decides where the port answers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Board {
    /// SOUPER and SUBPAR.
    #[default]
    Souper = 0,
    /// SUBLET, the board of the retail cartridges.
    Sublet = 1,
}

impl Board {
    /// Whether a write at this address reaches the command port.
    #[must_use]
    pub const fn selects(self, address: u16) -> bool {
        address & 7 == 7
            && match self {
                Self::Souper => address >= 0x8000,
                Self::Sublet => address & 0xc080 == 0x8000,
            }
    }
}

/// One of the three kinds of chunk.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Chunk {
    Samples,
    Instruments,
    Song(u8),
}

/// Why music data is refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MusicError {
    /// The chunk does not start with its four letters.
    Signature(Chunk),
    /// The chunk ends inside its header or directory.
    Truncated(Chunk),
    /// More samples than the format allows.
    TooManySamples(u32),
    /// More songs than a command can name.
    TooManySongs(usize),
    /// A directory entry points outside its chunk, or names a sample that is
    /// longer than the format allows.
    Entry { chunk: Chunk, entry: u32 },
}

impl fmt::Display for Chunk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Samples => f.write_str("sample pack"),
            Self::Instruments => f.write_str("instrument pack"),
            Self::Song(number) => write!(f, "song {number}"),
        }
    }
}

impl fmt::Display for MusicError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Signature(chunk) => write!(f, "the {chunk} has the wrong signature"),
            Self::Truncated(chunk) => write!(f, "the {chunk} is cut short"),
            Self::TooManySamples(count) => {
                write!(f, "the sample pack has {count} samples, at most 256 fit")
            }
            Self::TooManySongs(count) => write!(f, "{count} songs, at most 32 fit"),
            Self::Entry { chunk, entry } => {
                write!(f, "entry {entry} of the {chunk} is out of range")
            }
        }
    }
}

impl core::error::Error for MusicError {}

#[derive(Clone, Copy)]
pub(super) struct Sample {
    start: u32,
    pub(super) len: u32,
    /// Step of a note divided by its frequency (§10 of the parent module).
    pub(super) ratio: u64,
}

#[derive(Clone, Copy)]
pub(super) struct Instrument {
    pub(super) sample: u32,
    pub(super) script: u32,
    pub(super) release: u32,
}

/// Checked music data. It is immutable for the life of a console.
#[derive(Clone)]
pub struct Music {
    board: Board,
    sample_pack: Box<[u8]>,
    instrument_pack: Box<[u8]>,
    songs: Box<[Box<[u8]>]>,
    samples: Box<[Sample]>,
}

impl Music {
    /// Check the chunks. An empty song slot is allowed and plays silence.
    ///
    /// # Errors
    /// Refuses a missing signature, a truncated chunk, too many samples or
    /// songs, and directory entries that point outside their chunk.
    pub fn new(
        board: Board,
        sample_pack: &[u8],
        instrument_pack: &[u8],
        songs: &[&[u8]],
    ) -> Result<Self, MusicError> {
        let samples = samples(sample_pack)?;
        check_instruments(instrument_pack)?;
        if songs.len() > SONGS {
            return Err(MusicError::TooManySongs(songs.len()));
        }
        for (number, song) in (0..).zip(songs) {
            if !song.is_empty() {
                check_song(Chunk::Song(number), song)?;
            }
        }
        Ok(Self {
            board,
            sample_pack: sample_pack.into(),
            instrument_pack: instrument_pack.into(),
            songs: songs.iter().map(|&song| Box::from(song)).collect(),
            samples,
        })
    }

    #[must_use]
    pub const fn board(&self) -> Board {
        self.board
    }

    /// Hash and total length of everything that changes playback, for the
    /// media identity of a savestate.
    #[must_use]
    pub fn identity(&self) -> ([u8; 32], u64) {
        let mut hash = Sha256::new();
        hash.update(b"BupChip music v1");
        hash.update([self.board as u8]);
        let mut total = 0;
        let chunks = [&self.sample_pack, &self.instrument_pack];
        for chunk in chunks.into_iter().chain(self.songs.iter()) {
            let len = chunk.len() as u64;
            hash.update(len.to_le_bytes());
            hash.update(chunk);
            total += len;
        }
        (hash.finalize().into(), total)
    }

    pub(super) fn sample(&self, number: u32) -> Option<&Sample> {
        self.samples.get(usize::try_from(number).ok()?)
    }

    /// One byte of a sample. An index past its end reads the bytes that
    /// follow in the pack, and 0 after the pack.
    pub(super) fn sample_byte(&self, sample: &Sample, index: u32) -> i8 {
        sample
            .start
            .checked_add(index)
            .and_then(|at| self.sample_pack.get(usize::try_from(at).ok()?))
            .map_or(0, |&byte| i8::from_le_bytes([byte]))
    }

    pub(super) fn instrument(&self, number: u8) -> Option<Instrument> {
        let pack = &self.instrument_pack;
        if u32::from(number) >= u32_at(pack, 4)? {
            return None;
        }
        let at = HEADER + usize::from(number) * INSTRUMENT_ENTRY;
        Some(Instrument {
            sample: u32_at(pack, at)?,
            script: u32_at(pack, at + 4)?,
            release: u32_at(pack, at + 8)?,
        })
    }

    pub(super) fn instrument_scripts(&self) -> &[u8] {
        &self.instrument_pack
    }

    /// The song's bytes. An empty or absent slot has none.
    pub(super) fn song(&self, number: u8) -> Option<&[u8]> {
        self.songs
            .get(usize::from(number))
            .map(|song| &**song)
            .filter(|song| !song.is_empty())
    }
}

/// Priority and script start of one song track, if the song has it.
pub(super) fn track(song: &[u8], number: usize) -> Option<(i8, u32)> {
    if number >= usize::try_from(u32_at(song, 4)?).ok()? {
        return None;
    }
    let at = HEADER + number * TRACK_ENTRY;
    Some((i8::from_le_bytes([*song.get(at)?]), u32_at(song, at + 1)?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let field = bytes.get(at..)?.first_chunk()?;
    Some(u32::from_le_bytes(*field))
}

fn count(chunk: Chunk, bytes: &[u8], letters: [u8; 4]) -> Result<u32, MusicError> {
    if !bytes.starts_with(&letters) {
        return Err(MusicError::Signature(chunk));
    }
    u32_at(bytes, 4).ok_or(MusicError::Truncated(chunk))
}

/// The directory of `count` entries of `size` bytes.
fn directory(chunk: Chunk, bytes: &[u8], count: u32, size: usize) -> Result<&[u8], MusicError> {
    usize::try_from(count)
        .ok()
        .and_then(|count| count.checked_mul(size))
        .and_then(|len| bytes.get(HEADER..)?.get(..len))
        .ok_or(MusicError::Truncated(chunk))
}

fn inside(bytes: &[u8], start: u32) -> bool {
    usize::try_from(start).is_ok_and(|start| start < bytes.len())
}

fn samples(pack: &[u8]) -> Result<Box<[Sample]>, MusicError> {
    let chunk = Chunk::Samples;
    let count = count(chunk, pack, *b"CSMP")?;
    if count > MAX_SAMPLES {
        return Err(MusicError::TooManySamples(count));
    }
    let directory = directory(chunk, pack, count, SAMPLE_ENTRY)?;
    let mut samples = Vec::with_capacity(directory.len() / SAMPLE_ENTRY);
    for (entry, bytes) in (0..).zip(directory.chunks_exact(SAMPLE_ENTRY)) {
        let field = |at| u32_at(bytes, at).unwrap_or_default();
        let (start, len) = (field(0), field(4));
        let end = u64::from(start) + u64::from(len);
        if len > MAX_SAMPLE_LEN || end > pack.len() as u64 {
            return Err(MusicError::Entry { chunk, entry });
        }
        samples.push(Sample {
            start,
            len,
            ratio: pitch::ratio(field(8), field(12)),
        });
    }
    Ok(samples.into())
}

fn check_instruments(pack: &[u8]) -> Result<(), MusicError> {
    let chunk = Chunk::Instruments;
    let count = count(chunk, pack, *b"CINS")?;
    let directory = directory(chunk, pack, count, INSTRUMENT_ENTRY)?;
    for (entry, bytes) in (0..).zip(directory.chunks_exact(INSTRUMENT_ENTRY)) {
        if !u32_at(bytes, 4).is_some_and(|script| inside(pack, script)) {
            return Err(MusicError::Entry { chunk, entry });
        }
    }
    Ok(())
}

fn check_song(chunk: Chunk, song: &[u8]) -> Result<(), MusicError> {
    // Tracks after the 16th are ignored, and so are their entries.
    let count = count(chunk, song, *b"CMUS")?.min(16);
    directory(chunk, song, count, TRACK_ENTRY)?;
    for (entry, number) in (0..count).zip(0..) {
        let (priority, script) = track(song, number).ok_or(MusicError::Truncated(chunk))?;
        if priority != 0 && !inside(song, script) {
            return Err(MusicError::Entry { chunk, entry });
        }
    }
    Ok(())
}
