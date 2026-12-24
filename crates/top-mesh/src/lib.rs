// SPDX-License-Identifier: MPL-2.0
//! Apple MESH, "Macintosh Enhanced SCSI Hardware": a SCSI host controller.
//!
//! # Used in
//!
//! Any machine with this controller. The owner places the sixteen registers,
//! joins the interrupt and the DMA request, and lends the bus to each call.
//!
//! # Overview
//!
//! The program writes one command at a time to the sequence register: win the
//! bus, select a target, move the bytes of one phase, let the bus go. The
//! controller works on it with a 16-byte FIFO and a transfer count, then
//! reports in the interrupt register that the command is done, or why not.
//! The clock is [`CLOCK_HZ`].
//!
//! # Register map
//!
//! ```text
//! 0 transfer count, low     8 error       $40 target left the bus
//! 1 transfer count, high                  $20 bus reset   $10 sequence
//! 2 FIFO                                  $01 parity
//! 3 sequence                9 interrupt mask
//! 4 bus status 0            A interrupt   $04 error  $02 exception
//!   $20 REQ $10 ACK $08 ATN               $01 command done
//!   $04 MSG $02 C/D $01 I/O B source ID
//! 5 bus status 1            C destination ID
//!   $80 RST $40 BSY $20 SEL D offset (7-4) and period (3-0)
//! 6 bytes in the FIFO       E chip ID
//! 7 exception               F selection time-out, 10 ms each
//!   $20, $10 selected  $08 reselected
//!   $04 arbitration lost  $02 other phase  $01 selection timed out
//!
//! sequence  $80 DMA  $40 target mode  $20 ATN  $10 active negation
//!   0 nothing      4 status       8 message in      C allow reselection
//!   1 arbitrate    5 data out     9 bus free        D forbid it
//!   2 select       6 data in      A check parity    E reset the controller
//!   3 command      7 message out  B do not          F empty the FIFO
//! ```
//!
//! The registers and their bits are reference (\[1], and \[2] and \[3] agree).
//!
//! # Behaviour and quirks
//!
//! 1. The interrupt output is high while a bit of the interrupt register is
//!    set that the mask has. A write to the interrupt, exception or error
//!    register clears the bits that are one in the value; the bits of the
//!    interrupt register for exceptions and errors stand for the whole other
//!    register. (Reference \[1], \[2].) A command that starts, also one that
//!    reports nothing, clears the bit for "done" (reference \[2], \[3]).
//! 2. A sequence command while an exception or an error is pending does not
//!    start and sets the sequence error. (Reference \[2]; \[1] describes the
//!    same after a phase mismatch.) A reset of the controller always works
//!    (`choice`). It clears the interrupt mask (reference \[2], \[3]; \[1]
//!    writes the mask again after it).
//! 3. Commands 0, A to D and F take effect at once and do not report that
//!    they are done. \[1] is written for this: it gives C and D one after the
//!    other and takes any interrupt after them for a reselection. \[2] and
//!    \[3] report A to D as done. (`choice`, U-5059.) Command 0 ends what runs.
//! 4. A transfer waits for REQ. When the target asks for another phase, the
//!    command ends with a phase exception. With the exception, as with an
//!    error, the command also counts as done. (Reference \[2].)
//! 5. ACK of the last byte stays until the next command, which first sets ATN
//!    as its bit says. So the program can drop ATN before the last byte of a
//!    message, and can refuse a message it has read. (Reference \[1], \[2].)
//! 6. The transfer count falls when a byte goes into the FIFO, in both
//!    directions: from the program or DMA, or from the bus. (Reference \[1]:
//!    what is left of an output is the count and the FIFO, of an input the
//!    count.) Zero at the start means 65,536 (reference \[2]). Bytes that are
//!    in the FIFO when an output starts are part of the count (`choice`).
//! 7. An input with DMA is done when DMA has emptied the FIFO (reference
//!    \[2]), without DMA when the last byte is in the FIFO (`choice`).
//! 8. A target that leaves the bus when no bus free command runs is an error.
//!    (Reference \[1], \[2].)
//! 9. What the program writes to the bus status registers is asserted beside
//!    what the controller drives itself. (Reference \[1], which sets and drops
//!    ATN there around a command.) Only RST, ATN and ACK have an effect. RST
//!    ends the running command; the controller does not report its own reset
//!    (`choice`).
//! 10. After a transfer with DMA was written, the program reads 0 from the FIFO
//!     and cannot write it. (Reference \[2].) DMA empties the FIFO of an input
//!     also when the command has ended with an exception. (Reference \[1], which
//!     waits for that, \[2].)
//!
//! # Timing
//!
//! Arbitration takes 3.6 µs (reference \[2]). A selection answers after 2 µs
//! and a byte takes 200 ns (`choice`, U-5059). The period in register D is
//! stored and has no effect: transfers are asynchronous.
//!
//! # Known unknowns
//!
//! - `U-5059`: quirk 3, times, the chip ID, a second reset of the bus.
//!
//! Target mode, reselection, parity errors and synchronous transfers are not
//! implemented. Target mode sets the sequence error.
//!
//! # References
//!
//! - \[1] Linux v6.6, `drivers/scsi/mesh.h` (registers) and
//!   `drivers/scsi/mesh.c`, a driver that ran on the hardware: `mesh_init`,
//!   `mesh_start_cmd`, `start_phase`, `handle_error`, `halt_dma`,
//!   `cmd_complete`.
//! - \[2] MAME `43299ee9`, `src/devices/machine/mesh.cpp`.
//! - \[3] `DingusPPC` `82aa59be`, `devices/common/scsi/mesh.{h,cpp}`.
//!
//! Research provenance: the behaviour was written down from what \[1] expects
//! of the hardware, and \[2] and \[3] were compared with it.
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

