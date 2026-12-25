// SPDX-License-Identifier: MPL-2.0
//! Construction, mutation and recovery at the machine ownership boundary.

use top_bus::Observer;
use top_state::{
    Cursor, DeltaSink, MemId, PageImportError, Pending, Scratch, Slot, StateError, Synced,
};
use top_time::Time;

use crate::{
    Composition, Exec, Execution, Inspect, ResourceTable, Rewind, RunFault, System,
    exec::{DebugHistory, JointReceipts, ReceiptUpdate, RunMark},
};

/// Opts a composition into privileged machine access.
///
/// The owner should use a public key type whose values can only be
/// constructed within the owner module or crate.
pub trait MachineOwner: Composition {
    type Key;
}

/// Identifies the accepted machine history associated with an inspection.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct HistoryStamp(DebugHistory);

impl HistoryStamp {
    #[inline]
    #[must_use]
    pub const fn epoch(self) -> u64 {
        self.0.epoch
    }

    #[inline]
    #[must_use]
    pub const fn admissions(self) -> u64 {
        self.0.admissions
    }

    #[inline]
    #[must_use]
    pub const fn instance(self) -> u64 {
        self.0.instance
    }

    #[inline]
    #[must_use]
    pub const fn cut(self) -> Time {
        self.0.cut
    }
}

impl<C: Composition> System<C> {
    /// Borrow the machine for views or peeks.
    #[inline]
    #[must_use]
    pub const fn machine(&self) -> &C::Machine {
        &self.machine.sys
    }

    /// Borrow state identity and immutable codec access.
    #[inline]
    #[must_use]
    pub const fn state(&self) -> &Synced<C::Machine> {
        &self.machine
    }

    /// Revision of the machine's debugger-visible state. Changing edit
    /// transactions and user state replacements each advance it once.
    #[inline]
    #[must_use]
    pub const fn debug_epoch(&self) -> u64 {
        self.debug_epoch
    }

    #[inline]
    #[must_use]
    pub const fn history_stamp(&self) -> HistoryStamp {
        HistoryStamp(DebugHistory {
            instance: self.state().instance(),
            epoch: self.debug_epoch(),
            admissions: self.debug_admissions,
            cut: self.cut(),
        })
    }

    /// Check whether this machine's configuration supports state operations.
    ///
    /// # Errors
    /// Returns the composition's state refusal, if any.
    #[inline]
    pub fn ensure_state_supported(&self) -> Result<(), StateError> {
        self.check_state_support()
    }
}

impl<C: MachineOwner> System<C> {
    /// Borrow the machine owner's mutation and recovery interface.
    #[inline]
    #[must_use]
    pub fn access(&mut self, _key: &C::Key) -> MachineAccess<'_, C> {
        MachineAccess { system: self }
    }

    /// Consume the system and return its machine at the published cut.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    #[inline]
    pub fn into_machine(self, _key: &C::Key) -> Result<C::Machine, StateError> {
        self.machine.canonical()?;
        Ok(self.machine.sys)
    }
}

/// Why an edit with a failure of its own did not happen. Nothing was changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditError<E> {
    /// The machine takes no edit now. [`StateError::Provisional`] means that it
    /// is inside an unfinished run: try again once the run has ended.
    State(StateError),
    /// The edited part does not accept this value.
    Rejected(E),
}

impl<E> From<StateError> for EditError<E> {
    fn from(error: StateError) -> Self {
        Self::State(error)
    }
}

/// Operations reserved for the machine's owner. Callbacks that can fail
/// must validate before writing or explicitly roll back their own writes.
pub struct MachineAccess<'a, C: MachineOwner> {
    system: &'a mut System<C>,
}

