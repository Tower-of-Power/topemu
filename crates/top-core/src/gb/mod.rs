// SPDX-License-Identifier: MPL-2.0
//! Game Boy / Game Boy Color family — board composition.
//!
//! Placeholder for M-GB (epic #742). The research cuts write the system
//! specifications into the submodules below. The family identity (domain id,
//! family enum) belongs to the family ADR and the plumbing cut, not here.

pub mod board;
pub mod boot;
pub mod cart;
pub mod joypad;
pub mod pair;
pub mod ppu_shell;
pub mod serial;
pub mod sgb;
mod state;
pub mod timer;

#[cfg(test)]
mod tests;

use alloc::{boxed::Box, vec::Vec};
use core::{convert::Infallible, fmt, num::NonZeroU64};

use sha2::{Digest, Sha256};
use top_bus::{
    CycleKind, CycleStatus, Event, Observer, ProbeEvent, Reservation, Size,
    av::{
        Aperture, Field, FieldCut, FieldInfo, FieldPrefix, FieldWriter, FrameSink, Parity,
        PcmBatch, SourceId, VideoStandard,
    },
};
use top_gb_apu::{Apu, BusContext, Variant};
use top_sm83::{Completion, Dormant, Effect, Inputs, Kind, Proposal, Registers, Sm83, Timing};
use top_state::{
    MachineIdentity, MemBlock, MemClass, MemId, Slot, StateError, Synced, file::PowerOn,
};
use top_time::{DomainId, GbTimebase, Time};

use crate::{
    Composition, Exec, Execution, Inspect, Play, Resource, ResourceTable, Rewind, RuleMatch,
    RunOutcome, StopRequest, StopSite, SubmitError, System, TableKind,
    exec::{DebugHistory, Hit, Pass, RunMark, flatten, site_order, take_ties},
};

pub use board::{
    ArbitrationStrobe, Bus, BusOwner, CpuAccessDecision, GbBoardState, GbCutReason, GbDmaState,
    GbFrameBoundary, GbHostEvent, GbHostInputKind, GbProfile, HOST_EVENT_SLOTS, OamCorruptionEvent,
    OamWriteEffect, PpuAccessDecision, RamRegion, bus_of, cpu_access, cpu_held, oam_corruption,
    owner, power_on_byte, ppu_access, same_source_bus,
};
pub use boot::{
    BootClass, BootError, BootRole, BootRom, BootSource, COLOR_BOOT_LEN, HandoverState,
    MONO_BOOT_LEN, OFFICIAL_CATALOG, OfficialBootEntry, handover_state, resolve_official,
};
pub use cart::{
    CartError, CartFeatures, CartInspect, DurableExtra, DurableImport, DurableSnapshot, GbCart,
    GbCartConfig, GbCartScalars, GbMapperKind, MapperKind, RtcSnapshot, SramImport,
    UnsupportedMapper,
};
pub use joypad::{GbJoypadState, gb_buttons};
pub use ppu_shell::{
    GB_PIXEL_BLANK, GbPpu, GbPpuShellState, OamCorruptionKind, PpuBus, PpuModel, cgb_rgb555_pixel,
    dmg_shade_pixel,
};
pub use serial::GbSerialState;
pub use state::{GbFileTools, GbMixer, GbParameters, GbScalars};
pub use timer::{DividerEdges, GbTimerState, ReloadPhase};

/// Attribution of the canonical PCM emitted by the Game Boy frame sink.
pub const GB_AUDIO_SOURCE: SourceId = SourceId::GbApu;

const WRAM_LEN: usize = 8192;
const HRAM_LEN: usize = 127;
const VRAM_LEN: usize = 8192;
const OAM_LEN: usize = 160;

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        top_state::xxh64(seed, b"GB/SM83/DMG-MGB/tie-v1/frame-cut-3")
    });
static AUDIT: ResourceTable = ResourceTable {
    audit: true,
    ..TABLE
};

/// Native Game Boy / Game Boy Color family composition (ADR-0025).
pub enum Gb {}

/// Power-on configuration for [`System<Gb>`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbConfig {
    pub profile: GbProfile,
    pub seed: u64,
    pub boot: BootSource,
}

impl GbConfig {
    /// Default DMG-B configuration using deterministic handover.
    #[must_use]
    pub const fn dmg_handover() -> Self {
        Self {
            profile: GbProfile::DEFAULT_DMG,
            seed: PowerOn::DEFAULT_SEED_VALUE,
            boot: BootSource::DeterministicHandover,
        }
    }

    /// Default MGB (Game Boy Pocket) configuration using deterministic handover.
    #[must_use]
    pub const fn mgb_handover() -> Self {
        Self {
            profile: GbProfile::Mgb,
            seed: PowerOn::DEFAULT_SEED_VALUE,
            boot: BootSource::DeterministicHandover,
        }
    }
}

trait DefaultSeed {
    const DEFAULT_SEED_VALUE: u64;
}

impl DefaultSeed for PowerOn {
    const DEFAULT_SEED_VALUE: u64 = top_state::file::DEFAULT_SEED;
}

/// Host inputs stamped on `DomainId::Gb` and queued onto the board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbInput {
    /// Active-high button bitmask (`gb_buttons::*`).
    Buttons(u8),
    /// Cold/board reset applied at the stamped tick (preserves durable cart SRAM).
    Reset,
}

/// Errors returned by [`System::gb_power_on`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbPowerOnError {
    /// Profile requires a later wave (`#795` CGB1 or `#951` SGB ICD2).
    UnsupportedProfile(GbProfile),
    /// Boot ROM validation failed.
    Boot(BootError),
    /// Cartridge validation failed.
    Cart(CartError),
    /// Savestate layout initialization failed.
    State(StateError),
}

impl fmt::Display for GbPowerOnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedProfile(profile) => {
                write!(f, "Game Boy profile {profile:?} is not yet supported")
            }
            Self::Boot(err) => write!(f, "Game Boy boot ROM error: {err:?}"),
            Self::Cart(err) => write!(f, "Game Boy cartridge error: {err:?}"),
            Self::State(err) => write!(f, "invalid Game Boy state layout: {err:?}"),
        }
    }
}

impl core::error::Error for GbPowerOnError {}

/// Result of a bounded logical-frame run (ADR-0025 §4).
#[derive(Debug, Eq, PartialEq)]
pub struct GbFrameRun<R> {
    pub outcome: RunOutcome<R>,
    pub boundary: Option<GbFrameBoundary>,
}

impl<R> GbFrameRun<R> {
    /// Execution outcome for this bounded frame run.
    #[must_use]
    pub const fn outcome(&self) -> &RunOutcome<R> {
        &self.outcome
    }

    /// Recognized logical frame boundary if the run ended on a frame cut.
    #[must_use]
    pub const fn boundary(&self) -> Option<GbFrameBoundary> {
        self.boundary
    }
}

/// Reusable recovery and equality slots for bounded Game Boy frame runs.
pub struct GbFrameWorkspace<'a> {
    pub recovery: &'a mut Slot<Machine>,
    pub equality: &'a mut Slot<Machine>,
}

/// Output sink capable of rewinding tentative spans on a debugger stop.
pub trait GbRetain: FrameSink {
    type Mark: Copy;
    fn mark(&self) -> Self::Mark;
    fn resume(&mut self, mark: Self::Mark);
}

impl GbRetain for FieldWriter<'_> {
    type Mark = FieldPrefix;

    fn mark(&self) -> FieldPrefix {
        self.prefix()
    }

    fn resume(&mut self, mark: FieldPrefix) {
        FieldWriter::resume(self, mark);
    }
}

/// Opening metadata captured at the start of a logical frame for `VID2` finalization.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbVideoStart {
    at: u64,
    offset: u32,
    raster: u16,
    sequence: u64,
    complete: bool,
}

impl GbVideoStart {
    /// Accepted start tick `F` captured when opening this logical frame.
    #[must_use]
    pub const fn start_edge(self) -> u64 {
        self.at
    }

    /// Tick offset into the opening scanline (`0` when aligned to line start or LCD off).
    #[must_use]
    pub const fn line_offset(self) -> u32 {
        self.offset
    }

    /// Opening visible raster index (`0..=143`).
    #[must_use]
    pub const fn raster(self) -> u16 {
        self.raster
    }

    /// Frame sequence index before this logical frame completes.
    #[must_use]
    pub const fn sequence(self) -> u64 {
        self.sequence
    }

    /// Whether this opening cut begins a complete logical frame.
    #[must_use]
    pub const fn is_complete(self) -> bool {
        self.complete
    }

