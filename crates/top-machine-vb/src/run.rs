// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: composition, power-on and host access at a cut
//! (behaviour 6 of the crate header).

use alloc::{boxed::Box, vec::Vec};
use core::{fmt, num::NonZeroU64};

use top_bus::{
    Observer,
    av::{Field, FrameSink, Retain, ViewSet, ViewWriter},
};
use top_cart::vb::{Pak, PakError};
use top_core::{
    Composition, Exec, Execution, Inspect, MachineOwner, Resource, ResourceTable, Rewind,
    RuleMatch, RunOutcome, System, TableKind,
    run::{StopWorkspace, run_stoppable},
};
use top_state::{
    Scratch, Slot, StateError, Synced,
    file::{self, Directory, LoadReport, MediaPolicy},
    xxh64,
};
use top_time::{DomainId, PcfxTimebase, Time};
use top_v810::Event;

use crate::{
    bus::PAK_RAM,
    debug::{NvcCpu, Stops},
    machine::{Machine, Output},
    output::{self, Batches, FrameTarget, Tap},
    state::Scalars,
};

/// Reference ticks of one processor clock (ADR-0046 section 2).
pub const CLOCK: u64 = PcfxTimebase::RATE / 20_000_000;

/// Room kept after the last cut, so that no step overflows.
const MAX_CUT: u64 = PcfxTimebase::HORIZON - 0x40_0000;

const CPU: usize = 0;

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(seed, b"VBOY NVC/VIP/VSU, no wait states, revision 1")
    });

/// Whether a cut leaves room for another step.
pub(crate) const fn valid_cut(cut: Time) -> bool {
    matches!(cut.domain, DomainId::Pcfx) && cut.edge <= MAX_CUT
}

impl Machine {
    /// The one static table of this board.
    #[must_use]
    pub const fn resource_table() -> &'static ResourceTable {
        &TABLE
    }

    /// Runs to the target of the pass, which a stop brings forward. A step moves the clock by one at most
    /// while no beat waits ([`crate::bus::wait_clocks`]), so the run ends on
    /// the target.
    pub(crate) fn advance<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        output: &mut impl Output,
    ) {
        if !X::OBSERVED && !X::COUNTED {
            self.advance_fast(exec.target() / CLOCK, output);
            return;
        }
        while self.clock() * CLOCK < exec.target() {
            let event = self.probed_step(exec, output);
            exec.count(|counters| {
                let cpu = &mut counters.masters[CPU];
                cpu.steps += 1;
                cpu.cycles += u64::from(matches!(event, Event::Clock | Event::Halted(_)));
            });
        }
    }
}

/// Why a console does not start.
#[derive(Debug)]
pub enum LaunchError {
    Pak(PakError),
    State(StateError),
}

impl fmt::Display for LaunchError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pak(error) => error.fmt(out),
            Self::State(error) => write!(out, "state layout: {error:?}"),
        }
    }
}

impl core::error::Error for LaunchError {}

/// The static Virtual Boy composition.
pub struct VirtualBoy;

impl VirtualBoy {
    /// A frame has a picture for each eye (ADR-0063 section 2).
    pub const VIEWS: ViewSet = ViewSet::StereoPair;

