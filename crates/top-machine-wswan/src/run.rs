// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: composition, power-on and host access at a cut
//! (ADR-0051 §§4, 5 and 7).

use alloc::boxed::Box;
use core::num::NonZeroU64;

use top_core::{
    Composition, Exec, Execution, MachineOwner, Resource, ResourceTable, System, TableKind,
};
use top_state::{
    Scratch, StateError, Synced,
    file::{self, Directory, LoadReport, MediaPolicy, SessionChunk},
    xxh64,
};
use top_time::{DomainId, Time};
use top_wswan::{keys::Held, model::Model};

use crate::{
    Cartridge,
    machine::{Machine, TICKS_PER_CLOCK},
    state::Scalars,
};

/// Room kept after the last cut for the longest step.
const MAX_CUT: u64 = u64::MAX - 0x100_0000;

/// The processor, and the general DMA while it holds the processor.
const CPU: u8 = 0;

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(seed, b"WSWN V30MZ and system chip, revision 1")
    });

/// The static WonderSwan composition.
pub struct Wswan;

/// Construction failed before the machine reached its first edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerOnError {
    /// The boot ROM image does not have the size of the model's.
    BootRom,
    State(StateError),
}

impl Wswan {
    /// Powers a console on at tick zero.
    ///
    /// # Errors
    /// Refuses a boot ROM of the wrong size, or a state layout the kernel
    /// cannot represent.
    pub fn power_on(
        model: Model,
        cartridge: Cartridge,
        boot_rom: Option<Box<[u8]>>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        let bytes = model.boot_rom_bytes() as usize;
        if boot_rom.as_ref().is_some_and(|image| image.len() != bytes) {
            return Err(PowerOnError::BootRom);
        }
        let machine = Machine::new(model, cartridge, boot_rom);
        let identity = machine.identity();
        let mut synced = Synced::new(machine, instance, &identity).map_err(PowerOnError::State)?;
        synced.set_cut(Time::ngp(0));
        Ok(System::from_synced(synced))
    }
}

/// Whether a cut leaves room for the longest step.
pub(crate) const fn valid_cut(cut: Time) -> bool {
    matches!(cut.domain, DomainId::Ngp) && cut.edge <= MAX_CUT
}

impl Machine {
    /// The one static table of this board.
    #[must_use]
    pub const fn resource_table() -> &'static ResourceTable {
        &TABLE
    }
}

impl Composition for Wswan {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Ngp;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    fn reference_bounds(_: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        (from.domain == DomainId::Ngp && valid_cut(target) && from.edge <= target.edge)
            .then_some((from.edge, target.edge))
    }

    /// Runs steps up to the first boundary at or after the target. The sound
    /// samples of the run before are dropped.
    fn run<X: Exec>(machine: &mut Machine, exec: &mut Execution<'_, X>, _: u64) {
        machine.board.sound.clear_samples();
        let target = exec.target();
        while machine.clock() * TICKS_PER_CLOCK < target {
            let clocks = machine.step();
            exec.count(|counters| {
                let cpu = &mut counters.masters[usize::from(CPU)];
                cpu.steps += 1;
                cpu.cycles += u64::from(clocks);
            });
            exec.note_commit(CPU, machine.clock() * TICKS_PER_CLOCK);
        }
    }
}

mod owner {
    pub struct Key(());
    pub(super) const KEY: Key = Key(());
}

impl MachineOwner for Wswan {
    type Key = owner::Key;
}

/// Host access to a WonderSwan system at its published cut.
pub trait WswanExt {
    /// What the player holds from the cut on.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn wswan_set_keys(&mut self, held: Held) -> Result<(), StateError>;

    /// Presses the sound button of the console.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn wswan_sound_button(&mut self) -> Result<(), StateError>;

    /// Plugs the headphones in or out: which output the sound comes from.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn wswan_set_headphones(&mut self, plugged: bool) -> Result<(), StateError>;

    /// Switches the console off and on ([`Machine::reset`]).
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn wswan_reset(&mut self) -> Result<(), StateError>;

    /// Buffer length and directory entries of a state file.
    ///
    /// # Errors
    /// Returns the file codec's capacity or layout error.
    fn wswan_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// Writes a state file with the chunks of the session after the
    /// machine's, and returns its length.
    ///
    /// # Errors
    /// Refuses a short buffer, a provisional machine or a chunk key that is
    /// not a session's.
    fn wswan_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
        chunks: &[SessionChunk<'_>],
    ) -> Result<usize, file::Error>;

    /// Replaces the machine's state with a state file.
    ///
    /// # Errors
    /// Refuses an incompatible or invalid state and leaves the machine
    /// alone.
    fn wswan_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;
}

impl WswanExt for System<Wswan> {
    fn wswan_set_keys(&mut self, held: Held) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.set_keys(held);
            Ok(())
        })
    }

    fn wswan_sound_button(&mut self) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.board.volume_button();
            Ok(())
        })
    }

    fn wswan_set_headphones(&mut self, plugged: bool) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.board.set_headphones(plugged);
            Ok(())
        })
    }

    fn wswan_reset(&mut self) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.reset();
            Ok(())
        })
    }

    fn wswan_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn wswan_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
        chunks: &[SessionChunk<'_>],
    ) -> Result<usize, file::Error> {
        self.machine().params.with_file_identity(|id| {
            file::encode_with_session(self.state(), id, output, scratch, chunks)
        })
    }

    fn wswan_load_file(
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
