// SPDX-License-Identifier: MPL-2.0
//! Picture and sound output (crate notes 13 to 15).

use alloc::vec::Vec;

use top_audio::{CdResampler, RATE};
use top_bus::av::{
    Aperture, Field, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity, PcmBatch, PixelCode,
    SourceId, Span, VideoStandard,
};
use top_core::System;
use top_psx::VideoStandard as Standard;
use top_psx_gpu::VideoMemory;
use top_state::Pod;
use top_time::{PsxTimebase, Time};

use crate::{
    beam::{Beam, FieldFacts, standard_line},
    machine::Machine,
    run::Psx,
};

const SOURCE: SourceId = SourceId::PsxGpu;
const BLANK: PixelCode = PixelCode::rgb888(SOURCE, None);

/// The sound on the 48 kHz grid (note 15).
#[derive(Clone, Copy, Pod)]
pub(crate) struct Sound {
    #[id(1)]
    filter: CdResampler,
    /// Index of the next frame.
    #[id(2)]
    next: u64,
}

impl Sound {
    pub(crate) const fn new() -> Self {
        Self {
            filter: CdResampler::SILENT,
            next: 0,
        }
    }

    /// The path of a machine that starts at `tick`.
    #[cfg(test)]
    pub(crate) const fn starting_at(tick: u64, time: PsxTimebase) -> Self {
        Self {
            next: tick.div_ceil(time.host_sample()),
            ..Self::new()
        }
    }

    /// Makes the frames before `tick`. Frame n belongs to tick n of the
    /// grid.
    pub(crate) fn advance(&mut self, tick: u64, time: PsxTimebase, frames: &mut Vec<[i16; 2]>) {
        while self.next * time.host_sample() < tick {
            frames.push(
                self.filter
                    .pull()
                    .map(|side| side.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16),
            );
            self.next += 1;
        }
    }

    /// A sample leaves the sound chip. The frames before it are made.
    pub(crate) fn push(&mut self, sample: [i16; 2]) {
        self.filter.push(sample);
    }

    pub(crate) const fn next(&self) -> u64 {
        self.next
    }

    /// Whether every frame before `tick` is out, and no other.
    pub(crate) const fn is_valid(&self, tick: u64, time: PsxTimebase) -> bool {
        self.filter.valid() && self.next == tick.div_ceil(time.host_sample())
    }
}

/// One line of the picture: a blank border, the shown dots and a blank
/// border. A border without length is left out.
struct Row {
    raster: u16,
    /// Tick of the start of the line.
    origin: u64,
    /// Ticks from there to the first shown dot, and those of one dot.
    border: u64,
    period: u64,
    line: u64,
    first: usize,
    count: usize,
}

/// The lines finished and not handed out yet. Not part of the state: a run
/// empties it after each part of a step.
#[derive(Default)]
pub(crate) struct Picture {
    /// Somebody wants the lines.
    pub(crate) wanted: bool,
    rows: Vec<Row>,
    codes: Vec<PixelCode>,
}

impl Picture {
    /// Reads the line that the beam is in. `now` is the present tick.
    pub(crate) fn read(&mut self, beam: &Beam, memory: &VideoMemory, now: u64, time: PsxTimebase) {
        if !self.wanted {
            return;
        }
        let shown = beam.shown();
        let first = self.codes.len();
        let clock = time.video_clock();
        let line = beam.length();
        let period = beam.shown_dot() * clock;
        let mut border = 0;
        if !shown.off && !beam.in_vblank() {
            let (start, dots) = shown.range(beam.shown_dot() as u32);
            let place = u64::from(start) * clock;
            let room = line.saturating_sub(place) / period;
            let dots = u64::from(dots).min(room);
            if dots > 0 {
                border = place;
                let line = shown.memory_line(beam.row(), beam.odd_field());
                self.codes.resize(first + dots as usize, BLANK);
                shown.colours(memory, line, &mut self.codes[first..], |colour| {
                    PixelCode::rgb888(SOURCE, Some(colour))
                });
            }
        }
        self.rows.push(Row {
            raster: beam.line(),
            origin: now - beam.into(),
            border,
            period,
            line,
            first,
            count: self.codes.len() - first,
        });
    }

    fn deliver(&mut self, sink: &mut impl FrameSink) {
        for row in self.rows.drain(..) {
            let mut span = |offset: u64, period: u64, codes: &[PixelCode]| {
                if period > 0 && !codes.is_empty() {
                    let span = Span {
                        raster: row.raster,
                        start: row.origin + offset,
                        period,
                    };
                    sink.raster_span(row.origin, span, codes);
                }
            };
            span(0, row.border, &[BLANK]);
            let codes = &self.codes[row.first..row.first + row.count];
            span(row.border, row.period, codes);
            let end = row.border + row.period * row.count as u64;
            span(end, row.line - end, &[BLANK]);
        }
        self.codes.clear();
    }
}

impl Machine {
    /// Hands out what the last part of a step made.
    pub(crate) fn deliver(&mut self, sink: &mut impl FrameSink) {
        self.board.picture.deliver(sink);
        let frames = &mut self.board.frames;
        if !frames.is_empty() {
            sink.pcm(PcmBatch {
                first: self.board.sound.next() - frames.len() as u64,
                rate: RATE,
                frames,
            });
            frames.clear();
        }
    }
}

/// Fields that have ended since power on.
pub(crate) const fn fields_completed(system: &System<Psx>) -> u64 {
    system.machine().board.beam.fields()
}

/// The start of the next field if the display mode stays as it is.
pub(crate) fn field_candidate(system: &System<Psx>) -> Option<Time> {
    let board = &system.machine().board;
    let time = board.timebase();
    let left = board.beam.field_left(time, board.gpu.display());
    let target = Time::psx(board.edge().checked_add(left)?);
    time.is_live(target).then_some(target)
}

/// The last field that ended, with the lines that `writer` has captured.
pub(crate) fn finish_field<'a>(system: &System<Psx>, writer: FieldWriter<'a>) -> Option<Field<'a>> {
    let board = &system.machine().board;
    let beam = &board.beam;
    let index = beam.fields().checked_sub(1)?;
    let FieldFacts {
        start,
        lines,
        odd,
        interlaced,
        pal,
    } = beam.last_field();
    if start == beam.field_start() {
        // A reset came after it.
        return None;
    }
    let standard = if pal { Standard::Pal } else { Standard::Ntsc };
    let mut field = writer.finish(FieldInfo {
        index,
        complete: true,
        aperture: Aperture::FullRaster,
        standard: match standard {
            Standard::Pal => VideoStandard::Pal,
            Standard::Ntsc => VideoStandard::Ntsc,
        },
        start,
        end: beam.field_start(),
        parity: match (interlaced, odd) {
            (false, _) => Parity::Progressive,
            (true, false) => Parity::Even,
            (true, true) => Parity::Odd,
        },
        aligned: true,
        start_cut: None,
    });
    field.source = SOURCE;
    let first = field.lines.first();
    field.info.aligned = first.is_some_and(|line| line.raster == 0 && line.origin == start);
    if !field.info.aligned {
        // The capture began inside the field, at the start of a line.
        field.info.start_cut = first.map(|line| FieldCut {
            raster: line.raster,
            offset: 0,
            line_ticks: standard_line(board.timebase(), standard),
        });
    }
    field.info.complete &= field.lines.len() == usize::from(lines)
        && field.info.aligned
        && (0..lines)
            .zip(field.lines)
            .all(|(raster, line)| line.raster == raster);
    Some(field)
}

#[cfg(test)]
#[path = "output_tests.rs"]
mod tests;
