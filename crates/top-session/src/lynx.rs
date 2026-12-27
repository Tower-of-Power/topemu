// SPDX-License-Identifier: MPL-2.0
//! Standalone Atari Lynx host session (ADR-0027 §§5–6, 8–11).
//!
//! A selected cut and its canonical A/V prefix survive debugger stops. The
//! host sees the exact cached cadence and a downstream LCD presentation.
//! Only a completed retained field can hand durable bytes to the writer.

use alloc::{boxed::Box, string::String, vec, vec::Vec};
use core::num::{NonZeroU8, NonZeroU64};
use sha2::{Digest as _, Sha256};
use top_core::{
    Inspect, Slot, SubmitError, System, av,
    cartridge::lynx::{
        BootMode, CatalogueStatus, Eeprom, Format, Geometry, Model, Resolved, Rotation, SaveWarning,
    },
    lynx::{
        FIELD_MAX, Lynx, LynxBoot, LynxClaim, LynxConfig, LynxDebugExt, LynxError, LynxExt,
        LynxField, LynxInput, LynxModel, LynxRunExt, LynxSaveError, LynxVideoArena, Machine,
        check_lynx_claim,
    },
};
use top_host_api::{
    AddressSpace, AvInfo, ControlError, CoreInfo, CoreSession, DebugError, EnhancementClass,
    EventError, ExecutionPhase, FieldInfo, FrameOutputs, FrameRef, HostEvent, HostEventKind,
    IntegrityReport, LayerTap, Level, MediaControl, MemoryDescriptor, MemoryMap, OptionCategory,
    OptionDef, OptionSet, OptionValue, PcmBatch, PortDevice, PortSet, Probe, Ratio, ResetKind,
    RunControl, RunOutcome, SessionCaps, StateContext, StateError, StateSink, StateSource,
    StateToken, VideoOut,
};

use crate::{
    FrameDigests, IntegrityClaim, IntegrityGate, PauseHandle, VerifyGate, VerifyHold,
    persistence::LynxSaves,
    system::stopped,
    verify::{check_fed, check_live, check_live_event, check_vacant, port_error},
};

mod debug;
mod present;
mod state;
#[cfg(test)]
mod tests;

pub use present::{LYNX_DAC_REVISION, LynxPresentation};

/// ADR-0027 §5 exclusive predicted vertical cut.
pub const LYNX_FRAME_CUT: u8 = 1;

/// Optional clean-room HLE boot alternative for users without a stock 512-byte
/// Atari Lynx boot ROM (`lynx-boot`). Machine-altering, off by default, read at
/// boot, refused under `Hardcore`, `Ranked`, and `Verify`.
pub const LYNX_HLE_BOOT_KEY: &str = "lynx.hle_boot";

const CLAIM_CHEATS: &str = "Cheats are machine-altering and refused under Atari Lynx claims.";
pub(crate) const CLAIM_HLE: &str = "The HLE boot enhancement is refused under Hardcore, Ranked, and Verify. Supply a verified stock Atari Lynx boot ROM to enter an integrity claim.";

/// Cold-boot media, firmware, durable and hardware identity values for one
/// Atari Lynx console, used to build a movie manifest (ADR-0042 §2.4).
#[derive(Clone, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent cold-boot provenance flags.
pub struct LynxManifestData {
    pub payload_sha256: [u8; 32],
    pub payload_len: u64,
    pub boot_rom_sha256: Option<[u8; 32]>,
    pub initial_eeprom: Option<Vec<u8>>,
    pub initial_nvram: Option<Vec<u8>>,
    pub config: LynxConfig,
    pub stock_boot: bool,
    pub hle_boot: bool,
    pub format: Format,
    pub geometry: Geometry,
    pub eeprom: Eeprom,
    pub nvram_blank_fill: u8,
    pub bll_load: Option<(u16, u16)>,
    pub rom_offsets: [usize; 4],
    pub verified_cart: bool,
    pub model_compatible: bool,
}

