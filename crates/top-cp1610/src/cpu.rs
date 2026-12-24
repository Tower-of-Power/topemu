// SPDX-License-Identifier: MPL-2.0
//! Instruction execution, one phase-labelled machine cycle at a time.
//!
//! [`Cpu::cycle`] issues exactly one bus phase and returns. The position
//! inside an instruction, an interrupt entry, a bus release or the reset
//! sequence is part of the state, so a machine can stop between any two
//! cycles (ADR-0050 §5). The phase sequences are lib.rs note 2.

use top_state::StateError;

use crate::{
    Alu, Bus, DECLE_MASK, FLAG_C, FLAG_O, FLAG_S, FLAG_Z, Lines, Mode, Op, PC, Phase, Registers,
    SP, ShiftKind, Snapshot, Unary, decode,
    state::{Activity, FLAGS_MASK, Micro},
};

/// What the processor finished. Every event leaves it at an instruction
/// boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Event {
    /// One instruction ran.
    Executed(Op),
    /// An interrupt was entered. `maskable` tells which request.
    Interrupt { maskable: bool },
    /// A bus request ended and the processor has the bus back.
    BusReturned,
    /// The processor is halted. One idle cycle ran.
    Halted,
    /// The reset sequence ended.
    Reset,
}

/// How an instruction or an interrupt entry changes the call depth.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Flow {
    /// It keeps a return address.
    Call,
    /// It takes one back.
    Return,
}

/// Cycles of an instruction fetch.
const FETCH: u8 = 4;

/// Machine cycles of an instruction (lib.rs note 2). A branch that is not
/// taken ends two cycles earlier.
pub(crate) const fn length(op: Op, double: bool) -> u8 {
    match op {
        Op::Hlt | Op::Sdbd | Op::Eis | Op::Dis | Op::Tci | Op::Clrc | Op::Setc => FETCH,
        Op::Jump => 12,
        Op::Shift { twice, .. } => {
            if twice {
                8
            } else {
                6
            }
        }
        Op::Register {
            op: Alu::Mov,
            dst: 6..,
            ..
        } => 7,
        Op::Register { .. }
        | Op::Single { .. }
        | Op::Gswd { .. }
        | Op::Nop
        | Op::Sin
        | Op::Rswd { .. } => 6,
        Op::Branch { .. } => 9,
        Op::Mvo { mode, .. } => match mode {
            Mode::Direct => 11,
            Mode::Indirect(_) => 9,
        },
        Op::Memory { mode, .. } => match mode {
            Mode::Direct => 10,
            Mode::Indirect(pointer) => {
                let read = if double { 10 } else { 8 };
                if pointer as usize == SP {
                    read + STACK_IDLE
                } else {
                    read
                }
            }
        },
    }
}

/// Idle cycles before the read through the stack pointer.
const STACK_IDLE: u8 = 3;
/// Cycles of an interrupt entry.
pub(crate) const ENTRY: u8 = 9;
/// Cycles of the reset sequence.
pub(crate) const RESET: u8 = 5;
/// Idle cycles between the end of a bus request and the next boundary.
pub(crate) const RESUME: u8 = 2;

/// The processor, at any machine cycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Cpu {
    state: Snapshot,
}

