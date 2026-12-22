// SPDX-License-Identifier: MPL-2.0
//! Frozen GBA graphics inspection built from the PPU's register and physical
//! memory views. The images describe current storage, without replaying the
//! fetch or composition pipeline.

use crate::{
    AgbPpu,
    affine::{is_affine, is_text},
};

impl AgbPpu {
    /// Stored display registers, including the write-only latches.
    #[must_use]
    pub const fn display_registers(&self) -> &[u16; 43] {
        &self.state.base.regs
    }

    /// First physical VRAM byte available to OBJ fetches in the current mode.
    #[must_use]
    pub const fn object_tile_base(&self) -> u32 {
        super::memory::obj_boundary(self.video_mode())
    }

    /// Dimensions in tiles and affine format of the selected background.
    #[must_use]
    pub fn map_shape(&self, bg: u8) -> Option<(u16, u16, bool)> {
        let control = *self.state.base.regs[4..8].get(usize::from(bg))?;
        let mode = self.video_mode();
        if is_text(mode, usize::from(bg)) {
            Some((32 << ((control >> 14) & 1), 32 << (control >> 15), false))
        } else if mode <= 2 && is_affine(mode, usize::from(bg)) {
            let side = 16 << (control >> 14);
            Some((side, side, true))
        } else {
            None
        }
    }

    /// One unscrolled map pixel, using physical BG memory.
    #[must_use]
    pub fn map_color(&self, bg: u8, x: u16, y: u16) -> Option<u16> {
        let (width, height, affine) = self.map_shape(bg)?;
        if x / 8 >= width || y / 8 >= height {
            return None;
        }
        let control = self.state.base.regs[4 + usize::from(bg)];
        let depth8 = affine || control & 0x80 != 0;
        let entry = if affine {
            let addr = ((control >> 8) & 31) * 0x800;
            let addr = addr.wrapping_add(y / 8 * width + x / 8);
            u16::from(self.vram.get(usize::from(addr))?)
        } else {
            self.tilemap_entry(bg, x / 8, y / 8)?
        };
        let base = u32::from(control & 0x000c) * 0x1000
            + u32::from(entry & 0x3ff) * if depth8 { 64 } else { 32 };
        let px = x.to_le_bytes()[0] & 7;
        let py = y.to_le_bytes()[0] & 7;
        let index = self.tile_texel(
            base,
            depth8,
            if entry & 0x400 != 0 { px ^ 7 } else { px },
            if entry & 0x800 != 0 { py ^ 7 } else { py },
        )?;
        let bank = if depth8 {
            0
        } else {
            entry.to_le_bytes()[1] & 0xf0
        };
        Some(self.palette_color(false, bank | index))
    }

    /// Dimensions of a stored bitmap page in the current display mode.
    #[must_use]
    pub fn bitmap_shape(&self, page: u8) -> Option<(u16, u16)> {
        match (self.video_mode(), page) {
            (3, 0) | (4, 0..=1) => Some((240, 160)),
            (5, 0..=1) => Some((160, 128)),
            _ => None,
        }
    }

    /// BG2 bitmap sampling in page coordinates, before the affine transform.
    #[must_use]
    pub fn bitmap_color(&self, page: u8, x: u16, y: u16) -> Option<u16> {
        let (width, height) = self.bitmap_shape(page)?;
        if x >= width || y >= height {
            return None;
        }
        let index = usize::from(y) * usize::from(width) + usize::from(x);
        let base = usize::from(page) * 0xa000;
        if self.video_mode() == 4 {
            Some(self.palette_color(false, self.vram.get(base + index)?))
        } else {
            let offset = base + 2 * index;
            Some(u16::from_le_bytes([
                self.vram.get(offset)?,
                self.vram.get(offset + 1)?,
            ]))
        }
    }
}
