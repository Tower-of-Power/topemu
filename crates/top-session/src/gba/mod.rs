// SPDX-License-Identifier: MPL-2.0
//! Standalone Game Boy Advance host session (ADR-0034).

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::{NonZeroU8, NonZeroU64};

use sha1::Sha1;
use sha2::{Digest, Sha256};
use top_core::{
    System,
    av::{self, FrameSink},
    gba::{
        GBA_BEHAVIOR_EPOCH, Gba, GbaBoot, GbaCartConfig, GbaCheatExt, GbaConfig, GbaConfigError,
        GbaConsole, GbaContent, GbaCut, GbaExt, GbaField, GbaFieldExt, GbaIdentity, GbaInput,
        GbaInputEvent, GbaStateExt, GbaVideoArena, InputError, MediaId, SeatId,
        cart::{self, BoardProfile, CartWiring},
    },
};
use top_host_api::{
    DevicePath, EventError, FieldInfo, FrameLayout, FrameRef, Level, PixelFormat, PortDevice,
    Ratio, RumbleMotor, Time,
    clock::{ClockAct, ClockValue},
};

pub mod cards;
mod console;
mod debug;
mod faults;
mod host;
mod integrity;
pub mod link;
mod multiboot;
mod netplay;
pub mod saves;
mod state;
mod video;

pub use debug::{GbaDebugMux, GbaDebugRule};
pub use host::gba_keys_from_host_buttons;
pub use integrity::{GbaClaimError, GbaClaimEvidence};
pub use multiboot::{GbaMultibootError, GbaMultibootLaunchError};
pub use netplay::{
    GbaColdMachine, GbaConfirmedField, GbaNetplay, GbaNetplayError, GbaNetplayOutcome,
    GbaNetplayPolicy, GbaPeerIdentity, GbaResync,
};
pub use saves::GbaCartInputs;
pub use state::GbaCheckpoint;
pub use top_cheats::gba::{
    RawPatch as GbaRawPatch, Target as GbaCheatTarget, Width as GbaCheatWidth,
};
pub use top_core::gba::{
    GbaCheatError, GbaMultibootImage, GbaMultibootStatus, GbaMultibootTransfer,
    RunError as GbaRunError,
};
pub use video::{GbaPresentation, GbaScreen};

const WIDTH: usize = top_core::gba::GBA_LCD_WIDTH;
const HEIGHT: usize = top_core::gba::GBA_LCD_HEIGHT;
const FRAME_WIDTH: u32 = 240;
const FRAME_HEIGHT: u32 = 160;
const _: () = assert!(WIDTH == FRAME_WIDTH as usize && HEIGHT == FRAME_HEIGHT as usize);
const PIXELS: usize = WIDTH * HEIGHT;
const ASPECT: Ratio = ratio(3, 2);
const PCM_RATE: Ratio = ratio(48_000, 1);
const FPS: Ratio = ratio(16_777_216, 280_896);
const JOYPAD: u32 = 1;

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

/// Effective ROM plus the board choices for that exact payload.
/// Resolve after applying any imported content patch.
pub struct GbaGamePak {
    rom: Box<[u8]>,
    media: MediaId,
    profile: BoardProfile,
}

fn check_size(rom: &[u8], video_pak: bool) -> Result<(), GbaConfigError> {
    let limit = if video_pak {
        cart::video_pak::IMAGE_MAX
    } else {
        cart::ROM_MAX
    };
    if rom.is_empty() || rom.len() > limit {
        return Err(GbaConfigError::Rom);
    }
    Ok(())
}

impl GbaGamePak {
    /// # Errors
    /// The effective payload must fit the Game Pak ROM aperture.
    pub fn resolve(
        rom: Box<[u8]>,
        overrides: cart::Overrides,
        catalog: Option<cart::CatalogRecord>,
    ) -> Result<Self, GbaConfigError> {
        let sha256 = Sha256::digest(&rom).into();
        let catalog = cart::ereader_catalog(&rom).or(catalog);
        // Before the image is searched for markers.
        check_size(&rom, catalog.is_some_and(|record| record.video_pak))?;
        let profile = cart::resolve(&rom, overrides, catalog);
        let media = MediaId {
            len: rom.len() as u64,
            sha256,
        };
        Ok(Self {
            rom,
            media,
            profile,
        })
    }

