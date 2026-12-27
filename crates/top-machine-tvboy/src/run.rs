// SPDX-License-Identifier: MPL-2.0
//! One master, arbitrary exclusive cuts and contact changes at the published time.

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
    file::{self, Directory, LoadReport, MediaPolicy},
    xxh64,
};
use top_time::{DomainId, PcfxTimebase, Time};
use top_tvboy::Output;

use crate::{
    Board, Button, CLOCK_TICKS, Cartridge, FieldTarget, Firmware, Machine, Parameters,
    SAMPLE_TICKS, Scalars, TICKS_PER_SECOND, output::Batches,
};

const _: () = {
    assert!(PcfxTimebase::RATE == TICKS_PER_SECOND);
    assert!(PcfxTimebase::SAMPLE == SAMPLE_TICKS);
    assert!(SAMPLE_TICKS * top_audio::RATE as u64 == TICKS_PER_SECOND);
};

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(
            seed,
            b"TVBY 6801/6847, contacts then fetch then E, revision 1",
        )
    });

impl Machine {
    #[must_use]
    pub const fn resource_table() -> &'static ResourceTable {
        &TABLE
    }

    fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, emit: impl FnMut(u64, Output)) {
        let start = self.board.tick();
        let end = exec.target();
        self.board
            .run_until(end, emit)
            .expect("live TV Boy interval");
        exec.count(|counters| {
            let clocks = end.div_ceil(CLOCK_TICKS) - start.div_ceil(CLOCK_TICKS);
            counters.masters[0].internal_clocks += clocks;
            let phase = u64::from(self.board.mcu().signals().phase as u8);
            let cycles = (clocks + 3 - phase) / 4;
            counters.masters[0].cycles += cycles;
            counters.masters[0].steps += cycles;
        });
    }
}

/// Kernel composition for both retail MCU variants.
pub struct TvBoy;

impl TvBoy {
    /// Start a resolved cartridge and character generator at dot zero.
    ///
    /// # Errors
    /// Returns the kernel error for an unrepresentable state layout.
    pub fn power_on(
        slot: Cartridge,
        firmware: &Firmware,
        instance: NonZeroU64,
    ) -> Result<System<Self>, StateError> {
        let params = Parameters::new(&slot, firmware);
        let board = Board::new(slot, firmware.rows);
        Self::start(Machine { board, params }, instance)
    }

    /// Start a fresh system with the same fitted MCU and masks.
    ///
    /// # Errors
    /// Returns the kernel error for an unrepresentable state layout.
    pub fn power_cycle(
        system: &System<Self>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, StateError> {
        let machine = system.machine();
        let board = machine.board.power_cycle();
        let params = machine.params;
        Self::start(Machine { board, params }, instance)
    }

    fn start(machine: Machine, instance: NonZeroU64) -> Result<System<Self>, StateError> {
        let identity = machine.identity();
        let mut synced = Synced::new(machine, instance, &identity)?;
        synced.set_cut(Time::pcfx(0));
        Ok(System::from_synced(synced))
    }
}

impl Composition for TvBoy {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Pcfx;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.board.scalars()
    }

    fn reference_bounds(_: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        PcfxTimebase.reference_bounds(from, target)
    }

    fn run<X: Exec>(machine: &mut Machine, exec: &mut Execution<'_, X>, _: u64) {
        machine.advance(exec, |_, _| {});
    }
}

pub struct Key(());

impl MachineOwner for TvBoy {
    type Key = Key;
}

/// Host operations at a published TV Boy cut.
pub trait TvBoyExt {
    /// Apply a contact from this cut onwards, before any coincident port read.
    ///
    /// # Errors
    /// Rejects a provisional cut.
    fn tvboy_set_button(&mut self, button: Button, pressed: bool) -> Result<(), StateError>;

    /// Reset the cartridge MCU, leaving the console powered.
    ///
    /// # Errors
    /// Rejects a provisional cut.
    fn tvboy_reset(&mut self) -> Result<(), StateError>;

    /// Emit the interval up to the exclusive target, in board ticks.
    fn run_tvboy_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Zero-based index of the next PCM frame.
    fn tvboy_audio_position(&self) -> u64;

    /// Next field boundary within the live grid.
    fn tvboy_field_target(&self) -> Option<FieldTarget>;

    /// Close a capture after reaching its target.
    fn tvboy_finish_field<'a>(
        &self,
        field: FieldTarget,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>>;

    /// # Errors
    /// Returns a layout or capacity error if the file cannot be represented.
    fn tvboy_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// # Errors
    /// Rejects a provisional cut, short buffer or invalid layout.
    fn tvboy_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error>;

    /// # Errors
    /// Refuses incompatible attachments or an invalid continuation atomically.
    fn tvboy_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;
}

impl TvBoyExt for System<TvBoy> {
    fn tvboy_set_button(&mut self, button: Button, pressed: bool) -> Result<(), StateError> {
        self.access(&Key(())).admit(|machine| {
            machine.board.inputs.set_button(button, pressed);
            Ok(())
        })
    }

    fn tvboy_reset(&mut self) -> Result<(), StateError> {
        self.access(&Key(())).admit(|machine| {
            machine.board.reset();
            Ok(())
        })
    }

    fn run_tvboy_with_output<X: Exec>(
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
        if TvBoy::reference_bounds(self.machine(), from, target).is_none() {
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
        let mut access = self.access(&Key(()));
        let mut pass = access.begin_pass();
        let mut run = Execution::new_reference(exec, target, &TABLE);
        let mut batches = Batches::new(output);
        pass.machine_mut()
            .advance(&mut run, |tick, event| batches.emit(tick, event));
        batches.finish();
        pass.commit(target);
        RunOutcome::Reached(target)
    }

    fn tvboy_audio_position(&self) -> u64 {
        self.cut().edge.saturating_sub(1) / SAMPLE_TICKS
    }

    fn tvboy_field_target(&self) -> Option<FieldTarget> {
        FieldTarget::next(self.cut())
    }

    fn tvboy_finish_field<'a>(
        &self,
        field: FieldTarget,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>> {
        field.finish(self.cut(), writer)
    }

    fn tvboy_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .params
            .with_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn tvboy_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error> {
        self.machine()
            .params
            .with_identity(|id| file::encode(self.state(), id, output, scratch))
    }

    fn tvboy_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error> {
        let params = self.machine().params;
        params.with_identity(|id| {
            self.access(&Key(())).replace_state(|state| {
                // There is no predecessor from which to migrate.
                if file::image_epoch(input)? < u32::from(crate::BEHAVIOUR_EPOCH) {
                    return Err(file::Error::Identity("behaviour epoch"));
                }
                file::decode(state, id, input, scratch, directory, MediaPolicy::Require)
            })
        })
    }
}
