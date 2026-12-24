// SPDX-License-Identifier: MPL-2.0
//! The picture as fields, and the sound in batches (ADR-0055 section 6).
//!
//! # Rules
//!
//! 1. **Line.** A line has the number and the tick at which it starts on the
//!    television, [`Crtc::raster`](top_marty::video::crtc::Crtc::raster). Only
//!    the clocks between the edges of the layers are given. The rest of the
//!    raster is blank.
//! 2. **Dot.** A dot is one clock of the controller, also where a layer is
//!    zoomed. Most dot clocks do not divide the grid. A dot takes the whole
//!    ticks of its clock, so the last dots of a line stand up to two dots too
//!    far left. `choice`.
//! 3. **End.** A line that starts inside the field is given whole. Line 262 has
//!    only half of its time in the field; the last line of a 480-line picture
//!    stands there. `choice`, U-4704.
//! 4. **Parity.** The field that starts with a whole television line has the
//!    upper row of each pair. Both fields are `Progressive` if they show the same
//!    rows, though the console always makes 525 half lines. If software changes
//!    this inside a field, one line of an interlaced picture is enough for a
//!    parity; a change below the last line does not count. `choice`.
//! 5. **Sound.** Frame n covers the time from n to n + 1 sample periods, at
//!    48 kHz from power-on.

use top_bus::av::{
    Aperture, Field, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity, PcmBatch, PixelCode,
    SourceId, Span, VideoStandard,
};
use top_marty::clock::{FIELD, LINE};
use top_marty::mixer::{OUTPUT_HZ, PAIR};
use top_marty::video::crtc::{FIELD_DOTS, FIELD_LINES, Raster};
use top_marty::video::output::Colour;
use top_time::{MartyTimebase, Time};

use crate::board::Sink;
use crate::machine::Machine;

const SOURCE: SourceId = SourceId::MartyVideo;

/// Most rows of a field, for the space of a [`FieldWriter`].
pub const FIELD_ROWS: usize = FIELD_LINES;
/// Most pixel codes of a field.
pub const FIELD_CODES: usize = FIELD_DOTS;

/// Codes or samples that go out together.
const BATCH: usize = 512;

/// Turns what a run makes into spans and batches for the host.
pub(crate) struct Output<'a, S: FrameSink> {
    frame: &'a mut S,
    /// Pairs that wait, and the number of the next one.
    pairs: [[i16; 2]; BATCH],
    waiting: usize,
    next: u64,
}

impl<'a, S: FrameSink> Output<'a, S> {
    pub(crate) const fn new(frame: &'a mut S) -> Self {
        Self {
            frame,
            pairs: [[0; 2]; BATCH],
            waiting: 0,
            next: 0,
        }
    }

    /// Hand out the pairs that wait. The run calls it at its end.
    pub(crate) fn flush(&mut self) {
        let frames = &self.pairs[..self.waiting];
        if !frames.is_empty() {
            self.frame.pcm(PcmBatch {
                first: self.next - frames.len() as u64,
                rate: OUTPUT_HZ as u32,
                frames,
            });
            self.waiting = 0;
        }
    }
}

impl<S: FrameSink> Sink for Output<'_, S> {
    fn wants_picture(&self) -> bool {
        self.frame.wants_pixels()
    }

    fn strip(&mut self, raster: Raster, clock: u32, colours: &[Colour]) {
        let mut start = raster.start + u64::from(clock) * raster.dot;
        let mut codes = [PixelCode(0); BATCH];
        for colours in colours.chunks(BATCH) {
            let codes = &mut codes[..colours.len()];
            for (code, colour) in codes.iter_mut().zip(colours) {
                let [_, red, green, blue] = colour.to_be_bytes();
                *code = PixelCode::rgb888(SOURCE, Some([red, green, blue]));
            }
            let span = Span {
                raster: raster.line,
                start,
                period: raster.dot,
            };
            self.frame.raster_span(raster.start, span, codes);
            start += codes.len() as u64 * raster.dot;
        }
    }

    fn field(&mut self, _: u64) {}

    fn sound(&mut self, time: u64, pair: [i16; 2]) {
        self.pairs[self.waiting] = pair;
        self.waiting += 1;
        // `time` is the end of the pair.
        self.next = time / PAIR;
        if self.waiting == BATCH {
            self.flush();
        }
    }
}

/// The interval from a cut to the end of its field. No program moves that end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldTarget {
    /// Exclusive cut at which the field is complete.
    pub target: Time,
    start: u64,
}

impl FieldTarget {
    /// None at the end of emulated time.
    pub(crate) fn from(cut: Time) -> Option<Self> {
        let left = FIELD - cut.edge % FIELD;
        Some(Self {
            target: MartyTimebase.checked_deadline(cut, left)?,
            start: cut.edge,
        })
    }

    /// Whether the interval is a whole field.
    const fn aligned(self) -> bool {
        self.start % FIELD == 0
    }
}

/// The field that `writer` took since [`FieldTarget::from`]. None if the machine
/// does not stand at the target.
pub(crate) fn finish_field<'a>(
    machine: &Machine,
    cut: Time,
    field: FieldTarget,
    writer: FieldWriter<'a>,
) -> Option<Field<'a>> {
    if cut != field.target {
        return None;
    }
    let index = field.start / FIELD;
    let since = field.start % FIELD;
    let mut captured = writer.finish(FieldInfo {
        index,
        complete: field.aligned(),
        aperture: Aperture::FullRaster,
        standard: VideoStandard::Ntsc,
        start: field.start,
        end: cut.edge,
        parity: match (machine.interlaced(), index % 2) {
            (false, _) => Parity::Progressive,
            (true, 0) => Parity::Even,
            (true, _) => Parity::Odd,
        },
        aligned: field.aligned(),
        start_cut: (!field.aligned()).then_some(FieldCut {
            raster: (since / LINE) as u16,
            offset: since % LINE,
            line_ticks: LINE,
        }),
    });
    captured.source = SOURCE;
    Some(captured)
}

#[cfg(test)]
mod tests;
