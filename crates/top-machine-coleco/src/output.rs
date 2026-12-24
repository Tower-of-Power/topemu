// SPDX-License-Identifier: MPL-2.0
//! Picture and sound output of the board (crate notes 8 and 9).

use top_audio::RATE;
use top_bus::av::{
    Aperture, Field, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity, PcmBatch, PixelCode,
    SourceId, Span, VideoStandard as RasterStandard,
};
use top_coleco::timing::{ACTIVE_LINES, DOT_TICKS, LINE_TICKS};
use top_core::System;
use top_time::Time;
use top_vdp::{
    sms::{VideoSample, VideoSignal},
    ti::{PICTURE_DOTS, TiOutput},
};

use crate::{Coleco, VideoStandard, run::valid_cut};

/// Border flag of the discrete TI source, as the SG-1000 board sets it.
const BORDER: u32 = 1 << 19;
const SOURCE: SourceId = SourceId::DiscreteTiVdp;
const DOT: u64 = DOT_TICKS as u64;
const LINE: u64 = LINE_TICKS as u64;

/// What the board hands to the host while it runs.
pub trait BoardSink {
    /// One dot of the picture or its horizontal borders.
    fn dot(&mut self, _: VideoSample) {}

    /// One frame of the 48 kHz grid that starts at power on.
    fn frame(&mut self, _index: u64, _frame: [i16; 2]) {}
}

impl BoardSink for () {}

/// Native code of one dot: the resolved palette index, the output part and
/// the border flag.
fn pixel(signal: VideoSignal) -> PixelCode {
    let ti = |output, index| {
        let part = match output {
            TiOutput::Composite => PixelCode::TI_COMPOSITE,
            TiOutput::Component => PixelCode::TI_COMPONENT,
        };
        part | u32::from(index)
    };
    PixelCode(match signal {
        VideoSignal::ActiveTi(output, index) => ti(output, index),
        VideoSignal::BorderTi(output, index) => BORDER | ti(output, index),
        // The discrete chip has no other signal.
        VideoSignal::Active(_)
        | VideoSignal::Border(_)
        | VideoSignal::ActiveRgb444(_)
        | VideoSignal::BorderRgb444(_)
        | VideoSignal::Blank
        | VideoSignal::Sync => PixelCode::SOURCE_BLANK,
    })
}

/// Joins the dots and frames of one run into batches. It is not machine
/// state: a run delivers everything before it returns.
pub(crate) struct Batches<'a, S: FrameSink> {
    sink: &'a mut S,
    pixels: bool,
    codes: [PixelCode; PICTURE_DOTS as usize],
    dots: u16,
    /// Position of the first retained dot.
    line: u16,
    x: u16,
    tick: u64,
    pcm: [[i16; 2]; 128],
    frames: usize,
    first: u64,
}

impl<'a, S: FrameSink> Batches<'a, S> {
    pub(crate) fn new(sink: &'a mut S) -> Self {
        Self {
            pixels: sink.wants_pixels(),
            sink,
            codes: [PixelCode(0); PICTURE_DOTS as usize],
            dots: 0,
            line: 0,
            x: 0,
            tick: 0,
            pcm: [[0; 2]; 128],
            frames: 0,
            first: 0,
        }
    }

    fn flush_dots(&mut self) {
        if self.dots != 0 {
            self.sink.raster_span(
                self.tick - u64::from(self.x) * DOT,
                Span {
                    raster: self.line,
                    start: self.tick,
                    period: DOT,
                },
                &self.codes[..usize::from(self.dots)],
            );
            self.dots = 0;
        }
    }

    fn flush_frames(&mut self) {
        if self.frames != 0 {
            self.sink.pcm(PcmBatch {
                first: self.first,
                rate: RATE,
                frames: &self.pcm[..self.frames],
            });
            self.frames = 0;
        }
    }

    pub(crate) fn finish(mut self) {
        self.flush_dots();
        self.flush_frames();
    }
}

impl<S: FrameSink> BoardSink for Batches<'_, S> {
    fn dot(&mut self, sample: VideoSample) {
        if !self.pixels {
            return;
        }
        if self.dots == 0 {
            (self.line, self.x, self.tick) = (sample.line, sample.x, sample.tick);
        }
        self.codes[usize::from(self.dots)] = pixel(sample.signal);
        self.dots += 1;
        // The chip emits the dots of a line in order and without gaps.
        if sample.x + 1 == PICTURE_DOTS {
            self.flush_dots();
        }
    }

    fn frame(&mut self, index: u64, frame: [i16; 2]) {
        if self.frames == 0 {
            self.first = index;
        }
        self.pcm[self.frames] = frame;
        self.frames += 1;
        if self.frames == self.pcm.len() {
            self.flush_frames();
        }
    }
}

/// The interval from a cut to the next field boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldTarget {
    /// Exclusive cut at which the field is complete.
    pub target: Time,
    start: Time,
    index: u64,
}

pub(crate) fn field_target(system: &System<Coleco>) -> Option<FieldTarget> {
    let start = system.cut();
    let ticks = system.machine().board.profile().video().field_ticks();
    let index = start.edge / ticks;
    let target = Time::md(index.checked_add(1)?.checked_mul(ticks)?);
    valid_cut(target).then_some(FieldTarget {
        target,
        start,
        index,
    })
}

pub(crate) fn finish_field<'a>(
    system: &System<Coleco>,
    field: FieldTarget,
    writer: FieldWriter<'a>,
) -> Option<Field<'a>> {
    let video = system.machine().board.profile().video();
    let entered = field.start.edge % video.field_ticks();
    let aligned = entered == 0;
    let info = FieldInfo {
        index: field.index,
        complete: aligned,
        aperture: Aperture::FullRaster,
        standard: match video {
            VideoStandard::Ntsc => RasterStandard::Ntsc,
            VideoStandard::Pal => RasterStandard::Pal,
        },
        start: field.start.edge,
        end: field.target.edge,
        parity: Parity::Progressive,
        aligned,
        start_cut: (!aligned).then(|| FieldCut {
            raster: u16::try_from(entered / LINE).expect("line of a field"),
            offset: entered % LINE,
            line_ticks: LINE,
        }),
    };
    if system.cut() != field.target {
        return None;
    }
    let mut captured = writer.finish(info);
    captured.source = SOURCE;
    captured.info.complete &= captured.lines.len() == usize::from(ACTIVE_LINES)
        && captured.lines.iter().zip(0..).all(|(line, raster)| {
            line.raster == raster
                && line.origin == info.start + u64::from(raster) * LINE
                && line.span_count == 1
                && captured
                    .spans
                    .get(line.first_span as usize)
                    .is_some_and(|span| {
                        (span.start, span.period, span.count) == (0, DOT, PICTURE_DOTS)
                    })
        });
    Some(captured)
}
