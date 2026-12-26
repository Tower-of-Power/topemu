// SPDX-License-Identifier: MPL-2.0
//! Board-owned Game Pak opcode stream (board notes 8–10).
//!
//! **Proved.** [`Prefetch::advance_rom`] replaces repeated [`Prefetch::step`]
//! only for an enabled stream reading an uninterrupted range of plain ROM.
//! The first entry expires after the outstanding countdown (one clock for
//! a credited entry), later entries one duty apart, up to capacity. Only
//! the last ARM low beat and the last cartridge address survive the run.
//! A rejected range leaves both latches and the entire stream untouched
//! for the caller to step. Single-edge runs always use the model.

use top_bus::Size;
use top_state::Pod;

#[derive(Clone, Copy, Pod)]
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
pub struct Prefetch {
    #[id(1)]
    words: [u32; 8],
    #[id(2)]
    pub head: u32,
    #[id(3)]
    pub fill: u32,
    #[id(4)]
    index: u8,
    #[id(5)]
    pub count: u8,
    #[id(6)]
    duty: u8,
    #[id(7)]
    pub remaining: u8,
    #[id(8)]
    pub width: u8,
    #[id(9)]
    low: u16,
    #[id(10)]
    pub force_n: bool,
}

/// One cartridge halfword of the entry at `addr`.
#[derive(Clone, Copy)]
pub struct PrefetchRead {
    pub addr: u32,
    pub size: Size,
    /// Halfword within the entry.
    pub index: u8,
    /// Clocks since the read began.
    pub clocks: u8,
}

impl Prefetch {
    /// Empty buffer with no stream, as WAITCNT resets with prefetch disabled.
    pub const COLD: Self = Self {
        // `count` says how many words are valid.
        words: [0; 8],
        index: 0,
        count: 0,
        // [`Self::arm`] sets the stream. Width zero marks it stopped.
        head: 0,
        fill: 0,
        duty: 0,
        remaining: 0,
        width: 0,
        low: 0,
        force_n: false,
    };

    const fn capacity(&self) -> u8 {
        if self.width == 4 { 4 } else { 8 }
    }

    pub fn arm(&mut self, addr: u32, size: Size, duty: u8) {
        *self = Self {
            head: addr,
            fill: addr,
            duty,
            remaining: duty,
            width: size as u8,
            ..Self::COLD
        };
    }

    pub fn stop(&mut self, in_rom: bool, thumb: bool) -> u8 {
        let extra = u8::from(
            in_rom
                && self.width != 0
                && (self.remaining == 1 || !thumb && self.remaining == self.duty / 2 + 1),
        );
        *self = Self {
            force_n: self.force_n,
            ..Self::COLD
        };
        extra
    }

    pub fn wait(&self, addr: u32, size: Size) -> Option<u8> {
        if self.width != size as u8 {
            None
        } else if self.count != 0 && addr == self.head {
            Some(1)
        } else if self.remaining > 0 && addr == self.fill {
            Some(self.remaining)
        } else {
            None
        }
    }

    pub fn take(&mut self, addr: u32) -> Option<u32> {
        let width = u32::from(self.width);
        if self.count == 0 || width == 0 {
            return None;
        }
        let consumed = if addr == self.head {
            1
        } else {
            let delta = addr.wrapping_sub(self.head);
            if delta % width != 0 || delta / width >= u32::from(self.count) {
                return None;
            }
            u8::try_from(delta / width + 1).ok()?
        };
        let result = self.words[usize::from((self.index + consumed - 1) & 7)];
        self.index = (self.index + consumed) & 7;
        self.head = addr.wrapping_add(width);
        self.count -= consumed;
        Some(result)
    }

    /// Clocks on which [`Self::step`] only counts down, before one that
    /// reads the cartridge.
    pub const fn countdown(&self) -> u64 {
        let clocks = if self.width == 0 || self.remaining == 0 && self.count >= self.capacity() {
            return u64::MAX;
        } else if self.width == 4 && self.remaining > self.duty / 2 {
            self.remaining - self.duty / 2
        } else {
            self.remaining
        };
        clocks.saturating_sub(1) as u64
    }

