// SPDX-License-Identifier: MPL-2.0
//! Kernel access the Neo Geo CD board still needs and the public API does not
//! offer. The rest of the family uses public items.
use super::{Ngcd, NgcdMachine};
use crate::{Execution, Inspect, Rewind, RuleMatch, RunFault, RunOutcome, System, run::RunMark};
use alloc::vec::Vec;
use top_bus::Observer;
use top_state::Slot;
use top_time::Time;

// KERNEL-GAP: recover from a media fault inside a custom loop. Called when a disc
// read fails in the armed or retained pass. It must replay from `recovery` up to
// the fault, accept that prefix with its receipts and report the fault at the
// cut it reached. The standard driver restores the entry state instead.
// `MachineAccess::retain_fault_prefix` does the same replay, but it does not drop
// receipts of an older debug epoch first. After a debugger edit it would seed the
// replay with an interrupt context that the edit has retired.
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
    system.validate_receipts();
    match system.retain_fault_prefix(run, recovery, entry, (from, from.edge), fault) {
        Ok((cut, fault)) => super::debugger::fault_outcome(fault, cut),
        Err(error) => RunOutcome::StateError(error),
    }
}
