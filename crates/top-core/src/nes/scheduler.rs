// SPDX-License-Identifier: MPL-2.0
//! `Composition` for `System<Nes>`, frame cuts, and ADR-0013 stoppable execution.

use alloc::vec::Vec;
use core::{convert::Infallible, num::NonZeroU64};
use sha2::{Digest, Sha256};
use top_6502::{DebugPokeError, DebugRegister, Registers};
use top_bus::{Observer, SourceId, av};
use top_state::{MachineIdentity, Slot, StateError, Synced};
use top_time::{DomainId, NesTimebase, Time};

use super::{
    Nes,
    dma::{DmaState, DmcTransfer, ScriptedDmcRequester},
    machine::{NesMachine, NesPowerOnError, NesRasterPosition},
    nrom::NromCart,
    profile::NesConfig,
    state::{Core1Snapshot, Core1SnapshotError, NesScalars},
};
use crate::{
    Inspect, Play, Rewind, RuleMatch, RunOutcome, StopRequest, StopSite, System,
    exec::{
        Composition, DebugHistory, Exec, Execution, Hit, Pass, Resource, ResourceTable, RunMark,
        TableKind, flatten, site_order, take_ties,
    },
};

const POLICY: &[u8] = b"NES/RP2A03-RP2A07/tie-v1/frame-cut-1/expmix-1";
const BEHAVIOUR_EPOCH: u32 = 3;

static TABLE: ResourceTable = ResourceTable::exact::<1, { Resource::COUNT }>(|seed| seed);

impl Composition for Nes {
    type Machine = NesMachine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Nes;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn reference_bounds(machine: &NesMachine, from: Time, target: Time) -> Option<(u64, u64)> {
        machine
            .config
            .profile
            .timebase()
            .reference_bounds(from, target)
    }

    fn scalar_seed(machine: &NesMachine) -> NesScalars {
        machine.scalars()
    }

    fn run<X: Exec>(machine: &mut NesMachine, exec: &mut Execution<'_, X>, from: u64) {
        machine.advance(exec, from, false, None, &mut ());
    }
}

/// Reusable recovery and tie-probing slots for bounded and stoppable NES runs.
pub struct NesFrameWorkspace<'a> {
    pub recovery: &'a mut Slot<NesMachine>,
    pub equality: &'a mut Slot<NesMachine>,
}

/// Result of a bounded NES frame run.
#[derive(Debug, PartialEq, Eq)]
pub struct NesFrameRun<R> {
    pub outcome: RunOutcome<R>,
    /// `true` when the run stopped at the exclusive `VBlank` frame cut.
    pub frame_cut: bool,
}

impl System<Nes> {
    /// Power on a NES / Famicom / Dendy console from a raw iNES / NES 2.0 NROM image.
    ///
    /// # Errors
    /// Rejects invalid boot configuration, invalid or non-NROM images, and invalid
    /// state layouts.
    pub fn nes_power_on(
        config: NesConfig,
        ines_bytes: &[u8],
        instance: NonZeroU64,
    ) -> Result<Self, NesPowerOnError> {
        let cart =
            NromCart::from_ines(ines_bytes, config.nrom_prg_ram).map_err(NesPowerOnError::Cart)?;
        Self::nes_power_on_cart(config, cart, instance)
    }

    /// Power on a NES / Famicom / Dendy console with a pre-validated [`NromCart`].
    ///
    /// # Errors
    /// Rejects invalid boot configuration or state layout.
    pub fn nes_power_on_cart(
        config: NesConfig,
        cart: NromCart,
        instance: NonZeroU64,
    ) -> Result<Self, NesPowerOnError> {
        let fingerprint = compute_fingerprint(config, &cart);
        let machine = NesMachine::cold(config, cart)?;
        let mut synced = Synced::new(
            machine,
            instance,
            &MachineIdentity {
                fingerprint,
                behaviour_epoch: BEHAVIOUR_EPOCH,
                tables: TABLE.fingerprint(),
                continuations: &[],
                host_event_capacity: 0,
            },
        )
        .map_err(NesPowerOnError::State)?;
        synced.set_cut(Time::nes(0));
        Ok(Self::new(synced))
    }

