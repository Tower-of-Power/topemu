// SPDX-License-Identifier: MPL-2.0
//! Raster counters, input sync edges, swap triggers and video timing (quirks 18–21).

use crate::{
    HuC6273,
    contract::{Drawing, SwapTrigger},
    regs::{FSY, HBL, HSY, RHIT, VBL, VSY},
};

const ASWP: u16 = 1 << 8;
const VOD: u16 = 1 << 12;

impl<B: Drawing> HuC6273<B> {
    /// Drive the active-low external sync inputs. Pass true for a low pin.
    /// Hold the last level between transitions.
    pub fn set_sync(&mut self, hsync_low: bool, vsync_low: bool) {
        let t = &mut self.front.timing;
        let h_edge = hsync_low && !t.hsync;
        let v_edge = vsync_low && !t.vsync;
        t.hsync = hsync_low;
        t.vsync = vsync_low;
        if h_edge {
            t.dot = 0;
            t.h_latched = self.front.regs.hblank;
            if !v_edge {
                t.raster = (t.raster + 1) & 511;
                if t.raster == self.front.regs.raster_compare {
                    t.rhit_delay = 3;
                }
            }
        }
        if v_edge {
            t.raster = 0;
            t.v_latched = self.front.regs.vblank;
            self.raise(VSY);
            self.try_swap(SwapTrigger::Vsync);
        }
        if h_edge {
            self.raise(HSY);
        }
        if h_edge || v_edge {
            self.update_vblank();
        }
    }

    fn update_vblank(&mut self) {
        let t = &mut self.front.timing;
        let start = t.v_latched >> 7;
        let end = t.v_latched & 127;
        if t.raster == start && !t.vblank {
            t.vblank = true;
            self.raise(VBL);
            self.frame_blank();
        } else if t.raster == end {
            t.vblank = false;
        }
    }

    fn frame_blank(&mut self) {
        let display = self.drawing.active_display().0;
        let programmed = (display & 63) as u8;
        let period = if programmed == 0 { 64 } else { programmed };
        let t = &mut self.front.timing;
        t.frame_blank_count += 1;
        if t.frame_blank_count >= period {
            t.frame_blank_count = 0;
            self.raise(FSY);
            if display & ASWP != 0 {
                self.try_swap(SwapTrigger::FrameSync);
            }
        }
    }

    /// Clock one video dot and return its 12-bit value for the `HuC6261`.
    /// Pass the pixel-clock index since falling Hsync. Call for blank dots too,
    /// even when the board currently selects the lower `HuC6270`.
    pub fn scan_out(&mut self, dot: u16) -> u16 {
        let t = &mut self.front.timing;
        let start = t.h_latched & 127;
        let end = t.h_latched >> 7;
        let hblank_start = t.dot <= end && dot >= end && !t.hblank;
        if hblank_start {
            t.hblank = true;
        } else if (start..end).contains(&dot) {
            t.hblank = false;
        }
        t.dot = dot;
        if hblank_start {
            self.raise(HBL);
            self.try_swap(SwapTrigger::Hblank);
        }
        let t = &self.front.timing;
        let delay = if t.wide { 7 } else { 6 };
        if t.vblank || !(start + delay..end + delay).contains(&dot) {
            return 0;
        }
        let line = t.raster.saturating_sub(t.v_latched & 127);
        let sample = self.drawing.scan_out(line, dot - start - delay);
        if self.drawing.active_display().0 & VOD != 0 {
            0
        } else {
            sample
        }
    }
}
