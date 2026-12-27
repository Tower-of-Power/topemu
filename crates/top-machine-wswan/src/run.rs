// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: composition, power-on and host access at a cut
//! (ADR-0051 §§4, 5 and 7).

use alloc::{boxed::Box, vec::Vec};
use core::num::NonZeroU64;

use top_bus::{
    Observer,
    av::{Field, FieldWriter, FrameSink},
};
use top_core::{
    Composition, Exec, Execution, MachineOwner, Resource, ResourceTable, Rewind, RunOutcome,
    System, TableKind,
};
use top_state::{
    Scratch, Slot, StateError, Synced,
    file::{self, Directory, LoadReport, MediaPolicy, SessionChunk},
    xxh64,
};
use top_time::{DomainId, Time, civil::ClockAct};
use top_wswan::{keys::Held, model::Model};

use crate::{
    Cartridge, TICKS_PER_CLOCK,
    machine::Machine,
    output::{self, Batches, Link, Output},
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
    /// A kept owner image must fill this console's EEPROM exactly.
    Eeprom,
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
        Self::power_on_kept(model, cartridge, boot_rom, None, instance)
    }

    /// Power on with the internal EEPROM shared by cartridges of this model.
    ///
    /// # Errors
    /// As [`Self::power_on`], also refusing an EEPROM of the wrong length.
    pub fn power_on_kept(
        model: Model,
        cartridge: Cartridge,
        boot_rom: Option<Box<[u8]>>,
        eeprom: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        let bytes = model.boot_rom_bytes() as usize;
        if boot_rom.as_ref().is_some_and(|image| image.len() != bytes) {
            return Err(PowerOnError::BootRom);
        }
        if eeprom.is_some_and(|bytes| bytes.len() != model.internal_eeprom_bytes() as usize) {
            return Err(PowerOnError::Eeprom);
        }
        let board = crate::Board::with_eeprom(model, cartridge, boot_rom, eeprom);
        let machine = Machine::from_board(board);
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

    /// Runs steps up to the first boundary at or after the target of the
    /// pass. With `field`, also up to the first end of a field after that
    /// tick. Returns the cut the machine is at.
    fn advance<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        field: Option<u64>,
        output: &mut impl Output,
    ) -> u64 {
        let target = exec.target();
        loop {
            let end = self.field_start().edge;
            if field.is_some_and(|from| end > from) {
                return end.min(target);
            }
            if self.now().edge >= target {
                return target;
            }
            let clocks = self.step_with(output);
            self.board.drain_sound(output);
            exec.count(|counters| {
                let cpu = &mut counters.masters[usize::from(CPU)];
                cpu.steps += 1;
                cpu.cycles += u64::from(clocks);
            });
            exec.note_commit(CPU, self.now().edge);
            if output.picture_due() {
                return self.now().edge.min(target);
            }
        }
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

    fn run<X: Exec>(machine: &mut Machine, exec: &mut Execution<'_, X>, _: u64) {
        machine.advance(exec, None, &mut ());
    }
}

/// Runs to a target, or to the end of the first field after the cut, and
/// delivers the output of the interval.
fn run_with_output<X: Exec>(
    system: &mut System<Wswan>,
    exec: &mut X,
    target: Time,
    to_field: bool,
    drives: Option<&mut Vec<(Time, u64)>>,
    recovery: &mut Slot<Machine>,
    output: &mut impl FrameSink,
) -> RunOutcome<<X::Obs as Observer>::Reason>
where
    X::Obs: Rewind,
{
    let from = system.cut();
    if !valid_cut(target) || target.edge < from.edge {
        return RunOutcome::InvalidTarget;
    }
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
    let mut batches = Batches::new(output);
    if let Some(drives) = drives {
        let mut link = Link {
            from: from.edge / TICKS_PER_CLOCK,
            limit: target.edge / TICKS_PER_CLOCK,
            drives,
        };
        let machine = pass.machine_mut();
        let now = machine.clock();
        link.advance(&mut machine.board, now);
        batches.link = Some(link);
    }
    let field = to_field.then_some(from.edge);
    let cut = Time::ngp(pass.machine_mut().advance(&mut run, field, &mut batches));
    batches.finish();
    pass.commit(cut);
    RunOutcome::Reached(cut)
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

    /// Adjusts the cartridge clock at the published cut (ADR-0069).
    ///
    /// # Errors
    /// Refuses a provisional machine or a cartridge without a clock.
    fn wswan_clock(&mut self, act: ClockAct) -> Result<(), StateError>;

    /// Switches the console off and on ([`Machine::reset`]).
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn wswan_reset(&mut self) -> Result<(), StateError>;

    /// Runs to `target` and delivers the fields and the sound of the
    /// interval (behaviour 14 of the crate header). Stops of a debugger are
    /// not supported yet.
    fn run_wswan_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// As [`Self::run_wswan_with_output`], but stops at the end of the first
    /// field after the cut if that comes before `limit`.
    fn run_wswan_field<X: Exec>(
        &mut self,
        exec: &mut X,
        limit: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Run a cabled machine to an exclusive target or the end of the first
    /// step that delivers a picture, collecting the drives of that interval.
    /// Use for every run from power-on, including after a bench restore.
    fn run_wswan_link(
        &mut self,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
        drives: &mut Vec<(Time, u64)>,
    ) -> RunOutcome<core::convert::Infallible>;

    /// Admit a cable frame at the published cut before the next step.
    ///
    /// # Errors
    /// Refuses a provisional machine or a malformed frame.
    fn wswan_receive(&mut self, value: u64) -> Result<(), StateError>;

    /// Closes the field that ends at the cut. `None` if none does.
    fn wswan_finish_field<'a>(&self, writer: FieldWriter<'a>) -> Option<Field<'a>>;

    /// Index of the next frame of the 48 kHz grid that a run delivers.
    fn wswan_audio_position(&self) -> u64;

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

    fn wswan_clock(&mut self, act: ClockAct) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            let clock = machine
                .board
                .cartridge
                .rtc
                .clock
                .as_mut()
                .ok_or(StateError::InvalidScalar)?;
            match act {
                ClockAct::Set(date) => {
                    clock.set_date(date);
                    clock.clear_phase();
                }
                ClockAct::Advance(seconds) => clock.advance_seconds(seconds),
            }
            Ok(())
        })
    }

    fn wswan_reset(&mut self) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.reset();
            Ok(())
        })
    }

    fn run_wswan_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        run_with_output(self, exec, target, false, None, recovery, output)
    }

    fn run_wswan_field<X: Exec>(
        &mut self,
        exec: &mut X,
        limit: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        run_with_output(self, exec, limit, true, None, recovery, output)
    }

    fn run_wswan_link(
        &mut self,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
        drives: &mut Vec<(Time, u64)>,
    ) -> RunOutcome<core::convert::Infallible> {
        run_with_output(
            self,
            &mut top_core::Play,
            target,
            false,
            Some(drives),
            recovery,
            output,
        )
    }

    fn wswan_receive(&mut self, value: u64) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine
                .board
                .receive_serial(value)
                .then_some(())
                .ok_or(StateError::InvalidScalar)
        })
    }

    fn wswan_finish_field<'a>(&self, writer: FieldWriter<'a>) -> Option<Field<'a>> {
        output::finish_field(self, writer)
    }

    fn wswan_audio_position(&self) -> u64 {
        output::audio_position(self)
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