impl LynxManifestData {
    pub(crate) fn capture(
        system: &System<Lynx>,
        resolved: &Resolved<'_>,
        config: LynxConfig,
        verified_cart: bool,
        model_compatible: bool,
        initial: LynxInitialSaves<'_>,
    ) -> Self {
        let board = resolved.board();
        let boot_rom_sha256 = system
            .lynx_peek_boot_rom()
            .map(|bytes| Sha256::digest(bytes).into());
        let initial_eeprom = initial
            .eeprom
            .and_then(|_| system.lynx_eeprom_bytes().map(<[u8]>::to_vec));
        let initial_nvram = initial.nvram.map(|_| system.lynx_nvram_bytes().into_vec());
        let bll_load = match resolved.boot_mode() {
            BootMode::BllDirectLoad {
                load_addr,
                payload_len,
            } => Some((load_addr, payload_len)),
            BootMode::StockBootRom => None,
        };
        Self {
            payload_sha256: resolved.payload_sha256(),
            payload_len: resolved.payload().len() as u64,
            boot_rom_sha256,
            initial_eeprom,
            initial_nvram,
            config,
            stock_boot: system.lynx_stock_boot(),
            hle_boot: system.lynx_hle_active(),
            format: resolved.format(),
            geometry: board.geometry,
            eeprom: board.eeprom,
            nvram_blank_fill: resolved.nvram_blank_fill(),
            bll_load,
            rom_offsets: resolved.rom_offsets(),
            verified_cart,
            model_compatible,
        }
    }
}

const NOMINAL_TICKS: u64 = 267_120;
const HZ: NonZeroU64 = NonZeroU64::new(16_000_000).unwrap();
const PCM_RATE: Ratio = ratio(48_000, 1);
const JOYPAD: u32 = 1;

/// A launch failure occurs before any live session or storage is replaced.
#[derive(Debug)]
pub enum LynxLaunchError {
    Machine(LynxError),
    Integrity(DebugError),
    Save(LynxSaveError),
}

/// Optional initial durable files. Missing files use the board's blank fill.
#[derive(Clone, Copy, Default)]
pub struct LynxInitialSaves<'a> {
    pub eeprom: Option<&'a [u8]>,
    pub nvram: Option<&'a [u8]>,
}

/// A same-instance checkpoint owns the A/V prefix as well as the machine slot.
pub struct LynxCheckpoint {
    slot: Slot<Machine>,
    capture: Option<(Capture, LynxVideoArena)>,
    incomplete: bool,
}

#[derive(Clone)]
struct Capture {
    field: LynxField,
    prefix: Option<av::FieldPrefix>,
    pcm: Pcm,
    opening_pixel: u8,
}

#[derive(Clone, Default)]
struct Pcm {
    first: u64,
    frames: Vec<[i16; 2]>,
}

impl av::AudioSink for Pcm {
    fn push(&mut self, batch: av::PcmBatch<'_>) {
        if self.frames.is_empty() {
            self.first = batch.first;
        }
        debug_assert_eq!(batch.rate, 48_000);
        debug_assert_eq!(self.first + self.frames.len() as u64, batch.first);
        self.frames.extend_from_slice(batch.frames);
    }
}

#[allow(clippy::struct_excessive_bools)] // Independent timeline and presentation flags.
pub struct LynxSession {
    pub(crate) system: System<Lynx>,
    states: Box<state::States>,
    arena: LynxVideoArena,
    capture: Option<Capture>,
    incomplete: bool,
    picture: present::Picture,
    presentation: LynxPresentation,
    default_rotation: Rotation,
    info: CoreInfo,
    gate: IntegrityGate,
    verified_cart: bool,
    model_compatible: bool,
    image_sha1: [u8; 20],
    export_container: crate::debug::lynx_export::Container,
    patches: top_cheats::Patches,
    pub(crate) saves: LynxSaves,
    save_warnings: [Option<SaveWarning>; 2],
    pub(crate) detached: bool,
    /// The player was told that a save is detached.
    detach_told: bool,
    manifest: LynxManifestData,
    symbols: crate::Symbols,
    debugger: Option<Inspect<debug::Mux>>,
    guest_ram_origin: Option<top_core::Time>,
    memory_tools: Box<crate::debug::lynx_memory::LynxEditState>,
    next_rule_id: top_host_api::RuleId,
    pause: PauseHandle,
    informed: bool,
    prediction: Option<(NonZeroU8, Box<Slot<Machine>>)>,
    pub(crate) speculative: bool,
    period: u64,
    candidate: Option<u64>,
    cadence: Option<(u64, bool)>,
    digests: Option<FrameDigests>,
}

