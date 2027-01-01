// SPDX-License-Identifier: MPL-2.0
//! Western Digital WD33C93A, also made by AMD as the 33C93A: a SCSI bus
//! interface controller.
//!
//! # Used in
//!
//! Capcom CP System III. The owner places the two ports, joins the interrupt
//! output and lends the SCSI bus to each call.
//!
//! # Overview
//!
//! The program writes a command block, a byte count and a target into
//! registers and gives one command. "Select and transfer" then does all
//! phases of a SCSI command by itself, and the program only moves the data
//! through a 12-byte FIFO. The controller reports with an interrupt and a
//! status byte. Simpler commands do one phase at a time.
//!
//! All times are in clocks of the input of the chip, 8 to 20 MHz.
//!
//! # Register map
//!
//! ```text
//! port 0 R auxiliary status  $80 INT  $40 command ignored  $20 busy
//!                            $10 command in progress  $01 data register ready
//! port 0 W number of the register that port 1 reaches
//!
//! 00 own ID: $C0 clock divider, $08 advanced features, $07 ID
//!    after a reset: bytes in the command block, with advanced features
//! 01 control: $E0 DMA, $08 end with the disconnection
//! 02 selection time-out, 80,000 clocks each
//! 03-0E command block        0F target LUN, then the status of the target
//! 10 command phase           11 synchronous transfer
//! 12-14 transfer count, high byte first
//! 15 destination ID          16 source ID: $80 the target may reselect
//! 17 status (R)              18 command    19 data
//!
//! command: $80 one byte
//!   00 reset         04 disconnect        08 select with ATN and transfer
//!   01 abort         06 select with ATN   09 select and transfer
//!   02 assert ATN    07 select            20 transfer information
//!   03 negate ACK
//!
//! status (p is the phase the target asks for, as MSG, C/D, I/O)
//!   00 reset         18+p information transferred   42 selection timed out
//!   01 reset, advanced features                     48+p unexpected phase
//!   11 selected      20 message in waits with ACK   85 target disconnected
//!   16 select and transfer done                     88+p target wants service
//!   22 selection aborted                          28+p transfer aborted
//!                    40 invalid command   41 unexpected disconnection
//!
//! command phase of select and transfer
//!   00 not selected  10 selected  20 identify sent  30+n command bytes sent
//!   41-45 a data transfer goes on   46 data done    50 status received
//!   60 command complete received
//! ```
//!
//! The registers, commands and status bytes are reference (\[1], \[2], \[4]).
//!
//! # Behaviour and quirks
//!
//! 1. Port 1 moves on to the next register after an access, except at the
//!    command, the data and the auxiliary status (reference \[1]).
//! 2. A read of the status register takes the interrupt back. What happens on
//!    the bus after an interrupt is reported after that read, so a program
//!    sees every status (reference \[1], which queues them).
//! 3. Select and transfer ends with 16 when the target has sent "command
//!    complete". With bit 3 of the control register clear, 85 follows when the
//!    target leaves the bus. With the bit set, 16 comes only then, alone.
//!    (Reference \[1], \[3].)
//! 4. Bytes that the program has not taken from the FIFO hold back everything
//!    after them: the next phase, and the interrupt. \[3] stops reading when it
//!    sees the interrupt, also with bytes left. (`choice`, U-5684. \[1] hides
//!    the interrupt while the data register is ready.)
//! 5. Select and transfer goes on in the middle when it is given while a
//!    target is connected: the command phase says where. (Reference \[1],
//!    \[3], which writes 30, 45 or 46 after an unexpected phase.) The phase
//!    becomes 46 with the last byte of the count.
//! 6. A target that asks for status before the count is zero causes 4B. One
//!    that has more data than the count causes 48 or 49. (Reference \[1],
//!    \[3].)
//! 7. Transfer information moves one byte when the count is zero. It ends
//!    with 18 plus the phase when the target asks for the next byte after the
//!    count, or with 48 plus the phase when the target asks for another phase
//!    before that. A message in ends with 20 after its last byte, with ACK
//!    asserted, so the program can refuse it. (Reference \[4] 6.2.16, 7.5.6.
//!    \[1] reports 18 also for an early phase.)
//! 8. A command other than reset is ignored while an interrupt waits, and
//!    the auxiliary status says so (reference \[4] 6.2.1). A command from 05 on
//!    is also ignored while another runs, where \[4] 7.2 promises nothing. The
//!    bit stays until the next command. (`choice`, U-5684, both.)
//! 9. When the state of the bus does not allow a command, one from 05 on ends
//!    with status 40 and one below 05 does nothing (reference \[4] 7.2).
//! 10. An abort before a target answers ends with 22. After that it lets a
//!     plain selection succeed, and stops a transfer with 28 plus the phase: no
//!     new byte crosses the bus, but those in the FIFO still go to where they
//!     were going, so the program must go on reading. The target stays, the
//!     count says what is left, and the program can give the command again.
//!     (Reference \[4] 7.4.2. That the end does not wait for a request of the
//!     target, and that an abort without a command does nothing, is `choice`,
//!     U-5684.)
//! 11. The "command in progress" bit is always clear. It is set while the chip
//!     interprets a command (reference \[4] 6.2.1), which takes no time here.
//!     The program of a CP System III game waits until this bit and the busy bit
//!     are clear before it gives a command (`observed`).
//! 12. The reset line leaves an interrupt with status 00, like the command, and
//!     clears the own ID. It keeps registers 01 to 15, the ID in register 16
//!     and the command register, which the reset command clears. (Reference
//!     \[4] 6.3.)
//!
//! # Timing
//!
//! The unit of the selection time-out is reference, and so is zero, which waits
//! for ever (\[4] 6.2.5). Arbitration takes 42 clocks, the answer to a target 10
//! and a byte 4 (`choice`, U-5684). A command that needs no bus takes no time.
//!
//! Two documented times are left out. After a time-out or an abort the chip
//! gives a target 200 us more to answer (\[4] 7.4.2), and a command within 7 us
//! of reading the status can be ignored (\[4] 6.2.20).
//!
//! # Known unknowns
//!
//! - `U-5684`: quirks 4, 8 and 10, and the times.
//!
//! DMA, target mode, reselection, disconnection in the middle of a command,
//! parity, synchronous transfers and address translation are not implemented.
//! The commands for them end with 40.
//!
//! # References
//!
//! - \[1] MAME `ec9abd86c6c9029f67e9cf4908ef5426b78d3eab`,
//!   `src/devices/machine/wd33c9x.cpp:36–247,500–700,720–860,900–1430,1640–1690`.
//! - \[2] Linux v6.6, `drivers/scsi/wd33c93.h:35–190` and `wd33c93.c`, a
//!   driver that ran on the hardware: `write_wd33c93_count`,
//!   `wd33c93_intr`, `transfer_pio`.
//! - \[3] The SCSI driver in the boot ROM of CP System III, read as a program
//!   that ran on the hardware: what it writes, and the status it accepts.
//! - \[4] Western Digital, *WD33C93A SCSI Bus Interface Controller*, 12-12-90,
//!   in the 1991 *System Logic, Imaging, Storage* data book, chapter 29: 6.2.1
//!   auxiliary status, 6.2.5 time-out, 6.2.16 count, 6.2.19 status, 6.2.20
//!   command, 6.3 reset, 7.2 levels of commands, 7.4.2 abort, 7.5.6 transfer.
//!   <http://bitsavers.trailing-edge.com/components/westernDigital/_dataBooks/1991_SystemLogic_Imaging_Storage/29_WD33C93A.pdf>
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

