// SPDX-License-Identifier: MPL-2.0
//! Stack instructions. SS selects the stack address width independently of
//! the operand width, which determines the size of each slot.
//!
//! 1. PUSH uses the original stack pointer for both a register source and a
//!    memory effective address. The byte immediate is sign-extended. A
//!    segment selector moves the pointer by a full slot but writes only its
//!    low word \[2] \[1, `PUSH`].
//! 2. POP reads the full slot, but into a segment register only the low word,
//!    which alone has to be inside the limit \[2]. An ESP-based
//!    memory destination uses the incremented pointer (inferred from the
//!    instruction ordering contract). POP into SP or ESP installs the popped
//!    value in the operand-width portion of the register \[1, `POP`].
//! 3. PUSHA saves the original SP or ESP in the fifth slot. It writes the
//!    slots from the final stack pointer up, EDI first, wrapping with SP, and
//!    a limit fault leaves those before it written \[2]. POPA drops the value
//!    of the fifth slot, except that POPAD on a 16-bit stack loads the upper
//!    half of ESP from it \[2]. A limit fault leaves the registers before it loaded \[2]. Stack limit
//!    failures use #SS, including real-mode PUSHA at odd SP 7–15, where the
//!    manual names #GP \[2] \[1, `PUSHA`, `POPA`].
//! 4. PUSHFD clears VM and RF in the image (inferred). POPF preserves those
//!    bits and observes privilege restrictions on IF and IOPL. In virtual
//!    8086 mode both instructions require IOPL 3 \[1, `PUSHF`, `POPF`, 15.4].
//! 5. ENTER masks the nesting level to five bits and interleaves old frame
//!    reads with pushes. For mixed widths, old frame offsets use the stack
//!    width, and the saved frame pointer includes the untouched upper ESP
//!    bits on a 16-bit stack (inferred). The final allocated pointer must
//!    name a byte within SS (inferred). LEAVE takes its initial pointer from
//!    BP or EBP by stack width, and restores the frame register by operand
//!    width \[1, `ENTER`, `LEAVE`].
//! 6. ENTER, PUSHA and POPA check the pages of all their slots before the
//!    first transfer, because the instruction starts again after a page fault
//!    (inferred, U-4733). A limit fault still comes at its slot. ENTER also
//!    faults where a write at the final stack pointer would cause a page
//!    fault \[3]. Here that write is one byte, as in the limit check (inferred,
//!    U-4733).
//!
//! Segment loads use the spine's real-mode path.
//!
//! \[1] Intel, *80386 Programmer's Reference Manual* (1986), chapter 17.
//! \[2] `single-source (SingleStepTests)`: every vector of a 386EX agrees.
//! \[3] Intel, *64 and IA-32 Architectures Software Developer's Manual*,
//! volume 2, `ENTER`; stage 1Ah of `barotto/test386.asm` at revision
//! `cfd052d` expects the same.

use top_x86::Width;

use super::{Checked, Effect, Execution, Exit, Target, UNKNOWN};
use crate::access::Intent;
use crate::bus::Bus;
use crate::decode::Place;
use crate::exception::Exception;
use crate::regs::{CR0_PG, RF, Seg, VM, gpr, merge_flags, popf_writable};
use crate::table::Map;
use crate::timing::Case;

impl<B: Bus> Execution<'_, '_, B> {
    pub(super) fn stack(&mut self) -> Checked<()> {
        let i = self.instruction;
        match (i.map, i.opcode) {
            (Map::One, 0x06 | 0x0e | 0x16 | 0x1e) => {
                self.push_selector(Seg::from_field(i.opcode >> 3).ok_or(UNKNOWN)?)?;
            }
            (Map::One, 0x07 | 0x17 | 0x1f) => {
                self.pop_selector(Seg::from_field(i.opcode >> 3).ok_or(UNKNOWN)?)?;
            }
            (Map::Two, 0xa0) => self.push_selector(Seg::Fs)?,
            (Map::Two, 0xa1) => self.pop_selector(Seg::Fs)?,
            (Map::Two, 0xa8) => self.push_selector(Seg::Gs)?,
            (Map::Two, 0xa9) => self.pop_selector(Seg::Gs)?,
            (Map::One, 0x50..=0x57) => self.push_from(Target::Register(i.opcode & 7))?,
            (Map::One, 0x58..=0x5f) => self.pop_into(Some(i.opcode & 7))?,
            (Map::One, 0x60) => self.push_all()?,
            (Map::One, 0x61) => self.pop_all()?,
            (Map::One, 0x68) => self.push_value(i.immediate)?,
            (Map::One, 0x6a) => self.push_value(Width::Byte.sign_extend(i.immediate))?,
            (Map::One, 0x8f) => self.pop_into(None)?,
            (Map::One, 0x9c) => {
                self.check_flags_stack()?;
                self.push_value(self.registers.eflags & !(RF | VM))?;
            }
            (Map::One, 0x9d) => self.pop_flags()?,
            (Map::One, 0xc8) => self.enter()?,
            (Map::One, 0xc9) => self.leave()?,
            (Map::One, 0xff) if self.field() == 6 => {
                let source = self.place(self.operand(), Intent::Read)?;
                self.push_from(source)?;
            }
            _ => return Err(UNKNOWN),
        }
        self.advance();
        Ok(())
    }

