// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: composition, power-on and host access at a
//! cut (lib.rs notes 2 and 3).

use core::num::NonZeroU64;

use top_cart::channelf::Image;
use top_channelf::{
    Model,
    ports::{PORT0_BUTTONS, Panel},
};
use top_core::{
    Composition, Exec, Execution, MachineOwner, Resource, ResourceTable, System, TableKind,
};
use top_state::{
    Scratch, StateError, Synced,
    file::{self, Directory, LoadReport, MediaPolicy},
    xxh64,
};
use top_time::{DomainId, Time};

use crate::{
    Firmware, LaunchError, Machine,
    machine::{TICKS_PER_PHI, TIMING},
    state::Scalars,
};

const _: () = assert!(TIMING.tick_rate == 161_079_525, "the Md domain's rate");

/// Room kept after the last cut, so that no tick of a machine cycle
/// overflows.
const MAX_CUT: u64 = u64::MAX - 0x40_0000;

const CPU: u8 = 0;

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(
            seed,
            b"CHNF 3850/3851/3853, line before cycle end, revision 1",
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
}

/// The static Channel F composition.
pub struct ChannelF;

impl ChannelF {
    /// Powers a console on at tick zero, at the start of the reset sequence.
    ///
    /// # Errors
    /// Refuses a model that cannot run yet and a state layout the kernel
    /// cannot represent.
    pub fn power_on(
        model: Model,
        firmware: Firmware,
        cartridge: Option<Image>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        let machine =
            Machine::power_on(model, firmware, cartridge).map_err(PowerOnError::Launch)?;
        let identity = machine.identity();
        let mut synced = Synced::new(machine, instance, &identity).map_err(PowerOnError::State)?;
        synced.set_cut(Time::md(0));
        Ok(System::from_synced(synced))
    }

    /// A new console with the firmware and the cartridge of `system`, powered
    /// on at tick zero.
    ///
    /// # Errors
    /// See [`Self::power_on`].
    pub fn power_cycle(
        system: &System<Self>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        let machine = system.machine();
        Self::power_on(
            machine.params().model(),
            machine.firmware().clone(),
            machine.cartridge().cloned(),
            instance,
        )
    }
}

impl Composition for ChannelF {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Md;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    /// A cut is the first CPU clock at or after the tick the host asks for.
    fn normalize_target(_: &Machine, target: Time) -> Option<Time> {
        if !valid_cut(target) {
            return None;
        }
        let cut = Time::md(target.edge.next_multiple_of(TICKS_PER_PHI));
        valid_cut(cut).then_some(cut)
    }

    fn run<X: Exec>(machine: &mut Machine, exec: &mut Execution<'_, X>, _: u64) {
        let cycles = machine.run_until(exec.target());
        exec.count(|counters| {
            let cpu = &mut counters.masters[usize::from(CPU)];
            cpu.steps += cycles;
            cpu.cycles += cycles;
        });
    }
}

mod owner {
    pub struct Key(());
    pub(super) const KEY: Key = Key(());
}

impl MachineOwner for ChannelF {
    type Key = owner::Key;
}

/// Host access to a Channel F system at its published cut.
pub trait ChannelFExt {
    /// Sets the buttons and hand controller switches held from the cut on.
    ///
    /// # Errors
    /// Refuses a button that does not exist and a provisional machine.
    fn channelf_set_panel(&mut self, panel: Panel) -> Result<(), StateError>;

    /// The reset button.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn channelf_reset(&mut self) -> Result<(), StateError>;

    /// Buffer length and directory entries of a state file.
    ///
    /// # Errors
    /// Returns the file codec's capacity or layout error.
    fn channelf_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// Writes a state file and returns its length.
    ///
    /// # Errors
    /// Refuses a short buffer or a provisional machine.
    fn channelf_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error>;

    /// Replaces the machine's state with a state file.
    ///
    /// # Errors
    /// Refuses an incompatible or invalid state and leaves the machine alone.
    fn channelf_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;
}

/// The console has four buttons.
pub(crate) const fn valid_panel(panel: Panel) -> bool {
    panel.buttons & !PORT0_BUTTONS == 0
}

impl ChannelFExt for System<ChannelF> {
    fn channelf_set_panel(&mut self, panel: Panel) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            if !valid_panel(panel) {
                return Err(StateError::InvalidScalar);
            }
            machine.panel = panel;
            Ok(())
        })
    }

    fn channelf_reset(&mut self) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.board.press_reset();
            Ok(())
        })
    }

    fn channelf_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .params()
            .with_file_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn channelf_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error> {
        self.machine()
            .params()
            .with_file_identity(|id| file::encode(self.state(), id, output, scratch))
    }

    fn channelf_load_file(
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
