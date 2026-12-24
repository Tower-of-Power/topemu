// SPDX-License-Identifier: MPL-2.0
//! Execution of one instruction.
//!
//! # Rules
//!
//! 1. **Commit point.** The segment check of an operand comes before its
//!    first bus cycle, so a read or a write itself cannot fail. An
//!    instruction with several operands checks some of them only after it has
//!    read or written others: the modules give the order. Registers and flags
//!    change last. A fault therefore leaves the registers, the flags and
//!    `EIP` as they were before the instruction \[1, 9.8], except in `POPA`.
//!    Memory already written stays written. The order and the exception come
//!    from a 386EX (`single-source (SingleStepTests)`).
//! 2. **Stack width** \[1, 5.1 and `PUSH`]: the B bit of `SS` selects `ESP` or
//!    `SP`. With `SP` the offsets wrap at 64 KiB and the high half of `ESP`
//!    stays, except in `POPAD`, which loads it.
//! 3. **Instruction pointer**: a jump, call or return with 16-bit operands
//!    clears the high half of `EIP` \[1, `JMP`]. A target outside the limit of
//!    `CS` faults in the jump, with the old `EIP` \[1, `JMP`]. Running straight
//!    past `FFFFh` does not wrap: the next fetch faults (`inferred`).
//! 4. **Bus lock** \[1, `LOCK` and `XCHG`]: a `LOCK` prefix, or `XCHG` with
//!    memory, keeps the bus for the whole instruction.
//!
//! # Not here yet
//!
//! [`Step::Missing`] marks the instructions and modes that later tickets add.
//! The clocks count bus cycles only; instruction clocks have their own ticket.

mod bits;
mod coprocessor;
mod data;
mod events;
mod far;
mod flow;
pub(crate) mod gate;
mod multiply;
mod segment;
mod stack;
mod strings;
mod system;

use top_x86::{CF, OF, PF, SF, Width, ZF};

use crate::access::{Fault, Intent, Port};
use crate::bus::{Bus, Purpose};
use crate::decode::{Instruction, Place};
use crate::exception::Exception;
use crate::fetch::fetch;
use crate::regs::{Registers, Seg};
use crate::table::Map;

/// What one call of [`step`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// The instruction is complete.
    Done,
    /// It raised an exception. The registers are those before it, except that
    /// `POPA` keeps what it has loaded.
    Fault(Fault),
    /// It calls an interrupt procedure, which returns to `next`. The registers
    /// are those before it; the caller delivers the interrupt.
    Interrupt { vector: u8, next: u32 },
    /// This crate does not execute it yet. No register and no memory changed.
    Missing,
}

/// Why an instruction stopped before its commit point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Exit {
    Fault(Fault),
    Interrupt { vector: u8, next: u32 },
    Missing,
}

/// What a complete instruction changes about the next instruction boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Effect {
    /// Nothing.
    None,
    /// The processor halts.
    Halt,
    /// `STI`: maskable interrupts wait for one more instruction.
    HoldMaskable,
    /// Load of `SS`: interrupts and debug traps wait for one more instruction.
    HoldAll,
    /// `IRET`: the processor accepts the next non-maskable interrupt, and `RF`
    /// stays as loaded.
    EndNmi,
    /// `POPF`, or a repeated instruction with elements left: `RF` stays.
    KeepRestart,
}

impl From<Fault> for Exit {
    fn from(fault: Fault) -> Self {
        Self::Fault(fault)
    }
}

/// Result of the part of an instruction before its commit point.
type Checked<T> = Result<T, Exit>;

/// Raise exception 13 with code 0 unless the instruction is allowed.
fn require(allowed: bool) -> Checked<()> {
    if allowed {
        return Ok(());
    }
    Err(Fault::new(Exception::GeneralProtection).into())
}

/// An operand that has passed every check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    /// General register, by its field.
    Register(u8),
    /// Physical address.
    Memory(u32),
}

/// One instruction with the state it works on.
struct Execution<'a, 'b, B: Bus> {
    registers: &'a mut Registers,
    port: &'a mut Port<'b, B>,
    instruction: Instruction,
    effect: Effect,
}

/// Fetch and execute the instruction at `CS:EIP`. The effect counts for
/// [`Step::Done`]; of the others, [`Effect::EndNmi`] counts for a fault too.
pub(crate) fn step<B: Bus>(registers: &mut Registers, port: &mut Port<'_, B>) -> (Step, Effect) {
    let instruction = match fetch(registers, port) {
        Ok(instruction) => instruction,
        Err(fault) => return (Step::Fault(fault), Effect::None),
    };
    let mut execution = Execution {
        registers,
        port,
        instruction,
        effect: Effect::None,
    };
    let locked = execution.locked();
    if locked {
        execution.port.lock(true);
    }
    let result = execution.dispatch();
    if locked {
        execution.port.lock(false);
    }
    let step = match result {
        Ok(()) => Step::Done,
        Err(Exit::Fault(fault)) => Step::Fault(fault),
        Err(Exit::Interrupt { vector, next }) => Step::Interrupt { vector, next },
        Err(Exit::Missing) => Step::Missing,
    };
    (step, execution.effect)
}

