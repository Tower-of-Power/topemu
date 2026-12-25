// SPDX-License-Identifier: MPL-2.0
//! Standalone Game Boy session for the frame and input rules in ADR-0025.
//! Canonical pixels and PCM are retained across exact stops. The presenter
//! and confirmed battery writer consume independent copies of retained output.

mod debug;
mod host;
mod movie;
mod peripherals;
mod saves;
mod state;
mod video;

#[cfg(test)]
mod tests;

pub use crate::debug::gb::{
    BUS as GB_BUS, GbBankedRule, HRAM as GB_HRAM, IE as GB_IE, IO as GB_IO, OAM as GB_OAM,
    PPU as GB_PPU, ROM as GB_ROM, SM83 as GB_SM83, SRAM as GB_SRAM, VRAM as GB_VRAM,
    WRAM as GB_WRAM, format_gb_banked_address,
};
pub use movie::{GB_FRAME_CONVENTION, GbMovie, GbMovieEntry};
pub use peripherals::{
    GB_MOVIE_TAG_BARCODE_SWIPE, GB_MOVIE_TAG_SONAR_PROFILE, GbPeripheralEventKind,
    GbPeripheralMovieEntry,
};
pub use saves::{
    GbEepromOrder, GbSaveWrite, gb_eeprom_decode, gb_eeprom_encode, gb_eeprom_interchange,
};
pub(crate) use saves::{initial_snapshot, normalize};
pub use state::GbCheckpoint;
pub use video::{GbLcdCorrection, GbPalette, GbPresentation, GbScreen};

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::{NonZeroU8, NonZeroU64};
use top_core::{
    Play, Slot, System,
    gb::{
        BootClass, Gb, GbConfig, GbExt, GbFrameBoundary, GbFrameWorkspace, GbInput, GbPowerOnError,
        Machine, gb_buttons,
    },
};
use top_host_api::{
    CoreInfo, DebugError, EventError, ExecutionPhase, HostEventKind, Level, PortDevice, StateError,
    Time,
};

use crate::{FrameDigests, IntegrityClaim, IntegrityGate, debug::gb_apu::ApuTap};
use video::{Capture, Display, Picture};

/// Standalone Game Boy family execution, including canonical A/V prefix.
pub struct GbSession {
    system: System<Gb>,
    states: Box<state::States>,
    capture: Capture,
    picture: Picture,
    display: Display,
    presentation: GbPresentation,
    /// `L` and `R` as last seen, so that only a press switches the GBA view.
    /// Like the view it is host state: a state load or movie keeps the current
    /// one.
    shoulders: u16,
    digests: Option<FrameDigests>,
    cadence: Option<(u64, bool)>,
    unconfirmed: bool,
    run_ahead: Option<NonZeroU8>,
    prediction: Option<Box<Prediction>>,
    rewind: Option<crate::history::History<top_core::gb::Machine>>,
    barcode_rewind: Vec<(Time, top_core::gb::BarcodeBoyState)>,
    movie: Option<GbMovie>,
    rtc: RtcInputs,
    saves: saves::Saves,
    writer_epoch: Option<u64>,
    save_key: Option<alloc::string::String>,
    cheats: top_cheats::Patches,
    gate: IntegrityGate,
    debug: crate::debug::gb::GbDebugger,
    levels: Vec<Level>,
    info: CoreInfo,
    options: Vec<top_host_api::OptionDef>,
    pad: [PortDevice; 1],
}

