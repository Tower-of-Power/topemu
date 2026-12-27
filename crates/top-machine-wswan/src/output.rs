// SPDX-License-Identifier: MPL-2.0
//! Picture and sound output on the kernel (behaviour 14 of the crate header).

use alloc::vec::Vec;

use top_audio::RATE;
use top_bus::av::{
    Aperture, Field, FieldInfo, FieldWriter, FrameSink, Parity, PcmBatch, PixelCode, SourceId,
    Span, VideoStandard,
};
use top_core::System;
use top_state::MemBlock;
use top_time::Time;
use top_wswan::{serial::link, timing};

use crate::{Board, Wswan, machine::TICKS_PER_CLOCK};

const SOURCE: SourceId = SourceId::WswanLcd;
/// Dots of a row.
pub const ROW_DOTS: usize = timing::VISIBLE_DOTS as usize;
/// Rows of a field.
pub const ROWS: usize = timing::VISIBLE_LINES as usize;
/// Ticks of a line.
const LINE_TICKS: u64 = timing::CLOCKS_PER_LINE as u64 * TICKS_PER_CLOCK;
/// Ticks of a field when the program leaves the frame length alone.
pub const FIELD_TICKS: u64 = timing::CLOCKS_PER_FRAME as u64 * TICKS_PER_CLOCK;
/// Host sound frames of one native sample.
const COPIES: u64 = (RATE / timing::SAMPLE_HZ) as u64;
const _: () = assert!(COPIES == 2 && RATE % timing::SAMPLE_HZ == 0);

/// What the machine hands out while it runs.
pub(crate) trait Output {
    /// A bench seat can be checkpointed after any step.
    fn linked(&self) -> bool {
        false
    }

    /// An open connector still runs the UART and its local interrupts.
    fn serial(&mut self, board: &mut Board, clocks: u32) {
        board.advance_serial(clocks);
    }

    /// A connected seat hands out each step's last complete picture.
    fn picture_due(&self) -> bool {
        false
    }

    /// A field ended at clock `end`, on a frame whose line 0 started at clock
    /// `frame`. A step can end several.
    fn field(&mut self, _frame: u64, _end: u64, _picture: &MemBlock) {}

    /// Sample `index` of the 24 kHz grid that starts at power-on.
    fn sample(&mut self, _index: u64, _sample: [i16; 2]) {}
}

impl Output for () {}

/// UART clock cursor for one linked run. The whole processor step runs
/// even if the bench asks for just its first tick. Count only complete
/// clocks before the bound, then resume at that count on the next call.
pub(crate) struct Link<'a> {
    pub from: u64,
    pub limit: u64,
    pub drives: &'a mut Vec<(Time, u64)>,
}

impl Link<'_> {
    pub fn advance(&mut self, board: &mut Board, through: u64) {
        let until = through.min(self.limit);
        // Bounded by one step, including the tail of the previous run.
        let clocks = (until - self.from) as u32;
        let remaining = board.serial.send_clocks();
        if let Some(frame) = board.advance_serial(clocks) {
            let end = (self.from + u64::from(remaining)) * TICKS_PER_CLOCK;
            self.drives.push((Time::ngp(end - link::LATENCY), frame));
        }
        self.from = until;
    }
}

/// Turns the output of one run into kernel spans and batches. It is not
/// machine state: a run delivers everything before it returns.
pub(crate) struct Batches<'a, S: FrameSink> {
    sink: &'a mut S,
    pub(crate) link: Option<Link<'a>>,
    fields: u32,
    pcm: [[i16; 2]; 128],
    frames: usize,
    first: u64,
}

impl<'a, S: FrameSink> Batches<'a, S> {
    pub(crate) const fn new(sink: &'a mut S) -> Self {
        Self {
            sink,
            link: None,
            fields: 0,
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

impl<S: FrameSink> Output for Batches<'_, S> {
    fn linked(&self) -> bool {
        self.link.is_some()
    }

    fn serial(&mut self, board: &mut Board, clocks: u32) {
        if let Some(link) = &mut self.link {
            let through = board.clock() + u64::from(clocks);
            link.advance(board, through);
        } else {
            board.advance_serial(clocks);
        }
    }

    fn picture_due(&self) -> bool {
        self.linked() && self.fields != 0
    }

    fn field(&mut self, frame: u64, end: u64, picture: &MemBlock) {
        if self.fields != 0 {
            // The sink still holds the field before.
            self.sink.field_restart(end * TICKS_PER_CLOCK);
        }
        self.fields += 1;
        if !self.sink.wants_pixels() {
            return;
        }
        let mut start = frame * TICKS_PER_CLOCK;
        let mut codes = [PixelCode(0); ROW_DOTS];
        for (raster, row) in (0..).zip(picture.bytes().chunks_exact(2 * ROW_DOTS)) {
            start += LINE_TICKS;
            for (code, word) in codes.iter_mut().zip(row.chunks_exact(2)) {
                let colour = u16::from_be_bytes([word[0], word[1]]) & 0x0FFF;
                *code = PixelCode(SOURCE.pixel_tag() | u32::from(colour));
            }
            let span = Span {
                raster,
                start,
                period: TICKS_PER_CLOCK,
            };
            self.sink.raster_span(start, span, &codes);
        }
    }

    fn sample(&mut self, index: u64, sample: [i16; 2]) {
        for copy in 0..COPIES {
            if self.frames == 0 {
                self.first = index * COPIES + copy;
            }
            self.pcm[self.frames] = sample;
            self.frames += 1;
            if self.frames == self.pcm.len() {
                self.finish();
            }
        }
    }
}

/// Index of the next frame of 48 kHz sound the machine delivers.
pub(crate) fn audio_position(system: &System<Wswan>) -> u64 {
    system.machine().board.next_sample() * COPIES
}

/// The field that ends at the cut, or `None` away from the end of a field.
pub(crate) fn finish_field<'a>(
    system: &System<Wswan>,
    writer: FieldWriter<'a>,
) -> Option<Field<'a>> {
    let [start, end] = system.machine().field_ends().map(|end| end.edge);
    if system.cut().edge != end || start == end {
        return None;
    }
    let mut field = writer.finish(FieldInfo {
        // Tells the fields of the usual length apart.
        index: end / FIELD_TICKS,
        complete: true,
        aperture: Aperture::FullRaster,
        // Neither standard applies. This one is nearer in rate.
        standard: VideoStandard::Ntsc,
        start,
        end,
        parity: Parity::Progressive,
        // The machine keeps the picture, so no cut is inside a field.
        aligned: true,
        start_cut: None,
    });
    field.source = SOURCE;
    let whole = is_whole(&field);
    field.info.complete &= whole;
    Some(field)
}

/// Whether every row is there once, in order and in one piece.
fn is_whole(field: &Field<'_>) -> bool {
    field.lines.len() == ROWS
        && (0..).zip(field.lines).all(|(raster, line)| {
            line.raster == raster
                && line.span_count == 1
                && field
                    .spans
                    .get(line.first_span as usize)
                    .is_some_and(|span| {
                        (span.start, span.period, usize::from(span.count))
                            == (0, TICKS_PER_CLOCK, ROW_DOTS)
                    })
        })
}

#[cfg(test)]
#[path = "output_tests.rs"]
mod tests;
