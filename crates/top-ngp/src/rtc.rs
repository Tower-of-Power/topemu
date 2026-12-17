// SPDX-License-Identifier: MPL-2.0
//! Pocket battery calendar. See MCU §§20–21 and ADR-0019 RTC lifecycle.
//! Live registers and a free-running divider are single-source (ares).
//! Calendar carries and control readback are provisional (U-1321).
//! The composition that owns the calendar lives in `top-core::ngp` (ADR-0019).
use crate::TICKS_PER_SECOND;
use top_state::{MemBlock, Pod, StateError, Stateful};

/// The BOOTIO1 fixed seed is Saturday, 2000-01-01. No host clock in the board.
pub const FIXED: [u8; 7] = [0, 1, 1, 0, 0, 0, 6];

#[derive(Clone, Copy, Pod)]
pub struct Rtc {
    #[id(1)]
    control: u8,
    #[id(2)]
    fields: [u8; 7],
    // Relative to the machine cut this encodes both the 375-tick crystal
    // phase and the 32768-edge divider, even in STOP and with run clear.
    #[id(3)]
    pub next: u64,
}

impl Rtc {
    #[must_use]
    pub fn new(fields: [u8; 7]) -> Self {
        Self {
            control: 1,
            fields,
            next: TICKS_PER_SECOND,
        }
    }
    #[must_use]
    pub fn read(self, addr: u8) -> u8 {
        if addr == 0x90 {
            self.control
        } else {
            self.fields[usize::from(addr - 0x91)]
        }
    }
    pub fn write(&mut self, addr: u8, value: u8) {
        if addr == 0x90 {
            self.control = value;
        } else {
            self.fields[usize::from(addr - 0x91)] = value;
        }
    }
    pub fn second(&mut self) {
        self.next = self.next.saturating_add(TICKS_PER_SECOND);
        if self.control & 1 == 0 {
            return;
        }
        let [year, month, day, hour, minute, second, phase] = &mut self.fields;
        if !carry(second, 0x59, 0) || !carry(minute, 0x59, 0) || !carry(hour, 0x23, 0) {
            return;
        }
        *phase = (*phase & 0xf0) | (((*phase & 15) + 1) % 7);
        let last = month_end(*month, *phase);
        if carry(day, last, 1) && carry(month, 0x12, 1) {
            carry(year, 0x99, 0);
            *phase = (*phase & 15) | (phase.wrapping_add(16) & 0x30);
        }
    }
}

// Validate the host input only. Guest code can write fields individually,
// including temporarily invalid dates, and state must preserve those bytes.
#[must_use]
pub fn valid_seed(fields: [u8; 7]) -> bool {
    let [year, month, day, hour, minute, second, phase] = fields;
    fields[..6].iter().all(|b| b & 15 <= 9)
        && year <= 0x99
        && (1..=0x12).contains(&month)
        && (1..=month_end(month, phase)).contains(&day)
        && hour <= 0x23
        && minute <= 0x59
        && second <= 0x59
        && phase >> 4 < 4
        && phase & 15 < 7
}

fn month_end(month: u8, phase: u8) -> u8 {
    match month {
        2 if phase >> 4 == 0 => 0x29,
        2 => 0x28,
        4 | 6 | 9 | 0x11 => 0x30,
        _ => 0x31,
    }
}

fn carry(field: &mut u8, last: u8, first: u8) -> bool {
    if *field == last {
        *field = first;
        true
    } else {
        *field = field.wrapping_add(if *field & 15 == 9 { 7 } else { 1 });
        false
    }
}

impl Stateful for Rtc {
    type Scalars = Self;
    type Config = ();
    const CHUNK: [u8; 4] = *b"NRTC";
    const VERSION: u16 = 1;
    fn config(&self) -> &() {
        &()
    }
    fn save_scalars(&self, out: &mut Self) {
        *out = *self;
    }
    fn load_scalars(&mut self, src: &Self) {
        *self = *src;
    }
    fn validate(s: &Self, (): &()) -> Result<(), StateError> {
        if s.next == 0 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_validation_checks_each_field() {
        let leap = [0x12, 2, 0x29, 0x23, 0x59, 0x59, 3];
        assert!(valid_seed(FIXED));
        assert!(valid_seed(leap));
        // Each case changes one field of a valid leap-day seed. A leap counter
        // of 1 makes 29 February invalid, which is why field 6 fails.
        for (field, invalid) in [
            (0, 0x1a),
            (1, 0x13),
            (2, 0x30),
            (3, 0x24),
            (4, 0x60),
            (5, 0x5c),
            (6, 0x13),
        ] {
            let mut bad = leap;
            bad[field] = invalid;
            assert!(!valid_seed(bad), "field {field}");
        }
    }

    #[test]
    fn new_calendar_is_running_and_due_after_one_second() {
        let rtc = Rtc::new(FIXED);
        assert_eq!(rtc.next, TICKS_PER_SECOND);
        assert_eq!(rtc.read(0x90), 1);
        assert_eq!(rtc.read(0x97), 6);
    }

    #[test]
    fn second_advances_the_deadline_and_the_bcd_seconds() {
        let mut rtc = Rtc::new(FIXED);
        rtc.second();
        assert_eq!(rtc.next, 2 * TICKS_PER_SECOND);
        assert_eq!(rtc.read(0x96), 1);
        rtc.write(0x96, 9);
        rtc.second();
        assert_eq!(rtc.read(0x96), 0x10);
    }

    #[test]
    fn leap_day_rolls_into_march_and_advances_the_weekday() {
        let mut rtc = Rtc::new([0x12, 2, 0x29, 0x23, 0x59, 0x59, 3]);
        rtc.second();
        assert_eq!((rtc.read(0x92), rtc.read(0x93), rtc.read(0x97)), (3, 1, 4));
    }

    #[test]
    fn year_end_carries_and_the_leap_counter_advances() {
        let mut rtc = Rtc::new(FIXED);
        for (addr, value) in [0x90, 0x91, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97]
            .into_iter()
            .zip([1, 0x99, 0x12, 0x31, 0x23, 0x59, 0x59, 0x36])
        {
            rtc.write(addr, value);
        }
        rtc.second();
        let fields = [0x91, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97].map(|a| rtc.read(a));
        assert_eq!(fields, [0, 1, 1, 0, 0, 0, 0]);
    }

    #[test]
    fn a_clear_run_bit_holds_the_fields_but_keeps_the_divider_running() {
        let mut rtc = Rtc::new(FIXED);
        rtc.write(0x90, 0);
        rtc.second();
        assert_eq!(rtc.read(0x96), 0);
        assert_eq!(rtc.next, 2 * TICKS_PER_SECOND);
    }

    #[test]
    fn state_validation_rejects_a_zero_deadline() {
        let mut rtc = Rtc::new(FIXED);
        assert_eq!(Rtc::validate(&rtc, &()), Ok(()));
        rtc.next = 0;
        assert_eq!(Rtc::validate(&rtc, &()), Err(StateError::InvalidScalar));
    }
}
