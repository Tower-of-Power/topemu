// SPDX-License-Identifier: MPL-2.0
//! Dither patterns and the noise source.
//!
//! 1. Two 4 by 4 patterns are fixed: "magic square" (selector 0) and "Bayer"
//!    (1). The colour can use noise instead (2) or nothing (3). The alpha
//!    uses the pattern of the colour (0), its inverse (1), noise (2) or
//!    nothing (3) (`doc-verified` \[2], values `reference` \[4]).
//! 2. When the colour uses noise the alpha takes the magic square, and when
//!    the colour uses nothing it takes the Bayer pattern (`reference` \[4]).
//! 3. A colour whose low three bits are above the pattern value goes up to
//!    the next multiple of eight, or to 255 (`reference` \[4]).
//! 4. With the field bit of the scissor set, the pattern advances every
//!    second line (`reference` \[4]).
//! 5. The noise generator of the chip is not known (U-5140). This one is a
//!    linear congruential generator whose value is saved, so that a replay
//!    gives the same picture.

use crate::command::{SCISSOR_FIELD, other_modes as mode};
use crate::state::Attributes;

const MAGIC: [[u8; 4]; 4] = [[0, 6, 1, 7], [4, 2, 5, 3], [3, 5, 2, 4], [7, 1, 6, 0]];
const BAYER: [[u8; 4]; 4] = [[0, 4, 1, 5], [4, 0, 5, 1], [3, 7, 2, 6], [7, 3, 6, 2]];

/// Pattern value of a colour without dither.
const OFF: i32 = 7;

/// Dither of one pixel.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Dither {
    /// One value for each of red, green and blue.
    pub color: [i32; 3],
    pub alpha: i32,
    /// The noise input of the combiner.
    pub noise: i32,
}

/// Selected patterns.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Patterns {
    color: u32,
    alpha: u32,
    /// The field bit of the scissor (rule 4).
    interlaced: bool,
}

impl Patterns {
    pub(crate) fn of(attributes: &Attributes) -> Self {
        let field = |shift: u32| (attributes.other_modes >> shift & 3) as u32;
        Self {
            color: field(mode::RGB_DITHER_SHIFT),
            alpha: field(mode::ALPHA_DITHER_SHIFT),
            interlaced: attributes.scissor & SCISSOR_FIELD != 0,
        }
    }
}

/// Next noise word, 32 bits; the upper ones are the better ones.
pub(crate) fn noise(state: &mut u32) -> u32 {
    *state = state.wrapping_mul(0x915f_77f5).wrapping_add(1);
    *state >> 8
}

impl Dither {
    /// The dither of the pixel at column `x` of line `y`.
    pub(crate) fn new(patterns: Patterns, state: &mut u32, x: i32, y: i32) -> Self {
        let Patterns {
            color,
            alpha,
            interlaced,
        } = patterns;
        let y = y >> u32::from(interlaced);
        let cell = |pattern: [[u8; 4]; 4]| i32::from(pattern[(y & 3) as usize][(x & 3) as usize]);
        let random = noise(state);
        let field = |shift: u32| (random >> shift & 7) as i32;
        let pattern = cell(if color & 1 == 0 { MAGIC } else { BAYER });
        Self {
            color: match color {
                0 | 1 => [pattern; 3],
                2 => [field(0), field(3), field(6)],
                _ => [OFF; 3],
            },
            alpha: match alpha {
                0 => pattern,
                1 => 7 - pattern,
                2 => field(9),
                _ => 0,
            },
            noise: field(9) << 6 | 0x20,
        }
    }
}

/// Applies the colour dither to one channel of 8 bits (rule 3).
pub(crate) const fn apply(value: i32, pattern: i32) -> i32 {
    if value & 7 <= pattern {
        value
    } else if value > 247 {
        255
    } else {
        (value & 0xf8) + 8
    }
}
