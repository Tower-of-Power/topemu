// SPDX-License-Identifier: MPL-2.0
//! Clock control (crate header, quirks 1, 2 and 13).
//!
//! `official` \[2] pp. 18, 19, 23.

use top_state::Pod;

/// Bit 7: a change of the system clock is enabled.
pub const SPEED_CHANGE_ENABLE: u8 = 0x80;
/// Bit 6: the main oscillator is stopped.
pub const MAIN_CLOCK_STOP: u8 = 0x40;
/// Bits 5..3: the system clock selector.
pub const SELECTOR: u8 = 0x38;
/// Bits 1..0: the warm-up after STOP.
pub const WARM_UP: u8 = 0x03;

/// The frequency of the sub oscillator in hertz.
pub const SUB_CLOCK_HZ: u32 = 32_768;
/// The frequency of the main oscillator in hertz: the value in the clock
/// diagram \[2] p. 18, and the crystal of the reference \[4] (U-4420).
pub const MAIN_CLOCK_HZ: u32 = 11_059_200;
/// One sub-oscillator period is 337.5 ticks, so the ratio is kept in
/// half ticks.
pub const HALF_TICKS_PER_SUB_PERIOD: u32 = 2 * MAIN_CLOCK_HZ / SUB_CLOCK_HZ;
const _: () = assert!(HALF_TICKS_PER_SUB_PERIOD * SUB_CLOCK_HZ == 2 * MAIN_CLOCK_HZ);
/// Main-oscillator periods of the warm-up after a hardware reset, spent
/// in HALT.
pub const RESET_WARM_UP_PERIODS: u32 = 1 << 18;
/// System-clock cycles of one access to internal or external memory.
pub const ACCESS_CYCLES: u8 = 2;
/// The peripheral prescaler is fed by the main oscillator divided by this.
pub const PRESCALER_INPUT_DIVIDER: u8 = 2;

/// What drives the system clock.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum SystemClock {
    /// The main oscillator divided by 2, 4, 8, 16 or 32.
    Main { divider: u8 },
    /// The sub oscillator divided by 2.
    Sub,
}

/// Decode the selector of a clock register value.
///
/// Codes `101` and `110` are reserved and give `None`.
#[must_use]
pub const fn system_clock(register: u8) -> Option<SystemClock> {
    match (register & SELECTOR) >> 3 {
        0 => Some(SystemClock::Main { divider: 32 }),
        1 => Some(SystemClock::Main { divider: 16 }),
        2 => Some(SystemClock::Main { divider: 8 }),
        3 => Some(SystemClock::Main { divider: 4 }),
        4 => Some(SystemClock::Main { divider: 2 }),
        7 => Some(SystemClock::Sub),
        _ => None,
    }
}

/// Main-oscillator periods of the warm-up after STOP is released.
#[must_use]
pub const fn warm_up_periods(register: u8) -> u32 {
    match register & WARM_UP {
        0 => 1 << 18,
        1 => 1 << 17,
        2 => 1 << 16,
        _ => 1 << 15,
    }
}

/// The clock register and the clock it last selected.
///
/// A write selects nothing. The STOP instruction, with bit 7 set, makes
/// the selection count; with bit 7 clear it stops the chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct ClockControl {
    #[id(1)]
    pub register: u8,
    /// The register value that is in force.
    #[id(2)]
    active: u8,
    /// Main-oscillator periods of warm-up left, spent in HALT.
    #[id(3)]
    pub warm_up: u32,
}

impl ClockControl {
    /// Clock control after a hardware reset: main/32, warming up.
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            register: 0,
            active: 0,
            warm_up: RESET_WARM_UP_PERIODS,
        }
    }

    /// The `CKC` value currently governing the system clock.
    #[must_use]
    pub const fn active(self) -> u8 {
        self.active
    }

    /// The STOP instruction. Returns true when it changed the clock and
    /// the core goes on, false when the chip stops.
    pub fn stop(&mut self) -> bool {
        let change = self.register & SPEED_CHANGE_ENABLE != 0;
        if change {
            self.active = self.register;
        }
        change
    }

    /// Start the warm-up that follows STOP.
    pub fn begin_warm_up(&mut self) {
        self.warm_up = warm_up_periods(self.register);
    }

    /// Whether the main oscillator runs outside STOP. The stop bit counts
    /// only while the core is on the sub oscillator (`inferred`).
    #[must_use]
    pub const fn main_runs(self) -> bool {
        self.active & MAIN_CLOCK_STOP == 0
            || !matches!(system_clock(self.active), Some(SystemClock::Sub))
    }

    /// Main-oscillator periods in one system-clock cycle.
    ///
    /// A cycle on the sub oscillator is two of its periods, a whole
    /// number of main ones. The two reserved codes run at the reset speed
    /// here (`inferred`).
    #[must_use]
    pub const fn ticks(self) -> u32 {
        match system_clock(self.active) {
            Some(SystemClock::Main { divider }) => divider as u32,
            Some(SystemClock::Sub) => HALF_TICKS_PER_SUB_PERIOD,
            None => 32,
        }
    }
}
