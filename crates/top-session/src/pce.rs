// SPDX-License-Identifier: MPL-2.0
//! PC Engine `HuCard`, CD-ROM² and `LaserActive` NEC PAC host session (ADR-0033 §§3–6).
//!
//! ## Pending tray state
//!
//! `top-core`'s `pce_cd_view()` reports only the committed tray state, while
//! `pce_set_cd_tray()` enqueues a `TrayEvent` applied at the tick it targets.
//! [`PceSession`] caches the latest queued `(open, disc)` at `self.cut()` in
//! `pending_tray` so consecutive same-cut `DiscEjected` / `DiscIndex` events
//! compose cleanly before the next tick executes. Both events require
//! `at == self.cut()`, so `pending_tray` never outlives a field: it is cleared
//! once execution advances past `at` (and is therefore empty at every turn
//! boundary and movie anchor). It is carried inside [`PceCheckpoint`] for
//! in-process restore, not inside `TOPS`/`TOPP` (where `top-core` saves and
//! hashes the actual `tray_queue`). If a `TOPS`/`TOPP` state is saved between
//! a tray event and the next tick, loading it clears `pending_tray` because
//! `top-core` does not yet expose queued `TrayEvent`s through `pce_cd_view()`.

use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use core::num::{NonZeroU8, NonZeroU64};
use sha2::{Digest, Sha256};
use top_cheats::{DecodeError, Memory, Patches, apply_ram, pce_wram_offset};
use top_core::{
    CdMedia, FrameSource as _, Inspect, LdFormat, LdSide, Observer, Play, ProfiledPlay, Rewind,
    RuleMatch, Slot, System,
    pce::{
        Machine, Pce, PceAccessories, PceButtons, PceController, PceDevice, PceDeviceInput,
        PceError, PceHostInput, PcePad3Switch, PcePad6Mode, PceProfile, PceTurbo,
        cd::{CdBoard, CdBoot, FirmwareRole},
        ld::LdBootMedia,
        prelude::*,
    },
};
use top_host_api::{
    AvInfo, ControlError, CoreInfo, CoreSession, EventError, ExecutionPhase, FrameOutputs,
    FrameRef, HostEvent, HostEventKind, IntegrityReport, LayerTap, Level, MediaControl,
    MemoryDescriptor, MemoryMap, OptionCategory, OptionDef, OptionSet, OptionValue, PcmBatch,
    PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome, SessionCaps,
    StateContext, StateError, StateSink, StateSource, StateToken, Time, VideoOut,
};
use top_time::PceTimebase as Grid;

use crate::{
    FrameDigests, PauseHandle,
    profile::{Callbacks, Hooks, SampleState, Stage},
    system::stopped,
};
use video::{Capture, Picture};

mod debug;
mod save;
mod state;
#[cfg(test)]
mod tests;
mod video;
mod video_debug;

pub use save::{PceSaveDetach, PceSaveDetachReason, pce_ld_bram_filename, pce_save_filename};
pub use state::PceCheckpoint;
pub use top_core::pce::PceSaveStore;
pub use top_host_api::{PCE_CPU_SOURCE, PCE_LOGICAL_SPACE, PCE_PHYSICAL_SPACE, PCE_WRAM_SPACE};
pub use video::{PCE_CROP_REVISION, PCE_PIXEL_ASPECT, PCE_RASTER_WIDTH, PceLdVideo, PceViewport};

pub const PCE_VIEWPORT_KEY: &str = "pce.viewport";
pub const PCE_RUN_AHEAD_KEY: &str = "pce.run_ahead";
pub const PCE_LCD_KEY: &str = "pce.lcd";
/// Port devices. The first is the two-button pad, with or without turbo
/// switches. The last two are the `TurboTap`, apart when it holds a mouse so
/// the host knows to take the pointer.
pub const PCE_JOYPAD: u32 = 1;
pub const PCE_AVENUE3: u32 = 2;
pub const PCE_AVENUE6: u32 = 3;
pub const PCE_MULTITAP: u32 = 4;
pub const PCE_MOUSE: u32 = 5;
pub const PCE_MULTITAP_MOUSE: u32 = 6;
pub const PCE_TURBO_I_KEY: &str = "pce.turbo_i";
pub const PCE_TURBO_II_KEY: &str = "pce.turbo_ii";
pub const PCE_AVENUE3_SWITCH_KEY: &str = "pce.avenue3_switch";
pub const PCE_AVENUE6_MODE_KEY: &str = "pce.avenue6_mode";

/// The physical switches of the fitted pads. The default is the position the
/// devices power on in.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PcePadSwitches {
    /// The I and II turbo switches.
    pub turbo: [PceTurbo; 2],
    pub avenue3: PcePad3Switch,
    pub avenue6: PcePad6Mode,
}

impl PcePadSwitches {
    /// Apply one setting. `None` for a key or value this does not know.
    #[must_use]
    pub fn with(mut self, key: &str, value: &str) -> Option<Self> {
        let turbo = |value| match value {
            "off" => Some(PceTurbo::Off),
            "fast" => Some(PceTurbo::Fast),
            "slow" => Some(PceTurbo::Slow),
            _ => None,
        };
        match key {
            PCE_TURBO_I_KEY => self.turbo[0] = turbo(value)?,
            PCE_TURBO_II_KEY => self.turbo[1] = turbo(value)?,
            PCE_AVENUE3_SWITCH_KEY => {
                self.avenue3 = match value {
                    "select" => PcePad3Switch::Select,
                    "run" => PcePad3Switch::Run,
                    _ => return None,
                };
            }
            PCE_AVENUE6_MODE_KEY => {
                self.avenue6 = match value {
                    "two" => PcePad6Mode::TwoButton,
                    "six" => PcePad6Mode::SixButton,
                    _ => return None,
                };
            }
            _ => return None,
        }
        Some(self)
    }
}

