// SPDX-License-Identifier: MPL-2.0
//! # OKI MSM58321 real-time clock and calendar
//!
//! ## Used in
//!
//! Fujitsu FM Towns Marty (`top-marty`, module `rtc`).
//!
//! ## Overview
//!
//! A battery-backed clock and calendar run from a 32768 Hz crystal. It keeps
//! seconds to years and a day of the week as decimal digits, one per 4-bit
//! register, and talks over a 4-bit bidirectional bus: the host puts a
//! register address on the bus and raises ADDRESS WRITE, then raises READ or
//! WRITE. The `BUSY` output pulses low once per second around the moment the
//! digits count. \[1] p. 7.
//!
//! Time arrives through [`Msm58321::clock`], in crystal cycles, and through
//! [`Msm58321::advance`], in seconds for which the console was off. The
//! session gives the starting date with [`Msm58321::set_time`].
//!
//! The chip has no offset adjustment such as a 30-second rounding input; the
//! only adjustment is the divider reset of address D. \[1] p. 8.
//!
//! ## Register map
//!
//! \[1] p. 8. Bit 0 is D0. A bit shown as `-` does not exist: it reads 0 and
//! ignores writes.
//!
//! | Address | Register | D3 | D2 | D1 | D0 | Count |
//! |---|---|---|---|---|---|---|
//! | 0 | seconds units | x | x | x | x | 0–9 |
//! | 1 | seconds tens | - | x | x | x | 0–5 |
//! | 2 | minutes units | x | x | x | x | 0–9 |
//! | 3 | minutes tens | - | x | x | x | 0–5 |
//! | 4 | hours units | x | x | x | x | 0–9 |
//! | 5 | hours tens | 24h | PM | x | x | 0–1 or 0–2 |
//! | 6 | day of week | - | x | x | x | 0–6 |
//! | 7 | day units | x | x | x | x | 0–9 |
//! | 8 | day tens | leap | leap | x | x | 0–3 |
//! | 9 | month units | x | x | x | x | 0–9 |
//! | A | month tens | - | - | - | x | 0–1 |
//! | B | year units | x | x | x | x | 0–9 |
//! | C | year tens | x | x | x | x | 0–9 |
//! | D | divider and `BUSY` reset (with WRITE) | - | - | - | - | — |
//! | E, F | reference signals (with READ) | 1/3600 Hz | 1/60 Hz | 1 Hz | 1024 Hz | — |
//!
//! Leap selection, from day tens D3 and D2: a year is leap when its two
//! digits divided by 4 leave this remainder. \[1] p. 21.
//!
//! | D3 | D2 | Remainder |
//! |---|---|---|
//! | 0 | 0 | 0 (Gregorian years) |
//! | 0 | 1 | 3 |
//! | 1 | 0 | 2 |
//! | 1 | 1 | 1 |
//!
//! One second of the divider, in crystal cycles. A divider value of 0 is a
//! wrap of the last stage. The second column counts from the release of a
//! divider reset with the first ten stages at zero, as in Figure 13: the
//! first pulse needs a whole wrap, then one comes every 32768 cycles.
//! \[1] pp. 14, 15, 18, 20.
//!
//! | Divider | After release | `BUSY` pin | Internal 1 Hz | Event |
//! |---|---|---|---|---|
//! | 4 | 32772 | falls | low | |
//! | 12 | 32780 | low | rises | digits count; reads and writes inhibited |
//! | 16 | 32784 | low | falls | |
//! | 18 | 32786 | rises | low | inhibit ends |
//!
//! ## Behaviour and quirks
//!
//! 1. **Chip selects.** CS1 and CS2 must both be high. Otherwise STOP, TEST,
//!    WRITE, READ, ADDRESS WRITE and the data lines do nothing; the clock and
//!    `BUSY` go on. \[1] pp. 13, 15.
//! 2. **Levels, not edges.** While ADDRESS WRITE is high the address latch
//!    follows the bus. While WRITE is high the addressed digit follows the
//!    bus. \[1] pp. 10, 13, 15.
//! 3. **Data bus.** The outputs are open drain and need pull-ups. A line the
//!    chip does not pull low reads 1 on its own, so [`Msm58321::data`] gives
//!    `0xF` when the chip drives nothing. \[1] p. 15.
//! 4. **`BUSY`.** Open drain, low for 14 cycles (427 us) once per second. The
//!    digits count 8 cycles (244 us) after it falls. It ignores the chip
//!    selects. \[1] pp. 14, 15.
//! 5. **Access while busy.** While the clock counts, reads and writes are
//!    allowed for 244 us after `BUSY` falls and inhibited until it rises. A
//!    WRITE still high when it rises takes effect then. With STOP high there
//!    is no inhibit. \[1] pp. 14, 19, 20. The sheet says so for reads; that
//!    STOP also lifts the write inhibit is `inferred`. Read data in the
//!    inhibited window is not guaranteed; this crate gives the current
//!    digit (`inferred`).
//! 6. **STOP.** While high, the 1 Hz signal is blocked and the digits hold.
//!    The divider and `BUSY` go on. \[1] p. 16, block diagram p. 7. That the
//!    seconds units hold too, that a blocked second is lost, and that the
//!    1 Hz reference output is blocked with the count are `inferred`. The
//!    counters and the reference outputs take the same gated 1 Hz signal and
//!    the count is on its rising edge (block diagram p. 7, p. 14), so STOP
//!    released while the internal pulse is high makes that edge: the digits
//!    count then, with the reference carries. `inferred`.
//! 7. **Divider reset.** While address D is latched and WRITE is high (and
//!    the chip is selected), the last five of the fifteen divider stages and
//!    the `BUSY` circuit are held in reset: `BUSY` stays high and nothing
//!    counts. The first ten stages go on, so the first pulse after release
//!    comes up to 1023 cycles (31.25 ms) sooner than the nominal 32772
//!    cycles to `BUSY` and 32780 to the count. \[1] p. 20. The sheet gives
//!    that tolerance as plus or minus; taking the nominal value as the latest
//!    one is `inferred`.
//! 8. **12 and 24 hours.** D3 of hours tens selects 24-hour form; D2 is PM in
//!    12-hour form, and writing D3 as 1 clears D2. \[1] p. 8. In 12-hour form
//!    this crate counts 00 to 11, AM then PM, and the day carries from 11 PM
//!    (`inferred`). Changing the form converts no digit (`inferred`).
//! 9. **Calendar.** Leap years follow the selection above. \[1] pp. 8, 21.
//!    Month lengths are the usual ones (`inferred`, the sheet calls the
//!    calendar automatic without a table). The day of week counts on its own
//!    with the day. \[1] p. 16.
//! 10. **Reference signals.** With address E or F, READ high and WRITE low,
//!     D0 is a 1024 Hz square wave (positive, 16 cycles high), and D1, D2 and
//!     D3 are active-low pulses of 4 cycles at 1 Hz, once a minute and once
//!     an hour. The pulses line up with the internal 1 Hz pulse and end where
//!     D0 rises. \[1] p. 18. The sheet gives these only with WRITE low; that
//!     all four lines are pulled low while READ and WRITE are both high is
//!     `inferred`.
//! 11. **Out-of-range digits.** The sheet does not say. This crate keeps the
//!     bits written; at the next count a two-digit value at or past its last
//!     one wraps to the first and carries, and a units digit of 9 or more
//!     otherwise goes to 0 and raises the tens. A month outside 1 to 12 has
//!     31 days. `inferred`.
//! 12. **TEST.** A factory input that counts single digits by pulses. \[1]
//!     p. 16. The level is recorded and has no effect.
//! 13. **Battery.** With the console off the clock goes on, as after a chip
//!     select goes low: STOP, WRITE and a divider reset end. \[1] pp. 13, 15.
//!     That the pins are low then is `inferred`; the board decides it.
//! 14. **Not modelled.** Bus setup, hold and access times, and the delays
//!     the sheet asks between STOP rising and each write. \[1] pp. 10–12, 19.
//!
//! ## Known unknowns
//!
//! - 12-hour counting range (00–11 chosen over 12, 1–11), and whether a form
//!   change converts the hours.
//! - Out-of-range digits and months; a day of week written as 7.
//! - Month lengths are assumed.
//! - STOP: whether the seconds units hold, whether a blocked second is
//!   counted later, its effect on the 1 Hz reference and the write inhibit.
//! - Data read in the inhibited window: the sheet gives no value, and this
//!   crate keeps giving the current digit (`inferred`).
//! - TEST pulses are not modelled: the level is recorded and counts nothing.
//! - Exact position of the first pulse after a divider reset inside the
//!   sheet's tolerance.
//! - Bus behaviour with several strobes high at once: this crate latches the
//!   board's levels, not the wired-AND with its own output. During READ with
//!   WRITE high it drives the addressed digit, or all lines low at a
//!   reference address (`inferred`).
//! - Power-on contents: this crate starts at year 00, January 1, 00:00:00,
//!   day of week 0, 24-hour form, leap selection 0, divider at 0.
//!
//! ## References
//!
//! - \[1] OKI Semiconductor, *MSM58321 Real Time Clock/Calendar*, data sheet,
//!   pp. 7–22.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

