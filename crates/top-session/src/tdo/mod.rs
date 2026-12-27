// SPDX-License-Identifier: MPL-2.0
//! Native 3DO host session at the CLIO field cut (ADR-0026).
//!
//! The machine supplies canonical video, indexed PCM, PBUS and tray edges.
//! The session owns queued input, output prefixes, movies, rewind, and the
//! independent confirmed `LinkedMem` writer.

use alloc::{
    boxed::Box,
    collections::{BTreeMap, VecDeque},
    vec,
    vec::Vec,
};
use core::{
    convert::Infallible,
    num::{NonZeroU8, NonZeroU64},
};
use top_core::{
    Exec, Play, Slot, System,
    av::{FieldWriter, VideoStandard},
    profile::{Callbacks, Hooks, Stage},
    tdo::{
        DRAM_LEN, NVRAM_LEN, PBUS_SLOTS, Tdo, TdoConfig, TdoDisc, TdoExecutionProfile,
        TdoFaultProbe, TdoFirmware, TdoFirmwareClass, TdoFrameDisposition, TdoMachine, TdoProfile,
        VRAM_LEN,
        debug::{DebugState, Outcome, Stop, SwiResolver, SwiTrace, Taps},
        prelude::*,
    },
};
use top_host_api::{
    AddressSpace, AvInfo, ControlError, CoreInfo, CoreSession, DebugError, DebugStop,
    EnhancementClass, EventError, ExecutionPhase, FrameOutputs, FrameRef, HostEvent, HostEventKind,
    IntegrityReport, LayerTap, Level, MediaControl, MemoryDescriptor, MemoryMap, OptionCategory,
    OptionDef, OptionSet, PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome,
    SessionCaps, StateContext, StateError, StateSink, StateSource, StateToken, StopReason, Time,
    VideoOut,
};

use crate::{
    FrameDigests, IntegrityClaim, IntegrityGate,
    state::positional_error,
    system::{profile_hooks, profiled_play},
};

mod cdl;
mod cheats;
mod debug;
mod enhance;
mod faults;
mod input;
mod movie;
mod nvram;
mod options;
mod presentation;
mod state;
#[cfg(test)]
mod tests;
mod writers;

pub use debug::{
    ARM60, ARM60_BUS, AUDIO_DMA, CEL, DRAM, DSPP, DSPP_DATA, DSPP_PROGRAM, PLAYER_BUS_DMA,
    ROM_WINDOW, VRAM, XBUS_DMA,
};
pub use input::{TdoInput, TdoMovieEntry};
pub use movie::TdoMovie;
pub use nvram::{TdoLaunchError, TdoNvramProfiles, TdoNvramStatus, tdo_nvram_filename};
pub use options::{
    ResolvedTdoSettings, TDO_ARM_CLOCK_KEY, TDO_ARM_OVERCLOCK_CLAIM_REFUSAL,
    TDO_CD_SPEED_CLAIM_REFUSAL, TDO_CD_SPEED_KEY, TDO_CEL_RESOLUTION_CLAIM_REFUSAL,
    TDO_CEL_RESOLUTION_KEY, TDO_CEL_SPEED_KEY, TDO_EXECUTION_KEY, TDO_FAST_CD_WARNING,
    TDO_FAST_CEL_CLAIM_REFUSAL, TDO_OPEN_FIRMWARE_CLAIM_REFUSAL, TDO_PATCHED_NORSA_CLAIM_REFUSAL,
    TDO_PLAY_PROFILE_CLAIM_REFUSAL, TDO_PLAY_PROFILE_DEBUG_REFUSAL, TDO_RUN_AHEAD_CLAIM_REFUSAL,
    TDO_TOPEMU_OPEN_ROM_CLAIM_REFUSAL, TdoReplayIdentity, tdo_arm_clock_option,
    tdo_cd_speed_option, tdo_cel_resolution_option, tdo_cel_speed_option, tdo_option_schema,
};
pub use presentation::{TDO_RGB_REVISION, TdoPresentation};
pub use state::TdoCheckpoint;

use debug::LiveDebug;
use enhance::CelEnhance;
use input::{Port, control_error, initial_ports, port_slot};
use movie::Playback;
use nvram::Nvram;
use options::{cel_resolution_key, parse_cel_resolution};
use presentation::{ASPECT, Capture, Pcm, dimensions, new_image};

const CLAIM_CHEATS: &str = "Cheats are machine-altering and refused under 3DO claims.";

const CAPS: SessionCaps = SessionCaps {
    probe: true,
    layers: false,
    timestamped_input: true,
    managed_states: true,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

/// Native 3DO session for one resolved profile and optional bound disc.
pub struct TdoSession {
    system: System<Tdo>,
    firmware: TdoFirmware,
    disc: Option<TdoDisc>,
    instance: NonZeroU64,
    info: CoreInfo,
    devices: Vec<PortDevice>,
    pending: VecDeque<TdoMovieEntry>,
    attached: [Port; PBUS_SLOTS],
    capture: Capture,
    capture_open: bool,
    capture_unenhanced: bool,
    picture: Option<TdoPresentation>,
    predicted: Option<TdoPresentation>,
    predictor: Option<Predictor>,
    run_ahead: Option<NonZeroU8>,
    cel_resolution: Option<top_enhance::Scale>,
    cel_enhance: Option<Box<CelEnhance>>,
    cheats: top_cheats::Patches,
    digests: Option<FrameDigests>,
    cadence: Option<(u64, bool)>,
    states: state::Tools,
    slots: BTreeMap<u64, TdoCheckpoint>,
    next_slot: u64,
    history: Option<state::Timeline>,
    recording: Option<TdoMovie>,
    playback: Option<Playback>,
    private: bool,
    gate: IntegrityGate,
    settings: ResolvedTdoSettings,
    replay_identity: TdoReplayIdentity,
    option_categories: Vec<OptionCategory>,
    option_defs: Vec<OptionDef>,
    nvram: Nvram,
    profiling: Option<Callbacks>,
    faults: Option<Box<TdoFaultProbe>>,
    portfolio_swi_resolver: Option<SwiResolver>,
    portfolio_swi: SwiTrace,
    debug: LiveDebug,
}

/// Passive guest captures of one retained interval.
struct Captures<'a> {
    faults: Option<&'a mut TdoFaultProbe>,
    resolve: Option<SwiResolver>,
    swi: &'a mut SwiTrace,
}

