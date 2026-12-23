// SPDX-License-Identifier: MPL-2.0
//! ORFX kit 14. See the compositing and timing sections of the parent module header.

use alloc::{vec, vec::Vec};

const WIDTH: usize = 320;
const HEIGHT: usize = 224;
const PAYLOAD: usize = WIDTH * HEIGHT / 2;
const SPRITES: usize = 0x10_0000;
const ROAD: usize = SPRITES + 0x4_0000;
const GRAPHICS: usize = ROAD + 0x1_0000;
const DATA_BASE: usize = 0x80_0000;

pub(super) fn checksum(words: impl Iterator<Item = u16>) -> u32 {
    words.enumerate().fold(0_u32, |sum, (index, word)| {
        sum.wrapping_add(u32::from(word) << if index & 1 == 0 { 16 } else { 0 })
    })
}

pub(super) struct Scene {
    pub(super) memory: [Vec<u16>; 6],
    graphics: Vec<u8>,
}

impl Default for Scene {
    fn default() -> Self {
        let mut scene = Self {
            memory: [0x8000, 0x800, 0x400, 0x800, 0x1000, 8].map(|size| vec![0; size]),
            graphics: vec![0; GRAPHICS],
        };
        scene.memory[5][4] = 192;
        scene
    }
}

impl Scene {
    pub(super) fn clear(&mut self) {
        for bank in &mut self.memory {
            bank.fill(0);
        }
        self.memory[5][4] = 192;
    }

    pub(super) fn load(&mut self, ram: &[u8]) {
        if let Some(data) = ram.get(DATA_BASE..DATA_BASE + GRAPHICS) {
            self.graphics.copy_from_slice(data);
        }
    }

    pub(super) fn sum(&self, page: usize) -> u32 {
        if page & 16 != 0 {
            checksum(
                self.graphics
                    .chunks(2)
                    .map(|p| u16::from_be_bytes([p[0], p[1]])),
            )
        } else {
            checksum(self.memory[0][page * 2048..][..2048].iter().copied())
        }
    }
}

pub(super) struct Picture {
    pub(super) payload: Vec<u16>,
    pub(super) palette: [u16; 256],
    pub(super) table: [u16; 256],
    pub(super) slots: u16,
    pub(super) overflow: u16,
}

impl Default for Picture {
    fn default() -> Self {
        Self {
            payload: vec![0; PAYLOAD],
            palette: [0; 256],
            table: [0; 256],
            slots: 0,
            overflow: 0,
        }
    }
}

#[derive(Default)]
struct Cost {
    clocks: u64,
    sprite_words: u64,
    sprite_pixels: u64,
}

impl Cost {
    fn total(&self) -> u64 {
        self.clocks
            + 143_360
            + (10 * self.sprite_words).max(8 * self.sprite_words + self.sprite_pixels)
    }
}

impl Picture {
    fn index(&mut self, buckets: &mut [u8; 512], colour: u16, cost: &mut Cost) -> u8 {
        cost.clocks += 6;
        let mut bucket = ((usize::from(colour) * 40503) >> 16) & 511;
        while buckets[bucket] != 0 {
            let slot = buckets[bucket];
            if self.palette[usize::from(slot)] == colour {
                return slot;
            }
            cost.clocks += 2;
            bucket = (bucket + 1) & 511;
        }
        if self.slots == 253 {
            self.overflow += 1;
            return 253;
        }
        self.slots += 1;
        self.palette[usize::from(self.slots)] = colour;
        buckets[bucket] = self.slots.to_le_bytes()[0];
        buckets[bucket]
    }

