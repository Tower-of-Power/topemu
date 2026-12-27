// SPDX-License-Identifier: MPL-2.0
//! The Exact table and host operations at an exclusive kernel cut.

use alloc::vec::Vec;
use core::num::NonZeroU64;
use top_bus::{
    Event, Observer,
    av::{Field, FieldWriter, FrameSink, Retain},
};
use top_core::{
    Composition, Exec, Execution, Inspect, MachineOwner, Resource, ResourceTable, Rewind,
    RuleMatch, RunFault, RunOutcome, System, TableKind,
    run::{Pass, StopPlan, StopWorkspace, run_stoppable},
};
use top_state::{
    Scratch, Slot, StateError, Synced,
    file::{self, Directory, LoadReport, MediaPolicy},
    xxh64,
};
use top_time::{DomainId, Time};

use crate::{Cartridge, Contact, FieldTarget, Firmware, InputError, MAX_CUT, Machine, Scalars};

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(seed, b"PYJR TMS9995/TMS9918A/SN76489AN, tie revision 1")
    });

impl Machine {
    #[must_use]
    pub const fn resource_table() -> &'static ResourceTable {
        &TABLE
    }

    fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, sink: &mut impl FrameSink) {
        loop {
            let dot = self.video.next_event();
            let at = self.next_clock.min(self.inputs.next()).min(dot);
            if at >= exec.target() {
                break;
            }
            if at == dot {
                let int = self.video.irq_asserted();
                self.dot(at, sink);
                self.trace_int(exec, int, at);
            }
            self.sound_through(at, sink);
            if self.inputs.next() == at {
                self.inputs
                    .apply(at, &mut self.board.inputs, |code, closed, order| {
                        if X::OBSERVED {
                            let mut payload = [0; 16];
                            payload[0] = code;
                            payload[1] = u8::from(closed);
                            exec.event(
                                0,
                                &Event::HostInput {
                                    port: code / 6,
                                    payload,
                                    at,
                                    order,
                                },
                            );
                        }
                    });
            }
            if self.next_clock == at {
                self.clock(exec);
                // An instruction probe can lower the exclusive cut to this
                // tick after video and audio have already reached it. Replay
                // the prefix from the checkpoint, never integrate backwards.
                if at >= exec.target() {
                    exec.verify_cut(at);
                    return;
                }
            }
        }
        // The PSG API includes the final tick, while a published cut excludes it.
        if exec.target() != 0 {
            self.sound_through(exec.target() - 1, sink);
        }
    }
}

/// Japanese TP 2001 with the paired handsets and a fixed panel.
pub struct Pyuta;

impl Pyuta {
    /// Start in RESET with resolved, immutable media.
    ///
    /// # Errors
    /// Returns the kernel's state layout error.
    pub fn power_on(
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, StateError> {
        let machine = Machine::new(firmware, cartridge);
        let id = machine.identity();
        let mut state = Synced::new(machine, instance, &id)?;
        state.set_cut(Time::md(0));
        Ok(System::from_synced(state))
    }
}

impl Composition for Pyuta {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Md;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    fn reference_bounds(_: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        (from.domain == DomainId::Md
            && target.domain == DomainId::Md
            && (from.edge..=MAX_CUT).contains(&target.edge))
        .then_some((from.edge, target.edge))
    }

    fn run<X: Exec>(machine: &mut Machine, exec: &mut Execution<'_, X>, _: u64) {
        machine.advance(exec, &mut ());
    }
}

mod owner {
    pub struct Key(());
    pub(super) const KEY: Key = Key(());
}

impl MachineOwner for Pyuta {
    type Key = owner::Key;
}

struct Stops<'a, S>(&'a mut S);

