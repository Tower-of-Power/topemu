// SPDX-License-Identifier: MPL-2.0
//! Native PC-FX host session at the `HuC6261` field cut (ADR-0037).
//!
//! The board owns timing, the host input queue, the backup cells and the sample
//! index. The session owns the A/V prefix, the picture, rewind, run-ahead and
//! integrity admission.
//!
//! A launch carries an ordered disc set, the disc in the tray and the devices
//! in the ports. All of it is part of the power-on: [`power_on`] is the one
//! place that queues it, for a launch, a power cycle and a movie. Eject and
//! insert are timed board inputs; choosing a disc while the tray is open is a
//! session selection that the insert then carries to the board.

use alloc::{boxed::Box, collections::BTreeMap, vec, vec::Vec};
use core::num::{NonZeroU8, NonZeroU64};
use top_core::{
    CdMedia, Play, Slot, System,
    av::Parity,
    pcfx::{
        HuExeProgram, Pcfx, PcfxBios, PcfxBiosError, PcfxBiosRevision, PcfxBoard, PcfxField,
        PcfxHostEvent, PcfxMachine, PcfxPortDevice, PcfxProfile, PcfxSaveStore, PcfxTimebase,
    },
    profile::{Callbacks, Hooks, Stage},
};
use top_host_api::{
    AddressSpace, AvInfo, ControlError, CoreInfo, CoreSession, DebugError, EnhancementClass,
    EventError, ExecutionPhase, FrameOutputs, FrameRef, HostEvent, HostEventKind, IntegrityReport,
    LayerTap, Level, MediaControl, MemoryDescriptor, MemoryMap, OptionCategory, OptionDef,
    OptionSet, OptionValue, PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome,
    SessionCaps, StateContext, StateError, StateSink, StateSource, StateToken, StopReason, Time,
    VideoOut,
};

use crate::{
    FrameDigests, IntegrityClaim, IntegrityGate, persistence::PcfxBackups, system::profiled_play,
    system::stopped,
};

mod backup;
mod debug;
mod input;
mod present;
mod replay;
mod state;
#[cfg(test)]
mod tests;

pub use debug::{
    PCFX_BIOS, PCFX_DRAM, PCFX_FXBMP, PCFX_INTERNAL_BACKUP, PCFX_IO, PCFX_MEMORY, PCFX_V810,
};
pub use present::{PCFX_RGB_REVISION, PcfxPresentation};
pub use replay::PcfxMovieMedia;
pub use state::PcfxCheckpoint;

use present::{ASPECT, Capture};

pub const PCFX_FXBMP_KEY: &str = "pcfx_fxbmp";
/// Port device id of the pad; 0 leaves the port empty.
pub const PCFX_PAD: u32 = 1;
/// Port device id of the PC-FX mouse.
pub const PCFX_MOUSE: u32 = 2;

/// Fields of 263 lines: the console's power-on timing.
const NOMINAL_TICKS: u64 = 263 * PcfxTimebase::LINE;
/// Mean of the 262- and 263-line fields in interlace.
const INTERLACED_TICKS: u64 = 525 * PcfxTimebase::LINE / 2;
const TICKS_PER_SECOND: NonZeroU64 = NonZeroU64::new(PcfxTimebase::RATE).unwrap();