impl<B: Bus> Execution<'_, '_, B> {
    /// Run the instruction. The group sets `EIP` when it is not the next
    /// instruction.
    fn dispatch(&mut self) -> Checked<()> {
        let field = self.field();
        match (self.instruction.map, self.instruction.opcode) {
            // PUSH and POP of segment registers, PUSH, POP, PUSHA, POPA, PUSHF,
            // POPF, ENTER, LEAVE.
            (
                Map::One,
                0x06
                | 0x07
                | 0x0e
                | 0x16
                | 0x17
                | 0x1e
                | 0x1f
                | 0x50..=0x61
                | 0x68
                | 0x6a
                | 0x8f
                | 0x9c
                | 0x9d
                | 0xc8
                | 0xc9,
            )
            | (Map::Two, 0xa0 | 0xa1 | 0xa8 | 0xa9) => self.stack(),
            (Map::One, 0xff) if field == 6 => self.stack(),
            // Jumps, calls, returns, loops.
            (
                Map::One,
                0x70..=0x7f | 0x9a | 0xc2 | 0xc3 | 0xca | 0xcb | 0xe0..=0xe3 | 0xe8..=0xeb,
            )
            | (Map::Two, 0x80..=0x8f) => self.flow(),
            (Map::One, 0xff) if (2..=5).contains(&field) => self.flow(),
            // Shifts and rotates, double shifts, bit tests and bit scans.
            (Map::One, 0xc0 | 0xc1 | 0xd0..=0xd3)
            | (Map::Two, 0xa3 | 0xa4 | 0xa5 | 0xab | 0xac | 0xad | 0xb3 | 0xba..=0xbd) => {
                self.bits()
            }
            // Multiply, divide, decimal and ASCII adjust.
            (Map::One, 0x27 | 0x2f | 0x37 | 0x3f | 0x69 | 0x6b | 0xd4 | 0xd5)
            | (Map::Two, 0xaf) => self.multiply(),
            (Map::One, 0xf6 | 0xf7) if field >= 4 => self.multiply(),
            // BOUND, software interrupts, IRET, HLT, CLI, STI.
            (Map::One, 0x62 | 0xcc..=0xcf | 0xf1 | 0xf4 | 0xfa | 0xfb) => self.events(),
            // String instructions, IN and OUT.
            (Map::One, 0x6c..=0x6f | 0xa4..=0xa7 | 0xaa..=0xaf | 0xe4..=0xe7 | 0xec..=0xef) => {
                self.strings()
            }
            // ARPL, descriptor tables, control registers, CLTS.
            (Map::One, 0x63) | (Map::Two, 0x00..=0x03 | 0x06 | 0x20 | 0x22) => self.system(),
            // WAIT and the coprocessor escapes.
            (Map::One, 0x9b | 0xd8..=0xdf) => self.coprocessor(),
            // The rest moves data or computes; it reports what it lacks.
            _ => self.data(),
        }
    }

    /// Whether the instruction keeps the bus from its first access to its last.
    fn locked(&self) -> bool {
        let i = &self.instruction;
        let exchange = i.map == Map::One && matches!(i.opcode, 0x86 | 0x87);
        let memory = i.modrm.is_some_and(|m| matches!(m.place, Place::Memory(_)));
        i.prefixes.lock || (exchange && memory)
    }

    /// Operand size of the forms that are not byte operations.
    fn operand(&self) -> Width {
        if self.instruction.operand32 {
            Width::Dword
        } else {
            Width::Word
        }
    }

    /// Operand size of the opcodes whose bit 0 selects a byte (clear) or the
    /// full operand size (set).
    fn width(&self) -> Width {
        if self.instruction.opcode & 1 == 0 {
            Width::Byte
        } else {
            self.operand()
        }
    }

    /// Register field of `ModRM`, 0 without one.
    fn field(&self) -> u8 {
        self.instruction.modrm.map_or(0, |modrm| modrm.field)
    }

    /// `EIP` of the next instruction in memory.
    fn following(&self) -> u32 {
        let length = u32::from(self.instruction.length);
        self.registers.eip.wrapping_add(length)
    }

    /// Complete an instruction that does not jump.
    fn advance(&mut self) {
        self.registers.eip = self.following();
    }

    /// Check a memory operand. Use [`Intent::Write`] for one that is read and
    /// written back.
    fn locate(&self, seg: Seg, offset: u32, width: Width, intent: Intent) -> Checked<Target> {
        let linear = self.registers.linear(seg, offset, width.bytes(), intent)?;
        Ok(Target::Memory(linear))
    }

