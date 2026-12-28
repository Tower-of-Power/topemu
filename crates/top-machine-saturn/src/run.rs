// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: composition, power on and host access at a cut.

use core::{convert::Infallible, fmt, num::NonZeroU64};

use top_bus::av::Field;
use top_core::{
    Composition, Exec, Execution, MachineOwner, Resource, ResourceTable, RunFault, RunOutcome,
    System, TableKind,
};
use top_saturn::profile::{FirmwareError, Model, Profile};
use top_smpc::rtc::{Battery, Start};
use top_state::file::{self, Directory, LoadReport, MediaPolicy};
use top_state::{Scratch, Slot, StateError, Stateful, Synced, xxh64};
use top_time::{DomainId, SaturnTimebase, Time, civil::CivilTime};

use crate::machine::{BootRomSize, Machine, ROOM};
use crate::state::{Scalars, power_on};
use crate::video::{self, Video};

/// Two SH7604 and the 68EC000.
const MASTERS: usize = 3;
/// The slot that counts the steps of the board.
const STEPS: u8 = 0;

static TABLE: ResourceTable =
    ResourceTable::exact::<MASTERS, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(seed, b"SATN two SH7604 and 68EC000, tie revision 1")
    });
const _: () = assert!(crate::machine::TIE_REVISION == 1, "it is in the table");

/// The static Saturn composition.
pub struct Saturn;

/// What a console starts with.
#[derive(Clone, Copy)]
pub struct Launch<'a> {
    pub profile: Profile,
    /// The image of 512 KiB. The caller has identified it.
    pub boot_rom: &'a [u8],
    /// The date, and what the battery of the SMPC kept.
    pub start: Start,
    /// The save file of the backup memory; `None` for a console that never
    /// ran.
    pub backup: Option<&'a [u8]>,
}

/// Construction failed before the machine reached its first edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerOnError {
    Firmware(FirmwareError),
    BootRom(BootRomSize),
    /// The save file has another size than the backup memory.
    BackupSize,
    UnsupportedDisc,
    State(StateError),
}

impl fmt::Display for PowerOnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Firmware(error) => fmt::Display::fmt(error, f),
            Self::BootRom(BootRomSize) => f.write_str("the boot ROM is not an image of 512 KiB"),
            Self::UnsupportedDisc => f.write_str("the drive requires a single-session CD"),
            Self::BackupSize => f.write_str("the backup memory has a file of another size"),
            Self::State(error) => write!(f, "the machine cannot start: {error:?}"),
        }
    }
}

impl core::error::Error for PowerOnError {}

impl Saturn {
    /// Start a console from a user-supplied boot ROM. The model determines
    /// both the required firmware and the wiring presented to the chips.
    ///
    /// # Errors
    /// Reports a missing, invalid or incompatible image before allocating
    /// the machine. Otherwise returns the errors of [`Self::power_on`].
    pub fn power_on_console(
        model: Model,
        boot_rom: Option<&[u8]>,
        start: Start,
        backup: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        let launch = Launch {
            profile: model.profile(),
            boot_rom: model
                .firmware()
                .verify(boot_rom)
                .map_err(PowerOnError::Firmware)?,
            start,
            backup,
        };
        Self::power_on(launch, instance)
    }

    /// Power on at tick zero with already identified bytes or a program
    /// authored for a test. Use [`Self::power_on_console`] for files.
    ///
    /// # Errors
    /// The boot ROM or the save file has the wrong size, or the kernel cannot
    /// represent the state layout.
    pub fn power_on(
        launch: Launch<'_>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        Self::power_on_with_disc(launch, None, instance)
    }

    /// Start with an optional CD. The BIOS sees the drive from reset.
    ///
    /// # Errors
    /// As for [`Self::power_on`], also refusing unsupported media layouts.
    pub fn power_on_with_disc(
        launch: Launch<'_>,
        disc: Option<top_disc::CdMedia>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        let mut machine = Machine::new(launch.profile, launch.boot_rom, launch.start)
            .map_err(PowerOnError::BootRom)?;
        if let Some(media) = disc {
            machine.params.set_disc(&media);
            machine.devices.hw.cd =
                top_cdblock::CdBlock::with_disc(media).ok_or(PowerOnError::UnsupportedDisc)?;
        }
        machine.blocks_mut(power_on);
        if let Some(file) = launch.backup
            && !machine.load_backup(file)
        {
            return Err(PowerOnError::BackupSize);
        }
        let params = machine.params.detached();
        let mut synced =
            Synced::new(machine, instance, &params.identity()).map_err(PowerOnError::State)?;
        synced.set_cut(Time::saturn(0));
        Ok(System::from_synced(synced))
    }
}

impl Composition for Saturn {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Saturn;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn device_can_stop(machine: &Machine) -> bool {
        machine
            .cd()
            .disc()
            .is_some_and(|media| media.sectors().is_empty())
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    /// A step begins before the target and needs [`ROOM`], and a part can be
    /// that far ahead of it.
    fn reference_bounds(machine: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        let time = machine.params.time();
        time.checked_deadline(target, 2 * ROOM * time.line())?;
        time.reference_bounds(machine.params.standard(), from, target)
    }

