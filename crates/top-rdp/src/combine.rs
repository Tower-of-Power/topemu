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

/// Places in [`Inputs::values`]. A colour takes four of them.
pub(crate) mod slot {
    pub const COMBINED: usize = 0;
    pub const TEXEL0: usize = 4;
    pub const TEXEL1: usize = 8;
    pub const PRIMITIVE: usize = 12;
    pub const SHADE: usize = 16;
    pub const ENVIRONMENT: usize = 20;
    pub const CENTER: usize = 24;
    pub const SCALE: usize = 28;
    pub const NOISE: usize = 32;
    pub const LEVEL: usize = 33;
    pub const PRIMITIVE_LEVEL: usize = 34;
    pub const K4: usize = 35;
    pub const K5: usize = 36;
    pub const ONE: usize = 37;
    pub const ZERO: usize = 38;
    /// A power of two, so that a mask keeps an index inside.
    pub const COUNT: usize = 64;
}

/// What the selectors can choose, by [`slot`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Inputs {
    values: [i32; slot::COUNT],
    /// Widths of the chroma key.
    width: [i32; 3],
}

/// Selectors of one cycle.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Selectors {
    color: [u32; 4],
    alpha: [u32; 4],
    /// The slots of A, B, C and D for each channel.
    slots: [[u8; 4]; 4],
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

/// Reads a nine-bit A, B or D input (rule 2): the upper quarter is negative.
const fn extend(value: i32) -> i32 {
    ((value + 0x80) & 0x1ff) - 0x80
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
        let mut inputs = Self {
            values: [0; slot::COUNT],
            width: keys.map(|key| i32::from(key.width)),
        };
        inputs.set_color(slot::PRIMITIVE, &primitive.color.map(i32::from));
        inputs.set_color(slot::ENVIRONMENT, &color(attributes.env_color));
        for (channel, key) in keys.iter().enumerate() {
            inputs.set(slot::CENTER + channel, i32::from(key.center));
            inputs.set(slot::SCALE + channel, i32::from(key.scale));
        }
        inputs.set(slot::PRIMITIVE_LEVEL, i32::from(primitive.lod_fraction));
        inputs.set(slot::K4, i32::from(convert[4]));
        inputs.set(slot::K5, i32::from(convert[5]));
        inputs.set(slot::ONE, ONE);
        inputs
    }

    pub(crate) const fn set(&mut self, slot: usize, value: i32) {
        self.values[slot % slot::COUNT] = value;
    }

    pub(crate) fn set_color(&mut self, slot: usize, color: &Color) {
        self.values[slot..slot + 4].copy_from_slice(color);
    }

    pub(crate) const fn get(&self, slot: usize) -> i32 {
        self.values[slot % slot::COUNT]
    }
}

/// The slot of the six colours that most selectors share.
const fn common(selector: u32) -> Option<usize> {
    match selector {
        0 => Some(slot::COMBINED),
        1 => Some(slot::TEXEL0),
        2 => Some(slot::TEXEL1),
        3 => Some(slot::PRIMITIVE),
        4 => Some(slot::SHADE),
        5 => Some(slot::ENVIRONMENT),
        _ => None,
    }
}

/// Which of the inputs A, B, C and D of the colour has the selector.
#[derive(Clone, Copy)]
enum Input {
    A,
    B,
    C,
    D,
}

fn color_slot(input: Input, selector: u32, channel: usize) -> usize {
    if let Some(color) = common(selector) {
        return color + channel;
    }
    match (input, selector) {
        (Input::A | Input::D, 6) => slot::ONE,
        (Input::A, 7) => slot::NOISE,
        (Input::B, 6) => slot::CENTER + channel,
        (Input::B, 7) => slot::K4,
        (Input::C, 6) => slot::SCALE + channel,
        (Input::C, 7..=12) => common(selector - 7).map_or(slot::ZERO, |color| color + 3),
        (Input::C, 13) => slot::LEVEL,
        (Input::C, 14) => slot::PRIMITIVE_LEVEL,
        (Input::C, 15) => slot::K5,
        _ => slot::ZERO,
    }
}

fn alpha_c_slot(selector: u32) -> usize {
    match selector {
        0 => slot::LEVEL,
        6 => slot::PRIMITIVE_LEVEL,
        _ => common(selector).map_or(slot::ZERO, |color| color + 3),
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
        let slots = core::array::from_fn(|channel| {
            let slots = if channel < 3 {
                let [a, b, c, d] = color;
                [
                    color_slot(Input::A, a, channel),
                    color_slot(Input::B, b, channel),
                    color_slot(Input::C, c, channel),
                    color_slot(Input::D, d, channel),
                ]
            } else {
                let [a, b, c, d] = alpha;
                // The alpha inputs A, B and D share the table of the colour
                // input D.
                let shared = |selector| color_slot(Input::D, selector, 3);
                [shared(a), shared(b), alpha_c_slot(c), shared(d)]
            };
            slots.map(|slot| slot as u8)
        });
        Self {
            color,
            alpha,
            slots,
        }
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

    /// Whether the combiner's own previous output is an input.
    pub(crate) fn uses_combined(&self) -> bool {
        self.slots
            .iter()
            .flatten()
            .any(|&index| usize::from(index) < slot::COMBINED + 4)
    }

    /// Whether the noise is an input.
    pub(crate) const fn uses_noise(&self) -> bool {
        self.color[0] == 7
    }

    /// The arithmetic of one cycle.
    pub(crate) fn run(&self, inputs: &Inputs) -> Output {
        let channel = |slots: &[u8; 4]| {
            let [a, b, c, d] = *slots;
            equation(
                inputs.get(usize::from(a)),
                inputs.get(usize::from(b)),
                inputs.get(usize::from(c)),
                inputs.get(usize::from(d)),
            )
        };
        let [r, g, b, alpha] = &self.slots;
        Output {
            wide: [channel(r), channel(g), channel(b)],
            alpha: channel(alpha) >> 8,
        }
    }

    /// The A input of the colour, which chroma key passes on.
    fn bypass(&self, inputs: &Inputs) -> [i32; 3] {
        core::array::from_fn(|channel| inputs.get(usize::from(self.slots[channel][0])))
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