impl LynxSession {
    /// Launch with resolved cartridge metadata and preflighted boot firmware.
    ///
    /// # Errors
    /// Refuses unverified claim launches, invalid hardware and invalid imports.
    pub fn boot(
        resolved: &Resolved<'_>,
        config: LynxConfig,
        boot: Option<LynxBoot>,
        initial: LynxInitialSaves<'_>,
        claim: Option<IntegrityClaim>,
        instance: NonZeroU64,
    ) -> Result<Self, LynxLaunchError> {
        if let Some(claim) = claim {
            let is_bll = matches!(resolved.boot_mode(), BootMode::BllDirectLoad { .. });
            check_lynx_claim(core_claim(claim), is_bll).map_err(LynxLaunchError::Machine)?;
            if !is_bll && boot.is_none() && config.hle_boot {
                return Err(LynxLaunchError::Integrity(DebugError::IntegrityOption(
                    CLAIM_HLE,
                )));
            }
        }
        let mut system =
            System::lynx_power_on_resolved_optional_boot(config, boot, resolved, instance)
                .map_err(LynxLaunchError::Machine)?;
        let verified_cart = match resolved.catalogue_status() {
            CatalogueStatus::Known(entry) => {
                let board = resolved.board();
                entry.geometry == board.geometry && entry.eeprom == Some(board.eeprom)
            }
            _ => false,
        };
        let model_compatible = resolved.required_model().is_none_or(|model| match model {
            Model::LynxI => config.model == LynxModel::LynxI,
            Model::LynxII => config.model == LynxModel::LynxII,
        });
        if claim.is_some() {
            check_stock(&system, verified_cart, model_compatible)?;
        }
        let eeprom = initial
            .eeprom
            .map(|bytes| system.lynx_import_eeprom(Some(bytes)))
            .transpose()
            .map_err(LynxLaunchError::Save)?
            .flatten();
        let nvram = initial
            .nvram
            .map(|bytes| system.lynx_import_nvram(Some(bytes)))
            .transpose()
            .map_err(LynxLaunchError::Save)?
            .flatten();
        let saves = LynxSaves::new(&system);
        let manifest = LynxManifestData::capture(
            &system,
            resolved,
            config,
            verified_cart,
            model_compatible,
            initial,
        );
        let mut session = Self {
            states: Box::new(state::States::new(&system)),
            system,
            arena: LynxVideoArena::new(),
            capture: None,
            incomplete: false,
            picture: present::Picture::new(),
            presentation: LynxPresentation {
                rotation: resolved.rotation(),
                ..LynxPresentation::default()
            },
            default_rotation: resolved.rotation(),
            info: CoreInfo {
                name: "TopEmu Atari Lynx".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Atari Lynx".into()],
                content_types: ["lnx", "lyx", "o"].into_iter().map(String::from).collect(),
            },
            gate: IntegrityGate::default(),
            verified_cart,
            model_compatible,
            image_sha1: resolved.image_sha1(),
            export_container: crate::debug::lynx_export::Container::from_resolved(resolved),
            patches: top_cheats::Patches::new(),
            saves,
            save_warnings: [eeprom, nvram],
            detached: false,
            detach_told: false,
            manifest,
            symbols: crate::Symbols::default(),
            debugger: None,
            guest_ram_origin: Some(top_core::Time::lynx(0)),
            memory_tools: Box::default(),
            next_rule_id: 2,
            pause: PauseHandle::default(),
            informed: false,
            prediction: None,
            speculative: false,
            period: NOMINAL_TICKS,
            candidate: None,
            cadence: None,
            digests: None,
        };
        if let Some(claim) = claim {
            session
                .enter_integrity_claim(claim)
                .map_err(LynxLaunchError::Integrity)?;
        }
        Ok(session)
    }

    #[must_use]
    pub const fn cut(&self) -> top_host_api::Time {
        self.system.cut()
    }

    #[must_use]
    pub const fn behaviour_epoch(&self) -> u32 {
        self.system.behaviour_epoch()
    }

    /// Digest of the layout of the saved state.
    #[must_use]
    pub const fn schema_digest(&self) -> u64 {
        self.system.state().schema_digest()
    }

    /// Cold-boot media, firmware, durable and hardware identity values captured
    /// at power-on for building a movie manifest.
    #[must_use]
    pub const fn manifest_data(&self) -> &LynxManifestData {
        &self.manifest
    }

    /// The notice that cartridge storage is no longer written, once per session.
    pub fn take_save_notice(&mut self) -> Option<top_host_api::Effect> {
        if self.detach_told
            || !self.detached
            || (self.system.lynx_eeprom_bytes().is_none()
                && self.system.lynx_nvram_bytes().is_empty())
        {
            return None;
        }
        self.detach_told = true;
        Some(crate::save_notice::detached(self.cut()))
    }

    /// Borrow physical DRAM at a confirmed cut. Private run-ahead restores the
    /// retained machine before returning to the caller.
    #[must_use]
    pub(crate) fn confirmed_lynx_ram(&self) -> Option<&[u8]> {
        (!self.speculative && self.capture.is_none() && !self.incomplete)
            .then(|| self.system.lynx_ram())
    }

    #[must_use]
    pub const fn ticks_per_second() -> NonZeroU64 {
        HZ
    }

    #[must_use]
    pub const fn fixed_field_ticks(&self) -> u64 {
        self.period
    }

    pub fn take_field_cadence(&mut self) -> Option<(u64, bool)> {
        self.cadence.take()
    }

