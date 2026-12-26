// SPDX-License-Identifier: MPL-2.0
//! Civil time: what the clock on the player's wall shows, as one number
//! (ADR-0069 §2).
//!
//! 1. The number counts whole seconds since 1970-01-01 00:00:00 on that wall.
//!    It has no time zone, and no machine is told of a zone.
//! 2. This is arithmetic. Nothing here reads a clock.
//! 3. A chip's own calendar rules (two-digit years, its leap rule, its range,
//!    a weekday that counts alone) stay in the chip.

const DAY: u64 = 86_400;
/// Days from 1970-01-01 to 10000-01-01.
const DAYS: u64 = days_before_year(10_000);

/// Whole seconds since 1970-01-01 00:00:00 on the player's wall, up to
/// 9999-12-31 23:59:59.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct CivilTime(u64);

/// A date with a four-digit year. Weekday 0 is Sunday.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Civil {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// A change of a clock while the machine runs, as the player asked for it
/// (ADR-0069 A5).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClockAct {
    /// Set the date, at the beginning of its second. The other registers stay.
    /// A counter without a date refuses it.
    Set(CivilTime),
    /// Go on as if this many seconds had passed with the power off. A stopped
    /// clock stands.
    Advance(u64),
}

impl CivilTime {
    /// 1970-01-01 00:00:00.
    pub const MIN: Self = Self(0);
    /// 2000-01-01 00:00:00.
    pub const Y2000: Self = Self(days_before_year(2000) * DAY);
    /// 9999-12-31 23:59:59.
    pub const MAX: Self = Self(DAYS * DAY - 1);

    /// `None` after [`Self::MAX`].
    #[must_use]
    pub const fn new(seconds: u64) -> Option<Self> {
        if seconds <= Self::MAX.0 {
            Some(Self(seconds))
        } else {
            None
        }
    }

    #[must_use]
    pub const fn seconds(self) -> u64 {
        self.0
    }

    #[must_use]
    pub fn civil(self) -> Civil {
        let days = self.0 / DAY;
        let rest = self.0 % DAY;
        // The mean year is 365.2425 days, so the first guess is the year or
        // one next to it.
        let mut year = 1970 + days * 400 / 146_097;
        while days_before_year(year) > days {
            year -= 1;
        }
        while days_before_year(year + 1) <= days {
            year += 1;
        }
        let mut day = days - days_before_year(year);
        let mut month = 1;
        while day >= month_days(year, month) {
            day -= month_days(year, month);
            month += 1;
        }
        Civil {
            year: u16::try_from(year).unwrap_or(9999),
            month: small(month),
            day: small(day + 1),
            // 1970-01-01 was a Thursday.
            weekday: small((days + 4) % 7),
            hour: small(rest / 3600),
            minute: small(rest / 60 % 60),
            second: small(rest % 60),
        }
    }

    /// The time of a date. The weekday is ignored. `None` for a date that does
    /// not exist or lies outside 1970 to 9999.
    #[must_use]
    pub fn from_civil(date: &Civil) -> Option<Self> {
        let (year, month) = (u64::from(date.year), u64::from(date.month));
        if !(1970..=9999).contains(&year)
            || !(1..=12).contains(&month)
            || !(1..=month_days(year, month)).contains(&u64::from(date.day))
            || date.hour > 23
            || date.minute > 59
            || date.second > 59
        {
            return None;
        }
        let months: u64 = (1..month).map(|month| month_days(year, month)).sum();
        let days = days_before_year(year) + months + u64::from(date.day) - 1;
        let time =
            u64::from(date.hour) * 3600 + u64::from(date.minute) * 60 + u64::from(date.second);
        Some(Self(days * DAY + time))
    }
}

/// Days from 1970-01-01 to the first day of `year`, from 1970 on.
const fn days_before_year(year: u64) -> u64 {
    let past = year - 1;
    // 477 leap days lie before 1970.
    (year - 1970) * 365 + past / 4 - past / 100 + past / 400 - 477
}