#[cfg(test)]
mod tests;

use top_state::pod_struct;
use top_time::civil::Civil;

/// Crystal cycles in one second.
pub const CYCLES_PER_SECOND: u16 = 0x8000;

/// Divider value at which `BUSY` falls (quirk 4).
const BUSY_START: u16 = 4;
/// Divider value at which the internal 1 Hz rises and the digits count.
const COUNT: u16 = BUSY_START + 8;
/// Divider value at which the internal 1 Hz falls.
const PULSE_END: u16 = COUNT + 4;
/// Divider value at which `BUSY` rises.
const BUSY_END: u16 = PULSE_END + 2;
/// Cycles of a new chip until its first count. A date set then stays for a
/// whole second.
pub const FIRST_COUNT: u16 = COUNT;
/// The divider stages a reset leaves running (quirk 7).
const FREE_STAGES: u16 = 0x3ff;
/// The divider stage that gives 1024 Hz.
const STAGE_1024_HZ: u16 = 0x10;

/// Levels of the data lines when nothing pulls them low (quirk 3).
pub const BUS_RELEASED: u8 = 0xf;

/// Day-tens bits that select the leap year (D2 and D3).
pub const DAY10_LEAP: u8 = 0b1100;
/// Hours-tens bit for PM in 12-hour form.
pub const HOUR10_PM: u8 = 0b0100;
/// Hours-tens bit for 24-hour form.
pub const HOUR10_24H: u8 = 0b1000;

