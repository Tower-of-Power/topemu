// SPDX-License-Identifier: MPL-2.0
//! CPS Changer kernel composition and typed state access.
use crate::{EPOCH, Machine, Output, Pad, Scalars};
use core::num::NonZeroU64;
use top_arcade::{GameDef, LoadedRegions};
use top_core::{
    Composition, Exec, Execution, MachineOwner, Observer, Resource, ResourceTable, Rewind,
    RunOutcome, System, TableKind,
};
use top_state::MachineIdentity;
use top_state::{
    Form, Scratch, Slot, StateError, Synced,
    file::{self, Directory, LoadReport, MediaPolicy, SessionChunk},
    xxh64,
};
use top_time::{DomainId, Time};

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(seed, b"CPSC single board master v1")
    });

pub struct CpsChanger;

impl CpsChanger {
    /// Start a verified SFZ game unit on the home wiring.
    ///
    /// # Errors
    /// Rejects cabinet sets, incompatible regions or a malformed state layout.
    pub fn from_game(
        game: &'static GameDef,
        regions: &LoadedRegions,
        instance: NonZeroU64,
    ) -> Result<System<Self>, StateError> {
        let machine = Machine::new(game, regions)?;
        let identity = MachineIdentity {
            fingerprint: machine.media.fingerprint,
            behaviour_epoch: EPOCH,
            tables: TABLE.fingerprint(),
            continuations: &top_core::cpu_identity::continuation_identity(),
            host_event_capacity: 0,
        };
        let mut synced = Synced::new(machine, instance, &identity)?;
        synced.set_cut(Time::arcade(0));
        Ok(System::from_synced(synced))
    }
}
impl Composition for CpsChanger {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Arcade;
    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }
    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.board.scalars()
    }
    fn run<X: Exec>(machine: &mut Machine, exec: &mut Execution<'_, X>, _: u64) {
        machine.advance(exec, |_, _| {});
    }
}

mod owner {
    pub struct Key(());
    pub(super) const KEY: Key = Key(());
}
impl MachineOwner for CpsChanger {
    type Key = owner::Key;
}
impl Machine {
    #[must_use]
    pub const fn resource_table() -> &'static ResourceTable {
        &TABLE
    }
}
/// Host access to a CPS Changer system at its published cut.
pub trait CpsChangerExt {
    /// What the player holds from the cut on.
    ///
    /// # Errors
    /// Refuses a provisional machine or undefined player bits.
    fn changer_set_inputs(&mut self, inputs: [Pad; 2]) -> Result<(), StateError>;

    /// Presses the reset button.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn changer_reset(&mut self) -> Result<(), StateError>;

    /// Runs to the exclusive target and gives picture and sound to `sink`.
    fn run_changer_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        sink: impl FnMut(u64, Output<'_>),
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Buffer length and directory entries of a state file.
    ///
    /// # Errors
    /// Returns the file codec's capacity or layout error.
    fn changer_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// Writes a state file with the chunks of the session after the
    /// machine's, and returns its length.
    ///
    /// # Errors
    /// Refuses a short buffer, a provisional machine or a chunk key that is
    /// not a session's.
    fn changer_save_file(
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
    fn changer_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;

    /// Digest of the launch: model, media, wiring and behaviour epoch.
    fn changer_fingerprint(&self) -> [u8; 16];

    /// Length of the state image of [`CpsChangerExt::changer_encode`].
    fn changer_positional_len(&self) -> usize;

    /// Writes the state in the compact form of this build, for rewind.
    ///
    /// # Errors
    /// Refuses a short buffer or a provisional machine.
    fn changer_encode(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError>;

    /// Replaces the machine's state with a compact image.
    ///
    /// # Errors
    /// Refuses an incompatible or invalid image and leaves the machine
    /// alone.
    fn changer_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError>;
}

impl CpsChangerExt for System<CpsChanger> {
    fn changer_set_inputs(&mut self, inputs: [Pad; 2]) -> Result<(), StateError> {
        self.access(&owner::KEY)
            .admit(|machine| machine.set_inputs(inputs))
    }

    fn changer_reset(&mut self) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.board.reset();
            Ok(())
        })
    }

    fn run_changer_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        sink: impl FnMut(u64, Output<'_>),
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        let from = self.cut();
        if CpsChanger::reference_bounds(self.machine(), from, target).is_none() {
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
        let mut access = self.access(&owner::KEY);
        let mut pass = access.begin_pass();
        let mut run = Execution::new_reference(exec, target, &TABLE);
        pass.machine_mut().advance(&mut run, sink);
        pass.commit(target);
        RunOutcome::Reached(target)
    }

    fn changer_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .media
            .with_file_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn changer_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
        chunks: &[SessionChunk<'_>],
    ) -> Result<usize, file::Error> {
        self.machine().media.with_file_identity(|id| {
            file::encode_with_session(self.state(), id, output, scratch, chunks)
        })
    }

    fn changer_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error> {
        let params = self.machine().media;
        params.with_file_identity(|id| {
            self.access(&owner::KEY).replace_state(|state| {
                file::decode(state, id, input, scratch, directory, MediaPolicy::Require)
            })
        })
    }

    fn changer_fingerprint(&self) -> [u8; 16] {
        self.machine().media.fingerprint
    }

    fn changer_positional_len(&self) -> usize {
        top_state::size_bound(self.state())
    }

    fn changer_encode(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        top_state::encode(self.state(), Form::Positional, output, scratch)
    }

    fn changer_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        self.access(&owner::KEY)
            .replace_state(|state| top_state::decode(state, Form::Positional, input, scratch))
    }
}
