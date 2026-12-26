// SPDX-License-Identifier: MPL-2.0
//! Slots between two raster edges, run one stage at a time.
//!
//! No port, register or raster edge falls inside a span, so the stages meet
//! only through line buffers that are filled well before they are read. The
//! caller settles the cycle after the span with the per-cycle path, which
//! leaves the busy flags of that cycle.
//!
//! **Proved.** With only one text background fetching, no other layer can
//! change the shared BG data latch between its slots. [`AgbPpu::text_span`]
//! can then consume whole packets. In bitmap modes only BG2's odd slot
//! (cycle 3 of each dot) does work in [`AgbPpu::affine_fetch`]. Mixed
//! layers retain slot order. Advancing one cycle at a time bypasses spans.

use top_time::gba::MasterCycle;

use crate::{
    AgbPpu, HEIGHT,
    affine::{is_affine, is_text},
    compose::Compositor,
    ports::AgbPixelSink,
    timing::{LINE_CYCLES, LINES, next_raster_edge},
};

impl AgbPpu {
    /// Run every cycle before both `at` and the next raster edge.
    pub(super) fn run_span(&mut self, at: MasterCycle, out: &mut impl AgbPixelSink) {
        let base = &self.state.base;
        let (line, cycle) = (base.line, base.cycle);
        let room = next_raster_edge(cycle) - cycle - 1;
        let room = u64::from(room).min(at.0 - base.at - 1);
        let Some(count) = u16::try_from(room).ok().filter(|count| *count != 0) else {
            return;
        };
        if base.pending_irq != 0 {
            return;
        }
        let (first, last) = (cycle + 1, cycle + count);
        let edge = base.at.wrapping_sub(u64::from(cycle));

        self.window_span(first, last);
        if line < HEIGHT && !self.forced_blank() {
            self.background_span(first, last);
        }
        if self.state.base.regs[0] & 0x1000 != 0 {
            // A sample labelled c settles at c + 1.
            let first = first & !1;
            if first >= 40 && (line < HEIGHT - 1 || line == LINES - 1) {
                self.object_span(first - 40, last - 40);
            } else if first < 40 && line < HEIGHT {
                self.object_span(LINE_CYCLES - 40 + first, LINE_CYCLES - 40 + last);
            }
        }
        if line < HEIGHT && first <= 1005 && last >= 47 {
            let compositor = Compositor::new(self);
            let slots = |ppu: &mut Self, out: &mut _, first: u16, last: u16| {
                for cycle in (first | 1..=last).step_by(2) {
                    let at = MasterCycle(edge.wrapping_add(u64::from(cycle)));
                    ppu.composition_slot(cycle, at, &compositor, out);
                }
            };
            // Pixel x takes the cycles from 47 + 4x to 49 + 4x.
            let start = first.saturating_sub(47).div_ceil(4);
            let end = (last.saturating_sub(45) / 4).min(240);
            if start < end {
                slots(self, out, first, 46 + 4 * start);
                self.composition_run(start, end - 1, edge, &compositor, out);
                slots(self, out, 46 + 4 * end, last);
            } else {
                slots(self, out, first, last);
            }
        }
        self.state.base.at += u64::from(count);
        self.state.base.cycle = last;
    }

    fn background_span(&mut self, first: u16, last: u16) {
        let mode = self.video_mode();
        let on = |bg: usize| self.enabled(0x100 << bg);
        let text: [bool; 4] = core::array::from_fn(|bg| is_text(mode, bg) && on(bg));
        let affine = [3, 2].map(|bg| is_affine(mode, bg) && on(bg));
        let active: [bool; 4] = core::array::from_fn(|slot| text[slot] || affine[slot / 2]);
        if active == [false; 4] {
            return;
        }
        if mode >= 3 {
            for cycle in (first | 3..=last).step_by(4) {
                self.affine_fetch(mode, 2, cycle);
            }
            return;
        }
        if affine == [false; 2]
            && let Some(bg) = text.iter().position(|&on| on)
            && !text[bg + 1..].contains(&true)
        {
            self.text_span(bg, first, last);
            return;
        }
        let mut first = first;
        if text == [false; 4] {
            // Whole dots take the short path, the ends go cycle by cycle.
            let dots = first.div_ceil(4)..(last + 1) / 4;
            if !dots.is_empty() {
                for cycle in first..4 * dots.start {
                    if affine[usize::from(cycle & 3) / 2] {
                        self.affine_fetch(mode, 3 - usize::from(cycle & 3) / 2, cycle);
                    }
                }
                self.affine_dots(affine, dots.start, dots.end - 1);
                first = 4 * dots.end;
            }
        }
        for cycle in first..=last {
            let slot = usize::from(cycle & 3);
            if !active[slot] {
                continue;
            }
            if text[slot] {
                self.text_fetch(slot, cycle);
            }
            if affine[slot / 2] {
                self.affine_fetch(mode, 3 - slot / 2, cycle);
            }
        }
    }
}
