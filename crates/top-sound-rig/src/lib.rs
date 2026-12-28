// SPDX-License-Identifier: MPL-2.0
//! Play timed sound chip strobes through the emulator's 48 kHz audio feeds.
//!
//! Time zero is board power-on. Timestamps use the selected board’s reference
//! clock. Each event describes one port strobe at
//! its effect time. The author of the log chooses the spacing between
//! strobes. The chip still decides when to latch them and apply their effects.
//! See [the music engine spec](../../../docs/specs/music/engine.md) and
//! [ADR-0018 D4](../../../docs/adr/0018-music-editor.md#d4--song--typed-eventlog--soundrig).
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod a2600;
pub mod a7800;
pub mod expansion;
pub mod gb;
pub mod lynx;
pub mod neogeo;
pub mod ngcd;
pub mod ngp;
pub mod pokey;
pub mod sms;

use alloc::{boxed::Box, vec::Vec};
use core::{borrow::Borrow, ops::Range};
use expansion::{PcmFeed, PcmWrite, PwmFeed, PwmPort};
pub use top_audio::RATE as SAMPLE_RATE;
use top_audio::md::{FM_CONFIG, MdAudioFrontEnd, POWER_ON_PROJECTION, PSG_CONFIG};
use top_audio::{FmReconstruction, MdAudioMix, MdMixer, MdOutputFilter, PsgFilter, StemHistory};
pub use top_audio::{RATE, md::ticks_per_second};
use top_opn2::Opn2;
pub use top_opn2::SLOT_TICKS as OPN2_SLOT_TICKS;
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
    Pcm(PcmWrite),
    Pwm {
        port: PwmPort,
        value: u16,
    },
    Opn2Address {
        part: Opn2Part,
        reg: u8,
    },
    /// Part B drives the high bit of the shared OPN2 input latch.
    Opn2Data {
        part: Opn2Part,
        value: u8,
    },
    PsgWrite {
        value: u8,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TimedWrite<W = MdWrite> {
    pub tick: u64,
    /// Orders strobes at the same tick, from lowest to highest.
    pub seq: u64,
    pub write: W,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DuplicateEvent {
    pub tick: u64,
    pub seq: u64,
}

/// An immutable sequence of effect-time strobes, ordered by `(tick, seq)`.
#[derive(Debug)]
pub struct EventLog<W = MdWrite>(Vec<TimedWrite<W>>);

impl<W> Default for EventLog<W> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<W> EventLog<W> {
    /// # Errors
    ///
    /// Returns the first duplicate `(tick, seq)` key in sorted order.
    pub fn new(mut events: Vec<TimedWrite<W>>) -> Result<Self, DuplicateEvent> {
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

    /// All strobes in chronological and sequence order.
    #[must_use]
    pub fn as_slice(&self) -> &[TimedWrite<W>] {
        &self.0
    }

    /// All strobes in the half-open interval `start..end`.
    ///
    /// # Panics
    ///
    /// Panics if the interval runs backwards.
    #[must_use]
    pub fn window(&self, ticks: Range<u64>) -> &[TimedWrite<W>] {
        assert!(ticks.start <= ticks.end);
        let start = self.0.partition_point(|e| e.tick < ticks.start);
        let end = start + self.0[start..].partition_point(|e| e.tick < ticks.end);
        &self.0[start..end]
    }
}

/// One output source in the canonical MD audio projection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MdChannel {
    Fm1,
    Fm2,
    Fm3,
    Fm4,
    Fm5,
    Fm6,
    Dac,
    Psg1,
    Psg2,
    Psg3,
    Noise,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MdExpansion {
    #[default]
    None,
    MegaCd,
    X32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExpansionChannel {
    Pcm(u8),
    PwmLeft,
    PwmRight,
}

enum ExpansionFeed {
    Pcm(PcmFeed),
    Pwm(PwmFeed, [bool; 2]),
}

impl ExpansionFeed {
    fn sample(&mut self, at: u64) -> [i32; 2] {
        match self {
            Self::Pcm(feed) => feed.sample(at),
            Self::Pwm(feed, [left, right]) => {
                let [l, r] = feed.sample(at);
                [l * i32::from(*left), r * i32::from(*right)]
            }
        }
    }
}

/// Power-on YM2612 and Sega VDP PSG, with the VA3 reference mix.
pub struct SoundRig<L> {
    log: L,
    chips: Chips,
}

struct Chips {
    expansion: Option<Box<ExpansionFeed>>,
    fm: Opn2,
    psg: Psg,
    mixer: MdMixer,
    filter: PsgFilter,
    stems: StemHistory,
    reconstruction: FmReconstruction,
    /// The rig renders the unfiltered mix: both stay at the bypass.
    board_filter: MdOutputFilter,
    audible_filter: MdOutputFilter,
    mix: MdAudioMix,
    next_tick: u64,
    hz: u64,
}

impl<L: Borrow<EventLog>> SoundRig<L> {
    #[must_use]
    pub fn new(log: L, pal: bool) -> Self {
        Self::with_expansion(log, pal, MdExpansion::None)
    }

    #[must_use]
    pub fn with_expansion(log: L, pal: bool, expansion: MdExpansion) -> Self {
        Self {
            log,
            chips: Chips {
                expansion: match expansion {
                    MdExpansion::None => None,
                    MdExpansion::MegaCd => Some(Box::new(ExpansionFeed::Pcm(PcmFeed::new(pal, 0)))),
                    MdExpansion::X32 => {
                        Some(Box::new(ExpansionFeed::Pwm(PwmFeed::new(pal), [true; 2])))
                    }
                },
                fm: Opn2::new(FM_CONFIG),
                psg: Psg::power_on(PSG_CONFIG),
                mixer: MdMixer::power_on(),
                filter: PsgFilter::SILENT,
                stems: StemHistory::EMPTY,
                reconstruction: FmReconstruction::POWER,
                board_filter: MdOutputFilter::BYPASS,
                audible_filter: MdOutputFilter::BYPASS,
                mix: MdAudioMix::VA3,
                next_tick: 0,
                hz: ticks_per_second(pal),
            },
        }
    }

    /// Set source gains and masks at the current cut. Clock history is preserved.
    pub fn set_mix(&mut self, mix: MdAudioMix) {
        self.chips.mix = mix;
    }

    /// Solo one mixer source, or restore the full VA3 mix with `None`.
    pub fn solo(&mut self, channel: Option<MdChannel>) {
        let mix = &mut self.chips.mix;
        *mix = MdAudioMix::VA3;
        match self.chips.expansion.as_deref_mut() {
            Some(ExpansionFeed::Pcm(feed)) => {
                feed.set_mask(if channel.is_some() { 0 } else { u8::MAX });
            }
            Some(ExpansionFeed::Pwm(_, mask)) => *mask = [channel.is_none(); 2],
            None => (),
        }
        if let Some(channel) = channel {
            let source = channel as u8;
            let first_psg = MdChannel::Psg1 as u8;
            mix.fm_enabled = if source < first_psg { 1 << source } else { 0 };
            mix.psg_enabled = if source >= first_psg {
                1 << (source - first_psg)
            } else {
                0
            };
        }
    }

    /// Solo an expansion source. Returns false if the installed expansion
    /// does not provide it. Change the selection before replay for stem export.
    pub fn solo_expansion(&mut self, source: ExpansionChannel) -> bool {
        match (self.chips.expansion.as_deref_mut(), source) {
            (Some(ExpansionFeed::Pcm(feed)), ExpansionChannel::Pcm(n)) if n < 8 => {
                feed.set_mask(1 << n);
            }
            (Some(ExpansionFeed::Pwm(_, mask)), ExpansionChannel::PwmLeft) => *mask = [true, false],
            (Some(ExpansionFeed::Pwm(_, mask)), ExpansionChannel::PwmRight) => {
                *mask = [false, true];
            }
            _ => return false,
        }
        self.chips.mix.fm_enabled = 0;
        self.chips.mix.psg_enabled = 0;
        true
    }

    /// Apply writes and emit indexed stereo frames over the half-open interval
    /// from the current cut to `end`. The chips reach `end`, where strobes
    /// and any grid frame remain pending for the next call.
    ///
    /// # Panics
    ///
    /// Panics if `end` precedes the current cut.
    pub fn render_until(&mut self, end: u64, emit: impl FnMut(u64, [i16; 2])) {
        self.replay_window(self.chips.mixer.at()..end, emit);
    }

    /// Replay the selected log window at the current output cut.
    /// Both chips and the PCM grid keep their accumulated state.
    ///
    /// # Panics
    /// Panics for a backwards window or a destination tick overflow.
    pub fn replay_window(&mut self, source: Range<u64>, emit: impl FnMut(u64, [i16; 2])) {
        let events = self.log.borrow().window(source.clone());
        self.chips
            .advance(source.end - source.start, source.start, events, emit);
    }

    /// Advance the chips without reading more writes from the log.
    ///
    /// # Panics
    /// Panics on destination tick overflow.
    pub fn render_tail(&mut self, ticks: u64, emit: impl FnMut(u64, [i16; 2])) {
        self.chips.advance(ticks, 0, &[], emit);
    }
}

impl Chips {
    fn advance(
        &mut self,
        duration: u64,
        source_start: u64,
        events: &[TimedWrite],
        mut emit: impl FnMut(u64, [i16; 2]),
    ) {
        let start = self.mixer.at();
        let end = start.checked_add(duration).expect("rig tick overflow");
        let mut audio = MdAudioFrontEnd {
            fm: &mut self.fm,
            psg: &mut self.psg,
            mixer: &mut self.mixer,
            filter: &mut self.filter,
            stems: &mut self.stems,
            reconstruction: &mut self.reconstruction,
            projection: POWER_ON_PROJECTION,
            board_filter: &mut self.board_filter,
            audible_filter: &mut self.audible_filter,
            fm_connected: true,
            mix: self.mix,
            next_tick: &mut self.next_tick,
            hz: self.hz,
        };
        let mut advance =
            |audio: &mut MdAudioFrontEnd<'_>, expansion: &mut Option<Box<ExpansionFeed>>, tick| {
                audio.advance_before(tick, true, (), |at, index, base| {
                    let add = expansion
                        .as_deref_mut()
                        .map_or([0; 2], |feed| feed.sample(at));
                    emit(index, MdMixer::mix_expansion(base, add));
                });
            };
        for event in events {
            let tick = start + (event.tick - source_start);
            advance(&mut audio, &mut self.expansion, tick);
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
                MdWrite::Opn2Data { part, value } => {
                    audio
                        .fm
                        .write(if part == Opn2Part::A { 1 } else { 3 }, value);
                }
                MdWrite::PsgWrite { value } => audio.psg.write(value),
                MdWrite::Pcm(write) => {
                    if let Some(ExpansionFeed::Pcm(feed)) = self.expansion.as_deref_mut() {
                        feed.write_md(tick, write);
                    }
                }
                MdWrite::Pwm { port, value } => {
                    if let Some(ExpansionFeed::Pwm(feed, _)) = self.expansion.as_deref_mut() {
                        feed.write_word(tick, port, value, false);
                    }
                }
            }
        }
        advance(&mut audio, &mut self.expansion, end);
    }
}

/// Alternate board feeds with the same half-open replay API.
pub enum BoardRig<
    M,
    S,
    N = EventLog<ngcd::NgcdWrite>,
    T = EventLog<a2600::TiaWrite>,
    P = EventLog<ngp::NgpWrite>,
    C = EventLog<neogeo::NeoGeoWrite>,
    L = EventLog<lynx::LynxWrite>,
    G = EventLog<gb::GbWrite>,
    A = EventLog<a7800::A7800Write>,
> {
    Md(Box<SoundRig<M>>),
    Sms(Box<sms::SmsRig<S>>),
    Ngcd(Box<ngcd::NgcdRig<N>>),
    A2600(Box<a2600::TiaRig<T>>),
    A7800(Box<a7800::A7800Rig<A>>),
    Ngp(Box<ngp::NgpRig<P>>),
    NeoGeo(Box<neogeo::NeoGeoRig<C>>),
    Lynx(Box<lynx::LynxRig<L>>),
    Gb(Box<gb::GbRig<G>>),
}

impl<
    M: Borrow<EventLog>,
    S: Borrow<EventLog<sms::SmsWrite>>,
    N: Borrow<EventLog<ngcd::NgcdWrite>>,
    T: Borrow<EventLog<a2600::TiaWrite>>,
    P: Borrow<EventLog<ngp::NgpWrite>>,
    C: Borrow<EventLog<neogeo::NeoGeoWrite>>,
    L: Borrow<EventLog<lynx::LynxWrite>>,
    G: Borrow<EventLog<gb::GbWrite>>,
    A: Borrow<EventLog<a7800::A7800Write>>,
> BoardRig<M, S, N, T, P, C, L, G, A>
{
    /// Replay a half-open source window on the current board.
    ///
    /// # Panics
    /// Panics for a backwards window or a destination tick overflow.
    pub fn replay_window(&mut self, ticks: Range<u64>, emit: impl FnMut(u64, [i16; 2])) {
        match self {
            Self::Md(rig) => rig.replay_window(ticks, emit),
            Self::Sms(rig) => rig.replay_window(ticks, emit),
            Self::Ngcd(rig) => rig.replay_window(ticks, emit),
            Self::A2600(rig) => rig.replay_window(ticks, emit),
            Self::A7800(rig) => rig.replay_window(ticks, emit),
            Self::Ngp(rig) => rig.replay_window(ticks, emit),
            Self::NeoGeo(rig) => rig.replay_window(ticks, emit),
            Self::Lynx(rig) => rig.replay_window(ticks, emit),
            Self::Gb(rig) => rig.replay_window(ticks, emit),
        }
    }

    /// Advance the board without replaying additional writes.
    ///
    /// # Panics
    /// Panics on destination tick overflow.
    pub fn render_tail(&mut self, ticks: u64, emit: impl FnMut(u64, [i16; 2])) {
        match self {
            Self::Md(rig) => rig.render_tail(ticks, emit),
            Self::Sms(rig) => rig.render_tail(ticks, emit),
            Self::Ngcd(rig) => rig.render_tail(ticks, emit),
            Self::A2600(rig) => rig.render_tail(ticks, emit),
            Self::A7800(rig) => rig.render_tail(ticks, emit),
            Self::Ngp(rig) => rig.render_tail(ticks, emit),
            Self::NeoGeo(rig) => rig.render_tail(ticks, emit),
            Self::Lynx(rig) => rig.render_tail(ticks, emit),
            Self::Gb(rig) => rig.render_tail(ticks, emit),
        }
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
