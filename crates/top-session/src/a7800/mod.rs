// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 host session (ADR-0038). Board receipts govern publication
//! and only confirmed retained fields can advance the durable writer.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::{NonZeroU8, NonZeroU64};
use sha2::{Digest, Sha256};
use top_core::{
    System, Time,
    a7800::{
        A7800, A7800Ext, A7800StateExt, A7800TimingProfile, Config, DebugRun, HscMedia, Input,
        RunError, Stop, bupchip::BupChip, cartridge_battery_key,
    },
    cartridge::a7800::{BoardConfig, Conflicts, Controller, Region, Resolution},
};
use top_host_api::{
    AddressSpace, AvInfo, CoreInfo, CoreSession, DebugError, EnhancementClass, EventError,
    ExecutionPhase, FieldInfo, FrameOutputs, HostEvent, HostEventKind, IntegrityReport, LayerTap,
    Level, MediaControl, MemoryDescriptor, MemoryMap, OptionDef, OptionSet, PcmBatch, PortDevice,
    PortSet, Probe, ResetKind, RunControl, RunOutcome, SessionCaps, StateContext, StateError,
    StateSink, StateSource, StateToken, VideoOut,
};

use crate::{
    FrameDigests, IntegrityClaim, PauseHandle, VerifyGate, VerifyHold,
    verify::{check_fed, check_live, check_live_event, check_vacant, port_error},
};
use durable::Battery;
use presentation::{Capture, Picture, field_info, ratio};

mod claims;
pub mod debug;
mod durable;
mod input;
mod options;
mod presentation;
mod state;
#[cfg(test)]
mod tests;

pub use claims::A7800ClaimIdentity;
pub use durable::{battery_filename, eeprom_filename, hsc_filename};
pub use options::{
    A7800_PORT_KEYS, ARTIFACT_KEY, CROP_KEY, PALETTE_KEY, RUN_AHEAD_KEY, a7800_controller_choice,
};
pub use presentation::{A7800Artifact, Crop, Presentation};
pub use state::A7800Checkpoint;

pub const FRAME_CUT: u8 = 3;
/// Cold launch choice for games in the Atari 2600 library.
pub const HARDWARE_KEY: &str = "a2600_hardware";
const _: () = assert!(FRAME_CUT as u16 == top_core::a7800::FRAME_CUT_REVISION);

const CAPABILITIES: SessionCaps = SessionCaps {
    probe: true,
    layers: false,
    timestamped_input: true,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

#[derive(Clone, Copy, Debug)]
pub struct PowerOn {
    pub seed: u64,
    pub difficulty_a: [bool; 2],
}

impl Default for PowerOn {
    fn default() -> Self {
        Self {
            seed: Config::default().seed,
            difficulty_a: [false; 2],
        }
    }
}

#[derive(Debug)]
pub enum LaunchError {
    Board(top_core::a7800::PowerOnError),
    Patches(top_cheats::DecodeError),
    Compatibility(&'static str),
}

impl core::fmt::Display for LaunchError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Board(error) => error.fmt(f),
            Self::Patches(error) => error.fmt(f),
            Self::Compatibility(reason) => f.write_str(reason),
        }
    }
}
impl core::error::Error for LaunchError {}

/// The 7800's console switches: the three momentary buttons as held, and the
/// two difficulty switches, true in position A, left then right.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ConsoleState {
    pub reset: bool,
    pub select: bool,
    pub pause: bool,
    pub difficulty_a: [bool; 2],
}

/// Which cold path built an [`A7800Session`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A7800ManifestSource {
    Cartridge,
    Compat2600 {
        scheme: top_core::a2600::Scheme,
        forced_standard: bool,
    },
    /// Synthetic test or benchmark fixture (`dma` or `compat`).
    Fixture {
        name: &'static [u8],
        id: [u8; 32],
    },
}

/// Cold-boot facts needed to build an ADR-0042 movie manifest row.
#[derive(Clone, Copy, Debug)]
pub struct A7800ManifestData<'a> {
    pub source: A7800ManifestSource,
    pub config: Config,
    pub payload: &'a [u8],
    pub bios: &'a [u8],
    pub hsc_rom: Option<&'a [u8]>,
    pub battery: Option<&'a [u8]>,
    pub hsc: Option<&'a [u8]>,
    pub eeprom: Option<&'a [u8]>,
    pub bupchip: Option<([u8; 32], u64)>,
}

