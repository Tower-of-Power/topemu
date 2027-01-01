// SPDX-License-Identifier: MPL-2.0
//! The commands, and how they go through the phases of the bus.

use top_scsi::bus::{ScsiBus, ScsiPhase, ScsiTarget};
use top_state::Pod;

use crate::{FIFO_BYTES, Lines, Wd33c93, register};

const ONE_BYTE: u8 = 0x80;

const RESET: u8 = 0x00;
const ABORT: u8 = 0x01;
const ASSERT_ATN: u8 = 0x02;
const NEGATE_ACK: u8 = 0x03;
const DISCONNECT: u8 = 0x04;
const SELECT_ATN: u8 = 0x06;
const SELECT: u8 = 0x07;
const SELECT_ATN_TRANSFER: u8 = 0x08;
const SELECT_TRANSFER: u8 = 0x09;
const TRANSFER: u8 = 0x20;

/// Values of the status register. `TRANSFERRED`, `TRANSFER_ABORTED`,
/// `UNEXPECTED` and `SERVICE` get a phase in the low bits.
mod status {
    pub const RESET: u8 = 0x00;
    pub const RESET_ADVANCED: u8 = 0x01;
    pub const SELECTED: u8 = 0x11;
    pub const DONE: u8 = 0x16;
    pub const TRANSFERRED: u8 = 0x18;
    pub const PAUSED: u8 = 0x20;
    pub const SELECTION_ABORTED: u8 = 0x22;
    pub const TRANSFER_ABORTED: u8 = 0x28;
    pub const INVALID: u8 = 0x40;
    pub const LOST: u8 = 0x41;
    pub const TIME_OUT: u8 = 0x42;
    pub const UNEXPECTED: u8 = 0x48;
    pub const DISCONNECTED: u8 = 0x85;
    pub const SERVICE: u8 = 0x88;
}

/// Values of the command phase register.
mod phase {
    pub const START: u8 = 0x00;
    pub const SELECTED: u8 = 0x10;
    pub const IDENTIFIED: u8 = 0x20;
    pub const COMMAND: u8 = 0x30;
    pub const DATA: core::ops::RangeInclusive<u8> = 0x41..=0x45;
    pub const DATA_DONE: u8 = 0x46;
    pub const STATUS: u8 = 0x50;
    pub const COMPLETE: u8 = 0x60;
}

/// Advanced features, in the own ID.
const ADVANCED: u8 = 0x08;
/// Report the end of a command with the disconnection, in the control register.
const END_WITH_DISCONNECTION: u8 = 0x08;
/// The target may reselect, in the source ID.
const RESELECTION: u8 = 0x80;
const IDENTIFY: u8 = 0x80;
const IDENTIFY_DISCONNECTION: u8 = 0x40;
const COMMAND_COMPLETE: u8 = 0x00;
const COMMAND_BLOCK_BYTES: u8 = register::TARGET_STATUS - register::COMMAND_BLOCK;

/// Clocks to win a free bus.
pub const ARBITRATION: u32 = 42;
/// Clocks from the answer of a target to the end of the selection.
pub const SELECTION: u32 = 10;
/// Clocks for a byte with its handshake.
pub const BYTE: u32 = 4;
/// Clocks in a unit of the selection time-out.
pub const TIME_OUT_UNIT: u32 = 80_000;

/// Where the running command is.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum Step {
    /// No command runs. A disconnection is still reported.
    Idle = 0,
    /// A selection waits until nobody is on the bus.
    AwaitFree = 1,
    /// Arbitration is under way.
    Arbitrate = 2,
    /// SEL is asserted and no target has answered.
    Select = 3,
    /// A target has answered.
    Answered = 4,
    /// A transfer waits for the target or for the program.
    Transfer = 5,
    /// A byte crosses the bus.
    Byte = 6,
    /// The command is complete and the target still has the bus.
    Release = 7,
    /// No command runs. The next request of the target is reported.
    Watch = 8,
}

impl Step {
    pub(crate) const fn is_busy(self) -> bool {
        !matches!(self, Self::Idle | Self::Watch)
    }

    /// The most clocks that the step takes, 0 if it has no time of its own.
    pub(crate) const fn longest(self) -> u32 {
        match self {
            Self::Arbitrate => ARBITRATION,
            Self::Select => u8::MAX as u32 * TIME_OUT_UNIT,
            Self::Answered => SELECTION,
            Self::Byte => BYTE,
            _ => 0,
        }
    }

    /// The step cannot be without a time. A selection can: it then waits for
    /// ever.
    pub(crate) const fn is_timed(self) -> bool {
        matches!(self, Self::Arbitrate | Self::Answered | Self::Byte)
    }

