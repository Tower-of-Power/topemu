// SPDX-License-Identifier: MPL-2.0
//! Board fetch adapters (spec section 9.2).
//!
//! The chip reads graphics storage only through these pure functions of the
//! board's storage. They take no time input, so a fetch cannot depend on when
//! the chip asks. Each board keeps its own addressing policy inside its adapter:
//! tile-number mask, plane order, the fix store size and any bank selection.
//! The chip substitutes auto-animation and applies the flips and the shrink taps
//! before it asks, so an adapter always sees the final row and column.

/// Read-only graphics fetches of one board.
pub trait Fetch {
    /// The 4-bit pen of one sprite pixel. `tile` is the 20-bit tile number after
    /// auto-animation, `row` and `col` are the final pixel row and column of the
    /// 16 by 16 tile after the flips.
    fn sprite_pen(&self, tile: u32, row: usize, col: usize) -> u16;

    /// The 4-bit pen of one fix pixel. `tile` is the 12-bit tile number of the fix
    /// map cell and `row` and `col` are the pixel row and column of the 8 by 8
    /// tile, 0 to 7. A banked fix store extends this input (I-NG-LSPC2).
    fn fix_pen(&self, tile: u16, row: usize, col: usize) -> u16;

    /// One byte of the 64 KiB shrink lookup, for `table` (the shrink value, 0 to
    /// 255) and `row` (0 to 255).
    fn lookup(&self, table: usize, row: usize) -> u8;
}
