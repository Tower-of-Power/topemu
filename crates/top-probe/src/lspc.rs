// SPDX-License-Identifier: MPL-2.0
//! Read the LSPC snapshot the way the picture is built.
//!
//! Chains, positions and the per-line count follow the chip spec
//! (`crates/top-lspc/src/lib.rs`, §§2.2 and 2.4). A sticky strip inherits Y,
//! height and vertical shrink from the last chain head. Its X is the previous
//! strip's X plus that strip's shrunken width, modulo 512. Sprite 1 with the
//! sticky bit and no predecessor inherits height 0, so it covers no line.
//! Sprites 1 through 381 are visited in order. A strip is on a line when its
//! relative row is strictly less than 16 times its height. The count is every
//! such strip; the picture keeps the first 96.
//!
//! Colour words use the same digital packing as the chip, and the same
//! presentation factors as the Neo Geo CD picture (`crates/top-session/src/ngcd_video.rs`,
//! revision 1): dark is 3/4 and shadow is 1/2, applied independently.
use alloc::vec::Vec;
use top_host_api::{LSPC_FIX_COLUMNS, LSPC_FIX_ROWS, LSPC_LINE_LIMIT, LSPC_SPRITES};

/// Tile and attribute word pairs in one SCB1 strip.
pub const SPRITE_ROWS: usize = 32;
/// Colour words per palette bank.
pub const PALETTE_WORDS: usize = 4096;

/// One of the 381 sprite strips after the chain is resolved.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Strip {
    pub index: u16,
    /// Original control words, including ignored bits on sticky strips.
    pub scb2: u16,
    pub scb3: u16,
    pub scb4: u16,
    pub sticky: bool,
    /// The chain head this strip inherits from. `None` for a chain head, and for a sticky strip with no predecessor.
    pub chain_from: Option<u16>,
    pub x: u16,
    pub y: u16,
    pub height: u8,
    /// Horizontal shrink code, 0 to 15. The kept width is this plus one.
    pub h_shrink: u8,
    pub v_shrink: u8,
    pub width: u8,
}

/// Resolve every strip. A short VRAM reads as `$FFFF`, which is what the chip
/// returns past the end of the store.
#[must_use]
pub fn strips(vram: &[u8]) -> Vec<Strip> {
    let mut rows = Vec::with_capacity(LSPC_SPRITES);
    let mut x = 0;
    let mut width = 0;
    let mut y = 0;
    let mut height = 0;
    let mut v_shrink = 0;
    let mut head = None;
    for index in 1..=LSPC_SPRITES {
        let scb2 = word(vram, 0x8000 + index);
        let scb3 = word(vram, 0x8200 + index);
        let scb4 = word(vram, 0x8400 + index);
        let index = u16::try_from(index).unwrap_or(u16::MAX);
        let sticky = scb3 & 0x40 != 0;
        let h_shrink = scb2.to_be_bytes()[0] & 15;
        if sticky {
            x = (x + u16::from(width)) & 511;
        } else {
            x = scb4 >> 7;
            y = (512 - (scb3 >> 7)) & 511;
            height = scb3.to_le_bytes()[0] & 63;
            v_shrink = scb2.to_le_bytes()[0];
            head = Some(index);
        }
        width = h_shrink + 1;
        rows.push(Strip {
            index,
            scb2,
            scb3,
            scb4,
            sticky,
            chain_from: if sticky { head } else { None },
            x,
            y,
            height,
            h_shrink,
            v_shrink,
            width,
        });
    }
    rows
}

/// LSPCMODE bit 3 selects the full PAL map or the central NTSC rows (§9.7).
#[must_use]
pub fn visible_lines(mode_read: u16) -> core::ops::Range<usize> {
    if mode_read & 8 != 0 { 0..256 } else { 16..240 }
}

fn eligible(rows: &[Strip], logical_y: usize) -> impl Iterator<Item = u16> + '_ {
    rows.iter().filter_map(move |strip| {
        let relative = logical_y.wrapping_sub(usize::from(strip.y)) & 511;
        (relative < 16 * usize::from(strip.height)).then_some(strip.index)
    })
}

