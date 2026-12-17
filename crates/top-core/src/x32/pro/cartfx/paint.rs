// SPDX-License-Identifier: MPL-2.0
//! Cell compositor. Costs use half clocks until the end of each cell.
use super::{MASK, Packet, Scene, byte, pair, word};

fn origin(raw: usize) -> isize {
    isize::try_from(raw).unwrap() - if raw & 4096 != 0 { 8192 } else { 0 }
}
fn inside(pixel: usize, start: usize) -> usize {
    pixel.wrapping_add_signed(-origin(start))
}

impl Scene {
    pub(super) fn sprite(&mut self, mut p: Packet) {
        p[3] &= 511;
        p[4] &= 511;
        if p[3] == 0 || p[4] == 0 {
            return;
        }
        self.sprites.push(p);
        let x = origin(p[1]);
        let y = origin(p[2]);
        let x0 = usize::try_from(x).unwrap_or_default() / 16;
        let x1 = p[3].saturating_add_signed(x);
        let y0 = usize::try_from(y).unwrap_or_default() / 8;
        let y1 = p[4].saturating_add_signed(y);
        for row in y0..self.rows.min(y1.div_ceil(8)) {
            for col in x0..self.columns.min(x1.div_ceil(16)) {
                self.marks[row] |= 1 << col;
            }
        }
    }

    pub(super) fn paint(&self, ram: &[u8], sram: &mut [u16], buffer: usize) -> (u16, u32) {
        let base = buffer * 0x8000;
        let mut clocks = 1248;
        let mut cells = 0;
        let mut marks = [0; 48];
        for row in 0..self.rows {
            let selected = if self.full {
                usize::MAX
            } else {
                self.marks[row]
            } & ((1 << self.columns) - 1);
            marks[row * 2] = u16::try_from(selected & 65535).unwrap();
            marks[row * 2 + 1] = u16::try_from(selected >> 16).unwrap();
            for col in 0..self.columns {
                if selected & (1 << col) == 0 {
                    continue;
                }
                let mut cell = Cell {
                    left: 16 * col,
                    top: 8 * row,
                    pixels: [0; 128],
                    cost: 0,
                    ram,
                };
                for foreground in [false, true] {
                    if foreground {
                        for sprite in &self.sprites {
                            cell.draw_sprite(sprite, self.blend);
                        }
                    }
                    for layer in &self.layers {
                        if layer[0] & 4 != 0 && (layer[0] & 16 != 0) == foreground {
                            cell.layer(layer, self, sram);
                        }
                    }
                }
                clocks += 90 + u32::try_from(self.sprites.len()).unwrap() + cell.cost / 2;
                cells += 1;
                for (line, pixels) in cell.pixels.chunks(16).enumerate() {
                    let dest = base + ((row * 8 + line) * self.columns + col) * 8;
                    for (i, pair) in pixels.chunks(2).enumerate() {
                        sram[dest + i] = u16::from_be_bytes([pair[0], pair[1]]);
                    }
                }
            }
        }
        sram[base + 0x7e00..base + 0x7e30].copy_from_slice(&marks);
        (cells, clocks * 11 / 10)
    }
}

