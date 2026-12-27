// SPDX-License-Identifier: MPL-2.0
//! The real-time clock and what the battery keeps (quirks 14 to 16 of the
//! crate).
//!
//! The clock is seven bytes, as SETTIME writes and INTBACK reports them. It
//! counts periods of its own crystal and reads no other clock: the session
//! gives the date at power on ([`Start`], ADR-0069).

use top_time::civil::{Civil, CivilTime};

use crate::{Smpc, SmpcState};

/// Periods of the crystal in a second.
pub const HZ: u16 = 32_768;

/// The date after a cold reset, Friday 1993-12-31 23:59:59. Official \[1] p. 46.
pub const COLD: [u8; 7] = [0x19, 0x93, 0x5C, 0x31, 0x23, 0x59, 0x59];

const DAY: u64 = 86_400;
/// The clock takes each fourth year as a leap year, so four years always have
/// this many days.
const FOUR_YEARS: u64 = 1_461;
const YEARS: u64 = 10_000;

/// What the battery keeps while the console is off.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Battery {
    /// SETTIME was done since the last cold reset. Part of the clock.
    pub clock_set: bool,
    /// The date and time. Part of the clock.
    pub clock: [u8; 7],
    /// The bytes of SETSMEM: settings of the console, not of the clock.
    pub memory: [u8; 4],
}

impl Battery {
    /// Whether a saved date can be loaded without substituting the cold date.
    #[must_use]
    pub fn valid(&self) -> bool {
        exists(self.clock)
    }
}

/// What the clock and the memory start from at power on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Start {
    /// The present date.
    pub now: CivilTime,
    /// The seconds since `kept` was read, if its clock goes on from there.
    /// `None` puts it at `now`.
    pub away: Option<u64>,
    /// What the battery kept; `None` for a console that has nothing yet.
    pub kept: Option<Battery>,
}

/// A date that the clock can hold. The weekday counts for itself.
struct Date {
    year: u64,
    month: u64,
    /// From 0.
    day: u64,
    weekday: u64,
    second: u64,
}

const fn month_days(year: u64, month: u64) -> u64 {
    match month {
        2 if year % 4 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn from_bcd(value: u8) -> Option<u64> {
    let (tens, ones) = (value >> 4, value & 15);
    (tens <= 9 && ones <= 9).then(|| u64::from(tens * 10 + ones))
}

/// Two digits of `value`.
fn to_bcd(value: u64) -> u8 {
    let value = u8::try_from(value % 100).unwrap_or(0);
    (value / 10) << 4 | (value % 10)
}

impl Date {
    /// `None` for a date that does not exist.
    fn read(clock: [u8; 7]) -> Option<Self> {
        let [century, year, mixed, day, hour, minute, second] = clock;
        let year = from_bcd(century)? * 100 + from_bcd(year)?;
        let (weekday, month) = (u64::from(mixed >> 4), u64::from(mixed & 15));
        let day = from_bcd(day)?.checked_sub(1)?;
        let (hour, minute) = (from_bcd(hour)?, from_bcd(minute)?);
        let second = from_bcd(second)?;
        let exists = weekday < 7
            && (1..=12).contains(&month)
            && day < month_days(year, month)
            && hour < 24
            && minute < 60
            && second < 60;
        exists.then_some(Self {
            year,
            month,
            day,
            weekday,
            second: (hour * 60 + minute) * 60 + second,
        })
    }

    fn write(&self) -> [u8; 7] {
        [
            to_bcd(self.year / 100),
            to_bcd(self.year),
            u8::try_from(self.weekday << 4 | self.month).unwrap_or(1),
            to_bcd(self.day + 1),
            to_bcd(self.second / 3_600),
            to_bcd(self.second / 60 % 60),
            to_bcd(self.second % 60),
        ]
    }

    fn advance(&mut self, seconds: u64) {
        let second = self.second + seconds % DAY;
        self.second = second % DAY;
        let days = seconds / DAY + second / DAY;
        self.weekday = (self.weekday + days % 7) % 7;
        // Whole groups of four years leave the month and the day.
        self.year = (self.year + days / FOUR_YEARS % YEARS * 4) % YEARS;
        self.day += days % FOUR_YEARS;
        loop {
            let length = month_days(self.year, self.month);
            if self.day < length {
                return;
            }
            self.day -= length;
            self.month += 1;
            if self.month > 12 {
                self.month = 1;
                self.year = (self.year + 1) % YEARS;
            }
        }
    }
}

/// Whether the clock can hold these bytes.
pub(crate) fn exists(clock: [u8; 7]) -> bool {
    Date::read(clock).is_some()
}

/// A date for the clock. One that does not exist gives the cold date, a choice
/// (U-4853).
fn existing(clock: [u8; 7]) -> [u8; 7] {
    if exists(clock) { clock } else { COLD }
}

fn date(time: CivilTime) -> [u8; 7] {
    let Civil {
        year,
        month,
        day,
        weekday,
        hour,
        minute,
        second,
    } = time.civil();
    [
        to_bcd(u64::from(year / 100)),
        to_bcd(year.into()),
        weekday << 4 | month,
        to_bcd(day.into()),
        to_bcd(hour.into()),
        to_bcd(minute.into()),
        to_bcd(second.into()),
    ]
}

impl SmpcState {
    fn count_seconds(&mut self, seconds: u64) {
        if seconds != 0
            && let Some(mut date) = Date::read(self.clock)
        {
            date.advance(seconds);
            self.clock = date.write();
        }
    }

    /// SETTIME: a new second starts with the new date.
    pub(crate) fn set_clock(&mut self, clock: [u8; 7]) {
        self.clock = existing(clock);
        self.clock_phase = 0;
        self.clock_set = true;
        self.date_writes = self.date_writes.wrapping_add(1);
    }
}

impl Smpc {
    /// Set the clock and the memory at power on. This is not a write of the
    /// guest and does not count as one.
    pub fn start(&mut self, start: Start) {
        let Start { now, away, kept } = start;
        let s = &mut self.state;
        s.clock_phase = 0;
        s.memory = kept.map_or([0; 4], |kept| kept.memory);
        if let (Some(kept), Some(away)) = (kept, away) {
            s.clock_set = kept.clock_set;
            s.clock = existing(kept.clock);
            s.count_seconds(away);
        } else {
            // The date is a good one, so nobody has to be asked for it.
            s.clock_set = true;
            s.clock = date(now);
        }
    }

    /// Count `periods` of the 32,768 Hz crystal.
    pub fn advance_clock(&mut self, periods: u32) {
        let s = &mut self.state;
        let total = u64::from(s.clock_phase) + u64::from(periods);
        s.clock_phase = u16::try_from(total % u64::from(HZ)).unwrap_or(0);
        s.count_seconds(total / u64::from(HZ));
    }

    /// What the battery keeps at this moment. The part of a second is lost.
    #[must_use]
    pub const fn battery(&self) -> Battery {
        Battery {
            clock_set: self.state.clock_set,
            clock: self.state.clock,
            memory: self.state.memory,
        }
    }

    /// How many times SETTIME loaded the date (ADR-0069 K3).
    #[must_use]
    pub const fn date_writes(&self) -> u64 {
        self.state.date_writes
    }
}