    #[must_use]
    pub const fn digests(&self) -> Option<FrameDigests> {
        self.digests
    }

    #[must_use]
    pub fn retained_picture(&self) -> Option<FrameRef<'_>> {
        self.picture.frame()
    }

    #[must_use]
    pub const fn save_warnings(&self) -> [Option<SaveWarning>; 2] {
        self.save_warnings
    }

    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<IntegrityClaim> {
        self.gate.active_claim()
    }

    #[must_use]
    pub const fn outside_writes(&self) -> u64 {
        self.gate.outside_writes
    }

    /// # Errors
    /// Refuses active cheats, HLE boot, a non-cold boot or machine-altering options.
    pub fn enter_integrity_claim(&mut self, claim: IntegrityClaim) -> Result<(), DebugError> {
        if self.system.lynx_hle_active() {
            return Err(DebugError::IntegrityOption(CLAIM_HLE));
        }
        if !self.patches.is_empty() {
            return Err(DebugError::IntegrityOption(CLAIM_CHEATS));
        }
        self.gate.check_entry(self.cut().edge)?;
        if self.debugger.is_some()
            || self.informed
            || self.prediction.is_some()
            || self.memory_tools.has_freezes()
        {
            return Err(DebugError::Refused);
        }
        check_stock(&self.system, self.verified_cart, self.model_compatible)
            .map_err(|_| DebugError::Refused)?;
        crate::execution::check_session(self, claim)?;
        self.memory_tools.on_enter_claim();
        self.gate.enter(claim);
        self.disable_rewind();
        Ok(())
    }

    /// Leave the active claim. A new claim requires a clean boot.
    pub fn leave_integrity_claim(&mut self) {
        self.gate.leave();
    }

    /// # Errors
    /// Refuses informed overlays under any integrity claim.
    pub fn set_informed_overlays(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            self.allow_mutation()?;
            self.gate.invalidate_cold_boot();
        }
        self.informed = enabled;
        Ok(())
    }

    /// # Errors
    /// Refuses claims or any patch outside the actual board.
    pub fn set_patches(&mut self, patches: top_cheats::Patches) -> Result<(), DebugError> {
        self.allow_mutation()?;
        if self.capture.is_some() {
            return Err(DebugError::Refused);
        }
        patches
            .validate_for(top_cheats::System::Lynx)
            .map_err(|_| DebugError::InvalidTarget)?;
        if !patches.rom_is_empty() || !self.patches.rom_is_empty() {
            let writes: Vec<_> = patches.lynx_rom_writes().collect();
            if !self.system.lynx_patch_rom(&writes) {
                return Err(DebugError::InvalidTarget);
            }
        }
        if !patches.is_empty() {
            self.gate.record_outside_write();
        }
        self.patches = patches;
        Ok(())
    }

    /// The enabled cheat patches.
    #[must_use]
    pub const fn cheats(&self) -> &top_cheats::Patches {
        &self.patches
    }

    /// Install a hash-bound index entry, validating it against the live cartridge.
    ///
    /// # Errors
    /// Refuses a foreign or malformed entry, claims and out-of-bank addresses.
    pub fn set_index_cheats(
        &mut self,
        entry: &top_cheats::IndexEntry<'_>,
    ) -> Result<(), DebugError> {
        self.allow_mutation()?;
        let patches =
            top_cheats::admit_index_entry(top_cheats::System::Lynx, &self.image_sha1, entry)
                .map_err(|_| DebugError::InvalidTarget)?;
        self.set_patches(top_cheats::Patches::from_patches(patches))
    }

    /// # Errors
    /// Refuses speculative run-ahead under claims or while debug is attached.
    pub fn set_run_ahead(&mut self, depth: Option<NonZeroU8>) -> Result<(), DebugError> {
        if depth.is_some() {
            self.allow_mutation()?;
            if self.debugger.is_some() {
                return Err(DebugError::Refused);
            }
        }
        self.prediction = depth.map(|depth| (depth, Box::new(self.system.slot())));
        self.picture.invalidate();
        Ok(())
    }

    pub fn set_presentation(&mut self, options: LynxPresentation) {
        if options != self.presentation {
            self.presentation = options;
            self.picture.invalidate();
        }
    }

    #[must_use]
    pub const fn presentation(&self) -> LynxPresentation {
        self.presentation
    }

    fn allow_mutation(&self) -> Result<(), DebugError> {
        self.gate.check().map_err(|_| DebugError::Refused)
    }

    fn restore_rate(&mut self) {
        self.candidate = None;
        self.cadence = None;
        if let Some(period) = self.system.lynx_steady_field_ticks() {
            self.period = period;
        }
    }

    fn measure(&mut self, info: FieldInfo) {
        let ticks = info.end.edge - info.start.edge;
        self.cadence = Some((ticks, info.aligned && info.complete));
        let next = self.system.lynx_steady_field_ticks().filter(|period| {
            info.aligned && info.complete && ticks < FIELD_MAX && ticks == *period
        });
        if let Some(period) = next.filter(|period| Some(*period) == self.candidate) {
            self.period = period;
        }
        self.candidate = next;
    }

    fn project(info: av::FieldInfo) -> FieldInfo {
        FieldInfo {
            index: info.index,
            start: top_host_api::Time::lynx(info.start),
            end: top_host_api::Time::lynx(info.end),
            parity: info.parity,
            aligned: info.aligned,
            start_cut: info.start_cut,
            complete: info.complete,
            standard: info.standard,
            aperture: info.aperture,
        }
    }

    fn submit(&mut self, at: top_host_api::Time, input: LynxInput) -> Result<(), EventError> {
        self.system
            .submit_lynx(at, input)
            .map_err(|error| match error {
                SubmitError::Past => EventError::Past,
                SubmitError::Full => EventError::Full,
                SubmitError::Invalid => EventError::Unsupported,
            })
    }

    fn open_capture(&mut self) -> Capture {
        if !self.patches.ram_is_empty() {
            self.guest_ram_origin = None;
            let guest = self.debugger.as_mut().map(|debugger| &mut debugger.obs);
            apply_ram_with_guest(&mut self.system, &self.patches, guest);
        }
        Capture {
            field: self.system.lynx_field(),
            prefix: None,
            pcm: {
                let mut pcm = core::mem::take(&mut self.states.pcm);
                pcm.frames.clear();
                pcm.first = self.system.lynx_pcm_index();
                pcm
            },
            opening_pixel: self.system.lynx_lcd().pixel(),
        }
    }

    fn run_interval(&mut self) -> Result<FieldInfo, top_host_api::StopReason> {
        let mut capture = self.capture.take().unwrap_or_else(|| self.open_capture());
        let target = capture.field.target;
        let mut writer = self.arena.writer();
        if let Some(prefix) = capture.prefix {
            writer.resume(prefix);
        }
        let stop = if let Some(debugger) = &mut self.debugger
            && debugger.obs.is_active()
        {
            debug::run(
                &mut self.system,
                debugger,
                &self.symbols,
                target,
                &mut self.states,
                &mut writer,
                &mut capture.pcm,
            )
        } else {
            match self.system.run_lynx_with_av(
                target,
                &mut self.states.recovery,
                &mut writer,
                &mut capture.pcm,
            ) {
                top_core::RunOutcome::Reached(cut) if cut == target => None,
                _ => Some(stopped(self.system.cut(), target)),
            }
        };
        if let Some(stop) = stop {
            capture.prefix = Some(writer.prefix());
            self.capture = Some(capture);
            return Err(stop);
        }
        let mut field = self
            .system
            .finish_lynx_field(capture.field, writer)
            .expect("runner reached the selected Lynx cut");
        field.info.complete &= !core::mem::take(&mut self.incomplete);
        let info = Self::project(field.info);
        if let Some(debugger) = &mut self.debugger {
            debugger.obs.finish_event_frame(info.index, info.end);
        }
        let aud1 = av::audio_digest(capture.pcm.first, &capture.pcm.frames);
        self.digests = field
            .digest()
            .zip(aud1)
            .map(|(vid2, aud1)| FrameDigests { vid2, aud1 });
        self.picture.render(
            &field,
            info,
            capture.opening_pixel,
            self.presentation,
            display_flags(&self.system),
        );
        self.states.pcm = capture.pcm;
        Ok(info)
    }

    fn after_restore(&mut self) {
        self.guest_ram_origin = None;
        self.capture = None;
        self.incomplete = false;
        self.speculative = false;
        self.digests = None;
        self.picture.invalidate();
        let cut = self.cut();
        if let Some(debugger) = &mut self.debugger {
            debugger.invalidate_history();
            debugger.obs.on_timeline_change(cut);
        }
        self.memory_tools.on_timeline_change();
        self.gate.invalidate_cold_boot();
        self.restore_rate();
    }
}

