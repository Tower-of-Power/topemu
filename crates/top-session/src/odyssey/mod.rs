// SPDX-License-Identifier: MPL-2.0
//! Magnavox Odyssey (1972) host session: one field per frame, declared
//! controls and state files at a cut (ADR-0047).
//!
//! 1. The console has no sound, so a frame carries no audio batch and the
//!    only digest is the one of the picture.
//! 2. The console has no reset switch. RESET on a player unit is a control of
//!    that unit. The power switch leaves every knob where it is.
//! 3. The rifle is not a declared device yet, so a session refuses it.
//! 4. The board run and the vertical profile are options that need a new start.
//!    The card is content and not an option (ADR-0066 §3.1).

use alloc::{boxed::Box, string::String, vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::{
    Play, Slot, System,
    av::{FieldPrefix, FieldWriter},
    odyssey::{
        Config, FieldTarget, MAX_ROWS, MAX_SPANS, Machine, Odyssey, OdysseyExt, PowerOnError,
        TICKS_PER_SECOND, card_digest,
    },
};
use top_host_api::{
    AvInfo, CoreInfo, CoreSession, DeviceInput, DevicePath, EventError, ExecutionPhase, FieldInfo,
    FrameOutputs, FrameRef, HostEvent, HostEventKind, IntegrityReport, LayerTap, Level,
    MediaControl, MemoryDescriptor, MemoryMap, OptionDef, OptionSet, PortDevice, PortSet, Probe,
    Ratio, ResetKind, RunControl, RunOutcome, SessionCaps, StateContext, StateError, StateSink,
    StateSource, StateToken, StopReason, Time, VideoOut,
};
use top_state::file::{self, Directory};

use crate::{
    Capture,
    state::{encode_slot, file_error, positional_error, thumbnail},
    system::{SAMPLE_RATE, stopped},
};

mod controls;
mod debug;
mod options;
mod present;
mod signals;
#[cfg(test)]
mod tests;
mod timeline;

pub use controls::{CONSOLE_CONTROLS, PLAYER_CONTROLS, PLAYER_UNIT};
pub use options::{
    ODYSSEY_RUN_KEY, ODYSSEY_VERTICAL_KEY, odyssey_option_schema, odyssey_run_key, odyssey_select,
};
pub use signals::signal_view;

use debug::Step;
use present::Picture;
use timeline::History;

const MAGIC: &[u8; 8] = b"TOPODY1\x01";
/// The label and the picture of a slot.
const SLOT_CHUNKS: usize = 2;
const HZ: NonZeroU64 = NonZeroU64::new(TICKS_PER_SECOND).unwrap();

const CAPS: SessionCaps = SessionCaps {
    probe: true,
    layers: false,
    timestamped_input: false,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

/// Why a session could not start.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OdysseyBootError {
    /// The rifle has no declared controls yet, so nothing could fire it.
    Rifle,
    PowerOn(PowerOnError),
}

/// A running console.
pub struct OdysseySession {
    system: System<Odyssey>,
    recovery: Box<Slot<Machine>>,
    instance: NonZeroU64,
    capture: Capture,
    /// A field that a step has stopped in, and its output so far.
    partial: Option<(FieldTarget, FieldPrefix)>,
    picture: Picture,
    /// The field that `picture` holds, if it is of the present timeline.
    shown: Option<FieldInfo>,
    digest: Option<u64>,
    step: Option<Step>,
    next_rule: top_host_api::RuleId,
    history: History,
    devices: Vec<PortDevice>,
    options: Vec<OptionDef>,
    info: CoreInfo,
}

impl OdysseySession {
    /// Power the console on.
    ///
    /// # Errors
    /// Refuses the rifle, and a board run without parameters.
    pub fn boot(config: Config, instance: NonZeroU64) -> Result<Self, OdysseyBootError> {
        if config.rifle {
            return Err(OdysseyBootError::Rifle);
        }
        let system = Odyssey::power_on(config, instance).map_err(OdysseyBootError::PowerOn)?;
        Ok(Self {
            recovery: Box::new(system.slot()),
            history: History::new(system.state_scratch()),
            system,
            instance,
            capture: Capture::with_capacity(MAX_ROWS, MAX_SPANS, MAX_SPANS),
            partial: None,
            picture: Picture::new(),
            shown: None,
            digest: None,
            step: None,
            next_rule: 1,
            devices: controls::devices(),
            options: odyssey_option_schema(),
            info: CoreInfo {
                name: "TopEmu Magnavox Odyssey".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Magnavox Odyssey".into()],
                content_types: Vec::<String>::new(),
            },
        })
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
    pub const fn system(&self) -> &System<Odyssey> {
        &self.system
    }

    /// Digest of the picture of the last field, if it was complete.
    #[must_use]
    pub const fn digest(&self) -> Option<u64> {
        self.digest
    }

    /// The last picture of the present timeline.
    #[must_use]
    pub fn retained_picture(&self) -> Option<FrameRef<'_>> {
        self.shown.as_ref().map(|info| self.picture.frame(info))
    }

    /// The field that the next run works on.
    fn field_target(&self) -> Option<FieldTarget> {
        self.partial
            .map(|(field, _)| field)
            .or_else(|| self.system.odyssey_field_target())
    }

    /// Run to the end of the field, or to an earlier stop of a step. `Ok`
    /// means that the field ended, with the stop of a step that ended there.
    fn run_field(&mut self, draw: bool) -> Result<Option<StopReason>, StopReason> {
        let from = self.cut();
        let Some(field) = self.field_target() else {
            return Err(stopped(from, from));
        };
        let mut writer = FieldWriter::new(
            &mut self.capture.lines,
            &mut self.capture.spans,
            &mut self.capture.codes,
        );
        if let Some((_, prefix)) = self.partial {
            writer.resume(prefix);
        } else {
            self.digest = None;
            self.capture.view = None;
        }
        let armed = self.step.filter(|step| step.at.edge <= field.target.edge);
        let target = armed.map_or(field.target, |step| step.at);
        let outcome =
            self.system
                .run_odyssey_with_output(&mut Play, target, &mut self.recovery, &mut writer);
        self.partial = Some((field, writer.prefix()));
        if outcome != top_core::RunOutcome::Reached(target) {
            return Err(stopped(self.system.cut(), field.target));
        }
        let stop = armed.map(|step| {
            self.step = None;
            step.stop(field.target)
        });
        if target != field.target {
            return Err(stop.unwrap_or_else(|| stopped(target, field.target)));
        }
        self.partial = None;
        let Some(captured) = self.system.odyssey_finish_field(field, writer) else {
            return Err(stopped(target, field.target));
        };
        self.digest = captured.digest().filter(|_| captured.info.complete);
        if draw {
            self.picture.draw(&captured);
        }
        self.capture.projected.clear();
        let info = crate::project(&captured, &mut self.capture.projected);
        self.capture.view = Some((info, captured.spans.len(), captured.codes.len()));
        if draw {
            self.shown = Some(info);
        }
        Ok(stop)
    }

    /// Forget what belongs to the timeline that was left.
    fn after_restore(&mut self) {
        self.capture.view = None;
        self.partial = None;
        self.shown = None;
        self.digest = None;
        self.step = None;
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
            .odyssey_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut bytes = MAGIC.to_vec();
        bytes.resize(MAGIC.len() + bound, 0);
        let len = self
            .system
            .odyssey_save_file(&mut bytes[MAGIC.len()..], &mut scratch, &[])
            .map_err(file_error)?;
        bytes.truncate(MAGIC.len() + len);
        Ok(bytes)
    }

    /// Whether [`Self::save_slot`] has a picture to keep. There is none before
    /// the first whole field after power-on or a load.
    #[must_use]
    pub const fn slot_ready(&self) -> bool {
        self.shown.is_some()
    }

    /// A state file with a label and the last picture, as the desktop's slots
    /// list them. It has no `MAGIC`: the container starts the file.
    ///
    /// # Errors
    /// Refuses a cut without a picture.
    pub fn save_slot(&self, label: &str) -> Result<Vec<u8>, StateError> {
        let info = self.shown.as_ref().ok_or(StateError::Invalid)?;
        let mut scratch = self.system.state_scratch();
        let (bound, _) = self
            .system
            .odyssey_file_requirements(&mut scratch)
            .map_err(file_error)?;
        encode_slot(
            info.index,
            card_digest(&self.config().links),
            label,
            &thumbnail(self.picture.frame(info)),
            bound,
            |out, chunks| self.system.odyssey_save_file(out, &mut scratch, chunks),
        )
    }

    /// Replace the machine with a saved one of the same launch, from
    /// [`Self::save_bytes`] or [`Self::save_slot`]. The machine is left alone
    /// if the state is refused.
    ///
    /// # Errors
    /// Refuses foreign or damaged states and unsupported contexts.
    pub fn load_bytes(&mut self, context: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        check_context(context)?;
        let bytes = bytes.strip_prefix(MAGIC).unwrap_or(bytes);
        if file::image_epoch(bytes).map_err(file_error)? != self.system.behaviour_epoch() {
            return Err(StateError::Incompatible);
        }
        let mut scratch = self.system.state_scratch();
        let (_, chunks) = self
            .system
            .odyssey_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut directory = Directory::try_new(chunks + SLOT_CHUNKS).map_err(file_error)?;
        self.system
            .odyssey_load_file(bytes, &mut scratch, &mut directory)
            .map_err(file_error)?;
        self.history.clear();
        self.after_restore();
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

    /// Off and on again. Nobody touched the controls meanwhile.
    fn power_cycle(&mut self) -> Result<(), EventError> {
        let config = *self.system.machine().launch();
        let mut system =
            Odyssey::power_on(config, self.instance).map_err(|_| EventError::Refused)?;
        for path in controls::PATHS {
            if let Some(input) = self.device_state(path) {
                controls::apply(&mut system, path, &input)?;
            }
        }
        *self.recovery = system.slot();
        self.system = system;
        self.history.clear();
        self.after_restore();
        Ok(())
    }

    /// Hand a checked sample to the machine at the cut.
    fn device_event(
        &mut self,
        at: Option<Time>,
        path: DevicePath,
        input: &DeviceInput,
    ) -> Result<(), EventError> {
        top_host_api::controls::admit_device(self, self.cut(), at, path, input)?;
        controls::apply(&mut self.system, path, input)
    }
}

const fn check_context(context: StateContext) -> Result<(), StateError> {
    match context {
        StateContext::File | StateContext::SameBinary | StateContext::SameInstance => Ok(()),
        StateContext::Netplay | StateContext::SameInstanceManaged => Err(StateError::Unsupported),
    }
}

impl CoreSession for OdysseySession {
    fn info(&self) -> &CoreInfo {
        &self.info
    }

    fn caps(&self) -> &SessionCaps {
        &CAPS
    }

    fn av_info(&self) -> AvInfo {
        let field = self.system.machine().board().timing.field_ticks;
        AvInfo {
            width: present::WIDTH,
            height: present::HEIGHT,
            max_width: present::WIDTH,
            max_height: present::HEIGHT,
            aspect: present::ASPECT,
            fps: Ratio {
                numerator: HZ.get(),
                denominator: NonZeroU64::new(field).unwrap_or(NonZeroU64::MIN),
            },
            sample_rate: Ratio {
                numerator: u64::from(SAMPLE_RATE),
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
        None
    }

    fn memory(&self) -> &dyn MemoryMap {
        self
    }

    fn levels(&self) -> Option<&[Level]> {
        None
    }

    /// Input acts at the cut; the machine takes no other timestamp.
    fn push_event(&mut self, event: HostEvent) -> Result<(), EventError> {
        match event.kind {
            HostEventKind::Device { path, input } => self.device_event(event.at, path, &input),
            HostEventKind::Reset(kind) if event.at.is_none_or(|at| at == self.cut()) => {
                self.reset(kind)
            }
            HostEventKind::Reset(_) => Err(EventError::Refused),
            _ => Err(EventError::Unsupported),
        }
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        let draw = ctl.video && ctl.phase != ExecutionPhase::Speculative;
        let stop = match self.run_field(draw) {
            Ok(stop) => stop,
            Err(stop) => return RunOutcome::Stopped(stop),
        };
        if draw {
            out.video = self
                .retained_picture()
                .map_or(VideoOut::None, VideoOut::Software);
        }
        stop.map_or(RunOutcome::FrameDone, |mut stop| {
            stop.field_finalized = true;
            RunOutcome::Stopped(stop)
        })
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
            ResetKind::Soft => Err(EventError::Unsupported),
            ResetKind::PowerOn => self.power_cycle(),
        }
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

/// The console has no memory.
impl MemoryMap for OdysseySession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }

    fn view(&self, _: usize) -> Option<&[u8]> {
        None
    }
}