impl Captures<'_> {
    fn run(
        self,
        exec: &mut impl Exec,
        system: &mut System<Tdo>,
        stop: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut FieldWriter<'_>,
        pcm: &mut Pcm,
    ) -> top_core::RunOutcome<Infallible> {
        let Self {
            faults,
            resolve,
            swi,
        } = self;
        match (faults, resolve) {
            (Some(faults), Some(resolve)) => system.run_tdo_until_av_with_faults_and_swi(
                exec,
                stop,
                recovery,
                video,
                pcm,
                faults,
                (swi, resolve),
            ),
            (Some(faults), None) => {
                system.run_tdo_until_av_with_faults(exec, stop, recovery, video, pcm, faults)
            }
            (None, Some(resolve)) => {
                system.run_tdo_until_av_with_swi(exec, stop, recovery, video, pcm, swi, resolve)
            }
            (None, None) => system.run_tdo_until_av(exec, stop, recovery, video, pcm),
        }
    }
}

struct Predictor {
    slot: Slot<TdoMachine>,
    capture: Capture,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum FieldMode {
    Retained { record: bool },
    Replay,
    Debug { record: bool },
    Speculative,
}

impl FieldMode {
    const fn record(self) -> bool {
        match self {
            Self::Retained { record } | Self::Debug { record } => record,
            Self::Replay | Self::Speculative => false,
        }
    }

    const fn is_debug(self) -> bool {
        matches!(self, Self::Debug { .. })
    }

    const fn is_speculative(self) -> bool {
        matches!(self, Self::Speculative)
    }

    const fn allows_enhance(self) -> bool {
        matches!(self, Self::Retained { .. })
    }
}

impl TdoSession {
    /// Cold boots the resolved profile with an optional disc and raw 32 KiB save.
    ///
    /// # Errors
    /// Returns device construction errors or refuses an invalid save image.
    pub fn boot(
        config: TdoConfig,
        firmware: TdoFirmware,
        disc: Option<TdoDisc>,
        instance: NonZeroU64,
        initial_nvram: Option<&[u8]>,
    ) -> Result<Self, TdoLaunchError> {
        let mut profiles = TdoNvramProfiles::default();
        if initial_nvram.is_some_and(|image| !profiles.import(config.profile, image)) {
            return Err(TdoLaunchError::Nvram(StateError::Invalid));
        }
        let system = nvram::power_on(config, firmware.clone(), disc.clone(), instance, &profiles)?;
        let settings = ResolvedTdoSettings::from_config(config, firmware.class());
        let (option_categories, option_defs) = settings.option_schema();
        let replay_identity = TdoReplayIdentity::from_parts(&system, &firmware, disc.as_ref());
        Ok(Self {
            capture: Capture::new(system.tdo_field(), system.tdo_audio().output_index),
            states: state::Tools::new(&system),
            nvram: Nvram::new(&system, profiles),
            system,
            firmware,
            disc,
            instance,
            info: CoreInfo {
                name: "TopEmu 3DO".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["tdo".into()],
                content_types: vec!["cue".into(), "chd".into(), "iso".into()],
            },
            devices: input::devices(),
            pending: VecDeque::new(),
            attached: initial_ports(),
            capture_open: false,
            capture_unenhanced: false,
            picture: None,
            predicted: None,
            predictor: None,
            run_ahead: None,
            cel_resolution: None,
            cel_enhance: None,
            cheats: top_cheats::Patches::new(),
            digests: None,
            cadence: None,
            slots: BTreeMap::new(),
            next_slot: 0,
            history: None,
            recording: None,
            playback: None,
            private: false,
            gate: IntegrityGate::default(),
            debug: LiveDebug::new(settings.execution),
            settings,
            replay_identity,
            option_categories,
            option_defs,
            profiling: None,
            faults: None,
            portfolio_swi_resolver: None,
            portfolio_swi: SwiTrace::default(),
        })
    }