fn apply_ram(system: &mut System<Lynx>, patches: &top_cheats::Patches) {
    if !patches.ram_is_empty() {
        apply_ram_with_guest(system, patches, None);
    }
}

fn apply_ram_with_guest(
    system: &mut System<Lynx>,
    patches: &top_cheats::Patches,
    guest: Option<&mut debug::Mux>,
) {
    top_cheats::apply_ram(
        top_cheats::System::Lynx,
        patches,
        &mut Dram { system, guest },
    );
}

fn display_flags(system: &System<Lynx>) -> (bool, bool) {
    (
        system.lynx_lcd().flipped(),
        system.lynx_config().model == LynxModel::LynxII,
    )
}

fn check_stock(
    system: &System<Lynx>,
    verified_cart: bool,
    model_compatible: bool,
) -> Result<(), LynxLaunchError> {
    if !verified_cart
        || !model_compatible
        || !system.lynx_stock_boot()
        || system.lynx_config().seed != LynxConfig::default().seed
    {
        return Err(LynxLaunchError::Integrity(DebugError::Refused));
    }
    Ok(())
}

const fn core_claim(claim: IntegrityClaim) -> LynxClaim {
    match claim {
        IntegrityClaim::Hardcore => LynxClaim::Hardcore,
        IntegrityClaim::Ranked => LynxClaim::Ranked,
        IntegrityClaim::Verify => LynxClaim::Verify,
    }
}

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