/// Eligible strips on each output line, including those past 96.
#[must_use]
pub fn line_counts(rows: &[Strip], mode_read: u16) -> Vec<u16> {
    visible_lines(mode_read)
        .map(|y| u16::try_from(eligible(rows, y).count()).unwrap_or(u16::MAX))
        .collect()
}

/// Strip indices kept and dropped by the evaluator, in visit order.
/// The caller supplies a logical Y coordinate, including the aperture offset.
#[must_use]
pub fn line_strips(rows: &[Strip], logical_y: usize) -> (Vec<u16>, Vec<u16>) {
    let mut indices = eligible(rows, logical_y);
    let kept = indices
        .by_ref()
        .take(usize::from(LSPC_LINE_LIMIT))
        .collect();
    (kept, indices.collect())
}

/// The tile a sprite row fetches after auto-animation, and the attribute bits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpriteRow {
    pub programmed: u32,
    pub fetched: u32,
    pub palette: u8,
    /// Raw tile and attribute words in VRAM order.
    pub scb1: [u16; 2],
}

impl SpriteRow {
    #[must_use]
    pub const fn horizontal_flip(self) -> bool {
        self.scb1[1] & 1 != 0
    }
    #[must_use]
    pub const fn vertical_flip(self) -> bool {
        self.scb1[1] & 2 != 0
    }
    #[must_use]
    pub const fn eight_frame(self) -> bool {
        self.scb1[1] & 8 != 0
    }
    #[must_use]
    pub const fn four_frame(self) -> bool {
        self.scb1[1] & 4 != 0
    }
}

