// SPDX-License-Identifier: MPL-2.0
//! Effect-time audio playback for the Atari Lynx Mikey chip.
//!
//! The rig wraps [`top_mikey::Mikey`]'s 10-bit shared prescaler,
//! [`top_mikey::Audio`]'s four 12-bit LFSR channels and Lynx II stereo matrix,
//! and the canonical integer `3 / 1,000` 48 kHz rational mixer (`MIXER_REV = 1`,
//! ADR-0027 §1.5, matching `crates/top-core/src/lynx/audio.rs` bit for bit).
//!
//! Time zero is cold power-on on the 16 MHz master clock (`1` tick = `62.5 ns`).
//! Each tick `at` executes in the board's canonical intra-tick order:
//!
//! 1. **Phase 1:** close sample `i` if `at == B(i + 1) = floor((i + 1) * 1_000 / 3)`
//!    using held pre-tick stems and active ear weights.
//! 2. **Phase 3:** advance Mikey's 10-bit shared prescaler and clock due audio
//!    channels and arbitration slots (`mikey.tick_timers_with_audio`).
//! 3. **Phase 7:** apply all timed Mikey audio writes (`$FD20–$FD50`) stamped
//!    at `at` in `(tick, seq)` order.
//! 4. **End of tick:** latch post-tick stems and active ear weights and integrate
//!    `[at, at + 1)` into `partial_area`.

use core::{borrow::Borrow, ops::Range};

use top_mikey::{Audio, Mikey};
use top_state::file::PowerOn;

use crate::{EventLog, TimedWrite};

/// Master crystal rate in ticks per second (16 MHz, ADR-0027 §1.3).
pub const TICKS_PER_SECOND: u64 = 16_000_000;
/// Standard 60 Hz LCD line duration (`TIM0BKUP = 158` at 1 us = 2,544 ticks).
pub const LINE_TICKS: u64 = 2_544;
/// Standard 60 Hz LCD frame height (`TIM2BKUP = 104` -> 105 lines).
pub const FIELD_LINES: u64 = 105;
/// Standard 60 Hz driver field duration (`105 * 2,544 = 267,120` master ticks).
pub const FIELD_TICKS: u64 = LINE_TICKS * FIELD_LINES;
/// Canonical Lynx 48 kHz integer mixer revision (ADR-0027 §1.5).
pub const MIXER_REV: u32 = 1;

/// First Mikey audio channel register offset (`$FD20`, `AUD0VOL`).
pub const AUD_BASE: u8 = 0x20;
/// First Lynx II channel attenuation register offset (`$FD40`, `ATTEN_A`).
pub const ATTEN_BASE: u8 = 0x40;
/// Lynx II pan-enable register offset (`$FD44`, `MPAN`).
pub const MPAN: u8 = 0x44;
/// Lynx II stereo-disable register offset (`$FD50`, `MSTEREO`).
pub const MSTEREO: u8 = 0x50;

/// Closing master tick `B(n) = floor(n * 1_000 / 3)` on the 16 MHz / 48 kHz grid.
#[must_use]
pub fn boundary(n: u64) -> u64 {
    u64::try_from(u128::from(n) * 1_000 / 3).unwrap_or(u64::MAX)
}

/// Retail Atari Lynx audio board variant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Board {
    /// Atari Lynx I: mono sum, `$FD40–$FD50` unmapped.
    LynxI,
    /// Atari Lynx II ("Hayato"): stereo `ATTEN_A–D`, `MPAN`, `MSTEREO`.
    LynxII,
}

impl Board {
    #[must_use]
    pub const fn is_lynx_ii(self) -> bool {
        matches!(self, Self::LynxII)
    }

    #[must_use]
    pub const fn ticks_per_second(self) -> u64 {
        TICKS_PER_SECOND
    }

    #[must_use]
    pub const fn field_ticks(self) -> u64 {
        FIELD_TICKS
    }

    /// Derive the Mikey prescaler power-on seed byte matching `System<Lynx>`
    /// for a durable session `seed`.
    #[must_use]
    pub fn mikey_phase_seed(self, seed: u64) -> u8 {
        PowerOn {
            seed,
            ..PowerOn::default()
        }
        .byte(*b"MIKY", u8::from(self.is_lynx_ii()), 1, 0)
    }
}

