// SPDX-License-Identifier: MPL-2.0
//! Kernel access the Neo Geo CD board still needs and the public API does not
//! offer. Everything here reads or writes a private member of the kernel; the
//! rest of the family uses public items. Each entry names the missing operation.
use super::{Ngcd, NgcdMachine};
use crate::{
    Exec, Execution, Inspect, MAX_MASTERS, Rewind, RuleMatch, RunFault, RunOutcome, System,
    exec::{Boundaries, Boundary, match_announced},
    run::{Hit, Pass, RunMark},
};
use alloc::vec::Vec;
use top_bus::Observer;
use top_state::Slot;
use top_time::Time;

// KERNEL-GAP: announce an instruction end or handler entry past the bus port's
// horizon. Called by `Bus::retain_boundary` of both CPU ports. The boundary must
// carry the master's interrupt acceptance instant and survive into the pass's
// receipts without being probed now.
pub(super) fn retain_boundary<X: Exec>(
    exec: &mut Execution<'_, X>,
    master: u8,
    at: u64,
    handler_pc: Option<u32>,
) {
    let index = usize::from(master) * 2 + usize::from(handler_pc.is_some());
    exec.boundaries[index] = Some(Boundary::with_time(
        master,
        exec.time(at),
        handler_pc,
        exec.irq_at[usize::from(master)],
    ));
}

// KERNEL-GAP: record when a master accepted its interrupt, or that it has none
// in flight. Called by `Bus::interrupt_at`. Later handler-entry boundaries of
// that master must report this instant, also across passes.
pub(super) fn set_accepted<X: Exec>(
    exec: &mut Execution<'_, X>,
    master: u8,
    accepted: Option<u64>,
) {
    exec.irq_at[usize::from(master)] = accepted.map(|at| exec.time(at));
}

// KERNEL-GAP: drop what a master announced in this pass, with its interrupt
// context. Called by the board and sound resets, which cancel the instruction
// that made the announcement.
pub(super) fn forget_boundaries<X: Exec>(exec: &mut Execution<'_, X>, master: u8) {
    let master = usize::from(master);
    exec.boundaries[master * 2..master * 2 + 2].fill(None);
    exec.irq_at[master] = None;
}

// KERNEL-GAP: ask mid-pass whether a device stopped the pass. Called by the
// scheduler, which must leave the tick unfinished and the PCM where it is.
pub(super) fn device_stopped<X: Exec>(exec: &Execution<'_, X>) -> bool {
    exec.device_stop.is_some()
}

// KERNEL-GAP: read the system's accepted receipts: whether an instruction end of
// this master is announced beyond the cut. Called by the debugger's location
// view. Receipts of an earlier debug epoch must not count.
pub(super) fn instruction_end_owed(system: &System<Ngcd>, master: u8) -> bool {
    system.receipts.epoch == system.debug_epoch
        && system.receipts.boundaries[usize::from(master) * 2].is_some()
}

// KERNEL-GAP: match the system's accepted receipts against the current rules.
// Called at the start of a stoppable run. It must drop receipts of an earlier
// debug epoch first and leave the observer and counters at `entry`. The public
// `Receipts` store cannot stand in: `System::run_until` keeps its announcements
// in the system, and a stoppable run may follow it.
pub(super) fn match_accepted<O, R>(
    system: &mut System<Ngcd>,
    inspect: &mut Inspect<O>,
    target: u64,
    entry: &RunMark<O::Mark>,
) -> Vec<Hit<Vec<RuleMatch<R>>>>
where
    O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
{
    system.validate_receipts();
    match_announced(inspect, &system.receipts.boundaries, target, entry)
}

/// Boundaries and interrupt context carried from one pass to the next.
pub(super) struct Context {
    boundaries: Boundaries,
    irq_at: [Option<Time>; MAX_MASTERS],
}

impl Context {
    // KERNEL-GAP: read the accepted interrupt context to seed a pass.
    pub(super) const fn accepted(system: &System<Ngcd>) -> Self {
        Self {
            boundaries: system.receipts.boundaries,
            irq_at: system.receipts.irq_at,
        }
    }

    // KERNEL-GAP: carry one pass's announcements to the tie pass and the system.
    // `ReceiptUpdate` holds the same data but is opaque.
    pub(super) const fn announced<X: Exec>(run: &Execution<'_, X>) -> Self {
        Self {
            boundaries: run.boundaries,
            irq_at: run.irq_at,
        }
    }

    // KERNEL-GAP: accept a custom loop's receipts into the system, keeping only
    // announcements beyond the cut.
    pub(super) fn retain(&self, system: &mut System<Ngcd>, cut: Time) {
        system.receipts.retain(&self.boundaries, self.irq_at, cut);
    }
}

// KERNEL-GAP: `Execution::with_rule_matches` with the observer's own handling of
// resumed probes. Called for each pass of a stoppable run. The public form
// matches a resumed probe twice (privately, then resumed) and takes its context
// from a `Receipts` store; this board's rules see a resumed probe once.
pub(super) fn collect_stops<O, R>(
    run: &mut Execution<'_, Inspect<O>>,
    pass: Pass,
    from: u64,
    context: &Context,
) where
    O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
{
    run.pass = pass;
    run.from = from;
    run.irq_at = context.irq_at;
    run.with_matches();
}

// KERNEL-GAP: recover from a media fault inside a custom loop. Called when a disc
// read fails in the armed or retained pass. It must replay from `recovery` up to
// the fault, accept that prefix with its receipts and report the fault at the
// cut it reached. The standard driver restores the entry state instead.
pub(super) fn retain_fault_prefix<O, R>(
    system: &mut System<Ngcd>,
    run: &mut Execution<'_, Inspect<O>>,
    recovery: &mut Slot<NgcdMachine>,
    entry: &RunMark<O::Mark>,
    from: Time,
    fault: (Time, RunFault),
) -> RunOutcome<R>
where
    O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
{
    match system.retain_fault_prefix(run, recovery, entry, (from, from.edge), fault) {
        Ok((cut, fault)) => super::debugger::fault_outcome(fault, cut),
        Err(error) => RunOutcome::StateError(error),
    }
}