const CAPS: SessionCaps = SessionCaps {
    probe: true,
    layers: false,
    timestamped_input: true,
    managed_states: true,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

/// What a launch resolves before it replaces anything.
pub struct PcfxBoot {
    pub bios: PcfxBios,
    /// Whether the FX-BMP memory card is fitted.
    pub fxbmp: bool,
    /// The disc set in order, in the timeline shape every CD family imports.
    /// Empty boots the console without one.
    pub discs: Vec<CdMedia>,
    /// Ordered PC-FXGA uploads. A direct boot requires an empty disc set.
    pub program: Option<HuExeProgram>,
    /// The disc in the tray at power-on, by its place in `discs`.
    pub first: u8,
    /// The devices in the ports at power-on.
    pub ports: [PcfxPortDevice; 2],
}

impl PcfxBoot {
    /// Disc or empty-tray boot with firmware already resolved for the board.
    #[must_use]
    pub const fn disc(bios: PcfxBios, fxbmp: bool, discs: Vec<CdMedia>) -> Self {
        Self {
            bios,
            fxbmp,
            discs,
            program: None,
            first: 0,
            ports: [PcfxPortDevice::Pad, PcfxPortDevice::None],
        }
    }

    /// Direct boot of an ordered upload with PC-FXGA firmware.
    #[must_use]
    pub const fn huexe(bios: PcfxBios, fxbmp: bool, program: HuExeProgram) -> Self {
        Self {
            bios,
            fxbmp,
            discs: Vec::new(),
            program: Some(program),
            first: 0,
            ports: [PcfxPortDevice::Pad, PcfxPortDevice::None],
        }
    }

    /// Power on with these devices in the ports and this disc in the tray.
    #[must_use]
    pub const fn starting_with(mut self, ports: [PcfxPortDevice; 2], first: u8) -> Self {
        self.ports = ports;
        self.first = first;
        self
    }

    /// The board that this launch builds. Project firmware runs on both, and
    /// an upload needs the card.
    #[must_use]
    pub const fn board(&self) -> PcfxBoard {
        match self.bios.revision() {
            PcfxBiosRevision::Synthetic if self.program.is_some() => PcfxBoard::Fxga,
            _ => self.bios.board(),
        }
    }
}

/// A refused PC-FX boot with host backup images.
#[derive(Debug)]
pub enum PcfxBackupBootError {
    Firmware(PcfxBiosError),
    Backup(PcfxSaveStore),
}

impl core::fmt::Display for PcfxBackupBootError {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Firmware(error) => error.fmt(out),
            Self::Backup(store) => write!(out, "Invalid PC-FX {} backup image.", store.name()),
        }
    }
}

impl core::error::Error for PcfxBackupBootError {}

/// Native PC-FX session for one resolved board profile.
#[allow(clippy::struct_excessive_bools)] // Independent timeline flags.
pub struct PcfxSession {
    system: System<Pcfx>,
    debug: Option<Box<debug::PcfxDebug>>,
    /// Sidecar names and source lines, for the debugger only.
    symbols: Option<Box<top_probe::symbols::v810::V810Symbols>>,
    backups: PcfxBackups,
    instance: NonZeroU64,
    discs: Box<[CdMedia]>,
    /// The disc an insert mounts: the last one mounted or chosen.
    selected: u8,
    info: CoreInfo,
    devices: Vec<PortDevice>,
    options: Vec<OptionDef>,
    capture: Capture,
    capture_open: bool,
    picture: PcfxPresentation,
    predicted: PcfxPresentation,
    predictor: Option<Predictor>,
    run_ahead: Option<NonZeroU8>,
    digests: Option<FrameDigests>,
    cadence: Option<(u64, bool)>,
    period: u64,
    states: Box<state::Tools>,
    slots: BTreeMap<u64, PcfxCheckpoint>,
    next_slot: u64,
    history: Option<state::Timeline>,
    /// What the console was switched on with. `None` for a board that the
    /// caller built.
    start: Option<replay::Start>,
    /// The timeline advanced outside retained execution.
    private: bool,
    gate: IntegrityGate,
    profiling: Option<Callbacks>,
}

struct Predictor {
    slot: Slot<PcfxMachine>,
    capture: Capture,
}

