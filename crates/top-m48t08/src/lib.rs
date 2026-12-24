// SPDX-License-Identifier: MPL-2.0
//! # M48T08 timekeeper RAM
//!
//! ## Used in
//!
//! Philips CD-i players, which hold their non-volatile memory and calendar
//! clock in an 8 KB timekeeper RAM of this class (the part per model and
//! its address are [U-4671]). Wired by `top-machine-cdi`.
//!
//! ## Overview
//!
//! An 8 KB battery-backed static RAM whose top eight bytes are clock
//! registers in BCD. The registers are data cells apart from the real clock
//! counters: the chip copies the counters into the cells once per second,
//! and software can halt that copy to read or to set the time. Official
//! \[1] §3.1, §3.2.
//!
//! The chip does not know the time of the host. Seconds arrive through
//! [`M48t08::tick_second`], driven by emulated time. At the start the
//! machine gives a date ([`M48t08::set_date`]) or the seconds that the clock
//! ran while the player was off ([`M48t08::advance`]), as ADR-0069 says.
//!
//! ## Register map
//!
//! Official \[1] Table 5. Bits shown as `0` must be written as zero.
//!
//! | Address | D7 | D6 | D5 | D4 | D3–D0 | Range |
//! |---|---|---|---|---|---|---|
//! | `0x1FF8` control | W | R | S | calibration 4 | calibration 3–0 | — |
//! | `0x1FF9` seconds | ST | tens | tens | tens | units | 00–59 |
//! | `0x1FFA` minutes | 0 | tens | tens | tens | units | 00–59 |
//! | `0x1FFB` hours | 0 | 0 | tens | tens | units | 00–23 |
//! | `0x1FFC` day | 0 | FT | 0 | 0 | 0 and day in D2–D0 | 01–07 |
//! | `0x1FFD` date | 0 | 0 | tens | tens | units | 01–31 |
//! | `0x1FFE` month | 0 | 0 | 0 | tens | units | 01–12 |
//! | `0x1FFF` year | tens | tens | tens | tens | units | 00–99 |
//!
//! ## Behaviour and quirks
//!
//! 1. **Read halt.** While R is 1 the cells are not updated and hold the
//!    time of the moment R was set; the counters keep running. After R
//!    returns to 0 the cells are updated within a second. Official \[1]
//!    §3.1.
//! 2. **Write halt and load.** While W is 1 the cells are not updated. When
//!    W returns to 0 the values of the seven time cells are moved into the
//!    counters and the clock resumes. Official \[1] §3.2.
//! 3. **Stop.** ST = 1 stops the oscillator; ST = 0 starts it within a
//!    second. The part is shipped with ST = 1. Official \[1] §3.3. This
//!    crate reads ST from the seconds cell at each tick and keeps the ST
//!    and FT bits of the cells across updates. Inferred ([U-4674]).
//! 4. **Calibration.** The five low bits of the control register with the
//!    sign bit S change the clock rate by about +4.068 or −2.034 parts per
//!    million per step. Official \[1] §3.4. The value is stored and has no
//!    effect here: one tick is one second of emulated time.
//! 5. **Frequency test.** With FT = 1 the lowest bit of the seconds cell
//!    toggles at 512 Hz. Official \[1] §3.4. Not modelled ([U-4674]).
//! 6. **Calendar.** Month lengths and leap years are not described on the
//!    pages read. This crate uses the usual month lengths and treats a year
//!    divisible by four as a leap year. Inferred ([U-4674]).
//! 7. **Out-of-range values.** What the counters do with digits above 9,
//!    with values outside the ranges, with must-be-zero bits written as 1,
//!    or with a time cell written while W is 0, is not stated ([U-4674]).
//!    This crate stores every written byte, masks the fields when loading
//!    the counters, and lets the next update overwrite a cell written
//!    without W.
//! 8. **Power.** Below the power-fail voltage the part deselects and
//!    protects itself, and it has a power-fail interrupt output. Official
//!    \[1] §2.3, §2.4. Not modelled: the emulated supply does not sag.
//! 9. **Setting a date.** The year is taken modulo 100. The day of the week
//!    counts from 1 on Sunday (`choice`: the chip gives the number no
//!    meaning). A date changes neither ST nor the control register, and like
//!    any update it does not reach halted cells.
//! 10. **The battery image has only the cells.** So that a halt loses no
//!     time, [`M48t08::image`] puts the running counters into halted cells
//!     and leaves R and W set. Software that finds a halt after a power-on
//!     reads the time of the save, and not that of the halt (`choice`).
//! 11. **What a new battery file is for.** Time that only goes on is none
//!     (ADR-0070 C7): [`M48t08::changed_since`] leaves out the digits of the
//!     clock and the halt bits, which software sets at each look at the time.
//!     A date that software writes shows in [`M48t08::date_writes`].
//!
//! ## Known unknowns
//!
//! - [U-4671]: address and part per player model, initial contents.
//! - [U-4674]: calendar rules, flag bits across updates, out-of-range
//!   values, frequency test read-back.
//!
//! ## References
//!
//! - \[1] `STMicroelectronics`, *M48T08, M48T08Y, M48T18: 5 V, 64 Kbit (8 Kb
//!   x 8) TIMEKEEPER SRAM*, Doc ID 2411 rev 11, June 2011.
//!
//! [U-4671]: ../../../docs/unknowns/U-4671-cdi-nvram-address.md
//! [U-4674]: ../../../docs/unknowns/U-4674-cdi-m48t08-clock-details.md

