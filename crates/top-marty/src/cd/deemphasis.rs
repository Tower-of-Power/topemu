// SPDX-License-Identifier: MPL-2.0
//! De-emphasis of the audio tracks that were made with pre-emphasis (quirk 75).
//!
//! The curve has unity gain at 0 Hz, a pole at 50 µs and a zero at 15 µs. This
//! is a filter of first order with our own fit of that curve: the error is at
//! most 0.08 dB up to 20 kHz. U-4752.

use top_state::{Pod, StateError};

use super::play::{FRAME_BYTES, SAMPLE_BYTES};

/// Weights of the sample, of the one before it and of the last output, in
/// parts of 65536. Their sum is one.
const SAMPLE: i64 = 30_183;
const LAST_SAMPLE: i64 = -5725;
const LAST_OUTPUT: i64 = 41_078;

const _: () = assert!(SAMPLE + LAST_SAMPLE + LAST_OUTPUT == 1 << 16);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(super) struct Deemphasis {
    /// The last frame went through the filter.
    #[id(1)]
    runs: bool,
    /// Last sample of each side.
    #[id(2)]
    pub(super) samples: [i16; 2],
    /// Last output of each side, with 16 bits of fraction.
    #[id(3)]
    outputs: [i32; 2],
}

impl Deemphasis {
    /// At rest, before a track that needs the filter.
    pub(super) const OFF: Self = Self {
        runs: false,
        samples: [0; 2],
        outputs: [0; 2],
    };

    /// Filter a frame that follows the last one. The filter starts settled on
    /// its first sample.
    pub(super) fn run(&mut self, frame: &mut [u8; FRAME_BYTES]) {
        for bytes in frame.chunks_exact_mut(SAMPLE_BYTES) {
            for (side, bytes) in bytes.chunks_exact_mut(2).enumerate() {
                let sample = i16::from_le_bytes([bytes[0], bytes[1]]);
                if !self.runs {
                    self.samples[side] = sample;
                    self.outputs[side] = i32::from(sample) << 16;
                }
                let output = SAMPLE * i64::from(sample)
                    + LAST_SAMPLE * i64::from(self.samples[side])
                    + ((LAST_OUTPUT * i64::from(self.outputs[side])) >> 16);
                let output = output.clamp(i32::MIN.into(), i32::MAX.into());
                self.samples[side] = sample;
                self.outputs[side] = output as i32;
                let rounded = ((output + 0x8000) >> 16).min(i16::MAX.into()) as i16;
                bytes.copy_from_slice(&rounded.to_le_bytes());
            }
            self.runs = true;
        }
    }

    pub(super) fn validate(&self) -> Result<(), StateError> {
        if self.runs || *self == Self::OFF {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

#[cfg(test)]
mod tests;
