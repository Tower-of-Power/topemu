// SPDX-License-Identifier: MPL-2.0
//! Raster edges and the staged BG/OBJ/palette pipeline.

use top_time::gba::MasterCycle;

use crate::{
    AgbPpu, HEIGHT, WIDTH,
    ports::{AgbPixelSink, PpuSignals},
};

pub(super) const LINE_CYCLES: u16 = 1232;
pub(super) const LINES: u8 = 228;
pub(super) const RESET_CYCLE: u16 = LINE_CYCLES - 226;
const HBLANK: u16 = 1007;

impl AgbPpu {
    /// Last settled line and offset, in oscillator cycles.
    #[must_use]
    pub const fn raster(&self) -> (u8, u16) {
        (self.state.line, self.state.cycle)
    }

    /// The next cycle at which the board must settle the device.
    #[must_use]
    pub const fn next_deadline(&self) -> Option<MasterCycle> {
        MasterCycle(self.state.at).checked_add(1)
    }

    /// Predict the next line-160 entry in oscillator time without advancing.
    #[must_use]
    pub fn next_field_edge(&self) -> MasterCycle {
        let line = u16::from(self.state.line);
        let lines = if self.state.line < HEIGHT {
            u16::from(HEIGHT) - line
        } else {
            u16::from(HEIGHT) + u16::from(LINES) - line
        };
        let cycles = u64::from(lines) * u64::from(LINE_CYCLES) - u64::from(self.state.cycle);
        MasterCycle(self.state.at.saturating_add(cycles))
    }

    /// Settle samples through `at` inclusively. A board consumes strobes
    /// at their exact edges by calling at each deadline. Catch-up combines
    /// any elapsed strobes and still sends each pixel at its original edge.
    pub fn advance_edge(&mut self, at: MasterCycle, out: &mut impl AgbPixelSink) -> PpuSignals {
        let mut signals = PpuSignals::default();
        while self.state.at < at.0 {
            self.state.at += 1;
            self.state.busy = 0;
            signals.irq_bits |= self.state.pending_irq;
            self.state.pending_irq = 0;

            self.state.cycle += 1;
            if self.state.cycle == LINE_CYCLES {
                self.state.cycle = 0;
                self.state.line = (self.state.line + 1) % LINES;
            }

            self.raster_edge(&mut signals);
            self.pipeline_edge(out);
        }
        signals
    }

    fn raster_edge(&mut self, signals: &mut PpuSignals) {
        let (line, cycle) = self.raster();
        match cycle {
            0 => {
                self.state.regs[2] &= !2;
                if line < HEIGHT {
                    self.state.text.fill(Default::default());
                }
                if line == HEIGHT {
                    self.state.regs[2] |= 1;
                    self.state.pending_irq |= (self.state.regs[2] >> 3) & 1;
                    signals.vblank = true;
                } else if line == LINES - 1 {
                    self.state.regs[2] &= !1;
                }
            }
            1 => self.compare_line(),
            40 => {
                if line < HEIGHT || line >= LINES - 3 {
                    self.state.display_samples.rotate_left(1);
                    self.state.display_samples[2] = self.state.regs[0];
                }
                if line < HEIGHT {
                    core::mem::swap(&mut self.state.obj_display, &mut self.state.obj_next);
                }
                if line < HEIGHT - 1 || line == LINES - 1 {
                    self.begin_objects(if line == LINES - 1 { 0 } else { line + 1 });
                }
            }
            HBLANK => {
                self.state.regs[2] |= 2;
                self.state.pending_irq |= (self.state.regs[2] >> 3) & 2;
                signals.hblank |= line < HEIGHT;
            }
            _ => {}
        }
    }

    pub(super) fn compare_line(&mut self) {
        let status = &mut self.state.regs[2];
        let matched = *status >> 8 == u16::from(self.state.line);
        if matched && *status & 0x24 == 0x20 {
            self.state.pending_irq |= 4;
        }
        *status = (*status & !4) | (u16::from(matched) << 2);
    }

    pub(super) const fn enabled(&self, bit: u16) -> bool {
        self.state.regs[0] & self.state.display_samples[0] & bit != 0
    }

    const fn forced_blank(&self) -> bool {
        (self.state.regs[0] | self.state.display_samples[0]) & 0x80 != 0
    }

    fn pipeline_edge(&mut self, out: &mut impl AgbPixelSink) {
        let (line, cycle) = self.raster();
        if line < HEIGHT && !self.forced_blank() && self.video_mode() == 0 {
            self.text_slot(cycle);
        }
        // The OBJ/OAM and palette labels describe intervals. Their samples
        // settle at the end of the interval, after the BG slot at this edge.
        if cycle & 1 != 0 && self.state.regs[0] & 0x1000 != 0 {
            let sample = cycle - 1;
            if sample >= 40 && (line < HEIGHT - 1 || line == LINES - 1) {
                self.object_slot(sample - 40);
            } else if sample < 40 && line < HEIGHT {
                self.object_slot(LINE_CYCLES - 40 + sample);
            }
        }
        if line < HEIGHT {
            self.composition_slot(cycle, out);
        }
    }

    fn composition_slot(&mut self, cycle: u16, out: &mut impl AgbPixelSink) {
        match cycle {
            // Top palette sample, labelled f in note 8.
            47..=1003 if cycle & 3 == 3 => {
                let x = usize::from((cycle - 47) / 4);
                self.state.top_color = if self.forced_blank() {
                    0x7fff
                } else {
                    let index = self.top_index(x);
                    self.sample_palette(index)
                };
            }
            // Effects phase (f+2). Alternate between holding the even
            // color and emitting a completed pixel pair on the odd phase.
            49..=1005 if cycle & 3 == 1 => {
                let x = (cycle - 49) / 4;
                let color = self.state.top_color & 0x7fff;
                if x & 1 == 0 {
                    self.state.even_color = color;
                } else {
                    let at = MasterCycle(self.state.at);
                    let y = u16::from(self.state.line);
                    out.pixel(at, x - 1, y, self.state.even_color);
                    out.pixel(at, x, y, color);
                }
            }
            _ => {}
        }
    }

    fn top_index(&self, x: usize) -> u16 {
        debug_assert!(x < WIDTH);
        let mut index = 0;
        let mut priority = 4;
        if self.enabled(0x1000) {
            let obj = self.state.obj_display[x];
            if obj.index != 0 {
                index = 256 + u16::from(obj.index);
                priority = obj.priority;
            }
        }
        if self.video_mode() == 0 {
            for bg in 0..4 {
                let bg_index = self.state.text[bg].pixels[x];
                let bg_priority = (self.state.regs[4 + bg] & 3).to_le_bytes()[0];
                if bg_index != 0 && bg_priority < priority && self.enabled(0x100 << bg) {
                    index = u16::from(bg_index);
                    priority = bg_priority;
                }
            }
        }
        index
    }
}