const fn month_days(year: u64, month: u64) -> u64 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The caller's value is below 100.
fn small(value: u64) -> u8 {
    u8::try_from(value).unwrap_or(u8::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn date(year: u16, month: u8, day: u8, weekday: u8, time: (u8, u8, u8)) -> Civil {
        Civil {
            year,
            month,
            day,
            weekday,
            hour: time.0,
            minute: time.1,
            second: time.2,
        }
    }

    /// Counts days by hand, with a month table and a leap rule of its own.
    #[test]
    fn every_day_from_1970_to_2199_goes_there_and_back() {
        let mut days = 0;
        for year in 1970..2200_u16 {
            let leap = year % 4 == 0 && year != 2100;
            let february = if leap { 29 } else { 28 };
            let lengths = [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
            for (month, length) in (1..).zip(lengths) {
                for day in 1..=length {
                    let weekday = u8::try_from((days + 4) % 7).unwrap();
                    for (second, time) in [(0, (0, 0, 0)), (86_399, (23, 59, 59))] {
                        let at = CivilTime::new(days * DAY + second).unwrap();
                        let expected = date(year, month, day, weekday, time);
                        assert_eq!(at.civil(), expected);
                        assert_eq!(CivilTime::from_civil(&expected), Some(at));
                    }
                    days += 1;
                }
            }
        }
        assert_eq!(days, 84_006);
    }

    /// The dates that the tests of the present copies use: Neo Geo, GBA
    /// cartridge and GBA launch.
    #[test]
    fn the_dates_of_the_present_copies_agree() {
        for (seconds, expected) in [
            (0, date(1970, 1, 1, 4, (0, 0, 0))),
            (946_684_800, date(2000, 1, 1, 6, (0, 0, 0))),
            (951_786_061, date(2000, 2, 29, 2, (1, 1, 1))),
            (1_000_000_000, date(2001, 9, 9, 0, (1, 46, 40))),
            (1_709_211_909, date(2024, 2, 29, 4, (13, 5, 9))),
            (1_709_296_496, date(2024, 3, 1, 5, (12, 34, 56))),
        ] {
            assert_eq!(CivilTime(seconds).civil(), expected);
            assert_eq!(CivilTime::from_civil(&expected), Some(CivilTime(seconds)));
        }
        assert_eq!(CivilTime::Y2000.seconds(), 946_684_800);
    }

    #[test]
    fn the_range_ends_with_the_year_9999() {
        let last = date(9999, 12, 31, 5, (23, 59, 59));
        assert_eq!(CivilTime::MAX.seconds(), 253_402_300_799);
        assert_eq!(CivilTime::MAX.civil(), last);
        assert_eq!(CivilTime::from_civil(&last), Some(CivilTime::MAX));
        assert_eq!(CivilTime::new(253_402_300_799), Some(CivilTime::MAX));
        assert_eq!(CivilTime::new(253_402_300_800), None);
        assert_eq!(CivilTime::new(u64::MAX), None);
    }

    #[test]
    fn a_year_that_400_divides_keeps_its_leap_day() {
        let leap = date(2400, 2, 29, 2, (0, 0, 0));
        let at = CivilTime::from_civil(&leap).unwrap();
        assert_eq!(at.seconds(), 13_574_563_200);
        assert_eq!(at.civil(), leap);
    }

    #[test]
    fn dates_that_do_not_exist_have_no_time() {
        let midnight = (0, 0, 0);
        for wrong in [
            date(1969, 12, 31, 0, midnight),
            date(10_000, 1, 1, 0, midnight),
            date(2000, 0, 1, 0, midnight),
            date(2000, 13, 1, 0, midnight),
            date(2000, 1, 0, 0, midnight),
            date(2001, 2, 29, 0, midnight),
            date(2100, 2, 29, 0, midnight),
            date(2200, 2, 29, 0, midnight),
            date(2000, 4, 31, 0, midnight),
            date(2000, 1, 1, 0, (24, 0, 0)),
            date(2000, 1, 1, 0, (0, 60, 0)),
            date(2000, 1, 1, 0, (0, 0, 60)),
        ] {
            assert_eq!(CivilTime::from_civil(&wrong), None, "{wrong:?}");
        }
        let any_weekday = date(2000, 1, 1, 9, midnight);
        assert_eq!(CivilTime::from_civil(&any_weekday), Some(CivilTime::Y2000));
    }
}