/// Reference output bits (quirk 10).
pub const REFERENCE_1024_HZ: u8 = 0b0001;
pub const REFERENCE_SECOND: u8 = 0b0010;
pub const REFERENCE_MINUTE: u8 = 0b0100;
pub const REFERENCE_HOUR: u8 = 0b1000;

/// Carries of the last count, for the reference outputs.
const CARRY_MINUTE: u8 = 1;
const CARRY_HOUR: u8 = 2;

/// Number of digit registers, addresses 0 to C.
pub const DIGITS: usize = 13;

const DAY: u64 = 86_400;
/// Two-digit years, leap years and days of the week repeat after 700 years.
/// All four leap selections give 25 leap years in a century.
const CALENDAR: u64 = 7 * 36_525 * DAY;
/// Any digits are a date long before this many seconds (quirk 11).
const SETTLED: u64 = 1000 * DAY;

/// What a latched address selects.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Register {
    Second1,
    Second10,
    Minute1,
    Minute10,
    Hour1,
    Hour10,
    Weekday,
    Day1,
    Day10,
    Month1,
    Month10,
    Year1,
    Year10,
    /// Address D.
    DividerReset,
    /// Addresses E and F.
    Reference,
}

impl Register {
    /// The register at an address; only the low four bits count.
    #[must_use]
    pub const fn at(address: u8) -> Self {
        const MAP: [Register; 16] = [
            Register::Second1,
            Register::Second10,
            Register::Minute1,
            Register::Minute10,
            Register::Hour1,
            Register::Hour10,
            Register::Weekday,
            Register::Day1,
            Register::Day10,
            Register::Month1,
            Register::Month10,
            Register::Year1,
            Register::Year10,
            Register::DividerReset,
            Register::Reference,
            Register::Reference,
        ];
        MAP[(address & 0xf) as usize]
    }

    /// The bits that exist in this register.
    #[must_use]
    pub const fn stored_mask(self) -> u8 {
        match self {
            Self::Second1
            | Self::Minute1
            | Self::Hour1
            | Self::Hour10
            | Self::Day1
            | Self::Day10
            | Self::Month1
            | Self::Year1
            | Self::Year10 => 0xf,
            Self::Second10 | Self::Minute10 | Self::Weekday => 0x7,
            Self::Month10 => 0x1,
            Self::DividerReset | Self::Reference => 0,
        }
    }

