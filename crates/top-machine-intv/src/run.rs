// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: composition, power-on and host access at a
//! cut (lib.rs note 7).

use core::num::NonZeroU64;

use top_core::{
    Composition, Exec, Execution, MachineOwner, Resource, ResourceTable, System, TableKind,
};
use top_intv::{
    controller::Contacts,
    profile::{BoardProfile, LaunchError, NTSC_TICKS_PER_CYCLE},
};
use top_state::{
    Scratch, StateError, Synced,
    file::{self, Directory, LoadReport, MediaPolicy},
    xxh64,
};
use top_time::{DomainId, Time};

use crate::{Cartridge, Firmware, Machine, state::Scalars};

/// Room kept after the last cut, so that no tick of a machine cycle
/// overflows.
const MAX_CUT: u64 = u64::MAX - 0x40_0000;

const CPU: u8 = 0;

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(
            seed,
            b"INTV CP1610/STIC/AY-3-8914, frame before sample before bus, revision 1",
        )
    });

/// Whether a cut leaves room for a machine cycle.
pub(crate) const fn valid_cut(cut: Time) -> bool {
    matches!(cut.domain, DomainId::Md) && cut.edge <= MAX_CUT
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
        self.board().cycles() * NTSC_TICKS_PER_CYCLE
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
        let machine =
            Machine::power_on(profile, firmware, cartridge).map_err(PowerOnError::Launch)?;
        let identity = machine.identity();
        let mut synced = Synced::new(machine, instance, &identity).map_err(PowerOnError::State)?;
        synced.set_cut(Time::md(0));
        Ok(System::from_synced(synced))
    }
}

impl Composition for Intellivision {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Md;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    /// A cut is the first cycle start at or after the tick the host asks for.
    fn normalize_target(_: &Machine, target: Time) -> Option<Time> {
        if !valid_cut(target) {
            return None;
        }
        let cut = Time::md(target.edge.next_multiple_of(NTSC_TICKS_PER_CYCLE));
        valid_cut(cut).then_some(cut)
    }

    fn run<X: Exec>(machine: &mut Machine, exec: &mut Execution<'_, X>, _: u64) {
        while machine.now() < exec.target() {
            exec.count(|counters| {
                counters.masters[usize::from(CPU)].steps += 1;
                counters.masters[usize::from(CPU)].cycles += 1;
            });
            machine.cycle();
        }
    }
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
    /// Sets the closed contacts of hand controller [`crate::LEFT`] or
    /// [`crate::RIGHT`].
    ///
    /// # Errors
    /// Refuses another controller number, contacts that do not exist and a
    /// provisional machine.
    fn intv_set_controller(
        &mut self,
        controller: usize,
        contacts: Contacts,
    ) -> Result<(), StateError>;

    /// The reset button.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn intv_reset(&mut self) -> Result<(), StateError>;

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
                .controllers
                .get_mut(controller)
                .filter(|_| contacts.is_valid())
                .ok_or(StateError::InvalidScalar)?;
            *port = contacts;
            Ok(())
        })
    }

    fn intv_reset(&mut self) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.reset();
            Ok(())
        })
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
mod tests;
