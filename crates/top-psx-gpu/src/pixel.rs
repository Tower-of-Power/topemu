// SPDX-License-Identifier: MPL-2.0
//! What happens to the pixels of a line: texture, colour, dither, mixing and
//! the write (crate header, notes 18 to 21).

use crate::cache::Cache;
use crate::gpu::{Environment, Generation};
use crate::setup::{Blend, Paint, Vertex};
use crate::vram::{MASK, MaskRule, VideoMemory, WIDTH, index};
use core::ops::Range;

/// The dither pattern, by line and column modulo 4.
const DITHER: [[i32; 4]; 4] = [
    [-4, 0, -3, 1],
    [2, -2, 3, -1],
    [-3, 1, -4, 0],
    [3, -1, 2, -2],
];

/// Fraction bits of an interpolated value.
pub(crate) const FRACTION: u32 = 12;
/// One half in that format.
const HALF: i32 = 1 << (FRACTION - 1);

/// Pixels that [`Canvas::row`] handles at a time.
const PART: usize = 64;

/// Red, green, blue, u and v at one pixel, as fixed-point numbers of which
/// the eight integer bits count.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sample([i32; 5]);

impl Sample {
    pub(crate) fn of(vertex: &Vertex) -> Self {
        Self(vertex.parts().map(|part| (part << FRACTION) + HALF))
    }

    /// Moves by a number of steps. Overflow only touches bits above the
    /// eight that count.
    pub(crate) fn advance(&mut self, slope: &[i32; 5], steps: i32) {
        for (value, slope) in self.0.iter_mut().zip(slope) {
            *value = value.wrapping_add(slope.wrapping_mul(steps));
        }
    }

    /// The colour a number of steps away.
    fn colour(&self, slope: &[i32; 5], steps: i32) -> [i32; 3] {
        let part = |part: usize| {
            self.0[part].wrapping_add(slope[part].wrapping_mul(steps)) >> FRACTION & 0xff
        };
        [part(0), part(1), part(2)]
    }
}

/// Video memory under the settings of one primitive.
pub(crate) struct Canvas<'a> {
    memory: &'a mut VideoMemory,
    /// The texture window: the bits of u and v that stay, and those it sets.
    window: [[u8; 2]; 2],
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
        environment: &Environment,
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
            window: [environment.window(0xff, 0xff), environment.window(0, 0)].map(|(u, v)| [u, v]),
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

    /// Draws pixels of one line, all inside the drawing area. `sample` is
    /// the first of them and `slope` the change to the next.
    pub(crate) fn row(
        &mut self,
        columns: &Range<i32>,
        y: i32,
        mut sample: Sample,
        slope: &[i32; 5],
    ) {
        let mut left = columns.len();
        let mut at = index(columns.start as u32, y as u32);
        let part = match (&self.paint.texture, &self.cache) {
            // An unwired bank does not even supply a palette index.
            (Some(_), None) => return,
            // A miss reads what the pixels before it have left.
            (Some(texture), _) if texture.overlaps(at, left) => 1,
            _ => PART,
        };
        let mut texels = [0; PART];
        while left > 0 {
            let count = left.min(part);
            self.part(at, &mut texels[..count], sample, slope);
            sample.advance(slope, count as i32);
            at += count;
            left -= count;
        }
    }

    /// Draws as many pixels as `texels` has room for. A texel of zero is not
    /// drawn, and one with bit 15 set mixes. Without a texture all do.
    fn part(&mut self, at: usize, texels: &mut [u16], sample: Sample, slope: &[i32; 5]) {
        if let (Some(texture), Some(cache)) = (&self.paint.texture, &mut self.cache) {
            let [keep, set] = self.window;
            let ([.., mut u, mut v], [.., across, down]) = (sample.0, *slope);
            self.work += cache.read(self.memory, texture, texels, || {
                let texel = [(u >> FRACTION) as u8, (v >> FRACTION) as u8];
                u = u.wrapping_add(across);
                v = v.wrapping_add(down);
                [(texel[0] & keep[0]) | set[0], (texel[1] & keep[1]) | set[1]]
            });
        } else {
            texels.fill(MASK);
        }
        if self.rule.check {
            let line = self.memory.part(at, texels.len());
            for (texel, old) in texels.iter_mut().zip(line) {
                if old & MASK != 0 {
                    *texel = 0;
                }
            }
        }
        // Memory that no pixel reaches must not count as written.
        if texels.iter().all(|&texel| texel == 0) {
            return;
        }
        let pattern = if self.paint.dither {
            DITHER[at / WIDTH % 4]
        } else {
            [0; 4]
        };
        let dither = |i: usize| pattern[(at + i) % 4];
        match &self.paint.texture {
            Some(texture) if !texture.modulated => self.write(at, texels, |texel, _| texel),
            Some(_) => {
                let generation = self.generation;
                self.write(at, texels, |texel, i| {
                    modulate(generation, texel, sample.colour(slope, i as i32), dither(i))
                });
            }
            None if slope[..3] == [0; 3] && !self.paint.dither => {
                let value = pack(sample.colour(slope, 0), 0);
                self.write(at, texels, |_, _| value);
            }
            None => self.write(at, texels, |_, i| {
                pack(sample.colour(slope, i as i32), dither(i))
            }),
        }
    }

    /// Writes the pixels whose texel is not zero. `value` gives the new
    /// pixel for a texel and its position.
    fn write(&mut self, at: usize, texels: &[u16], value: impl Fn(u16, usize) -> u16) {
        let set = if self.rule.set { MASK } else { 0 };
        let blend = self.paint.blend;
        self.memory.edit(at, texels.len(), |line| {
            for (i, (pixel, &texel)) in line.chunks_exact_mut(2).zip(texels).enumerate() {
                if texel == 0 {
                    continue;
                }
                let mut new = value(texel, i);
                if let Some(blend) = blend
                    && texel & MASK != 0
                {
                    let old = u16::from_le_bytes([pixel[0], pixel[1]]);
                    new = (new & MASK) | mix(blend, old, new);
                }
                pixel.copy_from_slice(&(new | set).to_le_bytes());
            }
        });
    }
}

/// Multiplies a texel by a colour (note 19).
fn modulate(generation: Generation, texel: u16, colour: [i32; 3], dither: i32) -> u16 {
    let product = |part: usize| {
        let texel = i32::from(texel >> (5 * part) & 0x1f);
        match generation {
            Generation::Early => (colour[part] >> 3) * texel / 2,
            Generation::Later => colour[part] * texel / 16,
        }
    };
    (texel & MASK) | pack([product(0), product(1), product(2)], dither)
}

/// Adds the dither to 8-bit colour parts and cuts them to five bits.
fn pack([red, green, blue]: [i32; 3], dither: i32) -> u16 {
    let cut = |part: i32| ((part + dither).clamp(0, 0xff) >> 3) as u16;
    cut(red) | cut(green) << 5 | cut(blue) << 10
}

/// Mixes the colours of two pixels (note 20). Bit 15 of the result is zero.
fn mix(blend: Blend, old: u16, new: u16) -> u16 {
    let part = |shift: u32| {
        let (old, new) = (old >> shift & 0x1f, new >> shift & 0x1f);
        let mixed = match blend {
            Blend::Average => u16::midpoint(old, new),
            Blend::Add => (old + new).min(0x1f),
            Blend::Subtract => old.saturating_sub(new),
            Blend::AddQuarter => (old + new / 4).min(0x1f),
        };
        mixed << shift
    };
    part(0) | part(5) | part(10)
}

#[cfg(test)]
mod tests;
