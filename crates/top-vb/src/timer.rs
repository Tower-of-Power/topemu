// SPDX-License-Identifier: MPL-2.0
//! The Virtual Boy hardware timer.
//!
//! # Overview
//!
//! A 16-bit down counter with a 16-bit reload value, clocked every 100 µs
//! or every 20 µs: 2,000 or 400 processor clocks. It raises interrupt
//! level 1 when it reaches zero \[1].
//!
//! # Register / port map
//!
//! | Register | Read | Write |
//! |---|---|---|
//! | TLR | counter bits 7..0 | reload bits 7..0, and loads the counter |
//! | THR | counter bits 15..8 | reload bits 15..8, and loads the counter |
//! | TCR | 4 T-Clk-Sel, 3 Tim-Z-Int, 1 Z-Stat, 0 T-Enb | 4 T-Clk-Sel (1 = 20 µs), 3 Tim-Z-Int, 2 Z-Stat-Clr, 0 T-Enb |
//!
//! # Behaviour and quirks
//!
//! All `doc-recalled` \[1]; ticket VB-TIMER re-reads the section.
//!
//! 1. A tick counter advances every 20 µs, modulo 5, whether or not the
//!    timer is enabled. The 100 µs period is one in five ticks.
//! 2. On a counting tick an enabled timer decrements. A counter that is
//!    already zero reloads instead.
//! 3. Z-Stat is set when the counter goes from non-zero to zero, not when
//!    zero is loaded. The interrupt line is Z-Stat and Tim-Z-Int.
//! 4. Writing Z-Stat-Clr clears Z-Stat and so releases the interrupt.
//!    The project choice while the rule is open (U-4124): the clear is
//!    refused while the timer is enabled and the counter is zero.
//! 5. Changing T-Clk-Sel from 0 to 1 while the tick counter is not zero
//!    decrements the counter once.
//! 6. The tick phase at reset is not settled (U-4124); it starts at zero.
//!
//! # Known unknowns
//!
//! - U-4124: tick phase at reset and the Z-Stat rules at zero.
//!
//! # References
//!
//! 1. Guy Perfect, *Virtual Boy Sacred Tech Scroll*, section "Timer".

use top_state::pod_struct;

/// Processor clocks per tick (20 µs).
pub const TICK_CLOCKS: u16 = 400;
/// Ticks per count at the slow rate (100 µs).
pub const SLOW_TICKS: u8 = 5;

/// TCR bit 0: the timer counts.
pub const ENABLE: u8 = 1 << 0;
/// TCR bit 1: the counter reached zero.
pub const ZERO_STATUS: u8 = 1 << 1;
/// TCR bit 2, write: clear the zero status.
pub const ZERO_CLEAR: u8 = 1 << 2;
/// TCR bit 3: the zero status requests an interrupt.
pub const ZERO_INTERRUPT: u8 = 1 << 3;
/// TCR bit 4: count every tick (20 µs) when set, every fifth when clear.
pub const FAST: u8 = 1 << 4;

const STORED: u8 = ENABLE | ZERO_INTERRUPT | FAST;

/// The timer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Timer {
    /// TCR as it reads.
    control: u8,
    counter: u16,
    reload: u16,
    /// Tick counter, 0..5.
    tick: u8,
    /// Processor clocks into the current tick, 0..400.
    clocks: u16,
}

pod_struct!(Timer {
    1 => control: u8 => 0..0x20,
    2 => counter: u16,
    3 => reload: u16,
    4 => tick: u8 => 0..SLOW_TICKS,
    5 => clocks: u16 => 0..TICK_CLOCKS,
});

impl Default for Timer {
    fn default() -> Self {
        Self::RESET
    }
}

impl Timer {
    /// Reset state. The counter and reload values after reset are part of
    /// U-4123; all ones is the project choice so a program that enables
    /// the timer without loading it does not interrupt at once.
    pub const RESET: Self = Self {
        control: 0,
        counter: 0xffff,
        reload: 0xffff,
        tick: 0,
        clocks: 0,
    };

    /// The level of the interrupt request line (behaviour 3).
    #[must_use]
    pub const fn interrupt(self) -> bool {
        self.control & (ZERO_STATUS | ZERO_INTERRUPT) == ZERO_STATUS | ZERO_INTERRUPT
    }

    /// TLR.
    #[must_use]
    pub const fn read_low(self) -> u8 {
        self.counter.to_le_bytes()[0]
    }

    /// THR.
    #[must_use]
    pub const fn read_high(self) -> u8 {
        self.counter.to_le_bytes()[1]
    }

    /// TCR. Bits 7..5 and 2 read as zero here; their hardware value is to
    /// be confirmed by ticket VB-TIMER.
    #[must_use]
    pub const fn read_control(self) -> u8 {
        self.control
    }

    /// A write to TLR.
    pub fn write_low(&mut self, value: u8) {
        let [_, high] = self.reload.to_le_bytes();
        self.reload = u16::from_le_bytes([value, high]);
        self.counter = self.reload;
    }

    /// A write to THR.
    pub fn write_high(&mut self, value: u8) {
        let [low, _] = self.reload.to_le_bytes();
        self.reload = u16::from_le_bytes([low, value]);
        self.counter = self.reload;
    }

    /// A write to TCR (behaviours 4 and 5).
    pub fn write_control(&mut self, value: u8) {
        let was_fast = self.control & FAST != 0;
        let mut status = self.control & ZERO_STATUS;
        let enabled = value & ENABLE != 0;
        if value & ZERO_CLEAR != 0 && !(enabled && self.counter == 0) {
            status = 0;
        }
        self.control = (value & STORED) | status;
        if !was_fast && value & FAST != 0 && self.tick != 0 {
            self.count();
        }
    }

    fn count(&mut self) {
        if self.control & ENABLE == 0 {
            return;
        }
        if self.counter == 0 {
            self.counter = self.reload;
        } else {
            self.counter -= 1;
            if self.counter == 0 {
                self.control |= ZERO_STATUS;
            }
        }
    }

    /// Processor clocks until the next tick.
    #[must_use]
    pub const fn clocks_to_tick(self) -> u16 {
        TICK_CLOCKS - self.clocks
    }

    /// Advance by processor clocks (behaviours 1 to 3).
    pub fn advance(&mut self, mut clocks: u32) {
        loop {
            let to_tick = u32::from(self.clocks_to_tick());
            if clocks < to_tick {
                // `clocks` is below 400 here, so the sum stays below 400.
                self.clocks += u16::try_from(clocks).unwrap_or(0);
                return;
            }
            clocks -= to_tick;
            self.clocks = 0;
            self.tick = (self.tick + 1) % SLOW_TICKS;
            if self.control & FAST != 0 || self.tick == 0 {
                self.count();
            }
        }
    }
}
