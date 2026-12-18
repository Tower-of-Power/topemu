// SPDX-License-Identifier: MPL-2.0
//! The cartridge board's read-only graphics fetches for the LSPC (LSPC §§9.2 to 9.4).
//!
//! Three pure functions of storage with no time input. The sprite tile is the
//! 20-bit number of the chip, addressed in the cartridge C image with the
//! plane order 0, 2, 1, 3 and masked to the next power of two of the populated
//! tile count: a masked number at or above the populated count reads
//! transparent (MAME and `FBNeo`, U-2465). The fix source is the board SFIX
//! or the cartridge S ROM, each masked by its size. Banked fix (S larger than
//! 128 KiB) and its three bank types belong to I-NG-LSPC2 (#877). Until then a
//! larger S shows its first four thousand tiles.

use top_lspc::Fetch;

/// Byte offset of each pixel pair of a fix tile row (LSPC §3).
const FIX_PAIRS: [usize; 4] = [0x10, 0x18, 0, 8];
/// Bytes of one sprite tile.
const TILE_BYTES: usize = 128;

/// Borrowed graphics storage of one cartridge console.
#[derive(Clone, Copy, Debug)]
pub struct CartridgeFetch<'a> {
    /// Cartridge C image, 128 bytes per tile.
    pub sprites: &'a [u8],
    /// The fix source in effect: the cartridge S ROM or the board SFIX.
    pub fix: &'a [u8],
    /// The 64 KiB Y-zoom lookup (L0).
    pub zoom: &'a [u8],
}

impl Fetch for CartridgeFetch<'_> {
    fn sprite_pen(&self, tile: u32, row: usize, col: usize) -> u16 {
        let tiles = self.sprites.len() / TILE_BYTES;
        if tiles == 0 {
            return 0;
        }
        let tile = (tile as usize) & (tiles.next_power_of_two() - 1);
        if tile >= tiles {
            return 0;
        }
        let half = if col < 8 { 0x40 } else { 0 };
        let offset = tile * TILE_BYTES + half + (row & 15) * 4;
        let planes = &self.sprites[offset..offset + 4];
        let bit = col & 7;
        let plane = |index: usize| u16::from((planes[index] >> bit) & 1);
        plane(0) | (plane(2) << 1) | (plane(1) << 2) | (plane(3) << 3)
    }

    fn fix_pen(&self, tile: u16, row: usize, col: usize) -> u16 {
        if self.fix.is_empty() {
            return 0;
        }
        let offset = usize::from(tile & 0x0fff) * 32 + FIX_PAIRS[col / 2 % 4] + row;
        let index = if self.fix.len().is_power_of_two() {
            offset & (self.fix.len() - 1)
        } else {
            offset % self.fix.len()
        };
        u16::from((self.fix[index] >> (4 * (col % 2))) & 15)
    }

    fn lookup(&self, table: usize, row: usize) -> u8 {
        self.zoom.get(table * 256 + row).copied().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn sprites(tiles: usize) -> alloc::vec::Vec<u8> {
        vec![0; tiles * TILE_BYTES]
    }

    #[test]
    fn plane_bytes_feed_pen_bits_zero_two_one_three() {
        let mut c = sprites(4);
        // Left half row 0 is at +0x40. Pixel 0 takes bit 0 of each plane byte.
        for (plane, pen) in [(0, 1), (1, 4), (2, 2), (3, 8)] {
            c.fill(0);
            c[0x40 + plane] = 1;
            let fetch = CartridgeFetch {
                sprites: &c,
                fix: &[],
                zoom: &[],
            };
            assert_eq!(fetch.sprite_pen(0, 0, 0), pen, "plane {plane}");
            assert_eq!(fetch.sprite_pen(0, 0, 1), 0);
        }
    }

    #[test]
    fn the_right_half_is_the_first_half_of_the_tile_and_bit_i_is_pixel_i() {
        let mut c = sprites(2);
        c[4 * 3] = 0x80; // Right half, row 3, plane 0, bit 7 = pixel 15.
        c[0x40 + 4 * 3 + 1] = 0x10; // Left half, row 3, plane 1, bit 4 = pixel 4.
        let fetch = CartridgeFetch {
            sprites: &c,
            fix: &[],
            zoom: &[],
        };
        assert_eq!(fetch.sprite_pen(0, 3, 15), 1);
        assert_eq!(fetch.sprite_pen(0, 3, 4), 4);
        assert_eq!(fetch.sprite_pen(0, 3, 8), 0);
    }

    #[test]
    fn the_tile_number_mirrors_for_a_power_of_two_image() {
        let mut c = sprites(4);
        c[3 * TILE_BYTES + 0x40] = 1;
        let fetch = CartridgeFetch {
            sprites: &c,
            fix: &[],
            zoom: &[],
        };
        assert_eq!(fetch.sprite_pen(3, 0, 0), 1);
        // 20-bit tile 0x10003 mirrors to tile 3 in a 4-tile image.
        assert_eq!(fetch.sprite_pen(0x1_0003, 0, 0), 1);
    }

    #[test]
    fn an_unpopulated_tile_of_a_non_power_of_two_image_is_transparent() {
        let mut c = sprites(3);
        c[2 * TILE_BYTES + 0x40] = 1;
        let fetch = CartridgeFetch {
            sprites: &c,
            fix: &[],
            zoom: &[],
        };
        assert_eq!(fetch.sprite_pen(2, 0, 0), 1);
        assert_eq!(fetch.sprite_pen(3, 0, 0), 0);
        assert_eq!(fetch.sprite_pen(0, 0, 0), 0);
        let empty = CartridgeFetch {
            sprites: &[],
            fix: &[],
            zoom: &[],
        };
        assert_eq!(empty.sprite_pen(5, 0, 0), 0);
    }

    #[test]
    fn the_fix_tile_stores_two_pixels_per_byte_in_the_column_order() {
        let mut s = vec![0u8; 64];
        // Tile 1, row 2: byte columns $10, $18, $00, $08 hold pixel pairs 0-1, 2-3, 4-5, 6-7.
        s[32 + 0x10 + 2] = 0x21;
        s[32 + 0x18 + 2] = 0x43;
        s[32 + 2] = 0x65;
        s[32 + 8 + 2] = 0x87;
        let fetch = CartridgeFetch {
            sprites: &[],
            fix: &s,
            zoom: &[],
        };
        let row: alloc::vec::Vec<u16> = (0..8).map(|col| fetch.fix_pen(1, 2, col)).collect();
        assert_eq!(row, [1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn a_small_fix_rom_mirrors_and_an_absent_one_is_transparent() {
        let mut s = vec![0u8; 0x1_0000];
        s[0x10] = 0x0f;
        let fetch = CartridgeFetch {
            sprites: &[],
            fix: &s,
            zoom: &[],
        };
        assert_eq!(fetch.fix_pen(0, 0, 0), 15);
        assert_eq!(fetch.fix_pen(2048, 0, 0), 15, "tile 2048 mirrors tile 0");
        let none = CartridgeFetch {
            sprites: &[],
            fix: &[],
            zoom: &[],
        };
        assert_eq!(none.fix_pen(0, 0, 0), 0);
    }

    #[test]
    fn the_lookup_reads_the_zoom_rom_by_table_and_row() {
        let mut z = vec![0u8; 0x1_0000];
        z[3 * 256 + 9] = 0x5a;
        let fetch = CartridgeFetch {
            sprites: &[],
            fix: &[],
            zoom: &z,
        };
        assert_eq!(fetch.lookup(3, 9), 0x5a);
        assert_eq!(fetch.lookup(300, 0), 0);
    }
}
