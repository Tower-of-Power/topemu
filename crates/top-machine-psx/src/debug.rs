// SPDX-License-Identifier: MPL-2.0
//! Debugger events, stops, and inspection without side effects.
//!
//! # Events
//!
//! The processor is master [`CPU`]. Every event is dated at the tick at which
//! its instruction starts. Addresses are those the program uses; the same
//! memory shows in several segments, and [`storage_address`] brings them
//! together.
//!
//! - `InsnEnd` before each step of the processor: what came before has
//!   finished, with the transfer that stopped the processor after it.
//! - `Insn` right after it. The instruction has not run yet, and a stop leaves
//!   it so. A step that enters the interrupt handler has neither this event nor
//!   the next one, also when a geometry command runs before the entry
//!   (`top-r3000`, note 7); the command runs again after the return.
//! - `After` with the address [`EXECUTED`] for an instruction that has run. The
//!   value is the instruction word, which can come from the instruction cache
//!   and differ from the memory behind it.
//! - `After` for each load and store that something answers. `SWL` and `SWR`
//!   write some bytes of a word and make one event for each.
//! - `After` with the address [`FLOW`] when the call level changes. The value
//!   is 1 for a deeper level and 0 for a return. A taken branch that links goes
//!   deeper, as an exception does. `jr ra` returns after its delay slot, and
//!   `RFE` returns from an exception. Other code that returns through a
//!   register looks like a jump.
//! - For an observer requesting registers at this PC, six consecutive
//!   synthetic `After` events at [`ENTRY_REGISTERS`] carry the four argument
//!   registers, return address and function selector as they stood on entry.
//!   They follow all ordinary events, so enabling them cannot change the
//!   occurrence of a watchpoint. Interrupts and failed fetches have no sample.
//!
//! These make no event: instruction fetches, accesses while the data cache is
//! isolated, those to the cache control word, those that end in a bus error,
//! and the words of a DMA transfer.
//!
//! CD observations have their own callback, outside the CPU probe stream.
//! They carry the actual controller edge, even during a DMA stop. They follow
//! the whole part retained by the machine (crate note 12), and the observer
//! rewinds them with that part on discovery and tie passes.
//!
//! Console requests use the same entry sample and fetch checks as kernel
//! calls. The optional sink receives a bounded copy of the pre-step bytes
//! after all ordinary events. See [`tty`] for the ABI and limits.
//!
//! # Stops
//!
//! A cut can fall inside a step, and the state then holds the end of the step
//! (crate note 12). A stop at an access therefore cuts one tick after the start
//! of its instruction, and the machine stands behind the instruction. An
//! instruction can cross the end of a run without losing its events.

use alloc::vec::Vec;

use top_bus::{CycleKind, Observer, ProbeEvent, Size, av::Retain};
use top_core::{Exec, Execution, Inspect, Rewind, RuleMatch, RunFault, run::StopPlan};
use top_psx::{Access as Reach, Region, decode as region, translate};
use top_r3000::{Bus, BusFault, Op, Step, Width, Word, decode};
use top_state::{MemBlock, StateError};
use top_time::Time;

use crate::{
    Board, Machine, Psx,
    machine::Halt,
    run::{execute, is_live},
};

mod executable;
pub mod tty;
pub use tty::TtyWrite;

/// Optional device and firmware observations outside the CPU probe stream.
pub struct Sinks<O> {
    pub cd: Option<fn(&mut O, &CdEvent)>,
    /// Requires a register subscription at the firmware vectors.
    pub tty: Option<fn(&mut O, TtyWrite)>,
}

pub use top_disc::mode2;
pub use top_r3000::{Disassembly, Load, REGISTER_NAMES, Word as InstructionWord};

/// A transfer between the host interface and the CD sub-CPU.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CdEvent {
    /// Command and parameters taken by the controller.
    Command(Time, top_psx_cdc::Request),
    /// A newly delivered response, even if the CPU interrupt is masked.
    Interrupt(Time, top_psx_cdc::Snapshot),
}

