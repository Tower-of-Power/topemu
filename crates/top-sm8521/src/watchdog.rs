// SPDX-License-Identifier: MPL-2.0
//! The watchdog timer (crate header, quirk 17).
//!
//! `official` \[2] p. 32, except where a comment says otherwise.

use top_state::Pod;

/// Control bit 7: the timer runs. A stopped timer holds zero.
pub const WATCHDOG_RUN: u8 = 0x80;
/// Control bit 6: an overflow is an interrupt instead of a reset.
pub const WATCHDOG_INTERRUPT: u8 = 0x40;
/// Control bit 3: a write of one clears the count.
pub const WATCHDOG_CLEAR: u8 = 0x08;
/// Control bits that keep what is written. The others read as after reset.
pub const WATCHDOG_KEPT: u8 = 0xc7;
/// The control register after reset.
pub const WATCHDOG_RESET: u8 = 0x38;

/// Main-oscillator periods of the clock that feeds the watchdog's own
/// prescaler. That clock runs on when the prescaler is cleared.
const FEED: u32 = 2048;
/// The slowest count clocks: main-oscillator and sub-oscillator periods.
const MAIN_WRAP: u32 = 65_536;
const SUB_WRAP: u32 = 256;
const COUNTS: u32 = 256;

/// What one count takes.
#[derive(Clone, Copy)]
enum CountClock {
    Main(u32),
    Sub(u32),
}

/// What an overflow does.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Expiry {
    Reset,
    Interrupt,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct Watchdog {
    #[id(1)]
    control: u8,
    #[id(2)]
    count: u8,
    /// Main-oscillator periods since the prescaler was cleared.
    #[id(3)]
    main_phase: u32,
    /// Sub-oscillator periods, free running.
    #[id(4)]
    sub_phase: u32,
    /// An overflow the board has not taken yet.
    #[id(5)]
    expired: bool,
}

impl Watchdog {
    /// The state after a hardware reset.
    pub const RESET: Self = Self {
        control: 0,
        count: 0,
        main_phase: 0,
        sub_phase: 0,
        expired: false,
    };
}

impl Watchdog {
    /// WDTC as it reads.
    #[must_use]
    pub const fn control(&self) -> u8 {
        (self.control & WATCHDOG_KEPT) | WATCHDOG_RESET
    }

    /// WDT, the count.
    #[must_use]
    pub const fn count(&self) -> u8 {
        self.count
    }

    /// Main-oscillator periods since the prescaler was cleared.
    #[must_use]
    pub const fn main_phase(&self) -> u32 {
        self.main_phase
    }

    /// Free-running sub-oscillator prescaler phase.
    #[must_use]
    pub const fn sub_phase(&self) -> u32 {
        self.sub_phase
    }

    /// Whether an overflow awaits acknowledgement by the board.
    #[must_use]
    pub const fn expired(&self) -> bool {
        self.expired
    }

    /// Whether a restored state is one the hardware can be in.
    pub(crate) const fn is_valid(&self) -> bool {
        self.control & !WATCHDOG_KEPT == 0
            && self.main_phase < MAIN_WRAP
            && self.sub_phase < SUB_WRAP
    }

    /// Write WDTC.
    pub fn write_control(&mut self, value: u8) {
        self.control = value & WATCHDOG_KEPT;
        if value & WATCHDOG_CLEAR != 0 || value & WATCHDOG_RUN == 0 {
            self.count = 0;
            self.main_phase %= FEED;
        }
    }

    const fn clock(self) -> CountClock {
        let select = self.control & 3;
        if self.control & 4 == 0 {
            CountClock::Main(8192 << select)
        } else {
            CountClock::Sub(32 << select)
        }
    }

    /// Advance by main-oscillator and sub-oscillator periods.
    pub fn advance(&mut self, main: u32, sub: u32) {
        let counts = match self.clock() {
            CountClock::Main(period) => (self.main_phase % period + main) / period,
            CountClock::Sub(period) => (self.sub_phase % period + sub) / period,
        };
        self.main_phase = (self.main_phase + main) % MAIN_WRAP;
        self.sub_phase = (self.sub_phase + sub) % SUB_WRAP;
        if self.control & WATCHDOG_RUN == 0 {
            self.main_phase %= FEED;
            return;
        }
        let total = u32::from(self.count) + counts;
        [self.count, ..] = total.to_le_bytes();
        self.expired |= total >= COUNTS;
    }

    /// Take an overflow, if there was one.
    pub fn take_expiry(&mut self) -> Option<Expiry> {
        if !core::mem::take(&mut self.expired) {
            return None;
        }
        Some(if self.control & WATCHDOG_INTERRUPT == 0 {
            Expiry::Reset
        } else {
            Expiry::Interrupt
        })
    }

    /// Main-oscillator periods until the overflow, when they drive it.
    #[must_use]
    pub const fn until_main(self) -> Option<u32> {
        match self.clock() {
            CountClock::Main(period) if self.control & WATCHDOG_RUN != 0 => {
                Some((COUNTS - self.count as u32) * period - self.main_phase % period)
            }
            _ => None,
        }
    }

    /// Sub-oscillator periods until the overflow, when they drive it.
    #[must_use]
    pub const fn until_sub(self) -> Option<u32> {
        match self.clock() {
            CountClock::Sub(period) if self.control & WATCHDOG_RUN != 0 => {
                Some((COUNTS - self.count as u32) * period - self.sub_phase % period)
            }
            _ => None,
        }
    }
}
