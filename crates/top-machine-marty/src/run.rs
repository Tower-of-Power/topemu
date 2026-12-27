// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: composition, power-on and host access at a cut.
//!
//! # Rules
//!
//! 1. **Cut.** Every tick is a cut. The machine keeps an open step
//!    ([`crate::step`]), so no target moves.
//! 2. **Fault.** A run that a [`Fault`] stops ends at the start of the step with
//!    the fault, or where the run began if the step was open then. The kernel
//!    goes back and runs there again, so the machine is that of a run without the
//!    fault. The host has already been given what the devices made in that step.

use core::fmt;
use core::num::NonZeroU64;

use top_bus::av::{Field, FieldWriter, FrameSink};
use top_core::{
    Composition, Exec, Execution, MachineOwner, Observer, ResourceTable, Rewind, RunFault,
    RunOutcome, System, TableKind, run::RunMark,
};
use top_marty::pad::Unit;
use top_state::{
    Scratch, Slot, StateError, Synced,
    file::{self, Directory, LoadReport, MediaPolicy, SessionChunk},
};
use top_time::{DomainId, MartyTimebase, Time};

use crate::board::{Launch, Sink};
use crate::debug::{DebugObserver, RunDebugStop};
use crate::machine::{Fault, Machine, Stopped};
use crate::output::{self, FieldTarget, Output};
use crate::state::Scalars;

/// The processor, the only master.
const CPU: u8 = 0;

/// The static FM Towns Marty composition.
pub struct Marty;

/// The kernel cannot represent the state of the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowerOnError(pub StateError);

impl fmt::Display for PowerOnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the machine cannot start: {:?}", self.0)
    }
}

impl core::error::Error for PowerOnError {}

impl Marty {
    /// Switch a console on at tick 0. The caller has identified the firmware.
    ///
    /// # Errors
    /// A state layout that the kernel cannot represent or unsupported devices.
    pub fn power_on(launch: Launch, instance: NonZeroU64) -> Result<System<Self>, PowerOnError> {
        let machine = Machine::new(launch).map_err(PowerOnError)?;
        let identity = machine.identity();
        let mut synced = Synced::new(machine, instance, &identity).map_err(PowerOnError)?;
        synced.set_cut(Time::marty(0));
        Ok(System::from_synced(synced))
    }
}

/// Run to the exclusive target of the pass.
fn execute<X: Exec>(
    machine: &mut Machine,
    exec: &mut Execution<'_, X>,
    sink: &mut impl Sink,
) -> Result<(), (Time, RunFault)> {
    let steps = machine
        .run(exec.target(), sink)
        .map_err(|Stopped { at, fault }| {
            let evidence = match fault {
                Fault::Missing(feature) => feature.name(),
                Fault::Defect(_) => "FM Towns Marty: a processor step broke its rules",
            };
            (Time::marty(at), RunFault::UnknownHardware(evidence))
        })?;
    exec.count(|counters| counters.masters[usize::from(CPU)].steps += steps);
    if steps > 0 {
        exec.note_commit(CPU, machine.step_start());
    }
    Ok(())
}

impl Composition for Marty {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Marty;

    fn table(_: TableKind) -> &'static ResourceTable {
        Machine::resource_table()
    }

    /// A fault stops the run (rule 2).
    fn device_can_stop(_: &Machine) -> bool {
        true
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    fn reference_bounds(_: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        MartyTimebase.reference_bounds(from, target)
    }

    fn run_interval<X: Exec>(
        machine: &mut Machine,
        exec: &mut Execution<'_, X>,
        _: u64,
        _: Time,
    ) -> Result<(), (Time, RunFault)> {
        execute(machine, exec, &mut ())
    }

    fn run<X: Exec>(_: &mut Machine, _: &mut Execution<'_, X>, _: u64) {
        unreachable!("this composition runs through run_interval")
    }
}

pub(crate) mod owner {
    pub struct Key(());
    pub(crate) const KEY: Key = Key(());
}

impl MachineOwner for Marty {
    type Key = owner::Key;
}

/// Outcome of [`MartyExt::run_marty_debug`].
pub enum MartyDebugRun<R> {
    /// Normal kernel outcome (reached target, fault, or state error).
    Done(RunOutcome<R>),
    /// Stopped early because the [`DebugObserver`] requested a break at `cut`.
    StoppedAt(Time),
}

/// Host access to an FM Towns Marty system at its published cut.
pub trait MartyExt {
    /// Change the unit in pad port 0 or 1: plug another one in, or change what
    /// the player holds.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn marty_change_unit(
        &mut self,
        port: usize,
        change: impl FnOnce(&mut Unit),
    ) -> Result<(), StateError>;

    /// Run to the exclusive target and give picture and sound to `output`.
    fn run_marty_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Run to the exclusive target with debugger observation enabled.
    fn run_marty_debug<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
        observer: &mut impl DebugObserver,
    ) -> MartyDebugRun<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Where to run to from this cut for the rest of its field. None at the end
    /// of emulated time.
    fn marty_field_target(&self) -> Option<FieldTarget>;

    /// The field that `writer` has taken since [`Self::marty_field_target`]. None
    /// if this cut is not its target.
    fn marty_finish_field<'a>(
        &self,
        field: FieldTarget,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>>;

    /// Buffer length and directory entries of a state file.
    ///
    /// # Errors
    /// Returns the file codec's capacity or layout error.
    fn marty_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// Write a state file with the chunks of the session after those of the
    /// machine, and return its length.
    ///
    /// # Errors
    /// Refuses a short buffer, a provisional machine or a chunk key that is not a
    /// session's.
    fn marty_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
        chunks: &[SessionChunk<'_>],
    ) -> Result<usize, file::Error>;

    /// Replace the state of the machine with a state file.
    ///
    /// # Errors
    /// Refuses an incompatible or invalid state and leaves the machine alone.
    fn marty_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;
}

