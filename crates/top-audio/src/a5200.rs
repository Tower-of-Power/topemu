// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 board coupling and canonical PCM (ADR-0036 §5).
//!
//! Integrate the held, coupled mono level over exact 48 kHz intervals, then
//! saturate and duplicate it. The box average suppresses aliasing from
//! decimation of the POKEY pin holds. The coupling pole is a provisional
//! TopEmu profile, pending hardware measurements (U-1918).

use core::num::NonZeroU32;

use top_state::Pod;

const NTSC_GRID: NonZeroU32 = NonZeroU32::new(161_079_525).unwrap();
#[cfg(test)]
const HZ: u64 = NTSC_GRID.get() as u64;
pub const RATE: u32 = 48_000;
pub const PROFILE: u8 = 1;
const SPEAKER_GAIN: i32 = 2_048;
const DC_SHIFT: u32 = 24;
const DC_SCALE: i64 = 1 << DC_SHIFT;
// A one-pole DC estimator at the 3,579,545 Hz half-clock rate.
// 589 / 2^24 places the pole at approximately 20 Hz.
const DC_COEFFICIENT: i64 = 589;
const LOW: i32 = -31_696;
const HIGH: i32 = SPEAKER_GAIN;
const RANGE: i32 = HIGH - LOW;

/// Coupling history, held level and open PCM box.
#[derive(Clone, Copy, Pod)]
pub struct Mixer {
    #[id(1)]
    dc: i64,
    #[id(2)]
    held: i32,
    #[id(3)]
    at: u64,
    #[id(4)]
    index: u64,
    #[id(5)]
    area: i64,
    #[id(6)]
    speaker: bool,
}

impl Mixer {
    pub const POWER_ON: Self = Self {
        dc: 0,
        held: 0,
        at: 0,
        index: 0,
        area: 0,
        speaker: false,
    };

    /// Apply the separate board source driven by a CONSOL write.
    pub const fn set_speaker(&mut self, enabled: bool) {
        self.speaker = enabled;
    }

    /// Whether the console speaker source is driven.
    #[must_use]
    pub const fn speaker(&self) -> bool {
        self.speaker
    }

    /// Update the coupled level after all bus and chip effects at a native
    /// POKEY edge. An output edge at the same time belongs to the old hold.
    ///
    /// # Panics
    /// Call in timestamp order with POKEY's signed pin excursion.
    #[inline]
    pub fn clock(&mut self, at: u64, pin: i16, emit: impl FnMut(u64, [i16; 2])) {
        self.clock_at_rate(NTSC_GRID, at, pin, emit);
    }

    /// Clock the held level on a fixed machine grid. Use the same grid rate
    /// for the entire mixer lifetime, including after restore.
    ///
    /// # Panics
    /// Call in timestamp order with POKEY's signed pin excursion.
    #[inline]
    pub fn clock_at_rate(
        &mut self,
        grid: NonZeroU32,
        at: u64,
        pin: i16,
        emit: impl FnMut(u64, [i16; 2]),
    ) {
        let input = i32::from(pin) + i32::from(self.speaker) * SPEAKER_GAIN;
        let error = i64::from(input) * DC_SCALE - self.dc;
        let level = i32::try_from(error / DC_SCALE).expect("bounded POKEY board excursion");
        self.dc += error * DC_COEFFICIENT / DC_SCALE;
        if level != self.held {
            self.advance_at_rate(u64::from(grid.get()), at, true, emit);
            self.held = level;
        }
    }

    /// Clock a fixed pin level at regularly spaced timestamps, starting at `first`.
    ///
    /// # Panics
    /// Call in timestamp order, with the final timestamp representable in `u64`.
    pub fn clock_constant(
        &mut self,
        first: u64,
        period: u64,
        clocks: u16,
        pin: i16,
        emit: impl FnMut(u64, [i16; 2]),
    ) {
        self.clock_constant_at_rate(NTSC_GRID, first, period, clocks, pin, emit);
    }

