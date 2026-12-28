// SPDX-License-Identifier: MPL-2.0
//! Picture and sound output of the machine (lib.rs notes 6 and 7).

use top_audio::{PsgMixer, RATE};
use top_bus::av::{
    Aperture, Field, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity, PcmBatch, PixelCode,
    SourceId, Span, VideoStandard,
};
use top_channelf::{
    board::Output,
    video::{COLUMNS, Video},
};
use top_core::System;
use top_time::Time;

use crate::{ChannelF, Model, Timing, run::valid_cut};

const SOURCE: SourceId = SourceId::ChannelfCells;
/// Codes of a line, one for each cell.
pub const LINE_CODES: usize = COLUMNS;
/// Lines of an NTSC field. Size captures from the running machine's timing.
pub const LINES: u32 = Timing::FIRST_NTSC.lines_per_frame();
/// Divides the 16-bit level of the tone circuit (lib.rs note 7).
const LEVEL_DIVISOR: u16 = 6;
const LEVEL_LIMIT: u16 = u16::MAX / LEVEL_DIVISOR;

// Retain the board's original PCM gain. Its input is in native
// circuit units, independent of the SN76489 milli-level scale.
const PCM_FULL_SCALE: u16 = 48_000;

/// What the machine hands to the host while it runs.
pub(crate) trait BoardSink {
    /// A line starts at this tick.
    fn line(&mut self, _tick: u64, _video: &Video) {}

    /// One frame of the 48 kHz grid that starts at power-on.
    fn frame(&mut self, _index: u64, _frame: [i16; 2]) {}
}

impl BoardSink for () {}

/// The mixer and the end of its open interval, which follows from it.
pub(crate) struct Sound {
    mixer: PsgMixer,
    next: u64,
}

impl Sound {
    pub(crate) const COLD: Self = Self {
        mixer: PsgMixer::SILENT,
        next: 0,
    };

    pub(crate) fn new(mixer: PsgMixer, rate: u64) -> Self {
        Self {
            mixer,
            next: mixer.next_tick(rate),
        }
    }

    pub(crate) const fn mixer(&self) -> PsgMixer {
        self.mixer
    }

    /// An interval that ends on `tick` is complete.
    fn hold_until(&mut self, tick: u64, level: i16, rate: u64, sink: &mut impl BoardSink) {
        while self.next <= tick {
            self.mixer.hold_until(self.next, [level; 2]);
            let index = self.mixer.index();
            sink.frame(
                index,
                self.mixer.sample_with_full_scale(rate, PCM_FULL_SCALE),
            );
            self.next = self.mixer.next_tick(rate);
        }
        self.mixer.hold_until(tick, [level; 2]);
    }
}

/// Whether a saved mixer belongs to a machine at a cut.
pub(crate) fn mixer_valid(mixer: &PsgMixer, cut: u64, rate: u64) -> bool {
    mixer.at() == cut && mixer.valid_with_level_limit(rate, LEVEL_LIMIT)
}

/// The board's output on the machine's clock, through the mixer.
pub(crate) struct Wired<'a, S> {
    pub(crate) timing: Timing,
    pub(crate) sound: &'a mut Sound,
    pub(crate) sink: &'a mut S,
}

impl<S: BoardSink> Output for Wired<'_, S> {
    fn line(&mut self, clock: u64, video: &Video) {
        self.sink
            .line(clock * u64::from(self.timing.ticks_per_phi), video);
    }

    fn sound_until(&mut self, clock: u64, level: u16) {
        let level = i16::try_from(level / LEVEL_DIVISOR).unwrap_or(i16::MAX);
        let tick = clock * u64::from(self.timing.ticks_per_phi);
        self.sound
            .hold_until(tick, level, self.timing.tick_rate, self.sink);
    }
}

/// Joins the lines and frames of one run into batches. It is not machine
/// state: a run delivers everything before it returns.
pub(crate) struct Batches<'a, S: FrameSink> {
    sink: &'a mut S,
    pixels: bool,
    pcm: [[i16; 2]; 128],
    frames: usize,
    first: u64,
}

