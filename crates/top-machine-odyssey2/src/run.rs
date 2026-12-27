// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: composition, power-on and host access at a
//! cut (note 6 of the crate header).

use alloc::{boxed::Box, vec::Vec};
use core::num::NonZeroU64;

use top_bus::{
    Observer,
    av::{Field, FieldWriter, FrameSink, Retain},
};
use top_core::{
    Composition, Exec, Execution, Inspect, MachineOwner, Resource, ResourceTable, Rewind,
    RuleMatch, RunOutcome, System, TableKind,
    run::{StopWorkspace, run_stoppable},
};
use top_mcs48::Registers;
use top_state::{
    Scratch, Slot, StateError, Synced,
    file::{self, Directory, LoadReport, MediaPolicy},
    xxh64,
};
use top_time::{DomainId, Time};

use crate::{
    CartridgePort, CharacterRom, FieldTarget, Firmware, Key, Machine, Model, PlusKey, PlusModel,
    Sink,
    debug::Stops,
    ef934x,
    machine::timebase,
    output::{self, Batches},
    state::Scalars,
};

/// Last cut. The sound path counts up to 44 parts per tick (note 8), and
/// room is kept for a machine cycle.
const MAX_CUT: u64 = u64::MAX / 44 - 0x40_0000;

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(seed, b"ODY2 8048/8244, strobe before sample, revision 1")
    });

/// Whether a cut leaves room for a machine cycle.
pub(crate) const fn valid_cut(cut: Time) -> bool {
    matches!(cut.domain, DomainId::Odyssey2) && cut.edge <= MAX_CUT
}

/// Drops the picture and the sound.
pub(crate) struct Discard;

impl Sink for Discard {
    fn half_dot(&mut self, _: u64, _: u16, _: u16, _: Option<u8>) {}
}

impl Machine {
    /// The one static table of this board.
    #[must_use]
    pub const fn resource_table() -> &'static ResourceTable {
        &TABLE
    }
}

/// The static Odyssey² composition.
pub struct Odyssey2;

