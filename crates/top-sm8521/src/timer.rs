// SPDX-License-Identifier: MPL-2.0
//! The two 8-bit timers and the clock timer (crate header, quirks 5, 6).
//!
//! `single-source (MAME)` \[4]. The reference reports that its timer 1
//! rate cannot satisfy both sample playback and a one-second countdown,
//! so the prescaler table is suspect (U-4421).

use top_state::Pod;

/// Timer control bit 7: the timer runs.
pub const TIMER_RUN: u8 = 0x80;
/// Clock timer bit 7: the timer runs.
pub const CLOCK_RUN: u8 = 0x80;
/// Clock timer bit 6: count minutes instead of seconds.
pub const CLOCK_MINUTES: u8 = 0x40;
/// Clock timer bits 5..0: the count.
pub const CLOCK_COUNT: u8 = 0x3f;
/// Sub-oscillator periods in one second.
const SECOND: u32 = 32_768;

/// System-clock cycles of one count for a control register value.
#[must_use]
pub const fn prescale(control: u8) -> u32 {
    match control & 7 {
        0 => 1,
        code => 256 << code,
    }
}

/// One of the two 8-bit timers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Pod)]
pub struct Timer {
    /// The control register.
    #[id(1)]
    pub control: u8,
    /// The limit: the value last written to the data register.
    #[id(2)]
    pub limit: u8,
    /// The count: what the data register reads.
    #[id(3)]
    pub count: u8,
    /// Cycles since the last count.
    #[id(4)]
    pub phase: u32,
}

impl Timer {
    /// Write the control register. This restarts the count.
    pub fn write_control(&mut self, value: u8) {
        self.control = value;
        self.phase = 0;
        self.count = 0;
    }

    /// Write the data register: the new limit. This restarts the count.
    pub fn write_limit(&mut self, value: u8) {
        self.limit = value;
        self.count = 0;
    }

    /// Counts until the limit from zero. A limit of zero matches on
    /// every count, as a limit of one does.
    const fn period(self) -> u32 {
        if self.limit == 0 {
            1
        } else {
            self.limit as u32
        }
    }

    /// Advance by system-clock cycles and return how often the count
    /// reached the limit.
    pub fn advance(&mut self, cycles: u32) -> u32 {
        if self.control & TIMER_RUN == 0 {
            return 0;
        }
        let prescale = prescale(self.control);
        let elapsed = self.phase + cycles;
        self.phase = elapsed % prescale;
        let total = u32::from(self.count) + elapsed / prescale;
        let [count, ..] = (total % self.period()).to_le_bytes();
        self.count = count;
        total / self.period()
    }

    /// System-clock cycles until the count next reaches the limit, or
    /// `None` when the timer is stopped.
    #[must_use]
    pub const fn until_match(self) -> Option<u32> {
        if self.control & TIMER_RUN == 0 {
            return None;
        }
        Some((self.period() - self.count as u32) * prescale(self.control) - self.phase)
    }
}

/// The clock timer: seconds or minutes from the sub oscillator.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Pod)]
pub struct ClockTimer {
    /// The register: run, unit and a six-bit count.
    #[id(1)]
    pub register: u8,
    /// Sub-oscillator periods since the last count.
    #[id(2)]
    pub phase: u32,
}

impl ClockTimer {
    /// Write the register. A stopped timer keeps a zero count.
    pub fn write(&mut self, value: u8) {
        self.register = if value & CLOCK_RUN == 0 {
            value & !CLOCK_COUNT
        } else {
            value
        };
        self.phase = 0;
    }

    /// Sub-oscillator periods in one count.
    const fn unit(self) -> u32 {
        if self.register & CLOCK_MINUTES == 0 {
            SECOND
        } else {
            60 * SECOND
        }
    }

    /// Sub-oscillator periods until the next count, or `None` when the
    /// timer is stopped.
    #[must_use]
    pub const fn until_count(self) -> Option<u32> {
        if self.register & CLOCK_RUN == 0 {
            return None;
        }
        Some(self.unit() - self.phase)
    }

    /// Advance by sub-oscillator periods and return the number of
    /// counts, each of which is an interrupt request.
    pub fn advance(&mut self, periods: u32) -> u32 {
        if self.register & CLOCK_RUN == 0 {
            return 0;
        }
        let unit = self.unit();
        let elapsed = self.phase + periods;
        self.phase = elapsed % unit;
        let counts = elapsed / unit;
        let [low, ..] = counts.to_le_bytes();
        let count = self.register.wrapping_add(low) & CLOCK_COUNT;
        self.register = (self.register & !CLOCK_COUNT) | count;
        counts
    }
}