    /// What the register keeps of a value. The 24-hour bit clears PM.
    const fn stored(self, value: u8) -> u8 {
        let value = value & self.stored_mask();
        if matches!(self, Self::Hour10) && value & HOUR10_24H != 0 {
            value & !HOUR10_PM
        } else {
            value
        }
    }

    /// The bits that belong to the counted digit, without the selectors.
    const fn digit_mask(self) -> u8 {
        match self {
            Self::Hour10 | Self::Day10 => 0x3,
            Self::Second1
            | Self::Second10
            | Self::Minute1
            | Self::Minute10
            | Self::Hour1
            | Self::Weekday
            | Self::Day1
            | Self::Month1
            | Self::Month10
            | Self::Year1
            | Self::Year10
            | Self::DividerReset
            | Self::Reference => self.stored_mask(),
        }
    }
}

/// Which two-digit years are leap years (register map).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LeapSelect {
    Remainder0,
    Remainder3,
    Remainder2,
    Remainder1,
}

impl LeapSelect {
    /// The selection held by a day-tens register value.
    #[must_use]
    pub const fn from_day10(value: u8) -> Self {
        const MAP: [LeapSelect; 4] = [
            LeapSelect::Remainder0,
            LeapSelect::Remainder3,
            LeapSelect::Remainder2,
            LeapSelect::Remainder1,
        ];
        MAP[((value & DAY10_LEAP) >> 2) as usize]
    }

    /// True when `year`, 0 to 99, is a leap year.
    #[must_use]
    pub const fn is_leap(self, year: u8) -> bool {
        let remainder = match self {
            Self::Remainder0 => 0,
            Self::Remainder3 => 3,
            Self::Remainder2 => 2,
            Self::Remainder1 => 1,
        };
        year % 4 == remainder
    }
}

/// Levels of the control pins; `true` is high.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one independent level per pin"
)]
pub struct Control {
    pub cs1: bool,
    pub cs2: bool,
    pub address_write: bool,
    pub write: bool,
    pub read: bool,
    pub stop: bool,
}

pod_struct!(Control {
    1 => cs1: bool,
    2 => cs2: bool,
    3 => address_write: bool,
    4 => write: bool,
    5 => read: bool,
    6 => stop: bool,
});

impl Control {
    /// Every pin is low.
    pub const LOW: Self = Self {
        cs1: false,
        cs2: false,
        address_write: false,
        write: false,
        read: false,
        stop: false,
    };

    /// True when both chip selects are high (quirk 1).
    #[must_use]
    pub const fn selected(self) -> bool {
        self.cs1 && self.cs2
    }
}

/// A date and time in binary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Time {
    pub second: u8,
    pub minute: u8,
    /// 0 to 23 whatever the form of the chip.
    pub hour: u8,
    /// 0 to 6. The chip gives no meaning to a value.
    pub weekday: u8,
    pub day: u8,
    pub month: u8,
    /// The two year digits.
    pub year: u8,
}

impl From<Civil> for Time {
    /// Of the year, the chip has the last two digits.
    fn from(date: Civil) -> Self {
        Self {
            second: date.second,
            minute: date.minute,
            hour: date.hour,
            weekday: date.weekday,
            day: date.day,
            month: date.month,
            year: (date.year % 100).to_le_bytes()[0],
        }
    }
}

/// What the battery keeps while the console is off, with the pins released
/// (quirk 13). The one-second pulse of quirk 10 follows from the divider, so
/// it goes on. The minute and hour pulses are not in it: one that a power cut
/// interrupts, 122 us long, is lost.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Kept {
    /// Registers 0 to C.
    pub digits: [u8; DIGITS],
    /// Crystal cycles into the running second.
    pub divider: u16,
    /// False from a divider reset until the divider next wraps (quirk 7).
    pub armed: bool,
}

impl Kept {
    /// Whether a chip can hold this: no bit that its registers do not have, and
    /// a divider below a second.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.digits == stored(self.digits) && self.divider < CYCLES_PER_SECOND
    }
}

/// The chip: its digits, latch, pins and divider.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Msm58321 {
    /// Registers 0 to C as they read back.
    digits: [u8; DIGITS],
    /// Address latch.
    address: u8,
    /// Levels the board puts on the data lines.
    bus: u8,
    control: Control,
    test: bool,
    /// The fifteen-stage divider of the crystal.
    divider: u16,
    /// False from a divider reset until the divider next wraps (quirk 7).
    armed: bool,
    carries: u8,
    /// Writes of the guest that loaded a digit.
    date_writes: u64,
}

