// SPDX-License-Identifier: MPL-2.0
use top_state::Pod;
use top_time::civil::Civil;

const CENTURY_DAYS: u64 = 36_525;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(super) struct Calendar {
    #[id(1)]
    #[range(0..100)]
    year: u8,
    #[id(2)]
    #[range(1..13)]
    month: u8,
    #[id(3)]
    #[range(1..32)]
    day: u8,
    #[id(4)]
    #[range(0..7)]
    weekday: u8,
    #[id(5)]
    #[range(0..24)]
    hour: u8,
    #[id(6)]
    #[range(0..60)]
    minute: u8,
    // Preserve invalid BCD until a carry reaches the minute counter.
    #[id(7)]
    #[range(0..128)]
    pub(super) second: u8,
    #[id(8)]
    pub(super) test: bool,
}

impl Calendar {
    pub(super) const RESET: Self = Self {
        year: 0,
        month: 1,
        day: 1,
        weekday: 0,
        hour: 0,
        minute: 0,
        second: 0,
        test: false,
    };

    const fn days_in(year: u8, month: u8) -> u8 {
        match month {
            4 | 6 | 9 | 11 => 30,
            2 if year % 4 == 0 => 29,
            2 => 28,
            _ => 31,
        }
    }

    const fn days_in_month(self) -> u8 {
        Self::days_in(self.year, self.month)
    }

    pub(super) const fn valid(self) -> bool {
        self.year < 100
            && self.month >= 1
            && self.month <= 12
            && self.day >= 1
            && self.day <= self.days_in_month()
            && self.weekday < 7
            && self.hour < 24
            && self.minute < 60
            && self.second < 128
    }

    pub(super) const fn minute_of_day(self) -> u64 {
        (self.hour as u64) * 60 + (self.minute as u64)
    }

    pub(super) const fn second_decimal(self) -> Option<u8> {
        decimal(self.second)
    }

    pub(super) const fn from_fields(
        year: u8,
        month: u8,
        day: u8,
        weekday: u8,
        hour: u8,
        minute: u8,
        second: u8,
    ) -> Option<Self> {
        if second >= 60 {
            return None;
        }
        let calendar = Self {
            year,
            month,
            day,
            weekday,
            hour,
            minute,
            second: bcd(second),
            test: false,
        };
        if calendar.valid() {
            Some(calendar)
        } else {
            None
        }
    }

    pub(super) const fn fields(self) -> (u8, u8, u8, u8, u8, u8, u8) {
        let second = match decimal(self.second) {
            Some(value) if value < 60 => value,
            _ => 0,
        };
        (
            self.year,
            self.month,
            self.day,
            self.weekday,
            self.hour,
            self.minute,
            second,
        )
    }

    fn day_index(self) -> u64 {
        let year = u64::from(self.year);
        let prior_months: u64 = (1..self.month)
            .map(|month| u64::from(Self::days_in(self.year, month)))
            .sum();
        year * 365 + year.div_ceil(4) + prior_months + u64::from(self.day) - 1
    }

    fn set_day_index(&mut self, day_index: u64) {
        let mut year = day_index / 1461 * 4;
        let mut rest = day_index % 1461;
        if rest >= 366 {
            rest -= 366;
            year += 1 + rest / 365;
            rest %= 365;
        }
        self.year = u8::try_from(year).unwrap_or(0);
        let mut month = 1;
        while rest >= u64::from(Self::days_in(self.year, month)) {
            rest -= u64::from(Self::days_in(self.year, month));
            month += 1;
        }
        self.month = month;
        self.day = u8::try_from(rest + 1).unwrap_or(1);
    }

    /// Advance by `whole_minutes` from a minute boundary (`second == 0`).
    pub(super) fn advance_minutes(&mut self, whole_minutes: u64) {
        let cur_min = self.minute_of_day();
        let day_rem = whole_minutes % 1440;
        let add_days = whole_minutes / 1440 + (cur_min + day_rem) / 1440;
        let new_min = (cur_min + day_rem) % 1440;
        self.hour = u8::try_from(new_min / 60).unwrap_or(0);
        self.minute = u8::try_from(new_min % 60).unwrap_or(0);
        if add_days > 0 {
            self.weekday = u8::try_from((u64::from(self.weekday) + add_days % 7) % 7).unwrap_or(0);
            let index = (self.day_index() + add_days % CENTURY_DAYS) % CENTURY_DAYS;
            self.set_day_index(index);
        }
    }

    /// Replace date and time from a Gregorian civil date in 2000–9999.
    /// Preserves the factory test flag.
    pub(super) fn set_civil(&mut self, civil: Civil) {
        self.year = u8::try_from(civil.year % 100).unwrap_or(0);
        self.month = civil.month;
        self.day = civil.day;
        self.weekday = civil.weekday;
        self.hour = civil.hour;
        self.minute = civil.minute;
        self.second = bcd(civil.second);
    }

    fn next_month(&mut self) {
        self.day = 1;
        if self.month == 12 {
            self.month = 1;
            self.year = (self.year + 1) % 100;
        } else {
            self.month += 1;
        }
    }

    /// Returns true on a minute carry.
    pub(super) fn tick(&mut self) -> bool {
        if let Some(second) = decimal(self.second).filter(|second| *second < 59) {
            self.second = bcd(second + 1);
            return false;
        }
        self.second = 0;
        self.minute = (self.minute + 1) % 60;
        if self.minute == 0 {
            self.hour = (self.hour + 1) % 24;
            if self.hour == 0 {
                self.weekday = (self.weekday + 1) % 7;
                if self.day < self.days_in_month() {
                    self.day += 1;
                } else {
                    self.next_month();
                }
            }
        }
        true
    }

    pub(super) fn write_date(&mut self, [year, month, day, weekday]: [u8; 4]) {
        self.year = normalize(year, 0, 99);
        self.month = normalize(month & 0x1f, 1, 12);
        self.day = normalize(day & 0x3f, 1, 31);
        self.weekday = normalize(weekday & 7, 0, 6);
        if self.day > self.days_in_month() {
            self.next_month();
        }
    }

    pub(super) fn write_time(&mut self, [hour, minute, second]: [u8; 3], hour_24: bool) {
        self.hour = if hour_24 {
            normalize(hour & 0x3f, 0, 23)
        } else {
            normalize(hour & 0x3f, 0, 11) + 12 * (hour >> 7)
        };
        self.minute = normalize(minute & 0x7f, 0, 59);
        self.second = second & 0x7f;
    }

    pub(super) const fn hour_byte(self, hour_24: bool) -> u8 {
        let hour = if hour_24 { self.hour } else { self.hour % 12 };
        bcd(hour) | (if self.hour >= 12 { 0x80 } else { 0 })
    }

    pub(super) const fn minute_byte(self) -> u8 {
        bcd(self.minute)
    }

    pub(super) const fn bytes(self, hour_24: bool) -> [u8; 7] {
        [
            bcd(self.year),
            bcd(self.month),
            bcd(self.day),
            self.weekday,
            self.hour_byte(hour_24),
            self.minute_byte(),
            self.second | if self.test { 0x80 } else { 0 },
        ]
    }
}

pub(super) const fn decimal(value: u8) -> Option<u8> {
    let tens = value >> 4;
    let ones = value & 0xf;
    if tens < 10 && ones < 10 {
        Some(10 * tens + ones)
    } else {
        None
    }
}

const fn bcd(value: u8) -> u8 {
    ((value / 10) << 4) | (value % 10)
}

fn normalize(value: u8, min: u8, max: u8) -> u8 {
    decimal(value)
        .filter(|number| (min..=max).contains(number))
        .unwrap_or(min)
}
