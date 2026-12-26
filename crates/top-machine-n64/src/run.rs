// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: composition, power on and host access at a cut.

use core::num::NonZeroU64;

use top_bus::DevicePath;
use top_bus::av::{Field, FieldWriter, FrameSink};
use top_bus::work::Workers;
use top_core::{
    Composition, Exec, Execution, MachineOwner, Observer, Resource, ResourceTable, Rewind,
    RunFault, RunOutcome, System, TableKind,
};
use top_state::file::{self, Directory, LoadReport, MediaPolicy};
use top_state::{Scratch, Slot, StateError, Synced, xxh64};
use top_time::{DomainId, Time};

use crate::machine::{Caller, Launch, LaunchError, Machine};
use crate::output;
use crate::plugs::{Pak, PathError};
use crate::schedule::Unit;
use crate::state::Scalars;

/// The processor, the only master.
const CPU: u8 = 0;

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(seed, b"N64C VR4300 and RCP, tie revision 1")
    });

/// The static Nintendo 64 composition.
pub struct N64;

/// Opt-in Proved paths for comparing runs of the same machine. The default
/// keeps the reference implementations. These switches are outside the
/// saved state and do not select a desktop profile.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FastPaths {
    /// Use the RSP's 32-bit lanes for the supported vector multiplies.
    pub rsp_multiplies: bool,
    /// Group consecutive parts of the same processor up to its next peer.
    pub processor_turns: bool,
    /// Reuse decoded VR4300 instruction cache lines.
    pub decoded_blocks: bool,
}

/// Why the machine did not take what the host asked for. Nothing changed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostError {
    /// The path names no socket of this console, or nothing is plugged in
    /// there that takes this.
    Path,
    /// The bytes do not have the length of the medium.
    Size,
    /// Unused compatibility variant; kept so callers matching it compile.
    NeedsBootRom,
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

impl N64 {
    /// Switches a console on at tick zero, with nothing plugged into the
    /// controller ports and single-bank (32 KiB) Controller Pak slots.
    ///
    /// # Errors
    /// Returns why the console does not start with this cartridge.
    pub fn power_on(launch: Launch, instance: NonZeroU64) -> Result<System<Self>, LaunchError> {
        Self::start(Machine::new(launch)?, instance)
    }

    /// Switches a console on at tick zero with the given number of 32 KiB
    /// banks allocated for each port's Controller Pak.
    ///
    /// # Errors
    /// Returns why the console does not start with this cartridge.
    pub fn power_on_with_pak_banks(
        launch: Launch,
        pak_banks: [u8; 4],
        instance: NonZeroU64,
    ) -> Result<System<Self>, LaunchError> {
        Self::power_on_with_paths(launch, pak_banks, FastPaths::default(), instance)
    }

    /// As [`N64::power_on_with_pak_banks`], choosing the paths at power-on.
    ///
    /// # Errors
    /// Returns why the console does not start with this cartridge.
    pub fn power_on_with_paths(
        launch: Launch,
        pak_banks: [u8; 4],
        paths: FastPaths,
        instance: NonZeroU64,
    ) -> Result<System<Self>, LaunchError> {
        let mut machine = Machine::new_with_pak_banks(launch, pak_banks)?;
        machine.set_fast_paths(paths);
        Self::start(machine, instance)
    }

    /// Switches the console off and on, with everything left plugged in.
    ///
    /// # Errors
    /// As [`N64::power_on`].
    pub fn power_cycle(
        system: &System<Self>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, LaunchError> {
        let before = system.machine();
        let mut machine = Machine::new_with_pak_banks(before.launch(), before.pak_banks())?;
        machine.set_fast_paths(before.fast_paths());
        machine.keep_plugs(before).map_err(LaunchError::State)?;
        Self::start(machine, instance)
    }

    fn start(machine: Machine, instance: NonZeroU64) -> Result<System<Self>, LaunchError> {
        let identity = machine.identity();
        let mut synced = Synced::new(machine, instance, &identity).map_err(LaunchError::State)?;
        synced.set_cut(Time::n64(0));
        Ok(System::from_synced(synced))
    }
}

/// The kernel as the caller of a run.
struct Pass<'a, 'x, X: Exec, S> {
    exec: &'a mut Execution<'x, X>,
    sink: &'a mut S,
}

impl<X: Exec, S: FrameSink> Caller for Pass<'_, '_, X, S> {
    const GROUP_PARTS: bool = !X::OBSERVED && !X::STEPPED;

    fn each(&mut self, machine: &mut Machine, unit: Unit, tick: u64, parts: u64) {
        match unit {
            Unit::Processor => {
                self.exec
                    .count(|counters| counters.masters[usize::from(CPU)].steps += parts);
                self.exec.note_commit(CPU, tick);
            }
            Unit::Video | Unit::Audio => machine.picture.deliver(self.sink),
            _ => {}
        }
    }

