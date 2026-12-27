// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: composition, power-on and host access at a
//! cut (lib.rs note 7).

use alloc::vec::Vec;
use core::num::NonZeroU64;

use top_bus::av::{Field, FieldWriter, FrameSink, Retain};
use top_core::{
    Composition, Exec, Execution, Inspect, MachineOwner, Observer, Resource, ResourceTable, Rewind,
    RuleMatch, RunOutcome, Slot, System, TableKind,
    run::{StopWorkspace, run_stoppable},
};
use top_cp1610::Registers;
use top_intv::{
    controller::Contacts,
    profile::{BoardProfile, LaunchError, VideoStandard},
};
use top_state::{
    Scratch, StateError, Synced,
    file::{self, Directory, LoadReport, MediaPolicy},
    xxh64,
};
use top_time::{DomainId, IntvTimebase, Time};

use crate::{
    Cartridge, EcsInput, Firmware, Machine, Units,
    debug::Stops,
    output::{self, Batches, FieldTarget},
    state::Scalars,
};

const _: () = {
    assert!(VideoStandard::Ntsc.ticks_per_second() == IntvTimebase::NTSC.ticks_per_second());
    assert!(VideoStandard::Ntsc.ticks_per_crystal() == IntvTimebase::NTSC.crystal_ticks());
    assert!(VideoStandard::Ntsc.ticks_per_cycle() == IntvTimebase::NTSC.machine_cycle());
    assert!(VideoStandard::Ntsc.ticks_per_line() == IntvTimebase::NTSC.line());
    assert!(VideoStandard::Ntsc.ticks_per_frame() == IntvTimebase::NTSC.frame());
    assert!(VideoStandard::Pal.ticks_per_second() == IntvTimebase::PAL.ticks_per_second());
    assert!(VideoStandard::Pal.ticks_per_crystal() == IntvTimebase::PAL.crystal_ticks());
    assert!(VideoStandard::Pal.ticks_per_cycle() == IntvTimebase::PAL.machine_cycle());
    assert!(VideoStandard::Pal.ticks_per_line() == IntvTimebase::PAL.line());
    assert!(VideoStandard::Pal.ticks_per_frame() == IntvTimebase::PAL.frame());
};

pub(crate) const fn domain(video: VideoStandard) -> DomainId {
    match video {
        VideoStandard::Ntsc => IntvTimebase::NTSC.domain(),
        VideoStandard::Pal => IntvTimebase::PAL.domain(),
    }
}

/// Room kept after the last cut, so that no tick of a machine cycle
/// overflows.
const MAX_CUT: u64 = u64::MAX - 0x40_0000;

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(
            seed,
            b"INTV CP1610/STIC/AY-3-8914, frame before sample before bus, revision 1",
        )
    });

/// Whether a cut leaves room for a machine cycle.
pub(crate) const fn valid_cut(video: VideoStandard, cut: Time) -> bool {
    cut.domain as u8 == domain(video) as u8 && cut.edge <= MAX_CUT
}

/// Why a console could not be powered on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerOnError {
    /// The board refused the launch.
    Launch(LaunchError),
    /// The kernel cannot represent the state.
    State(StateError),
}

impl Machine {
    /// The one static table of this board.
    #[must_use]
    pub const fn resource_table() -> &'static ResourceTable {
        &TABLE
    }

    /// Tick at which the next machine cycle begins.
    #[must_use]
    pub const fn now(&self) -> u64 {
        self.board().cycles() * self.board().profile().video.ticks_per_cycle()
    }
}

/// The static Intellivision composition.
pub struct Intellivision;

impl Intellivision {
    /// Powers a console on at tick zero, at the start of the reset sequence.
    ///
    /// # Errors
    /// Refuses a profile that cannot run yet, missing firmware and a state
    /// layout the kernel cannot represent.
    pub fn power_on(
        profile: BoardProfile,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        Self::power_on_with_units(
            profile,
            firmware,
            Units {
                cartridge,
                speech_rom: None,
            },
            instance,
        )
    }

    /// Powers a console on at tick zero with optional pass-through peripherals.
    ///
    /// # Errors
    /// Refuses a profile that cannot run yet, missing firmware and a state
    /// layout the kernel cannot represent.
    pub fn power_on_with_units(
        profile: BoardProfile,
        firmware: Firmware,
        units: Units,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        let machine =
            Machine::power_on_with_units(profile, firmware, units).map_err(PowerOnError::Launch)?;
        let identity = machine.identity();
        let mut synced = Synced::new(machine, instance, &identity).map_err(PowerOnError::State)?;
        synced.set_cut(Time {
            domain: domain(profile.video),
            edge: 0,
        });
        Ok(System::from_synced(synced))
    }

