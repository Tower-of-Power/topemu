// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: composition, power-on and host access at a
//! cut.

use core::num::NonZeroU64;

use top_core::{
    Composition, Exec, Execution, MachineOwner, Observer, Resource, ResourceTable, Rewind,
    RunFault, RunOutcome, System, TableKind, run::RunMark,
};
use top_gamecom::{input::Inputs, profile::Model};
use top_state::{
    Form, Scratch, Slot, StateError, Synced,
    file::{self, Directory, LoadReport, MediaPolicy, SessionChunk},
    xxh64,
};
use top_time::{DomainId, Time};

use crate::{
    machine::{LaunchError, Machine, Media, Sink},
    state::Scalars,
};

/// Room kept after the last cut for the longest instruction.
const MAX_CUT: u64 = u64::MAX - 0x10_0000;

/// The processor, the only master.
const CPU: u8 = 0;

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(seed, b"GCOM SM8521, tie revision 1")
    });

/// The static Game.com composition.
pub struct Gamecom;

/// Construction failed before the machine reached its first edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerOnError {
    Launch(LaunchError),
    State(StateError),
}

impl Gamecom {
    /// Powers a new console on at tick zero, with an empty extended RAM.
    ///
    /// # Errors
    /// Refuses media the console cannot take, or a state layout the kernel
    /// cannot represent.
    pub fn power_on(
        model: Model,
        media: Media,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        Self::power_on_kept(model, media, None, instance)
    }

    /// Powers a console on with what its extended RAM has kept since it was
    /// switched off. The contents are no part of the machine's identity: a state
    /// fits a console of the same model whatever it keeps.
    ///
    /// # Errors
    /// Those of [`Self::power_on`], and contents of a wrong length.
    pub fn power_on_kept(
        model: Model,
        media: Media,
        extended_ram: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        let mut machine = Machine::new(model, media).map_err(PowerOnError::Launch)?;
        if let Some(kept) = extended_ram {
            let filled = machine.fill_extended_ram(kept);
            filled.map_err(PowerOnError::Launch)?;
        }
        let identity = machine.identity();
        let mut synced = Synced::new(machine, instance, &identity).map_err(PowerOnError::State)?;
        synced.set_cut(Time::gamecom(0));
        Ok(System::from_synced(synced))
    }
}

/// Runs the machine to the exclusive target of the pass.
fn execute<X: Exec>(
    machine: &mut Machine,
    exec: &mut Execution<'_, X>,
    sink: &mut (impl Sink + ?Sized),
) -> Result<(), (Time, RunFault)> {
    let target = exec.target();
    while machine.now < target {
        if machine.step(machine.budget(target), sink).is_err() {
            return Err((
                machine.now(),
                RunFault::UnknownHardware("SM85CPU instruction without a source (U-4422)"),
            ));
        }
        exec.count(|counters| counters.masters[usize::from(CPU)].steps += 1);
        exec.note_commit(CPU, machine.now);
    }
    Ok(())
}