    pub(super) fn install_reboot(&mut self, mut system: System<Tdo>, instance: NonZeroU64) {
        // Power cycling the console leaves the control-port chain attached.
        for (slot, attached) in (0u8..).zip(self.attached) {
            let device = self.requested_port(self.cut(), slot).unwrap_or(attached);
            let _ = system.tdo_set_controller(slot, device.neutral());
            if let Some(port) = self.attached.get_mut(usize::from(slot)) {
                *port = device;
            }
        }
        self.system = system;
        self.instance = instance;
        self.replay_identity =
            TdoReplayIdentity::from_parts(&self.system, &self.firmware, self.disc.as_ref());
        self.states = state::Tools::new(&self.system);
        self.portfolio_swi = SwiTrace::default();
        self.debug.replaced();
        self.slots.clear();
        self.pending.clear();
        if let Some(history) = &mut self.history {
            history.restart(&self.system);
        }
        self.predictor = None;
        self.gate = IntegrityGate::default();
        self.reset_faults();
        self.taint_for_cheats();
        self.clear_output();
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    #[must_use]
    pub fn ticks_per_second(&self) -> NonZeroU64 {
        match NonZeroU64::new(self.system.tdo_timebase().ticks_per_second()) {
            Some(rate) => rate,
            None => NonZeroU64::MIN,
        }
    }

    #[must_use]
    pub fn fixed_field_ticks(&self) -> u64 {
        self.system.tdo_timebase().field()
    }

    /// Farthest a regular field is from [`Self::fixed_field_ticks`]: NTSC
    /// fields alternate between 262 and 263 lines around a mean of 262.5.
    #[must_use]
    pub fn cadence_tolerance(&self) -> u64 {
        u64::from(self.system.tdo_timebase().half_line())
    }

    #[must_use]
    pub fn machine_identity(&self) -> ([u8; 16], u32, u64) {
        self.system.tdo_state_identity()
    }

    /// Immutable cold-boot settings resolved for this session (ADR-0026).
    #[must_use]
    pub const fn resolved_settings(&self) -> &ResolvedTdoSettings {
        &self.settings
    }

    /// Immutable movie, replay, and netplay identity binding all resolved options.
    #[must_use]
    pub const fn replay_identity(&self) -> &TdoReplayIdentity {
        &self.replay_identity
    }

    #[must_use]
    pub const fn digests(&self) -> Option<FrameDigests> {
        self.digests
    }

    #[must_use]
    pub fn slot_ready(&self) -> bool {
        !self.capture_open && self.system.tdo_field().start_cut().is_none()
    }

    pub fn take_field_cadence(&mut self) -> Option<(u64, bool)> {
        self.cadence.take()
    }

    #[must_use]
    pub fn retained_picture(&self) -> Option<FrameRef<'_>> {
        Some(self.picture.as_ref()?.frame())
    }

    #[must_use]
    pub fn presentation(&self) -> Option<&TdoPresentation> {
        self.picture.as_ref()
    }

    #[must_use]
    pub const fn integrity_mode(&self) -> bool {
        self.gate.forced
    }

    /// Capture the current passive Portfolio OS view.
    ///
    /// # Errors
    /// Requires an unclaimed Accurate session.
    pub fn portfolio_view(&self) -> Result<top_host_api::TdoPortfolioView, DebugError> {
        self.admit_debug()?;
        Ok(crate::tdo_portfolio_view(&self.system))
    }

    /// Enable SWI recording on the retained timeline.
    ///
    /// # Errors
    /// Requires an unclaimed Accurate session.
    pub fn record_portfolio_swi(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.portfolio_swi_resolver = enabled.then_some(top_probe::tdo_portfolio::resolve_swi);
        Ok(())
    }

    /// Recent committed calls, including any calls captured before pausing recording.
    ///
    /// Loading a saved state image or rewinding to a field starts a fresh
    /// capture. Restoring a typed `TdoCheckpoint` restores its saved ring.
    /// The standalone debugger rewinds its speculative passes separately.
    ///
    /// # Errors
    /// Requires an unclaimed Accurate session.
    pub fn portfolio_trace(&self) -> Result<top_host_api::TdoPortfolioTrace, DebugError> {
        self.admit_debug()?;
        Ok(crate::debug::tdo_portfolio::portfolio_trace(
            &self.portfolio_swi,
        ))
    }

    #[must_use]
    pub const fn has_disc(&self) -> bool {
        self.disc.is_some()
    }

    /// The physical door and disc-presence lines at this exclusive cut.
    #[must_use]
    pub fn tray(&self) -> (bool, bool) {
        let drive = self.system.tdo_drive();
        (!drive.peek_door_closed(), drive.peek_disc_present())
    }

    /// Arms host-side accounting at system scheduler and output boundaries.
    pub fn set_profiling(&mut self, hooks: Option<Callbacks>) {
        self.profiling = hooks;
    }

    /// Enable prediction of up to the supplied number of future fields.
    ///
    /// # Errors
    /// Refuses prediction while a claim or movie playback is active.
    pub fn set_run_ahead(&mut self, depth: Option<NonZeroU8>) -> Result<(), DebugError> {
        if depth.is_some() && (self.integrity_mode() || self.playback.is_some()) {
            return Err(DebugError::IntegrityOption(
                "3DO run-ahead requires a live, unclaimed timeline.",
            ));
        }
        self.run_ahead = depth;
        if depth.is_none() {
            self.predictor = None;
            self.predicted = None;
        }
        Ok(())
    }