    pub(super) fn draw(&mut self, scene: &Scene, rle: bool) -> u64 {
        self.palette.fill(0);
        self.table.fill(0);
        self.slots = 0;
        self.overflow = 0;
        let mut used = 0;
        let mut truncated = false;
        let mut encoded = Vec::new();
        if rle {
            encoded.reserve(PAYLOAD);
        }
        let mut cost = Cost::default();
        let mut buckets = [0; 512];
        let mut indices = vec![0u8; 8192];
        for y in 0..HEIGHT {
            let mut line = [0; WIDTH];
            if scene.memory[5][3] & 1 != 0 {
                scene.compose(y, &mut line, &mut cost);
            }
            let pixels = line.map(|pixel| {
                let key = usize::from(pixel);
                if indices[key] == 0 {
                    let mut colour = scene.memory[4][key & 4095] & 0x7fff;
                    if key & 4096 != 0 {
                        colour = (colour >> 1) & 0x3def;
                    }
                    if colour == 0 {
                        colour = 0x400;
                    }
                    indices[key] = self.index(&mut buckets, colour, &mut cost);
                }
                indices[key]
            });
            if rle {
                self.table[y] = u16::try_from(used).unwrap();
                let mut start = 0;
                while start < WIDTH && used < PAYLOAD {
                    let slot = pixels[start];
                    let extra = pixels[start + 1..]
                        .iter()
                        .take(255)
                        .take_while(|&&p| p == slot)
                        .count();
                    encoded.push(u16::from_be_bytes([u8::try_from(extra).unwrap(), slot]));
                    used += 1;
                    start += extra + 1;
                }
                truncated |= start < WIDTH;
            }
            for (dst, pair) in self.payload[y * (WIDTH / 2)..]
                .iter_mut()
                .zip(pixels.chunks(2))
            {
                *dst = u16::from_be_bytes([pair[0], pair[1]]);
            }
        }
        if rle {
            self.payload[..used].copy_from_slice(&encoded);
        } else {
            used = PAYLOAD;
        }
        self.table[224] = u16::try_from(used).unwrap();
        self.table[225] = 4 | u16::from(rle) | (u16::from(truncated) << 1);
        let [a, b, c, d] = checksum(self.payload[..used].iter().copied()).to_be_bytes();
        self.table[226] = u16::from_be_bytes([a, b]);
        self.table[227] = u16::from_be_bytes([c, d]);
        cost.total()
    }
}

impl Scene {
    fn compose(&self, y: usize, line: &mut [u16; WIDTH], cost: &mut Cost) {
        let roads = [self.road(y, 0), self.road(y, 1)];
        let mode = self.memory[5][0] & 3;
        let order: &[usize] = match mode {
            0 => &[0],
            1 => &[0, 1],
            2 => &[1, 0],
            _ => &[1],
        };
        if let Some(bg) = order.iter().map(|&j| roads[j]).find(|r| r.solid()) {
            line.fill(0x780 + (bg.descriptor & 127));
        }
        self.layer(1, y, line, cost);
        self.layer(0, y, line, cost);
        if self.memory[5][3] & 2 != 0 && order.iter().any(|&j| !roads[j].solid()) {
            cost.clocks += if order.len() == 1 { 200 } else { 400 };
            for (x, pixel) in line.iter_mut().enumerate() {
                let pens = roads.map(|r| r.pen(x));
                let winner = road_lane(mode, pens);
                *pixel = roads[winner].colour(pens[winner]);
            }
        }
        self.sprites(y, line, cost);
        let text = &self.memory[1];
        cost.clocks += 80;
        for (col, out) in line.chunks_mut(8).enumerate() {
            let entry = text[(y / 8) * 64 + col + 24];
            if entry & 0x8000 != 0 {
                let code = usize::from(self.memory[5][1] & 1) * 4096 + usize::from(entry & 511);
                let palette = ((entry >> 9) & 7) * 8;
                self.tile(out, code, y, 0, palette, cost);
            }
        }
    }

    fn layer(&self, layer: usize, y: usize, line: &mut [u16; WIDTH], cost: &mut Cost) {
        let text = &self.memory[1];
        let registers = &self.memory[5];
        let scroll = |base: usize, replacement: usize| {
            let entry = text[base + layer];
            usize::from(if entry & 0x8000 == 0 {
                entry
            } else {
                text[replacement + 32 * layer]
            })
        };
        let row = (scroll(0x748, 0x78b) + y) & 511;
        let left = (usize::from(registers[4]) + 0x1_0000 - scroll(0x74c, 0x7c0)) & 1023;
        let mut x = 0;
        cost.clocks += 82;
        while x < WIDTH {
            let col = (left + x) & 1023;
            let quadrant = (row / 256) * 2 + col / 512;
            let page = usize::from(text[0x740 + layer] >> (quadrant * 4)) & 15;
            let entry = self.memory[0][page * 2048 + ((row / 8) & 31) * 64 + ((col / 8) & 63)];
            if entry & 0x8000 == 0 {
                let bank = registers[1 + usize::from((entry >> 12) & 1)] & 1;
                let code = usize::from((bank << 12) | (entry & 4095));
                self.tile(
                    &mut line[x..],
                    code,
                    row,
                    col & 7,
                    ((entry >> 6) & 127) * 8,
                    cost,
                );
            }
            x += 8 - (col & 7);
        }
    }

