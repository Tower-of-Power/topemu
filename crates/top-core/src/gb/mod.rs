// SPDX-License-Identifier: MPL-2.0
//! Game Boy / Game Boy Color family — board composition.
//!
//! Physical units and connectors. Module paths are relative to this family
//! unless a crate or another family is named.
//!
//! | Physical unit or connector | Implementation | Kernel contact |
//! | --- | --- | --- |
//! | DMG, Pocket, CGB and AGB compatibility board | `top-gb` board, boot, timer and PPU adapter; `Machine` in this module | Assembly only |
//! | SM83, LCD controller and APU | `top-sm83`, `top-gb-ppu`, `top-gb-apu` | None |
//! | Built-in controls and JOYP port | `top_gb::joypad` | None |
//! | Cartridge slot and ROM/RAM or mapper boards | `cart` slot; media resolution and independent mappers in `top_cart::gb` | Admission via `SubmitError` |
//! | Cartridge RTC, rumble, tilt/EEPROM, flash and camera | `top_cart::gb` modules `mbc3`, `mbc5`, `mbc7`, `mbc6`, `camera`, `huc` and `tama5` | None in the mapper units |
//! | Sonar cartridge and sampled input | `cart::sonar` | Admission via `SubmitError` |
//! | Barcode Boy reader | `barcode` | Admission via `SubmitError` |
//! | Link port and shifter | `top_gb::serial` | None |
//! | Two-seat cable and infrared path (CGB, HuC1, HuC3) | `top_gb::link` connector types and receiver; `pair` wiring | Wiring samples and drives the two machines |
//! | Game Boy Printer | `top_gb::printer` | None |
//! | DMG-07 four-player adapter and link cables | `top_gb::dmg07` hub; `dmg07` assembly | Quad assembly only |
//! | Super Game Boy / SGB2 GB board and ICD2 interface | `sgb`; host ASIC in `snes::chips::sgb` | Embedded runner and state wiring |

pub mod barcode;
pub mod cart;
pub mod debug;
pub mod debug_events;
pub mod dmg07;
mod fault_probe;
pub mod gbs;
pub mod pair;
pub mod sgb;
mod state;

#[cfg(test)]
mod tests;

pub use top_gb::{board, boot, joypad, ppu_shell, serial, timer};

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
    MachineIdentity, MemBlock, MemClass, MemId, Slot, StateError, Stateful, Synced, file::PowerOn,
};
use top_time::{DomainId, GbTimebase, Time};

use crate::{
    Composition, Exec, Execution, Inspect, Play, Resource, ResourceTable, Rewind, RuleMatch,
    RunOutcome, StopRequest, StopSite, SubmitError, System, TableKind,
    exec::{DebugHistory, Hit, Pass, RunMark, flatten, site_order, take_ties},
};

pub use barcode::{
    BARCODE_BIT_PERIOD_TICKS, BARCODE_DIGITS, BARCODE_EVENT_SLOTS, BARCODE_FRAME_BYTES,
    BARCODE_STATE_LEN, BarcodeBoy, BarcodeBoyState, BarcodePhase, BarcodeSwipeEvent,
    gs1_check_digit, valid_barcode_digits, valid_gs1_check_digit,
};
pub use board::{
    ArbitrationStrobe, Bus, BusOwner, CpuAccessDecision, GbBoardState, GbCutReason, GbDmaState,
    GbFrameBoundary, GbHostEvent, GbHostInputKind, GbProfile, GbVramDmaState, HOST_EVENT_SLOTS,
    OamCorruptionEvent, OamWriteEffect, PpuAccessDecision, RamRegion, VramDmaPhase, bus_of,
    cpu_access, cpu_held, oam_corruption, owner, power_on_byte, ppu_access, same_source_bus,
};
pub use boot::{
    BootClass, BootError, BootRole, BootRom, BootSource, COLOR_BOOT_LEN, HandoverState,
    MONO_BOOT_LEN, OFFICIAL_CATALOG, OfficialBootEntry, handover_state, resolve_official,
};
pub use cart::{
    CartError, CartFeatures, CartInspect, CartSonarInspect, DurableExtra, DurableImport,
    DurableSnapshot, GbCart, GbCartConfig, GbCartScalars, GbMapperKind, MapperKind, RtcSnapshot,
    SramImport, UnsupportedMapper,
    camera::{
        CameraRegs, FRAME_HEIGHT as GB_CAMERA_HEIGHT, FRAME_PIXELS as GB_CAMERA_PIXELS,
        FRAME_WIDTH as GB_CAMERA_WIDTH,
    },
    sonar::{SONAR_EVENT_SLOTS, SONAR_MAX_PROFILE_BYTES, SonarProfileEvent, SonarRegs},
};
pub use debug::{
    GbAccessKind, GbArmedStep, GbBankedAddress, GbBeam, GbCollectorFlags, GbDebugOutcome,
    GbDebugRun, GbHomebrewHooks, GbMemoryRegion, GbMutationError, GbObservedEvent, GbObserverMark,
    GbSharedObserver, GbStepGoal, GbStopHit, GbStopReason, GbStopSite, GbWatchRule,
    HOMEBREW_RULE_ID, MAX_OBSERVED_EVENTS, Sm83CycleKind, Sm83CycleRole, Sm83Dormant,
    Sm83Registers,
};
pub use debug_events::{
    GbActiveOamDma, GbActiveVramDma, GbDrainedFrameEvents, GbRawBlockReason, GbRawBlockedTarget,
    GbRawEvent, GbRawEventKind, GbRawLine, GbRawMode3Penalties, MAX_RAW_FRAME_EVENTS,
    MAX_RAW_PASS_LINES, gb_raw_stat_source,
};
pub use joypad::{GbJoypadState, gb_buttons};
pub use ppu_shell::{
    GB_PIXEL_BLANK, GbPpu, GbPpuShellState, OamCorruptionKind, PpuBus, PpuModel, cgb_rgb555_pixel,
    dmg_shade_pixel,
};
pub use serial::GbSerialState;
pub use state::{GbFileTools, GbMixer, GbParameters, GbScalars};
pub use timer::{DividerEdges, GbTimerState, ReloadPhase};
pub use top_gb_apu::ApuInspection;

/// Attribution of the canonical PCM emitted by the Game Boy frame sink.
pub const GB_AUDIO_SOURCE: SourceId = SourceId::GbApu;

