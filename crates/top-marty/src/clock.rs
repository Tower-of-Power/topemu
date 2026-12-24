// SPDX-License-Identifier: MPL-2.0
//! Clock grid. One integer time unit in which every main clock of the board
//! has a whole period, plus an exact divider for the few that do not.

use top_state::Pod;

/// Ticks per second of the grid. A 64-bit counter lasts about 17 years.
pub const GRID_HZ: u64 = 34_560_000_000;

/// Processor clock, 16 MHz.
pub const CPU: u64 = GRID_HZ / 16_000_000;
/// Clock of the television field generator, 270/11 MHz. `inferred` \[1].
pub const VIDEO: u64 = GRID_HZ * 11 / 270_000_000;
/// Clock of the FM and PCM chips, 8 MHz. `single-source (FMT)` \[1].
pub const SOUND: u64 = GRID_HZ / 8_000_000;
/// FM output sample, 144 sound clocks.
pub const FM_SAMPLE: u64 = SOUND * 144;
/// PCM output sample, 384 sound clocks (62 500/3 Hz).
pub const PCM_SAMPLE: u64 = SOUND * 384;
/// Sample of the converter that records the mix, 19.2 kHz. `official` \[1].
pub const CONVERTER_SAMPLE: u64 = GRID_HZ / 19_200;
/// Clock of timer channels 0, 1 and 2, 307.2 kHz.
pub const TIMER: u64 = GRID_HZ / 307_200;
/// Clock of timer channel 4, 1.2288 MHz.
pub const SERIAL_TIMER: u64 = GRID_HZ / 1_228_800;
/// Step of the free-running counter and of the second interval timer.
pub const MICROSECOND: u64 = GRID_HZ / 1_000_000;
/// CD sector at normal speed, 1/75 s.
pub const CD_SECTOR: u64 = GRID_HZ / 75;

/// Video clocks in one television line.
pub const LINE_CLOCKS: u64 = 1560;
/// Television line.
pub const LINE: u64 = LINE_CLOCKS * VIDEO;
/// Half lines in one field.
pub const FIELD_HALF_LINES: u64 = 525;
/// Television field, 262.5 lines.
pub const FIELD: u64 = FIELD_HALF_LINES * LINE / 2;

/// CD audio sample rate. Off the grid: use a [`Divider`].
pub const CD_AUDIO_HZ: u32 = 44_100;
/// Clock chip crystal. Off the grid: use a [`Rate`].
pub const RTC_HZ: u32 = 32_768;

/// Rate of a clock that the grid may not divide, `hertz / divisor` Hz.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rate {
    hertz: u32,
    divisor: u32,
}

impl Rate {
    /// `hertz / divisor` Hz.
    ///
    /// # Panics
    /// `divisor` is zero.
    #[must_use]
    pub const fn new(hertz: u32, divisor: u32) -> Self {
        assert!(divisor != 0, "a rate needs a divisor");
        Self { hertz, divisor }
    }

    /// Whether the rate is `hertz` or higher.
    #[must_use]
    pub const fn is_at_least(self, hertz: u64) -> bool {
        self.hertz as u128 >= hertz as u128 * self.divisor as u128
    }

    /// Whole ticks in one period. The rest of a tick is lost.
    ///
    /// # Panics
    /// The clock stands still.
    #[must_use]
    pub const fn period(self) -> u64 {
        GRID_HZ * self.divisor as u64 / self.hertz as u64
    }

    /// Whole periods in `ticks`. The count comes from the time, so it never
    /// drifts.
    #[must_use]
    pub const fn periods(self, ticks: u64) -> u64 {
        (ticks as u128 * self.hertz as u128 / (GRID_HZ as u128 * self.divisor as u128)) as u64
    }

    /// The first time, in ticks, at which `periods` whole periods have passed.
    /// None when the clock stands still or the time is out of range.
    #[must_use]
    pub fn ticks(self, periods: u64) -> Option<u64> {
        if self.hertz == 0 {
            return None;
        }
        let period = u128::from(GRID_HZ) * u128::from(self.divisor);
        let ticks = u128::from(periods).checked_mul(period)?;
        u64::try_from(ticks.div_ceil(u128::from(self.hertz))).ok()
    }
}