pod_struct!(Msm58321 {
    1 => digits: [u8; DIGITS],
    2 => address: u8 => 0..16,
    3 => bus: u8 => 0..16,
    4 => control: Control,
    5 => test: bool,
    6 => divider: u16 => 0..0x8000,
    7 => armed: bool,
    8 => carries: u8 => 0..4,
    9 => date_writes: u64,
});

impl Default for Msm58321 {
    fn default() -> Self {
        Self::new()
    }
}

impl Msm58321 {
    /// A chip with all pins low. The power-on contents are a choice; see
    /// the known unknowns.
    #[must_use]
    pub const fn new() -> Self {
        let mut digits = [0; DIGITS];
        digits[Register::Hour10 as usize] = HOUR10_24H;
        digits[Register::Day1 as usize] = 1;
        digits[Register::Month1 as usize] = 1;
        Self {
            digits,
            address: 0,
            bus: BUS_RELEASED,
            control: Control {
                cs1: false,
                cs2: false,
                address_write: false,
                write: false,
                read: false,
                stop: false,
            },
            test: false,
            divider: 0,
            armed: true,
            carries: 0,
            date_writes: 0,
        }
    }

    /// Applies new levels to the control pins.
    pub fn set_control(&mut self, control: Control) {
        let was_stopped = self.stopped();
        let changed = control != self.control;
        self.control = control;
        self.settle(changed);
        // Releasing STOP inside the pulse is a rising edge (quirk 6).
        if was_stopped && !self.stopped() && self.pulse() {
            self.carries = self.count();
        }
    }

    /// The levels of the control pins.
    #[must_use]
    pub const fn control(&self) -> Control {
        self.control
    }

    /// True when the fields are a state that running code can reach, for the
    /// owning machine to check when it loads one.
    #[must_use]
    pub fn valid(&self) -> bool {
        let digits_fit = self.digits == stored(self.digits);
        let latch_follows =
            !(self.control.selected() && self.control.address_write) || self.address == self.bus;
        let reset_held = !self.resetting() || (!self.armed && self.divider <= FREE_STAGES);
        let carries_fit = match self.carries {
            0 => true,
            CARRY_MINUTE => self.armed,
            both => self.armed && both == CARRY_MINUTE | CARRY_HOUR,
        };
        digits_fit
            && self.address < 16
            && self.bus <= BUS_RELEASED
            && self.divider < CYCLES_PER_SECOND
            && latch_follows
            && reset_held
            && carries_fit
    }

    /// Applies the levels the board puts on D0 to D3. A released line is 1.
    pub fn set_data(&mut self, nibble: u8) {
        let bus = nibble & BUS_RELEASED;
        let changed = bus != self.bus;
        self.bus = bus;
        self.settle(changed);
    }

    /// Records the level of the TEST pin (quirk 12).
    pub const fn set_test(&mut self, level: bool) {
        self.test = level;
    }

    /// The recorded level of the TEST pin.
    #[must_use]
    pub const fn test(&self) -> bool {
        self.test
    }

    /// True while the chip drives D0 to D3: selected, with READ high.
    #[must_use]
    pub const fn drives_data(&self) -> bool {
        self.control.selected() && self.control.read
    }

    /// What the chip puts on D0 to D3: a 0 bit pulls the line low, and
    /// [`BUS_RELEASED`] means it drives nothing (quirk 3).
    #[must_use]
    pub const fn data(&self) -> u8 {
        if !self.drives_data() {
            return BUS_RELEASED;
        }
        match self.latched() {
            Register::Second1
            | Register::Second10
            | Register::Minute1
            | Register::Minute10
            | Register::Hour1
            | Register::Hour10
            | Register::Weekday
            | Register::Day1
            | Register::Day10
            | Register::Month1
            | Register::Month10
            | Register::Year1
            | Register::Year10 => self.digits[(self.address & 0xf) as usize],
            Register::DividerReset => 0,
            Register::Reference => {
                if self.control.write {
                    0
                } else {
                    self.reference()
                }
            }
        }
    }

    /// The register the address latch selects.
    #[must_use]
    pub const fn latched(&self) -> Register {
        Register::at(self.address)
    }

    /// True while the `BUSY` output is low (quirk 4).
    #[must_use]
    pub const fn busy(&self) -> bool {
        self.armed && !self.resetting() && self.divider >= BUSY_START && self.divider < BUSY_END
    }