const fn fps(period: u64) -> Ratio {
    let (mut a, mut b) = (HZ.get(), period);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    ratio(HZ.get() / a, period / a)
}

struct Dram<'a> {
    system: &'a mut System<Lynx>,
    guest: Option<&'a mut debug::Mux>,
}

impl top_cheats::Memory for Dram<'_> {
    fn write_byte(&mut self, address: u32, value: u8) {
        let address = u16::try_from(address).expect("validated physical DRAM");
        self.system.lynx_write_dram(address, value);
        if let Some(guest) = &mut self.guest {
            guest.guest_external_write(address);
        }
    }
}

const CAPS: SessionCaps = SessionCaps {
    probe: true,
    layers: false,
    timestamped_input: true,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

impl LynxSession {
    /// An event from the player or from a movie, once its source is admitted.
    fn accept_event(&mut self, event: HostEvent) -> Result<(), EventError> {
        let cut = self.cut();
        let at = event.at.unwrap_or(cut);
        match event.kind {
            HostEventKind::Pad { port: 0, buttons } => {
                // Follow-flip samples the guest controls at the same exclusive
                // cut that admits the edge. Stamping it ahead would use stale
                // hardware state if the guest writes either control meanwhile.
                if self.presentation.follow_flip && at.edge > cut.edge {
                    return Err(EventError::Unsupported);
                }
                let (buttons, pause) = self.presentation.pad(
                    buttons,
                    self.system.lynx_lcd().flipped(),
                    self.system.lynx_left_hand(),
                );
                let input = LynxInput::Pad { buttons, pause };
                self.submit(at, input)?;
                Ok(())
            }
            HostEventKind::Reset(kind) if at == cut => self.power_on(kind),
            HostEventKind::Option { key, value } if at == cut => {
                let mut options = self.presentation;
                match key.as_str() {
                    "lynx.rotation" => {
                        options.rotation = if value == "auto" {
                            self.default_rotation
                        } else {
                            parse_rotation(&value).ok_or(EventError::Unsupported)?
                        };
                    }
                    "lynx.lcd.ghosting" => options.ghosting = parse_toggle(&value)?,
                    "lynx.lcd.follow_flip" => options.follow_flip = parse_toggle(&value)?,
                    "lynx.lcd.backlight" => options.backlight = parse_toggle(&value)?,
                    "lynx.lcd.dac_profile" => {
                        if value != "linear" {
                            return Err(EventError::Unsupported);
                        }
                    }
                    _ => return Err(EventError::Unsupported),
                }
                self.set_presentation(options);
                Ok(())
            }
            _ => Err(EventError::Unsupported),
        }
    }

    /// The power switch, for the player or for a movie.
    fn power_on(&mut self, kind: ResetKind) -> Result<(), EventError> {
        if kind != ResetKind::PowerOn {
            return Err(EventError::Unsupported);
        }
        if self.speculative {
            return Err(EventError::Refused);
        }
        self.system.lynx_reset();
        self.clear_rewind();
        self.after_restore();
        self.guest_ram_origin = Some(self.cut());
        let loaded = self.system.lynx_bll_dram_range();
        if let Some(debugger) = &mut self.debugger {
            debugger.obs.guest_power_on(loaded);
        }
        self.incomplete = false;
        Ok(())
    }
}

impl VerifyGate for LynxSession {
    fn enter_verify(&mut self) -> Result<VerifyHold, DebugError> {
        check_vacant(self.active_integrity_claim())?;
        self.enter_integrity_claim(IntegrityClaim::Verify)?;
        Ok(VerifyHold::mint())
    }

    fn feed_verified(&mut self, _: &VerifyHold, event: HostEvent) -> Result<(), EventError> {
        check_fed(self.active_integrity_claim())?;
        match event.kind {
            HostEventKind::PortDevice { port, device } => {
                PortSet::set_device(self, port, device).map_err(port_error)
            }
            _ => self.accept_event(event),
        }
    }

    fn leave_verify(&mut self, _: VerifyHold) {
        self.leave_integrity_claim();
    }

    fn holds_verify(&self) -> bool {
        self.active_integrity_claim() == Some(IntegrityClaim::Verify)
    }
}

impl CoreSession for LynxSession {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        Some(top_host_api::ExecutionReport::EXACT)
    }

    fn info(&self) -> &CoreInfo {
        &self.info
    }
    fn caps(&self) -> &SessionCaps {
        &CAPS
    }
    fn av_info(&self) -> AvInfo {
        let (width, height) = self.presentation.size();
        AvInfo {
            width,
            height,
            max_width: 160,
            max_height: 160,
            aspect: ratio(u64::from(width) / 2, u64::from(height) / 2),
            fps: fps(self.period),
            sample_rate: PCM_RATE,
        }
    }
    fn options(&mut self) -> &mut dyn OptionSet {
        self
    }
    fn ports(&mut self) -> &mut dyn PortSet {
        self
    }
    fn media(&mut self) -> Option<&mut dyn MediaControl> {
        None
    }
    fn memory(&self) -> &dyn MemoryMap {
        self
    }
    fn levels(&self) -> Option<&[Level]> {
        None
    }

    fn push_event(&mut self, event: HostEvent) -> Result<(), EventError> {
        check_live_event(self.active_integrity_claim(), &event.kind, &[])?;
        self.accept_event(event)
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        self.digests = None;
        self.cadence = None;
        if ctl.phase == ExecutionPhase::Retained && self.pause.take_debug_pause() {
            let cut = self.cut();
            return RunOutcome::Stopped(stopped(cut, cut));
        }
        if ctl.phase == ExecutionPhase::Speculative {
            if self.allow_mutation().is_err() || self.debugger.is_some() {
                let cut = self.cut();
                return RunOutcome::Stopped(stopped(cut, cut));
            }
            self.speculative = true;
            self.picture.invalidate_history();
        }
        if self.prediction.is_some() {
            self.picture.invalidate_history();
        }
        let info = match self.run_interval() {
            Ok(info) => info,
            Err(stop) => return RunOutcome::Stopped(stop),
        };
        self.measure(info);
        if ctl.phase == ExecutionPhase::Retained
            && !self.speculative
            && !self.detached
            && self.active_integrity_claim() != Some(IntegrityClaim::Verify)
        {
            self.saves.stage(&mut self.system);
        }
        let monitor = self
            .debugger
            .as_mut()
            .and_then(|debugger| debugger.obs.audio.as_deref_mut());
        if ctl.audio && !self.states.pcm.frames.is_empty() {
            let pcm = &self.states.pcm;
            let remix = monitor
                .as_deref()
                .and_then(|audio| audio.remix(pcm.first, pcm.frames.len()));
            out.audio.push(PcmBatch {
                first: pcm.first,
                rate: PCM_RATE,
                frames: remix.as_deref().unwrap_or(&pcm.frames),
            });
        }
        if let Some(monitor) = monitor {
            monitor.frame_done();
        }
        if ctl.phase == ExecutionPhase::Retained
            && !self.speculative
            && self.allow_mutation().is_ok()
        {
            self.reassert_freezes();
        }
        if ctl.video
            && ctl.phase == ExecutionPhase::Retained
            && !self.speculative
            && self.prediction.is_some()
        {
            self.predict_picture(info);
        }
        if ctl.phase == ExecutionPhase::Retained
            && let Some(stop) = self.finish_field_stops(info.index, info.end)
        {
            return RunOutcome::Stopped(stop);
        }
        if ctl.video {
            out.video = self
                .picture
                .frame()
                .map_or(VideoOut::None, VideoOut::Software);
        }
        RunOutcome::FrameDone
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        sink.write(&self.save_bytes(ctx)?)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        self.allow_mutation().map_err(|_| StateError::Refused)?;
        let StateSource::Bytes(bytes) = src else {
            return Err(StateError::Unsupported);
        };
        self.load_bytes(ctx, bytes)
    }

    fn release_state(&mut self, _: StateToken) {}

    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        check_live(self.active_integrity_claim())?;
        self.power_on(kind)
    }

    fn integrity(&self) -> IntegrityReport {
        let mut enhancements = vec![EnhancementClass::FinalPresentation];
        if self.system.lynx_bll_active()
            || self.system.lynx_hle_active()
            || !self.patches.is_empty()
            || self.outside_writes() != 0
        {
            enhancements.push(EnhancementClass::MachineAltering);
        }
        if self.informed
            || self
                .lynx_collectors()
                .contains(crate::LynxCollectorFlags::AUDIO_PANEL)
        {
            enhancements.push(EnhancementClass::InformedPresentation);
        }
        let mut options: Vec<_> = OPTION_KEYS
            .iter()
            .filter_map(|&key| self.value(key).map(|value| (key.into(), value.into())))
            .collect();
        options.push((
            "lynx.lcd.dac_revision".into(),
            alloc::format!("{LYNX_DAC_REVISION}"),
        ));
        IntegrityReport {
            options,
            hacks: if self.system.lynx_bll_active() {
                vec!["HACK-0029".into()]
            } else {
                Vec::new()
            },
            enhancements,
        }
    }

    fn take_guest_diagnostics(&mut self) -> Vec<top_host_api::guest::GuestDiagnostic> {
        self.debugger
            .as_mut()
            .map_or_else(Vec::new, |debugger| debugger.obs.take_guest())
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        self.gate.check().ok()?;
        Some(self)
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

pub(crate) fn parse_rotation(value: &str) -> Option<Rotation> {
    match value {
        "none" => Some(Rotation::None),
        "cw90" => Some(Rotation::Cw90),
        "ccw90" => Some(Rotation::Ccw90),
        _ => None,
    }
}

fn parse_toggle(value: &str) -> Result<bool, EventError> {
    match value {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err(EventError::Unsupported),
    }
}

const fn toggle(enabled: bool) -> &'static str {
    if enabled { "on" } else { "off" }
}