    fn workers(&self) -> &dyn Workers {
        self.exec.policy().workers()
    }
}

/// Runs the machine to the exclusive target of the pass.
fn execute<X: Exec>(machine: &mut Machine, exec: &mut Execution<'_, X>, sink: &mut impl FrameSink) {
    let target = exec.target();
    machine.picture.wanted = sink.wants_pixels();
    let mut pass = Pass { exec, sink };
    machine.run(target, &mut pass);
    machine.picture.deliver(pass.sink);
    machine.picture.wanted = false;
}

impl Composition for N64 {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::N64;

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

impl MachineOwner for N64 {
    type Key = owner::Key;
}

impl Machine {
    fn set_fast_paths(&mut self, paths: FastPaths) {
        self.board.signal.program.fast_multiplies = paths.rsp_multiplies;
        self.processor_turns = paths.processor_turns;
        self.decoded_blocks = paths
            .decoded_blocks
            .then(top_vr4300::DecodedBlocks::default);
    }

    /// The paths selected at power-on, independent of the loaded state.
    #[must_use]
    pub const fn fast_paths(&self) -> FastPaths {
        FastPaths {
            rsp_multiplies: self.board.signal.program.fast_multiplies,
            processor_turns: self.processor_turns,
            decoded_blocks: self.decoded_blocks.is_some(),
        }
    }

    /// The one static table of this board.
    #[must_use]
    pub const fn resource_table() -> &'static ResourceTable {
        &TABLE
    }
}

/// Host access to a Nintendo 64 at its published cut. A controller port is
/// `DevicePath::port(0)` to `port(3)`, and the connector of the controller in
/// it is socket [`crate::CONNECTOR`].
pub trait N64Ext {
    /// Plugs a controller into a port, or takes out what is there with its
    /// pak. Unplugging drops any mounted Transfer Pak's Game Boy cartridge
    /// (including RAM writes); call [`Self::n64_take_transfer_pak`] first to
    /// keep it.
    ///
    /// # Errors
    /// Refuses a path that is not a port, and a provisional machine.
    fn n64_set_controller(&mut self, path: DevicePath, plugged: bool) -> Result<(), HostError>;

    /// Sets the controls of a controller: the [`crate::button`] bits, and the
    /// stick with right and up positive.
    ///
    /// # Errors
    /// Refuses a path without a controller, and a provisional machine.
    fn n64_set_controls(
        &mut self,
        path: DevicePath,
        buttons: u16,
        stick: [i8; 2],
    ) -> Result<(), HostError>;

    /// Plugs a pak into the connector of a controller, or takes it out.
    /// Discards any mounted Transfer Pak's Game Boy cartridge (including RAM
    /// writes); call [`Self::n64_take_transfer_pak`] first to keep it.
    ///
    /// # Errors
    /// Refuses a path without a controller, and a provisional machine.
    fn n64_set_pak(&mut self, path: DevicePath, pak: Option<Pak<'_>>) -> Result<(), HostError>;

    /// Mounts a Transfer Pak (with or without a Game Boy cartridge) in the
    /// connector of a controller. Replacing an already mounted Transfer Pak
    /// discards its Game Boy cartridge (including RAM writes); call
    /// [`Self::n64_take_transfer_pak`] first to keep it. A power cycle leaves it fitted.
    ///
    /// # Errors
    /// Refuses a path without a controller, and a provisional machine.
    fn n64_set_transfer_pak(
        &mut self,
        path: DevicePath,
        cartridge: Option<top_core::gb::cart::GbCart>,
    ) -> Result<(), HostError>;

    /// Mounts a cartridge with the host's unit tag for state admission (ADR-0070).
    ///
    /// # Errors
    /// Refuses a path without a controller, and a provisional machine.
    fn n64_insert_transfer_pak(
        &mut self,
        path: DevicePath,
        cartridge: top_core::gb::cart::GbCart,
        unit: [u8; 32],
    ) -> Result<(), HostError>;

    /// Unmounts the Transfer Pak in the connector of a controller (if any) and
    /// returns its Game Boy cartridge so the host can inspect or save its RAM.
    ///
    /// # Errors
    /// Refuses an invalid connector path, and a provisional machine.
    fn n64_take_transfer_pak(
        &mut self,
        path: DevicePath,
    ) -> Result<Option<top_core::gb::cart::GbCart>, HostError>;

    /// Replaces the contents of the cartridge's save memory. Those of a run
    /// are in [`Machine::save_bytes`], and those of a Controller Pak in
    /// [`Machine::pak`].
    ///
    /// # Errors
    /// Refuses another length, and a provisional machine.
    fn n64_set_save(&mut self, bytes: &[u8]) -> Result<(), HostError>;

    /// Presses the reset button or lets it go (crate note 6).
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn n64_set_reset(&mut self, pressed: bool) -> Result<(), HostError>;

    /// Runs to the exclusive target and gives picture and sound to `output`
    /// (crate notes 8 to 10).
    fn run_n64_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// The next cut at which a field ends if the program does not change the
    /// video registers. `None` at the end of emulated time.
    fn n64_field_candidate(&self) -> Option<Time>;

    /// Whether a field ends at this cut.
    fn n64_field_ends(&self) -> bool;

    /// The index of the first sound frame that a run from this cut gives
    /// (crate note 10).
    fn n64_audio_position(&self) -> u64;

    /// The field that ends at this cut, with the lines that `writer` has
    /// captured. `None` if no field ends here, because the program changed the
    /// video registers during the run.
    fn n64_finish_field<'a>(&self, writer: FieldWriter<'a>) -> Option<Field<'a>>;

