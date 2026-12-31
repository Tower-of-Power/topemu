// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: composition, power on and host access at a cut.

use core::num::NonZeroU64;

use top_bus::DevicePath;
use top_bus::av::{AuxScreenRef, AuxSink, Field, FieldWriter, FrameSink};
use top_bus::work::Workers;
use top_core::run::RunMark;
use top_core::{
    Composition, Exec, Execution, MachineOwner, Observer, ResourceTable, Rewind, RunFault,
    RunOutcome, System, TableKind,
};
use top_dc::traffic::Traffic;
use top_disc::{LidAction, LidError};
use top_maple::{ControllerCondition, VmuButtons};
use top_pvr2::renderer::FrameRenderer;
use top_state::file::{self, Directory, LoadReport, MediaPolicy};
use top_state::{Scratch, Slot, StateError, Synced};
use top_time::{DcTimebase, DomainId, Time};

use crate::console::Console;
use crate::machine::{BuildError, Caller, Halt, Machine, Setup, VmuError, VmuMount};
use crate::output;
use crate::play::DcBlockRunner;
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
    /// The path is not a valid controller port or expansion socket.
    Path,
    /// Calendar phase outside one second.
    Phase,
    /// A VMU flash image had the wrong byte length.
    FlashSize(usize),
    State(StateError),
}

impl From<StateError> for HostError {
    fn from(error: StateError) -> Self {
        Self::State(error)
    }
}