struct Prediction {
    slot: Slot<Machine>,
    capture: Capture,
    picture: Picture,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct RtcInputs {
    start: Option<u64>,
    reopen: Option<(u64, u64)>,
}

impl RtcInputs {
    fn anchor(self) -> u64 {
        self.reopen
            .map_or_else(|| self.start.unwrap_or(0), |(_, anchor)| anchor)
    }
}

impl GbSession {
    /// Mount immutable cartridge data and power on. The firmware and silicon
    /// profile must already have been chosen by the launcher.
    ///
    /// # Errors
    /// Rejects incompatible content, firmware and unresolved mapper geometry.
    pub fn boot(
        config: GbConfig,
        rom: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, GbPowerOnError> {
        System::gb_power_on(config, rom, None, instance).map(Self::from_system)
    }

    /// Take ownership of an already powered standalone GB machine.
    #[must_use]
    pub fn from_system(system: System<Gb>) -> Self {
        let start = system.gb_video_start();
        let states = Box::new(state::States::new(&system));
        let palette = if system.gb_profile().is_mgb() {
            GbPalette::PocketGrey
        } else {
            GbPalette::Green
        };
        let save_key = saves::filename(&system);
        Self {
            system,
            states,
            capture: Capture::new(start),
            picture: Picture::new(),
            display: Display::default(),
            presentation: GbPresentation {
                palette,
                ..GbPresentation::default()
            },
            shoulders: 0,
            digests: None,
            cadence: None,
            unconfirmed: false,
            run_ahead: None,
            prediction: None,
            rewind: None,
            barcode_rewind: Vec::new(),
            movie: None,
            rtc: RtcInputs::default(),
            saves: saves::Saves::default(),
            writer_epoch: None,
            save_key,
            cheats: top_cheats::Patches::new(),
            gate: IntegrityGate::default(),
            debug: crate::debug::gb::GbDebugger::new(),
            levels: Vec::new(),
            info: CoreInfo {
                name: "TopEmu Game Boy".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["gb".into(), "gbc".into()],
                content_types: vec!["gb".into(), "gbc".into()],
            },
            options: host::option_schema(),
            pad: [PortDevice {
                id: 1,
                label: "Game Boy controls".into(),
            }],
        }
    }

    #[must_use]
    pub const fn system(&self) -> &System<Gb> {
        &self.system
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    #[must_use]
    pub const fn ticks_per_second() -> NonZeroU64 {
        video::NATIVE_HZ
    }

    #[must_use]
    pub const fn digests(&self) -> Option<FrameDigests> {
        self.digests
    }

    #[must_use]
    pub fn retained_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.display.frame(self.presentation)
    }

    /// Replace the display settings and invalidate temporal LCD history.
    ///
    /// # Errors
    /// Rejects a crop with no visible pixels.
    pub fn set_presentation(&mut self, settings: GbPresentation) -> Result<(), EventError> {
        if settings.bounds().is_none() {
            return Err(EventError::Unsupported);
        }
        self.presentation = settings;
        self.display.invalidate();
        Ok(())
    }

    /// Set the speculative presentation depth, up to two logical frames.
    ///
    /// # Errors
    /// Refuses enabled run-ahead under the integrity gate or a depth above two.
    pub fn set_run_ahead(&mut self, depth: u8) -> Result<(), EventError> {
        if depth != 0 {
            self.gate.check()?;
        }
        if depth > 2 {
            return Err(EventError::Unsupported);
        }
        self.run_ahead = NonZeroU8::new(depth);
        self.display.invalidate();
        Ok(())
    }

    /// Install validated Game Boy patches through the mutation gate.
    ///
    /// # Errors
    /// Refuses integrity mode, active recording and patches outside the GB map.
    pub fn set_cheats(&mut self, patches: &[top_cheats::Patch]) -> Result<(), EventError> {
        self.set_patches(top_cheats::Patches::from_patches(patches.iter().copied()))
    }

    /// Install a decoded enabled patch set.
    ///
    /// # Errors
    /// Refuses unrecognized patch addresses, recording and integrity mode.
    pub fn set_patches(&mut self, patches: top_cheats::Patches) -> Result<(), EventError> {
        self.gate.check()?;
        if self.movie.is_some() {
            return Err(EventError::Refused);
        }
        patches
            .validate_for(top_cheats::System::GameBoy)
            .map_err(|_| EventError::Unsupported)?;
        self.cheats = patches;
        self.system.gb_set_rom_cheats(self.cheats.clone());
        self.rewind = None;
        self.display.invalidate();
        self.gate.record_outside_write();
        Ok(())
    }

    /// The enabled cheat patches.
    #[must_use]
    pub const fn cheats(&self) -> &top_cheats::Patches {
        &self.cheats
    }

    /// The epoch retained by the normalized RTC input timeline.
    #[must_use]
    pub fn rtc_anchor(&self) -> Option<u64> {
        let anchor = self.rtc.anchor();
        (anchor != 0).then_some(anchor)
    }

    /// Apply a caller-supplied normalized initial MBC3/MBC30 RTC seed.
    ///
    /// # Errors
    /// Refuses invalid clock registers, noninitial cuts and locked sessions.
    pub fn set_rtc_start(
        &mut self,
        start: top_core::gb::RtcSnapshot,
        epoch: Option<u64>,
    ) -> Result<(), EventError> {
        self.gate.check()?;
        if self.cut().edge != 0 || self.rtc.start.is_some() || self.movie.is_some() {
            return Err(EventError::Refused);
        }
        self.system
            .gb_set_rtc_start(start)
            .map_err(|_| EventError::Unsupported)?;
        self.rtc.start = Some(epoch.unwrap_or(0));
        self.saves.rtc_seeded(epoch);
        self.rewind = None;
        Ok(())
    }

    /// Mark a fresh official-firmware boot as operating under the supplied
    /// ADR-0005 integrity claim (`Hardcore`, `Ranked`, or `Verify`).
    ///
    /// # Errors
    /// Refuses unqualified firmware, active cheats, run-ahead, custom RTC
    /// start, or a tainted launch.
    pub fn enter_integrity_claim(&mut self, claim: IntegrityClaim) -> Result<(), DebugError> {
        if self.debug.attached() {
            return Err(DebugError::IntegrityRequiresColdBoot);
        }
        self.gate.check_entry(self.cut().edge)?;
        let (_, class, _) = self.system.gb_firmware();
        check_claim_eligibility(
            class,
            !self.cheats.is_empty(),
            self.run_ahead.is_some(),
            self.rtc.start.is_some(),
        )?;
        self.movie = None;
        self.debug.apu = crate::debug::gb_apu::ApuMonitor::default();
        self.gate.enter(claim);
        Ok(())
    }

    /// Close the mutation gate in the runtime even when a claim cannot be issued.
    pub fn set_integrity_mode(&mut self, enabled: bool) {
        if enabled && !self.gate.forced {
            self.debug.detach();
            if self
                .enter_integrity_claim(IntegrityClaim::Hardcore)
                .is_err()
            {
                self.cheats = top_cheats::Patches::new();
                self.system.gb_set_rom_cheats(self.cheats.clone());
                self.run_ahead = None;
                self.movie = None;
                self.gate.force_without_claim();
            }
        } else if !enabled {
            self.gate.leave();
        }
    }

    #[must_use]
    pub const fn integrity_mode(&self) -> bool {
        self.gate.forced
    }

    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<IntegrityClaim> {
        self.gate.active_claim()
    }

    /// Deliver a normalized `128 × 112` `L8` frame at the current cut through
    /// the session event gate and movie recorder.
    ///
    /// # Errors
    /// Refuses non-camera cartridges without active movie recording or locked
    /// integrity sessions.
    pub fn push_camera_frame(
        &mut self,
        pixels: Box<[u8; top_host_api::GB_CAMERA_PIXELS]>,
    ) -> Result<(), EventError> {
        top_host_api::CoreSession::push_event(
            self,
            top_host_api::HostEvent {
                at: None,
                kind: HostEventKind::GbCameraFrame { seat: 0, pixels },
            },
        )
    }

    /// On a GBA, `L` or `R` switches between the centred and stretched
    /// picture. The cartridge never sees the two buttons.
    fn switch_gba_view(&mut self, buttons: u16) {
        const SHOULDERS: u16 = 1 << 10 | 1 << 11;
        let held = buttons & SHOULDERS;
        if held & !self.shoulders != 0 {
            self.presentation.screen = match self.presentation.screen {
                GbScreen::Native => GbScreen::Native,
                GbScreen::Centred => GbScreen::Stretched,
                GbScreen::Stretched => GbScreen::Centred,
            };
        }
        self.shoulders = held;
    }

    /// The display settings in use, including a view switched with `L`/`R`.
    #[must_use]
    pub const fn presentation(&self) -> GbPresentation {
        self.presentation
    }

    fn dispatch(&mut self, at: Time, kind: &HostEventKind) -> Result<(), EventError> {
        let submitted = match *kind {
            HostEventKind::Pad { port: 0, buttons } => {
                self.switch_gba_view(buttons);
                self.system
                    .gb_submit_input(at, GbInput::Buttons(pad_bits(buttons)))
            }
            HostEventKind::Reset(top_host_api::ResetKind::Soft) => {
                self.system.gb_submit_input(at, GbInput::Reset)
            }
            HostEventKind::GbTilt { seat: 0, x, y } => {
                self.gate.check()?;
                self.system.gb_set_tilt(at, x, y)
            }
            HostEventKind::GbCameraFrame {
                seat: 0,
                ref pixels,
            } => {
                self.gate.check()?;
                if at.domain != self.cut().domain {
                    return Err(EventError::Unsupported);
                }
                if at.edge < self.cut().edge {
                    return Err(EventError::Past);
                }
                if at != self.cut() {
                    return Err(EventError::Unsupported);
                }
                self.system.gb_set_camera_frame(pixels);
                return Ok(());
            }
            _ => return Err(EventError::Unsupported),
        };
        submitted.map_err(|error| match error {
            top_core::SubmitError::Past => EventError::Past,
            top_core::SubmitError::Full => EventError::Full,
            top_core::SubmitError::Invalid => EventError::Unsupported,
        })
    }

    fn advance(
        &mut self,
        horizon: Time,
        phase: ExecutionPhase,
        video: bool,
    ) -> Result<Option<GbFrameBoundary>, StateError> {
        if phase != ExecutionPhase::Retained && self.gate.forced {
            return Err(StateError::Refused);
        }
        let cut = self.cut();
        if horizon.domain != cut.domain || horizon.edge < cut.edge || horizon.edge == u64::MAX {
            return Err(StateError::Invalid);
        }
        if cut == horizon {
            return Ok(None);
        }
        self.unconfirmed |= phase == ExecutionPhase::Speculative;
        if self.capture.start.is_complete() && self.capture.start.start_edge() == self.cut().edge {
            if phase == ExecutionPhase::Retained {
                self.checkpoint_rewind();
            }
            if horizon.domain == self.cut().domain && horizon.edge > self.cut().edge {
                apply_cheats(&mut self.system, &self.cheats);
                self.reassert_debug_freezes();
            }
        }
        let apu = &mut self.debug.apu;
        let sample_start = apu.pending_len();
        let result = run_to(
            &mut self.system,
            &mut self.states,
            &mut self.capture,
            horizon,
            apu.capture(phase != ExecutionPhase::Speculative),
        )?;
        apu.retain_scope(sample_start);
        if let Some(boundary) = result {
            self.digests = self.capture.seal(
                &self.system,
                boundary,
                video.then_some((&mut self.picture, self.states.opening_x)),
                phase != ExecutionPhase::Speculative,
            );
            self.states.opening_x = panel_x(&self.system);
            if phase == ExecutionPhase::Retained {
                self.cadence = Some((
                    boundary.at - self.capture.start.start_edge(),
                    boundary.aligned,
                ));
                if !self.unconfirmed {
                    self.confirm_save();
                    self.checkpoint_rewind();
                    self.refresh_levels(true);
                }
            }
        }
        Ok(result)
    }

    /// Run up to one logical frame, stopping early at a caller-supplied
    /// horizon. The prefix remains owned by this session across early stops.
    ///
    /// # Errors
    /// Refuses invalid horizons and invalid underlying machine state.
    pub fn advance_to(&mut self, horizon: Time) -> Result<Option<GbFrameBoundary>, StateError> {
        let boundary = self.advance(horizon, ExecutionPhase::Retained, false)?;
        if boundary.is_some() {
            self.debug.apu.frame_done();
            self.capture.reset(self.system.gb_video_start());
            self.display.invalidate();
        }
        Ok(boundary)
    }

    const fn apu_debug_allowed(&self) -> bool {
        !self.gate.forced && self.gate.active_claim().is_none()
    }

    fn deliver_audio(&mut self, out: &mut dyn top_host_api::AudioSink) {
        self.capture
            .pcm
            .deliver(&mut self.debug.apu.audio_sink(out));
    }

    fn predict(&mut self, depth: NonZeroU8) -> Result<bool, StateError> {
        let prediction = self.prediction.get_or_insert_with(|| {
            Box::new(Prediction {
                slot: self.system.slot(),
                capture: Capture::new(self.system.gb_video_start()),
                picture: Picture::new(),
            })
        });
        let saved_barcode = self.system.gb_barcode_boy_state();
        self.system
            .save(&mut prediction.slot)
            .map_err(crate::state::positional_error)?;
        let result = simulate(
            &mut self.system,
            &mut self.states,
            prediction,
            &self.cheats,
            depth,
        );
        self.system
            .load(&mut prediction.slot)
            .map_err(crate::state::positional_error)?;
        self.system
            .gb_restore_barcode_boy(&saved_barcode)
            .map_err(crate::state::positional_error)?;
        result
    }

    fn refresh_levels(&mut self, field: bool) {
        self.levels.clear();
        let level = if field {
            self.system.gb_rumble_field_level(0)
        } else {
            self.system.gb_rumble_level(0)
        };
        self.levels.extend(level);
    }

    fn checkpoint_rewind(&mut self) {
        if self
            .rewind
            .as_ref()
            .is_some_and(|history| !history.ends_at(self.cut()))
        {
            let _ = self.capture_rewind();
        }
    }

    /// Duration and alignment of the latest retained field for host pacing.
    pub fn take_field_cadence(&mut self) -> Option<(u64, bool)> {
        self.cadence.take()
    }

    fn restored(&mut self) {
        self.cadence = None;
        self.unconfirmed = false;
        self.debug.timeline_changed();
        self.states.opening_x = panel_x(&self.system);
        self.capture.reset(self.system.gb_video_start());
        self.digests = None;
        self.display.invalidate();
        self.refresh_levels(false);
    }
}

fn panel_x(system: &System<Gb>) -> usize {
    let mode3 = system.gb_ppu().mode3;
    if mode3.active {
        usize::from(mode3.panel_x)
    } else {
        0
    }
}

fn pad_bits(buttons: u16) -> u8 {
    let mapping = [
        (7, gb_buttons::RIGHT),
        (6, gb_buttons::LEFT),
        (4, gb_buttons::UP),
        (5, gb_buttons::DOWN),
        (8, gb_buttons::A),
        (0, gb_buttons::B),
        (2, gb_buttons::SELECT),
        (3, gb_buttons::START),
    ];
    mapping.into_iter().fold(0, |mask, (id, gb)| {
        mask | if buttons & (1 << id) != 0 { gb } else { 0 }
    })
}

fn apply_cheats(system: &mut System<Gb>, cheats: &top_cheats::Patches) {
    for &patch in cheats.ram_writes() {
        if let top_cheats::Patch::RamByte { address, value } = patch {
            system.gb_cheat_write(address, value);
        }
    }
}

fn run_to(
    system: &mut System<Gb>,
    state: &mut state::States,
    capture: &mut Capture,
    horizon: Time,
    samples: Option<&mut Vec<top_core::av::GbApuSample>>,
) -> Result<Option<GbFrameBoundary>, StateError> {
    let mut workspace = GbFrameWorkspace {
        recovery: &mut state.recovery,
        equality: &mut state.equality,
    };
    let run = capture.with_sink(|sink| {
        system.gb_run_frame_video(
            &mut Play,
            horizon,
            &mut workspace,
            &mut ApuTap::new(sink, samples),
        )
    });
    match run.outcome {
        top_core::RunOutcome::Reached(_) => Ok(run.boundary),
        top_core::RunOutcome::StateError(error) => Err(crate::state::positional_error(error)),
        _ => Err(StateError::Invalid),
    }
}

fn simulate(
    system: &mut System<Gb>,
    states: &mut state::States,
    predict: &mut Prediction,
    cheats: &top_cheats::Patches,
    depth: NonZeroU8,
) -> Result<bool, StateError> {
    for remaining in (0..depth.get()).rev() {
        let x = panel_x(system);
        predict.capture.reset(system.gb_video_start());
        apply_cheats(system, cheats);
        let Some(boundary) = run_to(
            system,
            states,
            &mut predict.capture,
            state::horizon(system.cut()),
            None,
        )?
        else {
            return Ok(false);
        };
        if remaining == 0 {
            predict
                .capture
                .seal(system, boundary, Some((&mut predict.picture, x)), false);
        }
    }
    Ok(true)
}

const fn check_claim_eligibility(
    class: BootClass,
    has_cheats: bool,
    has_run_ahead: bool,
    has_rtc_start: bool,
) -> Result<(), DebugError> {
    if !class.claim_eligible() {
        return Err(DebugError::IntegrityOption(
            "Game Boy integrity claims require an official boot ROM.",
        ));
    }
    if has_cheats || has_run_ahead || has_rtc_start {
        return Err(DebugError::IntegrityOption(
            "Game Boy claim requires stock launch inputs.",
        ));
    }
    Ok(())
}