    /// The image on a board that is already known, as a movie names it. Neither
    /// the catalog nor a marker in the image changes it.
    ///
    /// # Errors
    /// The effective payload must fit the Game Pak ROM aperture.
    pub fn on_board(rom: Box<[u8]>, wiring: CartWiring) -> Result<Self, GbaConfigError> {
        check_size(&rom, wiring.video_pak)?;
        let media = MediaId {
            len: rom.len() as u64,
            sha256: Sha256::digest(&rom).into(),
        };
        Ok(Self {
            rom,
            media,
            profile: wiring.into(),
        })
    }

    #[must_use]
    pub const fn media(&self) -> MediaId {
        self.media
    }

    #[must_use]
    pub const fn profile(&self) -> &BoardProfile {
        &self.profile
    }

    #[must_use]
    pub fn save_key(&self) -> saves::GbaSaveKey {
        saves::GbaSaveKey {
            media_sha256: self.media.sha256,
            hardware: self.profile.save.hardware,
            seat: SeatId(0),
        }
    }
}

/// A host-resolved firmware image and launch mode.
pub struct GbaFirmware {
    pub boot: GbaBoot,
    pub bytes: Box<[u8]>,
}

#[allow(clippy::struct_excessive_bools)] // Independent host flags, none of them guest state.
pub struct GbaSession {
    system: System<Gba>,
    image_sha1: [u8; 20],
    cold: GbaCartInputs,
    scratch: top_core::gba::GbaStateScratch,
    hash: Option<top_state::HashCache>,
    capture: Capture,
    picture: Picture,
    predicted: Picture,
    presentation: GbaPresentation,
    display: video::Display,
    /// Edges of the last retained field and whether it closed on a sync.
    cadence: Option<(u64, bool)>,
    prediction: Option<(NonZeroU8, top_core::gba::GbaSlot)>,
    history: Option<crate::history::History<top_core::gba::board::Machine, Picture>>,
    /// Motor level of the last confirmed field, empty on boards without one.
    levels: Vec<Level>,
    stats: GbaFieldEvidence,
    debugger: Option<GbaDebugMux>,
    faults: Option<faults::Faults>,
    missing_save_marker: bool,
    freezes: alloc::vec::Vec<top_host_api::FreezeEntry>,
    next_freeze: u64,
    symbols: alloc::sync::Arc<top_probe::symbols::gba::GbaSymbols>,
    debug_state: Option<top_core::gba::GbaRunState>,
    saves_detached: bool,
    /// The player was told that the save is detached.
    detach_told: bool,
    retained_cut: GbaCut,
    inspected: bool,
    gate: crate::IntegrityGate,
    qualification: integrity::Qualification,
    /// Log-port history; `None` without the ports or with capture off.
    console: Option<console::Log>,
    info: top_host_api::CoreInfo,
    caps: top_host_api::SessionCaps,
    ports: [PortDevice; 1],
    memory: [top_host_api::MemoryDescriptor; 3],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbaCheatImportError {
    Import(top_cheats::AdmitError),
    Session(GbaCheatError),
}

/// Canonical output evidence for the last completed host interval.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GbaFieldEvidence {
    pub video: Option<u64>,
    pub audio: Option<u64>,
}

impl GbaSession {
    /// Construct a standalone session from resolved immutable media.
    ///
    /// # Errors
    /// Refuses incompatible firmware, media and cold inputs before construction.
    pub fn launch(
        console: GbaConsole,
        instance: NonZeroU64,
        firmware: GbaFirmware,
        pak: Option<GbaGamePak>,
        cold: GbaCartInputs,
    ) -> Result<Self, GbaConfigError> {
        Self::from_config(launch_config(console, instance, firmware, pak, cold))
    }

