// SPDX-License-Identifier: MPL-2.0
//! # M48T08 timekeeper RAM
//!
//! ## Used in
//!
//! Philips CD-i players, which hold their non-volatile memory and calendar
//! clock in an 8 KB timekeeper RAM of this class (the part per model and
//! its address are [U-4671]). Not wired into a machine yet.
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
//! [`M48t08::tick_second`], driven by emulated time; the session provides
//! the starting date (plan decision D12, KERNEL-GAP 6).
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

/// Binary value of a BCD byte. Digits above 9 are taken at face value
/// (quirk 7).
#[must_use]
pub const fn from_bcd(value: u8) -> u8 {
    (value >> 4) * 10 + (value & 0xf)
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

    /// Advances the counters by one second.
    pub fn advance(&mut self) {
        let (seconds, carry) = bcd_next(self.seconds, 0x00, 0x59);
        self.seconds = seconds & SECONDS_MASK;
        if !carry {
            return;
        }
        let (minutes, carry) = bcd_next(self.minutes, 0x00, 0x59);
        self.minutes = minutes & MINUTES_MASK;
        if !carry {
            return;
        }
        let (hours, carry) = bcd_next(self.hours, 0x00, 0x23);
        self.hours = hours & HOURS_MASK;
        if !carry {
            return;
        }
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
        };
        chip.update_cells();
        chip.put(SECONDS, SECONDS_STOP);
        chip
    }

    /// The whole array, for the battery file.
    #[must_use]
    pub fn contents(&self) -> &[u8] {
        self.ram.bytes()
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

    /// Sets the counters from the session's starting date and updates the
    /// cells unless they are halted.
    pub fn set_counters(&mut self, time: Time) {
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
        if self.stopped() {
            return;
        }
        self.counters.advance();
        if !self.halted() {
            self.update_cells();
        }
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
        let time = self.counters;
        let stop = self.cell(SECONDS) & SECONDS_STOP;
        let test = self.cell(DAY) & DAY_FREQUENCY_TEST;
        self.put(SECONDS, stop | time.seconds);
        self.put(MINUTES, time.minutes);
        self.put(HOURS, time.hours);
        self.put(DAY, test | time.day);
        self.put(DATE, time.date);
        self.put(MONTH, time.month);
        self.put(YEAR, time.year);
    }
}

impl Stateful for M48t08 {
    type Scalars = Time;
    type Config = ();
    const CHUNK: [u8; 4] = *b"M48T";
    const VERSION: u16 = 1;

    fn config(&self) -> &Self::Config {
        &()
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.counters;
    }

    fn load_scalars(&mut self, source: &Self::Scalars) {
        self.counters = *source;
    }

    fn validate(st: &Self::Scalars, (): &Self::Config) -> Result<(), StateError> {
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
