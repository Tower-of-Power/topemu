// SPDX-License-Identifier: MPL-2.0
//! The lines of a block, from code words to values.

use super::codes::{BOOST, PAIR_TABLES, PAIRS, QUADS};
use super::side::{Factors, Part};
use super::tables::QUARTERS;
use super::{FRACTION, LIMIT, Lines};
use crate::bits::Bits;

/// Fraction bits of [`POWER`].
const POWER_FRACTION: i32 = 24;
/// The largest coded value: 15 and 13 more bits.
const MOST: usize = 15 + (1 << 13) - 1;

/// `round(2^24 * n^(4/3))`.
static POWER: [u64; MOST + 1] = powers();

#[allow(clippy::large_stack_arrays, reason = "only the compiler runs this")]
const fn powers() -> [u64; MOST + 1] {
    let mut powers = [0; MOST + 1];
    let mut root: u128 = 1 << POWER_FRACTION;
    let mut n = 1;
    while n <= MOST {
        // The cube root of n^4, by Newton's method from the root before, which is too small.
        // One step from below always arrives above, and from there every step goes down.
        let square = (n * n) as u128;
        let cube = (square * square) << (3 * POWER_FRACTION);
        root = (2 * root + cube / (root * root)) / 3 + 1;
        loop {
            let next = (2 * root + cube / (root * root)) / 3;
            if next >= root {
                break;
            }
            root = next;
        }
        let twice = 2 * root + 1;
        let up = 8 * cube > twice * twice * twice;
        #[allow(clippy::cast_possible_truncation, reason = "below 2^42")]
        let rounded = root as u64 + up as u64;
        powers[n] = rounded;
        n += 1;
    }
    powers
}

/// The size of a line of value `count` with a gain in quarters of a power of two.
fn line(count: usize, gain: i32) -> i32 {
    let quarter = QUARTERS[usize::try_from(gain & 3).unwrap_or(0)];
    let product = u128::from(POWER[count.min(MOST)]) * u128::from(quarter);
    // The largest gain is 45, so this is above zero.
    let shift = (POWER_FRACTION + 30 - FRACTION - (gain >> 2)).clamp(1, 127);
    let value = (product + (1 << (shift - 1))) >> shift;
    i32::try_from(value).unwrap_or(LIMIT).clamp(1, LIMIT)
}

/// The symbol of the next code word. The entries of a table are in the order of their words,
/// and every sequence of bits starts with one of them.
fn symbol(bits: &mut Bits<'_>, table: &[u32]) -> u32 {
    let ahead = bits.peek(19);
    let after = table.partition_point(|entry| entry >> 13 <= ahead);
    let entry = table[after.saturating_sub(1)];
    bits.take(entry >> 8 & 31);
    entry & 0xff
}

/// Reads the lines of `part`, which end before the bit `end`. `None` if the pairs do not.
pub(super) fn read(
    bits: &mut Bits<'_>,
    end: usize,
    part: &Part,
    factors: &Factors,
    rate: usize,
) -> Option<Lines> {
    let step = if part.coarse { 4 } else { 2 };
    let mut gains = [0; 576];
    let mut start = 0;
    for (index, band) in part.block.bands(rate).enumerate() {
        let extra = match band.window {
            Some(window) => 8 * part.window_gain[window],
            None if factors.boost => step * i32::from(BOOST[index]),
            None => 0,
        };
        let gain = part.gain - 210 - extra - step * i32::from(factors.values[index]);
        gains[start..start + band.width].fill(gain);
        start += band.width;
    }

    let mut lines = [0; 576];
    let signed = |bits: &mut Bits<'_>, size: i32| if bits.take(1) == 0 { size } else { -size };
    for first in (0..2 * part.pairs).step_by(2) {
        let region = part.regions.iter().filter(|&&line| first >= line).count();
        let (table, more) = PAIR_TABLES[part.tables[region]];
        let Some(table) = table.checked_sub(1) else {
            continue;
        };
        let both = symbol(bits, PAIRS[table]) as usize;
        for (at, value) in [(first, both >> 4), (first + 1, both & 15)] {
            let value = if value == 15 {
                value + bits.take(more) as usize
            } else {
                value
            };
            if value != 0 {
                lines[at] = signed(bits, line(value, gains[at]));
            }
        }
    }
    if bits.position() > end {
        return None;
    }

    let mut first = 2 * part.pairs;
    while first < 576 && bits.position() < end {
        let which = symbol(bits, QUADS[part.quad]);
        let mut four = [0; 4];
        for (i, value) in four.iter_mut().enumerate() {
            if which >> (3 - i) & 1 != 0 {
                *value = signed(bits, 1);
            }
        }
        if bits.position() > end {
            break;
        }
        for (at, sign) in (first..576).zip(four) {
            if sign != 0 {
                lines[at] = sign * line(1, gains[at]);
            }
        }
        first += 4;
    }
    Some(lines)
}