    /// Construct a session from an already assembled native configuration.
    ///
    /// # Errors
    /// Returns any core configuration or cold RTC validation error.
    pub fn from_config(config: GbaConfig) -> Result<Self, GbaConfigError> {
        let rtc = config.cartridge.rtc;
        if !rtc.is_valid() {
            return Err(GbaConfigError::Cartridge(cart::CartError::InvalidRtcSeed));
        }
        let image_sha1 = if matches!(config.identity.content, GbaContent::Cartridge(_)) {
            Sha1::digest(&config.rom).into()
        } else {
            [0; 20]
        };
        let missing_save_marker = config.identity.save_hardware != cart::SaveHardware::None
            && cart::scan_markers(&config.rom).is_empty();
        let qualification = integrity::Qualification::of(&config);
        let system = System::<Gba>::new_gba(config)?;
        let cold = GbaCartInputs {
            save: (!system.gba_backup_bytes().is_empty()).then(|| system.gba_backup_bytes().into()),
            rtc,
        };
        let console = (system.gba_identity().extensions_sha256
            == top_core::gba::gba_log_ports_extensions())
        .then(Default::default);
        Ok(Self {
            scratch: system.gba_state_scratch(),
            memory: host::memory_descriptors(system.gba_identity().content),
            system,
            image_sha1,
            cold,
            hash: None,
            capture: Capture::default(),
            picture: Picture::default(),
            predicted: Picture::default(),
            presentation: GbaPresentation::default(),
            display: video::Display::default(),
            cadence: None,
            prediction: None,
            history: None,
            levels: Vec::new(),
            stats: GbaFieldEvidence::default(),
            debugger: None,
            faults: None,
            missing_save_marker,
            freezes: alloc::vec::Vec::new(),
            next_freeze: 0,
            symbols: alloc::sync::Arc::default(),
            debug_state: None,
            saves_detached: false,
            detach_told: false,
            retained_cut: GbaCut::new(0),
            inspected: false,
            gate: crate::IntegrityGate::default(),
            qualification,
            console,
            info: top_host_api::CoreInfo {
                name: "TopEmu Game Boy Advance".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Game Boy Advance".into()],
                content_types: vec!["gba".into(), "agb".into(), "bin".into(), "mb".into()],
            },
            caps: top_host_api::SessionCaps {
                timestamped_input: true,
                determinism_claim: true,
                preserves_state_on_load_failure: true,
                ..Default::default()
            },
            ports: [PortDevice {
                id: JOYPAD,
                label: "Game Boy Advance controls".into(),
            }],
        })
    }

    /// The battery image a `RetroAchievements` set reads at `0E000000h`:
    /// the first 64 KiB of an SRAM or Flash chip. An EEPROM is serial and
    /// has no window.
    pub(crate) fn save_window(&self) -> &[u8] {
        use top_core::gba::cart::SaveHardware;
        match self.identity().save_hardware {
            SaveHardware::Sram32K | SaveHardware::Flash64K(_) | SaveHardware::Flash128K(_) => {
                let bytes = self.system.gba_backup_bytes();
                &bytes[..bytes.len().min(0x1_0000)]
            }
            _ => &[],
        }
    }

    #[must_use]
    pub const fn identity(&self) -> GbaIdentity {
        self.system.machine().identity()
    }

    /// The board of the Game Pak, `None` without one.
    #[must_use]
    pub fn wiring(&self) -> Option<CartWiring> {
        self.system.gba_wiring()
    }

    #[must_use]
    pub const fn cut(&self) -> GbaCut {
        GbaCut::new(self.system.cut().edge)
    }

    #[must_use]
    pub const fn cold_inputs(&self) -> &GbaCartInputs {
        &self.cold
    }

    #[must_use]
    pub const fn field_evidence(&self) -> GbaFieldEvidence {
        self.stats
    }

