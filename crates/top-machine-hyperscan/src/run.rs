// SPDX-License-Identifier: MPL-2.0
//! Exact kernel composition, resource table, cut admission and host extension
//! methods for the Mattel `HyperScan` K4386 (ADR-0083).

use core::num::NonZeroU64;

use top_bus::{
    Observer,
    av::{Field, FieldWriter, FrameSink},
};
use top_core::{
    Composition, Exec, Execution, MachineOwner, Resource, ResourceTable, Rewind, RunFault,
    RunOutcome, System, TableKind, run::RunMark,
};
use top_disc::{LidAction, LidError};
use top_hyperscan::{Event, Sockets};
use top_score7::{Boundary, Request};
use top_state::{
    Scratch, Slot, StateError, Synced,
    file::{self, Directory, LoadReport, MediaPolicy},
    xxh64,
};
use top_time::{DomainId, HyperScanTimebase, Time};

use crate::{
    BEHAVIOUR_EPOCH, BuildError, FieldTarget, Machine, Scalars, SdramRam, Setup, output::Batches,
};

const _: () = {
    assert!(HyperScanTimebase::TICKS_PER_SECOND == top_spg290::TICKS_PER_SECOND);
    assert!(HyperScanTimebase::HOST_SAMPLE == top_hyperscan::AUDIO_PERIOD);
    assert!(
        top_hyperscan::AUDIO_PERIOD * top_audio::RATE as u64 == HyperScanTimebase::TICKS_PER_SECOND
    );
};

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(
            seed,
            b"HSCN Score7/SPG290A, TV/DMA/PPU/SPU/CD/CPU arbitration, revision 1",
        )
    });

impl Machine {
    /// Static Exact resource table of the `HyperScan` machine.
    #[must_use]
    pub const fn resource_table() -> &'static ResourceTable {
        &TABLE
    }

    fn advance<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        mut emit: impl FnMut(u64, Event, &top_spg290::Spg290),
    ) -> Result<(), (Time, RunFault)> {
        let target = exec.target();
        let discs = (!self.discs.discs().is_empty()).then_some(&self.discs);
        let parallel = self.parallel_rom.as_ref();
        let internal = self.internal_rom.as_deref().unwrap_or(&[]);
        let mut steps = 0_u64;
        let mut cycles = 0_u64;

        while self.board.now() < target {
            let remaining = target - self.board.now();
            let mut sockets = Sockets {
                ram: SdramRam(&mut self.sdram),
                parallel,
                internal,
            };
            match self.board.advance_with_ram(&mut sockets, discs, remaining) {
                Ok((_, event)) => {
                    if event.beat.is_some() {
                        cycles += 1;
                    }
                    if matches!(
                        event.boundary,
                        Some(
                            Boundary::Retired(_)
                                | Boundary::Breakpoint(_)
                                | Boundary::Exception { .. }
                        )
                    ) {
                        steps += 1;
                    }
                    emit(self.board.now(), event, &self.board.soc);
                }
                Err(fault) => {
                    // `self.board.now()` already advanced to the faulting tick;
                    // report the clean cut immediately before it so recovery
                    // replays the fault-free prefix.
                    let clean_cut = self.board.now().saturating_sub(1);
                    self.sync_internal_blocks();
                    return Err((Time::hyperscan(clean_cut), RunFault::Media(fault)));
                }
            }
        }
        exec.count(|counters| {
            counters.masters[0].cycles += cycles;
            counters.masters[0].steps += steps;
        });
        self.sync_internal_blocks();
        Ok(())
    }
}

/// Static kernel composition for the Mattel `HyperScan` K4386.
pub struct HyperScanSystem;

impl HyperScanSystem {
    /// Power on a `HyperScan` console at tick zero.
    ///
    /// # Errors
    /// Rejects invalid ROM images or an unrepresentable state layout.
    pub fn power_on(
        setup: Setup,
        instance: NonZeroU64,
    ) -> Result<Result<System<Self>, StateError>, BuildError> {
        let machine = Machine::new(setup)?;
        Ok(Self::start(machine, instance))
    }

