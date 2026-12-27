// SPDX-License-Identifier: MPL-2.0
//! Debugger events and stops.
//!
//! # Events
//!
//! The CP1610 is master [`CPU`]. Every address is a word address of its bus
//! and every value a word. Every event is dated at the start of the machine
//! cycle that makes it:
//!
//! - `InsnEnd` at an instruction boundary: what came before has finished. A
//!   boundary where the STIC takes the bus makes none, so that the event comes
//!   when the processor has the bus back and a step never ends twice at one
//!   instruction. A halted processor is at a boundary in every cycle.
//! - `Insn` right after it, unless the cycle starts an interrupt entry or the
//!   processor is halted. The instruction has not run yet, and a stop leaves
//!   it so.
//! - `After` for each word an instruction reads or writes as data, and for the
//!   return address an interrupt entry stores, which names no instruction. A
//!   stop comes at the end of the cycle, because a cut is a whole number of
//!   machine cycles. There is no event before an access.
//! - `After` with the address [`FLOW`] when a call, a return or an interrupt
//!   entry finishes. The value is 1 for a deeper call level and 0 for a return.
//!   This is not an access; it is there because a call moves no word on the
//!   bus.
//!
//! An event is what the processor did on the bus, not its effect: a write that
//! no device takes is an access like any other, and a read has the word on the
//! bus, whoever drove it. These make no event: the words of an instruction,
//! its immediate operands with them, and the background words that the STIC
//! reads.

use alloc::vec::Vec;
use core::fmt;

use top_bus::{CycleKind, Observer, ProbeEvent, Size, av::Retain};
use top_core::{
    Exec, Execution, Inspect, Rewind, RuleMatch, RunFault,
    run::{Pass, StopPlan},
};
use top_cp1610::{Activity, Flow, Mode, Op, Phase, decode, disassemble};
use top_time::Time;

use crate::{
    Intellivision, Machine,
    output::{Batches, BoardSink},
    run::{domain, valid_cut},
};

/// The only master of the board.
pub const CPU: u8 = 0;

/// Event address of a change of the call depth, past the last bus address.
pub const FLOW: u32 = 0x1_0000;

/// Words read before an address to find where the instructions start.
const LOOK_BACK: u16 = 16;

/// An instruction in memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Instruction {
    address: u16,
    words: [u16; 3],
    /// Behind `SDBD`.
    double: bool,
}

/// Whether the word reads an operand from the words behind it, two of them
/// after `SDBD`.
fn takes_double(word: u16) -> bool {
    let mode = Mode::Indirect(7);
    matches!(decode(word), Op::Memory { mode: found, .. } if found == mode)
}

impl Instruction {
    /// The instruction in `words`, which has to be complete. An immediate
    /// operand of two words is one behind `SDBD`.
    #[must_use]
    pub fn from_words(address: u16, words: &[u16]) -> Option<Self> {
        let mut own = [0; 3];
        for (own, word) in own.iter_mut().zip(words) {
            *own = *word;
        }
        let instruction = Self {
            address,
            words: own,
            double: words.len() > 2 && takes_double(own[0]),
        };
        (instruction.len() <= words.len()).then_some(instruction)
    }

    #[must_use]
    pub const fn address(&self) -> u16 {
        self.address
    }

    /// The words it occupies.
    #[must_use]
    pub fn words(&self) -> &[u16] {
        &self.words[..self.len()]
    }

    fn len(&self) -> usize {
        let extra = self.double && takes_double(self.words[0]);
        usize::from(decode(self.words[0]).length()) + usize::from(extra)
    }

    /// `JSR` with any of its registers.
    #[must_use]
    pub fn is_call(&self) -> bool {
        decode(self.words[0]) == Op::Jump && (self.words[1] >> 8) & 3 != 3
    }
}

impl fmt::Display for Instruction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        disassemble(f, self.address, self.words, self.double).map(|_| ())
    }
}

impl Machine {
    /// Whether the next cycle starts an instruction.
    #[must_use]
    pub fn starts_instruction(&self) -> bool {
        self.between_instructions()
            && self.cpu().upcoming(self.board().lines()) == Activity::Instruction
    }

    fn decoded(&self, address: u16, double: bool) -> Instruction {
        Instruction {
            address,
            words: [0, 1, 2].map(|word| self.board().peek(address.wrapping_add(word))),
            double,
        }
    }

    /// The instruction at `address`. Whether it is behind `SDBD` comes from
    /// the processor when it is about to run there. Elsewhere it is a guess
    /// from the [`LOOK_BACK`] words before.
    #[must_use]
    pub fn instruction_at(&self, address: u16) -> Instruction {
        let registers = self.cpu().registers();
        let double = if self.between_instructions() && registers.r[top_cp1610::PC] == address {
            registers.double_byte
        } else {
            self.looks_double(address)
        };
        self.decoded(address, double)
    }

