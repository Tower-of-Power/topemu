// SPDX-License-Identifier: MPL-2.0
//! Blender: mixes the pixel with the frame buffer or a register colour.
//!
//! The selectors and rules 5 and 6 are `doc-verified` \[2]. The arithmetic is
//! `reference` \[4].
//!
//! 1. The formula is `(P * A + M * (B + 1)) / D`. The factors A and B are the
//!    upper five bits of their inputs.
//! 2. If B is the stored coverage, both factors are first shifted right by
//!    the amounts of the depth stage. A then loses its two lower bits, and B
//!    has them set.
//! 3. With forced blending, D is 32. Otherwise D is the sum of the factors
//!    without their two lower bits, plus four, and a serial divider works on
//!    eleven bits of the sum and four bits of D. It gives wrong results when
//!    the quotient does not fit.
//! 4. The first cycle of two-cycle mode always divides by 32.
//! 5. A pixel that is not blended is P. So is one with full alpha if the
//!    factors are the pixel alpha and its inverse.
//! 6. "Colour on coverage" writes M for a pixel that does not wrap.
//! 7. A pixel is written only if it has coverage, or, without antialiasing,
//!    if its upper left sample is covered.
//! 8. Two-cycle mode has three pipeline faults: the first cycle sees the
//!    memory colour of the pixel before, the second cycle sees the shade
//!    alpha of the next pixel, and the alpha comparison uses the first
//!    combiner result of the next pixel (`doc-verified` \[2]).

use crate::combine::Color;
use crate::command::other_modes as mode;

/// Selectors of one cycle.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Selectors {
    p: u8,
    a: u8,
    m: u8,
    b: u8,
}

/// Colours and alphas that the selectors choose from.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Inputs {
    /// Combiner output. Its colour is replaced by the result of the first
    /// cycle in the second one.
    pub pixel: Color,
    pub memory: Color,
    pub blend: Color,
    pub fog: Color,
    pub shade_alpha: i32,
}

/// The serial divider: eleven bits by four bits, eight quotient bits. It
/// keeps only three bits of the remainder and does not restore it.
pub(crate) const fn divide(numerator: i32, denominator: i32) -> i32 {
    let inverse = !denominator & 0xf;
    let mut remainder = (inverse + (numerator >> 8) + 1) & 7;
    let mut quotient = 0;
    let mut bit = 8;
    while bit > 0 {
        bit -= 1;
        let next = remainder << 1 | numerator >> bit & 1;
        // Subtracts after a one and adds after a zero.
        let sum = if quotient & 1 != 0 {
            next + inverse + 1
        } else {
            next + denominator
        };
        remainder = sum & 7;
        quotient = quotient << 1 | sum >> 4 & 1;
    }
    quotient
}

/// Largest numerator, and one more.
const NUMERATORS: usize = 0x800;

/// Results of [`divide`], by the denominator and then the numerator.
#[allow(
    long_running_const_eval,
    reason = "it runs once, 2^15 divisions of eight steps"
)]
static QUOTIENTS: [[u8; NUMERATORS]; 16] = {
    let mut table = [[0; NUMERATORS]; 16];
    let mut denominator = 0;
    while denominator < 16 {
        let mut numerator = 0;
        while numerator < NUMERATORS {
            table[denominator][numerator] = divide(numerator as i32, denominator as i32) as u8;
            numerator += 1;
        }
        denominator += 1;
    }
    table
};

/// One selector of the mode word.
const fn field(modes: u64, shift: u32) -> u8 {
    (modes >> shift & 3) as u8
}

impl Selectors {
    /// Selectors of the first (`false`) or second cycle.
    pub(crate) const fn of(modes: u64, second: bool) -> Self {
        // The second set is two bits below the first one in each group.
        let below = if second { 2 } else { 0 };
        Self {
            p: field(modes, mode::BLEND_M1A_0_SHIFT - below),
            a: field(modes, mode::BLEND_M1B_0_SHIFT - below),
            m: field(modes, mode::BLEND_M2A_0_SHIFT - below),
            b: field(modes, mode::BLEND_M2B_0_SHIFT - below),
        }
    }

    /// Whether P or M reads the frame buffer colour.
    pub(crate) const fn uses_memory_color(self) -> bool {
        self.p == 1 || self.m == 1
    }

    /// Whether B reads the stored coverage (and the depth delta shifts).
    pub(crate) const fn uses_memory_alpha(self) -> bool {
        self.b == 1
    }

    fn color(selector: u8, inputs: &Inputs) -> [i32; 3] {
        let [r, g, b, _] = match selector {
            0 => inputs.pixel,
            1 => inputs.memory,
            2 => inputs.blend,
            _ => inputs.fog,
        };
        [r, g, b]
    }

    /// Rules 1 to 3.
    pub(crate) fn mix(self, inputs: &Inputs, shifts: [u32; 2], divided: bool) -> [i32; 3] {
        let first = match self.a {
            0 => inputs.pixel[3],
            1 => inputs.fog[3],
            2 => inputs.shade_alpha,
            _ => 0,
        };
        let second = match self.b {
            0 => !first & 0xff,
            1 => inputs.memory[3],
            2 => 0xff,
            _ => 0,
        };
        let (mut first, mut second) = (first >> 3, second >> 3);
        if self.b == 1 {
            first = first >> shifts[0] & !3;
            second = second >> shifts[1] | 3;
        }
        let (p, m) = (Self::color(self.p, inputs), Self::color(self.m, inputs));
        let sum = |channel: usize| p[channel] * first + m[channel] * (second + 1);
        if divided {
            // Both are below 32, so the denominator has four bits.
            let quotients = &QUOTIENTS[(((first >> 2) + (second >> 2) + 1) & 15) as usize];
            core::array::from_fn(|channel| {
                i32::from(quotients[(sum(channel) >> 2) as usize % NUMERATORS])
            })
        } else {
            core::array::from_fn(|channel| sum(channel) >> 5 & 0xff)
        }
    }

    /// The last cycle, with rules 5 and 6.
    pub(crate) fn finish(
        self,
        modes: u64,
        inputs: &Inputs,
        shifts: [u32; 2],
        blend: bool,
        wraps: bool,
    ) -> [i32; 3] {
        if modes & mode::COLOR_ON_COVERAGE != 0 && !wraps {
            return Self::color(self.m, inputs);
        }
        let opaque = self.a == 0 && self.b == 0 && inputs.pixel[3] >= 0xff;
        if !blend || opaque {
            return Self::color(self.p, inputs);
        }
        self.mix(inputs, shifts, modes & mode::FORCE_BLEND == 0)
    }
}