    /// A target is on the bus in this step.
    pub(crate) const fn needs_target(self) -> bool {
        matches!(
            self,
            Self::Transfer | Self::Byte | Self::Release | Self::Watch
        )
    }

    /// Whether the command has this step.
    pub(crate) const fn is_valid(self, command: u8) -> bool {
        let command = command & !ONE_BYTE;
        match self {
            Self::Idle | Self::Watch => true,
            Self::AwaitFree | Self::Arbitrate | Self::Select | Self::Answered => {
                matches!(command, SELECT_ATN..=SELECT_TRANSFER)
            }
            Self::Transfer | Self::Byte => {
                matches!(command, SELECT_ATN_TRANSFER | SELECT_TRANSFER | TRANSFER)
            }
            Self::Release => matches!(command, SELECT_ATN_TRANSFER | SELECT_TRANSFER),
        }
    }
}

/// What a transfer does next.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Move {
    Wait,
    /// The command ends with this status.
    Report(u8),
    /// The identify message, out.
    Identify,
    /// A byte of the command block, out.
    Command(u8),
    /// A byte from the FIFO, out.
    Give,
    /// A byte into the FIFO.
    Take,
    /// The status of the target, into its register.
    Status,
    /// The message that the command is complete.
    Complete,
}

impl Wd33c93 {
    /// The command is select and transfer.
    const fn is_whole(&self) -> bool {
        matches!(
            self.command & !ONE_BYTE,
            SELECT_ATN_TRANSFER | SELECT_TRANSFER
        )
    }

    /// Bytes in the command block. Groups without a length count as 6.
    const fn command_bytes(&self) -> u8 {
        if self.own_id & ADVANCED != 0 {
            let bytes = self.register(register::OWN_ID) & 15;
            return if bytes < COMMAND_BLOCK_BYTES {
                bytes
            } else {
                COMMAND_BLOCK_BYTES
            };
        }
        match self.register(register::COMMAND_BLOCK) >> 5 {
            1 | 2 => 10,
            5 => 12,
            _ => 6,
        }
    }

    /// Select and transfer may move data now.
    fn data_open(&self) -> bool {
        let at = self.register(register::PHASE);
        at == phase::COMMAND + self.command_bytes() || phase::DATA.contains(&at)
    }

    const fn set_phase(&mut self, phase: u8) {
        self.registers[register::PHASE as usize] = phase;
    }

    /// Bytes in the FIFO wait for the program.
    const fn is_undrained(&self) -> bool {
        self.from_bus && self.held != 0
    }

    /// The controller wants a byte from the program.
    pub(crate) fn wants(&self, bus: &impl ScsiBus) -> bool {
        if !matches!(self.step, Step::Transfer | Step::Byte) || self.aborting || self.is_undrained()
        {
            return false;
        }
        let asked = bus.target().phase;
        let output = if self.is_whole() {
            asked == ScsiPhase::DataOut && self.data_open()
        } else {
            asked as u8 == self.phase
                && matches!(
                    asked,
                    ScsiPhase::DataOut | ScsiPhase::Command | ScsiPhase::MessageOut
                )
        };
        output && usize::from(self.held) < FIFO_BYTES && u32::from(self.held) < self.count
    }

    pub(crate) fn data_ready(&self, bus: &impl ScsiBus) -> bool {
        self.is_undrained() || self.wants(bus)
    }

    const fn begin(&mut self, step: Step, clocks: u32) {
        self.step = step;
        self.timer = clocks;
    }

    const fn empty(&mut self) {
        self.fifo = [0; FIFO_BYTES];
        self.held = 0;
        self.from_bus = false;
    }

    /// Ends the running command with an interrupt.
    const fn finish(&mut self, status: u8) {
        self.begin(Step::Idle, 0);
        self.empty();
        self.aborting = false;
        self.status = status;
        self.interrupt = true;
    }

