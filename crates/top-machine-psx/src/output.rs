// SPDX-License-Identifier: MPL-2.0
//! Picture and sound output on the kernel (crate note 14, and notes 13 and 15
//! of [`top_psx::board`]).

use top_audio::RATE;
use top_bus::av::{
    Aperture, Field, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity, PcmBatch, VideoStandard,
};
use top_core::System;
use top_psx::{
    VideoStandard as Standard,
    beam::{FieldFacts, standard_line},
    output::SOURCE,
};
use top_time::Time;

use crate::{machine::Machine, run::Psx};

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