    /// Power a console on at tick zero, with a pak of this ROM image.
    /// `ram_bytes` is the size of its battery RAM, or `None` when the image
    /// is not identified ([`Pak::new`]).
    ///
    /// # Errors
    /// Refuses an image no pak can hold, or a state layout the kernel cannot
    /// represent.
    pub fn power_on(
        rom: Box<[u8]>,
        ram_bytes: Option<usize>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, LaunchError> {
        let pak = Pak::new(rom, ram_bytes, PAK_RAM).map_err(LaunchError::Pak)?;
        Self::start(pak, instance)
    }

    /// As [`Self::power_on`], with the battery RAM a save file holds.
    ///
    /// # Errors
    /// Also refuses a file that is not as long as the RAM.
    pub fn power_on_saved(
        rom: Box<[u8]>,
        ram_bytes: Option<usize>,
        saved: &[u8],
        instance: NonZeroU64,
    ) -> Result<System<Self>, LaunchError> {
        let mut pak = Pak::new(rom, ram_bytes, PAK_RAM).map_err(LaunchError::Pak)?;
        pak.load_ram(saved).map_err(LaunchError::Pak)?;
        Self::start(pak, instance)
    }

    /// Switch the console off and on with the pak left in. The battery RAM
    /// keeps its contents.
    ///
    /// # Errors
    /// See [`Self::power_on`].
    pub fn power_cycle(
        system: &System<Self>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, LaunchError> {
        Self::start(system.machine().parts().pak.replugged(), instance)
    }

    fn start(pak: Pak, instance: NonZeroU64) -> Result<System<Self>, LaunchError> {
        let machine = Machine::new(pak);
        let identity = machine.identity();
        let mut synced = Synced::new(machine, instance, &identity).map_err(LaunchError::State)?;
        synced.set_cut(Time::pcfx(0));
        Ok(System::from_synced(synced))
    }
}

impl Composition for VirtualBoy {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Pcfx;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    /// A cut is the first processor clock at or after the tick the host asks
    /// for, before anything the processor does at that clock.
    fn normalize_target(_: &Machine, target: Time) -> Option<Time> {
        if !valid_cut(target) {
            return None;
        }
        let cut = Time::pcfx(target.edge.next_multiple_of(CLOCK));
        valid_cut(cut).then_some(cut)
    }

    fn run<X: Exec>(machine: &mut Machine, exec: &mut Execution<'_, X>, _: u64) {
        machine.advance(exec, &mut ());
    }
}

/// Runs to a target and delivers the output of the interval.
fn run_with_output<X: Exec>(
    system: &mut System<VirtualBoy>,
    exec: &mut X,
    target: Time,
    recovery: &mut Slot<Machine>,
    output: &mut impl FrameSink,
    tap: &mut impl Tap,
) -> RunOutcome<<X::Obs as Observer>::Reason>
where
    X::Obs: Rewind,
{
    let from = system.cut();
    let target = match VirtualBoy::normalize_target(system.machine(), target) {
        Some(target) if target.edge >= from.edge => target,
        _ => return RunOutcome::InvalidTarget,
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
    if from == target {
        return RunOutcome::Reached(from);
    }
    let mut access = system.access(&owner::KEY);
    let mut pass = access.begin_pass();
    let mut run = Execution::new_reference(exec, target, &TABLE);
    let mut batches = Batches::new(output, tap);
    pass.machine_mut().advance(&mut run, &mut batches);
    batches.finish();
    let cut = Time::pcfx(run.stop_at());
    pass.commit(cut);
    RunOutcome::Reached(cut)
}

mod owner {
    pub struct Key(());
    pub(super) const KEY: Key = Key(());
}

impl MachineOwner for VirtualBoy {
    type Key = owner::Key;
}

/// Host access to a Virtual Boy system at its published cut.
pub trait VirtualBoyExt {
    /// Sets the buttons held from now on (`top_vb::pad::button`).
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn vb_set_buttons(&mut self, held: u16) -> Result<(), StateError>;

    /// The reset line of the processor and the board units.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn vb_reset(&mut self) -> Result<(), StateError>;

    /// Runs to the first cut at or after `target` and delivers the picture
    /// and the sound of the interval (behaviours 8 and 9). An observer sees
    /// the events of [`crate::debug`], and cannot stop the run.
    fn run_vb_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// As [`Self::run_vb_with_output`], and tells `tap` what drew the picture
    /// (behaviour 10). The machine ends in the same state.
    fn run_vb_tapped<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
        tap: &mut impl Tap,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Runs to the first cut at or after `target` or to an earlier stop that
    /// the observer asks for, and delivers the picture and the sound of the
    /// interval that is kept ([`crate::debug`]).
    fn run_vb_stoppable<O, R, S>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        workspace: StopWorkspace<'_, Machine>,
        output: &mut S,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        S: Retain;

    /// Changes the processor for a debugger. `edit` gets the settled one
    /// ([`Machine::settled`]) and returns whether to keep it. It may run twice.
    ///
    /// # Errors
    /// Refuses a provisional machine, and what `edit` refuses.
    fn vb_edit_cpu(&mut self, edit: impl Fn(&mut NvcCpu) -> bool) -> Result<(), StateError>;

    /// Changes stored bytes from a processor address on, without a bus
    /// access. Either all of them are in memory that can be written (the
    /// video, work and battery RAM) or none changes.
    ///
    /// # Errors
    /// Refuses a provisional machine and other addresses.
    fn vb_edit_memory(&mut self, address: u32, bytes: &[u8]) -> Result<(), StateError>;

    /// The interval from the cut to the next display frame, or `None` at the
    /// end of the time grid.
    fn vb_frame_target(&self) -> Option<FrameTarget>;

    /// Index of the frame of the 48 kHz grid that is open at the cut.
    fn vb_audio_position(&self) -> u64;

    /// Closes the frame that [`Self::vb_frame_target`] opened: the left and
    /// the right view. `None` if the machine is not at its target.
    fn vb_finish_frame<'a>(
        &self,
        frame: FrameTarget,
        writer: ViewWriter<'a, 2>,
    ) -> Option<[Field<'a>; 2]>;

    /// Buffer length and directory entries of a state file.
    ///
    /// # Errors
    /// Returns the file codec's capacity or layout error.
    fn vb_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// Write a state file and return its length.
    ///
    /// # Errors
    /// Refuses a short buffer or a provisional machine.
    fn vb_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error>;

    /// Replace the machine's state with a state file.
    ///
    /// # Errors
    /// Refuses an incompatible or invalid state and leaves the machine alone.
    fn vb_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;
}

impl VirtualBoyExt for System<VirtualBoy> {
    fn vb_set_buttons(&mut self, held: u16) -> Result<(), StateError> {
        let mut access = self.access(&owner::KEY);
        access.canonical()?;
        // A level the host holds, so a debugger still resumes from its stop.
        access.drive(|machine| machine.set_buttons(held));
        Ok(())
    }

    fn vb_reset(&mut self) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.reset();
            Ok(())
        })
    }

