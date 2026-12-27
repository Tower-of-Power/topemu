// SPDX-License-Identifier: MPL-2.0
//! # Philips CD-i canonical audio output stage
//!
//! ## Used in
//!
//! Philips CD-i players (Mono-I and later boards), wired by `top-machine-cdi`
//! after the Green Book stereo attenuator and mixer (`top-cdi::audio`).
//!
//! ## Overview
//!
//! A CD-i player produces audio from three digital source rates (`official`
//! \[1] chapter IV):
//!
//! - 37,800 Hz ADPCM (levels A and B, mono or stereo), converted by exact
//!   ratio `7 / 6` to 44,100 Hz in `top-xa-adpcm`.
//! - 18,900 Hz ADPCM (level C, mono or stereo), converted by exact ratio
//!   `7 / 3` to 44,100 Hz in `top-xa-adpcm`.
//! - 44,100 Hz Red Book CD-DA stereo.
//!
//! After optional 50/15 µs de-emphasis at the source rate and 44.1 kHz stereo
//! mixing through the Green Book IV.6.3 attenuator (`top-cdi::audio`),
//! [`CdiOutput`] projects the mixed 44.1 kHz stereo stream onto the canonical
//! 48 kHz host sample grid (ADR-0005 §4, ADR-0054 §2) using [`CdResampler`]
//! in pure integer arithmetic. Its entire state is a [`top_state::Pod`] value,
//! so arbitrary run cuts and savestate round-trips emit bit-identical 48 kHz
//! stereo frames.
//!
//! ## Grid and stages
//!
//! On [`CdiTimebase`] (`423,360,000,000` ticks/s, ADR-0054 §2):
//!
//! | Grid | Rate (Hz) | Tick period | Exact relation |
//! |---|---:|---:|---|
//! | Source mix | 44,100 | [`SOURCE_PERIOD`] (`9,600,000`) | 588 samples per 1/75 s sector |
//! | Host output | 48,000 | [`OUTPUT_PERIOD`] (`8,820,000`) | 640 frames per 1/75 s sector |
//!
//! `SOURCE_PERIOD / OUTPUT_PERIOD = 160 / 147`, matching [`CdResampler`]'s
//! exact polyphase ratio with zero accumulated drift.
//!
//! ## Behaviour and quirks
//!
//! 1. **Tick order on coincident edges.** When a 44.1 kHz source edge and a
//!    48 kHz output edge fall on the same tick (`k * SOURCE_PERIOD == n *
//!    OUTPUT_PERIOD`, starting at tick `0` and repeating every `147` source
//!    samples / `160` host frames), the source edge runs first (`choice`,
//!    matching [`CdResampler`]'s reference contract).
//! 2. **Exclusive cuts.** [`CdiOutput::advance`] processes every source and
//!    host edge strictly before `at` (`edge < at`). Frame `n` belongs to tick
//!    `n * OUTPUT_PERIOD`, so `next_index() == cut.div_ceil(OUTPUT_PERIOD)`
//!    and `source_index() == cut.div_ceil(SOURCE_PERIOD)` hold at every live
//!    cut, guaranteeing exact cut invariance across arbitrary partitions
//!    (`choice`, ADR-0054 §2).
//! 3. **Two-stage saturation.** The Green Book attenuator (`top-cdi::audio`)
//!    sums ADPCM and CD-DA in wide signed integers and saturates once to
//!    16-bit signed PCM at the 44.1 kHz DAC boundary (`CdResampler::push`
//!    takes `[i16; 2]`). [`CdResampler::pull`] then returns unclamped
//!    `[i32; 2]` pairs because a full-scale step can overshoot 16 bits under
//!    the 48-tap windowed sinc; [`CdiOutput`] saturates each 48 kHz channel
//!    once to `i16::MIN..=i16::MAX` ([`clamp_i16`]) (`choice`, [U-4648]).
//! 4. **50/15 µs de-emphasis.** [`Deemphasis`] models the Red Book / Green
//!    Book 50/15 µs shelf filter (`official` \[1] chapter IV; reference \[3]
//!    `single-source` applies digital de-emphasis to ADPCM only) at 44.1 kHz,
//!    37.8 kHz and 18.9 kHz via the un-prewarped bilinear transform in `Q16`
//!    fixed point with `Q8` feedback memory ([`FilterMemory`]). Coefficients
//!    sum to exact unity (`1 << 16`), so DC passes unchanged; Nyquist
//!    attenuates to `15 / 50` (`-10.46 dB`). At 18.9 kHz the un-prewarped
//!    bilinear transform rolls off ~1.3–3 dB faster in the upper band than the
//!    analogue curve ([U-4648]). When bypassed, [`FilterMemory`] tracks the
//!    raw input so enabling de-emphasis produces no click (`choice`, [U-4648],
//!    [U-4679]).
//! 5. **Ideal reconstruction filter and continuous running across reset.**
//!    The physical Mono-I DAC, oversampling filter and analogue output stage
//!    are unmeasured ([U-4648]). [`CdiOutput`] uses [`CdResampler`]'s ideal
//!    band-limited filter with no analogue colouration or DC removal in the
//!    canonical stream, and stays running across board reset so residual
//!    filter tails decay smoothly without clicks or gaps in frame indices
//!    (`choice`, [U-4648]).
//!
//! ## Known unknowns
//!
//! - [U-4644]: ADPCM decoder rounding and rate-conversion filter on hardware.
//! - [U-4647]: attenuator step quantization and mixing saturation point.
//! - [U-4648]: Mono-I DAC, oversampling digital filter, analogue low-pass,
//!   DC-blocking network and de-emphasis placement.
//! - [U-4679]: order of attenuator, de-emphasis and converters after the CDIC.
//!
//! ## References
//!
//! - \[1] Philips, *CD-i Full Functional Specification* (Green Book),
//!   chapter IV figure IV.2, §5.2 and §6.3.
//!   <https://icdia.co.uk/docs/GRNBK/BY_NUMBER/chap4>
//! - \[2] Tower of Power, ADR-0005 §4 (canonical 48 kHz integer audio grid)
//!   and ADR-0054 §2 (CD-i timebase).
//! - \[3] MAME at commit `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a`:
//!   `src/mame/philips/cdicdic.cpp:351-496`. Behaviour read; no code taken.
//!
//! [U-4644]: ../../../docs/unknowns/U-4644-cdi-adpcm-arithmetic.md
//! [U-4647]: ../../../docs/unknowns/U-4647-cdi-attenuator-and-mixer.md
//! [U-4648]: ../../../docs/unknowns/U-4648-cdi-dac-and-output-filter.md
//! [U-4679]: ../../../docs/unknowns/U-4679-cdi-audio-path-after-the-cdic.md

