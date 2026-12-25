// SPDX-License-Identifier: MPL-2.0
//! Seed and calendar record for the Seiko Instruments S-3511A real-time clock.
//!
//! ## Used in
//!
//! RTC Game Paks composed with [`top_s3511a::S3511a`] in `top_core::gba`.
//! GPIO wiring is described in [`super::gpio`]. \[1]\[2]\[3]
//!
//! ## Overview
//!
//! The S-3511A serial state machine lives in `top-s3511a` and is composed
//! beside `top-cart` inside `top-core/src/gba/` because `tools/arch_lint.py`
//! forbids `chip -> chip` dependencies. This module keeps [`RtcSeed`] for
//! cold start inputs, session trailers, movies and netplay.
//!
//! ## Verified wire command order
//!
//! Pins arrive in time order as `0, 1, 1, 0, C2, C1, C0, RW` (`RW = 1` reads),
//! matching Seiko's S-3511A datasheet directly. \[1]\[2]\[3]\[4]\[5]
//!
//! | Wire arrival (`C2:C1:C0`) | MSB-first byte (W/R) | Seiko datasheet | Old GBA label |
//! |---|---|---|---|
//! | `000` | `60 / 61` | Reset (either dir) | `ForceReset` (0) |
//! | `001` | `62 / 63` | Status (1 byte) | `Control` (4) |
//! | `010` | `64 / 65` | Date/time (7 bytes) | `DateTime` (2) |
//! | `011` | `66 / 67` | Time (3 bytes) | `Time` (6) |
//! | `100` | `68` | INT write (2 bytes) | Unused (1) |
//! | `101` | `6A / 6B` | Unassigned | Unused (5) |
//! | `110` | `6C / 6D` | Factory TEST start | `ForceIRQ` (3) |
//! | `111` | `6E / 6F` | Factory TEST end | `Free` (7) |
//!
//! The earlier GBA table appeared reversed because NanoBoyAdvance and mGBA
//! shift arriving command bits LSB-first into a byte and extract bits 6:4,
//! turning wire order `C2:C1:C0` into `C0:C1:C2`. \[2]\[4] Mesen2 shifts
//! command bits MSB-first and uses Seiko's numbering directly. \[5] The
//! whole-byte reverse heuristic in NanoBoyAdvance (`data >> 4 == 6`) is not
//! used by mGBA, Mesen2 or the datasheet, and is omitted in `top-s3511a`.
//!
//! ## Hour bit 7 (PM flag)
//!
//! Seiko's datasheet sets hour bit 7 from noon in both 12-hour and 24-hour
//! modes and ignores bit 7 on 24-hour writes. Mesen2 matches this in both
//! modes and masks `hour & 0x3F` when decoding BCD digits. \[5]
//! NanoBoyAdvance omits bit 7 in 24-hour mode and folds `+64` pre-BCD in
//! 12-hour mode (`13:xx` -> `65h`), while mGBA omits bit 7 in both modes.
//! \[2]\[4] `top-s3511a` follows the datasheet. [`RtcSeed::calendar_bytes`]
//! keeps the legacy session-trailer encoding while
//! [`RtcSeed::from_calendar_bytes`] accepts both bit 7 and `+64` in 12-hour
//! mode and masks `hour & 0x3F` in 24-hour mode.
//!
//! ## Known unknowns
//!
//! - U-2660 — GBA-vs-datasheet divergences (including command `0x6C`
//!   force-IRQ strobe, single-source GBA behaviour).
//!
//! ## References
//!
//! 1. [GBATEK](https://problemkaputt.de/gbatek.htm#gbacartrealtimeclockrtc),
//!    `gbatek.htm:4316–4376`.
//! 2. [NanoBoyAdvance], `src/nba/src/hw/rom/gpio/rtc.cc:19–239` and
//!    `src/nba/include/nba/rom/gpio/rtc.hh:30–36,56–66,94–103`.
//! 3. [NanoBoyAdvance], `src/platform/core/src/game_db.cc:20–26,42–43,59–68` (RTC boards).
//! 4. [mGBA], `src/gba/cart/gpio.c:159–327` and
//!    `include/mgba/internal/gba/cart/gpio.h:35–48`.
//! 5. [Mesen2], `Core/GBA/Cart/GbaRtc.cpp:25–53,78–235,293–340` and
//!    `Core/GBA/Cart/GbaRtc.h:27–37`.
//!
//! [NanoBoyAdvance]: https://github.com/nba-emu/NanoBoyAdvance/tree/55b5cf0ae3d929582ac5bfd486558173502b8354
//! [Mesen2]: https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2
//! [mGBA]: https://github.com/mgba-emu/mgba/tree/c63a312f61a6e48ba3d10b63aa6e9344f0f7801c

use top_time::civil::CivilTime;

const SECONDS_PER_DAY: u64 = 86_400;
/// Days in 2000 through 2099, after which the two-digit year repeats.
const CENTURY_DAYS: u64 = 36_525;
const MASTER_PER_SECOND: u32 = 16_777_216;
const CONTROL_WRITABLE: u8 = 0x6a;
const CONTROL_24_HOUR: u8 = 0x40;

/// Calendar, control and subsecond phase at power-on. A session captures this
/// from the host before construction; the core never reads a clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RtcSeed {
    /// Years since 2000.
    pub year: u8,
    pub month: u8,
    pub day: u8,
    /// Sunday is zero.
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    /// Writable control bits 1, 3, 5 and 6.
    pub control: u8,
    /// Master cycles already elapsed in the current second.
    pub subsecond: u32,
}

