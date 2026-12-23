// SPDX-License-Identifier: MPL-2.0
//! Raster edges and the staged BG/OBJ/palette pipeline.

use top_time::gba::MasterCycle;

use crate::{
    AgbPpu, AgbPpuState, HEIGHT,
    compose::Compositor,
    ports::{AgbPixelSink, CaptureControl, PpuSignals},
    text::TextBg,
};

pub(super) const LINE_CYCLES: u16 = 1232;
pub(super) const LINES: u8 = 228;
pub(super) const RESET_CYCLE: u16 = LINE_CYCLES - 226;
const HBLANK: u16 = 1007;

/// The next cycle after `cycle` at which [`AgbPpu::raster_edge`] acts.
pub(super) const fn next_raster_edge(cycle: u16) -> u16 {
    match cycle {
        0 => 1,
        1..=2 => 3,
        3..=39 => 40,
        40..HBLANK => HBLANK,
        _ => LINE_CYCLES,
    }
}

impl AgbPpu {
    /// Last settled line and offset, in oscillator cycles.
    #[must_use]
    pub const fn raster(&self) -> (u8, u16) {
        (self.state.base.line, self.state.base.cycle)
    }

    /// The current oscillator cycle is the start of HBlank on this line.
    #[must_use]
    pub const fn at_hblank_start(&self) -> bool {
        self.state.base.cycle == HBLANK
    }

    /// Last settled oscillator edge, also used to timestamp a debug effect
    /// applied between oscillator cycles.
    #[must_use]
    pub const fn settled_cycle(&self) -> MasterCycle {
        MasterCycle(self.state.base.at)
    }

    /// Restart the raster and registers at this oscillator edge, retaining
    /// video memories as on the board reset path.
    pub fn reset_raster(&mut self, at: MasterCycle) {
        self.state = AgbPpuState::default();
        self.state.base.at = at.0;
        self.state.reset_at = at.0;
    }

    /// The next cycle at which the board must settle the device.
    #[must_use]
    pub const fn next_deadline(&self) -> Option<MasterCycle> {
        MasterCycle(self.state.base.at).checked_add(1)
    }

    /// The next cycle at which [`Self::advance_edge`] can report a signal or
    /// the raster enters a new line. Until then a board may settle the device
    /// late, but before the next port, register or state access.
    #[must_use]
    pub const fn next_strobe(&self) -> MasterCycle {
        let base = &self.state.base;
        let cycle = base.cycle;
        let next = if base.pending_irq != 0 {
            cycle + 1
        } else if cycle < 1 && base.regs[2] & 0x20 != 0 {
            1
        } else if cycle < 3 && self.state.capture_armed {
            3
        } else if cycle < HBLANK {
            HBLANK
        } else {
            LINE_CYCLES
        };
        MasterCycle(base.at.saturating_add((next - cycle) as u64))
    }

    /// Predict the next line-160 entry in oscillator time without advancing.
    #[must_use]
    pub fn next_field_edge(&self) -> MasterCycle {
        let line = u16::from(self.state.base.line);
        let lines = if self.state.base.line < HEIGHT {
            u16::from(HEIGHT) - line
        } else {
            u16::from(HEIGHT) + u16::from(LINES) - line
        };
        let cycles = u64::from(lines) * u64::from(LINE_CYCLES) - u64::from(self.state.base.cycle);
        MasterCycle(self.state.base.at.saturating_add(cycles))
    }

