// SPDX-License-Identifier: MPL-2.0
//! The picture of a television, from fields of any display mode.
//!
//! The program chooses where the picture begins, how wide a dot is and how
//! many lines are shown. The session cuts the same window out of every field,
//! so a picture that moves on the television moves here too, and a change of
//! the mode does not change the shape.
//!
//! - Across, the window is the 2,560 video clocks from clock 608 on: the
//!   display range of the retail firmware (`doc (psx-spx)` \[1]). Every dot
//!   width divides it into whole dots but one: at 368 dots it holds 365.7.
//! - Down, it is the lines the document names as visible around the middle of
//!   the screen: 240 lines from 16 on, or 288 from 19 on for PAL
//!   (`doc (psx-spx)` \[1]).
//! - It is shown 4:3 (`choice`: the edges of a real screen are hidden by a
//!   different amount on each set).
//!
//! The picture has the dots of the narrowest dot in the window. Lines with
//! wider dots repeat them. Interlaced fields are woven.
//!
//! Nothing here is machine state.
//!
//! 1. `psx-spx`, "Graphics Processing Unit (GPU)", display control commands,
//!    <https://psx-spx.consoledev.net/graphicsprocessingunitgpu/>. Community
//!    specification.

use alloc::{vec, vec::Vec};

use top_core::av::{
    Field, FieldWriter, Parity, PixelCode, SourceId, SourceLine, SourceSpan, VideoStandard,
};
use top_host_api::{FrameRef, PixelFormat, Ratio};

use super::ratio;

/// Video clocks from the start of a line to the window, and its width.
const LEFT: u64 = 0x260;
const CLOCKS: u64 = 2_560;
/// The most dots of the window: four clocks each.
pub(super) const MAX_WIDTH: u32 = 640;
/// The most rows of the window: two PAL fields.
pub(super) const MAX_HEIGHT: u32 = 576;
pub(super) const ASPECT: Ratio = ratio(4, 3);

/// First line and lines of the window.
const NTSC: (u16, u32) = (16, 240);
const PAL: (u16, u32) = (19, 288);

/// Lines of the longest field, the parts of a line, and the dots of the
/// longest line.
const LINES: usize = 314;
const PARTS: usize = 3;
const DOTS: usize = 3_413 / 4 + 3;

/// Room for a field, and the picture made of the last ones.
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

/// The picture on the television.
pub(super) struct Screen {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    shown: bool,
}

impl Screen {
    pub(super) const fn new() -> Self {
        Self {
            width: 320,
            height: NTSC.1,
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

    /// Draws a field. `clock` is the ticks of a video clock.
    pub(super) fn show(&mut self, field: &Field<'_>, clock: u64) {
        let (top, rows) = match field.info.standard {
            VideoStandard::Pal => PAL,
            _ => NTSC,
        };
        let (offset, step) = match field.info.parity {
            Parity::Progressive => (0, 1),
            Parity::Even => (0, 2),
            Parity::Odd => (1, 2),
        };
        let lines = || {
            let window = u32::from(top)..u32::from(top) + rows;
            field
                .lines
                .iter()
                .filter(move |line| window.contains(&u32::from(line.raster)))
        };
        // A picture without dots keeps the width of the one before it.
        let narrowest = lines()
            .filter_map(|line| Some(shown(field, line)?.period))
            .min();
        let width = narrowest.map_or(self.width, |period| {
            u32::try_from((CLOCKS * clock).div_ceil(period))
                .map_or(MAX_WIDTH, |width| width.min(MAX_WIDTH))
        });
        let size = (width, rows * step);
        if !self.shown || size != self.size() {
            (self.width, self.height) = size;
            self.pixels.clear();
            self.pixels.resize(width as usize * size.1 as usize * 4, 0);
        }
        self.shown = true;

        let pitch = width as usize * 4;
        // The rows this field draws. One without a line keeps
        // what it showed.
        let mut drawn = self
            .pixels
            .chunks_exact_mut(pitch)
            .skip(offset)
            .step_by(step as usize);
        let mut next = top;
        for line in lines() {
            let Some(row) = drawn.nth(usize::from(line.raster - next)) else {
                break;
            };
            next = line.raster + 1;
            row.fill(0);
            if let Some(span) = shown(field, line) {
                draw(row, field, span, clock);
            }
        }
    }
}

/// The dots of a line that the program shows. The other spans are borders.
fn shown<'a>(field: &Field<'a>, line: &SourceLine) -> Option<&'a SourceSpan> {
    let first = line.first_span as usize;
    field.spans[first..first + line.span_count as usize]
        .iter()
        .find(|span| {
            // A border as wide as a dot is in the same span as the dots.
            let codes = &field.codes[span.first as usize..];
            let mut start = codes.iter().take(usize::from(span.count.min(2)));
            start.any(|code| !code.is_blank(SourceId::PsxGpu))
        })
}

/// Gives each pixel of a row the dot under its middle.
fn draw(row: &mut [u8], field: &Field<'_>, span: &SourceSpan, clock: u64) {
    let first = span.first as usize;
    let codes = &field.codes[first..first + usize::from(span.count)];
    let width = row.len() as u64 / 4;
    for (pixel, x) in row.chunks_exact_mut(4).zip(0..) {
        let middle = LEFT * clock + (2 * x + 1) * CLOCKS * clock / (2 * width);
        let dot = middle
            .checked_sub(span.start)
            .and_then(|into| codes.get(usize::try_from(into / span.period).ok()?));
        if let Some([red, green, blue]) = dot.and_then(|code| code.rgb_components(SourceId::PsxGpu))
        {
            pixel.copy_from_slice(&u32::from_be_bytes([0, red, green, blue]).to_ne_bytes());
        }
    }
}
