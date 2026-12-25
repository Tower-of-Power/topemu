// SPDX-License-Identifier: MPL-2.0
//! Texture coordinates: perspective, level of detail, and the way from a
//! coordinate to a texel of a tile.
//!
//! All rules are `reference` \[4] unless marked otherwise.
//!
//! 1. S, T and W are 16-bit integers in the upper half of the attributes. S
//!    and T have five fraction bits.
//! 2. With perspective on, S and T are multiplied by a reciprocal of W. W is
//!    shifted left until bit 14 is set, at most 14 times. Its next six bits
//!    select an entry of a table with a point and a slope, and the last eight
//!    bits interpolate. The point of entry `i` is 2^20 / (64 + i) rounded;
//!    entry 6 is one lower than that. The slope is the difference to the
//!    next point.
//! 3. The product is shifted back. The result has 17 bits and two flags,
//!    "over" and "under", set when it does not fit. W of zero or less sets
//!    "over". Without perspective the coordinate is taken as it is.
//! 4. Before sampling, a flagged coordinate and one outside 16 signed bits
//!    become the largest or the smallest value.
//! 5. The level of detail is the largest change of S or T between two
//!    neighbouring samples, with 15 bits, taken as magnitude in one's
//!    complement. A flagged coordinate makes it the largest value.
//! 6. The tile is the number of the highest bit of the integer part, and the
//!    fraction is what follows it. Below one texel per pixel the image is
//!    "magnified", and the fraction is used only by the sharpen and detail
//!    modes. Beyond the last level it is "distant", with a fraction of 255.
//! 7. Two-cycle mode uses the tile of the level and the next one. It compares
//!    a pixel with its right and its lower neighbour. One-cycle and copy mode
//!    compare the two pixels after this one, for the pipeline is one step
//!    behind.
//! 8. On its way to a texel a coordinate is shifted, made relative to the
//!    tile, clamped, and then mirrored and wrapped. The clamp is used if the
//!    tile asks for it or has no mask. Copy mode does not clamp
//!    (`doc-verified` \[2]).
//! 9. The second texel of a pair wraps to the start of the mask, or stays on
//!    the same texel at a mirror line.

use crate::command::other_modes as mode;
use crate::state::Tile;

/// A coordinate that is too large, and one that is too small.
const OVER: i32 = 1 << 18;
const UNDER: i32 = 1 << 17;
/// Magnitude of [`lod_delta`] that counts as "too large".
const LOD_OVER: i32 = 0x4000;

/// S and T with 17 bits and the two flags.
pub(crate) type Pair = [i32; 2];

/// An entry of the reciprocal table (rule 2).
const fn point(index: i32) -> i32 {
    let divisor = 64 + index;
    let rounded = ((2 << 20) / divisor + 1) / 2;
    if index == 6 { rounded - 1 } else { rounded }
}

/// The points of rule 2, each with the difference to the next one.
const POINTS: [[i32; 2]; 64] = {
    let mut points = [[0; 2]; 64];
    let mut index = 0;
    while index < points.len() {
        let here = point(index as i32);
        points[index] = [here, point(index as i32 + 1) - here];
        index += 1;
    }
    points
};

/// Reciprocal of the lower 15 bits of W, and the shift that goes with it.
fn reciprocal(w: i32) -> (i32, u32) {
    let w = w & 0x7fff;
    let shift = ((w << 17) as u32).leading_zeros().min(14);
    let mantissa = w << shift & 0x3fff;
    let [point, slope] = POINTS[(mantissa >> 8) as usize % POINTS.len()];
    let value = ((slope * ((mantissa & 0xff) << 2)) >> 10) + point;
    (value & 0x7fff, shift)
}