impl Composition for Gamecom {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Gamecom;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    /// An unknown instruction stops the run (note 6).
    fn device_can_stop(_: &Machine) -> bool {
        true
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    fn reference_bounds(_: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        (from.domain == DomainId::Gamecom
            && target.domain == DomainId::Gamecom
            && (from.edge..=MAX_CUT).contains(&target.edge))
        .then_some((from.edge, target.edge))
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

impl MachineOwner for Gamecom {
    type Key = owner::Key;
}

/// Whether a cut leaves room for the longest instruction.
pub(crate) const fn valid_cut(cut: Time) -> bool {
    matches!(cut.domain, DomainId::Gamecom) && cut.edge <= MAX_CUT
}

impl Machine {
    /// The one static table of this board.
    #[must_use]
    pub const fn resource_table() -> &'static ResourceTable {
        &TABLE
    }
}

/// Host access to a Game.com system at its published cut.
pub trait GamecomExt {
    /// What the player holds from the cut on.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn gamecom_set_inputs(&mut self, inputs: Inputs) -> Result<(), StateError>;

    /// Drive the serial receive line or release it with `None`. A step
    /// that crossed this cut has already sampled its input (note 9).
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn gamecom_set_serial_rx(&mut self, drive: Option<bool>) -> Result<(), StateError>;

    /// Presses the reset button.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn gamecom_reset(&mut self) -> Result<(), StateError>;

    /// Runs to the exclusive target and gives picture, sound and serial
    /// output to `sink`.
    /// What an instruction that crosses the target puts out comes with it,
    /// so its tick can be after the target.
    fn run_gamecom_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        sink: &mut impl Sink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Buffer length and directory entries of a state file.
    ///
    /// # Errors
    /// Returns the file codec's capacity or layout error.
    fn gamecom_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// Writes a state file with the chunks of the session after the
    /// machine's, and returns its length.
    ///
    /// # Errors
    /// Refuses a short buffer, a provisional machine or a chunk key that is
    /// not a session's.
    fn gamecom_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
        chunks: &[SessionChunk<'_>],
    ) -> Result<usize, file::Error>;

    /// Replaces the machine's state with a state file.
    ///
    /// # Errors
    /// Refuses an incompatible or invalid state and leaves the machine
    /// alone.
    fn gamecom_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;

    /// Digest of the launch: model, media, wiring and behaviour epoch.
    fn gamecom_fingerprint(&self) -> [u8; 16];

    /// Length of the state image of [`GamecomExt::gamecom_encode`].
    fn gamecom_positional_len(&self) -> usize;

    /// Writes the state in the compact form of this build, for rewind.
    ///
    /// # Errors
    /// Refuses a short buffer or a provisional machine.
    fn gamecom_encode(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError>;

    /// Replaces the machine's state with a compact image.
    ///
    /// # Errors
    /// Refuses an incompatible or invalid image and leaves the machine
    /// alone.
    fn gamecom_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError>;
}

impl GamecomExt for System<Gamecom> {
    fn gamecom_set_inputs(&mut self, inputs: Inputs) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.set_inputs(inputs);
            Ok(())
        })
    }

    fn gamecom_set_serial_rx(&mut self, drive: Option<bool>) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.set_serial_rx(drive);
            Ok(())
        })
    }

    fn gamecom_reset(&mut self) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.reset();
            Ok(())
        })
    }

    fn run_gamecom_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        sink: &mut impl Sink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        let from = self.cut();
        if Gamecom::reference_bounds(self.machine(), from, target).is_none() {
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
        let mut run = Execution::new_reference(exec, target, &TABLE);
        match execute(pass.machine_mut(), &mut run, sink) {
            Ok(()) => {
                pass.commit(target);
                RunOutcome::Reached(target)
            }
            // The sink has everything up to the fault.
            Err(fault) => {
                match access.retain_fault_prefix(exec, &TABLE, recovery, &entry, from, fault) {
                    Ok((cut, RunFault::UnknownHardware(evidence))) => {
                        RunOutcome::UnknownHardware { cut, evidence }
                    }
                    Ok((cut, RunFault::Media(fault))) => RunOutcome::MediaFault { cut, fault },
                    Err(error) => RunOutcome::StateError(error),
                }
            }
        }
    }

    fn gamecom_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn gamecom_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
        chunks: &[SessionChunk<'_>],
    ) -> Result<usize, file::Error> {
        self.machine().params.with_file_identity(|id| {
            file::encode_with_session(self.state(), id, output, scratch, chunks)
        })
    }

    fn gamecom_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error> {
        let params = self.machine().params.detached();
        params.with_file_identity(|id| {
            self.access(&owner::KEY).replace_state(|state| {
                file::decode(state, id, input, scratch, directory, MediaPolicy::Require)
            })
        })
    }

    fn gamecom_fingerprint(&self) -> [u8; 16] {
        self.machine().identity().fingerprint
    }

    fn gamecom_positional_len(&self) -> usize {
        top_state::size_bound(self.state())
    }

    fn gamecom_encode(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        top_state::encode(self.state(), Form::Positional, output, scratch)
    }

    fn gamecom_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        self.access(&owner::KEY)
            .replace_state(|state| top_state::decode(state, Form::Positional, input, scratch))
    }
}
