// SPDX-License-Identifier: MPL-2.0
//! Native MC6847 lines and unipolar dual mono. The board integrates P16
//! at the P15 envelope gain (crate notes 3–4). Only the final Q24 to PCM
//! conversion takes place here, after the sample has closed.

use top_audio::RATE;
use top_bus::av::{
    Aperture, Field, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity, PcmBatch, PixelCode,
    SourceId, Span, VideoStandard,
};
use top_mc6847::{DOTS_PER_LINE, LINES_PER_FIELD};
use top_time::{PcfxTimebase, Time};
use top_tvboy::{DOT_TICKS, FIELD_TICKS, FULL_GAIN, LINE_TICKS, Output, SAMPLE_TICKS};

const SOURCE: SourceId = SourceId::Mc6847;

/// Staging buffers live only for one call. Flush even a partial line so
/// the caller can resume with a different sink at any exclusive cut.
pub(crate) struct Batches<'a, S> {
    sink: &'a mut S,
    pixels: bool,
    line: Span,
    codes: [PixelCode; DOTS_PER_LINE],
    used: usize,
    first: u64,
    frames: [[i16; 2]; 128],
    count: usize,
}

impl<'a, S: FrameSink> Batches<'a, S> {
    pub(crate) fn new(sink: &'a mut S) -> Self {
        Self {
            pixels: sink.wants_pixels(),
            sink,
            line: Span {
                raster: 0,
                start: 0,
                period: DOT_TICKS,
            },
            codes: [PixelCode(0); DOTS_PER_LINE],
            used: 0,
            first: 0,
            frames: [[0; 2]; 128],
            count: 0,
        }
    }

    pub(crate) fn emit(&mut self, tick: u64, event: Output) {
        match event {
            Output::Dot(dot) => {
                if !self.pixels {
                    return;
                }
                if dot.dot == 0 {
                    self.flush_line();
                }
                if self.used == 0 {
                    self.line.raster = dot.line;
                    self.line.start = tick;
                }
                let code = if dot.colour.is_blanking() {
                    PixelCode::SOURCE_BLANK
                } else {
                    u32::from(dot.colour as u8)
                };
                self.codes[self.used] = PixelCode(SOURCE.pixel_tag() | code);
                self.used += 1;
            }
            Output::Sample(mean) => {
                if self.count == 0 {
                    self.first = tick / SAMPLE_TICKS - 1;
                }
                let pcm = i16::try_from(mean * 32_767 / FULL_GAIN).expect("unit Q24 mean");
                self.frames[self.count] = [pcm; 2];
                self.count += 1;
                if self.count == self.frames.len() {
                    self.flush_audio();
                }
            }
        }
    }

    fn flush_line(&mut self) {
        if self.used != 0 {
            let origin = self.line.start - self.line.start % LINE_TICKS;
            self.sink
                .raster_span(origin, self.line, &self.codes[..self.used]);
            self.used = 0;
        }
    }

    fn flush_audio(&mut self) {
        if self.count != 0 {
            self.sink.pcm(PcmBatch {
                first: self.first,
                rate: RATE,
                frames: &self.frames[..self.count],
            });
            self.count = 0;
        }
    }

    pub(crate) fn finish(mut self) {
        self.flush_line();
        self.flush_audio();
    }
}

/// A capture starting at the published cut and ending before dot zero of
/// the next field. Only a capture from a field boundary can be complete.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldTarget {
    pub target: Time,
    start: u64,
}

impl FieldTarget {
    pub(crate) fn next(start: Time) -> Option<Self> {
        let remaining = FIELD_TICKS - start.edge % FIELD_TICKS;
        Some(Self {
            target: PcfxTimebase.checked_deadline(start, remaining)?,
            start: start.edge,
        })
    }

    pub(crate) fn finish<'a>(self, cut: Time, writer: FieldWriter<'a>) -> Option<Field<'a>> {
        if cut != self.target || Self::next(Time::pcfx(self.start))? != self {
            return None;
        }
        let entered = self.start % FIELD_TICKS;
        let aligned = entered == 0;
        let mut field = writer.finish(FieldInfo {
            index: self.start / FIELD_TICKS,
            complete: aligned,
            aperture: Aperture::FullRaster,
            standard: VideoStandard::Ntsc,
            start: self.start,
            end: cut.edge,
            parity: Parity::Progressive,
            aligned,
            start_cut: (!aligned).then_some(FieldCut {
                raster: u16::try_from(entered / LINE_TICKS).ok()?,
                offset: entered % LINE_TICKS,
                line_ticks: LINE_TICKS,
            }),
        });
        field.source = SOURCE;
        field.info.complete &= field.lines.len() == LINES_PER_FIELD
            && field.lines.iter().zip(0_u16..).all(|(line, raster)| {
                line.raster == raster
                    && line.origin == self.start + u64::from(raster) * LINE_TICKS
                    && line.span_count == 1
                    && field
                        .spans
                        .get(line.first_span as usize)
                        .is_some_and(|span| {
                            (span.start, span.period, usize::from(span.count))
                                == (0, DOT_TICKS, DOTS_PER_LINE)
                        })
            });
        Some(field)
    }
}
