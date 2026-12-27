// SPDX-License-Identifier: MPL-2.0
//! One channel of the descriptor-based DMA engine (crate header, "DMA
//! channels").
//!
//! ## Registers
//!
//! ```text
//! 0x00  control (write): mask in bits 31-16, data in bits 15-0
//! 0x04  status (read)
//! 0x0C  command pointer
//! 0x10  interrupt select   0x14  branch select   0x18  wait select
//! ```
//!
//! Status: bits 0-7 general, 8 branch taken, 10 active, 11 dead, 12 wake,
//! 13 flush, 14 pause, 15 run.
//!
//! ## Command descriptor
//!
//! Sixteen bytes in memory. All fields, like the registers, are
//! little-endian.
//!
//! ```text
//! 0x0  request count (16)
//! 0x2  conditions: wait (bits 0-1), branch (2-3), interrupt (4-5)
//! 0x3  key (bits 0-2), command (bits 4-7)
//! 0x4  address
//! 0x8  argument: branch target, or the data of a store or load
//! 0xC  residual count (16), status (16)
//! ```
//!
//! Commands: 0 output more, 1 output last, 2 input more, 3 input last,
//! 4 store, 5 load, 6 no operation, 7 stop.
//!
//! ## Behaviour
//!
//! 1. **Conditions.** 0 is never, 3 always. 1 holds when the general status
//!    bits under the select's mask (bits 23-16) equal its data (bits 7-0),
//!    and 2 when they do not.
//! 2. **End of a command.** The channel waits while the wait condition
//!    holds. Then it writes the status with the active bit set, and the
//!    residual count except for "no operation"; it branches or moves on by
//!    16 bytes; and it requests an interrupt if that condition holds.
//! 3. **Store and load** move 4, 2 or 1 bytes: the highest of the low
//!    three bits of the request count decides. The residual count is the
//!    request count.
//! 4. **Stop** clears the active bit and leaves the pointer. A wake reads
//!    the same descriptor again. A wake also ends a wait.
//! 5. **Clearing run** ends a transfer: its status and residual count are
//!    written, and its interrupt condition is tested.
//! 6. **Flush** writes the status and residual count of an input command
//!    in progress.
//! 7. **A reserved command** kills the channel, as does a bus error on a
//!    descriptor or on data. The second part is a `choice`.
//! 8. **Keys** are ignored, as in the reference; what the part does with
//!    one that is not zero is U-5024.
//!
//! The channel does nothing by itself. [`Channel::step`] does the work of
//! at most one command, so a program that loops cannot hold the machine,
//! and the caller decides how long each call takes. The device moves its
//! data a byte at a time.
//!
//! ## References
//!
//! MAME `43299ee947b34307404b8c726a19cefd1357d1ad`,
//! `src/mame/apple/dbdma.cpp:98-760`. For comparison, `DingusPPC`
//! `82aa59be4a51fd1c891925433d8afe2f6477fb49`, `devices/common/dbdma.cpp`.

use top_ppc::{Access, Bus, BusFault, Size};
use top_state::Pod;

/// Offsets of the channel registers.
pub mod register {
    pub const CONTROL: u32 = 0x00;
    pub const STATUS: u32 = 0x04;
    pub const COMMAND: u32 = 0x0C;
    pub const INTERRUPT_SELECT: u32 = 0x10;
    pub const BRANCH_SELECT: u32 = 0x14;
    pub const WAIT_SELECT: u32 = 0x18;
}

/// Bits of the status register.
pub mod status {
    pub const BRANCH: u16 = 1 << 8;
    pub const ACTIVE: u16 = 1 << 10;
    pub const DEAD: u16 = 1 << 11;
    pub const WAKE: u16 = 1 << 12;
    pub const FLUSH: u16 = 1 << 13;
    pub const PAUSE: u16 = 1 << 14;
    pub const RUN: u16 = 1 << 15;
}

/// Status bits that a control write can change.
const WRITABLE: u16 = status::RUN | status::PAUSE | status::FLUSH | status::WAKE | 0xFF;

/// Bytes of a descriptor.
const DESCRIPTOR: u32 = 16;