    /// Finalize the `FieldWriter` after reaching a logical frame boundary.
    #[must_use]
    pub fn finish<'a>(self, system: &System<Gb>, writer: FieldWriter<'a>) -> Field<'a> {
        let end = system.cut().edge;
        let boundary = system.gb_last_frame_boundary();
        let info = FieldInfo {
            index: self.sequence,
            complete: self.complete
                && boundary.is_some_and(|b| b.sequence == self.sequence + 1 && b.at == end),
            aperture: Aperture::FullRaster,
            standard: VideoStandard::Ntsc,
            start: self.at,
            end,
            parity: Parity::Progressive,
            aligned: boundary.is_some_and(|b| b.aligned),
            start_cut: (self.offset != 0).then_some(FieldCut {
                raster: self.raster,
                offset: self.offset,
                line_ticks: 1824,
            }),
        };
        writer.finish_source(
            info,
            SourceId::GbPpu,
            self.at.saturating_sub(u64::from(self.offset)),
        )
    }
}

/// Owned standalone Game Boy machine composition.
pub struct Machine {
    pub(super) parameters: GbParameters,
    pub(super) medium: top_state::file::Medium,
    pub(super) boot: BootRom,
    pub(super) cpu: Sm83,
    pub(super) board: GbBoardState,
    pub(super) ppu: GbPpu,
    pub(super) apu: Apu,
    pub(super) mixer: GbMixer,
    pub(super) timer: GbTimerState,
    pub(super) joypad: GbJoypadState,
    pub(super) serial: GbSerialState,
    pub(super) dma: GbDmaState,
    pub(super) cart: GbCart,
    pub(super) wram: MemBlock,
    pub(super) hram: MemBlock,
    pub(super) vram: MemBlock,
    pub(super) oam: MemBlock,
}

impl Composition for Gb {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Gb;

    fn table(kind: TableKind) -> &'static ResourceTable {
        match kind {
            TableKind::Fast | TableKind::Exact => &TABLE,
            TableKind::Audit => &AUDIT,
        }
    }

    fn reference_bounds(_: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        GbTimebase.reference_bounds(from, target)
    }

    fn scalar_seed(machine: &Machine) -> GbScalars {
        machine.scalars()
    }

    fn run<X: Exec>(machine: &mut Machine, exec: &mut Execution<'_, X>, from: u64) {
        machine.advance(exec, from, false, &mut ());
    }
}

const CART_RAM_ID: MemId = MemId {
    path: state::CART_PATH,
    key: 1,
};

