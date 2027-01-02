// SPDX-License-Identifier: MPL-2.0
//! The position of the display inside its field ([`crate::board`], notes 4
//! to 7).

use top_psx_gpu::Display;
use top_state::Pod;
use top_time::PsxTimebase;

use crate::{VideoStandard, clock::DOT_DIVIDERS};

/// Video clocks of the horizontal blank (board note 4).
const BLANK_CLOCKS: u64 = 200;
/// Display mode bits.
const MODE_PAL: u8 = 1 << 3;
const MODE_INTERLACE: u8 = 1 << 5;
const MODE_368: u8 = 1 << 6;

/// What changed at a blanking edge.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Edges {
    /// The new level of the horizontal blank, if it changed.
    pub horizontal: Option<bool>,
    /// The new level of the vertical blank, if it changed.
    pub vertical: Option<bool>,
}

/// A field.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct FieldFacts {
    /// Tick of its start.
    #[id(1)]
    pub start: u64,
    #[id(2)]
    pub lines: u16,
    /// The field bit of the graphics chip.
    #[id(3)]
    pub odd: bool,
    #[id(4)]
    pub interlaced: bool,
    #[id(5)]
    pub pal: bool,
}

/// The display position.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Beam {
    #[id(1)]
    line: u16,
    #[id(2)]
    in_hblank: bool,
    #[id(3)]
    in_vblank: bool,
    /// Ticks since the start of the line.
    #[id(4)]
    into: u64,
    /// Ticks from the start of the line to the next horizontal edge.
    #[id(5)]
    edge: u64,
    /// Whole dots of this line that the dot counter has reported.
    #[id(6)]
    dots: u32,
    /// Lines shown since the vertical blank.
    #[id(7)]
    row: u16,
    /// The display registers as the line began (board note 13).
    #[id(8)]
    shown: Display,
    /// Fields that have ended.
    #[id(9)]
    fields: u64,
    #[id(10)]
    present: FieldFacts,
    /// The field that ended last. Meaningless before the first end.
    #[id(11)]
    last: FieldFacts,
}

#[inline]
const fn standard(display: &Display) -> VideoStandard {
    if display.mode & MODE_PAL == 0 {
        VideoStandard::Ntsc
    } else {
        VideoStandard::Pal
    }
}

/// Ticks of a whole line.
#[must_use]
#[inline]
pub fn standard_line(time: PsxTimebase, standard: VideoStandard) -> u64 {
    // Every video clock is an even number of ticks.
    u64::from(standard.line_half_clocks()) * (time.video_clock() / 2)
}

#[inline]
fn line_ticks(time: PsxTimebase, display: &Display) -> u64 {
    standard_line(time, standard(display))
}

/// Video clocks of a dot.
#[inline]
pub(crate) fn dot_divider(mode: u8) -> u64 {
    let index = if mode & MODE_368 == 0 {
        [0, 1, 3, 4][usize::from(mode & 3)]
    } else {
        2
    };
    u64::from(DOT_DIVIDERS[index].1)
}

impl FieldFacts {
    /// The field after this one, which begins at tick `start`.
    fn next(&self, start: u64, display: &Display) -> Self {
        let standard = standard(display);
        let interlaced = display.mode & MODE_INTERLACE != 0;
        // When interlace is turned off, the GPU retains the field flag of the
        // frame in progress (psx-spx `gpu/status-register`).
        let odd = if interlaced { !self.odd } else { self.odd };
        Self {
            start,
            lines: if interlaced {
                // Both fields together have an odd number of lines.
                standard.lines_two_fields() / 2 + u16::from(!odd)
            } else {
                standard.lines_progressive()
            },
            odd,
            interlaced,
            pal: display.mode & MODE_PAL != 0,
        }
    }
}

impl Beam {
    /// The first line of a field, in the vertical blank (`choice`: the
    /// position at power on is not documented).
    pub(crate) fn new(time: PsxTimebase, display: &Display) -> Self {
        let present = FieldFacts {
            start: 0,
            lines: standard(display).lines_progressive(),
            odd: false,
            interlaced: false,
            pal: display.mode & MODE_PAL != 0,
        };
        Self {
            line: 0,
            in_hblank: false,
            in_vblank: true,
            into: 0,
            edge: line_ticks(time, display) - BLANK_CLOCKS * time.video_clock(),
            dots: 0,
            row: 0,
            shown: *display,
            fields: 0,
            present,
            last: present,
        }
    }

    /// The beam after a reset at tick `now`. The field that was cut short does
    /// not count, and the one that ended last is forgotten.
    pub(crate) fn restarted(&self, now: u64, time: PsxTimebase, display: &Display) -> Self {
        let fresh = Self::new(time, display);
        let present = FieldFacts {
            start: now,
            ..fresh.present
        };
        Self {
            fields: self.fields,
            present,
            last: present,
            ..fresh
        }
    }

    /// Ticks since the start of the line.
    #[must_use]
    #[inline]
    pub const fn into(&self) -> u64 {
        self.into
    }

    /// Ticks of the whole line, seen from inside its horizontal blank.
    #[inline]
    pub(crate) const fn length(&self) -> u64 {
        self.edge
    }

    #[inline]
    pub(crate) const fn row(&self) -> u16 {
        self.row
    }

    #[inline]
    pub(crate) const fn shown(&self) -> &Display {
        &self.shown
    }

    /// Video clocks of a dot of this line.
    #[inline]
    pub(crate) fn shown_dot(&self) -> u64 {
        dot_divider(self.shown.mode)
    }

    /// Fields that have ended since power on.
    #[must_use]
    #[inline]
    pub const fn fields(&self) -> u64 {
        self.fields
    }

