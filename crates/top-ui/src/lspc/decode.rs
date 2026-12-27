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
use top_host_api::LSPC_SPRITES;

/// One of the 381 sprite strips after the chain is resolved.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Strip {
    pub index: u16,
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
    let mut x = 0_usize;
    let mut width = 0_usize;
    let mut y = 0_usize;
    let mut height = 0_usize;
    let mut v_shrink = 0_u8;
    let mut head: Option<u16> = None;
    for index in 1..=LSPC_SPRITES {
        let control = word(vram, 0x8200 + index);
        let shrink = word(vram, 0x8000 + index);
        let sticky = control & 0x40 != 0;
        let h_shrink = u8::try_from((shrink >> 8) & 15).unwrap_or(0);
        let kept = usize::from(h_shrink) + 1;
        let (resolved_x, resolved_y, resolved_h, resolved_v, chain_from) = if sticky {
            ((x + width) & 511, y, height, v_shrink, head)
        } else {
            let next_x = usize::from(word(vram, 0x8400 + index) >> 7);
            y = (512 - usize::from(control >> 7)) & 511;
            height = usize::from(control & 63);
            v_shrink = u8::try_from(shrink & 255).unwrap_or(0);
            head = u16::try_from(index).ok();
            (next_x, y, height, v_shrink, None)
        };
        x = resolved_x;
        width = kept;
        rows.push(Strip {
            index: u16::try_from(index).unwrap_or(u16::MAX),
            sticky,
            chain_from,
            x: u16::try_from(resolved_x).unwrap_or(0),
            y: u16::try_from(resolved_y).unwrap_or(0),
            height: u8::try_from(resolved_h).unwrap_or(0),
            h_shrink,
            v_shrink: resolved_v,
            width: u8::try_from(kept).unwrap_or(0),
        });
    }
    rows
}

/// LSPCMODE bit 3 selects the full PAL map or the central NTSC rows (§9.7).
#[must_use]
pub fn visible_lines(mode_read: u16) -> std::ops::Range<usize> {
    if mode_read & 8 != 0 { 0..256 } else { 16..240 }
}

/// Eligible strips on each output line, including those past 96.
#[must_use]
pub fn line_counts(rows: &[Strip], mode_read: u16) -> Vec<u16> {
    let lines = visible_lines(mode_read);
    let mut counts = Vec::with_capacity(lines.len());
    for logical_y in lines {
        let mut eligible = 0_u16;
        for strip in rows {
            let relative = (512 + logical_y - usize::from(strip.y)) & 511;
            if relative < 16 * usize::from(strip.height) {
                eligible = eligible.saturating_add(1);
            }
        }
        counts.push(eligible);
    }
    counts
}

#[must_use]
pub fn describe_strip(strip: &Strip) -> String {
    let chain = match (strip.sticky, strip.chain_from) {
        (true, Some(from)) => format!("sticky from {from}"),
        (true, None) => "sticky (no head)".to_owned(),
        (false, _) => "chain head".to_owned(),
    };
    format!(
        "Sprite {index} {chain}  X {x}  Y {y}  height {height}  H-shrink {h} ({width} px)  V-shrink {v}",
        index = strip.index,
        x = strip.x,
        y = strip.y,
        height = strip.height,
        h = strip.h_shrink,
        width = strip.width,
        v = strip.v_shrink,
    )
}

#[must_use]
pub fn describe_line(line: u16, count: u16) -> String {
    if count > 96 {
        format!("Line {line}: {count} sprites, past the 96 limit")
    } else {
        format!("Line {line}: {count} sprites, within the 96 limit")
    }
}

/// The tile a sprite row fetches after auto-animation, and the attribute bits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpriteRow {
    pub programmed: u32,
    pub fetched: u32,
    pub palette: u8,
    /// Bit 0 horizontal flip, bit 1 vertical flip, bit 2 eight-frame, bit 3 four-frame.
    flags: u8,
}