const fn port_device(controller: PceController) -> (u32, &'static str) {
    match controller {
        PceController::TurboTap(devices) => {
            let mut index = 0;
            while index < devices.len() {
                if matches!(devices[index], PceDevice::Mouse) {
                    return (PCE_MULTITAP_MOUSE, "TurboTap");
                }
                index += 1;
            }
            (PCE_MULTITAP, "TurboTap")
        }
        PceController::Socket(PceDevice::AvenuePad3) => (PCE_AVENUE3, "Avenue Pad 3"),
        PceController::Socket(PceDevice::AvenuePad6) => (PCE_AVENUE6, "Avenue Pad 6"),
        PceController::Socket(PceDevice::Mouse) => (PCE_MOUSE, "PC Engine Mouse"),
        PceController::Digital | PceController::Socket(_) => (PCE_JOYPAD, "PC Engine Controller"),
    }
}
const TICK_RATE: NonZeroU64 = NonZeroU64::new(Grid::TICKS_PER_SECOND).unwrap();
const PCM_RATE: Ratio = ratio(48_000, 1);
const CAPS: SessionCaps = SessionCaps {
    probe: true,
    layers: false,
    timestamped_input: true,
    managed_states: false,
    determinism_claim: false,
    preserves_state_on_load_failure: true,
};

pub struct PceSession {
    system: System<Pce>,
    ld_video: Option<PceLdVideo>,
    lineage: Arc<()>,
    states: state::States,
    saves: [Option<save::Store>; 3],
    initial_saves: [Option<Vec<u8>>; 3],
    rom: Option<([u8; 32], u64)>,
    cd_firmware: Option<([u8; 32], u64)>,
    cd_discs: Vec<([u8; 32], u64)>,
    ld_sides: Vec<([u8; 32], u64)>,
    ld_hucard: Option<([u8; 32], u64)>,
    ld_has_video: bool,
    pending_tray: Option<(Time, bool, Option<u8>)>,
    save_confirmable: Option<Time>,
    capture: Option<Capture>,
    inspection_slots: Option<Box<[Slot<Machine>; 2]>>,
    picture: Option<Arc<Picture>>,
    digests: Option<FrameDigests>,
    field_ticks: u64,
    cadence: Option<(u64, bool)>,
    prediction: Option<(NonZeroU8, Slot<Machine>)>,
    pause: PauseHandle,
    profiling: Option<Callbacks>,
    viewport: PceViewport,
    lcd: bool,
    /// The last unblended picture the GT screen showed, and the blend of it.
    lcd_previous: Option<Arc<Picture>>,
    lcd_shown: Option<Picture>,
    options: [OptionDef; 3],
    debugger: Box<debug::Debugger>,
    integrity: bool,
    psg_muted: [bool; 6],
    cheats: Patches,
    devices: [PortDevice; 1],
    switches: PcePadSwitches,
    info: CoreInfo,
}

impl PceSession {
    /// Start a `HuCard` session with the current core's fitted profile and CPU-order ROM.
    ///
    /// # Errors
    /// Refuses an image that cannot populate the selected hardware profile.
    pub fn boot(profile: PceProfile, rom: &[u8], instance: NonZeroU64) -> Result<Self, PceError> {
        Self::boot_with_accessories(profile, rom, PceAccessories::default(), instance)
    }

    /// Boot a `HuCard` with the supplied physical accessories.
    ///
    /// # Errors
    /// Rejects incompatible media or an invalid machine layout.
    pub fn boot_with_accessories(
        profile: PceProfile,
        rom: &[u8],
        accessories: PceAccessories,
        instance: NonZeroU64,
    ) -> Result<Self, PceError> {
        System::new_pce_with_accessories(profile, rom, accessories, instance).map(|system| {
            Self::from_system(system, Some((Sha256::digest(rom).into(), rom.len() as u64)))
        })
    }

    /// Boot a CD-capable machine with its resolved firmware and disc manifest.
    ///
    /// # Errors
    /// Rejects incompatible media or fitted hardware.
    pub fn boot_cd(
        profile: PceProfile,
        boot: CdBoot<'_>,
        accessories: PceAccessories,
        instance: NonZeroU64,
    ) -> Result<Self, PceError> {
        let cd_firmware = (
            Sha256::digest(boot.firmware).into(),
            boot.firmware.len() as u64,
        );
        let cd_discs = boot
            .discs
            .iter()
            .map(cd_medium_identity)
            .collect::<Option<Vec<_>>>();
        let initial_bram = boot.bram.map(|bytes| bytes.as_slice().to_vec());
        let mut session = Self::from_system(
            System::new_pce_cd_with_accessories(profile, boot, accessories, instance)?,
            None,
        );
        session.cd_firmware = Some(cd_firmware);
        session.cd_discs = cd_discs.unwrap_or_default();
        session.initial_saves[PceSaveStore::Bram as usize] = initial_bram;
        Ok(session)
    }

    /// Boot a `LaserActive` NEC PAC with an optional host LD picture decoder.
    ///
    /// # Errors
    /// Refuses missing or invalid firmware and media, or incompatible hardware.
    pub fn boot_ld(
        boot: top_core::pce::ld::LdBoot<'_>,
        accessories: PceAccessories,
        instance: NonZeroU64,
        video: Option<PceLdVideo>,
    ) -> Result<Self, PceError> {
        let meta = LdMeta::of(&boot, video.is_some());
        let system = System::new_pce_ld(boot, accessories, instance)?;
        Ok(Self::finish_ld(system, meta, video))
    }

    /// Construct a `LaserActive` NEC PAC session with synthetic firmware for
    /// tests. Retail construction via [`Self::boot_ld`] always requires a
    /// recognized NEC PAC firmware digest.
    ///
    /// # Errors
    /// Refuses missing firmware, invalid media, or incompatible hardware.
    #[cfg(feature = "pac-test-fixtures")]
    #[doc(hidden)]
    pub fn from_authored_ld(
        region: top_core::pce::ld::NecPacRegion,
        boot: top_core::pce::ld::LdBoot<'_>,
        accessories: PceAccessories,
        instance: NonZeroU64,
        video: Option<PceLdVideo>,
    ) -> Result<Self, PceError> {
        let meta = LdMeta::of(&boot, video.is_some());
        let system = System::new_pce_ld_authored(region, boot, accessories, instance)?;
        Ok(Self::finish_ld(system, meta, video))
    }

