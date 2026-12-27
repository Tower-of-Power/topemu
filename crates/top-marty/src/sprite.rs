// SPDX-License-Identifier: MPL-2.0
//! Sprite engine \[1, section 7.4] (quirks 56-58, 64-66): ports `0450h` and `0452h`,
//! and bits 0 and 1 of port `044Ch`.
//!
//! The engine draws into one half of the second page of video memory while layer
//! 1 shows the other. At the start of a field the halves change places. The
//! engine then clears its half and walks through the index, from the first
//! entry to the last, so a later entry covers an earlier one, U-4701. This
//! module has the registers and the course of a transfer; `entry` draws.

use top_state::{MemBlock, Pod, StateError};

use crate::clock::{CPU, FIELD};
use crate::map::Region;
use crate::video::crtc::Fetch;
use crate::video::field::next_field;

mod entry;

use entry::{COORDINATE, Entry, PIXELS};

/// Entries of the index.
const ENTRIES: u16 = 1024;
/// Time to clear the half, 59 µs. A console takes 55 to 65 µs,
/// `single-source (FMT)`; the value is the one of \[3].
const CLEAR: u64 = 944 * CPU;
/// Time of an entry, 68.53 µs, whatever it holds. A console takes 68.4 to
/// 68.9 µs, `single-source (FMT)`; the value is the one of \[3].
const ENTRY: u64 = 2193 * CPU / 2;
/// Part of the time of an entry before its first pixel. The rest is spread over
/// the pixels. `single-source (Geartowns)`, U-4747.
const LEAD: u64 = 214 * CPU / 2;
/// Faster per-entry timings used when the opt-in sprite limit off enhancement
/// is active: 1/8 of stock entry time so all 1024 entries complete within one
/// field (~8.83 ms < 16.68 ms) while keeping the busy flag observable.
const ENTRY_FAST: u64 = ENTRY / 8;
const LEAD_FAST: u64 = LEAD / 8;
const _: () = assert!(
    ENTRY_FAST * 8 == ENTRY && LEAD_FAST * 8 == LEAD && CLEAR + ENTRIES as u64 * ENTRY_FAST < FIELD
);
/// How long a bus cycle of the processor holds the engine back: 75/256 of a
/// clock for a read and 169/256 for a write, to the nearest tick. The numbers
/// are fitted to measured loads, `single-source (Geartowns)`.
const READ_DELAY: u64 = (75 * CPU + 128) / 256;
const WRITE_DELAY: u64 = (169 * CPU + 128) / 256;
/// How long each byte that the layers fetch holds the engine back, in 1/65536 of
/// a clock: at 15 kHz, and at 24 and 31 kHz. Fitted in the same way,
/// `single-source (Geartowns)`, U-4749.
const FETCH_DELAYS: [u64; 2] = [190, 1000];

/// The second page of video memory, which holds the two halves.
const HALVES: usize = 0x4_0000;
/// Bytes of a half: 256 lines of 256 pixels.
pub const HALF: usize = 0x2_0000;
/// Bytes of the first two lines of a half, the pattern that clears the rest.
/// U-4702.
const PATTERN: usize = 2 * 512;
/// Pieces of a half with the length of the pattern, the pattern included. Each
/// has the same part of the time of the clear, as in \[3].
const PIECES: u64 = (HALF / PATTERN) as u64;

/// The registers and the transfer in progress.
///
/// Times are grid ticks since power-on. The owner calls [`Self::advance`]
/// before each access to a port, to video memory or to sprite memory. It does
/// the same before a write to the display controller or to output control, and
/// at each start of a field before
/// [`Crtc::start_field`](crate::video::crtc::Crtc::start_field): these change
/// what the layers fetch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Sprites {
    /// Register that port `0452h` reaches.
    #[id(1)]
    index: u8,
    #[id(2)]
    enabled: bool,
    /// First entry of the next transfer.
    #[id(3)]
    first: u16,
    /// Horizontal and vertical offset, nine bits each.
    #[id(4)]
    offsets: [u16; 2],
    /// Register 6. Bit 7 is the half that layer 1 shows while the engine is
    /// off; bit 3 has no known use, U-4742.
    #[id(5)]
    display: u8,
    /// The half that the engine draws, or drew last.
    #[id(6)]
    work: bool,
    /// Time up to which the engine has run.
    #[id(7)]
    now: u64,
    #[id(8)]
    busy: bool,
    /// First entry of the transfer in progress.
    #[id(9)]
    start: u16,
    /// Time that the transfer in progress has had. Zero without one.
    #[id(10)]
    elapsed: u64,
    /// The entry whose time runs.
    #[id(11)]
    entry: Option<Entry>,
    /// Time that the transfer in progress still loses to other accesses.
    #[id(12)]
    held: u64,
}