pub const CLOCK_HZ: u32 = 50_000_000;
/// Chip ID of the separate part 343S1146 (reference \[2], \[3]).
pub const DISCRETE_ID: u8 = 0xE2;
/// Bytes of the FIFO.
pub const FIFO_BYTES: usize = 16;

/// A register, by its number.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Register {
    CountLow = 0,
    CountHigh = 1,
    Fifo = 2,
    Sequence = 3,
    BusStatus0 = 4,
    BusStatus1 = 5,
    FifoCount = 6,
    Exception = 7,
    Error = 8,
    InterruptMask = 9,
    Interrupt = 10,
    Source = 11,
    Destination = 12,
    Synchronous = 13,
    ChipId = 14,
    TimeOut = 15,
}

impl Register {
    /// The register at the four address lines of the chip.
    #[must_use]
    pub const fn from_select(select: u8) -> Self {
        match select & 15 {
            0 => Self::CountLow,
            1 => Self::CountHigh,
            2 => Self::Fifo,
            3 => Self::Sequence,
            4 => Self::BusStatus0,
            5 => Self::BusStatus1,
            6 => Self::FifoCount,
            7 => Self::Exception,
            8 => Self::Error,
            9 => Self::InterruptMask,
            10 => Self::Interrupt,
            11 => Self::Source,
            12 => Self::Destination,
            13 => Self::Synchronous,
            14 => Self::ChipId,
            _ => Self::TimeOut,
        }
    }
}

/// Bits of the exception register.
pub mod exception {
    pub const PHASE: u8 = 0x02;
    pub const TIME_OUT: u8 = 0x01;
}

/// Bits of the error register.
pub mod error {
    pub const DISCONNECTED: u8 = 0x40;
    pub const SEQUENCE: u8 = 0x10;
}

/// Bits of the interrupt register and its mask.
pub mod interrupt {
    pub const ERROR: u8 = 0x04;
    pub const EXCEPTION: u8 = 0x02;
    pub const DONE: u8 = 0x01;
    pub(crate) const ALL: u8 = 0x07;
}

const REQ: u8 = 0x20;
const ACK: u8 = 0x10;
const ATN: u8 = 0x08;
const RST: u8 = 0x80;
const BSY: u8 = 0x40;
const SEL: u8 = 0x20;

/// Way the data of a DMA request moves.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    /// The controller wants a byte.
    ToController,
    /// The controller has a byte.
    FromController,
}

/// The lines that the sequencer drives.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[expect(clippy::struct_excessive_bools, reason = "independent signal lines")]
struct Lines {
    #[id(1)]
    bsy: bool,
    #[id(2)]
    sel: bool,
    #[id(3)]
    atn: bool,
    #[id(4)]
    ack: bool,
    /// The byte on the data lines counts.
    #[id(5)]
    drives: bool,
    #[id(6)]
    data: u8,
}

