// SPDX-License-Identifier: MPL-2.0
//! Scan counters, sprite line buffer and PROM. See board references [1], [3].

use crate::{Board, WIDTH};

// Conductance ratios of 1k, 470 and 220 ohms scaled to 255.
// The low-weight blue branch is absent.
pub(super) fn rgb(byte: u8) -> [u8; 3] {
    let ladder = |v: u8| (v & 1) * 33 + ((v >> 1) & 1) * 71 + ((v >> 2) & 1) * 151;
    [ladder(byte), ladder(byte >> 3), ladder((byte >> 5) & 6)]
}

fn group(attribute: u8) -> u8 {
    ((attribute & 1) << 4) | ((attribute & 6) << 1)
}

impl Board {
    fn pen(&self, row: usize, x: usize) -> u8 {
        let planes = &self.regions.graphics;
        let shift = 7 - (x & 7);
        ((planes[row] >> shift) & 1) * 2 + ((planes[row + 2048] >> shift) & 1)
    }

    fn sprite_line(&mut self, y: usize) {
        self.regs.line.fill(0);
        for slot in 0..8 {
            let at = 0x40 + slot * 4;
            let obj = &self.objects.bytes()[at..at + 4];
            let top =
                (240 + usize::from(slot < 3) + 256 - usize::from(obj[0].rotate_left(4))) & 255;
            if !(top..top + 16).contains(&y) {
                continue;
            }
            let flags = obj[1];
            let dy = (y - top) ^ if flags & 128 != 0 { 15 } else { 0 };
            let base = usize::from(flags & 63) * 32 + (dy & 8) * 2 + (dy & 7);
            let left = usize::from(obj[3].wrapping_add(1));
            for x in left.max(17)..(left + 16).min(WIDTH) {
                if self.regs.line[x] != 0 {
                    continue;
                }
                let dx = (x - left) ^ if flags & 64 != 0 { 15 } else { 0 };
                let ink = self.pen(base + (dx & 8), dx);
                if ink != 0 {
                    self.regs.line[x] = group(obj[2]) | ink;
                }
            }
        }
    }

    pub(super) fn dot(&mut self, h: usize, v: usize) {
        let x = if self.regs.flip_x { 255 - h } else { h };
        let y = if self.regs.flip_y { 255 - v } else { v };
        if h == 0 {
            self.sprite_line(y);
        }
        let mut index = self.regs.line[x];
        if index == 0 {
            let column = x / 8;
            let pair = &self.objects.bytes()[column * 2..];
            let scrolled = (y + usize::from(pair[0].rotate_left(4))) & 255;
            let tile = self.tiles.bytes()[(scrolled / 8) * 32 + column];
            let ink = self.pen(usize::from(tile) * 8 + (scrolled & 7), x);
            if ink != 0 {
                index = group(pair[1]) | ink;
            }
        }
        let color = if index == 0 {
            [0, 0, if x < 128 { 71 } else { 0 }]
        } else {
            self.palette[usize::from(index)]
        };
        assert!(self.frame.write(((v - 16) * WIDTH + h) * 3, &color));
    }
}
