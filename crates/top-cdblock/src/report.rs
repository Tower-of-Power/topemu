// SPDX-License-Identifier: MPL-2.0
//! Command answers, the periodic report and the interrupt factors that go
//! with them. The rules are in the crate header, quirks 1, 2, 6 and 8–22.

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

/// Time to EFLS and again from EFLS to worker availability (quirk 10).
const ABORT_PHASE: u32 = 60;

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
            Some(
                Command::GetStatus
                | Command::InitializeSystem
                | Command::ChangeDirectory
                | Command::GetFileSystemScope
                | Command::GetFileInfo
                | Command::ReadFile
                | Command::GetToc
                | Command::GetSessionInfo
                | Command::Authenticate
                | Command::IsAuthenticated
                | Command::SetFilterMode
                | Command::SetFilterRange
                | Command::SetDeviceConnection
                | Command::GetDeviceConnection
                | Command::GetBufferSize
                | Command::GetSectorNumber
                | Command::GetSectorData
                | Command::GetThenDeleteSectorData
                | Command::DeleteSectorData
                | Command::Play
                | Command::Seek
                | Command::GetHardwareInfo
                | Command::EndDataTransfer
                | Command::GetCopyError
                | Command::ResetSelector
                | Command::SetSectorLength
                | Command::AbortFile,
            ) => 84,
            _ => 0,
        };
        Self { words, remaining }
    }

    pub(super) fn upgrade_v3(self, waits: bool) -> Self {
        // v3 kept these requests pending even across host rewrites.
        if waits
            && self.remaining == 0
            && matches!(
                Command::from_code(self.words[0].to_be_bytes()[0]),
                Some(Command::EndDataTransfer | Command::GetCopyError | Command::AbortFile)
            )
        {
            Self::start(self.words)
        } else {
            self
        }
    }

    pub(super) fn upgrade_v4(self, waits: bool) -> Self {
        if waits
            && self.remaining == 0
            && matches!(
                Command::from_code(self.words[0].to_be_bytes()[0]),
                Some(Command::ResetSelector | Command::SetSectorLength)
            )
        {
            Self::start(self.words)
        } else {
            self
        }
    }

    pub(super) fn upgrade_pending(self, waits: bool) -> Self {
        if waits && self.remaining == 0 {
            Self::start(self.words)
        } else {
            self
        }
    }

    fn valid(self, waits: bool, occupied: bool) -> bool {
        if !waits {
            return self == Self::IDLE;
        }
        let duration = Self::start(self.words).remaining;
        if occupied || duration == 0 {
            self.remaining == duration
        } else {
            (1..=duration).contains(&self.remaining)
        }
    }
}

impl CdBlockState {
    pub(super) fn valid_command(&self) -> bool {
        let resetting = self.selector_reset.remaining != 0;
        self.selector_reset.valid()
            && self.abort_clock <= 2 * ABORT_PHASE
            && (!resetting || self.abort_clock == 0)
            && self.dispatch.valid(
                self.command_waits,
                resetting || self.abort_clock != 0 || self.drive.delay != 0,
            )
    }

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
    /// Clocks until the next report, command answer or worker transition.
    #[must_use]
    pub fn next_event(&self) -> u32 {
        let left = match self.state.abort_clock {
            0 if self.state.selector_reset.remaining != 0 => self.state.selector_reset.remaining,
            0 if self.state.drive.delay != 0 => self.state.drive.delay,
            0 => self.state.dispatch.remaining,
            n if n > ABORT_PHASE => n - ABORT_PHASE,
            n => n,
        };
        let left = match (left, self.state.drive.ticks) {
            (0, d) => d,
            (n, 0) => n,
            (n, d) => n.min(d),
        };
        if left == 0 {
            self.next_report()
        } else {
            left.min(self.next_report())
        }
    }

    /// The report runs alongside the command processor. A coincident
    /// report latches SCDQ but cannot overwrite an answer.
    pub fn advance(&mut self, mut clocks: u32) {
        while clocks != 0 {
            let step = clocks.min(self.next_event());
            clocks -= step;
            self.advance_report(step);
            let delayed = self.state.drive.delay != 0;
            self.advance_drive(step);
            if self.state.abort_clock != 0 {
                self.state.abort_clock -= step;
                if self.state.abort_clock == ABORT_PHASE {
                    self.raise(hirq::EFLS);
                }
            } else if self.state.selector_reset.remaining != 0 {
                self.advance_selector_reset(step);
            } else if delayed {
                self.delayed_factor(step);
            } else if self.state.dispatch.remaining != 0 {
                self.state.dispatch.remaining -= step;
                if self.state.dispatch.remaining == 0 {
                    self.complete_command();
                }
            }
        }
    }

    fn complete_command(&mut self) {
        if self.checking() {
            return self.answer([0xffff; 4]);
        }
        match Command::from_code(self.state.dispatch.words[0].to_be_bytes()[0]) {
            Some(Command::GetStatus) => self.answer_status(),
            Some(Command::GetHardwareInfo) => {
                self.answer([u16::from(self.state.status) << 8, 2, 0, 0x0600]);
            }
            Some(Command::EndDataTransfer) => {
                self.finish_read();
            }
            Some(Command::ResetSelector) => self.reset_selector(self.state.dispatch.words),
            Some(Command::SetSectorLength) => self.set_sector_lengths(self.state.dispatch.words),
            Some(Command::GetCopyError) => {
                self.answer([u16::from(self.state.status) << 8, 0, 0, 0]);
            }
            Some(Command::AbortFile) => {
                self.answer_status();
                self.abort_read();
                self.state.abort_clock = 2 * ABORT_PHASE;
            }
            Some(cmd) => self.drive_command(cmd, self.state.dispatch.words),
            None => unreachable!("only implemented commands have a deadline"),
        }
    }

    /// Advance the periodic report by `clocks` of [`CLOCK_HZ`]. Returns
    /// whether a report was due, which raises SCDQ.
    pub fn advance_report(&mut self, clocks: u32) -> bool {
        let checking = self.checking();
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
                s.response = if checking {
                    [0x20ff, 0xffff, 0xffff, 0xffff]
                } else {
                    s.standard_response(status::PERIODIC)
                };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrading_a_pending_request_retimes_only_previously_unanswered_commands() {
        for code in [0x0600, 0x6700, 0x7500] {
            let words = [code, 1, 2, 3];
            let pending = Dispatch {
                words,
                remaining: 0,
            };
            assert_eq!(
                pending.upgrade_v3(true),
                Dispatch {
                    words,
                    remaining: 84
                }
            );
            assert_eq!(pending.upgrade_v3(false), pending);
        }
        for code in [0x48FC, 0x6002] {
            let words = [code, 0x0300, 0, 0];
            let pending = Dispatch {
                words,
                remaining: 0,
            };
            assert_eq!(
                pending.upgrade_v4(true),
                Dispatch {
                    words,
                    remaining: 84
                }
            );
            assert_eq!(pending.upgrade_v4(false), pending);
        }
        let query = Dispatch {
            words: [0x0100, 0, 0, 0],
            remaining: 19,
        };
        assert_eq!(query.upgrade_v3(true), query);
        assert_eq!(query.upgrade_pending(true), query);
        let toc = Dispatch {
            words: [0x0200, 0, 0, 0],
            remaining: 0,
        };
        assert_eq!(toc.upgrade_pending(true).remaining, 84);
        assert_eq!(toc.upgrade_pending(false), toc);
        assert!(!query.valid(true, true));
        assert!(!Dispatch::IDLE.upgrade_v3(true).valid(true, false));
    }
}
