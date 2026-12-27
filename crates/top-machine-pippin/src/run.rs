// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: composition, power on and host access at a cut.

use alloc::vec::Vec;
use core::{fmt, num::NonZeroU64};

use top_bus::av::{Field, FieldWriter, FrameSink};
use top_core::{
    Composition, Exec, Execution, MachineOwner, Observer, Resource, ResourceTable, Rewind,
    RunFault, RunOutcome, System, TableKind, run::RunMark,
};
use top_cuda::Kept;
use top_disc::{Lid, LidAction};
use top_state::{
    MemBlock, Scratch, Slot, StateError, Synced,
    file::{self, Directory, LoadReport, MediaPolicy},
    xxh64,
};
use top_time::{DomainId, PippinTimebase, Time};

use crate::{
    applejack::{Input, Unit},
    disc::TrayError,
    machine::{BuildError, Launch, Machine, Stop},
    observe::{BusEvent, History, ignore},
    output,
    reach::Refused,
    state::Scalars,
};

/// The processor, the only master.
const CPU: u8 = 0;

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(seed, b"PIPN PowerPC 603, tie revision 1")
    });

/// The static Pippin composition.
pub struct Pippin;

/// Construction failed before the machine reached its first edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerOnError {
    Build(BuildError),
    State(StateError),
}

impl fmt::Display for PowerOnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Build(error) => error.fmt(f),
            Self::State(error) => write!(f, "the machine cannot start: {error:?}"),
        }
    }
}

impl core::error::Error for PowerOnError {}

impl Pippin {
    /// Powers a console on at tick zero. The caller has identified the ROM
    /// image.
    ///
    /// # Errors
    /// As [`Machine::new`], or a state layout the kernel cannot represent.
    pub fn power_on(
        launch: Launch<'_>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        let machine = Machine::new(launch).map_err(PowerOnError::Build)?;
        let identity = machine.identity();
        let mut synced = Synced::new(machine, instance, &identity).map_err(PowerOnError::State)?;
        synced.set_cut(Time::pippin(0));
        Ok(System::from_synced(synced))
    }
}

fn never_stop(_: &Machine) -> bool {
    false
}

/// Runs the machine to the exclusive target of the pass. The plain
/// entries specialize the boundary predicate away.
fn execute<X: Exec, const FIELD: bool>(
    machine: &mut Machine,
    exec: &mut Execution<'_, X>,
    sink: &mut impl FrameSink,
    record: &mut impl FnMut(BusEvent),
    stop: &mut impl FnMut(&Machine) -> bool,
) -> Result<Time, (Time, RunFault)> {
    let mut target = exec.target();
    machine.board.picture.wanted = sink.wants_pixels();
    let mut result = Ok(());
    // Start of the last part that has run, up to which every device has come:
    // a later part starts with the events since then. The first part has none.
    let mut start = Time::pippin(0);
    loop {
        let now = machine.now();
        // A part can take the processor past the cut. Check the devices
        // before the first part too, even if the CPU is past the limit.
        // The guest can start or retime the raster in any later part.
        let board = &machine.board;
        if FIELD
            && board.beam.line_ends_by(now.edge)
            && let Some(end) = board.beam.frame_end(board.generator.clock())
            && end <= now.edge
        {
            target = target.min(end.next_multiple_of(PippinTimebase::CORE_CLOCK));
        }
        if now.edge >= target {
            break;
        }
        if stop(machine) {
            target = now.edge;
            break;
        }
        match machine.advance_with(record) {
            Ok(()) => start = now,
            Err(Stop::Disc(fault)) => {
                result = Err((start, RunFault::Media(fault)));
                break;
            }
            Err(Stop::Refused(refused)) => {
                let evidence = refused.refusal.evidence();
                result = Err((machine.now(), RunFault::UnknownHardware(evidence)));
                break;
            }
            Err(Stop::Horizon) => unreachable!("a target is before the end of emulated time"),
        }
        exec.count(|counters| counters.masters[usize::from(CPU)].steps += 1);
        exec.note_commit(CPU, machine.now().edge);
        machine.board.picture.deliver(sink);
        machine.board.sound.deliver(sink, false);
    }
    if result.is_ok() {
        if let Err(fault) = machine.settle(target) {
            machine.board.picture.drop_lines();
            result = Err((start, RunFault::Media(fault)));
        }
    }
    let end = result.as_ref().map_or_else(|(at, _)| at.edge, |()| target);
    machine.board.sound.finish(end);
    machine.board.picture.deliver(sink);
    machine.board.sound.deliver(sink, true);
    machine.board.picture.wanted = false;
    result.map(|()| Time::pippin(target))
}

