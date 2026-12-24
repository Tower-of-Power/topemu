// SPDX-License-Identifier: MPL-2.0
use top_state::Pod;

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

    const fn days_in_month(self) -> u8 {
        match self.month {
            4 | 6 | 9 | 11 => 30,
            2 if self.year % 4 == 0 => 29,
            2 => 28,
            _ => 31,
        }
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

const fn decimal(value: u8) -> Option<u8> {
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