    fn finish_ld(system: System<Pce>, meta: LdMeta, video: Option<PceLdVideo>) -> Self {
        let mut session = Self::from_system(system, None);
        session.cd_firmware = meta.firmware;
        session.cd_discs = meta.cd_discs;
        session.ld_sides = meta.ld_sides;
        session.ld_hucard = meta.hucard;
        session.ld_has_video = meta.has_video;
        session.ld_video = video;
        session
    }

    fn from_system(system: System<Pce>, rom: Option<([u8; 32], u64)>) -> Self {
        let saves =
            PceSaveStore::ALL.map(|store| system.pce_save_image(store).map(save::Store::new));
        let states = state::States::new(&system);
        let (device, label) = port_device(system.pce_profile().controller);
        let debugger = debug::Debugger::new(&system);
        Self {
            system,
            ld_video: None,
            saves,
            initial_saves: [None, None, None],
            rom,
            cd_firmware: None,
            cd_discs: Vec::new(),
            ld_sides: Vec::new(),
            ld_hucard: None,
            ld_has_video: false,
            pending_tray: None,
            save_confirmable: None,
            lineage: Arc::new(()),
            states,
            capture: None,
            inspection_slots: None,
            picture: None,
            digests: None,
            field_ticks: Grid::FIELD,
            cadence: None,
            prediction: None,
            pause: PauseHandle::default(),
            profiling: None,
            viewport: PceViewport::default(),
            lcd: false,
            lcd_previous: None,
            lcd_shown: None,
            options: pce_option_schema(),
            debugger,
            integrity: false,
            psg_muted: [false; 6],
            cheats: Patches::default(),
            devices: [PortDevice {
                id: device,
                label: label.into(),
            }],
            switches: PcePadSwitches::default(),
            info: CoreInfo {
                name: "TopEmu PC Engine".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec![
                    "PC Engine".into(),
                    "TurboGrafx-16".into(),
                    "SuperGrafx".into(),
                ],
                content_types: vec!["pce".into()],
            },
        }
    }

    #[must_use]
    pub fn cut(&self) -> Time {
        self.system.cut()
    }

    #[must_use]
    pub const fn profile(&self) -> PceProfile {
        self.system.machine().profile()
    }

    /// Compatibility epoch of the underlying machine state.
    #[must_use]
    pub const fn behaviour_epoch(&self) -> u32 {
        self.system.behaviour_epoch()
    }

    /// State schema digest of the underlying machine.
    #[must_use]
    pub fn schema_digest(&self) -> u64 {
        self.system.pce_schema_digest()
    }

    /// Installed physical accessories.
    #[must_use]
    pub fn accessories(&self) -> PceAccessories {
        self.system.pce_accessories()
    }

    /// Whether a CD or `LaserActive` NEC PAC expansion is fitted.
    #[must_use]
    pub fn is_cd(&self) -> bool {
        self.system.pce_cd_board().is_some()
    }

    /// Whether a `LaserActive` NEC PAC expansion is fitted.
    #[must_use]
    pub fn is_ld(&self) -> bool {
        self.system
            .pce_cd_board()
            .is_some_and(|board| board.firmware == FirmwareRole::NecPac)
    }

    /// Installed CD board configuration, if any.
    #[must_use]
    pub fn cd_board(&self) -> Option<CdBoard> {
        self.system.pce_cd_board()
    }

    /// SHA-256 digest and byte length of the CD boot firmware image.
    #[must_use]
    pub const fn cd_firmware_identity(&self) -> Option<([u8; 32], u64)> {
        self.cd_firmware
    }

    /// Ordered `(digest, byte_len)` pairs of the CD discs passed to boot, in
    /// tray-slot order.
    #[must_use]
    pub fn cd_discs(&self) -> &[([u8; 32], u64)] {
        &self.cd_discs
    }

    /// Ordered `(digest, byte_len)` pairs of the `LaserDisc` sides passed to
    /// `boot_ld`, in boot order.
    #[must_use]
    pub fn ld_sides(&self) -> &[([u8; 32], u64)] {
        &self.ld_sides
    }

    /// SHA-256 digest and byte length of an optional `HuCard` fitted in the
    /// `LaserActive` NEC PAC slot.
    #[must_use]
    pub const fn ld_hucard_identity(&self) -> Option<([u8; 32], u64)> {
        self.ld_hucard
    }

    /// Whether a host `LaserDisc` video decoder was supplied to `boot_ld`.
    #[must_use]
    pub const fn ld_has_video(&self) -> bool {
        self.ld_has_video
    }

    /// SHA-256 digest and byte length of the `HuCard` image passed to boot.
    #[must_use]
    pub const fn rom_identity(&self) -> Option<([u8; 32], u64)> {
        self.rom
    }

    /// Cold-start save images supplied via [`Self::load_initial_save`].
    #[must_use]
    pub fn initial_saves(&self) -> [Option<&[u8]>; 3] {
        [
            self.initial_saves[0].as_deref(),
            self.initial_saves[1].as_deref(),
            self.initial_saves[2].as_deref(),
        ]
    }

    /// Current physical switch positions of the fitted pads.
    #[must_use]
    pub const fn pad_switches(&self) -> PcePadSwitches {
        self.switches
    }

    #[must_use]
    pub const fn ticks_per_second() -> NonZeroU64 {
        TICK_RATE
    }

    #[must_use]
    pub const fn field_ticks(&self) -> u64 {
        self.field_ticks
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
        self.picture
            .as_ref()
            .map(|picture| picture.frame(self.viewport))
    }

    #[must_use]
    pub fn pause_handle(&self) -> PauseHandle {
        self.pause.clone()
    }

    pub const fn set_profiling(&mut self, callbacks: Option<Callbacks>) {
        self.profiling = callbacks;
    }

