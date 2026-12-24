// SPDX-License-Identifier: MPL-2.0
//! The instruction step of the SH-4: fetch, checks, branches with their
//! delay slots, exception entry and interrupt acceptance.
//!
//! # Overview
//!
//! **Official · \[1] exception chapter and instruction descriptions, read
//! through \[4]; high unless stated.** [`Cpu::step`] runs one instruction, or
//! a delayed branch together with its slot. Interrupts are not accepted
//! between the two, so the pair is one step and no pending branch exists
//! between steps (or in a savestate).
//!
//! # Behaviour and quirks
//!
//! 1. **Order of the checks** follows the priorities of
//!    [`crate::exception`]: instruction address error, fetch fault, illegal
//!    instruction, FPU disable, then the faults of the data access or the
//!    FPU exception.
//! 2. **Instruction address error.** An odd PC, or a PC from `0x80000000` up
//!    in user mode. TEA takes the address.
//! 3. **Delay slots.** The branch reads its target and condition, and writes
//!    PR, before the slot runs. An instruction in the slot that may not be
//!    there raises the slot illegal instruction exception. Every exception
//!    of the slot saves the address of the branch, and what the branch
//!    already did (PR, the SR of RTE) stays done.
//! 4. **BT/S and BF/S not taken** continue with the next instruction as an
//!    ordinary step (crate decode quirk 4).
//! 5. **RTE.** The slot is fetched with the SR from before the instruction
//!    and executes with the one restored from SSR. The documents forbid an
//!    exception in this slot; this model enters it like any other. When the
//!    fetch itself faults, SR is not restored yet.
//! 6. **TRAPA** writes TRA and saves the address of the next instruction.
//! 7. **SLEEP** stops the core until an interrupt or a reset. PC already
//!    points at the next instruction. A sleeping core accepts interrupts
//!    whatever SR.BL says (**Official · \[5] §6.6.1 and figure 8; high**);
//!    SR.IMASK still applies to maskable ones. SSR then holds the SR with BL
//!    set.
//! 8. **SR.BL set.** A general exception then does not enter its handler.
//!    [`Event::Blocked`] reports it with every register unchanged (U-5200),
//!    and the owner decides what the reset does to the rest of the chip.
//!
//! # Known unknowns
//!
//! - U-5200.
//! - PTEH.VPN, which address errors and TLB faults also write, belongs to
//!   the MMU and is not modelled here.
//! - Cycle counts: [`crate::decode::Entry::issue`] is not filled yet.
//! - FIPR, FTRV, FSCA and FSRRA are not implemented;
//!   [`Event::Unimplemented`] reports them.
//!
//! # References
//!
//! See the crate root header: \[1], \[2] exception chapter, \[4], \[5].
#![allow(clippy::cast_sign_loss)]
use top_state::pod_struct;

use crate::bus::{Bus, Fault};
use crate::decode::{self, Op, flag};
use crate::exception::{self, Exception, Outcome};
use crate::fpu::{FpuTrap, execute_fpu};
use crate::isa::execute_register;
use crate::mem::execute_memory;
use crate::regs::{Registers, sr};

/// First address user mode cannot fetch from.
const PRIVILEGED_START: u32 = 0x8000_0000;

/// What one step did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    /// One instruction completed.
    Executed,
    /// A delayed branch and its slot completed.
    ExecutedPair,
    /// SLEEP completed; the core is asleep.
    Slept,
    /// The core was asleep; nothing ran.
    Asleep,
    /// An exception was taken; PC is at its handler.
    Exception(Exception),
    /// An exception was raised with SR.BL set (quirk 8). PC still points at
    /// the instruction, or at the delayed branch.
    Blocked(Exception),
    /// The instruction has no implementation yet. Nothing changed, except by
    /// a delayed branch before it.
    Unimplemented(Op),
}

/// The processor core: the register file and the cause registers that
/// exception entry writes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cpu {
    pub regs: Registers,
    /// Address of the last address error or TLB exception.
    pub tea: u32,
    /// Immediate of the last TRAPA, times four.
    pub tra: u32,
    /// Code of the last reset or general exception.
    pub expevt: u32,
    /// Code of the last interrupt.
    pub intevt: u32,
    /// 1 between SLEEP and the event that ends it.
    asleep: u32,
}
pod_struct!(Cpu {
    1 => regs: Registers,
    2 => tea: u32,
    3 => tra: u32,
    4 => expevt: u32,
    5 => intevt: u32,
    6 => asleep: u32,
});