/// The only master of the board.
pub const CPU: u8 = 0;

/// Event address of a change of the call level. No access has it: nothing
/// answers there.
pub const FLOW: u32 = 0xffff_fff0;
/// Event address of an instruction that has run.
pub const EXECUTED: u32 = 0xffff_fff4;

/// Unmapped event addresses for `a0..a3`, `ra`, then `t1` (in that order).
pub const ENTRY_REGISTERS: [u32; 6] = [
    0xffff_ffd0,
    0xffff_ffd4,
    0xffff_ffd8,
    0xffff_ffdc,
    0xffff_ffe0,
    0xffff_ffe4,
];

/// `ra`, which has the return address.
const RETURN_ADDRESS: u8 = 31;

/// A memory of the console.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Space {
    /// Main RAM, 2 MiB.
    Ram,
    /// The 1 KiB inside the processor package.
    Scratchpad,
    /// The firmware ROM, 512 KiB.
    Firmware,
    /// Memory of the graphics chip, 1 MiB, low byte first.
    Video,
    /// Memory of the sound chip, 512 KiB, low byte first.
    Sound,
}

/// A register that a debugger can change.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Register {
    /// A general register. Register 0 is refused.
    General(u8),
    Hi,
    Lo,
    /// The next instruction. A pending branch is dropped.
    Pc,
    /// Coprocessor 0, register 12.
    Status,
    /// Coprocessor 0, register 13. Only the two software requests change.
    Cause,
}

/// The memory behind an address of the processor, and the offset in it. The
/// size that the program gave the RAM window plays no part.
#[must_use]
pub const fn storage(address: u32) -> Option<(Space, u32)> {
    let Reach::Bus { physical, .. } = translate(address) else {
        return None;
    };
    match region(physical) {
        Region::Ram(offset) => Some((Space::Ram, offset)),
        Region::Scratchpad(offset) => Some((Space::Scratchpad, offset)),
        Region::Firmware(offset) => Some((Space::Firmware, offset)),
        _ => None,
    }
}

/// One address for everything that reaches the same byte: the physical one,
/// with the mirrors of the RAM brought together. `None` where nothing is.
#[must_use]
pub const fn storage_address(address: u32) -> Option<u32> {
    let Reach::Bus { physical, .. } = translate(address) else {
        return None;
    };
    Some(match region(physical) {
        Region::Ram(offset) => offset,
        _ => physical,
    })
}

/// Whether the instruction can change the call level so that "over" has to
/// wait for a return. Any other instruction can still raise an exception;
/// "over" then stops in the handler.
#[must_use]
pub const fn is_call(word: u32) -> bool {
    links(word) || matches!(decode(Word(word)), Op::Syscall | Op::Break)
}

/// Whether the branch stores a return address.
const fn links(word: u32) -> bool {
    matches!(
        decode(Word(word)),
        Op::Jal | Op::Jalr | Op::Bltzal | Op::Bgezal
    )
}

const fn returns(word: u32) -> bool {
    matches!(decode(Word(word)), Op::Jr) && Word(word).rs() == RETURN_ADDRESS
}

/// The change of the call level over a step. `branch` is the taken branch
/// whose delay slot the step was in, `taken` tells that the step was a taken
/// branch itself.
fn level_change(step: &Step, branch: Option<u32>, taken: bool) -> i32 {
    if step.exception.is_some() {
        // The return address of the exception is the branch: it runs again and
        // links again, or the handler skips it and the call never happens.
        return 1 - i32::from(branch.is_some_and(links));
    }
    let own = match decode(Word(step.word)) {
        Op::Rfe => -1,
        _ => i32::from(taken && links(step.word)),
    };
    // `RFE` in the delay slot of `jr ra` is one return.
    (own - i32::from(branch.is_some_and(returns))).max(-1)
}