impl System<Gb> {
    /// Power on a standalone DMG or MGB Game Boy console.
    ///
    /// # Errors
    /// Rejects unsupported profiles, invalid boot ROMs, unsupported cartridge
    /// mappers, save-RAM length mismatches, and invalid state layouts.
    pub fn gb_power_on(
        config: GbConfig,
        rom: Box<[u8]>,
        save_ram: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, GbPowerOnError> {
        let boot = Self::gb_boot(config.profile, config.boot)?;
        let cart = GbCart::new(rom, save_ram, CART_RAM_ID).map_err(GbPowerOnError::Cart)?;
        Self::gb_mount(config.profile, config.seed, boot, cart, instance)
    }

    /// Power on with a resolved board and its normalized immutable ROM body.
    ///
    /// # Errors
    /// Rejects unsupported profiles, invalid media and mismatched save RAM.
    pub fn gb_power_on_resolved(
        config: GbConfig,
        profile: top_cart::gb::BoardProfile,
        rom: Box<[u8]>,
        save_ram: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, GbPowerOnError> {
        let boot = Self::gb_boot(config.profile, config.boot)?;
        if profile.rom_bytes != rom.len() {
            return Err(GbPowerOnError::Cart(CartError::InvalidGeometry));
        }
        let cart = GbCart::with_config(profile.into(), rom, save_ram, CART_RAM_ID)
            .map_err(GbPowerOnError::Cart)?;
        Self::gb_mount(config.profile, config.seed, boot, cart, instance)
    }

    fn gb_boot(profile: GbProfile, source: BootSource) -> Result<BootRom, GbPowerOnError> {
        if !profile.supported_core1() {
            return Err(GbPowerOnError::UnsupportedProfile(profile));
        }
        BootRom::resolve(profile, source).map_err(GbPowerOnError::Boot)
    }

    fn gb_mount(
        profile: GbProfile,
        seed: u64,
        boot: BootRom,
        cart: GbCart,
        instance: NonZeroU64,
    ) -> Result<Self, GbPowerOnError> {
        let medium = top_state::file::Medium {
            hash: Sha256::digest(cart.rom()).into(),
            len: u64::try_from(cart.rom().len()).unwrap_or(u64::MAX),
        };
        let (wram, hram, vram, oam) = build_ram_blocks(seed, profile);

        let (cpu, board, ppu, timer, joypad, serial, dma) =
            init_subsystems(profile, seed, &boot, cart.config());

        let apu = init_apu(profile, &board, &timer);
        let parameters = GbParameters {
            profile,
            seed,
            boot_role: boot.role,
            boot_class: boot.class,
            boot_sha1: boot.sha1,
            cart: cart.config(),
        };

        let mut digest = Sha256::new();
        digest.update(state::POLICY);
        digest.update(parameters.config_bytes());
        digest.update(seed.to_le_bytes());
        digest.update(medium.len.to_le_bytes());
        digest.update(medium.hash);
        let mut fingerprint = [0u8; 16];
        fingerprint.copy_from_slice(&digest.finalize()[..16]);

        let machine = Machine {
            parameters,
            medium,
            boot,
            cpu,
            board,
            ppu,
            apu,
            mixer: GbMixer::COLD,
            timer,
            joypad,
            serial,
            dma,
            cart,
            wram,
            hram,
            vram,
            oam,
        };
        let host_event_capacity = u16::try_from(HOST_EVENT_SLOTS).unwrap_or(u16::MAX);
        let mut synced = Synced::new(
            machine,
            instance,
            &MachineIdentity {
                fingerprint,
                behaviour_epoch: state::BEHAVIOUR_EPOCH,
                tables: TABLE.fingerprint(),
                continuations: &[],
                host_event_capacity,
            },
        )
        .map_err(GbPowerOnError::State)?;
        synced.set_cut(Time::gb(0));
        Ok(Self::new(synced))
    }

    #[must_use]
    pub const fn gb_profile(&self) -> GbProfile {
        self.machine.sys.parameters.profile
    }

    #[must_use]
    pub const fn gb_registers(&self) -> Registers {
        self.machine.sys.cpu.registers()
    }

    #[must_use]
    pub const fn gb_ime(&self) -> bool {
        self.machine.sys.cpu.ime()
    }

    #[must_use]
    pub const fn gb_ir(&self) -> u8 {
        self.machine.sys.cpu.ir()
    }

    #[must_use]
    pub const fn gb_dormant(&self) -> Option<Dormant> {
        self.machine.sys.cpu.dormant()
    }

    #[must_use]
    pub const fn gb_timer(&self) -> GbTimerState {
        self.machine.sys.timer
    }

    #[must_use]
    pub const fn gb_joypad(&self) -> GbJoypadState {
        self.machine.sys.joypad
    }

    #[must_use]
    pub const fn gb_serial(&self) -> GbSerialState {
        self.machine.sys.serial
    }

    #[must_use]
    pub const fn gb_dma(&self) -> GbDmaState {
        self.machine.sys.dma
    }

    #[must_use]
    pub const fn gb_ppu(&self) -> GbPpu {
        self.machine.sys.ppu
    }

    #[must_use]
    pub const fn gb_board(&self) -> GbBoardState {
        self.machine.sys.board
    }

    #[must_use]
    pub const fn gb_cart(&self) -> &GbCart {
        &self.machine.sys.cart
    }

    /// Retained rumble level for the outward effect sink.
    #[must_use]
    pub fn gb_rumble_level(&self, port: u32) -> Option<top_bus::av::Level> {
        self.machine.sys.cart.rumble_level(port)
    }

    /// Retained motor duty level at the last logical field boundary.
    #[must_use]
    pub fn gb_rumble_field_level(&self, port: u32) -> Option<top_bus::av::Level> {
        self.machine.sys.cart.rumble_field_level(port)
    }

    /// Drive the cartridge IR input from a connected optical peer.
    pub fn gb_set_cart_ir_input(&mut self, light: bool) {
        self.machine.sys.cart.set_ir_input(light);
    }

    /// Read the cartridge's IR LED drive level.
    #[must_use]
    pub const fn gb_cart_ir_output(&self) -> Option<bool> {
        self.machine.sys.cart.ir_output()
    }

    /// Consume the pending cartridge speaker tone selection.
    pub fn gb_take_cart_tone(&mut self) -> Option<u8> {
        self.machine.sys.cart.take_tone()
    }

    /// Seed mapper-specific persistent storage at the initial machine cut.
    ///
    /// # Errors
    /// Rejects a noninitial or provisional cut or an invalid durable format.
    pub fn gb_import_durable(
        &mut self,
        data: &[u8],
        host_epoch: Option<u64>,
    ) -> Result<DurableImport, CartError> {
        if self.cut() != Time::gb(0) || self.machine.canonical().is_err() {
            return Err(CartError::InvalidImportCut);
        }
        self.machine.begin_provisional();
        let result = self.machine.sys.cart.import_durable(data, host_epoch);
        self.machine.set_cut(Time::gb(0));
        result
    }

    /// Import initial SRAM with mapper-specific normalization.
    ///
    /// # Errors
    /// Rejects a noninitial or provisional machine cut.
    pub fn gb_import_sram(&mut self, data: &[u8]) -> Result<SramImport, CartError> {
        if self.cut() != Time::gb(0) || self.machine.canonical().is_err() {
            return Err(CartError::InvalidImportCut);
        }
        Ok(self.machine.sys.cart.import_sram(data))
    }

    /// Apply a normalized RTC start at the initial machine cut.
    ///
    /// # Errors
    /// Rejects a noninitial cut, a missing RTC or an invalid phase.
    pub fn gb_set_rtc_start(&mut self, start: RtcSnapshot) -> Result<(), CartError> {
        if self.cut() != Time::gb(0) || self.machine.canonical().is_err() {
            return Err(CartError::InvalidRtcCut);
        }
        self.machine.begin_provisional();
        let result = self.machine.sys.cart.set_rtc_start(start);
        self.machine.set_cut(Time::gb(0));
        result
    }

    /// Apply the session's normalized offline delta at the initial cut.
    ///
    /// # Errors
    /// Rejects a noninitial cut or a cartridge without an RTC.
    pub fn gb_advance_rtc_offline(&mut self, elapsed_seconds: u64) -> Result<(), CartError> {
        if self.cut() != Time::gb(0) || self.machine.canonical().is_err() {
            return Err(CartError::InvalidRtcCut);
        }
        if !self.machine.sys.cart.config().mapper.has_rtc_clock() {
            return Err(CartError::NoRtc);
        }
        self.machine.begin_provisional();
        self.machine.sys.cart.advance_rtc_offline(elapsed_seconds);
        self.machine.set_cut(Time::gb(0));
        Ok(())
    }

    /// Forward confirmation from the owner of the durable writer.
    pub fn gb_confirm_saved(&mut self, generation: u64) -> bool {
        self.machine.sys.cart.confirm_saved(generation)
    }

    #[must_use]
    pub fn gb_wram(&self) -> &[u8] {
        self.machine.sys.wram.bytes()
    }

    #[must_use]
    pub fn gb_hram(&self) -> &[u8] {
        self.machine.sys.hram.bytes()
    }

    #[must_use]
    pub fn gb_vram(&self) -> &[u8] {
        self.machine.sys.vram.bytes()
    }

    #[must_use]
    pub fn gb_oam(&self) -> &[u8] {
        self.machine.sys.oam.bytes()
    }

    /// Side-effect-free memory peek at `addr` (drives no guest bus or contention).
    #[must_use]
    pub fn gb_peek(&self, addr: u16) -> u8 {
        self.machine.sys.peek(addr, self.cut().edge)
    }

    /// Pure bus-ownership arbitration snapshot at the current cut.
    #[must_use]
    pub const fn gb_arbitration_strobe(&self) -> ArbitrationStrobe {
        self.machine.sys.arbitration_strobe()
    }

    /// Most recently recognized logical frame boundary, if any.
    #[must_use]
    pub const fn gb_last_frame_boundary(&self) -> Option<GbFrameBoundary> {
        self.machine.sys.board.last_boundary
    }

    /// Pure ADR-0025 §4 frame-cut candidate query assuming no future `LCDC` writes.
    #[must_use]
    pub fn gb_next_frame_cut(&self) -> (Time, GbCutReason) {
        let (edge, reason) = self.machine.sys.next_frame_cut();
        (Time::gb(edge), reason)
    }

    /// Capture video opening metadata at the current cut for [`GbVideoStart::finish`].
    #[must_use]
    pub fn gb_video_start(&self) -> GbVideoStart {
        let m = &self.machine.sys;
        let at = self.cut().edge;
        let boundary = m.board.last_boundary;
        let offset = if m.ppu.lcd_enabled() {
            u32::from(m.ppu.dot) * 4
                + u32::try_from(
                    at.saturating_sub(m.ppu.next_dot_at.saturating_sub(4))
                        .min(3),
                )
                .unwrap_or(0)
        } else {
            0
        };
        GbVideoStart {
            at,
            offset,
            raster: u16::from(m.ppu.line.min(143)),
            sequence: boundary.map_or(0, |b| b.sequence),
            complete: at == 0 || boundary.is_some_and(|b| b.at == at),
        }
    }

    /// Enqueue a timestamped host input on `DomainId::Gb` in acceptance order.
    ///
    /// # Errors
    /// Rejects foreign domains, terminal-horizon timestamps, past timestamps,
    /// provisional cuts, and full input queues without altering machine state.
    pub fn gb_submit_input(&mut self, at: Time, input: GbInput) -> Result<(), SubmitError> {
        if !GbTimebase.is_live(at) {
            return Err(SubmitError::Invalid);
        }
        if at.edge < self.cut().edge {
            return Err(SubmitError::Past);
        }
        self.machine.canonical().map_err(|_| SubmitError::Invalid)?;
        let (kind, value) = match input {
            GbInput::Buttons(mask) => (GbHostInputKind::Buttons, mask),
            GbInput::Reset => (GbHostInputKind::Reset, 0),
        };
        let events = &mut self.machine.sys.board.events;
        let free = events
            .iter()
            .position(|event| event.at.is_none())
            .ok_or(SubmitError::Full)?;
        let pos = events[..free].partition_point(|event| event.at.is_some_and(|t| t <= at.edge));
        events[pos..=free].rotate_right(1);
        events[pos] = GbHostEvent {
            at: Some(at.edge),
            kind,
            value,
        };
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }

    /// Advance up to the earliest live ADR-0025 §4 logical frame cut or `horizon`.
    pub fn gb_run_frame_bounded(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        workspace: &mut GbFrameWorkspace<'_>,
    ) -> GbFrameRun<Infallible> {
        self.gb_run_frame_video(exec, horizon, workspace, &mut ())
    }

    /// Advance up to the earliest live logical frame cut or `horizon`, emitting
    /// canonical `SourceId::GbPpu` pixels and `GB_AUDIO_SOURCE` PCM to `output`.
    pub fn gb_run_frame_video(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        workspace: &mut GbFrameWorkspace<'_>,
        output: &mut impl FrameSink,
    ) -> GbFrameRun<Infallible> {
        let from = self.cut();
        let outcome = if Gb::reference_bounds(&self.machine.sys, from, horizon).is_none() {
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
            self.machine.sys.advance(&mut run, from.edge, true, output);
            let cut = Time::gb(run.stop_at);
            self.machine.set_cut(cut);
            RunOutcome::Reached(cut)
        };
        self.frame_result(from, outcome)
    }

    /// Advance to an exact target while emitting canonical GB pixels and PCM to `output`.
    pub fn gb_run_until_video(
        &mut self,
        exec: &mut Play,
        target: Time,
        output: &mut impl FrameSink,
    ) -> RunOutcome<Infallible> {
        let from = self.cut();
        if Gb::reference_bounds(&self.machine.sys, from, target).is_none() {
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
        self.machine.sys.advance(&mut run, from.edge, false, output);
        self.machine.set_cut(target);
        RunOutcome::Reached(target)
    }

    /// Observe a bounded frame run with debugger stops and optional rewindable video output.
    pub fn gb_run_frame_stoppable<O, R, S>(
        &mut self,
        exec: &mut Inspect<O>,
        horizon: Time,
        workspace: &mut GbFrameWorkspace<'_>,
        frame_step: Option<RuleMatch<R>>,
        output: Option<&mut S>,
    ) -> GbFrameRun<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        S: GbRetain,
    {
        let from = self.cut();
        let outcome = self.run_frame_observed(exec, horizon, workspace, frame_step, output);
        self.frame_result(from, outcome)
    }

    fn run_frame_observed<O, R, S>(
        &mut self,
        exec: &mut Inspect<O>,
        horizon: Time,
        workspace: &mut GbFrameWorkspace<'_>,
        frame_step: Option<RuleMatch<R>>,
        mut output: Option<&mut S>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        S: GbRetain,
    {
        let from = self.cut();
        if Gb::reference_bounds(&self.machine.sys, from, horizon).is_none() {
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

        let table = Gb::table(exec.table);
        let entry = RunMark::take(exec);
        let mut run = Execution::new_reference(exec, horizon, table);
        run.pass = Pass::Armed;
        run.from = from.edge;
        run.with_matches();
        self.machine.begin_provisional();
        let prefix = output.as_deref().map(GbRetain::mark);
        if let Some(writer) = output.as_deref_mut() {
            self.machine.sys.advance(&mut run, from.edge, true, writer);
        } else {
            self.machine.sys.advance(&mut run, from.edge, true, &mut ());
        }
        let cut = Time::gb(run.stop_at);
        let mut ties = Vec::new();
        take_ties(&mut run.requests, cut.edge, &mut ties);

        if run.through.is_some_and(|at| at >= cut.edge) {
            entry.restore(run.exec);
            if let Some((writer, mark)) = output.as_deref_mut().zip(prefix) {
                writer.resume(mark);
            }
            if let Err(e) = top_state::load(&mut self.machine, workspace.recovery) {
                return RunOutcome::StateError(e);
            }
            self.machine.begin_provisional();
            let mut retain = Execution::new_reference(run.exec, cut, table);
            retain.pass = Pass::Retain;
            retain.from = from.edge;
            retain.with_matches();
            if let Some(writer) = output.as_deref_mut() {
                self.machine
                    .sys
                    .advance(&mut retain, from.edge, true, writer);
            } else {
                self.machine
                    .sys
                    .advance(&mut retain, from.edge, true, &mut ());
            }
            ties.retain(|hit| hit.at.edge < cut.edge);
        }

        self.machine.set_cut(cut);
        let exec = run.exec;
        if let Err(error) = self.frame_equal_cut(exec, cut, workspace.equality, &mut ties) {
            entry.restore(exec);
            if let Some((writer, mark)) = output.zip(prefix) {
                writer.resume(mark);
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
        self.frame_stops(from, cut, ties, frame_step)
    }

    fn frame_equal_cut<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        cut: Time,
        equality: &mut Slot<Machine>,
        ties: &mut Vec<Hit<Vec<RuleMatch<R>>>>,
    ) -> Result<(), StateError>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        if cut.edge >= GbTimebase::HORIZON - 1 {
            return Ok(());
        }
        self.save(equality)?;
        let mark = RunMark::take(exec);
        let table = Gb::table(exec.table);
        let mut instant = Execution::new_reference(exec, Time::gb(cut.edge + 1), table);
        instant.pass = Pass::Ties;
        instant.from = cut.edge;
        instant.with_matches();
        self.machine.begin_provisional();
        self.machine
            .sys
            .advance(&mut instant, cut.edge, false, &mut ());
        take_ties(&mut instant.requests, cut.edge, ties);
        mark.restore(exec);
        top_state::load(&mut self.machine, equality)
    }

    fn frame_stops<R>(
        &self,
        from: Time,
        cut: Time,
        ties: Vec<Hit<Vec<RuleMatch<R>>>>,
        frame_step: Option<RuleMatch<R>>,
    ) -> RunOutcome<R> {
        let mut stops = flatten(ties, |_| None);
        if let Some(boundary) = self
            .gb_last_frame_boundary()
            .filter(|b| b.at > from.edge && b.at == cut.edge)
        {
            if let Some(step) = frame_step {
                stops.push(StopRequest {
                    site: StopSite::FieldEnd,
                    source: top_bus::SourceId::Device(SourceId::GbPpu as u16),
                    at: cut,
                    occurrence: boundary.sequence,
                    rule_id: step.rule_id,
                    reason: step.reason,
                    pending: false,
                    activity: None,
                });
            }
        }
        stops.sort_by_key(|s| (s.at.edge, site_order(s.site), s.occurrence, s.rule_id));
        if stops.is_empty() {
            RunOutcome::Reached(cut)
        } else {
            RunOutcome::Stopped { cut, stops }
        }
    }

    fn frame_result<R>(&self, from: Time, outcome: RunOutcome<R>) -> GbFrameRun<R> {
        let boundary = match &outcome {
            RunOutcome::Reached(cut) | RunOutcome::Stopped { cut, .. } => self
                .gb_last_frame_boundary()
                .filter(|b| b.at > from.edge && b.at == cut.edge),
            _ => None,
        };
        GbFrameRun { outcome, boundary }
    }
}

fn build_ram_blocks(seed: u64, profile: GbProfile) -> (MemBlock, MemBlock, MemBlock, MemBlock) {
    let mut wram = MemBlock::new(
        MemId {
            path: state::BOARD_PATH,
            key: 1,
        },
        MemClass::Volatile,
        WRAM_LEN,
    );
    let mut hram = MemBlock::new(
        MemId {
            path: state::BOARD_PATH,
            key: 2,
        },
        MemClass::Volatile,
        HRAM_LEN,
    );
    let mut vram = MemBlock::new(
        MemId {
            path: state::PPU_PATH,
            key: 1,
        },
        MemClass::Volatile,
        VRAM_LEN,
    );
    let mut oam = MemBlock::new(
        MemId {
            path: state::PPU_PATH,
            key: 2,
        },
        MemClass::Volatile,
        OAM_LEN,
    );
    board::seed_mem_block(seed, profile, RamRegion::Wram, &mut wram);
    board::seed_mem_block(seed, profile, RamRegion::Hram, &mut hram);
    board::seed_mem_block(seed, profile, RamRegion::Vram, &mut vram);
    board::seed_mem_block(seed, profile, RamRegion::Oam, &mut oam);
    (wram, hram, vram, oam)
}

fn init_subsystems(
    profile: GbProfile,
    seed: u64,
    boot: &BootRom,
    cart_cfg: GbCartConfig,
) -> (
    Sm83,
    GbBoardState,
    GbPpu,
    GbTimerState,
    GbJoypadState,
    GbSerialState,
    GbDmaState,
) {
    // R-SYS §5: DMG/MGB power on with OBP0/OBP1 floating high ($FF); CGB initializes them to $00.
    let obp = if profile.is_monochrome() { 0xff } else { 0x00 };
    let ppu_model = ppu_shell::profile_to_ppu_model(profile);
    if boot.has_rom() {
        (
            Sm83::new(profile.sm83_model(), Registers::default()),
            GbBoardState::cold(seed, profile),
            GbPpu::cold(ppu_model, obp, obp),
            GbTimerState::cold(),
            GbJoypadState::cold(),
            GbSerialState::cold(),
            GbDmaState::cold(profile),
        )
    } else {
        let h = boot::handover_state(profile, cart_cfg.header_checksum);
        let mut dma = GbDmaState::cold(profile);
        dma.reg_ff46 = h.dma_latch;
        (
            Sm83::new(profile.sm83_model(), h.registers),
            GbBoardState::handover(seed, profile, h.if_reg, h.ie_reg, h.apu_regs),
            GbPpu::handover(
                ppu_model,
                h.lcdc,
                h.stat_enable,
                h.ly,
                h.dot,
                h.lyc,
                h.bgp,
                [obp, obp],
            ),
            GbTimerState::handover(h.div_counter),
            GbJoypadState::handover(),
            GbSerialState::handover(h.serial_clock_phase),
            dma,
        )
    }
}

struct BoardPpuBus<'a> {
    strobe: ArbitrationStrobe,
    vram: &'a [u8],
    oam: &'a [u8],
}

impl PpuBus for BoardPpuBus<'_> {
    fn read_vram(&self, _bank: u8, addr: u16) -> u8 {
        match ppu_access(&self.strobe, Bus::Vram, addr) {
            PpuAccessDecision::Grant => self
                .vram
                .get(usize::from(addr & 0x1fff))
                .copied()
                .unwrap_or(0xff),
            PpuAccessDecision::Constant(byte) => byte,
            PpuAccessDecision::ReadAt(eff) => self
                .vram
                .get(usize::from(eff & 0x1fff))
                .copied()
                .unwrap_or(0xff),
        }
    }

    fn read_oam(&self, index: u8) -> u8 {
        let addr = 0xfe00 + u16::from(index);
        match ppu_access(&self.strobe, Bus::Oam, addr) {
            PpuAccessDecision::Grant => self.oam.get(usize::from(index)).copied().unwrap_or(0xff),
            PpuAccessDecision::Constant(byte) => byte,
            PpuAccessDecision::ReadAt(eff) => self
                .oam
                .get(usize::from(eff.wrapping_sub(0xfe00)))
                .copied()
                .unwrap_or(0xff),
        }
    }
}

const fn apu_variant(profile: GbProfile) -> Variant {
    match profile {
        GbProfile::Dmg0 | GbProfile::DmgA | GbProfile::DmgB | GbProfile::DmgC | GbProfile::Sgb => {
            Variant::Dmg
        }
        GbProfile::Mgb | GbProfile::Sgb2 => Variant::Mgb,
        GbProfile::Cgb0 => Variant::Cgb0,
        GbProfile::CgbA => Variant::CgbA,
        GbProfile::CgbB => Variant::CgbB,
        GbProfile::CgbC => Variant::CgbC,
        GbProfile::CgbD => Variant::CgbD,
        GbProfile::CgbE => Variant::CgbE,
        GbProfile::Agb => Variant::AgbGbHost,
    }
}

const fn apu_div_level(div_counter: u16, double_speed: bool) -> bool {
    div_counter & if double_speed { 0x2000 } else { 0x1000 } != 0
}

fn init_apu(profile: GbProfile, board: &GbBoardState, timer: &GbTimerState) -> Apu {
    let variant = apu_variant(profile);
    let mut apu = if board.boot_overlay {
        Apu::power_on(variant, board.wave_ram)
    } else {
        Apu::from_gb_handover(variant, board.wave_ram, board.apu_regs)
    };
    apu.set_div_apu_level(apu_div_level(timer.div_counter, board.double_speed));
    apu
}
const fn sm83_cycle_kind(kind: Kind) -> CycleKind {
    match kind {
        Kind::Fetch => CycleKind::Fetch,
        Kind::Read | Kind::Internal => CycleKind::Read,
        Kind::Write => CycleKind::Write,
    }
}

impl Machine {
    const fn profile(&self) -> GbProfile {
        self.parameters.profile
    }

    const fn cpu_inputs(&self) -> Inputs {
        Inputs {
            ie: self.board.ie_reg,
            interrupt_flags: self.board.if_reg,
            joypad_wake: self.joypad.stop_wake(),
            speed_armed: self.board.key1_arm,
        }
    }

    pub(super) const fn arbitration_strobe(&self) -> ArbitrationStrobe {
        let mode = self.ppu.physical_mode();
        ArbitrationStrobe {
            profile: self.profile(),
            double_speed: self.board.double_speed,
            ppu_mode: mode,
            ppu_vram_read_open: self.ppu.vram_read_open(),
            ppu_vram_write_open: self.ppu.vram_write_open(),
            ppu_oam_read_open: self.ppu.oam_read_open(),
            ppu_oam_write_open: self.ppu.oam_write_open(),
            ppu_oam_row: self.ppu.oam_scan_row(),
            oam_dma_transferring: self.dma.transferring,
            oam_dma_warmup_oam_write_blocked: self.dma.warmup_oam_write_blocked(),
            oam_dma_source_bus_addr: self.dma.last_driven_source,
            oam_dma_next_source: self.dma.next_source,
            vram_dma_holding_cpu: false,
            vram_dma_source_addr: 0,
            ppu_fetching_vram: self.ppu.lcd_enabled() && mode == 3,
            ppu_fetching_oam: self.ppu.lcd_enabled() && matches!(mode, 2 | 3),
        }
    }

    pub(super) fn next_frame_cut(&self) -> (u64, GbCutReason) {
        let deadline = self.board.frame_deadline;
        if self.ppu.lcd_enabled() {
            if let Some(real_at) = self.ppu.predict_real_vblank_tick(self.board.frame_start) {
                if real_at <= deadline {
                    let reason = if self.ppu.suppressed_first_frame() {
                        GbCutReason::RealVBlankSuppressed
                    } else {
                        GbCutReason::RealVBlank
                    };
                    return (real_at, reason);
                }
            }
            (deadline, GbCutReason::Ceiling)
        } else {
            if let Some(synth_at) = self.board.next_synthetic_cut() {
                if synth_at <= deadline {
                    return (synth_at, GbCutReason::SyntheticBlank);
                }
            }
            (deadline, GbCutReason::Ceiling)
        }
    }

    /// Evaluate and commit a logical frame boundary strictly before effects at `at`.
    fn check_frame_boundary(&mut self, at: u64) -> bool {
        if at <= self.board.frame_start {
            return false;
        }
        let detected = if self.ppu.is_real_vblank_cut(at) {
            let suppressed = self.ppu.suppressed_first_frame();
            let reason = if suppressed {
                GbCutReason::RealVBlankSuppressed
            } else {
                GbCutReason::RealVBlank
            };
            // Boot-field exception: the opening field from `t = 0` has no prior boundary,
            // so treat it as raster-aligned when it finishes on a real VBlank cut; every
            // later field requires its previous boundary to also have been a real VBlank cut.
            let prev_real = self
                .board
                .last_boundary
                .map_or(self.board.frame_start == 0, |b| b.reason.is_real());
            Some((reason, suppressed, prev_real))
        } else if !self.ppu.lcd_enabled() && self.board.next_synthetic_cut() == Some(at) {
            Some((GbCutReason::SyntheticBlank, true, false))
        } else if at == self.board.frame_deadline {
            let blanked = !self.ppu.lcd_enabled() || self.ppu.suppressed_first_frame();
            Some((GbCutReason::Ceiling, blanked, false))
        } else {
            None
        };

        let Some((reason, blanked, aligned)) = detected else {
            return false;
        };
        let next_seq = self
            .board
            .last_boundary
            .map_or(1, |b| b.sequence.saturating_add(1));
        self.board.last_boundary = Some(GbFrameBoundary {
            at,
            sequence: next_seq,
            reason,
            blanked,
            aligned,
        });
        self.cart.finish_rumble_field();
        self.board.frame_start = at;
        self.board.frame_deadline = at
            .saturating_add(GbTimebase::FIELD)
            .min(GbTimebase::HORIZON - 1);
        if !self.ppu.lcd_enabled() {
            self.ppu.mark_blank_span_pending();
        }
        true
    }

    fn next_event_tick(&self) -> u64 {
        let mut next = self.board.frame_deadline;
        if let Some(synth) = self.board.next_synthetic_cut() {
            next = next.min(synth);
        }
        if let Some(host_at) = self.board.events[0].at {
            next = next.min(host_at);
        }
        if !self.ppu.lcd_enabled() && self.ppu.blank_span_pending() {
            next = next.min(self.board.frame_start);
        }
        if self.ppu.lcd_enabled() {
            next = next.min(self.ppu.next_dot_at);
        }
        if !self.timer.stopped {
            next = next.min(self.board.next_div_tick_at);
        }
        if self.board.joypad_settle_at != u64::MAX {
            next = next.min(self.board.joypad_settle_at);
        }
        if let Some((timing, effect_taken)) = self.cpu.granted() {
            if !effect_taken {
                if let Some(eff) = timing.effect {
                    next = next.min(eff);
                }
            }
            next = next.min(timing.end);
        } else {
            match self.cpu.dormant() {
                None => next = next.min(self.board.cpu_next_at),
                Some(Dormant::Halted) => {
                    next = next
                        .min(self.board.cpu_next_at)
                        .min(self.board.halt_sample_at);
                }
                Some(Dormant::Stopped | Dormant::Locked) => {}
            }
        }
        next
    }

    fn advance<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
        bounded: bool,
        output: &mut impl FrameSink,
    ) {
        let mut at_previous = from;
        let mut rtc_at = from.saturating_sub(1);
        loop {
            let at = self.next_event_tick();
            let elapsed_at = at.min(exec.stop_at);
            self.cart
                .tick_rumble(elapsed_at.saturating_sub(at_previous));
            at_previous = elapsed_at;
            if at >= exec.stop_at {
                // Recognize an exact-target boundary at `stop_at` without executing `stop_at`.
                let _ = self.check_frame_boundary(exec.stop_at);
                break;
            }
            // Step 0a: Frame cut check strictly before any effects at `at` (ADR-0025 §4).
            if self.check_frame_boundary(at) && bounded {
                exec.stop_at = at;
                break;
            }
            exec.verify_cut(at);
            self.cart.tick_rtc(at.saturating_sub(rtc_at));
            rtc_at = at;
            self.advance_audio(at, true, output);

            // Step 0b: Apply queued host inputs stamped at `at` in acceptance order.
            self.apply_inputs(exec, at);

            // Step 0c: Wake a stopped CPU if host input pulled a selected joypad line low.
            self.check_stop_wake(at);

            // Step 1: Physical gates, PPU dot, joypad settling.
            self.step_devices_phase1(at, output);

            // Step 2: Granted CPU strobe if due at `at`.
            self.step_cpu_strobe(exec, at, output);

            // Step 3: PPU compare, STAT OR-gate and VBlank IRQ publication.
            let (vblank_irq, stat_irq) = self.ppu.flush_irqs();
            if vblank_irq {
                self.board.if_reg |= 0x01;
            }
            if stat_irq {
                self.board.if_reg |= 0x02;
            }

            // Step 4–6: Divider / TIMA, DIV-APU seam, and Serial divider shift.
            if !self.timer.stopped && self.board.next_div_tick_at == at {
                let tap_before = self.apu_div_level();
                let edges = self.timer.tick_t_cycle(self.board.double_speed);
                self.apply_divider_edges(edges, tap_before);
                self.board.next_div_tick_at = at.saturating_add(self.board.cpu_t_ticks());
            }

            // Step 7: CPU boundary — sample IRQ & commit M-cycle after device steps 1–6
            // (ADR-0025 §3.2 step 7), release ended DMA slot, handle mid-cycle HALT sample,
            // and grant the next M-cycle (initiating its DMA byte copy if active).
            self.step_cpu_boundary_and_grant(exec, at);
        }
        self.cart
            .tick_rtc(exec.stop_at.saturating_sub(1).saturating_sub(rtc_at));
        self.advance_audio(exec.stop_at, false, output);
    }

    fn advance_audio(&mut self, to: u64, inclusive: bool, output: &mut impl FrameSink) {
        let clock_held = self.timer.stopped && self.profile().is_monochrome();
        loop {
            let pcm_at = self.mixer.next_pcm_tick();
            let step_at = if clock_held {
                u64::MAX
            } else {
                self.mixer.next_step
            };
            let edge = pcm_at.min(step_at);
            if edge > to || edge == to && !inclusive {
                self.hold_audio(to, clock_held);
                break;
            }
            self.hold_audio(edge, clock_held);
            if pcm_at == edge {
                let first = self.mixer.index;
                let frame = self.mixer.sample();
                output.pcm(PcmBatch {
                    first,
                    rate: top_audio::RATE,
                    frames: &[frame],
                });
            }
            if step_at == edge {
                self.apu.advance_apu_ticks(1, |_, _| {});
                self.mixer.next_step = step_at.saturating_add(GbTimebase::APU_TICK);
            }
        }
    }

    fn hold_audio(&mut self, at: u64, clock_held: bool) {
        if at > self.mixer.at {
            self.mixer
                .hold(at, self.apu.current_stems([0; 2]), clock_held);
        }
    }

    fn apu_div_level(&self) -> bool {
        apu_div_level(self.timer.div_counter, self.board.double_speed)
    }

    fn apply_divider_edges(&mut self, edges: DividerEdges, tap_before: bool) {
        if edges.tima_irq {
            self.board.if_reg |= 0x04;
        }
        if edges.div_apu_fall {
            self.board.div_apu_edges = self.board.div_apu_edges.wrapping_add(1);
            self.apu.div_apu_falling_edge();
        } else if !tap_before && self.apu_div_level() {
            self.apu.div_apu_rising_edge();
        }
        let native_cgb = false;
        let sio_fall = if self.serial.fast_clock(native_cgb) {
            edges.serial_fast_fall
        } else {
            edges.serial_slow_fall
        };
        if sio_fall && self.serial.tick_divider_edge() {
            self.board.if_reg |= 0x08;
        }
    }

    fn apply_inputs<X: Exec>(&mut self, exec: &mut Execution<'_, X>, at: u64) {
        let mut order: u8 = 0;
        while self.board.events[0].at == Some(at) {
            let ev = core::mem::replace(&mut self.board.events[0], GbHostEvent::VACANT);
            self.board.events.rotate_left(1);
            match ev.kind {
                GbHostInputKind::Buttons => {
                    if self.joypad.set_buttons(ev.value) {
                        self.board.if_reg |= 0x10;
                    }
                }
                GbHostInputKind::Reset => self.reset_board_at(at),
                GbHostInputKind::Vacant => {}
            }
            if X::OBSERVED {
                let mut payload = [0u8; 16];
                payload[0] = ev.kind as u8;
                payload[1] = ev.value;
                exec.event(
                    0,
                    &Event::HostInput {
                        port: 0,
                        payload,
                        at,
                        order,
                    },
                );
                order = order.wrapping_add(1);
            }
        }
    }

    fn reset_board_at(&mut self, at: u64) {
        let profile = self.profile();
        let seed = self.parameters.seed;
        let events = self.board.events;
        let frame_start = self.board.frame_start;
        let frame_deadline = self.board.frame_deadline;
        let last_boundary = self.board.last_boundary;

        board::seed_mem_block(seed, profile, RamRegion::Wram, &mut self.wram);
        board::seed_mem_block(seed, profile, RamRegion::Hram, &mut self.hram);
        board::seed_mem_block(seed, profile, RamRegion::Vram, &mut self.vram);
        board::seed_mem_block(seed, profile, RamRegion::Oam, &mut self.oam);
        self.cart.reset();

        let (cpu, mut board, mut ppu, timer, joypad, serial, dma) =
            init_subsystems(profile, seed, &self.boot, self.cart.config());
        board.events = events;
        board.frame_start = frame_start;
        board.frame_deadline = frame_deadline;
        board.last_boundary = last_boundary;
        board.cpu_next_at = at;
        board.halt_sample_at = u64::MAX;
        board.next_div_tick_at = at;
        board.joypad_settle_at = u64::MAX;
        if ppu.lcd_enabled() {
            ppu.next_dot_at = at;
            board.lcd_off_at = None;
        } else {
            ppu.next_dot_at = u64::MAX;
            board.lcd_off_at = Some(at);
        }

        self.apu = init_apu(profile, &board, &timer);
        self.mixer.next_step = at.saturating_add(GbTimebase::APU_TICK);
        self.cpu = cpu;
        self.board = board;
        self.ppu = ppu;
        self.timer = timer;
        self.joypad = joypad;
        self.serial = serial;
        self.dma = dma;
    }

    fn check_stop_wake(&mut self, at: u64) {
        if matches!(self.cpu.dormant(), Some(Dormant::Stopped)) && self.joypad.stop_wake() {
            let completion = self.cpu.sample_dormant(self.cpu_inputs());
            if matches!(completion, Completion::StopLeave) {
                self.timer.leave_stop(self.cpu.ime());
                self.apu.set_stopped(false);
                self.board.cpu_next_at = at;
                self.board.next_div_tick_at = at;
            }
        }
    }

    fn step_cpu_boundary_and_grant<X: Exec>(&mut self, exec: &mut Execution<'_, X>, at: u64) {
        // Mid-cycle HALT sample on DMG/MGB after device steps 1–6 (ADR-0025 §3.2 step 7).
        if matches!(self.cpu.dormant(), Some(Dormant::Halted)) && self.board.halt_sample_at == at {
            let _ = self.cpu.sample_dormant(self.cpu_inputs());
            self.board.halt_sample_at = u64::MAX;
        }

        // Complete an in-flight M-cycle ending at `at`, sampling IRQ lines updated by steps 0–6.
        let mut completed_at = None;
        if let Some((timing, _)) = self.cpu.granted() {
            if timing.end != at {
                return;
            }
            let seq = self.cpu.proposal().expect("granted proposal").seq;
            let completion = self
                .cpu
                .complete(seq, at, self.cpu_inputs())
                .expect("complete granted SM83 M-cycle");
            self.apply_cpu_completion(completion, at);
            completed_at = Some(at);
            let is_dormant = self.cpu.dormant().is_some();
            self.dma.end_m_cycle(is_dormant);
            if !is_dormant {
                self.cart.clock_phi(1);
            }
        } else if self.board.cpu_next_at != at {
            return;
        }

        // Handle HALT polling cycle boundary.
        if matches!(self.cpu.dormant(), Some(Dormant::Halted)) {
            let offset = self.cpu.halt_sample_offset().unwrap_or(0);
            if offset == 0 {
                let _ = self.cpu.sample_dormant(self.cpu_inputs());
                if self.cpu.dormant().is_some() {
                    self.board.cpu_next_at = at.saturating_add(self.board.cpu_m_ticks());
                    self.board.halt_sample_at = u64::MAX;
                    return;
                }
            } else {
                self.board.halt_sample_at =
                    at.saturating_add(u64::from(offset) * self.board.cpu_t_ticks());
                self.board.cpu_next_at = at.saturating_add(self.board.cpu_m_ticks());
                return;
            }
        }

        if matches!(self.cpu.dormant(), Some(Dormant::Stopped | Dormant::Locked)) {
            self.board.cpu_next_at = u64::MAX;
            self.board.halt_sample_at = u64::MAX;
            return;
        }

        let Some(proposal) = self.cpu.proposal() else {
            return;
        };
        self.grant_cpu_cycle(exec, proposal, at, completed_at);
    }

    fn grant_cpu_cycle<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        proposal: Proposal,
        at: u64,
        completed_at: Option<u64>,
    ) {
        let t_ticks = self.board.cpu_t_ticks();
        let end = at.saturating_add(t_ticks * 4);
        let effect = (proposal.kind != Kind::Internal).then_some(at.saturating_add(t_ticks * 3));
        self.cpu
            .grant(
                proposal.seq,
                Timing {
                    start: at,
                    effect,
                    end,
                },
            )
            .expect("grant SM83 M-cycle");
        self.board.cpu_next_at = end;
        // OAM DMA copies one byte at the opening of each active transfer M-cycle
        // (paused while CPU is Halted/Stopped).
        self.step_dma_slot_copy(at);
        if proposal.kind == Kind::Internal {
            let strobe = self.arbitration_strobe();
            self.apply_proposal_oam_corruption(&strobe, proposal);
        }

        if X::OBSERVED {
            let addr = u32::from(proposal.addr);
            if proposal.kind == Kind::Fetch {
                exec.probe_committed(
                    &ProbeEvent::Insn {
                        master: 0,
                        pc: addr,
                        at,
                    },
                    completed_at,
                );
            }
            if proposal.kind != Kind::Internal {
                exec.probe(&ProbeEvent::Before {
                    master: 0,
                    addr,
                    kind: sm83_cycle_kind(proposal.kind),
                    at,
                });
            }
            exec.reserve(
                Resource::Global as u16,
                &Reservation {
                    master: 0,
                    seq: proposal.seq,
                    grant: Time::gb(at),
                    end: Some(Time::gb(end)),
                },
            );
        }
        exec.count(|c| c.masters[0].cycles += 1);
    }

    fn apply_cpu_completion(&mut self, completion: Completion, at: u64) {
        match completion {
            Completion::None | Completion::StopLeave => {}
            Completion::Acknowledge(bit) => {
                self.board.if_reg &= !(1u8 << bit);
            }
            Completion::StopEnter => {
                let tap_before = self.apu_div_level();
                let edges = self.timer.enter_stop(self.board.double_speed);
                self.apply_divider_edges(edges, tap_before);
                self.apu.set_stopped(true);
                self.board.cpu_next_at = u64::MAX;
                self.board.halt_sample_at = u64::MAX;
                self.board.next_div_tick_at = u64::MAX;
            }
            Completion::SpeedSwitch { .. } => {
                if self.profile().is_color() {
                    let tap_before = self.apu_div_level();
                    let edges = self.timer.reset_for_speed_switch(self.board.double_speed);
                    self.apply_divider_edges(edges, tap_before);
                    self.board.double_speed = !self.board.double_speed;
                    self.apu.set_double_speed(self.board.double_speed);
                    self.board.key1_arm = false;
                    self.board.next_div_tick_at = at.saturating_add(self.board.cpu_t_ticks());
                }
            }
        }
    }

    fn step_dma_slot_copy(&mut self, at: u64) {
        if let Some((eff_src, oam_idx)) = self.dma.begin_slot_copy(self.profile()) {
            let byte = match eff_src {
                Some(src_addr) => self.read_dma_source(src_addr, at),
                None => 0xff,
            };
            let written = self.oam.set(usize::from(oam_idx), byte);
            debug_assert!(written, "OAM DMA index < 160");
        }
    }

    fn step_devices_phase1(&mut self, at: u64, output: &mut impl FrameSink) {
        // Emit canonical blank marker once at the start of an LCD-off frame.
        if !self.ppu.lcd_enabled() && self.ppu.blank_span_pending() {
            self.ppu.emit_pending_blank_span(at, output);
        }

        // Advance pixel-FIFO PPU dot if due at `at`, routing VRAM/OAM reads through `ppu_access`.
        if self.ppu.lcd_enabled() && self.ppu.next_dot_at == at {
            let bus = BoardPpuBus {
                strobe: self.arbitration_strobe(),
                vram: self.vram.bytes(),
                oam: self.oam.bytes(),
            };
            self.ppu.step_dot(at, &bus, output);
        }

        // Advance DMG/MGB joypad select settling timer if due at `at`.
        if self.board.joypad_settle_at == at {
            if self.joypad.tick_base_t_cycle() {
                self.board.if_reg |= 0x10;
            }
            self.board.joypad_settle_at = if self.joypad.settling_ticks > 0 {
                at.saturating_add(GbTimebase::T_CYCLE)
            } else {
                u64::MAX
            };
        }
    }

    fn step_cpu_strobe<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        at: u64,
        output: &mut impl FrameSink,
    ) {
        let Some((timing, effect_taken)) = self.cpu.granted() else {
            return;
        };
        if effect_taken || timing.effect != Some(at) {
            return;
        }
        let proposal = self.cpu.proposal().expect("granted proposal");
        let if_before_write = self.board.if_reg;
        let data = self.execute_bus_access(proposal, at, output);

        self.cpu
            .effect(
                proposal.seq,
                at,
                Effect {
                    data,
                    if_before_write,
                },
            )
            .expect("apply SM83 bus effect");

        if X::OBSERVED {
            let kind = sm83_cycle_kind(proposal.kind);
            let addr = u32::from(proposal.addr);
            let data32 = u32::from(data);
            exec.event(
                0,
                &Event::Cycle {
                    seq: proposal.seq,
                    target: bus_of(self.profile(), proposal.addr) as u16,
                    kind,
                    addr,
                    data: data32,
                    status: CycleStatus::Ok,
                    request: timing.start,
                    grant: timing.start,
                    effect: at,
                    end: timing.end,
                },
            );
            exec.probe(&ProbeEvent::After {
                master: 0,
                addr,
                size: Size::Byte,
                pc: None,
                data: data32,
                kind,
                at,
            });
        }
    }

