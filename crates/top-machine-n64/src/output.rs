// SPDX-License-Identifier: MPL-2.0
//! Picture and sound output (crate notes 8 to 10).

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    reason = "an average of 16-bit values has 16 bits, and a sample is short"
)]

use alloc::vec::Vec;

use top_bus::av::{
    Aperture, Field, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity, PcmBatch, PixelCode,
    SourceId, Span, VideoStandard,
};
use top_core::System;
use top_n64::clock::Standard;
use top_n64::mi::Interrupt;
use top_n64::rdram::Rdram;
use top_n64::scan::{DOTS, Scan};
use top_n64::vi::{Register, Vi};
use top_state::Pod;
use top_time::N64Timebase;

use crate::{Machine, run::N64};

const SOURCE: SourceId = SourceId::N64Vi;
const BLANK: PixelCode = PixelCode::rgb888(SOURCE, None);
/// Host frames in a second.
const RATE: u32 = 48_000;
/// Periods of the video clock in a dot.
const DOT_CLOCKS: u32 = 4;

/// Video clocks of a line and lines of a field while the interface is off:
/// the progressive picture of the standard (ADR-0059 §2; the line count of
/// PAL is 312.5 rounded up).
const fn nominal(standard: Standard) -> (u32, u16) {
    match standard {
        Standard::Ntsc => (3094, 263),
        Standard::Pal => (3178, 313),
        Standard::Mpal => (3090, 263),
    }
}

/// The position of the picture in its field.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Beam {
    /// The first line has started.
    #[id(1)]
    begun: bool,
    #[id(2)]
    raster: u16,
    /// Tick of the start of the field.
    #[id(3)]
    start: u64,
    /// Fields before this one.
    #[id(4)]
    fields: u64,
    #[id(5)]
    interlaced: bool,
    /// The field bit of the interface.
    #[id(6)]
    second: bool,
}

impl Default for Beam {
    fn default() -> Self {
        Self::blank()
    }
}

impl Beam {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            begun: false,
            raster: 0,
            start: 0,
            fields: 0,
            interlaced: false,
            second: false,
        }
    }
}

impl Beam {
    /// More lines than a field can have, also when the interface is switched
    /// on or off inside it.
    const MOST_LINES: u16 = 1024;

    /// Fields that have ended.
    pub(crate) const fn fields(&self) -> u64 {
        self.fields
    }

    pub(crate) const fn is_valid(&self, cut: u64) -> bool {
        self.raster < Self::MOST_LINES && self.start <= cut
    }

    /// Length of the present line in periods of the video clock.
    pub(crate) fn line_clocks(vi: &Vi, standard: Standard) -> u32 {
        if vi.running() {
            vi.line_clocks()
        } else {
            nominal(standard).0
        }
    }

    /// Moves to the line that starts at `now`.
    pub(crate) fn next_line(&mut self, vi: &mut Vi, standard: Standard, now: u64) -> Interrupt {
        if !self.begun {
            self.begun = true;
            return Interrupt::Unchanged;
        }
        let interrupt = vi.next_line();
        let wraps = if vi.running() {
            Vi::get(vi, Register::VCurrent) < 2
        } else {
            self.raster + 1 >= nominal(standard).1
        };
        if wraps || self.raster + 1 >= Self::MOST_LINES {
            self.raster = 0;
            self.start = now;
            self.fields += 1;
            self.interlaced = vi.running() && vi.interlaced();
            self.second = Vi::get(vi, Register::VCurrent) & 1 != 0;
        } else {
            self.raster += 1;
        }
        interrupt
    }
}

/// The digital to analogue converter, and the average for the host.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Converter {
    /// What it holds: left in the upper half, right in the lower.
    #[id(1)]
    held: u32,
    /// The second sample of the last fetch, if it has not been played.
    #[id(2)]
    second: Option<u32>,
    /// Sum of the held values over the ticks of the open frame.
    #[id(3)]
    area: [i64; 2],
    /// Everything before this tick is counted.
    #[id(4)]
    time: u64,
}

