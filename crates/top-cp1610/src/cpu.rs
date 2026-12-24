// SPDX-License-Identifier: MPL-2.0
//! Instruction execution over phase-labelled machine cycles.
//!
//! One call to [`Cpu::step`] runs one whole instruction (or one interrupt
//! entry) and issues every machine cycle of it through [`Bus::cycle`], so the
//! board sees each bus phase in order. A resumable per-cycle form is plan
//! ticket A3.

use top_state::StateError;

use crate::{
    Alu, Bus, DECLE_MASK, FLAG_C, FLAG_O, FLAG_S, FLAG_Z, Lines, Mode, Op, PC, Phase, Registers,
    SP, ShiftKind, Snapshot, Unary, decode, state::FLAGS_MASK,
};

/// What a step did.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Event {
    /// One instruction ran.
    Executed(Op),
    /// An interrupt was entered. `maskable` tells which request.
    Interrupt { maskable: bool },
    /// The bus was requested after an interruptible instruction. No cycle
    /// ran: the board owns the bus until it releases the request, then calls
    /// [`Cpu::step`] again.
    BusGranted,
    /// The processor is halted. One idle cycle ran.
    Halted,
}

/// Result of [`Cpu::step`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Step {
    /// Machine cycles issued through the bus during this step.
    pub cycles: u8,
    pub event: Event,
}

/// Counts the machine cycles of one step.
struct Cycles<'a, B: Bus> {
    bus: &'a mut B,
    count: u8,
}

impl<B: Bus> Cycles<'_, B> {
    fn cycle(&mut self, phase: Phase, driven: u16) -> u16 {
        self.count += 1;
        self.bus.cycle(phase, driven)
    }

    fn idle(&mut self, cycles: u8) {
        for _ in 0..cycles {
            self.cycle(Phase::Nact, 0);
        }
    }

    /// `BAR`, `NACT`, `DTB`: three cycles.
    fn read(&mut self, address: u16) -> u16 {
        self.cycle(Phase::Bar, address);
        self.idle(1);
        self.cycle(Phase::Dtb, 0)
    }

    /// `BAR`, `NACT`, `DW`, `DWS`: four cycles.
    fn write(&mut self, address: u16, data: u16) {
        self.cycle(Phase::Bar, address);
        self.idle(1);
        self.cycle(Phase::Dw, data);
        self.cycle(Phase::Dws, data);
    }

    /// `BAR`, `NACT`, `ADAR`, `NACT`: the word at `address` becomes the
    /// latched address. Four cycles.
    fn direct(&mut self, address: u16) {
        self.cycle(Phase::Bar, address);
        self.idle(1);
        self.cycle(Phase::Adar, 0);
        self.idle(1);
    }
}

/// A CP1610 at an instruction boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Cpu {
    state: Snapshot,
}

