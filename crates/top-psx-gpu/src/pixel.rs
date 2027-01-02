// SPDX-License-Identifier: MPL-2.0
//! What happens to the pixels of a line: texture, colour, dither, mixing and
//! the write (crate header, notes 18 to 21).

use crate::cache::Cache;
use crate::gpu::{Environment, Generation};
use crate::setup::{Blend, Paint, Vertex};
use crate::vram::{MASK, MaskRule, VideoMemory, WIDTH, index};
use core::{array::from_fn, ops::Range};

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

/// Pixels that go through each step together. Every step is a plain loop over
/// one of these groups, which a compiler can turn into vector instructions.
pub(crate) const LANES: usize = 8;
/// A 16-bit value for each pixel of a group.
pub(crate) type Lanes = [u16; LANES];

/// Groups that [`Canvas::row`] handles at a time.
const GROUPS: usize = 8;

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

    /// The first group of some of the parts.
    fn groups<const N: usize>(&self, slope: &Slope, first: usize) -> Groups<N> {
        Groups {
            first: from_fn(|n| self.0[first + n]),
            offsets: from_fn(|n| slope.offsets[first + n]),
            stride: from_fn(|n| slope.step[first + n].wrapping_mul(LANES as i32)),
        }
    }
}

/// The change of a sample from one pixel to the next.
pub(crate) struct Slope {
    step: [i32; 5],
    /// The change from the first pixel of a group to each of them.
    offsets: [[i32; LANES]; 5],
}

impl Slope {
    pub(crate) fn new(step: [i32; 5]) -> Self {
        let offsets = step.map(|step| from_fn(|i| step.wrapping_mul(i as i32)));
        Self { step, offsets }
    }
}

/// `N` parts of the samples along a row, a group at a time.
struct Groups<const N: usize> {
    first: [i32; N],
    offsets: [[i32; LANES]; N],
    stride: [i32; N],
}

impl<const N: usize> Groups<N> {
    /// The eight bits that count of each part in the next group.
    #[inline]
    fn next(&mut self) -> [Lanes; N] {
        from_fn(|part| {
            let first = self.first[part];
            self.first[part] = first.wrapping_add(self.stride[part]);
            let offsets = &self.offsets[part];
            from_fn(|i| (first.wrapping_add(offsets[i]) >> FRACTION & 0xff) as u16)
        })
    }
}

/// Video memory under the settings of one primitive.
pub(crate) struct Canvas<'a, const ROWS: usize> {
    memory: &'a mut VideoMemory<ROWS>,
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