    #[must_use]
    pub fn confirmed_save(&self) -> Option<(&[u8], Option<cart::RtcSeed>)> {
        (!self.saves_detached && self.cut() == self.retained_cut && self.capture.field.is_none())
            .then(|| (self.system.gba_backup_bytes(), self.system.gba_rtc()))
    }

    /// The clock of the cartridge, for the player. `None` without one.
    #[must_use]
    pub fn clock_value(&self) -> Option<ClockValue> {
        self.system.gba_rtc().as_ref().map(saves::clock_value)
    }

    /// The notice that battery writes stopped, once per session. A cartridge
    /// with neither a save chip nor a clock gives none.
    pub fn take_save_notice(&mut self) -> Option<top_host_api::Effect> {
        if !self.saves_detached
            || self.detach_told
            || (self.system.gba_backup_bytes().is_empty() && self.system.gba_rtc().is_none())
        {
            return None;
        }
        self.detach_told = true;
        Some(crate::save_notice::detached(self.cut().into()))
    }

    /// Queue a checked input with the caller's exact timestamp and sequence.
    /// Card records require a verified attachment on the cartridge.
    ///
    /// # Errors
    /// Refuses invalid input, a session that takes its input from a movie
    /// under `Verify`, and cable, sensor or card input under any claim.
    pub fn queue_input(&mut self, input: GbaInputEvent) -> Result<(), InputError> {
        if self.active_integrity_claim() == Some(crate::IntegrityClaim::Verify)
            || (self.gate.forced && !integrity::claim_input(input.input))
        {
            return Err(InputError::UnsupportedInput);
        }
        self.system.queue_input(input)
    }

    /// Assign the next standalone sequence and queue a typed input.
    ///
    /// # Errors
    /// Refuses unsupported, unordered or out-of-range events.
    pub fn push_input(&mut self, at: GbaCut, input: GbaInput) -> Result<(), InputError> {
        self.queue_input(self.next_input(at, input)?)
    }

    fn next_input(&self, at: GbaCut, input: GbaInput) -> Result<GbaInputEvent, InputError> {
        Ok(GbaInputEvent {
            at,
            seat: SeatId(0),
            seq: self.next_seq()?,
            input,
        })
    }

    /// Change the clock of the Game Pak at the current cut.
    ///
    /// # Errors
    /// Refuses a claimed session. `Unsupported` without a clock.
    pub fn change_clock(&mut self, act: ClockAct) -> Result<(), EventError> {
        self.gate.check()?;
        self.apply_clock(act)
    }

    fn apply_clock(&mut self, act: ClockAct) -> Result<(), EventError> {
        self.system
            .gba_change_clock(act)
            .map_err(|_| EventError::Unsupported)?;
        self.gate.invalidate_cold_boot();
        Ok(())
    }

    fn next_seq(&self) -> Result<u64, InputError> {
        self.system.gba_last_input_seq().map_or(Ok(0), |seq| {
            seq.checked_add(1).ok_or(InputError::OutOfOrder)
        })
    }

    /// Replace the live cheat set at the current cut. The next field installs
    /// it, and a second set before that field takes the place of the first.
    ///
    /// # Errors
    /// Refuses a claimed session, or an invalid cheat set.
    pub fn set_live_cheats(
        &mut self,
        at: GbaCut,
        patches: &[GbaRawPatch],
    ) -> Result<(), GbaCheatError> {
        self.gate.check().map_err(|_| GbaCheatError::Refused)?;
        self.system.queue_gba_cheats(at, patches)?;
        if let Some(faults) = &mut self.faults {
            faults.invalidate_wram();
        }
        self.gate.invalidate_cold_boot();
        Ok(())
    }

    /// Replace the live set with a device program at the current cut.
    ///
    /// # Errors
    /// Refuses a claimed session, invalid targets, a foreign
    /// cartridge ID marker, or a program exceeding machine capacity.
    pub fn set_live_cheat_program(
        &mut self,
        at: GbaCut,
        program: &top_cheats::gba::Program,
    ) -> Result<(), GbaCheatError> {
        self.gate.check().map_err(|_| GbaCheatError::Refused)?;
        self.system.queue_gba_cheat_program(at, program)?;
        if let Some(faults) = &mut self.faults {
            faults.invalidate_wram();
        }
        self.gate.invalidate_cold_boot();
        Ok(())
    }