struct Cold {
    source: A7800ManifestSource,
    config: Config,
    payload: Box<[u8]>,
    bios: Box<[u8]>,
    hsc_rom: Option<Box<[u8]>>,
    initial_battery: Option<Box<[u8]>>,
    initial_hsc: Option<Box<[u8]>>,
    initial_eeprom: Option<Box<[u8]>>,
    bupchip: Option<([u8; 32], u64)>,
    instance: NonZeroU64,
}

pub struct A7800Session {
    system: System<A7800>,
    states: Box<state::States>,
    cold: Option<Cold>,
    content_identity: [u8; 32],
    patches: top_cheats::Patches,
    battery: Option<Battery>,
    eeprom: Option<durable::EepromStore>,
    hsc: Option<durable::HscStore>,
    /// The player was told that a save is detached.
    detach_told: bool,
    capture: Capture,
    prediction_capture: Option<Capture>,
    picture: Picture,
    predicted: Option<Picture>,
    presentation: Presentation,
    options: Vec<OptionDef>,
    ports: [Vec<PortDevice>; 2],
    /// What "From the game" plugs in.
    authored: [Controller; 2],
    run_ahead: Option<NonZeroU8>,
    last_field: Option<FieldInfo>,
    last_stop: Option<RunError>,
    digests: Option<FrameDigests>,
    pause: PauseHandle,
    speculative: bool,
    debugger: Option<Box<debug::Debugger>>,
    integrity_gate: crate::IntegrityGate,
    cartridge_conflicts: Conflicts,
    qualification: claims::Qualification,
    /// Input queued since power-on, which a claim entry must not inherit.
    input_submitted: bool,
    ranked_peer: Option<A7800ClaimIdentity>,
    info: CoreInfo,
}

impl A7800Session {
    /// Launch stripped, resolved content with the stock region BIOS. ROM
    /// patches are physical offsets and applied in order before power-on.
    ///
    /// # Errors
    /// Refuses missing or invalid firmware, unsupported boards, mismatched
    /// battery geometry and patches outside the resolved content.
    pub fn boot(
        resolved: &Resolution<'_>,
        power: PowerOn,
        bios: Option<&[u8]>,
        battery: Option<&[u8]>,
        patches: top_cheats::Patches,
        instance: NonZeroU64,
    ) -> Result<Self, LaunchError> {
        Self::boot_with_hsc(
            resolved,
            power,
            bios,
            battery,
            HscMedia::default(),
            patches,
            instance,
        )
    }

    /// Launch with resolved HSC firmware and the profile's initial SRAM image.
    ///
    /// # Errors
    /// Refuses invalid firmware, board or save geometry, and invalid patches.
    pub fn boot_with_hsc(
        resolved: &Resolution<'_>,
        power: PowerOn,
        bios: Option<&[u8]>,
        battery: Option<&[u8]>,
        hsc: HscMedia<'_>,
        patches: top_cheats::Patches,
        instance: NonZeroU64,
    ) -> Result<Self, LaunchError> {
        Self::boot_with_saves(
            resolved,
            power,
            bios,
            battery,
            top_core::a7800::SaveMedia {
                hsc,
                ..top_core::a7800::SaveMedia::default()
            },
            patches,
            instance,
        )
    }

