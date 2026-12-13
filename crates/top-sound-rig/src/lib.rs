// SPDX-License-Identifier: MPL-2.0
//! Play Mega Drive sound chip strobes through the emulator's 48 kHz audio feed.
//!
//! Time zero is MD power-on. Timestamps count MD-domain reference ticks
//! (three per MCLK, ADR-0002 §2). Each event describes one port strobe at
//! its effect time. The author of the log chooses the spacing between
//! strobes. The chip still decides when to latch them and apply their effects.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

use alloc::vec::Vec;
use core::{borrow::Borrow, ops::Range};
pub use top_audio::RATE as SAMPLE_RATE;
use top_audio::md::{
    FM_CONFIG, MdAudioFrontEnd, POWER_ON_PROJECTION, PSG_CONFIG, ticks_per_second,
};
use top_audio::{FmReconstruction, MdAudioMix, MdMixer, PsgFilter, StemHistory};
use top_opn2::Opn2;
use top_psg::Psg;

/// Reference tick of a 48 kHz frame. Saturates at the end of the tick domain.
#[must_use]
pub fn sample_tick(index: u64, pal: bool) -> u64 {
    top_audio::grid_tick(index, ticks_per_second(pal))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Opn2Part {
    A,
    B,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MdWrite {
    Opn2Address {
        part: Opn2Part,
        reg: u8,
    },
    /// Data port A.
    Opn2Data {
        value: u8,
    },
    /// Data port B drives the high bit of the shared OPN2 input latch.
    Opn2DataB {
        value: u8,
    },
    PsgWrite {
        value: u8,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TimedWrite {
    pub tick: u64,
    /// Orders strobes at the same tick, from lowest to highest.
    pub seq: u64,
    pub write: MdWrite,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DuplicateEvent {
    pub tick: u64,
    pub seq: u64,
}

/// An immutable sequence of effect-time strobes, ordered by `(tick, seq)`.
#[derive(Debug, Default)]
pub struct EventLog(Vec<TimedWrite>);

impl EventLog {
    /// # Errors
    ///
    /// Returns the first duplicate `(tick, seq)` key in sorted order.
    pub fn new(mut events: Vec<TimedWrite>) -> Result<Self, DuplicateEvent> {
        events.sort_unstable_by_key(|e| (e.tick, e.seq));
        if let Some(pair) = events
            .windows(2)
            .find(|pair| (pair[0].tick, pair[0].seq) == (pair[1].tick, pair[1].seq))
        {
            return Err(DuplicateEvent {
                tick: pair[0].tick,
                seq: pair[0].seq,
            });
        }
        Ok(Self(events))
    }

    /// All strobes in the half-open interval `start..end`.
    ///
    /// # Panics
    ///
    /// Panics if the interval runs backwards.
    #[must_use]
    pub fn window(&self, ticks: Range<u64>) -> &[TimedWrite] {
        assert!(ticks.start <= ticks.end);
        let start = self.0.partition_point(|e| e.tick < ticks.start);
        let end = start + self.0[start..].partition_point(|e| e.tick < ticks.end);
        &self.0[start..end]
    }
}

/// Power-on YM2612 and Sega VDP PSG, with the VA3 reference mix.
pub struct SoundRig<L> {
    log: L,
    fm: Opn2,
    psg: Psg,
    mixer: MdMixer,
    filter: PsgFilter,
    stems: StemHistory,
    reconstruction: FmReconstruction,
    mix: MdAudioMix,
    next_tick: u64,
    hz: u64,
}

impl<L: Borrow<EventLog>> SoundRig<L> {
    #[must_use]
    pub fn new(log: L, pal: bool) -> Self {
        Self {
            log,
            fm: Opn2::new(FM_CONFIG),
            psg: Psg::power_on(PSG_CONFIG),
            mixer: MdMixer::power_on(),
            filter: PsgFilter::SILENT,
            stems: StemHistory::EMPTY,
            reconstruction: FmReconstruction::POWER,
            mix: MdAudioMix::VA3,
            next_tick: 0,
            hz: ticks_per_second(pal),
        }
    }

    /// Set source gains and masks at the current cut. Clock history is preserved.
    pub fn set_mix(&mut self, mix: MdAudioMix) {
        self.mix = mix;
    }

    /// Apply writes and emit indexed stereo frames over the half-open interval
    /// from the current cut to `end`. The chips reach `end`, where strobes
    /// and any grid frame remain pending for the next call.
    ///
    /// # Panics
    ///
    /// Panics if `end` precedes the current cut.
    pub fn render_until(&mut self, end: u64, mut emit: impl FnMut(u64, [i16; 2])) {
        let events = self.log.borrow().window(self.mixer.at()..end);
        let mut audio = MdAudioFrontEnd {
            fm: &mut self.fm,
            psg: &mut self.psg,
            mixer: &mut self.mixer,
            filter: &mut self.filter,
            stems: &mut self.stems,
            reconstruction: &mut self.reconstruction,
            projection: POWER_ON_PROJECTION,
            mix: self.mix,
            next_tick: &mut self.next_tick,
            hz: self.hz,
        };
        let mut frame = |_, index, base| emit(index, MdMixer::mix_expansion(base, [0; 2]));
        for event in events {
            audio.advance_before(event.tick, true, (), &mut frame);
            match event.write {
                MdWrite::Opn2Address { part, reg } => {
                    audio.fm.write(
                        match part {
                            Opn2Part::A => 0,
                            Opn2Part::B => 2,
                        },
                        reg,
                    );
                }
                MdWrite::Opn2Data { value } => audio.fm.write(1, value),
                MdWrite::Opn2DataB { value } => audio.fm.write(3, value),
                MdWrite::PsgWrite { value } => audio.psg.write(value),
            }
        }
        audio.advance_before(end, true, (), frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn windows_order_ties_and_exclude_the_end() {
        let write = MdWrite::PsgWrite { value: 0 };
        let first = TimedWrite {
            tick: 0,
            seq: 1,
            write,
        };
        let second = TimedWrite {
            tick: 10,
            seq: 0,
            write,
        };
        let third = TimedWrite {
            tick: 10,
            seq: 1,
            write,
        };
        let log = EventLog::new(vec![third, first, second]).unwrap();
        assert_eq!(log.window(0..10), &[first]);
        assert!(log.window(10..10).is_empty());
        assert_eq!(log.window(10..11), &[second, third]);
        assert_eq!(
            EventLog::new(vec![second, second]).unwrap_err(),
            DuplicateEvent { tick: 10, seq: 0 }
        );
    }
}
