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
//! Time arrives only through [`Msm58321::clock`], in crystal cycles. The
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
//! 13. **Not modelled.** Bus setup, hold and access times, and the delays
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
const DIGITS: usize = 13;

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
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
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
        }
    }

    /// Applies new levels to the control pins.
    pub fn set_control(&mut self, control: Control) {
        let was_stopped = self.stopped();
        self.control = control;
        self.settle();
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
        let digits_fit = (0u8..)
            .zip(self.digits)
            .all(|(address, value)| value & !Register::at(address).stored_mask() == 0);
        let form = HOUR10_24H | HOUR10_PM;
        let latch_follows =
            !(self.control.selected() && self.control.address_write) || self.address == self.bus;
        let reset_held = !self.resetting() || (!self.armed && self.divider <= FREE_STAGES);
        let carries_fit = match self.carries {
            0 => true,
            CARRY_MINUTE => self.armed,
            both => self.armed && both == CARRY_MINUTE | CARRY_HOUR,
        };
        digits_fit
            && self.digit(Register::Hour10) & form != form
            && self.address < 16
            && self.bus <= BUS_RELEASED
            && self.divider < CYCLES_PER_SECOND
            && latch_follows
            && reset_held
            && carries_fit
    }

    /// Applies the levels the board puts on D0 to D3. A released line is 1.
    pub fn set_data(&mut self, nibble: u8) {
        self.bus = nibble & BUS_RELEASED;
        self.settle();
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
                self.load();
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
        let mut hour = time.hour % 24;
        if self.digit(Register::Hour10) & HOUR10_24H == 0 {
            let pm = if hour >= 12 { HOUR10_PM } else { 0 };
            self.digits[Register::Hour10 as usize] = pm;
            hour %= 12;
        }
        self.put_pair(Register::Hour1, Register::Hour10, hour);
        self.digits[Register::Weekday as usize] = time.weekday % 7;
        self.put_pair(Register::Day1, Register::Day10, time.day % 40);
        self.put_pair(Register::Month1, Register::Month10, time.month % 20);
        self.put_pair(Register::Year1, Register::Year10, time.year % 100);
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
    fn settle(&mut self) {
        if self.control.selected() && self.control.address_write {
            self.address = self.bus;
        }
        if self.resetting() {
            self.divider &= FREE_STAGES;
            self.armed = false;
            self.carries = 0;
        } else {
            self.load();
        }
    }

    /// Moves the bus into the addressed digit while WRITE allows it.
    fn load(&mut self) {
        if !(self.control.selected() && self.control.write) || self.inhibited() {
            return;
        }
        let register = self.latched();
        let mut value = self.bus & register.stored_mask();
        match register {
            Register::Hour10 => {
                if value & HOUR10_24H != 0 {
                    value &= !HOUR10_PM;
                }
            }
            Register::Second1
            | Register::Second10
            | Register::Minute1
            | Register::Minute10
            | Register::Hour1
            | Register::Weekday
            | Register::Day1
            | Register::Day10
            | Register::Month1
            | Register::Month10
            | Register::Year1
            | Register::Year10 => {}
            Register::DividerReset | Register::Reference => return,
        }
        self.digits[(self.address & 0xf) as usize] = value;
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

/// The low sixteen bits, for values already known to fit.
const fn low16(value: u64) -> u16 {
    let bytes = value.to_le_bytes();
    u16::from_le_bytes([bytes[0], bytes[1]])
}
