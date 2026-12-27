// SPDX-License-Identifier: MPL-2.0
//! Band-limited 44.1 kHz to 48 kHz conversion for CD and expansion PCM.
//!
//! # Overview
//!
//! CD-DA and the PCM streams of cartridge expansions are sampled at 44.1 kHz.
//! The canonical audio grid is 48 kHz (ADR-0005 §4). One [`CdResampler`] per
//! source converts between the two on that grid, with integer arithmetic
//! only, so its output is the same on every host and for every host buffer
//! size, and its history is machine state: it is saved and restored with the
//! machine, sample-exactly.
//!
//! The sources that reach the grid through [`crate::StereoBox`] or
//! [`crate::PcmInput`] average a held 44.1 kHz pair over each 48 kHz
//! interval. That is exact for the hold, but the hold is not band-limited: a
//! 5 kHz tone comes out 0.34 dB low with an image 31 dB below it, and a
//! 15 kHz tone 3.2 dB low with an image 14 dB below it. This filter keeps
//! tones up to 18 kHz within 0.001 dB and their images more than 80 dB down.
//!
//! # Rules
//!
//! 1. **Ratio.** 48000 / 44100 = 160 / 147. The position of the next output
//!    in the source stream advances by 147 / 160 of a source sample per
//!    output. `phase` is its numerator, in `0..160`.
//! 2. **Filter.** Output `n` is the sum over 48 source samples of a row of
//!    `ROWS[phase]` (Q14), rounded to nearest with ties toward positive
//!    infinity. The rows sample a sinc with its first zero at one source
//!    sample under a four-term Blackman-Harris window 48 source samples wide
//!    (`tools/generate-cd-resampler.py`). Each row sums to exactly one, so a
//!    constant passes unchanged.
//! 3. **Result width.** The result is not clamped. A full-scale step
//!    overshoots 16 bits; the mixer that adds the sources clamps once.
//! 4. **Delay.** The window is centred, so the output lags the source by 24
//!    source samples, plus the samples waiting in the queue of rule 5 (one or
//!    two in steady state): about 0.6 ms. Guest-visible positions, status and
//!    deadlines are not derived from this filter and do not see the delay.
//! 5. **Source and grid are separate events.** The source calls
//!    [`CdResampler::push`] at each of its sample edges and the grid calls
//!    [`CdResampler::pull`] at each 48 kHz tick, in emulated time order. A
//!    queue of four pairs lies between them. The filter starts taking pairs
//!    from the queue when it holds two.
//! 6. **A source that stops is held.** When the filter needs a pair and the
//!    queue is empty, it repeats the newest pair and waits for two queued
//!    pairs again. A stopped source therefore settles on its last pair, as
//!    the hold of [`crate::StereoBox`] does, and a silent one on silence.
//! 7. **A source that runs ahead loses its oldest pair.** A fifth queued
//!    pair replaces the oldest. This only happens when the source is clocked
//!    faster than 44.1 kHz for several samples.
//!
//! # Known unknowns
//!
//! - Which analogue filter follows the DAC of each drive, and so how far the
//!   real output departs from an ideal reconstruction, is not measured.
//!   This filter is the ideal one.
//!
//! # References
//!
//! 1. ADR-0005 §4: source filtering and rate conversion happen on the
//!    canonical 48 kHz grid, in integer arithmetic, with serialized history.
//! 2. `crates/top-audio/src/pcm.rs:170`: `StereoBox`, the box projection this
//!    filter replaces for 44.1 kHz sources.
//! 3. `crates/top-audio/src/psg.rs:105`: the windowed-sinc pattern followed
//!    here (unit-sum rows, one correction per row).
//! 4. Issue #261.
use top_state::pod_struct;

#[path = "cd_resampler_coefficients.rs"]
mod coefficients;

/// Output positions per source sample (rule 1).
const PHASES: u32 = 160;
/// Advance of the output position per output, in `1 / PHASES` (rule 1).
const STEP: u32 = 147;
/// Source samples under the window (rule 2).
const TAPS: usize = 48;
/// Pairs the queue holds (rule 5).
const QUEUE: usize = 4;
/// Queued pairs at which the filter starts taking them (rule 5).
const START: u32 = 2;
/// Fraction bits of a coefficient.
const SHIFT: u32 = 14;

/// One 44.1 kHz stereo source on the 48 kHz grid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CdResampler {
    /// The window, oldest pair first.
    history: [[i16; 2]; TAPS],
    /// Pairs pushed and not yet under the window, oldest first.
    queue: [[i16; 2]; QUEUE],
    queued: u32,
    phase: u32,
    /// The filter takes pairs from the queue (rules 5 and 6).
    running: bool,
}