const DMG_WRAM_LEN: usize = 8192;
const CGB_WRAM_LEN: usize = 32_768;
const HRAM_LEN: usize = 127;
const DMG_VRAM_LEN: usize = 8192;
const CGB_VRAM_LEN: usize = 16_384;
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
    /// Default deterministic cold-boot power-on seed (ADR-0025 §6).
    pub const DEFAULT_SEED: u64 = PowerOn::DEFAULT_SEED_VALUE;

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

    /// Default CGB-E (Game Boy Color) configuration using deterministic handover.
    #[must_use]
    pub const fn cgb_handover() -> Self {
        Self {
            profile: GbProfile::DEFAULT_CGB,
            seed: PowerOn::DEFAULT_SEED_VALUE,
            boot: BootSource::DeterministicHandover,
        }
    }

    /// CGB/AGB configuration for a specific physical revision using deterministic handover.
    #[must_use]
    pub const fn cgb_with_profile(profile: GbProfile) -> Self {
        Self {
            profile,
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
                offset: u64::from(self.offset),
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
    pub(super) barcode: BarcodeBoy,
    pub(super) dma: GbDmaState,
    pub(super) cart: GbCart,
    cheats: top_cheats::Patches,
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
        if profile.rom_bytes != rom.len() {
            return Err(GbPowerOnError::Cart(CartError::InvalidGeometry));
        }
        Self::gb_power_on_with_cart_config(config, profile.into(), rom, save_ram, instance)
    }

    /// Power on with an explicit [`GbCartConfig`] and immutable ROM bytes.
    ///
    /// # Errors
    /// Rejects unsupported profiles, invalid boot ROMs, invalid cartridge geometry,
    /// save-RAM mismatches, and invalid state layouts.
    pub fn gb_power_on_with_cart_config(
        config: GbConfig,
        cart_config: GbCartConfig,
        rom: Box<[u8]>,
        save_ram: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, GbPowerOnError> {
        let boot = Self::gb_boot(config.profile, config.boot)?;
        let cart = GbCart::with_config(cart_config, rom, save_ram, CART_RAM_ID)
            .map_err(GbPowerOnError::Cart)?;
        Self::gb_mount(config.profile, config.seed, boot, cart, instance)
    }

    fn gb_boot(profile: GbProfile, source: BootSource) -> Result<BootRom, GbPowerOnError> {
        if !profile.supported_standalone() {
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
        let machine = Machine::mount(profile, seed, boot, cart);
        let fingerprint = machine.fingerprint(state::POLICY, &[]);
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

    /// Read live APU state without accessing the CPU bus.
    #[must_use]
    pub fn gb_apu_inspect(&self) -> ApuInspection {
        self.machine.sys.apu.inspect()
    }

    /// The pixel processing unit at the current cut.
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

    /// Deliver a recorded tilt sample at the current guest cut.
    ///
    /// # Errors
    /// Refuses a past, foreign, future or provisional cut, or a cartridge
    /// without an accelerometer.
    pub fn gb_set_tilt(&mut self, at: Time, x: i16, y: i16) -> Result<(), SubmitError> {
        if !GbTimebase.is_live(at) {
            return Err(SubmitError::Invalid);
        }
        let cut = self.cut();
        if at.edge < cut.edge {
            return Err(SubmitError::Past);
        }
        if at != cut || self.machine.sys.cart.config().mapper.eeprom_bytes() == 0 {
            return Err(SubmitError::Invalid);
        }
        self.machine.canonical().map_err(|_| SubmitError::Invalid)?;
        self.machine.sys.cart.set_tilt(x, y);
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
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

    /// Supply the latest canonical `128 × 112` `L8` sensor frame for a Pocket
    /// Camera cartridge. Buffered as the host preview image and latched
    /// atomically at the next `CAPTURE` `0 -> 1` edge.
    pub fn gb_set_camera_frame(&mut self, frame: &[u8; cart::camera::FRAME_PIXELS]) {
        self.machine.sys.cart.set_camera_frame(frame);
    }

    /// Attach and power on the standalone Barcode Boy serial endpoint on seat 0.
    ///
    /// # Errors
    /// Rejects a provisional machine cut.
    pub fn gb_attach_barcode_boy(&mut self) -> Result<(), SubmitError> {
        self.machine.canonical().map_err(|_| SubmitError::Invalid)?;
        self.machine.sys.barcode.attach(0);
        self.machine.sys.serial.incoming_line = self.machine.sys.barcode.incoming_line();
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }

    /// Unplug the standalone Barcode Boy serial endpoint, cancelling any active
    /// send and releasing the serial input line back to idle high.
    ///
    /// # Errors
    /// Rejects a provisional machine cut.
    pub fn gb_detach_barcode_boy(&mut self) -> Result<(), SubmitError> {
        self.machine.canonical().map_err(|_| SubmitError::Invalid)?;
        self.machine.sys.barcode.detach();
        self.machine.sys.serial.incoming_line = true;
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }

    /// Inspect the standalone Barcode Boy serial peripheral endpoint.
    #[must_use]
    pub const fn gb_barcode_boy(&self) -> &BarcodeBoy {
        &self.machine.sys.barcode
    }

    /// Whether the standalone Barcode Boy serial peripheral is currently attached.
    #[must_use]
    pub const fn gb_barcode_boy_attached(&self) -> bool {
        self.machine.sys.barcode.is_attached()
    }

    /// Copy the deterministic `GBBC` v1 Barcode Boy peripheral state at the current cut.
    #[must_use]
    pub const fn gb_barcode_boy_state(&self) -> BarcodeBoyState {
        self.machine.sys.barcode.state()
    }

    /// Validate and atomically restore `GBBC` v1 Barcode Boy peripheral state at
    /// the current canonical cut.
    ///
    /// # Errors
    /// Rejects provisional cuts or invalid/past peripheral state without mutating state.
    pub fn gb_restore_barcode_boy(&mut self, state: &BarcodeBoyState) -> Result<(), StateError> {
        self.machine.canonical()?;
        BarcodeBoy::validate_cut(state, &(), self.cut())?;
        self.machine.sys.barcode.load_scalars(state);
        if state.attached {
            self.machine.sys.serial.incoming_line = state.driven_level;
        }
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// Encode the standalone `GBBC` v1 Barcode Boy state record (`BARCODE_STATE_LEN` bytes).
    ///
    /// # Errors
    /// Rejects provisional cuts or short output buffers.
    pub fn gb_encode_barcode_boy(&self, out: &mut [u8]) -> Result<usize, StateError> {
        self.machine.canonical()?;
        self.machine.sys.barcode.encode_bytes(out)
    }

    /// Decode, validate against the current cut, and atomically restore a `GBBC` v1
    /// Barcode Boy state record.
    ///
    /// # Errors
    /// Rejects provisional cuts and malformed or inconsistent state records.
    pub fn gb_decode_barcode_boy(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.machine.canonical()?;
        let state = BarcodeBoy::decode_bytes(bytes)?;
        self.gb_restore_barcode_boy(&state)
    }

    /// Enqueue a timestamped 13-digit ASCII Barcode Boy swipe event on `DomainId::Gb`.
    ///
    /// # Errors
    /// Atomically rejects foreign domains, terminal horizon timestamps, past timestamps,
    /// provisional cuts, detached/wrong-seat topologies, invalid payloads, and full queues.
    pub fn gb_submit_barcode_swipe(
        &mut self,
        at: Time,
        seat: u8,
        digits: &[u8],
    ) -> Result<(), SubmitError> {
        self.machine.canonical().map_err(|_| SubmitError::Invalid)?;
        self.machine
            .sys
            .barcode
            .submit_swipe(at, self.cut(), seat, digits)?;
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }

    /// Enqueue a timestamped `0..=256`-byte Pocket Sonar water-column profile on `DomainId::Gb`.
    ///
    /// # Errors
    /// Atomically rejects non-sonar cartridges, wrong seat, foreign/terminal/past timestamps,
    /// provisional cuts, lengths above 256 bytes, and full queues.
    pub fn gb_submit_sonar_profile(
        &mut self,
        at: Time,
        seat: u8,
        samples: &[u8],
    ) -> Result<(), SubmitError> {
        if seat != 0 {
            return Err(SubmitError::Invalid);
        }
        self.machine.canonical().map_err(|_| SubmitError::Invalid)?;
        self.machine
            .sys
            .cart
            .submit_sonar_profile(at, self.cut(), samples)?;
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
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

        let saved_barcode = self.machine.sys.barcode;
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
            self.machine.sys.barcode = saved_barcode;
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
                    .map(|()| {
                        self.machine.sys.barcode = saved_barcode;
                    })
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
        let saved_barcode = self.machine.sys.barcode;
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
        let result = top_state::load(&mut self.machine, equality);
        if result.is_ok() {
            self.machine.sys.barcode = saved_barcode;
        }
        result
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

    /// Resolved firmware identity used by the session integrity gate.
    #[must_use]
    pub const fn gb_firmware(&self) -> (BootRole, BootClass, [u8; 20]) {
        let boot = &self.machine.sys.boot;
        (boot.role, boot.class, boot.sha1)
    }

    /// The deterministic RAM seed bound into the machine configuration.
    #[must_use]
    pub const fn gb_seed(&self) -> u64 {
        self.machine.sys.parameters.seed
    }

    /// Install host-side Game Genie patches. The immutable cartridge and
    /// its identity are kept intact.
    pub fn gb_set_rom_cheats(&mut self, patches: top_cheats::Patches) {
        self.machine.sys.cheats = patches;
    }

    /// Apply a `GameShark` RAM write at a logical frame opening. The selector
    /// chooses a physical bank without changing the guest's bank registers.
    pub fn gb_cheat_write(&mut self, address: u32, value: u8) {
        let [lo, hi, selector, _] = address.to_le_bytes();
        let addr = u16::from_le_bytes([lo, hi]);
        let m = &mut self.machine.sys;
        match addr {
            0xa000..=0xbfff => m.write_cheated_sram(addr, selector & 15, value),
            0xc000..=0xcfff => {
                let _ = m.wram.set(usize::from(addr - 0xc000), value);
            }
            0xd000..=0xdfff => {
                let bank = if selector & 0xf0 == 0x90 {
                    usize::from((selector & 7).max(1))
                } else {
                    usize::from(m.board.effective_wram_bank())
                };
                let _ = m
                    .wram
                    .set(bank * 0x1000 + usize::from(addr - 0xd000), value);
            }
            0xff80..=0xfffe => {
                let _ = m.hram.set(usize::from(addr - 0xff80), value);
            }
            _ => {}
        }
    }

    /// Synthetic SGB-profile reference on the standalone clock and A/V path.
    /// The provided boot stub must be project-authored test code.
    ///
    /// # Errors
    /// Rejects an invalid test stub or cartridge.
    pub fn gb_sgb_test_reference(
        clock: sgb::SgbClock,
        seed: u64,
        stub: Box<[u8]>,
        rom: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, GbPowerOnError> {
        let profile = clock.profile();
        let boot =
            BootRom::resolve(profile, BootSource::TestStub(stub)).map_err(GbPowerOnError::Boot)?;
        let cart = GbCart::new(rom, None, CART_RAM_ID).map_err(GbPowerOnError::Cart)?;
        Self::gb_mount(profile, seed, boot, cart, instance)
    }
}

fn build_ram_blocks(seed: u64, profile: GbProfile) -> (MemBlock, MemBlock, MemBlock, MemBlock) {
    build_ram_blocks_with_ids(
        seed,
        profile,
        [
            MemId {
                path: state::BOARD_PATH,
                key: 1,
            },
            MemId {
                path: state::BOARD_PATH,
                key: 2,
            },
            MemId {
                path: state::PPU_PATH,
                key: 1,
            },
            MemId {
                path: state::PPU_PATH,
                key: 2,
            },
        ],
    )
}

fn build_ram_blocks_with_ids(
    seed: u64,
    profile: GbProfile,
    ids: [MemId; 4],
) -> (MemBlock, MemBlock, MemBlock, MemBlock) {
    let wram_len = if profile.is_color() {
        CGB_WRAM_LEN
    } else {
        DMG_WRAM_LEN
    };
    let vram_len = if profile.is_color() {
        CGB_VRAM_LEN
    } else {
        DMG_VRAM_LEN
    };
    let mut wram = MemBlock::new(ids[0], MemClass::Volatile, wram_len);
    let mut hram = MemBlock::new(ids[1], MemClass::Volatile, HRAM_LEN);
    let mut vram = MemBlock::new(ids[2], MemClass::Volatile, vram_len);
    let mut oam = MemBlock::new(ids[3], MemClass::Volatile, OAM_LEN);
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
    rom: &[u8],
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
            Sm83::new(profile.sm83_model(), Registers::ZERO),
            GbBoardState::cold(seed, profile),
            GbPpu::cold(ppu_model, obp, obp),
            GbTimerState::cold(),
            GbJoypadState::cold(),
            GbSerialState::cold(),
            GbDmaState::cold(profile),
        )
    } else if profile.is_color() {
        init_cgb_handover(profile, seed, cart_cfg, rom)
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

/// Deterministic CGB/AGB post-boot handover state per R-SYS §5 and `firmware/gb-boot/README.md`.
fn init_cgb_handover(
    profile: GbProfile,
    seed: u64,
    cart_cfg: GbCartConfig,
    rom: &[u8],
) -> (
    Sm83,
    GbBoardState,
    GbPpu,
    GbTimerState,
    GbJoypadState,
    GbSerialState,
    GbDmaState,
) {
    let ppu_model = ppu_shell::profile_to_ppu_model(profile);
    let native = (cart_cfg.cgb_flag & 0x80) != 0;
    let apu_regs = [
        0x80, 0xbf, 0xf3, 0xff, 0xbf, 0xff, 0x3f, 0x00, 0xff, 0xbf, 0x7f, 0xff, 0x9f, 0xff, 0xbf,
        0xff, 0xff, 0x00, 0x00, 0xbf, 0x77, 0xf3, 0xf1,
    ];
    let mut board = GbBoardState::handover(seed, profile, 0x01, 0x00, apu_regs);
    if !matches!(profile, GbProfile::Cgb0) {
        // Mainline CGB and AGB boot write alternating $00/$FF to wave RAM (R-SYS §5).
        for (i, slot) in board.wave_ram.iter_mut().enumerate() {
            *slot = if (i & 1) == 0 { 0x00 } else { 0xff };
        }
    }

    let mut ppu = GbPpu::handover(ppu_model, 0x91, 0x00, 144, 0, 0x00, 0xfc, [0x00, 0x00]);
    let mut serial = GbSerialState::handover(false);
    let (registers, div_counter) = if native {
        cgb_native_handover(profile, cart_cfg.cgb_flag, &mut ppu, &mut serial)
    } else {
        cgb_compat_handover(profile, rom, &mut ppu)
    };

    (
        Sm83::new(profile.sm83_model(), registers),
        board,
        ppu,
        GbTimerState::handover(div_counter),
        GbJoypadState::handover_cgb(),
        serial,
        GbDmaState::cold(profile),
    )
}

fn cgb_native_handover(
    profile: GbProfile,
    cgb_flag: u8,
    ppu: &mut GbPpu,
    serial: &mut GbSerialState,
) -> (Registers, u16) {
    ppu.write_key0(cgb_flag);
    ppu.cgb.fill_bg_white();
    ppu.lock_boot();
    serial.sc = 0x03;
    let regs = Registers {
        a: 0x11,
        f: if matches!(profile, GbProfile::Agb) {
            0x00
        } else {
            0x80
        },
        b: u8::from(matches!(profile, GbProfile::Agb)),
        c: 0x00,
        d: 0xff,
        e: 0x56,
        h: 0x00,
        l: 0x0d,
        sp: 0xfffe,
        pc: 0x0100,
    };
    let div = match profile {
        GbProfile::Cgb0 => 0x20ac,
        GbProfile::Agb => 0x1ea4,
        _ => 0x1ea0,
    };
    (regs, div)
}

fn cgb_compat_handover(profile: GbProfile, rom: &[u8], ppu: &mut GbPpu) -> (Registers, u16) {
    // DMG-compatibility mode on CGB/AGB (R-SYS §5 & firmware/gb-boot/README.md).
    let old_lic = rom.get(0x014b).copied().unwrap_or(0);
    let new_lic_01 = rom.get(0x0144..=0x0145) == Some(b"01");
    let title_sum = if old_lic == 0x01 || (old_lic == 0x33 && new_lic_01) {
        rom.get(0x0134..=0x0143).map_or(0u8, |title| {
            title.iter().copied().fold(0u8, u8::wrapping_add)
        })
    } else {
        0u8
    };
    let hl: u16 = if title_sum == 0x43 || title_sum == 0x58 {
        0x991a
    } else {
        0x007c
    };
    let [h, l] = hl.to_be_bytes();
    let (b, f) = if matches!(profile, GbProfile::Agb) {
        let b_val = title_sum.wrapping_add(1);
        let fz = if b_val == 0 { 0x80 } else { 0x00 };
        let fh = if (title_sum & 0x0f) == 0x0f {
            0x20
        } else {
            0x00
        };
        (b_val, fz | fh)
    } else {
        (title_sum, 0x80)
    };
    ppu.write_key0(0x04);
    ppu.write_opri(0x01);
    // Default DMG-compatibility palette configuration 1C/3 (firmware/gb-boot/README.md).
    ppu.cgb.set_bg_palette(0, [0x7fff, 0x1bef, 0x6180, 0x0000]);
    ppu.cgb.set_obj_palette(0, [0x7fff, 0x421f, 0x1cf2, 0x0000]);
    ppu.cgb.set_obj_palette(1, [0x7fff, 0x421f, 0x1cf2, 0x0000]);
    ppu.write_bcps(0x88);
    ppu.write_ocps(0x90);
    ppu.lock_boot();
    let regs = Registers {
        a: 0x11,
        f,
        b,
        c: 0x00,
        d: 0x00,
        e: 0x08,
        h,
        l,
        sp: 0xfffe,
        pc: 0x0100,
    };
    let div = match profile {
        GbProfile::Cgb0 => 0x2884,
        GbProfile::Agb => 0x267c,
        _ => 0x2678,
    };
    (regs, div)
}

struct DirectPpuBus<'a> {
    vram: &'a [u8],
    oam: &'a [u8],
}

impl PpuBus for DirectPpuBus<'_> {
    #[inline]
    fn read_vram(&self, bank: u8, addr: u16) -> u8 {
        let bank_base = if (bank & 1) != 0 && self.vram.len() >= CGB_VRAM_LEN {
            0x2000
        } else {
            0
        };
        self.vram
            .get(bank_base + usize::from(addr & 0x1fff))
            .copied()
            .unwrap_or(0xff)
    }

    #[inline]
    fn read_oam(&self, index: u8) -> u8 {
        self.oam.get(usize::from(index)).copied().unwrap_or(0xff)
    }
}

struct BoardPpuBus<'a> {
    strobe: ArbitrationStrobe,
    vram: &'a [u8],
    oam: &'a [u8],
}

impl PpuBus for BoardPpuBus<'_> {
    fn read_vram(&self, bank: u8, addr: u16) -> u8 {
        let bank_base = if (bank & 1) != 0 && self.vram.len() >= CGB_VRAM_LEN {
            0x2000
        } else {
            0
        };
        match ppu_access(&self.strobe, Bus::Vram, addr) {
            PpuAccessDecision::Grant => self
                .vram
                .get(bank_base + usize::from(addr & 0x1fff))
                .copied()
                .unwrap_or(0xff),
            PpuAccessDecision::Constant(byte) => byte,
            PpuAccessDecision::ReadAt(eff) => self
                .vram
                .get(bank_base + usize::from(eff & 0x1fff))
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

// The shared board scheduler uses this seam for devices wired to an external
// display, matrix and mixer. Standalone keeps its canonical FrameSink path.
pub(super) trait GbOutput: FrameSink {
    const EMBEDDED: bool = false;

    fn joyp(&mut self, _at: u64, _old: u8, _select: u8) -> Option<(u8, u8)> {
        None
    }

    fn raster_start(&mut self, _at: u64, _line: u8) {}
    fn lcd_enable(&mut self, _at: u64, _enabled: bool) {}
    fn stems(&mut self, _at: u64, _stems: top_gb_apu::PsgStems) {}
}

struct StandaloneOutput<'a, S>(&'a mut S);

impl<S: FrameSink> FrameSink for StandaloneOutput<'_, S> {
    fn wants_palette(&self) -> bool {
        self.0.wants_palette()
    }

    fn palette_span(&mut self, codes: &[top_bus::av::PixelCode]) {
        self.0.palette_span(codes);
    }

    fn span(&mut self, span: top_bus::av::Span, codes: &[top_bus::av::PixelCode]) {
        self.0.span(span, codes);
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.0.pcm(batch);
    }

    fn wants_gb_apu_samples(&self) -> bool {
        self.0.wants_gb_apu_samples()
    }

    fn gb_apu_sample(&mut self, sample: top_bus::av::GbApuSample) {
        self.0.gb_apu_sample(sample);
    }
}

impl<S: FrameSink> GbOutput for StandaloneOutput<'_, S> {}

struct PixelBatcher<'a, O: GbOutput> {
    inner: &'a mut O,
    buf: [top_bus::av::PixelCode; 160],
    len: usize,
    raster: u16,
    start: u64,
    next_at: u64,
}

impl<'a, O: GbOutput> PixelBatcher<'a, O> {
    #[inline]
    const fn new(inner: &'a mut O) -> Self {
        Self {
            inner,
            buf: [top_bus::av::PixelCode(0); 160],
            len: 0,
            raster: 0,
            start: 0,
            next_at: 0,
        }
    }

    #[inline]
    fn flush(&mut self) {
        if self.len != 0 {
            let len = self.len;
            self.len = 0;
            self.inner.span(
                top_bus::av::Span {
                    raster: self.raster,
                    start: self.start,
                    period: 4,
                },
                &self.buf[..len],
            );
        }
    }
}

impl<O: GbOutput> FrameSink for PixelBatcher<'_, O> {
    #[inline]
    fn wants_palette(&self) -> bool {
        self.inner.wants_palette()
    }

    #[inline]
    fn palette_span(&mut self, codes: &[top_bus::av::PixelCode]) {
        self.inner.palette_span(codes);
    }

    #[inline]
    fn span(&mut self, s: top_bus::av::Span, c: &[top_bus::av::PixelCode]) {
        if O::EMBEDDED || s.period != 4 || c.len() != 1 {
            self.flush();
            self.inner.span(s, c);
            return;
        }
        if self.len != 0 && (s.raster != self.raster || s.start != self.next_at || self.len == 160)
        {
            self.flush();
        }
        if self.len == 0 {
            self.raster = s.raster;
            self.start = s.start;
        }
        self.buf[self.len] = c[0];
        self.len += 1;
        self.next_at = s.start.saturating_add(4);
    }

    #[inline]
    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.inner.pcm(batch);
    }

    #[inline]
    fn wants_gb_apu_samples(&self) -> bool {
        self.inner.wants_gb_apu_samples()
    }

    #[inline]
    fn gb_apu_sample(&mut self, sample: top_bus::av::GbApuSample) {
        self.inner.gb_apu_sample(sample);
    }
}

impl<O: GbOutput> GbOutput for PixelBatcher<'_, O> {
    const EMBEDDED: bool = O::EMBEDDED;

    #[inline]
    fn joyp(&mut self, at: u64, old: u8, select: u8) -> Option<(u8, u8)> {
        self.inner.joyp(at, old, select)
    }

    #[inline]
    fn raster_start(&mut self, at: u64, line: u8) {
        if !O::EMBEDDED {
            self.flush();
        }
        self.inner.raster_start(at, line);
    }

    #[inline]
    fn lcd_enable(&mut self, at: u64, enabled: bool) {
        if !O::EMBEDDED {
            self.flush();
        }
        self.inner.lcd_enable(at, enabled);
    }

    #[inline]
    fn stems(&mut self, at: u64, stems: top_gb_apu::PsgStems) {
        self.inner.stems(at, stems);
    }
}

