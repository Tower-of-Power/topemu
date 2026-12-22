// SPDX-License-Identifier: MPL-2.0
//! `Composition` for `System<Nes>`, frame cuts, and ADR-0013 stoppable execution.

use alloc::{boxed::Box, vec::Vec};
use core::{convert::Infallible, num::NonZeroU64};
use sha1::{Digest as _, Sha1};
use top_6502::{DebugPokeError, DebugRegister, Registers};
use top_bus::{Observer, SourceId, av};
use top_cart::nes::{
    container::{self, Container, HardwareFields},
    loader::{self, Load, LoadError, ResolvedCartridge},
};
use top_state::{MachineIdentity, Slot, StateError, Synced};
use top_time::{DomainId, NesTimebase, Time};

use super::{
    FdsBoard, Nes, NesBoard, NesBoardTrait,
    cheats::{has_banked_prg_ram, prg_ram_range},
    debug::{
        NesDebugHook, NesDebugView, NesEditError, NesMemory, NesMemoryChange, edit_byte,
        edit_target,
    },
    dma::{DmaState, DmcTransfer, ScriptedDmcRequester},
    fault_probe::NesFaultProbe,
    machine::{NesMachine, NesPowerOnError, NesRasterPosition},
    nrom::NromCart,
    profile::NesConfig,
    state::{
        BEHAVIOUR_EPOCH, BootIdentity, Core1Snapshot, Core1SnapshotError, HOST_EVENT_CAPACITY,
        NesBootMedia, NesHostEvent, NesHostEventError, NesSnapshotScalars,
    },
    sunsoft5b::Sunsoft5bAudio,
};
use crate::{
    Inspect, Play, Rewind, RuleMatch, RunOutcome, StopRequest, StopSite, System,
    exec::{
        Composition, DebugHistory, Exec, Execution, Hit, Pass, Resource, ResourceTable, RunMark,
        TableKind, flatten, site_order, take_ties,
    },
};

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

    fn scalar_seed(machine: &NesMachine) -> NesSnapshotScalars {
        machine.continuation()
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

/// Optional line-start and field-end stop rules.
pub type NesFrameSteps<R> = (Option<(u16, RuleMatch<R>)>, Option<RuleMatch<R>>);

struct DiscardOutput;

impl av::FrameSink for DiscardOutput {
    fn span(&mut self, _: av::Span, _: &[av::PixelCode]) {}
}

impl Rewind for DiscardOutput {
    type Mark = ();

    fn mark(&mut self) {}
    fn rewind(&mut self, (): &()) {}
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
        Self::nes_power_on_media(
            config,
            cart,
            NesBootMedia {
                patch_digests: &[],
                battery_ram: None,
                tape: None,
            },
            instance,
        )
    }

    /// Power on with the resolved patch chain and optional initial battery RAM.
    ///
    /// # Errors
    /// Refuses invalid boot configuration and mismatched battery RAM geometry.
    pub fn nes_power_on_media(
        config: NesConfig,
        cart: NromCart,
        media: NesBootMedia<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, NesPowerOnError> {
        Self::nes_power_on_board_media(config, NesBoard::Nrom(cart), media, instance)
    }

    /// Power on a mounted NES board with optional patch and battery data.
    ///
    /// # Errors
    /// Refuses invalid boot configurations and incompatible battery RAM.
    pub fn nes_power_on_board_media(
        config: NesConfig,
        mut cart: NesBoard,
        media: NesBootMedia<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, NesPowerOnError> {
        cart.configure_m2(config.profile.timebase());
        if let Some(bytes) = media.battery_ram {
            let prg_battery = cart.battery();
            let prg_len = cart
                .prg_ram_block()
                .filter(|_| prg_battery)
                .map_or(0, top_state::MemBlock::len);
            let internal_len = cart.internal_battery_ram().map_or(0, <[u8]>::len);
            let loaded = if prg_len != 0 && bytes.len() == prg_len {
                let ram = cart
                    .prg_ram_block_mut()
                    .ok_or(NesPowerOnError::State(StateError::Layout))?;
                let written = ram.write(0, bytes);
                debug_assert!(written);
                true
            } else if prg_len == 0 && internal_len != 0 && bytes.len() == internal_len {
                cart.load_internal_battery_ram(bytes)
            } else if prg_len != 0 && internal_len != 0 && bytes.len() == prg_len + internal_len {
                let (prg_bytes, internal_bytes) = bytes.split_at(prg_len);
                let ram = cart
                    .prg_ram_block_mut()
                    .ok_or(NesPowerOnError::State(StateError::Layout))?;
                let written = ram.write(0, prg_bytes);
                debug_assert!(written);
                cart.load_internal_battery_ram(internal_bytes)
            } else {
                false
            };
            if !loaded {
                return Err(NesPowerOnError::State(StateError::Layout));
            }
            cart.clear_nvram_dirty();
        }
        let identity = BootIdentity::new(config, &cart, media.patch_digests, media.tape)?;
        let fingerprint = identity.fingerprint();
        let initial_battery_ram = cart
            .prg_ram_block()
            .filter(|_| cart.battery())
            .map(|block| Box::from(block.bytes()));
        let mut machine = NesMachine::cold_with_board_media(config, cart, media.tape)?;
        machine.boot_identity = Some(identity);
        machine.initial_battery_ram = initial_battery_ram;
        let mut synced = Synced::new(
            machine,
            instance,
            &MachineIdentity {
                fingerprint,
                behaviour_epoch: BEHAVIOUR_EPOCH,
                tables: TABLE.fingerprint(),
                continuations: &[],
                host_event_capacity: HOST_EVENT_CAPACITY,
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
            let mut sink = av::AvSink {
                video: &mut (),
                audio: output,
            };
            self.machine
                .sys
                .advance(&mut run, from.edge, false, None, &mut sink);
            self.machine.set_cut(target);
        }
        RunOutcome::Reached(target)
    }

    /// Admit a host input on the NES grid. Equal timestamps execute in
    /// admission order at phase zero, before any guest edge at that tick.
    ///
    /// # Errors
    /// Refuses unsupported ports or controls, foreign or past cuts, and a full queue.
    pub fn nes_push_event(
        &mut self,
        at: Time,
        event: NesHostEvent,
    ) -> Result<(), NesHostEventError> {
        let cut = self.cut();
        let m = &mut self.machine.sys;
        if !event.supported_by(m.cart.fds()) {
            return Err(NesHostEventError::Unsupported);
        }
        m.host.admit(at, cut, event, m.config)?;
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }

    /// Mount a resolved cartridge using the caller's console configuration.
    ///
    /// # Errors
    /// Refuses unimplemented boards, incompatible image or RAM geometry, and
    /// invalid console configurations.
    pub fn nes_power_on_resolved(
        mut config: NesConfig,
        resolved: &ResolvedCartridge<'_>,
        media: NesBootMedia<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, NesPowerOnError> {
        if config.profile.has_famicom_expansion()
            && matches!(resolved.board.default_expansion_device.value, 0x20 | 0x23)
        {
            config.family_basic = true;
        }
        let board = NesBoard::from_resolved(resolved).map_err(NesPowerOnError::Load)?;
        Self::nes_power_on_board_media(config, board, media, instance)
    }

    /// Resolve and boot an iNES / NES 2.0 cartridge using `config` for the console.
    ///
    /// # Errors
    /// Refuses non-cartridge media, invalid images, unimplemented boards,
    /// incompatible RAM geometry and invalid console configurations.
    pub fn nes_power_on_ines(
        config: NesConfig,
        bytes: &[u8],
        instance: NonZeroU64,
    ) -> Result<Self, NesPowerOnError> {
        let resolved = match loader::load(bytes, &HardwareFields::default())
            .map_err(NesPowerOnError::Load)?
        {
            Load::Cartridge(cart) => cart,
            Load::Other(media) => return Err(NesPowerOnError::Load(LoadError::OtherMedia(media))),
        };
        Self::nes_power_on_resolved(
            config,
            &resolved,
            NesBootMedia {
                patch_digests: &[],
                battery_ram: None,
                tape: None,
            },
            instance,
        )
    }

    /// The FDS board at the retained cut, including its drive and disk delta.
    #[must_use]
    pub const fn nes_fds(&self) -> Option<&FdsBoard> {
        self.machine.sys.cart.fds()
    }

    /// Effective FDS drive status `(side_count, selected_side, inserted)` after
    /// folding any host disk events already admitted for the current cut.
    #[must_use]
    pub fn nes_fds_effective_status(&self) -> Option<(u32, u8, bool)> {
        let board = self.machine.sys.cart.fds()?;
        let status = board.disk_status();
        Some(self.machine.sys.host.effective_fds_status(
            self.cut().edge,
            self.machine.sys.config.profile,
            status,
        ))
    }

    /// Copy the recorder's working image at this cut. Execution flushes the
    /// held output samples before every cut.
    /// Hosts should persist only an image from a confirmed timeline.
    #[must_use]
    pub fn nes_tape_image(&self) -> Option<super::NesTapeImage> {
        self.machine.sys.family_basic.as_ref()?.image()
    }

    /// Working battery RAM at this cut. A session confirms it only after
    /// retained execution.
    #[must_use]
    pub fn nes_battery_ram(&self) -> Option<&[u8]> {
        let cart = &self.machine.sys.cart;
        cart.prg_ram_block()
            .filter(|_| cart.battery())
            .map(top_state::MemBlock::bytes)
    }

    /// Working battery-backed internal chip RAM (such as Namco 163 128-byte sound RAM).
    #[must_use]
    pub fn nes_internal_battery_ram(&self) -> Option<&[u8]> {
        self.machine.sys.cart.internal_battery_ram()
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

    /// Update live controller-2 microphone push-to-talk input (`FamicomRf`, pulsed `frame % 3 == 0`).
    pub fn set_pad2_mic(&mut self, active: bool) {
        let profile = self.machine.sys.config.profile;
        self.machine.sys.joy.set_mic_ptt(profile, active);
    }

    /// Update live controller-2 direct digital microphone threshold level (`FamicomRf`).
    pub fn set_pad2_mic_level(&mut self, active: bool) {
        let profile = self.machine.sys.config.profile;
        self.machine.sys.joy.set_mic_level(profile, active);
    }

    /// Current RF Famicom controller-2 microphone input mode.
    #[must_use]
    pub const fn nes_mic_mode(&self) -> top_io::nes::MicInputMode {
        self.machine.sys.joy.mic_mode
    }

    /// Currently attached device on controller jack `0` (J1) or `1` (J2).
    #[must_use]
    pub const fn nes_port_device(&self, port: usize) -> top_io::nes::NesPortDevice {
        if port < 2 {
            self.machine.sys.joy.port_devices[port]
        } else {
            top_io::nes::NesPortDevice::Unplugged
        }
    }

    /// Currently attached peripheral on the Famicom DA-15 expansion port.
    #[must_use]
    pub const fn nes_expansion_device(&self) -> top_io::nes::NesExpansionDevice {
        self.machine.sys.joy.expansion_device
    }

    /// Live Zapper state on buffer `port` (`0` = `$4016`, `1` = `$4017`), if attached.
    #[must_use]
    pub const fn nes_zapper_state(&self, port: usize) -> Option<top_io::nes::ZapperState> {
        if self.machine.sys.joy.zapper_attached(port) {
            Some(self.machine.sys.joy.zappers[port])
        } else {
            None
        }
    }

    /// Live Four Score state, if attached across `J1+J2`.
    #[must_use]
    pub const fn nes_four_score_state(&self) -> Option<top_io::nes::FourScoreState> {
        if self.machine.sys.joy.four_score_attached() {
            Some(self.machine.sys.joy.four_score)
        } else {
            None
        }
    }

    /// Live Hori 4 Players Adapter state, if attached on DA-15.
    #[must_use]
    pub const fn nes_hori_state(&self) -> Option<top_io::nes::Hori4PlayersState> {
        if matches!(
            self.machine.sys.joy.expansion_device,
            top_io::nes::NesExpansionDevice::Hori4Players
        ) {
            Some(self.machine.sys.joy.hori)
        } else {
            None
        }
    }

    /// Live Arkanoid Vaus state on slot `port` (`0` = J1, `1` = J2 or DA-15), if attached.
    #[must_use]
    pub const fn nes_vaus_state(&self, port: usize) -> Option<top_io::nes::VausState> {
        if self.machine.sys.joy.vaus_attached(port) {
            Some(self.machine.sys.joy.vaus[port])
        } else {
            None
        }
    }

    /// Live Power Pad state on jack `port` (`0` = J1, `1` = J2), if attached.
    #[must_use]
    pub const fn nes_power_pad_state(&self, port: usize) -> Option<top_io::nes::PowerPadState> {
        if self.machine.sys.joy.power_pad_attached(port) {
            Some(self.machine.sys.joy.power_pads[port])
        } else {
            None
        }
    }

    /// Live Family Trainer state on DA-15, if attached.
    #[must_use]
    pub const fn nes_family_trainer_state(&self) -> Option<top_io::nes::FamilyTrainerState> {
        if self.machine.sys.joy.family_trainer_attached() {
            Some(self.machine.sys.joy.trainer)
        } else {
            None
        }
    }

    /// Live SNES Mouse state on slot `port` (`0` = J1, `1` = J2, `2` = DA-15), if attached.
    #[must_use]
    pub const fn nes_mouse_state(&self, port: usize) -> Option<top_io::nes::SnesMouseState> {
        if self.machine.sys.joy.mouse_attached(port) {
            Some(self.machine.sys.joy.mice[port])
        } else {
            None
        }
    }

    /// Whether the current exclusive cut stands at the unexecuted `VBlank` frame cut
    /// (`(241, 1)` NTSC/PAL, `(291, 1)` Dendy; `S-NES-IO` note 10).
    #[must_use]
    pub fn nes_at_frame_cut(&self) -> bool {
        self.at_vblank_frame_cut(self.cut())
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
    pub fn nes_expansion_sample(&self) -> i16 {
        self.machine.sys.expansion_sample()
    }

    /// Side-effect-free view of the mounted Sunsoft `5B` PSG unit, if present.
    #[must_use]
    pub const fn nes_sunsoft5b(&self) -> Option<&Sunsoft5bAudio> {
        self.machine.sys.sunsoft5b()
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

    /// Live Famicom 3D shutter eye selected by the committed `OUT1` level.
    #[must_use]
    pub const fn nes_shutter_eye(&self) -> Option<crate::sms::ShutterEye> {
        let machine = &self.machine.sys;
        machine.shutter.live_eye(machine.joy.out_latched)
    }

    /// Eye sampled at the last active-picture start and the shutter reset generation.
    #[must_use]
    pub const fn nes_picture_shutter(&self) -> (Option<crate::sms::ShutterEye>, u64) {
        let shutter = &self.machine.sys.shutter;
        (shutter.picture_eye, shutter.reset_generation)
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
    /// Refuses capture if the machine is in a provisional state or has a
    /// cartridge other than NROM.
    pub fn nes_capture_core1_snapshot(&self) -> Result<Core1Snapshot, Core1SnapshotError> {
        self.machine
            .canonical()
            .map_err(Core1SnapshotError::InvalidState)?;
        Core1Snapshot::capture(&self.machine.sys, self.cut())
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
        self.nes_run_frame_video_with_faults(exec, horizon, workspace, output, None)
    }

    /// Advance a retained field with optional passive guest-fault observation.
    pub fn nes_run_frame_video_with_faults(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        workspace: &mut NesFrameWorkspace<'_>,
        output: &mut impl av::FrameSink,
        faults: Option<&mut NesFaultProbe>,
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
                .advance_debug(&mut run, from.edge, true, None, output, (None, faults));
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
        self.run_observed(
            exec,
            target,
            workspace,
            false,
            (None, None),
            &mut DiscardOutput,
            (None, None),
        )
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
        self.nes_run_frame_stoppable_av(
            exec,
            horizon,
            workspace,
            (line_step, frame_step),
            &mut DiscardOutput,
        )
    }

    /// Stoppable field execution with a rewindable A/V output journal.
    pub fn nes_run_frame_stoppable_av<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        horizon: Time,
        workspace: &mut NesFrameWorkspace<'_>,
        steps: NesFrameSteps<R>,
        output: &mut (impl av::FrameSink + Rewind),
    ) -> NesFrameRun<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.run_debug_frame(exec, horizon, workspace, steps, output, None)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "The hook shares the same transactional replay path."
    )]
    /// Stoppable field execution with immutable NES-specific probe operands.
    pub fn run_debug_frame<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        horizon: Time,
        workspace: &mut NesFrameWorkspace<'_>,
        steps: NesFrameSteps<R>,
        output: &mut (impl av::FrameSink + Rewind),
        hook: Option<NesDebugHook<Inspect<O>>>,
    ) -> NesFrameRun<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.run_debug_frame_with_faults(exec, horizon, workspace, steps, output, (hook, None))
    }

    /// Stoppable field execution with optional immutable debug and fault observers.
    pub fn run_debug_frame_with_faults<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        horizon: Time,
        workspace: &mut NesFrameWorkspace<'_>,
        steps: NesFrameSteps<R>,
        output: &mut (impl av::FrameSink + Rewind),
        observers: (Option<NesDebugHook<Inspect<O>>>, Option<&mut NesFaultProbe>),
    ) -> NesFrameRun<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        let from = self.cut();
        let outcome = self.run_observed(exec, horizon, workspace, true, steps, output, observers);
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

    #[allow(
        clippy::too_many_lines,
        clippy::too_many_arguments,
        reason = "The transactional passes share one entry mark."
    )]
    fn run_observed<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        horizon: Time,
        workspace: &mut NesFrameWorkspace<'_>,
        stop_on_frame_cut: bool,
        (line_step, frame_step): NesFrameSteps<R>,
        output: &mut (impl av::FrameSink + Rewind),
        (hook, mut faults): (Option<NesDebugHook<Inspect<O>>>, Option<&mut NesFaultProbe>),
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

        let stop_on_line = line_step.as_ref().map(|(raster, _)| *raster);
        let table = Nes::table(exec.table);
        let entry = RunMark::take(exec);
        let output_mark = output.mark();
        let fault_mark = faults.as_deref().map(NesFaultProbe::mark);
        let mut run = Execution::new_reference(exec, horizon, table);
        run.pass = Pass::Armed;
        run.from = from.edge;
        run.with_matches();
        self.machine.begin_provisional();
        self.machine.sys.advance_debug(
            &mut run,
            from.edge,
            stop_on_frame_cut,
            stop_on_line,
            output,
            (hook, faults.as_deref_mut()),
        );
        let cut = Time::nes(run.stop_at);
        let mut ties = Vec::new();
        take_ties(&mut run.requests, cut.edge, &mut ties);

        if run.through.is_some_and(|at| at >= cut.edge) {
            entry.restore(run.exec);
            output.rewind(&output_mark);
            if let Some((probe, mark)) = faults.as_deref_mut().zip(fault_mark.as_ref()) {
                probe.rewind(mark);
            }
            if let Err(err) = top_state::load(&mut self.machine, workspace.recovery) {
                return RunOutcome::StateError(err);
            }
            self.machine.begin_provisional();
            let mut retain = Execution::new_reference(run.exec, cut, table);
            retain.pass = Pass::Retain;
            retain.from = from.edge;
            retain.with_matches();
            self.machine.sys.advance_debug(
                &mut retain,
                from.edge,
                stop_on_frame_cut,
                stop_on_line,
                output,
                (hook, faults.as_deref_mut()),
            );
            ties.retain(|hit| hit.at.edge < cut.edge);
        }

        self.machine.set_cut(cut);
        let exec = run.exec;
        if let Err(error) = self.equal_cut(exec, cut, workspace.equality, &mut ties, hook) {
            entry.restore(exec);
            output.rewind(&output_mark);
            if let Some((probe, mark)) = faults.zip(fault_mark.as_ref()) {
                probe.rewind(mark);
            }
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
        hook: Option<NesDebugHook<Inspect<O>>>,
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
            .advance_debug(&mut instant, cut.edge, false, None, &mut (), (hook, None));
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
        order_stops(&mut stops);
        if stops.is_empty() {
            RunOutcome::Reached(cut)
        } else {
            RunOutcome::Stopped { cut, stops }
        }
    }
}