    /// Start a stock integrity claim at an eligible cold boot.
    ///
    /// # Errors
    /// Refuses active cheats, machine-altering policies (with a distinct
    /// per-option reason for Fast CD, ARM overclock, Fast CEL, and
    /// `PatchedNoRsa`), non-stock firmware, a private timeline, or a non-cold
    /// cut.
    pub fn enter_integrity_claim(&mut self, claim: IntegrityClaim) -> Result<(), DebugError> {
        if !self.cheats.is_empty() {
            return Err(DebugError::IntegrityOption(CLAIM_CHEATS));
        }
        if self.tdo_faults_enabled() {
            return Err(DebugError::IntegrityOption(
                "3DO guest-fault detectors are enabled.",
            ));
        }
        if self.cel_resolution.is_some() {
            return Err(DebugError::IntegrityOption(
                TDO_CEL_RESOLUTION_CLAIM_REFUSAL,
            ));
        }
        if let Some(reason) = self.settings.claim_refusal_reason(claim) {
            return Err(DebugError::IntegrityOption(reason));
        }
        if self.run_ahead.is_some()
            || self.recording.is_some()
            || self.playback.is_some()
            || self.private
            || self.nvram_status() != TdoNvramStatus::Attached
        {
            return Err(DebugError::IntegrityOption(TDO_RUN_AHEAD_CLAIM_REFUSAL));
        }
        self.gate.check_entry(self.cut().edge)?;
        let profile = self.system.tdo_config().profile;
        TdoFirmware::from_stock_bytes(
            profile,
            self.firmware.rom1().into(),
            self.firmware.rom2().map(Into::into),
        )
        .map_err(|_| {
            DebugError::IntegrityOption("3DO stock firmware must match the console profile.")
        })?;
        crate::execution::check_session(self, claim)?;
        self.forget_rewind();
        self.portfolio_swi_resolver = None;
        self.portfolio_swi = SwiTrace::default();
        self.debug = LiveDebug::new(self.settings.execution);
        self.gate.enter(claim);
        Ok(())
    }

    pub fn leave_integrity_claim(&mut self) {
        self.gate.leave();
    }

    fn video_standard(&self) -> VideoStandard {
        if matches!(
            self.system.tdo_config().profile,
            TdoProfile::Fz1Europe | TdoProfile::Fz10EuropeAnvil
        ) {
            VideoStandard::Pal
        } else {
            VideoStandard::Ntsc
        }
    }

    const fn active_cel_scale(&self) -> Option<top_enhance::Scale> {
        if self.integrity_mode() {
            None
        } else {
            self.cel_resolution
        }
    }

    fn sync_cel_enhance(&mut self) {
        let scale = self.active_cel_scale();
        if self.cel_enhance.as_deref().map(CelEnhance::scale) != scale {
            self.cel_enhance = scale.map(|scale| Box::new(CelEnhance::new(scale)));
        }
    }

    /// Start a field. `log` keeps what the host writes for the last writer.
    fn open_capture(&mut self, log: bool) {
        if !self.capture_open {
            let field = self.system.tdo_field();
            if field.start_cut().is_none() {
                self.apply_field_cheats(log);
                self.apply_freezes(log);
            }
            self.capture
                .reset(field, self.system.tdo_audio().output_index);
            self.capture_open = true;
            self.capture_unenhanced = false;
        }
    }

    /// Advance to an exclusive cut within the current field and keep its A/V
    /// prefix for the next field delivery or same-instance checkpoint.
    ///
    /// # Errors
    /// Refuses a foreign or out-of-interval cut, or a request during playback.
    pub fn run_to_cut(&mut self, target: Time) -> Result<(), StateError> {
        if self.playback.is_some() || self.integrity_mode() {
            return Err(StateError::Refused);
        }
        let end = if self.capture_open {
            self.capture.field.target
        } else {
            self.system.next_tdo_field_cut()
        };
        if !self.system.tdo_timebase().is_live(target)
            || target.edge < self.cut().edge
            || target.edge >= end.edge
        {
            return Err(StateError::Invalid);
        }
        if target != self.cut() {
            self.debug.moved();
            self.open_capture(false);
            self.capture_unenhanced = true;
            if let Some(cel) = &mut self.cel_enhance {
                cel.forget();
            }
            self.advance(target, !self.private, false, false)?;
        }
        Ok(())
    }

    /// Run to `target` and apply the input on the way. With `debug`, the
    /// debugger can end the run earlier, and the stops it found come back.
    fn advance(
        &mut self,
        target: Time,
        record: bool,
        debug: bool,
        enhance: bool,
    ) -> Result<Vec<Stop>, StateError> {
        // Plain intervals already open a scheduler scope in profiled_play!.
        let _scope = self
            .profiling
            .filter(|_| debug)
            .map(|hooks| hooks.scope(Stage::Scheduler));
        while self.cut().edge < target.edge {
            let queued = self
                .playback
                .as_ref()
                .map_or_else(|| self.pending.front().copied(), Playback::next);
            let next = queued.filter(|entry| entry.at.edge < target.edge);
            let stop = next.map_or(target, |entry| entry.at);
            let cut = self.cut();
            if stop.edge < cut.edge {
                return Err(StateError::Invalid);
            }
            if stop != cut {
                let stops = if debug {
                    self.advance_debugged(stop, record)?
                } else {
                    self.advance_plain(stop, record, enhance)?;
                    Vec::new()
                };
                if let Some(hooks) = self.profiling {
                    hooks.work(Stage::Scheduler, self.cut().edge - cut.edge);
                }
                if !stops.is_empty() {
                    return Ok(stops);
                }
            }
            if let Some(entry) = next {
                if let Some(playback) = &mut self.playback {
                    playback.cursor += 1;
                } else {
                    self.pending.pop_front();
                }
                self.apply_input(entry);
                if let Some(movie) = self.recording.as_mut().filter(|_| record) {
                    movie.entries.push(entry);
                }
            }
        }
        Ok(Vec::new())
    }

