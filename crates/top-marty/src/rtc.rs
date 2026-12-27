// SPDX-License-Identifier: MPL-2.0
//! Clock chip on ports `0070h` and `0080h` (quirk 90). The chip itself is
//! `top-msm58321`.

use top_msm58321::{Control, FIRST_COUNT, Msm58321};
pub use top_msm58321::{DIGITS, Kept, Time};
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
    /// What [`Rtc::kept`] gave when the console was last on, and the seconds
    /// since then.
    Kept { chip: Kept, away: u64 },
}

/// The clock's part of the player's files: what the battery kept, and when.
///
/// The bytes are the version; the digits in the order of
/// [`top_msm58321::Register`], one a byte; the divider, two bytes, with the top
/// bit set while the chip is not armed; and the stamp, eight bytes. Numbers are
/// big endian.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeptClock {
    /// [`Rtc::kept`]. It has the running second too: without it a clock would
    /// lose half a second, on average, each time the console is switched off.
    pub chip: Kept,
    /// The stamp of ADR-0069, K2: seconds of UTC since 1970. The machine never
    /// gets it.
    pub stamp: u64,
}

impl KeptClock {
    /// Length of the part.
    pub const SIZE: usize = 1 + DIGITS + 2 + 8;
    const VERSION: u8 = 1;
    const NOT_ARMED: u16 = 0x8000;

    /// Keep the chip's mode and divider when the player supplies a date
    /// instead of resuming the saved time (ADR-0069 S3).
    #[must_use]
    pub fn with_date(self, date: CivilTime) -> Start {
        let mut chip = Msm58321::new();
        chip.put_back(self.chip);
        chip.set_time(date.civil().into());
        Start::Kept {
            chip: chip.kept(),
            away: 0,
        }
    }

    /// The part as bytes.
    #[must_use]
    pub fn encode(&self) -> [u8; Self::SIZE] {
        let Kept {
            digits,
            divider,
            armed,
        } = self.chip;
        let phase = divider | if armed { 0 } else { Self::NOT_ARMED };
        let mut bytes = [Self::VERSION; Self::SIZE];
        bytes[1..=DIGITS].copy_from_slice(&digits);
        bytes[1 + DIGITS..][..2].copy_from_slice(&phase.to_be_bytes());
        bytes[3 + DIGITS..].copy_from_slice(&self.stamp.to_be_bytes());
        bytes
    }

    /// Read what [`Self::encode`] gave. None if the bytes are something else, or
    /// nothing that the chip can hold.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let (&version, rest) = bytes.split_first()?;
        let (&digits, rest) = rest.split_first_chunk::<DIGITS>()?;
        let (&phase, stamp) = rest.split_first_chunk::<2>()?;
        let phase = u16::from_be_bytes(phase);
        let chip = Kept {
            digits,
            divider: phase & !Self::NOT_ARMED,
            armed: phase & Self::NOT_ARMED == 0,
        };
        let stamp = u64::from_be_bytes(stamp.try_into().ok()?);
        (version == Self::VERSION && chip.valid()).then_some(Self { chip, stamp })
    }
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
        match start {
            Start::Date(date) => {
                // Tick 0 is the beginning of a second.
                chip.clock(FIRST_COUNT.into());
                chip.set_time(date.civil().into());
            }
            Start::Kept { chip: kept, away } => {
                chip.put_back(kept);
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

    /// What the battery keeps from here on.
    #[must_use]
    pub fn kept(&self) -> Kept {
        self.chip.kept()
    }

    /// The digits of the chip.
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