    /// Launch with separate cartridge, HSC and controller save images.
    ///
    /// # Errors
    /// Refuses invalid firmware, board or save geometry, and invalid patches.
    pub fn boot_with_saves(
        resolved: &Resolution<'_>,
        power: PowerOn,
        bios: Option<&[u8]>,
        battery: Option<&[u8]>,
        media: top_core::a7800::SaveMedia<'_>,
        patches: top_cheats::Patches,
        instance: NonZeroU64,
    ) -> Result<Self, LaunchError> {
        patches
            .validate_for(top_cheats::System::Atari7800)
            .map_err(LaunchError::Patches)?;
        let config = Config {
            cartridge: *resolved.board(),
            seed: power.seed,
            left_difficulty_a: power.difficulty_a[0],
            right_difficulty_a: power.difficulty_a[1],
        };
        let key = cartridge_battery_key(config.cartridge, resolved.image.payload);
        let mut payload: Box<[u8]> = Box::from(resolved.image.payload);
        for &(offset, value, _) in patches.rom_bytes() {
            *payload
                .get_mut(offset as usize)
                .ok_or(LaunchError::Patches(top_cheats::DecodeError::OutOfRange(
                    "the installed Atari 7800 cartridge",
                )))? = value;
        }
        let system = System::a7800_power_on_with_saves(
            config,
            &payload,
            bios.as_slice(),
            instance,
            battery,
            media,
        )
        .map_err(LaunchError::Board)?;
        let mut hash = Sha256::new();
        hash.update(b"A780 session content v1");
        hash.update(resolved.identity.bytes.to_le_bytes());
        hash.update(resolved.identity.sha256);
        for &(offset, byte, _) in patches.rom_bytes() {
            hash.update(offset.to_le_bytes());
            hash.update([byte]);
        }
        if let Some(music) = media.bupchip {
            hash.update(music.identity().0);
        }
        let cold = Cold {
            source: A7800ManifestSource::Cartridge,
            config,
            payload,
            bios: Box::from(bios.unwrap_or_default()),
            hsc_rom: media.hsc.rom.map(Box::from),
            initial_battery: system.a7800_cartridge_battery().map(Box::from),
            initial_hsc: system.a7800_hsc_sram().map(Box::from),
            initial_eeprom: system.a7800_eeprom().map(Box::from),
            bupchip: media.bupchip.map(top_core::a7800::bupchip::Music::identity),
            instance,
        };
        let mut session = Self::from_system(system, hash.finalize().into());
        session.qualification = claims::Qualification {
            catalogued: resolved.is_catalogued_game(),
            forced_standard: resolved.forced_region(),
            stock_seed: claims::Qualification::stock_seed(power.seed),
        };
        session.cold = Some(cold);
        session.patches = patches;
        session.cartridge_conflicts = resolved.conflicts;
        session.battery = key
            .zip(session.system.a7800_cartridge_battery())
            .map(|(key, bytes)| Battery::new(key, bytes));
        session.hsc = session.system.a7800_hsc_sram().map(durable::HscStore::new);
        Ok(session)
    }

    /// Play a resolved Atari 2600 cartridge using the Atari 7800's stock BIOS.
    ///
    /// # Errors
    /// Refuses a TV standard, controller or cartridge scheme unavailable on
    /// the compatibility board, and invalid firmware, cartridge or EEPROM media.
    pub fn boot_2600_cart(
        settings: crate::A2600Settings,
        payload: &[u8],
        bios: &[u8],
        eeprom: Option<&[u8]>,
        catalogued: bool,
        instance: NonZeroU64,
    ) -> Result<Self, LaunchError> {
        let config = Self::compatibility_config(settings)?;
        let scheme = settings.config.scheme;
        let system =
            System::a7800_power_on_2600_cart(config, scheme, payload, &[bios], instance, eeprom)
                .map_err(LaunchError::Board)?;
        let initial_eeprom = system.a7800_eeprom().map(Box::from);
        let mut session = Self::from_system(system, Sha256::digest(payload).into());
        session.cold = Some(Cold {
            source: A7800ManifestSource::Compat2600 {
                scheme,
                forced_standard: settings.forced_standard,
            },
            config,
            payload: payload.into(),
            bios: bios.into(),
            hsc_rom: None,
            initial_battery: None,
            initial_hsc: None,
            initial_eeprom,
            bupchip: None,
            instance,
        });
        session.qualification = claims::Qualification {
            catalogued: catalogued && !settings.patched_rom,
            forced_standard: settings.forced_standard,
            stock_seed: claims::Qualification::stock_seed(settings.config.seed),
        };
        Ok(session)
    }

    /// The stock 7800 console region for a 2600 cartridge's television standard.
    ///
    /// # Errors
    /// The available BIOS profiles cover NTSC and PAL.
    pub fn compatibility_region(
        standard: top_core::av::VideoStandard,
    ) -> Result<Region, LaunchError> {
        match standard {
            top_core::av::VideoStandard::Ntsc => Ok(Region::Ntsc),
            top_core::av::VideoStandard::Pal => Ok(Region::Pal),
            top_core::av::VideoStandard::Secam | top_core::av::VideoStandard::PalM => Err(
                LaunchError::Compatibility("Hardware 7800 needs an NTSC or PAL console profile."),
            ),
        }
    }

