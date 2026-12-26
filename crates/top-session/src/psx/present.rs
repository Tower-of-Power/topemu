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
//! One dot period gives the native width. Mixed periods share a grid down
//! to two video clocks per cell (ADR-0063 §5). Finer grids are sampled at
//! cell centres. Interlaced fields are woven.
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
use crate::video::grid::CellGrid;

/// Video clocks from the start of a line to the window, and its width.
const LEFT: u64 = 0x260;
const CLOCKS: u64 = 2_560;
/// Two clocks per cell fit both 10- and 8-clock dots exactly.
pub(super) const MAX_WIDTH: u32 = 1_280;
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
    pixels: Vec<[u8; 4]>,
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
            pixels: self.pixels.as_flattened(),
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
        let window = LEFT * clock..(LEFT + CLOCKS) * clock;
        let grid = CellGrid::new(
            lines().flat_map(|line| shown(field, line)),
            &window,
            self.width,
            MAX_WIDTH,
        );
        let width = grid.width();
        let size = (width, rows * step);
        if !self.shown || size != self.size() {
            (self.width, self.height) = size;
            self.pixels.clear();
            self.pixels.resize(width as usize * size.1 as usize, [0; 4]);
        }
        self.shown = true;

        // The rows this field draws. One without a line keeps
        // what it showed.
        let mut drawn = self
            .pixels
            .chunks_exact_mut(width as usize)
            .skip(offset)
            .step_by(step as usize);
        let mut next = top;
        for line in lines() {
            let Some(row) = drawn.nth(usize::from(line.raster - next)) else {
                break;
            };
            next = line.raster + 1;
            row.fill([0; 4]);
            grid.paint(shown(field, line), field.codes, row, xrgb);
        }
    }
}

/// Each border is one blank code. If it lasts as long as a dot the writer
/// coalesces it with the adjacent dots. Trim it before testing visibility.
fn shown<'a>(field: &Field<'a>, line: &SourceLine) -> impl Iterator<Item = SourceSpan> + 'a {
    let first = line.first_span as usize;
    let codes = field.codes;
    field.spans[first..first + line.span_count as usize]
        .iter()
        .copied()
        .filter_map(move |mut span| {
            let first = span.first as usize;
            let dots = &codes[first..first + usize::from(span.count)];
            if dots.first()?.is_blank(SourceId::PsxGpu) {
                span.start += span.period;
                span.first += 1;
                span.count -= 1;
            }
            if span.count > 0 && dots.last()?.is_blank(SourceId::PsxGpu) {
                span.count -= 1;
            }
            (span.count > 0).then_some(span)
        })
}

fn xrgb(code: PixelCode) -> [u8; 4] {
    let [red, green, blue] = code.rgb_components(SourceId::PsxGpu).unwrap_or_default();
    u32::from_be_bytes([0, red, green, blue]).to_ne_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::av::{Aperture, FieldInfo, FrameSink, Span};
    use top_time::{PsxTimebase, PsxTimingProfile};

    const RED: PixelCode = PixelCode::rgb888(SourceId::PsxGpu, Some([255, 0, 0]));
    const BLUE: PixelCode = PixelCode::rgb888(SourceId::PsxGpu, Some([0, 0, 255]));
    const BLANK: PixelCode = PixelCode::rgb888(SourceId::PsxGpu, None);

    /// Raster, start clock, dot clocks and colours in a synthetic NTSC field.
    fn show(screen: &mut Screen, spans: &[(u16, u64, u64, &[PixelCode])]) {
        let time = PsxTimebase::new(PsxTimingProfile::Ntsc);
        let clock = time.video_clock();
        let mut picture = Picture::new();
        let mut writer = picture.begin();
        for &(raster, start, period, codes) in spans {
            let origin = u64::from(raster) * time.line();
            let span = Span {
                raster,
                start: origin + start * clock,
                period: period * clock,
            };
            writer.raster_span(origin, span, codes);
        }
        let info = FieldInfo {
            index: 0,
            aperture: Aperture::FullRaster,
            start: 0,
            end: 263 * time.line(),
            standard: VideoStandard::Ntsc,
            parity: Parity::Progressive,
            aligned: true,
            complete: true,
            start_cut: None,
        };
        let mut field = writer.finish(info);
        field.source = SourceId::PsxGpu;
        assert!(field.info.complete);
        screen.show(&field, clock);
    }

    #[test]
    fn only_visible_dots_choose_the_width_and_blank_fields_keep_it() {
        let mut screen = Screen::new();
        show(
            &mut screen,
            &[
                (15, LEFT, 4, &[RED]),
                (16, 0, LEFT + 7, &[BLANK]),
                (16, LEFT + 7, 7, &[RED, BLUE]),
                (17, LEFT - 8, 8, &[RED, BLANK]),
                (18, LEFT + CLOCKS, 5, &[BLUE]),
                (256, LEFT, 10, &[RED]),
            ],
        );
        assert_eq!(screen.size(), (366, 240));
        assert_eq!(&screen.pixels[..3], &[[0; 4], xrgb(RED), xrgb(BLUE)]);
        show(&mut screen, &[(16, 0, 3_413, &[BLANK])]);
        assert_eq!(screen.size(), (366, 240));
        assert!(screen.pixels.iter().all(|pixel| *pixel == [0; 4]));
    }

    #[test]
    fn mixed_spans_on_one_line_sample_at_the_bound() {
        let mut screen = Screen::new();
        show(
            &mut screen,
            &[(16, LEFT, 7, &[RED, BLUE]), (16, LEFT + 14, 8, &[RED])],
        );
        assert_eq!(screen.size(), (1_280, 240));
        // Cell centres at 1, 3, 5, 7, ... clocks. The one at 7 is blue.
        let expected = [
            RED, RED, RED, BLUE, BLUE, BLUE, BLUE, RED, RED, RED, RED, BLANK,
        ];
        assert_eq!(&screen.pixels[..12], &expected.map(xrgb));
    }
}
