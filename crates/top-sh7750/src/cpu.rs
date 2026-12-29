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
//! between steps.
//!
//! [`Cpu::part`] runs the same step in parts, each with at most one bus access
//! (ADR-0060 §4). The machine uses it where something else needs the bus
//! inside a step, or where a state is cut there.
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
//! 9. **Parts.** A step changes no state that a later access could fail to
//!    reach, so a pending step is saved as the results of its finished
//!    accesses. The next part runs the step again from its start, takes
//!    those results from the save, and makes one new access. Memory
//!    instructions update registers only after their last access succeeds
//!    ([`execute_memory`]). Before then only the issue clocks, PR of a call
//!    and SR (including its bank selection) of RTE can have changed. A
//!    suspension rolls those back before exposing the core. Exception entry
//!    waits until a real fault is known. LDTLB ends its step without a bus
//!    access after the fetch.
//! 10. **Clocks.** A step costs the sum of the issue rates of its instructions
//!     ([`crate::timing`]), and one clock more for a conditional branch without
//!     a slot that is taken to another place than PC + 4. No stall, pairing,
//!     cache miss or wait state is counted. Entering an exception or interrupt
//!     costs what TRAPA costs, 7 (choice, U-5204).
//! 11. **TAS.B** makes its two accesses without letting go of the bus
//!     (**Official · \[4]; high**): [`Cpu::holds_bus`].
//!
//! # Known unknowns
//!
//! - U-5200.
//! - PTEH.VPN, which address errors and TLB faults also write, belongs to
//!   the MMU: [`crate::chip`] writes it.
//! - U-5204 — the real time of a step, and that of FSCA and FSRRA, which count
//!   one clock here.
//!
//! # References
//!
//! See the crate root header: \[1], \[2] exception chapter, \[4], \[5].
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
use top_state::pod_struct;

use crate::bus::{Bus, CacheOp, Fault};
use crate::decode::{self, Op, flag};
use crate::exception::{self, Exception, Outcome};
use crate::fpu::{FpuTrap, execute_fpu};
use crate::isa::execute_register;
use crate::mem::execute_memory;
use crate::regs::{Registers, fpscr, sr};
use crate::timing;

/// First address user mode cannot fetch from.
const PRIVILEGED_START: u32 = 0x8000_0000;

/// The longest step has four accesses: the fetch of a delayed branch, the fetch
/// of its slot, and the two operands of MAC or the read and write of TAS.B.
/// The last one ends the step and is never pending.
const MAX_PENDING: usize = 3;

/// Clocks of an exception or interrupt entry (quirk 10).
const ENTRY_CLOCKS: u32 = 7;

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
    /// How many results in `results` belong to the pending step. Zero between
    /// steps.
    finished: u32,
    /// Results of the finished accesses of the pending step, oldest first
    /// (quirk 9). A write counts with the value 0.
    results: [u32; MAX_PENDING],
    clocks: u32,
}
pod_struct!(Cpu {
    1 => regs: Registers,
    2 => tea: u32,
    3 => tra: u32,
    4 => expevt: u32,
    5 => intevt: u32,
    6 => asleep: u32,
    7 => finished: u32 => 0..4,
    8 => results: [u32; MAX_PENDING],
    9 => clocks: u32 => 0..0x1_0000,
});

/// How an instruction ended before it completed.
#[derive(Clone, Copy)]
#[cfg_attr(test, derive(Debug, Eq, PartialEq))]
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

/// A stop before exception entry. A slot saves the address of its branch.
#[derive(Clone, Copy)]
enum StepError {
    Instruction(Stop),
    Slot(Stop),
}