    /// Cycles until [`Msm58321::busy`] changes, or `None` while a divider
    /// reset holds it.
    #[must_use]
    pub fn next_busy_edge(&self) -> Option<u64> {
        if self.resetting() {
            return None;
        }
        let divider = self.divider % CYCLES_PER_SECOND;
        let cycles = if self.armed && divider < BUSY_START {
            BUSY_START - divider
        } else if self.armed && divider < BUSY_END {
            BUSY_END - divider
        } else {
            CYCLES_PER_SECOND - divider + BUSY_START
        };
        Some(u64::from(cycles))
    }

    /// Advances by `cycles` of the 32768 Hz crystal. The work grows with the
    /// seconds covered, not with the cycles.
    pub fn clock(&mut self, mut cycles: u64) {
        // No effect on a valid state; keeps a corrupt one from overflowing.
        self.divider %= CYCLES_PER_SECOND;
        if self.resetting() {
            let free = u64::from(FREE_STAGES) + 1;
            self.divider = low16((u64::from(self.divider) + cycles % free) % free);
            return;
        }
        while cycles != 0 {
            let next = if self.divider < COUNT {
                COUNT
            } else if self.divider < BUSY_END {
                BUSY_END
            } else {
                CYCLES_PER_SECOND
            };
            let distance = u64::from(next - self.divider);
            if cycles < distance {
                self.divider += low16(cycles);
                return;
            }
            cycles -= distance;
            self.divider = next;
            if next == CYCLES_PER_SECOND {
                self.divider = 0;
                self.armed = true;
            } else if self.armed && next == COUNT {
                self.carries = if self.stopped() { 0 } else { self.count() };
            } else if self.armed {
                // A WRITE held through the inhibit takes effect (quirk 5).
                self.load(true);
            }
        }
    }

    /// The date and time the digits show. Out-of-range digits are combined
    /// as they are.
    #[must_use]
    pub const fn time(&self) -> Time {
        let mut hour = self.pair(Register::Hour1, Register::Hour10);
        let tens = self.digit(Register::Hour10);
        if tens & HOUR10_24H == 0 && tens & HOUR10_PM != 0 {
            hour += 12;
        }
        Time {
            second: self.pair(Register::Second1, Register::Second10),
            minute: self.pair(Register::Minute1, Register::Minute10),
            hour,
            weekday: self.digit(Register::Weekday),
            day: self.pair(Register::Day1, Register::Day10),
            month: self.pair(Register::Month1, Register::Month10),
            year: self.pair(Register::Year1, Register::Year10),
        }
    }

    /// Sets the digits from the session's starting date. The 12 or 24-hour
    /// form, the leap selection and the divider stay as they are.
    pub fn set_time(&mut self, time: Time) {
        self.put_pair(Register::Second1, Register::Second10, time.second % 60);
        self.put_pair(Register::Minute1, Register::Minute10, time.minute % 60);
        self.put_hour(time.hour % 24);
        self.digits[Register::Weekday as usize] = time.weekday % 7;
        self.put_pair(Register::Day1, Register::Day10, time.day % 40);
        self.put_pair(Register::Month1, Register::Month10, time.month % 20);
        self.put_pair(Register::Year1, Register::Year10, time.year % 100);
    }

    /// Lets seconds pass with the console off (quirk 13). It ends as if
    /// [`Self::clock`] had counted each of them with all pins low, but takes at
    /// most one step for each day, and a bounded number for any time.
    pub fn advance(&mut self, seconds: u64) {
        if seconds == 0 {
            return;
        }
        let (control, writes) = (self.control, self.date_writes);
        self.set_control(Control::LOW);
        // The first second can still wait for the divider, and the last one
        // leaves the carries.
        self.clock(CYCLES_PER_SECOND.into());
        if let Some(between) = seconds.checked_sub(2) {
            self.count_seconds(if between > SETTLED {
                SETTLED + (between - SETTLED) % CALENDAR
            } else {
                between
            });
            self.clock(CYCLES_PER_SECOND.into());
        }
        // The pins come back. That is no write of the guest.
        self.set_control(control);
        self.date_writes = writes;
    }

