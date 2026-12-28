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
//!
//! For standalone SN76489-family boards, four simultaneous high DAC
//! outputs at attenuation zero sum to 4000 milli-levels per side \[3].
//! Map that sum to 32767 PCM counts. This digital normalization leaves
//! each channel one quarter of the range, independent of routing and
//! the number of active voices. The chip's zero and polarity are retained.
//! Boards with additional sources choose a fixed full scale for the
//! combined signal. These are project choices, independent of the MD
//! headphone measurement.
//!
//! # PSG and AY on one mono board
//!
//! 1. The board clocks both chips. End a hold at each change of either
//!    output or a PCM edge. A change at an edge starts the next hold.
//! 2. The four PSG channels and the three AY channels have different
//!    digital scales \[3]\[4]. The board supplies a gain for each chip.
//!    The physical balance of the Super Game Module is unknown (U-4002).
//!
//! # Digital input references
//!
//! 3. `crates/top-psg/src/lib.rs:774-785`, `Psg::output_milli` (project API).
//! 4. `crates/top-ay/src/chip.rs:9-22`, `AyOutput::mix` (project API).

use top_state::pod_struct;

use crate::grid_tick;

/// Board gains in mixer milli-levels per full-scale channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PsgAyMix {
    pub psg: u16,
    pub ay: u16,
}

impl PsgAyMix {
    /// Unity PSG gain with the expansion disconnected.
    pub const PSG_ONLY: Self = Self { psg: 1000, ay: 0 };

    /// Combine [`top_psg::Psg::output_milli`] and `AyOutput::mix` for
    /// [`PsgMixer::hold_until`]. Sum before truncating toward zero and
    /// saturating to the mixer's signed input range. Mono feeds both sides.
    #[must_use]
    pub fn levels(self, psg_milli: i32, ay_sum: u32) -> [i16; 2] {
        const PSG_FULL: i64 = 1000;
        const AY_FULL: i64 = 32_767;
        let psg = i64::from(psg_milli) * i64::from(self.psg) * AY_FULL;
        let ay = i64::from(ay_sum) * i64::from(self.ay) * PSG_FULL;
        let level = (psg + ay) / (PSG_FULL * AY_FULL);
        [i16::try_from(level).unwrap_or(if level < 0 { i16::MIN } else { i16::MAX }); 2]
    }

