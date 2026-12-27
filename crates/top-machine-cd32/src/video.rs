// SPDX-License-Identifier: MPL-2.0
//! Amiga CD32 picture output from Alice (8374) and Lisa (4203).
//!
//! # Overview
//!
//! The host lends a [`FieldWriter`] for one interval. The machine takes
//! eight samples per colour clock from the live display pipeline. All times
//! here are CD32 reference ticks. Neither the samples nor the interval
//! number belong to the saved machine. See ADR-0057 §§2, 4, 6 and
//! ADR-0063 §§4–6.
//!
//! # Register map
//!
//! ```text
//! $02A/$02C VPOSW/VHPOSW   LOF, vertical and horizontal counters
//! $100      BPLCON0        HIRES, SHRES, LACE, ECSENA
//! $106      BPLCON3        SPRES, EXTBLKEN
//! $1C0/$1C8 HTOTAL/VTOTAL  inclusive terminal counts
//! $1C4/$1C6 HBSTRT/HBSTOP  horizontal blank comparators
//! $1CC/$1CE VBSTRT/VBSTOP  vertical blank comparators
//! $1DC      BEAMCON0       VARVBEN, LOLDIS, VARBEAMEN, PAL
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. A raster begins where Alice advances V, normally at H = 2. The
//!    field cut precedes the step that returns V to zero, so the line-zero
//!    strobe and its interrupt belong to the new field. At power-on just
//!    one slot of line zero remains. The opening interval is unaligned.
//!    (Model convention from \[1] and ADR-0005 §2.1.)
//! 2. Predict once, including a pending counter write. A subsequent write
//!    can move the beam edge but cannot move the cut. The crystal always
//!    follows the board, including when software changes the totals. \[1]
//! 3. Sample LACE and the incoming field's LOF at the opening. With LACE
//!    clear either length is progressive. In interlace the long field
//!    supplies the upper rows (Even), the short one the lower rows (Odd).
//!    (Official \[2] for LACE, single source \[3] for row order.)
//! 4. A native dot spans four, two or one crystals. Subdivide only where
//!    a finer sprite, a write or a blanking edge cuts the dot. Never join
//!    neighbouring native pixels just because they have the same colour.
//!    Alice's vertical blank and Lisa's horizontal blank both gate RGB.
//!    This is a lossless representation of the model's crystal samples.
//!    (Output convention from \[1]\[3] and ADR-0063 §5.)
//!
//! # Known unknowns
//!
//! - `U-4902` covers Lisa delays, `U-4981` extreme totals and `U-4996`
//!   blanking phase and programmed sync.
//!
//! # References
//!
//! - \[1] `top-aga`, `src/counter.rs:14-51`, `src/beam.rs:43-76`,
//!   `src/interrupts.rs:16-23`, `src/lisa/pipeline.rs:9-48`.
//! - \[2] Commodore-Amiga, *Amiga Hardware Reference Manual*, third
//!   edition, chapter 3, interlaced playfields.
//! - \[3] `WinUAE` at `07491870b61a20a4b6febf977dacbc2bec25437e`,
//!   `custom.cpp:4589-4601,6715-6732,10319-10367` (field order),
//!   `drawing.cpp:7070-7126` (edges within a pixel).

use top_aga::alice::Alice;
use top_aga::counter::{Blank, Counter, Edge, LINE_CHANGE};
use top_aga::lisa::LACE;
use top_aga::lisa::chip::Dot;
use top_bus::av::{
    Aperture, Field, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity, PixelCode, SourceId,
    Span, VideoStandard,
};
use top_time::Time;

use crate::{Machine, Standard};

const SOURCE: SourceId = SourceId::AgaLisa;
const BLANK: PixelCode = PixelCode::rgb888(SOURCE, None);

/// Crystals from the closing refresh strobe at the normal raster origin
/// to Lisa's horizontal counter reset. The preceding picture continues
/// during this prefix, even though Alice has advanced the raster number.
pub const LINE_RESET_CRYSTALS: u64 = top_aga::lisa::pipeline::DELAY_LINE_RESET as u64;

/// Longest programmable field plus one line, in colour clocks. The
/// counters have 11 and 8 bits and saturate the long-period extension.
pub const FIELD_MAX: usize = (2048 + 1) * 256;
/// Maximum codes in one capture, at one sample per crystal.
pub const FIELD_CODES: usize = FIELD_MAX * 8;
/// At most two different runs in each aligned group of four crystals.
pub const FIELD_SPANS: usize = FIELD_MAX * 4;
/// Normally at most 2048 lines. A new total after prediction can reduce
/// the line length to a single clock.
pub const FIELD_ROWS: usize = FIELD_MAX;

