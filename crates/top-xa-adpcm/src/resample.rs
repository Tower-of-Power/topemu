// SPDX-License-Identifier: MPL-2.0
//! Exact-ratio conversion of XA audio to 44 100 Hz.
//!
//! ## Overview
//!
//! Players mix XA audio with CD audio at 44 100 Hz. Both XA rates divide it
//! in sevenths: 44 100 / 37 800 = 7/6 and 44 100 / 18 900 = 7/3. The
//! [`Resampler`] takes decoded pairs one at a time and returns the pairs that
//! follow, in integers, so its output is the same on every host. Its whole
//! state is a [`top_state::Pod`] value.
//!
//! ## Behaviour and quirks
//!
//! 1. **Ratio.** Six pairs at the high rate or three at the low rate give
//!    seven. The position moves by 6/7 or 3/7 of a source pair per output;
//!    `phase` is its numerator, so no error accumulates.
//! 2. **Filter.** An output is the sum over 64 source pairs of a row of
//!    `ROWS[phase]` in Q14, rounded to nearest with halves upwards. The rows
//!    sample a sinc with its first zero at one source pair, under a Kaiser
//!    window (`tools/xa_resampler_coefficients.py`). By the response of the
//!    rows, tones up to 17 kHz, the bandwidth of levels A and B in \[1]
//!    IV.1, stay within 0.001 dB and their images are more than 73 dB down;
//!    at the low rate the same holds for 8.5 kHz. Each row sums to one, so
//!    a constant is unchanged.
//! 3. **Result width.** The result is not clamped, since a full-scale step
//!    overshoots 16 bits. The mixer that adds the sources clamps once.
//! 4. **Delay.** The output lags the source by 32 source pairs.
//! 5. **Change of rate.** The next output follows at the new step from the
//!    same position. The history is kept, as if it had the new rate.
//! 6. **This is an ideal filter, not a measured one.** How a CD-i player
//!    converts the rate is not known ([U-4644]). The `PlayStation` drive uses
//!    a filter of its own with visible ringing \[2]; that console's family
//!    should not use this one where the exact samples matter.
//!
//! ## References
//!
//! - \[1] *CD-i Full Functional Specification* (Green Book), chapter IV.
//!   <https://icdia.co.uk/docs/GRNBK/BY_NUMBER/chap4>
//! - \[2] psx-spx, "25-point Zigzag Interpolation".
//!   <https://psx-spx.consoledev.net/cdromformat/>
//!
//! [U-4644]: ../../../docs/unknowns/U-4644-cdi-adpcm-arithmetic.md

use top_state::pod_struct;

#[path = "resample_rows.rs"]
pub(crate) mod rows;

/// The rate this module converts to, in hertz.
pub const OUTPUT_HZ: u32 = 44_100;
/// Most outputs one source pair can cause.
pub const MAX_OUTPUTS: usize = 3;

/// Output positions per source pair (quirk 1).
const PHASES: u32 = 7;
/// Source pairs under the window (quirk 2).
const TAPS: usize = 64;
/// Fraction bits of a coefficient.
const SHIFT: u32 = 14;

/// The outputs caused by one source pair.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Outputs {
    pairs: [[i32; 2]; MAX_OUTPUTS],
    count: usize,
}

impl Outputs {
    /// The pairs in time order, not clamped (quirk 3).
    #[must_use]
    pub fn as_slice(&self) -> &[[i32; 2]] {
        &self.pairs[..self.count]
    }
}

/// One stereo XA stream on its way to 44 100 Hz.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Resampler {
    /// The window, oldest pair first.
    history: [[i16; 2]; TAPS],
    /// Position of the next output; below [`PHASES`] between calls.
    phase: u32,
}

pod_struct!(Resampler {
    1 => history: [[i16; 2]; TAPS],
    2 => phase: u32,
});

impl Default for Resampler {
    fn default() -> Self {
        Self::SILENT
    }
}

impl Resampler {
    /// Silence, with an output due at the first pair.
    pub const SILENT: Self = Self {
        history: [[0; 2]; TAPS],
        phase: 0,
    };

    /// Whether restored state is within the range the converter keeps.
    #[must_use]
    pub const fn valid(&self) -> bool {
        self.phase < PHASES
    }

    /// Takes the next decoded pair and returns the outputs it completes: one
    /// or two at 37 800 Hz, two or three at 18 900 Hz.
    pub fn push(&mut self, pair: [i16; 2], low_rate: bool) -> Outputs {
        self.history.rotate_left(1);
        self.history[TAPS - 1] = pair;
        let step = if low_rate { 3 } else { 6 };
        let mut outputs = Outputs::default();
        while self.phase < PHASES && outputs.count < MAX_OUTPUTS {
            outputs.pairs[outputs.count] = self.filter();
            outputs.count += 1;
            self.phase += step;
        }
        self.phase %= PHASES;
        outputs
    }

    fn filter(&self) -> [i32; 2] {
        let row = &rows::ROWS[(self.phase % PHASES) as usize];
        let mut sums = [1 << (SHIFT - 1); 2];
        for (coefficient, pair) in row.iter().zip(&self.history) {
            for (sum, sample) in sums.iter_mut().zip(pair) {
                *sum += i32::from(*coefficient) * i32::from(*sample);
            }
        }
        sums.map(|sum| sum >> SHIFT)
    }
}