    /// A write to the command register.
    pub(crate) fn start(&mut self, value: u8, bus: &mut impl ScsiBus) {
        let command = value & !ONE_BYTE;
        if command == RESET {
            return self.start_over(bus);
        }
        if self.interrupt || (self.step.is_busy() && command > DISCONNECT) {
            self.ignored = true;
            return;
        }
        self.ignored = false;
        if command > DISCONNECT {
            self.command = value;
        }
        match command {
            ABORT => match self.step {
                Step::AwaitFree | Step::Arbitrate | Step::Select => {
                    self.lines = Lines::default();
                    self.drive(bus);
                    self.finish(status::SELECTION_ABORTED);
                }
                Step::Answered => self.aborting = self.is_whole(),
                Step::Transfer | Step::Byte => self.aborting = true,
                Step::Idle | Step::Release | Step::Watch => {}
            },
            ASSERT_ATN => {
                if self.connected {
                    self.lines.atn = true;
                    self.drive(bus);
                }
            }
            NEGATE_ACK => {
                if self.connected && !self.step.is_busy() {
                    self.step = Step::Watch;
                    self.let_go(bus);
                }
            }
            DISCONNECT => {
                self.begin(Step::Idle, 0);
                self.empty();
                self.aborting = false;
                self.connected = false;
                self.lines = Lines::default();
                self.drive(bus);
            }
            SELECT_ATN | SELECT if !self.connected => self.step = Step::AwaitFree,
            SELECT_ATN_TRANSFER | SELECT_TRANSFER => {
                if self.connected {
                    self.transfer(bus);
                } else {
                    self.set_phase(phase::START);
                    self.step = Step::AwaitFree;
                }
            }
            TRANSFER if self.connected => {
                if value & ONE_BYTE != 0 || self.count == 0 {
                    self.count = 1;
                }
                self.phase = ScsiPhase::BusFree as u8;
                self.transfer(bus);
            }
            _ => self.finish(status::INVALID),
        }
        self.settle(bus);
    }

    /// The reset command. The own ID of the program counts from here.
    fn start_over(&mut self, bus: &mut impl ScsiBus) {
        let own_id = self.register(register::OWN_ID);
        *self = Self {
            own_id,
            selected: self.selected,
            status: if own_id & ADVANCED == 0 {
                status::RESET
            } else {
                status::RESET_ADVANCED
            },
            ..Self::new()
        };
        self.registers[usize::from(register::OWN_ID)] = own_id;
        self.drive(bus);
    }

    fn transfer(&mut self, bus: &mut impl ScsiBus) {
        self.empty();
        self.step = Step::Transfer;
        self.let_go(bus);
    }

    /// Releases ACK and the data lines.
    fn let_go(&mut self, bus: &mut impl ScsiBus) {
        self.lines = Lines {
            atn: self.lines.atn,
            ..Lines::default()
        };
        self.drive(bus);
    }