impl SpriteRow {
    #[must_use]
    pub const fn horizontal_flip(self) -> bool {
        self.flags & 1 != 0
    }
    #[must_use]
    pub const fn vertical_flip(self) -> bool {
        self.flags & 2 != 0
    }
    #[must_use]
    pub const fn eight_frame(self) -> bool {
        self.flags & 4 != 0
    }
    #[must_use]
    pub const fn four_frame(self) -> bool {
        self.flags & 8 != 0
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
    let base = usize::from(index) * 64 + row * 2;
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
    let mut flags = 0;
    if attr & 1 != 0 {
        flags |= 1;
    }
    if attr & 2 != 0 {
        flags |= 2;
    }
    if eight_frame {
        flags |= 4;
    }
    if four_frame {
        flags |= 8;
    }
    SpriteRow {
        programmed: u32::from(programmed) | (u32::from((attr >> 4) & 15) << 16),
        fetched: u32::from(low) | (u32::from((attr >> 4) & 15) << 16),
        palette: u8::try_from(attr >> 8).unwrap_or(0),
        flags,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FixCell {
    pub column: u8,
    pub row: u8,
    pub tile: u16,
    pub palette: u8,
    pub bank: u8,
}

#[must_use]
pub fn fix_cell(vram: &[u8], banks: &[u8], column: usize, row: usize) -> FixCell {
    let cell = word(vram, 0x7000 + column * 32 + row);
    let bank = banks.get(row * 40 + column).copied().unwrap_or(0);
    FixCell {
        column: u8::try_from(column).unwrap_or(0),
        row: u8::try_from(row).unwrap_or(0),
        tile: cell & 0x0fff,
        palette: u8::try_from(cell >> 12).unwrap_or(0),
        bank,
    }
}

#[must_use]
pub fn describe_fix(cell: FixCell) -> String {
    format!(
        "Column {column} row {row} tile ${tile:04X} palette {palette} bank {bank}",
        column = cell.column,
        row = cell.row,
        tile = cell.tile,
        palette = cell.palette,
        bank = cell.bank,
    )
}

/// One palette colour word. Bank 0 is the first 8 KiB.
#[must_use]
pub fn palette_word(palette: &[u8], bank: bool, index: usize) -> u16 {
    let at = usize::from(bank) * 0x2000 + index * 2;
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

#[must_use]
pub fn describe_pen(bank: bool, palette: u8, pen: u8, word: u16, shadow: bool) -> String {
    let mut text = format!(
        "Bank {bank} palette {palette} pen {pen} ${word:04X}",
        bank = usize::from(bank),
    );
    if dark(word) {
        text.push_str(" dark");
    }
    if shadow {
        text.push_str(", shadow");
    }
    text
}

fn word(vram: &[u8], index: usize) -> u16 {
    let at = index * 2;
    vram.get(at..at + 2)
        .map_or(0xffff, |pair| u16::from_be_bytes([pair[0], pair[1]]))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(describe_strip(&rows[1]).contains("sticky from 1"));
    }

    #[test]
    fn a_leading_sticky_sprite_covers_no_line() {
        let mut vram = vec![0; 0x8800 * 2];
        put(&mut vram, 0x8201, 0x40 | 32);
        let rows = strips(&vram);
        assert_eq!(rows[0].height, 0);
        assert_eq!(line_counts(&rows, 0)[0], 0);
        assert!(describe_strip(&rows[0]).contains("sticky (no head)"));
    }

    #[test]
    fn ninety_seven_covering_sprites_pass_the_limit_on_the_first_sixteen_lines() {
        let counts = line_counts(&strips(&covering(97)), 0);
        assert_eq!(counts[0], 97);
        assert_eq!(counts[15], 97);
        assert_eq!(counts[16], 0);
        assert_eq!(
            describe_line(0, counts[0]),
            "Line 0: 97 sprites, past the 96 limit"
        );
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
    fn auto_animation_replaces_only_the_enabled_low_bits() {
        let vram = covering(1);
        let row = sprite_row(&vram, 1, 0, 3, false);
        assert!(row.eight_frame());
        assert_eq!(row.programmed & 7, 0);
        assert_eq!(row.fetched & 7, 3);
        let held = sprite_row(&vram, 1, 0, 3, true);
        assert_eq!(held.fetched, held.programmed);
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
        assert!(describe_pen(false, 0, 1, 0x8f00, true).contains("dark"));
    }
}
