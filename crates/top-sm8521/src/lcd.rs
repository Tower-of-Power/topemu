// SPDX-License-Identifier: MPL-2.0
//! LCD controller: frame layout, shades and timing (crate header, quirks
//! 7, 8 and 19).
//!
//! `official` \[2] pp. 34, 37, 38, except where a comment says otherwise.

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

/// Control bit 0: the panel is black when idle, so the levels turn over.
pub const NORMALLY_BLACK: u8 = 0x01;
/// Horizontal register bit 5: 200 dots in a line instead of 160.
pub const WIDE_LINE: u8 = 0x20;
/// Vertical register bit 7: the controller is in the vertical blank.
pub const BLANK: u8 = 0x80;

/// The control register, the two timing registers and the beam.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct LcdControl {
    /// Display on, page and grey-scale select.
    #[id(1)]
    pub control: u8,
    /// Horizontal size and timing.
    #[id(2)]
    pub horizontal: u8,
    /// Vertical size and blank width. Bit 7 is not kept here.
    #[id(3)]
    pub vertical: u8,
    /// The line of the picture, counted into the blank lines.
    #[id(4)]
    line: u32,
    /// Main-oscillator periods since the line started.
    #[id(5)]
    phase: u32,
}

impl LcdControl {
    /// The state after a hardware reset.
    pub const RESET: Self = Self {
        control: 0,
        horizontal: 0,
        vertical: 0,
        line: 0,
        phase: 0,
    };
}

impl LcdControl {
    /// The grey level of each two-bit pixel value, from 0, the lightest,
    /// to 4, the darkest. The panel has five drive levels and shows four
    /// of them at a time.
    ///
    /// The choice of the middle levels is the data sheet's. Which end is
    /// dark is the reference's \[4]: the data sheet names value 0 black.
    /// The reserved code acts like code 1 \[4].
    #[must_use]
    pub fn levels(self) -> [u8; 4] {
        let levels = match (self.control >> 4) & 3 {
            0 => [0, 1, 2, 4],
            3 => [0, 2, 3, 4],
            _ => [0, 1, 3, 4],
        };
        if self.control & NORMALLY_BLACK == 0 {
            levels
        } else {
            levels.map(|level| 4 - level)
        }
    }

    /// Whether a restored state is one the hardware can be in.
    pub(crate) const fn is_valid(&self) -> bool {
        self.vertical & BLANK == 0
            && self.line < self.lines() + self.blank_lines()
            && self.phase < self.line_ticks()
    }

    /// Bytes of a line in video RAM.
    #[must_use]
    pub const fn line_len(self) -> u32 {
        if self.horizontal & WIDE_LINE == 0 {
            40
        } else {
            50
        }
    }

    /// Main-oscillator periods of one line: the line's bytes, times the
    /// controller clock, times the horizontal timing plus one.
    #[must_use]
    pub const fn line_ticks(self) -> u32 {
        let clock = 2 * (((self.control >> 1) & 7) as u32 + 1);
        self.line_len() * clock * ((self.horizontal & 0x1f) as u32 + 1)
    }

    /// Lines with picture. The reserved size code counts as 200 here
    /// (`inferred`).
    #[must_use]
    pub const fn lines(self) -> u32 {
        match (self.vertical >> 4) & 3 {
            0 => 100,
            1 => 160,
            _ => 200,
        }
    }

    /// Lines of the vertical blank. With none, the controller requests no
    /// interrupt.
    #[must_use]
    pub const fn blank_lines(self) -> u32 {
        (self.vertical & 0x0f) as u32
    }

    /// The line now. It is a picture column of this console, and the
    /// blank follows the last one.
    #[must_use]
    pub const fn line(self) -> u32 {
        self.line
    }

    /// Main-oscillator periods elapsed in the current line.
    #[must_use]
    pub const fn phase(self) -> u32 {
        self.phase
    }

    /// The vertical register as it reads, with the blank flag.
    #[must_use]
    pub const fn read_vertical(self) -> u8 {
        if self.line >= self.lines() {
            self.vertical | BLANK
        } else {
            self.vertical
        }
    }

    /// Advance by main-oscillator periods and return how often the blank
    /// began, which requests the interrupt (`inferred`; the data sheet
    /// ties the interrupt to the blank and does not say to its start).
    ///
    /// The beam runs with the display off too, as in the reference.
    pub fn advance(&mut self, ticks: u32) -> u32 {
        let (lines, frame) = (self.lines(), self.lines() + self.blank_lines());
        let elapsed = self.phase + ticks;
        self.phase = elapsed % self.line_ticks();
        // A size that shrank under the beam ends the picture.
        let start = self.line % frame;
        let end = start + elapsed / self.line_ticks();
        self.line = end % frame;
        if self.blank_lines() == 0 {
            return 0;
        }
        let blanks = |line: u32| (line + frame - lines) / frame;
        blanks(end) - blanks(start)
    }

    /// The lines that began in the last `ticks` main-oscillator periods, in
    /// order, as the offset of the start, 1..=`ticks`, and the line.
    ///
    /// Called after [`LcdControl::advance`] with the same `ticks`. When a
    /// register write makes the line shorter than the part already spent,
    /// the lines jumped over have no start and are not given.
    pub fn begun(self, ticks: u32) -> impl Iterator<Item = (u32, u32)> {
        let (length, frame) = (self.line_ticks(), self.lines() + self.blank_lines());
        let count = ticks.saturating_sub(self.phase).div_ceil(length);
        (0..count).rev().map(move |back| {
            let line = (self.line % frame + frame - back % frame) % frame;
            (ticks - self.phase - back * length, line)
        })
    }

    /// Main-oscillator periods until the blank next begins, or `None`
    /// when there is no blank.
    #[must_use]
    pub const fn until_blank(self) -> Option<u32> {
        if self.blank_lines() == 0 {
            return None;
        }
        let (lines, frame) = (self.lines(), self.lines() + self.blank_lines());
        let line = self.line % frame;
        let left = if line < lines {
            lines - line
        } else {
            frame - line + lines
        };
        Some((left * self.line_ticks()).saturating_sub(self.phase))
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
    /// `video_ram` is all [`VIDEO_RAM_LEN`] bytes. A column is 40 bytes and the top pixel of each four is in bits
    /// 7..6. With the display off the reference \[4] fills the darkest
    /// level.
    #[must_use]
    pub fn column(self, video_ram: &[u8], column: usize) -> [u8; ROWS] {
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
