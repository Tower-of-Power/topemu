// SPDX-License-Identifier: MPL-2.0
//! The 3850 CPU: registers, the cycle sequencer and instruction semantics
//! (crate header §3 to §6).

use top_state::{MemBlock, Pod, StateError, Stateful};

use crate::{
    alu::{self, ARITHMETIC, CARRY, ICB, Outcome},
    decode::{DECODE, Op, Reg},
    romc::{CycleLength, Romc},
    sequence::{self, Drive, Latch, Step},
};

/// Scratchpad byte J, the save slot of the status register.
const J: usize = 9;
const ISAR_MASK: u8 = 0x3f;
const ISAR_LOW: u8 = 0x07;
const ISAR_HIGH: u8 = 0x38;
const W_MASK: u8 = ARITHMETIC | ICB;

/// Reset sequence in progress (§6.4).
const PHASE_RESET: u8 = 0;
/// Executing the instruction in `opcode`.
const PHASE_RUN: u8 = 1;
/// Interrupt acknowledge in progress (§6.1).
const PHASE_INTERRUPT: u8 = 2;

/// The registers inside the 3850. PC0, PC1, DC0 and DC1 are not here: they
/// are in the memory devices ([`crate::AddressRegisters`]).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Registers {
    /// Accumulator.
    #[id(1)]
    pub a: u8,
    /// Status register W, five bits: ICB, overflow, zero, carry, sign.
    #[id(2)]
    pub w: u8,
    /// Indirect scratchpad address register, six bits.
    #[id(3)]
    pub isar: u8,
    /// The 64-byte scratchpad. Bytes 9 to 15 are J, HU, HL, KU, KL, QU, QL.
    #[id(4)]
    pub scratchpad: [u8; 64],
    /// Output latches of the two I/O ports inside the CPU, as the program
    /// wrote them (logic 1 is the low pin level, §7.1).
    #[id(5)]
    pub port: [u8; 2],
}

impl Registers {
    /// Every register zero. Real power-on contents are not specified
    /// (U-4064): only PC0 and ICB are defined by reset.
    pub const ZERO: Self = Self {
        a: 0,
        w: 0,
        isar: 0,
        scratchpad: [0; 64],
        port: [0; 2],
    };

    /// Resolves a scratchpad operand and applies the ISAR step, which happens
    /// after the access (§3.1). Call once per instruction.
    fn locate(&mut self, reg: Reg) -> usize {
        let pointed = usize::from(self.isar & ISAR_MASK);
        match reg {
            Reg::Direct(index) => usize::from(index & 0x0f),
            Reg::Isar => pointed,
            Reg::IsarInc => {
                self.isar = (self.isar & ISAR_HIGH) | (self.isar.wrapping_add(1) & ISAR_LOW);
                pointed
            }
            Reg::IsarDec => {
                self.isar = (self.isar & ISAR_HIGH) | (self.isar.wrapping_sub(1) & ISAR_LOW);
                pointed
            }
        }
    }

    fn set_status(&mut self, status: u8) {
        self.w = (self.w & ICB) | (status & ARITHMETIC);
    }

    /// Stores a result in the accumulator with its status.
    fn accumulate(&mut self, outcome: Outcome) {
        self.a = outcome.value;
        self.set_status(outcome.status);
    }
}

impl Default for Registers {
    fn default() -> Self {
        Self::ZERO
    }
}

/// One machine cycle as the CPU presents it on its pins.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Cycle {
    /// The command on the ROMC lines.
    pub romc: Romc,
    /// Four or six periods of Φ.
    pub length: CycleLength,
    /// The byte the CPU drives on the data bus, when it drives.
    pub drive: Option<u8>,
}

/// Levels the CPU samples at the end of a cycle.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct Inputs {
    /// The INT REQ line is asserted (low at the pin).
    pub int_req: bool,
    /// The logical value an `INS 0` and an `INS 1` read now: the output
    /// latch wired with what the board drives at the pins, expressed in
    /// the program's inverted logic (§7.1). The board computes it from
    /// [`F3850::port_latch`].
    pub port_pins: [u8; 2],
}

/// The board's side of one cycle, for [`F3850::step_cycle`].
pub trait Bus {
    /// Runs the cycle on every memory device and returns the byte on the data
    /// bus at its end (the CPU's own byte when `cycle.drive` is set and no
    /// device drives).
    fn cycle(&mut self, cycle: Cycle) -> u8;
    /// The levels at the end of that cycle.
    fn inputs(&mut self) -> Inputs;
}

