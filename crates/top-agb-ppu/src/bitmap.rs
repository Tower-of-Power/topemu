// SPDX-License-Identifier: MPL-2.0
//! Bitmap BG2 fetch addresses, clipping and direct/indexed color.

use crate::{AgbPpu, compose::Color};

impl AgbPpu {
    pub(super) fn bitmap_pixel(&mut self, mode: u8, [u, v]: [i32; 2]) -> Color {
        let (width, height) = if mode == 5 { (160, 128) } else { (240, 160) };
        let page = if mode != 3 && self.state.base.regs[0] & 0x10 != 0 {
            0xa000
        } else {
            0
        };
        let indexed = mode == 4;
        let bytes = if indexed { 1 } else { 2 };
        let address = v
            .wrapping_mul(width)
            .wrapping_add(u)
            .wrapping_mul(bytes)
            .wrapping_add(page);
        let address = u32::from_ne_bytes(address.to_ne_bytes()) & 0x1ffff;
        let pixel = if indexed {
            Color::bg(self.sample_bg_byte(address))
        } else {
            Color::direct(self.sample_bg_halfword(address))
        };
        if (0..width).contains(&u) && (0..height).contains(&v) {
            pixel
        } else {
            Color::TRANSPARENT
        }
    }
}