impl<C: MachineOwner> MachineAccess<'_, C> {
    /// # Errors
    /// Refuses a provisional machine.
    #[inline]
    pub fn canonical(&self) -> Result<(), StateError> {
        self.system.state().canonical()
    }

    /// Apply a canonical edit. Return a change flag to record one debug epoch
    /// increment for the whole edit. For a batch of memory edits, validate
    /// all ranges first, use the machine's tracked block writes and report
    /// whether any bytes changed.
    ///
    /// # Errors
    /// Refuses a provisional machine or propagates the callback's error.
    #[inline]
    pub fn edit<T, E>(
        &mut self,
        op: impl FnOnce(&mut C::Machine) -> Result<(T, bool), E>,
    ) -> Result<T, E>
    where
        E: From<StateError>,
    {
        self.edit_with(E::from, op)
    }

    /// Apply an edit with the owner's error classification for refusal.
    ///
    /// # Errors
    /// Maps a provisional-state refusal and propagates the callback's error.
    #[inline]
    pub fn edit_with<T, E>(
        &mut self,
        map_err: impl FnOnce(StateError) -> E,
        op: impl FnOnce(&mut C::Machine) -> Result<(T, bool), E>,
    ) -> Result<T, E> {
        self.canonical().map_err(map_err)?;
        let (value, changed) = op(&mut self.system.machine.sys)?;
        if changed {
            self.system.debug_epoch = self.system.debug_epoch.wrapping_add(1);
        }
        Ok(value)
    }

    /// Admit a host event, recording the admission only on success.
    ///
    /// # Errors
    /// Refuses a provisional machine or propagates the callback's error.
    #[inline]
    pub fn admit<T, E>(&mut self, op: impl FnOnce(&mut C::Machine) -> Result<T, E>) -> Result<T, E>
    where
        E: From<StateError>,
    {
        self.admit_with(E::from, op)
    }

    /// Admit an event with the owner's error classification for refusal.
    ///
    /// # Errors
    /// Maps a provisional-state refusal and propagates the callback's error.
    #[inline]
    pub fn admit_with<T, E>(
        &mut self,
        map_err: impl FnOnce(StateError) -> E,
        op: impl FnOnce(&mut C::Machine) -> Result<T, E>,
    ) -> Result<T, E> {
        self.canonical().map_err(map_err)?;
        let value = op(&mut self.system.machine.sys)?;
        self.system.debug_admissions = self.system.debug_admissions.wrapping_add(1);
        Ok(value)
    }

    /// Record that a pass of a custom loop finished, after its cut is published.
    /// The machine and its receipts do not change.
    ///
    /// Use it when a board's own resume state must stop applying once a pass
    /// moved the cut or stopped. It advances the same counter as [`Self::admit`],
    /// so take the [`HistoryStamp`] that belongs to the new cut afterwards. A
    /// loop that resumes through [`Inspect::accept_history`] does not need it.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    #[inline]
    pub fn record_finished_pass(&mut self) -> Result<(), StateError> {
        self.admit(|_| Ok(()))
    }

    /// Access auxiliary buffers, logging or caches, including during
    /// recovery. The callback must leave canonical machine state intact. For
    /// levels the host holds on the machine's inputs, use [`Self::drive`].
    #[inline]
    pub fn with_auxiliary<T>(&mut self, op: impl FnOnce(&mut C::Machine) -> T) -> T {
        op(&mut self.system.machine.sys)
    }

    /// Set levels that the host holds on the machine's inputs and that the
    /// machine samples as it runs: controller lines, a microphone level,
    /// console switches or a scripted sample source. Canonical state may
    /// change, but debugger history is kept: the debug epoch, the admission
    /// count and the published cut stay as they are.
    ///
    /// Call it at a published cut. It does not refuse a provisional machine,
    /// but the next recovery restore discards a level written during a pass.
    /// An input queued for a time (an event with an occurrence) belongs in
    /// [`Self::admit`], and a debugger edit belongs in [`Self::edit`].
    #[inline]
    pub fn drive<T>(&mut self, op: impl FnOnce(&mut C::Machine) -> T) -> T {
        op(&mut self.system.machine.sys)
    }

    /// Run a checked state decoder and record a new debug epoch on success.
    ///
    /// # Errors
    /// Returns the composition's state refusal or the decoder's error.
    #[inline]
    pub fn replace_state<T, E>(
        &mut self,
        decode: impl FnOnce(&mut Synced<C::Machine>) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<StateError>,
    {
        self.system.ensure_state_supported()?;
        let value = decode(&mut self.system.machine)?;
        self.system.debug_epoch = self.system.debug_epoch.wrapping_add(1);
        Ok(value)
    }

    /// Import one page through the state write barrier and record a change
    /// as one debug epoch increment. This is a user edit. For a recurring
    /// host patch that must keep debugger history, use [`Self::patch_page`].
    ///
    /// # Errors
    /// Refuses a provisional machine, missing block, invalid page or length.
    #[inline]
    pub fn import_page(
        &mut self,
        id: MemId,
        page: usize,
        bytes: &[u8],
    ) -> Result<bool, PageImportError> {
        let changed = self.system.machine.import_page(id, page, bytes)?;
        if changed {
            self.system.debug_epoch = self.system.debug_epoch.wrapping_add(1);
        }
        Ok(changed)
    }

    /// Import one page through the state write barrier as a recurring host
    /// patch that is part of the session's normal progress, such as the held
    /// values of a cheat engine applied once per field or a host-side backup
    /// memory mirror. Returns whether the page changed.
    ///
    /// Unlike [`Self::import_page`], this is not an edit of the
    /// debugger-visible past: neither the debug epoch nor the admission count
    /// advances, so resume waivers and pending hits are kept. A changed block
    /// is still stamped for incremental snapshots.
    ///
    /// # Errors
    /// Refuses a provisional machine, missing block, invalid page or length.
    #[inline]
    pub fn patch_page(
        &mut self,
        id: MemId,
        page: usize,
        bytes: &[u8],
    ) -> Result<bool, PageImportError> {
        self.system.machine.import_page(id, page, bytes)
    }

    /// Offer the scalars and every page changed since `cursor` was last
    /// acknowledged, or every page for a cursor of another history.
    ///
    /// The cursor does not move here. Pass the returned mark to
    /// [`top_state::ack`] once the consumer holds the whole delta. Until then
    /// the next call offers a superset of it.
    ///
    /// This reads the machine and advances only the write tracking of its
    /// blocks. The debug epoch, the admission count, the receipts and the
    /// published cut stay as they are.
    ///
    /// # Errors
    /// Refuses a provisional machine, before anything reaches the sink.
    #[inline]
    pub fn delta(
        &mut self,
        cursor: &Cursor,
        sink: &mut impl DeltaSink<C::Machine>,
        scratch: &mut Scratch<C::Machine>,
    ) -> Result<Pending, StateError> {
        self.canonical()?;
        Ok(top_state::delta(
            &mut self.system.machine,
            cursor,
            sink,
            scratch,
        ))
    }

    /// Mark execution as provisional before lending the machine to a pass.
    /// The caller must start from a canonical cut or first restore recovery.
    #[inline]
    pub fn begin_pass(&mut self) -> Provisional<'_, C> {
        self.system.machine.begin_provisional();
        Provisional {
            machine: &mut self.system.machine,
        }
    }

    /// Restore a saved execution anchor while keeping debugger history.
    ///
    /// # Errors
    /// Rejects an empty, incompatible or invalid recovery slot.
    ///
    /// # Panics
    /// A `Stateful` implementation must keep its instance and block layouts fixed.
    #[inline]
    pub fn restore_recovery(&mut self, slot: &mut Slot<C::Machine>) -> Result<(), StateError> {
        top_state::load(&mut self.system.machine, slot)
    }

    /// Accept the receipts of the pass whose prefix ends at the published cut.
    /// Announcements at or before the cut have been consumed. Receipts of an
    /// older debug epoch are dropped first.
    ///
    /// Returns `false` and changes nothing when the machine is provisional,
    /// when the update comes from another domain than the cut, or when the
    /// composition has a [`Composition::SECOND_DOMAIN`]. That one publishes
    /// both histories with [`Self::accept_joint_receipts`].
    #[must_use]
    pub fn accept_receipts(&mut self, update: &ReceiptUpdate) -> bool {
        self.system.accept_receipts(update)
    }

    /// Publish receipts that a stoppable run took with
    /// [`System::joint_receipts`] and brought to the published cut with
    /// [`JointReceipts::accept`].
    ///
    /// Returns `false` and changes nothing when the machine is provisional,
    /// when the composition has no [`Composition::SECOND_DOMAIN`], when the
    /// receipts are of another debug epoch, or when they were accepted at
    /// another instant than the published cut.
    #[must_use]
    pub fn accept_joint_receipts(&mut self, receipts: &JointReceipts) -> bool {
        self.system.accept_joint_receipts(receipts)
    }

    /// Replay from `recovery` up to a fault that ended a pass, publish that
    /// prefix with its receipts and return the cut it reached with the fault.
    /// The replay can meet an earlier fault, which then takes its place.
    /// Receipts of an older debug epoch are dropped first.
    ///
    /// `from` is the cut saved in `recovery`, and `entry` the observer position
    /// at that cut. The replay enters through `Composition::run_interval`, so a
    /// board whose passes need another entry point keeps its own replay.
    ///
    /// # Errors
    /// Rejects an empty, incompatible or invalid recovery slot.
    pub fn retain_fault_prefix<X: Exec>(
        &mut self,
        policy: &mut X,
        table: &'static ResourceTable,
        recovery: &mut Slot<C::Machine>,
        entry: &RunMark<<X::Obs as Rewind>::Mark>,
        from: Time,
        fault: (Time, RunFault),
    ) -> Result<(Time, RunFault), StateError>
    where
        X::Obs: Rewind,
    {
        let machine = &self.system.machine.sys;
        let reference_from =
            C::reference_bounds(machine, from, fault.0).map_or(from.edge, |(edge, _)| edge);
        let start = Time {
            domain: C::reference_domain(machine),
            edge: reference_from,
        };
        self.system.validate_receipts();
        let mut run = Execution::new_reference(policy, start, table);
        self.system
            .retain_fault_prefix(&mut run, recovery, entry, (from, reference_from), fault)
    }
}

