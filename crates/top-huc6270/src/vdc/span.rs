// SPDX-License-Identifier: MPL-2.0
//! Runs of clocks between the encoder's sync edges, for a PC-FX board whose
//! CPU leaves the chip alone. The result equals one `clock_pcfx` call per clock.

use super::raster::NEVER;
use super::{CR, DCR, LENR, Pixel, RasterTick, SATB_WORDS, Vdc};

impl Vdc {
    /// First clock at which the IRQ output can rise without a register
    /// access. It may be early, and zero means that any clock can raise it.
    /// The board must also stop at each external sync edge.
    #[must_use]
    pub fn irq_quiet_until(&self) -> u64 {
        if self.irq() {
            return NEVER;
        }
        let r = &self.s.raster;
        if self.s.regs[CR] & 1 != 0 && r.layers & 0x40 != 0 {
            return 0;
        }
        let Some(mut until) = r.irq_quiet_until() else {
            return 0;
        };
        // Transfer credit grows by one divider per dot. Two dots of margin
        // cover the phase of the service quantum.
        let d = u64::from(r.divider);
        let t = &self.s.transfer;
        if t.sat_running && self.s.regs[DCR] & 1 != 0 {
            let words = SATB_WORDS as u64 - u64::from(t.sat_offset);
            let left = (words * 4 * d).saturating_sub(u64::from(t.sat_credit) + 2 * d);
            until = until.min(r.now() + left);
        }
        if t.vram_running && self.s.regs[DCR] & 2 != 0 {
            let halves = 2 * u64::from(self.s.regs[LENR]) + if t.vram_writing { 1 } else { 2 };
            let left = (halves * 2 * d).saturating_sub(u64::from(t.vram_credit) + 2 * d);
            until = until.min(r.now() + left);
        }
        until
    }

    /// Clock a PC-FX VDC through `clocks` master edges starting at `first`,
    /// none of them an external sync edge or line boundary. `next_dot` is the
    /// next dot edge and advances with each dot passed to `emit`.
    pub fn run_pcfx(
        &mut self,
        first: RasterTick,
        clocks: u16,
        next_dot: &mut u64,
        mut emit: impl FnMut(Pixel),
    ) {
        let end = first.master + u64::from(clocks);
        let d = u64::from(first.divider);
        let tick = |master: u64| RasterTick {
            master,
            h: first.h + u16::try_from(master - first.master).unwrap_or(0),
            ..first
        };
        let mut now = first.master;
        while now < end {
            let idle = !self.s.transfer.busy() && !self.s.transfer.dma();
            if idle {
                // Background slots only read VRAM. Take the ones before any
                // other event without clocking the whole chip.
                let stop = self
                    .s
                    .raster
                    .next_event_from(now)
                    .min(self.s.render.next_search_from(now))
                    .min(end);
                while let Some(at) = self.s.render.next_bg_slot(now, stop) {
                    while *next_dot < at {
                        emit(self.dot());
                        *next_dot += d;
                    }
                    self.bg_slot(tick(at));
                    now = at + 1;
                }
            }
            let event = self
                .s
                .raster
                .next_event_from(now)
                .min(self.s.render.next_event_from(now));
            // Dots with no memory service only shift pixels out.
            if idle {
                let stop = event.min(end);
                while *next_dot < stop {
                    emit(self.dot());
                    *next_dot += d;
                }
            }
            let next = event.min(*next_dot);
            if next >= end {
                break;
            }
            // Memory slots go by the position before the edge.
            if next > first.master {
                self.update_position(tick(next - 1));
            }
            let due = next == *next_dot;
            if due {
                *next_dot += d;
            }
            let edge = RasterTick {
                service: due,
                dot: due,
                ..tick(next)
            };
            if let Some(pixel) = self.clock_pcfx(edge, false) {
                emit(pixel);
            }
            now = next + 1;
        }
        if self.s.raster.now() != end - 1 {
            self.transfer_count = 0;
            self.observe_reads = false;
            self.update_position(tick(end - 1));
        }
    }
}
