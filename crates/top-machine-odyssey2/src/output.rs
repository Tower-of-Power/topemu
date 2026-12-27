// SPDX-License-Identifier: MPL-2.0
//! Picture and sound output on the kernel (notes 7 and 8 of the crate
//! header).

use top_audio::{RATE, a2600::TiaMixer, grid_tick};
use top_bus::av::{
    Aperture, Field, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity, PcmBatch, PixelCode,
    SourceId, Span, VideoStandard as RasterStandard,
};
use top_core::System;
use top_i8244::{HBLANK_START, LAST_PICTURE_LINE};
use top_odyssey2::profile::{ConsoleModel, VideoStandard};
use top_time::{Odyssey2Timebase, Time};

use crate::{
    Machine, Odyssey2, Sink,
    machine::{timebase, video_model},
    run::valid_cut,
    voice::VoiceScalars,
};

/// Output of one volume step of the chip. Level 15 is 15,360 of 32,767
/// (U-4204).
const STEP: u16 = 1_024;

/// Revision of the sound projection: the mixer, its grid and [`STEP`].
pub(crate) const SOUND_REVISION: u16 = 1;

const SOURCE: SourceId = SourceId::I8244;

/// Codes of the longest line.
const LINE_CODES: usize = 456;

/// The held level of the console on the 48 kHz grid (note 8).
///
/// The shared mixer takes a whole number of ticks per second, and the NTSC
/// rate is a fraction. It therefore counts ticks divided by the denominator
/// of the rate, which makes both the rate and every tick whole.
pub(crate) struct Sound<'a> {
    pub(crate) mixer: &'a mut TiaMixer,
    pub(crate) grid: Odyssey2Timebase,
}

impl Sound<'_> {
    /// The output is `level` from `tick` on. A frame that ends on that tick
    /// keeps the earlier level.
    pub(crate) fn set(&mut self, tick: u64, level: u16, sink: &mut (impl Sink + ?Sized)) {
        self.advance(tick, true, sink);
        self.mixer.set_level(level);
    }

    /// Accounts the held level up to a cut. A frame that ends on the cut
    /// belongs to the next run.
    pub(crate) fn finish(&mut self, cut: u64, sink: &mut (impl Sink + ?Sized)) {
        self.advance(cut, false, sink);
    }

    fn advance(&mut self, tick: u64, through: bool, sink: &mut (impl Sink + ?Sized)) {
        let (rate, parts) = self.grid.rate();
        self.mixer
            .advance(tick * parts, rate, through, |index, frame| {
                sink.frame(index, frame);
            });
    }
}

/// Output of a chip level, 0 to 15, and of The Voice if it is there.
pub(crate) fn volume(level: u8, voice: Option<&VoiceScalars>) -> u16 {
    u16::from(level) * STEP + voice.map_or(0, VoiceScalars::output)
}

/// Whether a saved mixer belongs to a machine at `cut` whose output is
/// `level`.
pub(crate) fn sound_valid(mixer: &TiaMixer, grid: Odyssey2Timebase, cut: u64, level: u16) -> bool {
    let (rate, parts) = grid.rate();
    let now = cut * parts;
    mixer.valid(rate)
        && mixer.at() == now
        && mixer.level() == level
        // Every frame that ends before the cut is out, and no other.
        && match mixer.index().checked_sub(1) {
            None => now == 0,
            Some(last) => grid_tick(last, rate) < now,
        }
        && mixer.next_tick(rate) >= now
}

/// Native code of one half dot.
fn pixel(colour: Option<u8>) -> PixelCode {
    PixelCode(SOURCE.pixel_tag() | colour.map_or(PixelCode::SOURCE_BLANK, u32::from))
}

/// Joins the half dots and frames of one run into batches. It is not machine
/// state: a run delivers everything before it returns.
pub(crate) struct Batches<'a, S: FrameSink> {
    sink: &'a mut S,
    pixels: bool,
    period: u64,
    codes: [PixelCode; LINE_CODES],
    len: usize,
    /// Line, half dot and tick of the first retained code.
    first: (u16, u16, u64),
    pcm: [[i16; 2]; 128],
    frames: usize,
    first_frame: u64,
}

impl<'a, S: FrameSink> Batches<'a, S> {
    pub(crate) fn new(sink: &'a mut S, model: ConsoleModel) -> Self {
        Self {
            pixels: sink.wants_pixels(),
            sink,
            period: timebase(model).half_dot(),
            codes: [PixelCode(0); LINE_CODES],
            len: 0,
            first: (0, 0, 0),
            pcm: [[0; 2]; 128],
            frames: 0,
            first_frame: 0,
        }
    }

