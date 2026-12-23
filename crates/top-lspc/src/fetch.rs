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

/// Read-only graphics fetches of one board.
pub trait Fetch {
    /// The 4-bit pen of one sprite pixel. `tile` is the 20-bit tile number after
    /// auto-animation, `row` and `col` are the final pixel row and column of the
    /// 16 by 16 tile after the flips.
    fn sprite_pen(&self, tile: u32, row: usize, col: usize) -> u16;

    /// The bank of one fix map cell, 0 to 3, for the cell at map `column` (0 to
    /// 39) and map `row` (the row of the 40 by 32 map, 2 to 29 on the visible
    /// aperture). `vram` returns the VRAM word at a word index. The board decides
    /// whether and where it reads (section 9.4). The default is a store with no
    /// banking. The reader is a type parameter because a per-line board reads up
    /// to 64 words per cell.
    fn fix_bank<V: Fn(usize) -> u16>(&self, vram: &V, column: usize, row: usize) -> u8 {
        let _ = (vram, column, row);
        0
    }

    /// The 4-bit pen of one fix pixel. `tile` is the 12-bit tile number of the fix
    /// map cell, `bank` the value [`Fetch::fix_bank`] gave for the cell, and `row`
    /// and `col` are the pixel row and column of the 8 by 8 tile, 0 to 7.
    fn fix_pen(&self, tile: u16, bank: u8, row: usize, col: usize) -> u16;

    /// One byte of the 64 KiB shrink lookup, for `table` (the shrink value, 0 to
    /// 255) and `row` (0 to 255).
    fn lookup(&self, table: usize, row: usize) -> u8;
}
