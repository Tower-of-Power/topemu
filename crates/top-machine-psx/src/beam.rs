// SPDX-License-Identifier: MPL-2.0
//! The position of the display inside its field (crate notes 4 to 7).

use top_psx::{VideoStandard, clock::DOT_DIVIDERS};
use top_psx_gpu::Display;
use top_state::Pod;
use top_time::PsxTimebase;

/// Video clocks of the horizontal blank (crate note 4).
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

/// The display position.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Beam {
    #[id(1)]
    line: u16,
    /// Lines of the present field.
    #[id(2)]
    lines: u16,
    #[id(3)]
    odd_field: bool,
    #[id(4)]
    in_hblank: bool,
    #[id(5)]
    in_vblank: bool,
    /// Ticks since the start of the line.
    #[id(6)]
    into: u64,
    /// Ticks from the start of the line to the next horizontal edge.
    #[id(7)]
    edge: u64,
    /// Whole dots of this line that the dot counter has reported.
    #[id(8)]
    dots: u32,
}

const fn standard(display: &Display) -> VideoStandard {
    if display.mode & MODE_PAL == 0 {
        VideoStandard::Ntsc
    } else {
        VideoStandard::Pal
    }
}

/// Ticks of a whole line.
fn line_ticks(time: PsxTimebase, display: &Display) -> u64 {
    // Every video clock is an even number of ticks.
    u64::from(standard(display).line_half_clocks()) * (time.video_clock() / 2)
}

/// Video clocks of a dot.
fn dot_divider(mode: u8) -> u64 {
    let index = if mode & MODE_368 == 0 {
        [0, 1, 3, 4][usize::from(mode & 3)]
    } else {
        2
    };
    u64::from(DOT_DIVIDERS[index].1)
}

impl Beam {
    /// The first line of a field, in the vertical blank (`choice`: the
    /// position at power on is not documented).
    pub(crate) fn new(time: PsxTimebase, display: &Display) -> Self {
        Self {
            line: 0,
            lines: standard(display).lines_progressive(),
            odd_field: false,
            in_hblank: false,
            in_vblank: true,
            into: 0,
            edge: line_ticks(time, display) - BLANK_CLOCKS * time.video_clock(),
            dots: 0,
        }
    }

    #[must_use]
    pub const fn line(&self) -> u16 {
        self.line
    }

    #[must_use]
    pub const fn odd_field(&self) -> bool {
        self.odd_field
    }

    #[must_use]
    pub const fn in_hblank(&self) -> bool {
        self.in_hblank
    }

    #[must_use]
    pub const fn in_vblank(&self) -> bool {
        self.in_vblank
    }

    /// Whether a beam can be here. Standard and width can change inside a
    /// line, so this does not look at the display mode.
    pub(crate) fn is_valid(&self, time: PsxTimebase) -> bool {
        let longest = u64::from(VideoStandard::Ntsc.line_half_clocks()) * time.video_clock() / 2;
        self.line < self.lines
            && self.lines <= VideoStandard::Pal.lines_progressive()
            && self.into < self.edge
            && self.edge <= longest
            && u64::from(self.dots) <= self.edge / time.video_clock()
    }

    /// Ticks to the next horizontal edge.
    pub(crate) const fn left(&self) -> u64 {
        self.edge - self.into
    }

    /// Passes `ticks`, which hold at most one edge. Returns the whole dots
    /// that passed and the edges.
    pub(crate) fn advance(
        &mut self,
        ticks: u64,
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
            self.next_line(time, display)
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

    fn count_dots(&mut self, dot: u64) -> u32 {
        let total = (self.into / dot) as u32;
        // The width can change inside a line; the count never goes back.
        let new = total.saturating_sub(self.dots);
        self.dots = total;
        new
    }

    fn next_line(&mut self, time: PsxTimebase, display: &Display) -> Edges {
        self.in_hblank = false;
        self.into = 0;
        self.dots = 0;
        self.edge = line_ticks(time, display) - BLANK_CLOCKS * time.video_clock();
        self.line += 1;
        if self.line >= self.lines {
            self.line = 0;
            let standard = standard(display);
            if display.mode & MODE_INTERLACE == 0 {
                self.odd_field = false;
                self.lines = standard.lines_progressive();
            } else {
                self.odd_field = !self.odd_field;
                // Both fields together have an odd number of lines.
                self.lines = standard.lines_two_fields() / 2 + u16::from(!self.odd_field);
            }
        }
        let first = (display.vertical & 0x3ff) as u16;
        let last = (display.vertical >> 10 & 0x3ff) as u16;
        let before = self.in_vblank;
        if self.line == last {
            self.in_vblank = true;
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