    /// Bound for [`PsgMixer::valid_with_level_limit`] with both chips fitted.
    #[must_use]
    pub fn level_limit(self) -> u16 {
        let low = self.levels(-4000, 0)[0];
        let high = self.levels(4000, 98_301)[0];
        low.unsigned_abs().max(high.unsigned_abs())
    }
}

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
    /// Three tones and noise, each at 1000 milli-levels.
    pub const FULL_SCALE: u16 = 4000;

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
    /// ends at power-on and has no preceding signal. A standalone PSG
    /// spans 0 to 32767 counts, with one full channel reaching 8191.
    ///
    /// # Panics
    /// If the sample interval does not fit in i64.
    #[must_use]
    pub fn sample(&mut self, hz: u64) -> [i16; 2] {
        self.sample_with_full_scale(hz, Self::FULL_SCALE)
    }

    /// Like [`Self::sample`], with the board's fixed input level for
    /// 32767 PCM counts. Scale the area before truncating once toward
    /// zero. Only over-range inputs need the final saturation.
    ///
    /// # Panics
    /// If `full_scale` is zero or the scaled interval does not fit in i64.
    #[must_use]
    pub fn sample_with_full_scale(&mut self, hz: u64, full_scale: u16) -> [i16; 2] {
        debug_assert_eq!(self.at, self.next_tick(hz));
        let duration = i64::try_from(self.elapsed(hz).max(1)).expect("PCM interval fits in i64");
        self.index += 1;
        core::mem::take(&mut self.area).map(|area| {
            let pcm = area * i64::from(i16::MAX) / (duration * i64::from(full_scale));
            i16::try_from(pcm).unwrap_or(if pcm < 0 { i16::MIN } else { i16::MAX })
        })
    }

    #[must_use]
    pub fn valid(&self, hz: u64) -> bool {
        self.valid_with_level_limit(hz, Self::FULL_SCALE)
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
    fn standalone_psg_uses_the_full_range_without_clipping() {
        // Include the longest intervals (PAL SC-3000). Check every level
        // through the last step below the rail so saturation cannot hide gain.
        for hz in [HZ, top_time::PalScClock::TICKS_PER_SECOND] {
            let mut mixer = PsgMixer::SILENT;
            assert_eq!(mixer.sample(hz), [0; 2]);
            for level in 0..=4000_i16 {
                mixer.hold_until(mixer.next_tick(hz), [level, 1000]);
                let frame = mixer.sample(hz);
                assert_eq!(i32::from(frame[0]), i32::from(level) * 32_767 / 4000);
                assert_eq!(frame[1], 8191);
            }
        }
    }

    #[test]
    fn four_unattenuated_channels_reach_full_scale_on_one_side() {
        use crate::sms::{Board, levels};

        let mut psg = Board::GameGear.boot_psg();
        for byte in [0x90, 0xb0, 0xd0, 0xf0] {
            psg.write(byte);
            psg.advance_master_ticks(32 * top_psg::MASTER_TICKS_PER_INPUT);
        }
        // Direct-boot periodic noise and all three tone gates are high here.
        psg.advance_master_ticks((7224 - 4 * 32) * top_psg::MASTER_TICKS_PER_INPUT);
        assert_eq!(psg.channel_levels_milli(), [1000; 4]);
        let routed = levels(&psg, None::<&()>, None, [0x0f, 1], false);
        let mut mixer = PsgMixer::SILENT;
        assert_eq!(mixer.sample(HZ), [0; 2]);
        mixer.hold_until(mixer.next_tick(HZ), routed);
        assert_eq!(mixer.sample(HZ), [i16::MAX, 8191]);
    }

    #[test]
    fn fitted_sources_share_headroom_at_fixed_board_gain() {
        let mix = PsgAyMix {
            psg: 1000,
            ay: 1000,
        };
        let mut mixer = PsgMixer::SILENT;
        assert_eq!(mixer.sample(HZ), [0; 2]);
        mixer.hold_until(mixer.next_tick(HZ), mix.levels(4000, 98_301));
        assert_eq!(
            mixer.sample_with_full_scale(HZ, mix.level_limit()),
            [i16::MAX; 2]
        );
    }

    #[test]
    fn psg_ay_board_gains_scale_native_channels_before_rounding() {
        let mix = PsgAyMix { psg: 500, ay: 750 };
        assert_eq!(mix.levels(0, 0), [0; 2]);
        assert_eq!(mix.levels(1000, 0), [500; 2]);
        assert_eq!(mix.levels(0, 32_767), [750; 2]);
        assert_eq!(mix.levels(4000, 98_301), [4250; 2]);
        assert_eq!(mix.level_limit(), 4250);
        assert_eq!(mix.levels(-1500, 32_767), [0; 2]);
        assert_eq!(mix.levels(1, 22), [1; 2]); // Two sub-unit contributions.
        let loud = PsgAyMix {
            psg: u16::MAX,
            ay: u16::MAX,
        };
        assert_eq!(loud.levels(i32::MAX, u32::MAX), [i16::MAX; 2]);
        assert_eq!(loud.levels(i32::MIN, 0), [i16::MIN; 2]);
        assert_eq!(loud.level_limit(), 32_768);
        assert_eq!(PsgAyMix { psg: 0, ..loud }.level_limit(), 32_767);
    }

    #[test]
    fn psg_ay_disconnected_expansion_preserves_psg_samples_and_partial_area() {
        let mut original = PsgMixer::SILENT;
        let mut board = original;
        let mix = PsgAyMix::PSG_ONLY;
        assert_eq!(mix.level_limit(), 4000);
        for level in [0_i16, 794, -3177, 4000] {
            assert_eq!(original.sample(HZ), board.sample(HZ));
            let edge = original.next_tick(HZ);
            original.hold_until(edge, [level; 2]);
            board.hold_until(edge, mix.levels(i32::from(level), 98_301));
            assert_eq!(original.partial_area(), board.partial_area());
        }
        assert_eq!(original.sample(HZ), board.sample(HZ));
    }

    #[test]
    fn psg_ay_mixer_integrates_independent_changes_across_a_cut() {
        let mix = PsgAyMix { psg: 1000, ay: 500 };
        let mut board = PsgMixer::SILENT;
        assert_eq!(board.sample(HZ), [0; 2]);
        board.hold_until(1000, mix.levels(4000, 0));
        board.hold_until(2000, mix.levels(4000, 32_767));
        assert_eq!(board.partial_area(), [8_500_000; 2]);
        assert!(board.valid_with_level_limit(HZ, mix.level_limit()));
        assert!(!board.valid(HZ));
        let mut resumed = board;
        resumed.hold_until(2500, mix.levels(0, 32_767));
        resumed.hold_until(3355, mix.levels(0, 32_767));
        board.hold_until(3355, mix.levels(0, 32_767));
        assert_eq!(board.partial_area(), [9_177_500; 2]);
        let scale = mix.level_limit();
        assert_eq!(board.sample_with_full_scale(HZ, scale), [16296; 2]);
        assert_eq!(resumed.sample_with_full_scale(HZ, scale), [16296; 2]);
        assert_eq!(board.index(), 2);
        assert_eq!(resumed.partial_area(), [0; 2]);
    }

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
        assert_eq!(frame, [2441, 11500]);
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
