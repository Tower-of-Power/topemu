// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use top_bus::{
    SourceId,
    av::{FieldPrefix, FieldWriter, FrameSink},
};

use crate::{
    Inspect, Observer, Rewind, RuleMatch, StopRequest, StopSite,
    exec::{DebugHistory, Hit, Pass, RunMark, flatten, site_order, take_ties},
};

use super::{
    A2600, Composition, Execution, FrameRun, FrameWorkspace, MAX_CUT, Machine, RunOutcome, Slot,
    StateError, System, Target, Time,
};

/// Output that a stopped run can roll back to the end of its retained prefix.
///
/// A discarded pass writes tentative spans and samples. The sink must forget
/// them when the run restores its entry state and replays only the prefix, and
/// it must append the replayed prefix once, so that a run with stops produces
/// the output of one without.
pub trait Retain: FrameSink {
    /// A position in the output.
    type Mark: Copy;

    /// The end of what the sink holds.
    fn mark(&self) -> Self::Mark;

    /// Forget everything after `mark`.
    fn resume(&mut self, mark: Self::Mark);
}

impl Retain for FieldWriter<'_> {
    type Mark = FieldPrefix;

    fn mark(&self) -> FieldPrefix {
        self.prefix()
    }

    fn resume(&mut self, mark: FieldPrefix) {
        FieldWriter::resume(self, mark);
    }
}

impl System<A2600> {
    /// Observe a bounded frame run and collect all armed matches at its
    /// retained cut. A frame-step rule is supplied by the caller when armed.
    pub fn run_frame_stoppable<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        horizon: Time,
        workspace: &mut FrameWorkspace<'_>,
        frame_step: Option<RuleMatch<R>>,
    ) -> FrameRun<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.run_frame_stoppable_video(
            exec,
            horizon,
            workspace,
            frame_step,
            None::<&mut FieldWriter<'_>>,
        )
    }

    /// Retain the same video prefix as a Play run to the selected stop.
    /// Tentative pixels are discarded along with speculative observations.
    pub fn run_frame_stoppable_video<O, R, S>(
        &mut self,
        exec: &mut Inspect<O>,
        horizon: Time,
        workspace: &mut FrameWorkspace<'_>,
        frame_step: Option<RuleMatch<R>>,
        output: Option<&mut S>,
    ) -> FrameRun<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        S: Retain,
    {
        let from = self.cut();
        let outcome = self.run_frame_observed(exec, horizon, workspace, frame_step, output);
        self.frame_result(from, outcome)
    }

    fn run_frame_observed<O, R, S>(
        &mut self,
        exec: &mut Inspect<O>,
        horizon: Time,
        workspace: &mut FrameWorkspace<'_>,
        frame_step: Option<RuleMatch<R>>,
        mut output: Option<&mut S>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        S: Retain,
    {
        let from = self.cut();
        if A2600::reference_bounds(&self.machine.sys, from, horizon).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if !exec.stopping {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = workspace
            .equality
            .check(&self.machine)
            .and_then(|()| self.save(workspace.recovery))
        {
            return RunOutcome::StateError(error);
        }
        if from == horizon {
            return RunOutcome::Reached(from);
        }
        if let Some(history) = exec.history {
            if history.instance != self.machine.instance()
                || history.epoch != self.debug_epoch
                || history.cut != from
            {
                exec.invalidate_history();
            } else if history.admissions != self.debug_admissions {
                exec.resume.clear();
            }
        }

        let table = A2600::table(exec.table);
        let entry = RunMark::take(exec);
        let mut run = Execution::new(exec, horizon.edge, table);
        run.pass = Pass::Armed;
        run.from = from.edge;
        run.with_matches();
        self.machine.begin_provisional();
        let prefix = output.as_deref().map(Retain::mark);
        if let Some(writer) = output.as_deref_mut() {
            self.machine.sys.render(&mut run, from.edge, true, writer);
        } else {
            self.machine.sys.advance(&mut run, from.edge, true);
        }
        let cut = Time::md(run.stop_at);
        let mut ties = Vec::new();
        take_ties(&mut run.requests, cut.edge, &mut ties);

        if run.through.is_some_and(|at| at >= cut.edge) {
            entry.restore(run.exec);
            if let Some((writer, mark)) = output.as_deref_mut().zip(prefix) {
                writer.resume(mark);
            }
            if let Err(e) = top_state::load(&mut self.machine, workspace.recovery) {
                return RunOutcome::StateError(e);
            }
            self.machine.begin_provisional();
            let mut retain = Execution::new(run.exec, cut.edge, table);
            retain.pass = Pass::Retain;
            retain.from = from.edge;
            retain.with_matches();
            if let Some(writer) = output.as_deref_mut() {
                self.machine
                    .sys
                    .render(&mut retain, from.edge, true, writer);
            } else {
                self.machine.sys.advance(&mut retain, from.edge, true);
            }
            // The retained prefix cannot contain a pending event at cut.
            ties.retain(|hit| hit.at.edge < cut.edge);
        }

        self.machine.set_cut(cut);
        let exec = run.exec;
        if let Err(error) = self.frame_equal_cut(exec, cut, workspace.equality, &mut ties) {
            entry.restore(exec);
            if let Some((writer, mark)) = output.zip(prefix) {
                writer.resume(mark);
            }
            return RunOutcome::StateError(
                top_state::load(&mut self.machine, workspace.recovery)
                    .err()
                    .unwrap_or(error),
            );
        }

        exec.history = Some(DebugHistory {
            instance: self.machine.instance(),
            epoch: self.debug_epoch,
            admissions: self.debug_admissions,
            cut,
        });
        if cut != from {
            exec.resume.clear();
        }
        self.frame_stops(from, cut, ties, frame_step)
    }

    fn frame_stops<R>(
        &self,
        from: Time,
        cut: Time,
        ties: Vec<Hit<Vec<RuleMatch<R>>>>,
        frame_step: Option<RuleMatch<R>>,
    ) -> RunOutcome<R> {
        let mut stops = flatten(ties, |_| None);
        if let Some(boundary) = self
            .machine
            .sys
            .tia
            .timing
            .boundary()
            .filter(|b| b.at > from.edge && b.at == cut.edge)
            && let Some(step) = frame_step
        {
            stops.push(StopRequest {
                site: StopSite::FieldEnd,
                source: SourceId::Device(Target::Tia as u16),
                at: cut,
                occurrence: boundary.sequence,
                rule_id: step.rule_id,
                reason: step.reason,
                pending: false,
                activity: None,
            });
        }
        stops.sort_by_key(|s| (s.at.edge, site_order(s.site), s.occurrence, s.rule_id));
        if stops.is_empty() {
            RunOutcome::Reached(cut)
        } else {
            RunOutcome::Stopped { cut, stops }
        }
    }
    fn frame_equal_cut<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        cut: Time,
        equality: &mut Slot<Machine>,
        ties: &mut Vec<Hit<Vec<RuleMatch<R>>>>,
    ) -> Result<(), StateError>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        if cut.edge == MAX_CUT {
            return Ok(());
        }
        self.save(equality)?;
        let mark = RunMark::take(exec);
        let table = A2600::table(exec.table);
        let mut instant = Execution::new(exec, cut.edge + 1, table);
        instant.pass = Pass::Ties;
        instant.from = cut.edge;
        instant.with_matches();
        self.machine.begin_provisional();
        self.machine.sys.advance(&mut instant, cut.edge, false);
        take_ties(&mut instant.requests, cut.edge, ties);
        mark.restore(exec);
        top_state::load(&mut self.machine, equality)
    }
}