/// One of Mikey's four LFSR audio channels (`$FD20–$FD3F`).
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum LynxChannel {
    Aud0 = 0,
    Aud1 = 1,
    Aud2 = 2,
    Aud3 = 3,
}

impl LynxChannel {
    pub const ALL: [Self; 4] = [Self::Aud0, Self::Aud1, Self::Aud2, Self::Aud3];

    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    #[must_use]
    pub const fn from_index(index: u8) -> Option<Self> {
        match index {
            0 => Some(Self::Aud0),
            1 => Some(Self::Aud1),
            2 => Some(Self::Aud2),
            3 => Some(Self::Aud3),
            _ => None,
        }
    }
}

/// A timed write to a Mikey audio register (`$FD20–$FD50`, stored as low byte `$20–$50`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LynxWrite {
    pub reg: u8,
    pub value: u8,
}

impl LynxWrite {
    /// Register offset for channel `channel` and sub-register `offset` (`0..=7`).
    #[must_use]
    pub const fn channel_reg(channel: LynxChannel, offset: u8) -> u8 {
        AUD_BASE + (channel as u8) * 8 + (offset & 7)
    }

    /// Lynx II attenuation register offset (`ATTEN_A`..`ATTEN_D`, `$40..=$43`).
    #[must_use]
    pub const fn atten_reg(channel: LynxChannel) -> u8 {
        ATTEN_BASE + channel as u8
    }

    /// Whether `reg` is a writable Mikey audio or Lynx II stereo register.
    #[must_use]
    pub const fn is_audio_reg(reg: u8) -> bool {
        matches!(reg, 0x20..=0x44 | 0x50)
    }
}

/// Power-on Mikey audio channels and the canonical 48 kHz integer mixer.
pub struct LynxRig<L> {
    log: L,
    chips: Chips,
}

struct Chips {
    mikey: Mikey,
    audio: Audio,
    index: u64,
    next_edge: u64,
    phase_rem: u16,
    partial_area: [i64; 2],
    cut: u64,
    solo: Option<LynxChannel>,
}

impl<L: Borrow<EventLog<LynxWrite>>> LynxRig<L> {
    /// A rig at power-on with deterministic prescaler phase seed `0`.
    #[must_use]
    pub fn new(log: L, board: Board) -> Self {
        Self::with_phase_seed(log, board, 0)
    }

    /// A rig at power-on with an explicit Mikey prescaler phase seed byte
    /// (matching [`Board::mikey_phase_seed`]).
    #[must_use]
    pub fn with_phase_seed(log: L, board: Board, phase_seed: u8) -> Self {
        let lynx_ii = board.is_lynx_ii();
        Self {
            log,
            chips: Chips {
                mikey: Mikey::power_on(lynx_ii, phase_seed),
                audio: Audio::power_on(lynx_ii),
                index: 0,
                next_edge: boundary(1),
                phase_rem: 1,
                partial_area: [0; 2],
                cut: 0,
                solo: None,
            },
        }
    }

    /// Solo one audio channel, or restore all four with `None`.
    pub const fn solo(&mut self, channel: Option<LynxChannel>) {
        self.chips.solo = channel;
    }

    /// Render from the current cut to the exclusive `end` tick.
    ///
    /// # Panics
    /// Panics if `end` precedes the current cut.
    pub fn render_until(&mut self, end: u64, emit: impl FnMut(u64, [i16; 2])) {
        self.replay_window(self.chips.cut..end, emit);
    }