    /// A new console with the firmware, pass-through peripherals and cartridge
    /// of `system`, powered on at tick zero.
    ///
    /// # Errors
    /// See [`Self::power_on_with_units`].
    pub fn power_cycle(
        system: &System<Self>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        let board = system.machine().board();
        let mut fresh = Self::power_on_with_units(
            board.profile(),
            board.firmware().clone(),
            Units {
                cartridge: board.cartridge().map(Cartridge::replugged),
                speech_rom: board.voice().map(|voice| voice.rom().into()),
            },
            instance,
        )?;
        if let Some((input, _)) = board.ecs_input() {
            fresh.intv_connect_ecs(input).map_err(PowerOnError::State)?;
        }
        Ok(fresh)
    }
}

impl Composition for Intellivision {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Md;

    fn reference_domain(machine: &Machine) -> DomainId {
        domain(machine.board().profile().video)
    }

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    /// A cut is the first cycle start at or after the tick the host asks for.
    fn normalize_target(machine: &Machine, target: Time) -> Option<Time> {
        let video = machine.board().profile().video;
        if !valid_cut(video, target) {
            return None;
        }
        let cut = Time {
            domain: domain(video),
            edge: target.edge.next_multiple_of(video.ticks_per_cycle()),
        };
        valid_cut(video, cut).then_some(cut)
    }

    fn run<X: Exec>(machine: &mut Machine, exec: &mut Execution<'_, X>, _: u64) {
        machine.advance(exec, &mut ());
    }
}

/// Runs to an exclusive target and delivers the output of the interval.
fn run_with_output<X: Exec>(
    system: &mut System<Intellivision>,
    exec: &mut X,
    target: Time,
    recovery: &mut Slot<Machine>,
    sink: &mut impl FrameSink,
) -> RunOutcome<<X::Obs as Observer>::Reason>
where
    X::Obs: Rewind,
{
    let from = system.cut();
    let Some(target) = Intellivision::normalize_target(system.machine(), target)
        .filter(|target| target.edge >= from.edge)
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
    if from == target {
        return RunOutcome::Reached(from);
    }
    let video = system.machine().board().profile().video;
    let mut access = system.access(&owner::KEY);
    let mut pass = access.begin_pass();
    let mut run = Execution::new_reference(exec, target, &TABLE);
    let mut batches = Batches::new(sink, video);
    pass.machine_mut().advance(&mut run, &mut batches);
    batches.finish();
    pass.commit(target);
    RunOutcome::Reached(target)
}

mod owner {
    pub struct Key(());
    pub(super) const KEY: Key = Key(());
}

impl MachineOwner for Intellivision {
    type Key = owner::Key;
}

/// Host access to an Intellivision system at its published cut.
pub trait IntellivisionExt {
    /// Sets the closed contacts of a hand controller. Ports 0 and 1 are
    /// the console's left and right controllers, 2 and 3 the ECS pair.
    ///
    /// # Errors
    /// Refuses another controller number, contacts that do not exist and a
    /// provisional machine.
    fn intv_set_controller(
        &mut self,
        controller: usize,
        contacts: Contacts,
    ) -> Result<(), StateError>;

    /// Connects the ECS controller pair or one keyboard at the current cut.
    ///
    /// # Errors
    /// Refuses a missing ECS or a provisional machine.
    fn intv_connect_ecs(&mut self, input: EcsInput) -> Result<(), StateError>;

    /// Replaces the held keyboard contacts, one bit per matrix position.
    ///
    /// # Errors
    /// Refuses a missing keyboard, unwired contacts or a provisional machine.
    fn intv_set_ecs_keys(&mut self, keys: u64) -> Result<(), StateError>;

    /// The reset button.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn intv_reset(&mut self) -> Result<(), StateError>;

    /// Runs to the first machine cycle at or after `target` and delivers the
    /// picture and sound of the interval (lib.rs notes 9 and 10). An observer
    /// sees the events of [`crate::debug`], and cannot stop the run.
    fn run_intv_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        sink: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Runs to the first machine cycle at or after `target`, or to an earlier
    /// stop that the observer asks for, and delivers the picture and sound of
    /// the interval that is kept ([`crate::debug`]).
    fn run_intv_stoppable<O, R, S>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        workspace: StopWorkspace<'_, Machine>,
        sink: &mut S,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        S: Retain;