use top_bus::av::PcmBatch;
use top_state::pod_struct;
use top_time::CdiTimebase;

use crate::{CdResampler, RATE};

/// Mixed source sample rate entering the CD-i output converter, in Hz.
pub const SOURCE_RATE: u32 = 44_100;
/// Canonical host output sample rate, in Hz (ADR-0005 §4).
pub const OUTPUT_RATE: u32 = RATE;
/// High-rate CD-ROM XA ADPCM sample rate (levels A and B), in Hz.
pub const ADPCM_HIGH_RATE: u32 = 37_800;
/// Low-rate CD-ROM XA ADPCM sample rate (level C), in Hz.
pub const ADPCM_LOW_RATE: u32 = 18_900;

/// Board ticks per 44.1 kHz mixed source sample (`9,600,000`).
pub const SOURCE_PERIOD: u64 = CdiTimebase::AUDIO_SAMPLE;
/// Board ticks per 48 kHz canonical output frame (`8,820,000`).
pub const OUTPUT_PERIOD: u64 = CdiTimebase::HOST_SAMPLE;

const _: () = {
    assert!(SOURCE_PERIOD * 44_100 == CdiTimebase::TICKS_PER_SECOND);
    assert!(OUTPUT_PERIOD * 48_000 == CdiTimebase::TICKS_PER_SECOND);
    assert!(SOURCE_PERIOD * 147 == OUTPUT_PERIOD * 160);
    assert!(CdiTimebase::TICKS_PER_SECOND % 37_800 == 0);
    assert!(CdiTimebase::TICKS_PER_SECOND % 18_900 == 0);
};

/// Fractional bits of [`Deemphasis`] filter coefficients (`Q16`).
const FILTER_SHIFT: u32 = 16;
/// Fractional bits of [`FilterMemory`] feedback state (`Q8`).
const MEMORY_SHIFT: u32 = 8;

/// Saturates a signed 32-bit sample to signed 16-bit PCM (`i16::MIN..=i16::MAX`).
#[must_use]
pub fn clamp_i16(value: i32) -> i16 {
    i16::try_from(value.clamp(i32::from(i16::MIN), i32::from(i16::MAX))).unwrap_or_default()
}

