// SPDX-License-Identifier: MPL-2.0
//! SH7750 real-time clock (RTC).
//!
//! # Overview
//!
//! **Official · \[2] chapter 11; high unless stated.** A calendar in BCD on a
//! 32.768 kHz crystal of its own, with an alarm, a periodic interrupt and a
//! carry flag that tells a program to read the time again. It is not the
//! console's battery-backed clock.
//!
//! The owner advances the clock in crystal clocks ([`Rtc::advance`]) and may go
//! as far as [`Rtc::clocks_to_event`] says without missing an interrupt.
//!
//! # Register map
//!
//! | Register | Bits | Meaning |
//! |---|---|---|
//! | R64CNT (`FFC80000`) | 6:0 | 1, 2, 4, 8, 16, 32, 64 Hz of the divider, read only |
//! | RSECCNT, RMINCNT, RHRCNT (04, 08, 0C) | 6:0, 6:0, 5:0 | time |
//! | RWKCNT (10) | 2:0 | day of the week, 0 is Sunday |
//! | RDAYCNT, RMONCNT, RYRCNT (14, 18, 1C) | 5:0, 4:0, 15:0 | date, year of four digits |
//! | RSECAR … RMONAR (20–34) | 7 | ENB: this field takes part in the alarm |
//! | | rest | as the counter |
//! | RCR1 (38) | 7, 0 | CF carry, AF alarm |
//! | | 4, 3 | CIE, AIE: interrupt enables |
//! | RCR2 (3C) | 7 | PEF: a period is over |
//! | | 6:4 | period: none, 1/256, 1/64, 1/16, 1/4, 1/2, 1, 2 s |
//! | | 3, 0 | RTCEN crystal runs, START counters run |
//! | | 2, 1 | ADJ round to the minute, RESET divider; both read zero |
//!
//! # Behaviour and quirks
//!
//! 1. **The second counts when the 1 Hz bit goes from 0 to 1** (\[2] §11.2.2).
//!    The first second after a RESET of the divider therefore takes half a
//!    second (**medium**: nothing else in the manual says so).
//! 2. **CF** is set by each second and by a written one; **AF** only by the
//!    alarm. AF comes back at once when it is cleared while the time matches.
//! 3. **The alarm** needs at least one field with ENB; the others are ignored.
//! 4. **ADJ** clears the seconds, adds a minute from 30 on and resets the
//!    divider.
//! 5. **START** stops the calendar only. RTCEN stops everything.
//! 6. **Resets.** Both kinds clear CIE, AIE and the period. A power-on reset
//!    also clears the ENB bits and sets RTCEN and START. The time survives.
//! 7. **Leap years** follow the rule of 4, 100 and 400.
//! 8. **Output clock.** The timers can count half the crystal clock, 16.384
//!    kHz: [`Rtc::advance`] returns its cycles for `Tmu::rtc_clock`.
//!
//! # Known unknowns
//!
//! - CF is also set when R64CNT is read just as it counts. The width of that
//!   moment is not given; it never happens here.
//! - A field outside its range does not count normally. Here it goes to its
//!   first value at the next carry.
//! - Whether ADJ sets CF; it does not here.
//! - The flags are undefined after a reset; they keep their value here.
//!
//! # References
//!
//! See the crate root header: \[2] chapter 11.
use top_state::pod_struct;

use crate::exception::Interrupt;
use crate::intc::Intc;
use crate::peripherals::rtc::{
    R64CNT, RCR1, RCR2, RDAYAR, RDAYCNT, RHRAR, RHRCNT, RMINAR, RMINCNT, RMONAR, RMONCNT, RSECAR,
    RSECCNT, RWKAR, RWKCNT, RYRCNT,
};

/// Crystal clocks in a second.
pub const CRYSTAL_HZ: u32 = 32_768;

const SECOND: usize = 0;
const MINUTE: usize = 1;
const HOUR: usize = 2;
const WEEKDAY: usize = 3;
const DAY: usize = 4;
const MONTH: usize = 5;
/// Fields with an alarm register.
const FIELDS: usize = 6;
/// Implemented bits of the counters.
const FIELD_MASK: [u32; FIELDS] = [0x7F, 0x7F, 0x3F, 0x07, 0x3F, 0x1F];

/// Alarm register: the field takes part.
const ENB: u32 = 1 << 7;

const CF: u32 = 1 << 7;
const CIE: u32 = 1 << 4;
const AIE: u32 = 1 << 3;
const AF: u32 = 1 << 0;

const PEF: u32 = 1 << 7;
const PES: u32 = 0x7 << 4;
const RTCEN: u32 = 1 << 3;
const ADJ: u32 = 1 << 2;
const RESET: u32 = 1 << 1;
const START: u32 = 1 << 0;