    fn apply_proposal_oam_corruption(&mut self, strobe: &ArbitrationStrobe, proposal: Proposal) {
        if !self.profile().is_dmg_family() {
            return;
        }
        for event in proposal.bus_events().into_iter().flatten() {
            let corr = oam_corruption(strobe, event);
            let (kind, row) = match corr {
                OamCorruptionEvent::None => continue,
                OamCorruptionEvent::Write(row) => (OamCorruptionKind::Write, row),
                OamCorruptionEvent::Read(row) => (OamCorruptionKind::Read, row),
            };
            let mut buf = [0u8; OAM_LEN];
            buf.copy_from_slice(self.oam.bytes());
            self.ppu
                .apply_oam_corruption(&mut buf, kind, event.addr, row);
            if buf != self.oam.bytes() {
                let written = self.oam.write(0, &buf);
                debug_assert!(written, "OAM corruption writeback in bounds");
            }
        }
    }

    fn execute_bus_access(
        &mut self,
        proposal: Proposal,
        at: u64,
        output: &mut impl FrameSink,
    ) -> u8 {
        let strobe = self.arbitration_strobe();
        let decision = cpu_access(&strobe, proposal.kind, proposal.addr);
        self.apply_proposal_oam_corruption(&strobe, proposal);
        match proposal.kind {
            Kind::Fetch | Kind::Read => match decision {
                CpuAccessDecision::Grant => self.read_raw(proposal.addr, at),
                CpuAccessDecision::ReadAt(eff) => self.read_raw(eff, at),
                CpuAccessDecision::ReadFf
                | CpuAccessDecision::Hold
                | CpuAccessDecision::Drop
                | CpuAccessDecision::WriteAt(_)
                | CpuAccessDecision::DmaConflict { .. } => 0xff,
            },
            Kind::Write => {
                let value = proposal.data;
                match decision {
                    CpuAccessDecision::Grant => self.write_raw(proposal.addr, value, at, output),
                    CpuAccessDecision::WriteAt(eff) => self.write_raw(eff, value, at, output),
                    CpuAccessDecision::DmaConflict {
                        oam_effect,
                        also_write_at,
                        ..
                    } => {
                        let oam_idx = usize::from(self.dma.byte_index);
                        if let Some(cur) = self.oam.get(oam_idx) {
                            let next = match oam_effect {
                                OamWriteEffect::None => cur,
                                OamWriteEffect::Zero => 0x00,
                                OamWriteEffect::AndWithCpu => cur & value,
                                OamWriteEffect::ReplaceWithCpu => value,
                            };
                            let written = self.oam.set(oam_idx, next);
                            debug_assert!(written, "OAM conflict byte in bounds");
                        }
                        if let Some(eff) = also_write_at {
                            self.write_raw(eff, value, at, output);
                        }
                    }
                    CpuAccessDecision::Drop
                    | CpuAccessDecision::Hold
                    | CpuAccessDecision::ReadFf
                    | CpuAccessDecision::ReadAt(_) => {}
                }
                value
            }
            Kind::Internal => 0xff,
        }
    }

