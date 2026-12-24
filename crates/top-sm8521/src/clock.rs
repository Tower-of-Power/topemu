// SPDX-License-Identifier: MPL-2.0
//! Clock control (crate header, quirks 1 and 2).
//!
//! Everything here is `official (family)`: the clock register of the
//! SM8502..SM8506 \[1] pp. 83, 86, 87. Whether the SM8521 register has
//! the same bits and address is U-4426.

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
/// The frequency of the main oscillator in hertz, `single-source (MAME)`
/// \[4] (U-4420). One period is one tick of the console's time base.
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
/// Codes `101` and `110` are not allowed by the data book and give `None`.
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

/// The clock register. Zero after reset, which selects main/32.
///
/// When a written selection takes effect is not modelled: the sentence
/// that ties it to bit 7 and to STOP is damaged in the copy read (U-4420).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Pod)]
pub struct ClockControl {
    #[id(1)]
    pub register: u8,
}

impl ClockControl {
    /// Main-oscillator periods in one system-clock cycle, the family
    /// time base of the plan (D5). `None` on the sub oscillator and for
    /// the two codes that are not allowed.
    #[must_use]
    pub const fn ticks_per_cycle(self) -> Option<u8> {
        match system_clock(self.register) {
            Some(SystemClock::Main { divider }) => Some(divider),
            Some(SystemClock::Sub) | None => None,
        }
    }

    /// Ticks in one system-clock cycle for every register value.
    ///
    /// A cycle on the sub oscillator is two of its periods, a whole
    /// number of ticks. The two codes that are not allowed run at the
    /// reset speed here (`inferred`).
    #[must_use]
    pub const fn ticks(self) -> u32 {
        match system_clock(self.register) {
            Some(SystemClock::Main { divider }) => divider as u32,
            Some(SystemClock::Sub) => HALF_TICKS_PER_SUB_PERIOD,
            None => 32,
        }
    }
}
