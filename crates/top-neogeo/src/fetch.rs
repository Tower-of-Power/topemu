// SPDX-License-Identifier: MPL-2.0
//! The cartridge board's read-only graphics fetches for the LSPC (LSPC §§9.2 to 9.5).
//!
//! Pure functions of storage with no time input. They live on the board side
//! because the policy is the board's, not the chip's (ADR-0021 sharing rules).
//! Neo Geo CD shares none of it: its own adapter keeps the 15-bit tile mask,
//! the CD plane order and a fixed 128 KiB fix store.
//!
//! # Sprites (§9.3)
//!
//! The sprite tile is the 20-bit number of the chip, addressed in the cartridge
//! C image with the plane order 0, 2, 1, 3 and masked to the next power of two
//! of the populated tile count: a masked number at or above the populated count
//! reads transparent (MAME and `FBNeo`, U-2465). The right half of a tile is its
//! first 64 bytes and the left half its second 64 bytes.
//!
//! # Fix layer (§9.4)
//!
//! The fix source is the board SFIX or the cartridge S ROM, each masked by its
//! size. A cartridge S ROM larger than 128 KiB can be **banked**: the recipe
//! gives a [`FixBank`] type, and the adapter reads the bank bits of each map cell
//! from VRAM words `$7500` to `$75DF` through the view the chip hands it. The
//! bank bits are stored inverted: a stored 0 selects bank 3. The bank adds
//! 4,096 tiles per step. Banking never applies to the board SFIX, and it never
//! applies when S is 128 KiB or smaller, whatever the recipe says.
//!
//! - **Per line** ([`FixBank::PerLine`]): the marker words are walked in pairs,
//!   the flag word at `$7500 + 2i` and the bank word at `$7580 + 2i`. A pair
//!   whose flag word is `$0200` and whose bank word has `$FF` in its high byte
//!   is a switch: it sets the current bank to the low two bits of the bank word
//!   inverted and gives it to two successive map rows. Any other pair gives the
//!   current bank to one row. The bank before the first switch is 3 (MAME and
//!   `FBNeo`; Geolith starts at 0, U-2466). Map row `r` takes entry `r - 2` of the
//!   32-row list.
//! - **Per tile** ([`FixBank::PerTile`]): the word for map column `x` and map row
//!   `r` is at `$7500 + (r - 1) + 32 * (x / 6)`, and the two bits of column `x`
//!   sit at shift `(5 - x % 6) * 2`, the left-most column of the six in bits 11
//!   and 10. The bank is those bits inverted.
//!
//! Which VRAM state a mid-frame write acts on and how many rows a switch covers
//! on hardware are U-2466. The chip asks once per cell per line and reads VRAM
//! at that moment.
//!
//! # Serializer (§9.5)
//!
//! The serializer (PRO-CT0, NEO-ZMC2, NEO-CMC) holds no state that software can
//! see and is a pure transform of the plane order and half order above. A board
//! with the part on the mainboard and a cartridge with its own give the same
//! pixels, so placement is not modelled: the C image is always read through the
//! cartridge arrangement (U-2467).
//!
//! Plane order is not a policy of the chip: Neo Geo CD stores the same four
//! planes in another byte arrangement and feeds them through its own adapter.

use top_cart::neogeo::FixBank;
use top_lspc::{Fetch, FixSample, SpriteSample};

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
    /// The fix bank type of the cartridge recipe, [`FixBank::None`] when the
    /// board SFIX is the source.
    pub banking: FixBank,
}

/// S data larger than this can be banked: four banks of 4,096 tiles.
const BANKABLE_ABOVE: usize = 0x2_0000;
/// First VRAM word of the bank marker words.
const BANK_WORDS: usize = 0x7500;
/// Bytes of one fix bank (4,096 tiles of 32 bytes).
const BANK_BYTES: usize = 0x2_0000;

impl CartridgeFetch<'_> {
    fn banked(&self) -> bool {
        self.banking != FixBank::None && self.fix.len() > BANKABLE_ABOVE
    }
}