    pub fn set_run_ahead(&mut self, depth: Option<NonZeroU8>) {
        self.states.predicted_picture = None;
        self.prediction = depth.map(|depth| (depth, self.system.slot()));
    }

    /// Move the fitted pads' switches. Each change goes through the event
    /// queue. The digital pad has none.
    ///
    /// # Errors
    /// Refuses a full queue.
    pub fn set_pad_switches(&mut self, switches: PcePadSwitches) -> Result<(), EventError> {
        let controller = self.profile().controller;
        let old = core::mem::replace(&mut self.switches, switches);
        if controller == PceController::Digital {
            return Ok(());
        }
        for (slot, device) in (0..).zip(controller.slots()) {
            let turbo = (old.turbo != switches.turbo && device.buttons() > 3).then_some(
                PceDeviceInput::Turbo {
                    one: switches.turbo[0],
                    two: switches.turbo[1],
                },
            );
            let own = match device {
                PceDevice::AvenuePad3 if old.avenue3 != switches.avenue3 => {
                    Some(PceDeviceInput::Pad3Switch(switches.avenue3))
                }
                PceDevice::AvenuePad6 if old.avenue6 != switches.avenue6 => {
                    Some(PceDeviceInput::Pad6Mode(switches.avenue6))
                }
                _ => None,
            };
            for input in [turbo, own].into_iter().flatten() {
                self.push_input(None, PceHostInput::Device { slot, input })?;
            }
        }
        Ok(())
    }

    /// Host pad levels for one slot. A mouse or an empty socket takes none.
    fn pad_input(&mut self, at: Time, slot: u8, buttons: u16) -> Result<(), EventError> {
        let device = self.profile().controller.slots()[usize::from(slot)];
        if matches!(device, PceDevice::Mouse | PceDevice::Empty) {
            return Ok(());
        }
        let pressed = PceButtons(pce_pad_from_host_buttons(buttons).0 & device.buttons());
        let input = if self.profile().controller == PceController::Digital {
            PceHostInput::Pad(pressed)
        } else {
            PceHostInput::Device {
                slot,
                input: PceDeviceInput::Buttons(pressed),
            }
        };
        self.submit(at, input)
    }

    /// Relative movement, down positive, for every fitted mouse.
    fn mouse_input(&mut self, at: Time, dx: i32, dy: i32, buttons: u8) -> Result<(), EventError> {
        let narrow = |value: i32| {
            i16::try_from(value.clamp(i16::MIN.into(), i16::MAX.into())).unwrap_or_default()
        };
        for (slot, device) in (0..).zip(self.profile().controller.slots()) {
            if device == PceDevice::Mouse {
                let input = PceDeviceInput::Mouse {
                    dx: narrow(dx),
                    dy: narrow(dy),
                    buttons: buttons & 3,
                };
                self.submit(at, PceHostInput::Device { slot, input })?;
            }
        }
        Ok(())
    }

    /// The device id of the controller port.
    #[must_use]
    pub const fn port_device(&self) -> u32 {
        self.devices[0].id
    }

    pub const fn set_viewport(&mut self, viewport: PceViewport) {
        self.viewport = viewport;
    }

    /// Replace the enabled cheats. They write work RAM at the start of each
    /// field, and nothing in integrity mode.
    ///
    /// # Errors
    /// Refuses a ROM patch or an address outside work RAM; the old set stays.
    pub fn set_cheats(&mut self, cheats: Patches) -> Result<(), DecodeError> {
        cheats.validate_for(top_cheats::System::PcEngine)?;
        self.cheats = cheats;
        Ok(())
    }

    /// The enabled cheat patches.
    #[must_use]
    pub const fn cheats(&self) -> &Patches {
        &self.cheats
    }

    fn apply_cheats(&mut self) {
        if !self.integrity && !self.cheats.ram_is_empty() {
            apply_ram(
                top_cheats::System::PcEngine,
                &self.cheats,
                &mut WorkRam(&mut self.system),
            );
        }
    }

    /// Show the picture with the GT screen's blur. Presentation only.
    pub fn set_lcd(&mut self, on: bool) {
        self.lcd = on;
        self.lcd_previous = None;
        self.lcd_shown = None;
    }

    /// Blend `raw` over the picture shown before it. A speculative field is not
    /// remembered: the player does not keep it.
    fn ghost(&mut self, raw: Arc<Picture>, remember: bool) {
        self.lcd_shown = Some(match &self.lcd_previous {
            Some(previous) => raw.ghosted(previous),
            None => (*raw).clone(),
        });
        if remember {
            self.lcd_previous = Some(raw);
        }
    }

    /// Borrow the core's side-effect-free inspection views for this cut.
    #[must_use]
    pub const fn machine(&self) -> &System<Pce> {
        &self.system
    }

    /// Admit a typed core input, such as a change to the device in a tap slot,
    /// at `at` or at the current cut.
    ///
    /// # Errors
    /// Refuses past times, a full queue and inputs the fitted device does not
    /// take.
    pub fn push_input(&mut self, at: Option<Time>, input: PceHostInput) -> Result<(), EventError> {
        let at = at.unwrap_or_else(|| self.cut());
        self.submit(at, input)
    }

    fn submit(&mut self, at: Time, input: PceHostInput) -> Result<(), EventError> {
        let accepted_at = self.cut();
        let _ordinal = self
            .system
            .pce_input(Some(at), input)
            .map_err(pce_event_error)?;
        if matches!(input, PceHostInput::Reset) {
            self.debugger.timeline_changed(accepted_at);
        }
        Ok(())
    }

    fn check_tray_time(&self, at: Time) -> Result<(), EventError> {
        let cut = self.cut();
        if at.domain != cut.domain {
            return Err(EventError::Unsupported);
        }
        if at.edge < cut.edge {
            return Err(EventError::Past);
        }
        if at != cut {
            return Err(EventError::Unsupported);
        }
        Ok(())
    }

