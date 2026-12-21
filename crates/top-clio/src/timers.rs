// SPDX-License-Identifier: MPL-2.0
//! The sequential timer stack in the B-clock domain (CLIO §2).

use crate::Clio;
use crate::state::{SLOT_TICKS, TIMER_SLOTS};

const DECREMENT: u8 = 1;
const RELOAD: u8 = 1 << 1;
const CASCADE: u8 = 1 << 2;

impl Clio {
    /// Advances to the end of the current timer slot or slack interval.
    /// Use `advance_b_ticks` when retaining a partial slot matters.
    pub fn step_timer_slot(&mut self) {
        if self.state.timer_slot == TIMER_SLOTS {
            self.start_timer_scan();
            return;
        }

        let timer = self.state.timer_slot;
        self.visit_timer(timer);
        self.state.timer_slot += 1;
        if self.state.timer_slot < TIMER_SLOTS {
            self.state.slot_b_rem = SLOT_TICKS;
        } else if self.state.slack == 0 {
            self.start_timer_scan();
        } else {
            self.state.slot_b_rem = self.state.slack;
        }
    }

    /// Advances the timers by the specified number of 25 MHz B ticks.
    pub fn advance_b_ticks(&mut self, mut ticks: u64) {
        while ticks != 0 && ticks >= u64::from(self.state.slot_b_rem) {
            ticks -= u64::from(self.state.slot_b_rem);
            self.step_timer_slot();
        }
        self.state.slot_b_rem -= u16::try_from(ticks).unwrap_or(u16::MAX);
    }

    /// Returns B ticks until the next timer visit, including any remaining
    /// slack when the scan is between laps.
    #[must_use]
    pub fn ticks_until_next_timer_step(&self) -> u64 {
        let slack = if self.state.timer_slot == TIMER_SLOTS {
            SLOT_TICKS
        } else {
            0
        };
        u64::from(self.state.slot_b_rem + slack)
    }

    /// Whether a timer visit can decrement a programmed count.
    #[must_use]
    pub fn timers_enabled(&self) -> bool {
        self.state
            .timer_ctrl
            .iter()
            .any(|ctrl| ctrl & DECREMENT != 0)
    }

    pub(crate) fn timer_controls(&self, high: bool) -> u32 {
        let start = if high { 8 } else { 0 };
        self.state.timer_ctrl[start..start + 8]
            .iter()
            .rev()
            .fold(0, |word, &nibble| (word << 4) | u32::from(nibble))
    }

    pub(crate) fn write_timer_controls(&mut self, high: bool, set: bool, mut value: u32) {
        let start = if high { 8 } else { 0 };
        for ctrl in &mut self.state.timer_ctrl[start..start + 8] {
            let nibble = value.to_le_bytes()[0] & 0x0f;
            if set {
                *ctrl |= nibble;
            } else {
                *ctrl &= !nibble;
            }
            value >>= 4;
        }
    }

    fn start_timer_scan(&mut self) {
        self.state.timer_slot = 0;
        self.state.slot_b_rem = SLOT_TICKS;
    }

    fn visit_timer(&mut self, timer: u8) {
        if timer == 0 {
            self.state.timer_carry = false;
        }

        let index = usize::from(timer);
        let ctrl = self.state.timer_ctrl[index];
        let decrement = ctrl & DECREMENT != 0 && (ctrl & CASCADE == 0 || self.state.timer_carry);
        if !decrement {
            self.state.timer_carry = false;
            return;
        }
        if self.state.timer_count[index] != 0 {
            self.state.timer_count[index] -= 1;
            self.state.timer_carry = false;
            return;
        }

        self.state.timer_carry = true;
        if ctrl & RELOAD != 0 {
            self.state.timer_count[index] = self.state.timer_reload[index];
        } else {
            self.state.timer_count[index] = u16::MAX;
            self.state.timer_ctrl[index] &= !DECREMENT;
        }
        if timer & 1 != 0 {
            self.raise_int0(1 << (10 - (timer >> 1)));
        }
    }
}