#[cfg(test)]
extern crate alloc;

mod sequence;
#[cfg(test)]
mod tests;

use sequence::Step;
use top_scsi::bus::{ScsiBus, ScsiInitiator, ScsiPhase};
use top_state::Pod;

/// Bytes of the FIFO.
pub const FIFO_BYTES: usize = 12;

/// Bits of the auxiliary status.
pub mod auxiliary {
    pub const INTERRUPT: u8 = 0x80;
    pub const IGNORED: u8 = 0x40;
    pub const BUSY: u8 = 0x20;
    pub const DATA_READY: u8 = 0x01;
}

/// Numbers of the registers with a meaning to the controller.
pub mod register {
    pub const OWN_ID: u8 = 0x00;
    pub const CONTROL: u8 = 0x01;
    pub const TIME_OUT: u8 = 0x02;
    pub const COMMAND_BLOCK: u8 = 0x03;
    pub const TARGET_STATUS: u8 = 0x0F;
    pub const PHASE: u8 = 0x10;
    pub const SYNCHRONOUS: u8 = 0x11;
    pub const COUNT: u8 = 0x12;
    pub const DESTINATION: u8 = 0x15;
    pub const SOURCE: u8 = 0x16;
    pub const STATUS: u8 = 0x17;
    pub const COMMAND: u8 = 0x18;
    pub const DATA: u8 = 0x19;
    pub(crate) const AUXILIARY: u8 = 0x1F;
    pub(crate) const COUNT_END: u8 = COUNT + 2;
    /// Registers that only store what is written.
    pub(crate) const STORED: usize = SOURCE as usize + 1;
}

