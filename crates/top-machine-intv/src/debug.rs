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

use top_bus::{CycleKind, Observer, ProbeEvent, Size, av::Retain};
use top_core::{
    Exec, Execution, Inspect, Rewind, RuleMatch, RunFault,
    run::{Pass, StopPlan},
};
use top_cp1610::{Activity, Flow, Phase};
use top_intv::profile::NTSC_TICKS_PER_CYCLE;
use top_time::Time;

use crate::{
    Intellivision, Machine,
    output::{Batches, BoardSink},
    run::valid_cut,
};

/// The only master of the board.
pub const CPU: u8 = 0;

/// Event address of a change of the call depth, past the last bus address.
pub const FLOW: u32 = 0x1_0000;

impl Machine {
    /// Whether the processor is between two instructions. The next cycle may
    /// also start an interrupt entry or a bus release.
    #[must_use]
    pub const fn between_instructions(&self) -> bool {
        self.cpu().at_boundary()
    }

    /// Tells the observer what is about to start. Returns whether it asked
    /// for a stop before that.
    fn probe_boundary<X: Exec>(&self, run: &mut Execution<'_, X>) -> bool {
        if !X::OBSERVED || !self.between_instructions() {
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
            let mut batches = Batches::new(self.sink);
            machine.advance(run, &mut batches);
            batches.finish();
        }
        Ok(())
    }

    fn equality_target(&self, _: &Machine, cut: Time) -> Option<Time> {
        let next = Time::md(cut.edge + NTSC_TICKS_PER_CYCLE);
        valid_cut(next).then_some(next)
    }
}
