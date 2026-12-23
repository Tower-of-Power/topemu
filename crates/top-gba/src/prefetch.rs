// SPDX-License-Identifier: MPL-2.0
//! Board-owned Game Pak opcode stream (board notes 8–10).

use top_bus::Size;
use top_state::Pod;

#[derive(Clone, Copy, Pod)]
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

    const fn capacity(self) -> u8 {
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

    /// Extra clocks of the access that stops the stream now.
    pub fn turnaround(&self, in_rom: bool, thumb: bool) -> u8 {
        u8::from(
            in_rom
                && self.width != 0
                && (self.remaining == 1 || !thumb && self.remaining == self.duty / 2 + 1),
        )
    }

    pub fn stop(&mut self, in_rom: bool, thumb: bool) -> u8 {
        let extra = self.turnaround(in_rom, thumb);
        *self = Self {
            force_n: self.force_n,
            ..Self::COLD
        };
        extra
    }

    pub fn wait(self, addr: u32, size: Size) -> Option<u8> {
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
        if addr == self.head && self.count != 0 {
            let result = self.words[usize::from(self.index & 7)];
            self.index = (self.index + 1) & 7;
            self.head = addr.wrapping_add(u32::from(self.width));
            self.count -= 1;
            return Some(result);
        }
        let delta = addr.wrapping_sub(self.head);
        let width = u32::from(self.width);
        if width == 0 || delta % width != 0 || delta / width >= u32::from(self.count) {
            return None;
        }
        let consumed = u8::try_from(delta / width + 1).ok()?;
        let result = self.words[usize::from((self.index + consumed - 1) & 7)];
        self.index = (self.index + consumed) & 7;
        self.head = addr.wrapping_add(width);
        self.count -= consumed;
        Some(result)
    }

    /// Clocks on which [`Self::step`] only counts down, before one that
    /// reads the cartridge.
    pub const fn countdown(self) -> u64 {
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

    /// Whether no clock can change the stream any more until an entry leaves
    /// it or another stream is armed.
    pub const fn idle(&self) -> bool {
        self.width == 0 || self.remaining == 0 && self.count >= self.capacity()
    }

    /// Run `clocks` calls of [`Self::step`] at once.
    ///
    /// `image` returns the given number of ROM bytes at an address if nothing
    /// but the ROM chip would answer them. Returns false, with nothing
    /// changed, if it cannot. Otherwise `latch` is left at the halfword after
    /// the last one read, as single steps leave the cartridge's address
    /// counter.
    ///
    /// The opcode in flight completes after `remaining` clocks (one if that
    /// has expired), and each later one `duty` clocks after the one before.
    /// With prefetch disabled a later one follows on the next clock.
    #[inline]
    pub fn advance<'a>(
        &mut self,
        clocks: u64,
        enabled: bool,
        latch: &mut u32,
        image: impl FnOnce(u32, u32) -> Option<&'a [u8]>,
    ) -> bool {
        if clocks == 0 || self.idle() {
            return true;
        }
        let half = self.duty / 2;
        let wide = self.width == 4;
        let first = u64::from(self.remaining.max(1));
        if clocks < first {
            let left = self.remaining - u8::try_from(clocks).unwrap_or(0);
            if wide && self.remaining > half && left <= half {
                let Some(&[a, b, ..]) = image(self.fill, 2) else {
                    return false;
                };
                self.low = u16::from_le_bytes([a, b]);
                *latch = Self::after(self.fill, 2);
            }
            self.remaining = left;
            return true;
        }
        let since = clocks - first;
        if enabled && since < u64::from(self.duty) && self.count + 1 < self.capacity() {
            let left = self.duty - u8::try_from(since).unwrap_or(0);
            return self.complete_one(left, latch, image);
        }
        self.complete_many(since, enabled, latch, image)
    }

    /// The common [`Self::advance`]: one opcode completes and the next one has
    /// `left` clocks to go.
    #[inline]
    fn complete_one<'a>(
        &mut self,
        left: u8,
        latch: &mut u32,
        image: impl FnOnce(u32, u32) -> Option<&'a [u8]>,
    ) -> bool {
        let half = self.duty / 2;
        let slot = usize::from((self.index + self.count) & 7);
        let len;
        if self.width == 4 {
            let begun = left <= half;
            len = if begun { 6 } else { 4 };
            let Some(&[a, b, c, d, ref next @ ..]) = image(self.fill, len) else {
                return false;
            };
            let mut low = u16::from_le_bytes([a, b]);
            if self.remaining != 0 {
                if self.remaining <= half {
                    low = self.low;
                }
                self.low = low;
            }
            self.words[slot] = u32::from(low) | u32::from(u16::from_le_bytes([c, d])) << 16;
            if let &[a, b] = next {
                self.low = u16::from_le_bytes([a, b]);
            }
        } else {
            len = 2;
            let Some(&[a, b]) = image(self.fill, len) else {
                return false;
            };
            self.words[slot] = u32::from(u16::from_le_bytes([a, b]));
        }
        *latch = Self::after(self.fill, len);
        self.count += 1;
        self.fill = self.fill.wrapping_add(u32::from(self.width));
        self.remaining = left;
        true
    }

    /// The general [`Self::advance`], `since` clocks after the opcode in
    /// flight completed.
    #[inline(never)]
    fn complete_many<'a>(
        &mut self,
        since: u64,
        enabled: bool,
        latch: &mut u32,
        image: impl FnOnce(u32, u32) -> Option<&'a [u8]>,
    ) -> bool {
        let half = self.duty / 2;
        let wide = self.width == 4;
        let Some(room @ 1..) = self.capacity().checked_sub(self.count) else {
            return false;
        };
        let period = if enabled { self.duty.max(1) } else { 1 };
        let (more, over) = (since / u64::from(period), since % u64::from(period));
        let more = u8::try_from(more).unwrap_or(u8::MAX).min(room - 1);
        let done = more + 1;
        // The next opcode, unless the stream is full, disabled or untimed.
        let next = if done < room && enabled && self.duty != 0 {
            self.duty - u8::try_from(over).unwrap_or(0)
        } else {
            0
        };
        let begun = wide && next != 0 && next <= half;
        let width = u32::from(self.width);
        let whole = width * u32::from(done);
        let len = whole + if begun { 2 } else { 0 };
        let Some(bytes) = image(self.fill, len).filter(|bytes| bytes.len() == len as usize) else {
            return false;
        };
        let (entries, partial) = bytes.split_at(whole as usize);
        let mut slot = self.index + self.count;
        if wide {
            let latched = self.remaining != 0 && self.remaining <= half;
            let timed = self.remaining != 0;
            for (nth, entry) in entries.chunks_exact(4).enumerate() {
                let mut value = u32::from_le_bytes([entry[0], entry[1], entry[2], entry[3]]);
                if nth == 0 && latched {
                    value = value & 0xffff_0000 | u32::from(self.low);
                }
                // An expired countdown reads both halves on one clock.
                if nth == 0 && timed || nth != 0 && enabled && self.duty != 0 {
                    self.low = (value & 0xffff) as u16;
                }
                self.words[usize::from(slot & 7)] = value;
                slot += 1;
            }
        } else {
            for entry in entries.chunks_exact(2) {
                self.words[usize::from(slot & 7)] =
                    u32::from(u16::from_le_bytes([entry[0], entry[1]]));
                slot += 1;
            }
        }
        if let &[a, b] = partial {
            self.low = u16::from_le_bytes([a, b]);
        }
        *latch = Self::after(self.fill, len);
        self.count += done;
        self.fill = self.fill.wrapping_add(whole);
        self.remaining = next;
        true
    }

    /// The halfword address behind `len` bytes at `addr`.
    const fn after(addr: u32, len: u32) -> u32 {
        (addr.wrapping_add(len) >> 1) & 0x00ff_ffff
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
    use alloc::{vec, vec::Vec};

    use super::*;

    const BASE: u32 = 0x0800_0000;

    fn random(state: &mut u32) -> u32 {
        *state ^= *state << 13;
        *state ^= *state >> 17;
        *state ^= *state << 5;
        *state
    }

    /// One clock at a time, the definition of the stream.
    fn stepped(stream: &mut Prefetch, clocks: u64, enabled: bool, latch: &mut u32, rom: &[u8]) {
        for _ in 0..clocks {
            stream.step(enabled, |read| {
                let addr = read.addr + 2 * u32::from(read.index);
                *latch = ((addr >> 1) + 1) & 0x00ff_ffff;
                let at = (addr - BASE) as usize;
                u16::from_le_bytes([rom[at], rom[at + 1]])
            });
        }
    }

    fn slice(rom: &[u8], addr: u32, len: u32) -> Option<&[u8]> {
        let at = (addr - BASE) as usize;
        rom.get(at..at + len as usize)
    }

    fn fields(stream: &Prefetch) -> ([u32; 8], [u32; 9]) {
        (
            stream.words,
            [
                stream.head,
                stream.fill,
                stream.index.into(),
                stream.count.into(),
                stream.duty.into(),
                stream.remaining.into(),
                stream.width.into(),
                stream.low.into(),
                stream.force_n.into(),
            ],
        )
    }

    fn image(seed: &mut u32) -> Vec<u8> {
        (0..0x400).map(|_| random(seed).to_le_bytes()[1]).collect()
    }

    /// Every state that a stream can hold, over every length up to past the
    /// point where it saturates.
    #[test]
    fn advance_matches_steps_from_every_state() {
        let mut seed = 0x1905;
        let rom = image(&mut seed);
        for width in [2_u8, 4] {
            let capacity = if width == 4 { 4 } else { 8 };
            for duty in 0..=18 {
                for (remaining, count, enabled) in (0..=duty).flat_map(|remaining| {
                    (0..=capacity).flat_map(move |count| {
                        [false, true].map(move |enabled| (remaining, count, enabled))
                    })
                }) {
                    if count == capacity && remaining != 0 {
                        // No stream gets here: the last entry stops the clock.
                        continue;
                    }
                    let head = BASE + 0x20;
                    let start = Prefetch {
                        words: core::array::from_fn(|_| random(&mut seed)),
                        head,
                        fill: head + u32::from(width) * u32::from(count),
                        index: (random(&mut seed) & 7) as u8,
                        count,
                        duty,
                        remaining,
                        width,
                        low: (random(&mut seed) & 0xffff) as u16,
                        force_n: random(&mut seed) & 1 != 0,
                    };
                    assert!(start.valid());
                    let (mut steps, mut step_latch) = (start, 0x1234);
                    for clocks in 0..=170 {
                        let (mut jump, mut latch) = (start, 0x1234);
                        assert!(jump.advance(clocks, enabled, &mut latch, |addr, len| {
                            slice(&rom, addr, len)
                        }));
                        assert_eq!(
                            (fields(&jump), latch),
                            (fields(&steps), step_latch),
                            "width {width} duty {duty} remaining {remaining} count {count} \
                             enabled {enabled} clocks {clocks}"
                        );
                        // A refused image leaves everything alone. A run
                        // that needs none of it cannot be refused.
                        let (mut refused, mut latch) = (start, 0x1234);
                        let left = if refused.advance(clocks, enabled, &mut latch, |_, _| None) {
                            assert_eq!(step_latch, 0x1234);
                            &steps
                        } else {
                            &start
                        };
                        assert_eq!((fields(&refused), latch), (fields(left), 0x1234));
                        stepped(&mut steps, 1, enabled, &mut step_latch, &rom);
                    }
                }
            }
        }
    }

    /// Random splits, takes, stops and arms leave both forms in one state.
    #[test]
    fn advance_matches_steps_across_a_session() {
        let mut seed = 0xfeed_1905;
        let rom = image(&mut seed);
        let (mut jump, mut steps) = (Prefetch::COLD, Prefetch::COLD);
        let (mut latch, mut step_latch) = (0, 0);
        let mut enabled = true;
        for _ in 0..60_000 {
            match random(&mut seed) % 16 {
                0 => {
                    let size = if random(&mut seed) & 1 == 0 {
                        Size::Word
                    } else {
                        Size::Long
                    };
                    let addr = BASE + (random(&mut seed) & 0xfc);
                    let duty = (2 + (random(&mut seed) & 7) as u8) * (size as u8 / 2);
                    jump.arm(addr, size, duty);
                    steps.arm(addr, size, duty);
                }
                1 => {
                    let (rom, thumb) = (random(&mut seed) & 1 != 0, random(&mut seed) & 1 != 0);
                    assert_eq!(jump.stop(rom, thumb), steps.stop(rom, thumb));
                }
                2 => enabled = !enabled,
                3..=8 => {
                    let addr = jump.head;
                    assert_eq!(jump.take(addr), steps.take(addr));
                }
                _ => {
                    let clocks = u64::from(random(&mut seed) % 40);
                    if jump.fill > BASE + 0x300 {
                        jump.arm(BASE, Size::Word, 3);
                        steps.arm(BASE, Size::Word, 3);
                    }
                    assert!(jump.advance(clocks, enabled, &mut latch, |addr, len| {
                        slice(&rom, addr, len)
                    }));
                    stepped(&mut steps, clocks, enabled, &mut step_latch, &rom);
                }
            }
            assert_eq!((fields(&jump), latch), (fields(&steps), step_latch));
        }
    }

    /// The low half of an ARM opcode stays as it was read, and a refused
    /// image leaves the stream alone.
    #[test]
    fn advance_keeps_a_latched_half_and_refuses_whole() {
        let old = vec![0x11; 0x40];
        let new = vec![0x22; 0x40];
        let mut stream = Prefetch::COLD;
        let mut latch = 0;
        stream.arm(BASE, Size::Long, 6);
        assert!(stream.advance(3, true, &mut latch, |addr, len| slice(&old, addr, len)));
        assert_eq!(latch, 1);
        let before = fields(&stream);
        assert!(!stream.advance(3, true, &mut latch, |_, _| None));
        assert_eq!((fields(&stream), latch), (before, 1));
        assert!(stream.advance(3, true, &mut latch, |addr, len| slice(&new, addr, len)));
        assert_eq!(stream.take(BASE), Some(0x2222_1111));
        assert_eq!(latch, 2);
    }
}