impl Odyssey2 {
    /// Power a console on at tick zero.
    ///
    /// # Errors
    /// Returns the kernel's error for a state layout it cannot represent.
    pub fn power_on(
        model: Model,
        firmware: Box<Firmware>,
        characters: CharacterRom,
        port: impl Into<CartridgePort>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, StateError> {
        Self::start(Machine::new(model, firmware, characters, port), instance)
    }

    /// Power on a Videopac+ with both character ROMs.
    ///
    /// # Errors
    /// Returns the kernel's error for a state layout it cannot represent.
    pub fn power_on_plus(
        model: PlusModel,
        firmware: Box<Firmware>,
        characters: CharacterRom,
        ef_characters: ef934x::CharacterRom,
        port: impl Into<CartridgePort>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, StateError> {
        Self::start(
            Machine::new_plus(model, firmware, characters, ef_characters, port),
            instance,
        )
    }

    fn start(machine: Machine, instance: NonZeroU64) -> Result<System<Self>, StateError> {
        let identity = machine.identity();
        let mut synced = Synced::new(machine, instance, &identity)?;
        synced.set_cut(Time::odyssey2(0));
        Ok(System::from_synced(synced))
    }
}

impl Composition for Odyssey2 {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Odyssey2;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    /// The processor runs whole machine cycles, so a cut is the first cycle
    /// start at or after the tick the host asks for.
    fn normalize_target(machine: &Machine, target: Time) -> Option<Time> {
        if !valid_cut(target) {
            return None;
        }
        let cycle = timebase(machine.model()).machine_cycle();
        let cut = Time::odyssey2(target.edge.next_multiple_of(cycle));
        valid_cut(cut).then_some(cut)
    }

    fn run<X: Exec>(machine: &mut Machine, exec: &mut Execution<'_, X>, _: u64) {
        machine.advance(exec, &mut Discard);
    }
}

/// Run to a target and deliver the output of the interval.
fn run_with_output<X: Exec>(
    system: &mut System<Odyssey2>,
    exec: &mut X,
    target: Time,
    recovery: &mut Slot<Machine>,
    output: &mut impl FrameSink,
) -> RunOutcome<<X::Obs as Observer>::Reason>
where
    X::Obs: Rewind,
{
    let from = system.cut();
    let target = match Odyssey2::normalize_target(system.machine(), target) {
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
    let mut batches = Batches::new(output, pass.machine_mut().model());
    pass.machine_mut().advance(&mut run, &mut batches);
    batches.finish();
    let cut = Time::odyssey2(run.stop_at());
    pass.commit(cut);
    RunOutcome::Reached(cut)
}

mod owner {
    pub struct Key(());
    pub(super) const KEY: Key = Key(());
}

impl MachineOwner for Odyssey2 {
    type Key = owner::Key;
}

/// Host access to an Odyssey² system at its published cut.
pub trait Odyssey2Ext {
    /// Presses or releases a key.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn odyssey2_set_key(&mut self, key: Key, pressed: bool) -> Result<(), StateError>;

    /// Presses or releases a Videopac+ key, ignored on base boards.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn odyssey2_set_plus_key(&mut self, key: PlusKey, pressed: bool) -> Result<(), StateError>;

    /// Sets the closed contacts of joystick 0 (left) or 1 (right), bits as
    /// in [`crate::stick`].
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn odyssey2_set_joystick(&mut self, joystick: usize, closed: u8) -> Result<(), StateError>;

    /// The RESET key (note 4 of the crate header).
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn odyssey2_reset(&mut self) -> Result<(), StateError>;

    /// Replaces the cartridge's ROM patches, given by offset in the dump.
    /// Returns `false`, with the old patches in place, for an offset outside
    /// the dump or a provisional machine. Patches are no part of the state
    /// or of the launch identity.
    fn odyssey2_replace_rom_patches(&mut self, writes: &[(usize, u8)]) -> bool;

    /// Writes bytes of the block that [`Machine::ram`] reads, without a bus
    /// access.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn odyssey2_apply_ram_patches(
        &mut self,
        writes: impl Iterator<Item = (u8, u8)>,
    ) -> Result<(), StateError>;

    /// Runs to the first cut at or after `target` and delivers the picture
    /// and the sound of the interval (notes 7 and 8). An observer sees the
    /// events of [`crate::debug`], and cannot stop the run.
    fn run_odyssey2_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Runs to the first cut at or after `target` or to an earlier stop that
    /// the observer asks for, and delivers the picture and the sound of the
    /// interval that is kept ([`crate::debug`]).
    fn run_odyssey2_stoppable<O, R, S>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        workspace: StopWorkspace<'_, Machine>,
        output: &mut S,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        S: Retain;

    /// Replaces the processor's registers and internal RAM, for a debugger.
    /// The port latches of the board do not follow.
    ///
    /// # Errors
    /// Refuses a provisional machine and registers the part cannot hold.
    fn odyssey2_edit_cpu(&mut self, registers: &Registers) -> Result<(), StateError>;

    /// The interval from the cut to the next field boundary, or `None` at
    /// the end of the time grid.
    fn odyssey2_field_target(&self) -> Option<FieldTarget>;

    /// Index of the next frame of the 48 kHz grid.
    fn odyssey2_audio_position(&self) -> u64;

    /// Closes the field that [`Self::odyssey2_field_target`] opened, or
    /// `None` if the machine is not at its target.
    fn odyssey2_finish_field<'a>(
        &self,
        field: FieldTarget,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>>;

    /// Buffer length and directory entries of a state file.
    ///
    /// # Errors
    /// Returns the file codec's capacity or layout error.
    fn odyssey2_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// Write a state file and return its length.
    ///
    /// # Errors
    /// Refuses a short buffer or a provisional machine.
    fn odyssey2_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error>;

    /// Replace the machine's state with a state file.
    ///
    /// # Errors
    /// Refuses an incompatible or invalid state and leaves the machine alone.
    fn odyssey2_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;
}

impl Odyssey2Ext for System<Odyssey2> {
    fn odyssey2_set_key(&mut self, key: Key, pressed: bool) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.set_key(key, pressed);
            Ok(())
        })
    }

    fn odyssey2_set_plus_key(&mut self, key: PlusKey, pressed: bool) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.set_plus_key(key, pressed);
            Ok(())
        })
    }

    fn odyssey2_set_joystick(&mut self, joystick: usize, closed: u8) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.set_joystick(joystick, closed);
            Ok(())
        })
    }

    fn odyssey2_reset(&mut self) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.reset();
            Ok(())
        })
    }

    fn odyssey2_replace_rom_patches(&mut self, writes: &[(usize, u8)]) -> bool {
        let mut access = self.access(&owner::KEY);
        if access.canonical().is_err() {
            return false;
        }
        access.with_auxiliary(|machine| machine.replace_rom_patches(writes))
    }

    fn odyssey2_apply_ram_patches(
        &mut self,
        writes: impl Iterator<Item = (u8, u8)>,
    ) -> Result<(), StateError> {
        let mut access = self.access(&owner::KEY);
        access.canonical()?;
        access.drive(|machine| {
            for (address, value) in writes {
                machine.set_ram(address, value);
            }
        });
        Ok(())
    }

    fn run_odyssey2_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        run_with_output(self, exec, target, recovery, output)
    }

    fn run_odyssey2_stoppable<O, R, S>(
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
        let Some(target) = Odyssey2::normalize_target(self.machine(), target) else {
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

    fn odyssey2_edit_cpu(&mut self, registers: &Registers) -> Result<(), StateError> {
        self.access(&owner::KEY)
            .admit(|machine| machine.cpu.restore(registers))
    }

    fn odyssey2_field_target(&self) -> Option<FieldTarget> {
        output::field_target(self)
    }

    fn odyssey2_audio_position(&self) -> u64 {
        self.machine().console.mixer.index()
    }

    fn odyssey2_finish_field<'a>(
        &self,
        field: FieldTarget,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>> {
        output::finish_field(self, field, writer)
    }

    fn odyssey2_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn odyssey2_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::encode(self.state(), id, output, scratch))
    }

    fn odyssey2_load_file(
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