impl Default for Converter {
    fn default() -> Self {
        Self::blank()
    }
}

impl Converter {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            held: 0,
            second: None,
            area: [0; 2],
            time: 0,
        }
    }
}

const fn sides(sample: u32) -> [i16; 2] {
    let [a, b, c, d] = sample.to_be_bytes();
    [i16::from_be_bytes([a, b]), i16::from_be_bytes([c, d])]
}

impl Converter {
    pub(crate) const fn take_second(&mut self) -> Option<u32> {
        self.second.take()
    }

    /// Keeps the second of two samples and returns the first.
    pub(crate) const fn hold_second(&mut self, samples: [u32; 2]) -> u32 {
        self.second = Some(samples[1]);
        samples[0]
    }

    pub(crate) const fn set(&mut self, sample: u32) {
        self.held = sample;
    }

    /// Counts the time up to `tick` and hands out the frames that end.
    pub(crate) fn advance(&mut self, tick: u64, time: N64Timebase, picture: &mut Picture) {
        let period = time.host_sample();
        while self.time < tick {
            let end = (self.time / period + 1) * period;
            let until = end.min(tick);
            let ticks = (until - self.time) as i64;
            for (area, side) in self.area.iter_mut().zip(sides(self.held)) {
                *area += i64::from(side) * ticks;
            }
            self.time = until;
            if until == end {
                let area = core::mem::take(&mut self.area);
                let frame = area.map(|area| (area / period as i64) as i16);
                picture.sound(end / period - 1, frame);
            }
        }
    }

    /// The cut that the state belongs to.
    pub(crate) const fn time(&self) -> u64 {
        self.time
    }

    pub(crate) fn is_valid(&self, time: N64Timebase) -> bool {
        let open = (self.time % time.host_sample()) as i64;
        self.area
            .iter()
            .all(|area| (-0x8000 * open..=0x7fff * open).contains(area))
    }
}

/// A line of the picture.
struct Row {
    raster: u16,
    origin: u64,
    /// Ticks of a dot and of the line.
    dot: u64,
    length: u64,
    /// Dots of the line in [`Picture::codes`].
    first: usize,
    count: usize,
}

/// What the units made and the host has not taken yet. A run empties it.
#[derive(Default)]
pub(crate) struct Picture {
    /// Somebody wants the pixels.
    pub(crate) wanted: bool,
    rows: Vec<Row>,
    codes: Vec<PixelCode>,
    frames: Vec<[i16; 2]>,
    /// Index of the first of these frames.
    first_frame: u64,
}

impl Picture {
    /// Reads the line that starts at `now`. The filters have a state, so they
    /// run whether the pixels are wanted or not.
    #[allow(clippy::too_many_arguments, reason = "the parts of one machine")]
    pub(crate) fn line(
        &mut self,
        beam: &Beam,
        scan: &mut Scan,
        vi: &Vi,
        memory: &mut Rdram,
        now: u64,
        clocks: u32,
        video_clock: u64,
    ) {
        let mut dots = [0; DOTS];
        if vi.running() {
            scan.line(vi, memory, &mut dots);
        }
        if !self.wanted {
            return;
        }
        let first = self.codes.len();
        if vi.running() {
            // A dot that the end of the line cuts belongs to the border.
            let count = (clocks / DOT_CLOCKS) as usize;
            self.codes.extend(dots.iter().take(count).map(|dot| {
                let [_, red, green, blue] = dot.to_be_bytes();
                PixelCode::rgb888(SOURCE, Some([red, green, blue]))
            }));
        }
        self.rows.push(Row {
            raster: beam.raster,
            origin: now,
            dot: u64::from(DOT_CLOCKS) * video_clock,
            length: u64::from(clocks) * video_clock,
            first,
            count: self.codes.len() - first,
        });
    }