    /// Clocks until the controller does something on its own.
    #[must_use]
    pub const fn clocks_to_event(&self) -> Option<u32> {
        if self.timer == 0 {
            None
        } else {
            Some(self.timer)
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

    /// Goes on as far as the bus and the program allow without time.
    pub(crate) fn settle(&mut self, bus: &mut impl ScsiBus) {
        let target = bus.target();
        let busy = target.phase != ScsiPhase::BusFree;
        if self.connected && !busy {
            if self.interrupt || self.is_undrained() {
                return;
            }
            self.connected = false;
            self.lines = Lines::default();
            self.drive(bus);
            self.finish(match self.step {
                Step::Release => status::DONE,
                Step::Transfer | Step::Byte if self.is_whole() => status::LOST,
                _ => status::DISCONNECTED,
            });
            return;
        }
        match self.step {
            Step::AwaitFree if !busy => self.begin(Step::Arbitrate, ARBITRATION),
            Step::Select if busy => self.begin(Step::Answered, SELECTION),
            Step::Watch if target.req && !self.interrupt => {
                self.finish(status::SERVICE | target.phase.code());
            }
            Step::Transfer => {
                if target.req && self.phase == ScsiPhase::BusFree as u8 {
                    self.phase = target.phase as u8;
                }
                match self.next(target) {
                    Move::Wait => {}
                    Move::Report(status) => self.finish(status),
                    _ => self.begin(Step::Byte, BYTE),
                }
            }
            _ => {}
        }
    }

    fn next(&self, target: ScsiTarget) -> Move {
        let next = if self.lines.ack {
            Move::Report(status::PAUSED)
        } else if self.aborting && (self.from_bus || self.held == 0) {
            Move::Report(status::TRANSFER_ABORTED | target.phase.code())
        } else if !target.req {
            Move::Wait
        } else if self.is_whole() {
            self.next_of_whole(target)
        } else {
            self.next_of_phase(target.phase)
        };
        if self.is_undrained() && next != Move::Take {
            Move::Wait
        } else {
            next
        }
    }

    const fn take(&self) -> Move {
        if (self.held as usize) < FIFO_BYTES {
            Move::Take
        } else {
            Move::Wait
        }
    }

    const fn give(&self) -> Move {
        if self.held != 0 {
            Move::Give
        } else {
            Move::Wait
        }
    }

    /// Select and transfer.
    fn next_of_whole(&self, target: ScsiTarget) -> Move {
        let at = self.register(register::PHASE);
        let sent = match at {
            phase::SELECTED | phase::IDENTIFIED => 0,
            _ => at.wrapping_sub(phase::COMMAND),
        };
        let open = self.data_open();
        match target.phase {
            ScsiPhase::MessageOut if at == phase::SELECTED && self.lines.atn => Move::Identify,
            ScsiPhase::Command if sent < self.command_bytes() => Move::Command(sent),
            ScsiPhase::DataIn if open && self.count != 0 => self.take(),
            ScsiPhase::DataOut if open && self.count != 0 => self.give(),
            ScsiPhase::Status if at == phase::DATA_DONE || (open && self.count == 0) => {
                Move::Status
            }
            ScsiPhase::MessageIn
                if at == phase::STATUS && target.data == Some(COMMAND_COMPLETE) =>
            {
                Move::Complete
            }
            other => Move::Report(status::UNEXPECTED | other.code()),
        }
    }

    /// Transfer information.
    const fn next_of_phase(&self, asked: ScsiPhase) -> Move {
        if asked as u8 != self.phase {
            let status = if self.count == 0 {
                status::TRANSFERRED
            } else {
                status::UNEXPECTED
            };
            return Move::Report(status | asked.code());
        }
        if self.count == 0 {
            Move::Report(status::TRANSFERRED | asked.code())
        } else if asked.code() & 1 != 0 {
            self.take()
        } else {
            self.give()
        }
    }

    /// The time of a step is over.
    fn expire(&mut self, bus: &mut impl ScsiBus) {
        match self.step {
            Step::Arbitrate => {
                let units = self.register(register::TIME_OUT);
                self.begin(Step::Select, u32::from(units) * TIME_OUT_UNIT);
                let id = |register: u8| 1 << (register & 7);
                self.lines = Lines {
                    sel: true,
                    atn: self.command & 1 == 0,
                    ack: false,
                    drives: true,
                    data: id(self.own_id) | id(self.register(register::DESTINATION)),
                };
                self.drive(bus);
            }
            Step::Select => {
                self.lines = Lines::default();
                self.drive(bus);
                self.finish(status::TIME_OUT);
            }
            Step::Answered => {
                self.connected = true;
                if self.is_whole() {
                    self.set_phase(phase::SELECTED);
                    self.step = Step::Transfer;
                } else {
                    self.finish(status::SELECTED);
                    self.step = Step::Watch;
                }
                self.let_go(bus);
            }
            Step::Byte => self.byte(bus),
            _ => {}
        }
    }

    /// Moves a byte and acknowledges it, if the target still asks for it and
    /// the program has not changed what comes next.
    fn byte(&mut self, bus: &mut impl ScsiBus) {
        let target = bus.target();
        self.step = Step::Transfer;
        let next = self.next(target);
        let input = target.data.unwrap_or(0xFF);
        let mut output = None;
        match next {
            Move::Wait | Move::Report(_) => return,
            Move::Identify => {
                // The last byte of a message goes without ATN.
                self.lines.atn = false;
                self.set_phase(phase::IDENTIFIED);
                let mut message = IDENTIFY | self.register(register::TARGET_STATUS) & 7;
                if self.register(register::SOURCE) & RESELECTION != 0 {
                    message |= IDENTIFY_DISCONNECTION;
                }
                output = Some(message);
            }
            Move::Command(index) => {
                self.set_phase(phase::COMMAND + index + 1);
                output = Some(self.register(register::COMMAND_BLOCK + index));
            }
            Move::Give => {
                output = self.pull();
                self.count_down();
                if target.phase == ScsiPhase::MessageOut && self.count == 0 {
                    self.lines.atn = false;
                }
            }
            Move::Take => {
                self.from_bus = true;
                self.push(input);
                self.count_down();
            }
            Move::Status => {
                self.registers[usize::from(register::TARGET_STATUS)] = input;
                self.set_phase(phase::STATUS);
            }
            Move::Complete => self.set_phase(phase::COMPLETE),
        }
        self.lines.drives = output.is_some();
        self.lines.data = output.unwrap_or(0);
        self.lines.ack = true;
        self.drive(bus);
        if target.phase == ScsiPhase::MessageIn && next == Move::Take && self.count == 0 {
            // The program may refuse the message before it lets ACK go.
            return;
        }
        self.let_go(bus);
        if next == Move::Complete {
            if self.register(register::CONTROL) & END_WITH_DISCONNECTION == 0 {
                self.finish(status::DONE);
            } else {
                self.step = Step::Release;
            }
        }
    }

    const fn count_down(&mut self) {
        self.count = self.count.saturating_sub(1);
        if self.count == 0 && self.is_whole() {
            self.set_phase(phase::DATA_DONE);
        }
    }
}