/// Build the board, plug in its port devices and load its tray. `tray` is the
/// mounted disc and whether the tray is open.
fn power_on(
    profile: PcfxProfile,
    bios: PcfxBios,
    discs: Box<[CdMedia]>,
    program: Option<&HuExeProgram>,
    instance: NonZeroU64,
    ports: [PcfxPortDevice; 2],
    tray: (Option<u8>, bool),
) -> Result<System<Pcfx>, PcfxBiosError> {
    // The board itself starts with the first disc in a closed tray.
    let moved = !discs.is_empty() && tray != (Some(0), false);
    let mut system = match program {
        Some(program) if discs.is_empty() => {
            System::pcfx_power_on_with_program(profile, bios, instance, program)?
        }
        Some(_) => return Err(PcfxBiosError::DiscSet),
        None => System::pcfx_power_on_with_discs(profile, bios, instance, discs)?,
    };
    for (port, device) in (0u8..).zip(ports) {
        if device != PcfxPortDevice::None {
            // A fresh queue at cut zero accepts both ports.
            let admitted =
                system.submit_pcfx(Time::pcfx(0), PcfxHostEvent::Device { port, device });
            debug_assert!(admitted.is_ok());
        }
    }
    if moved {
        system
            .submit_pcfx(Time::pcfx(0), PcfxHostEvent::Disc(tray.0))
            .map_err(|_| PcfxBiosError::DiscSet)?;
    }
    Ok(system)
}

impl PcfxSession {
    /// Cold boot a resolved PC-FX board.
    ///
    /// # Errors
    /// Refuses firmware the board does not admit, a malformed disc set and a
    /// first disc outside it.
    pub fn boot(boot: PcfxBoot, instance: NonZeroU64) -> Result<Self, PcfxBiosError> {
        if boot.first != 0 && usize::from(boot.first) >= boot.discs.len() {
            return Err(PcfxBiosError::DiscSet);
        }
        let profile = match boot.board() {
            PcfxBoard::Fxga => PcfxProfile::fxga(&boot.bios, boot.fxbmp),
            PcfxBoard::Console => PcfxProfile::console(&boot.bios, boot.fxbmp),
        };
        let system = power_on(
            profile,
            boot.bios,
            boot.discs.into_boxed_slice(),
            boot.program.as_ref(),
            instance,
            boot.ports,
            (Some(boot.first), false),
        )?;
        let mut session = Self::from_pcfx_system(system);
        session.start = Some(replay::Start {
            ports: boot.ports,
            first: boot.first,
            saves: [None, None],
        });
        Ok(session)
    }

    /// Cold boot with primary images for any fitted backup stores.
    /// Missing images keep the board's formatted power-on contents.
    ///
    /// # Errors
    /// Refuses unsupported media, a wrong-sized image or an image for an unfitted store.
    pub fn boot_with_backups(
        boot: PcfxBoot,
        instance: NonZeroU64,
        internal: Option<&[u8]>,
        fxbmp: Option<&[u8]>,
    ) -> Result<Self, PcfxBackupBootError> {
        let mut session = Self::boot(boot, instance).map_err(PcfxBackupBootError::Firmware)?;
        for (store, image) in PcfxSaveStore::ALL.into_iter().zip([internal, fxbmp]) {
            let Some(image) = image else { continue };
            let formatted = session
                .backup(store)
                .is_some_and(|(cells, _)| cells == image);
            if !session.system.pcfx_seed_backup(store, image) {
                return Err(PcfxBackupBootError::Backup(store));
            }
            if let Some(start) = &mut session.start {
                start.saves[store as usize] = (!formatted).then(|| image.into());
            }
        }
        session.backups = PcfxBackups::new(&session.system);
        Ok(session)
    }

    /// Wrap a configured board and use its current backup cells as the initial baseline.
    #[must_use]
    pub fn from_pcfx_system(system: System<Pcfx>) -> Self {
        // The board constructor binds the machine to a nonzero instance.
        let instance = NonZeroU64::new(system.pcfx_instance()).unwrap_or(NonZeroU64::MIN);
        let discs = system.pcfx_disc_set().into();
        let selected = system.pcfx_disc(system.cut()).0.unwrap_or(0);
        let fxga = system.pcfx_profile().board() == PcfxBoard::Fxga;
        Self {
            backups: PcfxBackups::new(&system),
            debug: None,
            symbols: None,
            capture: Capture::new(system.pcfx_field(), system.pcfx_pcm_index()),
            states: Box::new(state::Tools::new(&system)),
            options: vec![pcfx_fxbmp_option()],
            system,
            instance,
            discs,
            selected,
            info: CoreInfo {
                name: if fxga {
                    "TopEmu PC-FXGA"
                } else {
                    "TopEmu PC-FX"
                }
                .into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["pcfx".into()],
                content_types: if fxga {
                    vec!["cue".into(), "chd".into(), "ex".into(), "huexe".into()]
                } else {
                    vec!["cue".into(), "chd".into()]
                },
            },
            devices: input::devices(),
            capture_open: false,
            picture: PcfxPresentation::new(),
            predicted: PcfxPresentation::new(),
            predictor: None,
            run_ahead: None,
            digests: None,
            cadence: None,
            period: NOMINAL_TICKS,
            slots: BTreeMap::new(),
            next_slot: 0,
            history: None,
            start: None,
            private: false,
            gate: IntegrityGate::default(),
            profiling: None,
        }
    }