fn order_stops<R>(stops: &mut Vec<StopRequest<R>>) {
    stops.sort_by_key(|s| (s.at.edge, site_order(s.site), s.occurrence, s.rule_id));
    stops.dedup_by(|a, b| {
        (a.source, a.at, a.site, a.occurrence, a.rule_id)
            == (b.source, b.at, b.site, b.occurrence, b.rule_id)
    });
}

impl System<Nes> {
    /// Borrow the immutable debugger view of the current cut.
    #[must_use]
    pub const fn nes_debug_view(&self) -> NesDebugView<'_> {
        NesDebugView(&self.machine.sys)
    }

    /// Edit bytes atomically at a canonical instruction boundary. Entries
    /// apply in list order when multiple addresses alias.
    ///
    /// # Errors
    /// Refuses a provisional or mid-instruction cut, an invalid address,
    /// cartridge ROM, unmapped space or device ports.
    pub fn nes_debug_edit(
        &mut self,
        edits: &[(NesMemory, usize, u8)],
    ) -> Result<alloc::vec::Vec<NesMemoryChange>, NesEditError> {
        if self.machine.canonical().is_err() || !self.cpu_between_instructions() {
            return Err(NesEditError::Refused);
        }
        let mut resolved = alloc::collections::BTreeMap::new();
        let view = self.nes_debug_view();
        for &(space, address, value) in edits {
            let (space, offset) = edit_target(view, space, address)?;
            let value = match space {
                NesMemory::Palette => value & 0x3f,
                NesMemory::Oam if offset & 3 == 2 => value & 0xe3,
                _ => value,
            };
            resolved.insert((space, offset), value);
        }
        let changes: alloc::vec::Vec<_> = resolved
            .into_iter()
            .filter_map(|((space, offset), after)| {
                let before = view.peek(space, offset)?;
                (before != after).then_some(NesMemoryChange {
                    space,
                    offset,
                    before,
                    after,
                })
            })
            .collect();
        if !changes.is_empty() {
            let machine = &mut self.machine.sys;
            for change in &changes {
                edit_byte(machine, change.space, change.offset, change.after);
            }
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        Ok(changes)
    }
}

