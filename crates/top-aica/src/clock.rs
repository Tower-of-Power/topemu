// SPDX-License-Identifier: MPL-2.0
//! # Real-time clock
//!
//! ## Overview
//!
//! A counter of 32 bits that goes up once per second, from a crystal of its
//! own at 32.768 kHz. A battery keeps it going while the console is off. Only
//! the main processor can access it. Official \[5] §4.2.3.
//!
//! The counter has no date by itself. `KallistiOS` counts from 1950-01-01
//! 00:00:00. Single-source \[2].
//!
//! ## Register map
//!
//! Offsets from `0071_0000`. An access has 32 bits, of which the low 16 count.
//! Official \[5] §4.2.3.1.
//!
//! | Offset | Content |
//! |---|---|
//! | `0` | counter, high half |
//! | `4` | counter, low half |
//! | `8` | bit 0: writes to the counter are allowed; write only |
//!
//! ## Behaviour and quirks
//!
//! 1. A write to the low half clears the fraction of a second. A write to the
//!    high half ends the write permission. Official \[5] §4.2.3.1.
//! 2. A write to the counter without permission does nothing. Official \[5]
//!    §4.2.3.1.
//! 3. The counter runs on from `FFFF_FFFF` to 0, in February 2086. Inferred
//!    from its size; a date after that wraps the same way in [`Clock::set`].
//! 4. The document warns that a read during a count can give a wrong value.
//!    Reads are always consistent here. Not modelled.
//! 5. The permission register reads 0. Inferred, U-5253.
//! 6. A clock whose battery was replaced starts at 0 without permission.
//!    Assumed; the machine sets a date before a program can see it.
//!
//! [`Clock::set`], [`Clock::advance`] and [`Clock::date_writes`] are what a
//! session needs from a clock (ADR-0069). References: see the crate root.

use top_state::Pod;
use top_time::civil::CivilTime;

/// Crystal of the clock in hertz.
pub const CRYSTAL_HZ: u32 = 32_768;
/// Offset of the high half of the counter.
pub const COUNTER_HIGH: u32 = 0;
/// Offset of the low half of the counter.
pub const COUNTER_LOW: u32 = 4;
/// Offset of the write permission.
pub const WRITE_ENABLE: u32 = 8;

/// Seconds from 1950-01-01 to 1970-01-01: 7305 days.
const FROM_1950_TO_1970: u64 = 7305 * 86_400;

/// The clock and its registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Clock {
    #[id(1)]
    seconds: u32,
    /// Crystal cycles since the last whole second.
    #[id(2)]
    #[range(0..32_768)]
    fraction: u32,
    #[id(3)]
    writable: bool,
    #[id(4)]
    date_writes: u32,
}

impl Clock {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            seconds: 0,
            fraction: 0,
            writable: false,
            date_writes: 0,
        }
    }
}

impl Default for Clock {
    fn default() -> Self {
        Self::blank()
    }
}

impl Clock {
    /// Battery-backed part after a power loss. A write permission cannot
    /// survive, and the count of guest writes belongs to the new run.
    #[must_use]
    pub const fn from_battery(seconds: u32, fraction: u32) -> Option<Self> {
        if fraction >= CRYSTAL_HZ {
            return None;
        }
        Some(Self {
            seconds,
            fraction,
            ..Self::blank()
        })
    }

    /// Crystal cycles into the current second.
    #[must_use]
    pub const fn fraction(&self) -> u32 {
        self.fraction
    }

    /// Seconds since 1950-01-01 00:00:00.
    #[must_use]
    pub const fn seconds(&self) -> u32 {
        self.seconds
    }

    /// The date that the console's software reads. `None` before 1970, which
    /// [`CivilTime`] cannot express.
    #[must_use]
    pub fn date(&self) -> Option<CivilTime> {
        let since_1970 = u64::from(self.seconds).checked_sub(FROM_1950_TO_1970)?;
        CivilTime::new(since_1970)
    }

    /// Starts a whole second of `date`. The write permission stays.
    pub fn set(&mut self, date: CivilTime) {
        self.seconds = wrapped(date.seconds() + FROM_1950_TO_1970);
        self.fraction = 0;
    }

    /// Lets whole seconds pass at once.
    pub fn advance(&mut self, seconds: u64) {
        self.seconds = self.seconds.wrapping_add(wrapped(seconds));
    }

    /// Lets crystal cycles pass.
    pub fn run(&mut self, cycles: u64) {
        let hertz = u64::from(CRYSTAL_HZ);
        let part = u64::from(self.fraction) + cycles % hertz;
        self.advance(cycles / hertz + part / hertz);
        self.fraction = wrapped(part % hertz);
    }

    /// How often the program has written a half of the counter. The count
    /// wraps.
    #[must_use]
    pub const fn date_writes(&self) -> u32 {
        self.date_writes
    }

    /// Reads the register at `offset`. `None` when there is none.
    #[must_use]
    pub const fn read(&self, offset: u32) -> Option<u16> {
        let [high_1, high_0, low_1, low_0] = self.seconds.to_be_bytes();
        match offset {
            COUNTER_HIGH => Some(u16::from_be_bytes([high_1, high_0])),
            COUNTER_LOW => Some(u16::from_be_bytes([low_1, low_0])),
            WRITE_ENABLE => Some(0),
            _ => None,
        }
    }

    /// Writes the register at `offset`. Other offsets ignore the write.
    pub fn write(&mut self, offset: u32, value: u16) {
        let value = u32::from(value);
        match offset {
            COUNTER_HIGH if self.writable => {
                self.seconds = self.seconds & 0xFFFF | value << 16;
                self.writable = false;
            }
            COUNTER_LOW if self.writable => {
                self.seconds = self.seconds & 0xFFFF_0000 | value;
                self.fraction = 0;
            }
            WRITE_ENABLE => {
                self.writable = value & 1 != 0;
                return;
            }
            _ => return,
        }
        self.date_writes = self.date_writes.wrapping_add(1);
    }
}

/// The low 32 bits: the counter wraps (quirk 3).
const fn wrapped(seconds: u64) -> u32 {
    (seconds & 0xFFFF_FFFF) as u32
}