impl Composition for Pippin {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Pippin;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    /// An access to a unit that is not modelled stops the run.
    fn device_can_stop(_: &Machine) -> bool {
        true
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    /// The next core clock, where a part can start (ADR-0058 §4).
    fn normalize_target(_: &Machine, target: Time) -> Option<Time> {
        let edge = target
            .edge
            .checked_next_multiple_of(PippinTimebase::CORE_CLOCK)?;
        Some(Time { edge, ..target })
    }

    fn reference_bounds(_: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        PippinTimebase.reference_bounds(from, target)
    }

    fn run_interval<X: Exec>(
        machine: &mut Machine,
        exec: &mut Execution<'_, X>,
        _: u64,
        _: Time,
    ) -> Result<(), (Time, RunFault)> {
        execute::<_, false>(machine, exec, &mut (), &mut ignore, &mut never_stop).map(|_| ())
    }

    fn run<X: Exec>(_: &mut Machine, _: &mut Execution<'_, X>, _: u64) {
        unreachable!("this composition runs through run_interval")
    }
}

pub(crate) mod owner {
    pub struct Key(());
    pub(crate) const KEY: Key = Key(());
}

impl MachineOwner for Pippin {
    type Key = owner::Key;
}

impl Machine {
    /// The one static table of this board.
    #[must_use]
    pub const fn resource_table() -> &'static ResourceTable {
        &TABLE
    }
}

/// Host access to a Pippin system at its published cut.
pub trait PippinExt {
    /// Presses the reset button (crate note 9) and tells `output` that the
    /// picture starts again.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn pippin_reset(&mut self, output: &mut impl FrameSink) -> Result<(), StateError>;

    /// Runs to the exclusive target, rounded up to a core clock, and gives
    /// the picture and the sound to `output` (crate notes 12 to 14 and 27 to
    /// 29). After a refusal it has what came before the refused part.
    fn run_pippin_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// As [`Self::run_pippin_with_output`], appending the physical bus events
    /// before the published cut in completion order (see [`crate::observe`]).
    /// Use short intervals and drain the buffer between runs to bound memory.
    fn run_pippin_observed<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
        events: &mut Vec<BusEvent>,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Runs as [`Self::run_pippin_with_output`], stopping earlier at the
    /// first frame end even if the guest turned on or changed the raster.
    /// The limit also bounds a run without a video signal.
    fn run_pippin_field(
        &mut self,
        limit: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<core::convert::Infallible>;

    /// Like [`Self::run_pippin_field`], with an earlier exclusive target
    /// when the debugger selects a processor boundary. The predicate is
    /// evaluated before the next round of DMA and interrupt sampling.
    /// Only a successful `Reached` publishes that stop. Device and media
    /// faults take precedence during settlement.
    fn run_pippin_debug(
        &mut self,
        limit: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
        stop: &mut impl FnMut(&Machine) -> bool,
    ) -> RunOutcome<core::convert::Infallible>;

    /// Append the events since the previous call to the debugger history.
    /// Pass `None` to discard speculative execution or replay.
    fn pippin_finish_trace(&mut self, retained: Option<&mut History>);

    /// The cut at which the present frame ends if the program leaves the
    /// video controller alone. `None` while the output is off and at the end
    /// of emulated time.
    fn pippin_field_candidate(&self) -> Option<Time>;

    /// Frames that have ended since power on.
    fn pippin_fields_completed(&self) -> u64;

    /// The frame that ended last, with the lines that `writer` has captured
    /// since the one before it ended. `None` before the first has ended, and
    /// after the output starts again until the next one has.
    fn pippin_finish_field<'a>(&self, writer: FieldWriter<'a>) -> Option<Field<'a>>;