    /// Advance to an exclusive target and emit canonical 48 kHz NES APU PCM.
    pub fn nes_run_until_audio(
        &mut self,
        exec: &mut Play,
        target: Time,
        output: &mut impl av::AudioSink,
    ) -> RunOutcome<Infallible> {
        let from = self.cut();
        if Nes::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if let Err(error) = self.machine.canonical() {
            return RunOutcome::StateError(error);
        }
        if target != from {
            self.machine.begin_provisional();
            let mut run = Execution::new_reference(exec, target, Nes::table(TableKind::Fast));
            self.machine
                .sys
                .advance_with_audio(&mut run, from.edge, false, None, output);
            self.machine.set_cut(target);
        }
        RunOutcome::Reached(target)
    }

    /// Apply a console warm reset (`S-NES-SYS` §6).
    ///
    /// `Nes001` and `PalNes` reset CPU, APU, and PPU; `Nes101`, `FamicomRf`,
    /// `AvFamicom`, and timing-only `Dendy` keep the PPU running. WRAM is preserved.
    pub fn nes_reset(&mut self) {
        self.machine.sys.warm_reset();
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
    }

    /// Update live controller button state for port `0` or `1`.
    pub fn set_pad(&mut self, port: usize, buttons: u8) {
        self.machine.sys.joy.set_pad(port, buttons);
    }

    /// Update live controller-2 microphone input (`FamicomRf`).
    pub fn set_pad2_mic(&mut self, active: bool) {
        self.machine.sys.joy.set_mic(active);
    }

    /// Predict the exclusive tick of the next `VBlank` frame cut (`frame_cut = 1`).
    #[must_use]
    pub fn next_frame_cut(&self) -> Time {
        self.machine.sys.next_frame_cut()
    }

    /// Active boot configuration.
    #[must_use]
    pub const fn nes_config(&self) -> NesConfig {
        self.machine.sys.config()
    }

    /// Current held pre-routing expansion-audio stem (signed Q15).
    #[must_use]
    pub const fn nes_expansion_sample(&self) -> i16 {
        self.machine.sys.expansion_sample()
    }

    /// Update the held expansion-audio stem routed through the console's
    /// expansion-audio profile and versioned mixer (ADR-0029 §5.2).
    pub fn nes_set_expansion_sample(&mut self, sample: i16) {
        self.machine.sys.set_expansion_sample(sample);
    }

    /// 128-bit compatibility identity fingerprint bound into `MachineIdentity`.
    #[must_use]
    pub const fn nes_identity_fingerprint(&self) -> [u8; 16] {
        self.machine.identity_fingerprint()
    }

    /// Active Ricoh 6502 registers.
    #[must_use]
    pub fn registers(&self) -> Registers {
        self.machine.sys.registers()
    }

    /// Total CPU `M2` cycles completed since cold boot.
    #[must_use]
    pub const fn m2_cycle(&self) -> u64 {
        self.machine.sys.m2_cycle()
    }

    /// Whether the Ricoh CPU stands between instructions (safe for [`Self::nes_debug_poke`]).
    #[must_use]
    pub fn cpu_between_instructions(&self) -> bool {
        self.machine.sys.cpu.debug_between_instructions()
    }