    fn read_dma_source(&mut self, addr: u16, at: u64) -> u8 {
        let byte = match addr {
            0x0000..=0x7fff => {
                if self.board.boot_overlay {
                    if let Some(byte) = self.boot.read(self.profile(), addr) {
                        return byte;
                    }
                }
                self.cart.read_rom(addr)
            }
            0x8000..=0x9fff => {
                let eff = self.ppu.alias_cpu_vram_read(addr);
                self.vram.get(usize::from(eff & 0x1fff)).unwrap_or(0xff)
            }
            0xa000..=0xbfff => self.cart.read_ram(addr, self.board.sample_open_bus(at)),
            0xc000..=0xdfff => self.wram.get(usize::from(addr & 0x1fff)).unwrap_or(0xff),
            _ => 0xff,
        };
        self.cart.observe_bus(addr, true);
        byte
    }

    fn read_raw(&mut self, addr: u16, at: u64) -> u8 {
        let byte = self.read_bus_byte(addr, at);
        self.cart.observe_bus(addr, true);
        byte
    }

    fn read_bus_byte(&mut self, addr: u16, at: u64) -> u8 {
        match addr {
            0x0000..=0x7fff => {
                if self.board.boot_overlay {
                    if let Some(byte) = self.boot.read(self.profile(), addr) {
                        return byte;
                    }
                }
                let byte = self.cart.read_rom(addr);
                self.board.drive_data_bus(byte, at);
                byte
            }
            0x8000..=0x9fff => {
                let eff = self.ppu.alias_cpu_vram_read(addr);
                self.vram.get(usize::from(eff & 0x1fff)).unwrap_or(0xff)
            }
            0xa000..=0xbfff => {
                let open = self.board.sample_open_bus(at);
                if let Some(byte) = self.cart.read_ram_driven(addr) {
                    self.board.drive_data_bus(byte, at);
                    byte
                } else {
                    open
                }
            }
            0xc000..=0xfdff => {
                let byte = self.wram.get(usize::from(addr & 0x1fff)).unwrap_or(0xff);
                self.board.drive_data_bus(byte, at);
                byte
            }
            0xfe00..=0xfe9f => self.oam.get(usize::from(addr - 0xfe00)).unwrap_or(0xff),
            // Prohibited $FEA0–$FEFF: $00 when unblocked on monochrome profiles (R-SYS quirk 1).
            0xfea0..=0xfeff => 0x00,
            0xff10..=0xff3f | 0xff76..=0xff77 => {
                let context = self.apu_bus_context(addr);
                self.apu.read_gb_reg(context.address_bus_low, context)
            }
            0xff00..=0xff0f | 0xff40..=0xff75 | 0xff78..=0xff7f => self.read_io(addr),
            0xff80..=0xfffe => self.hram.get(usize::from(addr - 0xff80)).unwrap_or(0xff),
            0xffff => self.board.ie_reg,
        }
    }