    /// Install one complete games-index list against the effective cartridge.
    ///
    /// # Errors
    /// Returns hash, format, line or session admission errors atomically.
    pub fn set_index_cheats(
        &mut self,
        entry: &top_cheats::IndexEntry<'_>,
    ) -> Result<Vec<top_cheats::gba::ListNote>, GbaCheatImportError> {
        let program = top_cheats::admit_gba_index_entry(&self.image_sha1, entry)
            .map_err(GbaCheatImportError::Import)?;
        self.set_live_cheat_program(self.cut(), &program)
            .map_err(GbaCheatImportError::Session)?;
        Ok(program.notes().to_vec())
    }

    #[must_use]
    pub fn live_cheats(&self) -> bool {
        self.system.gba_live_cheats()
    }

    #[must_use]
    pub const fn inspected(&self) -> bool {
        self.inspected
    }

    /// Enable future-picture prediction using a private recovery Slot.
    pub fn set_run_ahead(&mut self, depth: Option<NonZeroU8>) {
        self.prediction = depth.map(|depth| (depth, self.system.gba_slot()));
    }

    /// Motor duty over `[start, cut)`, from the on-time before that window.
    fn rumble_strength(&self, start: GbaCut, on_before: u64) -> Option<u16> {
        let on = self.system.gba_motor_on_edges()?;
        let span = self.cut().edge().saturating_sub(start.edge());
        let on = u128::from(on.saturating_sub(on_before));
        let strength = (on * u128::from(u16::MAX))
            .checked_div(u128::from(span))
            .unwrap_or_default();
        Some(u16::try_from(strength).unwrap_or(u16::MAX))
    }

    fn set_rumble_level(&mut self, strength: Option<u16>) {
        self.levels.clear();
        self.levels.extend(strength.map(|strength| Level::Rumble {
            at: DevicePath::port(0),
            motor: RumbleMotor::Strong,
            strength,
        }));
    }

    /// The canonical picture of the last complete field, without presentation.
    #[must_use]
    pub fn video(&self) -> Option<FrameRef<'_>> {
        self.picture.frame()
    }

    /// The picture as last shown, with the live presentation applied.
    #[must_use]
    pub fn retained_picture(&self) -> Option<FrameRef<'_>> {
        self.display.frame().or_else(|| self.picture.frame())
    }

    #[must_use]
    pub const fn presentation(&self) -> GbaPresentation {
        self.presentation
    }

    /// Replace the live display settings. The blending history starts over, and
    /// the retained picture is shown again under the new settings.
    pub fn set_presentation(&mut self, settings: GbaPresentation) {
        self.presentation = settings;
        self.display.invalidate();
    }

    /// Duration and alignment of the latest retained field for host pacing.
    pub fn take_field_cadence(&mut self) -> Option<(u64, bool)> {
        self.cadence.take()
    }

    fn adopt_field(&mut self) -> Option<GbaFieldEvidence> {
        let field = self.capture.field?;
        if self.system.gba_field_target(field) != self.cut() {
            return None;
        }
        let writer = self.capture.writer();
        let output = self.system.finish_gba_field(field, writer)?;
        let video = output.digest();
        self.cadence = Some((output.info.end - output.info.start, output.info.aligned));
        self.picture.render(&output);
        self.capture.field = None;
        self.capture.prefix = None;
        let mut lines = core::mem::take(&mut self.capture.log);
        self.publish_console(&mut lines);
        let audio = av::audio_digest(self.capture.first_pcm, &self.capture.pcm);
        let stats = GbaFieldEvidence { video, audio };
        self.stats = stats;
        Some(stats)
    }

    fn run_unobserved(&mut self) -> Result<(), GbaRunError> {
        self.run_live_field(false)
    }

    fn run_live_field(&mut self, retained: bool) -> Result<(), GbaRunError> {
        let field = *self
            .capture
            .field
            .get_or_insert_with(|| self.system.gba_field());
        let faults = if retained { self.faults.as_mut() } else { None };
        let mut sink = self.capture.sink_with_faults(faults);
        self.system.run_gba_field(field, &mut sink)?;
        Ok(())
    }

    fn predict(&mut self) -> Result<bool, GbaRunError> {
        let Some((depth, slot)) = &mut self.prediction else {
            return Ok(false);
        };
        if self.gate.check().is_err() || self.debugger.is_some() {
            return Ok(false);
        }
        self.system.save_gba_slot(slot)?;
        let result = (|| {
            for _ in 0..depth.get() {
                let field = self.system.gba_field();
                let mut writer = self.capture.arena.writer();
                self.system.run_gba_field(field, &mut writer)?;
                if let Some(output) = self.system.finish_gba_field(field, writer) {
                    self.predicted.render(&output);
                }
            }
            Ok(true)
        })();
        self.system.load_gba_slot(slot)?;
        result
    }
}