    /// Power cycle the board, keeping its ports, tray and backup memory.
    fn reboot(&mut self) -> Result<(), EventError> {
        let instance = self.instance.checked_add(1).ok_or(EventError::Refused)?;
        let held = |port| {
            self.system
                .pcfx_port_device(port, self.cut())
                .unwrap_or_default()
        };
        let ports = [held(0), held(1)];
        let profile = self.system.pcfx_profile();
        let image: Box<[u8]> = self.system.pcfx_bios().into();
        let bios = if profile.bios() == PcfxBiosRevision::Synthetic {
            PcfxBios::synthetic(image)
        } else if profile.board() == PcfxBoard::Fxga {
            PcfxBios::resolve_fxga(Some(image))
        } else {
            PcfxBios::resolve(Some(image))
        }
        .map_err(|_| EventError::Refused)?;
        let disc = self.system.pcfx_disc(self.cut());
        let mut system = power_on(
            profile,
            bios,
            self.discs.clone(),
            self.system.pcfx_program(),
            instance,
            ports,
            disc,
        )
        .map_err(|_| EventError::Refused)?;
        system.pcfx_carry_backups(&self.system);
        self.system = system;
        self.debugger_discontinuity();
        self.backups.rebase(&self.system);
        self.instance = instance;
        *self.states = state::Tools::new(&self.system);
        self.slots.clear();
        if let Some(history) = &mut self.history {
            history.restart(&self.system);
        }
        self.predictor = None;
        self.private = false;
        self.period = NOMINAL_TICKS;
        self.gate = IntegrityGate::default();
        self.clear_output();
        Ok(())
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    #[must_use]
    pub const fn ticks_per_second() -> NonZeroU64 {
        TICKS_PER_SECOND
    }

    /// Declared field period in ticks, averaged over a pair in interlace.
    #[must_use]
    pub const fn fixed_field_ticks(&self) -> u64 {
        self.period
    }

    /// Distance from either interlaced field length to the declared mean.
    #[must_use]
    pub const fn cadence_tolerance() -> u64 {
        PcfxTimebase::LINE / 2
    }

    #[must_use]
    pub const fn profile(&self) -> PcfxProfile {
        self.system.pcfx_profile()
    }

    #[must_use]
    pub const fn behaviour_epoch(&self) -> u32 {
        self.system.behaviour_epoch()
    }

    /// Identity of the resolved launch, including ordered uploads and their
    /// start policy. Hosts can use this to scope achievement state to a launch.
    #[must_use]
    pub fn launch_fingerprint(&self) -> [u8; 16] {
        self.system.pcfx_replay_fingerprint()
    }

    #[must_use]
    pub const fn digests(&self) -> Option<FrameDigests> {
        self.digests
    }

    /// Whether the cut is a field boundary, where slots start.
    #[must_use]
    pub fn slot_ready(&self) -> bool {
        !self.capture_open && self.system.pcfx_field().aligned()
    }

    pub fn take_field_cadence(&mut self) -> Option<(u64, bool)> {
        self.cadence.take()
    }

    #[must_use]
    pub fn retained_picture(&self) -> Option<FrameRef<'_>> {
        self.picture.info.is_some().then(|| self.picture.frame())
    }

