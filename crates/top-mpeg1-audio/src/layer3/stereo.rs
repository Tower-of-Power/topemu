// SPDX-License-Identifier: MPL-2.0
//! Joint stereo: sum and difference, and intensity.

use super::side::{Factors, Part};
use super::tables::{DOWN, HALF_ROOT, PAN};
use super::{Header, Lines, scaled};

const ONE: i64 = 1 << 30;

/// The factors of the left and the right channel for an intensity position.
fn pan(position: u8, low: bool, wide_steps: bool) -> [i64; 2] {
    if !low {
        let left = PAN[usize::from(position)];
        return [left, ONE - left];
    }
    // Odd positions attenuate the left channel, even ones the right, in steps of a quarter or
    // half a power of two.
    let quarters = usize::from(position.div_ceil(2)) << u32::from(wide_steps);
    let shift = quarters / 4;
    let factor = DOWN[quarters % 4];
    let factor = if shift == 0 {
        factor
    } else {
        (factor + (1 << (shift - 1))) >> shift
    };
    if position % 2 == 1 {
        [factor, ONE]
    } else {
        [ONE, factor]
    }
}

/// Turns the coded channels into left and right. `part` and `factors` are those of the second
/// one.
pub(super) fn join(lines: &mut [Lines; 2], header: Header, part: &Part, factors: &Factors) {
    let rate = header.rate();
    let [left, right] = lines;
    // The first long band and the first short band of each window without a line above it.
    let mut free_long = 0;
    let mut free_short = [0; 3];
    let mut start = 0;
    let mut count = 0;
    for (index, band) in part.block.bands(rate).enumerate() {
        let end = start + band.width;
        if right[start..end].iter().any(|&line| line != 0) {
            match band.window {
                Some(window) => {
                    free_short[window] = index + 1;
                    free_long = usize::MAX;
                }
                None => free_long = index + 1,
            }
        }
        start = end;
        count = index + 1;
    }

    start = 0;
    for (index, band) in part.block.bands(rate).enumerate() {
        let end = start + band.width;
        let (free, source) = match band.window {
            Some(window) if index + 3 >= count => (free_short[window], index - 3),
            Some(window) => (free_short[window], index),
            None => (free_long, index.min(20)),
        };
        let covered = header.intensity && index >= free && !factors.illegal[source];
        let pan = covered.then(|| {
            let position = factors.values[source];
            pan(position, header.is_low(), part.compress & 1 == 1)
        });
        for (left, right) in left[start..end].iter_mut().zip(&mut right[start..end]) {
            let [first, second] = [*left, *right].map(i64::from);
            if let Some(pan) = pan {
                [*left, *right] = pan.map(|factor| scaled(first * factor));
            } else if header.mid_side {
                *left = scaled((first + second) * HALF_ROOT);
                *right = scaled((first - second) * HALF_ROOT);
            }
        }
        start = end;
    }
}
