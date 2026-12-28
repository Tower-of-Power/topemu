// SPDX-License-Identifier: MPL-2.0
//! Command answers, the periodic report and the interrupt factors that go
//! with them. The rules are in the crate header, quirks 1, 2, 6, 8 and 9.

use crate::{CdBlock, CdBlockState, Command, hirq, status};

/// Clock of the periods in this module: 256 x 44,100 Hz.
pub const CLOCK_HZ: u32 = 11_289_600;
/// Period of the report while a disc plays at standard speed: one sector.
pub const PERIOD_STANDARD: u32 = CLOCK_HZ / 75;
/// The same at double speed.
pub const PERIOD_DOUBLE: u32 = CLOCK_HZ / 150;
/// Period in every other state, 16.57 ms. Official \[5] gives "16.7 ms or
/// less"; the value is a reading of \[6].
pub const PERIOD_IDLE: u32 = 187_065;

/// One command sampled at the CR4 strobe. An unimplemented command stays
/// pending with no scheduled answer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Dispatch {
    words: [u16; 4],
    remaining: u32,
}

top_state::pod_struct!(Dispatch {
    1 => words: [u16; 4],
    2 => remaining: u32,
});

impl Dispatch {
    pub(super) const IDLE: Self = Self {
        words: [0; 4],
        remaining: 0,
    };

    pub(super) fn start(words: [u16; 4]) -> Self {
        let remaining = match Command::from_code(words[0].to_be_bytes()[0]) {
            Some(Command::GetStatus | Command::GetHardwareInfo) => 84,
            _ => 0,
        };
        Self { words, remaining }
    }

    pub(super) fn valid(self, waits: bool) -> bool {
        if !waits {
            return self == Self::IDLE;
        }
        let duration = Self::start(self.words).remaining;
        self.remaining <= duration && (duration == 0 || self.remaining != 0)
    }
}

impl CdBlockState {
    /// The time between two reports in the present drive state.
    #[must_use]
    pub const fn report_period(&self) -> u32 {
        match (self.status, self.double_speed) {
            (status::PLAY, true) => PERIOD_DOUBLE,
            (status::PLAY, false) => PERIOD_STANDARD,
            _ => PERIOD_IDLE,
        }
    }
}

impl CdBlock {
    /// Clocks until the next report or command answer.
    #[must_use]
    pub fn next_event(&self) -> u32 {
        match self.state.dispatch.remaining {
            0 => self.next_report(),
            left => left.min(self.next_report()),
        }
    }

    /// Advance both clocks. A coincident report latches SCDQ but cannot
    /// overwrite a command answer, even when the previous CR4 was read.
    pub fn advance(&mut self, clocks: u32) {
        let dispatch = self.state.dispatch;
        if dispatch.remaining == 0 || clocks < dispatch.remaining {
            self.state.dispatch.remaining = dispatch.remaining.saturating_sub(clocks);
            self.advance_report(clocks);
            return;
        }

        self.advance_report(dispatch.remaining);
        match Command::from_code(dispatch.words[0].to_be_bytes()[0]) {
            Some(Command::GetStatus) => self.answer_status(),
            Some(Command::GetHardwareInfo) => {
                self.answer([u16::from(self.state.status) << 8, 2, 0, 0x0600]);
            }
            _ => unreachable!("only implemented commands have a deadline"),
        }
        self.advance_report(clocks - dispatch.remaining);
    }

    /// Advance the periodic report by `clocks` of [`CLOCK_HZ`]. Returns
    /// whether a report was due, which raises SCDQ.
    pub fn advance_report(&mut self, clocks: u32) -> bool {
        let s = &mut self.state;
        let mut left = clocks;
        let mut due = false;
        while left >= s.report_clock {
            left -= s.report_clock;
            s.report_clock = s.report_period();
            due = true;
        }
        s.report_clock -= left;
        if due {
            // An answer stays until the host has read it.
            if s.response_read && !s.command_waits {
                s.response = s.standard_response(status::PERIODIC);
            }
            s.hirq |= hirq::SCDQ;
        }
        due
    }

    /// Clocks to the next report.
    #[must_use]
    pub const fn next_report(&self) -> u32 {
        self.state.report_clock
    }

    /// End the waiting command with these four words.
    pub fn answer(&mut self, words: [u16; 4]) {
        let s = &mut self.state;
        s.response = words;
        s.response_read = false;
        s.command_waits = false;
        s.dispatch = Dispatch::IDLE;
        s.hirq |= hirq::CMOK;
    }

    /// End the waiting command with the status report.
    pub fn answer_status(&mut self) {
        self.answer(self.state.standard_response(0));
    }

    /// Refuse the waiting command: the status report with the reject code.
    pub fn reject(&mut self) {
        let mut words = self.state.standard_response(0);
        words[0] |= u16::from_be_bytes([status::REJECT, 0]);
        self.answer(words);
    }

    /// Raise interrupt factors.
    pub fn raise(&mut self, factors: u16) {
        self.state.hirq |= factors & hirq::ALL;
    }
}
