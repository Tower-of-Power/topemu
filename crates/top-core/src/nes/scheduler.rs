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
    dma::{DmaState, ScriptedDmcRequester},
    ext::{NesDebugExt, NesExt},
    fault_probe::{self, NesFaultProbe},
    machine::{NesMachine, NesPowerOnError, NesRasterPosition},
    nrom::NromCart,
    owner,
    profile::NesConfig,
    state::{
        BEHAVIOUR_EPOCH, BootIdentity, HOST_EVENT_CAPACITY, NesBootMedia, NesHostEvent,
        NesHostEventError, NesSnapshotScalars,
    },
    sunsoft5b::Sunsoft5bAudio,
};
use crate::{
    Composition, Exec, Execution, Inspect, Play, Resource, ResourceTable, Rewind, RuleMatch,
    RunFault, RunOutcome, StopRequest, StopSite, System, TableKind,
    run::{self, Pass, StopPlan, StopWorkspace, site_order},
};

/// Rows declared by the board. The count is part of the table fingerprint.
const RESOURCES: usize = Resource::SlaveSh2Private as usize + 1;

static TABLE: ResourceTable = ResourceTable::exact::<1, RESOURCES>(|seed| seed);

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

impl Nes {
    /// Power on a NES / Famicom / Dendy console from a raw iNES / NES 2.0 NROM image.
    ///
    /// # Errors
    /// Rejects invalid boot configuration, invalid or non-NROM images, and invalid
    /// state layouts.
    pub fn power_on(
        config: NesConfig,
        ines_bytes: &[u8],
        instance: NonZeroU64,
    ) -> Result<System<Self>, NesPowerOnError> {
        let cart =
            NromCart::from_ines(ines_bytes, config.nrom_prg_ram).map_err(NesPowerOnError::Cart)?;
        Self::power_on_cart(config, cart, instance)
    }

