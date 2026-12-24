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
//! 5. **Data breakpoints** are compared where an operand is transferred, with
//!    its linear address. The accesses of the processor itself, to descriptor
//!    tables, task state segments and page tables, are not (`inferred`,
//!    U-4736).
//!
//! 6. **Clocks**: an instruction leaves in `case` and `units` what its count
//!    in [`crate::timing`] depends on. The rest of the count passes when it is
//!    complete.
//!
//! [`Step::Missing`] is for an instruction that no part takes, a defect of this
//! crate.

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
mod task;

use top_x86::{CF, OF, PF, SF, Width, ZF};

use crate::access::{Fault, Intent, Mark, Port, Span};
use crate::bus::{Bus, Purpose};
use crate::census::Feature;
#[cfg(feature = "census")]
use crate::census::Note;
use crate::debug::hits;
use crate::decode::{Instruction, Place};
use crate::exception::Exception;
use crate::fetch::{fetch, restart};
use crate::paging::Access;
use crate::prefetch::{LEAD_ENTRY, LEAD_RETURN, LEAD_TRANSFER};
use crate::regs::{Mode, Registers, Seg};
use crate::table::Map;
use crate::timing::{self, Case, Source};
use crate::translate::{Tlb, translate};

/// What one call of [`step`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// The instruction is complete.
    Done,
    /// It raised an exception. The registers are those before it, except that
    /// `POPA` keeps what it has loaded, that a page fault sets `CR2`, and after
    /// [`Effect::TaskSwitch`].
    Fault(Fault),
    /// It calls an interrupt procedure, which returns to `next`. The registers
    /// are those before it; the caller delivers the interrupt.
    Interrupt {
        vector: u8,
        next: u32,
        source: Source,
        #[cfg(feature = "census")]
        instruction: Instruction,
    },
    /// This crate does not execute it yet. No register changed, and
    /// memory only in the accessed and dirty bits of page tables.
    Missing(Feature),
}

/// Why an instruction stopped before its commit point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Exit {
    Fault(Fault),
    Interrupt {
        vector: u8,
        next: u32,
        source: Source,
    },
    Missing(Feature),
}

/// No group has the instruction that the dispatcher gave it.
const UNKNOWN: Exit = Exit::Missing(Feature::Instruction);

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
    /// The registers are those of another task, also after a fault, which then
    /// belongs to that task. `RF` stays as loaded.
    TaskSwitch {
        /// The new task asks for a debug trap on arrival.
        trap: bool,
        /// By `IRET`, which also does what [`Effect::EndNmi`] does.
        returned: bool,
    },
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
    /// Memory, checked at both the segment and the page level.
    Memory { linear: u32, span: Span },
}

/// One instruction with the state it works on.
struct Execution<'a, 'b, B: Bus> {
    registers: &'a mut Registers,
    tlb: &'a mut Tlb,
    port: &'a mut Port<'b, B>,
    instruction: Instruction,
    effect: Effect,
    /// Data breakpoints that its operands hit, as bits of `DR6`.
    hits: u32,
    /// Row of the count table.
    case: Case,
    /// Units for which the row has a count.
    units: u32,
    /// Not the last element of a repeated instruction.
    more: bool,
}

/// Clocks by which an address delays the first data cycle.
fn late(instruction: &Instruction) -> u32 {
    match instruction.modrm.map(|modrm| modrm.place) {
        Some(Place::Memory(address)) => address.two_registers().into(),
        _ => 0,
    }
}

/// Whether the instruction is certain to leave the current stream of code: a
/// transfer without a condition, `LOOP`, or a software interrupt.
fn leaves(instruction: &Instruction) -> bool {
    match (instruction.map, instruction.opcode) {
        (Map::One, 0x9a | 0xc2 | 0xc3 | 0xca..=0xcd | 0xcf | 0xe0..=0xe2 | 0xe8..=0xeb | 0xf1) => {
            true
        }
        (Map::One, 0xff) => instruction.modrm.is_some_and(|m| matches!(m.field, 2..=5)),
        _ => false,
    }
}

