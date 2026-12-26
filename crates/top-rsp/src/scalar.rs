// SPDX-License-Identifier: MPL-2.0
//! Instruction execution of the RSP: scalar core, moves and dispatch to the
//! vector unit.
//!
//! One call of [`Core::step`] executes one instruction with its
//! architectural effect. [`Core::step_timed`] also counts its clocks (module
//! `timing`). Rules marked (S) are `hardware-verified` \[2].
//!
//! - The program counter has 12 bits and wraps, for the next instruction,
//!   for branch targets and for return addresses (S, `wrap_around.rs`,
//!   `op_jr_jalr.rs`). Register jumps ignore the other address bits.
//! - Every jump and branch has one delay slot. The "and link" branches write
//!   register 31 even when they are not taken, after the source register is
//!   read (S, `op_branches.rs`).
//! - `ADD`, `ADDI` and `SUB` do the same as `ADDU`, `ADDIU` and `SUBU`: the
//!   core has no exceptions (S, `op_add_addu.rs`, `op_sub_subu.rs`).
//! - Scalar loads and stores accept any address and wrap at 4 KiB. `LWU`
//!   equals `LW` (S, `op_lw.rs`, `op_sw.rs`, `op_lwu.rs`).
//! - `BREAK` leaves the program counter at the instruction that would follow
//!   it, which is the branch target when it sits in the delay slot of a
//!   taken branch (S, `op_break.rs`).
//! - `Op::Rsvd` has no effect here; the hardware's answer is U-5121.

use top_state::pod_struct;

use crate::transfer::{self, Memory};
use crate::{Op, PC_MASK, Program, Registers, Timing, VectorUnit, decode, execute, move_element};

/// The interface registers as coprocessor 0 of the core sees them. The board
/// implements it: registers 0 to 7 belong to the RSP, 8 to 15 to the display
/// processor.
pub trait Interface {
    /// `MFC0` from register `index`, 0 to 15.
    fn read(&mut self, index: u32) -> u32;
    /// `MTC0` to register `index`, 0 to 15. A write that halts the core stops
    /// it before the next [`Core::step`]; the caller checks the status.
    fn write(&mut self, index: u32, value: u32);
}

/// Result of one instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[must_use]
pub enum Step {
    Continue,
    /// `BREAK` was executed. The caller applies [`crate::Sp::on_break`].
    Break,
}

/// Registers of the scalar core and the vector unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Core {
    pub registers: Registers,
    pub vector: VectorUnit,
}

impl Default for Core {
    fn default() -> Self {
        Self::blank()
    }
}

impl Core {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            registers: Registers::blank(),
            vector: VectorUnit::blank(),
        }
    }
}

pod_struct!(Core { 1 => registers: Registers, 2 => vector: VectorUnit });

const fn rs(word: u32) -> u32 {
    (word >> 21) & 31
}

const fn rt(word: u32) -> u32 {
    (word >> 16) & 31
}

const fn rd(word: u32) -> u32 {
    (word >> 11) & 31
}

/// The immediate, sign-extended.
const fn immediate(word: u32) -> u32 {
    word as i16 as u32
}

impl Core {
    /// Sets the program counter, as a write to `SP_PC` does.
    pub fn set_pc(&mut self, pc: u32) {
        self.registers.pc = pc & PC_MASK;
        self.registers.next_pc = (pc + 4) & PC_MASK;
    }

    /// Executes the instruction at the program counter.
    pub fn step(
        &mut self,
        instructions: &Memory,
        data: &mut Memory,
        interface: &mut impl Interface,
    ) -> Step {
        let word = self.word(instructions);
        self.execute(decode(word), word, data, interface, false)
    }

    /// [`Core::step`], with the clocks since the instruction before it. The
    /// second instruction of a pair takes 0 clocks. `program` keeps the
    /// decoded instructions between calls.
    pub fn step_timed(
        &mut self,
        timing: &mut Timing,
        program: &mut Program,
        instructions: &Memory,
        data: &mut Memory,
        interface: &mut impl Interface,
    ) -> (Step, u32) {
        let pc = self.registers.pc;
        let word = self.word(instructions);
        let op = program.at(pc, word);
        let step = self.execute(op, word, data, interface, program.fast_multiplies);
        let jumps = self.registers.next_pc != (self.registers.pc + 4) & PC_MASK;
        (step, timing.count(program, pc, jumps))
    }

    /// The instruction word at the program counter.
    fn word(&self, instructions: &Memory) -> u32 {
        u32::from_be_bytes(transfer::read(instructions, self.registers.pc))
    }

