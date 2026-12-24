// SPDX-License-Identifier: MPL-2.0
//! Colour combiner: `(A - B) * C + D` for each channel.
//!
//! The selector tables and rules 1, 5 and 6 are `doc-verified` \[2]. The
//! arithmetic is `reference` \[4].
//!
//! 1. One-cycle mode uses the second set of selectors. Two-cycle mode uses
//!    both, and the second cycle can take the result of the first.
//! 2. Inputs have nine bits. A, B and D are signed from -128 to 383: a value
//!    with its two upper bits set is negative. C is an ordinary signed value.
//! 3. D is multiplied by 256 and 0x80 is added. Bits 16..8 are the result.
//!    Only the last cycle clamps it: to 255 from 0x100 to 0x17f, and to 0
//!    from 0x180 on.
//! 4. An alpha of 255 counts as 256 from here on.
//! 5. "Coverage times alpha" multiplies the coverage by the alpha. "Alpha
//!    from coverage" then replaces the alpha by the product, or by the
//!    coverage times 32 without the first option.
//! 6. If the alpha is not replaced, the alpha dither is added to it. The
//!    shade alpha that the blender uses gets the same dither in any case.
//! 7. Chroma key: the magnitude of the combiner output, with four fraction
//!    bits, is taken from the width of each channel. The least of the three
//!    differences, from 0 to 255, is the alpha. The colour is then the A
//!    input, not the result. Alpha from coverage still wins. A positive
//!    output whose fraction is exactly a half rounds to the lower side.
//! 8. In the first cycle "combined" is the second result of the pixel before
//!    (`reference` \[4]).

use crate::command::{combine, key_gb, key_r, other_modes as mode};
use crate::state::Attributes;

/// Red, green, blue and alpha, or two chroma, luma and luma.
pub(crate) type Color = [i32; 4];

const ONE: i32 = 0x100;

/// What the selectors can choose.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Inputs {
    pub combined: Color,
    pub texel0: Color,
    pub texel1: Color,
    pub primitive: Color,
    pub shade: Color,
    pub environment: Color,
    pub center: [i32; 3],
    pub scale: [i32; 3],
    pub width: [i32; 3],
    pub noise: i32,
    pub level: i32,
    pub primitive_level: i32,
    pub k4: i32,
    pub k5: i32,
}

/// Selectors of one cycle.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Selectors {
    color: [u32; 4],
    alpha: [u32; 4],
}

/// Output of the arithmetic of one cycle.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Output {
    /// Red, green and blue with eight fraction bits, 17 bits in all.
    wide: [i32; 3],
    /// Alpha, nine bits.
    alpha: i32,
}

impl Output {
    /// The value that a later cycle sees as "combined".
    pub(crate) fn color(&self) -> Color {
        let [r, g, b] = self.wide.map(|value| value >> 8);
        [r, g, b, self.alpha]
    }

    /// The nine-bit alpha.
    pub(crate) const fn alpha(&self) -> i32 {
        self.alpha
    }
}

/// Clamps a nine-bit value (rule 3).
pub(crate) const fn clamp9(value: i32) -> i32 {
    match value >> 7 & 3 {
        2 => 255,
        3 => 0,
        _ => value & 0xff,
    }
}

/// Reads a nine-bit A, B or D input (rule 2).
const fn extend(value: i32) -> i32 {
    let value = value & 0x1ff;
    if value >= 0x180 { value - 0x200 } else { value }
}

/// Sign-extends a nine-bit value.
pub(crate) const fn signed9(value: i32) -> i32 {
    (value << 23) >> 23
}

fn equation(a: i32, b: i32, c: i32, d: i32) -> i32 {
    ((extend(a) - extend(b)) * signed9(c) + (extend(d) << 8) + 0x80) & 0x1_ffff
}

/// The colour of 255 or less in all four channels of a register.
fn color(word: u32) -> Color {
    word.to_be_bytes().map(i32::from)
}

impl Inputs {
    /// The inputs that come from attribute registers.
    pub(crate) fn constants(attributes: &Attributes) -> Self {
        let red = key_r(attributes.key_r);
        let [green, blue] = key_gb(attributes.key_gb);
        let keys = [red, green, blue];
        let convert = crate::command::convert(attributes.convert);
        let primitive = crate::command::primitive_color(attributes.prim_color);
        Self {
            primitive: primitive.color.map(i32::from),
            environment: color(attributes.env_color),
            center: keys.map(|key| i32::from(key.center)),
            scale: keys.map(|key| i32::from(key.scale)),
            width: keys.map(|key| i32::from(key.width)),
            primitive_level: i32::from(primitive.lod_fraction),
            k4: i32::from(convert[4]),
            k5: i32::from(convert[5]),
            ..Self::default()
        }
    }

    /// The six colours that most selectors share.
    fn common(&self, selector: u32) -> Option<&Color> {
        match selector {
            0 => Some(&self.combined),
            1 => Some(&self.texel0),
            2 => Some(&self.texel1),
            3 => Some(&self.primitive),
            4 => Some(&self.shade),
            5 => Some(&self.environment),
            _ => None,
        }
    }

    fn color_a(&self, selector: u32, channel: usize) -> i32 {
        self.common(selector).map_or_else(
            || match selector {
                6 => ONE,
                7 => self.noise,
                _ => 0,
            },
            |color| color[channel],
        )
    }

