// SPDX-License-Identifier: MPL-2.0
//! PSG projection onto the canonical PCM grid.
//!
//! # PSG mixing
//!
//! The MD filter applies the canonical audio low-pass and fractional
//! sample timing to the combined PSG stem, including noise and test output
//! (ADR-0005 §4, reference \[2] in the crate header). The chip exposes raw
//! gate transitions separately. A steady 50% carrier above output Nyquist
//! contributes its mean level. That rate-conversion requirement follows
//! from the tone model \[1] and allows period-one attenuation writes to
//! supply a baseband signal.

use top_state::pod_struct;

use crate::{PSG_GAIN_DENOMINATOR, PSG_GAIN_NUMERATOR, grid_tick};

/// Time-weighted integration of a board's routed PSG levels between PCM
/// edges (ADR-0015). The board supplies the level held over each interval.
#[derive(Clone, Copy)]
pub struct PsgMixer {
    at: u64,
    index: u64,
    area: [i64; 2],
}

pod_struct!(PsgMixer { 1 => at: u64, 2 => index: u64, 3 => area: [i64; 2] });

impl PsgMixer {
    pub const SILENT: Self = Self {
        at: 0,
        index: 0,
        area: [0; 2],
    };

    #[must_use]
    pub const fn at(&self) -> u64 {
        self.at
    }

    #[must_use]
    pub const fn index(&self) -> u64 {
        self.index
    }

    #[must_use]
    pub fn next_tick(&self, hz: u64) -> u64 {
        grid_tick(self.index, hz)
    }

    /// Integrated milli-level × ticks on each side since the last PCM edge.
    #[must_use]
    pub const fn partial_area(&self) -> [i64; 2] {
        self.area
    }

    /// Account for an unchanged stereo level from the current tick to
    /// `at`. The caller ends the span at or before the next PCM edge.
    ///
    /// # Panics
    /// If the caller goes backward or the interval does not fit in i64.
    pub fn hold_until(&mut self, at: u64, levels: [i16; 2]) {
        let elapsed = i64::try_from(at - self.at).expect("PCM interval fits in i64");
        for (area, level) in self.area.iter_mut().zip(levels) {
            *area += i64::from(level) * elapsed;
        }
        self.at = at;
    }

    fn elapsed(&self, hz: u64) -> u64 {
        self.at - grid_tick(self.index.saturating_sub(1), hz)
    }

    /// Finish the current PCM interval at its grid edge. Frame zero
    /// ends at power-on and has no preceding signal.
    ///
    /// # Panics
    /// If the sample interval does not fit in i64.
    #[must_use]
    pub fn sample(&mut self, hz: u64) -> [i16; 2] {
        debug_assert_eq!(self.at, self.next_tick(hz));
        let duration = i64::try_from(self.elapsed(hz).max(1)).expect("PCM interval fits in i64");
        self.index += 1;
        core::mem::take(&mut self.area).map(|area| {
            let pcm =
                area * i64::from(PSG_GAIN_NUMERATOR) / (duration * i64::from(PSG_GAIN_DENOMINATOR));
            i16::try_from(pcm).unwrap_or(if pcm < 0 { i16::MIN } else { i16::MAX })
        })
    }

    #[must_use]
    pub fn valid(&self, hz: u64) -> bool {
        self.valid_with_level_limit(hz, 4000)
    }

    /// Check mixer state when the board supplies additional sound sources.
    #[must_use]
    pub fn valid_with_level_limit(&self, hz: u64, max_level: u16) -> bool {
        if self.index == 0 {
            return self.at == 0 && self.area == [0; 2];
        }
        self.at >= grid_tick(self.index - 1, hz)
            && self.at < self.next_tick(hz)
            && self.area.iter().all(|area| {
                area.unsigned_abs() <= self.elapsed(hz).saturating_mul(u64::from(max_level))
            })
    }
}