    fn push_value(&mut self, value: u32) -> Checked<()> {
        let width = self.operand();
        let (slot, after) = self.push_slot(self.stack_pointer(), width)?;
        self.store(slot, value, width);
        self.set_stack_pointer(after);
        Ok(())
    }

    fn push_from(&mut self, source: Target) -> Checked<()> {
        let width = self.operand();
        let value = self.load(source, width);
        let (slot, after) = self.push_slot(self.stack_pointer(), width)?;
        self.store(slot, value, width);
        self.set_stack_pointer(after);
        Ok(())
    }

    fn push_selector(&mut self, seg: Seg) -> Checked<()> {
        let after = self.stack_pointer().wrapping_sub(self.operand().bytes()) & self.stack_mask();
        let slot = self.locate(Seg::Ss, after, Width::Word, Intent::Write)?;
        let selector = self.registers.seg[seg as usize].selector;
        self.store(slot, u32::from(selector), Width::Word);
        self.set_stack_pointer(after);
        Ok(())
    }

    fn pop_selector(&mut self, seg: Seg) -> Checked<()> {
        let pointer = self.stack_pointer();
        let slot = self.locate(Seg::Ss, pointer, Width::Word, Intent::Read)?;
        let after = pointer.wrapping_add(self.operand().bytes()) & self.stack_mask();
        let selector = self.load(slot, Width::Word) as u16;
        let segment = self.segment(seg, selector)?;
        self.set_stack_pointer(after);
        self.registers.seg[seg as usize] = segment;
        if seg == Seg::Ss {
            self.effect = Effect::HoldAll;
        }
        Ok(())
    }

    fn pop_into(&mut self, explicit: Option<u8>) -> Checked<()> {
        let width = self.operand();
        let (slot, after) = self.pop_slot(self.stack_pointer(), width)?;
        let value = self.load(slot, width);
        let destination = match (explicit, self.instruction.modrm.map(|m| m.place)) {
            (Some(field), _) => Target::Register(field),
            (None, Some(Place::Register(field))) => Target::Register(field),
            (None, Some(Place::Memory(address))) => {
                let mut gpr = self.registers.gpr;
                gpr[gpr::ESP] = self.joined_stack_pointer(after);
                self.locate(address.segment, address.offset(&gpr), width, Intent::Write)?
            }
            (None, None) => return Err(UNKNOWN),
        };
        match destination {
            Target::Memory { .. } => {
                self.store(destination, value, width);
                self.set_stack_pointer(after);
            }
            Target::Register(_) => {
                self.set_stack_pointer(after);
                self.store(destination, value, width);
            }
        }
        Ok(())
    }

    fn joined_stack_pointer(&self, pointer: u32) -> u32 {
        (self.registers.gpr[gpr::ESP] & !self.stack_mask()) | pointer
    }

    /// Check the pages of the stack slots that an instruction is about to
    /// use, in their order. A slot outside the limit ends the check: that
    /// fault comes when the instruction gets there.
    fn check_pages(
        &mut self,
        slots: impl IntoIterator<Item = (u32, Intent)>,
        width: Width,
    ) -> Checked<()> {
        if self.registers.cr0 & CR0_PG == 0 {
            return Ok(());
        }
        let mask = self.stack_mask();
        for (pointer, intent) in slots {
            match self.locate(Seg::Ss, pointer & mask, width, intent) {
                Ok(_) => {}
                Err(Exit::Fault(fault)) if fault.exception != Exception::PageFault => break,
                Err(exit) => return Err(exit),
            }
        }
        Ok(())
    }

    /// The same for the eight slots from `pointer` up.
    fn check_all_pages(&mut self, pointer: u32, width: Width, intent: Intent) -> Checked<()> {
        let slots = (0..8).map(|n| (pointer.wrapping_add(n * width.bytes()), intent));
        self.check_pages(slots, width)
    }