    /// Redraw a restored field boundary from memory, for display only.
    /// The machine stays at its cut. No picture exists at power-on.
    fn n64_redraw_field<'a>(&mut self, writer: FieldWriter<'a>) -> Option<Field<'a>>;

    /// Buffer length and directory entries of a state file.
    ///
    /// # Errors
    /// Returns the file codec's capacity or layout error.
    fn n64_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// Writes a state file and returns its length.
    ///
    /// # Errors
    /// Refuses a short buffer or a provisional machine.
    fn n64_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error>;

    /// Replaces the machine's state with a state file.
    ///
    /// # Errors
    /// Refuses an incompatible or invalid state and leaves the machine
    /// alone.
    fn n64_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;
}

impl N64Ext for System<N64> {
    fn n64_set_controller(&mut self, path: DevicePath, plugged: bool) -> Result<(), HostError> {
        self.access(&owner::KEY)
            .admit(|machine| Ok(machine.set_controller(path, plugged)?))
    }

    fn n64_set_controls(
        &mut self,
        path: DevicePath,
        buttons: u16,
        stick: [i8; 2],
    ) -> Result<(), HostError> {
        self.access(&owner::KEY)
            .admit(|machine| Ok(machine.set_controls(path, buttons, stick)?))
    }

    fn n64_set_pak(&mut self, path: DevicePath, pak: Option<Pak<'_>>) -> Result<(), HostError> {
        self.access(&owner::KEY)
            .admit(|machine| Ok(machine.set_pak(path, pak)?))
    }

    fn n64_set_transfer_pak(
        &mut self,
        path: DevicePath,
        cartridge: Option<top_core::gb::cart::GbCart>,
    ) -> Result<(), HostError> {
        self.access(&owner::KEY)
            .admit(|machine| Ok(machine.set_transfer_pak(path, cartridge, None)?))
    }

    fn n64_insert_transfer_pak(
        &mut self,
        path: DevicePath,
        cartridge: top_core::gb::cart::GbCart,
        unit: [u8; 32],
    ) -> Result<(), HostError> {
        self.access(&owner::KEY)
            .admit(|machine| Ok(machine.set_transfer_pak(path, Some(cartridge), Some(unit))?))
    }

    fn n64_take_transfer_pak(
        &mut self,
        path: DevicePath,
    ) -> Result<Option<top_core::gb::cart::GbCart>, HostError> {
        self.access(&owner::KEY)
            .admit(|machine| Ok(machine.take_transfer_pak(path)?))
    }

    fn n64_set_save(&mut self, bytes: &[u8]) -> Result<(), HostError> {
        self.access(&owner::KEY).admit(|machine| {
            if machine.set_save_bytes(bytes) {
                Ok(())
            } else {
                Err(HostError::Size)
            }
        })
    }

    fn n64_set_reset(&mut self, pressed: bool) -> Result<(), HostError> {
        let now = self.cut().edge;
        self.access(&owner::KEY).admit(|machine| {
            machine.set_reset_button(now, pressed);
            Ok(())
        })
    }

    fn run_n64_with_output<X: Exec>(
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
        if N64::reference_bounds(self.machine(), from, target).is_none() {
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

    fn n64_field_candidate(&self) -> Option<Time> {
        let machine = self.machine();
        let end = Time::n64(machine.field_end(self.cut().edge + 1));
        machine.time().is_live(end).then_some(end)
    }

    fn n64_field_ends(&self) -> bool {
        let cut = self.cut().edge;
        self.machine().field_end(cut) == cut
    }

    fn n64_audio_position(&self) -> u64 {
        self.cut().edge / self.machine().time().host_sample()
    }

    fn n64_finish_field<'a>(&self, writer: FieldWriter<'a>) -> Option<Field<'a>> {
        output::finish_field(self, writer)
    }

    fn n64_redraw_field<'a>(&mut self, mut writer: FieldWriter<'a>) -> Option<Field<'a>> {
        if !self.n64_field_ends() {
            return None;
        }
        self.access(&owner::KEY)
            .with_auxiliary(|machine| output::redraw(machine, &mut writer));
        output::finish_field(self, writer)
    }

    fn n64_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn n64_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::encode(self.state(), id, output, scratch))
    }

    fn n64_load_file(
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
#[path = "render_tests.rs"]
mod render_tests;

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;