#[derive(Clone, Default)]
struct Capture {
    field: Option<GbaField>,
    arena: GbaVideoArena,
    prefix: Option<av::FieldPrefix>,
    pcm: Vec<[i16; 2]>,
    monitor_pcm: Vec<[i16; 2]>,
    first_pcm: u64,
    log: console::Log,
}

impl Capture {
    fn writer(&mut self) -> av::FieldWriter<'_> {
        let mut writer = self.arena.writer();
        if let Some(prefix) = self.prefix {
            writer.resume(prefix);
        }
        writer
    }

    fn sink_with_faults<'a>(
        &'a mut self,
        faults: Option<&'a mut faults::Faults>,
    ) -> CaptureSink<'a> {
        let mut writer = self.arena.writer();
        if let Some(prefix) = self.prefix {
            writer.resume(prefix);
        } else {
            self.pcm.clear();
            self.log.clear();
        }
        CaptureSink {
            writer,
            prefix: &mut self.prefix,
            pcm: &mut self.pcm,
            first: &mut self.first_pcm,
            faults,
            log: &mut self.log,
        }
    }
}

struct CaptureSink<'a> {
    writer: av::FieldWriter<'a>,
    prefix: &'a mut Option<av::FieldPrefix>,
    pcm: &'a mut Vec<[i16; 2]>,
    first: &'a mut u64,
    faults: Option<&'a mut faults::Faults>,
    log: &'a mut console::Log,
}

impl Drop for CaptureSink<'_> {
    fn drop(&mut self) {
        *self.prefix = Some(self.writer.prefix());
    }
}

impl FrameSink for CaptureSink<'_> {
    fn span(&mut self, span: av::Span, codes: &[av::PixelCode]) {
        self.writer.span(span, codes);
    }

    fn raster_span(&mut self, origin: u64, span: av::Span, codes: &[av::PixelCode]) {
        self.writer.raster_span(origin, span, codes);
    }

    fn positioned_groups(
        &mut self,
        x: u16,
        first: av::Span,
        step: u64,
        group: u16,
        codes: &[av::PixelCode],
    ) {
        self.writer.positioned_groups(x, first, step, group, codes);
    }

    fn wants_gba_guest_facts(&self) -> bool {
        self.faults.is_some()
    }

    fn gba_guest_fact(&mut self, fact: top_host_api::guest::GbaGuestFact) {
        if let Some(faults) = &mut self.faults {
            faults.observe(fact);
        }
    }

    fn gba_memory_watch(&mut self) -> Option<top_host_api::guest::GbaMemoryWatch<'_>> {
        self.faults.as_deref_mut().map(faults::Faults::watch)
    }

    fn debug_log(&mut self, edge: u64, level: Option<u8>, text: &[u8]) {
        self.log.message(edge, level, text);
    }

    fn pcm(&mut self, batch: av::PcmBatch<'_>) {
        if self.pcm.is_empty() {
            *self.first = batch.first;
        }
        self.pcm.extend_from_slice(batch.frames);
    }
}