/// The lines that the controller drives.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[expect(clippy::struct_excessive_bools, reason = "independent signal lines")]
struct Lines {
    #[id(1)]
    sel: bool,
    #[id(2)]
    atn: bool,
    #[id(3)]
    ack: bool,
    /// The byte on the data lines counts.
    #[id(4)]
    drives: bool,
    #[id(5)]
    data: u8,
}

impl Lines {
    /// The controller drives nothing.
    const RELEASED: Self = Self {
        sel: false,
        atn: false,
        ack: false,
        drives: false,
        data: 0,
    };
}

/// The controller.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[expect(clippy::struct_excessive_bools, reason = "independent flags")]
pub struct Wd33c93 {
    /// Registers 00 to 16. The count is apart.
    #[id(1)]
    registers: [u8; register::STORED],
    #[id(2)]
    selected: u8,
    /// The own ID at the last reset.
    #[id(3)]
    own_id: u8,
    /// Bytes still to cross the bus, 24 bits.
    #[id(4)]
    count: u32,
    /// The oldest byte is the first.
    #[id(5)]
    fifo: [u8; FIFO_BYTES],
    #[id(6)]
    held: u8,
    /// The bytes in the FIFO are for the program.
    #[id(7)]
    from_bus: bool,
    #[id(8)]
    status: u8,
    #[id(9)]
    interrupt: bool,
    #[id(10)]
    ignored: bool,
    #[id(11)]
    command: u8,
    #[id(12)]
    step: Step,
    /// Clocks to the end of a step that takes time.
    #[id(13)]
    timer: u32,
    /// A target has answered a selection and is on the bus.
    #[id(14)]
    connected: bool,
    /// Phase of a transfer information command, 8 until the target asks.
    #[id(15)]
    phase: u8,
    #[id(16)]
    lines: Lines,
    /// An abort waits until the FIFO is empty.
    #[id(17)]
    aborting: bool,
}

impl Default for Wd33c93 {
    fn default() -> Self {
        Self::new()
    }
}