impl Lines {
    const FREE: Self = Self {
        bsy: false,
        sel: false,
        atn: false,
        ack: false,
        drives: false,
        data: 0,
    };
}

/// The controller.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Mesh {
    #[id(1)]
    chip_id: u8,
    /// Bytes still to go into the FIFO; the register shows the low 16 bits.
    #[id(2)]
    count: u32,
    /// The oldest byte is the first.
    #[id(3)]
    fifo: [u8; FIFO_BYTES],
    #[id(4)]
    held: u8,
    #[id(5)]
    sequence: u8,
    #[id(6)]
    exception: u8,
    #[id(7)]
    error: u8,
    #[id(8)]
    mask: u8,
    #[id(9)]
    done: bool,
    #[id(10)]
    source: u8,
    #[id(11)]
    destination: u8,
    #[id(12)]
    synchronous: u8,
    #[id(13)]
    time_out: u8,
    #[id(14)]
    step: Step,
    /// Clocks to the end of a step that takes time.
    #[id(15)]
    timer: u32,
    /// A target has answered a selection and is on the bus.
    #[id(16)]
    connected: bool,
    #[id(17)]
    lines: Lines,
    /// What the program asserts through the bus status registers.
    #[id(18)]
    manual: [u8; 2],
}

impl Mesh {
    /// A controller after power-on, which reports `chip_id`.
    #[must_use]
    pub const fn new(chip_id: u8) -> Self {
        Self {
            chip_id,
            count: 0,
            fifo: [0; FIFO_BYTES],
            held: 0,
            sequence: 0,
            exception: 0,
            error: 0,
            mask: 0,
            done: false,
            source: 7,
            destination: 0,
            synchronous: 0,
            time_out: 0,
            step: Step::Idle,
            timer: 0,
            connected: false,
            lines: Lines::FREE,
            manual: [0; 2],
        }
    }

    /// The reset line of the machine.
    pub fn reset(&mut self, bus: &mut impl ScsiBus) {
        *self = Self::new(self.chip_id);
        self.drive(bus);
    }