    fn tray_state_at(&self, at: Time) -> Option<(bool, Option<u8>)> {
        if let Some((pending_at, open, disc)) = self.pending_tray
            && pending_at == at
        {
            return Some((open, disc));
        }
        let view = self.system.pce_cd_view()?;
        Some((view.tray_open, view.disc))
    }

    fn current_tray_state(&self) -> Option<(bool, Option<u8>)> {
        self.tray_state_at(self.cut())
    }

    fn queue_tray(&mut self, at: Time, open: bool, disc: Option<u8>) -> Result<(), EventError> {
        self.system
            .pce_set_cd_tray(Some(at), open, disc)
            .map_err(pce_event_error)?;
        self.pending_tray = Some((at, open, disc));
        Ok(())
    }

    fn clear_passed_tray(&mut self, cut: Time) {
        if self
            .pending_tray
            .is_some_and(|(at, _, _)| at.edge < cut.edge)
        {
            self.pending_tray = None;
        }
    }

    /// Advance to an admission cut inside the current field, retaining its A/V
    /// prefix for the next frame call. Movie playback uses this to admit input
    /// at the recorded cut even when its effect timestamp lies in a later field.
    ///
    /// # Errors
    /// Refuses backwards, foreign-domain, out-of-range or field-ending cuts.
    pub fn advance_to(&mut self, target: Time) -> Result<(), EventError> {
        self.check_partial_target(target)?;
        if target != self.cut() {
            self.run_to(target, self.profiling)
                .ok_or(EventError::Unsupported)?;
            self.clear_passed_tray(self.cut());
        }
        Ok(())
    }

    /// Run an armed inspection to an earlier cut within this field. The core
    /// writes only the committed A/V prefix into the session. Use the same
    /// inspection and its resume keys for the next command in this timeline.
    ///
    /// # Errors
    /// Refuses invalid partial cuts or an inspection that cannot stop.
    pub fn inspect_to<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
    ) -> Result<top_core::RunOutcome<R>, EventError>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.check_partial_target(target)?;
        if !inspect.stopping {
            return Err(EventError::Unsupported);
        }
        let from = self.cut();
        let mut capture = self.take_capture().ok_or(EventError::Unsupported)?;
        let [recovery, endpoint] = self
            .inspection_slots
            .get_or_insert_with(|| inspection_pair(&self.system))
            .as_mut();
        let outcome =
            self.system
                .run_pce_stoppable(inspect, target, recovery, endpoint, &mut capture);
        if self.system.cut() != from {
            self.debugger.capture_gap();
        }
        self.capture = Some(capture);
        Ok(outcome)
    }

    fn check_partial_target(&self, target: Time) -> Result<(), EventError> {
        let cut = self.cut();
        if target.domain != cut.domain {
            return Err(EventError::Unsupported);
        }
        if target.edge < cut.edge {
            return Err(EventError::Past);
        }
        if self
            .system
            .pce_field_end()
            .is_none_or(|end| target.edge >= end.edge)
        {
            return Err(EventError::Unsupported);
        }
        Ok(())
    }

    fn take_capture(&mut self) -> Option<Capture> {
        let mask = self
            .psg_muted
            .into_iter()
            .enumerate()
            .fold(0, |mask, (index, muted)| mask | (u8::from(muted) << index));
        self.system.pce_listen(0x3f ^ mask);
        self.capture.take().or_else(|| {
            let cut = self.cut();
            Some(Capture::new(cut, self.system.pce_field_info(cut)?.start))
        })
    }

    fn record_field_cadence(&mut self, info: top_core::av::FieldInfo, complete: bool) {
        let period = info.end - info.start;
        if matches!(period, Grid::FIELD | Grid::LONG_FIELD) {
            self.field_ticks = period;
        }
        self.cadence = Some((period, complete && info.aligned));
    }

    fn capture_frame(
        &mut self,
        phase: ExecutionPhase,
        target: Time,
        profiling: Option<Callbacks>,
    ) -> Result<(Time, Option<top_host_api::StopReason>), top_host_api::StopReason> {
        let result = if phase == ExecutionPhase::Retained && self.debugger.armed() {
            // A stop exactly at the rollover is published after the field.
            self.run_armed(target)
                .map(|boundary_stop| (self.cut(), boundary_stop))
        } else {
            let end = if phase == ExecutionPhase::Retained && self.debugger.capturing() {
                self.run_observed(None, profiling)
            } else {
                let from = self.cut();
                let end = self.run_capture(None, profiling);
                if end.is_some_and(|end| end != from) {
                    self.debugger.capture_gap();
                }
                end
            };
            end.map(|end| (end, None))
                .ok_or_else(|| stopped(self.cut(), target))
        };
        self.clear_passed_tray(self.cut());
        result
    }

    fn run_to(&mut self, target: Time, profiling: Option<Callbacks>) -> Option<()> {
        let end = if self.debugger.capturing() {
            self.run_observed(Some(target), profiling)
        } else {
            self.run_capture(Some(target), profiling)
        }?;
        (end == target).then_some(())
    }

    fn run_capture(&mut self, target: Option<Time>, profiling: Option<Callbacks>) -> Option<Time> {
        let mut capture = self.take_capture()?;
        let outcome = match profiling {
            Some(hooks) => {
                let _scope = hooks.scope(Stage::Scheduler);
                if let Some(callbacks) = hooks.sampling {
                    let sampled = SampleState::new(callbacks);
                    let outcome = run_capture_step(
                        &mut self.system,
                        &mut ProfiledPlay(sampled.hooks()),
                        target,
                        &mut capture,
                    );
                    sampled.finish();
                    outcome
                } else {
                    run_capture_step(
                        &mut self.system,
                        &mut ProfiledPlay(hooks),
                        target,
                        &mut capture,
                    )
                }
            }
            None => run_capture_step(&mut self.system, &mut Play, target, &mut capture),
        };
        self.capture = Some(capture);
        outcome
    }

    fn predict(&mut self) -> Option<Picture> {
        let (depth, slot) = self.prediction.as_mut()?;
        let depth = depth.get();
        self.system.pce_without_debug_output(|system| {
            crate::run_ahead::with_private_slot(system, slot, |system| {
                for _ in 1..depth {
                    run_capture_step(system, &mut Play, None, &mut ())?;
                }
                let start = system.cut();
                let mut capture = Capture::new(start, system.pce_field_info(start)?.start);
                run_capture_step(system, &mut Play, None, &mut capture)?;
                let field = capture.field(system.pce_field_info(start)?);
                field
                    .info
                    .complete
                    .then(|| capture.render(&field, self.ld_video.as_ref()))
            })
        })?
    }
}

