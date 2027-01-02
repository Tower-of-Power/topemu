// SPDX-License-Identifier: MPL-2.0
//! Line composition from the quirk 2–6 layer rules.
use crate::chip::{Kge, Kind, LUT, MAPS, MODE, PALETTE, PATTERNS, SELECTORS, SPRITES, Sprite};

/// Layer slots that carry a shade LUT and a palette bank.
#[derive(Clone, Copy)]
enum Layer {
    Sprite = 0,
    Plane1 = 1,
    Plane2 = 2,
}

impl Layer {
    const fn lut(self) -> usize {
        LUT + 8 * self as usize
    }
    /// Native RGB palette base, relative to the aperture.
    const fn native(self) -> usize {
        PALETTE + [0x00, 0x80, 0x100][self as usize]
    }
    /// Compatibility RGB palette base.
    const fn compatible(self) -> usize {
        PALETTE + [0x180, 0x1a0, 0x1c0][self as usize]
    }
}

const COLOR_BACKGROUND: usize = PALETTE + 0x1e0;
const COLOR_WINDOW: usize = PALETTE + 0x1f0;

fn word(vram: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([vram[at], vram[at + 1]]) & 0x0fff
}

/// Two-bit pixel code of an 8 × 8 tile (quirk 3).
fn code(vram: &[u8], tile: u16, x: u8, y: u8) -> u8 {
    let at = PATTERNS + 16 * usize::from(tile & 0x1ff) + 2 * usize::from(y);
    let row = u16::from_le_bytes([vram[at], vram[at + 1]]);
    u8::try_from((row >> (14 - 2 * u32::from(x))) & 3).unwrap_or(0)
}

fn inside(coordinate: usize, origin: u8, size: u8) -> bool {
    coordinate >= usize::from(origin) && coordinate < usize::from(origin) + usize::from(size)
}

impl Kge {
    pub(crate) fn render_to(&mut self, kind: Kind, vram: &[u8], column: usize) {
        let from = usize::from(self.rendered);
        if column <= from {
            return;
        }
        // Sprites that cover this line, in record order.
        let y = self.line;
        let mut list = [0_u8; 64];
        let mut count = 0;
        for (i, s) in self.sprites.iter().enumerate() {
            if (s.attr >> 11) & 3 != 0 && y.wrapping_sub(s.y) < 8 {
                list[count] = u8::try_from(i).unwrap_or(0);
                count += 1;
            }
        }
        let compat = kind == Kind::K2ge && vram[MODE] & 0x80 != 0;
        for x in from..column {
            self.pixels[x] = self.compose(kind, vram, compat, x, &list[..count]);
        }
        self.rendered = u8::try_from(column).unwrap_or(160);
    }

    /// Resolve sprite chaining in record order, then add the global offset
    /// once (quirk 4).
    pub(crate) fn snapshot_sprites(&mut self, kind: Kind, vram: &[u8]) {
        let [offset_x, offset_y] = self.latch.sprite_offset;
        let (mut chain_x, mut chain_y) = (0_u8, 0_u8);
        for (i, sprite) in self.sprites.iter_mut().enumerate() {
            let record = &vram[SPRITES + 4 * i..SPRITES + 4 * i + 4];
            let attr = u16::from_le_bytes([record[0], record[1]]);
            chain_x = if attr & 0x400 != 0 {
                chain_x.wrapping_add(record[2])
            } else {
                record[2]
            };
            chain_y = if attr & 0x200 != 0 {
                chain_y.wrapping_add(record[3])
            } else {
                record[3]
            };
            *sprite = Sprite {
                attr,
                x: chain_x.wrapping_add(offset_x),
                y: chain_y.wrapping_add(offset_y),
                palette: if kind == Kind::K2ge {
                    vram[SELECTORS + i] & 15
                } else {
                    0
                },
            };
        }
    }

    fn compose(&self, kind: Kind, vram: &[u8], compat: bool, x: usize, list: &[u8]) -> u16 {
        let l = &self.latch;
        let shown = inside(x, l.window_origin[0], l.window_size[0])
            && inside(usize::from(self.line), l.window_origin[1], l.window_size[1]);
        let pixel = if shown {
            self.layers(kind, vram, compat, x, list)
        } else {
            Self::fixed(kind, vram, COLOR_WINDOW, l.outside & 7)
        };
        if l.outside & 0x80 == 0 {
            pixel
        } else if kind == Kind::K2ge {
            pixel ^ 0x0fff
        } else {
            pixel ^ 7
        }
    }