#![no_std]
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, ordered_blocks, pod_struct};
use top_time::civil::CivilTime;

/// Bytes of the memory array, clock cells included.
pub const SIZE: usize = 0x2000;

/// Addresses of the clock cells.
pub const CONTROL: usize = 0x1ff8;
pub const SECONDS: usize = 0x1ff9;
pub const MINUTES: usize = 0x1ffa;
pub const HOURS: usize = 0x1ffb;
pub const DAY: usize = 0x1ffc;
pub const DATE: usize = 0x1ffd;
pub const MONTH: usize = 0x1ffe;
pub const YEAR: usize = 0x1fff;

/// Control register bits.
pub const CONTROL_WRITE: u8 = 0x80;
pub const CONTROL_READ: u8 = 0x40;
pub const CONTROL_SIGN: u8 = 0x20;
pub const CONTROL_CALIBRATION: u8 = 0x1f;

/// Stop bit of the seconds cell and frequency-test bit of the day cell.
pub const SECONDS_STOP: u8 = 0x80;
pub const DAY_FREQUENCY_TEST: u8 = 0x40;

/// Digit masks of the time cells.
pub const SECONDS_MASK: u8 = 0x7f;
pub const MINUTES_MASK: u8 = 0x7f;
pub const HOURS_MASK: u8 = 0x3f;
pub const DAY_MASK: u8 = 0x07;
pub const DATE_MASK: u8 = 0x3f;
pub const MONTH_MASK: u8 = 0x1f;

/// The clock counters, in BCD as the cells show them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Time {
    pub seconds: u8,
    pub minutes: u8,
    pub hours: u8,
    /// Day of the week, 1–7. The chip gives no meaning to a value.
    pub day: u8,
    pub date: u8,
    pub month: u8,
    pub year: u8,
}

pod_struct!(Time {
    1 => seconds: u8,
    2 => minutes: u8,
    3 => hours: u8,
    4 => day: u8,
    5 => date: u8,
    6 => month: u8,
    7 => year: u8,
});

impl Default for Time {
    fn default() -> Self {
        Self::MIDNIGHT
    }
}

/// What the chip holds beside its array.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    pub counters: Time,
    /// Times that the guest loaded the counters (quirk 2). A session tells
    /// from it that the guest set the clock (ADR-0069 K3).
    pub date_writes: u64,
}

pod_struct!(State {
    1 => counters: Time,
    2 => date_writes: u64,
});

