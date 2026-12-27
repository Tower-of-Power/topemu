// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: composition, power on and host access at a cut.

use core::{convert::Infallible, num::NonZeroU64};

use top_bus::DevicePath;
use top_bus::av::{Field, FieldWriter};
use top_cd32::port::{Device, Held};
use top_core::{
    Composition, Exec, Execution, MachineOwner, Play, Resource, ResourceTable, RunFault,
    RunOutcome, System, TableKind,
};
use top_state::file::{self, Directory, LoadReport, MediaPolicy};
use top_state::{Scratch, Slot, StateError, Synced, xxh64};
use top_time::{DomainId, Time};

use crate::machine::{Launch, LaunchError, Machine, PathError};
use crate::state::Scalars;
use crate::video::{self, Capture};

/// The processor. The board arbitrates the other users of its bus itself.
const CPU: u8 = 0;

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(seed, b"CD32 68EC020 and AGA chipset, tie revision 1")
    });

/// The static Amiga CD32 composition.
pub struct Cd32;

/// Why the machine did not take what the host asked for. Nothing changed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostError {
    /// The path names no controller port, or the port has no device that takes
    /// this.
    Path,
    /// The bytes do not have the length of the memory.
    Size,
    State(StateError),
}

impl From<StateError> for HostError {
    fn from(error: StateError) -> Self {
        Self::State(error)
    }
}

impl From<PathError> for HostError {
    fn from(PathError: PathError) -> Self {
        Self::Path
    }
}

impl Cd32 {
    /// Switches a console on at tick zero, with nothing in the controller
    /// ports.
    ///
    /// # Errors
    /// Returns why the console does not start.
    pub fn power_on(launch: Launch, instance: NonZeroU64) -> Result<System<Self>, LaunchError> {
        let machine = Machine::new(launch)?;
        let identity = machine.identity();
        let mut synced = Synced::new(machine, instance, &identity).map_err(LaunchError::State)?;
        synced.set_cut(Time::cd32(0));
        Ok(System::from_synced(synced))
    }
}

impl Composition for Cd32 {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Cd32;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    fn reference_bounds(machine: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        let time = machine.time();
        time.reference_bounds(time.standard(), from, target)
    }

    fn run_interval<X: Exec>(
        machine: &mut Machine,
        exec: &mut Execution<'_, X>,
        _: u64,
        _: Time,
    ) -> Result<(), (Time, RunFault)> {
        execute(machine, exec, None);
        Ok(())
    }

    fn run<X: Exec>(_: &mut Machine, _: &mut Execution<'_, X>, _: u64) {
        unreachable!("this composition runs through run_interval")
    }
}

fn execute<X: Exec>(
    machine: &mut Machine,
    exec: &mut Execution<'_, X>,
    output: Option<&mut Capture<'_>>,
) {
    machine.run(exec.target(), output, |tick| {
        exec.count(|counters| counters.masters[usize::from(CPU)].steps += 1);
        exec.note_commit(CPU, tick);
    });
}

pub(crate) mod owner {
    pub struct Key(());
    pub(crate) const KEY: Key = Key(());
}

impl MachineOwner for Cd32 {
    type Key = owner::Key;
}

impl Machine {
    /// The one static table of this board.
    #[must_use]
    pub const fn resource_table() -> &'static ResourceTable {
        &TABLE
    }
}

/// Host access to a CD32 at its published cut. A controller port is
/// `DevicePath::port(0)` or `port(1)`.
pub trait Cd32Ext {
    /// Next exclusive field cut with the current beam programming, or
    /// `None` if it is beyond the time horizon.
    fn cd32_next_field_cut(&self) -> Option<Time>;