/// Way the data of a transfer moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    /// From memory to the device.
    ToDevice,
    /// From the device to memory.
    ToMemory,
}

/// What one call of [`Channel::step`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Progress {
    /// Nothing: the channel is not active.
    Idle,
    /// Nothing: the device has to move data first.
    Transfer(Direction),
    /// Nothing: the wait condition holds.
    Waiting,
    /// Part of a command. `interrupt` asks for the channel's interrupt.
    Ran { interrupt: bool },
}

/// Where the channel is in its program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Phase {
    /// The next step reads the descriptor at the command pointer.
    Fetch = 0,
    /// Data of an input or output command is moving.
    Transfer = 1,
    /// The command is done but for its wait condition and what follows.
    Finish = 2,
    /// As `Finish`, after a wake: the wait condition no longer counts.
    Woken = 3,
    /// The channel read a stop command.
    Stopped = 4,
}

/// State of one channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Channel {
    #[id(1)]
    status: u16,
    /// General status bits that the device drives and software cannot
    /// write.
    #[id(2)]
    driven: u8,
    #[id(3)]
    phase: Phase,
    #[id(4)]
    command: u32,
    #[id(5)]
    interrupt_select: u32,
    #[id(6)]
    branch_select: u32,
    #[id(7)]
    wait_select: u32,
    /// First word of the descriptor in progress.
    #[id(8)]
    operation: u32,
    /// Address of the next byte.
    #[id(9)]
    address: u32,
    #[id(10)]
    argument: u32,
    /// Bytes left to move.
    #[id(11)]
    residual: u32,
}

fn read_word<B: Bus>(bus: &mut B, address: u32) -> Result<u32, BusFault> {
    bus.read(address, Size::Word, Access::Read)
        .map(|value| (value as u32).swap_bytes())
}

const fn holds(field: u32, select: u32, status: u16) -> bool {
    let mask = (select >> 16) & 0xFF;
    let equal = status as u32 & mask == select & mask;
    match field & 3 {
        0 => false,
        1 => equal,
        2 => !equal,
        _ => true,
    }
}