    fn flush_codes(&mut self) {
        if self.len != 0 {
            let (raster, half_dot, start) = self.first;
            self.sink.raster_span(
                // Power-on is one half dot into line 0, so the origin of that
                // one line is taken as tick zero.
                start.saturating_sub(u64::from(half_dot) * self.period),
                Span {
                    raster,
                    start,
                    period: self.period,
                },
                &self.codes[..self.len],
            );
            self.len = 0;
        }
    }

    fn flush_frames(&mut self) {
        if self.frames != 0 {
            self.sink.pcm(PcmBatch {
                first: self.first_frame,
                rate: RATE,
                frames: &self.pcm[..self.frames],
            });
            self.frames = 0;
        }
    }

    pub(crate) fn finish(mut self) {
        self.flush_codes();
        self.flush_frames();
    }
}

impl<S: FrameSink> Sink for Batches<'_, S> {
    fn half_dot(&mut self, tick: u64, line: u16, half_dot: u16, colour: Option<u8>) {
        if !self.pixels {
            return;
        }
        if half_dot == 0 {
            self.flush_codes();
        }
        if self.len == 0 {
            self.first = (line, half_dot, tick);
        }
        self.codes[self.len] = pixel(colour);
        self.len += 1;
    }

    fn frame(&mut self, index: u64, frame: [i16; 2]) {
        if self.frames == 0 {
            self.first_frame = index;
        }
        self.pcm[self.frames] = frame;
        self.frames += 1;
        if self.frames == self.pcm.len() {
            self.flush_frames();
        }
    }
}

/// The interval from a cut to the next field boundary (note 7).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldTarget {
    /// Exclusive cut at which the field is complete.
    pub target: Time,
    start: u64,
    index: u64,
    /// The interval starts at a field boundary.
    aligned: bool,
}

/// First cut at or after the start of the line that follows picture `index`.
/// Position 0 of a line comes one half dot before the line's multiple,
/// because power-on is at position 1.
fn boundary(grid: Odyssey2Timebase, index: u64) -> Option<u64> {
    let first = u64::from(LAST_PICTURE_LINE + 1) * grid.line() - grid.half_dot();
    index
        .checked_mul(grid.field())?
        .checked_add(first)?
        .checked_next_multiple_of(grid.machine_cycle())
}

pub(crate) fn field_target(system: &System<Odyssey2>) -> Option<FieldTarget> {
    let grid = system.machine().timebase();
    let start = system.cut().edge;
    // The estimate is the field of the cut or the one before its boundary.
    let mut index = start / grid.field();
    if boundary(grid, index)? <= start {
        index += 1;
    }
    let target = Time::odyssey2(boundary(grid, index)?);
    let previous = index.checked_sub(1).and_then(|index| boundary(grid, index));
    valid_cut(target).then_some(FieldTarget {
        target,
        start,
        index,
        aligned: previous == Some(start),
    })
}

pub(crate) fn finish_field<'a>(
    system: &System<Odyssey2>,
    field: FieldTarget,
    writer: FieldWriter<'a>,
) -> Option<Field<'a>> {
    if system.cut() != field.target {
        return None;
    }
    let model = system.machine().model();
    let grid = Machine::timebase(system.machine());
    let chip = video_model(model);
    let width = u64::from(chip.half_dots());
    let position = field.start.div_ceil(grid.half_dot()) + 1;
    let line = position / width % u64::from(chip.lines());
    let mut captured = writer.finish(FieldInfo {
        index: field.index,
        complete: field.aligned,
        aperture: Aperture::FullRaster,
        standard: match model.video_standard() {
            // The Brazilian console has NTSC timing.
            VideoStandard::Ntsc | VideoStandard::PalM => RasterStandard::Ntsc,
            VideoStandard::Pal => RasterStandard::Pal,
        },
        start: field.start,
        end: field.target.edge,
        parity: Parity::Progressive,
        aligned: field.aligned,
        start_cut: (!field.aligned).then(|| FieldCut {
            raster: u16::try_from(line).expect("line of a field"),
            offset: position % width * grid.half_dot(),
            line_ticks: grid.line(),
        }),
    });
    captured.source = SOURCE;
    captured.info.complete &= picture_is_whole(&captured, grid.half_dot());
    Some(captured)
}

/// Whether every picture line is there once, in order, up to its horizontal
/// blank.
fn picture_is_whole(field: &Field<'_>, period: u64) -> bool {
    let mut picture = field
        .lines
        .iter()
        .filter(|line| line.raster <= LAST_PICTURE_LINE);
    (0..=LAST_PICTURE_LINE).all(|raster| {
        picture.next().is_some_and(|line| {
            line.raster == raster
                && line.span_count == 1
                && field
                    .spans
                    .get(line.first_span as usize)
                    .is_some_and(|span| {
                        (span.start, span.period) == (0, period) && span.count >= HBLANK_START
                    })
        })
    }) && picture.next().is_none()
}

#[cfg(test)]
#[path = "output_tests.rs"]
mod tests;