    fn tile(
        &self,
        out: &mut [u16],
        code: usize,
        row: usize,
        skip: usize,
        palette: u16,
        cost: &mut Cost,
    ) {
        if code == 0 {
            return;
        }
        cost.clocks += 4;
        let start = SPRITES + code * 32 + (row & 7) * 4;
        for (dest, col) in out.iter_mut().zip(skip..8) {
            let byte = self.graphics[start + col / 2];
            let pen = if col & 1 == 0 { byte >> 4 } else { byte & 15 };
            if pen != 0 {
                *dest = palette + u16::from(pen);
            }
        }
    }

    fn road(&self, y: usize, lane: usize) -> Road<'_> {
        let words = &self.memory[3];
        let descriptor = words[256 * lane + y];
        let i = if self.memory[5][0] & 4 == 0 {
            usize::from(descriptor & 511)
        } else {
            256 * lane + y
        };
        let row = 256 * lane + usize::from((descriptor >> 1) & 255);
        Road {
            lane,
            descriptor,
            palette: words[0x600 + i],
            origin: usize::from(words[0x200 + lane * 512 + i]),
            pixels: &self.graphics[ROAD + 128 * row..][..128],
        }
    }
}

#[derive(Clone, Copy)]
struct Road<'a> {
    lane: usize,
    descriptor: u16,
    palette: u16,
    origin: usize,
    pixels: &'a [u8],
}

impl Road<'_> {
    fn solid(self) -> bool {
        self.descriptor & 0x800 != 0
    }

    fn pen(self, x: usize) -> u8 {
        let h = (self.origin + x + 0x1000 - 0x5f8) & 4095;
        if self.solid() || h >= 512 {
            return 3;
        }
        let pen = (self.pixels[h / 4] >> (6 - (h & 3) * 2)) & 3;
        if pen == 3 && (0xf8..=0xff).contains(&h) {
            7
        } else {
            pen
        }
    }

    fn colour(self, pen: u8) -> u16 {
        let lane = u16::try_from(self.lane).unwrap();
        if pen == 3 && self.descriptor & 0x200 == 0 {
            return 0x420 + lane * 16 + ((self.palette >> 8) & 15);
        }
        let n = if pen == 3 { 0 } else { u16::from(pen & 3) };
        let bit = self.palette >> (4 * lane + n) & 1;
        0x400 + 8 * lane + 2 * n + bit
    }
}

fn road_lane(mode: u16, pens: [u8; 2]) -> usize {
    let second = match mode {
        0 => false,
        1 => matches!(pens, [0, 7] | [1 | 2, 0 | 7] | [3, 0..=2 | 7]),
        2 => matches!(pens, [7, 7] | [0..=2, 0 | 7] | [3, _]),
        _ => true,
    };
    usize::from(second)
}

impl Scene {
    fn sprites(&self, y: usize, line: &mut [u16; WIDTH], cost: &mut Cost) {
        for entry in self.memory[2].chunks(8) {
            cost.clocks += 1;
            if entry[0] & 0x8000 != 0 {
                break;
            }
            if entry[0] & 0x5000 != 0 || entry[3] & 0x3000 != 0x3000 {
                continue;
            }
            let start = usize::from(entry[0] & 511);
            let delta = if entry[4] & 0x8000 == 0 {
                start.checked_sub(y + 256)
            } else {
                (y + 256).checked_sub(start)
            };
            if let Some(distance) = delta.filter(|&d| d <= usize::from(entry[5] >> 8)) {
                cost.clocks += 8;
                self.sprite_line(entry, distance, line, cost);
            }
        }
    }

