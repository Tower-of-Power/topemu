// SPDX-License-Identifier: MPL-2.0
//! Traced and stoppable runs of the Pocket, and the CPU views a debugger reads at a cut.

use alloc::vec::Vec;
use top_bus::av::AudioSink;
use top_state::{Slot, StateError};
use top_time::Time;

use super::{
    KEY, Machine, Ngp, TABLE,
    trace::{NgpInspect, TraceExec, TraceObserver, Traced, run_traced},
    with_pcm,
};
use crate::run::{Hit, Pass, PassReport, Receipts, RunMark, flatten, site_order, take_ties};
use crate::{Composition, Execution, Inspect, RuleMatch, RunFault, RunOutcome, System};

pub use top_tlcs900::{Registers, disassemble};

/// Instruction-level observation and stoppable runs of a Pocket machine.
pub trait NgpDebugExt: Sized {
    #[must_use]
    fn ngp_instruction_address(&self) -> u32;

    /// The sound Z80's registers at the cut.
    #[must_use]
    fn ngp_sound_registers(&self) -> top_z80::Registers;

    /// The address of the sound Z80 instruction in flight, else the next one.
    #[must_use]
    fn ngp_sound_instruction_address(&self) -> u16;

    /// One byte of the sound Z80's map without side effects: the shared RAM at `0000h..=0FFFh`
    /// and the mailbox latch at `8000h`. Every other address is a device or open, and answers
    /// `None`.
    #[must_use]
    fn ngp_sound_peek(&self, address: u16) -> Option<u8>;

    /// Observe instruction bytes while running through the usual retained-cut path.
    fn run_ngp_traced<O: TraceObserver>(
        &mut self,
        observer: &mut O,
        target: Time,
        recovery: &mut Slot<Machine>,
    ) -> RunOutcome<O::Reason>;

    /// [`Self::run_ngp_traced`] while publishing the indexed pairs of a retained interval.
    fn run_ngp_traced_with_audio<O: TraceObserver>(
        &mut self,
        observer: &mut O,
        target: Time,
        recovery: &mut Slot<Machine>,
        audio: &mut dyn AudioSink,
    ) -> RunOutcome<O::Reason>;

    /// Run to an exclusive cut or to the earliest armed stop before it.
    ///
    /// The observer sees every instruction start as a [`crate::ProbeEvent::Insn`] stamped one edge
    /// after its first byte is consumed (preceded by its offset-zero
    /// [`super::InstructionByte`]) and every committed
    /// data or stack access as a [`crate::ProbeEvent::After`]. A micro-DMA transfer
    /// carries no instruction address.
    fn run_ngp_stoppable<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        ceiling: &mut Slot<Machine>,
    ) -> RunOutcome<R>
    where
        O: TraceObserver<Reason = Vec<RuleMatch<R>>>;

    /// [`Self::run_ngp_stoppable`] while publishing the indexed pairs of the retained interval.
    ///
    /// A provisional pass is discarded and replayed. Only the pass that stays is published,
    /// and the one-tick tie probe at the cut is not.
    fn run_ngp_stoppable_with_audio<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        ceiling: &mut Slot<Machine>,
        audio: &mut dyn AudioSink,
    ) -> RunOutcome<R>
    where
        O: TraceObserver<Reason = Vec<RuleMatch<R>>>;
}

impl NgpDebugExt for System<Ngp> {
    fn ngp_instruction_address(&self) -> u32 {
        self.machine().cpu.instruction_address()
    }

    fn ngp_sound_registers(&self) -> top_z80::Registers {
        self.machine().sound.state().regs
    }

    fn ngp_sound_instruction_address(&self) -> u16 {
        let sound = &self.machine().sound;
        sound.debug_location(false).unwrap_or(sound.state().regs.pc)
    }

    fn ngp_sound_peek(&self, address: u16) -> Option<u8> {
        let m = self.machine();
        match address {
            0..=0xfff => Some(m.memory.shared.bytes()[usize::from(address)]),
            0x8000 => Some(m.board.mailbox),
            _ => None,
        }
    }

    fn run_ngp_traced<O: TraceObserver>(
        &mut self,
        observer: &mut O,
        target: Time,
        recovery: &mut Slot<Machine>,
    ) -> RunOutcome<O::Reason> {
        run_traced(self, &mut TraceExec(observer), target, recovery)
    }

