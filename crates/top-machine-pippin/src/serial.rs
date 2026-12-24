// SPDX-License-Identifier: MPL-2.0
//! The serial controller with the `LocalTalk` support beside it (crate notes 31
//! to 34). Nothing is plugged into its two sockets.
//!
//! # Wires
//!
//! ```text
//! block 0x13000   a register every 16 bytes, one byte wide
//!   0, 1 control and data of channel B    2, 3 of channel A
//!   4, 5 enhancement of B and A: bit 4 selects other sources of CTS and DCD
//!   8    access recovery count, 6 bits
//!   9, A start of the abort detector, A and B: bit 0
//!   B    its result: bit 1 A, bit 0 B
//!   0x100 (alone) timer: 8 bits, counts down to zero with PCLK / 4
//! block 0x12000   the older layout: 0 and 4 control and data of B, 2 and 6
//!   of A, 8 and A enhancement of B and A; from 0x60 to 0xFF as above
//! interrupts      0x0F channel A   0x10 channel B
//! DMA channels    4, 5 output and input of A   6, 7 of B
//!   general status bit 5 of 4 and 6: result of the abort detector
//! RTxC            3.6864 MHz, both channels
//! PCLK            3.672 MHz
//! TRxC            nothing (`choice`: the reference gives it the clock of RTxC)
//! ```
//!
//! `reference`: MAME `43299ee9`, `apple/heathrow.cpp` 40-41, 76-97, 152-204,
//! 495-556 and 888-1024, and for the enhancement registers and the older layout
//! `DingusPPC` `82aa59be`, `devices/serial/escc.cpp` 37-42, 77-155 and
//! 415-433, `devices/ioctrl/grandcentral.cpp` 193-203. U-5032 has what they
//! leave open.

use top_pippin::{dma::Channel, dma::Direction, map::Unit};
use top_ppc::Bus;
use top_scc8530::{CHANNEL_A, CHANNEL_B, ClockInput, IP_CHANNEL_A, Scc};
use top_state::Pod;
use top_time::PippinTimebase;

use crate::clock::Clock;

const LINE_HZ: u64 = 3_686_400;
const LINE: Clock = Clock {
    ticks: 336_875,
    clocks: 128,
};
const SYSTEM_HZ: u64 = 3_672_000;
const SYSTEM: Clock = Clock {
    ticks: 134_750,
    clocks: 51,
};
const TIMER: Clock = Clock {
    ticks: 4 * SYSTEM.ticks,
    clocks: SYSTEM.clocks,
};
const _: () = assert!(
    LINE.ticks * LINE_HZ == LINE.clocks * PippinTimebase::TICKS_PER_SECOND
        && SYSTEM.ticks * SYSTEM_HZ == SYSTEM.clocks * PippinTimebase::TICKS_PER_SECOND
);
/// The clock inputs that have a clock.
const INPUTS: [(ClockInput, Clock); 2] =
    [(ClockInput::Receive, LINE), (ClockInput::System, SYSTEM)];

/// Bits of an enhancement register that exist.
const ENHANCEMENT: u8 = 0x10;
const RECOVERY: u8 = 0x3F;

/// What an address selects.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Register {
    Control(usize),
    Data(usize),
    Enhancement(usize),
    Recovery,
    Start(usize),
    Detected,
    Timer,
}

impl Register {
    fn decode(unit: Unit, offset: u32) -> Option<Self> {
        let number = match (unit, offset) {
            (Unit::Serial, 0x100) => return Some(Self::Timer),
            (_, 0x100..) => return None,
            (Unit::SerialCompact, ..0x0C) => [0, 2, 1, 3, 4, 5].as_slice()[(offset >> 1) as usize],
            (Unit::SerialCompact, ..0x60) => return None,
            _ => offset >> 4,
        };
        Some(match number {
            0 => Self::Control(CHANNEL_B),
            1 => Self::Data(CHANNEL_B),
            2 => Self::Control(CHANNEL_A),
            3 => Self::Data(CHANNEL_A),
            4 => Self::Enhancement(CHANNEL_B),
            5 => Self::Enhancement(CHANNEL_A),
            8 => Self::Recovery,
            9 => Self::Start(CHANNEL_A),
            10 => Self::Start(CHANNEL_B),
            11 => Self::Detected,
            _ => return None,
        })
    }
}