    fn sprite_line(
        &self,
        entry: &[u16],
        distance: usize,
        line: &mut [u16; WIDTH],
        cost: &mut Cost,
    ) {
        let bank = usize::from(entry[0] >> 9 & 3) * 0x4_0000;
        let pitch = usize::from((entry[2] >> 9) | ((entry[4] & 0x1000) >> 5));
        let row = distance * usize::from((entry[3] & 2047).max(64)) / 512;
        let mut word = (usize::from(entry[1]) + row * pitch) & 0xffff;
        let forward = entry[4] & 0x4000 != 0;
        let right = entry[4] & 0x2000 != 0;
        let mut x = i32::from(entry[6]) - 190;
        if !right && entry[6] < 128 {
            x += 512;
        }
        let mut phase = 0;
        let zoom = (entry[4] & 2047).max(64);
        let base = 0x800 + (entry[5] & 127) * 16;
        while if right { x < 320 } else { x >= 0 } {
            cost.sprite_words += 1;
            let source = &self.graphics[bank + word * 4..][..4];
            let mut last = false;
            for step in 0..8 {
                let col = if forward { step } else { 7 - step };
                let pair = source[col / 2];
                let pen = u16::from(if col & 1 == 0 { pair >> 4 } else { pair & 15 });
                if step == 6 {
                    last = pen == 15;
                }
                while phase < 512 {
                    if pen != 0 && pen != 15 && (0..320).contains(&x) {
                        let dest = &mut line[usize::try_from(x).unwrap()];
                        cost.sprite_pixels += 1;
                        if pen == 10 && entry[3] & 0x4000 != 0 {
                            *dest |= 4096;
                        } else {
                            *dest = base + pen;
                        }
                    }
                    x += if right { 1 } else { -1 };
                    phase += zoom;
                }
                phase -= 512;
            }
            if last {
                break;
            }
            word = (word + if forward { 1 } else { 0xffff }) & 0xffff;
        }
    }
}

#[cfg(test)]
mod tests {
    //! Synthetic examples of the kit 14 layer and palette rules (single-source).
    use super::*;

    #[test]
    fn text_overlays_a_shadow_sprite_and_a_scrolled_tile() {
        let mut scene = Scene::default();
        scene.memory[5][3] = 1;
        scene.memory[1][0x74c] = 192;
        scene.memory[0][0] = 1;
        scene.graphics[SPRITES + 32..SPRITES + 36].fill(0x11);
        scene.memory[1][24] = 0x8002;
        scene.graphics[SPRITES + 64] = 0x20;
        // Rightward, increasing fetches. Seventh pen terminates the row.
        scene.memory[2][..9].copy_from_slice(&[0x100, 0, 0, 0x7200, 0xe200, 0, 190, 0, 0x8000]);
        scene.graphics[..4].copy_from_slice(&[0x3a, 0x03, 0x00, 0xf4]);
        let mut row = [0; WIDTH];
        let mut cost = Cost::default();
        scene.compose(0, &mut row, &mut cost);
        assert_eq!(&row[..8], &[2, 0x1001, 1, 0x803, 1, 1, 1, 0x804]);
        assert_eq!(cost.sprite_words, 1);
        assert_eq!(cost.sprite_pixels, 4);

        scene.memory[4][1] = 0x7fff;
        scene.memory[4][2] = 0x3def;
        let mut picture = Picture::default();
        picture.draw(&scene, false);
        assert_eq!(picture.payload[0], 0x0101);
        assert_eq!(picture.palette[1], 0x3def);
        assert_eq!(picture.palette[2], 0x7fff);
        assert_eq!(picture.table[224], 35_840);
        assert_eq!(picture.table[225], 4);
    }

    #[test]
    fn dual_road_can_override_both_background_and_tile() {
        let mut scene = Scene::default();
        scene.memory[5][0] = 1;
        scene.memory[5][3] = 3;
        scene.memory[3][0] = 0x801;
        scene.memory[3][0x100] = 2;
        scene.memory[3][0x402] = 0x5f8;
        scene.graphics[ROAD + 257 * 128] = 0b00_01_10_11;
        let mut line = [0; WIDTH];
        scene.compose(0, &mut line, &mut Cost::default());
        assert_eq!(&line[..4], &[0x408, 0x40a, 0x40c, 0x420]);
        scene.memory[3][0x100] = 0x802;
        scene.compose(0, &mut line, &mut Cost::default());
        assert_eq!(line[0], 0x781);
    }

    #[test]
    fn short_runs_truncate_without_switching_to_raw() {
        let mut scene = Scene::default();
        scene.memory[5][3] = 1;
        scene.memory[0].fill(1);
        scene.memory[2][0] = 0x8000;
        scene.graphics[SPRITES + 32..SPRITES + 64].fill(0x12);
        scene.memory[4][1] = 1;
        scene.memory[4][2] = 2;
        let mut picture = Picture::default();
        picture.draw(&scene, true);
        assert_eq!(picture.table[112], 35_840);
        assert_eq!(picture.table[225], 7);
        assert_eq!(&picture.payload[..4], &[1, 2, 1, 2]);
    }
}
