// SPDX-License-Identifier: MPL-2.0
//! Picture and sound output of the board (lib.rs notes 9 and 10).

use top_audio::{PsgMixer, RATE};
use top_bus::av::{
    Aperture, Field, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity, PcmBatch, PixelCode,
    SourceId, Span, VideoStandard as RasterStandard,
};
use top_core::System;
use top_intv::profile::VideoStandard;
use top_stic::{compose::WIDTH, picture::HEIGHT};
use top_time::Time;

use crate::{
    Intellivision,
    run::{domain, valid_cut},
};

/// Native code of a pixel outside the displayed area.
pub const BORDER: u32 = 1 << 19;

const SOURCE: SourceId = SourceId::Stic;

/// Border pixels left of the displayed area (U-4314).
pub const BORDER_LEFT: usize = 13;
/// Border pixels right of the displayed area, its last column included
/// (U-4314).
pub const BORDER_RIGHT: usize = 17;
/// Border lines above and below the displayed area (U-4314).
pub const BORDER_LINES: u16 = 24;
/// Codes of a line.
pub const LINE_CODES: usize = BORDER_LEFT + WIDTH - 1 + BORDER_RIGHT;

/// The displayed area ends with the frame, so the border below it is in the
/// next frame of the STIC. A field starts after that border.
const FIELD_LINE: u16 = BORDER_LINES;
/// First raster line of a field that is not blank on an NTSC board.
pub const FIRST_RASTER: u16 = first_raster(VideoStandard::Ntsc);
/// Lines of a field that are not blank.
pub const FIELD_LINES: u16 = ACTIVE_LINES + 2 * BORDER_LINES;
const ACTIVE_LINES: u16 = 192;
const _: () = assert!(HEIGHT == ACTIVE_LINES as usize);
/// Highest level the board hands to the mixer.
const LEVEL_LIMIT: u16 = 32_767;

/// First raster line of a field that is not blank (22 on NTSC, 72 on PAL).
#[must_use]
pub const fn first_raster(video: VideoStandard) -> u16 {
    video.lines_per_frame() - FIELD_LINES
}

/// What a line of the raster shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LineKind {
    Blank,
    Border,
    /// A line of the displayed area.
    Active(u16),
}

/// What the frame line at a number of lines after the interrupt shows.
pub(crate) const fn line_kind(line: u16, lines: u16) -> LineKind {
    let first_active = lines - ACTIVE_LINES;
    if line >= first_active {
        LineKind::Active(line - first_active)
    } else if line < FIELD_LINE || line >= first_active - BORDER_LINES {
        LineKind::Border
    } else {
        LineKind::Blank
    }
}

/// One line that is not blank.
#[derive(Clone, Copy, Debug)]
pub struct RasterLine<'a> {
    /// Machine cycle since power-on at which the line starts.
    pub cycle: u64,
    /// The displayed area on this line, in colour numbers. None on a line
    /// of the border.
    pub shown: Option<&'a [u8; WIDTH]>,
    /// Border colour.
    pub border: u8,
}

// Retain the board's original PCM gain. Its input is in native
// circuit units, independent of the SN76489 milli-level scale.
const PCM_FULL_SCALE: u16 = 48_000;

