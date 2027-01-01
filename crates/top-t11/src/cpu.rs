// SPDX-License-Identifier: MPL-2.0
//! State of the processor, its bus, and what happens between instructions.

use top_state::{Pod, StateError};

use crate::timing;

pub const CARRY: u8 = 0x01;
pub const OVERFLOW: u8 = 0x02;
pub const ZERO: u8 = 0x04;
pub const NEGATIVE: u8 = 0x08;
pub const TRACE: u8 = 0x10;
pub const PRIORITY: u8 = 0xe0;

pub(crate) const SP: usize = 6;
pub(crate) const PC: usize = 7;

/// The coded request lines CP3..CP0, one bit each.
const CODED: u8 = 0x0f;
const HALT_LINE: u8 = 0x10;
const POWER_FAIL: u8 = 0x20;
const TRACE_TRAP: u8 = 0x40;

pub(crate) const VECTOR_ILLEGAL: u16 = 0o4;
pub(crate) const VECTOR_RESERVED: u16 = 0o10;
const VECTOR_TRACE: u16 = 0o14;
const VECTOR_POWER_FAIL: u16 = 0o24;

/// Vectors of the coded requests, indexed by the code (lib.rs).
const VECTORS: [u16; 16] = [
    0, 0o70, 0o64, 0o60, 0o134, 0o130, 0o124, 0o120, 0o114, 0o110, 0o104, 0o100, 0o154, 0o150,
    0o144, 0o140,
];
/// Priorities of the coded requests.
const PRIORITIES: [u8; 16] = [0, 4, 4, 4, 5, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7];

/// Start addresses, by mode word bits 15:13.
const STARTS: [u16; 8] = [
    0xc000, 0x8000, 0x4000, 0x2000, 0x1000, 0x0000, 0xf600, 0xf400,
];

/// What the processor reads and writes. Addresses are even.
pub trait Bus {
    fn read(&mut self, address: u16) -> u16;

    /// An instruction word or an index word.
    #[inline]
    fn fetch(&mut self, address: u16) -> u16 {
        self.read(address)
    }

    /// The read before a write that does not use it (quirk 3). A board can
    /// skip it where a read has no effect.
    #[inline]
    fn read_ahead(&mut self, address: u16) {
        let _ = self.read(address);
    }

    /// `lanes` has ones in the bytes that are written: `0x00ff`, `0xff00`
    /// or `0xffff`. A byte is present on both halves of `data`.
    fn write(&mut self, address: u16, data: u16, lanes: u16);

    /// The `RESET` instruction pulses the bus clear line.
    fn bus_clear(&mut self) {}
}

/// The processor.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct T11 {
    #[id(1)]
    pub(crate) registers: [u16; 8],
    /// The mode word latched at power-up.
    #[id(2)]
    mode: u16,
    #[id(3)]
    pub(crate) status: u8,
    /// Coded lines in bits 3:0, then the latched halt, power-fail and trace
    /// requests.
    #[id(4)]
    requests: u8,
    #[id(5)]
    pub(crate) waiting: bool,
}

impl T11 {
    /// Tag of the chip's state in every machine that has one. The layout is
    /// registered in `schemas/shared.lock`.
    pub const CHUNK: [u8; 4] = *b"DT11";
    pub const VERSION: u16 = 1;

    /// The processor after power-up with this mode word. General registers
    /// hold no defined value; they start at zero.
    #[must_use]
    pub const fn new(mode: u16) -> Self {
        let mut registers = [0; 8];
        registers[SP] = 0o376;
        registers[PC] = STARTS[(mode >> 13) as usize];
        Self {
            registers,
            mode,
            status: PRIORITY,
            requests: 0,
            waiting: false,
        }
    }

    /// Power-up again. The coded lines keep their levels.
    pub fn reset(&mut self) {
        let lines = self.requests & CODED;
        let general = self.registers;
        *self = Self::new(self.mode);
        self.registers[..SP].copy_from_slice(&general[..SP]);
        self.requests = lines;
    }

    /// R0 to R7.
    #[must_use]
    pub const fn registers(&self) -> &[u16; 8] {
        &self.registers
    }

    pub fn set_register(&mut self, index: usize, value: u16) {
        self.registers[index & 7] = value;
    }

    /// The address of the next instruction.
    #[must_use]
    pub const fn pc(&self) -> u16 {
        self.registers[PC]
    }

    /// The processor status byte.
    #[must_use]
    pub const fn status(&self) -> u8 {
        self.status
    }

    pub fn set_status(&mut self, value: u8) {
        self.status = value;
    }