    /// The interrupt output.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.pending() & self.mask != 0
    }

    /// The interrupt register, without the mask.
    #[must_use]
    pub const fn pending(&self) -> u8 {
        let mut pending = 0;
        if self.error != 0 {
            pending |= interrupt::ERROR;
        }
        if self.exception != 0 {
            pending |= interrupt::EXCEPTION;
        }
        if self.done {
            pending |= interrupt::DONE;
        }
        pending
    }

    /// Reads a register at the clock to which the controller has run.
    pub fn read(&mut self, register: Register, bus: &mut impl ScsiBus) -> u8 {
        let [low, high, ..] = self.count.to_le_bytes();
        match register {
            Register::CountLow => low,
            Register::CountHigh => high,
            Register::Fifo => {
                if self.has_dma() {
                    return 0;
                }
                let byte = self.pull().unwrap_or(0);
                self.settle(bus);
                byte
            }
            Register::Sequence => self.sequence,
            Register::BusStatus0 => self.bus_status_0(bus),
            Register::BusStatus1 => self.bus_status_1(bus),
            Register::FifoCount => self.held,
            Register::Exception => self.exception,
            Register::Error => self.error,
            Register::InterruptMask => self.mask,
            Register::Interrupt => self.pending(),
            Register::Source => self.source,
            Register::Destination => self.destination,
            Register::Synchronous => self.synchronous,
            Register::ChipId => self.chip_id,
            Register::TimeOut => self.time_out,
        }
    }

    /// Writes a register at the clock to which the controller has run.
    pub fn write(&mut self, register: Register, value: u8, bus: &mut impl ScsiBus) {
        match register {
            Register::CountLow => self.count = self.count & 0xFF00 | u32::from(value),
            Register::CountHigh => self.count = self.count & 0x00FF | u32::from(value) << 8,
            Register::Fifo if self.has_dma() => {}
            Register::Fifo => {
                if self.push(value) && self.output() {
                    self.count = self.count.saturating_sub(1);
                }
                self.settle(bus);
            }
            Register::Sequence => self.command(value, bus),
            Register::BusStatus0 => {
                self.manual[0] = value & (ACK | ATN);
                self.drive(bus);
                self.settle(bus);
            }
            Register::BusStatus1 => {
                self.manual[1] = value & RST;
                if self.manual[1] != 0 {
                    self.stop();
                    self.connected = false;
                    self.lines = Lines::FREE;
                }
                self.drive(bus);
                self.settle(bus);
            }
            Register::Exception => self.exception &= !value,
            Register::Error => self.error &= !value,
            Register::InterruptMask => self.mask = value & interrupt::ALL,
            Register::Interrupt => {
                if value & interrupt::ERROR != 0 {
                    self.error = 0;
                }
                if value & interrupt::EXCEPTION != 0 {
                    self.exception = 0;
                }
                if value & interrupt::DONE != 0 {
                    self.done = false;
                }
            }
            Register::Source => self.source = value & 7,
            Register::Destination => self.destination = value & 7,
            Register::Synchronous => self.synchronous = value,
            Register::TimeOut => self.time_out = value,
            Register::FifoCount | Register::ChipId => {}
        }
    }

    /// The transfer that the controller asks of DMA now, one byte at a time.
    #[must_use]
    pub const fn dma_request(&self) -> Option<Direction> {
        if !self.has_dma() {
            None
        } else if self.output() && self.count != 0 && (self.held as usize) < FIFO_BYTES {
            Some(Direction::ToController)
        } else if self.input() && self.held != 0 {
            Some(Direction::FromController)
        } else {
            None
        }
    }

    /// Takes the byte of a request [`Direction::FromController`].
    pub fn dma_read(&mut self, bus: &mut impl ScsiBus) -> Option<u8> {
        if self.dma_request() != Some(Direction::FromController) {
            return None;
        }
        let byte = self.pull();
        self.settle(bus);
        byte
    }

    /// Gives the byte of a request [`Direction::ToController`]. Returns
    /// `false` when there is none.
    pub fn dma_write(&mut self, byte: u8, bus: &mut impl ScsiBus) -> bool {
        if self.dma_request() != Some(Direction::ToController) {
            return false;
        }
        self.push(byte);
        self.count -= 1;
        self.settle(bus);
        true
    }

    /// Whether the controller can be in this state.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.held as usize <= FIFO_BYTES
            && self.count <= 0x1_0000
            && self.mask <= interrupt::ALL
            && self.source < 8
            && self.destination < 8
            && self.manual[0] & !(ACK | ATN) == 0
            && self.manual[1] & !RST == 0
            && self.step.is_valid(self.sequence)
            && self.timer <= self.step.longest()
            && (self.timer != 0) == (self.step.longest() != 0)
            && self.exception & !(exception::PHASE | exception::TIME_OUT) == 0
            && self.error & !(error::DISCONNECTED | error::SEQUENCE) == 0
            && (self.step.is_idle() || self.pending() == 0)
    }

    const fn push(&mut self, byte: u8) -> bool {
        if self.held as usize == FIFO_BYTES {
            return false;
        }
        self.fifo[self.held as usize] = byte;
        self.held += 1;
        true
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
            rst: self.manual[1] & RST != 0,
            sel: self.lines.sel,
            atn: self.atn(),
            ack: self.ack(),
            data: self.lines.drives.then_some(self.lines.data),
        });
    }

    const fn atn(&self) -> bool {
        self.lines.atn || self.manual[0] & ATN != 0
    }

    const fn ack(&self) -> bool {
        self.lines.ack || self.manual[0] & ACK != 0
    }

    fn bus_status_0(&self, bus: &impl ScsiBus) -> u8 {
        let target = bus.target();
        let line = |level: bool, bit: u8| if level { bit } else { 0 };
        target.phase.code() | line(target.req, REQ) | line(self.ack(), ACK) | line(self.atn(), ATN)
    }

    fn bus_status_1(&self, bus: &impl ScsiBus) -> u8 {
        let busy = self.lines.bsy || bus.target().phase != ScsiPhase::BusFree;
        let line = |level: bool, bit: u8| if level { bit } else { 0 };
        self.manual[1] | line(busy, BSY) | line(self.lines.sel, SEL)
    }
}