    /// Counts seconds. A step goes to the end of the longest unit of time
    /// whose digits and those below it are in range.
    fn count_seconds(&mut self, mut seconds: u64) {
        while seconds != 0 {
            let Time {
                second,
                minute,
                hour,
                ..
            } = self.time();
            let form = self.digit(Register::Hour10) & HOUR10_24H != 0;
            let last_hour = if form { 23 } else { 11 };
            let good = |units, tens, last| self.digit(units) <= 9 && self.pair(units, tens) <= last;
            let mut length = 1;
            let mut place = 0;
            if good(Register::Second1, Register::Second10, 59) {
                (length, place) = (60, u64::from(second));
                if good(Register::Minute1, Register::Minute10, 59) {
                    (length, place) = (3600, place + 60 * u64::from(minute));
                    if good(Register::Hour1, Register::Hour10, last_hour) {
                        (length, place) = (DAY, place + 3600 * u64::from(hour));
                    }
                }
            }
            let quiet = (length - 1 - place).min(seconds);
            if quiet != 0 {
                let [second, minute, hour] =
                    [1, 60, 3600].map(|unit| low16((place + quiet) / unit % 60).to_le_bytes()[0]);
                self.put_pair(Register::Second1, Register::Second10, second);
                if length > 60 {
                    self.put_pair(Register::Minute1, Register::Minute10, minute);
                }
                if length == DAY {
                    self.put_hour(hour);
                }
            }
            seconds -= quiet;
            if seconds != 0 {
                self.count();
                seconds -= 1;
            }
        }
    }

    /// The registers that the battery keeps, 0 to C.
    #[must_use]
    pub const fn registers(&self) -> [u8; DIGITS] {
        self.digits
    }

    /// Puts back what the battery kept. Bits that do not exist are dropped.
    pub fn set_registers(&mut self, registers: [u8; DIGITS]) {
        self.digits = stored(registers);
    }

    /// What the battery keeps from here on.
    #[must_use]
    pub fn kept(&self) -> Kept {
        let mut off = *self;
        off.set_control(Control::LOW);
        Kept {
            digits: off.digits,
            divider: off.divider,
            armed: off.armed,
        }
    }

    /// Puts back what [`Msm58321::kept`] gave, into a chip with its pins low.
    /// Bits that do not exist are dropped.
    pub fn put_back(&mut self, kept: Kept) {
        self.digits = stored(kept.digits);
        self.divider = kept.divider % CYCLES_PER_SECOND;
        self.armed = kept.armed;
        self.carries = 0;
    }

    /// How many times the guest loaded a time or date digit. A digit that
    /// follows the bus while WRITE is high counts at each change of the levels.
    /// The session compares the number with an earlier one (ADR-0069 K3).
    #[must_use]
    pub const fn date_writes(&self) -> u64 {
        self.date_writes
    }

    /// STOP as the chip sees it (quirks 1 and 6).
    const fn stopped(&self) -> bool {
        self.control.selected() && self.control.stop
    }

    /// True while the divider reset is held (quirk 7).
    const fn resetting(&self) -> bool {
        self.control.selected()
            && self.control.write
            && matches!(self.latched(), Register::DividerReset)
    }

    /// True while the internal 1 Hz signal is high.
    const fn pulse(&self) -> bool {
        self.armed && self.divider >= COUNT && self.divider < PULSE_END
    }

    /// True in the window where the clock refuses writes (quirk 5).
    const fn inhibited(&self) -> bool {
        !self.stopped() && self.busy() && self.divider >= COUNT
    }

    /// Acts on the levels now present (quirks 2 and 7).
    fn settle(&mut self, changed: bool) {
        if self.control.selected() && self.control.address_write {
            self.address = self.bus;
        }
        if self.resetting() {
            self.divider &= FREE_STAGES;
            self.armed = false;
            self.carries = 0;
        } else {
            self.load(changed);
        }
    }

    /// Moves the bus into the addressed digit while WRITE allows it. The same
    /// levels again are a new write only if they change the digit.
    fn load(&mut self, changed: bool) {
        if !(self.control.selected() && self.control.write) || self.inhibited() {
            return;
        }
        let register = self.latched();
        match register {
            Register::Second1
            | Register::Second10
            | Register::Minute1
            | Register::Minute10
            | Register::Hour1
            | Register::Hour10
            | Register::Weekday
            | Register::Day1
            | Register::Day10
            | Register::Month1
            | Register::Month10
            | Register::Year1
            | Register::Year10 => {}
            Register::DividerReset | Register::Reference => return,
        }
        let value = register.stored(self.bus);
        let digit = &mut self.digits[(self.address & 0xf) as usize];
        if changed || *digit != value {
            self.date_writes = self.date_writes.wrapping_add(1);
        }
        *digit = value;
    }

