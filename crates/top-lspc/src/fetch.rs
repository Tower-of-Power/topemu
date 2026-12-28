// SPDX-License-Identifier: MPL-2.0
//! Board fetch adapters (spec section 9.2).
//!
//! The chip reads graphics storage only through these pure functions of the
//! board's storage. They take no time input, so a fetch cannot depend on when
//! the chip asks. Each board keeps its own addressing policy inside its adapter:
//! tile-number mask, plane order, the fix store size and any bank selection.
//! The chip substitutes auto-animation and applies the flips and the shrink taps
//! before it asks, so an adapter always sees the final row and column.
//!
//! The fix layer has one more input than the sprites: the **bank** of the map
//! cell (spec section 9.4). The chip reads VRAM and the adapter owns the policy,
//! so the chip hands the adapter a read-only view of VRAM words and asks for the
//! bank of each cell once per line. An adapter with no banking keeps the
//! default, which answers bank 0 and never reads VRAM.

/// Physical offsets in normalized C data or CD sprite RAM, in pen bit order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpriteSample {
    pub tile_base: usize,
    pub planes: [usize; 4],
    pub bit: usize,
    pub pen: u16,
}

impl SpriteSample {
    /// Read the four bytes in the board's plane order (§§6, 9.3).
    ///
    /// # Panics
    /// If the selected tile row or a plane lies outside the store.
    #[must_use]
    pub fn read(store: &[u8], tile_base: usize, row: usize, col: usize, order: [usize; 4]) -> Self {
        let start = tile_base + if col < 8 { 64 } else { 0 } + row * 4;
        let planes = order.map(|plane| start + plane);
        let bit = col & 7;
        let [a, b, c, d] = planes.map(|offset| u16::from((store[offset] >> bit) & 1));
        Self {
            tile_base,
            planes,
            bit,
            pen: a | (b << 1) | (c << 2) | (d << 3),
        }
    }
}

/// Physical byte offset and nibble (0 low, 1 high) in S, SFIX or CD fix RAM.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FixSample {
    pub tile_base: usize,
    pub byte: usize,
    pub nibble: usize,
    pub pen: u16,
}

impl FixSample {
    /// Read the packed pair at a board-masked address (§3).
    ///
    /// # Panics
    /// If the selected byte lies outside the store.
    #[must_use]
    pub fn read(store: &[u8], tile_base: usize, byte: usize, col: usize) -> Self {
        let nibble = col & 1;
        let pen = u16::from((store[byte] >> (4 * nibble)) & 15);
        Self {
            tile_base,
            byte,
            nibble,
            pen,
        }
    }
}

/// Read-only graphics fetches of one board.
pub trait Fetch {
    /// The 4-bit pen of one sprite pixel. `tile` is the 20-bit tile number after
    /// auto-animation, `row` and `col` are the final pixel row and column of the
    /// 16 by 16 tile after the flips.
    fn sprite_pen(&self, tile: u32, row: usize, col: usize) -> u16 {
        self.sprite_sample(tile, row, col)
            .map_or(0, |sample| sample.pen)
    }

    /// The addressed bytes and pen, or no physical tile for a hole.
    fn sprite_sample(&self, tile: u32, row: usize, col: usize) -> Option<SpriteSample>;

    /// The bank of one fix map cell, 0 to 3, for the cell at map `column` (0 to
    /// 39) and map `row` (the row of the 40 by 32 map, 2 to 29 on the visible
    /// aperture). `vram` returns the VRAM word at a word index. The board decides
    /// whether and where it reads (section 9.4). The default is a store with no
    /// banking. The reader is a type parameter because a per-line board reads up
    /// to 64 words per cell.
    fn fix_bank<V: Fn(usize) -> u16>(&self, vram: &V, column: usize, row: usize) -> u8 {
        self.select_bank(vram, column, row)
    }

    /// The same selection with a reader that can record each consulted marker.
    fn select_bank<V: FnMut(usize) -> u16>(&self, vram: V, column: usize, row: usize) -> u8 {
        let _ = (vram, column, row);
        0
    }

    /// The 4-bit pen of one fix pixel. `tile` is the 12-bit tile number of the fix
    /// map cell, `bank` the value [`Fetch::fix_bank`] gave for the cell, and `row`
    /// and `col` are the pixel row and column of the 8 by 8 tile, 0 to 7.
    fn fix_pen(&self, tile: u16, bank: u8, row: usize, col: usize) -> u16 {
        self.fix_sample(tile, bank, row, col)
            .map_or(0, |sample| sample.pen)
    }

    /// The addressed byte and pen, or no physical tile for an absent store.
    fn fix_sample(&self, tile: u16, bank: u8, row: usize, col: usize) -> Option<FixSample>;

    /// One byte of the 64 KiB shrink lookup, for `table` (the shrink value, 0 to
    /// 255) and `row` (0 to 255).
    fn lookup(&self, table: usize, row: usize) -> u8;
}