    fn write_raw(&mut self, addr: u16, value: u8, at: u64, output: &mut impl FrameSink) {
        self.cart.observe_bus(addr, false);
        match addr {
            0x0000..=0x7fff => {
                // Active boot overlay suppresses external cartridge writes (R-SYS quirk 4).
                if self.board.boot_overlay && BootRom::covers_addr(self.profile(), addr) {
                    return;
                }
                self.board.drive_data_bus(value, at);
                self.cart.write_rom(addr, value);
            }
            0x8000..=0x9fff => {
                let written = self.vram.set(usize::from(addr & 0x1fff), value);
                debug_assert!(written, "VRAM write in bounds");
            }
            0xa000..=0xbfff => {
                self.board.drive_data_bus(value, at);
                self.cart.write_ram(addr, value);
            }
            0xc000..=0xfdff => {
                self.board.drive_data_bus(value, at);
                let written = self.wram.set(usize::from(addr & 0x1fff), value);
                debug_assert!(written, "WRAM/echo write in bounds");
            }
            0xfe00..=0xfe9f => {
                let written = self.oam.set(usize::from(addr - 0xfe00), value);
                debug_assert!(written, "OAM write in bounds");
            }
            0xfea0..=0xfeff => {}
            0xff00..=0xff7f => self.write_io(addr, value, at, output),
            0xff80..=0xfffe => {
                let written = self.hram.set(usize::from(addr - 0xff80), value);
                debug_assert!(written, "HRAM write in bounds");
            }
            0xffff => self.board.ie_reg = value,
        }
    }

