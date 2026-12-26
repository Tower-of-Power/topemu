// SPDX-License-Identifier: MPL-2.0
//! The two 8-bit timers and the clock timer (crate header, quirks 5, 6).
//!
//! The rates and the clock timer are `official` \[2] pp. 31, 32. That a
//! write restarts the count of an 8-bit timer is `single-source (MAME)`
//! \[4].

use top_state::Pod;

/// Timer control bit 7: the timer runs.
pub const TIMER_RUN: u8 = 0x80;
/// Clock timer bit 7: the timer runs.
pub const CLOCK_RUN: u8 = 0x80;
/// Clock timer bit 6: count minutes instead of seconds.
pub const CLOCK_MINUTES: u8 = 0x40;
/// Sub-oscillator periods in one second.
const SECOND: u32 = 32_768;

/// Main-oscillator periods of one count for a control register value. The
/// system-clock divider has no part in it.
#[must_use]
pub const fn prescale(control: u8) -> u32 {
    match control & 7 {
        0 => 2,
        code => 512 << code,
    }
}

/// One of the two 8-bit timers.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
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
    /// Main-oscillator periods since the last count.
    #[id(4)]
    pub phase: u32,
}

impl Timer {
    /// The state after a hardware reset.
    pub const RESET: Self = Self {
        control: 0,
        limit: 0,
        count: 0,
        phase: 0,
    };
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

    /// Whether a restored state is one the hardware can be in.
    pub(crate) const fn is_valid(self) -> bool {
        (self.count as u32) < self.period() && self.phase < prescale(self.control)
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

    /// Advance by main-oscillator periods and return how often the count
    /// reached the limit.
    pub fn advance(&mut self, ticks: u32) -> u32 {
        if self.control & TIMER_RUN == 0 {
            return 0;
        }
        let prescale = prescale(self.control);
        let elapsed = self.phase + ticks;
        self.phase = elapsed % prescale;
        let total = u32::from(self.count) + elapsed / prescale;
        let [count, ..] = (total % self.period()).to_le_bytes();
        self.count = count;
        total / self.period()
    }

    /// Main-oscillator periods until the count next reaches the limit, or
    /// `None` when the timer is stopped.
    #[must_use]
    pub const fn until_match(self) -> Option<u32> {
        if self.control & TIMER_RUN == 0 {
            return None;
        }
        Some(self.match_offset(0))
    }

    /// Periods from this timer state to a match in the following advance.
    /// The first match has index zero. Only for matches in that interval.
    pub(crate) const fn match_offset(self, index: u32) -> u32 {
        let counts = (index + 1) * self.period() - self.count as u32;
        counts * prescale(self.control) - self.phase
    }
}

/// Bits of the prescaler that a stopped clock timer does not reset: seven
/// of fifteen.
const FREE_RUNNING: u32 = 128;

/// The clock timer: a seconds counter from the sub oscillator that
/// requests an interrupt each second or each minute.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct ClockTimer {
    /// Bits 7..6 of the register: run and unit.
    #[id(1)]
    control: u8,
    /// The counter, 0..59.
    #[id(2)]
    seconds: u8,
    /// Sub-oscillator periods since the last second.
    #[id(3)]
    phase: u32,
}

impl ClockTimer {
    /// The state after a hardware reset.
    pub const RESET: Self = Self {
        control: 0,
        seconds: 0,
        phase: 0,
    };
}

impl ClockTimer {
    /// Whether a restored state is one the hardware can be in.
    pub(crate) const fn is_valid(self) -> bool {
        let limit = if self.control & CLOCK_RUN == 0 {
            FREE_RUNNING
        } else {
            SECOND
        };
        self.control & !(CLOCK_RUN | CLOCK_MINUTES) == 0
            && self.seconds < 60
            && (self.control & CLOCK_RUN != 0 || self.seconds == 0)
            && self.phase < limit
    }

    /// The register as it reads: the count is in bits 5..0.
    #[must_use]
    pub const fn read(self) -> u8 {
        self.control | self.seconds
    }

    /// Sub-oscillator periods since the last second.
    #[must_use]
    pub const fn phase(self) -> u32 {
        self.phase
    }

    /// Write the register. The count is read only, and a stopped timer
    /// holds zero.
    pub fn write(&mut self, value: u8) {
        self.control = value & (CLOCK_RUN | CLOCK_MINUTES);
        if value & CLOCK_RUN == 0 {
            self.seconds = 0;
            self.phase %= FREE_RUNNING;
        }
    }

    /// Sub-oscillator periods until the next request, or `None` when the
    /// timer is stopped.
    #[must_use]
    pub const fn until_request(self) -> Option<u32> {
        if self.control & CLOCK_RUN == 0 {
            return None;
        }
        let seconds = if self.control & CLOCK_MINUTES == 0 {
            1
        } else {
            60 - self.seconds as u32
        };
        Some(seconds * SECOND - self.phase)
    }

    /// Advance by sub-oscillator periods and return the number of
    /// interrupt requests.
    pub fn advance(&mut self, periods: u32) -> u32 {
        let elapsed = self.phase + periods;
        if self.control & CLOCK_RUN == 0 {
            self.phase = elapsed % FREE_RUNNING;
            return 0;
        }
        self.phase = elapsed % SECOND;
        let passed = elapsed / SECOND;
        let total = u32::from(self.seconds) + passed;
        let [seconds, ..] = (total % 60).to_le_bytes();
        self.seconds = seconds;
        if self.control & CLOCK_MINUTES == 0 {
            passed
        } else {
            total / 60
        }
    }
}