    fn execute(
        &mut self,
        op: Op,
        word: u32,
        data: &mut Memory,
        interface: &mut impl Interface,
        fast_multiplies: bool,
    ) -> Step {
        let pc = self.registers.pc;
        self.registers.pc = self.registers.next_pc;
        self.registers.next_pc = (self.registers.pc + 4) & PC_MASK;

        // From here `pc` is the delay slot of a jump and `next_pc` its return
        // address.
        let s = self.registers.get(rs(word));
        let t = self.registers.get(rt(word));
        let shift = (word >> 6) & 31;
        let (signed, unsigned) = (immediate(word), word & 0xffff);
        let address = s.wrapping_add(signed);
        let register = rd(word);
        let e = move_element(word) as usize;
        // The result and its register, or a return.
        let (target, value) = match op {
            Op::Sll => (register, t << shift),
            Op::Srl => (register, t >> shift),
            Op::Sra => (register, ((t as i32) >> shift) as u32),
            Op::Sllv => (register, t << (s & 31)),
            Op::Srlv => (register, t >> (s & 31)),
            Op::Srav => (register, ((t as i32) >> (s & 31)) as u32),
            Op::Add | Op::Addu => (register, s.wrapping_add(t)),
            Op::Sub | Op::Subu => (register, s.wrapping_sub(t)),
            Op::And => (register, s & t),
            Op::Or => (register, s | t),
            Op::Xor => (register, s ^ t),
            Op::Nor => (register, !(s | t)),
            Op::Slt => (register, u32::from((s as i32) < (t as i32))),
            Op::Sltu => (register, u32::from(s < t)),
            Op::Addi | Op::Addiu => (rt(word), address),
            Op::Slti => (rt(word), u32::from((s as i32) < (signed as i32))),
            Op::Sltiu => (rt(word), u32::from(s < signed)),
            Op::Andi => (rt(word), s & unsigned),
            Op::Ori => (rt(word), s | unsigned),
            Op::Xori => (rt(word), s ^ unsigned),
            Op::Lui => (rt(word), unsigned << 16),
            Op::Lb => (
                rt(word),
                i8::from_be_bytes(transfer::read(data, address)) as u32,
            ),
            Op::Lbu => (
                rt(word),
                u8::from_be_bytes(transfer::read(data, address)).into(),
            ),
            Op::Lh => (
                rt(word),
                i16::from_be_bytes(transfer::read(data, address)) as u32,
            ),
            Op::Lhu => (
                rt(word),
                u16::from_be_bytes(transfer::read(data, address)).into(),
            ),
            Op::Lw | Op::Lwu => (rt(word), u32::from_be_bytes(transfer::read(data, address))),
            Op::Mfc0 => (rt(word), interface.read(register & 15)),
            Op::Mfc2 => (
                rt(word),
                transfer::move_from(&self.vector.registers[register as usize], e),
            ),
            Op::Cfc2 => (rt(word), self.vector.read_control(register)),
            Op::Beq => return self.branch(pc, word, s == t),
            Op::Bne => return self.branch(pc, word, s != t),
            Op::Blez => return self.branch(pc, word, s as i32 <= 0),
            Op::Bgtz => return self.branch(pc, word, s as i32 > 0),
            Op::Bltz => return self.branch(pc, word, (s as i32) < 0),
            Op::Bgez => return self.branch(pc, word, s as i32 >= 0),
            Op::Bltzal => {
                self.registers.set(31, self.registers.next_pc);
                return self.branch(pc, word, (s as i32) < 0);
            }
            Op::Bgezal => {
                self.registers.set(31, self.registers.next_pc);
                return self.branch(pc, word, s as i32 >= 0);
            }
            Op::J => return self.jump(word << 2),
            Op::Jal => {
                self.registers.set(31, self.registers.next_pc);
                return self.jump(word << 2);
            }
            Op::Jr => return self.jump(s),
            Op::Jalr => {
                self.registers.set(register, self.registers.next_pc);
                return self.jump(s);
            }
            Op::Break => return Step::Break,
            _ => {
                self.act(op, word, (s, t), data, interface, fast_multiplies);
                return Step::Continue;
            }
        };
        self.registers.set(target, value);
        Step::Continue
    }

    /// The instructions whose result is not a scalar register: stores, moves to
    /// a coprocessor and the vector unit. The reserved ones do nothing.
    fn act(
        &mut self,
        op: Op,
        word: u32,
        (s, t): (u32, u32),
        data: &mut Memory,
        interface: &mut impl Interface,
        fast_multiplies: bool,
    ) {
        let register = rd(word);
        let address = s.wrapping_add(immediate(word));
        match op {
            Op::Sb => transfer::write(data, address, [t as u8]),
            Op::Sh => transfer::write(data, address, (t as u16).to_be_bytes()),
            Op::Sw => transfer::write(data, address, t.to_be_bytes()),
            Op::Mtc0 => interface.write(register & 15, t),
            Op::Mtc2 => transfer::move_to(
                &mut self.vector.registers[register as usize],
                move_element(word) as usize,
                t,
            ),
            Op::Ctc2 => self.vector.write_control(register, t),
            Op::Vector(op) => execute::decoded(&mut self.vector, op, word, fast_multiplies),
            Op::Load(form) => transfer::load(&mut self.vector, data, form, word, s),
            Op::Store(form) => transfer::store(&self.vector, data, form, word, s),
            _ => {}
        }
    }

    /// The end of the branch at `pc`.
    const fn branch(&mut self, pc: u32, word: u32, taken: bool) -> Step {
        if taken {
            return self.jump(pc.wrapping_add(4).wrapping_add(immediate(word) << 2));
        }
        Step::Continue
    }

    /// Schedules a jump after the delay slot.
    const fn jump(&mut self, target: u32) -> Step {
        self.registers.next_pc = target & PC_MASK;
        Step::Continue
    }
}