    fn apu_bus_context(&self, addr: u16) -> BusContext {
        BusContext {
            address_bus_low: addr.to_le_bytes()[0],
            pc_low: self.cpu.registers().pc.to_le_bytes()[0],
            during_div_write: self.timer.pending_div_reset,
        }
    }

    fn read_io(&self, addr: u16) -> u8 {
        match addr {
            0xff00 => self.joypad.read_p1(),
            0xff01 => self.serial.read_sb(),
            0xff02 => self.serial.read_sc(false),
            0xff04 => self.timer.read_div(),
            0xff05 => self.timer.read_tima(),
            0xff06 => self.timer.read_tma(),
            0xff07 => self.timer.read_tac(),
            0xff0f => self.board.read_if(),
            0xff10..=0xff3f | 0xff76..=0xff77 => self.apu.peek_gb_reg(addr.to_le_bytes()[0]),
            0xff40 => self.ppu.lcdc,
            0xff41 => self.ppu.read_stat(self.dma.transferring),
            0xff42 => self.ppu.scy,
            0xff43 => self.ppu.scx,
            0xff44 => self.ppu.read_ly(),
            0xff45 => self.ppu.lyc,
            0xff46 => self.dma.read_ff46(),
            0xff47 => self.ppu.bgp,
            0xff48 => self.ppu.obp0,
            0xff49 => self.ppu.obp1,
            0xff4a => self.ppu.wy,
            0xff4b => self.ppu.wx,
            0xff50 => self.board.read_ff50(),
            _ => 0xff,
        }
    }