    fn compatibility_config(settings: crate::A2600Settings) -> Result<Config, LaunchError> {
        use top_core::a2600::Controller as A26;
        let mut controllers = [Controller::None; 2];
        for (port, device) in controllers.iter_mut().zip(settings.config.controllers) {
            *port = match device {
                A26::Disconnected => Controller::None,
                A26::Joystick => Controller::Joystick,
                A26::LightGun => Controller::LightGun,
                A26::Paddles => Controller::Paddles,
                A26::Driving => Controller::Driving,
                A26::Keypad => Controller::Keypad,
                A26::Trackball => Controller::Trackball,
                A26::AtariMouse => Controller::StMouse,
                A26::AmigaMouse => Controller::AmigaMouse,
                A26::SaveKey | A26::AtariVox => Controller::AtariVox,
                _ => {
                    return Err(LaunchError::Compatibility(
                        "The selected Atari 2600 controller is unavailable on Hardware 7800.",
                    ));
                }
            };
        }
        let config = settings.config;
        Ok(Config {
            cartridge: BoardConfig {
                region: Self::compatibility_region(config.standard)?,
                controllers,
                ..BoardConfig::default()
            },
            seed: config.seed,
            left_difficulty_a: config.left_difficulty_a,
            right_difficulty_a: config.right_difficulty_a,
        })
    }

    fn from_system(system: System<A7800>, content_identity: [u8; 32]) -> Self {
        let options = options::schema();
        let eeprom = system.a7800_eeprom().map(durable::EepromStore::new);
        let ports = input::choices(system.a7800_eeprom().is_some());
        let authored = system.a7800_cartridge().configuration().controllers;
        let states = Box::new(state::States::new(&system));
        Self {
            system,
            states,
            content_identity,
            options,
            ports,
            authored,
            cold: None,
            patches: top_cheats::Patches::new(),
            battery: None,
            eeprom,
            hsc: None,
            detach_told: false,
            capture: Capture::new(),
            prediction_capture: None,
            picture: Picture::default(),
            predicted: None,
            presentation: Presentation::default(),
            run_ahead: None,
            last_field: None,
            last_stop: None,
            digests: None,
            pause: PauseHandle::default(),
            speculative: false,
            debugger: None,
            integrity_gate: crate::IntegrityGate::default(),
            cartridge_conflicts: Conflicts::default(),
            qualification: claims::Qualification::unqualified(),
            input_submitted: false,
            ranked_peer: None,
            info: CoreInfo {
                name: "Tower of Power Atari 7800".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: "native-a7800".into(),
                systems: vec!["Atari 7800".into()],
                content_types: vec!["a78".into(), "bin".into()],
            },
        }
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    /// The machine's behaviour epoch (ADR-0003 §6.3).
    #[must_use]
    pub const fn behaviour_epoch(&self) -> u32 {
        self.system.behaviour_epoch()
    }

    /// The machine's state schema digest.
    #[must_use]
    pub fn schema_digest(&self) -> u64 {
        self.system.a7800_schema_digest()
    }

    /// Cold-boot facts for an ADR-0042 movie manifest row.
    #[must_use]
    pub fn manifest_data(&self) -> Option<A7800ManifestData<'_>> {
        let cold = self.cold.as_ref()?;
        Some(A7800ManifestData {
            source: cold.source,
            config: cold.config,
            payload: &cold.payload,
            bios: &cold.bios,
            hsc_rom: cold.hsc_rom.as_deref(),
            battery: cold.initial_battery.as_deref(),
            hsc: cold.initial_hsc.as_deref(),
            eeprom: cold.initial_eeprom.as_deref(),
            bupchip: cold.bupchip,
        })
    }

    #[must_use]
    pub fn region(&self) -> A7800TimingProfile {
        self.system.a7800_timebase().profile()
    }

    /// The console switches the board reads at the current cut.
    #[must_use]
    pub fn console_switches(&self) -> ConsoleState {
        let port_b = self.system.a7800_console_switches();
        ConsoleState {
            reset: port_b & 0x01 == 0,
            select: port_b & 0x02 == 0,
            pause: port_b & 0x08 == 0,
            difficulty_a: [port_b & 0x40 != 0, port_b & 0x80 != 0],
        }
    }

    #[must_use]
    pub fn ticks_per_second(&self) -> u64 {
        self.system.a7800_timebase().ticks_per_second()
    }

    /// Whether publication follows the compatibility-mode TIA raster.
    #[must_use]
    pub fn tia_regime(&self) -> bool {
        self.system.a7800_inptctrl() & 3 == 1
    }

    #[must_use]
    pub fn presentation_window(&self) -> (usize, usize, usize, usize) {
        if self.tia_regime() {
            presentation::tia_window(self.region())
        } else {
            self.presentation.window(self.region())
        }
    }

    #[must_use]
    pub fn nominal_maria_field_ticks(&self) -> u64 {
        self.system.a7800_timebase().maria_field()
    }