/// The chip, the support registers, and how far both have run.
#[derive(Clone, Copy, Pod)]
pub(crate) struct SerialScalars {
    #[id(1)]
    chip: Scc,
    /// Tick up to which the chip has run.
    #[id(2)]
    at: u64,
    #[id(3)]
    enhancement: [u8; 2],
    #[id(4)]
    recovery: u8,
    /// The abort detector of a channel is on.
    #[id(5)]
    start: [bool; 2],
    /// What the timer counts down from, and the tick of that write.
    #[id(6)]
    timer: u8,
    #[id(7)]
    timer_at: u64,
}

impl SerialScalars {
    const fn new() -> Self {
        Self {
            chip: Scc::new(),
            at: 0,
            enhancement: [0; 2],
            recovery: 8,
            start: [false; 2],
            timer: 0,
            timer_at: 0,
        }
    }

    /// Whether the machine can have this state with its clock at tick `now`.
    pub(crate) fn is_valid(&self, now: u64) -> bool {
        let [a, b] = self.enhancement;
        self.chip.is_valid()
            && self.at <= now
            && self.timer_at <= self.at
            && (a | b) & !ENHANCEMENT == 0
            && self.recovery & !RECOVERY == 0
    }

    /// Whether everything before the cut has happened.
    pub(crate) const fn has_reached(&self, cut: u64) -> bool {
        self.at >= cut
    }
}

/// The serial controller.
pub struct Serial {
    unit: SerialScalars,
    /// Tick of the next change that the chip can make on its own, or an
    /// earlier one. It follows from the state.
    next: u64,
}

impl Serial {
    pub(crate) fn new() -> Self {
        let mut serial = Self {
            unit: SerialScalars::new(),
            next: 0,
        };
        serial.plan();
        serial
    }

    #[must_use]
    pub const fn chip(&self) -> &Scc {
        &self.unit.chip
    }

    pub(crate) const fn scalars(&self) -> SerialScalars {
        self.unit
    }

    /// Takes a state that the checks above have passed.
    pub(crate) fn load(&mut self, unit: &SerialScalars) {
        self.unit = *unit;
        self.plan();
    }

    /// The tick of the next change, if it comes by `now`.
    pub(crate) fn due(&self, now: u64) -> Option<u64> {
        (self.next <= now).then_some(self.next)
    }

    fn plan(&mut self) {
        let unit = &self.unit;
        let next = |channel, (input, clock): &(ClockInput, Clock)| {
            let clocks = unit.chip.clocks_to_event(channel, *input)?;
            Some(clock.tick(clock.edges(unit.at) + u64::from(clocks)))
        };
        self.next = [CHANNEL_A, CHANNEL_B]
            .into_iter()
            .flat_map(|channel| INPUTS.iter().filter_map(move |input| next(channel, input)))
            .min()
            // An edge of the present tick is due now.
            .map_or(u64::MAX, |next| next.max(unit.at));
    }

    /// Runs the chip to tick `now`, with no change before it.
    pub(crate) fn run(&mut self, now: u64) {
        if now < self.unit.at {
            return;
        }
        for channel in [CHANNEL_A, CHANNEL_B] {
            for (input, clock) in &INPUTS {
                let clocks = clock.between(self.unit.at, now);
                // Nobody listens.
                self.unit.chip.run(channel, *input, clocks, &mut |_| {});
            }
        }
        self.unit.at = now;
        self.plan();
    }

