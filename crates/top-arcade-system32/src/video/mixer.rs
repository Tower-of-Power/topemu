// SPDX-License-Identifier: MPL-2.0
//! System 32 colour RAM and layer mixer.
//!
//! ## Overview and register map
//! 600000 holds RGB555 and 608000 presents the same bits rearranged.
//! At 610000 the 16 group controls precede six plane words (20), backdrop
//! (2C), blend words (30), fade selection (3E), offsets (40,46), group
//! mode (4C) and shared colour control (4E) \[1]\[2].
//!
//! ## Behaviour and quirks
//! 1. Paired palette writes merge each addressed byte in its own view.
//! 2. A tied sprite normally wins. Pen priority can yield to bit 3.
//! 3. Forward blending compares group. Reverse compares priority and
//!    excludes the unconditional mode. Fade precedes alpha and shadow.
//!
//! ## Known unknowns
//! - U-5732 covers grayscale, highlight, ties and rounding.
//!
//! ## References
//! Single-source, docs/research/system32/README.md:413-474.
//! - \[1] MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/sega/segas32.cpp:1027-1135.
//! - \[2] MAME 163c0f30944484b8689670514e2d4e06ffbf1f40,
//!   src/mame/sega/segas32_v.cpp:1790-1828,1838-1984,2038-2195.

use super::{Video, signed, word};

fn alternate(rgb: u16) -> u16 {
    let mut value = rgb & 0x8000;
    for i in 0..3 {
        let c = (rgb >> (i * 5)) & 31;
        value |= (c >> 1) << (i * 4) | (c & 1) << (12 + i);
    }
    value
}

fn native(value: u16) -> u16 {
    let mut rgb = value & 0x8000;
    for i in 0..3 {
        let c = ((value >> (i * 4)) & 15) << 1 | (value >> (12 + i) & 1);
        rgb |= c << (i * 5);
    }
    rgb
}

const SPRITE: usize = 6;
const BACK: usize = 7;

#[derive(Clone, Copy)]
struct Pixel {
    plane: usize,
    index: u16,
    priority: u16,
    lookup: u16,
    blend: u16,
    group: u16,
    reverse: bool,
}

impl Pixel {
    fn accepts(self, value: u16, reverse: bool) -> bool {
        let limit = self.blend & 15;
        match (self.blend >> 4) & 3 {
            0 => value == limit,
            1 => value <= limit,
            2 => value >= limit,
            _ => !reverse,
        }
    }

    fn blends(self, lower: Self) -> bool {
        if self.plane == SPRITE {
            self.reverse && lower.blend & 0x1000 != 0 && lower.accepts(self.priority, true)
        } else {
            self.blend & (64 << lower.plane) != 0
                && (lower.plane != SPRITE || self.accepts(lower.group, false))
        }
    }
}

impl Video {
    pub(crate) fn colour(&self, addr: usize) -> u8 {
        let rgb = word(self.palette.bytes(), addr & 0x7ffe);
        let value = if addr & 0x8000 == 0 {
            rgb
        } else {
            alternate(rgb)
        };
        value.to_le_bytes()[addr & 1]
    }

    pub(crate) fn write_colour(&mut self, addr: usize, value: u8) {
        let paired = self.control.mix(0x4e) & 0x880 != 0;
        for offset in [addr, addr ^ 0x4000] {
            let at = offset & 0x7ffe;
            let mut rgb = word(self.palette.bytes(), at);
            if offset & 0x8000 != 0 {
                rgb = alternate(rgb);
            }
            let mut bytes = rgb.to_le_bytes();
            bytes[offset & 1] = value;
            let encoded = u16::from_le_bytes(bytes);
            let result = if offset & 0x8000 == 0 {
                encoded
            } else {
                native(encoded)
            };
            assert!(self.palette.write(at, &result.to_le_bytes()));
            if !paired {
                break;
            }
        }
    }

