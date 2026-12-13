// SPDX-License-Identifier: MPL-2.0
//! The native MARS source on the active 320-dot grid (video-mux.md, C4–C10).
use alloc::{boxed::Box, vec::Vec};
use top_bus::AdapterObservation;
use top_bus::av::{FrameSink, PixelCode, SourceId, Span};

use super::{super::XIsland, Video};

pub(crate) struct Capture {
    start: u64,
    cursor: u64,
    spans: Vec<(Span, usize)>,
    codes: Vec<PixelCode>,
    missing: Option<AdapterObservation>,
}

impl Capture {
    pub fn new(start: u64) -> Self {
        Self {
            start,
            cursor: start,
            spans: Vec::new(),
            codes: Vec::new(),
            missing: None,
        }
    }

    pub fn publish(&self, sink: &mut (impl FrameSink + ?Sized)) -> Option<AdapterObservation> {
        let mut codes = self.codes.as_slice();
        for &(span, count) in &self.spans {
            let (batch, rest) = codes.split_at(count);
            sink.span(span, batch);
            codes = rest;
        }
        self.missing
    }

    pub fn compose(
        &self,
        md: crate::MdOutput,
        composite: &mut impl FrameSink,
        layers: Option<(&mut dyn FrameSink, &mut dyn FrameSink)>,
    ) -> Option<AdapterObservation> {
        match layers {
            Some((md_sink, mars_sink)) => {
                self.publish(mars_sink);
                self.compose_into(md, composite, md_sink);
            }
            None => self.compose_into(md, composite, &mut ()),
        }
        self.missing
    }

    fn compose_into(
        &self,
        mut md: crate::MdOutput,
        composite: &mut impl FrameSink,
        md_layer: &mut (impl FrameSink + ?Sized),
    ) {
        let mars_times = self.spans.iter().flat_map(|(span, count)| {
            (0..*count).map(|i| span.start + i as u64 * u64::from(span.period))
        });
        let mut mars = mars_times.zip(&self.codes).peekable();
        let mut offset = 0;
        for (span, count) in md.spans {
            let row = &mut md.codes[offset..offset + count];
            if let Some(palette) = &md.palette {
                for (code, index) in row.iter_mut().zip(&palette[offset..offset + count]) {
                    // U-0333: valid resolved index, low nibble zero (including register 7).
                    if index.0 & 0x20f == 0x200 {
                        code.0 |= PixelCode::MD_TRANSPARENT;
                    }
                }
            }
            md_layer.span(span, row);
            for (i, code) in row.iter_mut().enumerate() {
                let t = span.start + i as u64 * u64::from(span.period);
                while mars.peek().is_some_and(|(start, _)| *start < t) {
                    mars.next();
                }
                if let Some(&(start, &x)) = mars.peek()
                    && start == t
                    && mars_wins(*code, x)
                {
                    *code = x;
                }
            }
            composite.span(span, row);
            offset += count;
        }
    }

    /// The caller flushes the half-open interval before mutating a visible input.
    fn advance(&mut self, video: &Video, end: u64) {
        let dot = 8 * top_time::MCLK_TICKS;
        let period = u64::from(dot);
        while self.cursor < end {
            let field = video.phase(self.cursor);
            let line = u16::try_from(field / Video::LINE).expect("progressive raster");
            let phase = field % Video::LINE;
            let ticks = (end - self.cursor).min(Video::LINE - phase);
            let first = phase.div_ceil(period).min(320);
            let last = (phase + ticks).div_ceil(period).min(320);
            if first < last && u64::from(line) < video.active() {
                if !video.regs.synced && video.regs.line_mode & 3 != 0 {
                    self.missing.get_or_insert(AdapterObservation::VdpPhase);
                } else if let Some(row) = video.native_line(line) {
                    let span = Span {
                        raster: line,
                        start: self.cursor + (first * period - phase),
                        period: dot,
                    };
                    let codes = &row[first as usize..last as usize];
                    self.codes.extend_from_slice(codes);
                    self.spans.push((span, codes.len()));
                } else {
                    self.missing.get_or_insert(AdapterObservation::VdpTiming);
                }
            }
            self.cursor += ticks;
        }
    }
}

