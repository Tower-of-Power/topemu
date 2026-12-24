// SPDX-License-Identifier: MPL-2.0
//! `BOUND`, software interrupts, `IRET`, `HLT`, `CLI` and `STI`. The delivery
//! of an interrupt and the state between instructions are in `cpu.rs`.
//!
//! 1. `BOUND` compares signed numbers. The lower one is read before the upper one
//!    is checked, and a 16-bit address wraps between them \[3]. Exception 5 is a fault: it returns to the `BOUND` \[1, `BOUND`].
//! 2. `INT 3`, `INT n` and a taken `INTO` return to the next instruction
//!    \[1, `INT`]. So does `F1h`, which calls vector 1 (`inferred` from the
//!    vectors in \[3]).
//! 3. `IRET` in real mode pops `IP`, `CS` and the flags; with 32-bit operands
//!    three doublewords \[1, `IRET`]. All three are checked before the first
//!    read, and the target before any register changes (`inferred`). The flags
//!    follow `POPF`, and the 32-bit form also loads `RF` \[1, 12.3]. In
//!    protected mode it is a far return, in `far.rs`, or
//!    with `NT` set the return to another task, in `task.rs`.
//! 4. `HLT` needs level 0. `CLI` and `STI` need a level at least as privileged
//!    as `IOPL`, in virtual 8086 mode too \[1, 8.3 and 15.4].
//! 5. In virtual 8086 mode `INT n` and `IRET` need `IOPL` 3, before anything
//!    else; `INT 3`, `INTO` and `BOUND` do not \[1, 15.4]\[2, 4.5]. That `F1h`
//!    does not either is `inferred`. `IRET` then works as in real mode and
//!    changes neither `VM` nor `IOPL` \[1, `IRET`].

use top_x86::OF;

use super::{Checked, Effect, Execution, Exit, UNKNOWN, require};
use crate::access::Fault;
use crate::bus::Bus;
use crate::exception::Exception;
use crate::regs::{IF, Mode, NT, RF, Seg, merge_flags, popf_writable};
use crate::timing::Source;

impl<B: Bus> Execution<'_, '_, B> {
    pub(super) fn events(&mut self) -> Checked<()> {
        match self.instruction.opcode {
            0x62 => self.bound()?,
            0xcc => return self.interrupt(Exception::Breakpoint.vector(), Source::Breakpoint),
            0xcd => {
                self.check_virtual()?;
                return self.interrupt(self.instruction.immediate as u8, Source::Immediate);
            }
            0xce if self.registers.flag(OF) => {
                return self.interrupt(Exception::Overflow.vector(), Source::Overflow);
            }
            0xce => {}
            0xcf => return self.interrupt_return(),
            0xf1 => return self.interrupt(Exception::Debug.vector(), Source::Breakpoint),
            0xf4 => {
                require(self.registers.cpl() == 0)?;
                self.effect = Effect::Halt;
                self.port.stop(self.port.clock() + 2);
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
            _ => return Err(UNKNOWN),
        }
        self.advance();
        Ok(())
    }

    fn interrupt(&self, vector: u8, source: Source) -> Checked<()> {
        let next = self.following();
        Err(Exit::Interrupt {
            vector,
            next,
            source,
        })
    }

    fn bound(&mut self) -> Checked<()> {
        let width = self.operand();
        let (lower, upper) = self.load_pair(width, width)?;
        let signed = |value| width.sign_extend(value) as i32;
        let lower = signed(lower);
        let upper = signed(upper);
        let index = signed(self.registers.general(self.field(), width));
        if (lower..=upper).contains(&index) {
            return Ok(());
        }
        Err(Fault::new(Exception::Bounds).into())
    }

    fn interrupt_return(&mut self) -> Checked<()> {
        self.effect = Effect::EndNmi;
        match self.registers.mode() {
            Mode::Real => self.real_return()?,
            Mode::Protected if self.registers.flag(NT) => self.task_return()?,
            Mode::Protected => self.far_return(true)?,
            Mode::Virtual8086 => {
                self.check_virtual()?;
                self.real_return()?;
            }
        }
        Ok(())
    }

    /// The check of the instructions that need `IOPL` 3 in virtual 8086 mode
    /// only.
    pub(super) fn check_virtual(&self) -> Checked<()> {
        let r = &self.registers;
        require(r.mode() != Mode::Virtual8086 || r.iopl() == 3)
    }

    /// The flags after `IRET` has popped an image of them.
    pub(super) fn returned_flags(&self, image: u32) -> u32 {
        let r = &self.registers;
        let wide = self.instruction.operand32;
        let writable = popf_writable(r.cpl(), r.iopl(), wide) | if wide { RF } else { 0 };
        merge_flags(r.eflags, image, writable)
    }

    fn real_return(&mut self) -> Checked<()> {
        let width = self.operand();
        let (offset, pointer) = self.pop_slot(self.stack_pointer(), width)?;
        let (selector, pointer) = self.pop_slot(pointer, width)?;
        let (flags, pointer) = self.pop_slot(pointer, width)?;
        let offset = self.load(offset, width);
        let selector = self.load(selector, width) as u16;
        let image = self.load(flags, width);
        let next = self.target(offset)?;
        let segment = self.segment(Seg::Cs, selector)?;
        let flags = self.returned_flags(image);
        let r = &mut *self.registers;
        r.eflags = flags;
        r.set_stack_pointer(pointer);
        r.seg[Seg::Cs as usize] = segment;
        r.eip = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