    fn color_b(&self, selector: u32, channel: usize) -> i32 {
        self.common(selector).map_or_else(
            || match selector {
                6 => self.center[channel],
                7 => self.k4,
                _ => 0,
            },
            |color| color[channel],
        )
    }

    fn color_c(&self, selector: u32, channel: usize) -> i32 {
        if let Some(color) = self.common(selector) {
            return color[channel];
        }
        match selector {
            6 => self.scale[channel],
            7..=12 => self.common(selector - 7).map_or(0, |color| color[3]),
            13 => self.level,
            14 => self.primitive_level,
            15 => self.k5,
            _ => 0,
        }
    }

    fn color_d(&self, selector: u32, channel: usize) -> i32 {
        self.common(selector)
            .map_or(if selector == 6 { ONE } else { 0 }, |color| color[channel])
    }

    fn alpha_c(&self, selector: u32) -> i32 {
        match selector {
            0 => self.level,
            6 => self.primitive_level,
            _ => self.common(selector).map_or(0, |color| color[3]),
        }
    }
}

impl Selectors {
    /// Selectors of the first (`false`) or second cycle.
    pub(crate) fn of(word: u64, second: bool) -> Self {
        let fields = if second {
            [
                [
                    combine::COLOR_A_1,
                    combine::COLOR_B_1,
                    combine::COLOR_C_1,
                    combine::COLOR_D_1,
                ],
                [
                    combine::ALPHA_A_1,
                    combine::ALPHA_B_1,
                    combine::ALPHA_C_1,
                    combine::ALPHA_D_1,
                ],
            ]
        } else {
            [
                [
                    combine::COLOR_A_0,
                    combine::COLOR_B_0,
                    combine::COLOR_C_0,
                    combine::COLOR_D_0,
                ],
                [
                    combine::ALPHA_A_0,
                    combine::ALPHA_B_0,
                    combine::ALPHA_C_0,
                    combine::ALPHA_D_0,
                ],
            ]
        };
        let [color, alpha] = fields.map(|group| group.map(|field| combine::field(word, field)));
        Self { color, alpha }
    }

    /// Whether one of the texels (0 or 1) is an input.
    pub(crate) fn uses_texel(&self, number: u32) -> bool {
        self.color.contains(&(number + 1))
            || self.color[2] == number + 8
            || self.alpha.contains(&(number + 1))
    }

    /// Whether the level-of-detail fraction is an input.
    pub(crate) fn uses_level(&self) -> bool {
        self.color[2] == 13 || self.alpha[2] == 0
    }

    /// The arithmetic of one cycle.
    pub(crate) fn run(&self, inputs: &Inputs) -> Output {
        let [a, b, c, d] = self.color;
        let wide = core::array::from_fn(|channel| {
            equation(
                inputs.color_a(a, channel),
                inputs.color_b(b, channel),
                inputs.color_c(c, channel),
                inputs.color_d(d, channel),
            )
        });
        let [a, b, c, d] = self.alpha;
        // The alpha inputs A, B and D share the table of the colour input D.
        let alpha = equation(
            inputs.color_d(a, 3),
            inputs.color_d(b, 3),
            inputs.alpha_c(c),
            inputs.color_d(d, 3),
        );
        Output {
            wide,
            alpha: alpha >> 8,
        }
    }

    /// The A input of the colour, which chroma key passes on.
    fn bypass(&self, inputs: &Inputs) -> [i32; 3] {
        core::array::from_fn(|channel| inputs.color_a(self.color[0], channel))
    }

    /// The pixel that goes to the blender, and the changed coverage.
    pub(crate) fn finish(
        &self,
        modes: u64,
        inputs: &Inputs,
        output: &Output,
        count: i32,
        dither: i32,
    ) -> (Color, i32) {
        let (mut alpha, count) = adjust(modes, output.alpha, count, dither);
        let color = if modes & mode::KEY_ENABLE != 0 {
            if modes & mode::ALPHA_COVERAGE_SELECT == 0 {
                alpha = key_alpha(&output.wide, &inputs.width);
            }
            self.bypass(inputs)
        } else {
            output.wide.map(|value| value >> 8)
        };
        let [r, g, b] = color.map(clamp9);
        ([r, g, b, alpha], count)
    }
}

/// Alpha of a pixel after rules 4 to 6, and its coverage.
pub(crate) const fn adjust(modes: u64, alpha: i32, count: i32, dither: i32) -> (i32, i32) {
    let alpha = clamp9(alpha);
    let alpha = if alpha == 255 { 256 } else { alpha };
    let product = (alpha * count + 4) >> 3;
    let multiply = modes & mode::COVERAGE_TIMES_ALPHA != 0;
    let count = if multiply { product >> 5 & 0xf } else { count };
    let alpha = if modes & mode::ALPHA_COVERAGE_SELECT == 0 {
        alpha + dither
    } else if multiply {
        product
    } else {
        count << 5
    };
    (if alpha > 255 { 255 } else { alpha }, count)
}

/// Rule 7.
fn key_alpha(wide: &[i32; 3], width: &[i32; 3]) -> i32 {
    let channel = |index: usize| {
        let value = (wide[index] << 15) >> 15;
        let magnitude = if value > 0 && value & 0xf == 8 {
            value - 0x10
        } else {
            value.abs()
        };
        (width[index] << 4) - magnitude
    };
    channel(0).min(channel(1)).min(channel(2)).clamp(0, 255)
}
