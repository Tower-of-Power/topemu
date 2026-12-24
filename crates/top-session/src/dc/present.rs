// SPDX-License-Identifier: MPL-2.0
//! The picture of a television or a monitor, from fields of any mode.
//!
//! The program chooses where the picture begins, how wide a pixel is and how
//! many lines are shown. The session cuts the same window out of every field,
//! so that a change of the mode does not change the shape.
//!
//! | Window | First clock | Clocks | First line | Lines of a field |
//! | --- | --- | --- | --- | --- |
//! | VGA, 27 MHz | 172 | 640 | 40 | 480 |
//! | 525 lines, 13.5 MHz | 164 | 640 | 18 | 240 |
//! | 625 lines, 13.5 MHz | 174 | 640 | 22 | 288 |
//!
//! The clocks and the VGA lines are those of the usual 640 by 480 modes. The
//! lines of the two others are all that the usual modes leave between two
//! vertical blankings \[1]. The window is shown 4:3 (`choice`: the edges of a
//! real screen are hidden by a different amount on each set). Modes with 768
//! pixels are cut at the sides.
//!
//! The picture has the pixels of the narrowest one in the window. Interlaced
//! fields are woven. The border is part of the picture; blanking is black.
//!
//! Nothing here is machine state.
//!
//! 1. `KallistiOS`, `kernel/arch/dreamcast/hardware/video.c`,
//!    <https://github.com/KallistiOS/KallistiOS>: the table of modes.

use alloc::{vec, vec::Vec};

use top_core::av::{
    Field, FieldWriter, Parity, PixelCode, SourceId, SourceLine, SourceSpan, VideoStandard,
};
use top_host_api::{FrameRef, PixelFormat, Ratio};
use top_time::DcTimebase;

use super::ratio;

pub(super) const MAX_WIDTH: u32 = 640;
/// Two fields of 625 lines.
pub(super) const MAX_HEIGHT: u32 = 576;
pub(super) const ASPECT: Ratio = ratio(4, 3);

/// The part of the raster that is shown, with its clocks in video clocks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Window {
    left: u64,
    clocks: u64,
    top: u16,
    rows: u32,
}

const VGA: Window = Window {
    left: 172,
    clocks: 640,
    top: 40,
    rows: 480,
};
const NTSC: Window = Window {
    left: 2 * 164,
    clocks: 2 * 640,
    top: 18,
    rows: 240,
};
const PAL: Window = Window {
    left: 2 * 174,
    clocks: 2 * 640,
    top: 22,
    rows: 288,
};
/// Lines shorter than this many video clocks are those of a VGA mode. The
/// usual ones have 858 and 1,716.
const SHORT_LINE: u64 = 1_287;

/// Lines of the longest field, the parts of a line, and the pixels of the
/// longest line.
const LINES: usize = 1_024;
const PARTS: usize = 6;
const DOTS: usize = 1_024;

/// Room for a field.
pub(super) struct Picture {
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
}

impl Picture {
    pub(super) fn new() -> Self {
        Self {
            lines: vec![SourceLine::default(); LINES],
            spans: vec![SourceSpan::default(); LINES * PARTS],
            codes: vec![PixelCode(0); LINES * DOTS],
        }
    }

    /// A writer for the next field.
    pub(super) fn begin(&mut self) -> FieldWriter<'_> {
        FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes)
    }
}

/// The window for a field.
fn window(field: &Field<'_>) -> Window {
    let lines = field.lines.len() as u64;
    let ticks = field.info.end - field.info.start;
    if ticks < lines * SHORT_LINE * DcTimebase::VIDEO_CLOCK {
        VGA
    } else if field.info.standard == VideoStandard::Pal {
        PAL
    } else {
        NTSC
    }
}

/// The picture on the screen.
pub(super) struct Screen {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    shown: bool,
}

impl Screen {
    pub(super) const fn new() -> Self {
        Self {
            width: MAX_WIDTH,
            height: 480,
            pixels: Vec::new(),
            shown: false,
        }
    }

    /// Forget the picture.
    pub(super) const fn clear(&mut self) {
        self.shown = false;
    }

    pub(super) const fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub(super) fn frame(&self) -> Option<FrameRef<'_>> {
        self.shown.then(|| FrameRef {
            pixels: &self.pixels,
            width: self.width,
            height: self.height,
            pitch: self.width * 4,
            format: PixelFormat::Xrgb8888,
            aspect: ASPECT,
            field: None,
        })
    }

    /// Draws a field.
    pub(super) fn show(&mut self, field: &Field<'_>) {
        let window = window(field);
        let (offset, step) = match field.info.parity {
            Parity::Progressive => (0, 1),
            Parity::Even => (0, 2),
            Parity::Odd => (1, 2),
        };
        let first = usize::from(window.top).min(field.lines.len());
        let lines = &field.lines[first..];
        let lines = &lines[..lines.len().min(window.rows as usize)];
        // A picture without pixels keeps the width of the one before it.
        let clock = DcTimebase::VIDEO_CLOCK;
        let narrowest = lines
            .iter()
            .flat_map(|line| spans(field, line))
            .filter(|span| span.count > 1)
            .map(|span| span.period)
            .min();
        let width = narrowest.map_or(self.width, |period| {
            u32::try_from((window.clocks * clock).div_ceil(period))
                .map_or(MAX_WIDTH, |width| width.min(MAX_WIDTH))
        });
        let size = (width, window.rows * step);
        if !self.shown || size != self.size() {
            (self.width, self.height) = size;
            self.pixels.clear();
            self.pixels.resize(width as usize * size.1 as usize * 4, 0);
        }
        self.shown = true;

        let rows = self
            .pixels
            .chunks_exact_mut(width as usize * 4)
            .skip(offset)
            .step_by(step as usize);
        // A row without a line keeps what it showed.
        for (row, line) in rows.zip(lines) {
            draw(row, field, line, window);
        }
    }
}

fn spans<'a>(field: &Field<'a>, line: &SourceLine) -> &'a [SourceSpan] {
    let first = line.first_span as usize;
    &field.spans[first..first + line.span_count as usize]
}

/// Gives each pixel of a row what is under its middle.
fn draw(row: &mut [u8], field: &Field<'_>, line: &SourceLine, window: Window) {
    let clock = DcTimebase::VIDEO_CLOCK;
    let width = row.len() as u64 / 4;
    let mut spans = spans(field, line).iter();
    let mut span = spans.next();
    for (pixel, x) in row.chunks_exact_mut(4).zip(0..) {
        let middle = window.left * clock + (2 * x + 1) * window.clocks * clock / (2 * width);
        while span.is_some_and(|span| middle >= span.start + span.period * u64::from(span.count)) {
            span = spans.next();
        }
        let code = span.and_then(|span| {
            let into = middle.checked_sub(span.start)? / span.period;
            field
                .codes
                .get(span.first as usize + usize::try_from(into).ok()?)
        });
        let colour = code.and_then(|code| code.rgb_components(SourceId::DcHolly));
        let [red, green, blue] = colour.unwrap_or_default();
        pixel.copy_from_slice(&u32::from_be_bytes([0, red, green, blue]).to_ne_bytes());
    }
}