    fn sprite_pixel(&self, raw: u16, flags: u8) -> Option<(Pixel, bool)> {
        if raw & 0x7fff == 0x7fff {
            return None;
        }
        let mode = self.control.mix(0x4c);
        let high = match mode & 15 {
            0..=3 => 15,
            4..=11 => 14,
            _ => 13,
        };
        let shift = high - (mode & 3);
        let group = (raw >> shift) & ((2 << (mode & 3)) - 1);
        let mask = ((1_u16 << shift) - 1).min(0x3fff);
        let index = raw & mask;
        let shadow = index >= mask - 1 || (mode & 4 != 0 && raw & 0x8000 == 0);
        let mut lookup = self.control.mix(usize::from(group) * 2);
        if mode & 3 == 3 {
            lookup = (lookup & !0xf0) | (mode & 0xf0);
        }
        let reverse = flags & (if high == 13 { 0xc0 } else { 0x80 }) == 0;
        Some((
            Pixel {
                plane: SPRITE,
                index,
                priority: lookup & 15,
                lookup,
                blend: 0,
                group,
                reverse,
            },
            shadow,
        ))
    }

    fn rgb(&self, pixel: Pixel) -> [i32; 3] {
        let lookup = pixel.lookup;
        let pen = pixel.index & 15;
        let colour = (pixel.index >> (lookup >> 8 & 3)) & !15;
        let address = (((lookup & 0xf0) << 6) + (colour | pen)) & 0x3fff;
        let rgb = word(self.palette.bytes(), usize::from(address) * 2);
        let mode = self.control.mix(0x3e);
        let bit = if pixel.plane == BACK { 8 } else { pixel.plane };
        let select = (mode >> 14 & 2) | (mode >> bit & 1);
        let flag = match pixel.plane {
            SPRITE => self.control.mix(0x4c) & 0x8000 != 0,
            BACK => mode & 0x4000 != 0,
            _ => pixel.blend & 0x4000 != 0,
        };
        core::array::from_fn(|i| {
            let add = if select == 1 || (select == 2 && !flag) {
                0
            } else {
                let base = if flag { 0x40 } else { 0x46 };
                signed(self.control.mix(base + i * 2), 6)
            };
            i32::from(rgb >> (5 * i) & 31) + add
        })
    }

    pub(super) fn compose(
        &self,
        planes: [Option<u16>; 6],
        backdrop: u16,
        object: (u16, u8),
    ) -> [u8; 3] {
        let control = self.control.mix(0x4e);
        let mut top = Pixel {
            plane: BACK,
            index: backdrop,
            priority: 1,
            lookup: self.control.mix(0x2c),
            blend: 0,
            group: 0,
            reverse: false,
        };
        let mut next = Pixel { priority: 0, ..top };
        for (plane, index) in planes.into_iter().enumerate().rev() {
            let Some(index) = index else { continue };
            let lookup = self.control.mix(0x20 + plane * 2);
            let priority = lookup & 15;
            if priority == 0 || priority < next.priority {
                continue;
            }
            next = Pixel {
                plane,
                priority,
                lookup,
                index,
                blend: self.control.mix(0x30 + plane * 2),
                group: 0,
                reverse: false,
            };
            if priority >= top.priority {
                core::mem::swap(&mut top, &mut next);
            }
        }
        let mut shadow = false;
        if let Some((sprite, shade)) = self.sprite_pixel(object.0, object.1) {
            let wins_tie = control & 0x1000 == 0 || top.index & 8 == 0;
            if sprite.priority > top.priority || (sprite.priority == top.priority && wins_tie) {
                shadow = shade;
                if !shade {
                    next = top;
                    top = sprite;
                }
            } else if !shade && sprite.priority >= next.priority && sprite.priority != 0 {
                next = sprite;
            }
        }
        let mut rgb = self.rgb(top);
        if control & 0x800 != 0 && next.priority != 0 && top.blends(next) {
            let below = self.rgb(next);
            let weight = i32::from(control >> 8 & 7) + 1;
            for (c, lower) in rgb.iter_mut().zip(below) {
                *c = (*c * (8 - weight) + lower * weight) >> 3;
            }
        }
        rgb.map(|c| u8::try_from((c >> u32::from(shadow)).clamp(0, 31) << 3).unwrap_or_default())
    }
}