    /// Poke a CPU register between instructions (debugger / `nestest` `$C000` entry).
    ///
    /// # Errors
    /// Returns [`DebugPokeError`] if the CPU is mid-instruction or `value` is out of range.
    pub fn nes_debug_poke(
        &mut self,
        register: DebugRegister,
        value: u32,
    ) -> Result<(), DebugPokeError> {
        self.machine.sys.cpu.debug_poke(register, value)?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// Side-effect-free PPU raster position.
    #[must_use]
    pub fn raster_position(&self) -> NesRasterPosition {
        self.machine.sys.raster_position()
    }

    /// Canonical `NESV` v1 video metadata for the active/just-completed field.
    #[must_use]
    pub const fn nes_video_metadata(&self) -> top_ppu::NesVideoMetadata {
        self.machine.sys.video_metadata()
    }

    /// Side-effect-free peek of the 16-bit CPU address space (`$0000–$FFFF`).
    #[must_use]
    pub fn peek_cpu(&self, addr: u16) -> u8 {
        self.machine.sys.peek_cpu(addr)
    }

    /// Side-effect-free peek of the 14-bit PPU address space (`$0000–$3FFF`).
    #[must_use]
    pub fn peek_ppu(&self, addr14: u16) -> u8 {
        self.machine.sys.peek_ppu(addr14)
    }

    /// Side-effect-free peek of primary OAM (`0..=255`).
    #[must_use]
    pub fn peek_oam(&self, index: u8) -> u8 {
        self.machine.sys.peek_oam(index)
    }

    /// Side-effect-free peek of palette RAM (`0..=31`).
    #[must_use]
    pub fn peek_palette(&self, index: u8) -> u8 {
        self.machine.sys.peek_palette(index)
    }

    /// Side-effect-free view of the shared OAM/DMC DMA arbiter scalar state.
    #[must_use]
    pub const fn dma_state(&self) -> &DmaState {
        self.machine.sys.dma_state()
    }

    /// Attach a deterministic scripted DMC requester for `#591` DMA fixtures.
    pub fn attach_scripted_dmc(&mut self, requester: ScriptedDmcRequester) {
        self.machine.sys.attach_scripted_dmc(requester);
    }

    /// Replace or detach the scripted DMC requester.
    pub fn set_scripted_dmc(&mut self, requester: Option<ScriptedDmcRequester>) {
        self.machine.sys.set_scripted_dmc(requester);
    }

    /// Detach any scripted DMC requester.
    pub fn clear_scripted_dmc(&mut self) {
        self.machine.sys.clear_scripted_dmc();
    }

    /// Consume and return the most recently completed DMC sample fetch, if any.
    #[must_use]
    pub fn take_dmc_sample(&mut self) -> Option<DmcTransfer> {
        self.machine.sys.take_dmc_sample()
    }

    /// Capture a private deterministic Core1 fixture snapshot at the current cut.
    ///
    /// # Errors
    /// Refuses capture if the machine is in a provisional state.
    pub fn nes_capture_core1_snapshot(&self) -> Result<Core1Snapshot, Core1SnapshotError> {
        self.machine
            .canonical()
            .map_err(Core1SnapshotError::InvalidState)?;
        Ok(Core1Snapshot::capture(&self.machine.sys, self.cut()))
    }

    /// Validate and atomically restore a private Core1 fixture snapshot.
    ///
    /// # Errors
    /// Rejects incompatible or corrupt snapshots without mutating live machine state.
    pub fn nes_restore_core1_snapshot(
        &mut self,
        snapshot: &Core1Snapshot,
    ) -> Result<(), Core1SnapshotError> {
        snapshot.restore_into(&mut self.machine.sys)?;
        self.machine.set_cut(snapshot.cut);
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// Advance to an exact target while emitting canonical `SourceId::NesPpu` dots to `output`.
    pub fn nes_run_until_video(
        &mut self,
        exec: &mut Play,
        target: Time,
        output: &mut impl av::FrameSink,
    ) -> RunOutcome<Infallible> {
        let from = self.cut();
        if Nes::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if let Err(error) = self.machine.canonical() {
            return RunOutcome::StateError(error);
        }
        if target == from {
            return RunOutcome::Reached(from);
        }
        self.machine.begin_provisional();
        let mut run = Execution::new_reference(exec, target, &TABLE);
        self.machine
            .sys
            .advance(&mut run, from.edge, false, None, output);
        self.machine.set_cut(target);
        RunOutcome::Reached(target)
    }

    /// Advance up to the next exclusive `VBlank` frame cut or `horizon`, emitting
    /// canonical `SourceId::NesPpu` dots to `output`.
    pub fn nes_run_frame_video(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        workspace: &mut NesFrameWorkspace<'_>,
        output: &mut impl av::FrameSink,
    ) -> NesFrameRun<Infallible> {
        let from = self.cut();
        let outcome = if Nes::reference_bounds(&self.machine.sys, from, horizon).is_none() {
            RunOutcome::InvalidTarget
        } else if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| workspace.recovery.check(&self.machine))
        {
            RunOutcome::StateError(error)
        } else if horizon == from {
            RunOutcome::Reached(from)
        } else {
            self.machine.begin_provisional();
            let mut run = Execution::new_reference(exec, horizon, &TABLE);
            self.machine
                .sys
                .advance(&mut run, from.edge, true, None, output);
            let cut = Time::nes(run.stop_at);
            self.machine.set_cut(cut);
            RunOutcome::Reached(cut)
        };
        let frame_cut = matches!(
            outcome,
            RunOutcome::Reached(cut) if cut.edge > from.edge && self.at_vblank_frame_cut(cut)
        );
        NesFrameRun { outcome, frame_cut }
    }

    /// Advance with ADR-0013 debugger stop discovery, replay, and tie collection
    /// up to `target` (exclusive).
    pub fn run_stoppable<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        workspace: &mut NesFrameWorkspace<'_>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.run_observed(exec, target, workspace, false, None, None)
    }