pod_struct!(CdResampler {
    1 => history: [[i16; 2]; TAPS],
    2 => queue: [[i16; 2]; QUEUE],
    3 => queued: u32,
    4 => phase: u32,
    5 => running: bool,
});

impl Default for CdResampler {
    fn default() -> Self {
        Self::SILENT
    }
}

impl CdResampler {
    /// A source that has never produced a pair.
    pub const SILENT: Self = Self {
        history: [[0; 2]; TAPS],
        queue: [[0; 2]; QUEUE],
        queued: 0,
        phase: 0,
        running: false,
    };

    /// Whether restored state is within the ranges the filter keeps.
    #[must_use]
    pub const fn valid(&self) -> bool {
        self.queued as usize <= QUEUE && self.phase < PHASES
    }

    /// Whether the filter holds only silence and has nothing queued.
    #[must_use]
    pub fn quiescent(&self) -> bool {
        self.queued == 0 && self.history.iter().all(|pair| *pair == [0; 2])
    }

    /// Whether the filter window and every queued pair hold only silence.
    ///
    /// Unlike [`Self::quiescent`], this remains `true` for continuously clocked
    /// sources that push `[0, 0]` on every 44.1 kHz edge and therefore keep one
    /// or two zero pairs queued in steady state.
    #[must_use]
    pub fn silent(&self) -> bool {
        let queued = (self.queued as usize).min(QUEUE);
        self.queue[..queued].iter().all(|pair| *pair == [0; 2])
            && self.history.iter().all(|pair| *pair == [0; 2])
    }

    /// One source pair, at its 44.1 kHz edge (rules 5 and 7).
    pub fn push(&mut self, pair: [i16; 2]) {
        let mut queued = (self.queued as usize).min(QUEUE);
        if queued == QUEUE {
            self.queue.copy_within(1.., 0);
            queued -= 1;
        }
        self.queue[queued] = pair;
        self.queued = u32::try_from(queued + 1).unwrap_or(START);
        if self.queued >= START {
            self.running = true;
        }
    }

    /// The output at one 48 kHz tick (rules 1 to 3 and 6).
    #[must_use]
    pub fn pull(&mut self) -> [i32; 2] {
        let row = &coefficients::ROWS[(self.phase % PHASES) as usize];
        let mut sum = [0_i64; 2];
        for (tap, pair) in row.iter().zip(&self.history) {
            sum[0] += i64::from(*tap) * i64::from(pair[0]);
            sum[1] += i64::from(*tap) * i64::from(pair[1]);
        }
        self.phase = self.phase % PHASES + STEP;
        if self.phase >= PHASES {
            self.phase -= PHASES;
            self.admit();
        }
        // The sum of 48 products of 15-bit taps and 16-bit samples fits in
        // 37 bits, and the result in 23.
        sum.map(|side| i32::try_from((side + (1 << (SHIFT - 1))) >> SHIFT).unwrap_or(0))
    }

    /// Move the window one source sample forward.
    fn admit(&mut self) {
        let queued = (self.queued as usize).min(QUEUE);
        let pair = if self.running && queued != 0 {
            let pair = self.queue[0];
            self.queue.copy_within(1.., 0);
            self.queued = u32::try_from(queued - 1).unwrap_or(0);
            pair
        } else {
            self.running = false;
            self.history[TAPS - 1]
        };
        self.history.copy_within(1.., 0);
        self.history[TAPS - 1] = pair;
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    /// Run the source and the grid in emulated time order: pair `k` at
    /// `k * 160` and output `n` at `n * 147`, in units of 1 / 7,056,000 s.
    fn convert(outputs: u64, mut source: impl FnMut(u64) -> [i16; 2]) -> Vec<[i32; 2]> {
        let mut filter = CdResampler::SILENT;
        let mut pushed = 0;
        (0..outputs)
            .map(|output| {
                while pushed * u64::from(PHASES) <= output * u64::from(STEP) {
                    filter.push(source(pushed));
                    pushed += 1;
                }
                assert!(filter.valid());
                filter.pull()
            })
            .collect()
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::float_arithmetic
    )]
    fn sine(hz: f64) -> impl FnMut(u64) -> [i16; 2] {
        move |index| {
            let level = (10_000.0 * (std::f64::consts::TAU * hz * index as f64 / 44_100.0).sin())
                .round() as i16;
            [level, -level]
        }
    }

    /// Amplitude of the `hz` component of the left side, after the start.
    #[allow(clippy::cast_precision_loss, clippy::float_arithmetic)]
    fn amplitude(output: &[[i32; 2]], hz: f64) -> f64 {
        let settled = &output[4800..];
        let (mut real, mut imaginary) = (0.0, 0.0);
        for (index, pair) in settled.iter().enumerate() {
            let angle = std::f64::consts::TAU * hz * index as f64 / 48_000.0;
            real += f64::from(pair[0]) * angle.cos();
            imaginary += f64::from(pair[0]) * angle.sin();
        }
        2.0 * real.hypot(imaginary) / settled.len() as f64
    }