    /// Whether the program has switched the console off (crate note 22). The
    /// reset button starts it again.
    fn pippin_is_off(&self) -> bool;

    /// What the battery keeps now.
    fn pippin_kept(&self) -> Kept;

    /// The flash storage in the order of the chip, as [`Launch::flash`] takes
    /// it.
    fn pippin_flash(&self) -> &MemBlock;

    /// Times that the program set the clock (ADR-0069 K3).
    fn pippin_date_writes(&self) -> u64;

    /// Plugs a unit into a controller port, by index from 0, or takes it out
    /// (crate note 20). A unit of the same kind stays as it is. Returns
    /// `false` for a port that does not exist.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn pippin_plug(&mut self, port: usize, unit: Unit) -> Result<bool, StateError>;

    /// Gives the `AppleJack` in a port the switches that are held from now on, and
    /// the motion since the last call. Returns `false` for a port without a
    /// controller of that kind.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn pippin_input(&mut self, port: usize, input: Input) -> Result<bool, StateError>;

    /// Update the keyboard contacts by ADB code. Returns `false` for a
    /// missing keyboard or if the whole change does not fit.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn pippin_keys(&mut self, port: usize, down: [u64; 2]) -> Result<bool, StateError>;

    /// Give a mouse its button and relative counts. Returns `false` for a
    /// port without a mouse.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn pippin_mouse(
        &mut self,
        port: usize,
        pressed: bool,
        right: i32,
        down: i32,
    ) -> Result<bool, StateError>;

    /// The tray of the drive and the disc on it.
    fn pippin_tray(&self) -> Lid;

    /// Does one thing to the tray or the disc on it (crate note 26).
    ///
    /// # Errors
    /// Refuses a provisional machine. The inner error is a refusal of the
    /// tray, which leaves the machine as it is.
    fn pippin_move_tray(&mut self, action: LidAction) -> Result<Result<(), TrayError>, StateError>;

    /// The unit, the address and the program behind a run that ended with
    /// `UnknownHardware` at this cut.
    fn pippin_refused(&self) -> Option<Refused>;

    /// Buffer length and directory entries of a state file.
    ///
    /// # Errors
    /// Returns the file codec's capacity or layout error.
    fn pippin_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// Writes a state file and returns its length.
    ///
    /// # Errors
    /// Refuses a short buffer or a provisional machine.
    fn pippin_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error>;

    /// Replaces the machine's state with a state file.
    ///
    /// # Errors
    /// Refuses an incompatible or invalid state and leaves the machine
    /// alone.
    fn pippin_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;
}