// One visit per channel every 16 input clocks, with the first noise counter
// visit on input clock 3 after power-on. MD time counts three ticks per MCLK.
const PERIOD: u16 = 16 * 45;
const OFFSET: u64 = 3 * 45;

// Blackman-windowed sinc, cutoff 0.084 cycles per sample. For n = -31..31,
// normalize sinc(2 * cutoff * n) * (0.42 + 0.5*cos(pi*n/31) +
// 0.08*cos(2*pi*n/31)) to unit sum, round to Q15, then correct the centre
// coefficient so a constant input passes exactly.
const TAPS: [i16; 63] = [
    0, 0, 1, 3, 6, 9, 9, 2, -13, -36, -60, -71, -58, -10, 72, 171, 254, 279, 208, 23, -258, -572,
    -818, -875, -635, -37, 904, 2090, 3348, 4463, 5232, 5506, 5232, 4463, 3348, 2090, 904, -37,
    -635, -875, -818, -572, -258, 23, 208, 279, 254, 171, 72, -10, -58, -71, -60, -36, -13, 2, 9,
    9, 6, 3, 1, 0, 0,
];

#[derive(Clone, Copy)]
pub struct PsgFilter {
    history: [i16; 64],
}

pod_struct!(PsgFilter { 1 => history: [i16; 64] });

impl PsgFilter {
    pub const SILENT: Self = Self { history: [0; 64] };

    /// Clock the source to each native sample in (from, to], and return
    /// the remaining ticks the caller must clock after the last sample.
    pub fn advance(&mut self, from: u64, to: u64, mut sample_after: impl FnMut(u64) -> i16) -> u64 {
        let mut remaining = to - from;
        let mut step = u64::from(PERIOD) - Self::phase(from);
        while remaining >= step {
            let level = sample_after(step);
            self.history.copy_within(..63, 1);
            self.history[0] = level;
            remaining -= step;
            step = u64::from(PERIOD);
        }
        remaining
    }

    #[must_use]
    pub fn next_sample(from: u64) -> u64 {
        from.saturating_add(u64::from(PERIOD) - Self::phase(from))
    }

    fn phase(at: u64) -> u64 {
        let period = u64::from(PERIOD);
        (at % period + period - OFFSET) % period
    }

    /// Interpolate between adjacent low-pass outputs on the PCM grid.
    #[must_use]
    pub fn level(&self, at: u64) -> i32 {
        if self.history[..63] == self.history[1..] {
            return i32::from(self.history[0]);
        }
        let dot = |window: &[i16]| -> i32 {
            TAPS.iter()
                .zip(window)
                .map(|(&w, &x)| i32::from(w) * i32::from(x))
                .sum()
        };
        let phase = i64::try_from(Self::phase(at)).unwrap_or(0);
        let previous = i64::from(dot(&self.history[1..]));
        let latest = i64::from(dot(&self.history[..63]));
        let period = i64::from(PERIOD);
        let scale = period * 32768;
        let level = (previous * (period - phase) + latest * phase + scale / 2).div_euclid(scale);
        i32::try_from(level).unwrap_or(0)
    }

    #[must_use]
    pub fn valid(&self) -> bool {
        self.history.iter().all(|s| (-3177..=4000).contains(s))
    }
}

/// Unscaled and unmuted contributions across a scheduler cut. The
/// aggregate remains available for exact playback of older File images.
/// MACH v3 carries unscaled partial FM pin sums and 64 native per-section
/// PSG levels. Prior Files retain aggregate history. Newly isolated stems
/// acquire their full history over 64 native samples. Host mix settings
/// persist across loads and are outside the File (board mix profiles \[2],
/// numbered in the crate header).
#[derive(Clone, Copy)]
pub struct StemHistory {
    fm: [[i32; 2]; 7],
    psg: [[i16; 4]; 64],
}

pod_struct!(StemHistory {1 => fm: [[i32;2];7], 2 => psg: [[i16;4];64]});

impl StemHistory {
    pub const EMPTY: Self = Self {
        fm: [[0; 2]; 7],
        psg: [[0; 4]; 64],
    };