    #[must_use]
    pub const fn digests(&self) -> Option<FrameDigests> {
        self.digests
    }

    /// Native MARIA spans of the last published interval, including a partial
    /// compatibility hand-off. The intervals retain their original timestamps.
    #[must_use]
    pub fn native_field(&self) -> Option<top_core::av::Field<'_>> {
        self.capture.field()
    }

    /// Indexed PCM of the last published cut, including a partial hand-off.
    #[must_use]
    pub fn native_pcm(&self) -> Option<PcmBatch<'_>> {
        (self.capture.sealed() && !self.capture.pcm.is_empty()).then(|| PcmBatch {
            first: self.capture.first,
            rate: ratio(48_000, 1),
            frames: &self.capture.pcm,
        })
    }

    #[must_use]
    pub const fn last_board_stop(&self) -> Option<RunError> {
        self.last_stop
    }

    pub const fn take_last_field(&mut self) -> Option<FieldInfo> {
        self.last_field.take()
    }

    #[must_use]
    pub fn pause_handle(&self) -> PauseHandle {
        self.pause.clone()
    }

    #[must_use]
    pub fn retained_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.picture.frame(&self.presentation, self.region())
    }

    fn apply_ram(system: &mut System<A7800>, patches: &top_cheats::Patches) {
        for &patch in patches.ram_writes() {
            if let top_cheats::Patch::RamByte { address, value } = patch {
                system.a7800_edit_sram((address - 0x1800) as usize, value);
            }
        }
    }

    /// Replace the enabled RAM cheats, which write the console's SRAM at the
    /// start of every field. ROM patches cannot be installed live: they change
    /// the cartridge image, so the launch's own stay and new ones are dropped,
    /// as are RAM writes outside the SRAM.
    ///
    /// Answers [`top_cheats::Support::NONE`] and changes nothing under an
    /// integrity claim, and for a 2600 cartridge, whose codes name another
    /// console's memory.
    pub fn set_cheats(&mut self, patches: &top_cheats::Patches) -> top_cheats::Support {
        let compatibility = self
            .cold
            .as_ref()
            .is_some_and(|cold| matches!(cold.source, A7800ManifestSource::Compat2600 { .. }));
        if compatibility || self.integrity_gate.check().is_err() {
            return top_cheats::Support::NONE;
        }
        let installed = self
            .patches
            .rom_bytes()
            .iter()
            .map(|&(address, value, compare)| top_cheats::Patch::RomByte {
                address,
                value,
                compare,
            });
        let writes =
            patches.ram_writes().iter().copied().filter(|&patch| {
                top_cheats::validate(top_cheats::System::Atari7800, patch).is_ok()
            });
        let patches = top_cheats::Patches::from_patches(installed.chain(writes));
        if patches != self.patches {
            self.patches = patches;
            self.predicted = None;
            if !self.patches.ram_is_empty() {
                // Cheat changes are recorded as HostEventKind::Cheats (ADR-0042
                // step 11), so they invalidate cold boot without marking the
                // movie tainted as an unrecorded debugger write.
                self.integrity_gate.invalidate_cold_boot();
                if let Some(debugger) = &mut self.debugger {
                    debugger.forget_ram();
                }
            }
        }
        top_cheats::Support {
            rom: false,
            ram: true,
        }
    }

    /// The enabled cheat patches, with the launch's ROM patches.
    #[must_use]
    pub const fn cheats(&self) -> &top_cheats::Patches {
        &self.patches
    }

    /// The controllers "From the game" plugs in: those of the header or the
    /// catalogue, without the player's choice.
    pub fn set_authored_controllers(&mut self, controllers: [Controller; 2]) {
        self.authored = controllers;
    }

    fn power_cycle(&mut self) -> Result<(), EventError> {
        if self.speculative || self.active_integrity_claim().is_some() {
            return Err(EventError::Refused);
        }
        let cold = self.cold.as_mut().ok_or(EventError::Unsupported)?;
        let instance = cold.instance.checked_add(1).ok_or(EventError::Refused)?;
        let system = match cold.source {
            A7800ManifestSource::Compat2600 { scheme, .. } => System::a7800_power_on_2600_cart(
                cold.config,
                scheme,
                &cold.payload,
                &[&cold.bios],
                instance,
                self.system.a7800_eeprom(),
            ),
            A7800ManifestSource::Cartridge => System::a7800_power_on_with_saves(
                cold.config,
                &cold.payload,
                &[&cold.bios],
                instance,
                self.system.a7800_cartridge_battery(),
                top_core::a7800::SaveMedia {
                    hsc: HscMedia {
                        rom: cold.hsc_rom.as_deref(),
                        sram: self.system.a7800_hsc_sram(),
                    },
                    eeprom: self.system.a7800_eeprom(),
                    bupchip: self.system.a7800_bupchip().map(BupChip::music),
                },
            ),
            A7800ManifestSource::Fixture { .. } => {
                return Err(EventError::Unsupported);
            }
        }
        .map_err(|_| EventError::Refused)?;
        cold.instance = instance;
        let plugged = self.system.a7800_controllers();
        self.system = system;
        self.states.power_cycled(&self.system);
        self.input_submitted = false;
        // Power does not unplug a controller. One swapped in since the start
        // goes back, and keeps this boot out of a claim.
        for (port, controller) in (0..).zip(plugged) {
            if self.system.a7800_controllers()[usize::from(port)] != controller {
                self.system
                    .a7800_submit_input(Time::a7800(1), Input::Attach { port, controller })
                    .map_err(|_| EventError::Refused)?;
                self.input_submitted = true;
            }
        }
        self.picture = Picture::default();
        self.after_restore();
        if let Some(debugger) = &mut self.debugger {
            debugger.power_cycled(self.patches.is_empty());
        }
        Ok(())
    }

    fn publish(&mut self, ctl: RunControl, out: &mut FrameOutputs<'_, '_>, info: FieldInfo) {
        if ctl.audio
            && let Some(pcm) = self.native_pcm()
        {
            out.audio.push(PcmBatch {
                frames: self.capture.listening_frames(),
                ..pcm
            });
        }
        if ctl.phase == ExecutionPhase::Retained && !self.speculative {
            self.confirm_battery();
            self.confirm_hsc();
            // A compatibility handoff can end a partial field.
            if self
                .system
                .a7800_boundary()
                .is_some_and(|b| b.reason != top_core::a7800::FrameEnd::Atari2600HandOff)
            {
                self.confirm_eeprom();
            }
        }
        self.picture.stamp(info);
    }

    fn advance_interval(
        &mut self,
        target: Time,
        pixels: bool,
        debug: bool,
    ) -> DebugRun<top_host_api::StopDetail> {
        if debug {
            self.advance_debug(target, pixels)
        } else {
            DebugRun {
                board: self.capture.run(&mut self.system, target, pixels),
                hits: Vec::new(),
            }
        }
    }

    fn run_interval(&mut self, ctl: RunControl, out: &mut FrameOutputs<'_, '_>) -> RunOutcome {
        self.digests = None;
        self.last_field = None;
        self.last_stop = None;
        self.predicted = None;
        let cut = self.cut();
        let debug = self.debug_active();
        // A claim runs confirmed fields only; Verify may also run them as a
        // replay.
        let refused = match self.active_integrity_claim() {
            None => ctl.phase == ExecutionPhase::Speculative && debug,
            Some(claim) => {
                ctl.phase != ExecutionPhase::Retained
                    && !(claim == IntegrityClaim::Verify && ctl.phase == ExecutionPhase::Replay)
            }
        };
        if refused {
            return RunOutcome::Stopped(crate::system::stopped(cut, cut));
        }
        self.speculative |= ctl.phase == ExecutionPhase::Speculative;
        if ctl.phase == ExecutionPhase::Retained && self.pause.take_debug_pause() {
            return RunOutcome::Stopped(crate::system::stopped(cut, cut));
        }
        let Some(target) = self.system.a7800_next_frame_cut() else {
            let error = RunError::Stopped {
                cut,
                reason: Stop::TimeExhausted,
            };
            self.last_stop = Some(error);
            return RunOutcome::Stopped(debug::board_stop(error, cut, cut, false));
        };
        if self.capture.sealed() {
            self.capture.clear();
            if let Some(debugger) = &mut self.debugger {
                debugger.clear_field(cut);
            }
        }
        if !self.capture.started() && !self.capture.incomplete {
            Self::apply_ram(&mut self.system, &self.patches);
            if ctl.phase == ExecutionPhase::Retained {
                self.apply_debug_freezes();
            }
        }
        let run = self.advance_interval(target, true, debug);
        let region = self.region();
        let boundary = self
            .system
            .a7800_boundary()
            .filter(|b| b.end == self.cut().edge && b.end > cut.edge);
        if let Some(boundary) = boundary {
            if ctl.phase == ExecutionPhase::Retained {
                self.apply_debug_freezes();
            }
            let mut info = field_info(boundary, region);
            if let Some(finished) = self.capture.finish(boundary, region) {
                if let Some((codes, source)) = finished.picture {
                    self.picture.codes = codes;
                    self.picture.tia = source == top_core::av::SourceId::Tia;
                    self.picture.render(&self.presentation, region);
                }
                self.digests = Some(finished.digests);
            } else {
                info.complete = false;
            }
            if self.picture.frame(&self.presentation, region).is_none() {
                self.picture.tia = self.tia_regime();
                self.picture.render(&self.presentation, region);
            }
            self.last_field = Some(info);
            self.publish(ctl, out, info);
        }
        self.interval_outcome(ctl, target, boundary.is_some(), run)
    }

    fn interval_outcome(
        &mut self,
        ctl: RunControl,
        target: Time,
        finalized: bool,
        run: DebugRun<top_host_api::StopDetail>,
    ) -> RunOutcome {
        let cut = self.cut();
        let mut stops = debug::project_hits(run.hits);
        let mut step_pending = false;
        if let Some(debugger) = &mut self.debugger {
            if finalized && let Some(stop) = debugger.end_field_step(cut) {
                stops.push(stop);
            }
            step_pending = debugger.observer.step.is_some();
        }
        let board_error = run.board.err();
        if board_error.is_none()
            && stops.is_empty()
            && !(ctl.phase == ExecutionPhase::Retained && self.pause.take_field_pause())
        {
            return RunOutcome::FrameDone;
        }
        self.last_stop = board_error;
        let mut stop = board_error.map_or_else(
            || crate::system::stopped(cut, target),
            |error| debug::board_stop(error, cut, target, finalized),
        );
        stop.field_finalized = finalized;
        stop.stops = stops;
        stop.step_pending = step_pending;
        RunOutcome::Stopped(stop)
    }
}