    fn advance_plain(&mut self, stop: Time, record: bool, enhance: bool) -> Result<(), StateError> {
        let (mut video, pcm) = self.capture.sinks();
        let faults = self.faults.as_deref_mut().filter(|_| record);
        let resolve = self.portfolio_swi_resolver.filter(|_| record);
        let system = &mut self.system;
        let recovery = &mut self.states.recovery;
        let result = if let Some(cel) = self
            .cel_enhance
            .as_deref_mut()
            .filter(|_| enhance && faults.is_none() && resolve.is_none())
        {
            match self.profiling {
                Some(hooks) => profile_hooks!(hooks, |hooks| {
                    system.run_tdo_until_av(
                        &mut top_core::Tapped {
                            obs: cel.tap(),
                            hooks,
                        },
                        stop,
                        recovery,
                        &mut video,
                        pcm,
                    )
                }),
                None => system.run_tdo_until_av(
                    &mut top_core::Tapped {
                        obs: cel.tap(),
                        hooks: (),
                    },
                    stop,
                    recovery,
                    &mut video,
                    pcm,
                ),
            }
        } else {
            let captures = Captures {
                faults,
                resolve,
                swi: &mut self.portfolio_swi,
            };
            if let Some(hooks) = self.profiling {
                profiled_play!(hooks, |exec| captures
                    .run(exec, system, stop, recovery, &mut video, pcm))
            } else {
                captures.run(&mut Play, system, stop, recovery, &mut video, pcm)
            }
        };
        if !matches!(result, top_core::RunOutcome::Reached(reached) if reached == stop) {
            return Err(StateError::Invalid);
        }
        self.capture.prefix = Some(video.prefix());
        Ok(())
    }

    /// The same interval through the debugger. After a stop the cut stands
    /// before `stop`, or on it when the event is due there.
    fn advance_debugged(&mut self, stop: Time, record: bool) -> Result<Vec<Stop>, StateError> {
        let mut issues = Vec::new();
        let mut touches = Vec::new();
        let mut writes = Vec::new();
        if let Some(writers) = &mut self.debug.writers {
            writers.cover(self.system.cut());
        }
        let ram = self
            .debug
            .cdl
            .is_some()
            .then(|| DebugState::ram_map(&self.system));
        let swi = match self.portfolio_swi_resolver {
            Some(resolve) if record => Some((&mut self.portfolio_swi, resolve)),
            _ => None,
        };
        let (mut video, pcm) = self.capture.sinks();
        let outcome = self.debug.state.run_with_sinks(
            &mut self.system,
            stop,
            &mut video,
            pcm,
            Taps {
                instructions: self.debug.trace.is_some().then_some(&mut issues),
                touches: self.debug.cdl.is_some().then_some(&mut touches),
                ram_writes: self.debug.writers.is_some().then_some(&mut writes),
                faults: self.faults.as_deref_mut().filter(|_| record),
                swi,
            },
        );
        let stops = match outcome {
            Ok(Outcome::Reached(reached)) if reached == stop => Vec::new(),
            Ok(Outcome::Stopped { stops, .. }) => stops,
            _ => return Err(StateError::Invalid),
        };
        self.capture.prefix = Some(video.prefix());
        if let Some(writers) = &mut self.debug.writers {
            for write in &writes {
                writers.record(write);
            }
        }
        if let Some(log) = self.debug.cdl.as_mut() {
            let ram = ram.filter(|ram| *ram == DebugState::ram_map(&self.system));
            cdl::record(log, &touches, ram);
        }
        if let Some(trace) = self.debug.trace.as_mut() {
            for issue in issues {
                debug::record(trace, issue);
            }
        }
        Ok(stops)
    }

    /// Run to the end of the field and render it. With `debug`, a stop can
    /// come first. The field stays open unless the stop stands on its end.
    fn finish_field(&mut self, show: bool, mode: FieldMode) -> Result<Vec<Stop>, StateError> {
        let record = mode.record();
        let debug = mode.is_debug();
        let predicting = mode.is_speculative();
        if !self.capture_open && !predicting {
            self.sync_cel_enhance();
        }
        self.open_capture(debug);
        let enhance = show
            && mode.allows_enhance()
            && !self.capture_unenhanced
            && self.cel_enhance.is_some()
            && !(record && (self.faults.is_some() || self.portfolio_swi_resolver.is_some()));
        if enhance && let Some(cel) = &mut self.cel_enhance {
            cel.begin_field();
        } else if !predicting {
            self.capture_unenhanced = true;
        }
        let field = self.capture.field;
        let stops = self.advance(field.target, record, debug, enhance)?;
        if self.cut() != field.target {
            return Ok(stops);
        }
        self.capture_open = false;
        self.capture_unenhanced = false;
        let _scope = self.profiling.map(|hooks| hooks.scope(Stage::Video));
        let dot = u64::from(self.system.tdo_timebase().dot());
        let (writer, pcm) = self.capture.sinks();
        let mut video = self
            .system
            .finish_tdo_field(field, writer)
            .ok_or(StateError::Invalid)?;
        // A native restore has all machine state but no prior emitted pixels
        // or PCM. A typed prefix instead retains the original opening cut.
        video.info.complete &= field.start_cut().is_none();
        self.cadence = Some((video.info.end - video.info.start, video.info.aligned));
        self.digests = presentation::digests(&video, pcm);
        if show {
            let (width, height) = dimensions(video.info.standard);
            let picture = self.picture.get_or_insert_with(|| TdoPresentation {
                image: new_image(width, height),
                info: None,
            });
            picture.render(&video, dot);
            if let Some(cel) = &mut self.cel_enhance {
                if enhance {
                    cel.finish(&video, dot, picture);
                } else if !predicting {
                    cel.forget();
                }
            }
            if let Some(hooks) = self.profiling {
                hooks.work(Stage::Video, u64::from(width) * u64::from(height));
            }
        } else {
            self.picture = None;
            if !predicting && let Some(cel) = &mut self.cel_enhance {
                cel.forget();
            }
        }
        Ok(stops)
    }

