// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: composition, power on and host access at a cut.

use core::num::NonZeroU64;

use top_bus::DevicePath;
use top_bus::av::{Field, FieldWriter, FrameSink};
use top_bus::work::Workers;
use top_core::run::RunMark;
use top_core::{
    Composition, Exec, Execution, MachineOwner, Observer, ResourceTable, Rewind, RunFault,
    RunOutcome, System, TableKind,
};
use top_disc::{LidAction, LidError};
use top_maple::ControllerCondition;
use top_state::file::{self, Directory, LoadReport, MediaPolicy};
use top_state::{Scratch, Slot, StateError, Synced};
use top_time::{DcTimebase, DomainId, Time};

use crate::machine::{BuildError, Caller, Halt, Machine, Setup};
use crate::output;
use crate::state::{Scalars, TABLE};

/// The processor, the only master.
const CPU: u8 = 0;
/// Maple ports of the console.
const PORTS: u32 = 4;

/// The static Dreamcast composition.
pub struct Dc;

/// Why no console was built.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerOnError {
    Build(BuildError),
    /// The kernel cannot represent the state layout.
    State(StateError),
}

/// Why the machine did not take what the host asked for. Nothing changed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostError {
    /// The path is not one of the four ports.
    Path,
    State(StateError),
}

impl From<StateError> for HostError {
    fn from(error: StateError) -> Self {
        Self::State(error)
    }
}

impl Dc {
    /// Switches a console on at tick zero, with the first disc in the drive and
    /// nothing in its ports.
    ///
    /// # Errors
    /// Refuses a ROM of the wrong size, or a state layout the kernel cannot
    /// represent.
    pub fn power_on(setup: Setup, instance: NonZeroU64) -> Result<System<Self>, PowerOnError> {
        Self::start(Machine::new(setup), instance)
    }

    /// Switches the console off and on. The new one starts at tick zero with
    /// the same controllers, discs, flash ROM and date.
    ///
    /// # Errors
    /// Returns the error of a state layout the kernel cannot represent.
    pub fn power_cycle(
        system: &System<Self>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        Self::start(system.machine().switched_on(), instance)
    }

    fn start(
        machine: Result<Machine, BuildError>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        let machine = machine.map_err(PowerOnError::Build)?;
        let identity = machine.identity();
        let mut synced = Synced::new(machine, instance, &identity).map_err(PowerOnError::State)?;
        synced.set_cut(Time::dc(0));
        Ok(System::from_synced(synced))
    }
}

/// The kernel as the caller of a run.
struct Pass<'a, 'x, X: Exec>(&'a mut Execution<'x, X>);

impl<X: Exec> Caller for Pass<'_, '_, X> {
    fn step(&mut self, tick: u64) {
        self.0
            .count(|counters| counters.masters[usize::from(CPU)].steps += 1);
        self.0.note_commit(CPU, tick);
    }

    fn workers(&self) -> &dyn Workers {
        self.0.policy().workers()
    }
}

/// Runs the machine to the exclusive target of the pass, or to an instruction
/// that is not there, or to where the host cannot read the disc (crate notes 15
/// and 17).
fn execute<X: Exec>(
    machine: &mut Machine,
    exec: &mut Execution<'_, X>,
    sink: &mut impl FrameSink,
) -> Result<(), (Time, RunFault)> {
    let target = Time::dc(exec.target());
    let result = machine.run(target, sink, &mut Pass(exec));
    match result {
        Ok(()) => Ok(()),
        Err(Halt::Unimplemented(_)) => Err((
            machine.now(),
            RunFault::UnknownHardware("SH-4 instruction that is not implemented"),
        )),
        Err(Halt::Media(fault)) => Err((machine.before_event(), RunFault::Media(fault))),
        Err(Halt::Horizon) => unreachable!("a target is before the end of emulated time"),
    }
}

impl Composition for Dc {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Dc;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn device_can_stop(_: &Machine) -> bool {
        true
    }