impl From<VmuError> for HostError {
    fn from(error: VmuError) -> Self {
        match error {
            VmuError::Socket => Self::Path,
            VmuError::Phase => Self::Phase,
            VmuError::FlashSize(size) => Self::FlashSize(size),
        }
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

    /// Power on from a battery-backed clock instead of the initial date.
    ///
    /// # Errors
    /// As for [`Self::power_on`].
    pub fn power_on_with_clock(
        setup: Setup,
        instance: NonZeroU64,
        clock: crate::BatteryClock,
    ) -> Result<System<Self>, PowerOnError> {
        Self::start(Machine::power_on_with_clock(setup, clock), instance)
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

/// The kernel as the caller of a run, with the renderer that a Play run brings.
struct Pass<'a, 'x, X: Exec>(&'a mut Execution<'x, X>, Option<&'a dyn FrameRenderer>);

impl<X: Exec> Caller for Pass<'_, '_, X> {
    fn step(&mut self, tick: u64) {
        self.0
            .count(|counters| counters.masters[usize::from(CPU)].steps += 1);
        self.0.note_commit(CPU, tick);
    }

    fn workers(&self) -> &dyn Workers {
        self.0.policy().workers()
    }

    fn renderer(&self) -> Option<&dyn FrameRenderer> {
        self.1
    }
}

/// Session-owned device histories and reusable storage for one pass.
#[derive(Default)]
pub struct TrafficLog {
    pub history: Traffic,
    pass: Traffic,
}

/// Output destinations for a run. Only the frame sink can receive
/// provisional output. The other two receive the retained prefix once.
pub struct RunSinks<'a, F, A> {
    pub frame: &'a mut F,
    pub aux: Option<&'a mut A>,
    pub traffic: Option<&'a mut TrafficLog>,
}

impl<F, A: AuxSink> RunSinks<'_, F, A> {
    fn begin(&mut self, machine: &mut Machine) {
        machine.set_retain_aux(self.aux.is_some());
        if let Some(log) = &mut self.traffic {
            log.pass.begin(&log.history);
            core::mem::swap(&mut machine.console.board.traffic, &mut log.pass);
        }
    }

    fn finish(&mut self, machine: &mut Machine, publish: bool) {
        machine.set_retain_aux(false);
        if let Some(aux) = self.aux.as_deref_mut().filter(|_| publish) {
            machine.deliver_retained_aux(aux);
        } else {
            machine.clear_aux_audio();
        }
        if let Some(log) = &mut self.traffic {
            core::mem::swap(&mut machine.console.board.traffic, &mut log.pass);
            if publish {
                log.history.append(&mut log.pass);
            } else {
                log.pass.clear();
            }
        }
    }
}

const fn never_stop(_: &Machine) -> bool {
    false
}

/// Runs the machine to the exclusive target of the pass, or to an instruction
/// boundary selected by `stop`, or to an instruction that is not there, or to
/// where the host cannot read the disc (crate notes 15 and 17).
fn execute<X: Exec, F: FrameSink>(
    machine: &mut Machine,
    exec: &mut Execution<'_, X>,
    frame: &mut F,
    stop: &mut impl FnMut(&Machine) -> bool,
) -> Result<Time, (Time, RunFault)> {
    let target = Time::dc(exec.target());
    machine
        .run_with_stop(target, frame, &mut Pass(exec, None), stop)
        .map_err(|halt| run_fault(machine, halt))
}

/// Where a halted machine stands and what the kernel calls the halt.
fn run_fault(machine: &Machine, halt: Halt) -> (Time, RunFault) {
    match halt {
        Halt::Unimplemented(_) => (
            machine.now(),
            RunFault::UnknownHardware("SH-4 instruction that is not implemented"),
        ),
        Halt::Media(fault) => (machine.before_event(), RunFault::Media(fault)),
        Halt::Horizon => unreachable!("a target is before the end of emulated time"),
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
        let mut frame = ();
        execute(machine, exec, &mut frame, &mut never_stop).map(|_| ())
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

    /// Attaches, replaces or detaches an unnamed Visual Memory Unit in a
    /// controller expansion socket (`DevicePath { port: 0..4, sockets: [1..=2, 0, 0] }`).
    ///
    /// # Errors
    /// Refuses a non-socket path, a wrong-sized flash image, or a provisional
    /// machine.
    fn dc_set_vmu(&mut self, path: DevicePath, mount: VmuMount<'_>) -> Result<(), HostError>;

    /// Attaches or replaces a Visual Memory Unit carrying ADR-0070 T2 unit tag
    /// `unit` in a controller expansion socket.
    ///
    /// # Errors
    /// Refuses a non-socket path, a wrong-sized flash image, or a provisional
    /// machine.
    fn dc_insert_vmu(
        &mut self,
        path: DevicePath,
        unit: [u8; 32],
        mount: VmuMount<'_>,
    ) -> Result<(), HostError>;

    /// Sets the active-low buttons of the docked Visual Memory Unit at `path`.
    ///
    /// # Errors
    /// Refuses a non-socket path, an empty socket, or a provisional machine.
    fn dc_set_vmu_buttons(
        &mut self,
        path: DevicePath,
        buttons: VmuButtons,
    ) -> Result<(), HostError>;

    /// Publish only the panels written since the last presentation cut, in
    /// socket order (ADR-0078 §6). A field can span several runs. Taking these
    /// notifications leaves both the machine state and the unconditional
    /// snapshots of [`Self::run_dc_with_aux`] alone.
    fn dc_take_vmu_screens(&mut self, publish: impl FnMut(AuxScreenRef<'_>));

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

    /// Same as [`Self::run_dc_with_output`], plus canonical auxiliary-part
    /// screens and mono speaker PCM into `aux` (`ADR-0078`). Auxiliary output
    /// stays provisional during the pass and is published once only after the
    /// final cut (including any retained fault prefix) is committed.
    fn run_dc_with_aux<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
        aux: &mut impl AuxSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Like [`Self::run_dc_with_output`], with optional auxiliary output and
    /// independent processor and device journals. The caller owns the histories.
    fn run_dc_with_sinks<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        sinks: RunSinks<'_, impl FrameSink, impl AuxSink>,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Like [`Self::run_dc_with_sinks`], stopping early before the next SH-4
    /// instruction boundary where `stop` returns `true`. Only a successful
    /// `Reached` publishes that stop; media and unimplemented-instruction
    /// faults take precedence.
    fn run_dc_debug<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        sinks: RunSinks<'_, impl FrameSink, impl AuxSink>,
        stop: &mut impl FnMut(&Machine) -> bool,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Like [`Self::run_dc_with_sinks`], with the block engine and direct RAM
    /// of `blocks` in place of the reference loop (a Proved path, see
    /// [`crate::play`]). Every cut, output and state is the same. An
    /// observed, stepped or counted run and one that keeps a traffic journal
    /// use the reference loop.
    ///
    /// `renderer` gets each frame of the picture before the render jobs do
    /// (crate note 20). The reference loop draws in software.
    fn run_dc_blocks<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        sinks: RunSinks<'_, impl FrameSink, impl AuxSink>,
        blocks: &mut DcBlockRunner,
        renderer: Option<&dyn FrameRenderer>,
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

fn vmu_slot(path: DevicePath) -> Option<(usize, usize)> {
    if path.port < PORTS
        && (1..=2).contains(&path.sockets[0])
        && path.sockets[1] == 0
        && path.sockets[2] == 0
    {
        Some((path.port as usize, usize::from(path.sockets[0] - 1)))
    } else {
        None
    }
}

/// One pass of the kernel. `run` takes the machine to the target of the pass
/// or to where `stop` holds.
fn run_dc_inner<X: Exec, F: FrameSink, A: AuxSink, S: FnMut(&Machine) -> bool>(
    system: &mut System<Dc>,
    exec: &mut X,
    target: Time,
    recovery: &mut Slot<Machine>,
    sinks: &mut RunSinks<'_, F, A>,
    stop: &mut S,
    run: impl FnOnce(
        &mut Machine,
        &mut Execution<'_, X>,
        &mut F,
        &mut S,
    ) -> Result<Time, (Time, RunFault)>,
) -> RunOutcome<<X::Obs as Observer>::Reason>
where
    X::Obs: Rewind,
{
    let from = system.cut();
    let Some(target) = Dc::normalize_target(system.machine(), target) else {
        return RunOutcome::InvalidTarget;
    };
    if DcTimebase.reference_bounds(from, target).is_none() {
        return RunOutcome::InvalidTarget;
    }
    if exec.stopping() {
        return RunOutcome::InvalidPolicy;
    }
    if let Err(error) = system
        .state()
        .canonical()
        .and_then(|()| recovery.check(system.state()))
    {
        return RunOutcome::StateError(error);
    }
    // At the published cut no device needs to run again. In particular
    // the debugger can stop before the very first instruction.
    if from == target
        || (system.machine().now() == from
            && !system.machine().processor().cpu.mid_step()
            && stop(system.machine()))
    {
        return RunOutcome::Reached(from);
    }
    if let Err(error) = system.save(recovery) {
        return RunOutcome::StateError(error);
    }
    let entry = RunMark::take(exec);
    let mut access = system.access(&owner::KEY);
    access.with_auxiliary(|machine| sinks.begin(machine));
    let mut pass = access.begin_pass();
    let mut execution = Execution::new_reference(exec, target, &TABLE);
    let fault = match run(pass.machine_mut(), &mut execution, sinks.frame, stop) {
        Ok(reached) => {
            pass.commit(reached);
            access.with_auxiliary(|machine| sinks.finish(machine, true));
            return RunOutcome::Reached(reached);
        }
        Err(fault) => fault,
    };
    drop(pass);
    let retained = access.retain_fault_prefix(exec, &TABLE, recovery, &entry, from, fault);
    let publish = matches!(&retained, Ok((cut, _)) if *cut != from);
    access.with_auxiliary(|machine| sinks.finish(machine, publish));
    match retained {
        Ok((cut, RunFault::UnknownHardware(evidence))) => {
            RunOutcome::UnknownHardware { cut, evidence }
        }
        Ok((cut, RunFault::Media(fault))) => RunOutcome::MediaFault { cut, fault },
        Err(error) => RunOutcome::StateError(error),
    }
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

    fn dc_set_vmu(&mut self, path: DevicePath, mount: VmuMount<'_>) -> Result<(), HostError> {
        self.dc_insert_vmu(path, [0; 32], mount)
    }

    fn dc_insert_vmu(
        &mut self,
        path: DevicePath,
        unit: [u8; 32],
        mount: VmuMount<'_>,
    ) -> Result<(), HostError> {
        let Some((port, socket)) = vmu_slot(path) else {
            return Err(HostError::Path);
        };
        let cut = self.cut().edge;
        self.access(&owner::KEY).admit(|machine| {
            machine
                .set_vmu_at(port, socket, cut, unit, mount)
                .map_err(HostError::from)
        })
    }

    fn dc_set_vmu_buttons(
        &mut self,
        path: DevicePath,
        buttons: VmuButtons,
    ) -> Result<(), HostError> {
        let Some((port, socket)) = vmu_slot(path) else {
            return Err(HostError::Path);
        };
        self.access(&owner::KEY).admit(|machine| {
            if machine.set_vmu_buttons(port, socket, buttons) {
                Ok(())
            } else {
                Err(HostError::Path)
            }
        })
    }

    fn dc_take_vmu_screens(&mut self, mut publish: impl FnMut(AuxScreenRef<'_>)) {
        self.access(&owner::KEY).with_auxiliary(|machine| {
            for (port, sockets) in machine.console.vmus.iter_mut().enumerate() {
                for (socket, slot) in sockets.iter_mut().enumerate() {
                    if let Some(unit) = slot
                        && let Some(screen) =
                            unit.take_screen_update(Console::vmu_path(port, socket))
                    {
                        publish(screen);
                    }
                }
            }
        });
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
        let sinks = RunSinks {
            frame: output,
            aux: None::<&mut ()>,
            traffic: None,
        };
        self.run_dc_with_sinks(exec, target, recovery, sinks)
    }

    fn run_dc_with_aux<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
        aux: &mut impl AuxSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        let sinks = RunSinks {
            frame: output,
            aux: Some(aux),
            traffic: None,
        };
        self.run_dc_with_sinks(exec, target, recovery, sinks)
    }

    fn run_dc_with_sinks<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        mut sinks: RunSinks<'_, impl FrameSink, impl AuxSink>,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        let mut stop = never_stop;
        run_dc_inner(self, exec, target, recovery, &mut sinks, &mut stop, execute)
    }

    fn run_dc_debug<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        mut sinks: RunSinks<'_, impl FrameSink, impl AuxSink>,
        stop: &mut impl FnMut(&Machine) -> bool,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        let from = self.cut();
        run_dc_inner(
            self,
            exec,
            target,
            recovery,
            &mut sinks,
            stop,
            |machine, exec, frame, stop| {
                let mut later = |machine: &Machine| machine.now() != from && stop(machine);
                execute(machine, exec, frame, &mut later)
            },
        )
    }

    fn run_dc_blocks<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        mut sinks: RunSinks<'_, impl FrameSink, impl AuxSink>,
        blocks: &mut DcBlockRunner,
        renderer: Option<&dyn FrameRenderer>,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        let watched = X::OBSERVED || <X::Obs as Observer>::ENABLED || X::STEPPED || X::COUNTED;
        if watched || sinks.traffic.is_some() {
            return self.run_dc_with_sinks(exec, target, recovery, sinks);
        }
        blocks.follow(self.history_stamp());
        let outcome = run_dc_inner(
            self,
            exec,
            target,
            recovery,
            &mut sinks,
            &mut never_stop,
            |machine, exec, frame, _| {
                let target = Time::dc(exec.target());
                blocks
                    .run_blocks(
                        machine,
                        target,
                        frame,
                        &mut Pass(exec, renderer),
                        &mut |_, _, _, _, _| None,
                        None,
                    )
                    .map(|()| target)
                    .map_err(|halt| run_fault(machine, halt))
            },
        );
        if matches!(outcome, RunOutcome::Reached(_)) {
            blocks.leave(self.history_stamp());
        }
        outcome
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