    /// Replaces the processor's registers, for a debugger. Refused inside an
    /// instruction, which has its own copies of them.
    ///
    /// # Errors
    /// Refuses a machine that is not between two instructions, flag bits the
    /// processor does not have and a provisional machine.
    fn intv_edit_registers(&mut self, registers: &Registers) -> Result<(), StateError>;

    /// Writes words of RAM by bus address, without a bus access. A narrower
    /// memory keeps the low bits.
    ///
    /// # Errors
    /// Refuses the whole list when an address has no RAM, and a provisional
    /// machine.
    fn intv_write_ram(&mut self, writes: &[(u16, u16)]) -> Result<(), StateError>;

    /// Index of the next frame of the 48 kHz grid.
    fn intv_audio_position(&self) -> u64;

    /// The interval from the cut to the next field boundary. None when no
    /// representable boundary is left.
    fn intv_field_target(&self) -> Option<FieldTarget>;

    /// The field a writer captured over the runs since `field` was taken.
    /// None before the machine reached its target.
    fn intv_finish_field<'a>(
        &self,
        field: FieldTarget,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>>;

    /// Buffer length and directory entries of a state file.
    ///
    /// # Errors
    /// Returns the file codec's capacity or layout error.
    fn intv_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// Writes a state file and returns its length.
    ///
    /// # Errors
    /// Refuses a short buffer or a provisional machine.
    fn intv_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error>;

    /// Replaces the machine's state with a state file.
    ///
    /// # Errors
    /// Refuses an incompatible or invalid state and leaves the machine alone.
    fn intv_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;
}

impl IntellivisionExt for System<Intellivision> {
    fn intv_set_controller(
        &mut self,
        controller: usize,
        contacts: Contacts,
    ) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            let port = machine
                .board_mut()
                .controller_mut(controller)
                .filter(|_| contacts.is_valid())
                .ok_or(StateError::InvalidScalar)?;
            *port = contacts;
            Ok(())
        })
    }

    fn intv_connect_ecs(&mut self, input: EcsInput) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            let ecs = machine
                .board_mut()
                .ecs_mut()
                .ok_or(StateError::InvalidScalar)?;
            ecs.unit.connect(input);
            Ok(())
        })
    }

    fn intv_set_ecs_keys(&mut self, keys: u64) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            let ecs = machine
                .board_mut()
                .ecs_mut()
                .ok_or(StateError::InvalidScalar)?;
            if ecs.unit.input == EcsInput::Controllers || keys & !ecs.unit.input.key_mask() != 0 {
                return Err(StateError::InvalidScalar);
            }
            ecs.unit.keys = keys;
            Ok(())
        })
    }

    fn intv_reset(&mut self) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.reset();
            Ok(())
        })
    }

    fn run_intv_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        sink: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        run_with_output(self, exec, target, recovery, sink)
    }

    fn run_intv_stoppable<O, R, S>(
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
        let Some(target) = Intellivision::normalize_target(self.machine(), target) else {
            return RunOutcome::InvalidTarget;
        };
        let mut stops = Stops { sink };
        run_stoppable(self, &owner::KEY, inspect, target, workspace, &mut stops)
    }

    fn intv_edit_registers(&mut self, registers: &Registers) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            if !machine.between_instructions() {
                return Err(StateError::InvalidScalar);
            }
            let mut state = machine.cpu().snapshot();
            state.registers = *registers;
            machine.restore_cpu(&state)
        })
    }

    fn intv_write_ram(&mut self, writes: &[(u16, u16)]) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            let board = machine.board_mut();
            if !writes.iter().all(|&(address, _)| board.is_ram(address)) {
                return Err(StateError::InvalidScalar);
            }
            for &(address, data) in writes {
                board.poke(address, data);
            }
            Ok(())
        })
    }

    fn intv_audio_position(&self) -> u64 {
        self.machine().board().mixer().index()
    }

    fn intv_field_target(&self) -> Option<FieldTarget> {
        output::field_target(self)
    }

    fn intv_finish_field<'a>(
        &self,
        field: FieldTarget,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>> {
        output::finish_field(self, field, writer)
    }

    fn intv_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .params()
            .with_file_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn intv_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error> {
        self.machine()
            .params()
            .with_file_identity(|id| file::encode(self.state(), id, output, scratch))
    }

    fn intv_load_file(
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

#[cfg(test)]
#[path = "run_tests.rs"]
pub(crate) mod tests;