    pub fn fm_slot(&mut self, ch: usize, pins: [i16; 2]) {
        for (sum, pin) in self.fm[ch].iter_mut().zip(pins) {
            *sum += i32::from(pin);
        }
    }

    /// Drop muted FM pin sums while preserving the original averaging count.
    /// In DAC mode the caller attributes channel 6 to the DAC control \[2].
    pub fn finish_fm(&mut self, enabled: u8, total: [i32; 2]) -> [i32; 2] {
        let sums = core::mem::take(&mut self.fm);
        if enabled == 0x7f {
            return total;
        }
        let mut out = [0; 2];
        for (ch, pins) in sums.iter().enumerate() {
            if enabled & (1 << ch) != 0 {
                for (v, p) in out.iter_mut().zip(pins) {
                    *v += *p;
                }
            }
        }
        out
    }

    fn ring_index(at: u64) -> usize {
        at.checked_sub(OFFSET).map_or(63, |elapsed| {
            usize::from((elapsed / u64::from(PERIOD)).to_le_bytes()[0] & 63)
        })
    }

    pub fn psg_sample(&mut self, at: u64, levels: [i16; 4]) {
        self.psg[Self::ring_index(at)] = levels;
    }

    /// Drop muted native sections before filtering (board mix profiles \[2]).
    #[must_use]
    pub fn psg_level(&self, at: u64, enabled: u8, total: &PsgFilter) -> i32 {
        if enabled == 15 {
            return total.level(at);
        }
        if enabled == 0 {
            return 0;
        }
        let newest = Self::ring_index(at);
        let history = core::array::from_fn(|i| {
            self.psg[newest.wrapping_sub(i) & 63]
                .iter()
                .enumerate()
                .filter(|(ch, _)| enabled & (1 << ch) != 0)
                .map(|(_, x)| *x)
                .sum()
        });
        PsgFilter { history }.level(at)
    }

    #[must_use]
    pub fn valid(&self) -> bool {
        self.fm
            .iter()
            .flatten()
            .all(|v| v.unsigned_abs() <= 28 * 768)
            && self.psg.iter().all(|row| {
                row.iter().all(|v| (-3177..=1000).contains(v))
                    && row.iter().map(|&v| i32::from(v).min(0)).sum::<i32>() >= -3177
            })
    }
}

#[cfg(test)]
mod mixer_tests {
    use super::*;
    const HZ: u64 = 3 * 53_693_175;

    #[test]
    fn psg_mixer_integrates_split_stereo_levels_on_the_indexed_grid() {
        let mut mixer = PsgMixer::SILENT;
        assert!(mixer.valid(HZ));
        assert_eq!(mixer.sample(HZ), [0; 2]);
        mixer.hold_until(1000, [1000, 0]);
        assert!(mixer.valid(HZ));
        assert_eq!(mixer.partial_area(), [1_000_000, 0]);
        let edge = mixer.next_tick(HZ);
        assert_eq!(edge, 3355);
        mixer.hold_until(edge, [0, 2000]);
        assert!(!mixer.valid(HZ)); // The edge is due before a canonical snapshot.
        let frame = mixer.sample(HZ);
        assert_eq!(frame, [203, 958]);
        assert_eq!(mixer.index(), 2);
        assert!(mixer.valid(HZ));
    }

    #[test]
    fn psg_mixer_refuses_impossible_phase_and_partial_area() {
        let mut mixer = PsgMixer {
            at: 1,
            ..PsgMixer::SILENT
        };
        assert!(!mixer.valid(HZ));
        mixer.index = 2;
        assert!(!mixer.valid(HZ));
        mixer.at = 3356;
        mixer.area = [4000, -4000];
        assert!(mixer.valid(HZ));
        mixer.area[1] = i64::MIN;
        assert!(!mixer.valid(HZ));
        mixer.area = [4001, 0];
        assert!(!mixer.valid(HZ));
    }
}