/// A load or store of the present instruction.
#[derive(Clone, Copy)]
struct Moved {
    address: u32,
    width: Width,
    value: u32,
    write: bool,
    /// The bytes of the word that a partial store writes.
    mask: u32,
}

impl Moved {
    /// The accesses to report, up to four single bytes.
    fn parts(self) -> impl Iterator<Item = (u32, Size, u32)> {
        let whole = self.mask == u32::MAX;
        let size = match self.width {
            Width::Byte => Size::Byte,
            Width::Half => Size::Word,
            Width::Word => Size::Long,
        };
        let word = whole.then_some((self.address, size, self.value & self.width.mask()));
        let bytes = (0..4)
            .filter(move |byte| !whole && self.mask >> (byte * 8) & 1 != 0)
            .map(move |byte| {
                (
                    self.address + byte,
                    Size::Byte,
                    self.value >> (byte * 8) & 0xff,
                )
            });
        word.into_iter().chain(bytes)
    }
}

/// Passes the accesses on and keeps the data one. An instruction has at most
/// one.
struct Watched<'a> {
    board: &'a mut Board,
    moved: Option<Moved>,
}

impl Bus for Watched<'_> {
    fn fetch(&mut self, address: u32) -> Result<u32, BusFault> {
        // By name: `Board::fetch` without the trait reads the disc.
        Bus::fetch(self.board, address)
    }

    fn load(&mut self, address: u32, width: Width) -> Result<u32, BusFault> {
        let value = self.board.load(address, width)?;
        self.moved = Some(Moved {
            address,
            width,
            value,
            write: false,
            mask: u32::MAX,
        });
        Ok(value)
    }

    fn store(&mut self, address: u32, width: Width, value: u32) -> Result<(), BusFault> {
        self.board.store(address, width, value)?;
        self.moved = Some(Moved {
            address,
            width,
            value,
            write: true,
            mask: u32::MAX,
        });
        Ok(())
    }

    fn store_partial(&mut self, address: u32, value: u32, mask: u32) -> Result<(), BusFault> {
        self.board.store_partial(address, value, mask)?;
        self.moved = Some(Moved {
            address,
            width: Width::Word,
            value,
            write: true,
            mask,
        });
        Ok(())
    }
}

impl Board {
    /// Read-only sound registers and decoder state.
    #[must_use]
    pub const fn spu(&self) -> &top_psx_spu::Spu {
        &self.spu
    }

    /// Data sector in the drive pipeline (0 newest, 1 previous).
    #[must_use]
    pub fn cd_sector(&self, age: usize) -> Option<&[u8; mode2::SECTOR_BYTES]> {
        self.drive.state().1.buffered_data(&self.sectors, age)
    }

    /// Pending response at this edge, including one caused by opening the lid.
    #[must_use]
    pub fn cd_response(&self) -> Option<CdEvent> {
        self.cdc
            .pending()
            .then(|| CdEvent::Interrupt(Time::psx(self.edge()), self.cdc.snapshot()))
    }

    /// The contents of a memory.
    #[must_use]
    pub fn memory(&self, space: Space) -> &[u8] {
        match space {
            Space::Ram => self.ram(),
            Space::Scratchpad => self.scratchpad(),
            Space::Firmware => self.firmware(),
            Space::Video => self.video_memory.block().bytes(),
            Space::Sound => self.sound_memory.block().bytes(),
        }
    }

    fn block_mut(&mut self, space: Space) -> Option<&mut MemBlock> {
        match space {
            Space::Ram => Some(&mut self.ram),
            Space::Scratchpad => Some(&mut self.scratchpad),
            Space::Firmware => None,
            Space::Video => Some(self.video_memory.block_mut()),
            Space::Sound => Some(self.sound_memory.block_mut()),
        }
    }