    /// Whether the word before `address` reads as `SDBD` and not as the operand
    /// of an instruction. The words can only tell when they are read from the
    /// front, and a reading that starts inside an instruction finds the right
    /// starts after a few of them.
    fn looks_double(&self, address: u16) -> bool {
        if decode(self.board().peek(address.wrapping_sub(1))) != Op::Sdbd {
            return false;
        }
        let mut left = LOOK_BACK;
        let mut instruction = self.decoded(address.wrapping_sub(LOOK_BACK), false);
        loop {
            let length = u16::try_from(instruction.len()).unwrap_or(1);
            if length >= left {
                return length == left && decode(instruction.words[0]) == Op::Sdbd;
            }
            left -= length;
            instruction = self.instruction_after(&instruction);
        }
    }

    /// The instruction behind another in memory.
    #[must_use]
    pub fn instruction_after(&self, instruction: &Instruction) -> Instruction {
        let length = u16::try_from(instruction.len()).unwrap_or(1);
        let double = decode(instruction.words[0]) == Op::Sdbd;
        self.decoded(instruction.address.wrapping_add(length), double)
    }

    /// Whether the processor is between two instructions. The next cycle may
    /// also start an interrupt entry or a bus release.
    #[must_use]
    pub const fn between_instructions(&self) -> bool {
        self.cpu().at_boundary()
    }

    /// Tells the observer what is about to start. Returns whether it asked
    /// for a stop before that.
    fn probe_boundary<X: Exec>(&self, run: &mut Execution<'_, X>) -> bool {
        if !X::OBSERVED {
            return false;
        }
        if !self.between_instructions() {
            return false;
        }
        let upcoming = self.cpu().upcoming(self.board().lines());
        if upcoming == Activity::Released {
            return false;
        }
        let at = self.now();
        run.probe(&ProbeEvent::InsnEnd { master: CPU, at });
        if upcoming == Activity::Instruction {
            run.probe(&ProbeEvent::Insn {
                master: CPU,
                pc: self.cpu().registers().r[top_cp1610::PC].into(),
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

    /// Runs one machine cycle and reports what it did.
    fn probed_cycle<X: Exec>(&mut self, run: &mut Execution<'_, X>, output: &mut impl BoardSink) {
        if !X::OBSERVED {
            self.cycle_with(output);
            return;
        }
        let at = self.now();
        let origin = self.cpu().data_origin();
        let flow = self.cpu().flow();
        let finished = self.cycle_with(output).is_some();
        let latch = self.board().latch();
        let kind = match latch.phase {
            Phase::Dws => Some(CycleKind::Write),
            Phase::Dtb if origin.is_some() => Some(CycleKind::Read),
            _ => None,
        };
        let access = kind.map(|kind| (latch.address.into(), latch.data.into(), kind));
        let flow = flow.filter(|_| finished).map(|flow| {
            let deeper = u32::from(flow == Flow::Call);
            (FLOW, deeper, CycleKind::Write)
        });
        let last = self.now() - 1;
        for (addr, data, kind) in access.into_iter().chain(flow) {
            let event = ProbeEvent::After {
                master: CPU,
                addr,
                size: Size::Word,
                pc: origin.map(u32::from),
                data,
                kind,
                at,
            };
            run.probe_committed(&event, Some(last));
        }
    }

    /// Runs whole machine cycles to the exclusive target of the pass, or to a
    /// stop.
    pub(crate) fn advance<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        output: &mut impl BoardSink,
    ) {
        while self.now() < run.target() {
            if self.probe_boundary(run) {
                break;
            }
            run.count(|counters| {
                counters.masters[usize::from(CPU)].steps += 1;
                counters.masters[usize::from(CPU)].cycles += 1;
            });
            self.probed_cycle(run, output);
        }
    }
}

/// The board's part of the kernel's stoppable driver.
pub(crate) struct Stops<'a, S> {
    pub(crate) sink: &'a mut S,
}

impl<O, R, S> StopPlan<Intellivision, O, R> for Stops<'_, S>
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
        if run.pass() == Pass::Ties {
            machine.advance(run, &mut ());
        } else {
            let video = machine.board().profile().video;
            let mut batches = Batches::new(self.sink, video);
            machine.advance(run, &mut batches);
            batches.finish();
        }
        Ok(())
    }

    fn equality_target(&self, machine: &Machine, cut: Time) -> Option<Time> {
        let video = machine.board().profile().video;
        let next = Time {
            domain: domain(video),
            edge: cut.edge + video.ticks_per_cycle(),
        };
        valid_cut(video, next).then_some(next)
    }
}