    /// Clock a fixed pin level on the mixer's fixed machine grid.
    /// Use the same grid rate for its entire lifetime, including after restore.
    ///
    /// # Panics
    /// Call in timestamp order, with the final timestamp representable in `u64`.
    pub fn clock_constant_at_rate(
        &mut self,
        grid: NonZeroU32,
        first: u64,
        period: u64,
        clocks: u16,
        pin: i16,
        mut emit: impl FnMut(u64, [i16; 2]),
    ) {
        let input = i32::from(pin) + i32::from(self.speaker) * SPEAKER_GAIN;
        let target = i64::from(input) * DC_SCALE;
        let error = target - self.dc;
        // The error cannot cross zero while the input is constant.
        let sign = if error < 0 { -1 } else { 1 };
        let mut magnitude = error * sign;
        let mut held = i64::from(self.held) * sign;
        let hz = u64::from(grid.get());
        for offset in 0..clocks {
            let level = magnitude >> DC_SHIFT;
            if level != held {
                self.advance_at_rate(hz, first + u64::from(offset) * period, true, &mut emit);
                held = level;
                self.held = i32::try_from(level * sign).expect("bounded POKEY board excursion");
            }
            // Each clock truncates the update independently.
            let step = (magnitude * DC_COEFFICIENT) >> DC_SHIFT;
            if step == 0 {
                break;
            }
            magnitude -= step;
        }
        self.dc = target - magnitude * sign;
    }

    /// Advance the held level to an exclusive cut and emit the closed boxes.
    pub fn finish(&mut self, cut: u64, emit: impl FnMut(u64, [i16; 2])) {
        self.finish_at_rate(NTSC_GRID, cut, emit);
    }

    /// Finish an exclusive cut using the mixer's fixed machine grid rate.
    /// Use the same rate for its entire lifetime, including after restore.
    #[inline]
    pub fn finish_at_rate(&mut self, grid: NonZeroU32, cut: u64, emit: impl FnMut(u64, [i16; 2])) {
        self.advance_at_rate(u64::from(grid.get()), cut, false, emit);
    }

    #[inline]
    fn advance_at_rate(
        &mut self,
        hz: u64,
        to: u64,
        through: bool,
        mut emit: impl FnMut(u64, [i16; 2]),
    ) {
        // A native edge usually stays within the open box. Bound both
        // products before projecting in u64, including on very long runs.
        if to <= u64::MAX / u64::from(RATE) && self.index <= u64::MAX / hz && self.at <= to {
            let scaled = to * u64::from(RATE);
            let edge = self.index * hz;
            if scaled < edge || !through && scaled == edge {
                let duration = (to - self.at) * u64::from(RATE);
                self.area +=
                    i64::from(self.held) * i64::try_from(duration).expect("within one PCM box");
                self.at = to;
                return;
            }
        }
        let to_scaled = u128::from(to) * u128::from(RATE);
        let mut start = u128::from(self.at) * u128::from(RATE);
        let mut edge = u128::from(self.index) * u128::from(hz);
        while edge < to_scaled || through && edge == to_scaled {
            self.integrate(edge - start);
            let mean = self.area / i64::try_from(hz).expect("bounded box duration");
            let pcm = i16::try_from(mean).unwrap_or(if mean < 0 { i16::MIN } else { i16::MAX });
            emit(self.index, [pcm; 2]);
            self.index += 1;
            self.area = 0;
            start = edge;
            edge += u128::from(hz);
        }
        self.integrate(to_scaled - start);
        self.at = to;
    }

    fn integrate(&mut self, duration: u128) {
        self.area += i64::from(self.held) * i64::try_from(duration).expect("within one PCM box");
    }

    #[must_use]
    #[inline]
    pub fn valid_at(self, cut: u64) -> bool {
        self.valid_at_rate(NTSC_GRID, cut)
    }