fn inspection_pair(system: &System<Pce>) -> Box<[Slot<Machine>; 2]> {
    vec![system.slot(), system.slot()]
        .into_boxed_slice()
        .try_into()
        .unwrap_or_else(|_| unreachable!("exactly two inspection slots"))
}

struct WorkRam<'a>(&'a mut System<Pce>);

impl Memory for WorkRam<'_> {
    fn write_byte(&mut self, address: u32, value: u8) {
        if let Some(offset) = pce_wram_offset(address).and_then(|at| u16::try_from(at).ok()) {
            self.0.pce_poke_wram(offset, value);
        }
    }
}

fn run_capture_step<X: top_core::Exec>(
    system: &mut System<Pce>,
    exec: &mut X,
    target: Option<Time>,
    capture: &mut dyn top_core::av::FrameSink,
) -> Option<Time> {
    let outcome = match target {
        Some(at) => system.run_pce(exec, at, capture),
        None => system.run_pce_field(exec, capture),
    };
    if let top_core::RunOutcome::Reached(at) = outcome {
        Some(at)
    } else {
        None
    }
}

#[must_use]
pub fn pce_option_schema() -> [OptionDef; 3] {
    [
        OptionDef {
            key: PCE_VIEWPORT_KEY.into(),
            label: "Display Area".into(),
            description: "Show the standard crop or the entire PC Engine raster.".into(),
            category: Some("video".into()),
            values: [("active", "Standard Crop"), ("full", "Full Raster")]
                .into_iter()
                .map(|(key, label)| OptionValue {
                    key: key.into(),
                    label: label.into(),
                })
                .collect(),
            default: "active".into(),
            takes_effect_on_load: false,
            enhancement: Some(top_host_api::EnhancementClass::FinalPresentation),
        },
        OptionDef {
            key: PCE_RUN_AHEAD_KEY.into(),
            label: "Run-Ahead".into(),
            description: "Predict future video while keeping the current input and audio timeline."
                .into(),
            category: Some("general".into()),
            values: [("off", "Off"), ("1", "1 Field"), ("2", "2 Fields")]
                .into_iter()
                .map(|(key, label)| OptionValue {
                    key: key.into(),
                    label: label.into(),
                })
                .collect(),
            default: "off".into(),
            takes_effect_on_load: false,
            enhancement: Some(top_host_api::EnhancementClass::InformedPresentation),
        },
        OptionDef {
            key: PCE_LCD_KEY.into(),
            label: "GT LCD Screen".into(),
            description: "Blur each picture into the one before it, like the screen of the PC Engine GT and TurboExpress."
                .into(),
            category: Some("video".into()),
            values: [("off", "Off"), ("on", "On")]
                .into_iter()
                .map(|(key, label)| OptionValue {
                    key: key.into(),
                    label: label.into(),
                })
                .collect(),
            default: "off".into(),
            takes_effect_on_load: false,
            enhancement: Some(top_host_api::EnhancementClass::FinalPresentation),
        },
    ]
}

#[must_use]
pub const fn pce_pad_from_host_buttons(buttons: u16) -> PceButtons {
    let mapping = [
        (8, PceButtons::I),
        (0, PceButtons::II),
        (2, PceButtons::SELECT),
        (3, PceButtons::RUN),
        (1, PceButtons::III),
        (10, PceButtons::IV),
        (9, PceButtons::V),
        (11, PceButtons::VI),
        (4, PceButtons::UP),
        (5, PceButtons::DOWN),
        (6, PceButtons::LEFT),
        (7, PceButtons::RIGHT),
    ];
    let mut pressed = 0;
    let mut index = 0;
    while index < mapping.len() {
        let (host, wire) = mapping[index];
        if buttons & (1 << host) != 0 {
            pressed |= wire;
        }
        index += 1;
    }
    PceButtons(pressed)
}

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    let (mut a, mut b) = (numerator, denominator);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    Ratio {
        numerator: numerator / a,
        denominator: NonZeroU64::new(denominator / a).unwrap(),
    }
}

impl CoreSession for PceSession {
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
        let lines = if self.field_ticks == Grid::LONG_FIELD {
            263
        } else {
            262
        };
        let (width, height, aspect) = self.viewport.geometry(lines);
        AvInfo {
            width,
            height,
            max_width: PCE_RASTER_WIDTH,
            max_height: 263,
            aspect,
            fps: ratio(Grid::TICKS_PER_SECOND, self.field_ticks),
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
        self.is_cd().then_some(self)
    }
    fn memory(&self) -> &dyn MemoryMap {
        self
    }
    fn levels(&self) -> Option<&[Level]> {
        Some(&[])
    }