    fn predict(&mut self, depth: NonZeroU8) -> Result<bool, StateError> {
        let mut predictor = self.predictor.take().unwrap_or_else(|| Predictor {
            slot: self.system.slot(),
            capture: Capture::new(
                self.system.tdo_field(),
                self.system.tdo_audio().output_index,
            ),
        });
        self.system
            .save(&mut predictor.slot)
            .map_err(positional_error)?;
        let pending = self.pending.clone();
        let attached = self.attached;
        let cadence = self.cadence;
        let digests = self.digests;
        core::mem::swap(&mut self.capture, &mut predictor.capture);
        core::mem::swap(&mut self.picture, &mut self.predicted);
        let predicted = (0..depth.get()).all(|index| {
            let result = self.finish_field(index + 1 == depth.get(), FieldMode::Speculative);
            if result.is_ok() {
                self.nvram
                    .finish_frame(&self.system, TdoFrameDisposition::Speculative);
            }
            result.is_ok()
        });
        let result = self
            .system
            .load(&mut predictor.slot)
            .map_err(positional_error);
        core::mem::swap(&mut self.capture, &mut predictor.capture);
        core::mem::swap(&mut self.picture, &mut self.predicted);
        self.predictor = Some(predictor);
        self.pending = pending;
        self.attached = attached;
        self.cadence = cadence;
        self.digests = digests;
        self.capture_open = false;
        result.map(|()| predicted)
    }

    fn clear_output(&mut self) {
        self.capture_open = false;
        self.capture_unenhanced = false;
        self.picture = None;
        self.predicted = None;
        self.digests = None;
        self.cadence = None;
        if let Some(cel) = &mut self.cel_enhance {
            cel.forget();
        }
    }

    fn stopped(&self, field_target: Time, stops: Vec<DebugStop>) -> RunOutcome {
        RunOutcome::Stopped(StopReason {
            cut: self.cut(),
            device_errors: Vec::new(),
            step_pending: self.debug.state.step_pending(),
            field_target,
            field_finalized: !stops.is_empty() && self.cut() == field_target,
            stops,
        })
    }
}

fn fast_report(epoch: u32) -> top_host_api::ExecutionReport {
    crate::execution::fast_report("tdo-play", epoch, top_core::tdo::PLAY_POLICY)
}

impl CoreSession for TdoSession {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        Some(match self.settings.execution {
            TdoExecutionProfile::Exact => top_host_api::ExecutionReport::EXACT,
            TdoExecutionProfile::Play => fast_report(self.replay_identity.behaviour_epoch),
        })
    }

    fn local_play_only(&self) -> bool {
        self.settings.execution != TdoExecutionProfile::Exact
    }

    fn lighter_execution(&self) -> Option<top_host_api::ExecutionAlternative> {
        if self.settings.execution != TdoExecutionProfile::Exact || self.tdo_faults_enabled() {
            return None;
        }
        Some(crate::execution::fast_alternative(
            fast_report(top_core::tdo::PLAY_BEHAVIOUR_EPOCH),
            &["execution-fast-note-tdo"],
        ))
    }

    fn info(&self) -> &CoreInfo {
        &self.info
    }

    fn caps(&self) -> &SessionCaps {
        if self.local_play_only() {
            &SessionCaps {
                probe: false,
                ..CAPS
            }
        } else {
            &CAPS
        }
    }

    fn av_info(&self) -> AvInfo {
        let standard = self.video_standard();
        let (width, height) = dimensions(standard);
        let (numerator, denominator) = if standard == VideoStandard::Pal {
            (50, 1)
        } else {
            (60_000, 1_001)
        };
        AvInfo {
            width,
            height,
            max_width: 768 * 4,
            max_height: 288 * 4,
            aspect: ASPECT,
            fps: Ratio {
                numerator,
                denominator: NonZeroU64::new(denominator).unwrap_or(NonZeroU64::MIN),
            },
            sample_rate: Ratio {
                numerator: u64::from(top_core::tdo::AUDIO_RATE),
                denominator: NonZeroU64::MIN,
            },
        }
    }

    fn options(&mut self) -> &mut dyn OptionSet {
        self
    }

    fn ports(&mut self) -> &mut dyn PortSet {
        self
    }

    fn media(&mut self) -> Option<&mut dyn MediaControl> {
        Some(self)
    }

    fn memory(&self) -> &dyn MemoryMap {
        self
    }

    fn levels(&self) -> Option<&[Level]> {
        None
    }

