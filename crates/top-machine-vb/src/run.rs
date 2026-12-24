// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: composition, power-on and host access at a cut
//! (behaviour 6 of the crate header).

use alloc::boxed::Box;
use core::{fmt, num::NonZeroU64};

use top_cart::vb::{Pak, PakError};
use top_core::{
    Composition, Exec, Execution, MachineOwner, Resource, ResourceTable, System, TableKind,
};
use top_state::{
    Scratch, StateError, Synced,
    file::{self, Directory, LoadReport, MediaPolicy},
    xxh64,
};
use top_time::{DomainId, PcfxTimebase, Time};
use top_v810::Event;

use crate::{bus::PAK_RAM, machine::Machine, state::Scalars};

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
        // A step moves the clock by one at most while no beat waits
        // ([`crate::bus::wait_clocks`]), so the run ends on the target.
        while machine.clock() * CLOCK < exec.target() {
            let event = machine.step(&mut ());
            exec.count(|counters| {
                let cpu = &mut counters.masters[CPU];
                cpu.steps += 1;
                cpu.cycles += u64::from(matches!(event, Event::Clock | Event::Halted(_)));
            });
        }
    }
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
        self.access(&owner::KEY).admit(|machine| {
            machine.set_buttons(held);
            Ok(())
        })
    }

    fn vb_reset(&mut self) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.reset();
            Ok(())
        })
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