/// The saved CPU: registers and the position inside the current sequence.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Snapshot {
    #[id(1)]
    pub(crate) registers: Registers,
    /// The instruction being executed. It was fetched by the closing cycle of
    /// the one before.
    #[id(2)]
    pub(crate) opcode: u8,
    /// Index of the pending cycle in the sequence; equal to the sequence
    /// length when the pending cycle is the closing fetch.
    #[id(3)]
    pub(crate) row: u8,
    #[id(4)]
    pub(crate) phase: u8,
    /// The branch test of the current instruction, taken when it was fetched.
    #[id(5)]
    pub(crate) taken: bool,
    /// INT REQ as sampled at the end of the previous cycle (§6.3, U-4062).
    #[id(6)]
    pub(crate) request: bool,
    /// The port number fetched by `IN` or `OUT`.
    #[id(7)]
    pub(crate) port: u8,
}

/// A Fairchild 3850 (also Mostek MK3850) central processing unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct F3850 {
    state: Snapshot,
}

impl Default for F3850 {
    fn default() -> Self {
        Self::new()
    }
}

impl F3850 {
    /// A CPU at power-on: about to run the reset sequence.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: Snapshot {
                registers: Registers::ZERO,
                opcode: 0,
                row: 0,
                phase: PHASE_RESET,
                taken: false,
                request: false,
                port: 0,
            },
        }
    }

    /// EXT RES released: clear ICB and start the reset sequence. The other
    /// registers, the scratchpad and the port latches keep their contents.
    pub fn reset(&mut self) {
        self.state.registers.w &= !ICB;
        self.state.row = 0;
        self.state.phase = PHASE_RESET;
        self.state.taken = false;
        self.state.request = false;
    }

    #[must_use]
    pub const fn registers(&self) -> &Registers {
        &self.state.registers
    }

    /// Debugger access. Values are masked to the register widths on the next
    /// use, not here.
    pub fn registers_mut(&mut self) -> &mut Registers {
        &mut self.state.registers
    }

    /// The latch of CPU port 0 or 1 as the program wrote it.
    #[must_use]
    pub const fn port_latch(&self, port: usize) -> u8 {
        self.state.registers.port[port & 1]
    }

    /// The opcode of the instruction in progress, if one is.
    #[must_use]
    pub const fn opcode(&self) -> Option<u8> {
        if self.state.phase == PHASE_RUN {
            Some(self.state.opcode)
        } else {
            None
        }
    }

    /// True when the pending cycle is the first one of an instruction.
    #[must_use]
    pub const fn at_instruction_start(&self) -> bool {
        self.state.phase == PHASE_RUN && self.state.row == 0
    }

    /// Distance from a device's PC0 back to the opcode, for a debugger
    /// attaching between cycles. Once a jump or taken branch has replaced
    /// PC0 the fetch can only be known from an observation of that cycle.
    #[must_use]
    pub fn fetch_distance(&self) -> Option<u16> {
        self.opcode()?;
        let mut bytes = 1;
        for step in self.steps().iter().take(usize::from(self.state.row)) {
            match step.romc {
                Romc::FetchOperand => bytes += 1,
                Romc::BranchRelative if !self.state.taken => bytes += 1,
                Romc::BranchRelative
                | Romc::ReturnAddress
                | Romc::FetchPc0Low
                | Romc::CallLow
                | Romc::LoadPc0High
                | Romc::LoadPc0Low => return None,
                _ => {}
            }
        }
        Some(bytes)
    }

    /// Scratchpad destination of the pending cycle, including a write that
    /// leaves the byte unchanged. Resolve ISAR before any auto-increment.
    #[must_use]
    pub fn scratch_write(&self) -> Option<u8> {
        if let Some(step) = self.step() {
            return match step.latch {
                Latch::Scratch(index) => Some(index),
                _ => None,
            };
        }
        self.opcode()?;
        match self.op() {
            Op::StoreA(Reg::Direct(index)) | Op::Ds(Reg::Direct(index)) => Some(index),
            Op::StoreA(_) | Op::Ds(_) => Some(self.registers().isar & ISAR_MASK),
            Op::LrJW => Some(9),
            _ => None,
        }
    }

    /// True when the instruction in progress has no documented behaviour
    /// (U-4060). It runs as a one-cycle no-operation.
    #[must_use]
    pub fn executing_undefined(&self) -> bool {
        self.state.phase == PHASE_RUN && self.op() == Op::Undefined
    }

    #[must_use]
    pub const fn snapshot(&self) -> Snapshot {
        self.state
    }

    /// # Errors
    /// Rejects register values wider than the registers and positions outside
    /// the sequence they belong to.
    pub fn restore(&mut self, snapshot: &Snapshot) -> Result<(), StateError> {
        <Self as Stateful>::validate(snapshot, &())?;
        self.state = *snapshot;
        Ok(())
    }

    fn op(&self) -> Op {
        DECODE[usize::from(self.state.opcode)]
    }

    fn steps(&self) -> &'static [Step] {
        steps_of(&self.state)
    }

    /// True when the closing cycle of the current instruction acknowledges an
    /// interrupt instead of fetching (§6.1 to §6.3).
    fn acknowledging(&self) -> bool {
        self.state.phase == PHASE_RUN
            && self.state.request
            && self.state.registers.w & ICB != 0
            && !self.op().defers_interrupt()
    }

    /// The pending step, or `None` for the closing cycle.
    fn step(&self) -> Option<Step> {
        let step = *self.steps().get(usize::from(self.state.row))?;
        if step.romc == Romc::BranchRelative && !self.state.taken {
            return Some(sequence::BRANCH_NOT_TAKEN);
        }
        Some(step)
    }

    /// The pending machine cycle. It is stable until [`Self::complete_cycle`].
    #[must_use]
    pub fn request(&self) -> Cycle {
        let Some(step) = self.step() else {
            return if self.acknowledging() {
                // The freeze cycle takes the slot of the fetch, so PC0 still
                // addresses the instruction that did not run. Its length is
                // U-4062; the timing figures show a short cycle.
                Cycle {
                    romc: Romc::FreezeInterrupt,
                    length: CycleLength::Short,
                    drive: None,
                }
            } else {
                Cycle {
                    romc: Romc::FetchOpcode,
                    length: if self.state.phase == PHASE_RUN {
                        sequence::fetch_length(self.op())
                    } else {
                        CycleLength::Short
                    },
                    drive: None,
                }
            };
        };
        let registers = &self.state.registers;
        let drive = match step.drive {
            Drive::None => None,
            Drive::A => Some(registers.a),
            Drive::Scratch(index) => Some(registers.scratchpad[usize::from(index & ISAR_MASK)]),
            Drive::Port => Some(self.state.opcode & 0x0f),
            Drive::Zero => Some(0),
        };
        Cycle {
            romc: step.romc,
            length: step.length,
            drive,
        }
    }

    /// Retires the pending cycle. `data` is the byte on the data bus at the
    /// end of the cycle, whoever drove it. Returns true when the cycle closed
    /// an instruction (or the reset or acknowledge sequence).
    pub fn complete_cycle(&mut self, data: u8, inputs: Inputs) -> bool {
        let closed = if let Some(step) = self.step() {
            self.latch(step.latch, data, inputs);
            self.state.row += 1;
            false
        } else {
            self.close(data, inputs);
            true
        };
        self.state.request = inputs.int_req;
        closed
    }

    /// Runs one cycle against a board.
    pub fn step_cycle(&mut self, bus: &mut impl Bus) -> (Cycle, bool) {
        let cycle = self.request();
        let data = bus.cycle(cycle);
        let inputs = bus.inputs();
        (cycle, self.complete_cycle(data, inputs))
    }

    fn latch(&mut self, latch: Latch, data: u8, inputs: Inputs) {
        match latch {
            Latch::None => {}
            Latch::A => self.state.registers.a = data,
            Latch::Scratch(index) => {
                self.state.registers.scratchpad[usize::from(index & ISAR_MASK)] = data;
            }
            Latch::Operand => self.execute_operand(data),
            Latch::PortAddress => self.state.port = data,
            Latch::Input => {
                // `IN 0` and `IN 1` read the CPU's own ports (§7.2).
                let value = match (self.op(), self.state.port) {
                    (Op::In, port @ 0..=1) => inputs.port_pins[usize::from(port)],
                    _ => data,
                };
                self.state.registers.accumulate(alu::logic(value));
            }
            Latch::Output => {
                if let port @ 0..=1 = self.state.port {
                    self.state.registers.port[usize::from(port)] = self.state.registers.a;
                }
            }
            Latch::Execute => {
                if self.state.phase == PHASE_INTERRUPT {
                    // ROMC 13: the request is taken and further ones are held off.
                    self.state.registers.w &= !ICB;
                } else {
                    self.execute(inputs);
                }
            }
        }
    }

    /// The closing cycle: the work of a one-cycle instruction, then either
    /// the next opcode or the start of the acknowledge sequence.
    fn close(&mut self, data: u8, inputs: Inputs) {
        let acknowledging = self.acknowledging();
        if self.state.phase == PHASE_RUN && self.steps().is_empty() {
            self.execute(inputs);
        }
        self.state.row = 0;
        if acknowledging {
            self.state.phase = PHASE_INTERRUPT;
            self.state.taken = false;
            return;
        }
        self.state.phase = PHASE_RUN;
        self.state.opcode = data;
        let registers = &self.state.registers;
        self.state.taken = match DECODE[usize::from(data)] {
            Op::Bt(mask) => registers.w & mask != 0,
            Op::Bf(mask) => registers.w & mask == 0,
            Op::Br7 => registers.isar & ISAR_LOW != ISAR_LOW,
            _ => false,
        };
    }

    /// Instructions whose second operand arrives on the data bus (§4).
    fn execute_operand(&mut self, data: u8) {
        let op = self.op();
        let registers = &mut self.state.registers;
        let a = registers.a;
        match op {
            Op::Ni | Op::Nm => registers.accumulate(alu::logic(a & data)),
            Op::Oi | Op::Om => registers.accumulate(alu::logic(a | data)),
            Op::Xi | Op::Xm => registers.accumulate(alu::logic(a ^ data)),
            Op::Ai | Op::Am => registers.accumulate(alu::add(a, data, false)),
            Op::Amd => registers.accumulate(alu::add_decimal(a, data)),
            Op::Ci | Op::Cm => registers.set_status(alu::compare(a, data).status),
            _ => {}
        }
    }

    /// Instructions that work inside the CPU (§4). Instructions whose effect
    /// is carried by their bus cycles alone do nothing here.
    fn execute(&mut self, inputs: Inputs) {
        let op = self.op();
        let registers = &mut self.state.registers;
        let a = registers.a;
        match op {
            Op::LoadA(reg) => {
                let index = registers.locate(reg);
                registers.a = registers.scratchpad[index];
            }
            Op::StoreA(reg) => {
                let index = registers.locate(reg);
                registers.scratchpad[index] = a;
            }
            // Bits 7 and 6 read as zero (U-4064).
            Op::LrAIs => registers.a = registers.isar & ISAR_MASK,
            Op::LrIsA => registers.isar = a & ISAR_MASK,
            Op::Sr1 => registers.accumulate(alu::logic(a >> 1)),
            Op::Sl1 => registers.accumulate(alu::logic(a << 1)),
            Op::Sr4 => registers.accumulate(alu::logic(a >> 4)),
            Op::Sl4 => registers.accumulate(alu::logic(a << 4)),
            Op::Com => registers.accumulate(alu::logic(!a)),
            Op::Lnk => {
                let carry = registers.w & CARRY != 0;
                registers.accumulate(alu::add(a, 0, carry));
            }
            Op::Di => registers.w &= !ICB,
            Op::Ei => registers.w |= ICB,
            Op::LrWJ => registers.w = registers.scratchpad[J] & W_MASK,
            // Bits 7 to 5 of J are written as zero (U-4064).
            Op::LrJW => registers.scratchpad[J] = registers.w & W_MASK,
            Op::Inc => registers.accumulate(alu::add(a, 1, false)),
            Op::Ds(reg) => {
                let index = registers.locate(reg);
                let outcome = alu::add(registers.scratchpad[index], 0xff, false);
                registers.scratchpad[index] = outcome.value;
                registers.set_status(outcome.status);
            }
            Op::Lisu(digit) => registers.isar = (registers.isar & ISAR_LOW) | (digit << 3),
            Op::Lisl(digit) => registers.isar = (registers.isar & ISAR_HIGH) | digit,
            Op::Lis(value) => registers.a = value,
            Op::Ins(port @ 0..=1) => {
                registers.accumulate(alu::logic(inputs.port_pins[usize::from(port)]));
            }
            Op::Outs(port @ 0..=1) => registers.port[usize::from(port)] = a,
            Op::As(reg) => {
                let index = registers.locate(reg);
                registers.accumulate(alu::add(a, registers.scratchpad[index], false));
            }
            Op::Asd(reg) => {
                let index = registers.locate(reg);
                registers.accumulate(alu::add_decimal(a, registers.scratchpad[index]));
            }
            Op::Xs(reg) => {
                let index = registers.locate(reg);
                registers.accumulate(alu::logic(a ^ registers.scratchpad[index]));
            }
            Op::Ns(reg) => {
                let index = registers.locate(reg);
                registers.accumulate(alu::logic(a & registers.scratchpad[index]));
            }
            // Undefined opcodes run as a one-cycle no-operation (U-4060).
            _ => {}
        }
    }
}

fn steps_of(state: &Snapshot) -> &'static [Step] {
    match state.phase {
        PHASE_RESET => sequence::RESET,
        PHASE_INTERRUPT => sequence::INTERRUPT,
        _ => sequence::steps(DECODE[usize::from(state.opcode)]),
    }
}

impl Stateful for F3850 {
    type Scalars = Snapshot;
    type Config = ();
    const CHUNK: [u8; 4] = *b"F850";
    const VERSION: u16 = 1;

    fn config(&self) -> &() {
        &()
    }
    fn save_scalars(&self, out: &mut Snapshot) {
        *out = self.state;
    }
    fn load_scalars(&mut self, src: &Snapshot) {
        self.state = *src;
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}

    fn validate(s: &Snapshot, _config: &()) -> Result<(), StateError> {
        if s.registers.w & !W_MASK != 0
            || s.registers.isar & !ISAR_MASK != 0
            || s.phase > PHASE_INTERRUPT
            || usize::from(s.row) > steps_of(s).len()
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}