    /// The picture restored by rewind, which has no field of its own.
    #[must_use]
    pub fn restored_picture(&self) -> Option<FrameRef<'_>> {
        Some(self.picture.frame())
    }

    /// Borrow a fitted backup store and its write generation.
    #[must_use]
    pub fn backup(&self, store: PcfxSaveStore) -> Option<(&[u8], u64)> {
        self.system.pcfx_backup(store)
    }

    /// Arms host-side accounting at scheduler and output boundaries.
    pub fn set_profiling(&mut self, hooks: Option<Callbacks>) {
        self.profiling = hooks;
    }

    /// Predict up to `depth` fields ahead of each shown field.
    ///
    /// # Errors
    /// Refuses prediction under a claim.
    pub fn set_run_ahead(&mut self, depth: Option<NonZeroU8>) -> Result<(), DebugError> {
        if depth.is_some() && self.integrity_mode() {
            return Err(DebugError::IntegrityOption(
                "PC-FX run-ahead is not available under an integrity claim.",
            ));
        }
        self.run_ahead = depth;
        if depth.is_none() {
            self.predictor = None;
        }
        Ok(())
    }

    #[must_use]
    pub const fn integrity_mode(&self) -> bool {
        self.gate.forced
    }

    /// Number of changing debugger transactions and admitted timed debugger writes.
    #[must_use]
    pub const fn outside_writes(&self) -> u64 {
        self.gate.outside_writes
    }

    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<IntegrityClaim> {
        self.gate.active_claim()
    }

    /// Start a stock integrity claim at an eligible cold boot (ADR-0005,
    /// ADR-0037 §10).
    ///
    /// # Errors
    /// Refuses fixture firmware, a profile not yet accepted, run-ahead, a
    /// private timeline and a warm cut.
    pub fn enter_integrity_claim(&mut self, claim: IntegrityClaim) -> Result<(), DebugError> {
        if let Some(reason) = self.claim_refusal() {
            return Err(DebugError::IntegrityOption(reason));
        }
        self.gate.check_entry(self.cut().edge)?;
        crate::execution::check_session(self, claim)?;
        self.disable_rewind();
        self.debug = None;
        self.gate.enter(claim);
        Ok(())
    }

    fn claim_refusal(&self) -> Option<&'static str> {
        if self.profile().bios() == PcfxBiosRevision::Synthetic {
            Some("PC-FX integrity claims require a stock console BIOS.")
        } else if !accepted_profile(self.profile()) {
            Some("No PC-FX profile is accepted for integrity claims yet.")
        } else if self.run_ahead.is_some() || self.private {
            Some("Turn off PC-FX run-ahead and power on again.")
        } else {
            None
        }
    }

    pub fn leave_integrity_claim(&mut self) {
        self.gate.leave();
    }

    fn open_capture(&mut self) {
        if !self.capture_open {
            self.capture
                .reset(self.system.pcfx_field(), self.system.pcfx_pcm_index());
            self.capture_open = true;
        }
    }

    /// Advance to an exclusive cut inside the current field and keep its A/V
    /// prefix for the field's delivery or a checkpoint.
    ///
    /// # Errors
    /// Refuses claims and a cut outside the current field.
    pub fn run_to_cut(&mut self, target: Time) -> Result<(), StateError> {
        if self.integrity_mode() {
            return Err(StateError::Refused);
        }
        let end = if self.capture_open {
            self.capture.field.target
        } else {
            self.system.next_frame_cut()
        };
        if !PcfxTimebase.is_live(target) || target.edge < self.cut().edge || target.edge >= end.edge
        {
            return Err(StateError::Invalid);
        }
        if target != self.cut() {
            let from = self.cut();
            self.open_capture();
            let result = self.advance(target);
            if self.cut() != from {
                self.debugger_discontinuity();
            }
            result?;
        }
        Ok(())
    }

    /// Run towards `target`. A guest reset can end the field earlier.
    fn advance(&mut self, target: Time) -> Result<(), StateError> {
        let _scope = self.profiling.map(|hooks| hooks.scope(Stage::Scheduler));
        let cut = self.cut();
        if target.edge < cut.edge {
            return Err(StateError::Invalid);
        }
        if target == cut {
            return Ok(());
        }
        let mut part: PcfxField = self.capture.field;
        part.target = target;
        let (mut video, pcm) = self.capture.sinks();
        let mut sink = top_core::av::AvSink {
            video: &mut video,
            audio: pcm,
        };
        let outcome = if let Some(hooks) = self.profiling {
            profiled_play!(hooks, |exec| self
                .system
                .run_pcfx_field(exec, part, &mut sink))
        } else {
            self.system.run_pcfx_field(&mut Play, part, &mut sink)
        };
        if !matches!(outcome, top_core::RunOutcome::Reached(_)) {
            return Err(StateError::Invalid);
        }
        self.capture.prefix = Some(video.prefix());
        Ok(())
    }

    fn finish_field(&mut self, show: bool) -> Result<(), StateError> {
        self.open_capture();
        let field = self.capture.field;
        if self.system.pcfx_field_info(field).is_none() {
            self.advance(field.target)?;
        }
        let info = self
            .system
            .pcfx_field_info(field)
            .ok_or(StateError::Invalid)?;
        self.capture_open = false;
        let _scope = self.profiling.map(|hooks| hooks.scope(Stage::Video));
        let (writer, pcm) = self.capture.sinks();
        let mut video = writer.finish(info);
        video.source = top_core::av::SourceId::PcfxMixer;
        let complete = video.info.complete && video.info.aligned;
        let ticks = video.info.end - video.info.start;
        self.cadence = Some((ticks, complete));
        if complete {
            self.period = match video.info.parity {
                Parity::Progressive => ticks,
                Parity::Even | Parity::Odd => INTERLACED_TICKS,
            };
        }
        self.digests = video
            .info
            .complete
            .then(|| present::digests(&video, pcm))
            .flatten();
        if show {
            self.picture.render(&video, present::project(video.info));
        }
        Ok(())
    }

    /// Run `depth` private fields, keep the last picture, and roll back.
    fn predict(&mut self, depth: NonZeroU8) -> Result<bool, StateError> {
        let mut predictor = self.predictor.take().unwrap_or_else(|| Predictor {
            slot: self.system.slot(),
            capture: Capture::new(self.system.pcfx_field(), self.system.pcfx_pcm_index()),
        });
        if self.system.save(&mut predictor.slot).is_err() {
            self.predictor = Some(predictor);
            return Ok(false);
        }
        let (cadence, digests, period) = (self.cadence, self.digests, self.period);
        core::mem::swap(&mut self.capture, &mut predictor.capture);
        // The prediction weaves over the retained field.
        self.predicted.clone_from(&self.picture);
        core::mem::swap(&mut self.picture, &mut self.predicted);
        let predicted =
            (0..depth.get()).all(|index| self.finish_field(index + 1 == depth.get()).is_ok());
        let restored = self
            .system
            .load(&mut predictor.slot)
            .map_err(crate::state::positional_error);
        core::mem::swap(&mut self.capture, &mut predictor.capture);
        core::mem::swap(&mut self.picture, &mut self.predicted);
        self.predictor = Some(predictor);
        (self.cadence, self.digests, self.period) = (cadence, digests, period);
        self.capture_open = false;
        restored.map(|()| predicted)
    }

    fn clear_output(&mut self) {
        self.capture_open = false;
        self.picture = PcfxPresentation::new();
        self.digests = None;
        self.cadence = None;
    }

    fn stop(&self, target: Time) -> RunOutcome {
        let reason: StopReason = stopped(self.cut(), target);
        RunOutcome::Stopped(reason)
    }
}