impl A7800Session {
    /// An event from the player or from a movie, once its source is admitted.
    fn accept_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        match ev.kind {
            HostEventKind::Reset(kind) if ev.at.is_none_or(|at| at == self.cut()) => {
                self.reset(kind)
            }
            HostEventKind::Option { key, value } if ev.at.is_none_or(|at| at == self.cut()) => {
                self.set_option(&key, &value)
            }
            event => self
                .accept_input(ev.at.unwrap_or_else(|| self.cut()), &event)
                .map_err(input::event_error),
        }
    }
}

impl VerifyGate for A7800Session {
    fn enter_verify(&mut self) -> Result<VerifyHold, DebugError> {
        check_vacant(self.active_integrity_claim())?;
        self.enter_integrity_claim(IntegrityClaim::Verify, None)?;
        Ok(VerifyHold::mint())
    }

    fn feed_verified(&mut self, _: &VerifyHold, event: HostEvent) -> Result<(), EventError> {
        check_fed(self.active_integrity_claim())?;
        match event.kind {
            HostEventKind::PortDevice { port, device } => {
                self.plug(port, device).map_err(port_error)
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

impl CoreSession for A7800Session {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        Some(top_host_api::ExecutionReport::EXACT)
    }

    fn info(&self) -> &CoreInfo {
        &self.info
    }
    fn caps(&self) -> &SessionCaps {
        &CAPABILITIES
    }
    fn av_info(&self) -> AvInfo {
        let timebase = self.system.a7800_timebase();
        let (width, height, hz, ticks) = if self.tia_regime() {
            let layout = match self.region() {
                A7800TimingProfile::Ntsc => crate::Layout::Hz60,
                A7800TimingProfile::Pal => crate::Layout::Hz50,
            };
            let (hz, ticks) = timebase.tia_nominal_field_rate();
            (160, usize::from(layout.window().height), hz, ticks)
        } else {
            let (_, _, width, height) = self.presentation.window(self.region());
            let (hz, ticks) = timebase.maria_field_rate();
            (width, height, hz, ticks)
        };
        AvInfo {
            width: u32::try_from(width).unwrap_or_default(),
            height: u32::try_from(height).unwrap_or_default(),
            max_width: 454,
            max_height: 313,
            aspect: self.presentation.aspect(),
            fps: ratio(hz, ticks),
            sample_rate: ratio(48_000, 1),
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
    fn probe(&mut self) -> Option<&mut dyn Probe> {
        Some(self)
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }

    fn push_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        check_live_event(self.active_integrity_claim(), &ev.kind, &A7800_PORT_KEYS)?;
        self.accept_event(ev)
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        let outcome = self.run_interval(ctl, out);
        if ctl.video {
            if outcome == RunOutcome::FrameDone && ctl.phase == ExecutionPhase::Retained {
                self.predict_picture();
            }
            if self.last_field.is_some() {
                let picture = self.predicted.as_ref().unwrap_or(&self.picture);
                out.video = picture
                    .frame(&self.presentation, self.region())
                    .map_or(VideoOut::None, VideoOut::Software);
            }
        }
        outcome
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
        let StateSource::Bytes(bytes) = src else {
            return Err(StateError::Unsupported);
        };
        self.load_bytes(ctx, bytes)
    }

    fn release_state(&mut self, _: StateToken) {}

    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        check_live(self.active_integrity_claim())?;
        match kind {
            ResetKind::PowerOn => self.power_cycle(),
            ResetKind::Soft => Err(EventError::Unsupported),
        }
    }

    fn integrity(&self) -> IntegrityReport {
        let mut report = IntegrityReport::default();
        if let Some(claim) = self.active_integrity_claim() {
            report
                .options
                .push(("a7800_claim".into(), alloc::format!("{claim:?}")));
        }
        if self.capture.audio_mix().is_some() || self.run_ahead.is_some() {
            report
                .enhancements
                .push(EnhancementClass::InformedPresentation);
        }
        if !self.patches.is_empty()
            || self.has_debug_freezes()
            || self.qualification.forced_standard
            || !self.qualification.stock_seed
            || self.outside_writes() != 0
        {
            report.enhancements.push(EnhancementClass::MachineAltering);
        }
        report
    }
}

impl MemoryMap for A7800Session {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[MemoryDescriptor {
            space: AddressSpace(0),
            start: 0x1800,
            len: 4096,
            read_only: true,
            big_endian: false,
        }]
    }

    fn view(&self, region: usize) -> Option<&[u8]> {
        (region == 0).then(|| self.system.a7800_sram())
    }
}

#[cfg(any(test, feature = "a7800-bench"))]
impl A7800Session {
    /// Launch the closed synthetic DMA/audio benchmark fixture.
    ///
    /// # Errors
    /// Refuses invalid fixture state setup.
    pub fn dma_fixture(config: Config, instance: NonZeroU64) -> Result<Self, LaunchError> {
        let system = System::a7800_dma_fixture(config, instance).map_err(LaunchError::Board)?;
        let content_identity: [u8; 32] = Sha256::digest(b"A780 DMA fixture v1").into();
        let resolved = Config {
            cartridge: system.a7800_cartridge().configuration(),
            ..config
        };
        let initial_battery = system.a7800_cartridge_battery().map(Box::from);
        let initial_hsc = system.a7800_hsc_sram().map(Box::from);
        let initial_eeprom = system.a7800_eeprom().map(Box::from);
        let mut session = Self::from_system(system, content_identity);
        session.cold = Some(Cold {
            source: A7800ManifestSource::Fixture {
                name: b"dma",
                id: content_identity,
            },
            config: resolved,
            payload: Box::new([]),
            bios: Box::new([]),
            hsc_rom: None,
            initial_battery,
            initial_hsc,
            initial_eeprom,
            bupchip: None,
            instance,
        });
        session.hsc = session.system.a7800_hsc_sram().map(durable::HscStore::new);
        Ok(session)
    }

    /// Launch the closed synthetic compatibility-handoff fixture.
    ///
    /// # Errors
    /// Refuses invalid fixture state setup.
    pub fn compatibility_fixture(instance: NonZeroU64) -> Result<Self, LaunchError> {
        let system = System::a7800_compatibility_fixture(instance).map_err(LaunchError::Board)?;
        let content_identity: [u8; 32] = Sha256::digest(b"A780 compatibility fixture v1").into();
        let config = Config {
            cartridge: system.a7800_cartridge().configuration(),
            ..Config::default()
        };
        let initial_eeprom = system.a7800_eeprom().map(Box::from);
        let mut session = Self::from_system(system, content_identity);
        session.cold = Some(Cold {
            source: A7800ManifestSource::Fixture {
                name: b"compat",
                id: content_identity,
            },
            config,
            payload: Box::new([]),
            bios: Box::new([]),
            hsc_rom: None,
            initial_battery: None,
            initial_hsc: None,
            initial_eeprom,
            bupchip: None,
            instance,
        });
        Ok(session)
    }
}