impl System<Nes> {
    /// Install session-side NES cheat patches (Game Genie ROM overrides).
    /// Session state only: never serialized into savestates.
    pub fn set_cheats(&mut self, patches: &top_cheats::Patches) -> top_cheats::Support {
        self.machine.sys.cheats = patches.clone();
        top_cheats::Support::FULL
    }

    /// Currently installed session-side NES cheat patches.
    #[must_use]
    pub const fn cheats(&self) -> &top_cheats::Patches {
        &self.machine.sys.cheats
    }

    /// Apply one field of NES PAR / raw RAM cheat writes at the current cut
    /// through the `Synced::import_page` barrier. Returns `true` when at least
    /// one memory page changed.
    pub fn apply_cheat_ram(&mut self, patches: &top_cheats::Patches) -> bool {
        let pages = self.machine.sys.cheat_ram_pages(patches);
        let mut changed = false;
        for (id, page, bytes) in pages {
            changed |= self.machine.import_page(id, page, &bytes).unwrap_or(false);
        }
        changed
    }

    /// Mounted board PRG-RAM CPU aperture `(start, end, physical_len)`, if the
    /// board exposes a single unbanked PRG-RAM window.
    #[must_use]
    pub fn nes_prg_ram_range(&self) -> Option<(u16, u16, usize)> {
        prg_ram_range(&self.machine.sys.cart)
    }

