// SPDX-License-Identifier: MPL-2.0
//! The 386SX as a processor of [`crate::step`].

use top_i386::{Bus, Cpu, Event, LONGEST_STEP, Port, Purpose, Reply};
use top_marty::clock;

use crate::step::{self, Answer, Attempt, Board, Processor};

/// A call of the processor on its bus. The methods of [`Bus`] say what each
/// one means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Read memory.
    Read {
        address: u32,
        word: bool,
        purpose: Purpose,
    },
    /// Write memory.
    Write {
        address: u32,
        value: u16,
        word: bool,
        purpose: Purpose,
    },
    /// Read a port.
    PortIn { port: u32, word: bool },
    /// Write a port.
    PortOut { port: u32, value: u16, word: bool },
    /// Whether the processor gives the bus away from now on.
    Hold { allowed: bool },
    /// One of the two cycles of an interrupt acknowledge.
    Acknowledge { second: bool },
}

impl step::Access for Access {
    /// Bit 0 is the width, the hold or the second cycle, bits 1 and 2 are the
    /// purpose, and the bits from 4 on are the method.
    fn kind(self) -> u8 {
        let (method, purpose, flag) = match self {
            Self::Read { word, purpose, .. } => (1, Some(purpose), word),
            Self::Write { word, purpose, .. } => (2, Some(purpose), word),
            Self::PortIn { word, .. } => (3, None, word),
            Self::PortOut { word, .. } => (4, None, word),
            Self::Hold { allowed } => (5, None, allowed),
            Self::Acknowledge { second } => (6, None, second),
        };
        let purpose = match purpose {
            None | Some(Purpose::Fetch) => 0,
            Some(Purpose::Data) => 1,
            Some(Purpose::System) => 2,
        };
        method << 4 | purpose << 1 | u8::from(flag)
    }
}

impl From<Answer> for Reply {
    fn from(Answer { value, wait }: Answer) -> Self {
        Self { value, wait }
    }
}

impl<B: Board<Access>> Bus for Attempt<'_, B> {
    fn read(&mut self, address: u32, word: bool, purpose: Purpose, clock: u32) -> Reply {
        self.read_linear(address, None, word, purpose, clock)
    }

    fn read_linear(
        &mut self,
        address: u32,
        linear: Option<u32>,
        word: bool,
        purpose: Purpose,
        clock: u32,
    ) -> Reply {
        let access = Access::Read {
            address,
            word,
            purpose,
        };
        self.call_linear(access, linear, clock).into()
    }

    fn write(&mut self, address: u32, value: u16, word: bool, purpose: Purpose, clock: u32) -> u32 {
        self.write_linear(address, None, value, word, purpose, clock)
    }

    fn write_linear(
        &mut self,
        address: u32,
        linear: Option<u32>,
        value: u16,
        word: bool,
        purpose: Purpose,
        clock: u32,
    ) -> u32 {
        let access = Access::Write {
            address,
            value,
            word,
            purpose,
        };
        self.call_linear(access, linear, clock).wait
    }

    fn port_in(&mut self, port: u32, word: bool, clock: u32) -> Reply {
        self.call(Access::PortIn { port, word }, clock).into()
    }

    fn port_out(&mut self, port: u32, value: u16, word: bool, clock: u32) -> u32 {
        self.call(Access::PortOut { port, value, word }, clock).wait
    }

    fn hold_allowed(&mut self, allowed: bool, clock: u32) {
        self.call(Access::Hold { allowed }, clock);
    }

    fn interrupt_acknowledge(&mut self, second: bool, clock: u32) -> Reply {
        self.call(Access::Acknowledge { second }, clock).into()
    }
}

impl Processor for Cpu {
    type Access = Access;
    type Event = Event;
    const CLOCK: u64 = clock::CPU;
    const LONGEST_STEP: usize = LONGEST_STEP;

    fn step<B: Board<Access>>(
        &mut self,
        level: bool,
        attempt: &mut Attempt<'_, B>,
    ) -> (Event, u32) {
        let mut port = Port::new(attempt);
        let event = Self::step(self, &mut port, level);
        (event, port.clock())
    }

    fn rest(&mut self, clocks: u32) {
        Self::rest(self, clocks);
    }
}

#[cfg(test)]
mod tests;