impl Channel {
    /// A channel after a reset.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            status: 0,
            driven: 0,
            phase: Phase::Fetch,
            command: 0,
            interrupt_select: 0,
            branch_select: 0,
            wait_select: 0,
            operation: 0,
            address: 0,
            argument: 0,
            residual: 0,
        }
    }

    /// Reset the channel. The device keeps driving its status bits.
    pub const fn reset(&mut self) {
        let (driven, level) = (self.driven, self.status & self.driven as u16);
        *self = Self::new();
        self.driven = driven;
        self.status = level;
    }

    /// Whether the channel can have reached this state, for a saved state.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.residual <= 0xFFFF
            && (self.phase as u8 != Phase::Stopped as u8 || !self.has(status::ACTIVE))
    }

    /// Read the register at `offset`; `None` when it has none to read.
    #[must_use]
    pub const fn read(&self, offset: u32) -> Option<u32> {
        match offset {
            register::CONTROL => Some(0),
            register::STATUS => Some(self.status as u32),
            register::COMMAND => Some(self.command),
            register::INTERRUPT_SELECT => Some(self.interrupt_select),
            register::BRANCH_SELECT => Some(self.branch_select),
            register::WAIT_SELECT => Some(self.wait_select),
            _ => None,
        }
    }

    /// Write the register at `offset`. Returns whether the channel requests
    /// its interrupt, or `None` when there is no register to write.
    pub fn write<B: Bus>(&mut self, bus: &mut B, offset: u32, value: u32) -> Option<bool> {
        match offset {
            register::CONTROL => return Some(self.control(bus, value)),
            // Read-only: the write is dropped.
            register::STATUS => {}
            register::COMMAND if self.has(status::ACTIVE) => {}
            register::COMMAND => {
                self.command = value;
                if self.phase != Phase::Stopped {
                    self.phase = Phase::Fetch;
                }
            }
            register::INTERRUPT_SELECT => self.interrupt_select = value,
            register::BRANCH_SELECT => self.branch_select = value,
            register::WAIT_SELECT => self.wait_select = value,
            _ => return None,
        }
        Some(false)
    }

    /// Drive one of the general status bits, 0 to 7, from the device.
    pub const fn drive_status(&mut self, bit: u8, level: bool) {
        let mask = 1 << (bit & 7);
        self.driven |= mask;
        if level {
            self.status |= mask as u16;
        } else {
            self.status &= !(mask as u16);
        }
    }

    const fn has(&self, bits: u16) -> bool {
        self.status & bits != 0
    }

    /// Direction, next byte address and residual count of the current
    /// input or output command. Ignore stale fields between descriptors.
    #[must_use]
    pub fn transfer(&self) -> Option<(Direction, u32, u32)> {
        Some((self.direction()?, self.address, self.residual))
    }

    /// The transfer in progress, if the command is one.
    const fn direction(&self) -> Option<Direction> {
        match (self.phase, self.operation >> 28) {
            (Phase::Fetch | Phase::Stopped, _) => None,
            (_, 0 | 1) => Some(Direction::ToDevice),
            (_, 2 | 3) => Some(Direction::ToMemory),
            _ => None,
        }
    }

    fn control<B: Bus>(&mut self, bus: &mut B, value: u32) -> bool {
        let mask = (value >> 16) as u16 & WRITABLE & !u16::from(self.driven);
        let before = self.status;
        self.status = before & !mask | value as u16 & mask;
        let was_running = before & status::RUN != 0;
        let mut interrupt = false;

        if !self.has(status::RUN) {
            self.status &= !status::ACTIVE;
            if was_running {
                if before & status::ACTIVE != 0 && self.direction().is_some() {
                    self.write_back(bus);
                    interrupt = holds(self.operation >> 20, self.interrupt_select, self.status);
                }
                self.status &= !status::DEAD;
                self.phase = Phase::Fetch;
            }
        } else if !was_running {
            self.phase = Phase::Fetch;
            if !self.has(status::PAUSE) {
                self.status |= status::ACTIVE;
            }
        } else if self.has(status::PAUSE) {
            self.status &= !status::ACTIVE;
        } else if before & status::PAUSE != 0
            && !self.has(status::DEAD)
            && self.phase != Phase::Stopped
        {
            self.status |= status::ACTIVE;
        }

        if self.has(status::FLUSH) {
            self.status &= !status::FLUSH;
            if self.has(status::ACTIVE) && self.direction() == Some(Direction::ToMemory) {
                self.write_back(bus);
            }
        }
        if self.has(status::WAKE) {
            self.status &= !status::WAKE;
            if self.phase == Phase::Finish && self.waits() {
                self.phase = Phase::Woken;
            } else if self.phase == Phase::Stopped
                && was_running
                && !self.has(status::PAUSE | status::DEAD)
            {
                self.phase = Phase::Fetch;
                self.status |= status::ACTIVE;
            }
        }
        interrupt
    }

    /// Do the work of the channel up to the next command or the next need of
    /// the device.
    pub fn step<B: Bus>(&mut self, bus: &mut B) -> Progress {
        if !self.has(status::ACTIVE) {
            return Progress::Idle;
        }
        let done = match self.phase {
            Phase::Fetch => self.fetch(bus).map(|()| false),
            Phase::Transfer => {
                if let (1.., Some(direction)) = (self.residual, self.direction()) {
                    return Progress::Transfer(direction);
                }
                self.phase = Phase::Finish;
                Ok(false)
            }
            Phase::Finish if self.waits() => return Progress::Waiting,
            Phase::Finish | Phase::Woken => self.finish(bus),
            Phase::Stopped => return Progress::Idle,
        };
        let interrupt = done.unwrap_or_else(|BusFault| {
            self.kill();
            false
        });
        Progress::Ran { interrupt }
    }

    const fn kill(&mut self) {
        self.status |= status::DEAD;
        self.status &= !status::ACTIVE;
    }

    const fn waits(&self) -> bool {
        holds(self.operation >> 16, self.wait_select, self.status)
    }

    /// Read the descriptor and do all of its command that needs no device.
    fn fetch<B: Bus>(&mut self, bus: &mut B) -> Result<(), BusFault> {
        self.operation = read_word(bus, self.command)?;
        self.address = read_word(bus, self.command.wrapping_add(4))?;
        self.argument = read_word(bus, self.command.wrapping_add(8))?;
        self.residual = self.operation & 0xFFFF;
        self.phase = Phase::Finish;
        let size = match self.operation & 7 {
            4.. => Size::Word,
            2 | 3 => Size::Half,
            _ => Size::Byte,
        };
        // A small value sits in the first bytes of its little-endian field.
        let shift = 32 - 8 * size.bytes();
        let at = self.address & !(size.bytes() - 1);
        match self.operation >> 28 {
            0..=3 => self.phase = Phase::Transfer,
            4 => {
                let value = self.argument.swap_bytes() >> shift;
                bus.write(at, size, value.into())?;
            }
            5 => {
                let value = bus.read(at, size, Access::Read)?;
                bus.write(self.command.wrapping_add(8), size, value)?;
            }
            6 => {}
            7 => {
                self.phase = Phase::Stopped;
                self.status &= !status::ACTIVE;
            }
            _ => self.kill(),
        }
        Ok(())
    }

    /// Everything after the wait. Returns whether to request the interrupt.
    fn finish<B: Bus>(&mut self, bus: &mut B) -> Result<bool, BusFault> {
        let branch = holds(self.operation >> 18, self.branch_select, self.status);
        let branch_bit = if branch { status::BRANCH } else { 0 };
        let written = (self.status | status::ACTIVE | branch_bit).swap_bytes();
        bus.write(self.command.wrapping_add(14), Size::Half, written.into())?;
        if self.operation >> 28 < 6 {
            self.write_residual(bus)?;
        }
        self.command = if branch {
            self.argument
        } else {
            self.command.wrapping_add(DESCRIPTOR)
        };
        self.phase = Phase::Fetch;
        Ok(holds(
            self.operation >> 20,
            self.interrupt_select,
            self.status,
        ))
    }

    fn write_residual<B: Bus>(&mut self, bus: &mut B) -> Result<(), BusFault> {
        let count = (self.residual as u16).swap_bytes();
        bus.write(self.command.wrapping_add(12), Size::Half, count.into())
    }

    /// Write the status and residual count of a command that is not over.
    fn write_back<B: Bus>(&mut self, bus: &mut B) {
        let written = (self.status | status::ACTIVE).swap_bytes();
        let done = bus
            .write(self.command.wrapping_add(14), Size::Half, written.into())
            .and_then(|()| self.write_residual(bus));
        if done.is_err() {
            self.kill();
        }
    }

    /// Whether the device can move a byte in `direction` now.
    #[must_use]
    pub fn ready(&self, direction: Direction) -> bool {
        self.has(status::ACTIVE)
            && self.phase == Phase::Transfer
            && self.residual != 0
            && self.direction() == Some(direction)
    }

    /// Take the next byte for the device, or `None` when no output command
    /// has one.
    pub fn take<B: Bus>(&mut self, bus: &mut B) -> Option<u8> {
        if !self.ready(Direction::ToDevice) {
            return None;
        }
        let read = bus.read(self.address, Size::Byte, Access::Read);
        let Ok(value) = read else {
            self.kill();
            return None;
        };
        self.advance();
        Some(value as u8)
    }

    /// Store the next byte from the device. Returns `false`, and does not
    /// take the byte, when no input command has room.
    pub fn put<B: Bus>(&mut self, bus: &mut B, value: u8) -> bool {
        if !self.ready(Direction::ToMemory) {
            return false;
        }
        if bus.write(self.address, Size::Byte, value.into()).is_err() {
            self.kill();
            return false;
        }
        self.advance();
        true
    }

    const fn advance(&mut self) {
        self.address = self.address.wrapping_add(1);
        self.residual -= 1;
    }

    /// The device has no more data for the input command in progress. A
    /// command that took none yet is not part of the record and goes on.
    pub fn end_of_record(&mut self) {
        if self.ready(Direction::ToMemory) && self.residual != self.operation & 0xFFFF {
            self.phase = Phase::Finish;
        }
    }
}

impl Default for Channel {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests;