/// The divider wraps after the longest period, two seconds.
const DIVIDER_WRAP: u32 = 2 * CRYSTAL_HZ;
/// Divider value, within a second, at which the 1 Hz bit rises.
const CARRY: u32 = CRYSTAL_HZ / 2;

/// The clock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rtc {
    /// Second, minute, hour, day of the week, day and month in BCD.
    time: [u32; FIELDS],
    year: u32,
    alarm: [u32; FIELDS],
    rcr1: u32,
    rcr2: u32,
    /// Crystal clocks modulo two seconds.
    divider: u32,
}
pod_struct!(Rtc {
    1 => time: [u32; FIELDS],
    2 => year: u32 => 0..0x1_0000,
    3 => alarm: [u32; FIELDS],
    4 => rcr1: u32,
    5 => rcr2: u32,
    6 => divider: u32 => 0..DIVIDER_WRAP,
});

/// What an address selects.
enum Register {
    Divider,
    Time(usize),
    Year,
    Alarm(usize),
    Control1,
    Control2,
}

const fn register(address: u32) -> Option<Register> {
    Some(match address {
        R64CNT => Register::Divider,
        RSECCNT => Register::Time(SECOND),
        RMINCNT => Register::Time(MINUTE),
        RHRCNT => Register::Time(HOUR),
        RWKCNT => Register::Time(WEEKDAY),
        RDAYCNT => Register::Time(DAY),
        RMONCNT => Register::Time(MONTH),
        RYRCNT => Register::Year,
        RSECAR => Register::Alarm(SECOND),
        RMINAR => Register::Alarm(MINUTE),
        RHRAR => Register::Alarm(HOUR),
        RWKAR => Register::Alarm(WEEKDAY),
        RDAYAR => Register::Alarm(DAY),
        RMONAR => Register::Alarm(MONTH),
        RCR1 => Register::Control1,
        RCR2 => Register::Control2,
        _ => return None,
    })
}