/// How an instruction ended before it completed.
#[derive(Clone, Copy)]
enum Stop {
    Raise(Exception, Option<u32>),
    Unimplemented(Op),
}

impl From<Fault> for Stop {
    fn from(fault: Fault) -> Self {
        Self::Raise(fault.exception, Some(fault.address))
    }
}

impl From<FpuTrap> for Stop {
    fn from(FpuTrap: FpuTrap) -> Self {
        Self::Raise(Exception::FpuException, None)
    }
}

/// How an instruction that completed goes on.
enum Next {
    /// At the following instruction.
    Follow,
    /// At this address, without a slot.
    Jump(u32),
    /// At this address, after the slot.
    Delayed(u32),
    /// Where RTE returns, after the slot.
    Return,
    /// At the following instruction, asleep.
    Sleep,
}

impl Cpu {
    /// State after a power-on reset.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            regs: Registers::power_on(),
            tea: 0,
            tra: 0,
            expevt: Exception::PowerOnReset.code(),
            intevt: 0,
            asleep: 0,
        }
    }

    /// Takes a reset: power-on, manual, H-UDI or a TLB multiple hit. The
    /// registers the documents call undefined keep their values.
    pub fn reset(&mut self, kind: Exception) {
        debug_assert!(kind.is_reset());
        self.regs.manual_reset();
        self.expevt = kind.code();
        self.asleep = 0;
    }

    /// True between SLEEP and the event that ends it.
    #[must_use]
    pub const fn asleep(&self) -> bool {
        self.asleep != 0
    }

    /// Offers a maskable request with its INTEVT `code` and `level` (1–15)
    /// between two steps. Returns true when it was accepted.
    pub fn interrupt(&mut self, code: u32, level: u32) -> bool {
        let sr = if self.asleep() {
            self.regs.sr & !sr::BL
        } else {
            self.regs.sr
        };
        exception::accepts(sr, level) && self.enter_interrupt(code)
    }

    /// Offers the non-maskable interrupt between two steps. SR.BL holds it,
    /// unless the core sleeps or `through_block` (`ICR.NMIB`) is set. Returns
    /// true when it was accepted.
    pub fn nmi(&mut self, through_block: bool) -> bool {
        (through_block || self.asleep() || self.regs.sr & sr::BL == 0)
            && self.enter_interrupt(exception::Interrupt::Nmi.code())
    }

    fn enter_interrupt(&mut self, code: u32) -> bool {
        let next = self.regs.pc;
        exception::accept_interrupt(&mut self.regs, next);
        self.intevt = code;
        self.asleep = 0;
        true
    }

    /// Runs one instruction, or a delayed branch and its slot.
    pub fn step<B: Bus + ?Sized>(&mut self, bus: &mut B) -> Event {
        if self.asleep() {
            return Event::Asleep;
        }
        let pc = self.regs.pc;
        let next = match self
            .fetch(bus, pc)
            .and_then(|word| self.execute(bus, word, pc, false))
        {
            Ok(next) => next,
            Err(stop) => return self.stop(stop, pc, None),
        };
        match next {
            Next::Follow => {
                self.regs.pc = pc.wrapping_add(2);
                Event::Executed
            }
            Next::Jump(target) => {
                self.regs.pc = target;
                Event::Executed
            }
            Next::Sleep => {
                self.regs.pc = pc.wrapping_add(2);
                self.asleep = 1;
                Event::Slept
            }
            Next::Delayed(target) => self.slot(bus, pc, Some(target)),
            Next::Return => self.slot(bus, pc, None),
        }
    }

    /// Runs the slot of the delayed branch at `branch`, then jumps to
    /// `target`, or to where RTE returns when there is none.
    fn slot<B: Bus + ?Sized>(&mut self, bus: &mut B, branch: u32, target: Option<u32>) -> Event {
        let pc = branch.wrapping_add(2);
        let word = match self.fetch(bus, pc) {
            Ok(word) => word,
            Err(stop) => return self.stop(stop, pc, Some(branch)),
        };
        let target = target.unwrap_or_else(|| exception::rte(&mut self.regs));
        match self.execute(bus, word, pc, true) {
            Ok(next) => {
                self.regs.pc = target;
                // SLEEP is the one legal slot instruction that does more
                // than continue; branches are illegal there.
                if matches!(next, Next::Sleep) {
                    self.asleep = 1;
                    Event::Slept
                } else {
                    Event::ExecutedPair
                }
            }
            Err(stop) => self.stop(stop, pc, Some(branch)),
        }
    }

    /// Raises what ended the instruction at `pc`.
    fn stop(&mut self, stop: Stop, pc: u32, branch: Option<u32>) -> Event {
        let (exception, address) = match stop {
            Stop::Raise(exception, address) => (exception, address),
            Stop::Unimplemented(op) => return Event::Unimplemented(op),
        };
        let saved = if exception.completion() {
            pc.wrapping_add(2)
        } else {
            pc
        };
        match exception::enter(&mut self.regs, exception, saved, branch) {
            Outcome::Entered { code } => {
                self.expevt = code;
                self.tea = address.unwrap_or(self.tea);
                Event::Exception(exception)
            }
            Outcome::BlockedReset { .. } => Event::Blocked(exception),
        }
    }

    fn fetch<B: Bus + ?Sized>(&self, bus: &mut B, pc: u32) -> Result<u16, Stop> {
        if pc & 1 != 0 || (pc >= PRIVILEGED_START && !self.regs.privileged()) {
            return Err(Stop::Raise(Exception::InstructionAddressError, Some(pc)));
        }
        Ok(bus.fetch(pc)?)
    }

    /// Runs the instruction `word` at `pc` up to, but not including, the
    /// change of PC.
    fn execute<B: Bus + ?Sized>(
        &mut self,
        bus: &mut B,
        word: u16,
        pc: u32,
        in_slot: bool,
    ) -> Result<Next, Stop> {
        let raise = |exception| Err(Stop::Raise(exception, None));
        let illegal = if in_slot {
            Exception::SlotIllegalInstruction
        } else {
            Exception::IllegalInstruction
        };
        let Some(entry) = decode::lookup(word) else {
            return raise(illegal);
        };
        let has = |bit: u8| entry.flags & bit != 0;
        if (has(flag::PRIVILEGED) && !self.regs.privileged())
            || (in_slot && has(flag::SLOT_ILLEGAL))
        {
            return raise(illegal);
        }
        if has(flag::FPU) && self.regs.sr & sr::FD != 0 {
            return raise(if in_slot {
                Exception::SlotFpuDisable
            } else {
                Exception::FpuDisable
            });
        }
        if let Some(next) = self.branch(entry.op, word, pc) {
            return Ok(next);
        }
        match entry.op {
            Op::Trapa => {
                // TRA keeps its value when SR.BL turns the trap into a reset.
                if self.regs.sr & sr::BL == 0 {
                    self.tra = exception::tra(decode::imm8(word));
                }
                raise(Exception::Trapa)
            }
            Op::Sleep => Ok(Next::Sleep),
            Op::Ldtlb => {
                bus.load_tlb();
                Ok(Next::Follow)
            }
            Op::Mova => {
                self.regs.r[0] = decode::pc_relative_long(pc, word);
                Ok(Next::Follow)
            }
            op => {
                if execute_register(&mut self.regs, op, word)
                    || execute_memory(&mut self.regs, bus, op, word, pc)?
                    || execute_fpu(&mut self.regs, op, word)?
                {
                    Ok(Next::Follow)
                } else {
                    Err(Stop::Unimplemented(op))
                }
            }
        }
    }

    /// Where a branch goes, with PR written; `None` for any other form.
    fn branch(&mut self, op: Op, word: u16, pc: u32) -> Option<Next> {
        let regs = &mut self.regs;
        let t = regs.sr & sr::T != 0;
        let after_slot = pc.wrapping_add(4);
        let register = regs.r[decode::n(word)];
        let near = decode::branch8_target(pc, word);
        let far = decode::branch12_target(pc, word);
        Some(match op {
            Op::Bt if t => Next::Jump(near),
            Op::Bf if !t => Next::Jump(near),
            Op::Bts if t => Next::Delayed(near),
            Op::Bfs if !t => Next::Delayed(near),
            Op::Bt | Op::Bf | Op::Bts | Op::Bfs => Next::Follow,
            Op::Bra => Next::Delayed(far),
            Op::Braf => Next::Delayed(after_slot.wrapping_add(register)),
            Op::Jmp => Next::Delayed(register),
            Op::Bsr => {
                regs.pr = after_slot;
                Next::Delayed(far)
            }
            Op::Bsrf => {
                regs.pr = after_slot;
                Next::Delayed(after_slot.wrapping_add(register))
            }
            Op::Jsr => {
                regs.pr = after_slot;
                Next::Delayed(register)
            }
            Op::Rts => Next::Delayed(regs.pr),
            Op::Rte => Next::Return,
            _ => return None,
        })
    }
}

impl Default for Cpu {
    fn default() -> Self {
        Self::power_on()
    }
}
