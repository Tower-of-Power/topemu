// SPDX-License-Identifier: MPL-2.0
//! Owned snapshot for the LSPC viewer (T-NEO-DBG3).
//!
//! The session copies it while the panel is open. Nothing here is written back:
//! a peek does not strobe a port, move a bank or advance a counter. Sprite and
//! fix pixels are asked for one tile at a time, so a 4 MiB sprite store is not
//! copied with the view.
//!
//! VRAM words are big-endian, in the chip's word order. `fix_banks` is the bank
//! of each of the 40 by 32 map cells, row then column
//! (`row * LSPC_FIX_COLUMNS + column`). The CD board fills that with zeros.

use alloc::vec::Vec;

/// Sprites the evaluator visits, 1 through this count.
pub const LSPC_SPRITES: usize = 381;
/// Sprites kept on one output line. Later eligible strips are dropped.
pub const LSPC_LINE_LIMIT: u16 = 96;
/// Fix map columns.
pub const LSPC_FIX_COLUMNS: usize = 40;
/// Fix map rows. NTSC displays rows 2 through 29 and PAL displays all rows.
pub const LSPC_FIX_ROWS: usize = 32;
/// Output lines of the 320 by 224 NTSC aperture.
pub const LSPC_VISIBLE_LINES: usize = 224;

/// Where the fix tiles are read from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LspcFixSource {
    /// The cartridge S ROM.
    Cartridge,
    /// The board SFIX ROM.
    Board,
    /// The Neo Geo CD fix RAM.
    Cd,
}

/// How a cartridge recipe banks the fix layer. The CD board is [`Self::None`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LspcFixBanking {
    /// One store, no bank bits.
    None,
    /// One bank for each map row, from the marker words.
    PerLine,
    /// One bank for each map cell.
    PerTile,
}

/// Where sprite tiles are read from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LspcSpriteStore {
    /// The cartridge C image.
    Cartridge,
    /// The Neo Geo CD sprite RAM.
    Cd,
}

/// One cut of the LSPC, owned by the host.
#[allow(clippy::struct_excessive_bools)] // Each flag is an independent latch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LspcView {
    /// Big-endian VRAM words.
    pub vram: Vec<u8>,
    /// Both palette banks, bank 0 first, big-endian colour words.
    pub palette: Vec<u8>,
    pub shadow: bool,
    /// `false` is bank 0.
    pub palette_bank: bool,
    pub video_enabled: bool,
    pub sprites_disabled: bool,
    pub fix_disabled: bool,
    /// 0 to 7.
    pub animation: u8,
    pub animation_divider: u8,
    pub animation_speed: u8,
    pub substitution_disabled: bool,
    /// The mode port's read value at this cut.
    pub mode_read: u16,
    pub beam_line: u16,
    pub beam_dot: u16,
    pub hsync: bool,
    pub vsync: bool,
    pub vblank: bool,
    pub fix_source: LspcFixSource,
    pub fix_banking: LspcFixBanking,
    /// One byte per map cell, row-major, usually [`LSPC_FIX_ROWS`] by [`LSPC_FIX_COLUMNS`].
    pub fix_banks: Vec<u8>,
    pub sprite_store: LspcSpriteStore,
    /// Tiles the sprite browser can ask for.
    pub sprite_tiles: u32,
    /// Tiles in the fix store named by [`Self::fix_source`].
    pub fix_tiles: u32,
}
