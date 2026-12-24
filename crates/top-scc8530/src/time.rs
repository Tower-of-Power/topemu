// SPDX-License-Identifier: MPL-2.0
//! The passing of time: baud rate generator and transmitter.

use crate::channel::{BaudRate, Channel, PHASE_ABORT, PHASE_CHECK, PHASE_IDLE};
use crate::{Scc, Sent};

/// A clock input of the chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClockInput {
    /// `PCLK`, the same for both channels.
    System,
    /// `RTxC` of the channel.
    Receive,
    /// `TRxC` of the channel.
    Transmit,
}

/// Where the transmit clock comes from.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Source {
    Input(ClockInput),
    Baud,
    Nothing,
}

impl BaudRate {
    /// Passes `clocks` with a period of `period`. Returns how often the
    /// counter reached zero and how many output cycles began.
    fn advance(&mut self, clocks: u32, period: u32) -> (u32, u32) {
        if clocks < self.left {
            self.left -= clocks;
            return (0, 0);
        }
        let rest = clocks - self.left;
        let passes = 1 + rest / period;
        self.left = period - rest % period;
        let cycles = passes / 2 + (passes & u32::from(!self.high));
        self.high ^= passes % 2 != 0;
        (passes, cycles)
    }

    /// Clocks until `cycles` output cycles have begun.
    fn clocks_to(self, cycles: u32, period: u32) -> u32 {
        let passes = u64::from(cycles) * 2 - u64::from(!self.high);
        let clocks = u64::from(self.left) + (passes - 1) * u64::from(period);
        u32::try_from(clocks).unwrap_or(u32::MAX)
    }
}

impl Channel {
    fn baud_period(&self) -> u32 {
        u32::from(u16::from_le_bytes([self.registers[12], self.registers[13]])) + 2
    }

    /// The input that drives the baud rate generator, if it runs.
    fn baud_input(&self) -> Option<ClockInput> {
        match self.registers[14] & 3 {
            1 => Some(ClockInput::Receive),
            3 => Some(ClockInput::System),
            _ => None,
        }
    }

    fn transmit_source(&self) -> Source {
        match (self.registers[11] >> 3) & 3 {
            0 => Source::Input(ClockInput::Receive),
            1 => Source::Input(ClockInput::Transmit),
            2 => Source::Baud,
            _ if !self.phase_loop.enabled => Source::Nothing,
            _ if self.phase_loop.from_baud => Source::Baud,
            _ => Source::Input(ClockInput::Receive),
        }
    }

    fn run(&mut self, input: ClockInput, clocks: u32, sink: &mut impl FnMut(Sent)) {
        let mut cycles = 0;
        if self.baud_input() == Some(input) {
            let period = self.baud_period();
            let (passes, begun) = self.baud.advance(clocks, period);
            cycles = begun;
            if passes > 0 {
                self.zero_count();
            }
        }
        let mut left = match self.transmit_source() {
            Source::Input(source) if source == input => clocks,
            Source::Baud => cycles,
            _ => 0,
        };
        while left > 0 && self.transmitter.phase != PHASE_IDLE {
            if left < self.transmitter.left {
                self.transmitter.left -= left;
                return;
            }
            left -= self.transmitter.left;
            self.leave_line(sink);
        }
    }

    fn leave_line(&mut self, sink: &mut impl FnMut(Sent)) {
        let sent = match self.transmitter.phase {
            // Underrun: abort instead of the check sum, if selected.
            PHASE_CHECK if self.registers[10] & 0x04 == 0 => Sent::EndOfFrame,
            PHASE_CHECK | PHASE_ABORT => Sent::Abort,
            _ => Sent::Data(self.transmitter.shift),
        };
        self.finish_phase();
        if self.loops_back() {
            if let Sent::Data(data) = sent {
                self.arrive(data, 0);
            }
        }
        sink(sent);
    }

    fn clocks_to_event(&self, input: ClockInput) -> Option<u32> {
        let baud = (self.baud_input() == Some(input)).then(|| self.baud_period());
        let zero_count = baud
            .filter(|_| self.registers[15] & crate::RR0_ZERO_COUNT != 0)
            .map(|_| self.baud.left);
        let sent = if self.transmitter.phase == PHASE_IDLE {
            None
        } else {
            match self.transmit_source() {
                Source::Input(source) if source == input => Some(self.transmitter.left),
                Source::Baud => {
                    baud.map(|period| self.baud.clocks_to(self.transmitter.left, period))
                }
                _ => None,
            }
        };
        match (zero_count, sent) {
            (Some(left), Some(right)) => Some(left.min(right)),
            (left, right) => left.or(right),
        }
    }
}

impl Scc {
    /// Passes `clocks` periods of one clock input of one channel. `sink`
    /// gets what leaves the transmitter. A caller that needs the moment of
    /// an event stops at [`Scc::clocks_to_event`].
    pub fn run(
        &mut self,
        channel: usize,
        input: ClockInput,
        clocks: u32,
        sink: &mut impl FnMut(Sent),
    ) {
        self.channels[channel & 1].run(input, clocks, sink);
    }

    /// Periods of one clock input until the first one that can change an
    /// interrupt or send something, if nothing touches the chip before.
    /// Nothing if this input has no such effect now.
    #[must_use]
    pub fn clocks_to_event(&self, channel: usize, input: ClockInput) -> Option<u32> {
        self.channels[channel & 1].clocks_to_event(input)
    }
}
