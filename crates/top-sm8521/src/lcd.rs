// SPDX-License-Identifier: MPL-2.0
//! LCD controller: frame layout and shades (crate header, quirks 7, 8).
//!
//! `single-source (MAME)` \[4]. The timing registers are kept and not
//! interpreted: the reference has no confirmed formula (U-4430).

use top_state::Pod;

/// Control bit 7: the display is on.
pub const DISPLAY_ON: u8 = 0x80;
/// Control bit 6: show the second page of video RAM.
pub const SECOND_PAGE: u8 = 0x40;
/// Picture columns, one line of the controller each.
pub const COLUMNS: usize = 200;
/// Picture rows.
pub const ROWS: usize = 160;
/// Bytes of one column: four pixels in a byte.
pub const COLUMN_LEN: usize = ROWS / 4;
/// Bytes between the starts of the two pages.
pub const PAGE_LEN: usize = 0x2000;
/// Bytes of video RAM.
pub const VIDEO_RAM_LEN: usize = 2 * PAGE_LEN;

/// The control register and the two timing registers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Pod)]
pub struct LcdControl {
    /// Display on, page and grey-scale select.
    #[id(1)]
    pub control: u8,
    /// Horizontal size and timing.
    #[id(2)]
    pub horizontal: u8,
    /// Vertical size and blank width.
    #[id(3)]
    pub vertical: u8,
}

impl LcdControl {
    /// The grey level of each two-bit pixel value, from 0, the lightest,
    /// to 4, the darkest. The panel has five drive levels and shows four
    /// of them at a time.
    #[must_use]
    pub const fn levels(self) -> [u8; 4] {
        match (self.control >> 4) & 3 {
            0 => [0, 1, 2, 4],
            3 => [0, 2, 3, 4],
            _ => [0, 1, 3, 4],
        }
    }

    /// The offset in video RAM of the page on screen.
    #[must_use]
    pub const fn page(self) -> usize {
        if self.control & SECOND_PAGE == 0 {
            0
        } else {
            PAGE_LEN
        }
    }

    /// Draw one picture column, top to bottom, as grey levels.
    ///
    /// A column is 40 bytes and the top pixel of each four is in bits
    /// 7..6. With the display off the reference fills the darkest level.
    #[must_use]
    pub fn column(self, video_ram: &[u8; VIDEO_RAM_LEN], column: usize) -> [u8; ROWS] {
        if self.control & DISPLAY_ON == 0 || column >= COLUMNS {
            return [4; ROWS];
        }
        let levels = self.levels();
        let start = self.page() + column * COLUMN_LEN;
        core::array::from_fn(|row| {
            let byte = video_ram[start + row / 4];
            levels[usize::from((byte >> (6 - 2 * (row & 3))) & 3)]
        })
    }
}