impl Machine {
    fn mount(profile: GbProfile, seed: u64, boot: BootRom, cart: GbCart) -> Self {
        let (wram, hram, vram, oam) = build_ram_blocks(seed, profile);
        Self::mount_blocks(profile, seed, boot, cart, wram, hram, vram, oam)
    }

    pub(super) fn mount_with_mem_ids(
        profile: GbProfile,
        seed: u64,
        boot: BootRom,
        cart: GbCart,
        ids: [MemId; 4],
    ) -> Self {
        let (wram, hram, vram, oam) = build_ram_blocks_with_ids(seed, profile, ids);
        Self::mount_blocks(profile, seed, boot, cart, wram, hram, vram, oam)
    }

    #[allow(clippy::too_many_arguments)]
    fn mount_blocks(
        profile: GbProfile,
        seed: u64,
        boot: BootRom,
        cart: GbCart,
        wram: MemBlock,
        hram: MemBlock,
        vram: MemBlock,
        oam: MemBlock,
    ) -> Self {
        let medium = top_state::file::Medium {
            hash: Sha256::digest(cart.rom()).into(),
            len: u64::try_from(cart.rom().len()).unwrap_or(u64::MAX),
        };

        let (cpu, board, ppu, timer, joypad, serial, dma) =
            init_subsystems(profile, seed, &boot, cart.config(), cart.rom());

        let apu = init_apu(profile, &board, &timer);
        let parameters = GbParameters {
            profile,
            seed,
            boot_role: boot.role,
            boot_class: boot.class,
            boot_sha1: boot.sha1,
            cart: cart.config(),
        };

        Self {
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
            barcode: BarcodeBoy::detached(),
            dma,
            cart,
            cheats: top_cheats::Patches::new(),
            wram,
            hram,
            vram,
            oam,
        }
    }

    fn fingerprint(&self, policy: &[u8], extra: &[u8]) -> [u8; 16] {
        let mut digest = Sha256::new();
        digest.update(policy);
        digest.update(self.parameters.config_bytes());
        digest.update(self.parameters.seed.to_le_bytes());
        digest.update(self.medium.len.to_le_bytes());
        digest.update(self.medium.hash);
        digest.update(extra);
        let mut fingerprint = [0u8; 16];
        fingerprint.copy_from_slice(&digest.finalize()[..16]);
        fingerprint
    }

    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    const fn joyp_wake(&self) -> bool {
        // Embedded selectors drive ICD2's sense lines, including its player ID.
        // On the unconnected reference path the latch is the normal P1 mask.
        if matches!(self.profile(), GbProfile::Sgb | GbProfile::Sgb2) {
            self.joypad.last_sensed != 0x0f
        } else {
            self.joypad.stop_wake()
        }
    }

    fn drive_joyp(&mut self, pressed: u8, sense: u8) {
        if self.joypad.last_sensed & !sense != 0 {
            self.board.if_reg |= 0x10;
        }
        self.joypad.pressed = pressed;
        self.joypad.last_sensed = sense;
    }

    const fn profile(&self) -> GbProfile {
        self.parameters.profile
    }

    const fn is_native_cgb(&self) -> bool {
        self.profile().is_color() && self.ppu.cgb.cgb_native
    }

    #[inline]
    fn wram_offset(&self, addr: u16) -> usize {
        let off = usize::from(addr & 0x0fff);
        if (addr & 0x1000) == 0 {
            off
        } else if self.profile().is_color() {
            usize::from(self.board.effective_wram_bank()) * 0x1000 + off
        } else {
            0x1000 + off
        }
    }

    #[inline]
    fn vram_offset(&self, bank: u8, addr: u16) -> usize {
        let bank_idx = if self.profile().is_color() {
            usize::from(bank & 1)
        } else {
            0
        };
        bank_idx * 0x2000 + usize::from(addr & 0x1fff)
    }

    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    const fn cpu_inputs(&self) -> Inputs {
        Inputs {
            ie: self.board.ie_reg,
            interrupt_flags: self.board.if_reg,
            joypad_wake: self.joyp_wake(),
            speed_armed: self.board.key1_arm,
        }
    }

