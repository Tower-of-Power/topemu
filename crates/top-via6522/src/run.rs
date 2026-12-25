// SPDX-License-Identifier: MPL-2.0
//! The passing of time.

use crate::{
    ACR_T1_FREE_RUN, ACR_T1_PB7, ACR_T2_PULSES, IFR_SHIFT, IFR_T1, IFR_T2, PORT_A, PORT_B,
    ShiftMode, Via,
};

impl Via {
    /// Advances by one `PHI2` clock.
    pub const fn clock(&mut self) {
        let mut port = PORT_A;
        while port <= PORT_B {
            if self.lines.pulse[port] {
                self.lines.pulse[port] = false;
                self.lines.output[port] = true;
            }
            port += 1;
        }
        if self.shifter.flag > 0 {
            self.shifter.flag -= 1;
            if self.shifter.flag == 0 {
                self.flags |= IFR_SHIFT;
            }
        }
        self.clock_timer1();
        let low_passed = self.clock_timer2();
        self.clock_shifter(low_passed);
    }

    /// Advances by `clocks`, with the same result as that many calls of
    /// [`Via::clock`].
    pub fn run(&mut self, mut clocks: u32) {
        while clocks > 0 {
            let quiet = self.quiet_clocks().min(clocks);
            if quiet == 0 {
                self.clock();
                clocks -= 1;
            } else {
                // `quiet` never exceeds a counter that is running.
                let count = u16::try_from(quiet).unwrap_or(u16::MAX);
                self.timer1.counter = self.timer1.counter.wrapping_sub(count);
                if self.auxiliary & ACR_T2_PULSES == 0 {
                    self.timer2.counter = self.timer2.counter.wrapping_sub(count);
                }
                clocks -= u32::from(count);
            }
        }
    }

    /// Clocks until the first one that can change a flag or a pin, if
    /// nothing touches the chip before. It may be too early, never too late.
    #[must_use]
    pub fn clocks_to_event(&self) -> u32 {
        self.quiet_clocks() + 1
    }

    /// Following clocks that do nothing but count down.
    fn quiet_clocks(&self) -> u32 {
        let mode = self.shift_mode();
        let pulses = self.auxiliary & ACR_T2_PULSES != 0;
        let waiting = self.lines.pulse[PORT_A]
            || self.lines.pulse[PORT_B]
            || self.shifter.flag > 0
            || self.timer1.hold
            || self.timer1.reload
            || self.timer2.hold
            || (self.timer2.reload && !pulses)
            || (mode.uses_clock() && self.shifter.busy)
            || self.pb6() != self.lines.pb6;
        if waiting {
            return 0;
        }
        let timer2 = if pulses {
            u16::MAX
        } else if mode.uses_timer() {
            self.timer2.counter & 0xFF
        } else {
            self.timer2.counter
        };
        u32::from(self.timer1.counter.min(timer2))
    }

    const fn pb6(&self) -> bool {
        self.pins(PORT_B) & 0x40 != 0
    }

    /// Quirks 4 to 6.
    const fn clock_timer1(&mut self) {
        let timer = &mut self.timer1;
        if timer.hold {
            timer.hold = false;
            return;
        }
        if timer.reload {
            timer.reload = false;
            timer.counter = timer.latch;
            return;
        }
        timer.counter = timer.counter.wrapping_sub(1);
        if timer.counter != 0xFFFF {
            return;
        }
        timer.reload = true;
        let free_run = self.auxiliary & ACR_T1_FREE_RUN != 0;
        if !free_run && !timer.armed {
            return;
        }
        timer.armed = free_run;
        self.flags |= IFR_T1;
        if self.auxiliary & ACR_T1_PB7 != 0 {
            self.lines.pb7 = !self.lines.pb7;
        }
    }

    /// Quirks 4 and 7 to 9. True when the low byte passed zero.
    const fn clock_timer2(&mut self) -> bool {
        let level = self.pb6();
        let falling = self.lines.pb6 && !level;
        self.lines.pb6 = level;
        let by_byte = self.shift_mode().uses_timer();
        let pulses = self.auxiliary & ACR_T2_PULSES != 0;

        let timer = &mut self.timer2;
        let held = timer.hold;
        timer.hold = false;
        if (pulses && !falling) || (!pulses && held) {
            return false;
        }
        if timer.reload {
            timer.reload = false;
            timer.counter = (timer.counter & 0xFF00) | (timer.latch & 0x00FF);
            return false;
        }
        timer.counter = timer.counter.wrapping_sub(1);
        let end = if pulses { 0 } else { 0xFFFF };
        if timer.armed && timer.counter == end {
            timer.armed = false;
            self.flags |= IFR_T2;
        }
        let passed = timer.counter & 0xFF == 0xFF;
        timer.reload = passed && by_byte;
        passed
    }

    /// Quirks 10 and 11.
    const fn clock_shifter(&mut self, low_passed: bool) {
        let mode = self.shift_mode();
        let free_run = matches!(mode, ShiftMode::OutFreeRun);
        if !mode.drives_clock() || !(self.shifter.busy || free_run) {
            return;
        }
        if mode.uses_timer() {
            if !low_passed {
                return;
            }
        } else if self.shifter.start > 0 {
            self.shifter.start -= 1;
            if self.shifter.start > 0 {
                return;
            }
        }

        let level = !self.shifter.clock;
        self.shifter.clock = level;
        if mode.sends() {
            if !level {
                self.shift_out();
            } else if self.shifter.bits == 0 && !free_run {
                self.shifter.busy = false;
                self.flags |= IFR_SHIFT;
            }
        } else if level {
            self.shift_in();
            if self.shifter.bits == 0 {
                self.shifter.busy = false;
                self.shifter.flag = 1;
            }
        }
        // Quirk 15.
        self.first_edge(PORT_B, level);
    }
}