    /// Validate a checkpoint using the grid rate fixed at mixer creation.
    /// The caller must enforce the same rate in the machine identity.
    #[must_use]
    #[inline]
    pub fn valid_at_rate(self, grid: NonZeroU32, cut: u64) -> bool {
        let hz = u128::from(grid.get());
        let now = u128::from(cut) * u128::from(RATE);
        let start = u128::from(self.index.saturating_sub(1)) * hz;
        self.at == cut
            && (cut != 0 || (self.dc, self.held, self.speaker) == (0, 0, false))
            && u128::from(self.index) == now.div_ceil(hz)
            && (i64::from(LOW) * DC_SCALE..=i64::from(HIGH) * DC_SCALE).contains(&self.dc)
            && (-RANGE..=RANGE).contains(&self.held)
            && u128::from(self.area.unsigned_abs()) <= (now - start) * RANGE as u128
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;
    use alloc::vec::Vec;

    use super::*;

    use self::reference::{reference_advance, reference_clock};

    fn rate_witness(grid: NonZeroU32, expected: &[i16]) {
        let mut state = Mixer::POWER_ON;
        let mut actual = Vec::new();
        let mut capture = |index, frame| actual.push((index, frame));
        state.clock_at_rate(grid, 0, -12_000, &mut capture);
        state.set_speaker(true);
        state.clock_at_rate(grid, 1_000, 0, &mut capture);
        state.set_speaker(false);
        state.clock_at_rate(grid, 4_100, -4_000, &mut capture);
        state.finish_at_rate(grid, 10_001, capture);
        let expected = expected
            .iter()
            .enumerate()
            .map(|(index, level)| (index as u64, [*level; 2]));
        assert!(actual.into_iter().eq(expected));
        assert!(state.valid_at_rate(grid, 10_001));
    }

    #[test]
    fn xegs_ntsc_pcm_uses_its_exact_rate() {
        rate_witness(NTSC_GRID, &[0, -2_138, -2_658]);
    }

    #[test]
    fn xegs_pal_pcm_uses_its_exact_rate() {
        rate_witness(
            NonZeroU32::new(159_610_272).unwrap(),
            &[0, -2_176, -2_590, -3_999],
        );
    }

    mod reference {
        use super::*;

        pub(super) fn reference_clock(
            mixer: &mut Mixer,
            at: u64,
            pin: i16,
            emit: impl FnMut(u64, [i16; 2]),
        ) {
            let input = i32::from(pin) + i32::from(mixer.speaker) * SPEAKER_GAIN;
            let error = i64::from(input) * DC_SCALE - mixer.dc;
            let level = i32::try_from(error / DC_SCALE).expect("bounded POKEY board excursion");
            mixer.dc += error * DC_COEFFICIENT / DC_SCALE;
            if level != mixer.held {
                reference_advance(mixer, at, true, emit);
                mixer.held = level;
            }
        }

        pub(super) fn reference_advance(
            mixer: &mut Mixer,
            to: u64,
            through: bool,
            mut emit: impl FnMut(u64, [i16; 2]),
        ) {
            let to_scaled = u128::from(to) * u128::from(RATE);
            let mut start = u128::from(mixer.at) * u128::from(RATE);
            let mut edge = u128::from(mixer.index) * u128::from(HZ);
            while edge < to_scaled || through && edge == to_scaled {
                mixer.integrate(edge - start);
                let mean = mixer.area / i64::try_from(HZ).expect("bounded box duration");
                let pcm = i16::try_from(mean).unwrap_or(if mean < 0 { i16::MIN } else { i16::MAX });
                emit(mixer.index, [pcm; 2]);
                mixer.index += 1;
                mixer.area = 0;
                start = edge;
                edge += u128::from(HZ);
            }
            mixer.integrate(to_scaled - start);
            mixer.at = to;
        }
    }

    #[test]
    fn fast_projection_matches_original_mixer_across_wide_boundaries() {
        let mut bits = 0x467e_b173_u32;
        for base in [0, u64::MAX / u64::from(RATE) - 1024, u64::MAX - 4_000_000] {
            let index = u128::from(base) * u128::from(RATE);
            let mut mixer = Mixer {
                at: base,
                index: u64::try_from(index.div_ceil(u128::from(HZ))).unwrap(),
                ..Mixer::POWER_ON
            };
            let mut reference = mixer;
            let mut fast_frames = Vec::new();
            let mut reference_frames = Vec::new();
            let mut at = base;
            let mut pin = 0;
            for step in 0..100_000 {
                bits ^= bits << 13;
                bits ^= bits >> 17;
                bits ^= bits << 5;
                let [a, b, _, d] = bits.to_le_bytes();
                if d.trailing_zeros() >= 5 {
                    pin = i16::from_le_bytes([a, b]);
                }
                if d == 0 {
                    mixer.set_speaker(a & 1 != 0);
                    reference.set_speaker(a & 1 != 0);
                }
                if step % 127 == 0 {
                    mixer.finish(at, |i, p| fast_frames.push((i, p)));
                    reference_advance(&mut reference, at, false, |i, p| {
                        reference_frames.push((i, p));
                    });
                } else {
                    mixer.clock(at, pin, |i, p| fast_frames.push((i, p)));
                    reference_clock(&mut reference, at, pin, |i, p| {
                        reference_frames.push((i, p));
                    });
                }
                assert_eq!(fast_frames, reference_frames);
                fast_frames.clear();
                reference_frames.clear();
                assert_eq!(
                    (
                        mixer.at,
                        mixer.index,
                        mixer.area,
                        mixer.held,
                        mixer.dc,
                        mixer.speaker
                    ),
                    (
                        reference.at,
                        reference.index,
                        reference.area,
                        reference.held,
                        reference.dc,
                        reference.speaker
                    )
                );
                at += if d.trailing_zeros() >= 4 { 384 } else { 1 };
            }
        }
    }

    #[test]
    fn constant_pin_batches_match_single_clocks_and_full_state() {
        let mut batch = Mixer::POWER_ON;
        let mut single = batch;
        let mut bulk_pcm = Vec::new();
        let mut single_pcm = Vec::new();
        let mut bits = 0x1aa3_88e7_u32;
        // A 45-tick cadence crosses fractional box boundaries and exact ties.
        let mut at = 0;
        for run in 0..8192 {
            bits ^= bits << 13;
            bits ^= bits >> 17;
            bits ^= bits << 5;
            let [lo, hi, duration, control] = bits.to_le_bytes();
            let pin = if control.trailing_zeros() >= 2 {
                0
            } else {
                i16::from_le_bytes([lo, hi])
            };
            let clocks = u16::from(duration) + 1;
            let speaker = control & 4 != 0;
            batch.set_speaker(speaker);
            single.set_speaker(speaker);
            batch.clock_constant(at, 45, clocks, pin, |i, p| bulk_pcm.push((i, p)));
            for _ in 0..clocks {
                single.clock(at, pin, |i, p| single_pcm.push((i, p)));
                at += 45;
            }
            if run % 7 == 0 {
                batch.finish(at - 23, |i, p| bulk_pcm.push((i, p)));
                single.finish(at - 23, |i, p| single_pcm.push((i, p)));
            }
            assert_eq!(bulk_pcm, single_pcm);
            bulk_pcm.clear();
            single_pcm.clear();
            assert_eq!(
                (
                    batch.dc,
                    batch.held,
                    batch.at,
                    batch.index,
                    batch.area,
                    batch.speaker
                ),
                (
                    single.dc,
                    single.held,
                    single.at,
                    single.index,
                    single.area,
                    single.speaker
                ),
            );
        }
    }

    #[test]
    fn constant_pin_batches_use_the_machine_grid_across_sample_edges_and_splits() {
        for grid in [NTSC_GRID, NonZeroU32::new(159_610_272).unwrap()] {
            let mut batch = Mixer::POWER_ON;
            let mut fixed = batch;
            let mut single = batch;
            let mut batched_pcm = Vec::new();
            let mut fixed_pcm = Vec::new();
            let mut single_pcm = Vec::new();
            let mut at = 0;
            for (speaker, pin) in [(false, -21_000), (true, 0), (false, -4_000)] {
                batch.set_speaker(speaker);
                fixed.set_speaker(speaker);
                single.set_speaker(speaker);
                for clocks in [1, 73, 2, 77, 311, 7] {
                    batch.clock_constant_at_rate(grid, at, 45, clocks, pin, |i, p| {
                        batched_pcm.push((i, p));
                    });
                    if grid == NTSC_GRID {
                        fixed.clock_constant(at, 45, clocks, pin, |i, p| fixed_pcm.push((i, p)));
                    }
                    for _ in 0..clocks {
                        single.clock_at_rate(grid, at, pin, |i, p| single_pcm.push((i, p)));
                        at += 45;
                    }
                }
                batch.finish_at_rate(grid, at, |i, p| batched_pcm.push((i, p)));
                single.finish_at_rate(grid, at, |i, p| single_pcm.push((i, p)));
                assert_eq!(batched_pcm, single_pcm);
                assert_eq!(
                    (batch.dc, batch.held, batch.at, batch.index, batch.area),
                    (single.dc, single.held, single.at, single.index, single.area)
                );
                if grid == NTSC_GRID {
                    fixed.finish(at, |i, p| fixed_pcm.push((i, p)));
                    assert_eq!(batched_pcm, fixed_pcm);
                }
            }
        }
    }

    #[test]
    fn rational_projection_keeps_the_fractional_tail_of_a_native_edge() {
        let mut mixer = Mixer {
            held: 20_000,
            ..Mixer::POWER_ON
        };
        let mut frames = Vec::new();
        // One tick before floor(HZ / RATE), leave a negative step.
        mixer.advance_at_rate(HZ, 3_354, true, |i, p| frames.push((i, p)));
        mixer.held = -20_000;
        mixer.finish(3_355, |i, p| frames.push((i, p)));
        assert_eq!(frames, [(0, [0; 2])]);
        mixer.finish(3_356, |i, p| frames.push((i, p)));
        let old_area = 3_354 * i64::from(RATE) * 20_000;
        let new_area = (i64::try_from(HZ).unwrap() - 3_354 * i64::from(RATE)) * -20_000;
        let mean = i16::try_from((old_area + new_area) / i64::try_from(HZ).unwrap()).unwrap();
        assert_eq!(frames, [(0, [0; 2]), (1, [mean; 2])]);
        assert!(mixer.valid_at(3_356));
    }
}