#[derive(Clone, Default)]
struct Picture {
    pixels: Vec<u8>,
    layout: Option<FrameLayout>,
}

impl Picture {
    fn frame(&self) -> Option<FrameRef<'_>> {
        Some(self.layout.as_ref()?.view(&self.pixels))
    }

    fn render(&mut self, field: &av::Field<'_>) {
        self.pixels.resize(PIXELS * 2, 0);
        self.pixels.fill(0);
        // Each span holds one pixel pair. Its timestamp is relative to the
        // captured line origin.
        for line in field.lines {
            let start = line.first_span as usize;
            let end = start + line.span_count as usize;
            for span in &field.spans[start..end] {
                let y = usize::from(line.raster);
                let x = usize::try_from(span.start / 1500).unwrap_or(usize::MAX);
                for (offset, code) in field.codes[span.first as usize..][..usize::from(span.count)]
                    .iter()
                    .enumerate()
                {
                    let x = x.saturating_add(offset);
                    if y < HEIGHT && x < WIDTH {
                        let index = y * WIDTH + x;
                        self.pixels[index * 2..index * 2 + 2].copy_from_slice(&rgb1555(*code));
                    }
                }
            }
        }
        let info = field.info;
        self.layout = Some(FrameLayout {
            width: FRAME_WIDTH,
            height: FRAME_HEIGHT,
            pitch: FRAME_WIDTH * 2,
            format: PixelFormat::Rgb1555,
            aspect: ASPECT,
            field: Some(FieldInfo {
                start: Time::gba(info.start),
                end: Time::gba(info.end),
                index: info.index,
                parity: info.parity,
                aligned: info.aligned,
                start_cut: info.start_cut,
                complete: info.complete,
                standard: info.standard,
                aperture: info.aperture,
            }),
        });
    }
}

fn launch_config(
    console: GbaConsole,
    instance: NonZeroU64,
    firmware: GbaFirmware,
    pak: Option<GbaGamePak>,
    cold: GbaCartInputs,
) -> GbaConfig {
    let (rom, content, wiring) = pak.map_or_else(
        || {
            (
                Box::default(),
                GbaContent::NoPak,
                CartWiring {
                    save: cart::SaveHardware::None,
                    mirroring: false,
                    gpio: None,
                    video_pak: false,
                    tilt: false,
                    ereader: None,
                },
            )
        },
        |pak| {
            (
                pak.rom,
                GbaContent::Cartridge(pak.media),
                CartWiring::from(&pak.profile),
            )
        },
    );
    let cartridge = GbaCartConfig {
        mirroring: wiring.mirroring,
        gpio: wiring.gpio,
        video_pak: wiring.video_pak,
        tilt: wiring.tilt,
        ereader: wiring.ereader,
        save: cold.save,
        rtc: cold.rtc,
    };
    GbaConfig {
        identity: GbaIdentity {
            console,
            boot: firmware.boot,
            content,
            wiring_sha256: GbaConfig::wiring_digest(wiring.save, &cartridge),
            save_hardware: wiring.save,
            extensions_sha256: [0; 32],
            clock_rev: 1,
            tie_rev: 1,
            frame_cut_rev: 1,
            audio_rev: 1,
            behavior_epoch: GBA_BEHAVIOR_EPOCH,
            schema_sha256: top_core::gba::layout_identity(),
        },
        instance,
        bios: firmware.bytes,
        rom,
        cartridge,
    }
}

fn rgb1555(code: av::PixelCode) -> [u8; 2] {
    let [a, b, ..] = code.0.to_le_bytes();
    let bgr = u16::from_le_bytes([a, b]);
    let rgb = (bgr & 0x001f) << 10 | bgr & 0x03e0 | (bgr >> 10) & 0x001f;
    rgb.to_ne_bytes()
}

#[cfg(test)]
mod tests;