const OPTION_KEYS: [&str; 5] = [
    LYNX_HLE_BOOT_KEY,
    "lynx.rotation",
    "lynx.lcd.ghosting",
    "lynx.lcd.follow_flip",
    "lynx.lcd.backlight",
];

fn option_schema() -> Vec<OptionDef> {
    let switches = [("off", "Off"), ("on", "On")];
    let rotation = [
        ("none", "Landscape"),
        ("cw90", "Clockwise"),
        ("ccw90", "Counterclockwise"),
    ];
    let mut rows = vec![OptionDef {
        key: LYNX_HLE_BOOT_KEY.into(),
        label: "HLE boot".into(),
        description: "Boot cartridges without a stock 512-byte Atari Lynx boot ROM by initializing Mikey and loading the cartridge directory entry directly. Off by default. Refused under Hardcore, Ranked and Verify.".into(),
        category: Some("general".into()),
        values: switches
            .iter()
            .map(|&(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: "off".into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::MachineAltering),
    }];
    rows.extend(
        [
            (OPTION_KEYS[1], "Display rotation", &rotation[..], "none"),
            (OPTION_KEYS[2], "LCD ghosting", &switches[..], "off"),
            (OPTION_KEYS[3], "Follow the flip", &switches[..], "off"),
            (OPTION_KEYS[4], "Lynx II backlight", &switches[..], "on"),
        ]
        .into_iter()
        .map(|(key, label, values, default)| OptionDef {
            key: key.into(),
            label: label.into(),
            description: String::new(),
            category: None,
            values: values
                .iter()
                .map(|&(key, label)| OptionValue {
                    key: key.into(),
                    label: label.into(),
                })
                .collect(),
            default: default.into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::FinalPresentation),
        }),
    );
    rows
}