    fn push_event(&mut self, event: HostEvent) -> Result<(), EventError> {
        let cut = self.cut();
        let at = event.at.unwrap_or(cut);
        if !self.system.tdo_timebase().is_live(at) {
            return Err(EventError::Unsupported);
        }
        if at.edge < cut.edge {
            return Err(EventError::Past);
        }
        if let HostEventKind::Reset(kind) = event.kind {
            return if at == cut {
                self.reset(kind)
            } else {
                Err(EventError::Unsupported)
            };
        }
        if let HostEventKind::Option { ref key, ref value } = event.kind
            && key == TDO_CEL_RESOLUTION_KEY
        {
            if at != cut {
                return Err(EventError::Unsupported);
            }
            self.gate.check()?;
            let scale = parse_cel_resolution(value)?;
            self.cel_resolution = scale;
            if scale.is_none() && !self.capture_open {
                self.cel_enhance = None;
            }
            return Ok(());
        }
        // A host can poll both pad seats even when a pointer or no device is attached.
        if let HostEventKind::Pad { port, .. } = event.kind {
            if matches!(
                self.requested_port(at, port_slot(port)?),
                Some(Port::None | Port::Mouse | Port::Gun)
            ) {
                return Ok(());
            }
        }
        let input = self.host_input(at, &event.kind)?;
        self.submit_input(at, input)
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        self.digests = None;
        self.cadence = None;
        let target = if self.capture_open {
            self.capture.field.target
        } else {
            self.system.next_tdo_field_cut()
        };
        if !self.system.tdo_timebase().is_live(target)
            || target.edge <= self.cut().edge
            || self
                .playback
                .as_ref()
                .is_some_and(|playback| target.edge > playback.movie.end.edge)
            || (self.integrity_mode() && ctl.phase != ExecutionPhase::Retained)
            || (self.recording.is_some() && ctl.phase != ExecutionPhase::Retained)
        {
            return self.stopped(target, Vec::new());
        }

        // Any advancement on a caller's private timeline stays private until a
        // checkpoint is restored. Prediction below rolls back its own branch.
        self.private |= ctl.phase != ExecutionPhase::Retained || self.playback.is_some();
        let confirmed = !self.private && self.gate.active_claim() != Some(IntegrityClaim::Verify);
        let show = ctl.video;
        // Only the retained timeline can stop. Anything else moves the machine
        // away from the cut that the debugger knows.
        let debug = ctl.phase == ExecutionPhase::Retained
            && self.debug.active()
            && self.admit_debug().is_ok();
        if !debug {
            self.debug.state.forget_cut();
            self.debug.interrupt_writers();
        }
        let mode = match ctl.phase {
            ExecutionPhase::Retained if debug => FieldMode::Debug { record: confirmed },
            ExecutionPhase::Retained => FieldMode::Retained { record: confirmed },
            ExecutionPhase::Replay => FieldMode::Replay,
            ExecutionPhase::Speculative => FieldMode::Speculative,
        };
        let Ok(stops) = self.finish_field(show, mode) else {
            return self.stopped(target, Vec::new());
        };
        let mut stops = self.debug_stops(&stops);
        if self.cut() != target {
            return self.stopped(target, stops);
        }
        if debug {
            stops.extend(self.step_limit());
        }
        let disposition = if confirmed {
            TdoFrameDisposition::Confirmed
        } else {
            TdoFrameDisposition::Speculative
        };
        self.nvram.finish_frame(&self.system, disposition);

        if ctl.audio && !self.capture.pcm.frames.is_empty() {
            out.audio.push(self.capture.pcm.batch());
        }
        let mut predicted = false;
        if let Some(depth) = self
            .run_ahead
            .filter(|_| show && confirmed && stops.is_empty())
        {
            let Ok(rendered) = self.predict(depth) else {
                return self.stopped(target, Vec::new());
            };
            predicted = rendered;
        }
        if show {
            out.video = if predicted {
                self.predicted.as_ref().map_or(VideoOut::None, |picture| {
                    VideoOut::Software(picture.frame())
                })
            } else if let Some(picture) = self.picture.as_ref() {
                let frame = (ctl.phase == ExecutionPhase::Retained)
                    .then(|| {
                        self.cel_enhance
                            .as_deref()
                            .and_then(|cel| cel.frame(picture.info.as_ref()))
                    })
                    .flatten()
                    .unwrap_or_else(|| picture.frame());
                VideoOut::Software(frame)
            } else {
                VideoOut::None
            };
        }
        if stops.is_empty() {
            RunOutcome::FrameDone
        } else {
            self.stopped(target, stops)
        }
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        if ctx == StateContext::SameInstanceManaged {
            return self.save_managed();
        }
        sink.write(&self.save_bytes(ctx)?)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        match (ctx, src) {
            (StateContext::SameInstanceManaged, StateSource::Managed(token)) => {
                self.load_managed(token)
            }
            (ctx, StateSource::Bytes(bytes)) => self.load_bytes(ctx, bytes),
            _ => Err(StateError::Unsupported),
        }
    }