    /// Check the operand of the mode and `r/m` fields.
    fn place(&self, width: Width, intent: Intent) -> Checked<Target> {
        match self.instruction.modrm.map(|modrm| modrm.place) {
            Some(Place::Memory(address)) => {
                let offset = address.offset(&self.registers.gpr);
                self.locate(address.segment, offset, width, intent)
            }
            Some(Place::Register(field)) => Ok(Target::Register(field)),
            None => Err(Exit::Missing),
        }
    }

    /// Read a checked operand, zero-extended.
    fn load(&mut self, target: Target, width: Width) -> u32 {
        match target {
            Target::Register(field) => self.registers.general(field, width),
            Target::Memory(address) => self.port.read(address, width, Purpose::Data),
        }
    }

    /// Write a checked operand.
    fn store(&mut self, target: Target, value: u32, width: Width) {
        match target {
            Target::Register(field) => self.registers.set_general(field, width, value),
            Target::Memory(address) => self.port.write(address, value, width, Purpose::Data),
        }
    }

    /// Segment and offsets of a memory operand of two parts, the first of
    /// `first` bytes. A 16-bit address wraps between them (`single-source
    /// (SingleStepTests)`). That a 32-bit address wraps at 4 GiB in the same
    /// way is `inferred`.
    fn pair(&self, first: Width) -> Checked<(Seg, u32, u32)> {
        let Some(Place::Memory(address)) = self.instruction.modrm.map(|modrm| modrm.place) else {
            return Err(Exit::Missing);
        };
        let start = address.offset(&self.registers.gpr);
        let mut next = start.wrapping_add(first.bytes());
        if !address.wide {
            next &= 0xffff;
        }
        Ok((address.segment, start, next))
    }

    /// Read a memory operand of two parts. Neither part may cross the limit,
    /// and the second is checked after the first is read (`single-source
    /// (SingleStepTests)`).
    fn load_pair(&mut self, first: Width, second: Width) -> Checked<(u32, u32)> {
        let (seg, start, next) = self.pair(first)?;
        let low = self.locate(seg, start, first, Intent::Read)?;
        let low = self.load(low, first);
        let high = self.locate(seg, next, second, Intent::Read)?;
        Ok((low, self.load(high, second)))
    }

    /// Read the far pointer that the `ModRM` byte names: offset, selector.
    fn far_pointer(&mut self) -> Checked<(u32, u16)> {
        let (offset, selector) = self.load_pair(self.operand(), Width::Word)?;
        Ok((offset, selector as u16))
    }

    /// Bits of the stack pointer in use.
    fn stack_mask(&self) -> u32 {
        self.registers.stack_mask()
    }

    /// Stack pointer as an offset in `SS`.
    fn stack_pointer(&self) -> u32 {
        self.registers.stack_pointer()
    }

    /// Install a stack pointer, at the commit point.
    fn set_stack_pointer(&mut self, pointer: u32) {
        self.registers.set_stack_pointer(pointer);
    }

    /// Check the slot that a push from `pointer` writes. Returns the slot and
    /// the stack pointer after the push.
    fn push_slot(&self, pointer: u32, width: Width) -> Checked<(Target, u32)> {
        let (slot, after) = self.registers.push_slot(pointer, width)?;
        Ok((Target::Memory(slot), after))
    }

    /// Check the slot that a pop at `pointer` reads. Returns the slot and the
    /// stack pointer after the pop.
    fn pop_slot(&self, pointer: u32, width: Width) -> Checked<(Target, u32)> {
        let slot = self.locate(Seg::Ss, pointer, width, Intent::Read)?;
        let after = pointer.wrapping_add(width.bytes()) & self.stack_mask();
        Ok((slot, after))
    }

    /// Cut a jump target in the current code segment to the operand size and
    /// check it.
    fn target(&self, offset: u32) -> Checked<u32> {
        let offset = offset & self.operand().mask();
        let limit = self.registers.seg[Seg::Cs as usize].limit;
        if offset > limit {
            return Err(Fault::new(Exception::GeneralProtection).into());
        }
        Ok(offset)
    }

    /// Condition of the low four bits of `Jcc` and `SETcc` \[1, appendix D].
    fn condition(&self) -> bool {
        let on = |flag| self.registers.flag(flag);
        let code = self.instruction.opcode & 0x0f;
        let result = match code >> 1 {
            0 => on(OF),
            1 => on(CF),
            2 => on(ZF),
            3 => on(CF | ZF),
            4 => on(SF),
            5 => on(PF),
            6 => on(SF) != on(OF),
            _ => on(ZF) || on(SF) != on(OF),
        };
        result != (code & 1 != 0)
    }
}

#[cfg(test)]
pub(crate) mod bench;