impl State {
    /// A part as shipped.
    pub const NEW: Self = Self {
        counters: Time::MIDNIGHT,
        date_writes: 0,
    };
}

/// Binary value of a BCD byte. Digits above 9 are taken at face value
/// (quirk 7).
#[must_use]
pub const fn from_bcd(value: u8) -> u8 {
    (value >> 4) * 10 + (value & 0xf)
}

/// BCD of a value below 100.
const fn to_bcd(value: u8) -> u8 {
    value / 10 * 16 + value % 10
}

/// The next BCD value and whether the field wrapped from `last` to `first`.
const fn bcd_next(value: u8, first: u8, last: u8) -> (u8, bool) {
    if value == last {
        (first, true)
    } else if value & 0xf >= 9 {
        ((value & 0xf0).wrapping_add(0x10), false)
    } else {
        (value.wrapping_add(1), false)
    }
}

/// Days after which date, day of the week and leap years repeat: seven
/// centuries of 100 years with 25 leap days each.
const CALENDAR_DAYS: u64 = 7 * 36_525;

/// Last date of a month, in BCD (quirk 6).
#[must_use]
pub const fn last_date(month: u8, year: u8) -> u8 {
    match from_bcd(month) {
        2 => {
            if from_bcd(year) % 4 == 0 {
                0x29
            } else {
                0x28
            }
        }
        4 | 6 | 9 | 11 => 0x30,
        _ => 0x31,
    }
}

impl Time {
    /// First of January of year 00, midnight, day 1.
    pub const MIDNIGHT: Self = Self {
        seconds: 0,
        minutes: 0,
        hours: 0,
        day: 1,
        date: 1,
        month: 1,
        year: 0,
    };

    /// The date and time of day that the counters show for a civil time
    /// (quirk 9).
    #[must_use]
    pub fn at(now: CivilTime) -> Self {
        let civil = now.civil();
        Self {
            seconds: to_bcd(civil.second),
            minutes: to_bcd(civil.minute),
            hours: to_bcd(civil.hour),
            day: civil.weekday + 1,
            date: to_bcd(civil.day),
            month: to_bcd(civil.month),
            // Two digits.
            year: to_bcd(u8::try_from(civil.year % 100).unwrap_or(0)),
        }
    }

    /// Advances the counters by one second.
    pub const fn advance(&mut self) {
        let (seconds, carry) = bcd_next(self.seconds, 0x00, 0x59);
        self.seconds = seconds & SECONDS_MASK;
        if carry {
            self.next_minute();
        }
    }

    const fn next_minute(&mut self) {
        let (minutes, carry) = bcd_next(self.minutes, 0x00, 0x59);
        self.minutes = minutes & MINUTES_MASK;
        if carry {
            self.next_hour();
        }
    }

    const fn next_hour(&mut self) {
        let (hours, carry) = bcd_next(self.hours, 0x00, 0x23);
        self.hours = hours & HOURS_MASK;
        if carry {
            self.next_day();
        }
    }

    const fn next_day(&mut self) {
        let (day, _) = bcd_next(self.day, 0x01, 0x07);
        self.day = day & DAY_MASK;
        let (date, carry) = bcd_next(self.date, 0x01, last_date(self.month, self.year));
        self.date = date & DATE_MASK;
        if !carry {
            return;
        }
        let (month, carry) = bcd_next(self.month, 0x01, 0x12);
        self.month = month & MONTH_MASK;
        if !carry {
            return;
        }
        let (year, _) = bcd_next(self.year, 0x00, 0x99);
        self.year = year;
    }