struct Cell<'a> {
    left: usize,
    top: usize,
    pixels: [u8; 128],
    cost: u32,
    ram: &'a [u8],
}
impl Cell<'_> {
    fn draw_sprite(&mut self, p: &Packet, blend: usize) {
        let mut hit = false;
        for row in 0..8 {
            let mut y = inside(self.top + row, p[2]);
            if y >= p[4] {
                continue;
            }
            if p[0] & 2 != 0 {
                y = p[4] - 1 - y;
            }
            let mut line = false;
            for col in 0..16 {
                let mut x = inside(self.left + col, p[1]);
                if x >= p[3] {
                    continue;
                }
                if p[0] & 1 != 0 {
                    x = p[3] - 1 - x;
                }
                self.cost += 6;
                line = true;
                let c = byte(self.ram, pair(&p[6..]) + p[5] * y + x);
                if c == 0 {
                    continue;
                }
                let dest = &mut self.pixels[row * 16 + col];
                let index = c.wrapping_add(p[8].to_le_bytes()[0]);
                *dest = if p[0] & 4 != 0 {
                    self.cost += 28;
                    byte(
                        self.ram,
                        blend + usize::from(index) * 256 + usize::from(*dest),
                    )
                } else {
                    index
                };
            }
            if line {
                self.cost += 20;
                hit = true;
            }
        }
        if hit {
            self.cost += 24;
        }
    }

    fn layer(&mut self, layer: &Packet, scene: &Scene, sram: &[u16]) {
        let flags = layer[0];
        let tiled = flags & 8 != 0;
        let side = if tiled { layer[6] & 63 } else { 1 };
        if side == 0 || layer[3] == 0 || layer[4] == 0 {
            self.cost += 12;
            return;
        }
        let packed = flags & 64 != 0;
        let mut seen = [usize::MAX; 48];
        let mut used = 0;
        self.cost += if tiled { 112 } else { 240 };
        for row in 0..8 {
            let y = (self.top + row + layer[10]) % (layer[4] * side);
            let mut col = 0;
            while col < 16 {
                let x = (self.left + col + layer[9]) % (layer[3] * side);
                let mut entry = 0;
                let mut len = 16 - col;
                if tiled {
                    len = len.min(side - x % side);
                    self.cost += 4;
                    let ordinal = y / side * layer[3] + x / side;
                    let mask = layer[5] & 256 != 0;
                    if !seen[..used].contains(&ordinal) {
                        if used < 48 {
                            seen[used] = ordinal;
                            used += 1;
                        }
                        self.cost += if flags & 128 != 0 { 18 } else { 36 };
                        if mask {
                            self.cost += 20;
                        }
                    }
                    let map = pair(&layer[7..]);
                    entry = usize::from(if flags & 128 != 0 {
                        sram[(map + ordinal) & MASK]
                    } else {
                        word(self.ram, map + 2 * ordinal)
                    });
                    if entry.trailing_zeros() >= 12
                        || (mask
                            && sram[(scene.breaks + ordinal / 16) & MASK] & (1 << (ordinal % 16))
                                != 0)
                    {
                        col += len;
                        continue;
                    }
                    self.cost += 16;
                }
                for dx in 0..len {
                    let pixel = if tiled {
                        let column = (x % side) + dx;
                        let column = if flags & 512 != 0 && entry & 4096 != 0 {
                            side - 1 - column
                        } else {
                            column
                        };
                        ((entry & 4095) * side + y % side) * side + column
                    } else {
                        y * layer[3] + (x + dx) % layer[3]
                    };
                    self.cost += if packed { 3 } else { 6 };
                    let base = pair(&layer[1..]);
                    let raw = if packed {
                        (byte(self.ram, base + pixel / 2) >> ((1 - pixel % 2) * 4)) & 15
                    } else {
                        byte(self.ram, base + pixel)
                    };
                    if raw == 0 && (flags & 32 == 0 || flags & 16 != 0) {
                        continue;
                    }
                    let c = raw.wrapping_add(layer[5].to_le_bytes()[0]);
                    self.pixels[row * 16 + col + dx] = if tiled && flags & 256 != 0 {
                        scene.shade[(entry >> 12) * 256 + usize::from(c)]
                    } else {
                        c
                    };
                }
                col += len;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    // Single-source layer contract from the parent module header.
    #[test]
    fn tile_flip_shade_break_mask_blend_and_foreground_order() {
        let mut scene = Scene {
            columns: 1,
            rows: 1,
            full: true,
            shade: vec![0; 4096],
            breaks: 110,
            blend: 256,
            ..Scene::default()
        };
        let mut ram = vec![0; 1024];
        let mut sram = vec![0; MASK + 1];
        // Tile 1, horizontal flip and shade table 1.
        sram[100] = 0x1001;
        ram[4..8].copy_from_slice(&[3, 4, 5, 6]);
        scene.layers[0] = [0x38c, 0, 0, 1, 1, 0x100, 2, 0, 100, 0, 0];
        scene.shade[260] = 9;
        scene.shade[259] = 8;
        scene.paint(&ram, &mut sram, 1);
        assert_eq!(sram[0x8000], 0x0908);
        sram[110] = 1;
        scene.paint(&ram, &mut sram, 1);
        assert_eq!(sram[0x8000], 0);
        sram[110] = 0;
        ram[32] = 1;
        ram[512 + 9] = 20;
        scene.sprite([4, 0, 0, 1, 1, 1, 0, 32, 0, 0, 0]);
        scene.paint(&ram, &mut sram, 1);
        assert_eq!(sram[0x8000], 0x1408);
        scene.layers[0][0] |= 16;
        scene.paint(&ram, &mut sram, 1);
        assert_eq!(sram[0x8000], 0x0908);
    }
}