pub(crate) fn next_cut(machine: &Machine, cut: Time) -> Option<Time> {
    let grid = machine.time();
    let first = machine.board.next;
    // At a field edge the opening step belongs to this interval. Between
    // steps even the very next step can be the exclusive end.
    let at_step = first == cut.edge;
    let limit = FIELD_MAX - usize::from(!at_step);
    let clocks = machine
        .alice
        .projected_beam()
        .take(limit)
        .enumerate()
        .skip(usize::from(at_step))
        .find(|(_, (_, edge))| edge.field)
        .map_or(limit, |(n, _)| n);
    grid.checked_deadline(Time::cd32(first), clocks as u64 * grid.colour_clock())
}

/// Age at the first captured slot. Positions 0 and 1 still belong to the
/// preceding line, whose length on NTSC can differ from this one's.
fn line_age(alice: &Alice, counter: Counter) -> u64 {
    let h = u64::from(counter.clock);
    if counter.clock >= LINE_CHANGE {
        return h - u64::from(LINE_CHANGE);
    }
    let totals = alice.totals();
    let previous = totals.last_clock(totals.alternate && !counter.long_line);
    if previous < LINE_CHANGE {
        h
    } else {
        h + u64::from(previous) + 1 - u64::from(LINE_CHANGE)
    }
}

pub(crate) struct Capture<'a> {
    writer: FieldWriter<'a>,
    info: FieldInfo,
    crystal: u64,
    origin: u64,
}

impl<'a> Capture<'a> {
    pub(crate) fn new(
        machine: &Machine,
        cut: Time,
        target: Time,
        index: u64,
        writer: FieldWriter<'a>,
    ) -> Self {
        let alice = &machine.alice;
        let (counter, edge) = alice.projected_beam().next().unwrap();
        let clock = machine.time().colour_clock();
        let first = machine.board.next;
        let reset = alice.counter == Counter::RESET && machine.lisa.counter == 0;
        let origin = if edge.vertical || reset {
            first
        } else {
            first.saturating_sub(line_age(alice, counter) * clock)
        };
        let start_cut = (origin < cut.edge).then(|| {
            let left = alice
                .projected_beam()
                .take_while(|(_, e)| !e.vertical)
                .count();
            FieldCut {
                raster: counter.line,
                offset: cut.edge - origin,
                line_ticks: first - origin + left as u64 * clock,
            }
        });
        Self {
            writer,
            info: FieldInfo {
                index,
                start: cut.edge,
                end: target.edge,
                // A step begun before a sub-slot cut already consumed its
                // eight dots. Do not invent or replay the missing suffix.
                complete: first == cut.edge,
                aligned: first == cut.edge && edge.field,
                start_cut,
                aperture: Aperture::FullRaster,
                standard: match machine.params.standard() {
                    Standard::Pal => VideoStandard::Pal,
                    Standard::Ntsc => VideoStandard::Ntsc,
                },
                parity: match (alice.bplcon0[0] & LACE != 0, counter.long_field) {
                    (false, _) => Parity::Progressive,
                    (true, true) => Parity::Even,
                    (true, false) => Parity::Odd,
                },
            },
            crystal: machine.time().crystal(),
            origin,
        }
    }

    pub(crate) fn slot(&mut self, tick: u64, edge: Edge, alice: &Alice, dots: [Dot; 8]) {
        if edge.vertical {
            if let (true, Some(cut)) = (self.origin < self.info.start, &mut self.info.start_cut) {
                cut.line_ticks = tick - self.origin;
            }
            self.origin = tick;
        }
        if edge.field && tick != self.info.start {
            self.info.aligned = false;
        }
        let vertical_blank = alice.beam.blank(&alice.counter) != Blank::Outside;
        let samples = dots.map(|dot| {
            if vertical_blank || dot.hblank(&alice.beam) {
                (BLANK, dot.plane_clocks)
            } else {
                let [_, r, g, b] = dot.rgb.to_be_bytes();
                (PixelCode::rgb888(SOURCE, Some([r, g, b])), dot.clocks)
            }
        });
        let mut at = 0;
        while at < samples.len() {
            let (code, clocks) = samples[at];
            let mut width = usize::from(clocks);
            // Width always divides eight. Halve until this is an aligned,
            // uniform piece of the native dot, down to one crystal.
            while at % width != 0 || !samples[at..at + width].iter().all(|&s| s == samples[at]) {
                width /= 2;
            }
            self.writer.raster_span(
                self.origin,
                Span {
                    raster: alice.counter.line,
                    start: tick + at as u64 * self.crystal,
                    period: width as u64 * self.crystal,
                },
                &[code],
            );
            at += width;
        }
    }

    pub(crate) fn finish(mut self, machine: &Machine) -> Field<'a> {
        self.info.aligned &= machine.alice.projected_beam().next().unwrap().1.field;
        let mut field = self.writer.finish(self.info);
        field.source = SOURCE;
        field
    }
}

#[cfg(test)]
#[path = "video_tests.rs"]
mod tests;