    /// The same as [`Self::advance`] once for each second, in the largest
    /// steps that start on a boundary: at most one a day, whatever the
    /// counters hold.
    pub fn advance_by(&mut self, mut seconds: u64) {
        while seconds > 0 {
            let step = match (self.hours, self.minutes, self.seconds) {
                (0, 0, 0) if seconds >= 86_400 => {
                    let mut days = seconds / 86_400;
                    // Values out of range are gone long before one round.
                    if days >= 2 * CALENDAR_DAYS {
                        days = CALENDAR_DAYS + days % CALENDAR_DAYS;
                    }
                    for _ in 0..days {
                        self.next_day();
                    }
                    seconds %= 86_400;
                    continue;
                }
                (_, 0, 0) if seconds >= 3_600 => {
                    self.next_hour();
                    3_600
                }
                (_, _, 0) if seconds >= 60 => {
                    self.next_minute();
                    60
                }
                _ => {
                    self.advance();
                    1
                }
            };
            seconds -= step;
        }
    }
}

/// The array in the save state. Durable: it is the battery file.
const RAM: MemId = MemId {
    path: *b"M48T",
    key: 1,
};

/// The memory array and the clock.
pub struct M48t08 {
    ram: MemBlock,
    counters: Time,
    date_writes: u64,
}

impl Default for M48t08 {
    fn default() -> Self {
        Self::new()
    }
}

impl M48t08 {
    /// A part as shipped: oscillator stopped (quirk 3). The rest of the
    /// array is zero here; the real contents are not specified.
    #[must_use]
    pub fn new() -> Self {
        let mut chip = Self {
            ram: MemBlock::new(RAM, MemClass::Durable, SIZE),
            counters: Time::MIDNIGHT,
            date_writes: 0,
        };
        chip.update_cells();
        chip.put(SECONDS, SECONDS_STOP);
        chip
    }

    /// The whole array, for the battery file (quirk 10).
    #[must_use]
    pub fn image(&self) -> [u8; SIZE] {
        let mut image = [0; SIZE];
        image.copy_from_slice(self.ram.bytes());
        if self.halted() {
            for (cell, value) in self.shown() {
                image[cell] = value;
            }
        }
        image
    }

    /// The part after its supply went and came back. It is the same part, so
    /// the count of date writes goes on.
    #[must_use]
    pub fn power_cycled(&self) -> Self {
        let mut chip = Self::new();
        chip.restore(&self.image());
        chip.date_writes = self.date_writes;
        chip
    }

    /// Whether the battery image says more than an earlier one, apart from
    /// the time (quirk 11).
    #[must_use]
    pub fn changed_since(&self, earlier: &[u8]) -> bool {
        let now = self.image();
        let Some((memory, clock)) = earlier.split_at_checked(CONTROL) else {
            return true;
        };
        let lasting = [
            !(CONTROL_WRITE | CONTROL_READ),
            SECONDS_STOP,
            0,
            0,
            DAY_FREQUENCY_TEST,
            0,
            0,
            0,
        ];
        let mut clocks = now[CONTROL..].iter().zip(clock).zip(lasting);
        now[..CONTROL] != *memory
            || clock.len() != lasting.len()
            || clocks.any(|((now, then), mask)| (now ^ then) & mask != 0)
    }

    /// Replaces the array from a battery file and loads the counters from
    /// its time cells.
    pub fn restore(&mut self, contents: &[u8; SIZE]) {
        let stored = self.ram.write(0, contents);
        debug_assert!(stored);
        self.load_counters();
    }

    /// The counters, which keep running while the cells are halted.
    #[must_use]
    pub const fn counters(&self) -> Time {
        self.counters
    }

    /// Times that the guest loaded the counters.
    #[must_use]
    pub const fn date_writes(&self) -> u64 {
        self.date_writes
    }

    /// Replaces date and time (quirk 9).
    pub fn set_date(&mut self, now: CivilTime) {
        self.set_counters(Time::at(now));
    }

    /// Starts the oscillator, as software does for a new part (quirk 3).
    pub fn start(&mut self) {
        self.put(SECONDS, self.cell(SECONDS) & !SECONDS_STOP);
    }

    /// Goes on by whole seconds, as [`Self::tick_second`] once for each.
    pub fn advance(&mut self, seconds: u64) {
        if self.stopped() {
            return;
        }
        self.counters.advance_by(seconds);
        if !self.halted() {
            self.update_cells();
        }
    }