    fn run_interval<X: Exec>(
        machine: &mut Machine,
        exec: &mut Execution<'_, X>,
        _: u64,
        _: Time,
    ) -> Result<(), (Time, RunFault)> {
        let target = exec.target();
        let mut now = machine.now().edge;
        while now < target {
            machine
                .step()
                .expect("a target leaves room before the horizon");
            // Replay only the prefix before the step that needed the frame.
            if let Some(fault) = machine.devices.hw.cd.take_media_fault() {
                return Err((Time::saturn(now), RunFault::Media(fault)));
            }
            now = machine.now().edge;
            exec.count(|counters| counters.masters[usize::from(STEPS)].steps += 1);
            exec.note_commit(STEPS, now);
        }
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

impl MachineOwner for Saturn {
    type Key = owner::Key;
}

impl Machine {
    /// The fixed tick grid for this console, including its video standard.
    #[must_use]
    pub const fn timebase(&self) -> SaturnTimebase {
        self.params.time()
    }

    /// Nominal field length in board ticks.
    #[must_use]
    pub fn field_ticks(&self) -> u64 {
        self.timebase().line() * u64::from(self.devices.hw.vdp2.field_lines())
    }

    /// The one static table of this board.
    #[must_use]
    pub const fn resource_table() -> &'static ResourceTable {
        &TABLE
    }
}

/// Host access to a Saturn system at its published cut.
pub trait SaturnExt {
    /// Switch off and on without a time away. Keep the same firmware,
    /// switches and battery, including unsaved changes in a detached console.
    ///
    /// # Errors
    /// Reports a failure to construct the replacement system.
    fn saturn_power_cycle(&self) -> Result<System<Saturn>, PowerOnError>;

    /// The next V-blank-in cut if timing registers stay as they are.
    fn saturn_next_field_cut(&self) -> Time;

    /// Run to the predicted cut and return the native field. The session
    /// supplies its frame number and the arenas it reuses across calls.
    ///
    /// # Errors
    /// Returns the kernel outcome if the run cannot reach the cut.
    fn run_saturn_field<'a>(
        &mut self,
        index: u64,
        video: &'a mut Video,
        recovery: &mut Slot<Machine>,
    ) -> Result<Field<'a>, RunOutcome<Infallible>>;

    /// Set the held switches of the pad in `port`, 0 or 1, preserving
    /// debugger history. See [`crate::switch`].
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn saturn_set_pad(&mut self, port: usize, pressed: u16) -> Result<(), StateError>;

    /// Set the physical reset button. The SMPC samples it at V-blank-in.
    /// The held level preserves debugger history. A press does not directly
    /// reset the processors.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn saturn_set_reset_button(&mut self, pressed: bool) -> Result<(), StateError>;

    /// The memory that the battery keeps, as its save file.
    fn saturn_backup(&self) -> &[u8];

    /// The clock and the settings that the battery of the SMPC keeps.
    fn saturn_clock_battery(&self) -> Battery;

    /// Times that the program set the clock (ADR-0069 K3).
    fn saturn_date_writes(&self) -> u64;

    /// Buffer length and directory entries of a state file.
    ///
    /// # Errors
    /// Returns the file codec's capacity or layout error.
    fn saturn_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// Writes a state file and returns its length.
    ///
    /// # Errors
    /// Refuses a short buffer or a provisional machine.
    fn saturn_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error>;

    /// Replaces the machine's state with a state file.
    ///
    /// # Errors
    /// Refuses an incompatible or invalid state and leaves the machine
    /// alone.
    fn saturn_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;
}

impl SaturnExt for System<Saturn> {
    fn saturn_power_cycle(&self) -> Result<System<Saturn>, PowerOnError> {
        self.state().canonical().map_err(PowerOnError::State)?;
        let machine = self.machine();
        let launch = Launch {
            profile: machine.params.profile,
            boot_rom: &machine.devices.hw.boot_rom,
            start: Start {
                // The SMPC takes its own date when both kept and away are present.
                now: CivilTime::Y2000,
                away: Some(0),
                kept: Some(machine.clock_battery()),
            },
            backup: Some(machine.backup()),
        };
        let instance = NonZeroU64::new(self.state().instance()).expect("nonzero launch instance");
        let mut next = Saturn::power_on_with_disc(launch, machine.cd().disc().cloned(), instance)?;
        for (port, pressed) in machine.devices.hw.board.pads.into_iter().enumerate() {
            next.saturn_set_pad(port, pressed)
                .map_err(PowerOnError::State)?;
        }
        next.saturn_set_reset_button(machine.reset_button())
            .map_err(PowerOnError::State)?;
        Ok(next)
    }

    fn saturn_next_field_cut(&self) -> Time {
        video::next_cut(self)
    }

    fn run_saturn_field<'a>(
        &mut self,
        index: u64,
        video: &'a mut Video,
        recovery: &mut Slot<Machine>,
    ) -> Result<Field<'a>, RunOutcome<Infallible>> {
        video::run(self, index, video, recovery)
    }

    fn saturn_set_pad(&mut self, port: usize, pressed: u16) -> Result<(), StateError> {
        let mut access = self.access(&owner::KEY);
        access.canonical()?;
        access.drive(|machine| machine.set_pad(port, pressed));
        Ok(())
    }

    fn saturn_set_reset_button(&mut self, pressed: bool) -> Result<(), StateError> {
        let mut access = self.access(&owner::KEY);
        access.canonical()?;
        access.drive(|machine| machine.set_reset_button(pressed));
        Ok(())
    }

    fn saturn_backup(&self) -> &[u8] {
        self.machine().backup()
    }

    fn saturn_clock_battery(&self) -> Battery {
        self.machine().clock_battery()
    }

    fn saturn_date_writes(&self) -> u64 {
        self.machine().date_writes()
    }

    fn saturn_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn saturn_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::encode(self.state(), id, output, scratch))
    }

    fn saturn_load_file(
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
