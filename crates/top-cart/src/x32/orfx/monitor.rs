// SPDX-License-Identifier: MPL-2.0
//! ORDBG keeps its own key and records accesses independently from ORFX.

use alloc::{vec, vec::Vec};

#[derive(Default)]
pub(super) struct Monitor {
    active: bool,
    high: [u16; 16],
    key: usize,
    since: u64,
    activity: u64,
    frame: Option<u64>,
    stall: Option<u64>,
    frozen: bool,
    latched: u16,
    scratch: [u16; 16],
    stats: Stats,
    post: u16,
    posts: [[u16; 4]; 32],
    trail: u16,
    records: Vec<[u16; 4]>,
    last_write: u32,
    data: u16,
    resets: u16,
    control: u16,
}

#[derive(Default)]
struct Stats {
    reads: u32,
    writes: u32,
    changes: u16,
    area: u16,
    frames: u32,
    interval: u16,
    min: Option<u16>,
    max: u16,
    stalls: u16,
    longest: u16,
    posts: u16,
    code: u16,
    counts: [u16; 8],
}

fn half(value: u32, index: usize) -> u16 {
    let [a, b, c, d] = value.to_be_bytes();
    if index & 1 == 0 {
        u16::from_be_bytes([a, b])
    } else {
        u16::from_be_bytes([c, d])
    }
}

fn duration(now: u64, then: u64) -> u16 {
    u16::try_from(now.saturating_sub(then) / 1000).unwrap_or(u16::MAX)
}

impl Monitor {
    pub(super) fn new(resets: u16) -> Self {
        Self {
            resets,
            records: vec![[0; 4]; 128],
            ..Self::default()
        }
    }

    pub(super) fn reset(&mut self) {
        *self = Self::new(self.resets.wrapping_add(1));
    }

    pub(super) fn access(&mut self, offset: u32, banks: [u8; 8], write: Option<u16>, now: u64) {
        if (0x3e_0000..=0x3e_ffff).contains(&offset) {
            return;
        }
        if offset >= 0xa1_3000 {
            if (0xa1_30f0..=0xa1_30ff).contains(&offset) {
                self.stats.changes = self.stats.changes.wrapping_add(1);
                if offset & !1 == 0xa1_30f0 {
                    self.control = write.unwrap_or_default();
                }
            }
            return;
        }
        let window = usize::try_from((offset >> 19) & 7).unwrap();
        let physical = (u32::from(banks[window]) << 19) | (offset & 0x7_ffff);
        self.activity = now;
        self.check_stall(now);
        self.stats.counts[window] = self.stats.counts[window].wrapping_add(1);
        if let Some(data) = write {
            self.last_write = physical;
            self.data = data;
            self.stats.writes = self.stats.writes.wrapping_add(1);
        } else {
            self.stats.reads = self.stats.reads.wrapping_add(1);
        }
        if !self.frozen && self.stall.is_none() {
            let tag = u32::from(write.is_some()) << 31 | (offset & 0x38_0000) << 5 | physical;
            let tick = u32::try_from(now.wrapping_mul(50) & 0xffff_ffff).unwrap();
            self.records[usize::from(self.trail)] =
                [half(tag, 0), half(tag, 1), half(tick, 0), half(tick, 1)];
            self.trail = (self.trail + 1) & 127;
        }
    }

    fn check_stall(&mut self, now: u64) {
        if self
            .frame
            .is_some_and(|then| now.saturating_sub(then) >= 2_000_000)
        {
            self.stall.get_or_insert(now);
        }
    }

    fn status(&self) -> u16 {
        0xa000
            | (u16::from(self.frame.is_some()) << 3)
            | (u16::from(self.stall.is_some()) << 2)
            | (u16::from(self.frozen) << 1)
            | u16::from(self.active)
            | (u16::try_from(self.key).unwrap() << 8)
    }

