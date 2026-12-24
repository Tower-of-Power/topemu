// SPDX-License-Identifier: MPL-2.0
//! `BOUND`, software interrupts, `IRET`, `HLT`, `CLI` and `STI`. The delivery
//! of an interrupt and the state between instructions are in `cpu.rs`.
//!
//! 1. `BOUND` compares signed numbers. Both bounds are checked before the first
//!    read. Exception 5 is a fault: it returns to the `BOUND` \[1, `BOUND`].
//! 2. `INT 3`, `INT n` and a taken `INTO` return to the next instruction
//!    \[1, `INT`]. So does `F1h`, which calls vector 1 (`inferred` from the
//!    vectors in \[3]).
//! 3. `IRET` in real mode pops `IP`, `CS` and the flags; with 32-bit operands
//!    three doublewords \[1, `IRET`]. All three are checked before the first
//!    read, and the target before any register changes (`inferred`). The flags
//!    follow `POPF`, and the 32-bit form also loads `RF` \[1, 12.3].
//! 4. `HLT` needs level 0. `CLI` and `STI` need a level at least as privileged
//!    as `IOPL`, in virtual 8086 mode too \[1, 8.3 and 15.4].

use top_x86::{OF, Width};

use super::{Checked, Effect, Execution, Exit};
use crate::access::{Fault, Intent};
use crate::bus::Bus;
use crate::decode::Place;
use crate::exception::Exception;
use crate::regs::{IF, Mode, RF, Seg, merge_flags, popf_writable};

fn require(allowed: bool) -> Checked<()> {
    if allowed {
        return Ok(());
    }
    Err(Fault::new(Exception::GeneralProtection).into())
}

impl<B: Bus> Execution<'_, '_, B> {
    pub(super) fn events(&mut self) -> Checked<()> {
        match self.instruction.opcode {
            0x62 => self.bound()?,
            0xcc => return self.interrupt(Exception::Breakpoint.vector()),
            0xcd => return self.interrupt(self.instruction.immediate as u8),
            0xce if self.registers.flag(OF) => {
                return self.interrupt(Exception::Overflow.vector());
            }
            0xce => {}
            0xcf => return self.interrupt_return(),
            0xf1 => return self.interrupt(Exception::Debug.vector()),
            0xf4 => {
                require(self.registers.cpl() == 0)?;
                self.effect = Effect::Halt;
            }
            opcode @ (0xfa | 0xfb) => {
                require(self.registers.cpl() <= self.registers.iopl())?;
                if opcode == 0xfa {
                    self.registers.eflags &= !IF;
                } else {
                    self.registers.eflags |= IF;
                    self.effect = Effect::HoldMaskable;
                }
            }
            _ => return Err(Exit::Missing),
        }
        self.advance();
        Ok(())
    }

    fn interrupt(&self, vector: u8) -> Checked<()> {
        let next = self.following();
        Err(Exit::Interrupt { vector, next })
    }

    fn bound(&mut self) -> Checked<()> {
        let Some(Place::Memory(address)) = self.instruction.modrm.map(|modrm| modrm.place) else {
            return Err(Exit::Missing);
        };
        let (seg, width) = (address.segment, self.operand());
        let start = address.offset(&self.registers.gpr);
        self.registers
            .linear(seg, start, 2 * width.bytes(), Intent::Read)?;
        let lower = self.locate(seg, start, width, Intent::Read)?;
        let upper = self.locate(seg, start + width.bytes(), width, Intent::Read)?;
        let signed = |value| width.sign_extend(value) as i32;
        let lower = signed(self.load(lower, width));
        let upper = signed(self.load(upper, width));
        let index = signed(self.registers.general(self.field(), width));
        if (lower..=upper).contains(&index) {
            return Ok(());
        }
        Err(Fault::new(Exception::Bounds).into())
    }

    fn interrupt_return(&mut self) -> Checked<()> {
        if self.registers.mode() != Mode::Real {
            return Err(Exit::Missing);
        }
        let width = self.operand();
        let (offset, pointer) = self.pop_slot(self.stack_pointer(), width)?;
        let (selector, pointer) = self.pop_slot(pointer, width)?;
        let (flags, pointer) = self.pop_slot(pointer, width)?;
        let offset = self.load(offset, width);
        let selector = self.load(selector, width) as u16;
        let image = self.load(flags, width);
        let next = self.target(offset)?;
        let segment = self.segment(Seg::Cs, selector)?;
        let mut writable = popf_writable(0, self.registers.iopl(), width == Width::Dword);
        if width == Width::Dword {
            writable |= RF;
        }
        let r = &mut *self.registers;
        r.eflags = merge_flags(r.eflags, image, writable);
        r.set_stack_pointer(pointer);
        r.seg[Seg::Cs as usize] = segment;
        r.eip = next;
        self.effect = Effect::EndNmi;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
