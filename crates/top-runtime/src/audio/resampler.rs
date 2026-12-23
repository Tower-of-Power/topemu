// SPDX-License-Identifier: MPL-2.0
use std::num::NonZeroU32;

use top_host_api::Ratio;

use super::{StereoFrame, ring::Writer};

// Quantize only the host speed adjustment. Q24 leaves room in u128 for
// the full u64 source denominator, a u32 device rate and the phase carry.
const SCALE: u32 = 1 << 24;

/// Where resampled frames go.
pub(super) trait FrameOut {
    /// Returns false when there is no room.
    fn push(&mut self, frame: StereoFrame) -> bool;
}

impl FrameOut for Writer<'_> {
    fn push(&mut self, frame: StereoFrame) -> bool {
        Writer::push(self, frame)
    }
}

impl FrameOut for std::collections::VecDeque<StereoFrame> {
    fn push(&mut self, frame: StereoFrame) -> bool {
        self.push_back(frame);
        true
    }
}

#[derive(Default)]
pub(super) struct Resampler {
    rate: Option<Ratio>,
    previous: Option<StereoFrame>,
    phase: u128,
}

impl Resampler {
    /// Resample `frames` into `output`. Returns the output frames that did
    /// not fit.
    // Floating conversions are confined to the host adjustment and the
    // amplitude interpolation. The accumulated phase is always exact.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    pub(super) fn write(
        &mut self,
        rate: Ratio,
        frames: &[StereoFrame],
        device_rate: NonZeroU32,
        adjustment: f64,
        output: &mut impl FrameOut,
    ) -> u64 {
        if rate.numerator == 0 || frames.is_empty() {
            return 0;
        }
        let mut dropped = 0;
        if self.rate != Some(rate) {
            // Finish the final interval at its original rate, up to the
            // first sample of the new batch, then start a fresh phase.
            if let Some(old) = self.rate {
                dropped += self.write(old, &frames[..1], device_rate, adjustment, output);
            }
            *self = Self {
                rate: Some(rate),
                ..Self::default()
            };
        }
        let scale = (adjustment * f64::from(SCALE)).round() as u32;
        let step = u128::from(rate.numerator) * u128::from(scale);
        let interval =
            u128::from(rate.denominator.get()) * u128::from(device_rate.get()) * u128::from(SCALE);
        for &current in frames {
            if let Some(previous) = self.previous {
                while self.phase < interval {
                    let fraction = self.phase as f64 / interval as f64;
                    let interpolate = |channel: usize| {
                        let start = f64::from(previous[channel]);
                        (start + (f64::from(current[channel]) - start) * fraction).round() as i16
                    };
                    if !output.push([interpolate(0), interpolate(1)]) {
                        // Skip host output beyond the bounded queue, keeping
                        // the sampling phase even at extremely low source rates.
                        let skipped = (interval - self.phase).div_ceil(step);
                        dropped += u64::try_from(skipped).unwrap_or(u64::MAX);
                        self.phase += skipped * step;
                        break;
                    }
                    self.phase += step;
                }
                self.phase -= interval;
            }
            self.previous = Some(current);
        }
        dropped
    }
}