    pub(super) fn command(&mut self, addr: u16, now: u64) {
        self.check_stall(now);
        if (0x9000..=0x9fff).contains(&addr) {
            self.key = super::advance(self.key, u32::from(addr), [0x9246, 0x98ac, 0x9f12]);
            if self.key == 3 {
                self.since = now;
                self.active = true;
                self.key = 0;
            }
            return;
        }
        if !self.active {
            return;
        }
        self.stats.area = self.stats.area.wrapping_add(1);
        let byte = addr >> 1 & 255;
        match addr {
            0xa000..=0xa1ff => self.latched = byte << 8,
            0xa200..=0xa3ff => {
                self.stats.code = self.latched | byte;
                self.stats.posts = self.stats.posts.wrapping_add(1);
                let ms = u32::try_from((now / 1000) & 0xffff_ffff).unwrap();
                self.posts[usize::from(self.post)] = [
                    self.stats.code,
                    half(self.stats.frames, 1),
                    half(ms, 0),
                    half(ms, 1),
                ];
                self.post = (self.post + 1) & 31;
            }
            0xa400 => {
                self.stats.frames = self.stats.frames.wrapping_add(1);
                if let Some(then) = self.frame.replace(now) {
                    let dt = u16::try_from(now.saturating_sub(then) / 20).unwrap_or(u16::MAX);
                    self.stats.interval = dt;
                    self.stats.min = Some(dt.min(self.stats.min.unwrap_or(u16::MAX)));
                    self.stats.max = dt.max(self.stats.max);
                }
                if let Some(then) = self.stall.take() {
                    self.stats.stalls = self.stats.stalls.wrapping_add(1);
                    self.stats.longest = self.stats.longest.max(duration(now, then));
                }
            }
            0xa402 => {
                self.stats = Stats::default();
                self.frame = None;
                self.stall = None;
            }
            0xa404 => self.frozen = true,
            0xa406 => {
                self.frozen = false;
                self.trail = 0;
            }
            0xb000..=0xcfff => self.high[usize::from((addr - 0xb000) >> 9)] = byte << 8,
            0xd000..=0xefff => {
                let slot = usize::from((addr - 0xd000) >> 9);
                self.scratch[slot] = self.high[slot] | byte;
            }
            _ => {}
        }
    }

    pub(super) fn peek(&self, addr: u16, now: u64, banks: [u8; 8], controls: u8) -> Option<u16> {
        if !self.active {
            return None;
        }
        if addr >= 0x8000 {
            return Some(self.status());
        }
        let i = usize::from((addr >> 1) & 0x7ff);
        Some(match i {
            0 => 0x4f52,
            1 => 0x4442,
            2 => 1,
            3 => self.status(),
            4 | 5 => half(u32::try_from((now / 1000) & 0xffff_ffff).unwrap(), i),
            6 | 7 => half(self.stats.reads, i),
            8..=15 => u16::from(banks[i - 8]),
            16 => self.control,
            17 => self.stats.changes,
            18 => self.resets,
            19 => u16::from(controls & crate::x32::WRITE_ENABLE != 0),
            20 | 21 => half(self.stats.writes, i),
            22 | 23 => half(self.last_write, i),
            24 => self.data,
            25 => self.stats.area,
            26 | 27 => half(self.stats.frames, i),
            28 => self.stats.interval,
            29 => self.stats.min.unwrap_or(u16::MAX),
            30 => self.stats.max,
            31 => self.frame.map_or(0, |then| duration(now, then)),
            32 => duration(now, self.activity),
            33 => self.stats.stalls,
            34 => self.stats.longest,
            35 => self.stats.posts,
            36 => self.stats.code,
            37 => self.post,
            38 => self.trail,
            41 => duration(now, self.since),
            48..=55 => self.stats.counts[i - 48],
            64..=79 => self.scratch[i - 64],
            0x200..=0x27f => self.posts[(i - 0x200) / 4][i % 4],
            0x400..=0x5ff => self.records[(i - 0x400) / 4][i % 4],
            _ => 0,
        })
    }
}