    fn push_all(&mut self) -> Checked<()> {
        let (width, mask) = (self.operand(), self.stack_mask());
        let after = self.stack_pointer().wrapping_sub(8 * width.bytes()) & mask;
        self.check_all_pages(after, width, Intent::Write)?;
        let mut pointer = after;
        for field in (0..8).rev() {
            let slot = self.locate(Seg::Ss, pointer, width, Intent::Write)?;
            self.store(slot, self.registers.general(field, width), width);
            pointer = pointer.wrapping_add(width.bytes()) & mask;
        }
        self.set_stack_pointer(after);
        Ok(())
    }

    fn pop_all(&mut self) -> Checked<()> {
        let width = self.operand();
        let mut pointer = self.stack_pointer();
        self.check_all_pages(pointer, width, Intent::Read)?;
        let mut dropped = 0;
        for field in (0..8).rev() {
            let (slot, after) = self.pop_slot(pointer, width)?;
            let popped = self.load(slot, width);
            if usize::from(field) == gpr::ESP {
                dropped = popped;
            } else {
                self.registers.set_general(field, width, popped);
            }
            pointer = after;
        }
        // The new pointer replaces the part that the stack width covers.
        self.registers.set_general(gpr::ESP as u8, width, dropped);
        self.set_stack_pointer(pointer);
        Ok(())
    }

    fn check_flags_stack(&self) -> Checked<()> {
        self.check_virtual()
    }

    fn pop_flags(&mut self) -> Checked<()> {
        self.check_flags_stack()?;
        let width = self.operand();
        let (slot, after) = self.pop_slot(self.stack_pointer(), width)?;
        let image = self.load(slot, width);
        let r = &mut *self.registers;
        let writable = popf_writable(r.cpl(), r.iopl(), self.instruction.operand32);
        r.eflags = merge_flags(r.eflags, image, writable);
        self.set_stack_pointer(after);
        self.effect = Effect::KeepRestart;
        Ok(())
    }

    fn enter(&mut self) -> Checked<()> {
        let width = self.operand();
        let mask = self.stack_mask();
        let old_frame = self.registers.gpr[gpr::EBP];
        let level = u32::from(self.instruction.second % 32);
        self.units = level.saturating_sub(1);
        self.case = match level {
            0 => Case::Usual,
            1 => Case::FirstLevel,
            _ => Case::Nested,
        };
        let top = self.stack_pointer();
        let push = move |n| (top.wrapping_sub(n * width.bytes()), Intent::Write);
        let copies = (1..level).flat_map(|n| {
            let source = old_frame.wrapping_sub(n * width.bytes());
            [(source, Intent::Read), push(n + 1)]
        });
        let last = (level != 0).then(|| push(level + 1));
        let pushed = push(if level == 0 { 1 } else { level + 1 }).0;
        let end = pushed.wrapping_sub(self.instruction.immediate);
        let slots = [push(1)].into_iter().chain(copies).chain(last);
        self.check_pages(slots, width)?;
        self.check_pages([(end, Intent::Write)], Width::Byte)?;
        let (slot, frame) = self.push_slot(top, width)?;
        self.store(slot, old_frame, width);
        let mut pointer = frame;
        let mut source = old_frame & mask;
        for _ in 1..level {
            source = source.wrapping_sub(width.bytes()) & mask;
            let old = self.locate(Seg::Ss, source, width, Intent::Read)?;
            let value = self.load(old, width);
            let (slot, after) = self.push_slot(pointer, width)?;
            self.store(slot, value, width);
            pointer = after;
        }
        if level != 0 {
            let (slot, after) = self.push_slot(pointer, width)?;
            self.store(slot, self.joined_stack_pointer(frame), width);
            pointer = after;
        }
        let after = pointer.wrapping_sub(self.instruction.immediate) & mask;
        self.registers.linear(Seg::Ss, after, 1, Intent::Write)?;
        let new_frame = self.joined_stack_pointer(frame);
        self.registers.set_general(gpr::EBP as u8, width, new_frame);
        self.set_stack_pointer(after);
        Ok(())
    }

    fn leave(&mut self) -> Checked<()> {
        let width = self.operand();
        let pointer = self.registers.gpr[gpr::EBP] & self.stack_mask();
        let (slot, after) = self.pop_slot(pointer, width)?;
        let frame = self.load(slot, width);
        self.registers.set_general(gpr::EBP as u8, width, frame);
        self.set_stack_pointer(after);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