impl Wd33c93 {
    /// A controller after power-on and its reset line.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            registers: [0; register::STORED],
            selected: 0,
            own_id: 0,
            count: 0,
            fifo: [0; FIFO_BYTES],
            held: 0,
            from_bus: false,
            status: 0,
            interrupt: true,
            ignored: false,
            command: 0,
            step: Step::Idle,
            timer: 0,
            connected: false,
            phase: ScsiPhase::BusFree as u8,
            lines: Lines::RELEASED,
            aborting: false,
        }
    }

    /// The reset line of the machine.
    pub fn reset(&mut self, bus: &mut impl ScsiBus) {
        let mut registers = self.registers;
        registers[usize::from(register::OWN_ID)] = 0;
        registers[usize::from(register::SOURCE)] &= 0x0F;
        *self = Self {
            registers,
            count: self.count,
            command: self.command,
            ..Self::new()
        };
        self.drive(bus);
    }

    /// The interrupt output.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.interrupt
    }

    /// Reads port 0 at the clock to which the controller has run.
    #[must_use]
    pub fn auxiliary(&self, bus: &impl ScsiBus) -> u8 {
        let bit = |set: bool, bit: u8| if set { bit } else { 0 };
        bit(self.interrupt, auxiliary::INTERRUPT)
            | bit(self.ignored, auxiliary::IGNORED)
            | bit(self.step.is_busy(), auxiliary::BUSY)
            | bit(self.data_ready(bus), auxiliary::DATA_READY)
    }

    /// Writes port 0.
    pub const fn select(&mut self, register: u8) {
        self.selected = register & 0x1F;
    }

    /// Reads port 1 at the clock to which the controller has run.
    pub fn read(&mut self, bus: &mut impl ScsiBus) -> u8 {
        let value = match self.selected {
            register::DATA => {
                let byte = if self.from_bus { self.pull() } else { None };
                self.settle(bus);
                return byte.unwrap_or(0);
            }
            register::COMMAND => return self.command,
            register::AUXILIARY => return self.auxiliary(bus),
            register::STATUS => {
                self.interrupt = false;
                let status = self.status;
                self.settle(bus);
                status
            }
            number @ register::COUNT..=register::COUNT_END => self.count_byte(number),
            number => self
                .registers
                .as_slice()
                .get(usize::from(number))
                .copied()
                .unwrap_or(0),
        };
        self.advance();
        value
    }

    /// Writes port 1 at the clock to which the controller has run.
    pub fn write(&mut self, value: u8, bus: &mut impl ScsiBus) {
        match self.selected {
            register::DATA => {
                if self.wants(bus) {
                    self.from_bus = false;
                    self.push(value);
                    self.settle(bus);
                }
                return;
            }
            register::COMMAND => return self.start(value, bus),
            register::AUXILIARY => return,
            number @ register::COUNT..=register::COUNT_END => {
                let mut bytes = self.count.to_be_bytes();
                bytes[1 + usize::from(number - register::COUNT)] = value;
                self.count = u32::from_be_bytes(bytes);
            }
            number => {
                if let Some(register) = self.registers.get_mut(usize::from(number)) {
                    *register = value;
                }
            }
        }
        self.advance();
    }

    /// A register as the program would read it, without an effect.
    #[must_use]
    pub fn view(&self, number: u8) -> u8 {
        match number {
            register::COUNT..=register::COUNT_END => self.count_byte(number),
            register::STATUS => self.status,
            register::COMMAND => self.command,
            _ => self
                .registers
                .as_slice()
                .get(usize::from(number))
                .copied()
                .unwrap_or(0),
        }
    }

    /// Whether the controller can be in this state.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.held as usize <= FIFO_BYTES
            && self.count < 1 << 24
            && self.selected < 0x20
            && self.phase <= ScsiPhase::BusFree as u8
            && self.step.is_valid(self.command)
            && (self.connected || !self.step.needs_target())
            && self.timer <= self.step.longest()
            && (self.timer != 0 || !self.step.is_timed())
            && !(self.interrupt && self.step.is_busy())
            && (!self.aborting || matches!(self.step, Step::Answered | Step::Transfer | Step::Byte))
    }

    const fn advance(&mut self) {
        self.selected = (self.selected + 1) & 0x1F;
    }

    fn count_byte(&self, number: u8) -> u8 {
        self.count.to_be_bytes()[1 + usize::from(number - register::COUNT)]
    }

    const fn register(&self, number: u8) -> u8 {
        self.registers[number as usize]
    }

    const fn push(&mut self, byte: u8) {
        self.fifo[self.held as usize] = byte;
        self.held += 1;
    }

    fn pull(&mut self) -> Option<u8> {
        self.held = self.held.checked_sub(1)?;
        let byte = self.fifo[0];
        self.fifo.copy_within(1.., 0);
        self.fifo[FIFO_BYTES - 1] = 0;
        Some(byte)
    }

    fn drive(&self, bus: &mut impl ScsiBus) {
        bus.drive(ScsiInitiator {
            rst: false,
            sel: self.lines.sel,
            atn: self.lines.atn,
            ack: self.lines.ack,
            data: self.lines.drives.then_some(self.lines.data),
        });
    }
}