    fn push_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        let at = ev.at.unwrap_or_else(|| self.cut());
        let input = match ev.kind {
            HostEventKind::Pad { port: 0, buttons } => return self.pad_input(at, 0, buttons),
            HostEventKind::TapPad {
                port: 0,
                socket,
                buttons,
                ..
            } if socket < 5 && matches!(self.profile().controller, PceController::TurboTap(_)) => {
                return self.pad_input(at, socket, buttons);
            }
            HostEventKind::Mouse {
                port: 0,
                dx,
                dy,
                buttons,
            } => return self.mouse_input(at, dx, dy, buttons),
            HostEventKind::Option { key, value }
                if self.switches.with(&key, &value).is_some() && at == self.cut() =>
            {
                let switches = self.switches.with(&key, &value).unwrap_or(self.switches);
                return self.set_pad_switches(switches);
            }
            HostEventKind::DiscEjected(open) => {
                if !self.is_cd() {
                    return Err(EventError::Unsupported);
                }
                self.check_tray_time(at)?;
                let (_, disc) = self.tray_state_at(at).ok_or(EventError::Unsupported)?;
                return self.queue_tray(at, open, disc);
            }
            HostEventKind::DiscIndex(index) => {
                if !self.is_cd() {
                    return Err(EventError::Unsupported);
                }
                self.check_tray_time(at)?;
                let count = self.image_count();
                if index > count {
                    return Err(EventError::Unsupported);
                }
                let (open, current) = self.tray_state_at(at).ok_or(EventError::Unsupported)?;
                let disc = if index == count {
                    None
                } else {
                    Some(u8::try_from(index).map_err(|_| EventError::Unsupported)?)
                };
                if disc == current {
                    return Ok(());
                }
                if !open {
                    return Err(EventError::Refused);
                }
                return self.queue_tray(at, open, disc);
            }
            HostEventKind::Reset(ResetKind::Soft) => PceHostInput::Reset,
            HostEventKind::Option { key, value } if key == PCE_VIEWPORT_KEY => {
                if at != self.cut() {
                    return Err(EventError::Unsupported);
                }
                self.viewport = match value.as_str() {
                    "active" => PceViewport::Active,
                    "full" => PceViewport::FullRaster,
                    _ => return Err(EventError::Unsupported),
                };
                return Ok(());
            }
            HostEventKind::Option { key, value } if key == PCE_LCD_KEY && at == self.cut() => {
                let on = match value.as_str() {
                    "off" => false,
                    "on" => true,
                    _ => return Err(EventError::Unsupported),
                };
                self.set_lcd(on);
                return Ok(());
            }
            HostEventKind::Option { key, value }
                if key == PCE_RUN_AHEAD_KEY && at == self.cut() =>
            {
                let depth = match value.as_str() {
                    "off" => None,
                    "1" => NonZeroU8::new(1),
                    "2" => NonZeroU8::new(2),
                    _ => return Err(EventError::Unsupported),
                };
                self.set_run_ahead(depth);
                return Ok(());
            }
            _ => return Err(EventError::Unsupported),
        };
        self.submit(at, input)
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        self.digests = None;
        self.cadence = None;
        self.save_confirmable = None;
        self.states.predicted_picture = None;
        let from = self.cut();
        let Some(target) = self.system.pce_field_end() else {
            return RunOutcome::Stopped(stopped(from, from));
        };
        if ctl.phase == ExecutionPhase::Retained && self.pause.take_debug_pause() {
            return RunOutcome::Stopped(stopped(from, target));
        }
        let resumed = self.capture.is_some();
        if !resumed {
            self.apply_cheats();
            if ctl.phase == ExecutionPhase::Retained {
                self.apply_pce_freezes();
            }
        }
        let profiling = self
            .profiling
            .filter(|_| ctl.phase == ExecutionPhase::Retained);
        let (end, boundary_stop) = match self.capture_frame(ctl.phase, target, profiling) {
            Ok(result) => result,
            Err(reason) => return RunOutcome::Stopped(reason),
        };
        let capture = self.capture.take().expect("field prefix just recorded");
        let Some(info) = self.system.pce_field_info(capture.prefix) else {
            return RunOutcome::Stopped(stopped(self.cut(), target));
        };
        let field = capture.field(info);
        let complete = field.info.complete;
        if complete && ctl.phase != ExecutionPhase::Speculative {
            self.save_confirmable = Some(end);
            if ctl.phase == ExecutionPhase::Retained {
                self.confirm_saves();
            }
        }
        self.record_field_cadence(info, complete);
        self.digests = field
            .digest()
            .zip(capture.audio_digest(info.end))
            .map(|(vid2, aud1)| FrameDigests { vid2, aud1 });
        if ctl.audio && !capture.pcm.is_empty() {
            out.audio.push(PcmBatch {
                first: capture.first_pcm,
                rate: PCM_RATE,
                frames: capture.playback(),
            });
        }
        if ctl.video {
            let _guard = profiling.map(|hooks| hooks.scope(Stage::Presentation));
            self.picture = Some(Arc::new(capture.render(&field, self.ld_video.as_ref())));
        } else {
            self.picture = None;
        }
        let paused = ctl.phase == ExecutionPhase::Retained && self.pause.take_field_pause();
        if ctl.video
            && complete
            && !resumed
            && ctl.phase == ExecutionPhase::Retained
            && !paused
            && !self.debugger.armed()
            && !self.debugger.has_freezes()
            && boundary_stop.is_none()
            && let Some(picture) = self.predict()
        {
            let picture = if self.lcd {
                self.ghost(Arc::new(picture), true);
                self.lcd_shown.as_ref().expect("just blended")
            } else {
                self.states.predicted_picture.insert(picture)
            };
            out.video = VideoOut::Software(picture.frame(self.viewport));
            return RunOutcome::FrameDone;
        }
        if ctl.video && self.lcd {
            let raw = Arc::clone(self.picture.as_ref().expect("video was rendered above"));
            self.ghost(raw, ctl.phase == ExecutionPhase::Retained);
            out.video = self.lcd_shown.as_ref().map_or(VideoOut::None, |shown| {
                VideoOut::Software(shown.frame(self.viewport))
            });
        } else if ctl.video {
            out.video = self
                .retained_picture()
                .map_or(VideoOut::None, VideoOut::Software);
        }
        let stop = boundary_stop.or_else(|| paused.then(|| stopped(end, end)));
        if let Some(mut reason) = stop {
            reason.field_finalized = true;
            RunOutcome::Stopped(reason)
        } else {
            RunOutcome::FrameDone
        }
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        sink.write(self.save_bytes(ctx)?)?;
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
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Reset(kind),
        })
    }
    fn integrity(&self) -> IntegrityReport {
        IntegrityReport::default()
    }
    fn probe(&mut self) -> Option<&mut dyn Probe> {
        (!self.integrity).then_some(self)
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl OptionSet for PceSession {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }
    fn schema(&self) -> &[OptionDef] {
        &self.options
    }
    fn value(&self, key: &str) -> Option<&str> {
        match key {
            PCE_VIEWPORT_KEY => Some(match self.viewport {
                PceViewport::Active => "active",
                PceViewport::FullRaster => "full",
            }),
            PCE_LCD_KEY => Some(if self.lcd { "on" } else { "off" }),
            PCE_RUN_AHEAD_KEY => self.prediction.as_ref().map_or(Some("off"), |(depth, _)| {
                ["1", "2"].get(usize::from(depth.get() - 1)).copied()
            }),
            _ => None,
        }
    }
}