    /// Settle samples through `at` inclusively. A board consumes strobes
    /// at their exact edges by calling at each deadline. Catch-up combines
    /// any elapsed strobes and still sends each pixel at its original edge.
    pub fn advance_edge(&mut self, at: MasterCycle, out: &mut impl AgbPixelSink) -> PpuSignals {
        let mut signals = PpuSignals::default();
        while self.state.base.at < at.0 {
            self.run_span(at, out);
            self.state.base.at += 1;
            self.state.base.busy = 0;
            signals.irq_bits |= self.state.base.pending_irq;
            self.state.base.pending_irq = 0;

            self.state.base.cycle += 1;
            if self.state.base.cycle == LINE_CYCLES {
                self.end_affine_line();
                self.end_mosaic_line();
                self.state.base.cycle = 0;
                self.state.base.line = (self.state.base.line + 1) % LINES;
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
                self.state.base.regs[2] &= !2;
                self.begin_window_line(line);
                if line < HEIGHT {
                    self.state.base.text.fill(TextBg::default());
                    self.begin_affine_line();
                }
                if line == 162 && self.state.capture_armed {
                    self.state.capture_armed = false;
                    signals.capture_control = Some(CaptureControl::EndField);
                } else if line == 163 {
                    signals.capture_control = Some(CaptureControl::SampleArm);
                }
                if line == HEIGHT {
                    self.state.base.regs[2] |= 1;
                    self.state.base.pending_irq |= (self.state.base.regs[2] >> 3) & 1;
                    signals.vblank = true;
                } else if line == LINES - 1 {
                    self.state.base.regs[2] &= !1;
                }
            }
            1 => self.compare_line(),
            3 => signals.capture_line |= (2..=161).contains(&line) && self.state.capture_armed,
            40 => {
                if !(HEIGHT..LINES - 3).contains(&line) {
                    self.state.base.display_samples.rotate_left(1);
                    self.state.base.display_samples[2] = self.state.base.regs[0];
                }
                if line < HEIGHT {
                    core::mem::swap(
                        &mut self.state.base.obj_display,
                        &mut self.state.base.obj_next,
                    );
                }
                if line < HEIGHT - 1 || line == LINES - 1 {
                    self.begin_objects(if line == LINES - 1 { 0 } else { line + 1 });
                }
            }
            HBLANK => {
                self.state.base.regs[2] |= 2;
                self.state.base.pending_irq |= (self.state.base.regs[2] >> 3) & 2;
                signals.hblank |= line < HEIGHT;
            }
            _ => {}
        }
    }

    pub(super) fn compare_line(&mut self) {
        let status = &mut self.state.base.regs[2];
        let matched = *status >> 8 == u16::from(self.state.base.line);
        if matched && *status & 0x24 == 0x20 {
            self.state.base.pending_irq |= 4;
        }
        *status = (*status & !4) | (u16::from(matched) << 2);
    }

    pub(super) const fn enabled(&self, bit: u16) -> bool {
        self.state.base.regs[0] & self.state.base.display_samples[0] & bit != 0
    }

    pub(super) const fn forced_blank(&self) -> bool {
        (self.state.base.regs[0] | self.state.base.display_samples[0]) & 0x80 != 0
    }

    fn pipeline_edge(&mut self, out: &mut impl AgbPixelSink) {
        let (line, cycle) = self.raster();
        self.window_slot(cycle);
        if line < HEIGHT && !self.forced_blank() {
            self.text_slot(cycle);
            self.affine_slot(cycle);
        }
        // The OBJ/OAM and palette labels describe intervals. Their samples
        // settle at the end of the interval, after the BG slot at this edge.
        if cycle & 1 != 0 && self.state.base.regs[0] & 0x1000 != 0 {
            let sample = cycle - 1;
            if sample >= 40 && (line < HEIGHT - 1 || line == LINES - 1) {
                self.object_slot(sample - 40);
            } else if sample < 40 && line < HEIGHT {
                self.object_slot(LINE_CYCLES - 40 + sample);
            }
        }
        if line < HEIGHT && cycle & 1 != 0 && (47..=1005).contains(&cycle) {
            let at = MasterCycle(self.state.base.at);
            self.composition_slot(cycle, at, &Compositor::new(self), out);
        }
    }

    /// Latch the pre-bus DMA3 enable and start-timing bits when
    /// `advance_edge` reports `CaptureControl::SampleArm`.
    pub fn latch_capture(&mut self, at: MasterCycle, special_dma3_enabled: bool) {
        debug_assert_eq!(at.0, self.state.base.at);
        debug_assert_eq!(self.raster(), (163, 0));
        self.state.capture_armed = special_dma3_enabled;
    }
}
