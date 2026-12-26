// SPDX-License-Identifier: MPL-2.0
//! Tile data formats (crate header \[10], `single-source (WSdev)`). Tiles
//! are 8 by 8 dots. Every decoder returns the eight colour indexes of one
//! row, leftmost first.

use super::line::RAM_BYTES;
use crate::map::{TILES_2BPP_BASE, TILES_4BPP_BASE};

/// Layout of the tile bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileFormat {
    /// 16 bytes per tile: per row, plane 0 then plane 1.
    Planar2,
    /// 32 bytes per tile: per row, planes 0 to 3.
    Planar4,
    /// 32 bytes per tile: per row, four bytes of two dots, left dot in the
    /// high nibble.
    Packed4,
}

impl TileFormat {
    /// Bytes of one tile row.
    #[must_use]
    pub const fn row_bytes(self) -> u16 {
        match self {
            Self::Planar2 => 2,
            Self::Planar4 | Self::Packed4 => 4,
        }
    }

    /// Bytes of one tile.
    #[must_use]
    pub const fn tile_bytes(self) -> u16 {
        self.row_bytes() * 8
    }

    /// Address of the first byte of a tile. 2-bit tiles start at `0x2000`
    /// (tiles 512..1023 are the second bank at `0x4000`); 4-bit tiles start
    /// at `0x4000`.
    #[must_use]
    pub const fn tile_address(self, tile: u16) -> u16 {
        let base = match self {
            Self::Planar2 => TILES_2BPP_BASE as u16,
            Self::Planar4 | Self::Packed4 => TILES_4BPP_BASE as u16,
        };
        base.wrapping_add((tile & 0x03FF) * self.tile_bytes())
    }

    /// Address of the bytes of one row of a tile, with the vertical flip
    /// applied.
    #[must_use]
    pub const fn row_address(self, tile: u16, row: u8, vertical_flip: bool) -> u16 {
        let row = if vertical_flip {
            7 - (row & 7)
        } else {
            row & 7
        };
        self.tile_address(tile)
            .wrapping_add(row as u16 * self.row_bytes())
    }
}

/// Decodes a 2-bit planar row. Bit 7 is the leftmost dot.
#[must_use]
pub const fn planar2_row(bytes: [u8; 2]) -> [u8; 8] {
    let mut row = [0; 8];
    let mut dot = 0;
    while dot < 8 {
        let shift = 7 - dot;
        row[dot] = ((bytes[0] >> shift) & 1) | (((bytes[1] >> shift) & 1) << 1);
        dot += 1;
    }
    row
}

/// Decodes a 4-bit planar row. Bit 7 is the leftmost dot.
#[must_use]
pub const fn planar4_row(bytes: [u8; 4]) -> [u8; 8] {
    let mut row = [0; 8];
    let mut dot = 0;
    while dot < 8 {
        let shift = 7 - dot;
        row[dot] = ((bytes[0] >> shift) & 1)
            | (((bytes[1] >> shift) & 1) << 1)
            | (((bytes[2] >> shift) & 1) << 2)
            | (((bytes[3] >> shift) & 1) << 3);
        dot += 1;
    }
    row
}

/// Decodes a 4-bit packed row: each byte is two dots, the left one in the
/// high nibble.
#[must_use]
pub const fn packed4_row(bytes: [u8; 4]) -> [u8; 8] {
    let mut row = [0; 8];
    let mut byte = 0;
    while byte < 4 {
        row[byte * 2] = bytes[byte] >> 4;
        row[byte * 2 + 1] = bytes[byte] & 0x0F;
        byte += 1;
    }
    row
}

/// Applies the horizontal flip to a decoded row.
#[must_use]
pub const fn flip_row(row: [u8; 8]) -> [u8; 8] {
    [
        row[7], row[6], row[5], row[4], row[3], row[2], row[1], row[0],
    ]
}

/// Decodes all 8 rows of one tile from internal RAM into 64 colour indices,
/// row-major, without flips.
#[must_use]
pub fn decode_tile(ram: &[u8; RAM_BYTES], format: TileFormat, tile: u16) -> [u8; 64] {
    let mut pixels = [0u8; 64];
    for row in 0..8u8 {
        let at = format.row_address(tile, row, false);
        let decoded = match format {
            TileFormat::Planar2 => {
                planar2_row([ram[usize::from(at)], ram[usize::from(at.wrapping_add(1))]])
            }
            TileFormat::Planar4 => planar4_row([
                ram[usize::from(at)],
                ram[usize::from(at.wrapping_add(1))],
                ram[usize::from(at.wrapping_add(2))],
                ram[usize::from(at.wrapping_add(3))],
            ]),
            TileFormat::Packed4 => packed4_row([
                ram[usize::from(at)],
                ram[usize::from(at.wrapping_add(1))],
                ram[usize::from(at.wrapping_add(2))],
                ram[usize::from(at.wrapping_add(3))],
            ]),
        };
        let start = usize::from(row) * 8;
        pixels[start..start + 8].copy_from_slice(&decoded);
    }
    pixels
}