    #[must_use]
    pub const fn field_start(&self) -> u64 {
        self.present.start
    }

    #[must_use]
    pub const fn last_field(&self) -> FieldFacts {
        self.last
    }

    /// Ticks to the start of the next line.
    #[must_use]
    #[inline]
    pub const fn line_left(&self, time: PsxTimebase) -> u64 {
        let blank = if self.in_hblank {
            0
        } else {
            BLANK_CLOCKS * time.video_clock()
        };
        self.left() + blank
    }

    /// Ticks to the start of the next field under the present mode.
    #[must_use]
    pub fn field_left(&self, time: PsxTimebase, display: &Display) -> u64 {
        let lines = u64::from(self.present.lines - 1 - self.line);
        self.line_left(time) + lines * line_ticks(time, display)
    }

    #[must_use]
    #[inline]
    pub const fn line(&self) -> u16 {
        self.line
    }

    #[must_use]
    #[inline]
    pub const fn odd_field(&self) -> bool {
        self.present.odd
    }

    /// Resets the held interlace field flag to the long frame (`GP1(00h)`).
    #[inline]
    pub(crate) const fn reset_field_flag(&mut self) {
        self.present.odd = false;
    }

    /// Field parity reported in `GPUSTAT.13` on GPU-2 (inverted: `false` =
    /// long 263/313-line frame, `true` = short 262/312-line frame).
    ///
    /// Uses the latched `shown` display mode. When interlace is enabled, the
    /// bit switches on the last scanline of the frame (`line + 1 == lines`,
    /// right before scanline 0); when interlace is disabled it keeps the held
    /// field flag (`doc (psx-spx)`).
    #[must_use]
    #[inline]
    pub const fn status_field_odd(&self) -> bool {
        if self.shown.mode & MODE_INTERLACE != 0 && self.line + 1 == self.present.lines {
            !self.present.odd
        } else {
            self.present.odd
        }
    }

    #[must_use]
    #[inline]
    pub const fn in_hblank(&self) -> bool {
        self.in_hblank
    }

    #[must_use]
    #[inline]
    pub const fn in_vblank(&self) -> bool {
        self.in_vblank
    }

    /// Whether a beam can be here. Standard and width can change inside a
    /// line, so this does not look at the display mode.
    /// `now` is the present tick.
    #[must_use]
    pub fn is_valid(&self, now: u64, time: PsxTimebase) -> bool {
        let longest = u64::from(VideoStandard::Ntsc.line_half_clocks()) * time.video_clock() / 2;
        self.line < self.present.lines
            && self.present.lines <= VideoStandard::Pal.lines_progressive()
            && self.into < self.edge
            && self.edge <= longest
            && u64::from(self.dots) <= self.edge / time.video_clock()
            && self.last.start <= self.present.start
            && now
                .checked_sub(self.into)
                .is_some_and(|line| self.present.start <= line)
            && self.fields <= now
    }

    /// Ticks to the next horizontal edge.
    #[inline]
    pub(crate) const fn left(&self) -> u64 {
        self.edge - self.into
    }

    /// Ticks until the dot counter has counted `dots` more, if the line does
    /// not end before.
    #[inline]
    pub(crate) fn dots_left(&self, dots: u32, time: PsxTimebase, display: &Display) -> u64 {
        let dot = dot_divider(display.mode) * time.video_clock();
        (u64::from(self.dots) + u64::from(dots))
            .saturating_mul(dot)
            .saturating_sub(self.into)
    }

    /// Passes `ticks`, which hold at most one edge and end at tick `now`.
    /// Returns the whole dots that passed and the edges.
    #[inline]
    pub(crate) fn advance(
        &mut self,
        ticks: u64,
        now: u64,
        time: PsxTimebase,
        display: &Display,
    ) -> (u32, Edges) {
        let dot = dot_divider(display.mode) * time.video_clock();
        let left = self.left();
        if ticks < left {
            self.into += ticks;
            return (self.count_dots(dot), Edges::default());
        }
        self.into = self.edge;
        let mut dots = self.count_dots(dot);
        let edges = if self.in_hblank {
            self.next_line(now - (ticks - left), time, display)
        } else {
            self.in_hblank = true;
            self.edge += BLANK_CLOCKS * time.video_clock();
            Edges {
                horizontal: Some(true),
                vertical: None,
            }
        };
        self.into += ticks - left;
        dots += self.count_dots(dot);
        (dots, edges)
    }

    #[inline]
    fn count_dots(&mut self, dot: u64) -> u32 {
        let total = (self.into / dot) as u32;
        // The width can change inside a line; the count never goes back.
        let new = total.saturating_sub(self.dots);
        self.dots = total;
        new
    }

    /// Starts the next line, at tick `start`.
    fn next_line(&mut self, start: u64, time: PsxTimebase, display: &Display) -> Edges {
        if !self.in_vblank {
            self.row = self.row.wrapping_add(1) & 0x3ff;
        }
        self.shown = *display;
        self.in_hblank = false;
        self.into = 0;
        self.dots = 0;
        self.edge = line_ticks(time, display) - BLANK_CLOCKS * time.video_clock();
        self.line += 1;
        if self.line >= self.present.lines {
            self.line = 0;
            self.fields += 1;
            self.last = self.present;
            self.present = self.last.next(start, display);
        }
        let first = (display.vertical & 0x3ff) as u16;
        let last = (display.vertical >> 10 & 0x3ff) as u16;
        let before = self.in_vblank;
        if self.line == last {
            self.in_vblank = true;
            self.row = 0;
        }
        if self.line == first {
            self.in_vblank = false;
        }
        Edges {
            horizontal: Some(false),
            vertical: (before != self.in_vblank).then_some(self.in_vblank),
        }
    }
}
