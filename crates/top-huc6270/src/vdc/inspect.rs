// SPDX-License-Identifier: MPL-2.0
//! Passive pattern, BAT and SATB inspection for either board family.

use super::{MWR, Vdc};

impl Vdc {
    /// Size of the programmed BAT, in cells.
    #[must_use]
    pub fn debug_bat_size(&self) -> [u16; 2] {
        let mwr = self.s.regs[MWR];
        [
            super::render::bat_columns(mwr.to_le_bytes()[0]),
            if mwr & 0x40 == 0 { 32 } else { 64 },
        ]
    }

    /// Decode one BG tile row from physical VRAM with the programmed memory mode.
    /// Returned values are palette pens; unavailable VRAM is treated as transparent.
    #[must_use]
    pub fn debug_tile_row(&self, tile: u16, row: u8) -> [u8; 8] {
        let addr = (tile << 4) | u16::from(row & 7);
        let first = self.vram.get(usize::from(addr)).unwrap_or_default();
        let second = if self.s.regs[MWR] & 3 == 3 {
            0
        } else {
            self.vram.get(usize::from(addr + 8)).unwrap_or_default()
        };
        core::array::from_fn(|x| super::render::bg_pen(first, second, 7 - x))
    }

    /// Peek the four SATB words for an entry.
    #[must_use]
    pub fn debug_satb(&self, entry: u8) -> Option<[u16; 4]> {
        self.block(Self::SATB_BLOCK)?
            .get(usize::from(entry) * 4..)?
            .first_chunk()
            .copied()
    }

    /// Decode one sprite from the programmed SATB and VRAM.
    /// The callback sees screen-order rows of 4-bit palette pens.
    pub fn debug_sprite(&self, entry: u8, mut row: impl FnMut(&[u8])) -> Option<[u16; 2]> {
        let [_, _, pattern, attributes] = self.debug_satb(entry)?;
        let sprite = super::render::SpritePattern::new(pattern, attributes);
        for y in 0..sprite.height {
            let mut pens = [0; 32];
            for column in 0..sprite.columns {
                let base = sprite.address(y, column);
                let sprite_mode = (self.s.regs[MWR] >> 2) & 3;
                let planes =
                    super::render::sprite_planes(base, sprite_mode, pattern & 1 != 0, |addr| {
                        self.vram.get(usize::from(addr)).unwrap_or_default()
                    });
                for x in 0..16 {
                    let shift = if sprite.hflip { x } else { 15 - x };
                    pens[usize::from(column) * 16 + x] =
                        super::render::sprite_pen(planes, shift).to_le_bytes()[0];
                }
            }
            row(&pens[..usize::from(sprite.columns) * 16]);
        }
        Some([sprite.columns * 16, sprite.height])
    }
}