impl Cpu {
    /// The processor before its first reset.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            state: Snapshot::COLD,
        }
    }

    /// The programmer-visible registers.
    #[must_use]
    pub const fn registers(&self) -> &Registers {
        &self.state.registers
    }

    /// Debugger access to the registers. The unused flag bits stay zero.
    pub fn set_registers(&mut self, registers: Registers) {
        self.state.registers = registers;
        self.state.registers.flags &= FLAGS_MASK;
    }

    /// Whether `HLT` stopped the processor.
    #[must_use]
    pub const fn halted(&self) -> bool {
        self.state.halted
    }

    /// The serializable state.
    #[must_use]
    pub const fn snapshot(&self) -> Snapshot {
        self.state
    }

    /// Replaces the state with a validated snapshot.
    ///
    /// # Errors
    /// Returns the validation error and leaves the processor unchanged.
    pub fn restore(&mut self, snapshot: &Snapshot) -> Result<(), StateError> {
        snapshot.validate()?;
        self.state = *snapshot;
        Ok(())
    }

    /// Hardware reset: the board supplies the start address during `IAB`.
    /// Returns the machine cycles used (provisional sequence, U-4310).
    pub fn reset<B: Bus>(&mut self, bus: &mut B) -> u8 {
        let mut cycles = Cycles { bus, count: 0 };
        let start = cycles.cycle(Phase::Iab, 0);
        cycles.idle(1);
        self.state = Snapshot::COLD;
        self.state.registers.r[PC] = start;
        cycles.count
    }

    /// Runs one instruction, one interrupt entry, or reports a bus grant.
    ///
    /// `lines` are the request levels at this instruction boundary.
    pub fn step<B: Bus>(&mut self, bus: &mut B, lines: Lines) -> Step {
        self.latch_requests(lines);
        let mut cycles = Cycles { bus, count: 0 };
        if self.state.halted {
            cycles.idle(1);
            return Step {
                cycles: cycles.count,
                event: Event::Halted,
            };
        }
        if self.state.interruptible {
            if lines.busrq {
                return Step {
                    cycles: 0,
                    event: Event::BusGranted,
                };
            }
            if self.state.intr_pending {
                self.state.intr_pending = false;
                return self.enter_interrupt(&mut cycles, false);
            }
            if self.state.intrm_pending && self.state.registers.interrupt_enable {
                self.state.intrm_pending = false;
                return self.enter_interrupt(&mut cycles, true);
            }
        }
        let pc = self.state.registers.r[PC];
        let word = cycles.read(pc);
        cycles.idle(1);
        self.state.registers.r[PC] = pc.wrapping_add(1);
        let op = decode(word);
        // The double-byte latch covers exactly the instruction after `SDBD`.
        let double = core::mem::take(&mut self.state.registers.double_byte);
        self.execute(&mut cycles, op, double);
        self.state.interruptible = op.interruptible();
        Step {
            cycles: cycles.count,
            event: Event::Executed(op),
        }
    }

    /// Requests are latched on their asserting edge. A maskable request that
    /// ends before it is taken is forgotten (lib.rs note 9).
    fn latch_requests(&mut self, lines: Lines) {
        if lines.intrm && !self.state.seen.intrm {
            self.state.intrm_pending = true;
        } else if !lines.intrm {
            self.state.intrm_pending = false;
        }
        if lines.intr && !self.state.seen.intr {
            self.state.intr_pending = true;
        }
        self.state.seen = lines;
    }

    /// Stores the return address through R6 and takes the new program
    /// counter from the board, in twelve cycles. The position of the idle
    /// cycles is provisional (U-4310).
    fn enter_interrupt<B: Bus>(&mut self, cycles: &mut Cycles<'_, B>, maskable: bool) -> Step {
        let stack = self.state.registers.r[SP];
        let pc = self.state.registers.r[PC];
        cycles.idle(5);
        cycles.cycle(Phase::Intak, stack);
        cycles.idle(1);
        cycles.cycle(Phase::Dw, pc);
        cycles.cycle(Phase::Dws, pc);
        cycles.idle(1);
        self.state.registers.r[SP] = stack.wrapping_add(1);
        let vector = cycles.cycle(Phase::Iab, 0);
        cycles.idle(1);
        self.state.registers.r[PC] = vector;
        // The first instruction of the handler runs before the next sample.
        self.state.interruptible = false;
        Step {
            cycles: cycles.count,
            event: Event::Interrupt { maskable },
        }
    }

    fn execute<B: Bus>(&mut self, cycles: &mut Cycles<'_, B>, op: Op, double: bool) {
        let registers = &mut self.state.registers;
        match op {
            Op::Hlt => self.state.halted = true,
            Op::Sdbd => registers.double_byte = true,
            Op::Eis => registers.interrupt_enable = true,
            Op::Dis => registers.interrupt_enable = false,
            // The pulse of TCI leaves the chip on a pin the Intellivision
            // does not connect (U-4301).
            Op::Tci => {}
            Op::Clrc => registers.set_flag(FLAG_C, false),
            Op::Setc => registers.set_flag(FLAG_C, true),
            Op::Jump => self.jump(cycles),
            Op::Single { op, reg } => {
                self.single(op, reg);
                cycles.idle(if reg >= 6 { 3 } else { 2 });
            }
            Op::Gswd { reg } => {
                registers.r[usize::from(reg)] = u16::from(registers.flags) * 0x0101;
                cycles.idle(2);
            }
            // SIN pulses an unconnected pin (U-4301).
            Op::Nop | Op::Sin => cycles.idle(2),
            Op::Rswd { reg } => {
                registers.flags = registers.r[usize::from(reg)].to_le_bytes()[0] & FLAGS_MASK;
                cycles.idle(2);
            }
            Op::Shift { kind, reg, twice } => {
                self.shift(kind, reg, twice);
                cycles.idle(if twice { 4 } else { 2 });
            }
            Op::Register { op, src, dst } => {
                let left = registers.r[usize::from(dst)];
                let right = registers.r[usize::from(src)];
                if op == Alu::Mov {
                    registers.set_sign_zero(right);
                    registers.r[usize::from(dst)] = right;
                } else {
                    self.alu(op, dst, left, right);
                }
                cycles.idle(if dst >= 6 { 3 } else { 2 });
            }
            Op::Branch {
                condition,
                external,
                backward,
            } => self.branch(cycles, condition, external, backward),
            Op::Mvo { mode, reg } => self.store(cycles, mode, reg),
            Op::Memory { op, mode, reg } => {
                let right = self.operand(cycles, mode, double);
                let registers = &mut self.state.registers;
                if op == Alu::Mov {
                    registers.r[usize::from(reg)] = right;
                } else {
                    let left = registers.r[usize::from(reg)];
                    self.alu(op, reg, left, right);
                }
            }
        }
    }

    /// The jump group: two more decles, twelve cycles in all (lib.rs note 7).
    fn jump<B: Bus>(&mut self, cycles: &mut Cycles<'_, B>) {
        let registers = &mut self.state.registers;
        let pc = registers.r[PC];
        let first = cycles.read(pc) & DECLE_MASK;
        let second = cycles.read(pc.wrapping_add(1)) & DECLE_MASK;
        cycles.idle(2);
        let next = pc.wrapping_add(2);
        match (first >> 8) & 3 {
            0 => registers.r[4] = next,
            1 => registers.r[5] = next,
            2 => registers.r[SP] = next,
            _ => {}
        }
        match first & 3 {
            1 => registers.interrupt_enable = true,
            2 => registers.interrupt_enable = false,
            // The fourth code is not defined by the manual: no change (U-4301).
            _ => {}
        }
        registers.r[PC] = ((first & 0x00fc) << 8) | second;
    }

    fn single(&mut self, op: Unary, reg: u8) {
        let index = usize::from(reg);
        let value = self.state.registers.r[index];
        let result = match op {
            Unary::Incr => value.wrapping_add(1),
            Unary::Decr => value.wrapping_sub(1),
            Unary::Comr => !value,
            Unary::Negr => self.add(0, !value, true),
            Unary::Adcr => {
                let carry = self.state.registers.flag(FLAG_C);
                self.add(value, 0, carry)
            }
        };
        if matches!(op, Unary::Incr | Unary::Decr | Unary::Comr) {
            self.state.registers.set_sign_zero(result);
        }
        self.state.registers.r[index] = result;
    }

    /// Adds with carry in and sets S, Z, O and C.
    fn add(&mut self, left: u16, right: u16, carry_in: bool) -> u16 {
        let (partial, first) = left.overflowing_add(right);
        let (result, second) = partial.overflowing_add(u16::from(carry_in));
        let registers = &mut self.state.registers;
        registers.set_sign_zero(result);
        registers.set_flag(FLAG_C, first || second);
        registers.set_flag(FLAG_O, (left ^ result) & (right ^ result) & 0x8000 != 0);
        result
    }

    /// The two-operand operations other than `Mov`. Stores into `dst`
    /// except for `Cmp`.
    fn alu(&mut self, op: Alu, dst: u8, left: u16, right: u16) {
        let result = match op {
            Alu::Mov => right,
            Alu::Add => self.add(left, right, false),
            Alu::Sub => self.add(left, !right, true),
            Alu::Cmp => {
                self.add(left, !right, true);
                return;
            }
            Alu::And => left & right,
            Alu::Xor => left ^ right,
        };
        let registers = &mut self.state.registers;
        if matches!(op, Alu::And | Alu::Xor) {
            registers.set_sign_zero(result);
        }
        registers.r[usize::from(dst)] = result;
    }

    /// Shifts and rotates (lib.rs note 5). `SWAP` and the right shifts
    /// report bit 7 in S.
    fn shift(&mut self, kind: ShiftKind, reg: u8, twice: bool) {
        let index = usize::from(reg);
        let registers = &mut self.state.registers;
        let value = registers.r[index];
        let carry = u16::from(registers.flag(FLAG_C));
        let overflow = u16::from(registers.flag(FLAG_O));
        let sign = value & 0x8000;
        let left = matches!(kind, ShiftKind::Sll | ShiftKind::Rlc | ShiftKind::Sllc);
        let result = match (kind, twice) {
            (ShiftKind::Swap, false) => value.rotate_left(8),
            (ShiftKind::Swap, true) => (value & 0x00ff) * 0x0101,
            (ShiftKind::Sll | ShiftKind::Sllc, false) => value << 1,
            (ShiftKind::Sll | ShiftKind::Sllc, true) => value << 2,
            (ShiftKind::Rlc, false) => (value << 1) | carry,
            (ShiftKind::Rlc, true) => (value << 2) | (carry << 1) | overflow,
            (ShiftKind::Slr, false) => value >> 1,
            (ShiftKind::Slr, true) => value >> 2,
            (ShiftKind::Sar | ShiftKind::Sarc, false) => (value >> 1) | sign,
            (ShiftKind::Sar | ShiftKind::Sarc, true) => (value >> 2) | sign | (sign >> 1),
            (ShiftKind::Rrc, false) => (value >> 1) | (carry << 15),
            (ShiftKind::Rrc, true) => (value >> 2) | (carry << 14) | (overflow << 15),
        };
        match kind {
            ShiftKind::Rlc | ShiftKind::Sllc => {
                registers.set_flag(FLAG_C, value & 0x8000 != 0);
                if twice {
                    registers.set_flag(FLAG_O, value & 0x4000 != 0);
                }
            }
            ShiftKind::Rrc | ShiftKind::Sarc => {
                registers.set_flag(FLAG_C, value & 1 != 0);
                if twice {
                    registers.set_flag(FLAG_O, value & 2 != 0);
                }
            }
            ShiftKind::Swap | ShiftKind::Sll | ShiftKind::Slr | ShiftKind::Sar => {}
        }
        let sign_bit: u16 = if left { 0x8000 } else { 0x0080 };
        registers.set_flag(FLAG_S, result & sign_bit != 0);
        registers.set_flag(FLAG_Z, result == 0);
        registers.r[index] = result;
    }

    /// The sixteen internal branch conditions (bit 3 inverts the test).
    fn condition(&self, code: u8) -> bool {
        let registers = &self.state.registers;
        let sign = registers.flag(FLAG_S);
        let base = match code & 7 {
            0 => true,
            1 => registers.flag(FLAG_C),
            2 => registers.flag(FLAG_O),
            3 => !sign,
            4 => registers.flag(FLAG_Z),
            5 => sign != registers.flag(FLAG_O),
            6 => registers.flag(FLAG_Z) || sign != registers.flag(FLAG_O),
            _ => sign != registers.flag(FLAG_C),
        };
        base != (code & 8 != 0)
    }

    fn branch<B: Bus>(
        &mut self,
        cycles: &mut Cycles<'_, B>,
        condition: u8,
        external: bool,
        backward: bool,
    ) {
        let pc = self.state.registers.r[PC];
        let displacement = cycles.read(pc);
        let next = pc.wrapping_add(1);
        let taken = if external {
            cycles.bus.external_condition(condition)
        } else {
            self.condition(condition)
        };
        self.state.registers.r[PC] = if taken {
            cycles.idle(2);
            next.wrapping_add(if backward {
                !displacement
            } else {
                displacement
            })
        } else {
            next
        };
    }

    /// `MVO`: eleven cycles direct, nine otherwise. The stored value is the
    /// register before any address increment.
    fn store<B: Bus>(&mut self, cycles: &mut Cycles<'_, B>, mode: Mode, reg: u8) {
        let registers = &mut self.state.registers;
        let value = registers.r[usize::from(reg)];
        match mode {
            Mode::Direct => {
                let pc = registers.r[PC];
                cycles.direct(pc);
                registers.r[PC] = pc.wrapping_add(1);
                cycles.cycle(Phase::Dw, value);
                cycles.cycle(Phase::Dws, value);
            }
            Mode::Indirect(pointer) => {
                let index = usize::from(pointer);
                let address = registers.r[index];
                cycles.write(address, value);
                if pointer >= 4 {
                    registers.r[index] = address.wrapping_add(1);
                }
            }
        }
        cycles.idle(1);
    }

    /// Reads the memory operand of `MVI`, `ADD`, `SUB`, `CMP`, `AND`, `XOR`.
    fn operand<B: Bus>(&mut self, cycles: &mut Cycles<'_, B>, mode: Mode, double: bool) -> u16 {
        match mode {
            // The double-byte latch has no documented effect on direct mode:
            // it is ignored here (U-4301).
            Mode::Direct => {
                let registers = &mut self.state.registers;
                let pc = registers.r[PC];
                cycles.direct(pc);
                registers.r[PC] = pc.wrapping_add(1);
                let value = cycles.cycle(Phase::Dtb, 0);
                cycles.idle(1);
                value
            }
            Mode::Indirect(pointer) => {
                if usize::from(pointer) == SP {
                    let registers = &mut self.state.registers;
                    registers.r[SP] = registers.r[SP].wrapping_sub(1);
                    cycles.idle(3);
                }
                if double {
                    // Through R1..R3 and R6 both reads use the same address
                    // (lib.rs note 6; R6 is U-4301).
                    let low = self.indirect(cycles, pointer) & 0x00ff;
                    let high = self.indirect(cycles, pointer) & 0x00ff;
                    (high << 8) | low
                } else {
                    let value = self.indirect(cycles, pointer);
                    cycles.idle(1);
                    value
                }
            }
        }
    }

    fn indirect<B: Bus>(&mut self, cycles: &mut Cycles<'_, B>, pointer: u8) -> u16 {
        let index = usize::from(pointer);
        let registers = &mut self.state.registers;
        let address = registers.r[index];
        let value = cycles.read(address);
        if matches!(pointer, 4 | 5 | 7) {
            registers.r[index] = address.wrapping_add(1);
        }
        value
    }
}

// The flag bytes used above must stay inside the status mask.
const _: () = assert!((FLAG_S | FLAG_Z | FLAG_O | FLAG_C) == FLAGS_MASK);