    /// Run to the predicted cut, capturing Lisa in caller-owned storage.
    /// The caller supplies the interval index. A short arena yields an
    /// incomplete field without interrupting the machine.
    ///
    /// # Errors
    /// Refuses a provisional machine, incompatible recovery slot or a
    /// target beyond the live horizon.
    fn run_cd32_field<'a>(
        &mut self,
        index: u64,
        writer: FieldWriter<'a>,
        recovery: &mut Slot<Machine>,
    ) -> Result<Field<'a>, RunOutcome<Infallible>>;

    /// Plugs a device into a controller port, or takes out what is there.
    ///
    /// # Errors
    /// Refuses a path that is not a port, and a provisional machine.
    fn cd32_plug(&mut self, path: DevicePath, device: Option<Device>) -> Result<(), HostError>;

    /// Sets what the player holds on the device in a port.
    ///
    /// # Errors
    /// Refuses a path without a device, and a provisional machine.
    fn cd32_set_held(&mut self, path: DevicePath, held: Held) -> Result<(), HostError>;

    /// Moves the mouse in a port by some counts, right and down positive.
    ///
    /// # Errors
    /// Refuses a path without a mouse, and a provisional machine.
    fn cd32_move_mouse(&mut self, path: DevicePath, movement: [i16; 2]) -> Result<(), HostError>;

    /// Presses the reset button (crate note 9).
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn cd32_reset(&mut self) -> Result<(), HostError>;

    /// Replaces the contents of the save memory. Those of a run are in
    /// [`Machine::save_bytes`].
    ///
    /// # Errors
    /// Refuses another length, and a provisional machine.
    fn cd32_set_save(&mut self, bytes: &[u8]) -> Result<(), HostError>;

    /// Buffer length and directory entries of a state file.
    ///
    /// # Errors
    /// Returns the file codec's capacity or layout error.
    fn cd32_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// Writes a state file and returns its length.
    ///
    /// # Errors
    /// Refuses a short buffer or a provisional machine.
    fn cd32_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error>;

    /// Replaces the machine's state with a state file.
    ///
    /// # Errors
    /// Refuses an incompatible or invalid state and leaves the machine alone.
    fn cd32_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;
}

impl Cd32Ext for System<Cd32> {
    fn cd32_next_field_cut(&self) -> Option<Time> {
        video::next_cut(self.machine(), self.cut())
    }

    fn run_cd32_field<'a>(
        &mut self,
        index: u64,
        writer: FieldWriter<'a>,
        recovery: &mut Slot<Machine>,
    ) -> Result<Field<'a>, RunOutcome<Infallible>> {
        self.state()
            .canonical()
            .and_then(|()| recovery.check(self.state()))
            .map_err(RunOutcome::StateError)?;
        let target = self
            .cd32_next_field_cut()
            .ok_or(RunOutcome::InvalidTarget)?;
        let mut capture = Capture::new(self.machine(), self.cut(), target, index, writer);
        let mut access = self.access(&owner::KEY);
        let mut pass = access.begin_pass();
        let mut play = Play;
        let mut run = Execution::new_reference(&mut play, target, &TABLE);
        execute(pass.machine_mut(), &mut run, Some(&mut capture));
        let field = capture.finish(pass.machine_mut());
        pass.commit(target);
        Ok(field)
    }

    fn cd32_plug(&mut self, path: DevicePath, device: Option<Device>) -> Result<(), HostError> {
        self.access(&owner::KEY)
            .admit(|machine| Ok(machine.plug(path, device)?))
    }

    fn cd32_set_held(&mut self, path: DevicePath, held: Held) -> Result<(), HostError> {
        self.access(&owner::KEY)
            .admit(|machine| Ok(machine.set_held(path, held)?))
    }

    fn cd32_move_mouse(&mut self, path: DevicePath, movement: [i16; 2]) -> Result<(), HostError> {
        self.access(&owner::KEY)
            .admit(|machine| Ok(machine.move_mouse(path, movement)?))
    }

    fn cd32_reset(&mut self) -> Result<(), HostError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.reset();
            Ok(())
        })
    }

    fn cd32_set_save(&mut self, bytes: &[u8]) -> Result<(), HostError> {
        self.access(&owner::KEY).admit(|machine| {
            if machine.set_save_bytes(bytes) {
                Ok(())
            } else {
                Err(HostError::Size)
            }
        })
    }

    fn cd32_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn cd32_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::encode(self.state(), id, output, scratch))
    }

    fn cd32_load_file(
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

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;