/// Rules 1 to 3. The arguments are attribute values.
pub(crate) fn project(perspective: bool, s: i32, t: i32, w: i32) -> Pair {
    let [s, t, w] = [s, t, w].map(|value| value >> 16);
    if !perspective {
        return [s & 0x1_ffff, t & 0x1_ffff];
    }
    let (factor, shift) = reciprocal(w);
    let behind = if w <= 0 { OVER } else { 0 };
    [s, t].map(|value| {
        let product = value * factor;
        // The bits that the result cannot hold have to be copies of the sign.
        let excess = 0x3fff_ffff & (0x2000_0000_i32 >> shift).wrapping_neg();
        let lost = product & excess;
        let (value, sign) = if shift == 14 {
            (product << 1, product)
        } else {
            (product >> (13 - shift), product >> (13 - shift))
        };
        let flag = if lost == 0 || lost == excess {
            0
        } else if sign & 1 << 29 == 0 {
            OVER
        } else {
            UNDER
        };
        value & 0x1_ffff | flag | behind
    })
}

/// Rule 4.
pub(crate) const fn saturate(value: i32) -> i32 {
    if value & OVER != 0 {
        0x7fff
    } else if value & UNDER != 0 {
        0x8000
    } else {
        match value >> 15 & 3 {
            1 => 0x7fff,
            2 => 0x8000,
            _ => value & 0xffff,
        }
    }
}

const fn flagged(pair: Pair) -> bool {
    (pair[0] | pair[1]) & (OVER | UNDER) != 0
}

/// Largest change between two samples and an earlier one (rule 5).
fn lod_delta(from: Pair, to: Pair, earlier: i32) -> i32 {
    let change = |axis: usize| {
        let signed = |value: i32| (value << 15) >> 15;
        let delta = signed(to[axis]) - signed(from[axis]);
        if delta & 0x2_0000 != 0 {
            !delta & 0x1_ffff
        } else {
            delta
        }
    };
    let largest = change(0).max(change(1)).max(earlier);
    largest & 0x7fff | if largest & 0x1_c000 != 0 { LOD_OVER } else { 0 }
}

/// Level of detail of a pixel.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Level {
    /// Level below the first tile.
    pub number: i32,
    pub magnified: bool,
    pub distant: bool,
    /// Input of the combiner, nine bits.
    pub fraction: i32,
}

/// Mode bits and primitive fields that the level of detail depends on.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct LevelRules {
    pub modes: u64,
    pub first_tile: i32,
    pub highest: i32,
    pub least: i32,
}

/// Delta from `from` to each of `to`, or `None` if one is flagged.
pub(crate) fn largest_delta(from: Pair, to: &[Pair]) -> Option<i32> {
    if flagged(from) || to.iter().any(|pair| flagged(*pair)) {
        return None;
    }
    Some(
        to.iter()
            .fold(0, |earlier, pair| lod_delta(from, *pair, earlier)),
    )
}

impl LevelRules {
    const fn has(&self, bit: u64) -> bool {
        self.modes & bit != 0
    }

    /// Rule 6. `delta` is `None` for a flagged coordinate.
    pub(crate) fn level(&self, delta: Option<i32>) -> Level {
        let single = self.highest == 0;
        let special = self.has(mode::SHARPEN_TEXTURE | mode::DETAIL_TEXTURE);
        let Some(delta) = delta.filter(|delta| delta & LOD_OVER == 0) else {
            return Level {
                number: 0,
                magnified: false,
                distant: true,
                fraction: 0xff,
            };
        };
        if delta < 32 || delta < self.least {
            let sharpen = if self.has(mode::SHARPEN_TEXTURE) {
                0x100
            } else {
                0
            };
            return Level {
                number: 0,
                magnified: true,
                distant: single,
                fraction: match (special, single) {
                    (true, _) => delta.max(self.least) << 3 | sharpen,
                    (false, true) => 0xff,
                    (false, false) => 0,
                },
            };
        }
        let number = (delta >> 5 & 0xff | 1).ilog2() as i32;
        let distant = single || delta & 0x6000 != 0 || number >= self.highest;
        Level {
            number,
            magnified: false,
            distant,
            fraction: if distant && !special {
                0xff
            } else {
                (delta << 3) >> number & 0xff
            },
        }
    }