    /// Run `clocks` steps, at most [`Self::countdown`].
    pub fn skip(&mut self, clocks: u64) {
        if self.remaining != 0 {
            self.remaining -= u8::try_from(clocks).unwrap_or(self.remaining);
        }
    }

    /// Run an enabled stream on a plain image. Return false to retry with
    /// [`Self::step`] if any beat needs the cartridge or a window wrap.
    pub fn advance_rom(&mut self, clocks: u64, rom: &[u8], latch: &mut u32) -> bool {
        let capacity = self.capacity();
        if clocks == 0 || self.width == 0 || self.count == capacity && self.remaining == 0 {
            return true;
        }
        if self.duty < 2 || self.count >= capacity || self.fill & 1 != 0 {
            return false;
        }
        // Even eight entries at the longest duty (18) fit in 144 clocks.
        let elapsed = u8::try_from(clocks).unwrap_or(u8::MAX);
        let first = self.remaining.max(1);
        let free_slots = capacity - self.count;
        let (completed, remaining) = match elapsed.cmp(&first) {
            core::cmp::Ordering::Less => (0, first - elapsed),
            core::cmp::Ordering::Equal => (1, if free_slots == 1 { 0 } else { self.duty }),
            core::cmp::Ordering::Greater => {
                let tail = elapsed - first;
                let count = 1 + tail / self.duty;
                if count >= free_slots {
                    (free_slots, 0)
                } else {
                    (count, self.duty - tail % self.duty)
                }
            }
        };
        let arm = self.width == 4;
        let half = self.duty / 2;
        let low_pending = arm && remaining != 0 && remaining <= half;
        if completed == 0 && !(low_pending && self.remaining > half) {
            self.remaining = remaining;
            return true;
        }

        let bytes = u32::from(completed) * u32::from(self.width);
        let needed = bytes + 2 * u32::from(low_pending);
        let start = self.fill & 0x01ff_ffff;
        let end = start + needed;
        if !(0x0800_0000..0x0e00_0000).contains(&self.fill) || end > 0x0200_0000 {
            return false;
        }
        let Some(run) = rom.get(start as usize..end as usize) else {
            return false;
        };
        let mut slot = self.index + self.count;
        if arm {
            let mut words = run.chunks_exact(4);
            for word in &mut words {
                // A previously sampled low beat can differ from the image.
                // A credited refill reads both halves without touching low.
                let low = if self.remaining == 0 {
                    u16::from_le_bytes([word[0], word[1]])
                } else {
                    if self.remaining > half {
                        self.low = u16::from_le_bytes([word[0], word[1]]);
                    }
                    self.low
                };
                let high = u16::from_le_bytes([word[2], word[3]]);
                self.words[usize::from(slot & 7)] = u32::from(low) | (u32::from(high) << 16);
                self.remaining = self.duty;
                slot += 1;
            }
            if let &[a, b] = words.remainder() {
                self.low = u16::from_le_bytes([a, b]);
            }
        } else {
            for pair in run.chunks_exact(2) {
                let value = u16::from_le_bytes([pair[0], pair[1]]);
                self.words[usize::from(slot & 7)] = u32::from(value);
                slot += 1;
            }
        }
        self.fill += bytes;
        self.count += completed;
        self.remaining = remaining;
        *latch = (end >> 1) & 0x00ff_ffff;
        true
    }

    pub fn step(&mut self, enabled: bool, mut read: impl FnMut(PrefetchRead) -> u16) {
        if self.width == 0 {
            return;
        }
        // The reference keeps an expired stream credited on subsequent
        // clocks. Refill the newly exposed slot without adding a fresh duty.
        if self.remaining == 0 {
            if self.count < self.capacity() {
                let value = self.read_opcode(&mut read);
                self.push(value, enabled);
            }
            return;
        }
        self.remaining -= 1;
        if self.width == 4 && self.remaining == self.duty / 2 {
            self.low = read(self.halfword(0, self.duty - self.duty / 2));
        }
        if self.remaining == 0 {
            let value = if self.width == 4 {
                u32::from(self.low) | (u32::from(read(self.halfword(1, self.duty / 2))) << 16)
            } else {
                u32::from(read(self.halfword(0, self.duty)))
            };
            self.push(value, enabled);
        }
    }