impl<O, R, S> StopPlan<Pyuta, O, R> for Stops<'_, S>
where
    O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    S: Retain,
{
    type OutputMark = S::Mark;

    fn mark_output(&mut self) -> S::Mark {
        self.0.mark()
    }

    fn rewind_output(&mut self, mark: &S::Mark) {
        self.0.resume(*mark);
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
            machine.advance(run, self.0);
        }
        Ok(())
    }

    fn equality_target(&self, _: &Machine, cut: Time) -> Option<Time> {
        (cut.edge < MAX_CUT).then(|| Time::md(cut.edge + 1))
    }
}

/// Operations available on a standalone Pyūta Jr. system.
pub trait PyutaExt {
    /// Levels held by the host, including changes due at this exclusive cut.
    /// The bus still sees the previous levels until execution resumes.
    fn pyuta_contacts(&self) -> crate::Inputs;

    /// Queue the whole batch atomically. Equal ticks keep insertion order.
    ///
    /// # Errors
    /// Rejects ticks outside the remaining interval, a full queue or a provisional system.
    fn pyuta_push_inputs(&mut self, changes: &[(Time, Contact, bool)]) -> Result<(), InputError>;

    fn run_pyuta_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        sink: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Retain the output and machine state strictly before the stop cut.
    fn run_pyuta_stoppable<O, R, S>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        workspace: StopWorkspace<'_, Machine>,
        sink: &mut S,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        S: Retain;

    fn pyuta_field_target(&self) -> Option<FieldTarget>;

    fn pyuta_finish_field<'a>(
        &self,
        field: FieldTarget,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>>;

    /// # Errors
    /// Reports an invalid layout or insufficient scratch space.
    fn pyuta_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// # Errors
    /// Reports a short buffer, incompatible layout or provisional state.
    fn pyuta_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error>;

    /// # Errors
    /// Invalid files and incompatible media leave the running machine untouched.
    fn pyuta_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;
}

impl PyutaExt for System<Pyuta> {
    fn pyuta_contacts(&self) -> crate::Inputs {
        let mut contacts = self.machine().board.inputs;
        let mut pending = self.machine().inputs;
        pending.apply(self.cut().edge, &mut contacts, |_, _, _| {});
        contacts
    }

    fn pyuta_push_inputs(&mut self, changes: &[(Time, Contact, bool)]) -> Result<(), InputError> {
        self.state().canonical().map_err(InputError::State)?;
        let mut queue = self.machine().inputs;
        for &change in changes {
            queue.insert(self.cut().edge, change)?;
        }
        self.access(&owner::KEY)
            .drive(|machine| machine.inputs = queue);
        Ok(())
    }

    fn run_pyuta_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        sink: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        if Pyuta::reference_bounds(self.machine(), self.cut(), target).is_none() {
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
        if target != self.cut() {
            let mut access = self.access(&owner::KEY);
            let mut pass = access.begin_pass();
            let mut run = Execution::new_reference(exec, target, &TABLE);
            pass.machine_mut().advance(&mut run, sink);
            pass.commit(target);
        }
        RunOutcome::Reached(target)
    }

    fn run_pyuta_stoppable<O, R, S>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        workspace: StopWorkspace<'_, Machine>,
        sink: &mut S,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        S: Retain,
    {
        run_stoppable(
            self,
            &owner::KEY,
            inspect,
            target,
            workspace,
            &mut Stops(sink),
        )
    }

    fn pyuta_field_target(&self) -> Option<FieldTarget> {
        FieldTarget::next(self.cut().edge)
    }

    fn pyuta_finish_field<'a>(
        &self,
        field: FieldTarget,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>> {
        (self.cut() == field.target).then(|| field.finish(writer))
    }

    fn pyuta_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn pyuta_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::encode(self.state(), id, output, scratch))
    }

    fn pyuta_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error> {
        let params = self.machine().params;
        params.with_file_identity(|id| {
            self.access(&owner::KEY).replace_state(|state| {
                file::decode(state, id, input, scratch, directory, MediaPolicy::Require)
            })
        })
    }
}