    /// The byte at an address of the processor. `None` where a read would
    /// reach a device or nothing.
    #[must_use]
    pub fn peek(&self, address: u32) -> Option<u8> {
        let (space, offset) = storage(address)?;
        self.memory(space).get(offset as usize).copied()
    }
}

impl Machine {
    /// The instruction word that the processor would fetch from an address:
    /// from its cache, if it is there, or else from memory.
    #[must_use]
    pub fn instruction_word(&self, address: u32) -> Option<u32> {
        if address & 3 != 0 {
            return None;
        }
        self.cpu.cached_word(address).or_else(|| {
            let (space, offset) = storage(address)?;
            // No code runs from the scratchpad.
            let at = (space != Space::Scratchpad).then_some(offset as usize)?;
            let bytes = self.board.memory(space).get(at..at + 4)?;
            Some(u32::from_le_bytes(bytes.try_into().ok()?))
        })
    }

    pub(crate) fn write_memory(
        &mut self,
        space: Space,
        offset: usize,
        bytes: &[u8],
    ) -> Result<(), StateError> {
        self.board
            .block_mut(space)
            .is_some_and(|block| block.write(offset, bytes))
            .then_some(())
            .ok_or(StateError::InvalidScalar)
    }

    pub(crate) fn write_registers(&mut self, edits: &[(Register, u32)]) -> Result<(), StateError> {
        let valid = |register| !matches!(register, Register::General(0 | 32..));
        if !edits.iter().all(|&(register, _)| valid(register)) {
            return Err(StateError::InvalidScalar);
        }
        for &(register, value) in edits {
            let (hi, lo) = self.cpu.hi_lo();
            match register {
                Register::General(index) => self.cpu.set_register(index, value),
                Register::Hi => self.cpu.set_hi_lo(value, lo),
                Register::Lo => self.cpu.set_hi_lo(hi, value),
                Register::Pc => self.cpu.set_pc(value),
                Register::Status => self.cpu.set_cop0(12, value),
                Register::Cause => self.cpu.set_cop0(13, value),
            }
        }
        Ok(())
    }

