// SPDX-License-Identifier: MPL-2.0
//! Rows against a model that handles one pixel at a time.

use super::{Canvas, DITHER, FRACTION, LANES, Sample, Slope, mix};
use crate::cache::Cache;
use crate::gpu::{Environment, Generation};
use crate::setup::{Blend, Depth, Paint, Texture};
use crate::vram::{MASK, VideoMemory, WIDTH, index, write};
use top_state::MemId;

/// One pixel: fetch, test for transparency, colour, mix, write.
fn plot<const ROWS: usize>(canvas: &mut Canvas<'_, ROWS>, x: i32, y: i32, Sample(parts): Sample) {
    let at = index::<ROWS>(x as u32, y as u32);
    let [red, green, blue, u, v] = parts.map(|part| (part >> FRACTION) as u8);
    let dither = if canvas.paint.dither {
        DITHER[(y & 3) as usize][(x & 3) as usize]
    } else {
        0
    };
    let cut = |part: i32| ((part + dither).clamp(0, 0xff) >> 3) as u16;
    let mut value = 0;
    let mut mixes = true;
    let colours = [red, green, blue].map(i32::from);
    if let Some(texture) = &canvas.paint.texture {
        let Some(cache) = &mut canvas.cache else {
            return;
        };
        let [keep, set] = canvas.window;
        let place = [(u & keep[0]) | set[0], (v & keep[1]) | set[1]];
        let mut fetched = [0];
        canvas.work += cache.read(canvas.memory, texture, &mut fetched, || {
            place.map(|part| [u16::from(part); LANES])
        });
        let [texel] = fetched;
        if texel == 0 {
            return;
        }
        mixes = texel & MASK != 0;
        value = texel;
        if texture.modulated {
            value &= MASK;
            for (part, colour) in colours.into_iter().enumerate() {
                let texel = i32::from(texel >> (5 * part) & 0x1f);
                let product = match canvas.generation {
                    Generation::Early => (colour >> 3) * texel / 2,
                    Generation::Later => colour * texel / 16,
                };
                value |= cut(product) << (5 * part);
            }
        }
    } else {
        for (part, colour) in colours.into_iter().enumerate() {
            value |= cut(colour) << (5 * part);
        }
    }
    if let Some(blend) = canvas.paint.blend.filter(|_| mixes) {
        value = (value & MASK) | mix(blend, canvas.memory.get(at), value);
    }
    write(canvas.memory, at, value, canvas.rule);
}

/// A linear congruential generator; its high half is the output.
struct Numbers(u64);

impl Numbers {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(0x5851_f42d_4c95_7f2d)
            .wrapping_add(0x1405_7b7e_f767_814f);
        (self.0 >> 32) as u32
    }

    fn below(&mut self, limit: u32) -> u32 {
        self.next() % limit
    }

    fn flag(&mut self) -> bool {
        self.below(2) == 0
    }

    fn texture(&mut self, rows: u32) -> Texture {
        Texture {
            depth: [Depth::Four, Depth::Eight, Depth::Direct][self.below(3) as usize],
            page: (self.below(16) * 64, self.below(rows / 256) * 256),
            palette: (self.below(64) * 16, self.below(rows)),
            modulated: self.flag(),
        }
    }

    fn paint(&mut self, rows: u32) -> Paint {
        let blends = [
            None,
            Some(Blend::Average),
            Some(Blend::Add),
            Some(Blend::Subtract),
            Some(Blend::AddQuarter),
        ];
        Paint {
            texture: (self.below(4) != 0).then(|| self.texture(rows)),
            blend: blends[self.below(5) as usize],
            dither: self.flag(),
        }
    }

    /// Gradients: none, small ones, or any at all.
    fn slope(&mut self) -> [i32; 5] {
        match self.below(3) {
            0 => [0; 5],
            1 => [(); 5].map(|()| self.next() as i32 >> 18),
            _ => [(); 5].map(|()| self.next() as i32),
        }
    }
}

const ID: MemId = MemId {
    path: [2, 0, 0, 0],
    key: 1,
};

#[test]
fn a_row_equals_its_pixels_one_at_a_time() {
    compare([(); 2].map(|()| VideoMemory::new(ID)));
}

#[test]
fn the_same_in_a_memory_of_1024_lines() {
    compare([(); 2].map(|()| VideoMemory::tall(ID)));
}

fn compare<const ROWS: usize>(mut memories: [VideoMemory<ROWS>; 2]) {
    let lines = ROWS as u32;
    let mut numbers = Numbers(5326);
    for at in 0..WIDTH * ROWS {
        // Zero is transparent, so it has to be common.
        let value = if numbers.below(4) == 0 {
            0
        } else {
            numbers.next() as u16
        };
        for memory in &mut memories {
            memory.set(at, value);
        }
    }
    let mut caches = [Cache::COLD; 2];
    for case in 0..3000 {
        let paint = numbers.paint(lines);
        let environment = Environment {
            draw_mode: 0,
            texture_window: if numbers.flag() { numbers.next() } else { 0 },
            area_first: 0,
            area_last: 1023 | ((lines - 1) << 10),
            offset: 0,
            mask: numbers.below(4),
        };
        let generation = if numbers.flag() {
            Generation::Early
        } else {
            Generation::Later
        };
        let start = numbers.below(1024) as i32;
        let limit = if numbers.flag() { 8 } else { 400 };
        let columns = start..(start + numbers.below(limit) as i32).min(1024);
        let y = numbers.below(lines) as i32;
        let sample = Sample([(); 5].map(|()| numbers.next() as i32));
        let slope = numbers.slope();

        let [rows, pixels] = &mut memories;
        let [row_cache, pixel_cache] = &mut caches;
        let mut row = Canvas::new(rows, &environment, generation, paint, None, row_cache);
        row.row(&columns, y, sample, &Slope::new(slope));
        let mut pixel = Canvas::new(pixels, &environment, generation, paint, None, pixel_cache);
        let mut moving = sample;
        for x in columns.clone() {
            plot(&mut pixel, x, y, moving);
            moving.advance(&slope, 1);
        }
        assert_eq!(row.work, pixel.work, "time of case {case}: {paint:?}");
        assert!(caches[0] == caches[1], "cache of case {case}: {paint:?}");
        assert!(
            memories[0].block().bytes() == memories[1].block().bytes(),
            "case {case}: {paint:?}, {columns:?} of line {y}"
        );
        if case % 8 == 0 {
            caches.iter_mut().for_each(Cache::flush_lines);
        }
    }
}