/// A transfer as it stands at the last board tick. The programmed first
/// index can have changed since the transfer started (quirks 58 and 65).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transfer {
    pub first: u16,
    /// Grid ticks of work done and of contention still to serve.
    pub elapsed: u64,
    pub held: u64,
    /// Index and effective words of the latched entry, absent during the
    /// clear and at exact boundaries between entries.
    pub entry: Option<(u16, [u16; 4])>,
}

impl Sprites {
    /// The engine at power-on: off, with all registers zero.
    pub const POWER_ON: Self = Self {
        index: 0,
        enabled: false,
        first: 0,
        offsets: [0; 2],
        display: 0,
        work: false,
        now: 0,
        busy: false,
        start: 0,
        elapsed: 0,
        entry: None,
        held: 0,
    };

    /// Read all eight register slots without moving the selector. Register 6
    /// has its read encoding and unused slot 7 reads zero.
    #[must_use]
    pub fn registers(&self) -> [u8; 8] {
        core::array::from_fn(|i| {
            Self {
                index: i as u8,
                ..*self
            }
            .read(0x0452)
        })
    }

    /// Read the effective X, Y, attributes and colour that a fresh fetch of
    /// this entry would see. Reject an absent or out-of-range entry.
    #[must_use]
    pub fn peek_entry(&self, ram: &[u8], index: u16) -> Option<[u16; 4]> {
        (index < ENTRIES && ram.len() >= (usize::from(index) + 1) * 8)
            .then(|| Entry::read(ram, index, self.offsets).words())
    }

    /// Inspect the current transfer without fetching the entry again.
    #[must_use]
    pub fn transfer(&self) -> Option<Transfer> {
        self.transfer_with_limit(false)
    }

    /// Inspect the current transfer using the active sprite-limit policy.
    #[must_use]
    pub fn transfer_with_limit(&self, sprite_limit_off: bool) -> Option<Transfer> {
        let entry_time = entry_time(sprite_limit_off);
        self.busy.then(|| Transfer {
            first: self.start,
            elapsed: self.elapsed,
            held: self.held,
            entry: self.entry.map(|entry| {
                let index = self.start + ((self.elapsed - CLEAR) / entry_time) as u16;
                (index, entry.words())
            }),
        })
    }

    /// Reset input at the time of the last [`Self::advance`].
    pub fn reset(&mut self) {
        *self = Self {
            now: self.now,
            ..Self::POWER_ON
        };
    }

    /// Read a port. Register 6 has bit 7 in bit 4, `single-source (FMT)`, and
    /// bit 3 in bit 0, `single-source (Geartowns)`, U-4742. The bits that a
    /// register does not have read as zero, `consensus` \[3]\[4].
    #[must_use]
    pub fn read(&self, port: u16) -> u8 {
        match (port, self.index) {
            (0x0450, _) => self.index,
            (0x0452, 0) => self.first.to_le_bytes()[0],
            (0x0452, 1) => u8::from(self.enabled) << 7 | self.first.to_le_bytes()[1],
            (0x0452, 2..=5) => self.offsets[self.offset()].to_le_bytes()[self.byte()],
            (0x0452, 6) => self.display >> 3,
            (0x0452, _) => 0,
            _ => 0xff,
        }
    }

    /// Write a port. The first entry and the enable count from the next
    /// transfer on: one that runs goes on to its end. `consensus` \[3]\[4].
    pub fn write(&mut self, port: u16, value: u8) {
        match (port, self.index) {
            (0x0450, _) => self.index = value & 7,
            (0x0452, 0) => self.first = self.first & 0x300 | u16::from(value),
            (0x0452, 1) => {
                self.enabled = value & 0x80 != 0;
                self.first = u16::from(value & 3) << 8 | self.first & 0xff;
            }
            (0x0452, 2..=5) => {
                let (offset, byte) = (self.offset(), self.byte());
                let mut bytes = self.offsets[offset].to_le_bytes();
                bytes[byte] = value;
                let before = self.offsets;
                self.offsets[offset] = u16::from_le_bytes(bytes) & COORDINATE;
                // The pixels still to come move, U-4747.
                if let Some(entry) = &mut self.entry {
                    entry.shift(before, self.offsets);
                }
            }
            (0x0452, 6) => self.display = value & 0x88,
            _ => {}
        }
    }

    /// The offset that registers 2 to 5 reach, and the byte of it.
    const fn offset(self) -> usize {
        (self.index as usize >> 1 & 3) - 1
    }

