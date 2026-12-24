// SPDX-License-Identifier: MPL-2.0
//! Clock chip on ports `0070h` and `0080h` (quirk 90). The chip itself is
//! `top-msm58321`.

use top_msm58321::{Control, FIRST_COUNT, Msm58321};
pub use top_msm58321::{DIGITS, Time};
use top_state::{Pod, StateError};
use top_time::civil::CivilTime;

use crate::clock::{RTC_HZ, Rate};

const CRYSTAL: Rate = Rate::new(RTC_HZ, 1);

const READY: u8 = 0x80;

const SELECT: u8 = 0x80;
const READ: u8 = 0x04;
const WRITE: u8 = 0x02;
const ADDRESS_WRITE: u8 = 0x01;

/// What the clock starts from at power-on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// This date. Nothing was kept, or the player wants another date.
    Date(CivilTime),
    /// What [`Rtc::registers`] gave when the console was last on, and the
    /// seconds since then.
    Kept { registers: [u8; DIGITS], away: u64 },
}

/// The clock chip and the two latches that drive its pins.
///
/// Times are grid ticks since power-on. The owner calls [`Self::advance`]
/// before every access and before it saves the state. The chip raises no
/// interrupt, so it never needs a call of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Rtc {
    #[id(1)]
    chip: Msm58321,
    /// Time up to which the clock has counted.
    #[id(2)]
    now: u64,
}

impl Rtc {
    /// The board at power-on.
    #[must_use]
    pub fn new(start: Start) -> Self {
        let mut chip = Msm58321::new();
        // Tick 0 is the beginning of a second.
        chip.clock(FIRST_COUNT.into());
        match start {
            Start::Date(date) => chip.set_time(date.civil().into()),
            Start::Kept { registers, away } => {
                chip.set_registers(registers);
                chip.advance(away);
            }
        }
        chip.set_data(0);
        Self { chip, now: 0 }
    }

    /// A reset of the whole board: the latches release the pins. The clock
    /// goes on. A processor reset does not come here.
    pub fn reset(&mut self) {
        self.chip.set_control(control(0));
        self.chip.set_data(0);
    }

    /// Let time pass until `now`.
    pub fn advance(&mut self, now: u64) {
        self.chip
            .clock(CRYSTAL.periods(now) - CRYSTAL.periods(self.now));
        self.now = now;
    }

    /// The date and time of the clock.
    #[must_use]
    pub const fn time(&self) -> Time {
        self.chip.time()
    }

    /// What the battery keeps.
    #[must_use]
    pub const fn registers(&self) -> [u8; DIGITS] {
        self.chip.registers()
    }

    /// How many times software loaded a digit of the date or time.
    #[must_use]
    pub const fn date_writes(&self) -> u64 {
        self.chip.date_writes()
    }

    /// Read a port. It has no effect on the chip.
    #[must_use]
    pub const fn read(&self, port: u16) -> u8 {
        if port != 0x0070 {
            return 0xff;
        }
        let ready = if self.chip.busy() { 0 } else { READY };
        let data = if self.chip.drives_data() {
            self.chip.data()
        } else {
            0
        };
        ready | data
    }

    /// Write a port.
    pub fn write(&mut self, port: u16, value: u8) {
        match port {
            0x0070 => self.chip.set_data(value),
            0x0080 => self.chip.set_control(control(value)),
            _ => {}
        }
    }

    /// Check a loaded state against the time of the machine that owns it.
    ///
    /// # Errors
    /// No sequence of accesses leads to the state.
    pub fn validate(&self, now: u64) -> Result<(), StateError> {
        // The board has one bit for both chip selects, and STOP and TEST low.
        let pins = self.chip.control();
        let wired = pins.cs1 == pins.cs2 && !pins.stop && !self.chip.test();
        if self.now == now && wired && self.chip.valid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

/// Pins for a value of port `0080h`. One bit drives both chip selects.
const fn control(value: u8) -> Control {
    let selected = value & SELECT != 0;
    Control {
        cs1: selected,
        cs2: selected,
        address_write: value & ADDRESS_WRITE != 0,
        write: value & WRITE != 0,
        read: value & READ != 0,
        stop: false,
    }
}

#[cfg(test)]
mod tests;
