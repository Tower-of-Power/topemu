// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: composition, power on and host access at a cut.

use alloc::boxed::Box;
use core::num::NonZeroU64;

use top_bus::av::{Field, FieldWriter, FrameSink};
use top_core::{
    Composition, Exec, Execution, MachineOwner, Observer, Resource, ResourceTable, Rewind,
    RunFault, RunOutcome, System, TableKind,
};
use top_psx::{ConsoleProfile, DigitalPad, card::CARD_LEN};
use top_psx_cdc::Tray;
use top_state::{
    Scratch, Slot, StateError, Synced,
    file::{self, Directory, LoadReport, MediaPolicy},
    xxh64,
};
use top_time::{DomainId, Time};

use crate::{
    machine::{BuildError, Machine},
    output,
    state::Scalars,
};

/// The processor, the only master.
const CPU: u8 = 0;

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(seed, b"PSX1 R3000, tie revision 1")
    });

/// The static PlayStation composition.
pub struct Psx;

/// Construction failed before the machine reached its first edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerOnError {
    Build(BuildError),
    State(StateError),
}

impl Psx {
    /// Powers a console on at tick zero, with an empty drive and nothing
    /// plugged in.
    ///
    /// # Errors
    /// Refuses a firmware image of another size, or a state layout the kernel
    /// cannot represent.
    pub fn power_on(
        profile: ConsoleProfile,
        firmware: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        let machine = Machine::new(profile, firmware).map_err(PowerOnError::Build)?;
        let identity = machine.identity();
        let mut synced = Synced::new(machine, instance, &identity).map_err(PowerOnError::State)?;
        synced.set_cut(Time::psx(0));
        Ok(System::from_synced(synced))
    }
}

/// Runs the machine to the exclusive target of the pass.
fn execute<X: Exec>(machine: &mut Machine, exec: &mut Execution<'_, X>, sink: &mut impl FrameSink) {
    let target = exec.target();
    machine.board.picture.wanted = sink.wants_pixels();
    while machine.board.edge() < target {
        let Ok(()) = machine.advance() else {
            unreachable!("a target is before the end of emulated time");
        };
        exec.count(|counters| counters.masters[usize::from(CPU)].steps += 1);
        exec.note_commit(CPU, machine.board.edge());
        machine.deliver(sink);
    }
    machine.board.picture.wanted = false;
}

impl Composition for Psx {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Psx;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    fn reference_bounds(machine: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        let time = machine.params.time();
        time.reference_bounds(time.profile(), from, target)
    }

    fn run_interval<X: Exec>(
        machine: &mut Machine,
        exec: &mut Execution<'_, X>,
        _: u64,
        _: Time,
    ) -> Result<(), (Time, RunFault)> {
        execute(machine, exec, &mut ());
        Ok(())
    }

    fn run<X: Exec>(_: &mut Machine, _: &mut Execution<'_, X>, _: u64) {
        unreachable!("this composition runs through run_interval")
    }
}

pub(crate) mod owner {
    pub struct Key(());
    pub(crate) const KEY: Key = Key(());
}

impl MachineOwner for Psx {
    type Key = owner::Key;
}

impl Machine {
    /// The one static table of this board.
    #[must_use]
    pub const fn resource_table() -> &'static ResourceTable {
        &TABLE
    }
}

/// Host access to a PlayStation system at its published cut.
pub trait PsxExt {
    /// Plugs a digital pad into connector 0 or 1, or unplugs it.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn psx_set_pad(&mut self, connector: usize, plugged: bool) -> Result<(), StateError>;

    /// Sets the pressed buttons of a pad, as [`top_psx::pad::button`] bits.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn psx_set_buttons(&mut self, connector: usize, pressed: u16) -> Result<(), StateError>;

    /// Puts a memory card with these contents into slot 0 or 1, or takes the
    /// card out.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn psx_set_card(
        &mut self,
        slot: usize,
        contents: Option<&[u8; CARD_LEN]>,
    ) -> Result<(), StateError>;

    /// The contents of the card in slot 0 or 1 at this cut, if there is one.
    fn psx_card(&self, slot: usize) -> Option<&[u8]>;

    /// Presses the reset button (crate note 16) and tells `output` that the
    /// picture starts again.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn psx_reset(&mut self, output: &mut impl FrameSink) -> Result<(), StateError>;

    /// Opens or closes the lid over the empty drive.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn psx_set_tray(&mut self, tray: Tray) -> Result<(), StateError>;

    /// Runs to the exclusive target and gives picture and sound to `output`
    /// (crate notes 13 to 15). What the machine makes beyond the target,
    /// before it stops, comes with it.
    fn run_psx_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// The cut at which the present field ends if the display mode stays as
    /// it is. A run to it may leave the field unfinished if the mode changes.
    /// `None` at the end of emulated time.
    fn psx_field_candidate(&self) -> Option<Time>;

    /// Fields that have ended since power on.
    fn psx_fields_completed(&self) -> u64;

    /// The field that ended last, with the lines that `writer` has captured
    /// since the one before it ended. `None` before the first has ended, and
    /// after a reset until the next one has.
    fn psx_finish_field<'a>(&self, writer: FieldWriter<'a>) -> Option<Field<'a>>;

    /// Buffer length and directory entries of a state file.
    ///
    /// # Errors
    /// Returns the file codec's capacity or layout error.
    fn psx_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// Writes a state file and returns its length.
    ///
    /// # Errors
    /// Refuses a short buffer or a provisional machine.
    fn psx_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error>;

    /// Replaces the machine's state with a state file.
    ///
    /// # Errors
    /// Refuses an incompatible or invalid state and leaves the machine
    /// alone.
    fn psx_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;
}

impl PsxExt for System<Psx> {
    fn psx_set_pad(&mut self, connector: usize, plugged: bool) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.set_pad(connector, plugged.then(DigitalPad::new));
            Ok(())
        })
    }

    fn psx_set_buttons(&mut self, connector: usize, pressed: u16) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.set_buttons(connector, pressed);
            Ok(())
        })
    }

    fn psx_set_card(
        &mut self,
        slot: usize,
        contents: Option<&[u8; CARD_LEN]>,
    ) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.set_card(slot, contents);
            Ok(())
        })
    }

    fn psx_card(&self, slot: usize) -> Option<&[u8]> {
        self.machine().card(slot)
    }

    fn psx_reset(&mut self, output: &mut impl FrameSink) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.reset();
            Ok(())
        })?;
        output.field_restart(self.machine().board.edge());
        Ok(())
    }

    fn psx_set_tray(&mut self, tray: Tray) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.set_tray(tray);
            Ok(())
        })
    }

    fn run_psx_with_output<X: Exec>(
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
        if Psx::reference_bounds(self.machine(), from, target).is_none() {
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
        let mut access = self.access(&owner::KEY);
        let mut pass = access.begin_pass();
        let mut run = Execution::new_reference(exec, target, &TABLE);
        execute(pass.machine_mut(), &mut run, output);
        pass.commit(target);
        RunOutcome::Reached(target)
    }

    fn psx_field_candidate(&self) -> Option<Time> {
        output::field_candidate(self)
    }

    fn psx_fields_completed(&self) -> u64 {
        output::fields_completed(self)
    }

    fn psx_finish_field<'a>(&self, writer: FieldWriter<'a>) -> Option<Field<'a>> {
        output::finish_field(self, writer)
    }

    fn psx_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn psx_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::encode(self.state(), id, output, scratch))
    }

    fn psx_load_file(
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