    /// Replay a half-open source window at the current output cut, preserving
    /// Mikey prescaler, LFSR, and 48 kHz mixer phase.
    ///
    /// # Panics
    /// Panics for a backwards window or a destination tick overflow.
    pub fn replay_window(&mut self, source: Range<u64>, emit: impl FnMut(u64, [i16; 2])) {
        assert!(source.start <= source.end, "backwards window");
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
    fn effective_weights(&self) -> [[u8; 4]; 2] {
        let mut weights = self.audio.active_weights();
        if let Some(channel) = self.solo {
            let keep = channel.index();
            for ear in &mut weights {
                for (idx, weight) in ear.iter_mut().enumerate() {
                    if idx != keep {
                        *weight = 0;
                    }
                }
            }
        }
        weights
    }

    fn ear_levels(stems: [i8; 4], weights: [[u8; 4]; 2]) -> [i64; 2] {
        core::array::from_fn(|ear| {
            let sum: i64 = stems
                .iter()
                .zip(weights[ear])
                .map(|(&stem, weight)| i64::from(stem) * i64::from(weight))
                .sum();
            sum * 4
        })
    }

    fn close_due(&mut self, at: u64, emit: &mut impl FnMut(u64, [i16; 2])) {
        if at != self.next_edge {
            return;
        }
        let width: i64 = if self.phase_rem == 0 { 334 } else { 333 };
        let frame = [
            i16::try_from((self.partial_area[0] / width).clamp(-32_768, 32_767))
                .expect("clamped left sample fits in i16"),
            i16::try_from((self.partial_area[1] / width).clamp(-32_768, 32_767))
                .expect("clamped right sample fits in i16"),
        ];
        emit(self.index, frame);
        let step = u64::from(self.phase_rem + 1_000) / 3;
        self.next_edge = self.next_edge.saturating_add(step);
        self.phase_rem = (self.phase_rem + 1_000) % 3;
        self.index += 1;
        self.partial_area = [0; 2];
    }

    fn advance(
        &mut self,
        duration: u64,
        source_start: u64,
        events: &[TimedWrite<LynxWrite>],
        mut emit: impl FnMut(u64, [i16; 2]),
    ) {
        let start = self.cut;
        let end = start.checked_add(duration).expect("rig tick overflow");
        let mut cursor = 0usize;
        for at in start..end {
            // Phase 1: close any due 48 kHz sample using held pre-tick stems.
            self.close_due(at, &mut emit);
            // Phase 3: advance Mikey prescaler and clock audio channels.
            let _ = self.mikey.tick_timers_with_audio(&mut self.audio);
            // Phase 7: apply all audio register writes stamped at `at`.
            while let Some(event) = events.get(cursor) {
                let dest = start + (event.tick - source_start);
                if dest != at {
                    break;
                }
                let _ = self.audio.write(event.write.reg, event.write.value, None);
                cursor += 1;
            }
            // End of tick `at`: integrate post-tick stems over [at, at + 1).
            let levels = Self::ear_levels(self.audio.stems(), self.effective_weights());
            self.partial_area[0] += levels[0];
            self.partial_area[1] += levels[1];
        }
        self.cut = end;
    }
}

#[cfg(test)]
mod tests {
    use alloc::{vec, vec::Vec};

    use super::*;

    fn log(strobes: &[(u64, u8, u8)]) -> EventLog<LynxWrite> {
        EventLog::new(
            strobes
                .iter()
                .enumerate()
                .map(|(seq, &(tick, reg, value))| TimedWrite {
                    tick,
                    seq: seq as u64,
                    write: LynxWrite { reg, value },
                })
                .collect(),
        )
        .unwrap()
    }

    fn render(log: &EventLog<LynxWrite>, board: Board, cuts: &[u64]) -> Vec<(u64, [i16; 2])> {
        let mut rig = LynxRig::new(log, board);
        let mut frames = Vec::new();
        let mut last = 0;
        for &cut in cuts {
            rig.replay_window(last..cut, |index, frame| frames.push((index, frame)));
            last = cut;
        }
        frames
    }

    #[test]
    fn silence_and_exact_sample_count() {
        let empty = EventLog::<LynxWrite>::default();
        // [0, 10_000) emits 29 samples (B(29) = 9666 < 10000, B(30) = 10000 pending).
        let frames = render(&empty, Board::LynxII, &[10_000]);
        assert_eq!(frames.len(), 29);
        assert!(frames.iter().all(|&(_, frame)| frame == [0, 0]));
        // Advancing by 1 tick to 10_001 emits sample 29 (total 30).
        let frames_plus = render(&empty, Board::LynxII, &[10_001]);
        assert_eq!(frames_plus.len(), 30);
    }

