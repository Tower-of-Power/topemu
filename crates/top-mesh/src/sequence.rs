// SPDX-License-Identifier: MPL-2.0
//! The commands of the sequence register.

use top_scsi::bus::{ScsiBus, ScsiPhase};
use top_state::Pod;

use crate::{Lines, Mesh, error, exception};

const DMA: u8 = 0x80;
const TARGET_MODE: u8 = 0x40;
const ASSERT_ATN: u8 = 0x20;

const ARBITRATE: u8 = 1;
const SELECT: u8 = 2;
const COMMAND: u8 = 3;
const STATUS: u8 = 4;
const DATA_OUT: u8 = 5;
const DATA_IN: u8 = 6;
const MESSAGE_OUT: u8 = 7;
const MESSAGE_IN: u8 = 8;
const BUS_FREE: u8 = 9;
const RESET: u8 = 14;
const EMPTY_FIFO: u8 = 15;

/// Clocks to win a free bus.
pub const ARBITRATION: u32 = 180;
/// Clocks from the answer of a target to the end of the selection.
pub const SELECTION: u32 = 100;
/// Clocks for a byte with its handshake.
pub const BYTE: u32 = 10;
/// Clocks in a unit of the selection time-out.
pub const TIME_OUT_UNIT: u32 = 500_000;
/// The time-out that zero stands for (reference \[2]).
const DEFAULT_TIME_OUT: u32 = 25;

/// Where the running command is.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum Step {
    Idle = 0,
    /// Arbitration waits until nobody is on the bus.
    AwaitFree = 1,
    /// Arbitration is under way.
    Arbitrate = 2,
    /// SEL is asserted and no target has answered.
    Select = 3,
    /// A target has answered.
    Answered = 4,
    /// A transfer waits for the target, or for a byte or room in the FIFO.
    Transfer = 5,
    /// A byte crosses the bus.
    Byte = 6,
    /// All bytes of an input are in the FIFO and DMA has not taken them yet.
    Drain = 7,
    /// The bus free command waits for the target.
    Release = 8,
}

impl Step {
    pub const fn is_idle(self) -> bool {
        matches!(self, Self::Idle)
    }

    /// The most clocks that the step takes, 0 if it takes no time.
    pub const fn longest(self) -> u32 {
        match self {
            Self::Arbitrate => ARBITRATION,
            Self::Select => u8::MAX as u32 * TIME_OUT_UNIT,
            Self::Answered => SELECTION,
            Self::Byte => BYTE,
            _ => 0,
        }
    }

    pub const fn moves_data(self) -> bool {
        matches!(self, Self::Transfer | Self::Byte | Self::Drain)
    }

    /// Whether the command in the sequence register has this step.
    pub const fn is_valid(self, sequence: u8) -> bool {
        let command = sequence & 15;
        match self {
            Self::Idle => true,
            Self::AwaitFree | Self::Arbitrate => command == ARBITRATE,
            Self::Select | Self::Answered => command == SELECT,
            Self::Transfer | Self::Byte => is_transfer(command),
            Self::Drain => sequence & DMA != 0 && is_transfer(command) && !is_output(command),
            Self::Release => command == BUS_FREE,
        }
    }
}

const fn is_transfer(command: u8) -> bool {
    matches!(command, COMMAND..=MESSAGE_IN)
}

const fn is_output(command: u8) -> bool {
    matches!(command, COMMAND | DATA_OUT | MESSAGE_OUT)
}

impl Mesh {
    /// The last command is a transfer with DMA. DMA can still empty the FIFO
    /// after it has ended.
    pub(crate) const fn has_dma(&self) -> bool {
        self.sequence & DMA != 0 && is_transfer(self.sequence & 15)
    }

    /// The last command is an input.
    pub(crate) const fn input(&self) -> bool {
        is_transfer(self.sequence & 15) && !is_output(self.sequence & 15)
    }

    /// An output runs.
    pub(crate) const fn output(&self) -> bool {
        self.step.moves_data() && is_output(self.sequence & 15)
    }

    const fn phase(&self) -> ScsiPhase {
        match self.sequence & 15 {
            COMMAND => ScsiPhase::Command,
            STATUS => ScsiPhase::Status,
            DATA_OUT => ScsiPhase::DataOut,
            DATA_IN => ScsiPhase::DataIn,
            MESSAGE_OUT => ScsiPhase::MessageOut,
            _ => ScsiPhase::MessageIn,
        }
    }

    /// Ends the running command without a report.
    pub(crate) const fn stop(&mut self) {
        self.step = Step::Idle;
        self.timer = 0;
    }

    const fn finish(&mut self) {
        self.stop();
        self.done = true;
    }

    const fn fail(&mut self, exception: u8, error: u8) {
        self.finish();
        self.exception |= exception;
        self.error |= error;
    }

    const fn begin(&mut self, step: Step, clocks: u32) {
        self.step = step;
        self.timer = clocks;
    }