    /// Power on a NES / Famicom / Dendy console with a pre-validated [`NromCart`].
    ///
    /// # Errors
    /// Rejects invalid boot configuration or state layout.
    pub fn power_on_cart(
        config: NesConfig,
        cart: NromCart,
        instance: NonZeroU64,
    ) -> Result<System<Self>, NesPowerOnError> {
        Self::power_on_media(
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
    pub fn power_on_media(
        config: NesConfig,
        cart: NromCart,
        media: NesBootMedia<'_>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, NesPowerOnError> {
        Self::power_on_board_media(config, NesBoard::Nrom(cart), media, instance)
    }

    /// Power on a mounted NES board with optional patch and battery data.
    ///
    /// # Errors
    /// Refuses invalid boot configurations and incompatible battery RAM.
    pub fn power_on_board_media(
        config: NesConfig,
        mut cart: NesBoard,
        media: NesBootMedia<'_>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, NesPowerOnError> {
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
        Ok(System::from_synced(synced))
    }

    /// Mount a resolved cartridge using the caller's console configuration.
    ///
    /// # Errors
    /// Refuses unimplemented boards, incompatible image or RAM geometry, and
    /// invalid console configurations.
    pub fn power_on_resolved(
        mut config: NesConfig,
        resolved: &ResolvedCartridge<'_>,
        media: NesBootMedia<'_>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, NesPowerOnError> {
        if config.profile.has_famicom_expansion()
            && matches!(resolved.board.default_expansion_device.value, 0x20 | 0x23)
        {
            config.family_basic = true;
        }
        let board = NesBoard::from_resolved(resolved).map_err(NesPowerOnError::Load)?;
        Self::power_on_board_media(config, board, media, instance)
    }

    /// Resolve and boot an iNES / NES 2.0 cartridge using `config` for the console.
    ///
    /// # Errors
    /// Refuses non-cartridge media, invalid images, unimplemented boards,
    /// incompatible RAM geometry and invalid console configurations.
    pub fn power_on_ines(
        config: NesConfig,
        bytes: &[u8],
        instance: NonZeroU64,
    ) -> Result<System<Self>, NesPowerOnError> {
        let resolved = match loader::load(bytes, &HardwareFields::default())
            .map_err(NesPowerOnError::Load)?
        {
            Load::Cartridge(cart) => cart,
            Load::Other(media) => return Err(NesPowerOnError::Load(LoadError::OtherMedia(media))),
        };
        Self::power_on_resolved(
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
}

impl NesExt for System<Nes> {
    fn nes_power_on(
        config: NesConfig,
        ines_bytes: &[u8],
        instance: NonZeroU64,
    ) -> Result<Self, NesPowerOnError> {
        Nes::power_on(config, ines_bytes, instance)
    }

    fn nes_power_on_cart(
        config: NesConfig,
        cart: NromCart,
        instance: NonZeroU64,
    ) -> Result<Self, NesPowerOnError> {
        Nes::power_on_cart(config, cart, instance)
    }

    fn nes_power_on_media(
        config: NesConfig,
        cart: NromCart,
        media: NesBootMedia<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, NesPowerOnError> {
        Nes::power_on_media(config, cart, media, instance)
    }

    fn nes_power_on_board_media(
        config: NesConfig,
        cart: NesBoard,
        media: NesBootMedia<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, NesPowerOnError> {
        Nes::power_on_board_media(config, cart, media, instance)
    }

    fn nes_power_on_resolved(
        config: NesConfig,
        resolved: &ResolvedCartridge<'_>,
        media: NesBootMedia<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, NesPowerOnError> {
        Nes::power_on_resolved(config, resolved, media, instance)
    }

    fn nes_power_on_ines(
        config: NesConfig,
        bytes: &[u8],
        instance: NonZeroU64,
    ) -> Result<Self, NesPowerOnError> {
        Nes::power_on_ines(config, bytes, instance)
    }

    fn nes_run_until_audio(
        &mut self,
        exec: &mut Play,
        target: Time,
        output: &mut impl av::AudioSink,
    ) -> RunOutcome<Infallible> {
        let from = self.cut();
        if Nes::reference_bounds(self.machine(), from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if let Err(error) = self.state().canonical() {
            return RunOutcome::StateError(error);
        }
        if target != from {
            let mut access = self.access(&owner::KEY);
            let mut pass = access.begin_pass();
            let mut run = Execution::new_reference(exec, target, Nes::table(TableKind::Fast));
            let mut sink = av::AvSink {
                video: &mut (),
                audio: output,
            };
            pass.machine_mut()
                .advance(&mut run, from.edge, false, None, &mut sink);
            pass.commit(target);
        }
        RunOutcome::Reached(target)
    }

    fn nes_push_event(&mut self, at: Time, event: NesHostEvent) -> Result<(), NesHostEventError> {
        let cut = self.cut();
        self.access(&owner::KEY).admit_with(
            |_| NesHostEventError::Unsupported,
            |machine| {
                if !event.supported_by(machine.cart.fds()) {
                    return Err(NesHostEventError::Unsupported);
                }
                machine.host.admit(at, cut, event, machine.config)
            },
        )
    }

    fn nes_event_room(&self) -> usize {
        self.machine().host.room()
    }

    fn nes_fds(&self) -> Option<&FdsBoard> {
        self.machine().cart.fds()
    }

    fn nes_fds_effective_status(&self) -> Option<(u32, u8, bool)> {
        let board = self.machine().cart.fds()?;
        let status = board.disk_status();
        Some(self.machine().host.effective_fds_status(
            self.cut().edge,
            self.machine().config.profile,
            status,
        ))
    }

    fn nes_tape_image(&self) -> Option<super::NesTapeImage> {
        self.machine().family_basic.as_ref()?.image()
    }

    fn nes_battery_ram(&self) -> Option<&[u8]> {
        let cart = &self.machine().cart;
        cart.prg_ram_block()
            .filter(|_| cart.battery())
            .map(top_state::MemBlock::bytes)
    }

    fn nes_internal_battery_ram(&self) -> Option<&[u8]> {
        self.machine().cart.internal_battery_ram()
    }

    fn nes_datach_scan(&mut self, levels: &[bool], m2_per_level: u16) -> bool {
        self.access(&owner::KEY).drive(|machine| {
            let NesBoard::Tier2(board) = &mut machine.cart else {
                return false;
            };
            board.datach_scan(levels, m2_per_level)
        })
    }

    fn nes_reset(&mut self) {
        let reset = self
            .access(&owner::KEY)
            .replace_state::<_, StateError>(|machine| {
                machine.sys.warm_reset();
                Ok(())
            });
        debug_assert!(
            reset.is_ok(),
            "the NES board never refuses state operations"
        );
    }

    fn set_pad(&mut self, port: usize, buttons: u8) {
        self.access(&owner::KEY)
            .drive(|machine| machine.joy.set_pad(port, buttons));
    }

    fn set_pad2_mic(&mut self, active: bool) {
        self.access(&owner::KEY).drive(|machine| {
            let profile = machine.config.profile;
            machine.joy.set_mic_ptt(profile, active);
        });
    }

    fn set_pad2_mic_level(&mut self, active: bool) {
        self.access(&owner::KEY).drive(|machine| {
            let profile = machine.config.profile;
            machine.joy.set_mic_level(profile, active);
        });
    }

    fn nes_mic_mode(&self) -> top_io::nes::MicInputMode {
        self.machine().joy.mic_mode
    }

    fn nes_port_device(&self, port: usize) -> top_io::nes::NesPortDevice {
        if port < 2 {
            self.machine().joy.port_devices[port]
        } else {
            top_io::nes::NesPortDevice::Unplugged
        }
    }

    fn nes_expansion_device(&self) -> top_io::nes::NesExpansionDevice {
        self.machine().joy.expansion_device
    }

    fn nes_effective_devices(
        &self,
    ) -> (
        [top_io::nes::NesPortDevice; 2],
        top_io::nes::NesExpansionDevice,
    ) {
        let machine = self.machine();
        machine
            .host
            .effective_devices(machine.config.profile, &machine.joy)
    }

    fn nes_zapper_state(&self, port: usize) -> Option<top_io::nes::ZapperState> {
        if self.machine().joy.zapper_attached(port) {
            Some(self.machine().joy.zappers[port])
        } else {
            None
        }
    }

    fn nes_four_score_state(&self) -> Option<top_io::nes::FourScoreState> {
        if self.machine().joy.four_score_attached() {
            Some(self.machine().joy.four_score)
        } else {
            None
        }
    }

    fn nes_hori_state(&self) -> Option<top_io::nes::Hori4PlayersState> {
        if matches!(
            self.machine().joy.expansion_device,
            top_io::nes::NesExpansionDevice::Hori4Players
        ) {
            Some(self.machine().joy.hori)
        } else {
            None
        }
    }

    fn nes_vaus_state(&self, port: usize) -> Option<top_io::nes::VausState> {
        if self.machine().joy.vaus_attached(port) {
            Some(self.machine().joy.vaus[port])
        } else {
            None
        }
    }

    fn nes_power_pad_state(&self, port: usize) -> Option<top_io::nes::PowerPadState> {
        if self.machine().joy.power_pad_attached(port) {
            Some(self.machine().joy.power_pads[port])
        } else {
            None
        }
    }

    fn nes_family_trainer_state(&self) -> Option<top_io::nes::FamilyTrainerState> {
        if self.machine().joy.family_trainer_attached() {
            Some(self.machine().joy.trainer)
        } else {
            None
        }
    }

    fn nes_mouse_state(&self, port: usize) -> Option<top_io::nes::SnesMouseState> {
        if self.machine().joy.mouse_attached(port) {
            Some(self.machine().joy.mice[port])
        } else {
            None
        }
    }

    fn nes_at_frame_cut(&self) -> bool {
        self.machine().at_vblank_frame_cut(self.cut())
    }

    fn next_frame_cut(&self) -> Time {
        self.machine().next_frame_cut()
    }

    fn nes_config(&self) -> NesConfig {
        self.machine().config()
    }

    fn nes_expansion_sample(&self) -> i16 {
        self.machine().expansion_sample()
    }

    fn nes_sunsoft5b(&self) -> Option<&Sunsoft5bAudio> {
        self.machine().sunsoft5b()
    }

    fn nes_set_expansion_sample(&mut self, sample: i16) {
        self.access(&owner::KEY)
            .drive(|machine| machine.set_expansion_sample(sample));
    }

    fn nes_shutter_eye(&self) -> Option<top_io::ShutterEye> {
        let machine = self.machine();
        machine.shutter.live_eye(machine.joy.out_latched)
    }

    fn nes_picture_shutter(&self) -> (Option<top_io::ShutterEye>, u64) {
        let shutter = &self.machine().shutter;
        (shutter.picture_eye, shutter.reset_generation)
    }

    fn nes_run_until_video(
        &mut self,
        exec: &mut Play,
        target: Time,
        output: &mut impl av::FrameSink,
    ) -> RunOutcome<Infallible> {
        let from = self.cut();
        if Nes::reference_bounds(self.machine(), from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if let Err(error) = self.state().canonical() {
            return RunOutcome::StateError(error);
        }
        if target == from {
            return RunOutcome::Reached(from);
        }
        let mut access = self.access(&owner::KEY);
        let mut pass = access.begin_pass();
        let mut run = Execution::new_reference(exec, target, &TABLE);
        pass.machine_mut()
            .advance(&mut run, from.edge, false, None, output);
        pass.commit(target);
        RunOutcome::Reached(target)
    }

    fn nes_run_frame_video(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        workspace: &mut NesFrameWorkspace<'_>,
        output: &mut impl av::FrameSink,
    ) -> NesFrameRun<Infallible> {
        self.nes_run_frame_video_with_faults(exec, horizon, workspace, output, None)
    }

    fn nes_run_frame_video_with_faults(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        workspace: &mut NesFrameWorkspace<'_>,
        output: &mut impl av::FrameSink,
        faults: Option<&mut NesFaultProbe>,
    ) -> NesFrameRun<Infallible> {
        let from = self.cut();
        let outcome = if Nes::reference_bounds(self.machine(), from, horizon).is_none() {
            RunOutcome::InvalidTarget
        } else if let Err(error) = self
            .state()
            .canonical()
            .and_then(|()| workspace.recovery.check(self.state()))
        {
            RunOutcome::StateError(error)
        } else if horizon == from {
            RunOutcome::Reached(from)
        } else {
            let mut access = self.access(&owner::KEY);
            let mut pass = access.begin_pass();
            let mut run = Execution::new_reference(exec, horizon, &TABLE);
            pass.machine_mut().advance_debug(
                &mut run,
                from.edge,
                true,
                None,
                output,
                (None, faults),
            );
            let cut = Time::nes(run.stop_at());
            pass.commit(cut);
            RunOutcome::Reached(cut)
        };
        let frame_cut = matches!(
            outcome,
            RunOutcome::Reached(cut)
                if cut.edge > from.edge && self.machine().at_vblank_frame_cut(cut)
        );
        NesFrameRun { outcome, frame_cut }
    }

    fn set_cheats(&mut self, patches: &top_cheats::Patches) -> top_cheats::Support {
        self.access(&owner::KEY)
            .with_auxiliary(|machine| machine.cheats = patches.clone());
        top_cheats::Support::FULL
    }

    fn cheats(&self) -> &top_cheats::Patches {
        &self.machine().cheats
    }

    fn nes_show_extra_sprites(&mut self, show: bool) {
        if show != self.nes_shows_extra_sprites() {
            self.access(&owner::KEY).with_auxiliary(|machine| {
                machine.extra_sprites = show.then(Box::default);
            });
        }
    }

    fn nes_shows_extra_sprites(&self) -> bool {
        self.machine().extra_sprites.is_some()
    }

    fn apply_cheat_ram(&mut self, patches: &top_cheats::Patches) -> bool {
        let pages = self.machine().cheat_ram_pages(patches);
        let mut changed = false;
        for (id, page, bytes) in pages {
            changed |= self
                .access(&owner::KEY)
                .patch_page(id, page, &bytes)
                .unwrap_or(false);
        }
        changed
    }

    fn nes_prg_ram_range(&self) -> Option<(u16, u16, usize)> {
        prg_ram_range(&self.machine().cart)
    }

    fn nes_has_banked_prg_ram(&self) -> bool {
        has_banked_prg_ram(&self.machine().cart)
    }

    fn nes_payload_sha256(&self) -> [u8; 32] {
        self.machine().cart.payload_sha256()
    }

    fn nes_payload_sha1(bytes: &[u8]) -> Option<[u8; 20]> {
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

impl NesDebugExt for System<Nes> {
    fn registers(&self) -> Registers {
        self.machine().registers()
    }

    fn m2_cycle(&self) -> u64 {
        self.machine().m2_cycle()
    }

    fn cpu_between_instructions(&self) -> bool {
        self.machine().cpu.debug_between_instructions()
    }

    fn nes_debug_poke(
        &mut self,
        register: DebugRegister,
        value: u32,
    ) -> Result<(), DebugPokeError> {
        self.access(&owner::KEY).edit_with(
            |_| DebugPokeError::Unavailable,
            |machine| {
                machine.cpu.debug_poke(register, value)?;
                Ok(((), true))
            },
        )
    }

    fn raster_position(&self) -> NesRasterPosition {
        self.machine().raster_position()
    }

    fn nes_video_metadata(&self) -> top_ppu::NesVideoMetadata {
        self.machine().video_metadata()
    }

    fn peek_cpu(&self, addr: u16) -> u8 {
        self.machine().peek_cpu(addr)
    }

    fn peek_ppu(&self, addr14: u16) -> u8 {
        self.machine().peek_ppu(addr14)
    }

    fn peek_oam(&self, index: u8) -> u8 {
        self.machine().peek_oam(index)
    }

    fn peek_palette(&self, index: u8) -> u8 {
        self.machine().peek_palette(index)
    }

    fn dma_state(&self) -> &DmaState {
        self.machine().dma_state()
    }

    fn attach_scripted_dmc(&mut self, requester: ScriptedDmcRequester) {
        self.access(&owner::KEY)
            .drive(|machine| machine.attach_scripted_dmc(requester));
    }

    fn set_scripted_dmc(&mut self, requester: Option<ScriptedDmcRequester>) {
        self.access(&owner::KEY)
            .drive(|machine| machine.set_scripted_dmc(requester));
    }

    fn clear_scripted_dmc(&mut self) {
        self.access(&owner::KEY)
            .drive(NesMachine::clear_scripted_dmc);
    }

    fn run_stoppable<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        workspace: &mut NesFrameWorkspace<'_>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        run_observed(
            self,
            exec,
            target,
            workspace,
            &mut NesStopPlan {
                output: &mut DiscardOutput,
                hook: None,
                faults: None,
                stop_on_frame_cut: false,
                line_step: None,
                frame_step: None,
            },
        )
    }

    fn nes_run_frame_stoppable<O, R>(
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

    fn nes_run_frame_stoppable_av<O, R>(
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

    fn run_debug_frame<O, R>(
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

    fn run_debug_frame_with_faults<O, R>(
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
        let (line_step, frame_step) = steps;
        let (hook, faults) = observers;
        let outcome = run_observed(
            self,
            exec,
            horizon,
            workspace,
            &mut NesStopPlan {
                output,
                hook,
                faults,
                stop_on_frame_cut: true,
                line_step,
                frame_step,
            },
        );
        let frame_cut = match &outcome {
            RunOutcome::Reached(cut) | RunOutcome::Stopped { cut, .. } => {
                cut.edge > from.edge && self.machine().at_vblank_frame_cut(*cut)
            }
            _ => false,
        };
        NesFrameRun { outcome, frame_cut }
    }

    fn nes_debug_view(&self) -> NesDebugView<'_> {
        NesDebugView(self.machine())
    }

    fn nes_debug_edit(
        &mut self,
        edits: &[(NesMemory, usize, u8)],
    ) -> Result<alloc::vec::Vec<NesMemoryChange>, NesEditError> {
        self.access(&owner::KEY).edit_with(
            |_| NesEditError::Refused,
            |machine| {
                let changes = edit_memory(machine, edits)?;
                let edited = !changes.is_empty();
                Ok((changes, edited))
            },
        )
    }
}

/// Resolve and apply debugger edits at an instruction boundary.
fn edit_memory(
    machine: &mut NesMachine,
    edits: &[(NesMemory, usize, u8)],
) -> Result<Vec<NesMemoryChange>, NesEditError> {
    if !machine.cpu.debug_between_instructions() {
        return Err(NesEditError::Refused);
    }
    let mut resolved = alloc::collections::BTreeMap::new();
    let view = NesDebugView(machine);
    for &(space, address, value) in edits {
        let (space, offset) = edit_target(view, space, address)?;
        let value = match space {
            NesMemory::Palette => value & 0x3f,
            NesMemory::Oam if offset & 3 == 2 => value & 0xe3,
            _ => value,
        };
        resolved.insert((space, offset), value);
    }
    let changes: Vec<_> = resolved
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
    for change in &changes {
        edit_byte(machine, change.space, change.offset, change.after);
    }
    Ok(changes)
}

/// Run the standard stoppable driver with the board's plan.
fn run_observed<O, R, S>(
    system: &mut System<Nes>,
    exec: &mut Inspect<O>,
    horizon: Time,
    workspace: &mut NesFrameWorkspace<'_>,
    plan: &mut NesStopPlan<'_, O, R, S>,
) -> RunOutcome<R>
where
    O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    S: av::FrameSink + Rewind,
{
    run::run_stoppable(
        system,
        &owner::KEY,
        exec,
        horizon,
        StopWorkspace {
            recovery: workspace.recovery,
            equality: workspace.equality,
            receipts: None,
        },
        plan,
    )
}

/// Frame bounds, output journal and synthetic stops of one stoppable run.
struct NesStopPlan<'a, O: Observer, R, S> {
    output: &'a mut S,
    hook: Option<NesDebugHook<Inspect<O>>>,
    faults: Option<&'a mut NesFaultProbe>,
    stop_on_frame_cut: bool,
    line_step: Option<(u16, RuleMatch<R>)>,
    frame_step: Option<RuleMatch<R>>,
}

impl<O, R, S> StopPlan<Nes, O, R> for NesStopPlan<'_, O, R, S>
where
    O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    S: av::FrameSink + Rewind,
{
    type OutputMark = (S::Mark, Option<fault_probe::Mark>);

    fn mark_output(&mut self) -> Self::OutputMark {
        (
            self.output.mark(),
            self.faults.as_deref().map(NesFaultProbe::mark),
        )
    }

    fn rewind_output(&mut self, (output, faults): &Self::OutputMark) {
        self.output.rewind(output);
        if let Some((probe, mark)) = self.faults.as_deref_mut().zip(faults.as_ref()) {
            probe.rewind(mark);
        }
    }

    fn execute(
        &mut self,
        machine: &mut NesMachine,
        run: &mut Execution<'_, Inspect<O>>,
        from: Time,
        _: Time,
    ) -> Result<(), (Time, RunFault)> {
        if run.pass() == Pass::Ties {
            // The probe of the cut instant writes no output and is discarded.
            machine.advance_debug(run, from.edge, false, None, &mut (), (self.hook, None));
        } else {
            let stop_on_line = self.line_step.as_ref().map(|(raster, _)| *raster);
            machine.advance_debug(
                run,
                from.edge,
                self.stop_on_frame_cut,
                stop_on_line,
                self.output,
                (self.hook, self.faults.as_deref_mut()),
            );
        }
        Ok(())
    }

    fn equality_target(&self, _: &NesMachine, cut: Time) -> Option<Time> {
        (cut.edge < NesTimebase::HORIZON - 1).then(|| Time::nes(cut.edge + 1))
    }

    fn finish_stops(
        &mut self,
        machine: &NesMachine,
        from: Time,
        cut: Time,
        stops: &mut Vec<StopRequest<R>>,
    ) {
        let advanced = cut.edge > from.edge;
        if let Some((raster, step)) = self
            .line_step
            .take()
            .filter(|&(raster, _)| advanced && machine.at_line_start(cut, raster))
        {
            stops.push(StopRequest {
                site: StopSite::LineStart { raster },
                source: SourceId::Device(av::SourceId::NesPpu as u16),
                at: cut,
                occurrence: machine.ppu.state.frame_count,
                rule_id: step.rule_id,
                reason: step.reason,
                pending: false,
                activity: None,
            });
        }
        if let Some(step) = self
            .frame_step
            .take()
            .filter(|_| advanced && machine.at_vblank_frame_cut(cut))
        {
            stops.push(StopRequest {
                site: StopSite::FieldEnd,
                source: SourceId::Device(av::SourceId::NesPpu as u16),
                at: cut,
                occurrence: machine.board.frame_cut_seq,
                rule_id: step.rule_id,
                reason: step.reason,
                pending: false,
                activity: None,
            });
        }
        order_stops(stops);
    }
}

fn order_stops<R>(stops: &mut Vec<StopRequest<R>>) {
    stops.sort_by_key(|s| (s.at.edge, site_order(s.site), s.occurrence, s.rule_id));
    stops.dedup_by(|a, b| {
        (a.source, a.at, a.site, a.occurrence, a.rule_id)
            == (b.source, b.at, b.site, b.occurrence, b.rule_id)
    });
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
