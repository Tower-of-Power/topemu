// SPDX-License-Identifier: MPL-2.0
//! The colour, depth and stencil buffers of a surface, the pixels that may be drawn, and
//! `glClear` (§4.1.2, §4.2.3).

use alloc::vec;
use alloc::vec::Vec;

use crate::consts::{clear_bit, error};
use crate::limits::DEPTH_BITS;
use crate::output::{store, to_fixed};
use crate::raster::Bounds;
use crate::state::Context;

/// The largest depth a pixel can hold; it stands for 1.
pub const DEPTH_MAX: u32 = (1 << DEPTH_BITS) - 1;

/// What the buffers hold for one pixel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pixel {
    /// Red, green and blue in 5:6:5, red in the upper bits.
    pub color: u16,
    pub depth: u16,
    /// Only the bits of [`crate::limits::STENCIL_MASK`].
    pub stencil: u8,
}

/// The three buffers. Row 0 is the lowest one of the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Framebuffer {
    width: u32,
    height: u32,
    pixels: Vec<Pixel>,
}

impl Framebuffer {
    /// Buffers full of zeros (crate header, rule 29).
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        let [columns, rows] = [width, height].map(|n| usize::try_from(n).unwrap_or(0));
        Self {
            width,
            height,
            pixels: vec![Pixel::default(); columns.saturating_mul(rows)],
        }
    }

    /// Width and height in pixels.
    #[must_use]
    pub fn size(&self) -> [u32; 2] {
        [self.width, self.height]
    }

    /// All pixels, row by row from the lowest one.
    #[must_use]
    pub fn pixels(&self) -> &[Pixel] {
        &self.pixels
    }

    /// The pixel at a place of the window, if the surface has it.
    pub fn pixel_mut(&mut self, x: i32, y: i32) -> Option<&mut Pixel> {
        let [x, y] = [u32::try_from(x).ok()?, u32::try_from(y).ok()?];
        if x >= self.width {
            return None;
        }
        let [x, y, width] = [x, y, self.width].map(|n| usize::try_from(n).ok());
        self.pixels.get_mut(y?.checked_mul(width?)? + x?)
    }
}

impl Context {
    /// The pixels that may be drawn: those of the surface that pass the scissor test.
    #[must_use]
    pub fn bounds(&self, framebuffer: &Framebuffer) -> Bounds {
        let [width, height] = framebuffer
            .size()
            .map(|size| i32::try_from(size).unwrap_or(i32::MAX));
        if !self.fragment.scissor_enabled {
            return Bounds {
                x: 0..width,
                y: 0..height,
            };
        }
        let [left, bottom, columns, rows] = self.fragment.scissor;
        let cut = |start: i32, length: i32, size: i32| {
            start.clamp(0, size)..start.saturating_add(length).clamp(0, size)
        };
        Bounds {
            x: cut(left, columns, width),
            y: cut(bottom, rows, height),
        }
    }

    /// `glClear`. The scissor, dithering and the write masks apply.
    pub fn clear(&mut self, framebuffer: &mut Framebuffer, buffers: u32) {
        const ALL: u32 = clear_bit::COLOR | clear_bit::DEPTH | clear_bit::STENCIL;
        if buffers & !ALL != 0 {
            return self.record_error(error::INVALID_VALUE);
        }
        let state = &self.fragment;
        let [red, green, blue, _] = state.clear_color.map(|c| to_fixed(c, 255));
        let depth = store(to_fixed(state.clear_depth, DEPTH_MAX));
        let stencil = u32::try_from(state.clear_stencil).unwrap_or(0);
        let Bounds { x, y } = self.bounds(framebuffer);
        for y in y {
            for x in x.clone() {
                let Some(pixel) = framebuffer.pixel_mut(x, y) else {
                    continue;
                };
                if buffers & clear_bit::COLOR != 0 {
                    let color = state.narrow([red, green, blue], x, y);
                    pixel.color = state.masked_color(pixel.color, color);
                }
                if buffers & clear_bit::DEPTH != 0 && state.depth_mask {
                    pixel.depth = depth;
                }
                if buffers & clear_bit::STENCIL != 0 {
                    pixel.stencil = state.masked_stencil(pixel.stencil, stencil);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