    const fn byte(self) -> usize {
        self.index as usize & 1
    }

    /// Bits 1 and 0 of port `044Ch`: the engine is busy, and the half that it
    /// draws.
    #[must_use]
    pub const fn status(&self) -> u8 {
        (self.busy as u8) << 1 | self.work as u8
    }

    /// Whether layer 1 shows the second half of its page: the half that the
    /// engine does not draw, or the one of register 6 while the engine is off.
    /// `consensus` \[3]\[4]. Goes to [`crate::video::layer::Row::in_half`].
    #[must_use]
    pub const fn shown_half(&self) -> bool {
        if self.enabled {
            !self.work
        } else {
            self.display & 0x80 != 0
        }
    }

    /// A bus cycle of the processor at the time of the last [`Self::advance`],
    /// which holds back a transfer in progress. The cycles in the low windows of
    /// the first megabyte have no such effect, U-4749.
    pub fn processor_cycle(&mut self, region: Region, write: bool) {
        self.processor_cycle_with_limit(region, write, false);
    }

    /// Like [`Self::processor_cycle`], skipping contention delays when the
    /// opt-in `sprite_limit_off` enhancement is enabled.
    pub fn processor_cycle_with_limit(
        &mut self,
        region: Region,
        write: bool,
        sprite_limit_off: bool,
    ) {
        if sprite_limit_off {
            return;
        }
        let shared = matches!(
            region,
            Region::VramTwoLayers | Region::VramOneLayer | Region::SpriteRam
        );
        if self.busy && shared {
            let delay = if write { WRITE_DELAY } else { READ_DELAY };
            self.held = self.held.saturating_add(delay);
        }
    }

    /// Run the engine until `now`, with sprite memory `ram`
    /// ([`crate::memory::Memory::sprite_ram`]) and video memory `vram`. `fetch`
    /// is [`Crtc::next_fetch`](crate::video::crtc::Crtc::next_fetch) with the
    /// formats of output control: the first end of a line after a time.
    pub fn advance(
        &mut self,
        now: u64,
        ram: &[u8],
        vram: &mut MemBlock,
        fetch: impl Fn(u64) -> Option<Fetch>,
    ) {
        self.advance_with_limit(now, ram, vram, false, fetch);
    }

    /// Like [`Self::advance`], applying the opt-in `sprite_limit_off`
    /// enhancement when `true`.
    pub fn advance_with_limit(
        &mut self,
        now: u64,
        ram: &[u8],
        vram: &mut MemBlock,
        sprite_limit_off: bool,
        fetch: impl Fn(u64) -> Option<Fetch>,
    ) {
        while self.now < now {
            let field = next_field(self.now);
            let mut until = field.map_or(now, |field| field.min(now));
            if self.busy {
                let line = (!sprite_limit_off)
                    .then(|| fetch(self.now).filter(|line| line.time <= until))
                    .flatten();
                if let Some(line) = line {
                    debug_assert!(line.time > self.now, "a line that ended before");
                    until = line.time;
                }
                self.run(until - self.now, ram, vram, sprite_limit_off);
                // The layers hold back what is left of the transfer.
                if let (Some(line), true) = (line, self.busy) {
                    self.held = self.held.saturating_add(fetch_delay(line));
                }
            }
            self.now = until;
            // An engine that is still busy starts nothing, and the shown half
            // stays: `single-source (FMT)`.
            if field == Some(until) && self.enabled && !self.busy {
                self.busy = true;
                self.work = !self.work;
                self.start = self.first;
            }
        }
    }

    /// Give `time` to the transfer in progress.
    fn run(&mut self, time: u64, ram: &[u8], vram: &mut MemBlock, sprite_limit_off: bool) {
        let held = self.held.min(time);
        self.held -= held;
        let before = self.elapsed;
        self.elapsed += time - held;
        if before < CLEAR {
            self.clear(copies(before), copies(self.elapsed), vram);
        }
        let end = duration_for(self.start, sprite_limit_off);
        self.draw(
            before.max(CLEAR),
            self.elapsed.min(end),
            ram,
            vram,
            sprite_limit_off,
        );
        if self.elapsed >= end {
            self.busy = false;
            self.elapsed = 0;
        }
    }