    fn run_ngp_traced_with_audio<O: TraceObserver>(
        &mut self,
        observer: &mut O,
        target: Time,
        recovery: &mut Slot<Machine>,
        audio: &mut dyn AudioSink,
    ) -> RunOutcome<O::Reason> {
        with_pcm(self, audio, |system| {
            run_traced(system, &mut TraceExec(observer), target, recovery)
        })
    }

    fn run_ngp_stoppable<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        ceiling: &mut Slot<Machine>,
    ) -> RunOutcome<R>
    where
        O: TraceObserver<Reason = Vec<RuleMatch<R>>>,
    {
        stop(self, &mut NgpInspect(exec), target, recovery, ceiling, None)
    }

    fn run_ngp_stoppable_with_audio<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        ceiling: &mut Slot<Machine>,
        audio: &mut dyn AudioSink,
    ) -> RunOutcome<R>
    where
        O: TraceObserver<Reason = Vec<RuleMatch<R>>>,
    {
        stop(
            self,
            &mut NgpInspect(exec),
            target,
            recovery,
            ceiling,
            Some(audio),
        )
    }
}

/// The stoppable run behind [`NgpDebugExt::run_ngp_stoppable`].
///
/// The kernel's standard driver does not fit. It discards the hits at the retained cut and
/// expects the equal-cut probe to find them again, but an instruction here is announced one
/// edge before its stamp, so the probe never sees it. This loop also retains the prefix of
/// a fault through the ordinary traced runner.
#[allow(clippy::too_many_lines)] // Keep the anchor, replay and journal commit in one transaction.
fn stop<O, R>(
    system: &mut System<Ngp>,
    exec: &mut NgpInspect<'_, O>,
    target: Time,
    recovery: &mut Slot<Machine>,
    ceiling: &mut Slot<Machine>,
    audio: Option<&mut dyn AudioSink>,
) -> RunOutcome<R>
where
    O: TraceObserver<Reason = Vec<RuleMatch<R>>>,
{
    let from = system.cut();
    if Ngp::reference_bounds(system.machine(), from, target).is_none() {
        return RunOutcome::InvalidTarget;
    }
    if !exec.0.stopping {
        return RunOutcome::InvalidPolicy;
    }
    if let Err(error) = system
        .state()
        .canonical()
        .and_then(|()| ceiling.check(system.state()))
        .and_then(|()| system.save(recovery))
    {
        return RunOutcome::StateError(error);
    }
    if target == from {
        return RunOutcome::Reached(from);
    }
    exec.0
        .prepare_history(system.history_stamp(), |a, b| a == b);
    let entry = RunMark::take(exec);
    if audio.is_some() {
        arm(system);
    }
    let (result, mut report) = pass(system, exec, Pass::Armed, from, target);
    let mut ties = Vec::new();
    take_ties(&mut report.hits, report.stop_at, &mut ties);
    if result.is_err() {
        // A fault before any stop: let the traced runner retain the faulting prefix, with
        // the same observer stream. The provisional pairs are not that interval.
        discard(system);
        entry.restore(exec);
        if let Err(error) = system.access(&KEY).restore_recovery(recovery) {
            return RunOutcome::StateError(error);
        }
        return retain_fault(system, exec, target, recovery, audio);
    }
    let cut = Time::ngp(report.stop_at);
    if report.through.is_some_and(|edge| edge >= cut.edge) {
        // The armed pass may have run past the stop. Replay the retained prefix
        // and publish only that prefix.
        discard(system);
        entry.restore(exec);
        if let Err(error) = system.access(&KEY).restore_recovery(recovery) {
            return RunOutcome::StateError(error);
        }
        if audio.is_some() {
            arm(system);
        }
        let (replay, mut retained) = pass(system, exec, Pass::Retain, from, cut);
        take_ties(&mut retained.hits, cut.edge, &mut ties);
        if replay.is_err() {
            discard(system);
            return RunOutcome::StateError(StateError::Layout);
        }
    }
    system.access(&KEY).begin_pass().commit(cut);
    // The tie probe runs one tick past the cut and then reloads. Its pairs are not
    // part of the retained interval.
    let capture = system
        .access(&KEY)
        .with_auxiliary(|m| m.audio.output.take());
    if let Err(error) = equal_cut(system, exec, ceiling, cut, &mut ties) {
        entry.restore(exec);
        return match system.access(&KEY).restore_recovery(recovery) {
            Ok(()) => RunOutcome::StateError(error),
            Err(error) => RunOutcome::StateError(error),
        };
    }
    if let (Some(audio), Some(capture)) = (audio, capture) {
        capture.publish(audio);
    }
    exec.0.accept_history(system.history_stamp(), cut != from);
    let mut stops = flatten(ties, |_| None);
    stops.sort_by_key(|s| (s.at.edge, site_order(s.site), s.occurrence, s.rule_id));
    stops.dedup_by_key(|s| (s.at, s.site, s.occurrence, s.rule_id));
    if stops.is_empty() {
        RunOutcome::Reached(cut)
    } else {
        RunOutcome::Stopped { cut, stops }
    }
}