/// The bank a per-line recipe gives a map row.
fn per_line_bank(mut vram: impl FnMut(usize) -> u16, row: usize) -> u8 {
    let target = row.saturating_sub(2).min(31);
    let mut bank = 3;
    let mut covered = 0;
    for pair in 0..32 {
        let flag = vram(BANK_WORDS + 2 * pair);
        let word = vram(BANK_WORDS + 0x80 + 2 * pair);
        let switch = flag == 0x0200 && word >> 8 == 0xff;
        if switch {
            bank = (word & 3) as u8 ^ 3;
        }
        covered += if switch { 2 } else { 1 };
        if target < covered {
            break;
        }
    }
    bank
}

/// The bank a per-tile recipe gives one map cell.
fn per_tile_bank(mut vram: impl FnMut(usize) -> u16, column: usize, row: usize) -> u8 {
    let word = vram(BANK_WORDS + row.saturating_sub(1) + 32 * (column / 6));
    ((word >> ((5 - column % 6) * 2)) & 3) as u8 ^ 3
}

impl Fetch for CartridgeFetch<'_> {
    fn sprite_sample(&self, tile: u32, row: usize, col: usize) -> Option<SpriteSample> {
        let tiles = self.sprites.len() / TILE_BYTES;
        let tile = (tile as usize) & (tiles.next_power_of_two() - 1);
        (tile < tiles).then(|| {
            SpriteSample::read(self.sprites, tile * TILE_BYTES, row & 15, col, [0, 2, 1, 3])
        })
    }

    fn select_bank<V: FnMut(usize) -> u16>(&self, vram: V, column: usize, row: usize) -> u8 {
        if !self.banked() {
            return 0;
        }
        match self.banking {
            FixBank::None => 0,
            FixBank::PerLine => per_line_bank(vram, row),
            FixBank::PerTile => per_tile_bank(vram, column, row),
        }
    }

    fn fix_sample(&self, tile: u16, bank: u8, row: usize, col: usize) -> Option<FixSample> {
        if self.fix.is_empty() {
            return None;
        }
        let bank = if self.banked() {
            usize::from(bank & 3)
        } else {
            0
        };
        let base = bank * BANK_BYTES + usize::from(tile & 0x0fff) * 32;
        let mask = |offset| {
            if self.fix.len().is_power_of_two() {
                offset & (self.fix.len() - 1)
            } else {
                offset % self.fix.len()
            }
        };
        let byte = mask(base + FIX_PAIRS[col / 2 % 4] + row);
        Some(FixSample::read(self.fix, mask(base), byte, col))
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
                banking: FixBank::None,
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
            banking: FixBank::None,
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
            banking: FixBank::None,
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
            banking: FixBank::None,
        };
        assert_eq!(fetch.sprite_pen(2, 0, 0), 1);
        assert_eq!(fetch.sprite_pen(3, 0, 0), 0);
        assert_eq!(fetch.sprite_pen(0, 0, 0), 0);
        let empty = CartridgeFetch {
            sprites: &[],
            fix: &[],
            zoom: &[],
            banking: FixBank::None,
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
            banking: FixBank::None,
        };
        let row: alloc::vec::Vec<u16> = (0..8).map(|col| fetch.fix_pen(1, 0, 2, col)).collect();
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
            banking: FixBank::None,
        };
        assert_eq!(fetch.fix_pen(0, 0, 0, 0), 15);
        assert_eq!(fetch.fix_pen(2048, 0, 0, 0), 15, "tile 2048 mirrors tile 0");
        let none = CartridgeFetch {
            sprites: &[],
            fix: &[],
            zoom: &[],
            banking: FixBank::None,
        };
        assert_eq!(none.fix_pen(0, 0, 0, 0), 0);
    }

    #[test]
    fn the_lookup_reads_the_zoom_rom_by_table_and_row() {
        let mut z = vec![0u8; 0x1_0000];
        z[3 * 256 + 9] = 0x5a;
        let fetch = CartridgeFetch {
            sprites: &[],
            fix: &[],
            zoom: &z,
            banking: FixBank::None,
        };
        assert_eq!(fetch.lookup(3, 9), 0x5a);
        assert_eq!(fetch.lookup(300, 0), 0);
    }

    #[test]
    fn a_twenty_bit_tile_number_reaches_a_populated_image() {
        // 8 MiB holds 65,536 tiles, so tile 65,536 exists only in a larger image.
        let mut c = sprites(0x1_0001 + 0xf);
        c[0x1_0000 * TILE_BYTES + 0x40] = 1;
        let fetch = CartridgeFetch {
            sprites: &c,
            fix: &[],
            zoom: &[],
            banking: FixBank::None,
        };
        // 65,537 tiles round to a 131,072-tile mask, so tile 65,536 is its own.
        assert_eq!(fetch.sprite_pen(0x1_0000, 0, 0), 1);
        assert_eq!(fetch.sprite_pen(0, 0, 0), 0);
        assert_eq!(
            fetch.sprite_pen(0x1_0100, 0, 0),
            0,
            "past the populated count"
        );
    }

    fn words(set: &[(usize, u16)]) -> alloc::vec::Vec<u16> {
        let mut vram = vec![0u16; 0x7600];
        for &(index, value) in set {
            vram[index] = value;
        }
        vram
    }

    fn banked(s: &[u8], banking: FixBank) -> CartridgeFetch<'_> {
        CartridgeFetch {
            sprites: &[],
            fix: s,
            zoom: &[],
            banking,
        }
    }

    /// 512 KiB of S in which every tile of bank `n` holds nibble `n + 1`.
    fn banked_s() -> alloc::vec::Vec<u8> {
        let mut s = vec![0u8; 0x8_0000];
        for (bank, chunk) in s.chunks_exact_mut(BANK_BYTES).enumerate() {
            chunk.fill(0x11 * (u8::try_from(bank).unwrap() + 1));
        }
        s
    }

    #[test]
    fn per_line_without_markers_gives_every_row_bank_three() {
        let s = banked_s();
        let fetch = banked(&s, FixBank::PerLine);
        let vram = words(&[]);
        let vram = |i: usize| vram[i];
        for row in 2..30 {
            assert_eq!(fetch.fix_bank(&vram, 0, row), 3, "row {row}");
        }
        assert_eq!(fetch.fix_pen(7, 3, 0, 0), 4, "bank 3 holds nibble 4");
    }

    #[test]
    fn a_per_line_switch_covers_two_rows_and_persists() {
        let s = banked_s();
        let fetch = banked(&s, FixBank::PerLine);
        // Pair 1 switches to stored 3, which is bank 0. Entries 0 and 1 are
        // the plain pair 0 and the first row of the switch.
        let vram = words(&[(0x7500 + 2, 0x0200), (0x7580 + 2, 0xff03)]);
        let vram = |i: usize| vram[i];
        let banks: alloc::vec::Vec<u8> = (2..8).map(|row| fetch.fix_bank(&vram, 5, row)).collect();
        // Entry 0 (row 2) has no switch yet and uses the initial bank 3.
        // Entries 1 and 2 (rows 3 and 4) are the switch pair, bank 0, and the
        // bank persists on the plain pairs after it.
        assert_eq!(banks, [3, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn a_per_line_pair_needs_both_the_flag_and_the_high_byte() {
        let s = banked_s();
        let fetch = banked(&s, FixBank::PerLine);
        for (flag, word) in [(0x0201, 0xff03), (0x0200, 0xfe03), (0x0000, 0xff03)] {
            let vram = words(&[(0x7500, flag), (0x7580, word)]);
            let vram = |i: usize| vram[i];
            assert_eq!(fetch.fix_bank(&vram, 0, 2), 3, "{flag:#x} {word:#x}");
        }
    }

    #[test]
    fn per_tile_reads_the_two_bit_group_of_the_column_inverted() {
        let s = banked_s();
        let fetch = banked(&s, FixBank::PerTile);
        // Row 2, columns 0 to 5 share word $7501. Column 0 is bits 11-10.
        let vram = words(&[(0x7501, 3 << 10)]);
        let vram = |i: usize| vram[i];
        assert_eq!(fetch.fix_bank(&vram, 0, 2), 0);
        assert_eq!(fetch.fix_bank(&vram, 1, 2), 3, "its neighbour is untouched");
        let cleared = words(&[]);
        let cleared = |i: usize| cleared[i];
        assert_eq!(fetch.fix_bank(&cleared, 0, 2), 3);
        // Column 5 is bits 1-0. Column 6 starts the next word, 32 further on.
        let edges = words(&[(0x7501, 1), (0x7501 + 32, 2 << 10)]);
        let edges = |i: usize| edges[i];
        assert_eq!(fetch.fix_bank(&edges, 5, 2), 2);
        assert_eq!(fetch.fix_bank(&edges, 6, 2), 1);
        assert_eq!(fetch.fix_bank(&edges, 39, 29), 3);
    }

    #[test]
    fn the_bank_adds_four_thousand_ninety_six_tiles() {
        let mut s = vec![0u8; 0x8_0000];
        s[2 * BANK_BYTES + 5 * 32 + 0x10] = 0x0a;
        let fetch = banked(&s, FixBank::PerTile);
        assert_eq!(fetch.fix_pen(5, 2, 0, 0), 10);
        assert_eq!(fetch.fix_pen(5, 1, 0, 0), 0);
        assert_eq!(fetch.fix_pen(5, 0, 0, 0), 0);
    }

    #[test]
    fn banking_needs_a_recipe_type_and_more_than_a_plain_s_rom() {
        let big = banked_s();
        let vram = words(&[]);
        let vram = |i: usize| vram[i];
        // No type: the plain map is drawn even for a large S.
        let plain = banked(&big, FixBank::None);
        assert_eq!(plain.fix_bank(&vram, 0, 2), 0);
        assert_eq!(
            plain.fix_pen(0, 3, 0, 0),
            1,
            "a stray bank input is ignored"
        );
        // A type with a 128 KiB S has nothing to bank.
        let small = banked(&big[..BANK_BYTES], FixBank::PerTile);
        assert_eq!(small.fix_bank(&vram, 0, 2), 0);
        assert_eq!(small.fix_pen(0, 3, 0, 0), 1);
    }

    /// Draws one field with the given VRAM words and returns the pen index of
    /// the visible pixel at column 0 of each requested line.
    fn draw(
        fetch: &CartridgeFetch<'_>,
        vram: &[(u16, u16)],
        lines: &[usize],
    ) -> alloc::vec::Vec<u16> {
        use crate::profile::Board;
        use top_lspc::Lspc;
        let grid = Board::Mvs.lspc_grid();
        let mut chip = Lspc::with_grid(grid);
        chip.enable_video(true);
        chip.port_write(4, 1, 0);
        for &(address, word) in vram {
            chip.port_write(0, address, 0);
            chip.port_write(2, word, 0);
        }
        let mut at = 0;
        while at < grid.field() {
            at = chip.next(at);
            chip.service(at, fetch);
            at += 1;
        }
        lines
            .iter()
            .map(|&y| chip.surface().pixel(0, y).unwrap().index & 0xff)
            .collect()
    }

    #[test]
    fn the_chip_draws_a_per_tile_bank_through_the_adapter() {
        let s = banked_s();
        let fetch = banked(&s, FixBank::PerTile);
        // Map cell (column 0, row 2) is the first visible cell. Tile 5, palette 0.
        let cell = (0x7002, 5);
        assert_eq!(draw(&fetch, &[cell], &[0]), [4], "no markers: bank 3");
        assert_eq!(
            draw(&fetch, &[cell, (0x7501, 3 << 10)], &[0]),
            [1],
            "stored 3 is bank 0"
        );
    }

    #[test]
    fn the_chip_draws_a_per_line_bank_that_persists_across_rows() {
        let s = banked_s();
        let fetch = banked(&s, FixBank::PerLine);
        let cells = [(0x7002, 5), (0x7004, 5)];
        assert_eq!(draw(&fetch, &cells, &[0, 16]), [4, 4]);
        let mut vram = cells.to_vec();
        vram.extend([(0x7500, 0x0200), (0x7580, 0xff03)]);
        // The switch covers rows 2 and 3, and the bank holds on row 4.
        assert_eq!(draw(&fetch, &vram, &[0, 16]), [1, 1]);
    }

    #[test]
    fn the_chip_ignores_markers_when_the_recipe_has_no_bank_type() {
        let s = banked_s();
        let fetch = banked(&s, FixBank::None);
        let vram = [(0x7002, 5), (0x7501, 3 << 10)];
        assert_eq!(draw(&fetch, &vram, &[0]), [1], "the plain map reads bank 0");
    }

    #[test]
    fn hit_test_resolves_masked_c_planes_and_holes() {
        let mut c = sprites(3);
        c[320 + 2] = 1;
        let fetch = CartridgeFetch {
            sprites: &c,
            fix: &[],
            zoom: &[],
            banking: FixBank::None,
        };
        let mut chip = top_lspc::Lspc::new();
        for (addr, word) in [(0x8201, 0xf801), (0x8001, 0x0fff), (64, 6), (65, 0x01f0)] {
            chip.port_write(0, addr, 0);
            chip.port_write(2, word, 0);
        }
        chip.select_bank(true);
        chip.palette_word_write(0x24, 0x8abc);
        let hit = chip.hit_test(&fetch, 0, 0).unwrap();
        assert_eq!(hit.winner(), 1);
        let s = &hit.sprites[0];
        assert_eq!(s.fetched, 0xf_0006);
        assert_eq!(
            s.sample.unwrap(),
            SpriteSample {
                tile_base: 256,
                planes: [320, 322, 321, 323],
                bit: 0,
                pen: 2,
            }
        );
        assert!(s.pixel.bank && s.pixel.dark());
        assert_eq!((s.pixel.index, s.pixel.word), (0x12, 0x8abc));
        chip.port_write(0, 64, 0);
        chip.port_write(2, 7, 0);
        let hole = chip.hit_test(&fetch, 0, 0).unwrap();
        assert_eq!(hole.sprites[0].sample, None);
        assert_eq!(hole.winner(), 0);
    }

    #[test]
    fn hit_test_reports_fix_marker_reads_and_physical_nibbles() {
        let s = banked_s();
        let mut chip = top_lspc::Lspc::new();
        for (addr, word) in [
            (0x7002, 5),
            (0x7500, 0x200),
            (0x7580, 0xff01),
            (0x7501, 1 << 10),
        ] {
            chip.port_write(0, addr, 0);
            chip.port_write(2, word, 0);
        }
        for (recipe, markers) in [
            (FixBank::PerLine, vec![(0x7500, 0x200), (0x7580, 0xff01)]),
            (FixBank::PerTile, vec![(0x7501, 1 << 10)]),
        ] {
            let fetch = banked(&s, recipe);
            let hit = chip.hit_test(&fetch, 1, 0).unwrap();
            assert_eq!(hit.winner(), 1);
            let fix = hit.fix.unwrap();
            assert_eq!(fix.markers, markers);
            assert_eq!(fix.bank, 2);
            assert_eq!(
                fix.sample.unwrap(),
                FixSample {
                    tile_base: 0x4_00a0,
                    byte: 0x4_00b0,
                    nibble: 1,
                    pen: 3,
                }
            );
        }
    }

    #[test]
    fn hit_test_uses_active_pal_and_ntsc_apertures() {
        use crate::{profile::Board, variant::TvStandard};
        let fetch = banked(&[], FixBank::None);
        for (tv, first, height) in [(TvStandard::Ntsc, 16, 224), (TvStandard::Pal, 0, 256)] {
            let chip = top_lspc::Lspc::with_grid(Board::Aes.lspc_grid_for(tv));
            assert_eq!(chip.hit_test(&fetch, 0, 0).unwrap().logical_y, first);
            assert_eq!(
                chip.hit_test(&fetch, 319, height - 1).unwrap().logical_y,
                first + height - 1
            );
            assert!(chip.hit_test(&fetch, 320, 0).is_none());
            assert!(chip.hit_test(&fetch, 0, height).is_none());
        }
    }
}