/// Exact divider for a clock whose period is not a whole number of ticks. It
/// keeps the remainder, so it never drifts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub struct Divider {
    /// Fraction of the current period, in units of `1 / GRID_HZ` periods.
    #[id(1)]
    remainder: u64,
}

impl Divider {
    /// Let `ticks` pass and return how many periods of a clock of `hz` ended.
    pub const fn advance(&mut self, ticks: u64, hz: u32) -> u64 {
        // The product is below 2^128, and the quotient below 2^64 for every
        // clock slower than the grid.
        let total = self.remainder as u128 + ticks as u128 * hz as u128;
        self.remainder = (total % GRID_HZ as u128) as u64;
        (total / GRID_HZ as u128) as u64
    }

    /// Ticks until the next period ends, at least 1.
    #[must_use]
    pub const fn until_next(&self, hz: u32) -> u64 {
        (GRID_HZ - self.remainder).div_ceil(hz as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_of_periods_has_a_first_time() {
        for rate in [Rate::new(315_000_000, 11), Rate::new(21_052_500, 1)] {
            assert_eq!(rate.ticks(0), Some(0));
            for periods in [1, 2, 3, 1000, 123_457, 1 << 32] {
                let time = rate.ticks(periods).unwrap();
                assert_eq!(rate.periods(time), periods);
                assert_eq!(rate.periods(time - 1), periods - 1);
            }
        }
        assert_eq!(Rate::new(0, 1).ticks(1), None);
        assert_eq!(Rate::new(1, 1).ticks(1 << 60), None);
        assert_eq!(Rate::new(1, u32::MAX).ticks(u64::MAX), None);
    }

    #[test]
    fn main_clocks_divide_the_grid() {
        assert_eq!(CPU * 16_000_000, GRID_HZ);
        assert_eq!(VIDEO * 270_000_000, GRID_HZ * 11);
        assert_eq!(SOUND * 8_000_000, GRID_HZ);
        assert_eq!(CONVERTER_SAMPLE * 19_200, GRID_HZ);
        assert_eq!(TIMER * 307_200, GRID_HZ);
        assert_eq!(SERIAL_TIMER * 1_228_800, GRID_HZ);
        assert_eq!(MICROSECOND * 1_000_000, GRID_HZ);
        assert_eq!(CD_SECTOR * 75, GRID_HZ);
        assert_eq!(FIELD_HALF_LINES * LINE % 2, 0);
    }

    #[test]
    fn field_lasts_what_the_tests_expect() {
        let nanoseconds = FIELD * 1_000 / MICROSECOND;
        assert!((16_670_000..=16_695_000).contains(&nanoseconds));
    }

    #[test]
    fn divider_is_exact_over_a_second() {
        let mut divider = Divider::default();
        let mut samples = 0;
        for _ in 0..16_000 {
            samples += divider.advance(GRID_HZ / 16_000, CD_AUDIO_HZ);
        }
        assert_eq!((samples, divider), (44_100, Divider::default()));
    }

    #[test]
    fn a_rate_counts_every_period_of_eleven_seconds() {
        let rate = Rate::new(315_000_000, 11);
        assert_eq!(rate.periods(11 * GRID_HZ), 315_000_000);
        assert_eq!(rate.periods(11 * GRID_HZ - 1), 314_999_999);
        assert_eq!(rate.periods(GRID_HZ), 28_636_363);
    }

    #[test]
    fn next_period_is_not_early_or_late() {
        let mut divider = Divider::default();
        divider.advance(12_345_678, RTC_HZ);
        let wait = divider.until_next(RTC_HZ);
        let mut early = divider;
        assert_eq!(early.advance(wait - 1, RTC_HZ), 0);
        assert_eq!(divider.advance(wait, RTC_HZ), 1);
    }
}