impl OptionSet for LynxSession {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }
    fn schema(&self) -> &[OptionDef] {
        &self.states.options
    }
    fn value(&self, key: &str) -> Option<&str> {
        Some(match key {
            LYNX_HLE_BOOT_KEY => toggle(self.system.lynx_hle_active()),
            "lynx.rotation" => match self.presentation.rotation {
                Rotation::None => "none",
                Rotation::Cw90 => "cw90",
                Rotation::Ccw90 => "ccw90",
            },
            "lynx.lcd.ghosting" => toggle(self.presentation.ghosting),
            "lynx.lcd.follow_flip" => toggle(self.presentation.follow_flip),
            "lynx.lcd.backlight" => toggle(self.presentation.backlight),
            _ => return None,
        })
    }
}

impl PortSet for LynxSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port == 0 { &self.states.ports } else { &[] }
    }
    fn device(&self, port: u32) -> Option<u32> {
        (port == 0).then_some(JOYPAD)
    }
    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if port == 0 && device == JOYPAD {
            Ok(())
        } else {
            Err(ControlError::Unsupported)
        }
    }
}

const DRAM: &[MemoryDescriptor] = &[MemoryDescriptor {
    space: AddressSpace(0),
    start: 0,
    len: 65536,
    read_only: true,
    big_endian: false,
}];

impl MemoryMap for LynxSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        DRAM
    }
    fn view(&self, region: usize) -> Option<&[u8]> {
        (region == 0).then(|| self.system.lynx_ram())
    }
}
