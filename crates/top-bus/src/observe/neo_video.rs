// SPDX-License-Identifier: MPL-2.0
//! Optional receipts for the two LSPC line buffers. Physical offsets are
//! normalized store bytes. VRAM addresses are word indices.

use alloc::vec::Vec;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NeoSpriteFetch {
    pub x: usize,
    pub strip: usize,
    pub slot: usize,
    pub scb1: [u16; 2],
    pub programmed: u32,
    pub fetched: u32,
    pub row: usize,
    pub column: usize,
    pub tile_base: usize,
    pub planes: [usize; 4],
    pub bit: usize,
    pub index: u16,
}

pub struct NeoPreparation {
    pub logical_y: usize,
    pub cartridge: Option<usize>,
    pub bank: bool,
    /// SCB2–4 by strip, including intermediate widths for sticky strips.
    pub controls: Vec<[u16; 3]>,
    pub sprites: Vec<NeoSpriteFetch>,
}

pub struct NeoFixCell {
    pub word: u16,
    pub bank: u8,
    pub markers: Vec<(usize, u16)>,
    /// Tile base, physical byte and nibble for each opaque column.
    pub samples: [Option<(usize, usize, usize)>; 8],
}

pub struct NeoPublication {
    pub y: usize,
    pub logical_y: usize,
    pub cartridge: Option<usize>,
    pub board_fix: bool,
    pub shadow: bool,
    pub cells: Vec<NeoFixCell>,
    /// Bank, index and word as written to the picture.
    pub colors: Vec<(bool, u16, u16)>,
}

pub struct NeoVideoLine {
    pub buffer: usize,
    pub publish: Option<NeoPublication>,
    pub prepare: Option<NeoPreparation>,
    pub cleared: bool,
}
