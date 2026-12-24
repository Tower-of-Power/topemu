// SPDX-License-Identifier: MPL-2.0
//! What happens to a fragment between its final colour and the framebuffer: the alpha,
//! stencil and depth tests, dithering, the logical operation and the write masks (chapter 4;
//! crate header, rules 26 to 28). Blending is in [`crate::blend`]. The scissor test comes
//! first of all, as the bounds of the rasteriser ([`Context::bounds`]).

use crate::consts::{func, logic_op, stencil_op};
use crate::fixed::{DEPTH_BITS, UNIT_BITS, rounded};
use crate::framebuffer::Framebuffer;
use crate::limits::STENCIL_MASK;
use crate::real::{Wide, clamp01};
use crate::state::{Context, F, Fragment};

/// The largest red, green and blue a pixel can hold.
pub(crate) const COLOR_MAX: [u32; 3] = [31, 63, 31];
/// Where each of them starts in the 5:6:5 value.
const SHIFT: [u32; 3] = [11, 5, 0];

/// A value from 0 to 1 as a fixed-point number whose largest value is `max` (§2.12.8).
pub(crate) fn to_fixed(value: F, max: u32) -> u32 {
    let scaled = Wide::from(clamp01(value)).times(Wide::from_int(max.into()));
    u32::try_from(scaled.to_int()).unwrap_or(0)
}

/// A value that fits its buffer.
pub(crate) fn store(value: u32) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}

/// The red, green and blue of a 5:6:5 value.
pub(crate) fn unpack(color: u16) -> [u32; 3] {
    [0, 1, 2].map(|i| u32::from(color) >> SHIFT[i] & COLOR_MAX[i])
}

fn pack(color: [u32; 3]) -> u16 {
    let [red, green, blue] = [0, 1, 2].map(|i| color[i] << SHIFT[i]);
    store(red | green | blue)
}

/// One of the eight comparison functions.
fn passes(function: u32, incoming: u32, reference: u32) -> bool {
    match function {
        func::NEVER => false,
        func::LESS => incoming < reference,
        func::EQUAL => incoming == reference,
        func::LEQUAL => incoming <= reference,
        func::GREATER => incoming > reference,
        func::NOTEQUAL => incoming != reference,
        func::GEQUAL => incoming >= reference,
        _ => true,
    }
}

/// How a component from 0 to 255 becomes one from 0 to `max` with dithering.
fn dither(value: u32, max: u32, x: i32, y: i32) -> u32 {
    // The four thresholds, in eighths, of a square of two pixels.
    const EIGHTHS: [[u32; 2]; 2] = [[1, 5], [7, 3]];
    let threshold = EIGHTHS[usize::from(y & 1 == 1)][usize::from(x & 1 == 1)];
    (value * max * 8 + 255 * threshold) / (255 * 8)
}

impl Fragment {
    /// Red, green and blue of 8 bits as a 5:6:5 value for this pixel (§4.1.8).
    pub(crate) fn narrow(&self, color: [u32; 3], x: i32, y: i32) -> u16 {
        pack([0, 1, 2].map(|i| {
            if self.dither {
                dither(color[i], COLOR_MAX[i], x, y)
            } else {
                // The upper bits are the truncated value.
                color[i] * (COLOR_MAX[i] + 1) / 256
            }
        }))
    }

    /// The logical operation on the bits of two 5:6:5 values (§4.1.9, table 4.2).
    fn combine_bits(&self, source: u16, stored: u16) -> u16 {
        if !self.logic_op_enabled {
            return source;
        }
        // The sixteen operations are numbered by their truth table.
        let table = self.logic_op.wrapping_sub(logic_op::CLEAR);
        [
            source & stored,
            source & !stored,
            !source & stored,
            !source & !stored,
        ]
        .into_iter()
        .enumerate()
        .filter(|(bit, _)| table >> bit & 1 == 1)
        .fold(0, |all, (_, part)| all | part)
    }