    /// Runs one part of a step like [`Machine::advance`] and reports it. With
    /// nobody to report to, runs as far as [`Machine::advance_to`] can go to
    /// the target. Returns the number of parts, or `None` if the observer asked
    /// for a stop before the first instead.
    pub(crate) fn observed_part<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        sinks: &Sinks<X::Obs>,
    ) -> Result<Option<u32>, Halt> {
        if !X::OBSERVED || self.board.stopped > 0 {
            return self.advance_to(run.target()).map(Some);
        }
        self.ready()?;
        let stop = self.probe_boundary(run);
        if !stop {
            self.probed_instruction(run, sinks);
        }
        self.board.end_part();
        Ok((!stop).then_some(1))
    }

    /// Tells the observer what is about to start.
    fn probe_boundary<X: Exec>(&self, run: &mut Execution<'_, X>) -> bool {
        if !X::OBSERVED {
            return false;
        }
        let at = self.board.edge();
        run.probe(&ProbeEvent::InsnEnd { master: CPU, at });
        if !self.cpu.takes_interrupt(self.board.cpu_line()) {
            run.probe(&ProbeEvent::Insn {
                master: CPU,
                pc: self.cpu.pc(),
                at,
            });
        }
        if run.target() > at {
            return false;
        }
        // The pass that looks for hits at the cut finds these again.
        run.verify_cut(at);
        true
    }

    fn probed_instruction<X: Exec>(&mut self, run: &mut Execution<'_, X>, sinks: &Sinks<X::Obs>) {
        let at = self.board.edge();
        let branch = (self.cpu.delay_slot() == Some(true))
            .then(|| self.instruction_word(self.cpu.pc().wrapping_sub(4)))
            .flatten();
        // The vector itself may overwrite any of these registers. Snapshot
        // before the step, but publish only after the instruction runs.
        let pc = self.cpu.pc();
        let entry = run
            .observe(|obs| obs.wants_pc_registers(CPU, pc))
            .unwrap_or(false)
            .then(|| {
                let r = self.cpu.registers();
                [r[4], r[5], r[6], r[7], r[31], r[9]]
            });
        let tty = entry.and_then(|registers| {
            let record = sinks.tty?;
            TtyWrite::capture(&self.board, pc, registers).map(|write| (record, write))
        });
        self.cpu.set_irq(self.board.cpu_line());
        let mut bus = Watched {
            board: &mut self.board,
            moved: None,
        };
        let step = self.cpu.step(&mut bus, &mut self.geometry);
        let moved = bus.moved;
        self.finish_instruction(step.cycles);
        if !X::OBSERVED {
            return;
        }

        let interrupted = step
            .exception
            .is_some_and(|exception| exception.code == top_r3000::cop0::Excode::Interrupt);
        let mut report = |addr, size, data, kind| {
            run.probe(&ProbeEvent::After {
                master: CPU,
                addr,
                size,
                pc: Some(step.pc),
                data,
                kind,
                at,
            });
        };
        if !interrupted {
            report(EXECUTED, Size::Long, step.word, CycleKind::Fetch);
        }
        if let Some(moved) = moved {
            let kind = if moved.write {
                CycleKind::Write
            } else {
                CycleKind::Read
            };
            for (address, size, value) in moved.parts() {
                report(address, size, value, kind);
            }
        }
        let taken = self.cpu.delay_slot() == Some(true);
        let change = level_change(&step, branch, taken);
        if change != 0 {
            report(FLOW, Size::Long, u32::from(change > 0), CycleKind::Write);
        }
        // A failed fetch leaves step.word zero. A real zero (NOP) cannot
        // itself cause an address exception, unlike a faulting load.
        if let Some(registers) = entry
            && !interrupted
            && !step.exception.is_some_and(|exception| {
                use top_r3000::cop0::Excode;
                exception.code == Excode::BusFetch
                    || (exception.code == Excode::AddressLoad && step.word == 0)
            })
        {
            for (addr, value) in ENTRY_REGISTERS.into_iter().zip(registers) {
                report(addr, Size::Long, value, CycleKind::Fetch);
            }
            if let Some((record, write)) = tty {
                run.observe(|obs| record(obs, write));
            }
        }
    }
}

/// The board's part of the kernel's stoppable driver.
pub(crate) struct Stops<'a, O, S> {
    pub(crate) sink: &'a mut S,
    pub(crate) sinks: &'a Sinks<O>,
}

impl<O, R, S> StopPlan<Psx, O, R> for Stops<'_, O, S>
where
    O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    S: Retain,
{
    type OutputMark = S::Mark;

    fn mark_output(&mut self) -> S::Mark {
        self.sink.mark()
    }

    fn rewind_output(&mut self, mark: &S::Mark) {
        self.sink.resume(*mark);
    }

    fn execute(
        &mut self,
        machine: &mut Machine,
        run: &mut Execution<'_, Inspect<O>>,
        _: Time,
        _: Time,
    ) -> Result<(), (Time, RunFault)> {
        if run.pass() == top_core::run::Pass::Ties {
            // Nothing of this pass stays, not even a disc that cannot be read.
            let _ = execute(machine, run, &mut (), self.sinks);
            return Ok(());
        }
        execute(machine, run, self.sink, self.sinks)
            .map_err(|(cut, fault)| (cut, RunFault::Media(fault)))
    }

    /// The events at the cut are those of the step that starts there, if one
    /// does.
    fn equality_target(&self, machine: &Machine, cut: Time) -> Option<Time> {
        let next = Time::psx(cut.edge.checked_add(1)?);
        (machine.board.edge() == cut.edge && is_live(machine, next)).then_some(next)
    }
}

#[cfg(test)]
#[path = "debug_tests.rs"]
pub(crate) mod tests;
