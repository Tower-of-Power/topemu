// SPDX-License-Identifier: MPL-2.0
//! Standard stoppable driver and primitives for composition-specific loops.
//!
//! ## Accepted receipts
//!
//! A commit can announce a boundary beyond the pass that made it. The receipts
//! carry it to the next command. A machine has one receipt history:
//!
//! - A composition that also runs through [`System::run_until`] uses the history
//!   of the system. It reads [`System::receipts`] at the start of a stoppable
//!   run and publishes the retained pass with
//!   [`MachineAccess::accept_receipts`](crate::MachineAccess::accept_receipts).
//! - A composition that never calls `run_until` may hold its own [`Receipts`],
//!   for example in [`StopWorkspace::receipts`].
//!
//! Never use both for the same machine: each would miss what the other accepted.
//!
//! A composition with a [`Composition::SECOND_DOMAIN`] announces boundaries on
//! two grids. Its loop does the same steps with [`System::joint_receipts`],
//! [`Execution::with_joint_matches`], [`Execution::finish_joint`],
//! [`JointReceipts::accept`] and
//! [`MachineAccess::accept_joint_receipts`](crate::MachineAccess::accept_joint_receipts).
//! [`run_stoppable`] serves a single reference domain, so such a composition
//! brings its own loop. For live probes the unit lends an [`ObservationBank`]
//! with [`Execution::with_second_bank`] around the driver in each pass,
//! including recovery. Its [`ObservationSource`] table translates local IDs
//! to combined IDs in [`Execution::probe_second`]. Session IDs are separate.
//! A bankless interval cannot track new interrupt acceptances. After it,
//! handlers have no acceptance time until a new acceptance is recorded.
//! A handler already announced retains its captured time.
//!
//! [`System::run_until`]: crate::System::run_until
//! [`System::receipts`]: crate::System::receipts
//! [`System::joint_receipts`]: crate::System::joint_receipts

use alloc::vec::Vec;

use top_bus::Observer;
use top_state::{Slot, Stateful};

use crate::{Composition, Execution, Inspect, Rewind, RuleMatch, RunFault, StopRequest, Time};

pub use crate::exec::{
    DeviceStop, Hit, JointReceipts, JointReport, MAX_MASTERS, MAX_SECOND_MASTERS, ObservationBank,
    ObservationSource, Pass, PassReport, Reason, Receipt, ReceiptUpdate, Receipts, RunMark,
    SecondReceiptUpdate, flatten, run_stoppable, site_order, take_ties, take_ties_by,
};

/// Recovery storage for a stoppable run. Both slots must belong to the machine.
pub struct StopWorkspace<'a, M: Stateful> {
    /// Entry checkpoint for exclusive-prefix replay and failure recovery.
    pub recovery: &'a mut Slot<M>,
    /// Retained checkpoint for disposable equal-cut observation.
    pub equality: &'a mut Slot<M>,
    /// Optional accepted receipt history for this machine and reference domain,
    /// for a composition that never runs through `System::run_until`.
    /// The caller must clear it when the machine history is replaced. With no
    /// receipt store, the pass uses the observer's ordinary resume matching.
    pub receipts: Option<&'a mut Receipts>,
}

/// Board scheduling and output for the standard single-reference-domain driver.
pub trait StopPlan<C, O, R>
where
    C: Composition,
    O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
{
    /// Checkpoint for tentative output.
    type OutputMark;

    /// Capture the current output position.
    fn mark_output(&mut self) -> Self::OutputMark;

    /// Discard output written since the checkpoint.
    fn rewind_output(&mut self, mark: &Self::OutputMark);

    /// Execute the pass indicated by [`Execution::pass`]. During discovery, record
    /// speculative work with [`Execution::verify_cut`] or [`Execution::note_executed`].
    /// The retained pass must reach its exclusive target. The ties pass must
    /// write no retained output.
    ///
    /// # Errors
    /// Return the fault and its edge when execution cannot complete. The driver
    /// restores the entry checkpoint before reporting the fault.
    fn execute(
        &mut self,
        machine: &mut C::Machine,
        run: &mut Execution<'_, Inspect<O>>,
        from: Time,
        target: Time,
    ) -> Result<(), (Time, RunFault)>;

    /// Choose an exclusive target after the cut in the same reference domain
    /// for equal-cut discovery, or return `None` if no probe is needed.
    fn equality_target(&self, machine: &C::Machine, cut: Time) -> Option<Time>;

    /// Augment and order the flattened stop requests for the retained cut.
    fn finish_stops(
        &mut self,
        _machine: &C::Machine,
        _from: Time,
        _cut: Time,
        _stops: &mut Vec<StopRequest<R>>,
    ) {
    }

    /// Publish staged output once the retained cut and history are accepted.
    /// Leave canonical machine state intact.
    fn publish(&mut self, _machine: &mut C::Machine, _cut: Time) {}
}
