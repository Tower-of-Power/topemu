// SPDX-License-Identifier: MPL-2.0
//! Capture the complete raster for VID2. Only the active VGA rectangle
//! reaches the desktop. Each row has up to two blank spans and one run
//! of RGB samples (machine notes 12–16).

use alloc::{vec, vec::Vec};

use top_core::{
    System,
    av::{
        Field, FieldPrefix, FieldWriter, FrameSink, PixelCode, SourceLine, SourceSpan, Span, ViewId,
    },
    pippin::Pippin,
};
use top_host_api::{AvInfo, FieldInfo, FrameRef, PixelFormat, Time};

use super::{HZ, PCM_RATE, ratio};

const WIDTH: u32 = 640;
const HEIGHT: u32 = 480;
/// Vertical timing registers have 12 bits, including the blank lines.
const LINES: usize = 4096;

pub(super) struct Picture {
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
    screen: Screen,
}

pub(super) struct Screen {
    pixels: Vec<u8>,
    shown: Option<FieldInfo>,
    width: u32,
    height: u32,
}

pub(super) struct Capture<'a> {
    pub writer: FieldWriter<'a>,
    empty: FieldPrefix,
}

impl FrameSink for Capture<'_> {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.writer.span(span, codes);
    }

    fn raster_span(&mut self, origin: u64, span: Span, codes: &[PixelCode]) {
        self.writer.raster_span(origin, span, codes);
    }

    fn view_span(&mut self, view: ViewId, origin: u64, span: Span, codes: &[PixelCode]) {
        self.writer.view_span(view, origin, span, codes);
    }

    fn field_restart(&mut self, _: u64) {
        self.writer.resume(self.empty);
    }
}

impl Picture {
    pub(super) fn new() -> Self {
        Self {
            lines: vec![SourceLine::default(); LINES],
            spans: vec![SourceSpan::default(); 3 * LINES],
            codes: vec![PixelCode(0); (WIDTH * HEIGHT) as usize + 2 * LINES],
            screen: Screen {
                pixels: Vec::new(),
                shown: None,
                width: WIDTH,
                height: HEIGHT,
            },
        }
    }

    pub(super) fn begin(&mut self) -> (Capture<'_>, &mut Screen) {
        let writer = FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes);
        let empty = writer.prefix();
        (Capture { writer, empty }, &mut self.screen)
    }

    pub(super) fn clear(&mut self) {
        self.screen.shown = None;
    }

    pub(super) fn info(&self) -> AvInfo {
        let screen = &self.screen;
        let fps = screen.shown.as_ref().map_or(ratio(60, 1), |field| {
            ratio(HZ.get(), field.end.edge - field.start.edge)
        });
        AvInfo {
            width: screen.width,
            height: screen.height,
            max_width: WIDTH,
            max_height: HEIGHT,
            aspect: ratio(4, 3),
            fps,
            sample_rate: PCM_RATE,
        }
    }

    pub(super) fn frame(&self) -> Option<FrameRef<'_>> {
        let screen = &self.screen;
        Some(FrameRef {
            pixels: &screen.pixels,
            width: screen.width,
            height: screen.height,
            pitch: screen.width * 4,
            format: PixelFormat::Xrgb8888,
            aspect: ratio(4, 3),
            field: Some(screen.shown.as_ref()?),
        })
    }
}

impl Screen {
    pub(super) fn show(&mut self, field: &Field<'_>, system: &System<Pippin>) -> bool {
        let timing = system.machine().board().beam().timing();
        let width = u32::from(timing.right - timing.left);
        let height = u32::from(timing.bottom - timing.top);
        if !(1..=WIDTH).contains(&width) || !(1..=HEIGHT).contains(&height) {
            return false;
        }
        self.width = width;
        self.height = height;
        self.pixels.clear();
        self.pixels.resize((width * height * 4) as usize, 0);
        let rows = self.pixels.chunks_exact_mut(width as usize * 4);
        for (row, line) in rows.zip(&field.lines[usize::from(timing.top)..]) {
            let first = line.first_span as usize;
            let spans = &field.spans[first..first + line.span_count as usize];
            let dots = spans.iter().flat_map(|span| {
                let start = span.first as usize;
                &field.codes[start..start + usize::from(span.count)]
            });
            let rgb = dots
                .filter(|dot| !dot.is_blank(field.source))
                .filter_map(|dot| dot.rgb_components(field.source));
            for (pixel, [r, g, b]) in row.chunks_exact_mut(4).zip(rgb) {
                pixel.copy_from_slice(&u32::from_be_bytes([0, r, g, b]).to_ne_bytes());
            }
        }
        let info = field.info;
        self.shown = Some(FieldInfo {
            index: info.index,
            start: Time::pippin(info.start),
            end: Time::pippin(info.end),
            parity: info.parity,
            aligned: info.aligned,
            start_cut: info.start_cut,
            complete: info.complete,
            standard: info.standard,
            aperture: info.aperture,
        });
        true
    }
}
