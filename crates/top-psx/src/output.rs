// SPDX-License-Identifier: MPL-2.0
//! Picture and sound on their way out of the board ([`crate::board`], notes 13
//! and 15).

use alloc::vec::Vec;

use top_audio::CdResampler;
use top_bus::av::{FrameSink, PixelCode, SourceId, Span};
use top_psx_gpu::VideoMemory;
use top_state::Pod;
use top_time::PsxTimebase;

use crate::beam::Beam;

/// The name of the picture's source for the host.
pub const SOURCE: SourceId = SourceId::PsxGpu;
const BLANK: PixelCode = PixelCode::rgb888(SOURCE, None);

/// The sound on the 48 kHz grid (board note 15).
#[derive(Clone, Copy, Pod)]
pub struct Sound {
    #[id(1)]
    filter: CdResampler,
    /// Index of the next frame.
    #[id(2)]
    next: u64,
}

impl Sound {
    /// The silent path of a board that starts at `tick`.
    #[must_use]
    pub const fn starting_at(tick: u64, time: PsxTimebase) -> Self {
        Self {
            filter: CdResampler::SILENT,
            next: tick.div_ceil(time.host_sample()),
        }
    }

    /// Makes the frames before `tick`. Frame n belongs to tick n of the
    /// grid.
    #[inline]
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
    #[inline]
    pub(crate) fn push(&mut self, sample: [i16; 2]) {
        self.filter.push(sample);
    }

    /// Index of the next frame.
    #[must_use]
    #[inline]
    pub const fn next(&self) -> u64 {
        self.next
    }

    /// Whether every frame before `tick` is out, and no other.
    #[must_use]
    pub const fn is_valid(&self, tick: u64, time: PsxTimebase) -> bool {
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
pub struct Picture {
    /// Somebody wants the lines.
    pub wanted: bool,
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
                let line = shown.memory_line(memory, beam.row(), beam.odd_field());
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

    /// Hands out the lines finished since the last call.
    pub fn deliver(&mut self, sink: &mut impl FrameSink) {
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