fn idle<B: Bus>(bus: &mut B) {
    bus.cycle(Phase::Nact, 0);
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

    /// Whether the next cycle starts an instruction, an interrupt entry or a
    /// bus release.
    #[must_use]
    pub const fn at_boundary(&self) -> bool {
        matches!(self.state.micro.activity, Activity::Boundary)
    }

    /// What the next cycle belongs to, with `lines` as the request levels at
    /// its start. [`Activity::Boundary`] for a halted processor.
    #[must_use]
    pub fn upcoming(&self, lines: Lines) -> Activity {
        if !self.at_boundary() || self.state.halted {
            return self.state.micro.activity;
        }
        let mut next = *self;
        next.latch_requests(lines);
        next.next_activity(lines)
    }

    /// The address of the running instruction, when a `DTB` or `DWS` phase in
    /// the next cycle would move its data. `None` when a `DTB` would fetch a
    /// word of the instruction, and outside an instruction.
    #[must_use]
    pub fn data_origin(&self) -> Option<u16> {
        let micro = self.state.micro;
        if micro.activity != Activity::Instruction || micro.step < FETCH {
            return None;
        }
        let op = decode(micro.word);
        match op {
            // The program counter is already past the whole instruction.
            Op::Mvo { .. }
            | Op::Memory {
                mode: Mode::Direct | Mode::Indirect(0..=6),
                ..
            } => Some(self.state.registers.r[PC].wrapping_sub(op.length().into())),
            _ => None,
        }
    }

    /// What the running activity does to the call depth. Known from the last
    /// cycle of an instruction and through a whole interrupt entry.
    ///
    /// The processor has no return instruction. `JR` (`MOVR` into R7) and
    /// `PULR R7` count as one, and so does a jump through a table that uses
    /// them.
    #[must_use]
    pub fn flow(&self) -> Option<Flow> {
        let micro = self.state.micro;
        match micro.activity {
            Activity::Interrupt | Activity::MaskableInterrupt => return Some(Flow::Call),
            Activity::Instruction if micro.step >= FETCH => {}
            _ => return None,
        }
        match decode(micro.word) {
            // Bits 9:8 of the second decle name the return register.
            Op::Jump => ((micro.operand >> 8) & 3 != 3).then_some(Flow::Call),
            Op::Register {
                op: Alu::Mov,
                src: 0..=6,
                dst: 7,
            }
            | Op::Memory {
                op: Alu::Mov,
                mode: Mode::Indirect(6),
                reg: 7,
            } => Some(Flow::Return),
            _ => None,
        }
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

    /// Hardware reset. The next five cycles are the reset sequence, in which
    /// the board supplies the start address during `IAB`.
    pub fn reset(&mut self) {
        self.state = Snapshot::COLD;
        self.state.micro.activity = Activity::Reset;
    }

    /// Runs one machine cycle and issues its bus phase.
    ///
    /// `lines` are the request levels at the start of this cycle. The result
    /// is what this cycle finished, if anything.
    pub fn cycle<B: Bus>(&mut self, bus: &mut B, lines: Lines) -> Option<Event> {
        self.latch_requests(lines);
        if self.at_boundary() {
            if self.state.halted {
                idle(bus);
                return Some(Event::Halted);
            }
            self.state.micro.activity = self.next_activity(lines);
            if self.state.micro.activity == Activity::Released {
                bus.bus_granted();
            }
        }
        let event = match self.state.micro.activity {
            Activity::Boundary | Activity::Instruction => self.instruction(bus),
            Activity::Interrupt => self.enter_interrupt(bus, false),
            Activity::MaskableInterrupt => self.enter_interrupt(bus, true),
            Activity::Released => {
                if lines.busrq {
                    idle(bus);
                    return None;
                }
                self.state.micro.activity = Activity::Resuming;
                Self::resume(bus, self.state.micro.step)
            }
            Activity::Resuming => Self::resume(bus, self.state.micro.step),
            Activity::Reset => self.reset_cycle(bus),
        };
        if event.is_some() {
            self.state.micro = Micro::IDLE;
        } else {
            self.state.micro.step += 1;
        }
        event
    }

    /// What starts at an instruction boundary. Bus requests come first, then
    /// the non-maskable request (lib.rs note 3).
    fn next_activity(&mut self, lines: Lines) -> Activity {
        if self.state.interruptible {
            if lines.busrq {
                return Activity::Released;
            }
            if self.state.intr_pending {
                self.state.intr_pending = false;
                return Activity::Interrupt;
            }
            if self.state.intrm_pending && self.state.registers.interrupt_enable {
                self.state.intrm_pending = false;
                return Activity::MaskableInterrupt;
            }
        }
        Activity::Instruction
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

    fn resume<B: Bus>(bus: &mut B, step: u8) -> Option<Event> {
        idle(bus);
        (step + 1 >= RESUME).then_some(Event::BusReturned)
    }

    fn reset_cycle<B: Bus>(&mut self, bus: &mut B) -> Option<Event> {
        let step = self.state.micro.step;
        if step == 1 {
            self.state.registers.r[PC] = bus.cycle(Phase::Iab, 0);
        } else {
            idle(bus);
        }
        (step + 1 == RESET).then_some(Event::Reset)
    }

    /// Stores the return address through R6 and takes the new program
    /// counter from the board, in nine cycles (lib.rs note 9).
    fn enter_interrupt<B: Bus>(&mut self, bus: &mut B, maskable: bool) -> Option<Event> {
        let step = self.state.micro.step;
        let registers = &mut self.state.registers;
        match step {
            0 => {
                bus.cycle(Phase::Intak, registers.r[SP]);
            }
            2 => {
                bus.cycle(Phase::Dw, registers.r[PC]);
            }
            3 => {
                bus.cycle(Phase::Dws, registers.r[PC]);
                registers.r[SP] = registers.r[SP].wrapping_add(1);
            }
            5 => registers.r[PC] = bus.cycle(Phase::Iab, 0),
            _ => idle(bus),
        }
        if step + 1 < ENTRY {
            return None;
        }
        // The first instruction of the handler runs before the next sample.
        self.state.interruptible = false;
        Some(Event::Interrupt { maskable })
    }

    fn instruction<B: Bus>(&mut self, bus: &mut B) -> Option<Event> {
        let step = self.state.micro.step;
        let op = decode(self.state.micro.word);
        match step {
            0 => {
                bus.cycle(Phase::Bar, self.state.registers.r[PC]);
                return None;
            }
            1 => {
                idle(bus);
                return None;
            }
            2 => {
                self.state.micro.word = bus.cycle(Phase::Dtb, 0) & DECLE_MASK;
                self.advance_pc();
                return None;
            }
            3 => {
                idle(bus);
                // The double-byte latch covers exactly the instruction after
                // `SDBD`.
                let latch = &mut self.state.registers.double_byte;
                self.state.micro.double = core::mem::take(latch);
                self.control(op);
            }
            _ => {
                if self.execute(bus, op, step - FETCH) {
                    return Some(self.finish(op));
                }
            }
        }
        (step + 1 == length(op, self.state.micro.double)).then(|| self.finish(op))
    }

    fn finish(&mut self, op: Op) -> Event {
        self.state.interruptible = op.interruptible();
        Event::Executed(op)
    }

    fn advance_pc(&mut self) {
        let pc = &mut self.state.registers.r[PC];
        *pc = pc.wrapping_add(1);
    }

    /// The instructions that end with their fetch.
    fn control(&mut self, op: Op) {
        let registers = &mut self.state.registers;
        match op {
            Op::Hlt => self.state.halted = true,
            Op::Sdbd => registers.double_byte = true,
            Op::Eis => registers.interrupt_enable = true,
            Op::Dis => registers.interrupt_enable = false,
            Op::Clrc => registers.set_flag(FLAG_C, false),
            Op::Setc => registers.set_flag(FLAG_C, true),
            // The pulse of TCI leaves the chip on a pin the Intellivision
            // does not connect (U-4301).
            _ => {}
        }
    }

    /// Cycle `step` after the fetch. Returns true when the instruction ends
    /// before its full length.
    fn execute<B: Bus>(&mut self, bus: &mut B, op: Op, step: u8) -> bool {
        match op {
            Op::Jump => self.jump(bus, step),
            Op::Branch {
                condition,
                external,
                backward,
            } => return self.branch(bus, step, condition, external, backward),
            Op::Mvo { mode, reg } => self.store(bus, step, mode, reg),
            Op::Memory { op, mode, reg } => {
                if self.operand(bus, step, mode) {
                    self.load(op, reg);
                }
            }
            _ => {
                idle(bus);
                if step == 0 {
                    self.internal(op);
                }
            }
        }
        false
    }

    /// The operations on registers, which use no bus.
    fn internal(&mut self, op: Op) {
        let registers = &mut self.state.registers;
        match op {
            Op::Single { op, reg } => self.single(op, reg),
            Op::Gswd { reg } => {
                registers.r[usize::from(reg)] = u16::from(registers.flags) * 0x0101;
            }
            Op::Rswd { reg } => {
                registers.flags = registers.r[usize::from(reg)].to_le_bytes()[0] & FLAGS_MASK;
            }
            Op::Shift { kind, reg, twice } => self.shift(kind, reg, twice),
            Op::Register { op, src, dst } => {
                let left = registers.r[usize::from(dst)];
                let right = registers.r[usize::from(src)];
                if op == Alu::Mov {
                    registers.set_sign_zero(right);
                    registers.r[usize::from(dst)] = right;
                } else {
                    self.alu(op, dst, left, right);
                }
            }
            // SIN pulses an unconnected pin (U-4301).
            _ => {}
        }
    }

    fn load(&mut self, op: Alu, reg: u8) {
        let right = self.state.micro.operand;
        let registers = &mut self.state.registers;
        if op == Alu::Mov {
            registers.r[usize::from(reg)] = right;
        } else {
            let left = registers.r[usize::from(reg)];
            self.alu(op, reg, left, right);
        }
    }

    /// The jump group: two more decles, then two idle cycles (lib.rs note 7).
    fn jump<B: Bus>(&mut self, bus: &mut B, step: u8) {
        match step {
            0 | 3 => {
                bus.cycle(Phase::Bar, self.state.registers.r[PC]);
            }
            2 => {
                self.state.micro.operand = bus.cycle(Phase::Dtb, 0) & DECLE_MASK;
                self.advance_pc();
            }
            5 => {
                let second = bus.cycle(Phase::Dtb, 0) & DECLE_MASK;
                self.advance_pc();
                self.take_jump(second);
            }
            _ => idle(bus),
        }
    }

    fn take_jump(&mut self, second: u16) {
        let first = self.state.micro.operand;
        let registers = &mut self.state.registers;
        let next = registers.r[PC];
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

    /// Returns true when the branch is not taken, which ends it.
    fn branch<B: Bus>(
        &mut self,
        bus: &mut B,
        step: u8,
        condition: u8,
        external: bool,
        backward: bool,
    ) -> bool {
        match step {
            0 => {
                bus.cycle(Phase::Bar, self.state.registers.r[PC]);
            }
            2 => {
                let displacement = bus.cycle(Phase::Dtb, 0);
                self.advance_pc();
                let taken = if external {
                    bus.external_condition(condition)
                } else {
                    self.condition(condition)
                };
                if !taken {
                    return true;
                }
                let pc = &mut self.state.registers.r[PC];
                *pc = pc.wrapping_add(if backward {
                    !displacement
                } else {
                    displacement
                });
            }
            _ => idle(bus),
        }
        false
    }

    /// `MVO`. The stored value is the register before any address increment.
    fn store<B: Bus>(&mut self, bus: &mut B, step: u8, mode: Mode, reg: u8) {
        if step == 0 {
            self.state.micro.operand = self.state.registers.r[usize::from(reg)];
        }
        let value = self.state.micro.operand;
        let data = match mode {
            Mode::Direct => {
                if step < 4 {
                    self.direct(bus, step);
                    return;
                }
                step - 4
            }
            Mode::Indirect(pointer) => {
                if step == 0 {
                    let register = &mut self.state.registers.r[usize::from(pointer)];
                    bus.cycle(Phase::Bar, *register);
                    if pointer >= 4 {
                        *register = register.wrapping_add(1);
                    }
                    return;
                }
                if step == 1 {
                    idle(bus);
                    return;
                }
                step - 2
            }
        };
        match data {
            0 => {
                bus.cycle(Phase::Dw, value);
            }
            1 => {
                bus.cycle(Phase::Dws, value);
            }
            _ => idle(bus),
        }
    }

    /// `BAR`, `NACT`, `ADAR`, `NACT`: the word after the instruction becomes
    /// the latched address.
    fn direct<B: Bus>(&mut self, bus: &mut B, step: u8) {
        match step {
            0 => {
                bus.cycle(Phase::Bar, self.state.registers.r[PC]);
                self.advance_pc();
            }
            2 => {
                bus.cycle(Phase::Adar, 0);
            }
            _ => idle(bus),
        }
    }

    /// Reads the memory operand of `MVI`, `ADD`, `SUB`, `CMP`, `AND`, `XOR`.
    /// Returns true in the cycle that completes it.
    fn operand<B: Bus>(&mut self, bus: &mut B, step: u8, mode: Mode) -> bool {
        match mode {
            // The double-byte latch has no documented effect on direct mode:
            // it is ignored here (U-4301).
            Mode::Direct => match step {
                0..=3 => self.direct(bus, step),
                4 => {
                    self.state.micro.operand = bus.cycle(Phase::Dtb, 0);
                    return true;
                }
                _ => idle(bus),
            },
            Mode::Indirect(pointer) => {
                let mut step = step;
                if usize::from(pointer) == SP {
                    if step < STACK_IDLE {
                        idle(bus);
                        if step == 0 {
                            let stack = &mut self.state.registers.r[SP];
                            *stack = stack.wrapping_sub(1);
                        }
                        return false;
                    }
                    step -= STACK_IDLE;
                }
                return self.indirect(bus, step, pointer);
            }
        }
        false
    }

    /// Through R1..R3 and R6 both reads of a double-byte operand use the
    /// same address (lib.rs note 6; R6 is U-4301).
    fn indirect<B: Bus>(&mut self, bus: &mut B, step: u8, pointer: u8) -> bool {
        let double = self.state.micro.double;
        let register = &mut self.state.registers.r[usize::from(pointer)];
        match step {
            0 => {
                bus.cycle(Phase::Bar, *register);
            }
            3 if double => {
                bus.cycle(Phase::Bar, *register);
            }
            2 | 5 => {
                let value = bus.cycle(Phase::Dtb, 0);
                if matches!(pointer, 4 | 5 | 7) {
                    *register = register.wrapping_add(1);
                }
                let operand = &mut self.state.micro.operand;
                if !double {
                    *operand = value;
                    return true;
                }
                if step == 5 {
                    *operand |= (value & 0x00ff) << 8;
                    return true;
                }
                *operand = value & 0x00ff;
            }
            _ => idle(bus),
        }
        false
    }
}

// The flag bytes used above must stay inside the status mask.
const _: () = assert!((FLAG_S | FLAG_Z | FLAG_O | FLAG_C) == FLAGS_MASK);