    pub(super) const fn arbitration_strobe_at(&self, at: u64) -> ArbitrationStrobe {
        let mode = self.ppu.physical_mode_at(at);
        ArbitrationStrobe {
            profile: self.profile(),
            double_speed: self.board.double_speed,
            ppu_mode: mode,
            ppu_vram_read_open: self.ppu.vram_read_open_at(at),
            ppu_vram_write_open: self.ppu.vram_write_open_at(at),
            ppu_oam_read_open: self.ppu.oam_read_open_at(at),
            ppu_oam_write_open: self.ppu.oam_write_open_at(at),
            ppu_oam_row: self.ppu.oam_scan_row_at(at),
            oam_dma_transferring: self.dma.transferring,
            oam_dma_warmup_oam_write_blocked: self.dma.warmup_oam_write_blocked(),
            oam_dma_source_bus_addr: self.dma.last_driven_source,
            oam_dma_next_source: self.dma.next_source,
            vram_dma_holding_cpu: self.dma.vram.holding_cpu(),
            vram_dma_source_addr: self.dma.vram.src,
            ppu_fetching_vram: self.ppu.lcd_enabled() && mode == 3,
            ppu_fetching_oam: self.ppu.lcd_enabled() && matches!(mode, 2 | 3),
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
            vram_dma_holding_cpu: self.dma.vram.holding_cpu(),
            vram_dma_source_addr: self.dma.vram.src,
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
        if let Some(barcode_at) = self.barcode.next_deadline() {
            next = next.min(barcode_at);
        }
        if let Some(sonar_at) = self.cart.next_sonar_event_at() {
            next = next.min(sonar_at);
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
        if self.dma.vram.holding_cpu() {
            next = next.min(self.dma.vram.next_tick_at);
        }
        if let Some((timing, effect_taken)) = self.cpu.granted() {
            if !effect_taken {
                if let Some(eff) = timing.effect {
                    next = next.min(eff);
                } else if !self.timer.stopped {
                    let internal_at = timing.start.saturating_add(self.board.cpu_t_ticks() * 3);
                    if internal_at >= self.board.next_div_tick_at {
                        next = next.min(internal_at);
                    }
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
        self.advance_with(exec, from, bounded, false, &mut StandaloneOutput(output));
    }

    fn advance_with<X: Exec, O: GbOutput>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
        bounded: bool,
        joyp_pending: bool,
        output: &mut O,
    ) {
        self.advance_observed::<X, O, false>(exec, from, bounded, joyp_pending, output, None);
    }

    #[allow(clippy::too_many_lines, reason = "single-loop GB board scheduler")]
    pub(super) fn advance_observed<X: Exec, O: GbOutput, const DEBUG: bool>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
        bounded: bool,
        joyp_pending: bool,
        output: &mut O,
        mut observer: Option<&mut GbSharedObserver>,
    ) {
        // An external pin change is due on the first GB edge of this interval.
        let mut batcher = PixelBatcher::new(output);
        let mut input_at = if joyp_pending { from } else { u64::MAX };
        let mut at_previous = from;
        let mut rtc_at = from.saturating_sub(1);
        loop {
            if !DEBUG
                && !X::OBSERVED
                && !O::EMBEDDED
                && input_at == u64::MAX
                && !self.board.double_speed
                && self.ppu.lcd_enabled()
                && !self.timer.stopped
                && self.cpu.dormant().is_none()
                && self.board.speed_switch_until == 0
                && !self.dma.vram.holding_cpu()
                && !matches!(self.dma.vram.phase, VramDmaPhase::PendingStart)
                && !self.dma.vram.hdma_armed
                && self.board.joypad_settle_at == u64::MAX
                && !self.barcode.is_attached()
                && self.cart.next_sonar_event_at().is_none()
                && !self.cart.needs_live_tick()
                && self.cpu.ir() != 0x10
                && !(self.ppu.line == 0 && self.ppu.first_line_after_enable())
                && !(self.ppu.line == 144 && self.ppu.dot <= 5)
            {
                self.run_fast_m_cycles(exec, &mut batcher, &mut at_previous, &mut rtc_at);
            }

            let at = self.next_event_tick().min(input_at);
            input_at = u64::MAX;
            let limit = if DEBUG {
                observer
                    .as_deref()
                    .map_or(exec.stop_at, |obs| exec.stop_at.min(obs.stop_at()))
            } else {
                exec.stop_at
            };
            let elapsed_at = at.min(limit);
            self.cart
                .tick_rumble(elapsed_at.saturating_sub(at_previous));
            at_previous = elapsed_at;
            if at >= limit {
                // Recognize an exact-target boundary at `limit` without executing `limit`.
                let _ = self.check_frame_boundary(limit);
                exec.stop_at = limit;
                break;
            }
            // Step 0a: Frame cut check strictly before any effects at `at` (ADR-0025 §4).
            if self.check_frame_boundary(at) && bounded {
                exec.stop_at = at;
                break;
            }
            if DEBUG && let Some(obs) = observer.as_deref_mut() {
                obs.mark_executed(at);
            }
            exec.verify_cut(at);
            self.cart.tick_rtc(at.saturating_sub(rtc_at));
            rtc_at = at;
            if O::EMBEDDED {
                self.advance_audio(at, true, &mut batcher);
            }

            // Step 0b: Apply queued host inputs stamped at `at` in acceptance order.
            if self.board.events[0].at == Some(at) {
                let has_reset = self
                    .board
                    .events
                    .iter()
                    .take_while(|event| event.at == Some(at))
                    .any(|event| event.kind == GbHostInputKind::Reset);
                if has_reset {
                    if !O::EMBEDDED {
                        self.advance_audio(at, true, &mut batcher);
                    }
                    if DEBUG
                        && let Some(faults) = observer
                            .as_deref_mut()
                            .and_then(GbSharedObserver::fault_probe)
                    {
                        faults.reset();
                    }
                }
            }
            self.apply_inputs(exec, at);
            self.cart.apply_sonar_events(at);
            self.step_barcode_wire(at);

            // Step 0c: Wake a stopped CPU if host input pulled a selected joypad line low.
            if !O::EMBEDDED
                && matches!(self.cpu.dormant(), Some(Dormant::Stopped))
                && self.joyp_wake()
            {
                self.advance_audio(at, true, &mut batcher);
            }
            self.check_stop_wake(at);

            // Step 1 (M-cycle boundary at `at`): complete M-cycle ending at `at`
            // (sampling IRQ lines raised during `[start, end)`) and grant the next M-cycle.
            if !O::EMBEDDED && self.cpu.ir() == 0x10 {
                self.advance_audio(at, true, &mut batcher);
            }
            self.step_cpu_boundary_and_grant::<X, DEBUG>(exec, at, observer.as_deref_mut());

            // Step 2: Physical gates, PPU dot, joypad settling, and PPU IRQ publication.
            self.step_devices_phase1::<_, DEBUG>(at, &mut batcher, observer.as_deref_mut());
            self.flush_ppu_irqs::<DEBUG>(at, observer.as_deref_mut());

            // Step 3: Granted CPU strobe if due at `at` (T3), followed by immediate PPU IRQ flush.
            let reload_before = self.timer.reload_phase;
            self.step_cpu_strobe::<X, _, DEBUG>(exec, at, &mut batcher, observer.as_deref_mut());
            self.flush_ppu_irqs::<DEBUG>(at, observer.as_deref_mut());

            // Step 4: Divider / TIMA, DIV-APU seam, and Serial divider shift for T-cycle `at`.
            if !self.timer.stopped && self.board.next_div_tick_at == at {
                let skip_reload = matches!(reload_before, ReloadPhase::Idle)
                    && matches!(self.timer.reload_phase, ReloadPhase::Pending);
                let tap_before = self.apu_div_level();
                let edges = self
                    .timer
                    .tick_t_cycle_after_strobe(self.board.double_speed, skip_reload);
                if !O::EMBEDDED && (edges.div_apu_fall || (!tap_before && self.apu_div_level())) {
                    self.advance_audio(at, true, &mut batcher);
                }
                self.apply_divider_edges(edges, tap_before);
                self.board.next_div_tick_at = at.saturating_add(self.board.cpu_t_ticks());
            }

            // Step 5: Mid-cycle HALT sample on DMG/MGB after device and strobe steps at `at`.
            self.step_halt_sample(at);
            if O::EMBEDDED {
                batcher.stems(at, self.apu.current_stems([0; 2]));
            }
        }
        self.cart
            .tick_rtc(exec.stop_at.saturating_sub(1).saturating_sub(rtc_at));
        self.advance_audio(exec.stop_at, false, &mut batcher);
        batcher.flush();
    }

    #[cold]
    #[inline(never)]
    fn flush_ppu_pending_cold<O: GbOutput>(
        &mut self,
        dots: u32,
        batcher: &mut PixelBatcher<'_, O>,
    ) {
        let bus = DirectPpuBus {
            vram: self.vram.bytes(),
            oam: self.oam.bytes(),
        };
        let (vb, st) = self.ppu.step_many_dots(dots, &bus, batcher);
        if vb {
            self.board.if_reg |= 0x01;
        }
        if st {
            self.board.if_reg |= 0x02;
        }
    }

    #[cold]
    #[inline(never)]
    fn step_dma_ppu_dots_cold<O: GbOutput>(&mut self, at: u64, batcher: &mut PixelBatcher<'_, O>) {
        let mut vb = false;
        let mut st = false;
        for i in 0u64..4 {
            let dot_at = at + i * 4;
            let bus = BoardPpuBus {
                strobe: self.arbitration_strobe_at(dot_at),
                vram: self.vram.bytes(),
                oam: self.oam.bytes(),
            };
            self.ppu.step_dot(dot_at, &bus, batcher);
            if self.ppu.has_pending_irq() {
                let (v, s) = self.ppu.flush_irqs();
                vb |= v;
                st |= s;
            }
        }
        if vb {
            self.board.if_reg |= 0x01;
        }
        if st {
            self.board.if_reg |= 0x02;
        }
    }

    #[cold]
    #[inline(never)]
    fn tick_timer_t02_cold<O: GbOutput>(&mut self, at: u64, batcher: &mut PixelBatcher<'_, O>) {
        for i in 0u64..3 {
            let tick_at = at + i * 4;
            let tap_before = self.apu_div_level();
            let edges = self.timer.tick_t_cycle_after_strobe(false, false);
            if edges.div_apu_fall || (!tap_before && self.apu_div_level()) {
                self.advance_audio(tick_at, true, batcher);
            }
            self.apply_divider_edges(edges, tap_before);
        }
    }

    #[cold]
    #[inline(never)]
    fn tick_timer_t3_cold<O: GbOutput>(
        &mut self,
        at3: u64,
        reload_before: ReloadPhase,
        batcher: &mut PixelBatcher<'_, O>,
    ) {
        let skip_reload = matches!(reload_before, ReloadPhase::Idle)
            && matches!(self.timer.reload_phase, ReloadPhase::Pending);
        let tap_before = self.apu_div_level();
        let edges = self.timer.tick_t_cycle_after_strobe(false, skip_reload);
        if edges.div_apu_fall || (!tap_before && self.apu_div_level()) {
            self.advance_audio(at3, true, batcher);
        }
        self.apply_divider_edges(edges, tap_before);
    }

    #[cold]
    #[inline(never)]
    fn div_apu_edge_cold<O: GbOutput>(
        &mut self,
        at3: u64,
        new_div: u16,
        batcher: &mut PixelBatcher<'_, O>,
    ) {
        self.advance_audio(at3, true, batcher);
        if (new_div & 0x1000) == 0 {
            self.board.div_apu_edges = self.board.div_apu_edges.wrapping_add(1);
            self.apu.div_apu_falling_edge();
        } else {
            self.apu.div_apu_rising_edge();
        }
    }

    #[cold]
    #[inline(never)]
    fn apply_cpu_completion_cold(&mut self, completion: Completion, at: u64) {
        self.apply_cpu_completion(completion, at);
    }

    #[cold]
    #[inline(never)]
    fn apply_internal_oam_cold(&mut self, proposal: Proposal, at3: u64) {
        let strobe = self.arbitration_strobe_at(at3);
        self.apply_proposal_oam_corruption::<false>(&strobe, proposal, at3, None);
    }

    #[cold]
    #[inline(never)]
    fn execute_bus_access_cold<O: GbOutput>(
        &mut self,
        proposal: Proposal,
        at3: u64,
        batcher: &mut PixelBatcher<'_, O>,
    ) -> u8 {
        self.execute_bus_access::<_, false>(proposal, at3, batcher, None)
            .0
    }

    #[allow(clippy::too_many_lines, reason = "measured hot-path SM83 M-cycle loop")]
    #[inline(never)]
    fn run_fast_m_cycles<X: Exec, O: GbOutput>(
        &mut self,
        exec: &mut Execution<'_, X>,
        batcher: &mut PixelBatcher<'_, O>,
        at_previous: &mut u64,
        rtc_at: &mut u64,
    ) {
        let start_at = self.board.cpu_next_at;
        if self.ppu.next_dot_at != start_at
            || self.board.next_div_tick_at != start_at
            || self.cpu.granted().is_some_and(|(t, _)| t.end != start_at)
            || self.board.events[0].at.is_some_and(|ev| ev <= start_at)
        {
            return;
        }
        let mut loop_limit = exec.stop_at.min(self.board.frame_deadline);
        if let Some(ev_at) = self.board.events[0].at {
            loop_limit = loop_limit.min(ev_at);
        }
        let mut dots_to_vblank: u32 = if self.ppu.line < 144 {
            (143 - u32::from(self.ppu.line)) * 456 + (456 - u32::from(self.ppu.dot))
        } else {
            (153 - u32::from(self.ppu.line)) * 456 + (456 - u32::from(self.ppu.dot)) + 144 * 456
        };
        if dots_to_vblank < 4 || start_at.saturating_add(16) > loop_limit {
            return;
        }

        let is_camera = self.cart.is_camera();
        let simple_bus = self.cheats.rom_is_empty() && !self.cart.needs_bus_observe();
        let is_dmg_family = self.profile().is_dmg_family();
        let is_native_cgb = self.is_native_cgb();

        if self.cpu.granted().is_some() {
            let completion = self.cpu.complete_fast(self.cpu_inputs());
            if !matches!(completion, Completion::None) {
                self.apply_cpu_completion_cold(completion, start_at);
            }
            let is_dormant = self.cpu.dormant().is_some();
            if matches!(self.cpu.dormant(), Some(Dormant::Halted)) {
                self.dma.vram.halt_entered_in_mode0 = self.ppu.in_hdma_hblank();
            }
            if self.dma.transferring || self.dma.pending_delay > 0 {
                self.end_oam_dma_cycle::<false>(start_at, is_dormant, None);
            }
            if is_camera && !is_dormant {
                self.cart.clock_phi(1);
            }
            if is_dormant
                || self.board.speed_switch_until != 0
                || self.board.double_speed
                || self.timer.stopped
                || self.cpu.ir() == 0x10
            {
                return;
            }
        }

        let mut ppu_pending_dots: u32 = 0;
        loop {
            let at = self.board.cpu_next_at;
            let end = at + 16;
            if dots_to_vblank < 4 || end > loop_limit {
                break;
            }
            let Some(cycle) = self.cpu.begin_fast() else {
                break;
            };
            let proposal = cycle.proposal;
            self.board.cpu_next_at = end;
            if self.dma.transferring {
                debug_assert_eq!(ppu_pending_dots, 0);
                let _ = self.step_dma_slot_copy(at);
            }
            exec.count(|c| c.masters[0].cycles += 1);

            let dma_busy = self.dma.transferring || self.dma.pending_delay > 0;
            let ppu_sensitive = dma_busy
                || proposal.role == top_sm83::Role::Dispatch
                || matches!(
                    proposal.addr,
                    0x8000..=0x9fff
                        | 0xfe00..=0xfeff
                        | 0xff0f
                        | 0xff40..=0xff4c
                        | 0xff4f..=0xff50
                        | 0xff55
                        | 0xff68..=0xff6c
                        | 0xffff
                );
            let can_defer = !ppu_sensitive
                && (self.ppu.stat_enable == 0 || (self.board.ie_reg & 0x02) == 0)
                && self.ppu.glitches.is_clear();
            dots_to_vblank -= 4;
            if can_defer {
                ppu_pending_dots += 4;
            } else if self.dma.transferring {
                self.step_dma_ppu_dots_cold(at, batcher);
            } else {
                self.flush_ppu_pending_cold(ppu_pending_dots + 4, batcher);
                ppu_pending_dots = 0;
            }

            let at3 = at + 12;
            if matches!(self.timer.reload_phase, ReloadPhase::Idle)
                && self.timer.div_hold_ticks == 0
                && !self.timer.pending_div_reset
                && self.timer.pending_tac_write.is_none()
                && self.timer.div_counter.trailing_zeros() >= 2
            {
                self.timer.div_counter = self.timer.div_counter.wrapping_add(3);
            } else {
                self.tick_timer_t02_cold(at, batcher);
            }
            self.board.next_div_tick_at = at3;

            let reload_before = self.timer.reload_phase;
            let mut wrote_io = false;
            let effect = if proposal.kind == Kind::Internal {
                if !can_defer
                    && is_dmg_family
                    && (matches!(proposal.addr, 0xfe00..=0xfeff)
                        || proposal.role == top_sm83::Role::Dispatch)
                {
                    self.apply_internal_oam_cold(proposal, at3);
                }
                Effect::default()
            } else if can_defer && simple_bus && matches!(proposal.kind, Kind::Fetch | Kind::Read) {
                match proposal.addr {
                    0x0000..=0x7fff if !self.board.boot_overlay => {
                        let data = self.cart.read_rom(proposal.addr);
                        self.board.drive_data_bus(data, at3);
                        Effect {
                            data,
                            if_before_write: self.board.if_reg,
                        }
                    }
                    0xc000..=0xdfff => {
                        let off = self.wram_offset(proposal.addr);
                        let data = self.wram.get(off).unwrap_or(0xff);
                        self.board.drive_data_bus(data, at3);
                        Effect {
                            data,
                            if_before_write: self.board.if_reg,
                        }
                    }
                    0xff80..=0xfffe => {
                        let data = self
                            .hram
                            .get(usize::from(proposal.addr - 0xff80))
                            .unwrap_or(0xff);
                        Effect {
                            data,
                            if_before_write: self.board.if_reg,
                        }
                    }
                    _ => {
                        let if_before_write = self.board.if_reg;
                        let data = self.execute_bus_access_cold(proposal, at3, batcher);
                        Effect {
                            data,
                            if_before_write,
                        }
                    }
                }
            } else {
                wrote_io = proposal.kind == Kind::Write && proposal.addr == 0xff00;
                let if_before_write = self.board.if_reg;
                let data = self.execute_bus_access_cold(proposal, at3, batcher);
                if !can_defer && self.ppu.has_pending_irq() {
                    self.flush_ppu_irqs::<false>(at3, None);
                }
                Effect {
                    data,
                    if_before_write,
                }
            };

            if !self.timer.stopped {
                if matches!(reload_before, ReloadPhase::Idle)
                    && matches!(self.timer.reload_phase, ReloadPhase::Idle)
                    && self.timer.div_hold_ticks == 0
                    && !self.timer.pending_div_reset
                    && self.timer.pending_tac_write.is_none()
                    && (self.timer.tac & 0x04) == 0
                    && !self.serial.internal_armed()
                    && !self.serial.fast_clock(is_native_cgb)
                {
                    let new_div = self.timer.div_counter.wrapping_add(1);
                    self.timer.div_counter = new_div;
                    if new_div.trailing_zeros() >= 8 {
                        self.serial.clock_phase = !self.serial.clock_phase;
                        if new_div.trailing_zeros() >= 12 {
                            self.div_apu_edge_cold(at3, new_div, batcher);
                        }
                    }
                } else {
                    self.tick_timer_t3_cold(at3, reload_before, batcher);
                }
                self.board.next_div_tick_at = end;
            }

            *at_previous = end;
            *rtc_at = at3;

            let stop_at_end = end == loop_limit
                || dots_to_vblank < 4
                || (wrote_io && self.board.joypad_settle_at != u64::MAX)
                || (!can_defer
                    && (!self.ppu.lcd_enabled()
                        || self.dma.vram.hdma_armed
                        || self.dma.vram.holding_cpu()
                        || matches!(self.dma.vram.phase, VramDmaPhase::PendingStart)
                        || self.board.joypad_settle_at != u64::MAX
                        || self.cart.next_sonar_event_at().is_some()));
            if stop_at_end {
                self.cpu.park_fast(cycle, at, 4, effect);
                break;
            }

            let completion = self.cpu.retire_fast(cycle, effect, self.cpu_inputs());
            if !matches!(completion, Completion::None) {
                self.apply_cpu_completion_cold(completion, end);
            }
            let is_dormant = self.cpu.dormant().is_some();
            if matches!(self.cpu.dormant(), Some(Dormant::Halted)) {
                if ppu_pending_dots != 0 {
                    self.flush_ppu_pending_cold(ppu_pending_dots, batcher);
                    ppu_pending_dots = 0;
                }
                self.dma.vram.halt_entered_in_mode0 = self.ppu.in_hdma_hblank();
            }
            if self.dma.transferring || self.dma.pending_delay > 0 {
                self.end_oam_dma_cycle::<false>(end, is_dormant, None);
            }
            if is_camera && !is_dormant {
                self.cart.clock_phi(1);
            }
            if is_dormant
                || self.board.speed_switch_until != 0
                || self.board.double_speed
                || self.timer.stopped
                || self.cpu.ir() == 0x10
            {
                break;
            }
        }
        if ppu_pending_dots != 0 {
            self.flush_ppu_pending_cold(ppu_pending_dots, batcher);
        }
    }

    fn advance_audio<O: GbOutput>(&mut self, to: u64, inclusive: bool, output: &mut O) {
        let clock_held = self.timer.stopped && self.profile().is_monochrome();
        if O::EMBEDDED {
            self.advance_native_audio(to, inclusive, clock_held, output);
            return;
        }
        let always_connected = self.profile().is_color();
        let wants_inspect = output.wants_gb_apu_samples();
        let mut stems = self.apu.current_stems([0; 2]);
        let mut pcm_buf = [[0i16; 2]; 64];
        let mut pcm_len = 0usize;
        let mut pcm_first = 0u64;
        loop {
            let pcm_at = self.mixer.next_pcm_tick();
            let trans_at = if clock_held {
                u64::MAX
            } else {
                let until = self.apu.next_transition_apu_ticks();
                if until == u64::MAX {
                    u64::MAX
                } else {
                    self.mixer.next_step.saturating_add(
                        until.saturating_sub(1).saturating_mul(GbTimebase::APU_TICK),
                    )
                }
            };
            let edge = pcm_at.min(trans_at);
            let stop_before_edge = edge > to || (edge == to && !inclusive);
            let target = if stop_before_edge { to } else { edge };

            if target > self.mixer.at {
                self.mixer.hold(target, stems, clock_held, always_connected);
            }
            if !clock_held && target > self.mixer.next_step {
                let n_before = (target - 1 - self.mixer.next_step) / GbTimebase::APU_TICK + 1;
                self.apu.advance_apu_ticks(n_before, |_, _| {});
                self.mixer.next_step = self
                    .mixer
                    .next_step
                    .saturating_add(n_before.saturating_mul(GbTimebase::APU_TICK));
            }
            if stop_before_edge {
                if !clock_held && inclusive && self.mixer.next_step == to {
                    self.apu.advance_apu_ticks(1, |_, _| {});
                    self.mixer.next_step = to.saturating_add(GbTimebase::APU_TICK);
                }
                break;
            }
            if pcm_at == edge {
                if wants_inspect {
                    if pcm_len != 0 {
                        output.pcm(PcmBatch {
                            first: pcm_first,
                            rate: top_audio::RATE,
                            frames: &pcm_buf[..pcm_len],
                        });
                        pcm_len = 0;
                    }
                    output.gb_apu_sample(self.mixer.inspect_sample(self.apu.digital_outputs()));
                }
                let first = self.mixer.index;
                let frame = self.mixer.sample();
                if pcm_len != 0 && (pcm_len == pcm_buf.len() || pcm_first + pcm_len as u64 != first)
                {
                    output.pcm(PcmBatch {
                        first: pcm_first,
                        rate: top_audio::RATE,
                        frames: &pcm_buf[..pcm_len],
                    });
                    pcm_len = 0;
                }
                if pcm_len == 0 {
                    pcm_first = first;
                }
                pcm_buf[pcm_len] = frame;
                pcm_len += 1;
            }
            if trans_at == edge && !clock_held && self.mixer.next_step == edge {
                self.apu.advance_apu_ticks(1, |_, _| {});
                self.mixer.next_step = edge.saturating_add(GbTimebase::APU_TICK);
                stems = self.apu.current_stems([0; 2]);
            }
        }
        if pcm_len != 0 {
            output.pcm(PcmBatch {
                first: pcm_first,
                rate: top_audio::RATE,
                frames: &pcm_buf[..pcm_len],
            });
        }
    }

    fn advance_native_audio(
        &mut self,
        to: u64,
        inclusive: bool,
        clock_held: bool,
        output: &mut impl GbOutput,
    ) {
        if clock_held {
            self.mixer.next_step = self.mixer.next_step.saturating_add(to - self.mixer.at);
        } else {
            while self.mixer.next_step < to || inclusive && self.mixer.next_step == to {
                let at = self.mixer.next_step;
                self.apu.advance_apu_ticks(1, |_, _| {});
                self.mixer.next_step = at.saturating_add(GbTimebase::APU_TICK);
                // At a board tie publish the final level after the other phases.
                if at < to {
                    output.stems(at, self.apu.current_stems([0; 2]));
                }
            }
        }
        self.mixer.at = to;
    }

    fn apu_div_level(&self) -> bool {
        apu_div_level(self.timer.div_counter, self.board.double_speed)
    }

    #[inline]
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
        let native_cgb = self.is_native_cgb();
        let sio_fall = if self.serial.fast_clock(native_cgb) {
            edges.serial_fast_fall
        } else {
            edges.serial_slow_fall
        };
        if sio_fall {
            if self.barcode.is_attached() {
                self.serial.incoming_line = self.barcode.incoming_line();
            }
            let before = self.serial;
            if self.serial.tick_divider_edge() {
                self.board.if_reg |= 0x08;
            }
            if self.barcode.is_attached()
                && before.internal_armed()
                && before.clock_phase
                && !self.serial.clock_phase
            {
                self.barcode.on_console_bit((before.sb & 0x80) != 0);
                self.serial.incoming_line = self.barcode.incoming_line();
            }
        }
    }

    fn step_barcode_wire(&mut self, at: u64) {
        if !self.barcode.is_attached() {
            return;
        }
        self.barcode.consume_due_events(at);
        if let Some(bit) = self.barcode.take_due_edge(at) {
            self.serial.incoming_line = bit;
            if self
                .serial
                .clock_external_bit(bit)
                .is_some_and(|(_, completed_if3)| completed_if3)
            {
                self.board.if_reg |= 0x08;
            }
        }
        self.barcode
            .maybe_launch_byte(at, self.serial.external_armed());
        self.serial.incoming_line = self.barcode.incoming_line();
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

        let (cpu, mut board, mut ppu, timer, joypad, serial, dma) = init_subsystems(
            profile,
            seed,
            &self.boot,
            self.cart.config(),
            self.cart.rom(),
        );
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
        self.barcode.reset();
        if self.barcode.is_attached() {
            self.serial.incoming_line = self.barcode.incoming_line();
        }
        self.dma = dma;
    }

    fn check_stop_wake(&mut self, at: u64) {
        if matches!(self.cpu.dormant(), Some(Dormant::Stopped)) && self.joyp_wake() {
            let completion = self.cpu.sample_dormant(self.cpu_inputs());
            if matches!(completion, Completion::StopLeave) {
                self.timer.leave_stop(self.cpu.ime());
                self.apu.set_stopped(false);
                self.board.cpu_next_at = at;
                self.board.next_div_tick_at = at;
            }
        }
    }

    fn flush_ppu_irqs<const DEBUG: bool>(
        &mut self,
        at: u64,
        observer: Option<&mut GbSharedObserver>,
    ) {
        let pre_stat = if DEBUG {
            self.sample_stat_pre(observer.as_deref())
        } else {
            None
        };
        let (vblank_irq, stat_irq) = self.ppu.flush_irqs();
        if vblank_irq {
            self.board.if_reg |= 0x01;
        }
        if stat_irq {
            self.board.if_reg |= 0x02;
        }
        if DEBUG && let (Some(pre), Some(obs)) = (pre_stat, observer) {
            let fallback_pc = self.banked_address(self.cpu.registers().pc);
            obs.on_frame_stat_flush(at, pre, &self.ppu, vblank_irq, stat_irq, fallback_pc);
        }
    }

    fn step_halt_sample(&mut self, at: u64) {
        // Mid-cycle HALT sample on DMG/MGB after device and strobe steps at `at`.
        if matches!(self.cpu.dormant(), Some(Dormant::Halted)) && self.board.halt_sample_at == at {
            let _ = self.cpu.sample_dormant(self.cpu_inputs());
            self.board.halt_sample_at = u64::MAX;
            if self.cpu.dormant().is_none() {
                self.check_hdma_halt_wake();
            }
        }
    }

    fn step_cpu_boundary_and_grant<X: Exec, const DEBUG: bool>(
        &mut self,
        exec: &mut Execution<'_, X>,
        at: u64,
        mut observer: Option<&mut GbSharedObserver>,
    ) {
        // Complete an in-flight M-cycle ending at `at`, sampling IRQ lines updated during `[start, end)`.
        let mut completed_at = None;
        if let Some((timing, _)) = self.cpu.granted() {
            if timing.end != at {
                return;
            }
            let was_halted = matches!(self.cpu.dormant(), Some(Dormant::Halted));
            let proposal = self.cpu.proposal().expect("granted proposal");
            let stop = DEBUG && proposal.role == top_sm83::Role::Dummy && self.cpu.ir() == 0x10;
            let completion = self
                .cpu
                .complete(proposal.seq, at, self.cpu_inputs())
                .expect("complete granted SM83 M-cycle");
            if DEBUG
                && let Some(faults) = observer
                    .as_deref_mut()
                    .and_then(GbSharedObserver::fault_probe)
            {
                faults.retired(self, proposal, completion, stop, at);
            }
            self.apply_cpu_completion(completion, at);
            if DEBUG
                && let Completion::Acknowledge(irq_bit) = completion
                && let Some(obs) = observer.as_deref_mut()
            {
                // SM83 `dispatch_low` already updated `registers().pc` to `0x40 + 8 * irq_bit` during `complete()`.
                obs.on_interrupt(at, irq_bit, self.cpu.registers().pc);
            }
            if !was_halted && matches!(self.cpu.dormant(), Some(Dormant::Halted)) {
                self.dma.vram.halt_entered_in_mode0 = self.ppu.in_hdma_hblank();
            }
            completed_at = Some(at);
            let is_dormant = self.cpu.dormant().is_some();
            self.end_oam_dma_cycle::<DEBUG>(at, is_dormant, observer.as_deref_mut());
            if !is_dormant {
                self.cart.clock_phi(1);
            }
        } else if self.board.cpu_next_at != at {
            return;
        }

        if self.board.speed_switch_until != 0 {
            if at < self.board.speed_switch_until {
                self.board.cpu_next_at = self.board.speed_switch_until;
                return;
            }
            self.board.speed_switch_until = 0;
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
                self.check_hdma_halt_wake();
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

        // VRAM DMA (GDMA / granted HDMA) holds the CPU globally until the burst finishes.
        if self.dma.vram.holding_cpu() {
            self.board.cpu_next_at = u64::MAX;
            return;
        }
        if matches!(self.dma.vram.phase, VramDmaPhase::PendingStart) {
            self.start_pending_vram_dma::<DEBUG>(at, observer.as_deref_mut());
            return;
        }

        let Some(proposal) = self.cpu.proposal() else {
            return;
        };
        self.grant_cpu_cycle::<X, DEBUG>(exec, proposal, at, completed_at, observer);
    }

    fn sample_stat_pre(
        &self,
        observer: Option<&GbSharedObserver>,
    ) -> Option<debug_events::GbStatPre> {
        observer
            .is_some_and(GbSharedObserver::wants_frame_events)
            .then(|| debug_events::GbStatPre::sample(&self.ppu))
    }

    fn end_oam_dma_cycle<const DEBUG: bool>(
        &mut self,
        at: u64,
        is_dormant: bool,
        observer: Option<&mut GbSharedObserver>,
    ) {
        let pre = if DEBUG {
            Some(debug_events::GbOamDmaPre::sample(&self.dma))
        } else {
            None
        };
        self.dma.end_m_cycle(is_dormant);
        if DEBUG
            && let (Some(pre), Some(obs)) = (pre, observer)
            && obs.wants_frame_events()
        {
            let beam = debug_events::GbBeamSample::from_ppu(&self.ppu);
            let fallback_pc = self.banked_address(self.cpu.registers().pc);
            obs.on_frame_oam_dma_end_m_cycle(at, beam, pre, &self.dma, fallback_pc);
        }
    }

    fn start_pending_vram_dma<const DEBUG: bool>(
        &mut self,
        at: u64,
        observer: Option<&mut GbSharedObserver>,
    ) {
        self.dma.vram.begin_burst(at, self.ppu.cgb.vbk);
        if DEBUG
            && let Some(obs) = observer
            && obs.wants_frame_events()
        {
            let fallback_pc = self.banked_address(self.cpu.registers().pc);
            obs.on_frame_vram_dma_start(debug_events::GbVramDmaBurstInfo {
                tick: at,
                beam: debug_events::GbBeamSample::from_ppu(&self.ppu),
                is_hdma: self.dma.vram.hdma_armed,
                src: self.dma.vram.src,
                dst: 0x8000 | (self.dma.vram.dst & 0x1fff),
                vbk: self.dma.vram.latched_vbk,
                blocks: self.dma.vram.burst_blocks_left,
                fallback_pc,
            });
        }
        self.board.cpu_next_at = u64::MAX;
    }

    fn check_hdma_halt_wake(&mut self) {
        let entered_in_mode0 = core::mem::take(&mut self.dma.vram.halt_entered_in_mode0);
        if !entered_in_mode0
            && self.dma.vram.hdma_armed
            && matches!(self.dma.vram.phase, VramDmaPhase::Idle)
            && self.ppu.in_hdma_hblank()
            && !self.dma.vram.hblank_used_on_line
        {
            self.dma.vram.request_hblank_block();
            self.dma.vram.hblank_used_on_line = true;
        }
    }

    #[inline]
    fn grant_cpu_cycle<X: Exec, const DEBUG: bool>(
        &mut self,
        exec: &mut Execution<'_, X>,
        proposal: Proposal,
        at: u64,
        completed_at: Option<u64>,
        mut observer: Option<&mut GbSharedObserver>,
    ) {
        let at_insn_start = DEBUG && self.cpu.instruction_boundary();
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
        if self.step_dma_slot_copy(at)
            && DEBUG
            && let Some(obs) = observer.as_deref_mut()
        {
            obs.on_frame_oam_dma_byte();
        }

        if DEBUG
            && at_insn_start
            && proposal.kind == Kind::Fetch
            && proposal.role == top_sm83::Role::Opcode
            && let Some(obs) = observer
        {
            let banked = self.banked_address(proposal.addr);
            obs.on_insn_start(at, banked, self.cpu.registers(), completed_at);
            if obs.wants_homebrew_hooks() {
                match self.peek(proposal.addr, at) {
                    0x40 => obs.on_homebrew_hook(at, banked, completed_at, false),
                    0x52 if self.has_ld_dd_message_header(proposal.addr, at) => {
                        obs.on_homebrew_hook(at, banked, completed_at, true);
                    }
                    _ => {}
                }
            }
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

    #[inline]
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
            Completion::SpeedSwitch { pause_cpu_ticks } => {
                if self.profile().is_color() {
                    let tap_before = self.apu_div_level();
                    let edges = self.timer.reset_for_speed_switch(self.board.double_speed);
                    self.apply_divider_edges(edges, tap_before);
                    self.board.double_speed = !self.board.double_speed;
                    self.ppu.cgb.double_speed = self.board.double_speed;
                    self.apu.set_double_speed(self.board.double_speed);
                    self.apu.set_div_apu_level(self.apu_div_level());
                    self.board.key1_arm = false;
                    if pause_cpu_ticks > 0 {
                        let pause =
                            u64::from(pause_cpu_ticks).saturating_mul(self.board.cpu_t_ticks());
                        let resume_at = at.saturating_add(pause);
                        self.board.speed_switch_until = resume_at;
                        self.board.cpu_next_at = resume_at;
                        self.board.next_div_tick_at =
                            resume_at.saturating_sub(self.board.cpu_t_ticks());
                    } else {
                        self.board.speed_switch_until = 0;
                        self.timer.div_counter = 1;
                        self.board.next_div_tick_at = at;
                    }
                }
            }
        }
    }

    fn step_dma_slot_copy(&mut self, at: u64) -> bool {
        if let Some((eff_src, oam_idx)) = self.dma.begin_slot_copy(self.profile()) {
            let byte = match eff_src {
                Some(src_addr) => self.read_dma_source(src_addr, at),
                None => 0xff,
            };
            let written = self.oam.set(usize::from(oam_idx), byte);
            debug_assert!(written, "OAM DMA index < 160");
            true
        } else {
            false
        }
    }

    fn step_devices_phase1<O: GbOutput, const DEBUG: bool>(
        &mut self,
        at: u64,
        output: &mut O,
        mut observer: Option<&mut GbSharedObserver>,
    ) {
        // Emit canonical blank marker once at the start of an LCD-off frame.
        if !self.ppu.lcd_enabled() && self.ppu.blank_span_pending() {
            self.ppu.emit_pending_blank_span(at, output);
        }

        // Advance pixel-FIFO PPU dot if due at `at`, routing VRAM/OAM reads through `ppu_access`.
        if self.ppu.lcd_enabled() && self.ppu.next_dot_at == at {
            if DEBUG
                && let Some(obs) = observer.as_deref_mut()
                && obs.wants_beam_events()
            {
                let banked_pc = self.banked_address(self.cpu.registers().pc);
                obs.on_ppu_dot(
                    at,
                    self.ppu.line,
                    self.ppu.dot,
                    self.ppu.physical_mode(),
                    banked_pc,
                );
            }
            if self.ppu.line < 144 && self.ppu.dot == 0 {
                self.dma.vram.hblank_used_on_line = false;
            }
            if self.ppu.at_hdma_hblank_edge()
                && self.cpu.dormant().is_none()
                && !self.dma.vram.hblank_used_on_line
                && self.dma.vram.hdma_armed
                && matches!(self.dma.vram.phase, VramDmaPhase::Idle)
            {
                self.dma.vram.request_hblank_block();
                self.dma.vram.hblank_used_on_line = true;
            }
            let pre_dot = if DEBUG
                && observer
                    .as_deref()
                    .is_some_and(GbSharedObserver::wants_frame_events)
            {
                Some(debug_events::GbPpuDotPre::sample(&self.ppu))
            } else {
                None
            };
            if self.ppu.dot == 0 {
                output.raster_start(at, self.ppu.line);
            }
            if self.dma.transferring || self.dma.vram.holding_cpu() {
                let bus = BoardPpuBus {
                    strobe: self.arbitration_strobe_at(at),
                    vram: self.vram.bytes(),
                    oam: self.oam.bytes(),
                };
                self.ppu.step_dot(at, &bus, output);
            } else {
                let bus = DirectPpuBus {
                    vram: self.vram.bytes(),
                    oam: self.oam.bytes(),
                };
                self.ppu.step_dot(at, &bus, output);
            }
            if DEBUG && let (Some(pre), Some(obs)) = (pre_dot, observer.as_deref_mut()) {
                obs.on_frame_ppu_dot(at, pre, &self.ppu);
            }
        }

        // Step active CGB GDMA / HDMA burst if due at `at` (R-PPU §9).
        if self.dma.vram.holding_cpu() && self.dma.vram.next_tick_at == at {
            let (vram_byte, vram_done, oam_byte, oam_done) = self.step_vram_dma(at);
            if DEBUG && let Some(obs) = observer {
                if vram_byte {
                    obs.on_frame_vram_dma_byte();
                }
                if oam_byte {
                    obs.on_frame_oam_dma_byte();
                }
                if oam_done {
                    obs.on_frame_oam_dma_finish(at, true);
                }
                if vram_done {
                    obs.on_frame_vram_dma_end(at);
                }
            }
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

    fn step_vram_dma(&mut self, at: u64) -> (bool, bool, bool, bool) {
        match self.dma.vram.phase {
            VramDmaPhase::LeadIn => {
                self.dma.vram.phase = VramDmaPhase::Payload;
                let (oam_byte, oam_done) = self.transfer_vram_dma_byte(at);
                self.dma.vram.next_tick_at = at.saturating_add(GbTimebase::DOT * 2);
                (true, false, oam_byte, oam_done)
            }
            VramDmaPhase::Payload => {
                if self.dma.vram.burst_blocks_left == 0 {
                    if self.board.double_speed {
                        self.finish_vram_dma_burst(at);
                        (false, true, false, false)
                    } else {
                        self.dma.vram.phase = VramDmaPhase::Tail;
                        self.dma.vram.next_tick_at = at.saturating_add(GbTimebase::DOT * 2);
                        (false, false, false, false)
                    }
                } else {
                    let (oam_byte, oam_done) = self.transfer_vram_dma_byte(at);
                    self.dma.vram.next_tick_at = at.saturating_add(GbTimebase::DOT * 2);
                    (true, false, oam_byte, oam_done)
                }
            }
            VramDmaPhase::Tail => {
                self.finish_vram_dma_burst(at);
                (false, true, false, false)
            }
            VramDmaPhase::Idle | VramDmaPhase::PendingStart => (false, false, false, false),
        }
    }

    fn finish_vram_dma_burst(&mut self, at: u64) {
        self.dma.vram.phase = VramDmaPhase::Idle;
        self.dma.vram.next_tick_at = u64::MAX;
        if self.board.speed_switch_until == 0 || at >= self.board.speed_switch_until {
            self.board.cpu_next_at = at;
        }
    }

    fn transfer_vram_dma_byte(&mut self, at: u64) -> (bool, bool) {
        let src = self.dma.vram.src;
        let byte = match src {
            0x0000..=0x7fff => {
                if self.board.boot_overlay {
                    self.boot
                        .read(self.profile(), src)
                        .unwrap_or_else(|| self.read_cheated_rom(src))
                } else {
                    self.read_cheated_rom(src)
                }
            }
            0xa000..=0xbfff => self.cart.read_ram_bus(src, self.board.sample_open_bus(at)),
            0xc000..=0xdfff => self.wram.get(self.wram_offset(src)).unwrap_or(0xff),
            // Invalid VRAM/high sources use the CPU data-bus latch (R-PPU §9).
            _ => self.board.sample_open_bus(at),
        };
        self.cart.observe_bus(src, true);

        let dst_addr = 0x8000 | (self.dma.vram.dst & 0x1fff);
        let bank = self.dma.vram.latched_vbk & 1;
        if self.ppu.vram_write_open_at(at) {
            let off = self.vram_offset(bank, dst_addr);
            let written = self.vram.set(off, byte);
            debug_assert!(written, "VRAM DMA write in bounds");
        } else {
            let allow_write = self.board.double_speed
                || matches!(self.profile(), GbProfile::CgbE | GbProfile::Agb);
            if allow_write {
                let eff_addr = if self.ppu.physical_mode_at(at) == 3 {
                    0x8000 | ((dst_addr & self.ppu.mode3.last_pattern_addr) & 0x1fff)
                } else {
                    dst_addr
                };
                let off0 = self.vram_offset(bank, eff_addr);
                let off1 = self.vram_offset(bank ^ 1, eff_addr);
                let _ = self.vram.set(off0, byte);
                let _ = self.vram.set(off1, byte);
            }
        }

        let mut oam_byte = false;
        let mut oam_done = false;
        if self.dma.transferring
            && (self.board.double_speed || (self.dma.vram.byte_in_block & 1) == 1)
        {
            if let Some(oam_idx) = self.dma.advance_during_vram_dma() {
                let _ = self.oam.set(usize::from(oam_idx), byte);
                oam_byte = true;
                oam_done = !self.dma.transferring;
            }
        }

        let _ = self.dma.vram.advance_byte();
        (oam_byte, oam_done)
    }

    #[allow(clippy::too_many_lines)]
    fn step_cpu_strobe<X: Exec, O: GbOutput, const DEBUG: bool>(
        &mut self,
        exec: &mut Execution<'_, X>,
        at: u64,
        output: &mut O,
        mut observer: Option<&mut GbSharedObserver>,
    ) {
        let Some((timing, effect_taken)) = self.cpu.granted() else {
            return;
        };
        if timing.effect.is_none()
            && at == timing.start.saturating_add(self.board.cpu_t_ticks() * 3)
        {
            let proposal = self.cpu.proposal().expect("granted proposal");
            if proposal.kind == Kind::Internal {
                if !DEBUG
                    && (!self.profile().is_dmg_family()
                        || (!matches!(proposal.addr, 0xfe00..=0xfeff)
                            && proposal.role != top_sm83::Role::Dispatch))
                {
                    return;
                }
                let strobe = self.arbitration_strobe_at(at);
                let faults = if DEBUG {
                    observer
                        .as_deref_mut()
                        .and_then(GbSharedObserver::fault_probe)
                } else {
                    None
                };
                self.apply_proposal_oam_corruption::<DEBUG>(&strobe, proposal, at, faults);
            }
            return;
        }
        if effect_taken || timing.effect != Some(at) {
            return;
        }
        let proposal = self.cpu.proposal().expect("granted proposal");
        let is_base_fetch = DEBUG
            && observer
                .as_deref()
                .is_some_and(GbSharedObserver::wants_opcode)
            && self.is_granted_base_fetch();
        let pre_beam = if DEBUG {
            Some(debug_events::GbBeamSample::from_ppu(&self.ppu))
        } else {
            None
        };
        let if_before_write = self.board.if_reg;
        let faults = if DEBUG {
            observer
                .as_deref_mut()
                .and_then(GbSharedObserver::fault_probe)
        } else {
            None
        };
        let (data, decision, strobe) =
            self.execute_bus_access::<O, DEBUG>(proposal, at, output, faults);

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

        if DEBUG && let Some(obs) = observer {
            if is_base_fetch {
                obs.on_opcode_fetched(data);
            }
            if let Some(beam) = pre_beam
                && let Some(strobe) = strobe
                && obs.wants_frame_events()
            {
                let fallback_pc = self.banked_address(self.cpu.registers().pc);
                obs.on_frame_bus_access(at, beam, proposal, data, decision, strobe, fallback_pc);
                if beam.lcd_enabled && !self.ppu.lcd_enabled() {
                    obs.on_frame_lcd_off();
                }
            }
            let banked = self.banked_address(proposal.addr);
            obs.on_bus_access(at, banked, proposal.kind, proposal.role, data);
        }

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

    #[inline]
    fn apply_proposal_oam_corruption<const DEBUG: bool>(
        &mut self,
        strobe: &ArbitrationStrobe,
        proposal: Proposal,
        at: u64,
        mut faults: Option<&mut fault_probe::FaultProbe>,
    ) {
        if !self.profile().is_dmg_family() {
            return;
        }
        for event in proposal.bus_events().into_iter().flatten() {
            if event.kind == Kind::Internal
                && matches!(
                    self.ppu.oam_scan_edge_at(at),
                    top_gb_ppu::OamScanEdge::Terminal
                )
            {
                continue;
            }
            let corr = oam_corruption(strobe, event);
            let (kind, row) = match corr {
                OamCorruptionEvent::None => continue,
                OamCorruptionEvent::Write(row) => (OamCorruptionKind::Write, row),
                OamCorruptionEvent::Read(row) => (OamCorruptionKind::Read, row),
            };
            if DEBUG && let Some(faults) = faults.as_deref_mut() {
                faults.corruption(event.addr, event.idu, at);
            }
            let mut buf = [0u8; OAM_LEN];
            buf.copy_from_slice(self.oam.bytes());
            self.ppu
                .apply_oam_corruption_at(at, &mut buf, kind, event.addr, row);
            if buf != self.oam.bytes() {
                let written = self.oam.write(0, &buf);
                debug_assert!(written, "OAM corruption writeback in bounds");
            }
        }
    }

    #[allow(clippy::too_many_lines, reason = "shared play/debug bus access path")]
    #[inline]
    fn execute_bus_access<O: GbOutput, const DEBUG: bool>(
        &mut self,
        proposal: Proposal,
        at: u64,
        output: &mut O,
        mut faults: Option<&mut fault_probe::FaultProbe>,
    ) -> (u8, CpuAccessDecision, Option<ArbitrationStrobe>) {
        if !O::EMBEDDED && matches!(proposal.addr, 0xff04 | 0xff10..=0xff3f | 0xff76..=0xff77) {
            self.advance_audio(at, true, output);
        }
        if !DEBUG
            && !self.dma.transferring
            && !self.dma.vram.holding_cpu()
            && proposal.role != top_sm83::Role::Dispatch
            && !matches!(proposal.addr, 0x8000..=0x9fff | 0xfe00..=0xfeff)
        {
            let data = match proposal.kind {
                Kind::Fetch | Kind::Read => {
                    self.read_cpu::<false>(proposal, proposal.addr, at, None)
                }
                Kind::Write => {
                    self.write_cpu::<false>(proposal, proposal.addr, at, output, None);
                    proposal.data
                }
                Kind::Internal => 0xff,
            };
            return (data, CpuAccessDecision::Grant, None);
        }
        let strobe = self.arbitration_strobe_at(at);
        let decision = cpu_access(&strobe, proposal.kind, proposal.addr);
        if DEBUG && let Some(faults) = faults.as_deref_mut() {
            faults.arbitrate(&strobe, proposal, decision, at);
        }
        self.apply_proposal_oam_corruption::<DEBUG>(&strobe, proposal, at, faults.as_deref_mut());
        let data = match proposal.kind {
            Kind::Fetch | Kind::Read => match decision {
                CpuAccessDecision::Grant => {
                    self.read_cpu::<DEBUG>(proposal, proposal.addr, at, faults)
                }
                CpuAccessDecision::ReadAt(eff) => self.read_cpu::<DEBUG>(proposal, eff, at, faults),
                CpuAccessDecision::ReadFf
                | CpuAccessDecision::Hold
                | CpuAccessDecision::Drop
                | CpuAccessDecision::WriteAt(_)
                | CpuAccessDecision::DmaConflict { .. } => 0xff,
            },
            Kind::Write => {
                let value = proposal.data;
                match decision {
                    CpuAccessDecision::Grant => {
                        self.write_cpu::<DEBUG>(proposal, proposal.addr, at, output, faults);
                    }
                    CpuAccessDecision::WriteAt(eff) => {
                        self.write_cpu::<DEBUG>(proposal, eff, at, output, faults);
                    }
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
                            self.write_cpu::<DEBUG>(proposal, eff, at, output, faults);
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
        };
        (data, decision, DEBUG.then_some(strobe))
    }

    fn read_dma_source(&mut self, addr: u16, at: u64) -> u8 {
        let byte = match addr {
            0x0000..=0x7fff => {
                if self.board.boot_overlay {
                    if let Some(byte) = self.boot.read(self.profile(), addr) {
                        return byte;
                    }
                }
                self.read_cheated_rom(addr)
            }
            0x8000..=0x9fff => {
                let eff = self.ppu.alias_cpu_vram_read(addr);
                let off = self.vram_offset(self.ppu.cgb.vbk, eff);
                self.vram.get(off).unwrap_or(0xff)
            }
            0xa000..=0xbfff => self.cart.read_ram_bus(addr, self.board.sample_open_bus(at)),
            0xc000..=0xdfff => self.wram.get(self.wram_offset(addr)).unwrap_or(0xff),
            _ => 0xff,
        };
        self.cart.observe_bus(addr, true);
        byte
    }

    #[inline]
    fn read_cpu<const DEBUG: bool>(
        &mut self,
        proposal: Proposal,
        addr: u16,
        at: u64,
        mut faults: Option<&mut fault_probe::FaultProbe>,
    ) -> u8 {
        if DEBUG && let Some(faults) = faults.as_deref_mut() {
            faults.transfer(self, proposal, addr, at);
        }
        let mut undriven = false;
        let byte = self.read_bus_byte::<DEBUG>(addr, at, &mut undriven);
        if DEBUG
            && let Some(faults) = faults
            && undriven
            && byte == 0xff
            && self.is_granted_base_fetch()
        {
            faults.open_bus_fetch(proposal.addr, at);
        }
        self.cart.observe_bus(addr, true);
        byte
    }

    #[inline]
    fn write_cpu<const DEBUG: bool>(
        &mut self,
        proposal: Proposal,
        addr: u16,
        at: u64,
        output: &mut impl GbOutput,
        mut faults: Option<&mut fault_probe::FaultProbe>,
    ) {
        if DEBUG && let Some(faults) = faults.as_deref_mut() {
            faults.transfer(self, proposal, addr, at);
        }
        let observe_mapper = DEBUG
            && faults.is_some()
            && addr <= 0x7fff
            && !(self.board.boot_overlay && BootRom::covers_addr(self.profile(), addr));
        let was_enabled = observe_mapper && self.cart.sram_needs_disabling();
        self.write_raw(addr, proposal.data, at, output);
        if observe_mapper && let Some(faults) = faults {
            faults.sram_control(
                self.cart.sram_needs_disabling(),
                was_enabled,
                addr,
                proposal.data,
                at,
            );
        }
    }

    #[inline]
    fn read_bus_byte<const DEBUG: bool>(&mut self, addr: u16, at: u64, undriven: &mut bool) -> u8 {
        match addr {
            0x0000..=0x7fff => {
                if self.board.boot_overlay {
                    if let Some(byte) = self.boot.read(self.profile(), addr) {
                        return byte;
                    }
                }
                let byte = self.read_cheated_rom(addr);
                self.board.drive_data_bus(byte, at);
                byte
            }
            0x8000..=0x9fff => {
                let eff = self.ppu.alias_cpu_vram_read(addr);
                let off = self.vram_offset(self.ppu.cgb.vbk, eff);
                self.vram.get(off).unwrap_or(0xff)
            }
            0xa000..=0xbfff => {
                let open = self.board.sample_open_bus(at);
                if let Some(byte) = self.cart.read_ram_bus_driven(addr) {
                    self.board.drive_data_bus(byte, at);
                    byte
                } else {
                    if DEBUG {
                        *undriven = true;
                    }
                    open
                }
            }
            0xc000..=0xfdff => {
                let off = self.wram_offset(addr);
                let byte = self.wram.get(off).unwrap_or(0xff);
                self.board.drive_data_bus(byte, at);
                byte
            }
            0xfe00..=0xfe9f => self.oam.get(usize::from(addr - 0xfe00)).unwrap_or(0xff),
            0xfea0..=0xfeff => self.board.read_extra_oam(self.profile(), addr),
            0xff10..=0xff3f | 0xff76..=0xff77 => {
                let context = self.apu_bus_context(addr);
                self.apu.read_gb_reg(context.address_bus_low, context)
            }
            0xff00..=0xff0f | 0xff40..=0xff75 | 0xff78..=0xff7f => self.read_io_at(addr, at),
            0xff80..=0xfffe => self.hram.get(usize::from(addr - 0xff80)).unwrap_or(0xff),
            0xffff => self.board.ie_reg,
        }
    }

    fn write_raw(&mut self, addr: u16, value: u8, at: u64, output: &mut impl GbOutput) {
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
                let off = self.vram_offset(self.ppu.cgb.vbk, addr);
                let written = self.vram.set(off, value);
                debug_assert!(written, "VRAM write in bounds");
            }
            0xa000..=0xbfff => {
                self.board.drive_data_bus(value, at);
                self.cart.write_ram(addr, value);
            }
            0xc000..=0xfdff => {
                self.board.drive_data_bus(value, at);
                let off = self.wram_offset(addr);
                let written = self.wram.set(off, value);
                debug_assert!(written, "WRAM/echo write in bounds");
            }
            0xfe00..=0xfe9f => {
                let written = self.oam.set(usize::from(addr - 0xfe00), value);
                debug_assert!(written, "OAM write in bounds");
            }
            0xfea0..=0xfeff => self.board.write_extra_oam(self.profile(), addr, value),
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
        self.read_io_at(addr, self.ppu.next_dot_at)
    }

    fn read_io_at(&self, addr: u16, at: u64) -> u8 {
        let native = self.is_native_cgb();
        let color = self.profile().is_color();
        match addr {
            0xff00 if matches!(self.profile(), GbProfile::Sgb | GbProfile::Sgb2) => {
                0xc0 | self.joypad.select | self.joypad.last_sensed
            }
            0xff00 => self.joypad.read_p1(),
            0xff01 => self.serial.read_sb(),
            0xff02 => self.serial.read_sc(native),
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
            0xff4d => self.board.read_key1(self.profile(), native),
            0xff4f => self.ppu.read_vbk(),
            0xff50 => self.board.read_ff50(),
            0xff55 if native => self.dma.vram.read_ff55(),
            0xff56 => self.board.read_rp(self.profile(), native),
            0xff68 => self.ppu.read_bcps(),
            0xff69 => self.ppu.read_bcpd_at(at),
            0xff6a => self.ppu.read_ocps(),
            0xff6b => self.ppu.read_ocpd_at(at),
            0xff6c => self.ppu.read_opri(),
            0xff70 => self.board.read_svbk(self.profile(), native),
            0xff72 if color => self.board.ff72,
            0xff73 if color => self.board.ff73,
            0xff74 if native => self.board.ff74,
            0xff75 if color => 0x8f | (self.board.ff75 & 0x70),
            _ => 0xff,
        }
    }

    #[allow(clippy::too_many_lines, reason = "GB IO register decode table")]
    fn write_io(&mut self, addr: u16, value: u8, at: u64, output: &mut impl GbOutput) {
        let native = self.is_native_cgb();
        let color = self.profile().is_color();
        match addr {
            0xff00 => {
                let select = value & 0x30;
                if let Some((pressed, sense)) = output.joyp(at, self.joypad.select, select) {
                    self.joypad.select = select;
                    self.joypad.settling_old_select = select;
                    self.drive_joyp(pressed, sense);
                } else if self.joypad.write_p1(value, self.profile()) {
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
                if self.barcode.is_attached() {
                    self.serial.incoming_line = self.barcode.incoming_line();
                }
                let before = self.serial;
                if self.serial.write_sc(value, native) {
                    self.board.if_reg |= 0x08;
                }
                if self.barcode.is_attached() {
                    if before.internal_armed() && before.clock_phase && !self.serial.clock_phase {
                        self.barcode.on_console_bit((before.sb & 0x80) != 0);
                    }
                    self.barcode
                        .maybe_launch_byte(at, self.serial.external_armed());
                    self.serial.incoming_line = self.barcode.incoming_line();
                }
            }
            0xff04 => {
                let tap_before = self.apu_div_level();
                let edges = self.timer.write_div(self.board.double_speed);
                self.apply_divider_edges(edges, tap_before);
            }
            0xff05 => self.timer.write_tima(value),
            0xff06 => self.timer.write_tma(value),
            0xff07 => self.timer.write_tac(value),
            0xff0f => self.board.if_reg = value & 0x1f,
            0xff10..=0xff3f => {
                let context = self.apu_bus_context(addr);
                self.apu
                    .write_gb_reg(context.address_bus_low, value, context);
            }
            0xff40 => {
                let was_in_hblank = self.ppu.in_hdma_hblank();
                if self.ppu.lcd_enabled() && value & 0x80 == 0 {
                    output.lcd_enable(at, false);
                }
                if let Some(turned_on) = self.ppu.write_lcdc(value, at, output) {
                    if turned_on {
                        output.lcd_enable(at, true);
                        self.board.lcd_off_at = None;
                    } else {
                        self.board.lcd_off_at = Some(at);
                        if !was_in_hblank
                            && self.dma.vram.hdma_armed
                            && matches!(self.dma.vram.phase, VramDmaPhase::Idle)
                            && self.cpu.dormant().is_none()
                        {
                            self.dma.vram.request_hblank_block();
                        }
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
            0xff4c => self.ppu.write_key0(value),
            0xff4d => self.board.write_key1(self.profile(), native, value),
            0xff4f => self.ppu.write_vbk(value),
            0xff50 => {
                if (value & 0x01) != 0 {
                    self.board.boot_overlay = false;
                    self.ppu.lock_boot();
                }
            }
            0xff51 if native => self.dma.vram.write_hdma1(value),
            0xff52 if native => self.dma.vram.write_hdma2(value),
            0xff53 if native => self.dma.vram.write_hdma3(value),
            0xff54 if native => self.dma.vram.write_hdma4(value),
            0xff55 if native => {
                let lcd_on = self.ppu.lcd_enabled();
                let in_hb = self.ppu.in_hdma_hblank();
                self.dma.vram.write_hdma5(value, lcd_on, in_hb);
            }
            0xff56 => self.board.write_rp(self.profile(), value),
            0xff68 => self.ppu.write_bcps(value),
            0xff69 => self.ppu.write_bcpd_at(value, at),
            0xff6a => self.ppu.write_ocps(value),
            0xff6b => self.ppu.write_ocpd_at(value, at),
            0xff6c => self.ppu.write_opri(value),
            0xff70 => self.board.write_svbk(self.profile(), native, value),
            0xff72 if color => self.board.ff72 = value,
            0xff73 if color => self.board.ff73 = value,
            0xff74 if color => self.board.ff74 = value,
            0xff75 if color => self.board.ff75 = value & 0x70,
            _ => {}
        }
    }

    /// Side-effect-free pre-check for a structured `ld d,d` (`$52`) homebrew
    /// debug-message header (`jr +N`, `$64 $64`, `$0000`/`$0001`).
    fn has_ld_dd_message_header(&self, addr: u16, at: u64) -> bool {
        let Some(a1) = addr.checked_add(1) else {
            return false;
        };
        let Some(a2) = addr.checked_add(2) else {
            return false;
        };
        let Some(a3) = addr.checked_add(3) else {
            return false;
        };
        let Some(a4) = addr.checked_add(4) else {
            return false;
        };
        let Some(a5) = addr.checked_add(5) else {
            return false;
        };
        let Some(a6) = addr.checked_add(6) else {
            return false;
        };
        if self.peek(a1, at) != 0x18 {
            return false;
        }
        let disp = self.peek(a2, at);
        if !(0x04..=0x7f).contains(&disp) || addr.checked_add(3 + u16::from(disp)).is_none() {
            return false;
        }
        if self.peek(a3, at) != 0x64 || self.peek(a4, at) != 0x64 {
            return false;
        }
        match u16::from_le_bytes([self.peek(a5, at), self.peek(a6, at)]) {
            0x0000 => true,
            0x0001 => disp >= 0x08 && addr.checked_add(10).is_some(),
            _ => false,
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
                self.read_cheated_rom(addr)
            }
            0x8000..=0x9fff => {
                let eff = self.ppu.alias_cpu_vram_read(addr);
                let off = self.vram_offset(self.ppu.cgb.vbk, eff);
                self.vram.get(off).unwrap_or(0xff)
            }
            0xa000..=0xbfff => self.cart.read_ram(addr, self.board.sample_open_bus(at)),
            0xc000..=0xfdff => self.wram.get(self.wram_offset(addr)).unwrap_or(0xff),
            0xfe00..=0xfe9f => self.oam.get(usize::from(addr - 0xfe00)).unwrap_or(0xff),
            0xfea0..=0xfeff => self.board.read_extra_oam(self.profile(), addr),
            0xff00..=0xff7f => self.read_io(addr),
            0xff80..=0xfffe => self.hram.get(usize::from(addr - 0xff80)).unwrap_or(0xff),
            0xffff => self.board.ie_reg,
        }
    }
}

impl Machine {
    #[inline]
    fn read_cheated_rom(&self, addr: u16) -> u8 {
        let byte = self.cart.read_rom(addr);
        if self.cheats.rom_is_empty() {
            byte
        } else {
            self.cheats.rom_byte(u32::from(addr), byte).unwrap_or(byte)
        }
    }

    fn write_cheated_sram(&mut self, addr: u16, bank: u8, value: u8) {
        let config = self.cart.config();
        if config.mapper == MapperKind::Tama5
            || config.mapper.eeprom_bytes() != 0
            || config.ram_bytes == 0
        {
            return;
        }
        let (offset, value) = if config.mapper == MapperKind::Mbc2 {
            (usize::from(addr & 0x1ff), value & 15)
        } else {
            let stride = config.ram_bytes.min(0x2000);
            (
                usize::from(bank) * stride + usize::from(addr - 0xa000) % stride,
                value,
            )
        };
        if offset < config.ram_bytes
            && let Some(ram) = self.cart.ram_block_mut()
            && ram.get(offset) != Some(value)
            && ram.set(offset, value)
            && config.battery
        {
            // Recompute the writer token from the changed durable block.
            let scalars = self.cart.scalars();
            let _ = self.cart.restore(&scalars);
        }
    }
}

// Shared by the session's import and the cart's durable representation.
pub use top_cart::gb::{
    MBC6_FLASH_BYTES, MBC6_HIDDEN_BYTES, decode_huc3_rtc, decode_mbc3_rtc, decode_mbc6_save,
    decode_tama5_rtc,
};