impl PippinExt for System<Pippin> {
    fn pippin_reset(&mut self, output: &mut impl FrameSink) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.reset();
            Ok(())
        })?;
        output.field_restart(self.machine().now().edge);
        Ok(())
    }

    fn run_pippin_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        run_output::<_, false>(self, exec, target, recovery, output, ignore, never_stop)
    }

    fn run_pippin_observed<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
        events: &mut Vec<BusEvent>,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        let start = events.len();
        let outcome = run_output::<_, false>(
            self,
            exec,
            target,
            recovery,
            output,
            |event| events.push(event),
            never_stop,
        );
        // Fault recovery replays without this sink and can shorten the
        // prefix again. Keep only the original events before the final cut.
        match &outcome {
            RunOutcome::Reached(_) => {}
            RunOutcome::UnknownHardware { cut, .. } | RunOutcome::MediaFault { cut, .. } => {
                let kept = events[start..].partition_point(|event| event.at.edge < cut.edge);
                events.truncate(start + kept);
            }
            _ => events.truncate(start),
        }
        outcome
    }

    fn run_pippin_field(
        &mut self,
        limit: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<core::convert::Infallible> {
        run_output::<_, true>(
            self,
            &mut top_core::Play,
            limit,
            recovery,
            output,
            ignore,
            never_stop,
        )
    }

    fn run_pippin_debug(
        &mut self,
        limit: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
        stop: &mut impl FnMut(&Machine) -> bool,
    ) -> RunOutcome<core::convert::Infallible> {
        run_output::<_, true>(
            self,
            &mut top_core::Play,
            limit,
            recovery,
            output,
            ignore,
            |m| m.cpu().at_boundary() && stop(m),
        )
    }

    fn pippin_finish_trace(&mut self, retained: Option<&mut History>) {
        self.access(&owner::KEY)
            .with_auxiliary(|machine| machine.board.history.finish(retained));
    }

    fn pippin_field_candidate(&self) -> Option<Time> {
        output::field_candidate(self)
    }

    fn pippin_fields_completed(&self) -> u64 {
        self.machine().board.beam.fields()
    }

    fn pippin_finish_field<'a>(&self, writer: FieldWriter<'a>) -> Option<Field<'a>> {
        output::finish_field(self, writer)
    }

    fn pippin_is_off(&self) -> bool {
        self.machine().board.desktop.is_off()
    }

    fn pippin_kept(&self) -> Kept {
        self.machine().board.desktop.cuda().kept()
    }

    fn pippin_flash(&self) -> &MemBlock {
        self.machine().board.flash.chip().array()
    }

    fn pippin_date_writes(&self) -> u64 {
        self.machine().board.desktop.cuda().date_writes()
    }

    fn pippin_plug(&mut self, port: usize, unit: Unit) -> Result<bool, StateError> {
        self.access(&owner::KEY)
            .admit(|machine| Ok(machine.board.desktop.ports.plug(port, unit)))
    }

    fn pippin_input(&mut self, port: usize, input: Input) -> Result<bool, StateError> {
        self.access(&owner::KEY)
            .admit(|machine| Ok(machine.board.desktop.ports.input(port, input)))
    }

    fn pippin_keys(&mut self, port: usize, down: [u64; 2]) -> Result<bool, StateError> {
        self.access(&owner::KEY)
            .admit(|machine| Ok(machine.board.desktop.ports.set_keys(port, down)))
    }

    fn pippin_mouse(
        &mut self,
        port: usize,
        pressed: bool,
        right: i32,
        down: i32,
    ) -> Result<bool, StateError> {
        self.access(&owner::KEY).admit(|machine| {
            Ok(machine
                .board
                .desktop
                .ports
                .mouse(port, pressed, right, down))
        })
    }

    fn pippin_tray(&self) -> Lid {
        self.machine().board.disc.tray()
    }

    fn pippin_move_tray(&mut self, action: LidAction) -> Result<Result<(), TrayError>, StateError> {
        self.access(&owner::KEY)
            .admit(|machine| Ok(machine.board.move_tray(action)))
    }

    fn pippin_refused(&self) -> Option<Refused> {
        self.machine().refused()
    }

    fn pippin_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn pippin_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::encode(self.state(), id, output, scratch))
    }

    fn pippin_load_file(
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
}

fn run_output<X: Exec, const FIELD: bool>(
    system: &mut System<Pippin>,
    exec: &mut X,
    target: Time,
    recovery: &mut Slot<Machine>,
    output: &mut impl FrameSink,
    mut record: impl FnMut(BusEvent),
    mut stop: impl FnMut(&Machine) -> bool,
) -> RunOutcome<<X::Obs as Observer>::Reason>
where
    X::Obs: Rewind,
{
    let from = system.cut();
    let Some(target) = Pippin::normalize_target(system.machine(), target)
        .filter(|target| PippinTimebase.reference_bounds(from, *target).is_some())
    else {
        return RunOutcome::InvalidTarget;
    };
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
    if from == target || (system.machine().now() == from && stop(system.machine())) {
        return RunOutcome::Reached(from);
    }
    if let Err(error) = system.save(recovery) {
        return RunOutcome::StateError(error);
    }
    let entry = RunMark::take(exec);
    let mut access = system.access(&owner::KEY);
    let mut pass = access.begin_pass();
    let mut run = Execution::new_reference(exec, target, &TABLE);
    let mut later = |m: &Machine| m.now() != from && stop(m);
    match execute::<_, FIELD>(
        pass.machine_mut(),
        &mut run,
        output,
        &mut record,
        &mut later,
    ) {
        Ok(target) => {
            pass.commit(target);
            RunOutcome::Reached(target)
        }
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