/// Saturates a signed 64-bit sample to signed 16-bit PCM (`i16::MIN..=i16::MAX`).
fn clamp_i64(value: i64) -> i16 {
    i16::try_from(value.clamp(i64::from(i16::MIN), i64::from(i16::MAX))).unwrap_or_default()
}

/// Packages a contiguous slice of canonical 48 kHz CD-i stereo frames starting
/// at frame index `first` into a [`PcmBatch`].
#[must_use]
pub const fn pcm_batch(first: u64, frames: &[[i16; 2]]) -> PcmBatch<'_> {
    PcmBatch {
        first,
        rate: OUTPUT_RATE,
        frames,
    }
}

/// The 50/15 µs de-emphasis shelf filter at one source sample rate, derived
/// via the bilinear transform (quirk 4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Deemphasis {
    /// Gain on the current input sample (`Q16`).
    now: i64,
    /// Gain on the previous input sample (`Q16`).
    before: i64,
    /// Gain on the previous filtered output (`Q16`).
    fed_back: i64,
}

impl Deemphasis {
    /// 50/15 µs de-emphasis for 44,100 Hz CD-DA audio.
    pub const DISC: Self = Self::at(44_100);
    /// 50/15 µs de-emphasis for 37,800 Hz level A/B ADPCM audio.
    pub const ADPCM_HIGH: Self = Self::at(37_800);
    /// 50/15 µs de-emphasis for 18,900 Hz level C ADPCM audio.
    pub const ADPCM_LOW: Self = Self::at(18_900);

    const fn at(hz: i64) -> Self {
        // Twice the sample rate times 15 µs and 50 µs, scaled by 1,000,000.
        let (zero, pole) = (30 * hz, 100 * hz);
        let whole = 1_000_000 + pole;
        let now = ((1_000_000 + zero) << FILTER_SHIFT) / whole;
        let before = ((1_000_000 - zero) << FILTER_SHIFT) / whole;
        Self {
            now,
            before,
            // Exact unity DC gain: now + before + fed_back == 1 << FILTER_SHIFT.
            fed_back: (1 << FILTER_SHIFT) - now - before,
        }
    }
}

/// Per-channel state of the 50/15 µs [`Deemphasis`] filter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FilterMemory {
    sample: i16,
    /// Last output value with [`MEMORY_SHIFT`] fractional bits (`Q8`).
    result: i32,
}

pod_struct!(FilterMemory {
    1 => sample: i16,
    2 => result: i32,
});

impl FilterMemory {
    /// Quiescent state after silence.
    pub const SILENT: Self = Self {
        sample: 0,
        result: 0,
    };

    /// Advances one sample through `filter`, or tracks the raw sample when
    /// `None` so enabling de-emphasis produces no click (quirk 4).
    pub fn step(&mut self, sample: i16, filter: Option<&Deemphasis>) -> i16 {
        let raised = |value| i64::from(value) << MEMORY_SHIFT;
        let result = filter.map_or(raised(sample), |filter| {
            let sum = filter.now * raised(sample)
                + filter.before * raised(self.sample)
                + filter.fed_back * i64::from(self.result);
            (sum + (1 << (FILTER_SHIFT - 1))) >> FILTER_SHIFT
        });
        *self = Self {
            sample,
            // The discrete impulse response is non-negative and sums to one,
            // keeping the Q8 state inside the sample range.
            result: i32::try_from(result).unwrap_or_default(),
        };
        clamp_i64((result + (1 << (MEMORY_SHIFT - 1))) >> MEMORY_SHIFT)
    }
}

/// Canonical 48 kHz stereo output stage for Philips CD-i.
///
/// Couples the 44.1 kHz mixed audio stream (`SOURCE_PERIOD`) to the canonical
/// 48 kHz host output grid (`OUTPUT_PERIOD`) through [`CdResampler`] in exact
/// `160 / 147` rational lockstep.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CdiOutput {
    resampler: CdResampler,
    /// Next 44.1 kHz source sample index (`k` falls at `k * SOURCE_PERIOD`).
    source: u64,
    /// Next 48 kHz canonical output index (`n` falls at `n * OUTPUT_PERIOD`).
    next: u64,
}

pod_struct!(CdiOutput {
    1 => resampler: CdResampler,
    2 => source: u64,
    3 => next: u64,
});

impl CdiOutput {
    /// Silent output stage at power-on (tick 0, frame 0).
    pub const POWER_ON: Self = Self {
        resampler: CdResampler::SILENT,
        source: 0,
        next: 0,
    };