impl Rtc {
    /// State after a power-on reset. The time is undefined then; the first of
    /// January of year 0 is a deterministic choice.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            time: [0, 0, 0, 0, 1, 1],
            year: 0,
            alarm: [0; FIELDS],
            rcr1: 0,
            rcr2: RTCEN | START,
            divider: 0,
        }
    }

    /// A power-on reset.
    pub const fn reset(&mut self) {
        self.manual_reset();
        self.rcr2 |= RTCEN | START;
        let mut field = 0;
        while field < FIELDS {
            self.alarm[field] &= !ENB;
            field += 1;
        }
    }

    /// A manual reset.
    pub const fn manual_reset(&mut self) {
        self.rcr1 &= !(CIE | AIE);
        self.rcr2 &= !PES;
    }

    /// Reads a register at its P4 address; `None` when there is none.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)] // Registers hold 16 bits.
    pub const fn read(&self, address: u32) -> Option<u16> {
        let Some(register) = register(address) else {
            return None;
        };
        Some(match register {
            Register::Divider => self.divider >> 8 & 0x7F,
            Register::Time(field) => self.time[field],
            Register::Year => self.year,
            Register::Alarm(field) => self.alarm[field],
            Register::Control1 => self.rcr1,
            Register::Control2 => self.rcr2,
        } as u16)
    }

    /// Writes a register at its P4 address. False when there is none.
    pub fn write(&mut self, address: u32, value: u16) -> bool {
        let Some(register) = register(address) else {
            return false;
        };
        let value = u32::from(value);
        match register {
            Register::Divider => {}
            Register::Time(field) => self.time[field] = value & FIELD_MASK[field],
            Register::Year => self.year = value,
            Register::Alarm(field) => self.alarm[field] = value & (FIELD_MASK[field] | ENB),
            Register::Control1 => {
                self.rcr1 = value & (CF | CIE | AIE) | self.rcr1 & value & AF;
            }
            Register::Control2 => {
                self.rcr2 = value & (PEF | PES | RTCEN | START);
                if value & ADJ != 0 {
                    let up = self.time[SECOND] >= 0x30;
                    self.time[SECOND] = 0;
                    if up {
                        self.next_minute();
                    }
                }
                if value & (ADJ | RESET) != 0 {
                    self.divider = 0;
                }
            }
        }
        self.compare();
        true
    }

    /// Sets AF while the fields with ENB match.
    fn compare(&mut self) {
        let mut enabled = false;
        for ((&alarm, &time), mask) in self.alarm.iter().zip(&self.time).zip(FIELD_MASK) {
            if alarm & ENB != 0 {
                enabled = true;
                if alarm & mask != time {
                    return;
                }
            }
        }
        if enabled {
            self.rcr1 |= AF;
        }
    }

    /// Crystal clocks of the period in RCR2, or `None` without one.
    const fn period(&self) -> Option<u32> {
        match (self.rcr2 & PES) >> 4 {
            0 => None,
            1 => Some(CRYSTAL_HZ / 256),
            2 => Some(CRYSTAL_HZ / 64),
            3 => Some(CRYSTAL_HZ / 16),
            4 => Some(CRYSTAL_HZ / 4),
            5 => Some(CRYSTAL_HZ / 2),
            6 => Some(CRYSTAL_HZ),
            _ => Some(2 * CRYSTAL_HZ),
        }
    }

    /// Crystal clocks until the next second.
    const fn until_carry(&self) -> u32 {
        CRYSTAL_HZ - (self.divider + CRYSTAL_HZ - CARRY) % CRYSTAL_HZ
    }

    /// Advances by `clocks` crystal clocks. Returns the cycles of the output
    /// clock in that time.
    pub fn advance(&mut self, clocks: u32) -> u32 {
        if self.rcr2 & RTCEN == 0 {
            return 0;
        }
        if self
            .period()
            .is_some_and(|period| clocks >= period - self.divider % period)
        {
            self.rcr2 |= PEF;
        }
        if self.rcr2 & START != 0 && clocks >= self.until_carry() {
            for _ in 0..=(clocks - self.until_carry()) / CRYSTAL_HZ {
                self.next_second();
                self.compare();
            }
        }
        let cycles = u32::midpoint(clocks, self.divider % 2);
        self.divider = (self.divider + clocks % DIVIDER_WRAP) % DIVIDER_WRAP;
        cycles
    }

    /// Crystal clocks until a flag can raise a new interrupt request, or `None`
    /// when none can.
    #[must_use]
    pub fn clocks_to_event(&self) -> Option<u32> {
        if self.rcr2 & RTCEN == 0 {
            return None;
        }
        let periodic = self
            .period()
            .filter(|_| self.rcr2 & PEF == 0)
            .map(|period| period - self.divider % period);
        let waits = |enable, flag| self.rcr1 & (enable | flag) == enable;
        let second = (self.rcr2 & START != 0 && (waits(CIE, CF) || waits(AIE, AF)))
            .then(|| self.until_carry());
        [periodic, second].into_iter().flatten().min()
    }

    fn next_second(&mut self) {
        self.rcr1 |= CF;
        if self.step(SECOND, 0x59, 0) {
            self.next_minute();
        }
    }

    fn next_minute(&mut self) {
        if !self.step(MINUTE, 0x59, 0) || !self.step(HOUR, 0x23, 0) {
            return;
        }
        self.step(WEEKDAY, 6, 0);
        if self.step(DAY, self.last_day(), 1) && self.step(MONTH, 0x12, 1) {
            self.year = if self.year >= 0x9999 {
                0
            } else {
                next_bcd(self.year)
            };
        }
    }

    /// Counts a field up; past `last` it goes to `first` and carries.
    fn step(&mut self, field: usize, last: u32, first: u32) -> bool {
        let value = &mut self.time[field];
        let carry = *value >= last;
        *value = if carry { first } else { next_bcd(*value) };
        carry
    }

    /// Last day of the current month in BCD.
    const fn last_day(&self) -> u32 {
        match self.time[MONTH] {
            0x02 if leap(self.year) => 0x29,
            0x02 => 0x28,
            0x04 | 0x06 | 0x09 | 0x11 => 0x30,
            _ => 0x31,
        }
    }

    /// Drives the three request lines of the interrupt controller.
    pub const fn drive(&self, intc: &mut Intc) {
        let alarm = AIE | AF;
        let carry = CIE | CF;
        let periodic = self.rcr2 & PES != 0 && self.rcr2 & PEF != 0;
        intc.set_source(Interrupt::RtcAti, self.rcr1 & alarm == alarm);
        intc.set_source(Interrupt::RtcPri, periodic);
        intc.set_source(Interrupt::RtcCui, self.rcr1 & carry == carry);
    }
}

impl Default for Rtc {
    fn default() -> Self {
        Self::new()
    }
}

/// The BCD number after `value`; no digit may be above nine.
const fn next_bcd(value: u32) -> u32 {
    let mut shift = 0;
    while shift < 16 && value >> shift & 0xF >= 9 {
        shift += 4;
    }
    ((value >> shift) + 1) << shift
}

/// True for a leap year, given in BCD.
const fn leap(year: u32) -> bool {
    // A number of two BCD digits is a multiple of four when its value is.
    const fn fourth(digits: u32) -> bool {
        ((digits >> 4 & 0xF) * 10 + (digits & 0xF)) % 4 == 0
    }
    if year.trailing_zeros() >= 8 {
        fourth(year >> 8)
    } else {
        fourth(year)
    }
}