    const fn halfword(&self, index: u8, clocks: u8) -> PrefetchRead {
        PrefetchRead {
            addr: self.fill,
            size: if self.width == 4 {
                Size::Long
            } else {
                Size::Word
            },
            index,
            clocks,
        }
    }

    fn read_opcode(&self, read: &mut impl FnMut(PrefetchRead) -> u16) -> u32 {
        let low = u32::from(read(self.halfword(0, 0)));
        if self.width == 4 {
            low | (u32::from(read(self.halfword(1, 0))) << 16)
        } else {
            low
        }
    }

    fn push(&mut self, value: u32, enabled: bool) {
        self.words[usize::from((self.index + self.count) & 7)] = value;
        self.count += 1;
        self.fill = self.fill.wrapping_add(u32::from(self.width));
        if self.count < self.capacity() && enabled {
            self.remaining = self.duty;
        }
    }

    pub fn valid(self) -> bool {
        matches!(self.width, 0 | 2 | 4)
            && self.duty <= 18
            && self.remaining <= self.duty
            && self.index < 8
            && self.count <= self.capacity()
            && self.fill
                == self
                    .head
                    .wrapping_add(u32::from(self.width) * u32::from(self.count))
            && (self.width != 0 || self.count == 0 && self.duty == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::{Prefetch, Size};

    #[test]
    fn plain_rom_runs_match_every_prefetch_clock() {
        let rom: [u8; 64] = core::array::from_fn(|i| i.to_le_bytes()[0].wrapping_mul(37));
        for size in [Size::Word, Size::Long] {
            for duty in 2..=18 {
                let mut start = Prefetch::COLD;
                start.arm(0x0a00_0020, size, duty);
                start.words = [0xfeed_beef; 8];
                start.low = 0xcafe;
                start.force_n = true;
                for count in 0..=start.capacity() {
                    start.count = count;
                    start.head = start.fill - u32::from(count) * u32::from(start.width);
                    start.index = (7 - duty % 8 + count) & 7;
                    let last = if count == start.capacity() { 0 } else { duty };
                    for remaining in 0..=last {
                        start.remaining = remaining;
                        compare_run(start, &rom);
                    }
                }
            }
        }
    }

    fn compare_run(start: Prefetch, rom: &[u8]) {
        let mut model = start;
        let mut latch = 0x1234;
        for clocks in 0..=145 {
            let mut run = start;
            let mut address = 0x1234;
            assert!(run.advance_rom(clocks, rom, &mut address));
            assert_eq!((run, address), (model, latch), "{start:?} + {clocks}");
            model.step(true, |read| {
                let offset = (read.addr & 0x01ff_ffff) + 2 * u32::from(read.index);
                latch = offset / 2 + 1;
                let i = offset as usize;
                u16::from_le_bytes([rom[i], rom[i + 1]])
            });
        }
        let mut run = start;
        let mut address = 0x1234;
        assert!(run.advance_rom(u64::MAX, rom, &mut address));
        assert_eq!((run, address), (model, latch));
    }

    #[test]
    fn rejected_prefetch_runs_leave_both_latches_untouched() {
        for addr in [0x0800_0004, 0x09ff_fffe, 0x0e00_0000, 0x0800_0001] {
            let mut stream = Prefetch::COLD;
            stream.arm(addr, Size::Long, 4);
            let saved = stream;
            let mut latch = 7;
            // The first complete word fits at offset four, the next beat does not.
            assert!(!stream.advance_rom(6, &[1; 8], &mut latch));
            assert_eq!((stream, latch), (saved, 7));
        }
    }
}