impl<'a, const ROWS: usize> Canvas<'a, ROWS> {
    pub(crate) fn new(
        memory: &'a mut VideoMemory<ROWS>,
        environment: &Environment,
        generation: Generation,
        paint: Paint,
        skip: Option<u32>,
        cache: &'a mut Cache,
    ) -> Self {
        let (left, top) = environment.first_corner();
        let (right, bottom) = environment.last_corner();
        let (cache, work) = match &paint.texture {
            Some(texture) if texture.mapped::<ROWS>() => {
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
    pub(crate) fn row(&mut self, columns: &Range<i32>, y: i32, mut sample: Sample, slope: &Slope) {
        let mut left = columns.len();
        let mut at = index::<ROWS>(columns.start as u32, y as u32);
        let part = match (&self.paint.texture, &self.cache) {
            // An unwired bank does not even supply a palette index.
            (Some(_), None) => return,
            // A miss reads what the pixels before it have left.
            (Some(texture), _) if texture.overlaps::<ROWS>(at, left) => 1,
            _ => GROUPS * LANES,
        };
        let mut texels = [[0; LANES]; GROUPS];
        while left > 0 {
            let count = left.min(part);
            self.part(at, count, &mut texels, &sample, slope);
            sample.advance(&slope.step, count as i32);
            at += count;
            left -= count;
        }
    }

    /// Draws `count` pixels. A texel of zero is not drawn, and one with bit 15
    /// set mixes. Without a texture all do. The groups have room for the texels
    /// of these pixels; what the places after the last pixel hold has no effect.
    fn part(
        &mut self,
        at: usize,
        count: usize,
        groups: &mut [Lanes; GROUPS],
        sample: &Sample,
        slope: &Slope,
    ) {
        let texels = &mut groups.as_flattened_mut()[..count];
        if let (Some(texture), Some(cache)) = (&self.paint.texture, &mut self.cache) {
            let [keep, set] = self.window;
            let mut places = sample.groups::<2>(slope, 3);
            self.work += cache.read(self.memory, texture, texels, || {
                let [u, v] = places.next();
                [
                    from_fn(|i| (u[i] & u16::from(keep[0])) | u16::from(set[0])),
                    from_fn(|i| (v[i] & u16::from(keep[1])) | u16::from(set[1])),
                ]
            });
        } else {
            texels.fill(MASK);
        }
        if self.rule.check {
            let line = self.memory.part(at, count);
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

        let dither = if self.paint.dither {
            let pattern = DITHER[at / WIDTH % 4];
            from_fn(|i| pattern[(at + i) % 4] as i16)
        } else {
            [0; LANES]
        };
        let mut values = *groups;
        let used = &mut values[..count.div_ceil(LANES)];
        let mut colours = sample.groups::<3>(slope, 0);
        match &self.paint.texture {
            Some(texture) if !texture.modulated => {}
            Some(_) => {
                for value in used {
                    *value = modulate(self.generation, value, &colours.next(), &dither);
                }
            }
            None if slope.step[..3] == [0; 3] && !self.paint.dither => {
                used.fill(pack(&colours.next(), &dither));
            }
            None => {
                for value in used {
                    *value = pack(&colours.next(), &dither);
                }
            }
        }
        self.write(at, count, groups, &values);
    }

    /// Writes the pixels whose texel is not zero, with their new values.
    fn write(
        &mut self,
        at: usize,
        count: usize,
        texels: &[Lanes; GROUPS],
        values: &[Lanes; GROUPS],
    ) {
        const BYTES: usize = 2 * LANES;
        let set = if self.rule.set { MASK } else { 0 };
        let blend = self.paint.blend;
        self.memory.edit(at, count, |line| {
            let groups = texels.iter().zip(values);
            for (pixels, (texels, values)) in line.chunks_mut(BYTES).zip(groups) {
                if pixels.len() == BYTES {
                    merge(pixels, texels, values, blend, set);
                } else {
                    let mut last = [0; BYTES];
                    last[..pixels.len()].copy_from_slice(pixels);
                    merge(&mut last, texels, values, blend, set);
                    pixels.copy_from_slice(&last[..pixels.len()]);
                }
            }
        });
    }
}

/// Puts the new values of one group into its pixels, unless the texel is zero.
/// Bit 15 of a texel makes it mix.
#[inline]
fn merge(pixels: &mut [u8], texels: &Lanes, values: &Lanes, blend: Option<Blend>, set: u16) {
    let mut old = [0; LANES];
    for (old, pair) in old.iter_mut().zip(pixels.chunks_exact(2)) {
        *old = u16::from_le_bytes([pair[0], pair[1]]);
    }
    let mut new = *values;
    if let Some(blend) = blend {
        let mixed = mix_group(blend, &old, values);
        for i in 0..LANES {
            if texels[i] & MASK != 0 {
                new[i] = (values[i] & MASK) | mixed[i];
            }
        }
    }
    for i in 0..LANES {
        new[i] = if texels[i] == 0 { old[i] } else { new[i] | set };
    }
    for (pair, new) in pixels.chunks_exact_mut(2).zip(new) {
        pair.copy_from_slice(&new.to_le_bytes());
    }
}

/// Multiplies texels by colours (note 19).
#[inline]
fn modulate(
    generation: Generation,
    texels: &Lanes,
    colours: &[Lanes; 3],
    dither: &[i16; LANES],
) -> Lanes {
    let products = from_fn(|part| {
        let colour = &colours[part];
        let texel: Lanes = from_fn(|i| texels[i] >> (5 * part) & 0x1f);
        match generation {
            Generation::Early => from_fn(|i| (colour[i] >> 3) * texel[i] / 2),
            Generation::Later => from_fn(|i| colour[i] * texel[i] / 16),
        }
    });
    let packed = pack(&products, dither);
    from_fn(|i| (texels[i] & MASK) | packed[i])
}

/// Adds the dither to 8-bit colour parts and cuts them to five bits. A part
/// may be up to nine bits long before.
#[inline]
fn pack(parts: &[Lanes; 3], dither: &[i16; LANES]) -> Lanes {
    let [red, green, blue] = from_fn(|part| -> Lanes {
        let part = &parts[part];
        from_fn(|i| (part[i] as i16 + dither[i]).clamp(0, 0xff) as u16 >> 3)
    });
    from_fn(|i| red[i] | green[i] << 5 | blue[i] << 10)
}

/// Mixes the pixels of a group. Each way to mix has a loop of its own.
#[inline]
fn mix_group(blend: Blend, old: &Lanes, new: &Lanes) -> Lanes {
    match blend {
        Blend::Average => from_fn(|i| mix(Blend::Average, old[i], new[i])),
        Blend::Add => from_fn(|i| mix(Blend::Add, old[i], new[i])),
        Blend::Subtract => from_fn(|i| mix(Blend::Subtract, old[i], new[i])),
        Blend::AddQuarter => from_fn(|i| mix(Blend::AddQuarter, old[i], new[i])),
    }
}

/// Mixes the colours of two pixels (note 20). Bit 15 of the result is zero.
#[inline]
fn mix(blend: Blend, old: u16, new: u16) -> u16 {
    let part = |shift: u32| {
        let (old, new) = (old >> shift & 0x1f, new >> shift & 0x1f);
        let mixed = match blend {
            Blend::Average => old.midpoint(new),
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