    #[test]
    fn every_row_sums_to_one_and_fits_the_stated_widths() {
        assert_eq!(coefficients::ROWS.len(), PHASES as usize);
        for row in &coefficients::ROWS {
            assert_eq!(row.len(), TAPS);
            assert_eq!(
                row.iter().map(|&tap| i32::from(tap)).sum::<i32>(),
                1 << SHIFT
            );
            assert!(row.iter().all(|&tap| tap <= 1 << SHIFT));
        }
        // An output on a source sample is that sample.
        let mut delta = [0; TAPS];
        delta[TAPS / 2 - 1] = 1 << SHIFT;
        assert_eq!(coefficients::ROWS[0], delta);
    }

    #[test]
    fn a_constant_passes_exactly_after_the_window_has_filled() {
        let output = convert(400, |_| [1000, -1000]);
        assert_eq!(output[0], [0; 2]);
        // A model of this filter gives the first exact output at index 46.
        assert!(output[60..].iter().all(|&pair| pair == [1000, -1000]));
    }

    #[test]
    fn tones_keep_their_level_and_their_images_stay_below_minus_70_db() {
        for hz in [1000.0, 5000.0, 10_000.0, 15_000.0] {
            let output = convert(48_000, sine(hz));
            let level = amplitude(&output, hz) / 10_000.0;
            assert!((level - 1.0).abs() < 0.002, "{hz}: {level}");
            // The first image of `hz`, folded at the 48 kHz grid.
            let folded = 48_000.0 - (44_100.0 - hz);
            let image = amplitude(&output, folded);
            let mut source = sine(hz);
            let hold: Vec<_> = (0..48_000_u64)
                .map(|n| source(n * 147 / 160).map(i32::from))
                .collect();
            let baseline = amplitude(&hold, folded);
            // At least 70 dB below the tone and 50 dB below the hold image.
            assert!(
                image < 3.16 && image * 316.0 < baseline,
                "{hz}: {image} vs {baseline}"
            );
        }
    }

    #[test]
    fn file_round_trip_preserves_phase_queue_and_history() {
        use top_state::{Pod, Put};

        struct Bytes(Vec<u8>);
        impl Put for Bytes {
            fn put(&mut self, data: &[u8]) {
                self.0.extend_from_slice(data);
            }
        }
        let mut source = sine(3000.0);
        let mut filter = CdResampler::SILENT;
        let mut copy: Option<CdResampler> = None;
        let mut pushed = 0_u64;
        for output in 0..1100_u64 {
            if output == 1000 {
                let mut bytes = Bytes(Vec::new());
                filter.put_file(&mut bytes);
                let mut input = bytes.0.as_slice();
                let mut restored = CdResampler::SILENT;
                restored.get_file(&mut input).unwrap();
                assert!(input.is_empty());
                assert_eq!(restored, filter);
                copy = Some(restored);
            }
            while pushed * u64::from(PHASES) <= output * u64::from(STEP) {
                let pair = source(pushed);
                filter.push(pair);
                if let Some(copy) = &mut copy {
                    copy.push(pair);
                }
                pushed += 1;
            }
            let heard = filter.pull();
            if let Some(copy) = &mut copy {
                assert_eq!(copy.pull(), heard, "{output}");
            }
        }
    }

    #[test]
    fn a_stopped_source_settles_on_its_last_pair_and_restarts_cleanly() {
        let mut filter = CdResampler::SILENT;
        assert!(filter.quiescent());
        for _ in 0..8 {
            filter.push([500, -700]);
            let _ = filter.pull();
        }
        assert!(!filter.quiescent());
        // No more pairs: the newest is held (rule 6).
        let held: Vec<_> = (0..200).map(|_| filter.pull()).collect();
        assert_eq!(held[199], [500, -700]);
        assert!(!filter.running && filter.queued == 0);
        // One pair does not restart the filter, two do (rule 5).
        filter.push([0; 2]);
        assert!(!filter.running);
        filter.push([0; 2]);
        assert!(filter.running);
    }

    #[test]
    fn a_source_that_runs_ahead_loses_its_oldest_pairs() {
        let mut filter = CdResampler::SILENT;
        for level in 1..=6 {
            filter.push([level, level]);
        }
        assert_eq!(filter.queued, 4);
        assert_eq!(filter.queue, [[3, 3], [4, 4], [5, 5], [6, 6]]);
        assert!(filter.valid());
    }
}