    fn release_state(&mut self, token: StateToken) {
        if let StateToken::Managed(token) = token {
            self.release_managed(token);
        }
    }

    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        self.gate.check()?;
        if self.recording.is_some() || self.playback.is_some() {
            return Err(EventError::Refused);
        }
        match kind {
            ResetKind::PowerOn => self.reboot(),
            ResetKind::Soft => Err(EventError::Unsupported),
        }
    }

    fn integrity(&self) -> IntegrityReport {
        let mut report = IntegrityReport::default();
        report
            .options
            .push((TDO_CD_SPEED_KEY.into(), self.settings.cd_speed.key().into()));
        report.options.push((
            TDO_ARM_CLOCK_KEY.into(),
            self.settings.multiplier.key().into(),
        ));
        report.options.push((
            TDO_CEL_SPEED_KEY.into(),
            self.settings.cel_speed.key().into(),
        ));
        let play = self.settings.execution == TdoExecutionProfile::Play;
        if play {
            report.options.push((
                TDO_EXECUTION_KEY.into(),
                self.settings.execution.key().into(),
            ));
        }
        let mut machine_altering = self.settings.cd_speed.is_enhanced()
            || self.settings.multiplier.is_overclock()
            || self.settings.cel_speed.is_fast()
            || play;
        match self.firmware.class() {
            TdoFirmwareClass::Stock => {}
            TdoFirmwareClass::PatchedNoRsa => {
                report
                    .options
                    .push(("tdo_patched_no_rsa".into(), "enabled".into()));
                machine_altering = true;
            }
            TdoFirmwareClass::OpenFirmware => {
                report
                    .options
                    .push(("tdo_open_firmware".into(), "enabled".into()));
                report.enhancements.push(EnhancementClass::Configuration);
            }
            TdoFirmwareClass::TopEmuOpenRom => {
                report
                    .options
                    .push(("tdo_topemu_open_rom".into(), "enabled".into()));
                report.enhancements.push(EnhancementClass::Configuration);
            }
        }
        if self.run_ahead.is_some() {
            report
                .options
                .push(("tdo_run_ahead".into(), "enabled".into()));
            report
                .enhancements
                .push(EnhancementClass::InformedPresentation);
        }
        if let Some(scale) = self.active_cel_scale() {
            report.options.push((
                TDO_CEL_RESOLUTION_KEY.into(),
                cel_resolution_key(Some(scale)).into(),
            ));
            if !report
                .enhancements
                .contains(&EnhancementClass::InformedPresentation)
            {
                report
                    .enhancements
                    .push(EnhancementClass::InformedPresentation);
            }
        }
        if machine_altering {
            report.enhancements.push(EnhancementClass::MachineAltering);
        }
        report
    }

    fn take_guest_diagnostics(&mut self) -> Vec<top_host_api::guest::GuestDiagnostic> {
        self.faults
            .as_deref_mut()
            .map_or_else(Vec::new, TdoFaultProbe::take)
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        if self.local_play_only() {
            return None;
        }
        Some(self)
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl PortSet for TdoSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port_slot(port).is_ok() {
            &self.devices
        } else {
            &[]
        }
    }

    fn device(&self, port: u32) -> Option<u32> {
        self.requested_port(self.cut(), port_slot(port).ok()?)
            .map(Port::id)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        let slot = port_slot(port).map_err(control_error)?;
        let state = Port::from_id(device)
            .ok_or(ControlError::Unsupported)?
            .neutral();
        self.submit_input(self.cut(), TdoInput::Controller { slot, state })
            .map_err(control_error)
    }
}

impl MediaControl for TdoSession {
    fn ejected(&self) -> bool {
        self.pending
            .iter()
            .rev()
            .filter(|entry| entry.at == self.cut())
            .find_map(|entry| match entry.input {
                TdoInput::OpenTray => Some(true),
                TdoInput::CloseTray | TdoInput::CloseEmpty => Some(false),
                TdoInput::Controller { .. } => None,
            })
            .unwrap_or_else(|| self.tray().0)
    }

    fn image_count(&self) -> u32 {
        u32::from(self.has_disc())
    }

    fn image_index(&self) -> u32 {
        if self.ejected() || self.tray().1 {
            0
        } else {
            self.image_count()
        }
    }

    fn set_ejected(&mut self, open: bool) -> Result<(), ControlError> {
        self.submit_input(
            self.cut(),
            if open {
                TdoInput::OpenTray
            } else {
                TdoInput::CloseTray
            },
        )
        .map_err(control_error)
    }

    fn set_image_index(&mut self, index: u32) -> Result<(), ControlError> {
        let input = self
            .host_input(self.cut(), &HostEventKind::DiscIndex(index))
            .map_err(|_| ControlError::Invalid)?;
        self.submit_input(self.cut(), input).map_err(control_error)
    }
}

impl OptionSet for TdoSession {
    fn categories(&self) -> &[OptionCategory] {
        &self.option_categories
    }

    fn schema(&self) -> &[OptionDef] {
        &self.option_defs
    }

    fn value(&self, key: &str) -> Option<&str> {
        if key == TDO_CEL_RESOLUTION_KEY {
            return Some(cel_resolution_key(self.cel_resolution));
        }
        self.settings.value(key)
    }
}

impl MemoryMap for TdoSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        const MAP: [MemoryDescriptor; 3] = [
            MemoryDescriptor {
                space: AddressSpace(0),
                start: 0,
                len: DRAM_LEN as u64,
                read_only: true,
                big_endian: true,
            },
            MemoryDescriptor {
                space: AddressSpace(0),
                start: 0x0020_0000,
                len: VRAM_LEN as u64,
                read_only: true,
                big_endian: true,
            },
            // The compact LinkedMem image has its own address space. The
            // ARM SlowBus exposes these bytes at a stride of four.
            MemoryDescriptor {
                space: AddressSpace(1),
                start: 0,
                len: NVRAM_LEN as u64,
                read_only: true,
                big_endian: true,
            },
        ];
        &MAP
    }

    fn view(&self, region: usize) -> Option<&[u8]> {
        match region {
            0 => Some(self.system.tdo_dram()),
            1 => Some(self.system.tdo_vram()),
            2 => Some(self.system.tdo_nvram()),
            _ => None,
        }
    }
}