    /// A write to the sequence register.
    pub(crate) fn command(&mut self, value: u8, bus: &mut impl ScsiBus) {
        let command = value & 15;
        if command == RESET {
            self.start_over(bus);
            self.sequence = value;
            return;
        }
        if self.exception | self.error != 0 {
            self.error |= error::SEQUENCE;
            return;
        }
        self.stop();
        self.sequence = value;
        self.done = false;
        if value & TARGET_MODE != 0 {
            return self.fail(0, error::SEQUENCE);
        }
        let atn = value & ASSERT_ATN != 0;
        match command {
            ARBITRATE => self.step = Step::AwaitFree,
            SELECT => {
                let units = match self.time_out {
                    0 => DEFAULT_TIME_OUT,
                    units => units.into(),
                };
                self.begin(Step::Select, units * TIME_OUT_UNIT);
                self.lines = Lines {
                    bsy: false,
                    sel: true,
                    atn,
                    ack: false,
                    drives: true,
                    data: 1 << self.source | 1 << self.destination,
                };
                self.drive(bus);
            }
            COMMAND..=MESSAGE_IN => {
                self.step = Step::Transfer;
                if self.count == 0 {
                    self.count = 0x1_0000;
                }
                if is_output(command) {
                    self.count = self.count.saturating_sub(self.held.into());
                }
                self.let_go(atn, bus);
            }
            BUS_FREE => {
                self.step = Step::Release;
                self.let_go(atn, bus);
            }
            EMPTY_FIFO => (self.held, self.fifo) = (0, [0; crate::FIFO_BYTES]),
            // Command 0, and the switches for parity and reselection.
            _ => {}
        }
        self.settle(bus);
    }

    /// The reset command. What the program has set up for the bus stays.
    fn start_over(&mut self, bus: &mut impl ScsiBus) {
        *self = Self {
            source: self.source,
            destination: self.destination,
            synchronous: self.synchronous,
            time_out: self.time_out,
            manual: self.manual,
            done: true,
            ..Self::new(self.chip_id)
        };
        self.drive(bus);
    }

    /// Releases ACK and the data lines, with ATN as the command says.
    fn let_go(&mut self, atn: bool, bus: &mut impl ScsiBus) {
        self.lines = Lines { atn, ..Lines::FREE };
        self.drive(bus);
    }

    /// Clocks until the controller does something on its own.
    #[must_use]
    pub const fn clocks_to_event(&self) -> Option<u32> {
        if self.step.longest() != 0 {
            Some(self.timer)
        } else {
            None
        }
    }

    /// Advances the controller. Call it with 0 clocks after the target has
    /// changed its lines by itself.
    pub fn run(&mut self, mut clocks: u32, bus: &mut impl ScsiBus) {
        self.settle(bus);
        while let Some(due) = self.clocks_to_event() {
            if due > clocks {
                self.timer = due - clocks;
                return;
            }
            clocks -= due;
            self.timer = 0;
            self.expire(bus);
            self.settle(bus);
        }
    }

    /// Goes on as far as the bus and the FIFO allow without time.
    pub(crate) fn settle(&mut self, bus: &impl ScsiBus) {
        let target = bus.target();
        let busy = target.phase != ScsiPhase::BusFree;
        if self.connected && !busy {
            self.connected = false;
            self.lines = Lines::FREE;
            if self.step == Step::Release {
                self.finish();
            } else {
                self.fail(0, error::DISCONNECTED);
            }
            return;
        }
        match self.step {
            Step::AwaitFree if !busy => self.begin(Step::Arbitrate, ARBITRATION),
            Step::Select if busy => self.begin(Step::Answered, SELECTION),
            Step::Release if !busy => self.finish(),
            Step::Release if target.req => self.fail(exception::PHASE, 0),
            Step::Drain if self.held == 0 => self.finish(),
            Step::Transfer => self.transfer(target.req, target.phase),
            _ => {}
        }
    }

    fn transfer(&mut self, req: bool, phase: ScsiPhase) {
        let output = self.output();
        if self.count == 0 && (!output || self.held == 0) {
            // Of an input, only when the program has cleared the count.
            return self.complete();
        }
        if !req {
            return;
        }
        if phase != self.phase() {
            return self.fail(exception::PHASE, 0);
        }
        let ready = if output {
            self.held != 0
        } else {
            usize::from(self.held) < crate::FIFO_BYTES
        };
        if ready {
            self.begin(Step::Byte, BYTE);
        }
    }

    /// The time of a step is over.
    fn expire(&mut self, bus: &mut impl ScsiBus) {
        match self.step {
            Step::Arbitrate => {
                self.lines.bsy = true;
                self.finish();
            }
            Step::Select => {
                self.lines = Lines::FREE;
                self.drive(bus);
                self.fail(exception::TIME_OUT, 0);
            }
            Step::Answered => {
                self.connected = true;
                self.finish();
                self.let_go(self.lines.atn, bus);
            }
            Step::Byte => self.byte(bus),
            Step::Idle | Step::AwaitFree | Step::Transfer | Step::Drain | Step::Release => {}
        }
    }

    /// The last byte of a transfer is through.
    const fn complete(&mut self) {
        if self.has_dma() && self.input() && self.held != 0 {
            self.begin(Step::Drain, 0);
        } else {
            self.finish();
        }
    }

    /// Moves a byte and acknowledges it, if the target still asks for it and
    /// the program has not touched the count or the FIFO.
    fn byte(&mut self, bus: &mut impl ScsiBus) {
        let target = bus.target();
        self.step = Step::Transfer;
        self.transfer(target.req, target.phase);
        if self.step != Step::Byte {
            return;
        }
        self.timer = 0;
        let output = self.output();
        if output {
            self.lines.data = self.pull().unwrap_or_default();
            self.lines.drives = true;
        } else {
            self.push(target.data.unwrap_or(0xFF));
            self.count -= 1;
        }
        self.lines.ack = true;
        self.drive(bus);
        if self.count == 0 && (!output || self.held == 0) {
            self.complete();
        } else {
            self.step = Step::Transfer;
            self.let_go(self.lines.atn, bus);
        }
    }
}