/// Profiles that passed the acceptance cuts of ADR-0037 §13. Add one only with
/// the evidence that section asks for.
const fn accepted_profile(_: PcfxProfile) -> bool {
    false
}

/// The FX-BMP card option, for hosts that publish options before a load.
#[must_use]
pub fn pcfx_fxbmp_option() -> OptionDef {
    OptionDef {
        key: PCFX_FXBMP_KEY.into(),
        label: "FX-BMP memory card".into(),
        description: "Fit the 128 KiB backup memory card.".into(),
        category: None,
        values: [("off", "Not fitted"), ("on", "Fitted")]
            .into_iter()
            .map(|(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: "off".into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    }
}

impl CoreSession for PcfxSession {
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
        AvInfo {
            width: self.picture.image.width,
            height: self.picture.image.height,
            max_width: present::WIDTH,
            max_height: present::WOVEN_HEIGHT,
            aspect: ASPECT,
            fps: Ratio {
                numerator: PcfxTimebase::RATE,
                denominator: NonZeroU64::new(self.period).unwrap_or(NonZeroU64::MIN),
            },
            sample_rate: present::SAMPLE_RATE,
        }
    }

    fn options(&mut self) -> &mut dyn OptionSet {
        self
    }

    fn ports(&mut self) -> &mut dyn PortSet {
        self
    }

    fn media(&mut self) -> Option<&mut dyn MediaControl> {
        if self.discs.is_empty() {
            None
        } else {
            Some(self)
        }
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
        if !PcfxTimebase.is_live(at) {
            return Err(EventError::Unsupported);
        }
        if at.edge < cut.edge {
            return Err(EventError::Past);
        }
        if let HostEventKind::DiscIndex(index) = event.kind {
            return self.select_disc(at, index);
        }
        if let HostEventKind::Reset(kind) = event.kind {
            return match kind {
                // The console button is a timed input like any other.
                ResetKind::Soft => self.submit_input(at, PcfxHostEvent::Reset),
                ResetKind::PowerOn if at == cut => self.reset(kind),
                ResetKind::PowerOn => Err(EventError::Unsupported),
            };
        }
        match self.host_input(at, &event.kind)? {
            Some(input) => self.submit_input(at, input),
            None => Ok(()),
        }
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
            self.system.next_frame_cut()
        };
        let retained = ctl.phase == ExecutionPhase::Retained;
        if !PcfxTimebase.is_live(target)
            || target.edge <= self.cut().edge
            || (!retained && self.integrity_mode())
        {
            return self.stop(target);
        }
        // Advancement on a caller's private timeline stays private until a
        // checkpoint is restored. Prediction below rolls back its own branch.
        self.private |= !retained;
        let from = self.cut();
        let debug_live = retained && !self.integrity_mode();
        let mut debug_stop = None;
        if debug_live && self.debug.is_some() {
            if (!self.capture_open || self.capture.field.start == from)
                && self.debugger_apply_freezes().is_err()
            {
                return self.stop(target);
            }
            match self.debugger_run(target) {
                Ok(stop) => debug_stop = stop,
                Err(reason) => return RunOutcome::Stopped(reason),
            }
            if self.system.pcfx_field_info(self.capture.field).is_none()
                && let Some(reason) = debug_stop
            {
                return RunOutcome::Stopped(reason);
            }
        }
        let finalized = self.finish_field(ctl.video);
        if !retained && self.cut() != from {
            self.debugger_discontinuity();
        }
        if finalized.is_err() {
            return self.stop(target);
        }
        if debug_live {
            self.debugger_field_end(target, &mut debug_stop);
            if self.debugger_apply_freezes().is_err() {
                return self.stop(target);
            }
        }
        if retained && !self.private && self.cadence.is_some_and(|(_, complete)| complete) {
            self.backups.confirm(&self.system);
        }
        if ctl.audio && !self.capture.pcm.frames.is_empty() {
            out.audio.push(self.capture.pcm.batch());
        }
        let mut predicted = false;
        let predict =
            ctl.video && !self.private && debug_stop.is_none() && !self.debugger_has_freezes();
        if let Some(depth) = self.run_ahead.filter(|_| predict) {
            // The batch above borrows the retained capture, which prediction
            // swaps out and back untouched.
            let Ok(rendered) = self.predict(depth) else {
                return self.stop(target);
            };
            predicted = rendered;
        }
        if ctl.video {
            let picture = if predicted {
                &self.predicted
            } else {
                &self.picture
            };
            out.video = VideoOut::Software(picture.frame());
        }
        if let Some(mut reason) = debug_stop {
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
        match kind {
            ResetKind::Soft => self.submit_input(self.cut(), PcfxHostEvent::Reset),
            ResetKind::PowerOn => {
                self.gate.check()?;
                self.reboot()
            }
        }
    }

    fn integrity(&self) -> IntegrityReport {
        let mut report = IntegrityReport::default();
        if let Some(value) = self.value(PCFX_FXBMP_KEY) {
            report.options.push((PCFX_FXBMP_KEY.into(), value.into()));
        }
        if self.run_ahead.is_some() {
            // The class alone: an option row that no schema explains counts as
            // configuration, and a movie would then ask for the same setting.
            report
                .enhancements
                .push(EnhancementClass::InformedPresentation);
        }
        if self.gate.outside_writes != 0 || self.debugger_has_freezes() {
            report.enhancements.push(EnhancementClass::MachineAltering);
        }
        report
    }

    fn take_guest_diagnostics(&mut self) -> Vec<top_host_api::guest::GuestDiagnostic> {
        core::iter::from_fn(|| self.debugger_take_fault()).collect()
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        if self.integrity_mode() {
            None
        } else {
            Some(self)
        }
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl MediaControl for PcfxSession {
    fn ejected(&self) -> bool {
        self.system.pcfx_disc(self.cut()).1
    }

    fn image_count(&self) -> u32 {
        u32::try_from(self.discs.len()).unwrap_or(u32::MAX)
    }

    fn image_index(&self) -> u32 {
        let mounted = self.system.pcfx_disc(self.cut()).0;
        u32::from(mounted.unwrap_or(self.selected))
    }

    fn set_ejected(&mut self, ejected: bool) -> Result<(), ControlError> {
        let at = self.cut();
        match self
            .host_input(at, &HostEventKind::DiscEjected(ejected))
            .map_err(input::control_error)?
        {
            Some(event) => self.submit_input(at, event).map_err(input::control_error),
            None => Ok(()),
        }
    }

    fn set_image_index(&mut self, index: u32) -> Result<(), ControlError> {
        self.select_disc(self.cut(), index)
            .map_err(input::control_error)
    }
}

impl PortSet for PcfxSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if input::port(port).is_ok() {
            &self.devices
        } else {
            &[]
        }
    }

    fn device(&self, port: u32) -> Option<u32> {
        self.system
            .pcfx_port_device(input::port(port).ok()?, self.cut())
            .map(input::device_id)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        let port = input::port(port).map_err(input::control_error)?;
        let device = input::device_from_id(device).ok_or(ControlError::Unsupported)?;
        self.submit_input(self.cut(), PcfxHostEvent::Device { port, device })
            .map_err(input::control_error)
    }
}

impl OptionSet for PcfxSession {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }

    fn schema(&self) -> &[OptionDef] {
        &self.options
    }

    fn value(&self, key: &str) -> Option<&str> {
        (key == PCFX_FXBMP_KEY).then(|| if self.profile().fxbmp() { "on" } else { "off" })
    }
}

impl MemoryMap for PcfxSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        const MAP: [MemoryDescriptor; 3] = [
            region(0, top_core::pcfx::board::PCFX_RAM_SIZE),
            region(1, top_core::pcfx::board::PCFX_BACKUP_SIZE),
            region(2, top_core::pcfx::board::PCFX_FXBMP_SIZE),
        ];
        // The card region exists only on a fitted console.
        &MAP[..if self.profile().fxbmp() { 3 } else { 2 }]
    }

    fn view(&self, region: usize) -> Option<&[u8]> {
        match region {
            0 => Some(self.system.pcfx_dram()),
            1 => self.backup(PcfxSaveStore::Internal).map(|(cells, _)| cells),
            2 => self.backup(PcfxSaveStore::FxBmp).map(|(cells, _)| cells),
            _ => None,
        }
    }
}

/// Main RAM and the compact backup images, one address space each.
const fn region(space: u32, len: usize) -> MemoryDescriptor {
    MemoryDescriptor {
        space: AddressSpace(space),
        start: 0,
        len: len as u64,
        read_only: true,
        big_endian: false,
    }
}