    /// Outside-window and background colours.
    fn fixed(kind: Kind, vram: &[u8], base: usize, index: u8) -> u16 {
        match kind {
            Kind::K1ge => u16::from(index),
            Kind::K2ge => word(vram, base + 2 * usize::from(index)),
        }
    }

    fn layers(&self, kind: Kind, vram: &[u8], compat: bool, x: usize, list: &[u8]) -> u16 {
        let sprite = self.sprite_pixel(kind, vram, compat, x, list);
        let [front, rear] = if self.latch.priority & 0x80 == 0 {
            [Layer::Plane1, Layer::Plane2]
        } else {
            [Layer::Plane2, Layer::Plane1]
        };
        let at_depth = |depth: u8| sprite.filter(|&(d, _)| d == depth).map(|(_, p)| p);
        at_depth(3)
            .or_else(|| self.plane(kind, vram, compat, front, x))
            .or_else(|| at_depth(2))
            .or_else(|| self.plane(kind, vram, compat, rear, x))
            .or_else(|| at_depth(1))
            .unwrap_or_else(|| {
                let control = self.latch.background;
                // Binary 10 is documented. Binary 00 is enabled as well on K2GE only.
                if control >> 6 == 2 || control >> 6 == 0 && kind == Kind::K2ge {
                    Self::fixed(kind, vram, COLOR_BACKGROUND, control & 7)
                } else {
                    0
                }
            })
    }

    /// The lowest-numbered covering sprite with an opaque pixel wins, even
    /// across depths.
    fn sprite_pixel(
        &self,
        kind: Kind,
        vram: &[u8],
        compat: bool,
        x: usize,
        list: &[u8],
    ) -> Option<(u8, u16)> {
        let column = u8::try_from(x).unwrap_or(0);
        for &i in list {
            let s = self.sprites[usize::from(i)];
            let dx = column.wrapping_sub(s.x);
            if dx >= 8 {
                continue;
            }
            let dy = self.line.wrapping_sub(s.y);
            let px = if s.attr & 0x8000 != 0 { 7 - dx } else { dx };
            let py = if s.attr & 0x4000 != 0 { 7 - dy } else { dy };
            let c = code(vram, s.attr, px, py);
            if c != 0 {
                let select = u8::from(s.attr & 0x2000 != 0);
                let depth = u8::try_from((s.attr >> 11) & 3).unwrap_or(0);
                return Some((
                    depth,
                    Self::color(kind, vram, compat, Layer::Sprite, c, s.palette, select),
                ));
            }
        }
        None
    }

    fn plane(&self, kind: Kind, vram: &[u8], compat: bool, plane: Layer, x: usize) -> Option<u16> {
        let which = plane as usize - 1;
        let scroll = &self.latch.scroll[2 * which..2 * which + 2];
        let sx = u8::try_from(x).unwrap_or(0).wrapping_add(scroll[0]);
        let sy = self.line.wrapping_add(scroll[1]);
        let cell = usize::from(sy >> 3) * 32 + usize::from(sx >> 3);
        let at = MAPS + 0x800 * which + 2 * cell;
        let tile = u16::from_le_bytes([vram[at], vram[at + 1]]);
        let (tx, ty) = (sx & 7, sy & 7);
        let tx = if tile & 0x8000 != 0 { 7 - tx } else { tx };
        let ty = if tile & 0x4000 != 0 { 7 - ty } else { ty };
        let c = code(vram, tile, tx, ty);
        if c == 0 {
            return None;
        }
        let palette = u8::try_from((tile >> 9) & 15).unwrap_or(0);
        let select = u8::from(tile & 0x2000 != 0);
        Some(Self::color(kind, vram, compat, plane, c, palette, select))
    }

    /// Map a non-zero pixel code to an output value (quirk 5).
    fn color(
        kind: Kind,
        vram: &[u8],
        compat: bool,
        layer: Layer,
        pixel: u8,
        palette: u8,
        select: u8,
    ) -> u16 {
        let shade = || vram[layer.lut() + 4 * usize::from(select) + usize::from(pixel)] & 7;
        match (kind, compat) {
            (Kind::K1ge, _) => u16::from(shade()),
            (Kind::K2ge, true) => word(
                vram,
                layer.compatible() + 2 * (8 * usize::from(select) + usize::from(shade())),
            ),
            (Kind::K2ge, false) => word(
                vram,
                layer.native() + 2 * (4 * usize::from(palette) + usize::from(pixel)),
            ),
        }
    }
}