/// A pass whose machine is hidden from state codecs until its cut is
/// committed. Dropping this guard leaves the machine provisional.
#[must_use]
pub struct Provisional<'a, C: Composition> {
    machine: &'a mut Synced<C::Machine>,
}

impl<C: Composition> Provisional<'_, C> {
    #[inline]
    #[must_use]
    pub fn machine_mut(&mut self) -> &mut C::Machine {
        &mut self.machine.sys
    }

    /// Publish the cut after all devices have reached it.
    #[inline]
    pub fn commit(self, cut: Time) {
        self.machine.set_cut(cut);
    }
}

impl<O: Observer> Inspect<O> {
    /// Reconcile pending inspection history with the machine before a pass.
    /// The predicate compares cuts in their physical timebase.
    #[inline]
    pub fn prepare_history(
        &mut self,
        current: HistoryStamp,
        same_instant: impl Fn(Time, Time) -> bool,
    ) {
        if let Some(history) = self.history {
            if history.instance != current.instance()
                || history.epoch != current.epoch()
                || !same_instant(history.cut, current.cut())
            {
                self.invalidate_history();
            } else if history.admissions != current.admissions() {
                self.resume.clear();
            }
        }
    }

    /// Record the history of the accepted pass. Advancing clears resume
    /// waivers from the prior cut. A zero-length stop can accumulate waivers.
    #[inline]
    pub fn accept_history(&mut self, current: HistoryStamp, advanced: bool) {
        self.history = Some(current.0);
        if advanced {
            self.resume.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Apply, Event, Flow, ProbeEvent, SourceId, StopSite, TableKind, exec::Hit};

    struct HistoryObserver;

    impl Observer for HistoryObserver {
        type Reason = ();
        const ENABLED: bool = true;

        fn event(&mut self, _: u8, _: &Event) {}
        fn apply(&mut self, _: u16, _: &Apply) {}
        fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
            Flow::Continue
        }
    }

