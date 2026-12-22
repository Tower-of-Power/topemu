// SPDX-License-Identifier: MPL-2.0
//! Native, paired GTIA colour clocks (ADR-0036 §4).

use top_antic::Beam;
use top_bus::av::{Field, FieldWriter, FrameSink, PixelCode, SourceId};
use top_gtia::{ColourClock, Resolved};
use top_state::Pod;

use super::{A5200, COLOUR_TICKS, LINE_TICKS, run::A5200Field};
use crate::{
    System,
    atari8_bus::{LINE_CLOCKS, Output},
};

// T + 45/2 < stop on the integer board grid first holds at T + 23.
const BOTH_HALVES: u64 = COLOUR_TICKS.div_ceil(2);

#[derive(Clone, Copy, Debug, Default, Pod)]
struct Clock {
    #[id(1)]
    at: u64,
    #[id(2)]
    origin: u64,
    #[id(3)]
    raster: u16,
    #[id(4)]
    code: u32,
}

#[derive(Clone, Copy, Pod)]
pub(super) struct GtiaVideoState {
    // A zero code means GTIA still owns the unresolved colour context.
    #[id(1)]
    pending: Option<Clock>,
}

const SOURCE: SourceId = SourceId::A5200Gtia;
const SYNC: u32 = 1 << 19;

pub(super) fn pack(c: ColourClock) -> u32 {
    SOURCE.pixel_tag()
        | if c.blank {
            PixelCode::SOURCE_BLANK | (u32::from(c.vsync) * SYNC)
        } else {
            u32::from(c.luma[0]) | u32::from(c.luma[1]) << 4 | u32::from(c.hue) << 8
        }
}

impl GtiaVideoState {
    pub(super) const POWER_ON: Self = Self { pending: None };

    pub(super) fn clock(
        &mut self,
        at: u64,
        beam: Beam,
        x: u8,
        resolved: Resolved,
        mut emit: impl FnMut(u16, u64, u64, PixelCode),
    ) {
        if let Some(pending) = self.take_pending(resolved.held) {
            emit(
                pending.raster,
                pending.origin,
                pending.at,
                PixelCode(pending.code),
            );
        }
        self.pending = Some(Clock {
            at,
            origin: at - u64::from(x) * COLOUR_TICKS,
            raster: beam.line,
            code: resolved.current.map_or(0, pack),
        });
    }

    fn take_pending(&mut self, held: Option<ColourClock>) -> Option<Clock> {
        let mut pending = self.pending.take()?;
        if let Some(held) = held {
            debug_assert_eq!(
                pending.at - pending.origin,
                u64::from(held.x) * COLOUR_TICKS
            );
            pending.code = pack(held);
        }
        debug_assert_ne!(pending.code, 0);
        Some(pending)
    }

    pub(super) fn clocks(
        &mut self,
        origin: u64,
        raster: u16,
        at: u64,
        words: &[PixelCode],
        held: Option<ColourClock>,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
    ) {
        if let Some(pending) = self.take_pending(held) {
            output.pixel(
                pending.raster,
                pending.origin,
                pending.at,
                PixelCode(pending.code),
            );
        }
        // The last clock still waits for the cut to include both halves.
        if let Some((last, ready)) = words.split_last() {
            output.pixels(raster, origin, at, ready);
            self.pending = Some(Clock {
                at: at + ready.len() as u64 * COLOUR_TICKS,
                origin,
                raster,
                code: last.0,
            });
        }
    }

    pub(super) fn finish(&mut self, cut: u64, mut emit: impl FnMut(u16, u64, u64, PixelCode)) {
        if let Some(p) = self.pending
            && p.code != 0
            && p.at + BOTH_HALVES <= cut
        {
            emit(p.raster, p.origin, p.at, PixelCode(p.code));
            self.pending = None;
        }
    }

    pub(super) fn valid_at(&self, cut: u64, beam: Beam, x: u8, held: Option<u8>) -> bool {
        if cut == 0 {
            return self.pending.is_none() && held.is_none();
        }
        let at = (cut - 1) / COLOUR_TICKS * COLOUR_TICKS;
        let Some(p) = self.pending else {
            return held.is_none() && at + BOTH_HALVES <= cut;
        };
        let code = p.code ^ SOURCE.pixel_tag();
        p.at == at
            && p.raster == beam.line
            && p.at.checked_sub(p.origin) == Some(u64::from(x) * COLOUR_TICKS)
            && if let Some(held_x) = held {
                p.code == 0 && x == held_x
            } else {
                at + BOTH_HALVES > cut
                    && code & !(0xfff | SYNC | PixelCode::SOURCE_BLANK) == 0
                    && if code & PixelCode::SOURCE_BLANK == 0 {
                        code & SYNC == 0
                    } else {
                        code == PixelCode::SOURCE_BLANK || code == (PixelCode::SOURCE_BLANK | SYNC)
                    }
            }
    }
}

impl System<A5200> {
    /// Finish a retained GTIA field. Keep the same writer (or its saved
    /// prefix) across stops. Missing clocks and overflow suppress its digest.
    #[must_use]
    pub fn a5200_finish_field<'a>(
        &self,
        field: A5200Field,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>> {
        let info = self.a5200_field_info(field)?;
        let mut captured = writer.finish(info);
        captured.source = SOURCE;
        let start_raster = info.start_cut.map_or(248, |cut| cut.raster);
        let mut origin = info.start;
        let mut raster = start_raster;
        captured.info.complete &= captured.lines.iter().all(|line| {
            let contiguous = line.origin == origin
                && line.raster == raster
                && line.span_count == 1
                && captured
                    .spans
                    .get(line.first_span as usize)
                    .is_some_and(|span| {
                        span.start == 0
                            && span.period == COLOUR_TICKS
                            && usize::from(span.count) == LINE_CLOCKS
                    });
            origin = origin.saturating_add(LINE_TICKS);
            raster = (raster + 1) % 262;
            contiguous
        }) && origin == info.end;
        Some(captured)
    }
}
