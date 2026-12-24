// SPDX-License-Identifier: MPL-2.0
//! The picture on the shared frame sink (ADR-0047 §6).
//!
//! A span is one stretch of constant level. It is delivered whole by the run
//! that contains its first tick, so a stop inside it cuts nothing. Only the
//! end of the line and a field edge end one early. A field ends at a vertical
//! edge, so no span of a field reaches past its target.

use top_bus::av::{
    Aperture, Field, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity, PixelCode, SourceId,
    Span, VideoStandard,
};
use top_core::System;
use top_odyssey::{
    timing::SyncTiming,
    video::{Level, MAX_EDGES},
};
use top_time::Time;

use crate::{Machine, Odyssey, run::valid_cut};

const SOURCE: SourceId = SourceId::OdysseySummer;

/// Most rows of a field: the free profile can cut one more line than it holds.
pub const MAX_ROWS: usize = 264;

/// Most spans of a field. Each row has one span per level change, and a
/// powered line has one more when a field edge splits it.
pub const MAX_SPANS: usize = MAX_ROWS * (MAX_EDGES + 1);

/// Light of a level: none during sync, 1 for the background grey and 2 for a
/// spot. These are codes, not brightness (ADR-0047 §6.2).
const fn code(level: Level) -> PixelCode {
    PixelCode::light(
        SOURCE,
        match level {
            Level::Sync => None,
            Level::Background => Some(1),
            Level::Spot => Some(2),
        },
    )
}

/// Row of the line that contains `tick`, in the field that contains it.
fn row(tick: u64, timing: &SyncTiming) -> u16 {
    let field = tick - tick % timing.field_ticks;
    let row = tick / timing.line_ticks - field / timing.line_ticks;
    u16::try_from(row).expect("a field has at most 264 rows")
}

/// The part of a run that is delivered.
#[derive(Clone, Copy)]
pub(crate) struct Interval {
    pub from: u64,
    /// Exclusive.
    pub target: u64,
}

/// Deliver the spans of the last line evaluated that start in `interval`.
pub(crate) fn deliver(machine: &Machine, interval: Interval, sink: &mut impl FrameSink) {
    let timing = &machine.board.timing;
    let Some(origin) = machine.board.beam.line_start.checked_sub(timing.line_ticks) else {
        return;
    };
    let end = origin + timing.line_ticks;
    if end <= interval.from || !sink.wants_pixels() {
        return;
    }
    // A field edge on the line start splits nothing.
    let edge = origin - origin % timing.field_ticks + timing.field_ticks;
    let mut put = |start: u64, stop: u64, code: PixelCode| {
        if start < stop && (interval.from..interval.target).contains(&start) {
            let span = Span {
                raster: row(start, timing),
                start,
                period: stop - start,
            };
            sink.raster_span(origin, span, &[code]);
        }
    };
    let mut span = |start: u64, stop: u64, code: PixelCode| {
        let middle = edge.clamp(start, stop);
        put(start, middle, code);
        put(middle, stop, code);
    };
    let edges = machine.video.edges();
    if edges.is_empty() {
        // No power, no signal.
        span(origin, end, PixelCode::light(SOURCE, None));
    }
    let stops = edges.iter().skip(1).map(|edge| origin + edge.offset);
    for (edge, stop) in edges.iter().zip(stops.chain([end])) {
        span(origin + edge.offset, stop, code(edge.level));
    }
}

/// The interval from a cut to the next vertical edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldTarget {
    /// Exclusive cut at which the field is complete.
    pub target: Time,
    start: Time,
}

pub(crate) fn field_target(system: &System<Odyssey>) -> Option<FieldTarget> {
    let start = system.cut();
    let ticks = system.machine().board.timing.field_ticks;
    let target = Time::md((start.edge / ticks).checked_add(1)?.checked_mul(ticks)?);
    valid_cut(target).then_some(FieldTarget { target, start })
}

pub(crate) fn finish_field<'a>(
    system: &System<Odyssey>,
    field: FieldTarget,
    writer: FieldWriter<'a>,
) -> Option<Field<'a>> {
    if system.cut() != field.target {
        return None;
    }
    let timing = &system.machine().board.timing;
    let (start, end) = (field.start.edge, field.target.edge);
    let aligned = start % timing.field_ticks == 0;
    let offset = start % timing.line_ticks;
    let info = FieldInfo {
        index: start / timing.field_ticks,
        complete: aligned,
        aperture: Aperture::FullRaster,
        standard: VideoStandard::Ntsc,
        start,
        end,
        parity: Parity::Progressive,
        aligned,
        start_cut: (!aligned || offset != 0).then(|| FieldCut {
            raster: row(start, timing),
            offset,
            line_ticks: timing.line_ticks,
        }),
    };
    let mut captured = writer.finish(info);
    captured.source = SOURCE;
    captured.info.complete &= whole(&captured, timing);
    Some(captured)
}

/// Whether the rows cover the field from its start to its end without a gap.
fn whole(field: &Field<'_>, timing: &SyncTiming) -> bool {
    let info = &field.info;
    let mut at = info.start;
    for (line, raster) in field.lines.iter().zip(0..) {
        let first = line.first_span as usize;
        let Some(spans) = field.spans.get(first..first + line.span_count as usize) else {
            return false;
        };
        if line.raster != raster || line.origin != at - at % timing.line_ticks {
            return false;
        }
        for span in spans {
            if line.origin + span.start != at {
                return false;
            }
            at += span.period * u64::from(span.count);
        }
    }
    at == info.end
}
