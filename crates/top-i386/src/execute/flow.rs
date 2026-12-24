// SPDX-License-Identifier: MPL-2.0
//! Near and far jumps, calls and returns, and count-controlled branches.
//!
//! 1. Relative branches add the displacement to the end of the instruction.
//!    A 16-bit target wraps before the CS limit check. An untaken conditional
//!    branch does not check the target \[1, `JMP`, `Jcc`].
//! 2. LOOP uses CX or ECX by address size and preserves flags. The decrement
//!    commits only after any taken target passes its check. JCXZ/JECXZ tests
//!    the count without changing it \[1, `LOOP`, `Jcc`, 9.8].
//! 3. CALL records the following offset. A far call also pushes CS in the
//!    higher slot, zero-padded for a doubleword \[2]. Near indirect
//!    CALL reads its source before checking the stack. A far call resolves
//!    CS first and checks both slots before either write \[1, `CALL`].
//! 4. Far RET reads the offset before it checks the slot of the selector
//!    \[2]. The selector comes
//!    from the low word of a full operand-width slot. The optional operand
//!    advances the stack pointer by a byte count in either size, following
//!    the operation listing where the description differs \[1, `RET`].
//! 5. Real-mode far transfers replace the CS selector and base and keep its
//!    cached limit. A far transfer from reset discards the reset-only base
//!    \[1, `JMP`, `CALL`, `RET`, 14.5].
//! 6. A far pointer in memory is read as two operands: the offset is read
//!    before the selector is checked, and a 16-bit address wraps between
//!    them \[2].
//!
//! Far transfers in protected mode are in `far.rs`.
//!
//! \[1] Intel, *80386 Programmer's Reference Manual* (1986).
//! \[2] `single-source (SingleStepTests)`: every vector of a 386EX agrees.

use top_x86::{Width, ZF};

use super::{Checked, Execution, UNKNOWN};
use crate::access::Intent;
use crate::bus::Bus;
use crate::regs::{Mode, Seg, gpr};
use crate::table::Map;
use crate::timing::Case;

impl<B: Bus> Execution<'_, '_, B> {
    pub(super) fn flow(&mut self) -> Checked<()> {
        let i = self.instruction;
        match (i.map, i.opcode) {
            (Map::One, 0x70..=0x7f) | (Map::Two, 0x80..=0x8f) => {
                if self.condition() {
                    self.case = Case::Taken;
                    self.transfer(self.relative_offset(), None, false)?;
                } else {
                    self.advance();
                }
            }
            (Map::One, 0xe0..=0xe3) => self.count_branch()?,
            (Map::One, 0xe8..=0xe9 | 0xeb) => {
                self.transfer(self.relative_offset(), None, i.opcode == 0xe8)?;
            }
            (Map::One, 0x9a | 0xea) => {
                self.transfer(i.immediate, Some(i.second), i.opcode == 0x9a)?;
            }
            (Map::One, 0xff) => match self.field() {
                field @ (2 | 4) => {
                    let width = self.operand();
                    let source = self.place(width, Intent::Read)?;
                    let offset = self.load(source, width);
                    self.transfer(offset, None, field == 2)?;
                }
                field @ (3 | 5) => {
                    let (offset, selector) = self.far_pointer()?;
                    self.transfer(offset, Some(selector), field == 3)?;
                }
                _ => return Err(UNKNOWN),
            },
            (Map::One, 0xc2 | 0xc3 | 0xca | 0xcb) => {
                self.return_from_call(matches!(i.opcode, 0xca | 0xcb))?;
            }
            _ => return Err(UNKNOWN),
        }
        Ok(())
    }

    fn relative_offset(&self) -> u32 {
        self.following().wrapping_add(self.instruction.immediate)
    }

    fn count_branch(&mut self) -> Checked<()> {
        let count_width = if self.instruction.address32 {
            Width::Dword
        } else {
            Width::Word
        };
        let opcode = self.instruction.opcode;
        let test_only = opcode == 0xe3;
        let field = gpr::ECX as u8;
        let old = self.registers.general(field, count_width);
        let count = old.wrapping_sub(1) & count_width.mask();
        let taken = if test_only {
            old == 0
        } else {
            let zero = self.registers.flag(ZF);
            count != 0 && (opcode == 0xe2 || zero == (opcode == 0xe1))
        };
        let next = if taken {
            self.target(self.relative_offset())?
        } else {
            self.following()
        };
        if test_only && taken {
            self.case = Case::Taken;
        }
        if !test_only {
            self.registers.set_general(field, count_width, count);
        }
        self.registers.eip = next;
        Ok(())
    }

    fn transfer(&mut self, offset: u32, selector: Option<u16>, call: bool) -> Checked<()> {
        if let Some(selector) = selector
            && self.registers.mode() == Mode::Protected
        {
            return self.far_transfer(offset, selector, call);
        }
        let segment = selector
            .map(|value| self.segment(Seg::Cs, value))
            .transpose()?;
        let next = if call {
            let width = self.operand();
            let mut pointer = self.stack_pointer();
            let mut cs_slot = None;
            if segment.is_some() {
                let (slot, after) = self.push_slot(pointer, width)?;
                cs_slot = Some(slot);
                pointer = after;
            }
            let (slot, after) = self.push_slot(pointer, width)?;
            let next = self.target(offset)?;
            if let Some(cs_slot) = cs_slot {
                let old_cs = self.registers.seg[Seg::Cs as usize].selector;
                self.store(cs_slot, u32::from(old_cs), width);
            }
            self.store(slot, self.following(), width);
            self.set_stack_pointer(after);
            next
        } else {
            self.target(offset)?
        };
        if let Some(segment) = segment {
            self.registers.seg[Seg::Cs as usize] = segment;
        }
        self.registers.eip = next;
        Ok(())
    }

    fn return_from_call(&mut self, far: bool) -> Checked<()> {
        if far && self.registers.mode() == Mode::Protected {
            return self.far_return(false);
        }
        let width = self.operand();
        let (slot, mut pointer) = self.pop_slot(self.stack_pointer(), width)?;
        let offset = self.load(slot, width);
        let segment = if far {
            let (slot, after) = self.pop_slot(pointer, width)?;
            pointer = after;
            let selector = self.load(slot, width) as u16;
            Some(self.segment(Seg::Cs, selector)?)
        } else {
            None
        };
        let next = self.target(offset)?;
        self.set_stack_pointer(pointer.wrapping_add(self.instruction.immediate));
        if let Some(segment) = segment {
            self.registers.seg[Seg::Cs as usize] = segment;
        }
        self.registers.eip = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