#[must_use]
pub fn sprite_row(
    vram: &[u8],
    index: u16,
    row: usize,
    counter: u8,
    substitution_disabled: bool,
) -> SpriteRow {
    let base = (usize::from(index) * SPRITE_ROWS + row) * 2;
    let programmed = word(vram, base);
    let attr = word(vram, base + 1);
    let eight_frame = attr & 8 != 0;
    let four_frame = attr & 4 != 0;
    let mask = if substitution_disabled {
        0
    } else if eight_frame {
        7
    } else if four_frame {
        3
    } else {
        0
    };
    let low = (programmed & !mask) | (u16::from(counter) & mask);
    SpriteRow {
        programmed: u32::from(programmed) | (u32::from((attr >> 4) & 15) << 16),
        fetched: u32::from(low) | (u32::from((attr >> 4) & 15) << 16),
        palette: u8::try_from(attr >> 8).unwrap_or(0),
        scb1: [programmed, attr],
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FixCell {
    pub column: u8,
    pub row: u8,
    pub word: u16,
    pub tile: u16,
    pub palette: u8,
    pub bank: u8,
}

#[must_use]
pub fn fix_cell(vram: &[u8], banks: &[u8], column: usize, row: usize) -> FixCell {
    let cell = word(vram, 0x7000 + column * LSPC_FIX_ROWS + row);
    let bank = banks
        .get(row * LSPC_FIX_COLUMNS + column)
        .copied()
        .unwrap_or(0);
    FixCell {
        column: u8::try_from(column).unwrap_or(0),
        row: u8::try_from(row).unwrap_or(0),
        word: cell,
        tile: cell & 0x0fff,
        palette: u8::try_from(cell >> 12).unwrap_or(0),
        bank,
    }
}

/// One palette colour word. Bank 0 is the first 8 KiB.
/// Missing words and indices outside the selected bank return zero.
#[must_use]
pub fn palette_word(palette: &[u8], bank: bool, index: usize) -> u16 {
    if index >= PALETTE_WORDS {
        return 0;
    }
    let at = (usize::from(bank) * PALETTE_WORDS + index) * 2;
    palette
        .get(at..at + 2)
        .map_or(0, |pair| u16::from_be_bytes([pair[0], pair[1]]))
}

#[must_use]
pub fn rgb5(word: u16) -> [u8; 3] {
    let [hi, lo] = word.to_be_bytes();
    [
        ((hi & 15) << 1) | ((hi >> 6) & 1),
        ((lo >> 4) << 1) | ((hi >> 5) & 1),
        ((lo & 15) << 1) | ((hi >> 4) & 1),
    ]
}

#[must_use]
pub const fn dark(word: u16) -> bool {
    word & 0x8000 != 0
}

/// 8-bit channels after dark and shadow. Pen values are 0 to 31.
#[must_use]
pub fn present(word: u16, shadow: bool) -> [u8; 3] {
    let dark_factor = if dark(word) { 3 } else { 4 };
    let shadow_factor = if shadow { 1 } else { 2 };
    rgb5(word).map(|channel| {
        u8::try_from(u32::from(channel) * 255 * dark_factor * shadow_factor / (31 * 8)).unwrap_or(0)
    })
}

fn word(vram: &[u8], index: usize) -> u16 {
    let at = index * 2;
    vram.get(at..at + 2)
        .map_or(0xffff, |pair| u16::from_be_bytes([pair[0], pair[1]]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn put(vram: &mut [u8], index: usize, value: u16) {
        let at = index * 2;
        vram[at..at + 2].copy_from_slice(&value.to_be_bytes());
    }

    fn covering(count: usize) -> Vec<u8> {
        let mut vram = vec![0; 0x8800 * 2];
        for index in 1..=count {
            let control = if index == 1 { (0x1f0 << 7) | 1 } else { 0x40 };
            put(&mut vram, 0x8200 + index, control);
            let shrink = if index == 2 { 7 << 8 } else { 15 << 8 };
            put(&mut vram, 0x8000 + index, shrink);
            if index == 1 {
                put(&mut vram, 0x8400 + index, 32 << 7);
                put(&mut vram, index * 64, 0x0010);
                put(&mut vram, index * 64 + 1, 0x0108);
            }
        }
        vram
    }

    #[test]
    fn a_sticky_chain_inherits_y_and_adds_the_previous_width() {
        let rows = strips(&covering(2));
        assert_eq!(rows[0].x, 32);
        assert_eq!(rows[0].y, 16);
        assert_eq!(rows[0].height, 1);
        assert!(!rows[0].sticky);
        assert_eq!(rows[1].chain_from, Some(1));
        assert!(rows[1].sticky);
        assert_eq!(
            (rows[1].x, rows[1].y, rows[1].height, rows[1].width),
            (48, 16, 1, 8)
        );
    }

    #[test]
    fn a_leading_sticky_sprite_covers_no_line() {
        let mut vram = vec![0; 0x8800 * 2];
        put(&mut vram, 0x8201, 0x40 | 32);
        let rows = strips(&vram);
        assert_eq!(rows[0].chain_from, None);
        assert_eq!(rows[0].height, 0);
        assert_eq!(line_counts(&rows, 0)[0], 0);
    }

    #[test]
    fn ninety_seven_covering_sprites_pass_the_limit_on_the_first_sixteen_lines() {
        let counts = line_counts(&strips(&covering(97)), 0);
        assert_eq!(counts[0], 97);
        assert_eq!(counts[15], 97);
        assert_eq!(counts[16], 0);
        let (kept, dropped) = line_strips(&strips(&covering(97)), 16);
        assert_eq!(kept, (1..=96).collect::<Vec<_>>());
        assert_eq!(dropped, [97]);
    }

    #[test]
    fn pal_chart_includes_both_borders_around_the_ntsc_picture() {
        let mut vram = covering(97);
        put(&mut vram, 0x8200 + 98, 1); // Y = 0
        put(&mut vram, 0x8200 + 99, ((512 - 240) << 7) | 1);
        let rows = strips(&vram);
        let ntsc = line_counts(&rows, 0x8007);
        let pal = line_counts(&rows, 0x800f);
        assert_eq!((ntsc.len(), pal.len()), (224, 256));
        assert_eq!(&pal[..16], &[1; 16]);
        assert_eq!(&pal[16..240], ntsc.as_slice());
        assert_eq!(pal[16], 97);
        assert_eq!(&pal[240..], &[1; 16]);
    }

    #[test]
    fn sticky_position_wraps_and_preserves_ignored_control_words() {
        let mut vram = covering(2);
        put(&mut vram, 0x8401, 508 << 7);
        put(&mut vram, 0x8201, (4 << 7) | 1); // Y = 508
        put(&mut vram, 0x8001, 0x0fba);
        put(&mut vram, 0x8402, 0x1234);
        let rows = strips(&vram);
        let strip = rows[1];
        assert_eq!((strip.x, strip.y, strip.v_shrink), (12, 508, 0xba));
        assert_eq!((strip.scb2, strip.scb3, strip.scb4), (0x0700, 0x40, 0x1234));
        assert_eq!(line_strips(&rows, 11).0, [1, 2]);
        assert!(line_strips(&rows, 12).0.is_empty());
    }

    #[test]
    fn auto_animation_replaces_only_the_enabled_low_bits() {
        let mut vram = covering(1);
        put(&mut vram, 126, 0x000d);
        for (attr, expected) in [(0x23ab, 0xa000b), (0x23a7, 0xa000f), (0x23af, 0xa000b)] {
            put(&mut vram, 127, attr);
            let row = sprite_row(&vram, 1, 31, 3, false);
            assert_eq!(row.scb1, [0x000d, attr]);
            assert_eq!(
                (row.programmed, row.fetched, row.palette),
                (0xa000d, expected, 0x23)
            );
            assert!(row.horizontal_flip() && row.vertical_flip());
            assert_eq!(row.eight_frame(), attr & 8 != 0);
            assert_eq!(row.four_frame(), attr & 4 != 0);
            let held = sprite_row(&vram, 1, 31, 3, true);
            assert_eq!(held.fetched, held.programmed);
        }
    }

    #[test]
    fn fix_map_and_bank_table_use_opposite_strides() {
        let mut vram = covering(0);
        let mut banks = vec![0; 40 * 32];
        put(&mut vram, 0x7000 + 5 * 32 + 3, 0xc123);
        banks[3 * 40 + 5] = 2;
        let cell = fix_cell(&vram, &banks, 5, 3);
        assert_eq!(
            (cell.word, cell.tile, cell.palette, cell.bank),
            (0xc123, 0x123, 12, 2)
        );
    }

    #[test]
    fn palette_banks_keep_independent_big_endian_words() {
        let mut palette = vec![0; 0x4000];
        put(&mut palette, 0xfff, 0x4f00);
        put(&mut palette, 0x1000, 0x100f);
        put(&mut palette, 0x1fff, 0x20f0);
        assert_eq!(palette_word(&palette, false, 4095), 0x4f00);
        assert_eq!(palette_word(&palette, false, 4096), 0);
        assert_eq!(palette_word(&palette, true, 0), 0x100f);
        assert_eq!(palette_word(&palette, true, 4095), 0x20f0);
        assert_eq!(palette_word(&palette, true, usize::MAX), 0);
    }

    #[test]
    fn dark_and_shadow_match_the_picture_projection() {
        // $4F00 is (31,0,0) with dark clear: full red. $8F00 is (30,0,0,1), not
        // the channel-31 dark red of $4F00|$8000 ($CF00). Bit 14 is the low red
        // bit, so setting only bit 15 drops red from 31 to 30. The picture
        // fixture's 191 and 95 are that channel-31 word (LSPC §4; ngcd_video
        // revision 1). $20F0 with shadow is green 31 at half.
        assert_eq!(present(0x4f00, false), [255, 0, 0]);
        assert_eq!(present(0x8f00, false), [185, 0, 0]);
        assert_eq!(present(0x8f00, true), [92, 0, 0]);
        assert_eq!(present(0x20f0, true), [0, 127, 0]);
    }
}