/// How an instruction that completed goes on.
#[cfg_attr(test, derive(Debug, Eq, PartialEq))]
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
            finished: 0,
            results: [0; MAX_PENDING],
            clocks: 0,
        }
    }

    /// Core clocks of the last finished step, or of the interrupt entry after it
    /// (quirk 10). Zero while the core sleeps.
    #[must_use]
    pub const fn clocks(&self) -> u32 {
        self.clocks
    }

    /// Sets the core clock count of the last finished step (used by the
    /// crate-internal Play block executor to keep `Cpu::clocks` bit-identical
    /// to Exact).
    pub(crate) const fn set_clocks(&mut self, clocks: u32) {
        self.clocks = clocks;
    }

    /// Raises an exception from the crate-internal Play block executor using
    /// the exact same exception-entry path as [`Cpu::step`].
    pub(crate) fn raise_exception_from_play(
        &mut self,
        exception: Exception,
        address: Option<u32>,
        in_slot: bool,
        clocks_so_far: u32,
    ) -> Event {
        self.clocks = clocks_so_far;
        let stop = Stop::Raise(exception, address);
        let stopped = if in_slot {
            StepError::Slot(stop)
        } else {
            StepError::Instruction(stop)
        };
        self.stop(stopped)
    }

    /// Takes a reset: power-on, manual, H-UDI or a TLB multiple hit. The
    /// registers the documents call undefined keep their values.
    pub fn reset(&mut self, kind: Exception) {
        debug_assert!(kind.is_reset());
        self.regs.manual_reset();
        self.expevt = kind.code();
        self.asleep = 0;
        self.end_step();
    }

    /// True between SLEEP and the event that ends it.
    #[must_use]
    pub const fn asleep(&self) -> bool {
        self.asleep != 0
    }

    /// Offers a maskable request with its INTEVT `code` and `level` (1–15).
    /// Returns true when it was accepted, which never happens inside a step.
    pub fn interrupt(&mut self, code: u32, level: u32) -> bool {
        let sr = if self.asleep() {
            self.regs.sr & !sr::BL
        } else {
            self.regs.sr
        };
        !self.mid_step() && exception::accepts(sr, level) && self.enter_interrupt(code)
    }

    /// Offers the non-maskable interrupt. SR.BL holds it, unless the core
    /// sleeps or `through_block` (`ICR.NMIB`) is set. Returns true when it was
    /// accepted, which never happens inside a step.
    pub fn nmi(&mut self, through_block: bool) -> bool {
        !self.mid_step()
            && (through_block || self.asleep() || self.regs.sr & sr::BL == 0)
            && self.enter_interrupt(exception::Interrupt::Nmi.code())
    }

    fn enter_interrupt(&mut self, code: u32) -> bool {
        let next = self.regs.pc;
        exception::accept_interrupt(&mut self.regs, next);
        self.intevt = code;
        self.asleep = 0;
        self.clocks = ENTRY_CLOCKS;
        true
    }

    /// True when [`Cpu::part`] has started a step and not finished it. The
    /// public registers then hold the values from before the step.
    #[must_use]
    pub const fn mid_step(&self) -> bool {
        self.finished != 0
    }

    /// True between the read and the write of TAS.B: no other master may use
    /// the bus before the next part (quirk 11).
    #[must_use]
    pub fn holds_bus(&self) -> bool {
        let results = self.pending();
        let delayed = |word: u32| {
            decode::lookup(word as u16).is_some_and(|entry| entry.flags & flag::DELAYED != 0)
        };
        // The fetched word, then what the read returned.
        let (word, reads) = match results {
            [branch, slot, reads @ ..] if delayed(*branch) => (*slot, reads),
            [word, reads @ ..] => (*word, reads),
            [] => return false,
        };
        reads.len() == 1 && decode::decode(word as u16) == Op::TasB
    }

    /// Takes a user break before the instruction at PC, or after the step that
    /// ended there, and continues at `vector` when there is one. The caller
    /// has checked SR.BL. A pending step is given up; it changed nothing.
    pub(crate) fn user_break(&mut self, kind: Exception, vector: Option<u32>) -> Event {
        let next = self.regs.pc;
        self.end_step();
        if !kind.completion() {
            // No instruction ran.
            self.clocks = 0;
        }
        self.clocks += ENTRY_CLOCKS;
        match exception::enter(&mut self.regs, kind, next, None) {
            Outcome::Entered { code } => {
                self.expevt = code;
                self.regs.pc = vector.unwrap_or(self.regs.pc);
                Event::Exception(kind)
            }
            Outcome::BlockedReset { .. } => Event::Blocked(kind),
        }
    }

    /// The results of the finished accesses of the pending step.
    pub(crate) fn pending(&self) -> &[u32] {
        &self.results[..MAX_PENDING.min(self.finished as usize)]
    }

    const fn end_step(&mut self) {
        self.finished = 0;
        self.results = [0; MAX_PENDING];
    }

    /// Runs the step up to and including its next bus access, and to its end
    /// when no access follows (quirk 9). Returns `None` when the step goes on
    /// with another part.
    pub fn part<B: Bus + ?Sized>(&mut self, bus: &mut B) -> Option<Event> {
        let results = self.results;
        let index = self.pending().len();
        let mut replay = Replay {
            bus,
            finished: &results[..index],
            access: None,
            suspended: false,
        };
        let (clocks, pr, sr) = (self.clocks, self.regs.pr, self.regs.sr);
        let event = self.attempt(&mut replay);
        if replay.suspended {
            self.clocks = clocks;
            self.regs.pr = pr;
            if self.regs.sr != sr {
                self.regs.set_sr(sr);
                // Preserve even reserved bits supplied by a saved state.
                self.regs.sr = sr;
            }
            self.results[index] = replay.access.unwrap_or(0);
            self.finished += 1;
            return None;
        }
        self.end_step();
        Some(event.unwrap_or_else(|stop| self.stop(stop)))
    }

    /// Runs one instruction, or a delayed branch and its slot. Finishes the
    /// step when a part of it has already run.
    pub fn step<B: Bus + ?Sized>(&mut self, bus: &mut B) -> Event {
        while self.mid_step() {
            if let Some(event) = self.part(bus) {
                return event;
            }
        }
        self.attempt(bus).unwrap_or_else(|stop| self.stop(stop))
    }

    fn attempt<B: Bus + ?Sized>(&mut self, bus: &mut B) -> Result<Event, StepError> {
        self.clocks = 0;
        if self.asleep() {
            return Ok(Event::Asleep);
        }
        let pc = self.regs.pc;
        let next = self
            .fetch(bus, pc)
            .and_then(|word| self.execute(bus, word, pc, false))
            .map_err(StepError::Instruction)?;
        match next {
            Next::Follow => {
                self.regs.pc = pc.wrapping_add(2);
                Ok(Event::Executed)
            }
            Next::Jump(target) => {
                self.clocks += u32::from(target != pc.wrapping_add(4));
                self.regs.pc = target;
                Ok(Event::Executed)
            }
            Next::Sleep => {
                self.regs.pc = pc.wrapping_add(2);
                self.asleep = 1;
                Ok(Event::Slept)
            }
            Next::Delayed(target) => self.slot(bus, pc, Some(target)).map_err(StepError::Slot),
            Next::Return => self.slot(bus, pc, None).map_err(StepError::Slot),
        }
    }

    /// Runs the slot of the delayed branch at `branch`, then jumps to
    /// `target`, or to where RTE returns when there is none.
    fn slot<B: Bus + ?Sized>(
        &mut self,
        bus: &mut B,
        branch: u32,
        target: Option<u32>,
    ) -> Result<Event, Stop> {
        let pc = branch.wrapping_add(2);
        let word = self.fetch(bus, pc)?;
        let target = target.unwrap_or_else(|| {
            let target = exception::rte(&mut self.regs);
            bus.set_privileged(self.regs.privileged());
            target
        });
        let next = self.execute(bus, word, pc, true)?;
        self.regs.pc = target;
        // SLEEP is the one legal slot instruction that does more
        // than continue. Branches are illegal there.
        if matches!(next, Next::Sleep) {
            self.asleep = 1;
            Ok(Event::Slept)
        } else {
            Ok(Event::ExecutedPair)
        }
    }

    /// PC still points at the start of the step, even for a stop in the slot.
    fn stop(&mut self, stopped: StepError) -> Event {
        let start = self.regs.pc;
        let (stop, pc, branch) = match stopped {
            StepError::Instruction(stop) => (stop, start, None),
            StepError::Slot(stop) => (stop, start.wrapping_add(2), Some(start)),
        };
        let (exception, address) = match stop {
            Stop::Raise(exception, address) => (exception, address),
            Stop::Unimplemented(op) => return Event::Unimplemented(op),
        };
        if exception != Exception::Trapa {
            self.clocks += ENTRY_CLOCKS;
        }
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
        let double = self.regs.fpscr & fpscr::PR != 0;
        self.clocks += timing::of(entry.op, double).map_or(1, |timing| timing.issue.into());
        // The decoder marks every data access and every branch. Route them
        // directly, including when a part replays an earlier fetch.
        if has(flag::MEMORY) {
            return if execute_memory(&mut self.regs, bus, entry.op, word, pc)? {
                Ok(Next::Follow)
            } else {
                Err(Stop::Unimplemented(entry.op))
            };
        }
        if has(flag::DELAYED | flag::CONDITIONAL) {
            return self
                .branch(entry.op, word, pc)
                .ok_or(Stop::Unimplemented(entry.op));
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

/// The bus of one part: it answers from the finished accesses, makes one new
/// access, and refuses the one after that.
struct Replay<'a, B: Bus + ?Sized> {
    bus: &'a mut B,
    finished: &'a [u32],
    /// Result of the new access.
    access: Option<u32>,
    /// The step asked for one access more. Its outcome is thrown away.
    suspended: bool,
}

impl<B: Bus + ?Sized> Replay<'_, B> {
    fn next<T: Copy>(
        &mut self,
        restore: impl FnOnce(u32) -> T,
        save: impl FnOnce(T) -> u32,
        access: impl FnOnce(&mut B) -> Result<T, Fault>,
    ) -> Result<T, Fault> {
        if let [first, rest @ ..] = self.finished {
            self.finished = rest;
            return Ok(restore(*first));
        }
        if self.access.is_some() {
            self.suspended = true;
            // End this attempt. The caller checks suspension before exception entry.
            return Err(Fault {
                exception: Exception::DataAddressErrorRead,
                address: 0,
            });
        }
        let value = access(self.bus)?;
        self.access = Some(save(value));
        Ok(value)
    }

    fn write(&mut self, access: impl FnOnce(&mut B) -> Result<(), Fault>) -> Result<(), Fault> {
        self.next(|_| (), |()| 0, access)
    }
}