    fn run_vb_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        run_with_output(self, exec, target, recovery, output, &mut ())
    }

    fn run_vb_tapped<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
        tap: &mut impl Tap,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        run_with_output(self, exec, target, recovery, output, tap)
    }

    fn run_vb_stoppable<O, R, S>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        workspace: StopWorkspace<'_, Machine>,
        output: &mut S,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        S: Retain,
    {
        let Some(target) = VirtualBoy::normalize_target(self.machine(), target) else {
            return RunOutcome::InvalidTarget;
        };
        run_stoppable(
            self,
            &owner::KEY,
            inspect,
            target,
            workspace,
            &mut Stops { output },
        )
    }

    fn vb_edit_cpu(&mut self, edit: impl Fn(&mut NvcCpu) -> bool) -> Result<(), StateError> {
        // Ask first, so that a refusal changes nothing.
        if !edit(&mut self.machine().settled_cpu()) {
            return Err(StateError::InvalidScalar);
        }
        self.access(&owner::KEY).edit(|machine| {
            machine.finish_writes();
            let mut cpu = machine.settled_cpu();
            if !edit(&mut cpu) {
                return Err(StateError::InvalidScalar);
            }
            machine.cpu = cpu;
            Ok(((), true))
        })
    }

    fn vb_edit_memory(&mut self, address: u32, bytes: &[u8]) -> Result<(), StateError> {
        let addresses = |bytes| (0..).map(|index| address.wrapping_add(index)).zip(bytes);
        self.access(&owner::KEY).edit(|machine| {
            if !addresses(bytes).all(|(address, _)| machine.writable(address)) {
                return Err(StateError::InvalidScalar);
            }
            machine.finish_writes();
            for (address, &value) in addresses(bytes) {
                machine.parts.write_byte(address, value);
            }
            Ok(((), true))
        })
    }

    fn vb_frame_target(&self) -> Option<FrameTarget> {
        output::frame_target(self)
    }

    fn vb_audio_position(&self) -> u64 {
        output::sound_index(self.machine().clock())
    }

    fn vb_finish_frame<'a>(
        &self,
        frame: FrameTarget,
        writer: ViewWriter<'a, 2>,
    ) -> Option<[Field<'a>; 2]> {
        output::finish_frame(self, frame, writer)
    }

    fn vb_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn vb_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::encode(self.state(), id, output, scratch))
    }

    fn vb_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error> {
        let params = self.machine().params.clone();
        params.with_file_identity(|id| {
            self.access(&owner::KEY).replace_state(|state| {
                file::decode(state, id, input, scratch, directory, MediaPolicy::Require)
            })
        })
    }
}
