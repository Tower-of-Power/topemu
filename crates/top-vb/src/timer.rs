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
//! | TCR | 4 T-Clk-Sel, 3 Tim-Z-Int, 1 Z-Stat, 0 T-Enb; bits 7..5 and 2 are set | 4 T-Clk-Sel (1 = 20 µs), 3 Tim-Z-Int, 2 Z-Stat-Clr, 0 T-Enb |
//!
//! # Behaviour and quirks
//!
//! From \[1]:
//!
//! 1. A tick counter advances every 20 µs, modulo 5, whether or not the
//!    timer is enabled, and starts at zero. The 100 µs rate counts when it
//!    becomes zero.
//! 2. An enabled timer decrements. A counter that is already zero reloads
//!    instead.
//! 3. A write to TLR or THR changes that half of the reload value, loads
//!    all 16 bits into the counter and starts the wait interval again.
//! 4. Z-Stat becomes set whenever the counter is zero while the timer is
//!    enabled, also when the zero was loaded.
//! 5. The interrupt is requested when the counter goes from non-zero to
//!    zero with Tim-Z-Int set, by counting or by a write to TLR or THR. A
//!    reload of zero does not request it.
//! 6. Z-Stat-Clr clears Z-Stat and the request if the counter is not zero
//!    or the timer is disabled. A write that also disables an enabled timer
//!    clears neither.
//! 7. Clearing Tim-Z-Int releases the request.
//! 8. Changing T-Clk-Sel from 0 to 1 while the tick counter is not zero
//!    decrements the counter once, and that can request the interrupt.
//! 9. After reset the counter is `0xFFFF` and the reload value is 0, the
//!    only time the two can differ without counting.
//!
//! Project choices (U-4124): the restart of behaviour 3 clears both the
//! 20 µs phase and the tick counter; behaviour 6 looks at the timer as it
//! was before the write.
//!
//! # Known unknowns
//!
//! - U-4124: the hardware start value of the tick counter and the project
//!   choices above.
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
/// Bits that always read as set.
const READ_SET: u8 = 0xe0 | ZERO_CLEAR;

/// The timer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Timer {
    /// The stored bits of TCR and Z-Stat.
    control: u8,
    counter: u16,
    reload: u16,
    /// Tick counter, 0..5.
    tick: u8,
    /// Processor clocks into the current tick, 0..400.
    clocks: u16,
    /// The interrupt request.
    request: bool,
}

pod_struct!(Timer {
    1 => control: u8 => 0..0x20,
    2 => counter: u16,
    3 => reload: u16,
    4 => tick: u8 => 0..SLOW_TICKS,
    5 => clocks: u16 => 0..TICK_CLOCKS,
    6 => request: bool,
});

impl Default for Timer {
    fn default() -> Self {
        Self::RESET
    }
}

impl Timer {
    /// Reset state (behaviour 9).
    pub const RESET: Self = Self {
        control: 0,
        counter: 0xffff,
        reload: 0,
        tick: 0,
        clocks: 0,
        request: false,
    };

    /// The level of the interrupt request line (behaviour 5).
    #[must_use]
    pub const fn interrupt(self) -> bool {
        self.request
    }

    /// The current 16-bit counter value, for the debugger.
    #[must_use]
    pub const fn counter(self) -> u16 {
        self.counter
    }

    /// The 16-bit reload value last written to TLR/THR, for the debugger.
    #[must_use]
    pub const fn reload(self) -> u16 {
        self.reload
    }

    /// The 20 µs sub-tick counter (0..5), for the debugger.
    #[must_use]
    pub const fn tick(self) -> u8 {
        self.tick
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

    /// TCR.
    #[must_use]
    pub const fn read_control(self) -> u8 {
        self.control | READ_SET
    }

    /// A write to TLR.
    pub fn write_low(&mut self, value: u8) {
        let [_, high] = self.reload.to_le_bytes();
        self.reload = u16::from_le_bytes([value, high]);
        self.load_written();
    }

    /// A write to THR.
    pub fn write_high(&mut self, value: u8) {
        let [low, _] = self.reload.to_le_bytes();
        self.reload = u16::from_le_bytes([low, value]);
        self.load_written();
    }

    /// Behaviour 3.
    fn load_written(&mut self) {
        self.tick = 0;
        self.clocks = 0;
        let was = self.counter;
        self.counter = self.reload;
        self.settle(was);
    }

    /// A write to TCR (behaviours 4 and 6 to 8).
    pub fn write_control(&mut self, value: u8) {
        let was = self.control;
        let status = was & ZERO_STATUS;
        self.control = (value & STORED) | status;
        let was_enabled = was & ENABLE != 0;
        let disables = was_enabled && value & ENABLE == 0;
        let refused = disables || (was_enabled && self.counter == 0);
        if value & ZERO_CLEAR != 0 && !refused {
            self.control &= !ZERO_STATUS;
            self.request = false;
        }
        if value & ZERO_INTERRUPT == 0 {
            self.request = false;
        }
        if was & FAST == 0 && value & FAST != 0 && self.tick != 0 {
            self.count();
        }
        self.settle(self.counter);
    }

    fn count(&mut self) {
        if self.control & ENABLE == 0 {
            return;
        }
        let was = self.counter;
        self.counter = if was == 0 { self.reload } else { was - 1 };
        self.settle(was);
    }

    /// The counter was `was` and now has its new value (behaviours 4 and 5).
    const fn settle(&mut self, was: u16) {
        if self.counter != 0 {
            return;
        }
        if self.control & ENABLE != 0 {
            self.control |= ZERO_STATUS;
        }
        if was != 0 && self.control & ZERO_INTERRUPT != 0 {
            self.request = true;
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
