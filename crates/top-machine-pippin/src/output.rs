// SPDX-License-Identifier: MPL-2.0
//! The picture as the host gets it (crate notes 12 to 14).

use alloc::vec::Vec;

use top_bus::av::{
    Aperture, Field, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity, PixelCode, SourceId,
    Span, VideoStandard,
};
use top_core::System;
use top_pippin::video::VideoController;
use top_time::{PippinTimebase, Time};

use crate::{beam::Beam, run::Pippin};

const SOURCE: SourceId = SourceId::PippinVideo;
const BLANK: PixelCode = PixelCode::rgb888(SOURCE, None);

/// One line: a blank border, the shown pixels and a blank border.
struct Row {
    raster: u16,
    /// First tick of the line, and its length.
    origin: u64,
    ticks: u64,
    /// Ticks from the start to the shown pixels, and those of one pixel.
    border: u64,
    period: u64,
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
    /// One line in work, kept for its memory.
    line: Vec<[u8; 3]>,
    /// The picture started or stopped at this tick, after the lines.
    restart: Option<u64>,
}

impl Picture {
    /// Reads the line that the raster is at the end of.
    pub(crate) fn read(&mut self, beam: &Beam, video: &VideoController, memory: &[u8]) {
        if !self.wanted {
            return;
        }
        let (origin, end) = beam.line_ticks();
        let ticks = end - origin;
        let timing = beam.timing();
        let mut row = Row {
            raster: beam.line(),
            origin,
            ticks,
            border: ticks,
            period: 0,
            first: self.codes.len(),
            count: 0,
        };
        if timing.shows(beam.line()) {
            let pixels = u64::from(timing.pixels);
            let count = usize::from(timing.right - timing.left);
            self.line.clear();
            self.line.resize(count, [0; 3]);
            if video.scan_out(memory, beam.line() - timing.top, &mut self.line) {
                row.border = ticks * u64::from(timing.left) / pixels;
                row.period = ticks / pixels;
                row.count = count;
                let codes = self.line.iter();
                self.codes
                    .extend(codes.map(|&colour| PixelCode::rgb888(SOURCE, Some(colour))));
            }
        }
        self.rows.push(row);
    }

    /// The picture starts or stops at `tick`.
    pub(crate) fn restart(&mut self, tick: u64) {
        if self.wanted {
            self.restart = Some(tick);
        }
    }

    /// Forgets what is not handed out: a run that ends before it.
    pub(crate) fn drop_lines(&mut self) {
        self.rows.clear();
        self.codes.clear();
        self.restart = None;
    }

    pub(crate) fn deliver(&mut self, sink: &mut impl FrameSink) {
        if !self.rows.is_empty() {
            for row in &self.rows {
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
                span(end, row.ticks - end, &[BLANK]);
            }
            self.rows.clear();
            self.codes.clear();
        }
        if let Some(tick) = self.restart.take() {
            sink.field_restart(tick);
        }
    }
}

/// The cut at which the present frame ends if nothing changes.
pub(crate) fn field_candidate(system: &System<Pippin>) -> Option<Time> {
    let board = &system.machine().board;
    let end = board.beam.frame_end(board.generator.clock())?;
    let edge = end.checked_next_multiple_of(PippinTimebase::CORE_CLOCK)?;
    let target = Time::pippin(edge);
    PippinTimebase.is_live(target).then_some(target)
}

/// The last frame that ended, with the lines that `writer` has captured.
pub(crate) fn finish_field<'a>(
    system: &System<Pippin>,
    writer: FieldWriter<'a>,
) -> Option<Field<'a>> {
    let beam = &system.machine().board.beam;
    let (start, end) = beam.last_frame()?;
    let index = beam.fields().checked_sub(1)?;
    let lines = beam.timing().lines;
    let mut field = writer.finish(FieldInfo {
        index,
        complete: true,
        aperture: Aperture::FullRaster,
        // The label of a 60 Hz class picture; it has no colour carrier.
        standard: VideoStandard::Ntsc,
        start,
        end,
        parity: Parity::Progressive,
        aligned: true,
        start_cut: None,
    });
    field.source = SOURCE;
    let first = field.lines.first();
    field.info.aligned = first.is_some_and(|line| line.raster == 0 && line.origin == start);
    if !field.info.aligned {
        // The capture began inside the frame, at the start of a line.
        field.info.start_cut = first.map(|line| FieldCut {
            raster: line.raster,
            offset: 0,
            line_ticks: (end - start) / u64::from(lines),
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