    /// Underlying 44.1 kHz to 48 kHz resampler state.
    #[must_use]
    pub const fn resampler(&self) -> &CdResampler {
        &self.resampler
    }

    /// Number of 44.1 kHz source samples already pushed.
    #[must_use]
    pub const fn source_index(&self) -> u64 {
        self.source
    }

    /// Index of the next canonical 48 kHz stereo frame to emit.
    #[must_use]
    pub const fn next_index(&self) -> u64 {
        self.next
    }

    /// Tick of the next 44.1 kHz source sample edge, or `None` on overflow.
    #[must_use]
    pub const fn next_source_tick(&self) -> Option<u64> {
        self.source.checked_mul(SOURCE_PERIOD)
    }

    /// Tick of the next 48 kHz canonical output edge, or `None` on overflow.
    #[must_use]
    pub const fn next_output_tick(&self) -> Option<u64> {
        self.next.checked_mul(OUTPUT_PERIOD)
    }

    /// Whether the resampler window and every queued pair hold only silence.
    #[must_use]
    pub fn quiescent(&self) -> bool {
        self.resampler.silent()
    }

    /// Whether every source and host sample before the exclusive `cut` has
    /// been processed, and no sample at or after `cut`.
    #[must_use]
    pub const fn valid_at(&self, cut: u64) -> bool {
        cut < CdiTimebase::HORIZON
            && self.resampler.valid()
            && self.source == cut.div_ceil(SOURCE_PERIOD)
            && self.next == cut.div_ceil(OUTPUT_PERIOD)
    }

