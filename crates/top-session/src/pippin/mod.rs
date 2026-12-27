// SPDX-License-Identifier: MPL-2.0
//! Apple Pippin host session (ADR-0058, ADR-0069, ADR-0070).
//!
//! 1. The caller supplies the identified ROM and an ordered, immutable set
//!    of discs. The tray, ADB contacts and pending reports are machine state.
//! 2. Run to a physical frame boundary. With no raster, give control back
//!    after 1/60 s of emulated time, with sound and no invented picture.
//!    A late start or reprogramming can extend a call to at most 1/30 s.
//! 3. Soft reset presses the board button. A power cycle starts a fresh
//!    machine with the current battery, flash, tray and controllers.
//! 4. Only a retained frame can publish writes. A foreign state detaches
//!    changed memories independently. Rewind awaits measurement (ADR-0071).
//! 5. The memory module belongs to the board at launch (ADR-0058 §3).
//!    A reset or power cycle keeps it. The bank sizes already belong to
//!    the machine's state identity, so a load cannot resize the console.
//! 6. Processor breakpoints pause before a new instruction. Keep the
//!    partially captured field and its original deadline across a pause.
//!    Only retained execution consults the debugger.

use alloc::{boxed::Box, format, vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::{
    Slot, System, av,
    pippin::{Launch, Machine, Model, Pippin, PippinExt, PowerOnError, applejack::Unit},
};
use top_host_api::{
    AvInfo, CoreInfo, CoreSession, EnhancementClass, EventError, ExecutionPhase, FrameOutputs,
    FrameRef, HostEvent, HostEventKind, IntegrityReport, LayerTap, Level, MediaControl,
    MemoryDescriptor, MemoryMap, OptionCategory, OptionDef, OptionSet, OptionValue, PcmBatch,
    PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome, SessionCaps,
    StateContext, StateError, StateSink, StateSource, StateToken, StopReason, Time, VideoOut,
};
use top_state::file::{self, Directory};
use top_time::{PippinTimebase, civil::CivilTime};

use crate::{
    FrameDigests, Pcm,
    save_set::SaveSet,
    state::{file_error, positional_error},
    system::{SAMPLE_RATE, cd_outcome, stopped},
};

mod debug;
mod input;
mod keys;
mod media;
mod present;
mod saves;
#[cfg(test)]
mod tests;

pub use input::{ADB_KEYBOARD, ADB_MOUSE, APPLEJACK, CONTROLS, EMPTY, MOUSE};
pub use keys::KEYBOARD;
pub use saves::{FLASH, PARAMETER_RAM};

const MAGIC: &[u8; 8] = b"TOPPIPN\x01";
const HZ: NonZeroU64 = NonZeroU64::new(PippinTimebase::TICKS_PER_SECOND).unwrap();
const INTERVAL: u64 = HZ.get() / 60;
const PCM_RATE: Ratio = ratio(SAMPLE_RATE as u64, 1);

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

const CAPS: SessionCaps = SessionCaps {
    probe: true,
    layers: false,
    timestamped_input: false,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

pub struct PippinSession {
    system: System<Pippin>,
    recovery: Box<Slot<Machine>>,
    instance: NonZeroU64,
    model: Model,
    module_mib: usize,
    options: Vec<OptionDef>,
    picture: present::Picture,
    partial: Option<(Time, av::FieldPrefix)>,
    debugger: debug::Debugger,
    pcm: Pcm,
    digests: Option<FrameDigests>,
    devices: Vec<PortDevice>,
    saves: SaveSet,
    clock: saves::Confirmed,
    detached_clock: Option<saves::Confirmed>,
    info: CoreInfo,
}

impl PippinSession {
    /// Start with an `AppleJack` on the first port. The caller supplies an
    /// empty save set, sealed for playback.
    ///
    /// # Errors
    /// A machine with unknown memory, invalid media or an unusable layout.
    pub fn boot(
        launch: Launch<'_>,
        instance: NonZeroU64,
        mut saves: SaveSet,
    ) -> Result<Self, PowerOnError> {
        let (model, module_mib) = (launch.model, launch.module_mib);
        let mut system = Pippin::power_on(launch, instance)?;
        system
            .pippin_plug(0, Unit::AppleJack)
            .map_err(PowerOnError::State)?;
        saves.add(FLASH, system.pippin_flash().bytes());
        saves.add(PARAMETER_RAM, &system.pippin_kept().parameters);
        Ok(Self {
            recovery: Box::new(system.slot()),
            clock: saves::Confirmed::new(&system),
            detached_clock: None,
            system,
            instance,
            model,
            module_mib,
            options: option_schema(),
            picture: present::Picture::new(),
            partial: None,
            debugger: debug::Debugger::default(),
            pcm: Pcm {
                first: 0,
                frames: Vec::with_capacity(SAMPLE_RATE as usize / 30),
                complete: true,
            },
            digests: None,
            devices: input::devices(),
            saves,
            info: CoreInfo {
                name: "TopEmu Pippin".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Apple Pippin".into()],
                content_types: vec!["iso".into(), "cue".into(), "chd".into()],
            },
        })
    }

    #[must_use]
    pub const fn model(&self) -> Model {
        self.model
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    #[must_use]
    pub const fn ticks_per_second() -> NonZeroU64 {
        HZ
    }

    #[must_use]
    pub const fn system(&self) -> &System<Pippin> {
        &self.system
    }

    /// The movie and state file share the power-on fill and media identities.
    #[must_use]
    pub fn launch_parameters(&self) -> &top_core::pippin::Parameters {
        top_state::Stateful::config(self.system.machine())
    }

    /// Digests of the last field, if it was complete.
    #[must_use]
    pub const fn digests(&self) -> Option<FrameDigests> {
        self.digests
    }

    /// The last picture of the present timeline.
    #[must_use]
    pub fn retained_picture(&self) -> Option<FrameRef<'_>> {
        self.picture.frame()
    }

    fn power_cycle(&mut self) -> Result<(), EventError> {
        let board = self.system.machine().board();
        let kept = self.system.pippin_kept();
        let mut launch = Launch::new(self.model, board.memory().rom().into(), CivilTime::MIN);
        launch.module_mib = self.module_mib;
        launch.discs = board.disc().discs().clone();
        launch.tray = Some(self.system.pippin_tray());
        launch.kept = Some(&kept);
        launch.away = Some(0);
        launch.flash = Some(self.system.pippin_flash().bytes());
        let mut next = Pippin::power_on(launch, self.instance).map_err(|_| EventError::Refused)?;
        for index in 0..2 {
            let unit = board
                .desktop()
                .ports()
                .unit(index)
                .ok_or(EventError::Refused)?;
            next.pippin_plug(index, unit)
                .map_err(|_| EventError::Refused)?;
        }
        self.system = next;
        *self.recovery = self.system.slot();
        self.restart_clock();
        Ok(())
    }

    /// Return whether this call produced a new picture for the host.
    fn run_field(&mut self, show: bool, debug: bool) -> Result<bool, StopReason> {
        let cut = self.cut();
        self.digests = None;
        let pcm = &mut self.pcm;
        let before = self.system.pippin_fields_completed();
        let (mut video, screen) = self.picture.begin();
        let from = if let Some((from, prefix)) = self.partial.take() {
            video.writer.resume(prefix);
            from
        } else {
            pcm.first = cut.edge.div_ceil(PippinTimebase::HOST_SAMPLE);
            pcm.frames.clear();
            pcm.complete = true;
            cut
        };
        for interval in [INTERVAL, 2 * INTERVAL] {
            let limit = PippinTimebase
                .checked_deadline(from, interval)
                .ok_or_else(|| stopped(self.system.cut(), from))?;
            if limit.edge <= self.system.cut().edge {
                continue;
            }
            let mut output = av::AvSink {
                video: &mut video,
                audio: pcm,
            };
            let mut hit = false;
            let outcome = if debug && self.debugger.armed() {
                self.system.run_pippin_debug(
                    limit,
                    &mut self.recovery,
                    &mut output,
                    &mut |machine| {
                        hit = self.debugger.matches(machine);
                        hit
                    },
                )
            } else {
                self.system
                    .run_pippin_field(limit, &mut self.recovery, &mut output)
            };
            // A device fault can still publish a shorter, replayed prefix.
            self.system
                .pippin_finish_trace(debug.then_some(&mut self.debugger.history));
            let cut = self.system.cut();
            let target = match &outcome {
                top_core::RunOutcome::Reached(at) => *at,
                _ => limit,
            };
            if let Err(reason) = cd_outcome(outcome, cut, target, av::SourceId::PippinVideo as u8) {
                if debug {
                    self.debugger.cancel_step();
                }
                return Err(reason);
            }
            if hit {
                self.partial = Some((from, video.writer.prefix()));
                let target = self
                    .system
                    .pippin_field_candidate()
                    .filter(|end| end.edge < limit.edge)
                    .unwrap_or(limit);
                return Err(self.debugger.finish(self.system.machine(), target));
            }
            if self.system.pippin_fields_completed() != before {
                if let Some(field) = self.system.pippin_finish_field(video.writer) {
                    self.digests = field
                        .digest()
                        .filter(|_| field.info.complete)
                        .zip(pcm.digest())
                        .map(|(vid2, aud1)| FrameDigests { vid2, aud1 });
                    return Ok(show && field.info.complete && screen.show(&field, &self.system));
                }
                break;
            }
            if self.system.pippin_field_candidate().is_none() {
                break;
            }
        }
        Ok(false)
    }

    /// Forget what belongs to the timeline that was left.
    fn after_restore(&mut self) {
        self.partial = None;
        self.debugger.after_restore();
        self.picture.clear();
        self.digests = None;
    }

    /// Encode the machine for a file.
    ///
    /// # Errors
    /// Refuses contexts other than a file or this build.
    pub fn save_bytes(&self, context: StateContext) -> Result<Vec<u8>, StateError> {
        check_context(context)?;
        let mut scratch = self.system.state_scratch();
        let (bound, _) = self
            .system
            .pippin_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut bytes = MAGIC.to_vec();
        bytes.resize(MAGIC.len() + bound, 0);
        let len = self
            .system
            .pippin_save_file(&mut bytes[MAGIC.len()..], &mut scratch)
            .map_err(file_error)?;
        bytes.truncate(MAGIC.len() + len);
        Ok(bytes)
    }

    /// Replace the machine with a saved one of the same launch. The machine
    /// is left alone if the state is refused.
    ///
    /// # Errors
    /// Refuses foreign or damaged states and unsupported contexts.
    pub fn load_bytes(&mut self, context: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        check_context(context)?;
        let bytes = bytes.strip_prefix(MAGIC).ok_or(StateError::Incompatible)?;
        if file::image_epoch(bytes).map_err(file_error)? != self.system.behaviour_epoch() {
            return Err(StateError::Incompatible);
        }
        let mut scratch = self.system.state_scratch();
        let (_, chunks) = self
            .system
            .pippin_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut directory = Directory::try_new(chunks).map_err(file_error)?;
        self.system
            .pippin_load_file(bytes, &mut scratch, &mut directory)
            .map_err(file_error)?;
        self.after_restore();
        self.saves_restored(context);
        Ok(())
    }

    /// Hash of the machine at its cut.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    pub fn state_hash(&mut self) -> Result<top_state::StateHash, StateError> {
        let (mut scratch, mut cache) = self.system.hash_tools();
        self.system
            .state_hash(&mut scratch, &mut cache)
            .map_err(positional_error)
    }
}

const fn check_context(context: StateContext) -> Result<(), StateError> {
    match context {
        StateContext::File | StateContext::SameBinary | StateContext::SameInstance => Ok(()),
        StateContext::Netplay | StateContext::SameInstanceManaged => Err(StateError::Unsupported),
    }
}

impl CoreSession for PippinSession {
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
        self.picture.info()
    }

    fn options(&mut self) -> &mut dyn OptionSet {
        self
    }

    fn ports(&mut self) -> &mut dyn PortSet {
        self
    }

    /// Only the discs supplied at launch are available.
    fn media(&mut self) -> Option<&mut dyn MediaControl> {
        (self.image_count() != 0).then_some(self)
    }

    fn memory(&self) -> &dyn MemoryMap {
        self
    }

    fn levels(&self) -> Option<&[Level]> {
        None
    }

    /// Input acts at the cut; the machine takes no later timestamp.
    fn push_event(&mut self, event: HostEvent) -> Result<(), EventError> {
        if let HostEventKind::Keys { path, down } = event.kind {
            return self.keys_event(event.at, path, down);
        }
        if let HostEventKind::Device { path, input } = event.kind {
            return self.device_event(event.at, path, &input);
        }
        let cut = self.cut();
        match event.at {
            Some(at) if at.domain != cut.domain => return Err(EventError::Unsupported),
            Some(at) if at.edge < cut.edge => return Err(EventError::Past),
            Some(at) if at.edge > cut.edge => return Err(EventError::Unsupported),
            _ => {}
        }
        match event.kind {
            HostEventKind::Reset(kind) => self.reset(kind),
            HostEventKind::DiscEjected(open) => self.move_tray(open),
            HostEventKind::DiscIndex(index) => self.change_disc(index),
            _ => Err(EventError::Unsupported),
        }
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        let shown = ctl.phase != ExecutionPhase::Speculative;
        let displayed =
            match self.run_field(ctl.video && shown, ctl.phase == ExecutionPhase::Retained) {
                Ok(displayed) => displayed,
                Err(stop) => return RunOutcome::Stopped(stop),
            };
        if ctl.phase == ExecutionPhase::Retained {
            self.confirm_saves();
        }
        if ctl.audio && shown && self.pcm.complete {
            out.audio.push(PcmBatch {
                first: self.pcm.first,
                rate: PCM_RATE,
                frames: &self.pcm.frames,
            });
        }
        if displayed && let Some(frame) = self.retained_picture() {
            out.video = VideoOut::Software(frame);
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
        let StateSource::Bytes(bytes) = src else {
            return Err(StateError::Unsupported);
        };
        self.load_bytes(ctx, bytes)
    }

    fn release_state(&mut self, _: StateToken) {}

    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        match kind {
            ResetKind::PowerOn => self.power_cycle()?,
            ResetKind::Soft => self
                .system
                .pippin_reset(&mut ())
                .map_err(|_| EventError::Refused)?,
        }
        self.after_restore();
        Ok(())
    }

    fn integrity(&self) -> IntegrityReport {
        IntegrityReport::default()
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        Some(self)
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

/// The size of the module alone, excluding on-board RAM and video memory.
pub const EXPANSION_KEY: &str = "pippin.expansion";

/// Console hardware model (`Atmark`, `@WORLD`, or `KMP 2000`).
pub const MODEL_KEY: &str = "pippin.model";

/// Stable model list in display order, default first.
pub const MODELS: [Model; 3] = Model::ALL;

/// Stable setting keys and the corresponding `Launch::module_mib` values.
pub const MODULES: [(&str, usize); 5] = [
    ("none", 0),
    ("2mib", 2),
    ("4mib", 4),
    ("8mib", 8),
    ("16mib", 16),
];

/// The same choices before launch and in the running session.
#[must_use]
pub fn option_schema() -> Vec<OptionDef> {
    vec![
        OptionDef {
            key: EXPANSION_KEY.into(),
            label: "Memory expansion".into(),
            description: "Adds RAM to the console's 5 MiB of on-board main memory. When unset, KMP 2000 defaults to 2 MiB (8 MiB combined with 1 MiB video memory)."
                .into(),
            category: None,
            values: MODULES
                .into_iter()
                .map(|(key, mib)| OptionValue {
                    key: key.into(),
                    label: if mib == 0 {
                        "None".into()
                    } else {
                        format!("{mib} MiB")
                    },
                })
                .collect(),
            default: MODULES[0].0.into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        },
        OptionDef {
            key: MODEL_KEY.into(),
            label: "Model".into(),
            description: "Selects the Pippin console profile (Atmark, @WORLD, or KMP 2000). KMP 2000 defaults to a 2 MiB memory expansion (8 MiB combined)."
                .into(),
            category: None,
            values: MODELS
                .into_iter()
                .map(|model| OptionValue {
                    key: model.id().into(),
                    label: model.label().into(),
                })
                .collect(),
            default: Model::Atmark.id().into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        },
    ]
}

impl OptionSet for PippinSession {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }

    fn schema(&self) -> &[OptionDef] {
        &self.options
    }

    fn value(&self, key: &str) -> Option<&str> {
        match key {
            MODEL_KEY => Some(self.model.id()),
            EXPANSION_KEY => MODULES
                .into_iter()
                .find_map(|(name, mib)| (mib == self.module_mib).then_some(name)),
            _ => None,
        }
    }
}

impl MemoryMap for PippinSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }

    fn view(&self, _: usize) -> Option<&[u8]> {
        None
    }
}