impl<'a, S: FrameSink> Batches<'a, S> {
    pub(crate) fn new(sink: &'a mut S) -> Self {
        Self {
            pixels: sink.wants_pixels(),
            sink,
            pcm: [[0; 2]; 128],
            frames: 0,
            first: 0,
        }
    }

    pub(crate) fn finish(&mut self) {
        if self.frames != 0 {
            self.sink.pcm(PcmBatch {
                first: self.first,
                rate: RATE,
                frames: &self.pcm[..self.frames],
            });
            self.frames = 0;
        }
    }
}

impl<S: FrameSink> BoardSink for Batches<'_, S> {
    fn line(&mut self, tick: u64, video: &Video) {
        if !self.pixels {
            return;
        }
        let row = usize::from(video.row_counter());
        let codes = video.row_colours(row).map_or(
            [PixelCode(SOURCE.pixel_tag() | PixelCode::SOURCE_BLANK); LINE_CODES],
            |colours| colours.map(|colour| PixelCode(SOURCE.pixel_tag() | u32::from(colour as u8))),
        );
        self.sink.raster_span(
            tick,
            Span {
                raster: video.state().line,
                start: tick,
                period: 1,
            },
            &codes,
        );
    }

    fn frame(&mut self, index: u64, frame: [i16; 2]) {
        if self.frames == 0 {
            self.first = index;
        }
        self.pcm[self.frames] = frame;
        self.frames += 1;
        if self.frames == self.pcm.len() {
            self.finish();
        }
    }
}

/// The interval from a cut to the end of the picture frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldTarget {
    /// Exclusive cut at which the field is complete.
    pub target: Time,
    start: Time,
}

pub(crate) fn field_target(system: &System<ChannelF>) -> Option<FieldTarget> {
    let start = system.cut();
    let ticks = u64::from(system.machine().timing().ticks_per_frame());
    let target = Time {
        edge: (start.edge / ticks + 1).checked_mul(ticks)?,
        ..start
    };
    valid_cut(system.machine().model(), target).then_some(FieldTarget { target, start })
}

pub(crate) fn finish_field<'a>(
    system: &System<ChannelF>,
    field: FieldTarget,
    writer: FieldWriter<'a>,
) -> Option<Field<'a>> {
    if system.cut() != field.target {
        return None;
    }
    let timing = system.machine().timing();
    let frame_ticks = u64::from(timing.ticks_per_frame());
    let line_ticks = u64::from(timing.ticks_per_line());
    let start = field.start.edge;
    let entered = start % frame_ticks;
    let aligned = entered == 0;
    let raster = u16::try_from(entered / line_ticks).expect("a line of the frame");
    let mut captured = writer.finish(FieldInfo {
        index: start / frame_ticks,
        complete: aligned,
        aperture: Aperture::FullRaster,
        standard: match system.machine().model() {
            Model::FirstNtsc | Model::SecondNtsc => VideoStandard::Ntsc,
            Model::FirstPal | Model::SecondPal => VideoStandard::Pal,
        },
        start,
        end: field.target.edge,
        parity: Parity::Progressive,
        aligned,
        start_cut: (!aligned).then_some(FieldCut {
            raster,
            offset: entered % line_ticks,
            line_ticks,
        }),
    });
    captured.source = SOURCE;
    captured.info.complete &= captured.lines.len() == timing.lines_per_frame() as usize
        && captured.lines.iter().zip(0_u16..).all(|(line, raster)| {
            line.raster == raster
                && line.origin == start + u64::from(raster) * line_ticks
                && line.span_count == 1
                && captured
                    .spans
                    .get(line.first_span as usize)
                    .is_some_and(|span| {
                        (span.start, span.period, span.count as usize) == (0, 1, LINE_CODES)
                    })
        });
    Some(captured)
}

#[cfg(test)]
#[path = "output_tests.rs"]
mod tests;