/// What the board hands to the host while it runs.
pub trait BoardSink {
    /// The next line. Lines come in order; those of a card row come together
    /// when the STIC draws the row, so up to one row early or late.
    fn line(&mut self, _: RasterLine<'_>) {}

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

    /// The sound chip drove `mix`, the sum of its channels, up to `tick`,
    /// with an optional signed offset from attached peripherals. An interval
    /// that ends on that tick is complete.
    pub(crate) fn hold_until(
        &mut self,
        tick: u64,
        mix: u32,
        voice_delta: i32,
        rate: u64,
        output: &mut impl BoardSink,
    ) {
        // The three outputs share one node. A third of their sum is at most
        // a full channel.
        let psg = i16::try_from(mix / 3).unwrap_or(i16::MAX);
        let level = if voice_delta == 0 {
            psg
        } else {
            let limit = i32::from(LEVEL_LIMIT);
            i16::try_from((i32::from(psg) + voice_delta).clamp(-limit, limit))
                .expect("clamped within LEVEL_LIMIT")
        };
        while self.next <= tick {
            self.mixer.hold_until(self.next, [level; 2]);
            let index = self.mixer.index();
            output.frame(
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

/// Joins the lines and frames of one run into batches. It is not machine
/// state: a run delivers everything before it returns.
pub(crate) struct Batches<'a, S: FrameSink> {
    sink: &'a mut S,
    video: VideoStandard,
    pixels: bool,
    pcm: [[i16; 2]; 128],
    frames: usize,
    first: u64,
}

impl<'a, S: FrameSink> Batches<'a, S> {
    pub(crate) fn new(sink: &'a mut S, video: VideoStandard) -> Self {
        Self {
            pixels: sink.wants_pixels(),
            video,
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
    fn line(&mut self, line: RasterLine<'_>) {
        if !self.pixels {
            return;
        }
        let border = PixelCode(SOURCE.pixel_tag() | BORDER | u32::from(line.border));
        let mut codes = [border; LINE_CODES];
        if let Some(shown) = line.shown {
            // The last column is border.
            for (code, colour) in codes[BORDER_LEFT..].iter_mut().zip(&shown[..WIDTH - 1]) {
                *code = PixelCode(SOURCE.pixel_tag() | u32::from(*colour));
            }
        }
        let start = line.cycle * self.video.ticks_per_cycle();
        let (_, raster, _) = position(self.video, start);
        self.sink.raster_span(
            start,
            Span {
                raster,
                start,
                period: self.video.ticks_per_crystal(),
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

/// Field, raster line and tick in that line of a tick. Field 0 is the short
/// one that power-on opens.
fn position(video: VideoStandard, tick: u64) -> (u64, u16, u64) {
    let line_ticks = video.ticks_per_line();
    let frame_ticks = video.ticks_per_frame();
    let field_start = u64::from(FIELD_LINE) * line_ticks;
    let shifted = tick + (frame_ticks - field_start);
    let entered = shifted % frame_ticks;
    let raster = u16::try_from(entered / line_ticks).expect("line of a field");
    (shifted / frame_ticks, raster, entered % line_ticks)
}

/// The interval from a cut to the next field boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldTarget {
    /// Exclusive cut at which the field is complete.
    pub target: Time,
    start: Time,
}

pub(crate) fn field_target(system: &System<Intellivision>) -> Option<FieldTarget> {
    let video = system.machine().board().profile().video;
    let start = system.cut();
    let (index, ..) = position(video, start.edge);
    let field_start = u64::from(FIELD_LINE) * video.ticks_per_line();
    let target = Time {
        domain: domain(video),
        edge: index * video.ticks_per_frame() + field_start,
    };
    valid_cut(video, target).then_some(FieldTarget { target, start })
}

pub(crate) fn finish_field<'a>(
    system: &System<Intellivision>,
    field: FieldTarget,
    writer: FieldWriter<'a>,
) -> Option<Field<'a>> {
    if system.cut() != field.target {
        return None;
    }
    let video = system.machine().board().profile().video;
    let line_ticks = video.ticks_per_line();
    let pixel_ticks = video.ticks_per_crystal();
    let first = first_raster(video);
    let (index, raster, offset) = position(video, field.start.edge);
    let aligned = raster == 0 && offset == 0;
    let mut captured = writer.finish(FieldInfo {
        index,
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
        start_cut: (!aligned).then_some(FieldCut {
            raster,
            offset,
            line_ticks,
        }),
    });
    captured.source = SOURCE;
    // A card row that is drawn after the cut may have lines from before it.
    let early = captured
        .lines
        .iter()
        .take_while(|line| line.origin < field.start.edge)
        .count();
    captured.lines = &captured.lines[early..];
    captured.info.complete &= captured.lines.len() == usize::from(FIELD_LINES)
        && captured.lines.iter().zip(first..).all(|(line, raster)| {
            line.raster == raster
                && line.origin == field.start.edge + u64::from(raster) * line_ticks
                && line.span_count == 1
                && captured
                    .spans
                    .get(line.first_span as usize)
                    .is_some_and(|span| {
                        (span.start, span.period, usize::from(span.count))
                            == (0, pixel_ticks, LINE_CODES)
                    })
        });
    Some(captured)
}

#[cfg(test)]
#[path = "output_tests.rs"]
mod tests;
