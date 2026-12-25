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
use crate::{Op, PC_MASK, Registers, Timing, VectorUnit, decode, execute_vector, move_element};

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

/// Result of the register-to-register operations.
const fn register_result(op: Op, word: u32, s: u32, t: u32) -> Option<u32> {
    let shift = (word >> 6) & 31;
    Some(match op {
        Op::Sll => t << shift,
        Op::Srl => t >> shift,
        Op::Sra => ((t as i32) >> shift) as u32,
        Op::Sllv => t << (s & 31),
        Op::Srlv => t >> (s & 31),
        Op::Srav => ((t as i32) >> (s & 31)) as u32,
        Op::Add | Op::Addu => s.wrapping_add(t),
        Op::Sub | Op::Subu => s.wrapping_sub(t),
        Op::And => s & t,
        Op::Or => s | t,
        Op::Xor => s ^ t,
        Op::Nor => !(s | t),
        Op::Slt => ((s as i32) < (t as i32)) as u32,
        Op::Sltu => (s < t) as u32,
        _ => return None,
    })
}

/// Result of the operations with an immediate.
const fn immediate_result(op: Op, word: u32, s: u32) -> Option<u32> {
    let signed = immediate(word);
    let unsigned = word & 0xffff;
    Some(match op {
        Op::Addi | Op::Addiu => s.wrapping_add(signed),
        Op::Slti => ((s as i32) < (signed as i32)) as u32,
        Op::Sltiu => (s < signed) as u32,
        Op::Andi => s & unsigned,
        Op::Ori => s | unsigned,
        Op::Xori => s ^ unsigned,
        Op::Lui => unsigned << 16,
        _ => return None,
    })
}

/// Whether a conditional branch is taken.
const fn branch_taken(op: Op, s: u32, t: u32) -> Option<bool> {
    Some(match op {
        Op::Beq => s == t,
        Op::Bne => s != t,
        Op::Blez => s as i32 <= 0,
        Op::Bgtz => s as i32 > 0,
        Op::Bltz | Op::Bltzal => (s as i32) < 0,
        Op::Bgez | Op::Bgezal => s as i32 >= 0,
        _ => return None,
    })
}

/// Value of a scalar load.
fn load_result(op: Op, data: &Memory, address: u32) -> Option<u32> {
    Some(match op {
        Op::Lb => i8::from_be_bytes(transfer::read(data, address)) as u32,
        Op::Lbu => u32::from(u8::from_be_bytes(transfer::read(data, address))),
        Op::Lh => i16::from_be_bytes(transfer::read(data, address)) as u32,
        Op::Lhu => u32::from(u16::from_be_bytes(transfer::read(data, address))),
        Op::Lw | Op::Lwu => u32::from_be_bytes(transfer::read(data, address)),
        _ => return None,
    })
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
        let pc = self.registers.pc;
        let word = u32::from_be_bytes(transfer::read(instructions, pc));
        self.registers.pc = self.registers.next_pc;
        self.registers.next_pc = (self.registers.pc + 4) & PC_MASK;

        // From here `pc` is the delay slot of a jump and `next_pc` its return
        // address.
        let op = decode(word);
        let s = self.registers.get(rs(word));
        let t = self.registers.get(rt(word));
        let address = s.wrapping_add(immediate(word));
        if let Some(value) = register_result(op, word, s, t) {
            self.registers.set(rd(word), value);
        } else if let Some(value) = immediate_result(op, word, s) {
            self.registers.set(rt(word), value);
        } else if let Some(value) = load_result(op, data, address) {
            self.registers.set(rt(word), value);
        } else if let Some(taken) = branch_taken(op, s, t) {
            if matches!(op, Op::Bltzal | Op::Bgezal) {
                self.registers.set(31, self.registers.next_pc);
            }
            if taken {
                self.jump(pc.wrapping_add(4).wrapping_add(immediate(word) << 2));
            }
        } else {
            return self.step_rest(op, word, data, interface);
        }
        Step::Continue
    }

    /// [`Core::step`], with the clocks since the instruction before it. The
    /// second instruction of a pair takes 0 clocks.
    pub fn step_timed(
        &mut self,
        timing: &mut Timing,
        instructions: &Memory,
        data: &mut Memory,
        interface: &mut impl Interface,
    ) -> (Step, u32) {
        let pc = self.registers.pc;
        let word = u32::from_be_bytes(transfer::read(instructions, pc));
        let step = self.step(instructions, data, interface);
        let jumps = self.registers.next_pc != (self.registers.pc + 4) & PC_MASK;
        (step, timing.count(pc, word, jumps))
    }

    /// Jumps, stores, coprocessor moves and the vector unit.
    fn step_rest(
        &mut self,
        op: Op,
        word: u32,
        data: &mut Memory,
        interface: &mut impl Interface,
    ) -> Step {
        let s = self.registers.get(rs(word));
        let t = self.registers.get(rt(word));
        let address = s.wrapping_add(immediate(word));
        let register = rd(word);
        let e = move_element(word) as usize;
        match op {
            Op::Break => return Step::Break,
            Op::J => self.jump(word << 2),
            Op::Jal => {
                self.registers.set(31, self.registers.next_pc);
                self.jump(word << 2);
            }
            Op::Jr => self.jump(s),
            Op::Jalr => {
                self.registers.set(register, self.registers.next_pc);
                self.jump(s);
            }
            Op::Sb => transfer::write(data, address, [t as u8]),
            Op::Sh => transfer::write(data, address, (t as u16).to_be_bytes()),
            Op::Sw => transfer::write(data, address, t.to_be_bytes()),
            Op::Mfc0 => {
                let value = interface.read(register & 15);
                self.registers.set(rt(word), value);
            }
            Op::Mtc0 => interface.write(register & 15, t),
            Op::Mfc2 => {
                let value = transfer::move_from(&self.vector.registers[register as usize], e);
                self.registers.set(rt(word), value);
            }
            Op::Mtc2 => {
                transfer::move_to(&mut self.vector.registers[register as usize], e, t);
            }
            Op::Cfc2 => {
                let value = self.vector.read_control(register);
                self.registers.set(rt(word), value);
            }
            Op::Ctc2 => self.vector.write_control(register, t),
            Op::Vector(_) => execute_vector(&mut self.vector, word),
            Op::Load(form) => transfer::load(&mut self.vector, data, form, word, s),
            Op::Store(form) => transfer::store(&self.vector, data, form, word, s),
            // `Rsvd`; the other operations were handled by the caller.
            _ => {}
        }
        Step::Continue
    }

    /// Schedules a jump after the delay slot.
    const fn jump(&mut self, target: u32) {
        self.registers.next_pc = target & PC_MASK;
    }
}