    /// Advance up to the next exclusive `VBlank` frame cut or `horizon`,
    /// collecting all ADR-0013 stop matches (including optional `LineStart`
    /// and `FieldEnd` rules).
    pub fn nes_run_frame_stoppable<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        horizon: Time,
        workspace: &mut NesFrameWorkspace<'_>,
        line_step: Option<(u16, RuleMatch<R>)>,
        frame_step: Option<RuleMatch<R>>,
    ) -> NesFrameRun<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        let from = self.cut();
        let outcome = self.run_observed(exec, horizon, workspace, true, line_step, frame_step);
        let frame_cut = match &outcome {
            RunOutcome::Reached(cut) | RunOutcome::Stopped { cut, .. } => {
                cut.edge > from.edge && self.at_vblank_frame_cut(*cut)
            }
            _ => false,
        };
        NesFrameRun { outcome, frame_cut }
    }

    fn at_vblank_frame_cut(&self, cut: Time) -> bool {
        let tb = self.machine.sys.config.profile.timebase();
        let m = &self.machine.sys;
        m.board.next_ppu_dot_at == cut.edge
            && m.ppu.state.line == tb.vblank_start_line()
            && m.ppu.state.dot == 1
    }

    fn at_line_start(&self, cut: Time, raster: u16) -> bool {
        let m = &self.machine.sys;
        m.board.next_ppu_dot_at == cut.edge && m.ppu.state.line == raster && m.ppu.state.dot == 0
    }

    fn run_observed<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        horizon: Time,
        workspace: &mut NesFrameWorkspace<'_>,
        stop_on_frame_cut: bool,
        line_step: Option<(u16, RuleMatch<R>)>,
        frame_step: Option<RuleMatch<R>>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        let from = self.cut();
        if Nes::reference_bounds(&self.machine.sys, from, horizon).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if !exec.stopping {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = workspace
            .equality
            .check(&self.machine)
            .and_then(|()| self.save(workspace.recovery))
        {
            return RunOutcome::StateError(error);
        }
        if from == horizon {
            return RunOutcome::Reached(from);
        }
        if let Some(history) = exec.history {
            if history.instance != self.machine.instance()
                || history.epoch != self.debug_epoch
                || history.cut != from
            {
                exec.invalidate_history();
            } else if history.admissions != self.debug_admissions {
                exec.resume.clear();
            }
        }

        let stop_on_line = line_step.as_ref().map(|&(raster, _)| raster);
        let table = Nes::table(exec.table);
        let entry = RunMark::take(exec);
        let mut run = Execution::new_reference(exec, horizon, table);
        run.pass = Pass::Armed;
        run.from = from.edge;
        run.with_matches();
        self.machine.begin_provisional();
        self.machine.sys.advance(
            &mut run,
            from.edge,
            stop_on_frame_cut,
            stop_on_line,
            &mut (),
        );
        let cut = Time::nes(run.stop_at);
        let mut ties = Vec::new();
        take_ties(&mut run.requests, cut.edge, &mut ties);

        if run.through.is_some_and(|at| at >= cut.edge) {
            entry.restore(run.exec);
            if let Err(err) = top_state::load(&mut self.machine, workspace.recovery) {
                return RunOutcome::StateError(err);
            }
            self.machine.begin_provisional();
            let mut retain = Execution::new_reference(run.exec, cut, table);
            retain.pass = Pass::Retain;
            retain.from = from.edge;
            retain.with_matches();
            self.machine.sys.advance(
                &mut retain,
                from.edge,
                stop_on_frame_cut,
                stop_on_line,
                &mut (),
            );
            ties.retain(|hit| hit.at.edge < cut.edge);
        }

        self.machine.set_cut(cut);
        let exec = run.exec;
        if let Err(error) = self.equal_cut(exec, cut, workspace.equality, &mut ties) {
            entry.restore(exec);
            return RunOutcome::StateError(
                top_state::load(&mut self.machine, workspace.recovery)
                    .err()
                    .unwrap_or(error),
            );
        }

        exec.history = Some(DebugHistory {
            instance: self.machine.instance(),
            epoch: self.debug_epoch,
            admissions: self.debug_admissions,
            cut,
        });
        if cut != from {
            exec.resume.clear();
        }
        self.build_stops(from, cut, ties, line_step, frame_step)
    }

    fn equal_cut<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        cut: Time,
        equality: &mut Slot<NesMachine>,
        ties: &mut Vec<Hit<Vec<RuleMatch<R>>>>,
    ) -> Result<(), StateError>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        if cut.edge >= NesTimebase::HORIZON - 1 {
            return Ok(());
        }
        self.save(equality)?;
        let mark = RunMark::take(exec);
        let table = Nes::table(exec.table);
        let mut instant = Execution::new_reference(exec, Time::nes(cut.edge + 1), table);
        instant.pass = Pass::Ties;
        instant.from = cut.edge;
        instant.with_matches();
        self.machine.begin_provisional();
        self.machine
            .sys
            .advance(&mut instant, cut.edge, false, None, &mut ());
        take_ties(&mut instant.requests, cut.edge, ties);
        mark.restore(exec);
        top_state::load(&mut self.machine, equality)
    }

    fn build_stops<R>(
        &self,
        from: Time,
        cut: Time,
        ties: Vec<Hit<Vec<RuleMatch<R>>>>,
        line_step: Option<(u16, RuleMatch<R>)>,
        frame_step: Option<RuleMatch<R>>,
    ) -> RunOutcome<R> {
        let mut stops = flatten(ties, |_| None);
        if let Some((raster, step)) =
            line_step.filter(|&(raster, _)| cut.edge > from.edge && self.at_line_start(cut, raster))
        {
            stops.push(StopRequest {
                site: StopSite::LineStart { raster },
                source: SourceId::Device(av::SourceId::NesPpu as u16),
                at: cut,
                occurrence: self.machine.sys.ppu.state.frame_count,
                rule_id: step.rule_id,
                reason: step.reason,
                pending: false,
                activity: None,
            });
        }
        if let Some(step) =
            frame_step.filter(|_| cut.edge > from.edge && self.at_vblank_frame_cut(cut))
        {
            stops.push(StopRequest {
                site: StopSite::FieldEnd,
                source: SourceId::Device(av::SourceId::NesPpu as u16),
                at: cut,
                occurrence: self.machine.sys.board.frame_cut_seq,
                rule_id: step.rule_id,
                reason: step.reason,
                pending: false,
                activity: None,
            });
        }
        stops.sort_by_key(|s| (s.at.edge, site_order(s.site), s.occurrence, s.rule_id));
        stops.dedup_by(|a, b| {
            (a.source, a.at, a.site, a.occurrence, a.rule_id)
                == (b.source, b.at, b.site, b.occurrence, b.rule_id)
        });
        if stops.is_empty() {
            RunOutcome::Reached(cut)
        } else {
            RunOutcome::Stopped { cut, stops }
        }
    }
}

pub(crate) fn compute_fingerprint(config: NesConfig, cart: &NromCart) -> [u8; 16] {
    compute_fingerprint_from_identity(config.identity_bytes(), cart)
}

pub(crate) fn compute_fingerprint_from_identity(
    config_identity: [u8; 15],
    cart: &NromCart,
) -> [u8; 16] {
    let digest = Sha256::new()
        .chain_update(POLICY)
        .chain_update(config_identity)
        .chain_update([
            cart.mirroring() as u8,
            u8::from(cart.battery()),
            u8::from(cart.has_chr_ram()),
        ])
        .chain_update(
            u64::try_from(cart.prg_len())
                .unwrap_or_default()
                .to_le_bytes(),
        )
        .chain_update(
            u64::try_from(cart.prg_ram_len())
                .unwrap_or_default()
                .to_le_bytes(),
        )
        .chain_update(cart.payload_sha256())
        .finalize();
    let mut out = [0u8; 16];
    out.copy_from_slice(&digest[..16]);
    out
}