    fn set_counters(&mut self, time: Time) {
        self.counters = time;
        if !self.halted() {
            self.update_cells();
        }
    }

    /// Reads a byte. The address wraps at the array size.
    #[must_use]
    pub fn read(&self, address: u16) -> u8 {
        self.cell(usize::from(address) & (SIZE - 1))
    }

    /// Writes a byte. Clearing W loads the counters from the time cells
    /// (quirk 2).
    pub fn write(&mut self, address: u16, value: u8) {
        let index = usize::from(address) & (SIZE - 1);
        let was_writing = self.cell(CONTROL) & CONTROL_WRITE != 0;
        self.put(index, value);
        if index == CONTROL && was_writing && value & CONTROL_WRITE == 0 {
            self.load_counters();
            self.date_writes = self.date_writes.wrapping_add(1);
        }
    }

    /// True while R or W halts the update of the cells (quirks 1 and 2).
    #[must_use]
    pub fn halted(&self) -> bool {
        self.cell(CONTROL) & (CONTROL_WRITE | CONTROL_READ) != 0
    }

    /// True while the oscillator is stopped (quirk 3).
    #[must_use]
    pub fn stopped(&self) -> bool {
        self.cell(SECONDS) & SECONDS_STOP != 0
    }

    /// One second of emulated time.
    pub fn tick_second(&mut self) {
        self.advance(1);
    }

    fn cell(&self, index: usize) -> u8 {
        self.ram.bytes()[index & (SIZE - 1)]
    }

    fn put(&mut self, index: usize, value: u8) {
        let stored = self.ram.set(index & (SIZE - 1), value);
        debug_assert!(stored);
    }

    fn load_counters(&mut self) {
        self.counters = Time {
            seconds: self.cell(SECONDS) & SECONDS_MASK,
            minutes: self.cell(MINUTES) & MINUTES_MASK,
            hours: self.cell(HOURS) & HOURS_MASK,
            day: self.cell(DAY) & DAY_MASK,
            date: self.cell(DATE) & DATE_MASK,
            month: self.cell(MONTH) & MONTH_MASK,
            year: self.cell(YEAR),
        };
    }

    fn update_cells(&mut self) {
        for (cell, value) in self.shown() {
            self.put(cell, value);
        }
    }

    /// The time cells as an update writes them (quirk 3).
    fn shown(&self) -> [(usize, u8); 7] {
        let time = self.counters;
        let stop = self.cell(SECONDS) & SECONDS_STOP;
        let test = self.cell(DAY) & DAY_FREQUENCY_TEST;
        [
            (SECONDS, stop | time.seconds),
            (MINUTES, time.minutes),
            (HOURS, time.hours),
            (DAY, test | time.day),
            (DATE, time.date),
            (MONTH, time.month),
            (YEAR, time.year),
        ]
    }
}

impl Stateful for M48t08 {
    type Scalars = State;
    type Config = ();
    const CHUNK: [u8; 4] = *b"M48T";
    const VERSION: u16 = 2;

    fn config(&self) -> &Self::Config {
        &()
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = State {
            counters: self.counters,
            date_writes: self.date_writes,
        };
    }

    fn load_scalars(&mut self, source: &Self::Scalars) {
        self.counters = source.counters;
        self.date_writes = source.date_writes;
    }

    fn validate(st: &Self::Scalars, (): &Self::Config) -> Result<(), StateError> {
        let st = &st.counters;
        let fields = [
            (st.seconds, SECONDS_MASK),
            (st.minutes, MINUTES_MASK),
            (st.hours, HOURS_MASK),
            (st.day, DAY_MASK),
            (st.date, DATE_MASK),
            (st.month, MONTH_MASK),
        ];
        if fields.iter().all(|&(value, mask)| value & !mask == 0) {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    ordered_blocks!(ram => RAM);
}