    fn write_io(&mut self, addr: u16, value: u8, at: u64, output: &mut impl FrameSink) {
        match addr {
            0xff00 => {
                if self.joypad.write_p1(value, self.profile()) {
                    self.board.if_reg |= 0x10;
                }
                self.board.joypad_settle_at = if self.joypad.settling_ticks > 0 {
                    at.saturating_add(GbTimebase::T_CYCLE)
                } else {
                    u64::MAX
                };
            }
            0xff01 => self.serial.write_sb(value),
            0xff02 => {
                if self.serial.write_sc(value, false) {
                    self.board.if_reg |= 0x08;
                }
            }
            0xff04 => self.timer.stage_div_reset(),
            0xff05 => self.timer.write_tima(value),
            0xff06 => self.timer.write_tma(value),
            0xff07 => self.timer.stage_tac_write(value),
            0xff0f => self.board.if_reg = value & 0x1f,
            0xff10..=0xff3f => {
                let context = self.apu_bus_context(addr);
                self.apu
                    .write_gb_reg(context.address_bus_low, value, context);
            }
            0xff40 => {
                if let Some(turned_on) = self.ppu.write_lcdc(value, at, output) {
                    if turned_on {
                        self.board.lcd_off_at = None;
                    } else {
                        self.board.lcd_off_at = Some(at);
                    }
                }
            }
            0xff41 => self.ppu.write_stat(value),
            0xff42 => self.ppu.write_scy(value),
            0xff43 => self.ppu.write_scx(value),
            0xff45 => self.ppu.write_lyc(value),
            0xff46 => self.dma.write_ff46(value),
            0xff47 => self.ppu.write_bgp(value),
            0xff48 => self.ppu.write_obp0(value),
            0xff49 => self.ppu.write_obp1(value),
            0xff4a => self.ppu.write_wy(value),
            0xff4b => self.ppu.write_wx(value),
            0xff50 => {
                if (value & 0x01) != 0 {
                    self.board.boot_overlay = false;
                }
            }
            _ => {}
        }
    }

    /// Side-effect-free memory peek for debugger/tests.
    pub(super) fn peek(&self, addr: u16, at: u64) -> u8 {
        match addr {
            0x0000..=0x7fff => {
                if self.board.boot_overlay {
                    if let Some(byte) = self.boot.read(self.profile(), addr) {
                        return byte;
                    }
                }
                self.cart.read_rom(addr)
            }
            0x8000..=0x9fff => {
                let eff = self.ppu.alias_cpu_vram_read(addr);
                self.vram.get(usize::from(eff & 0x1fff)).unwrap_or(0xff)
            }
            0xa000..=0xbfff => self.cart.read_ram(addr, self.board.sample_open_bus(at)),
            0xc000..=0xfdff => self.wram.get(usize::from(addr & 0x1fff)).unwrap_or(0xff),
            0xfe00..=0xfe9f => self.oam.get(usize::from(addr - 0xfe00)).unwrap_or(0xff),
            0xfea0..=0xfeff => 0x00,
            0xff00..=0xff7f => self.read_io(addr),
            0xff80..=0xfffe => self.hram.get(usize::from(addr - 0xff80)).unwrap_or(0xff),
            0xffff => self.board.ie_reg,
        }
    }
}
