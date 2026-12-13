// SPDX-License-Identifier: MPL-2.0
use super::{HYPOTHESIS_SOURCE, Ngcd, NgcdMachine, TABLE};
use crate::{
    Composition, Execution, Inspect, Rewind, RuleMatch, RunOutcome, System,
    exec::{DebugHistory, Pass, RunMark, flatten, match_announced, site_order, take_ties},
};
use alloc::vec::Vec;
use top_bus::Observer;
use top_state::Slot;
use top_time::Time;

impl System<Ngcd> {
    /// Run to the first stop or exclusive target, retaining only its prefix.
    ///
    /// The caller lends a recovery slot for the start and one for the
    /// provisional endpoint check (ADR-0013 §§2–3).
    #[allow(clippy::too_many_lines)] // Save, rewind and publish share one transaction.
    pub fn run_ngcd_stoppable<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<NgcdMachine>,
        endpoint: &mut Slot<NgcdMachine>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        let from = self.cut();
        if Ngcd::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if !inspect.stopping {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| endpoint.check(&self.machine))
        {
            return RunOutcome::StateError(error);
        }
        if target == from {
            return RunOutcome::Reached(from);
        }
        if let Err(error) = self.save(recovery) {
            return RunOutcome::StateError(error);
        }
        if let Some(history) = inspect.history {
            if history.instance != self.machine.instance()
                || history.epoch != self.debug_epoch
                || history.cut != from
            {
                inspect.invalidate_history();
            } else if history.admissions != self.debug_admissions {
                inspect.resume.clear();
            }
        }
        self.validate_receipts();
        let entry = RunMark::take(inspect);
        let mut announced =
            match_announced(inspect, &self.receipts.boundaries, target.edge, &entry);
        let horizon = announced
            .iter()
            .map(|hit| hit.cut.edge)
            .fold(target.edge, u64::min);
        self.machine.begin_provisional();
        let mut run = Execution::new_reference(inspect, Time::ngcd(horizon), &TABLE);
        run.pass = Pass::Armed;
        run.from = from.edge;
        run.irq_at = self.receipts.irq_at;
        run.with_matches();
        let fault = Ngcd::run_interval(
            &mut self.machine.sys,
            &mut run,
            from.edge,
            Time::ngcd(horizon),
        )
        .err();
        if let Some(fault) = fault
            && fault.0.edge <= run.stop_at
        {
            return match self.retain_fault_prefix(
                &mut run,
                recovery,
                &entry,
                (from, from.edge),
                fault,
            ) {
                Ok((cut, fault)) => fault.outcome(cut),
                Err(error) => RunOutcome::StateError(error),
            };
        }
        let cut = Time::ngcd(run.stop_at);
        let mut ties = Vec::new();
        take_ties(&mut announced, cut.edge, &mut ties);
        take_ties(&mut run.requests, cut.edge, &mut ties);
        let (boundaries, irq) = if run.through.is_some_and(|edge| edge >= cut.edge) {
            entry.restore(run.exec);
            if let Err(error) = top_state::load(&mut self.machine, recovery) {
                return RunOutcome::StateError(error);
            }
            self.machine.begin_provisional();
            let mut retained = Execution::new_reference(run.exec, cut, &TABLE);
            retained.pass = Pass::Retain;
            retained.from = from.edge;
            retained.irq_at = self.receipts.irq_at;
            retained.with_matches();
            if let Err(fault) =
                Ngcd::run_interval(&mut self.machine.sys, &mut retained, from.edge, cut)
            {
                return match self.retain_fault_prefix(
                    &mut retained,
                    recovery,
                    &entry,
                    (from, from.edge),
                    fault,
                ) {
                    Ok((cut, fault)) => fault.outcome(cut),
                    Err(error) => RunOutcome::StateError(error),
                };
            }
            take_ties(&mut retained.requests, cut.edge, &mut ties);
            (retained.boundaries, retained.irq_at)
        } else {
            (run.boundaries, run.irq_at)
        };
        let inspect = run.exec;
        self.machine.set_cut(cut);
        if cut.edge != u64::MAX && self.machine.sys.next(cut.edge) == cut.edge {
            if let Err(error) = self.save(endpoint) {
                entry.restore(inspect);
                let error = top_state::load(&mut self.machine, recovery)
                    .err()
                    .unwrap_or(error);
                return RunOutcome::StateError(error);
            }
            let mark = RunMark::take(inspect);
            self.machine.begin_provisional();
            let mut instant = Execution::new_reference(inspect, Time::ngcd(cut.edge + 1), &TABLE);
            instant.pass = Pass::Ties;
            instant.from = cut.edge;
            instant.irq_at = irq;
            instant.with_matches();
            let fault = Ngcd::run_interval(
                &mut self.machine.sys,
                &mut instant,
                cut.edge,
                Time::ngcd(cut.edge + 1),
            )
            .err();
            take_ties(&mut instant.requests, cut.edge, &mut ties);
            mark.restore(instant.exec);
            if let Err(error) = top_state::load(&mut self.machine, endpoint) {
                entry.restore(inspect);
                let error = top_state::load(&mut self.machine, recovery)
                    .err()
                    .unwrap_or(error);
                return RunOutcome::StateError(error);
            }
            if let Some((_, fault)) = fault {
                self.receipts.retain(&boundaries, irq, cut);
                return fault.outcome(cut);
            }
        }
        self.receipts.retain(&boundaries, irq, cut);
        inspect.history = Some(DebugHistory {
            instance: self.machine.instance(),
            epoch: self.debug_epoch,
            admissions: self.debug_admissions,
            cut,
        });
        if cut != from {
            inspect.resume.clear();
        }
        let mut stops = flatten(ties, |_| None);
        stops.sort_by_key(|s| {
            (
                s.at.edge,
                match s.source {
                    top_bus::SourceId::Master(id) => id,
                    _ => u8::MAX,
                },
                site_order(s.site),
                s.occurrence,
                s.rule_id,
            )
        });
        stops.dedup_by_key(|s| (s.at, s.site, s.occurrence, s.rule_id));
        if let Some((_, error)) = run.device_stop {
            RunOutcome::DeviceStopped {
                cut,
                errors: alloc::vec![(HYPOTHESIS_SOURCE, error)],
                stops,
            }
        } else if stops.is_empty() {
            RunOutcome::Reached(cut)
        } else {
            RunOutcome::Stopped { cut, stops }
        }
    }
}