impl MartyExt for System<Marty> {
    fn marty_change_unit(
        &mut self,
        port: usize,
        change: impl FnOnce(&mut Unit),
    ) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            change(machine.unit_mut(port));
            Ok(())
        })
    }

    fn run_marty_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        let from = self.cut();
        if Marty::reference_bounds(self.machine(), from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if exec.stopping() {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = self
            .state()
            .canonical()
            .and_then(|()| recovery.check(self.state()))
        {
            return RunOutcome::StateError(error);
        }
        if from == target {
            return RunOutcome::Reached(from);
        }
        if let Err(error) = self.save(recovery) {
            return RunOutcome::StateError(error);
        }
        let entry = RunMark::take(exec);
        let mut access = self.access(&owner::KEY);
        let mut pass = access.begin_pass();
        let table = Machine::resource_table();
        let mut run = Execution::new_reference(exec, target, table);
        let mut sink = Output::new(output);
        let result = execute(pass.machine_mut(), &mut run, &mut sink);
        sink.flush();
        match result {
            Ok(()) => {
                pass.commit(target);
                RunOutcome::Reached(target)
            }
            Err(fault) => {
                match access.retain_fault_prefix(exec, table, recovery, &entry, from, fault) {
                    Ok((cut, RunFault::UnknownHardware(evidence))) => {
                        RunOutcome::UnknownHardware { cut, evidence }
                    }
                    Ok((cut, RunFault::Media(fault))) => RunOutcome::MediaFault { cut, fault },
                    Err(error) => RunOutcome::StateError(error),
                }
            }
        }
    }

    fn run_marty_debug<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
        observer: &mut impl DebugObserver,
    ) -> MartyDebugRun<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        let from = self.cut();
        if Marty::reference_bounds(self.machine(), from, target).is_none() {
            return MartyDebugRun::Done(RunOutcome::InvalidTarget);
        }
        if exec.stopping() {
            return MartyDebugRun::Done(RunOutcome::InvalidPolicy);
        }
        if let Err(error) = self
            .state()
            .canonical()
            .and_then(|()| recovery.check(self.state()))
        {
            return MartyDebugRun::Done(RunOutcome::StateError(error));
        }
        if from == target {
            return MartyDebugRun::Done(RunOutcome::Reached(from));
        }
        if let Err(error) = self.save(recovery) {
            return MartyDebugRun::Done(RunOutcome::StateError(error));
        }
        let entry = RunMark::take(exec);
        let mut access = self.access(&owner::KEY);
        let mut pass = access.begin_pass();
        let table = Machine::resource_table();
        let mut sink = Output::new(output);
        let result = pass
            .machine_mut()
            .run_observed(target.edge, &mut sink, observer);
        sink.flush();
        match result {
            Ok((stop, steps)) => {
                let stop_cut = Time::marty(pass.machine_mut().time());
                let step_start = pass.machine_mut().step_start();
                let mut run = Execution::new_reference(exec, stop_cut, table);
                run.count(|counters| counters.masters[usize::from(CPU)].steps += steps);
                if steps > 0 {
                    run.note_commit(CPU, step_start);
                }
                drop(run);
                pass.commit(stop_cut);
                match stop {
                    RunDebugStop::Target => MartyDebugRun::Done(RunOutcome::Reached(stop_cut)),
                    RunDebugStop::Observer => MartyDebugRun::StoppedAt(stop_cut),
                }
            }
            Err(Stopped { at, fault }) => {
                let evidence = match fault {
                    Fault::Missing(feature) => feature.name(),
                    Fault::Defect(_) => "FM Towns Marty: a processor step broke its rules",
                };
                let fault = (Time::marty(at), RunFault::UnknownHardware(evidence));
                match access.retain_fault_prefix(exec, table, recovery, &entry, from, fault) {
                    Ok((cut, RunFault::UnknownHardware(evidence))) => {
                        MartyDebugRun::Done(RunOutcome::UnknownHardware { cut, evidence })
                    }
                    Ok((cut, RunFault::Media(fault))) => {
                        MartyDebugRun::Done(RunOutcome::MediaFault { cut, fault })
                    }
                    Err(error) => MartyDebugRun::Done(RunOutcome::StateError(error)),
                }
            }
        }
    }

    fn marty_field_target(&self) -> Option<FieldTarget> {
        FieldTarget::from(self.cut())
    }

    fn marty_finish_field<'a>(
        &self,
        field: FieldTarget,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>> {
        output::finish_field(self.machine(), self.cut(), field, writer)
    }

    fn marty_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn marty_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
        chunks: &[SessionChunk<'_>],
    ) -> Result<usize, file::Error> {
        self.machine().params.with_file_identity(|id| {
            file::encode_with_session(self.state(), id, output, scratch, chunks)
        })
    }

    fn marty_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error> {
        // A console file has three more entries than a car file. Refuse a
        // foreign epoch before the codec sizes the caller's directory.
        if file::image_epoch(input)? != self.behaviour_epoch() {
            return Err(file::Error::Identity("behaviour epoch"));
        }
        let params = self.machine().params.detached();
        params.with_file_identity(|id| {
            self.access(&owner::KEY).replace_state(|state| {
                file::decode(state, id, input, scratch, directory, MediaPolicy::Require)
            })
        })
    }
}

#[cfg(test)]
mod tests;
