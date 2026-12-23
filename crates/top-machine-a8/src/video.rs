// SPDX-License-Identifier: MPL-2.0
//! Native GTIA words and the pending colour at an exclusive cut (ADR-0039 §6).

use top_bus::av::{FrameSink, PixelCode, SourceId};
use top_core::atari8_bus::Output;
use top_gtia::{ColourClock, Resolved};
use top_state::Pod;

use crate::machine::COLOUR_TICKS;

pub(super) const SOURCE: SourceId = SourceId::A8Gtia;
const SYNC: u32 = 1 << 19;
const BOTH_HALVES: u64 = COLOUR_TICKS.div_ceil(2);

pub(super) fn pack(colour: ColourClock) -> PixelCode {
    PixelCode(
        SOURCE.pixel_tag()
            | if colour.blank {
                PixelCode::SOURCE_BLANK | (u32::from(colour.vsync) * SYNC)
            } else {
                u32::from(colour.luma[0])
                    | u32::from(colour.luma[1]) << 4
                    | u32::from(colour.hue) << 8
            },
    )
}

#[derive(Clone, Copy, Default, Pod)]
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

impl Clock {
    fn emit(self, output: &mut Output<'_, impl FrameSink + ?Sized>) {
        output.pixel(self.raster, self.origin, self.at, PixelCode(self.code));
    }
}

#[derive(Clone, Copy, Pod)]
pub(super) struct Video {
    // Zero denotes a colour that GTIA still needs the next AN code to resolve.
    #[id(1)]
    pending: Option<Clock>,
}

impl Video {
    pub(super) const COLD: Self = Self { pending: None };

    fn resolve(
        &mut self,
        held: Option<ColourClock>,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
    ) {
        if let Some(mut pending) = self.pending.take() {
            if let Some(held) = held {
                debug_assert_eq!(
                    pending.at - pending.origin,
                    u64::from(held.x) * COLOUR_TICKS
                );
                pending.code = pack(held).0;
            }
            debug_assert_ne!(pending.code, 0);
            pending.emit(output);
        }
    }

    /// Line origin and raster of the color that GTIA may still hold.
    pub(super) fn held_line(&self) -> Option<(u64, u16)> {
        self.pending.map(|clock| (clock.origin, clock.raster))
    }

    pub(super) fn clock(
        &mut self,
        origin: u64,
        raster: u16,
        at: u64,
        resolved: Resolved,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
    ) {
        self.resolve(resolved.held, output);
        self.pending = Some(Clock {
            at,
            origin,
            raster,
            code: resolved.current.map_or(0, |c| pack(c).0),
        });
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
        self.resolve(held, output);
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

    pub(super) fn finish(&mut self, cut: u64, output: &mut Output<'_, impl FrameSink + ?Sized>) {
        if let Some(clock) = self.pending
            && clock.code != 0
            && clock.at + BOTH_HALVES <= cut
        {
            clock.emit(output);
            self.pending = None;
        }
    }

    pub(super) fn valid_at(self, cut: u64, raster: u16, x: u8, held: Option<u8>) -> bool {
        if cut == 0 {
            return self.pending.is_none() && held.is_none();
        }
        let at = (cut - 1) / COLOUR_TICKS * COLOUR_TICKS;
        let Some(clock) = self.pending else {
            return held.is_none() && at + BOTH_HALVES <= cut;
        };
        let code = clock.code ^ SOURCE.pixel_tag();
        clock.at == at
            && clock.raster == raster
            && clock.at.checked_sub(clock.origin) == Some(u64::from(x) * COLOUR_TICKS)
            && if let Some(held_x) = held {
                clock.code == 0 && x == held_x
            } else {
                at + BOTH_HALVES > cut
                    && (code <= 0xfff
                        || code == PixelCode::SOURCE_BLANK
                        || code == PixelCode::SOURCE_BLANK | SYNC)
            }
    }
}