impl<B: Bus + ?Sized> Bus for Replay<'_, B> {
    fn fetch(&mut self, address: u32) -> Result<u16, Fault> {
        self.next(|value| value as u16, u32::from, |bus| bus.fetch(address))
    }
    fn read8(&mut self, address: u32) -> Result<u8, Fault> {
        self.next(|value| value as u8, u32::from, |bus| bus.read8(address))
    }
    fn read16(&mut self, address: u32) -> Result<u16, Fault> {
        self.next(|value| value as u16, u32::from, |bus| bus.read16(address))
    }
    fn read32(&mut self, address: u32) -> Result<u32, Fault> {
        self.next(|value| value, |value| value, |bus| bus.read32(address))
    }
    fn write8(&mut self, address: u32, value: u8) -> Result<(), Fault> {
        self.write(|bus| bus.write8(address, value))
    }
    fn write16(&mut self, address: u32, value: u16) -> Result<(), Fault> {
        self.write(|bus| bus.write16(address, value))
    }
    fn write32(&mut self, address: u32, value: u32) -> Result<(), Fault> {
        self.write(|bus| bus.write32(address, value))
    }
    fn prefetch(&mut self, address: u32) -> Result<(), Fault> {
        self.write(|bus| bus.prefetch(address))
    }
    fn cache_block(&mut self, op: CacheOp, address: u32) -> Result<(), Fault> {
        self.write(|bus| bus.cache_block(op, address))
    }
    fn load_tlb(&mut self) {
        self.bus.load_tlb();
    }
    fn set_privileged(&mut self, privileged: bool) {
        self.bus.set_privileged(privileged);
    }
    /// A quadword is one access and the last of its step, so its value never
    /// has to be restored.
    fn read64(&mut self, address: u32) -> Result<u64, Fault> {
        self.next(u64::from, |_| 0, |bus| bus.read64(address))
    }
    fn write64(&mut self, address: u32, value: u64) -> Result<(), Fault> {
        self.write(|bus| bus.write64(address, value))
    }
}

impl Default for Cpu {
    fn default() -> Self {
        Self::power_on()
    }
}

#[cfg(test)]
mod dispatch_tests;