    /// The colour a pixel holds after `color` is written to it (`glColorMask`).
    pub(crate) fn masked_color(&self, stored: u16, color: u16) -> u16 {
        let mask = pack([0, 1, 2].map(|i| if self.color_mask[i] { COLOR_MAX[i] } else { 0 }));
        stored & !mask | color & mask
    }

    /// The stencil value a pixel holds after `value` is written to it (`glStencilMask`).
    pub(crate) fn masked_stencil(&self, stored: u8, value: u32) -> u8 {
        let mask = self.stencil_write_mask & STENCIL_MASK;
        let kept = u32::from(stored) & !mask;
        u8::try_from((kept | value & mask) & STENCIL_MASK).unwrap_or(0)
    }

    fn stencil_reference(&self) -> u32 {
        u32::try_from(self.stencil_ref).unwrap_or(0) & STENCIL_MASK
    }

    fn passes_stencil(&self, stored: u8) -> bool {
        let mask = self.stencil_value_mask & STENCIL_MASK;
        !self.stencil_test
            || passes(
                self.stencil_func,
                self.stencil_reference() & mask,
                u32::from(stored) & mask,
            )
    }

    /// The stencil value after an operation, which `outcome` picks: 0 when the stencil test
    /// failed, 1 when the depth test did, 2 when both passed.
    fn updated_stencil(&self, stored: u8, outcome: usize) -> u8 {
        if !self.stencil_test {
            return stored;
        }
        let old = u32::from(stored);
        let value = match self.stencil_ops[outcome] {
            stencil_op::ZERO => 0,
            stencil_op::REPLACE => self.stencil_reference(),
            stencil_op::INCR => (old + 1).min(STENCIL_MASK),
            stencil_op::DECR => old.saturating_sub(1),
            stencil_op::INVERT => !old,
            _ => old,
        };
        self.masked_stencil(stored, value)
    }
}

/// The fragment operations made ready for the fragments of one draw.
pub struct Output<'a> {
    state: &'a Fragment,
    /// The reference of the alpha test, if that is on.
    alpha_ref: Option<u32>,
}

impl Context {
    /// The fragment operations with the state as it is now.
    #[must_use]
    pub fn output(&self) -> Output<'_> {
        let state = &self.fragment;
        Output {
            state,
            alpha_ref: state.alpha_test.then(|| to_fixed(state.alpha_ref, 255)),
        }
    }
}

impl Output<'_> {
    /// Send a fragment to its pixel. `depth` and `color` are its final values, after
    /// texturing and fog, in the formats of [`crate::fixed`]. A place outside the surface is
    /// ignored.
    pub fn write(&self, framebuffer: &mut Framebuffer, at: [i32; 2], depth: i64, color: [i64; 4]) {
        let [x, y] = at;
        let state = self.state;
        let Some(pixel) = framebuffer.pixel_mut(x, y) else {
            return;
        };
        let whole = |value: i64, bits: u32| u32::try_from(rounded(value, bits)).unwrap_or(0);
        let color = color.map(|component| whole(component * 255, UNIT_BITS));
        if let Some(reference) = self.alpha_ref {
            if !passes(state.alpha_func, color[3], reference) {
                return;
            }
        }
        if !state.passes_stencil(pixel.stencil) {
            pixel.stencil = state.updated_stencil(pixel.stencil, 0);
            return;
        }
        let depth = whole(depth, DEPTH_BITS);
        if state.depth_test && !passes(state.depth_func, depth, pixel.depth.into()) {
            pixel.stencil = state.updated_stencil(pixel.stencil, 1);
            return;
        }
        pixel.stencil = state.updated_stencil(pixel.stencil, 2);
        if state.depth_test && state.depth_mask {
            pixel.depth = store(depth);
        }
        let color = state.narrow(state.blended(color, pixel.color), x, y);
        let color = state.combine_bits(color, pixel.color);
        pixel.color = state.masked_color(pixel.color, color);
    }
}

#[cfg(test)]
mod tests;