    /// The tile of the first texture and that of the second one (rule 7).
    pub(crate) fn tiles(&self, level: &Level) -> [usize; 2] {
        let tile = |offset: i32| ((self.first_tile + offset) & 7) as usize;
        if !self.has(mode::TEXTURE_LOD) {
            return [tile(0), tile(1)];
        }
        let number = if level.distant {
            self.highest
        } else {
            level.number
        };
        if self.has(mode::DETAIL_TEXTURE) {
            let first = number + i32::from(!level.magnified);
            let second = number + 1 + i32::from(!level.distant && !level.magnified);
            [tile(first), tile(second)]
        } else {
            let same = level.distant || (level.magnified && !self.has(mode::SHARPEN_TEXTURE));
            [tile(number), tile(number + i32::from(!same))]
        }
    }
}

/// One axis of a tile, read from its descriptor and size words.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Axis {
    /// Asked for by the tile, or needed because it has no mask.
    clamp: bool,
    mirror: bool,
    mask: u32,
    shift: u32,
    /// Bounds in quarter texels.
    low: i32,
    high: i32,
    /// Index of a texel beyond the upper bound.
    last: i32,
    /// The bits of an index that the mask keeps.
    bits: i32,
}

/// Position of a texel and its neighbour on one axis.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Texel {
    pub index: i32,
    /// Distance to the neighbour, 1, 0, -1 or back to the start.
    pub next: i32,
    /// Position between the two, 0 to 31.
    pub fraction: i32,
}

impl Axis {
    /// The S axis (`false`) or the T axis of a tile.
    pub(crate) fn of(tile: &Tile, t: bool) -> Self {
        let corners = tile.corners();
        let (wrap, low, high) = if t {
            (tile.t_wrap(), corners.yh, corners.yl)
        } else {
            (tile.s_wrap(), corners.xh, corners.xl)
        };
        let (low, high, mask) = (i32::from(low), i32::from(high), wrap >> 4 & 15);
        Self {
            clamp: wrap >> 9 & 1 != 0 || mask == 0,
            mirror: wrap >> 8 & 1 != 0,
            mask,
            shift: wrap & 15,
            low,
            high,
            last: ((high >> 2) - (low >> 2)) & 0x3ff,
            bits: 0xffff >> (16 - mask) & 0x3ff,
        }
    }

    /// Shift, 0 to 10 to the right and 11 to 15 to the left by 16 minus it.
    fn shifted(&self, value: i32) -> i32 {
        let signed = |value: i32| (value << 16) >> 16;
        if self.shift < 11 {
            signed(value) >> self.shift
        } else {
            signed(value << (16 - self.shift))
        }
    }

    /// Mirror and wrap. Tells whether the texel is in a mirrored copy.
    const fn wrapped(&self, index: i32) -> (i32, bool) {
        if self.mask == 0 {
            return (index, false);
        }
        let threshold = if self.mask < 10 { self.mask } else { 10 };
        let mirrored = self.mirror && index >> threshold & 1 != 0;
        let index = if mirrored { !index } else { index };
        (index & self.bits, mirrored)
    }

    /// Rules 8 and 9 for a coordinate of 16 bits.
    pub(crate) fn locate(&self, value: i32) -> Texel {
        let value = self.shifted(value);
        let beyond = value >> 3 >= self.high;
        let relative = value - (self.low << 3);
        let (mut index, mut fraction) = (relative >> 5, relative & 31);
        if self.clamp {
            if beyond {
                (index, fraction) = (self.last, 0);
            } else if relative & 0x1_0000 != 0 {
                (index, fraction) = (0, 0);
            }
        }
        let (index, mirrored) = self.wrapped(index);
        let next = if self.mask == 0 {
            1
        } else if self.mirror {
            // The mirror line is after the last texel of a plain copy and
            // before the first texel of a mirrored one.
            match (mirrored, index) {
                (false, index) if index == self.bits => 0,
                (true, 0) => 0,
                (mirrored, _) => 1 - 2 * i32::from(mirrored),
            }
        } else if index == self.bits {
            -index
        } else {
            1
        };
        Texel {
            index,
            next,
            fraction,
        }
    }

    /// `N` neighbouring texels from a coordinate on, without clamp.
    pub(crate) fn run<const N: usize>(&self, value: i32) -> [i32; N] {
        let first = (self.shifted(value) - (self.low << 3)) >> 5;
        core::array::from_fn(|offset| self.wrapped(first + offset as i32).0)
    }
}