    fn start(machine: Machine, instance: NonZeroU64) -> Result<System<Self>, StateError> {
        let identity = machine.identity();
        let mut synced = Synced::new(machine, instance, &identity)?;
        synced.set_cut(Time::hyperscan(0));
        Ok(System::from_synced(synced))
    }
}

impl Composition for HyperScanSystem {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::HyperScan;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    fn reference_bounds(_: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        HyperScanTimebase.reference_bounds(from, target)
    }

    fn device_can_stop(machine: &Machine) -> bool {
        !machine.discs.discs().is_empty()
    }

    fn run<X: Exec>(machine: &mut Machine, exec: &mut Execution<'_, X>, from: u64) {
        let _ = Self::run_interval(machine, exec, from, Time::hyperscan(exec.target()));
    }

    fn run_interval<X: Exec>(
        machine: &mut Machine,
        exec: &mut Execution<'_, X>,
        _: u64,
        _: Time,
    ) -> Result<(), (Time, RunFault)> {
        machine.advance(exec, |_, _, _| {})
    }
}

pub struct Key(());

impl MachineOwner for HyperScanSystem {
    type Key = Key;
}

/// Host operations at a published `HyperScan` cut.
pub trait HyperScanExt {
    /// Apply a mechanical lid action (`Open`, `Insert`, `Remove`, `Close`) at
    /// the current cut.
    ///
    /// # Errors
    /// Refuses a provisional cut or an illegal lid action.
    fn hyperscan_move_lid(&mut self, action: LidAction)
    -> Result<Result<(), LidError>, StateError>;

    /// Offer one external DMA beat into the board arbiter at the current cut
    /// (SDRAM or PPU palette, non-fetch).
    ///
    /// # Errors
    /// Refuses a provisional cut.
    fn hyperscan_queue_dma(&mut self, request: Request) -> Result<bool, StateError>;

    /// Set extra AHB wait edges applied to subsequent bus grants.
    ///
    /// # Errors
    /// Refuses a provisional cut.
    fn hyperscan_set_waits(&mut self, edges: u8) -> Result<(), StateError>;

    /// Drive external SPG290A IRQ level pins (`0..40`) at the current cut.
    ///
    /// # Errors
    /// Refuses a provisional cut.
    fn hyperscan_set_irqs(&mut self, sources: u64) -> Result<(), StateError>;

    /// Write one aligned SPG290A register at the current cut (used by host
    /// harnesses and tests).
    ///
    /// # Errors
    /// Refuses a provisional cut.
    fn hyperscan_write_soc(
        &mut self,
        address: u32,
        data: u32,
        mask: u32,
    ) -> Result<bool, StateError>;

    /// Write aligned words directly into physical SDRAM at the current cut
    /// (dirty-tracking every touched 4 KiB page).
    ///
    /// # Errors
    /// Refuses a provisional cut.
    fn hyperscan_write_sdram(&mut self, offset: usize, bytes: &[u8]) -> Result<bool, StateError>;

    /// Advance `[cut, target)` and emit RGB888 TV scanlines and 48 kHz stereo
    /// PCM into `output`.
    fn run_hyperscan_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Zero-based index of the next canonical 48 kHz stereo PCM pair.
    fn hyperscan_audio_position(&self) -> u64;

    /// Next canonical TV field target within the live grid.
    fn hyperscan_field_target(&self) -> Option<FieldTarget>;

    /// Close a captured TV field after reaching its target cut.
    fn hyperscan_finish_field<'a>(
        &self,
        field: FieldTarget,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>>;

    /// Buffer bytes and directory entries needed to encode a state file.
    ///
    /// # Errors
    /// Returns a capacity or layout error if the state cannot be represented.
    fn hyperscan_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// Encode the current cut as a portable state file.
    ///
    /// # Errors
    /// Rejects a provisional cut, short buffer or invalid layout.
    fn hyperscan_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error>;

    /// Atomically decode and restore a state file.
    ///
    /// # Errors
    /// Refuses mismatched identity, wrong epoch or invalid scalars without
    /// mutating the live machine.
    fn hyperscan_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;
}