/// Fetch and execute the instruction at `CS:EIP`. The effect counts for
/// [`Step::Done`]; of the others, [`Effect::EndNmi`] and
/// [`Effect::TaskSwitch`] count for a fault too. The last part names the data
/// breakpoints that a complete instruction hit, as bits of `DR6`.
pub(crate) fn step<B: Bus>(
    registers: &mut Registers,
    tlb: &mut Tlb,
    port: &mut Port<'_, B>,
) -> (Step, Effect, u32) {
    let instruction = match fetch(registers, tlb, port) {
        Ok(instruction) => instruction,
        Err(fault) => return (Step::Fault(fault), Effect::None, 0),
    };
    let end = registers.code().wrapping_add(instruction.length.into());
    port.begin(end, late(&instruction), leaves(&instruction));
    let mark = port.mark();
    let protected = registers.mode() == Mode::Protected;
    #[cfg(feature = "census")]
    let before = *registers;
    #[cfg(feature = "census")]
    port.note(|| Note::Attempt(&instruction));
    let mut execution = Execution {
        registers,
        tlb,
        port,
        instruction,
        effect: Effect::None,
        hits: 0,
        case: Case::Usual,
        units: 0,
        more: false,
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
        Ok(()) => {
            let lead = execution.settle(mark, protected);
            execution.go_on(lead);
            #[cfg(feature = "census")]
            execution
                .port
                .note(|| Note::Instruction(&before, execution.registers, &instruction));
            Step::Done
        }
        Err(Exit::Fault(fault)) => {
            if matches!(execution.case, Case::Switch(..)) {
                // The new task raised it: the switch is complete.
                execution.settle(mark, protected);
            } else if fault.exception == Exception::Bounds {
                execution.port.spent = execution.port.used(mark);
            }
            Step::Fault(fault)
        }
        Err(Exit::Interrupt {
            vector,
            next,
            source,
        }) => Step::Interrupt {
            vector,
            next,
            source,
            #[cfg(feature = "census")]
            instruction,
        },
        Err(Exit::Missing(feature)) => Step::Missing(feature),
    };
    (step, execution.effect, execution.hits)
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
            // ARPL, descriptor tables, CLTS, control, debug and test registers.
            (Map::One, 0x63) | (Map::Two, 0x00..=0x03 | 0x06 | 0x20..=0x24 | 0x26) => self.system(),
            // WAIT and the coprocessor escapes.
            (Map::One, 0x9b | 0xd8..=0xdf) => self.coprocessor(),
            // The rest moves data or computes.
            _ => self.data(),
        }
    }

    /// The queue after a complete instruction. `lead` is that of a transfer.
    fn go_on(&mut self, lead: Option<u32>) {
        if let Some(lead) = lead {
            restart(self.registers, self.tlb, self.port, lead);
        } else if !self.more
            && let Some(queue) = &mut self.port.queue
        {
            queue.release();
        }
    }

    /// Let the clocks of the instruction pass that its bus cycles did not use.
    /// Returns when a transfer starts to fetch, in clocks before now.
    fn settle(&mut self, mark: Mark, protected: bool) -> Option<u32> {
        let clocks = timing::instruction(&self.instruction, self.case, protected)?;
        let mut count = clocks.variable(self.units, self.port.splits());
        if !self.more {
            count += clocks.constant(&self.instruction);
        }
        if self.more {
            self.port.spent = self.port.used(mark).saturating_sub(count);
        }
        self.port.settle(mark, count);
        if clocks.next {
            Some(LEAD_TRANSFER)
        } else if matches!(self.case, Case::Switch(..) | Case::Outer) {
            Some(LEAD_ENTRY)
        } else {
            self.returns().then_some(LEAD_RETURN)
        }
    }

    fn returns(&self) -> bool {
        self.instruction.map == Map::One && self.instruction.opcode == 0xcf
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
    fn locate(&mut self, seg: Seg, offset: u32, width: Width, intent: Intent) -> Checked<Target> {
        let linear = self.registers.linear(seg, offset, width.bytes(), intent)?;
        let user = self.registers.cpl() == 3;
        self.translated(linear, width, intent, user)
    }

    /// Check the pages of an operand that has passed the segment check, with
    /// the rights of level 3 or of the other levels.
    fn translated(
        &mut self,
        linear: u32,
        width: Width,
        intent: Intent,
        user: bool,
    ) -> Checked<Target> {
        let write = intent == Intent::Write;
        let span = self.span(linear, width, Access { write, user })?;
        Ok(Target::Memory { linear, span })
    }

    fn span(&mut self, linear: u32, width: Width, access: Access) -> Checked<Span> {
        let (registers, tlb) = (&mut *self.registers, &mut *self.tlb);
        let span = translate(registers, tlb, self.port, linear, width.bytes(), access)?;
        Ok(span)
    }

    /// Read a field of a table or of the task state segment. The level of the
    /// program does not count \[1, 6.4.3].
    fn read_system(&mut self, linear: u32, width: Width) -> Checked<u32> {
        let access = Access {
            write: false,
            user: false,
        };
        let span = self.span(linear, width, access)?;
        Ok(self.port.read(span, width, Purpose::System))
    }

    /// Write one.
    fn write_system(&mut self, linear: u32, value: u32, width: Width) -> Checked<()> {
        let access = Access {
            write: true,
            user: false,
        };
        let span = self.span(linear, width, access)?;
        self.port.write(span, value, width, Purpose::System);
        Ok(())
    }

    /// Check the operand of the mode and `r/m` fields.
    fn place(&mut self, width: Width, intent: Intent) -> Checked<Target> {
        match self.instruction.modrm.map(|modrm| modrm.place) {
            Some(Place::Memory(address)) => {
                let offset = address.offset(&self.registers.gpr);
                self.locate(address.segment, offset, width, intent)
            }
            Some(Place::Register(field)) => Ok(Target::Register(field)),
            None => Err(UNKNOWN),
        }
    }

    /// Read a checked operand, zero-extended.
    fn load(&mut self, target: Target, width: Width) -> u32 {
        match target {
            Target::Register(field) => self.registers.general(field, width),
            Target::Memory { linear, span } => {
                self.hits |= hits(self.registers, linear, width.bytes(), Intent::Read);
                self.port.read(span, width, Purpose::Data)
            }
        }
    }

    /// Write a checked operand.
    fn store(&mut self, target: Target, value: u32, width: Width) {
        match target {
            Target::Register(field) => self.registers.set_general(field, width, value),
            Target::Memory { linear, span } => {
                self.hits |= hits(self.registers, linear, width.bytes(), Intent::Write);
                self.port.write(span, value, width, Purpose::Data);
            }
        }
    }

    /// Segment and offsets of a memory operand of two parts, the first of
    /// `first` bytes. A 16-bit address wraps between them (`single-source
    /// (SingleStepTests)`). That a 32-bit address wraps at 4 GiB in the same
    /// way is `inferred`.
    fn pair(&self, first: Width) -> Checked<(Seg, u32, u32)> {
        let Some(Place::Memory(address)) = self.instruction.modrm.map(|modrm| modrm.place) else {
            return Err(UNKNOWN);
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
    fn push_slot(&mut self, pointer: u32, width: Width) -> Checked<(Target, u32)> {
        let (slot, after) = self.registers.push_slot(pointer, width)?;
        let user = self.registers.cpl() == 3;
        Ok((self.translated(slot, width, Intent::Write, user)?, after))
    }

    /// Check the slot that a pop at `pointer` reads. Returns the slot and the
    /// stack pointer after the pop.
    fn pop_slot(&mut self, pointer: u32, width: Width) -> Checked<(Target, u32)> {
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