    /// Levels of the reference outputs (quirk 10).
    const fn reference(&self) -> u8 {
        let mut levels = REFERENCE_SECOND | REFERENCE_MINUTE | REFERENCE_HOUR;
        if self.divider & STAGE_1024_HZ != 0 {
            levels |= REFERENCE_1024_HZ;
        }
        if self.pulse() && !self.stopped() {
            levels &= !REFERENCE_SECOND;
            if self.carries & CARRY_MINUTE != 0 {
                levels &= !REFERENCE_MINUTE;
            }
            if self.carries & CARRY_HOUR != 0 {
                levels &= !REFERENCE_HOUR;
            }
        }
        levels
    }

    /// Counts one second and returns the carries out of seconds and minutes.
    fn count(&mut self) -> u8 {
        if !self.bump(Register::Second1, Register::Second10, 0, 59) {
            return 0;
        }
        if !self.bump(Register::Minute1, Register::Minute10, 0, 59) {
            return CARRY_MINUTE;
        }
        let tens = self.digit(Register::Hour10);
        if tens & HOUR10_24H != 0 {
            if self.bump(Register::Hour1, Register::Hour10, 0, 23) {
                self.count_day();
            }
        } else if self.bump(Register::Hour1, Register::Hour10, 0, 11) {
            self.digits[Register::Hour10 as usize] ^= HOUR10_PM;
            if tens & HOUR10_PM != 0 {
                self.count_day();
            }
        }
        CARRY_MINUTE | CARRY_HOUR
    }

    /// Counts the day of week and the date (quirk 9).
    fn count_day(&mut self) {
        let weekday = self.digit(Register::Weekday);
        self.digits[Register::Weekday as usize] = if weekday >= 6 { 0 } else { weekday + 1 };
        let year = self.pair(Register::Year1, Register::Year10);
        let leap = LeapSelect::from_day10(self.digit(Register::Day10)).is_leap(year);
        let last = match self.pair(Register::Month1, Register::Month10) {
            2 if leap => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        if self.bump(Register::Day1, Register::Day10, 1, last)
            && self.bump(Register::Month1, Register::Month10, 1, 12)
        {
            self.bump(Register::Year1, Register::Year10, 0, 99);
        }
    }

    /// Counts a two-digit counter and tells whether it wrapped (quirk 11).
    fn bump(&mut self, units: Register, tens: Register, first: u8, last: u8) -> bool {
        let value = self.pair(units, tens);
        let next = if value >= last {
            first
        } else if self.digit(units) >= 9 {
            (value - (self.digit(units) & units.digit_mask())) + 10
        } else {
            value + 1
        };
        self.put_pair(units, tens, next);
        value >= last
    }

    /// Stores an hour from 0 to 23 in the form of the chip.
    fn put_hour(&mut self, mut hour: u8) {
        if self.digit(Register::Hour10) & HOUR10_24H == 0 {
            let pm = if hour >= 12 { HOUR10_PM } else { 0 };
            self.digits[Register::Hour10 as usize] = pm;
            hour %= 12;
        }
        self.put_pair(Register::Hour1, Register::Hour10, hour);
    }

    const fn digit(&self, register: Register) -> u8 {
        self.digits[register as usize]
    }

    const fn pair(&self, units: Register, tens: Register) -> u8 {
        (self.digit(tens) & tens.digit_mask()) * 10 + (self.digit(units) & units.digit_mask())
    }

    /// Stores a value as two digits, keeping the selector bits of the tens.
    fn put_pair(&mut self, units: Register, tens: Register, value: u8) {
        self.digits[units as usize] = value % 10;
        let mask = tens.digit_mask();
        self.digits[tens as usize] = (self.digit(tens) & !mask) | ((value / 10) & mask);
    }
}

/// The digits as their registers keep them.
fn stored(digits: [u8; DIGITS]) -> [u8; DIGITS] {
    let mut address = 0;
    digits.map(|value| {
        address += 1;
        Register::at(address - 1).stored(value)
    })
}

/// The low sixteen bits, for values already known to fit.
const fn low16(value: u64) -> u16 {
    let bytes = value.to_le_bytes();
    u16::from_le_bytes([bytes[0], bytes[1]])
}