    /// Reads a register at the tick to which the chip has run. `None` when
    /// there is none.
    pub(crate) fn read(&mut self, unit: Unit, offset: u32) -> Option<u8> {
        let state = &mut self.unit;
        let value = match Register::decode(unit, offset)? {
            Register::Control(channel) => state.chip.read_control(channel),
            Register::Data(channel) => state.chip.read_data(channel),
            Register::Enhancement(channel) => state.enhancement[channel],
            Register::Recovery => state.recovery,
            Register::Start(channel) => state.start[channel].into(),
            Register::Detected => {
                u8::from(state.start[CHANNEL_A]) << 1 | u8::from(state.start[CHANNEL_B])
            }
            Register::Timer => {
                let passed = TIMER.between(state.timer_at, state.at);
                u32::from(state.timer).saturating_sub(passed) as u8
            }
        };
        self.plan();
        Some(value)
    }

    /// Writes a register at the tick to which the chip has run. Returns
    /// `false` when there is none.
    pub(crate) fn write(&mut self, unit: Unit, offset: u32, value: u8) -> bool {
        let Some(register) = Register::decode(unit, offset) else {
            return false;
        };
        let state = &mut self.unit;
        match register {
            Register::Control(channel) => state.chip.write_control(channel, value),
            Register::Data(channel) => state.chip.write_data(channel, value),
            Register::Enhancement(channel) => state.enhancement[channel] = value & ENHANCEMENT,
            Register::Recovery => state.recovery = value & RECOVERY,
            Register::Start(channel) => state.start[channel] = value & 1 != 0,
            Register::Detected => {}
            Register::Timer => (state.timer, state.timer_at) = (value, state.at),
        }
        self.plan();
        true
    }

    /// Whether the output (crate note 33) or the input of a channel asks for a
    /// transfer.
    const fn requests(&self, channel: usize, direction: Direction) -> bool {
        let registers = &self.unit.chip.channels[channel].registers;
        let function = registers[1] & 0xE0;
        match direction {
            Direction::ToDevice => {
                registers[14] & 4 != 0 && self.unit.chip.dtr(channel)
                    || function == 0xC0 && self.unit.chip.request(channel)
            }
            Direction::ToMemory => function == 0xE0 && self.unit.chip.request(channel),
        }
    }

    /// Moves a byte between a channel of the chip and a DMA channel that waits
    /// for it, at tick `now`. Returns `false` when the chip asks for none.
    pub(crate) fn transfer<B: Bus>(
        &mut self,
        now: u64,
        channel: usize,
        direction: Direction,
        dma: &mut Channel,
        bus: &mut B,
    ) -> bool {
        // Every change up to `now` has happened, so the request is up to date.
        if !self.requests(channel, direction) {
            return false;
        }
        self.run(now);
        match direction {
            Direction::ToDevice => {
                if let Some(byte) = dma.take(bus) {
                    self.unit.chip.write_data(channel, byte);
                }
            }
            Direction::ToMemory => {
                let byte = self.unit.chip.read_data(channel);
                dma.put(bus, byte);
            }
        }
        self.plan();
        true
    }

    /// The interrupt line of a channel (crate note 32).
    pub(crate) const fn interrupt(&self, channel: usize) -> bool {
        let shift = if channel == CHANNEL_A {
            IP_CHANNEL_A
        } else {
            0
        };
        self.unit.chip.interrupt() && self.unit.chip.pending() >> shift & 7 != 0
    }

    /// Drives the general status bit of an output channel.
    pub(crate) fn drive_status(&self, channel: usize, dma: &mut Channel) {
        dma.drive_status(5, self.unit.start[channel]);
    }

    /// The reset line of the board, at the tick to which the chip has run.
    pub(crate) fn reset(&mut self) {
        let mut chip = self.unit.chip;
        chip.reset();
        self.unit = SerialScalars {
            chip,
            at: self.unit.at,
            timer_at: self.unit.at,
            ..SerialScalars::new()
        };
        self.plan();
    }
}

#[cfg(test)]
#[path = "serial_tests.rs"]
mod tests;
