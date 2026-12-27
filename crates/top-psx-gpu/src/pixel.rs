// SPDX-License-Identifier: MPL-2.0
//! What happens to one pixel: texture, colour, dither, mixing and the write
//! (crate header, notes 18 to 21).

use crate::cache::Cache;
use crate::gpu::{Environment, Generation};
use crate::setup::{Blend, Paint};
use crate::vram::{MASK, MaskRule, VideoMemory, index, write};
use core::ops::Range;

/// The dither pattern, by line and column modulo 4.
const DITHER: [[i32; 4]; 4] = [
    [-4, 0, -3, 1],
    [2, -2, 3, -1],
    [-3, 1, -4, 0],
    [3, -1, 2, -2],
];

/// Video memory under the settings of one primitive.
pub(crate) struct Canvas<'a> {
    memory: &'a mut VideoMemory,
    environment: &'a Environment,
    generation: Generation,
    paint: Paint,
    rule: MaskRule,
    first: (i32, i32),
    last: (i32, i32),
    skip: Option<u32>,
    cache: Option<&'a mut Cache>,
    /// Half clocks for spans and memory reads, excluding setup.
    pub(crate) work: u32,
}

impl<'a> Canvas<'a> {
    pub(crate) fn new(
        memory: &'a mut VideoMemory,
        environment: &'a Environment,
        generation: Generation,
        paint: Paint,
        skip: Option<u32>,
        cache: &'a mut Cache,
    ) -> Self {
        let (left, top) = environment.first_corner();
        let (right, bottom) = environment.last_corner();
        let (cache, work) = match &paint.texture {
            Some(texture) if texture.mapped() => {
                let work = cache.select(memory, texture);
                (Some(cache), work)
            }
            _ => (None, 0),
        };
        Self {
            memory,
            environment,
            generation,
            paint,
            rule: environment.mask_rule(),
            first: (left as i32, top as i32),
            last: (right as i32, bottom as i32),
            skip,
            cache,
            work,
        }
    }

    /// Whether a line is inside the drawing area.
    pub(crate) fn has_line(&self, y: i32) -> bool {
        self.first.1 <= y && y <= self.last.1 && self.skip != Some(y as u32 & 1)
    }

    /// The edge walk starts at the leftmost vertex and runs outwards.
    /// Count rows before entry into the vertical clip, never after exit.
    pub(crate) fn clipped_row(&mut self, y: i32, upwards: bool) {
        if (upwards && y > self.last.1) || (!upwards && y < self.first.1) {
            self.work += 2;
        }
    }

    /// Triangle spans pair from their first pixel. Rectangles read aligned
    /// pairs, so a two-pixel rectangle starting at an odd x touches two.
    pub(crate) fn span(&mut self, columns: &Range<i32>, rectangle: bool, shaded: bool) {
        let width = columns.len() as u32;
        if width == 0 {
            return;
        }
        self.work += width;
        if !rectangle && (shaded || self.paint.texture.is_some()) {
            self.work += width;
        } else if self.paint.blend.is_some() || self.rule.check {
            let leading = if rectangle {
                columns.start as u32 & 1
            } else {
                0
            };
            self.work += (width + leading).div_ceil(2);
        }
    }

    /// The columns of a span that are inside the drawing area.
    pub(crate) fn columns(&self, start: i32, end: i32) -> Range<i32> {
        start.max(self.first.0)..end.min(self.last.0 + 1)
    }

    /// Draws a pixel inside the drawing area.
    pub(crate) fn plot(&mut self, x: i32, y: i32, colour: [u8; 3], [u, v]: [u8; 2]) {
        let at = index(x as u32, y as u32);
        let dither = if self.paint.dither {
            DITHER[(y & 3) as usize][(x & 3) as usize]
        } else {
            0
        };
        let (mut value, mixes) = match &self.paint.texture {
            None => (pack(colour.map(|part| cut(i32::from(part) + dither))), true),
            Some(texture) => {
                // An unwired bank does not even supply a palette index.
                let Some(cache) = &mut self.cache else {
                    return;
                };
                let (u, v) = self.environment.window(u, v);
                let (texel, cost) = cache.sample(self.memory, texture, u, v);
                self.work += cost;
                if texel == 0 {
                    return;
                }
                let value = if texture.modulated {
                    self.modulate(texel, colour, dither)
                } else {
                    texel
                };
                (value, texel & MASK != 0)
            }
        };
        if let Some(blend) = self.paint.blend.filter(|_| mixes) {
            value = (value & MASK) | mix(blend, self.memory.get(at), value);
        }
        write(self.memory, at, value, self.rule);
    }

    /// Multiplies a texel by a colour (note 19).
    fn modulate(&self, texel: u16, colour: [u8; 3], dither: i32) -> u16 {
        let mut parts = split(texel);
        for (part, colour) in parts.iter_mut().zip(colour) {
            let colour = i32::from(colour);
            let product = match self.generation {
                Generation::Early => (colour >> 3) * *part / 2,
                Generation::Later => colour * *part / 16,
            };
            *part = cut(product + dither);
        }
        (texel & MASK) | pack(parts)
    }
}

/// Cuts an 8-bit colour part, already dithered, to five bits.
fn cut(part: i32) -> i32 {
    part.clamp(0, 0xff) >> 3
}

fn split(pixel: u16) -> [i32; 3] {
    [0, 5, 10].map(|shift| i32::from(pixel >> shift & 0x1f))
}

const fn pack([r, g, b]: [i32; 3]) -> u16 {
    (r | g << 5 | b << 10) as u16
}

/// Mixes the colours of two pixels (note 20). Bit 15 of the result is zero.
fn mix(blend: Blend, old: u16, new: u16) -> u16 {
    let mut parts = split(old);
    for (old, new) in parts.iter_mut().zip(split(new)) {
        *old = match blend {
            Blend::Average => (*old + new) / 2,
            Blend::Add => (*old + new).min(0x1f),
            Blend::Subtract => (*old - new).max(0),
            Blend::AddQuarter => (*old + new / 4).min(0x1f),
        };
    }
    pack(parts)
}