    /// Advances the 44.1 kHz and 48 kHz grids strictly before the exclusive
    /// cut `at` (quirks 1 to 3).
    ///
    /// Calls `produce` on each 44.1 kHz source edge and `emit(index, pair)` on
    /// each 48 kHz output edge, saturating each emitted pair once to signed
    /// 16-bit PCM. When a source edge and an output edge coincide, `produce`
    /// runs first.
    pub fn advance(
        &mut self,
        at: u64,
        mut produce: impl FnMut() -> [i16; 2],
        mut emit: impl FnMut(u64, [i16; 2]),
    ) {
        loop {
            let source = self.source.saturating_mul(SOURCE_PERIOD);
            let host = self.next.saturating_mul(OUTPUT_PERIOD);
            if source.min(host) >= at {
                return;
            }
            if source <= host {
                let pair = produce();
                self.resampler.push(pair);
                self.source += 1;
            } else {
                let pair = self.resampler.pull().map(clamp_i16);
                let index = self.next;
                self.next += 1;
                emit(index, pair);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::vec::Vec;
    use top_state::{Pod, Put};

    use super::*;

    struct Buf(Vec<u8>);

    impl Put for Buf {
        fn put(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
    }

    #[test]
    fn cdi_output_exact_grid_timing_and_pcm_batch_contract() {
        let mut output = CdiOutput::POWER_ON;
        assert!(output.valid_at(0));
        assert!(output.quiescent());
        assert_eq!(output.next_source_tick(), Some(0));
        assert_eq!(output.next_output_tick(), Some(0));

        // Exclusive cut at 0 processes nothing.
        let mut frames = Vec::new();
        let mut produced = 0_u64;
        output.advance(
            0,
            || {
                produced += 1;
                [0; 2]
            },
            |idx, pair| frames.push((idx, pair)),
        );
        assert_eq!((produced, frames.len()), (0, 0));

        // One sector period (1/75 s) produces exactly 588 source samples and
        // 640 canonical 48 kHz output frames.
        let mut source_samples = Vec::new();
        output.advance(
            CdiTimebase::DISC_SECTOR,
            || {
                let n = i64::try_from(produced).unwrap_or(0);
                produced += 1;
                let left =
                    i16::try_from((n * 53 - 15_000).rem_euclid(30_000) - 15_000).unwrap_or(0);
                let right = left.saturating_neg();
                source_samples.push([left, right]);
                [left, right]
            },
            |idx, pair| frames.push((idx, pair)),
        );
        assert_eq!(produced, 588);
        assert_eq!(output.source_index(), 588);
        assert_eq!(output.next_index(), 640);
        assert_eq!(frames.len(), 640);
        assert!(output.valid_at(CdiTimebase::DISC_SECTOR));
        assert!(
            frames
                .iter()
                .enumerate()
                .all(|(i, &(idx, _))| idx == u64::try_from(i).unwrap())
        );

        // Verify bit-for-bit match against standalone CdResampler at 160/147.
        let mut reference = CdResampler::SILENT;
        let mut pushed = 0_u64;
        for (n, &(_, actual)) in (0_u64..).zip(&frames) {
            while pushed * 160 <= n * 147 {
                reference.push(source_samples[usize::try_from(pushed).unwrap()]);
                pushed += 1;
            }
            let expected = reference.pull().map(clamp_i16);
            assert_eq!(actual, expected, "frame {n}");
        }

        // PcmBatch carries canonical 48 kHz rate and first index.
        let raw: Vec<[i16; 2]> = frames.iter().map(|&(_, pair)| pair).collect();
        let batch = pcm_batch(0, &raw);
        assert_eq!(batch.first, 0);
        assert_eq!(batch.rate, 48_000);
        assert_eq!(batch.frames.len(), 640);
    }

    #[test]
    fn cdi_output_passes_dc_saturates_overshoot_and_tracks_silence() {
        let mut output = CdiOutput::POWER_ON;
        let mut frames = Vec::new();
        // Hold full-scale opposite-rail step to trigger sinc Gibbs overshoot,
        // then settle on constant level, then drain back to silence.
        let mut k = 0_u64;
        output.advance(
            3 * CdiTimebase::DISC_SECTOR,
            || {
                let pair = if k < 200 {
                    [i16::MAX, i16::MIN]
                } else if k < 600 {
                    [i16::MIN, i16::MAX]
                } else if k < 1_000 {
                    [4_321, -8_765]
                } else {
                    [0, 0]
                };
                k += 1;
                pair
            },
            |_, pair| frames.push(pair),
        );
        // Overshoot saturates cleanly to signed 16-bit rails without wrapping.
        assert!(frames.iter().any(|&p| p[0] == i16::MAX));
        assert!(frames.iter().any(|&p| p[1] == i16::MIN));
        // Settled constant section reproduces exact level.
        let settled = &frames[800..1_050];
        assert!(settled.iter().all(|&p| p == [4_321, -8_765]));
        // After draining >52 source samples of silence, output is silent and quiescent.
        assert!(frames[frames.len() - 100..].iter().all(|&p| p == [0, 0]));
        assert!(output.quiescent());
    }

    #[test]
    fn cdi_output_is_invariant_across_arbitrary_cuts_and_pod_round_trip() {
        let end = 3 * CdiTimebase::DISC_SECTOR;
        let source_at = |k: u64| -> [i16; 2] {
            let phase = i32::try_from(k % 97).unwrap_or(0);
            let left = i16::try_from((phase - 48) * 650).unwrap_or(0);
            let right = if k % 31 < 15 { 18_000 } else { -18_000 };
            [left, right]
        };

        let mut whole = CdiOutput::POWER_ON;
        let mut whole_frames = Vec::new();
        let mut whole_k = 0_u64;
        whole.advance(
            end,
            || {
                let p = source_at(whole_k);
                whole_k += 1;
                p
            },
            |idx, pair| whole_frames.push((idx, pair)),
        );
        assert_eq!(whole_frames.len(), 3 * 640);

        // Partition across edge boundaries, coincident 160/147 ticks, and prime
        // offsets, round-tripping through positional and file Pod at every cut.
        let coincidence = 160 * OUTPUT_PERIOD;
        assert_eq!(coincidence, 147 * SOURCE_PERIOD);
        let cuts = [
            0,
            1,
            OUTPUT_PERIOD - 1,
            OUTPUT_PERIOD,
            OUTPUT_PERIOD + 1,
            SOURCE_PERIOD - 1,
            SOURCE_PERIOD,
            SOURCE_PERIOD + 1,
            coincidence - 1,
            coincidence,
            coincidence + 1,
            CdiTimebase::DISC_SECTOR - 7_919,
            CdiTimebase::DISC_SECTOR,
            2 * CdiTimebase::DISC_SECTOR + 13_337,
            end,
        ];

        let mut split = CdiOutput::POWER_ON;
        let mut split_frames = Vec::new();
        let mut split_k = 0_u64;
        for (step, &cut) in cuts.iter().enumerate() {
            split.advance(
                cut,
                || {
                    let p = source_at(split_k);
                    split_k += 1;
                    p
                },
                |idx, pair| split_frames.push((idx, pair)),
            );
            assert!(split.valid_at(cut), "invalid at cut {cut}");

            // Alternate positional Pod and file Pod serialization round-trips.
            let mut buf = Buf(Vec::new());
            let mut restored = CdiOutput::POWER_ON;
            if step % 2 == 0 {
                split.put(&mut buf);
                assert_eq!(buf.0.len(), CdiOutput::WIRE_LEN);
                let mut slice = buf.0.as_slice();
                restored.get(&mut slice).unwrap();
                assert!(slice.is_empty());
            } else {
                split.put_file(&mut buf);
                assert_eq!(buf.0.len(), CdiOutput::FILE_LEN);
                let mut slice = buf.0.as_slice();
                restored.get_file(&mut slice).unwrap();
                assert!(slice.is_empty());
            }
            assert_eq!(restored, split);
            split = restored;
        }
        assert_eq!(split_frames, whole_frames);
        assert_eq!(split, whole);
    }

    #[test]
    fn cdi_output_valid_at_rejects_impossible_state() {
        let cut = CdiTimebase::DISC_SECTOR + 5_000_000;
        let mut good = CdiOutput::POWER_ON;
        good.advance(cut, || [0; 2], |_, _| {});
        assert!(good.valid_at(cut));
        assert!(!good.valid_at(CdiTimebase::DISC_SECTOR));
        assert!(!good.valid_at(cut + OUTPUT_PERIOD));
        assert!(!good.valid_at(CdiTimebase::HORIZON));

        // Across an exact grid edge, one tick earlier has different source/next counts.
        let edge = CdiTimebase::DISC_SECTOR + 1;
        let mut at_edge = CdiOutput::POWER_ON;
        at_edge.advance(edge, || [0; 2], |_, _| {});
        assert!(at_edge.valid_at(edge));
        assert!(!at_edge.valid_at(edge - 1));

        let mut bad_source = good;
        bad_source.source += 1;
        assert!(!bad_source.valid_at(cut));

        let mut bad_next = good;
        bad_next.next -= 1;
        assert!(!bad_next.valid_at(cut));

        // Advancing up to the last live tick before HORIZON stays overflow-free.
        let near_start = CdiTimebase::HORIZON - 2 * SOURCE_PERIOD;
        let mut near = CdiOutput {
            resampler: CdResampler::SILENT,
            source: near_start.div_ceil(SOURCE_PERIOD),
            next: near_start.div_ceil(OUTPUT_PERIOD),
        };
        assert!(near.valid_at(near_start));
        let last_live = CdiTimebase::HORIZON - 1;
        let mut emitted = 0_u64;
        near.advance(last_live, || [123, -123], |_, _| emitted += 1);
        assert!(emitted > 0);
        assert!(near.valid_at(last_live));
        assert!(!near.valid_at(CdiTimebase::HORIZON));
    }

    #[test]
    fn cdi_deemphasis_preserves_dc_and_attenuates_nyquist_at_all_three_rates() {
        for filter in [
            &Deemphasis::DISC,
            &Deemphasis::ADPCM_HIGH,
            &Deemphasis::ADPCM_LOW,
        ] {
            for dc in [i16::MIN, i16::MAX] {
                let mut memory = FilterMemory::SILENT;
                let mut last = 0;
                for _ in 0..300 {
                    last = memory.step(dc, Some(filter));
                }
                assert_eq!(last, dc);
            }
            let mut memory = FilterMemory::SILENT;
            let mut last = 0;
            for n in 0..300 {
                let sample = if n % 2 == 0 { 10_000 } else { -10_000 };
                last = memory.step(sample, Some(filter));
            }
            assert!((-3_001..=-2_999).contains(&last), "{last}");
            // Bypass follows input; enabling de-emphasis causes no click.
            assert_eq!(memory.step(1_234, None), 1_234);
            assert_eq!(memory.step(1_234, Some(filter)), 1_234);

            // Pod positional and file round-trip.
            let mut raw = Buf(Vec::new());
            memory.put(&mut raw);
            let mut slice = raw.0.as_slice();
            let mut decoded = FilterMemory::SILENT;
            decoded.get(&mut slice).unwrap();
            assert!(slice.is_empty());
            assert_eq!(decoded, memory);

            let mut file_buf = Buf(Vec::new());
            memory.put_file(&mut file_buf);
            let mut file_slice = file_buf.0.as_slice();
            let mut file_decoded = FilterMemory::SILENT;
            file_decoded.get_file(&mut file_slice).unwrap();
            assert!(file_slice.is_empty());
            assert_eq!(file_decoded, memory);
        }
    }
}
