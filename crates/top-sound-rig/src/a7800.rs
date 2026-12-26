// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 music preview (ADR-0018 D13). The nominal host runs at the
//! fast CPU rate, so one POKEY half clock coincides with one TIA colour
//! clock. No host instruction stream or MARIA DMA is assumed. The caller
//! supplies effect times on this grid, including any write delays.
//!
//! The board projection follows `top-a7800/src/sound.rs` quirks 11–13 and
//! `top-a7800/src/audio.rs`: integrate TIA minus the cartridge pin excursion,
//! then divide the area by twice the interval width at each 48 kHz edge.

use core::{borrow::Borrow, ops::Range};
use top_pokey::Pokey;
use top_tia::audio::{Audio, mono_level};
use top_time::{A7800Timebase, A7800TimingProfile};

use crate::{
    EventLog,
    a2600::TiaWrite,
    pokey::{PokeyWrite, SKCTL},
};

pub const CPU_TICKS: u64 = A7800Timebase::CPU_FAST;
/// The dummy read and write of STA zp,X both select the slow TIA bus.
pub const TIA_STORE_DELAY: u64 = 2 * (A7800Timebase::CPU_SLOW - CPU_TICKS);
pub const COLOUR_TICKS: u64 = A7800Timebase::TIA_COLOUR;
const _: () = assert!(CPU_TICKS == 2 * COLOUR_TICKS);

#[must_use]
pub const fn timebase(pal: bool) -> A7800Timebase {
    A7800Timebase::new(if pal {
        A7800TimingProfile::Pal
    } else {
        A7800TimingProfile::Ntsc
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A7800Write {
    Tia(TiaWrite),
    Pokey(PokeyWrite),
}

pub struct A7800Rig<L> {
    log: L,
    hz: u64,
    tia: Audio,
    pokey: Pokey,
    mask: u16,
    cut: u64,
    next_clock: u64,
    level: i64,
    area: i64,
    index: u64,
    previous: u64,
    next: u64,
}

impl<L: Borrow<EventLog<A7800Write>>> A7800Rig<L> {
    #[must_use]
    pub fn new(log: L, pal: bool) -> Self {
        let mut pokey = Pokey::new();
        pokey.write(SKCTL, 3);
        Self {
            log,
            hz: timebase(pal).ticks_per_second(),
            tia: Audio::COLD,
            pokey,
            mask: 0x3f,
            cut: 0,
            next_clock: 0,
            level: 0,
            area: 0,
            index: 0,
            previous: 0,
            next: 0,
        }
    }

    /// Select a tracker column (TIA 0–1, POKEY 2–5) before playback.
    pub fn solo(&mut self, column: u8) -> bool {
        if column >= 6 {
            return false;
        }
        self.mask = 1 << column;
        true
    }

    /// Replay a half-open interval, preserving chip phases at loop boundaries.
    ///
    /// # Panics
    /// Panics for a backwards interval or destination tick overflow.
    pub fn replay_window(&mut self, source: Range<u64>, emit: impl FnMut(u64, [i16; 2])) {
        assert!(source.start <= source.end);
        self.advance(source.end - source.start, Some(source.start), emit);
    }

    /// Continue with the last register values.
    ///
    /// # Panics
    /// Panics on destination tick overflow.
    pub fn render_tail(&mut self, ticks: u64, emit: impl FnMut(u64, [i16; 2])) {
        self.advance(ticks, None, emit);
    }

    fn advance(&mut self, ticks: u64, source: Option<u64>, mut emit: impl FnMut(u64, [i16; 2])) {
        let start = self.cut;
        let end = start.checked_add(ticks).expect("rig tick overflow");
        let mut writes = source.map_or(&[][..], |at| self.log.borrow().window(at..at + ticks));
        while self.cut < end {
            if self.cut == self.next {
                let width = i64::try_from((self.next - self.previous).max(1)).expect("PCM width");
                let sample = i16::try_from(self.area / (2 * width)).expect("two mono sources");
                emit(self.index, [sample; 2]);
                self.index += 1;
                self.previous = self.next;
                self.next = top_audio::grid_tick(self.index, self.hz);
                self.area = 0;
            }
            if self.cut == self.next_clock {
                let mut tia_write = None;
                let at = source.unwrap_or(0) + (self.cut - start);
                while let Some((event, rest)) = writes.split_first()
                    && event.tick <= at
                {
                    match event.write {
                        A7800Write::Tia(write) => {
                            tia_write = Some((write.register.address(), write.value));
                        }
                        A7800Write::Pokey(write) => {
                            self.pokey.write(write.register.index(), write.value);
                        }
                    }
                    writes = rest;
                }
                let _ = self.tia.clock(tia_write);
                let [a, b] = self.tia.stems();
                let tia = a * u8::from(self.mask & 1 != 0) + b * u8::from(self.mask & 2 != 0);
                let pin = self.pokey.audio().mixed_with_mask(self.mask >> 2);
                self.level = i64::from(mono_level(tia)) - i64::from(pin);
                self.pokey.clock_half(|_| (false, false));
                self.next_clock += COLOUR_TICKS;
            }
            let until = end.min(self.next).min(self.next_clock);
            self.area += self.level * i64::try_from(until - self.cut).expect("one colour clock");
            self.cut = until;
        }
    }
}