    #[test]
    fn lynx_i_mono_and_lynx_ii_stereo_attenuation() {
        let log = log(&[
            (10, LynxWrite::channel_reg(LynxChannel::Aud0, 2), 50), // AUD0OUTVAL = 50
            (20, LynxWrite::atten_reg(LynxChannel::Aud0), 0xa4),    // L=10, R=4
            (30, MPAN, 0x11),                                       // CH0 L&R atten
        ]);
        let l1 = render(&log, Board::LynxI, &[1_001]);
        let l2 = render(&log, Board::LynxII, &[1_001]);
        // Settled sample 1 and 2: Lynx I ignores ATTEN/MPAN -> [3000, 3000]; Lynx II -> [2000, 800].
        assert_eq!(l1[1], (1, [3_000, 3_000]));
        assert_eq!(l1[2], (2, [3_000, 3_000]));
        assert_eq!(l2[1], (1, [2_000, 800]));
        assert_eq!(l2[2], (2, [2_000, 800]));
    }

    #[test]
    fn lfsr_tone_split_invariance_and_solo() {
        let log = log(&[
            (100, LynxWrite::channel_reg(LynxChannel::Aud0, 0), 60), // VOL
            (101, LynxWrite::channel_reg(LynxChannel::Aud0, 1), 0x01), // SHFTFB (square)
            (102, LynxWrite::channel_reg(LynxChannel::Aud0, 4), 141), // TBACK (~440 Hz @ 8us)
            (103, LynxWrite::channel_reg(LynxChannel::Aud0, 6), 141), // COUNT
            (104, LynxWrite::channel_reg(LynxChannel::Aud0, 5), 0x1b), // RELOAD | COUNT | 8us
            (200, LynxWrite::channel_reg(LynxChannel::Aud1, 0), 40),
            (201, LynxWrite::channel_reg(LynxChannel::Aud1, 1), 0x03),
            (202, LynxWrite::channel_reg(LynxChannel::Aud1, 4), 100),
            (203, LynxWrite::channel_reg(LynxChannel::Aud1, 6), 100),
            (204, LynxWrite::channel_reg(LynxChannel::Aud1, 5), 0x1b),
        ]);
        let end = 20_000;
        let whole = render(&log, Board::LynxII, &[end]);
        assert!(whole.iter().any(|&(_, frame)| frame != [0, 0]));
        for cuts in [
            vec![1, end],
            vec![332, 333, 334, 666, 1_000, 1_001, end],
            vec![100, 104, 200, 204, 5_000, 12_345, end],
        ] {
            assert_eq!(render(&log, Board::LynxII, &cuts), whole, "{cuts:?}");
        }

        let mut solo0 = LynxRig::new(&log, Board::LynxII);
        solo0.solo(Some(LynxChannel::Aud0));
        let mut ch0 = Vec::new();
        solo0.render_until(end, |i, f| ch0.push((i, f)));

        let mut solo1 = LynxRig::new(&log, Board::LynxII);
        solo1.solo(Some(LynxChannel::Aud1));
        let mut ch1 = Vec::new();
        solo1.render_until(end, |i, f| ch1.push((i, f)));

        assert_ne!(ch0, whole);
        assert_ne!(ch1, whole);
        assert_ne!(ch0, ch1);
    }

    #[test]
    fn loop_replay_and_tail_keep_contiguous_indices() {
        let log = log(&[(50, LynxWrite::channel_reg(LynxChannel::Aud0, 2), 25)]);
        let mut rig = LynxRig::new(&log, Board::LynxII);
        let mut frames = Vec::new();
        rig.replay_window(0..5_000, |i, f| frames.push((i, f)));
        rig.replay_window(1_000..5_000, |i, f| frames.push((i, f)));
        rig.render_tail(2_000, |i, f| frames.push((i, f)));
        assert!(frames.windows(2).all(|pair| pair[1].0 == pair[0].0 + 1));
    }
}
