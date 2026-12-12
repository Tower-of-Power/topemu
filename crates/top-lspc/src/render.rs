// SPDX-License-Identifier: MPL-2.0
use super::{
    ACTIVE, BANK, FIRST_VISIBLE_LINE, Graphics, HEIGHT, INDEX_MASK, Lspc, PALETTE_BANK_BYTES,
    PIXEL_BYTES, SHADOW, WIDTH, read_word,
};

const HORIZONTAL_TAPS: [usize; 16] = [8, 4, 12, 2, 14, 6, 10, 0, 9, 3, 15, 7, 13, 1, 11, 5];
const FIX_PAIRS: [usize; 4] = [0x10, 0x18, 0, 8];

impl Lspc {
    pub(super) fn render_slot(&mut self, line: usize, graphics: &Graphics<'_>) {
        if !(6..FIRST_VISIBLE_LINE + HEIGHT).contains(&line) {
            return;
        }

        let offset = usize::from(self.state.selected) * WIDTH * 2;
        if (FIRST_VISIBLE_LINE..FIRST_VISIBLE_LINE + HEIGHT).contains(&line) {
            self.publish_line(line, offset, graphics);
        }

        // Refill the buffer just consumed. The other buffer holds the
        // following line. Disabling preparation holds that selector in place.
        if self.state.sprite_disabled {
            if line >= 8 {
                assert!(self.prepared.fill(offset, WIDTH * 2, 0));
            }
        } else {
            let pens = self.prepare_line(line + 2, graphics);
            let mut encoded = [0; WIDTH * 2];
            for (dst, pen) in encoded.chunks_exact_mut(2).zip(pens) {
                dst.copy_from_slice(&pen.to_be_bytes());
            }
            assert!(self.prepared.write(offset, &encoded));
            self.state.selected = !self.state.selected;
        }
    }

    fn publish_line(&mut self, line: usize, offset: usize, graphics: &Graphics<'_>) {
        let bank = if self.state.bank { BANK } else { 0 };
        let shadow = if self.state.shadow { SHADOW } else { 0 };
        let logical_y = line - 8;
        let mut encoded = [0; WIDTH * PIXEL_BYTES];
        for (x, dst) in encoded.chunks_exact_mut(PIXEL_BYTES).enumerate() {
            let sprite = read_word(self.prepared.bytes(), offset + 2 * x);
            let fix = if self.state.fix_disabled {
                0
            } else {
                self.fix_pen(graphics, x, logical_y)
            };
            let index = if fix != 0 {
                bank | fix
            } else if sprite != 0 {
                sprite
            } else {
                bank | INDEX_MASK
            };
            let word_offset = usize::from(index & INDEX_MASK) * 2
                + usize::from(index & BANK != 0) * PALETTE_BANK_BYTES;
            let word = read_word(self.palette.bytes(), word_offset);
            dst[..2].copy_from_slice(&(ACTIVE | shadow | index).to_be_bytes());
            dst[2..].copy_from_slice(&word.to_be_bytes());
        }
        assert!(
            self.picture
                .write((line - FIRST_VISIBLE_LINE) * WIDTH * PIXEL_BYTES, &encoded)
        );
    }

    fn fix_pen(&self, graphics: &Graphics<'_>, x: usize, y: usize) -> u16 {
        let cell = self.vram_word(0x7000 + x / 8 * 32 + y / 8);
        let offset = usize::from(cell & 0x0fff) * 32 + FIX_PAIRS[x / 2 % 4] + y % 8;
        let pen = (graphics.fix[offset] >> (4 * (x % 2))) & 15;
        if pen == 0 {
            0
        } else {
            ((cell >> 8) & 0xf0) | u16::from(pen)
        }
    }

    fn prepare_line(&self, line: usize, graphics: &Graphics<'_>) -> [u16; WIDTH] {
        let mut pens = [0; WIDTH];
        let mut strip = Strip::default();
        let mut admitted = 0;
        for i in 1..=381 {
            let control = self.vram_word(0x8200 + i);
            let shrink = self.vram_word(0x8000 + i);
            if control & 0x40 != 0 {
                strip.x = (strip.x + strip.width) & 511;
            } else {
                strip.x = usize::from(self.vram_word(0x8400 + i) >> 7);
                strip.y = (512 - usize::from(control >> 7)) & 511;
                strip.height = usize::from(control & 63);
                strip.zoom = usize::from(shrink & 255);
            }
            strip.width = usize::from((shrink >> 8) & 15) + 1;
            let relative = (512 + line - 8 - strip.y) & 511;
            if relative < 16 * strip.height {
                self.draw_strip(graphics, i, strip, relative, &mut pens);
                admitted += 1;
                if admitted == 96 {
                    break;
                }
            }
        }
        pens
    }

    fn draw_strip(
        &self,
        graphics: &Graphics<'_>,
        sprite: usize,
        strip: Strip,
        relative: usize,
        pens: &mut [u16; WIDTH],
    ) {
        if strip.x >= WIDTH && strip.x + strip.width <= 512 {
            return;
        }
        let (slot, row) = strip.source_row(graphics, relative);
        let scb = sprite * 64 + slot * 2;
        let attr = self.vram_word(scb + 1);
        let programmed = self.vram_word(scb);
        let mask = if self.state.raster.mode & 8 != 0 {
            0
        } else if attr & 8 != 0 {
            7
        } else if attr & 4 != 0 {
            3
        } else {
            0
        };
        // CD has 15 tile-address bits. SCB1's upper tile bits have no effect.
        let tile =
            ((programmed & !mask) | (u16::from(self.state.raster.animation) & mask)) & 0x7fff;
        let row = if attr & 2 != 0 { row ^ 15 } else { row };
        let palette = (attr >> 4) & 0x0ff0;
        let bank = if self.state.bank { BANK } else { 0 };
        let mut x = strip.x;
        let taps = HORIZONTAL_TAPS[..strip.width]
            .iter()
            .fold(0_u16, |mask, tap| mask | (1 << tap));
        for col in 0..16 {
            if taps & (1 << col) == 0 {
                continue;
            }
            if x < WIDTH {
                let col = if attr & 1 != 0 { col ^ 15 } else { col };
                let pen = sprite_pen(graphics, usize::from(tile), row, col);
                if pen != 0 {
                    pens[x] = bank | palette | pen;
                }
            }
            x = (x + 1) & 511;
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Strip {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    zoom: usize,
}

impl Strip {
    fn source_row(self, graphics: &Graphics<'_>, relative: usize) -> (usize, usize) {
        let mut mirrored = relative >= 256;
        let mut lookup = if mirrored { 511 - relative } else { relative };
        if self.height == 33 {
            let half = self.zoom + 1;
            lookup %= 2 * half;
            if lookup >= half {
                lookup = 2 * half - 1 - lookup;
                mirrored = !mirrored;
            }
        }
        let value = usize::from(graphics.zoom[self.zoom * 256 + lookup]);
        let (slot, row) = (value >> 4, value & 15);
        if mirrored {
            (slot ^ 31, row ^ 15)
        } else {
            (slot, row)
        }
    }
}

fn sprite_pen(graphics: &Graphics<'_>, tile: usize, row: usize, x: usize) -> u16 {
    let half = if x < 8 { 64 } else { 0 };
    let offset = tile * 128 + half + row * 4;
    let planes = &graphics.sprites[offset..offset + 4];
    let bit = x & 7;
    let plane = |index: usize| u16::from((planes[index] >> bit) & 1);
    plane(1) | (plane(0) << 1) | (plane(3) << 2) | (plane(2) << 3)
}