    fn sound(&mut self, index: u64, frame: [i16; 2]) {
        if self.frames.is_empty() {
            self.first_frame = index;
        }
        self.frames.push(frame);
    }

    /// Hands out everything.
    pub(crate) fn deliver(&mut self, sink: &mut impl FrameSink) {
        for row in self.rows.drain(..) {
            let mut span = |offset: u64, period: u64, codes: &[PixelCode]| {
                if period != 0 && !codes.is_empty() {
                    let span = Span {
                        raster: row.raster,
                        start: row.origin + offset,
                        period,
                    };
                    sink.raster_span(row.origin, span, codes);
                }
            };
            span(0, row.dot, &self.codes[row.first..row.first + row.count]);
            let end = row.dot * row.count as u64;
            span(end, row.length - end, &[BLANK]);
        }
        self.codes.clear();
        if !self.frames.is_empty() {
            sink.pcm(PcmBatch {
                first: self.first_frame,
                rate: RATE,
                frames: &self.frames,
            });
            self.frames.clear();
        }
    }
}

/// Preview of the field at a restored cut (ADR-0071 §3.4). Scan the restored
/// frame buffer with the final registers. Mid-field writes and the original
/// phase of the dither are lost, so this picture never supplies a digest.
pub(crate) fn redraw(machine: &mut Machine, writer: &mut FieldWriter<'_>) {
    let standard = machine.standard();
    let clock = machine.time().video_clock();
    let mut beam = machine.beam;
    let mut vi = machine.board.vi;
    let mut scan = machine.scan;
    let mut now = beam.start;
    let ram = &mut machine.board.ram;
    // A scan of an unmapped address can raise a memory interface error.
    // Only the preview may see it, even for an invalid frame buffer.
    let channel = *ram.channel();
    let picture = &mut machine.picture;
    picture.wanted = true;
    for raster in 0..=beam.raster {
        beam.raster = raster;
        vi.registers[Register::VCurrent as usize] = u32::from(raster) * 2 + u32::from(beam.second);
        let clocks = Beam::line_clocks(&vi, standard);
        picture.line(&beam, &mut scan, &vi, ram, now, clocks, clock);
        now += u64::from(clocks) * clock;
    }
    ram.set_channel(channel);
    picture.deliver(writer);
    picture.wanted = false;
}

/// The field that ends at the present cut, with the lines that `writer` has
/// captured.
pub(crate) fn finish_field<'a>(system: &System<N64>, writer: FieldWriter<'a>) -> Option<Field<'a>> {
    let machine = system.machine();
    let cut = system.cut();
    if machine.field_end(cut.edge) != cut.edge {
        return None;
    }
    let beam = &machine.beam;
    let standard = machine.params.standard();
    let mut field = writer.finish(FieldInfo {
        index: beam.fields,
        complete: true,
        aperture: Aperture::FullRaster,
        standard: match standard {
            Standard::Ntsc => VideoStandard::Ntsc,
            Standard::Pal => VideoStandard::Pal,
            Standard::Mpal => VideoStandard::PalM,
        },
        start: beam.start,
        end: cut.edge,
        parity: match (beam.interlaced, beam.second) {
            (false, _) => Parity::Progressive,
            (true, false) => Parity::Even,
            (true, true) => Parity::Odd,
        },
        aligned: true,
        start_cut: None,
    });
    field.source = SOURCE;
    let first = field.lines.first();
    field.info.aligned = first.is_some_and(|line| line.raster == 0 && line.origin == beam.start);
    if !field.info.aligned {
        // The capture began inside the field, at the start of a line.
        let line = u64::from(nominal(standard).0) * machine.time().video_clock();
        field.info.start_cut = first.map(|first| FieldCut {
            raster: first.raster,
            offset: 0,
            line_ticks: line,
        });
    }
    field.info.complete &= field.info.aligned
        && field.lines.len() == usize::from(beam.raster) + 1
        && (0..)
            .zip(field.lines)
            .all(|(raster, line)| line.raster == raster);
    Some(field)
}