    /// Whether the mounted board has banked or switchable `$6000..=$7FFF`
    /// memory (MMC1 SOROM/SXROM, Sunsoft FME-7, or multi-bank PRG-RAM) that
    /// must fail closed for PRG-RAM cheats.
    #[must_use]
    pub fn nes_has_banked_prg_ram(&self) -> bool {
        has_banked_prg_ram(&self.machine.sys.cart)
    }

    /// Canonical PRG+CHR payload SHA-256 of the mounted cartridge.
    #[must_use]
    pub fn nes_payload_sha256(&self) -> [u8; 32] {
        self.machine.sys.cart.payload_sha256()
    }

    /// Compute the canonical PRG+CHR payload SHA-1 for an iNES, NES 2.0, UNIF,
    /// or raw headerless NES image, matching the games-index cheat key.
    #[must_use]
    pub fn nes_payload_sha1(bytes: &[u8]) -> Option<[u8; 20]> {
        let mut hasher = Sha1::new();
        match container::parse(bytes).ok()? {
            Container::Cartridge(image) => {
                for chip in image.chips.prg.iter().chain(&image.chips.chr) {
                    hasher.update(chip);
                }
            }
            Container::Headerless(raw) => {
                hasher.update(raw);
            }
            Container::Other(_) => return None,
        }
        Some(hasher.finalize().into())
    }
}

#[cfg(test)]
pub(crate) fn compute_fingerprint(config: NesConfig, cart: &NromCart) -> [u8; 16] {
    BootIdentity::new_nrom(config, cart)
        .expect("valid NROM identity")
        .fingerprint()
}

#[cfg(test)]
pub(crate) fn compute_fingerprint_from_identity(
    config_identity: [u8; 15],
    cart: &NromCart,
) -> [u8; 16] {
    let profile = super::NesConsoleProfile::from_u8(config_identity[0])
        .expect("valid fixture console profile");
    BootIdentity::new_nrom(NesConfig::new(profile), cart)
        .expect("valid NROM identity")
        .fingerprint_with_config(config_identity)
}
