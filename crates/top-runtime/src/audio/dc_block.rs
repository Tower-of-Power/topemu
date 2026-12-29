// SPDX-License-Identifier: MPL-2.0
//! The coupling capacitor between the host output and the speaker (#4940).
//!
//! Several machines have a canonical mix that idles away from zero or moves in
//! one direction only. A real console removes that offset with a series
//! capacitor. This is the host's: a first-order high-pass per channel,
//!
//! ```text
//! y[n] = x[n] - charge[n]
//! charge[n + 1] = charge[n] + step * y[n],  step = 1 - exp(-2 pi CUTOFF_HZ / rate)
//! ```
//!
//! The first frame after a reset charges the capacitor at once, so a stream
//! that opens on an offset opens at zero instead of with a thump. An offset
//! that appears later decays with a time constant of about 32 ms.
//!
//! Presentation only: it runs on the frames a device pulls. Canonical PCM,
//! audio hashes and states never see it.
use std::{f64::consts::TAU, num::NonZeroU32};

use super::{StereoFrame, mixer::to_sample};

/// Low enough to cost 20 Hz about a quarter of a decibel.
const CUTOFF_HZ: f64 = 5.0;
/// Below this the residue is dropped, before it decays into subnormals.
const SETTLED: f64 = 1.0 / 1024.0;

pub(super) struct DcBlocker {
    step: f64,
    charge: Option<[f64; 2]>,
}

impl DcBlocker {
    pub(super) fn new(rate: NonZeroU32) -> Self {
        Self {
            step: -(-TAU * CUTOFF_HZ / f64::from(rate.get())).exp_m1(),
            charge: None,
        }
    }

    /// Forget the offset, at a cut of the stream.
    pub(super) fn reset(&mut self) {
        self.charge = None;
    }

    pub(super) fn process(&mut self, frames: &mut [StereoFrame]) {
        for frame in frames {
            let input = frame.map(f64::from);
            let charge = self.charge.get_or_insert(input);
            for ((sample, input), charge) in frame.iter_mut().zip(input).zip(charge) {
                let output = input - *charge;
                *charge = if output.abs() < SETTLED {
                    input
                } else {
                    *charge + self.step * output
                };
                // A swing across the full range can exceed it. Saturate.
                *sample = to_sample(output);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATES: [u32; 4] = [8_000, 44_100, 48_000, 192_000];

    fn blocker(rate: u32) -> DcBlocker {
        DcBlocker::new(NonZeroU32::new(rate).unwrap())
    }

    /// Peak of a sine after the filter has settled, over its input peak.
    fn gain(rate: u32, hz: f64, offset: f64) -> f64 {
        const PEAK: f64 = 10_000.0;
        let mut frames: Vec<_> = (0..rate)
            .map(|n| {
                let sine = (TAU * hz * f64::from(n) / f64::from(rate)).sin();
                [to_sample(offset + PEAK * sine); 2]
            })
            .collect();
        blocker(rate).process(&mut frames);
        let half = usize::try_from(rate / 2).unwrap();
        let peak = |sign: i32| {
            let peak = frames[half..].iter().map(|f| sign * i32::from(f[0])).max();
            f64::from(peak.unwrap())
        };
        // The offset is gone when both halves of the wave are as high.
        assert!((peak(1) - peak(-1)).abs() <= 20.0, "{rate} Hz, {hz} Hz");
        peak(1) / PEAK
    }

    #[test]
    fn an_idle_offset_is_silent_from_the_first_frame() {
        for rate in RATES {
            let mut frames = vec![[505, -505]; 4096];
            blocker(rate).process(&mut frames);
            assert!(frames.iter().all(|&frame| frame == [0; 2]), "{rate} Hz");
        }
    }

    #[test]
    fn a_unipolar_step_decays_to_zero_without_an_undershoot() {
        for rate in RATES {
            let mut dc = blocker(rate);
            dc.process(&mut [[0; 2]]);
            let mut frames = vec![[505, 0]; usize::try_from(rate / 2).unwrap()];
            dc.process(&mut frames);
            assert_eq!(frames[0], [505, 0]);
            assert!(frames.windows(2).all(|pair| pair[1][0] <= pair[0][0]));
            assert!(frames.iter().all(|frame| frame[0] >= 0 && frame[1] == 0));
            assert_eq!(frames.last(), Some(&[0; 2]), "{rate} Hz");
        }
    }

    #[test]
    fn the_audible_band_passes_with_and_without_an_offset() {
        for rate in RATES {
            for offset in [0.0, 505.0, 12_000.0] {
                for (hz, floor) in [(20.0, 0.965), (100.0, 0.995), (1000.0, 0.995)] {
                    let gain = gain(rate, hz, offset);
                    assert!((floor..=1.005).contains(&gain), "{rate}, {hz}: {gain}");
                }
            }
        }
    }

    #[test]
    fn a_full_range_swing_saturates() {
        let mut dc = blocker(48_000);
        let mut frames = [[i16::MIN, i16::MAX], [i16::MAX, i16::MIN]];
        dc.process(&mut frames);
        assert_eq!(frames, [[0; 2], [i16::MAX, i16::MIN]]);
    }

    #[test]
    fn a_reset_forgets_the_offset_and_blocks_do_not_matter() {
        let input: Vec<StereoFrame> = (0..997).map(|n| [n * 7 - 900, 505 - n]).collect();
        let mut dc = blocker(48_000);
        let mut whole = input.clone();
        dc.process(&mut whole);
        dc.reset();
        let mut split = input;
        for block in split.chunks_mut(13) {
            dc.process(block);
        }
        assert_eq!(whole, split);
    }
}