fn word_at(bytes: &[u8], index: usize) -> u16 {
    u16::from_be_bytes([bytes[2 * index], bytes[2 * index + 1]])
}

impl XIsland {
    pub(crate) fn replace_capture(
        &mut self,
        capture: Option<Box<Capture>>,
    ) -> Option<Box<Capture>> {
        core::mem::replace(&mut self.video.capture, capture)
    }

    pub(crate) fn begin_capture(&mut self, start: u64) {
        self.video.capture = Some(Box::new(Capture::new(start)));
    }

    // A provisional run can be discarded by the joint CD resolver. Retain
    // the initial MD cut, which need not equal the saved SH frontier.
    pub(crate) fn rewind_capture(&mut self) {
        if let Some(out) = &mut self.video.capture {
            out.cursor = out.start;
            out.spans.clear();
            out.codes.clear();
            out.missing = None;
        }
    }

    pub(crate) fn finish_capture(
        &mut self,
        end: Option<u64>,
        md: Option<crate::MdOutput>,
        composite: &mut impl FrameSink,
        layers: Option<(&mut dyn FrameSink, &mut dyn FrameSink)>,
    ) -> Option<AdapterObservation> {
        if let Some(end) = end {
            self.video.capture_until(end);
        }
        self.video
            .capture
            .take()
            .zip(md)
            .filter(|_| end.is_some())
            .and_then(|(mars, md)| mars.compose(md, composite, layers))
    }
}

impl Video {
    pub fn capture_until(&mut self, end: u64) {
        if let Some(mut out) = self.capture.take() {
            out.advance(self, end);
            self.capture = Some(out);
        }
    }

    /// Sample a row using the current display page, line latch and common CRAM.
    /// U-0055 leaves a fetch crossing the end of the page unspecified.
    pub fn native_line(&self, line: u16) -> Option<[PixelCode; 320]> {
        if u64::from(line) >= self.active() {
            return None;
        }
        let mode = self.regs.line_mode & 3;
        let flags =
            (SourceId::MarsVdp as u32) << 24 | u32::from(self.regs.line_mode & 0x80 != 0) << 20;
        let mut pixels = [PixelCode(flags | (1 << 18)); 320];
        if mode == 0 {
            return Some(pixels);
        }

        let page = self.pages[usize::from(self.regs.display)].bytes();
        let pointer = usize::from(word_at(page, usize::from(line)));
        let skip = usize::from(self.regs.line_shift && pointer & 255 != 255);
        let source = &page[2 * pointer..];
        let colour = |word: u16| {
            PixelCode(flags | u32::from(word & 0x7fff) | (u32::from(word & 0x8000) << 4))
        };
        let palette = |index: u8| colour(word_at(self.cram.bytes(), usize::from(index)));
        match mode {
            1 => {
                for (out, &index) in pixels.iter_mut().zip(source.get(skip..skip + 320)?) {
                    *out = palette(index);
                }
            }
            2 => {
                let words = source.get(2 * skip..2 * (skip + 320))?.chunks_exact(2);
                for (out, w) in pixels.iter_mut().zip(words) {
                    *out = colour(u16::from_be_bytes([w[0], w[1]]));
                }
            }
            _ => {
                let mut out = pixels.as_mut_slice();
                let mut skip = skip;
                for run in source.chunks_exact(2) {
                    let count = (usize::from(run[0]) + 1 - skip).min(out.len());
                    let (span, rest) = out.split_at_mut(count);
                    span.fill(palette(run[1]));
                    if rest.is_empty() {
                        return Some(pixels);
                    }
                    out = rest;
                    skip = 0;
                }
                return None;
            }
        }
        Some(pixels)
    }
}

fn mars_wins(md: PixelCode, mars: PixelCode) -> bool {
    let blank = mars.0 & PixelCode::SOURCE_BLANK != 0;
    let through = mars.0 & PixelCode::MARS_THROUGH != 0;
    let priority = mars.0 & PixelCode::MARS_PRIORITY != 0;
    !blank && (md.0 & PixelCode::MD_TRANSPARENT != 0 || priority ^ through)
}