    /// Draw what falls between two times of the transfer.
    fn draw(
        &mut self,
        mut from: u64,
        to: u64,
        ram: &[u8],
        vram: &mut MemBlock,
        sprite_limit_off: bool,
    ) {
        let base = HALVES + usize::from(self.work) * HALF;
        let entry_time = entry_time(sprite_limit_off);
        while from < to {
            let (index, since) = ((from - CLEAR) / entry_time, (from - CLEAR) % entry_time);
            let until = to - (from - since);
            // An entry whose time runs was read when it began.
            let entry = self
                .entry
                .unwrap_or_else(|| Entry::read(ram, self.start + index as u16, self.offsets));
            entry.draw(
                pixels_for(since, sprite_limit_off)..pixels_for(until, sprite_limit_off),
                ram,
                base,
                vram,
            );
            self.entry = (until < entry_time).then_some(entry);
            from += until.min(entry_time) - since;
        }
    }

    /// Copy the pattern to its places from copy `from` to copy `to`, the last
    /// one exclusive. The pass reads the pattern at each copy (`choice`), so a
    /// write to it in the pass shows in the later ones.
    fn clear(&self, from: usize, to: usize, vram: &mut MemBlock) {
        if from == to {
            return;
        }
        let length = (to + 1) * PATTERN;
        let base = HALVES + usize::from(self.work) * HALF;
        // Only the pages that change get a stamp.
        let mut pattern = [0; PATTERN];
        pattern.copy_from_slice(&vram.bytes()[base..base + PATTERN]);
        let at = (from + 1) * PATTERN;
        let written = vram.update(base + at, length - at, |bytes| {
            for place in bytes.chunks_exact_mut(PATTERN) {
                place.copy_from_slice(&pattern);
            }
        });
        debug_assert!(written, "a half outside video memory");
    }

    /// Check a loaded state against the time of the machine.
    ///
    /// # Errors
    /// No sequence of accesses leads to the state.
    pub fn validate(&self, now: u64) -> Result<(), StateError> {
        self.validate_with_limit(now, false)
    }

    /// Like [`Self::validate`], using the active `sprite_limit_off` policy.
    ///
    /// # Errors
    /// No sequence of accesses leads to the state.
    pub fn validate_with_limit(&self, now: u64, sprite_limit_off: bool) -> Result<(), StateError> {
        let entry_time = entry_time(sprite_limit_off);
        let transfer = if self.busy {
            // It began at the start of a field, and may have lost time since.
            self.elapsed < duration_for(self.start, sprite_limit_off)
                && self
                    .now
                    .checked_sub(self.elapsed)
                    .is_some_and(|start| start >= FIELD)
                && (!sprite_limit_off || self.held == 0)
        } else {
            self.elapsed == 0 && self.held == 0
        };
        if self.now == now
            && self.index < 8
            && self.first < ENTRIES
            && self.start < ENTRIES
            && self.display & !0x88 == 0
            // The first transfer draws the second half.
            && (!self.work || self.now >= FIELD)
            && self.offsets.iter().all(|&offset| offset <= COORDINATE)
            && self.entry.is_none_or(Entry::valid)
            && self.entry.is_some()
                == (self.elapsed > CLEAR && (self.elapsed - CLEAR) % entry_time != 0)
            && transfer
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

/// Time that the fetch of a line takes from the engine, to the nearest tick.
fn fetch_delay(line: Fetch) -> u64 {
    let delay = FETCH_DELAYS[usize::from(line.high_rate)] * CPU;
    (u64::from(line.bytes) * delay + 0x8000) >> 16
}

/// Copies that are done after `elapsed` ticks of a transfer.
fn copies(elapsed: u64) -> usize {
    (elapsed.min(CLEAR) * PIECES / CLEAR).min(PIECES - 1) as usize
}

/// Entry time under the active sprite-limit policy.
const fn entry_time(sprite_limit_off: bool) -> u64 {
    if sprite_limit_off { ENTRY_FAST } else { ENTRY }
}

/// Lead time before an entry's first pixel under the active sprite-limit policy.
const fn lead_time(sprite_limit_off: bool) -> u64 {
    if sprite_limit_off { LEAD_FAST } else { LEAD }
}

/// Pixels of an entry that are drawn `elapsed` ticks after its start.
fn pixels_for(elapsed: u64, sprite_limit_off: bool) -> u16 {
    let lead = lead_time(sprite_limit_off);
    let entry = entry_time(sprite_limit_off);
    let drawn = elapsed.saturating_sub(lead) * u64::from(PIXELS) / (entry - lead);
    drawn.min(u64::from(PIXELS)) as u16
}

/// Time of a stock transfer from entry `first` to the last one.
#[cfg(test)]
const fn duration(first: u16) -> u64 {
    duration_for(first, false)
}

/// Time of a transfer from entry `first` to the last one.
const fn duration_for(first: u16, sprite_limit_off: bool) -> u64 {
    CLEAR + (ENTRIES - first) as u64 * entry_time(sprite_limit_off)
}

#[cfg(test)]
mod tests;