    #[test]
    fn prepare_history_preserves_future_hits_only_for_the_same_accepted_cut() {
        let at = Time::default();
        let initial = DebugHistory {
            instance: 1,
            epoch: 0,
            cut: at,
            admissions: 0,
        };
        let mut inspect = Inspect::trace(HistoryObserver, TableKind::Exact);
        let hit = || Hit {
            site: StopSite::Observed { kind: 0 },
            source: SourceId::Device(0),
            at,
            cut: at,
            occurrence: 0,
            reason: (),
            pending: true,
        };

        // The caller can equate two representations of the same instant.
        let admitted = DebugHistory {
            admissions: 1,
            cut: Time::drive(0),
            ..initial
        };
        inspect.accept_history(HistoryStamp(initial), false);
        inspect.future.push(hit());
        inspect.prepare_history(HistoryStamp(admitted), |a, b| a.edge == b.edge);
        assert_eq!(inspect.future.len(), 1);
        assert!(inspect.history == Some(initial));
        inspect.accept_history(HistoryStamp(admitted), true);
        assert_eq!(inspect.future.len(), 1);
        assert!(inspect.history == Some(admitted));

        for changed in [
            DebugHistory {
                instance: 2,
                ..admitted
            },
            DebugHistory {
                epoch: 1,
                ..admitted
            },
            DebugHistory {
                cut: Time::drive(1),
                ..admitted
            },
        ] {
            inspect.accept_history(HistoryStamp(admitted), false);
            inspect.future.push(hit());
            inspect.prepare_history(HistoryStamp(changed), |a, b| a == b);
            assert!(inspect.future.is_empty());
            assert!(inspect.history.is_none());
        }
    }
}