impl PortSet for PceSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port == 0 { &self.devices } else { &[] }
    }
    fn device(&self, port: u32) -> Option<u32> {
        (port == 0).then_some(self.port_device())
    }
    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if (port, device) == (0, self.port_device()) {
            Ok(())
        } else {
            Err(ControlError::Unsupported)
        }
    }
}

impl MediaControl for PceSession {
    fn ejected(&self) -> bool {
        self.current_tray_state().is_some_and(|(open, _)| open)
    }

    fn image_count(&self) -> u32 {
        let count = if self.ld_sides.is_empty() {
            self.cd_discs.len()
        } else {
            self.ld_sides.len()
        };
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    fn image_index(&self) -> u32 {
        let count = self.image_count();
        self.current_tray_state()
            .and_then(|(_, disc)| disc)
            .map_or(count, u32::from)
    }

    fn set_ejected(&mut self, ejected: bool) -> Result<(), ControlError> {
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::DiscEjected(ejected),
        })
        .map_err(pce_control_error)
    }

    fn set_image_index(&mut self, index: u32) -> Result<(), ControlError> {
        if !self.is_cd() {
            return Err(ControlError::Unsupported);
        }
        if index > self.image_count() {
            return Err(ControlError::Invalid);
        }
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::DiscIndex(index),
        })
        .map_err(pce_control_error)
    }
}

const fn pce_event_error(error: PceError) -> EventError {
    match error {
        PceError::Past => EventError::Past,
        PceError::QueueFull => EventError::Full,
        _ => EventError::Unsupported,
    }
}

const fn pce_control_error(error: EventError) -> ControlError {
    match error {
        EventError::Refused | EventError::Full => ControlError::Refused,
        EventError::Past => ControlError::Invalid,
        EventError::Unsupported => ControlError::Unsupported,
    }
}

/// Disc identity matching `top_pce::cd::medium` (digest and normalized byte
/// length) without reaching past `top-core`'s re-exports.
fn cd_medium_identity(media: &CdMedia) -> Option<([u8; 32], u64)> {
    const BIAS: u32 = 150;
    let lead_out = media.lead_out();
    if media.tracks().is_empty() || lead_out <= BIAS || !media.contains_frame(BIAS) {
        return None;
    }
    let hash = media.fingerprint().unwrap_or_else(|| {
        let mut h = Sha256::new();
        h.update(b"PCE CD resident v1");
        h.update(media.media_digest());
        h.update(lead_out.to_be_bytes());
        for track in media.tracks() {
            h.update(track.start.to_be_bytes());
            h.update(track.index_one.to_be_bytes());
            h.update([u8::from(track.data)]);
        }
        if let Some(layout) = media.layout() {
            for session in layout.sessions() {
                h.update([session.first_track, session.last_track]);
                h.update(session.start.to_be_bytes());
                h.update(session.lead_out.to_be_bytes());
            }
        }
        h.finalize().into()
    });
    Some((hash, u64::from(lead_out) * (2352 + 96)))
}

struct LdMeta {
    firmware: Option<([u8; 32], u64)>,
    hucard: Option<([u8; 32], u64)>,
    ld_sides: Vec<([u8; 32], u64)>,
    cd_discs: Vec<([u8; 32], u64)>,
    has_video: bool,
}

impl LdMeta {
    fn of(boot: &top_core::pce::ld::LdBoot<'_>, has_video: bool) -> Self {
        let firmware = boot
            .firmware
            .map(|fw| (Sha256::digest(fw).into(), fw.len() as u64));
        let hucard = boot
            .hucard
            .map(|rom| (Sha256::digest(rom).into(), rom.len() as u64));
        let (ld_sides, cd_discs) = match &boot.media {
            LdBootMedia::LaserDisc(sides) => {
                (sides.iter().map(ld_side_identity).collect(), Vec::new())
            }
            LdBootMedia::Cd(discs) => (
                Vec::new(),
                discs
                    .iter()
                    .map(cd_medium_identity)
                    .collect::<Option<Vec<_>>>()
                    .unwrap_or_default(),
            ),
        };
        Self {
            firmware,
            hucard,
            ld_sides,
            cd_discs,
            has_video,
        }
    }
}

/// Single-side identity matching `top_laseractive::manifest_digest(&[side])`
/// and `Parameters::install_ld` without reaching past `top-core`'s re-exports.
fn ld_side_identity(side: &LdSide) -> ([u8; 32], u64) {
    let mut hash = Sha256::new();
    let mut field = |bytes: &[u8]| {
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    };
    field(b"mld-manifest-v1");
    field(&1u64.to_le_bytes());
    field(&side.sequence.to_le_bytes());
    field(&side.side.to_le_bytes());
    field(&[u8::from(side.format == LdFormat::Clv)]);
    field(&side.regions.lead_in.to_le_bytes());
    field(&side.regions.active.to_le_bytes());
    field(&side.regions.lead_out.to_le_bytes());
    field(&side.identity);
    field(&side.digital.identity());
    field(&side.digital.media_digest());
    field(&side.analog.identity());
    field(&side.analog.media_digest());
    field(&side.video_identity);
    field(&side.vbi.digest());
    (
        hash.finalize().into(),
        u64::from(side.digital.lead_out()) * (2352 + 96),
    )
}

impl MemoryMap for PceSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }
    fn view(&self, _: usize) -> Option<&[u8]> {
        None
    }
}