impl Default for RtcSeed {
    fn default() -> Self {
        Self {
            year: 0,
            month: 1,
            day: 1,
            weekday: 6,
            hour: 0,
            minute: 0,
            second: 0,
            control: CONTROL_24_HOUR,
            subsecond: 0,
        }
    }
}

const fn month_days(year: u64, month: u64) -> u64 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 => 29,
        2 => 28,
        _ => 31,
    }
}

fn low_byte(value: u64) -> u8 {
    value.to_le_bytes()[0]
}

const fn bcd(value: u8) -> u8 {
    ((value / 10) << 4) | (value % 10)
}

const fn from_bcd(value: u8) -> Option<u8> {
    if value >> 4 < 10 && value & 0x0f < 10 {
        Some((value >> 4) * 10 + (value & 0x0f))
    } else {
        None
    }
}

impl RtcSeed {
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.year < 100
            && (1..=12).contains(&self.month)
            && self.day >= 1
            && u64::from(self.day) <= month_days(u64::from(self.year), u64::from(self.month))
            && self.weekday < 7
            && self.hour < 24
            && self.minute < 60
            && self.second < 60
            && self.control & !CONTROL_WRITABLE == 0
            && self.subsecond < MASTER_PER_SECOND
    }

    /// The chip as it is after someone set it to `date`. A date before 2000
    /// becomes 2000-01-01 00:00:00, and the year keeps its last two digits.
    #[must_use]
    pub fn from_civil(date: CivilTime) -> Self {
        let date = date.max(CivilTime::Y2000).civil();
        Self {
            year: low_byte(u64::from(date.year % 100)),
            month: date.month,
            day: date.day,
            weekday: date.weekday,
            hour: date.hour,
            minute: date.minute,
            second: date.second,
            ..Self::default()
        }
    }

    /// Seconds since 2000-01-01 00:00:00 in this calendar.
    fn seconds(&self) -> u64 {
        let year = u64::from(self.year);
        let months: u64 = (1..u64::from(self.month))
            .map(|month| month_days(year, month))
            .sum();
        let days = year * 365 + year.div_ceil(4) + months + u64::from(self.day) - 1;
        days * SECONDS_PER_DAY
            + u64::from(self.hour) * 3600
            + u64::from(self.minute) * 60
            + u64::from(self.second)
    }

    /// Replace the calendar with the one at `total` seconds since 2000. The
    /// weekday is supplied because it counts independently of the date.
    fn at_seconds(self, total: u64, weekday: u8) -> Self {
        let days = total / SECONDS_PER_DAY % CENTURY_DAYS;
        let time = total % SECONDS_PER_DAY;
        let mut year = days / 1461 * 4;
        let mut rest = days % 1461;
        if rest >= 366 {
            rest -= 366;
            year += 1 + rest / 365;
            rest %= 365;
        }
        let mut month = 1;
        while rest >= month_days(year, month) {
            rest -= month_days(year, month);
            month += 1;
        }
        Self {
            year: low_byte(year),
            month: low_byte(month),
            day: low_byte(rest + 1),
            weekday,
            hour: low_byte(time / 3600),
            minute: low_byte(time / 60 % 60),
            second: low_byte(time % 60),
            ..self
        }
    }

    /// The calendar after `seconds` of battery time.
    #[must_use]
    pub fn advanced_by(self, seconds: u64) -> Self {
        let from = self.seconds();
        let total = from.saturating_add(seconds);
        let days = total / SECONDS_PER_DAY - from / SECONDS_PER_DAY;
        self.at_seconds(total, low_byte((u64::from(self.weekday) + days % 7) % 7))
    }

    /// The seven BCD bytes of a date/time read, in the selected hour mode.
    #[must_use]
    pub fn calendar_bytes(&self) -> [u8; 7] {
        let hour = if self.control & CONTROL_24_HOUR != 0 {
            self.hour
        } else {
            (self.hour % 12) | if self.hour >= 12 { 64 } else { 0 }
        };
        [
            bcd(self.year),
            bcd(self.month),
            bcd(self.day),
            bcd(self.weekday),
            bcd(hour),
            bcd(self.minute),
            bcd(self.second),
        ]
    }

    /// Decode saved date/time bytes. Returns `None` for an impossible calendar.
    #[must_use]
    pub fn from_calendar_bytes(bytes: [u8; 7], control: u8) -> Option<Self> {
        let [year, month, day, weekday, hour, minute, second] = bytes;
        let control = control & CONTROL_WRITABLE;
        let hour = if control & CONTROL_24_HOUR != 0 {
            from_bcd(hour & 0x3f)?
        } else {
            // Accept the documented bit 7 PM flag and the added-64 form.
            let (value, pm) = if hour & 0x80 != 0 {
                (from_bcd(hour & 0x3f)?, true)
            } else {
                let value = from_bcd(hour)?;
                (value % 64, value >= 64)
            };
            if value >= 12 {
                return None;
            }
            value + if pm { 12 } else { 0 }
        };
        let seed = Self {
            year: from_bcd(year)?,
            month: from_bcd(month)?,
            day: from_bcd(day)?,
            weekday: from_bcd(weekday)?,
            hour,
            minute: from_bcd(minute)?,
            second: from_bcd(second & 0x7f)?,
            control,
            subsecond: 0,
        };
        seed.is_valid().then_some(seed)
    }
}