/// Collect indexed pairs from here on.
fn arm(system: &mut System<Ngp>) {
    system.access(&KEY).with_auxiliary(|m| m.audio.arm());
}

/// Drop the pairs collected since [`arm`], if any.
fn discard(system: &mut System<Ngp>) {
    system
        .access(&KEY)
        .with_auxiliary(|m| m.audio.output = None);
}

/// The end of a pass, or the edge and cause of the fault that cut it short.
type PassResult = Result<(), (Time, RunFault)>;

/// One provisional pass over `from..end`, with stop matching. The machine stays provisional.
fn pass<O, R>(
    system: &mut System<Ngp>,
    exec: &mut NgpInspect<'_, O>,
    kind: Pass,
    from: Time,
    end: Time,
) -> (PassResult, PassReport<Vec<RuleMatch<R>>>)
where
    O: TraceObserver<Reason = Vec<RuleMatch<R>>>,
{
    let mut run = Execution::new_reference(exec, end, &TABLE).with_rule_matches(
        from.edge,
        kind,
        &Receipts::new(),
    );
    let result = system
        .access(&KEY)
        .begin_pass()
        .machine_mut()
        .run_to::<_, Traced>(&mut run);
    (result, run.finish())
}

/// Run to the fault that a stoppable pass met, from the restored entry cut.
fn retain_fault<O, R>(
    system: &mut System<Ngp>,
    exec: &mut NgpInspect<'_, O>,
    target: Time,
    recovery: &mut Slot<Machine>,
    audio: Option<&mut dyn AudioSink>,
) -> RunOutcome<R>
where
    O: TraceObserver<Reason = Vec<RuleMatch<R>>>,
{
    exec.0.stopping = false;
    if audio.is_some() {
        arm(system);
    }
    let outcome = run_traced(system, exec, target, recovery);
    exec.0.stopping = true;
    let capture = system
        .access(&KEY)
        .with_auxiliary(|m| m.audio.output.take());
    if matches!(outcome, RunOutcome::MediaFault { .. })
        && let (Some(audio), Some(capture)) = (audio, capture)
    {
        capture.publish(audio);
    }
    match outcome {
        RunOutcome::Reached(_) => RunOutcome::StateError(StateError::Layout),
        RunOutcome::Stopped { .. } | RunOutcome::DeviceStopped { .. } => {
            unreachable!("a run without stop requests cannot stop")
        }
        RunOutcome::UnknownHardware { cut, evidence } => {
            RunOutcome::UnknownHardware { cut, evidence }
        }
        RunOutcome::MediaFault { cut, fault } => RunOutcome::MediaFault { cut, fault },
        RunOutcome::InvalidTarget => RunOutcome::InvalidTarget,
        RunOutcome::InvalidPolicy => RunOutcome::InvalidPolicy,
        RunOutcome::AuditError(error) => RunOutcome::AuditError(error),
        RunOutcome::StateError(error) => RunOutcome::StateError(error),
    }
}

/// Collect the events that share the exclusive endpoint without keeping them.
fn equal_cut<O, R>(
    system: &mut System<Ngp>,
    exec: &mut NgpInspect<'_, O>,
    ceiling: &mut Slot<Machine>,
    cut: Time,
    ties: &mut Vec<Hit<Vec<RuleMatch<R>>>>,
) -> Result<(), StateError>
where
    O: TraceObserver<Reason = Vec<RuleMatch<R>>>,
{
    if cut.edge == u64::MAX {
        return Ok(());
    }
    system.save(ceiling)?;
    let mark = RunMark::take(exec);
    // A fault at the endpoint is reported by the next real run.
    let (_, mut instant) = pass(system, exec, Pass::Ties, cut, Time::ngp(cut.edge + 1));
    take_ties(&mut instant.hits, cut.edge, ties);
    mark.restore(exec);
    system.access(&KEY).restore_recovery(ceiling)
}