    /// Levels of CP3..CP0 in bits 3:0, one for an asserted line.
    #[inline]
    pub fn set_request_lines(&mut self, lines: u8) {
        self.requests = self.requests & !CODED | lines & CODED;
    }

    /// A new assertion of the halt line.
    pub fn request_halt(&mut self) {
        self.requests |= HALT_LINE;
    }

    /// A new assertion of the power-fail line.
    pub fn request_power_fail(&mut self) {
        self.requests |= POWER_FAIL;
    }

    /// Whether a `WAIT` holds the processor and no request ends it.
    #[inline]
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.waiting && !self.is_due()
    }

    /// Whether the next step is an instruction, not an entry or a poll of
    /// `WAIT`.
    #[must_use]
    pub fn starts_instruction(&self) -> bool {
        !(self.waiting || self.requests != 0 && self.is_due())
    }

    /// Clocks of the whole polls that cover `clocks`, when nothing ends the
    /// `WAIT` before. The caller then treats them as a step.
    #[inline]
    #[must_use]
    pub const fn idle(clocks: u32) -> u32 {
        clocks.div_ceil(timing::WAIT_POLL) * timing::WAIT_POLL
    }

    fn is_due(&self) -> bool {
        self.requests & !CODED != 0
            || PRIORITIES[usize::from(self.requests & CODED)] > self.status >> 5
    }

    /// Runs one instruction, one entry or one poll of `WAIT`, and returns
    /// its clocks.
    #[inline]
    pub fn step<B: Bus>(&mut self, bus: &mut B) -> u32 {
        if self.requests != 0 && self.is_due() {
            return self.attend(bus);
        }
        if self.waiting {
            return timing::WAIT_POLL;
        }
        if self.status & TRACE != 0 {
            self.requests |= TRACE_TRAP;
        }
        let opcode = self.fetch(bus);
        self.execute(bus, opcode)
    }

    #[inline(never)]
    fn attend<B: Bus>(&mut self, bus: &mut B) -> u32 {
        self.waiting = false;
        if self.requests & HALT_LINE != 0 {
            self.requests &= !HALT_LINE;
            self.halt(bus);
            timing::HALT
        } else if self.requests & POWER_FAIL != 0 {
            self.requests &= !POWER_FAIL;
            self.enter(bus, VECTOR_POWER_FAIL);
            timing::INTERRUPT
        } else if self.requests & TRACE_TRAP != 0 {
            self.enter(bus, VECTOR_TRACE);
            timing::TRAP
        } else {
            self.enter(bus, VECTORS[usize::from(self.requests & CODED)]);
            timing::INTERRUPT
        }
    }

    /// Stacks the processor and continues at the restart address.
    pub(crate) fn halt<B: Bus>(&mut self, bus: &mut B) {
        self.push(bus, u16::from(self.status));
        self.push(bus, self.registers[PC]);
        self.registers[PC] = STARTS[usize::from(self.mode >> 13)] + 4;
        self.status = PRIORITY;
        self.cancel_trace();
    }

    /// Loads PC and PS from a vector and stacks the old ones (quirk 2).
    pub(crate) fn enter<B: Bus>(&mut self, bus: &mut B, vector: u16) {
        let pc = bus.read(vector);
        let status = bus.read(vector + 2).to_le_bytes()[0];
        self.push(bus, u16::from(self.status));
        self.push(bus, self.registers[PC]);
        self.registers[PC] = pc;
        self.status = status;
        self.cancel_trace();
    }

    pub(crate) fn cancel_trace(&mut self) {
        self.requests &= !TRACE_TRAP;
    }

    pub(crate) fn request_trace(&mut self) {
        self.requests |= TRACE_TRAP;
    }

    #[inline]
    pub(crate) fn fetch<B: Bus>(&mut self, bus: &mut B) -> u16 {
        let address = self.registers[PC];
        self.registers[PC] = address.wrapping_add(2);
        bus.fetch(address & !1)
    }

    pub(crate) fn push<B: Bus>(&mut self, bus: &mut B, value: u16) {
        self.registers[SP] = self.registers[SP].wrapping_sub(2);
        bus.write(self.registers[SP] & !1, value, 0xffff);
    }

    pub(crate) fn pull<B: Bus>(&mut self, bus: &mut B) -> u16 {
        let address = self.registers[SP];
        self.registers[SP] = address.wrapping_add(2);
        bus.read(address & !1)
    }

    /// Checks the invariants a restored state must satisfy.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] when the mode word is not the
    /// one of the board, or a request is not one the chip has.
    pub fn validate(&self, mode: u16) -> Result<(), StateError> {
        let known = CODED | HALT_LINE | POWER_FAIL | TRACE_TRAP;
        if self.mode == mode && self.requests & !known == 0 {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}
