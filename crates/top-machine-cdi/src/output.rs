// SPDX-License-Identifier: MPL-2.0
//! The picture as fields and the sound in batches (notes 12 and 17 of the
//! crate header).

use top_audio::RATE;
use top_bus::av::{
    Aperture, Field, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity, PcmBatch, PixelCode,
    SourceId, Span, VideoStandard,
};
use top_mcd212::{beam::Line, render::LINE_PIXELS};
use top_time::{CdiStandard, Time};

use crate::board::{Board, ScanLine, Sink};

const SOURCE: SourceId = SourceId::CdiMcd212;

/// Most rows of one field.
pub const FIELD_ROWS: usize = 280;
/// Most pixel codes of one field.
pub const FIELD_CODES: usize = FIELD_ROWS * LINE_PIXELS;

/// The two events that ADR-0054 §5 wants to hear about.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Report {
    /// [`Sink::mmu_fault`].
    MmuFault { address: u32 },
    /// [`Sink::refused_rerun`].
    RefusedRerun { pc: u32, special: u16 },
}

/// Turns the lines of a run into spans for the host, passes its sound on, and
/// gives `fault` every [`Report`] with its tick.
pub struct Output<'a, S: FrameSink, F: FnMut(u64, Report)> {
    pub frame: &'a mut S,
    pub fault: F,
}

impl<S: FrameSink, F: FnMut(u64, Report)> Sink for Output<'_, S, F> {
    fn line(&mut self, line: &ScanLine<'_>) {
        let Line::Active(row) = line.line else {
            return;
        };
        if !self.frame.wants_pixels() {
            return;
        }
        let mut codes = [PixelCode(0); LINE_PIXELS];
        for (code, colour) in codes.iter_mut().zip(line.pixels) {
            let [_, red, green, blue] = colour.to_be_bytes();
            *code = PixelCode::rgb888(SOURCE, Some([red, green, blue]));
        }
        self.frame.raster_span(
            line.tick,
            Span {
                raster: small(row),
                start: line.start,
                period: line.period,
            },
            &codes[..line.pixels.len()],
        );
    }

    fn mmu_fault(&mut self, tick: u64, address: u32) {
        (self.fault)(tick, Report::MmuFault { address });
    }

    fn refused_rerun(&mut self, tick: u64, pc: u32, special: u16) {
        (self.fault)(tick, Report::RefusedRerun { pc, special });
    }

    fn sound(&mut self, first: u64, frames: &[[i16; 2]]) {
        self.frame.pcm(PcmBatch {
            first,
            rate: RATE,
            frames,
        });
    }
}

fn small(row: u32) -> u16 {
    u16::try_from(row).expect("a field has at most 280 rows")
}

/// The interval from a cut to the next start of a field, if the program
/// leaves the picture format alone until then.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldTarget {
    /// Exclusive cut at which the field is complete.
    pub target: Time,
    start: u64,
    index: u64,
    /// The interval starts with a field.
    aligned: bool,
    start_cut: Option<FieldCut>,
}

impl Board {
    /// Where to run to from `cut` for the rest of its field. `None` past the
    /// end of the timebase.
    #[must_use]
    pub fn field_target(&self, cut: Time) -> Option<FieldTarget> {
        let boundary = self.next_field();
        // The cut is exclusive: a field that starts on it is still to come.
        let starts = boundary == cut.edge;
        let target = if starts {
            let next = self.video.clk_in_next_field();
            boundary.checked_add(u64::from(next) * self.timebase().video_crystal())?
        } else {
            boundary
        };
        let target = Time::cdi(target);
        self.timebase().is_live(target).then(|| FieldTarget {
            target,
            start: cut.edge,
            index: self.wires.at.field + u64::from(starts),
            aligned: starts || cut.edge == 0,
            start_cut: match self.video.line() {
                Line::Active(row) if !starts => Some(FieldCut {
                    raster: small(row),
                    offset: cut.edge - self.line_start(),
                    line_ticks: self.line_ticks(),
                }),
                _ => None,
            },
        })
    }

    /// The field that `writer` took since [`Self::field_target`]. `None` if
    /// the board does not stand at the target.
    ///
    /// A program that changes the format inside the field moves its end. The
    /// interval is then not a whole field, and the result says so.
    #[must_use]
    pub fn finish_field<'a>(
        &self,
        cut: Time,
        field: FieldTarget,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>> {
        if cut != field.target {
            return None;
        }
        let raster = self.video.raster();
        let ended = self.next_field() == cut.edge && self.wires.at.field == field.index;
        let mut captured = writer.finish(FieldInfo {
            index: field.index,
            complete: field.aligned && ended,
            aperture: Aperture::FullRaster,
            standard: match self.config.standard {
                CdiStandard::Hz50 => VideoStandard::Pal,
                CdiStandard::Hz60 => VideoStandard::Ntsc,
            },
            start: field.start,
            end: field.target.edge,
            // The odd field of the chip has the upper row of each pair: its
            // picture starts half a line earlier (`top-mcd212`, `beam`).
            parity: match (raster.sm, self.odd_field()) {
                (false, _) => Parity::Progressive,
                (true, true) => Parity::Even,
                (true, false) => Parity::Odd,
            },
            aligned: field.aligned,
            start_cut: field.start_cut,
        });
        captured.source = SOURCE;
        captured.info.complete &= captured.lines.len() == raster.active_lines() as usize
            && captured
                .lines
                .iter()
                .zip(0..)
                .all(|(line, row)| line.raster == row && line.span_count == 1);
        Some(captured)
    }
}
