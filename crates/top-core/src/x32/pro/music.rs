// SPDX-License-Identifier: MPL-2.0
//! `VBlank` command queue and resident PCM (ram-carts.md §5, single-source F).

use alloc::{boxed::Box, sync::Arc, vec::Vec};
use sha2::{Digest, Sha256};
use top_state::pod_struct;

use super::ProLoadError;

const SAMPLE_RATE: u64 = 44_100;
const MAX_FRAMES: usize = 512 * 1024 * 1024 / size_of::<[i16; 2]>();

/// A numbered CUE entry. Data tracks have an empty sample slice.
pub struct Track {
    pub number: u8,
    pub samples: Box<[[i16; 2]]>,
}

#[derive(Clone)]
pub struct MusicPack {
    tracks: Arc<[Track]>,
    identity: [u8; 32],
}

impl MusicPack {
    /// Prepare a unique numbered track table within the resident PCM budget.
    ///
    /// # Errors
    /// Refuses empty, duplicate, out-of-range or oversized track tables.
    pub fn new(mut tracks: Vec<Track>) -> Result<Self, ProLoadError> {
        tracks.sort_unstable_by_key(|t| t.number);
        if tracks.is_empty()
            || tracks.iter().any(|t| !(1..=99).contains(&t.number))
            || tracks.windows(2).any(|p| p[0].number == p[1].number)
            || tracks
                .iter()
                .fold(0_usize, |n, t| n.saturating_add(t.samples.len()))
                > MAX_FRAMES
        {
            return Err(ProLoadError::InvalidMusicPack);
        }
        let mut hash = Sha256::new();
        hash.update(b"32X PRO MD+ tracks v1");
        for track in &tracks {
            hash.update([track.number]);
            hash.update((track.samples.len() as u64).to_le_bytes());
            for pair in &track.samples {
                hash.update(pair[0].to_le_bytes());
                hash.update(pair[1].to_le_bytes());
            }
        }
        Ok(Self {
            tracks: tracks.into(),
            identity: hash.finalize().into(),
        })
    }

    pub(super) const fn identity(&self) -> [u8; 32] {
        self.identity
    }

    fn track(&self, number: u8) -> Option<&[[i16; 2]]> {
        self.tracks
            .iter()
            .find(|t| t.number == number && !t.samples.is_empty())
            .map(|t| &*t.samples)
    }
}

#[derive(Clone, Copy, Default)]
struct Cursor {
    track: u8,
    position: u32,
    repeat: bool,
}
pod_struct!(Cursor { 1 => track: u8, 2 => position: u32, 3 => repeat: bool });

#[derive(Clone, Copy, Default)]
struct Block {
    start: u64,
    track: u8,
    from: u32,
    count: u16,
}
pod_struct!(Block { 1 => start: u64, 2 => track: u8, 3 => from: u32, 4 => count: u16 });

#[derive(Clone, Copy, Default)]
pub(super) struct State {
    open: bool,
    queue: [Option<u16>; 2],
    active: Option<Cursor>,
    paused: Option<Cursor>,
    block: Option<Block>,
    prior_block: Option<Block>,
    boundary: u64,
    fraction: u32,
}
pod_struct!(State {
    1 => open: bool, 2 => queue: [Option<u16>; 2], 3 => active: Option<Cursor>,
    4 => paused: Option<Cursor>, 5 => block: Option<Block>, 6 => fraction: u32,
    7 => prior_block: Option<Block>, 8 => boundary: u64,
});

impl State {
    pub(super) fn valid(self, pack: Option<&MusicPack>) -> bool {
        if pack.is_none() {
            return !self.open
                && self.queue == [None; 2]
                && self.active.is_none()
                && self.paused.is_none()
                && self.block.is_none()
                && self.prior_block.is_none()
                && self.boundary == 0
                && self.fraction == 0;
        }
        let pack = pack.unwrap();
        self.fraction < 59_923
            && (self.queue[1].is_none() || self.queue[0].is_some())
            && [self.active, self.paused].into_iter().flatten().all(|c| {
                pack.track(c.track)
                    .is_some_and(|s| (c.position as usize) < s.len())
            })
            && self.block.is_none_or(|b| b.start == self.boundary)
            && self.prior_block.is_none_or(|b| b.start <= self.boundary)
            && [self.block, self.prior_block]
                .into_iter()
                .flatten()
                .all(|b| {
                    b.count <= 888
                        && pack
                            .track(b.track)
                            .is_some_and(|s| b.from as usize + usize::from(b.count) <= s.len())
                })
    }

    pub(super) fn reset(&mut self) {
        *self = Self {
            paused: self.paused,
            ..Self::default()
        };
    }

    pub(super) fn read(self, offset: u32) -> Option<u16> {
        if !self.open {
            return None;
        }
        match offset {
            0x03_f7f6 => Some(0x5241),
            0x03_f7f8 => Some(0x5445),
            0x03_f7fc | 0x03_f800..=0x03_fffe => Some(0),
            0x03_f7fe => Some(if self.queue[0].is_some() { 0xffff } else { 0 }),
            _ => None,
        }
    }

    pub(super) fn write(&mut self, offset: u32, value: u16) {
        if offset == 0x03_f7fa {
            self.open = value == 0xcd54;
        } else if offset == 0x03_f7fe
            && self.open
            && let Some(slot) = self.queue.iter_mut().find(|v| v.is_none())
        {
            *slot = Some(value);
        }
    }

    pub(super) fn vblank(&mut self, pack: &MusicPack, pal: bool, at: u64) {
        if let Some(command) = self.queue[0] {
            self.queue = [self.queue[1], None];
            let [op, track] = command.to_be_bytes();
            match op {
                0x11 | 0x12 => {
                    self.active = pack.track(track).map(|_| Cursor {
                        track,
                        position: 0,
                        repeat: op == 0x12,
                    });
                    if self.active.is_some() {
                        self.paused = None;
                    }
                }
                0x13 => self.paused = self.active.take(),
                0x14 => {
                    if let Some(paused) = self.paused.take() {
                        self.active = Some(paused);
                    }
                }
                _ => {}
            }
        }
        let frequency = if pal { 49_701 } else { 59_923 };
        let samples = 44_100_000 + self.fraction;
        let budget = samples / frequency;
        self.fraction = samples % frequency;
        self.prior_block = self.block.take();
        self.boundary = at;
        if let Some(mut cursor) = self.active {
            let from = cursor.position;
            let len = u32::try_from(pack.track(cursor.track).unwrap().len()).unwrap();
            let count = budget.min(len - from);
            self.block = Some(Block {
                start: at,
                track: cursor.track,
                from,
                count: u16::try_from(count).unwrap(),
            });
            cursor.position += count;
            self.active = if cursor.position != len {
                Some(cursor)
            } else if cursor.repeat {
                cursor.position = 0;
                Some(cursor)
            } else {
                None
            };
        }
    }

    pub(super) fn sample(self, pack: &MusicPack, pal: bool, at: u64) -> [i16; 2] {
        let block = if at >= self.boundary {
            self.block
        } else {
            self.prior_block
        };
        let Some(block) = block else { return [0; 2] };
        let hz = super::master_hz(pal);
        let sample = at.saturating_sub(block.start).saturating_mul(SAMPLE_RATE) / hz;
        if at < block.start || sample >= u64::from(block.count) {
            return [0; 2];
        }
        pack.track(block.track)
            .and_then(|pcm| pcm.get(block.from as usize + usize::try_from(sample).unwrap()))
            .copied()
            .unwrap_or([0; 2])
    }
}