impl HyperScanExt for System<HyperScanSystem> {
    fn hyperscan_move_lid(
        &mut self,
        action: LidAction,
    ) -> Result<Result<(), LidError>, StateError> {
        let mut outcome = Ok(());
        self.access(&Key(())).admit(|machine| {
            outcome = machine.board.move_lid(&machine.discs, action);
            if outcome.is_ok() {
                machine.sync_internal_blocks();
            }
            Ok(())
        })?;
        Ok(outcome)
    }

    fn hyperscan_queue_dma(&mut self, request: Request) -> Result<bool, StateError> {
        let mut accepted = false;
        self.access(&Key(())).admit(|machine| {
            accepted = machine.board.queue_dma(request);
            Ok(())
        })?;
        Ok(accepted)
    }

    fn hyperscan_set_waits(&mut self, edges: u8) -> Result<(), StateError> {
        self.access(&Key(())).admit(|machine| {
            machine.board.set_waits(edges);
            Ok(())
        })
    }

    fn hyperscan_set_irqs(&mut self, sources: u64) -> Result<(), StateError> {
        self.access(&Key(())).admit(|machine| {
            machine.board.soc.set_irqs(sources);
            Ok(())
        })
    }

    fn hyperscan_write_soc(
        &mut self,
        address: u32,
        data: u32,
        mask: u32,
    ) -> Result<bool, StateError> {
        let mut written = false;
        self.access(&Key(())).admit(|machine| {
            written = machine.board.soc.write(address, data, mask);
            if written {
                machine.sync_internal_blocks();
            }
            Ok(())
        })?;
        Ok(written)
    }

    fn hyperscan_write_sdram(&mut self, offset: usize, bytes: &[u8]) -> Result<bool, StateError> {
        let mut ok = false;
        self.access(&Key(())).admit(|machine| {
            ok = machine.sdram.write(offset, bytes);
            Ok(())
        })?;
        Ok(ok)
    }

    fn run_hyperscan_with_output<X: Exec>(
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
        if HyperScanSystem::reference_bounds(self.machine(), from, target).is_none() {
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
        let has_media = !self.machine().discs.discs().is_empty();
        if has_media {
            if let Err(error) = self.save(recovery) {
                return RunOutcome::StateError(error);
            }
        }
        let entry = RunMark::take(exec);
        let result = {
            let mut access = self.access(&Key(()));
            let mut pass = access.begin_pass();
            let mut run = Execution::new_reference(exec, target, &TABLE);
            let mut batches = Batches::new(output);
            let outcome = pass
                .machine_mut()
                .advance(&mut run, |tick, event, soc| batches.emit(tick, event, soc));
            batches.finish();
            if outcome.is_ok() {
                pass.commit(target);
            }
            outcome
        };
        match result {
            Ok(()) => RunOutcome::Reached(target),
            Err(fault) => match self
                .access(&Key(()))
                .retain_fault_prefix(exec, &TABLE, recovery, &entry, from, fault)
            {
                Ok((cut, RunFault::Media(fault))) => RunOutcome::MediaFault { cut, fault },
                Ok((cut, RunFault::UnknownHardware(evidence))) => {
                    RunOutcome::UnknownHardware { cut, evidence }
                }
                Err(error) => RunOutcome::StateError(error),
            },
        }
    }

    fn hyperscan_audio_position(&self) -> u64 {
        self.machine().board.audio_position()
    }

    fn hyperscan_field_target(&self) -> Option<FieldTarget> {
        FieldTarget::next(&self.machine().board.soc, self.cut())
    }

    fn hyperscan_finish_field<'a>(
        &self,
        field: FieldTarget,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>> {
        field.finish(&self.machine().board.soc, self.cut(), writer)
    }

    fn hyperscan_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .params
            .with_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn hyperscan_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error> {
        self.machine()
            .params
            .with_identity(|id| file::encode(self.state(), id, output, scratch))
    }

    fn hyperscan_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error> {
        let params = self.machine().params.clone();
        params.with_identity(|id| {
            self.access(&Key(())).replace_state(|state| {
                if file::image_epoch(input)? < u32::from(BEHAVIOUR_EPOCH) {
                    return Err(file::Error::Identity("behaviour epoch"));
                }
                file::decode(state, id, input, scratch, directory, MediaPolicy::Require)
            })
        })
    }
}
