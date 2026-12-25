// SPDX-License-Identifier: MPL-2.0
//! Depth: stored format, comparison and the shifts it gives the blender.
//!
//! All rules are `reference` \[4] unless marked otherwise.
//!
//! 1. A depth has 18 bits: 15 integer and 3 fraction bits. It is stored as a
//!    3-bit exponent and an 11-bit mantissa. The exponent counts the leading
//!    ones, up to seven, and the mantissa follows them, so precision is best
//!    far from the viewer.
//! 2. The depth delta is a power of two, stored as its 4-bit logarithm: two
//!    bits below the mantissa and two hidden bits.
//! 3. The delta of a triangle is |dz/dx| + |dz/dy|, taken from the integer
//!    parts and rounded up to the next power of two. The primitive depth
//!    register gives its own delta, and its slopes are zero.
//! 4. Exponents 0 to 2 lose fraction bits. The stored delta is then doubled
//!    and is at least 16, 8 or 4. The largest stored delta makes every
//!    comparison equal.
//! 5. The larger of the two deltas, times eight, is the tolerance. A pixel is
//!    "farther" if its depth plus the tolerance reaches the stored depth, and
//!    "nearer" if its depth minus the tolerance does not pass it.
//! 6. A stored depth of all ones is the background and passes in the first
//!    three modes.
//! 7. Modes (`doc-verified` \[2] for the names):
//!    0. Opaque: in front if the pixel wraps, else nearer.
//!    1. Interpenetrating: as opaque, but a pixel that wraps, is in front and
//!       is also farther gets its coverage scaled by the depth difference.
//!    2. Transparent: in front.
//!    3. Decal: nearer and farther, and not on the background.
//! 8. A pixel is blended if blending is forced, or if antialiasing is on, the
//!    pixel does not wrap and it is farther. Without comparison the last
//!    condition does not apply.
//! 9. When the second blend factor is the stored coverage, both factors are
//!    shifted right by the difference of the two delta logarithms, 0 to 4,
//!    each for the sign it belongs to.

use crate::command::other_modes as mode;

/// Background depth.
const FARTHEST: i32 = 0x3_ffff;

/// Result of the depth stage for one pixel.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Verdict {
    pub pass: bool,
    /// The blender mixes the two colours.
    pub blend: bool,
    /// The coverage sum passes 8.
    pub wraps: bool,
    /// The count after mode 1 has scaled it.
    pub count: i32,
    /// Shifts of the first and the second blend factor.
    pub shifts: [u32; 2],
    /// The same against the delta stored for the pixel before.
    pub past_shifts: [u32; 2],
}

/// A depth in 18 bits to the 14 stored bits, exponent first.
pub(crate) const fn compress(z: i32) -> i32 {
    let ones = (!((z as u32) << 14)).leading_zeros();
    let exponent = if ones > 7 { 7 } else { ones as i32 };
    exponent << 11 | z >> shift(exponent) & 0x7ff
}

/// The inverse of [`compress`]; lost bits are zero.
pub(crate) const fn decompress(stored: i32) -> i32 {
    let exponent = stored >> 11 & 7;
    let base = 0x4_0000 - (0x4_0000 >> exponent);
    (base + ((stored & 0x7ff) << shift(exponent))) & FARTHEST
}

/// Bits of the depth below the mantissa.
const fn shift(exponent: i32) -> i32 {
    if exponent > 6 { 0 } else { 6 - exponent }
}

/// Logarithm of a delta. The primitive register can hold a value that is not
/// a power of two; the result then joins the numbers of all its set bits.
const fn logarithm(delta: u32) -> i32 {
    let mut out = 0;
    let mut bit = 0;
    while bit < 16 {
        if delta >> bit & 1 != 0 {
            out |= bit;
        }
        bit += 1;
    }
    out
}

/// The delta of a triangle (rule 3).
pub(crate) const fn delta(across: i32, down: i32) -> u32 {
    const fn magnitude(slope: i32) -> u32 {
        let integer = slope >> 16;
        (if integer < 0 { !integer } else { integer }) as u32
    }
    let sum = magnitude(across) + magnitude(down);
    match sum {
        0 => 1,
        1 => 3,
        0x4000.. => 0x8000,
        _ => 2 << sum.ilog2(),
    }
}

/// The delta of a primitive, with its logarithm.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Delta {
    pub value: u32,
    pub own: i32,
}

impl Delta {
    pub(crate) const fn new(value: u32) -> Self {
        Self {
            value,
            own: logarithm(value),
        }
    }
}

/// Shifts of the blend factors (rule 9).
fn shifts(own: i32, stored: i32) -> [u32; 2] {
    [own - stored, stored - own].map(|difference| difference.clamp(0, 4) as u32)
}

/// Compares a pixel with the depth buffer. `stored` is its halfword and
/// hidden bits when the comparison is on. `past` is the delta stored for the
/// pixel before and is updated.
pub(crate) fn compare(
    modes: u64,
    stored: Option<(u16, u8)>,
    z: i32,
    Delta { value: delta, own }: Delta,
    count: i32,
    memory: i32,
    past: &mut i32,
) -> Verdict {
    let wraps = (count + memory) & 8 != 0;
    let forced = modes & mode::FORCE_BLEND != 0;
    let edge = modes & mode::ANTIALIAS != 0 && !wraps;
    let Some((word, hidden)) = stored else {
        *past = 0xf;
        let shifts = [0, (0xf - own).min(4) as u32];
        return Verdict {
            pass: true,
            blend: forced || edge,
            wraps,
            count,
            shifts,
            past_shifts: shifts,
        };
    };
    let old = decompress(i32::from(word >> 2));
    let old_log = i32::from(word & 3) << 2 | i32::from(hidden & 3);
    let past_shifts = shifts(own, *past);
    *past = old_log;

    let exponent = word >> 13;
    let mut old_delta = 1u32 << old_log;
    let mut equal = false;
    if exponent < 3 {
        equal = old_delta == 0x8000;
        old_delta = (old_delta << 1).max(16 >> exponent);
    }
    let top = if equal {
        15
    } else {
        (delta | old_delta).ilog2()
    };
    let tolerance = 8i32 << top;
    let farther = equal || z + tolerance >= old;
    let nearer = equal || z - tolerance <= old;
    let front = z < old;
    let background = old == FARTHEST;

    let mut out = Verdict {
        pass: false,
        blend: forced || edge && farther,
        wraps,
        count,
        shifts: shifts(own, old_log),
        past_shifts,
    };
    let opaque = background || if wraps { front } else { nearer };
    out.pass = match modes >> mode::Z_MODE_SHIFT & 3 {
        1 if front && farther && wraps => {
            // The tolerance register is one hot, so this is its logarithm.
            let scale = ((old >> top) - (z >> top)) & 0xf;
            out.count = (scale * count) >> 3 & 0xf;
            true
        }
        0 | 1 => opaque,
        2 => front || background,
        _ => farther && nearer && !background,
    };
    out
}