    /// Cuts are core clocks (ADR-0060 §4).
    fn normalize_target(_: &Machine, target: Time) -> Option<Time> {
        if !DcTimebase.is_live(target) {
            return None;
        }
        let target = Time::dc(Machine::normalize(target.edge));
        DcTimebase.is_live(target).then_some(target)
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    fn reference_bounds(_: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        DcTimebase.reference_bounds(from, target)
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

impl MachineOwner for Dc {
    type Key = owner::Key;
}

/// Host access to a Dreamcast at its published cut. The ports are
/// `DevicePath::port(0)` to `port(3)`.
pub trait DcExt {
    /// Plugs a controller with this input into a port, or changes the input of
    /// the one that is there. `None` unplugs it.
    ///
    /// # Errors
    /// Refuses a path that is not a port, and a provisional machine.
    fn dc_set_controller(
        &mut self,
        path: DevicePath,
        input: Option<ControllerCondition>,
    ) -> Result<(), HostError>;

    /// Does one thing to the lid or the disc under it (crate note 16).
    ///
    /// # Errors
    /// Refuses a provisional machine. The inner error is the refusal of the
    /// lid, which leaves the machine as it is.
    fn dc_move_lid(&mut self, action: LidAction) -> Result<Result<(), LidError>, StateError>;

    /// Runs to the first core clock at or after the exclusive target and gives
    /// picture and sound to `output` (crate notes 12 to 15). After a fault the
    /// sink can have more than what belongs before the cut that is returned.
    fn run_dc_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// The first cut after the end of the present field, if the program leaves
    /// the video registers alone. `None` at the end of emulated time.
    fn dc_field_candidate(&self) -> Option<Time>;

    /// Fields that have ended since power on.
    fn dc_fields_completed(&self) -> u64;

    /// The last field that ended, with the lines that `writer` has captured.
    /// `None` before the first one ends.
    fn dc_finish_field<'a>(&self, writer: FieldWriter<'a>) -> Option<Field<'a>>;

    /// Index of the next 48 kHz frame of sound.
    fn dc_audio_position(&self) -> u64;

    /// Buffer length and directory entries of a state file.
    ///
    /// # Errors
    /// Returns the file codec's capacity or layout error.
    fn dc_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// Writes a state file and returns its length.
    ///
    /// # Errors
    /// Refuses a short buffer or a provisional machine.
    fn dc_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error>;

    /// Replaces the machine's state with a state file.
    ///
    /// # Errors
    /// Refuses an incompatible or invalid state and leaves the machine alone.
    fn dc_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;
}

impl DcExt for System<Dc> {
    fn dc_set_controller(
        &mut self,
        path: DevicePath,
        input: Option<ControllerCondition>,
    ) -> Result<(), HostError> {
        if path.sockets != [0; 3] || path.port >= PORTS {
            return Err(HostError::Path);
        }
        self.access(&owner::KEY).admit(|machine| {
            machine.set_controller(path.port as usize, input);
            Ok(())
        })
    }

    fn dc_move_lid(&mut self, action: LidAction) -> Result<Result<(), LidError>, StateError> {
        self.access(&owner::KEY)
            .admit(|machine| Ok(machine.move_lid(action)))
    }

    fn run_dc_with_output<X: Exec>(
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
        let Some(target) = Dc::normalize_target(self.machine(), target) else {
            return RunOutcome::InvalidTarget;
        };
        if DcTimebase.reference_bounds(from, target).is_none() {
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
        let fault = match execute(pass.machine_mut(), &mut run, output) {
            Ok(()) => {
                pass.commit(target);
                return RunOutcome::Reached(target);
            }
            Err(fault) => fault,
        };
        match access.retain_fault_prefix(exec, &TABLE, recovery, &entry, from, fault) {
            Ok((cut, RunFault::UnknownHardware(evidence))) => {
                RunOutcome::UnknownHardware { cut, evidence }
            }
            Ok((cut, RunFault::Media(fault))) => RunOutcome::MediaFault { cut, fault },
            Err(error) => RunOutcome::StateError(error),
        }
    }

    fn dc_field_candidate(&self) -> Option<Time> {
        output::field_candidate(self)
    }

    fn dc_fields_completed(&self) -> u64 {
        output::fields_completed(self)
    }

    fn dc_finish_field<'a>(&self, writer: FieldWriter<'a>) -> Option<Field<'a>> {
        output::finish_field(self, writer)
    }

    fn dc_audio_position(&self) -> u64 {
        output::audio_position(self)
    }

    fn dc_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        let params = self.machine().params();
        params.with_file_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn dc_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error> {
        let params = self.machine().params();
        params.with_file_identity(|id| file::encode(self.state(), id, output, scratch))
    }

    fn dc_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error> {
        let params = self.machine().params().clone();
        params.with_file_identity(|id| {
            self.access(&owner::KEY).replace_state(|state| {
                file::decode(state, id, input, scratch, directory, MediaPolicy::Require)
            })
        })
    }
}
