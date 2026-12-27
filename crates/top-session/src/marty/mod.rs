// SPDX-License-Identifier: MPL-2.0
//! FM Towns Marty host session (ADR-0055, ADR-0063, ADR-0070).
//!
//! A frame advances to the next field boundary. Host buffers and confirmed
//! battery images stay outside the machine state. Ports and the mounted
//! floppy, including its writes, belong to the machine. The drive has no
//! live swap operation yet.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::{
    Play, Slot, System, av,
    marty::{Launch, Machine, Marty, MartyDebugRun, MartyExt, Model, RamSize},
};
use top_host_api::{
    AvInfo, CoreInfo, CoreSession, EnhancementClass, EventError, ExecutionPhase, FrameOutputs,
    FrameRef, HostEvent, HostEventKind, IntegrityReport, LayerTap, Level, MediaControl,
    MemoryDescriptor, MemoryMap, OptionCategory, OptionDef, OptionSet, OptionValue, PcmBatch,
    PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome, SessionCaps,
    StateContext, StateError, StateSink, StateSource, StateToken, StopReason, Time, VideoOut,
    clock::ClockSource,
};
use top_state::file::{self, Directory};
use top_time::MartyTimebase as Grid;

use crate::{
    FrameDigests, Pcm,
    save_set::SaveSet,
    state::{file_error, positional_error},
    system::{SAMPLE_RATE, cd_outcome, stopped},
};

mod debug;
#[cfg(test)]
mod debug_tests;
mod input;
mod present;
mod saves;
#[cfg(test)]
mod tests;

pub use input::{EMPTY, MOUSE, MOUSE_CONTROLS, PAD, PAD_CONTROLS, SIX_BUTTON, SIX_CONTROLS};
pub use saves::{BACKUP, ConfirmedClock, FLOPPY, SETTINGS};

use present::{MAX_HEIGHT, MAX_WIDTH, Picture};

/// A field lasts 800.8 samples. Leave room for either endpoint.
const PCM_FRAMES: usize = 802;
const HZ: NonZeroU64 = NonZeroU64::new(Grid::TICKS_PER_SECOND).unwrap();

/// A sample belongs to the interval containing its end tick.
const fn position(cut: Time) -> u64 {
    cut.edge.saturating_sub(1) / Grid::HOST_SAMPLE
}

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

const PCM_RATE: Ratio = ratio(SAMPLE_RATE as u64, 1);

const CAPS: SessionCaps = SessionCaps {
    probe: true,
    layers: false,
    timestamped_input: false,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

/// A running console.
pub struct MartySession {
    system: System<Marty>,
    recovery: Box<Slot<Machine>>,
    instance: NonZeroU64,
    options: Vec<OptionDef>,
    picture: Picture,
    pcm: Pcm,
    digests: Option<FrameDigests>,
    devices: Vec<PortDevice>,
    saves: SaveSet,
    /// Last confirmed floppy export in this power cycle.
    floppy_revision: Option<u64>,
    clock: ConfirmedClock,
    persist_clock: bool,
    /// Elapsed clock ticks in earlier power cycles of this session.
    clock_offset: u64,
    /// None after stepping back across a date write.
    date_writes: Option<u64>,
    detached_clock: Option<ConfirmedClock>,
    debugger: debug::MartyDebugger,
    info: CoreInfo,
}

impl MartySession {
    /// Switch on with the battery images of this launch and an empty save set.
    /// A fixed date leaves the console's saved clock alone.
    ///
    /// # Errors
    /// Rejects unsupported devices or a state layout the kernel cannot represent.
    pub fn boot(
        launch: Launch,
        source: ClockSource,
        instance: NonZeroU64,
        mut saves: SaveSet,
    ) -> Result<Self, StateError> {
        let system =
            Marty::power_on(launch, instance).map_err(|error| positional_error(error.0))?;
        let model = system.machine().model();
        let [settings, backup] = system.machine().memory().battery_backed();
        saves.add(SETTINGS, settings.bytes());
        saves.add(BACKUP, backup.bytes());
        let floppy_revision = saves::mount_floppy(&mut saves, system.machine());
        Ok(Self {
            options: option_schema(),
            floppy_revision,
            recovery: Box::new(system.slot()),
            picture: Picture::new(),
            clock: ConfirmedClock::at(&system),
            persist_clock: source != ClockSource::Fixed,
            clock_offset: 0,
            date_writes: Some(system.machine().clock().date_writes()),
            detached_clock: None,
            debugger: debug::MartyDebugger::new(),
            saves,
            system,
            instance,
            pcm: Pcm {
                first: 0,
                frames: Vec::with_capacity(PCM_FRAMES),
                complete: true,
            },
            digests: None,
            devices: input::devices(),
            info: CoreInfo {
                name: "TopEmu Marty".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec![model_name(model).into()],
                content_types: if model.has_floppy() {
                    ["d77", "d88", "hdm", "ima", "img", "xdf", "2hd"]
                        .into_iter()
                        .map(Into::into)
                        .collect()
                } else {
                    Vec::new()
                },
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
    pub const fn system(&self) -> &System<Marty> {
        &self.system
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

    /// Run to the next start of a field.
    fn run_field(&mut self, show: bool) -> Result<(), StopReason> {
        let from = self.cut();
        self.digests = None;
        self.picture.clear();
        let Some(field) = self.system.marty_field_target() else {
            return Err(stopped(from, from));
        };
        if let Some(reason) = self.debugger.take_deferred_hit(from, field.target) {
            return Err(reason);
        }
        let pcm = &mut self.pcm;
        pcm.first = position(from);
        pcm.frames.clear();
        pcm.complete = true;
        let (mut writer, painter) = self.picture.begin();
        let outcome = if self.debugger.is_active() {
            let mut observer = debug::RunObserver::new(&mut self.debugger, self.system.machine());
            let run = self.system.run_marty_debug(
                &mut Play,
                field.target,
                &mut self.recovery,
                &mut av::AvSink {
                    video: &mut writer,
                    audio: pcm,
                },
                &mut observer,
            );
            match run {
                MartyDebugRun::Done(outcome) => outcome,
                MartyDebugRun::StoppedAt(cut) => {
                    self.picture.clear();
                    self.digests = None;
                    let is_open = self.system.machine().is_open_step();
                    let reason = observer
                        .finish(cut, field.target, is_open)
                        .unwrap_or_else(|| stopped(cut, field.target));
                    return Err(reason);
                }
            }
        } else {
            self.system.run_marty_with_output(
                &mut Play,
                field.target,
                &mut self.recovery,
                &mut av::AvSink {
                    video: &mut writer,
                    audio: pcm,
                },
            )
        };
        let cut = self.system.cut();
        cd_outcome(outcome, cut, field.target, av::SourceId::MartyVideo as u8)?;
        let Some(captured) = self.system.marty_finish_field(field, writer) else {
            return Err(stopped(cut, field.target));
        };
        let position = position(cut);
        pcm.complete &= pcm.first + pcm.frames.len() as u64 == position;
        self.digests = captured
            .digest()
            .filter(|_| captured.info.complete)
            .zip(pcm.digest())
            .map(|(vid2, aud1)| FrameDigests { vid2, aud1 });
        if show {
            painter.show(&captured);
        }
        Ok(())
    }

    /// Forget what belongs to the timeline that was left.
    fn after_restore(&mut self) {
        self.picture.clear();
        self.digests = None;
        self.debugger.after_restore();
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
            .marty_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut bytes = vec![0; bound];
        let len = self
            .system
            .marty_save_file(&mut bytes, &mut scratch, &[])
            .map_err(file_error)?;
        bytes.truncate(len);
        Ok(bytes)
    }

    /// Replace the machine with a saved one of the same launch. The machine
    /// is left alone if the state is refused.
    ///
    /// # Errors
    /// Refuses foreign or damaged states and unsupported contexts.
    /// A floppy mismatch names the required image on port 2, after the pads.
    pub fn load_bytes(&mut self, context: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        check_context(context)?;
        let mut scratch = self.system.state_scratch();
        let (_, chunks) = self
            .system
            .marty_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut directory = Directory::try_new(chunks).map_err(file_error)?;
        if let Err(error) = self
            .system
            .marty_load_file(bytes, &mut scratch, &mut directory)
        {
            if error
                == file::Error::Scalar(top_state::StateError::IncompatibleOption(
                    top_core::marty::state::OTHER_FLOPPY,
                ))
            {
                return Err(StateError::OtherUnit {
                    at: top_host_api::DevicePath::port(2),
                    unit: scratch.scalars().floppy_tag(),
                });
            }
            return Err(file_error(error));
        }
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

impl CoreSession for MartySession {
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
            width: self.picture.width(),
            height: self.picture.height(),
            max_width: MAX_WIDTH,
            max_height: MAX_HEIGHT,
            aspect: ratio(4, 3),
            fps: ratio(HZ.get(), Grid::FIELD),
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

    /// Input acts at the cut; the machine takes no later timestamp.
    fn push_event(&mut self, event: HostEvent) -> Result<(), EventError> {
        match event.kind {
            HostEventKind::Device { path, input } => self.device_event(event.at, path, &input),
            HostEventKind::Reset(kind) => {
                top_host_api::controls::admit_path(
                    self.cut(),
                    event.at,
                    top_host_api::DevicePath::CONSOLE,
                )?;
                self.reset(kind)
            }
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
        if let Err(stop) = self.run_field(ctl.video && shown) {
            return RunOutcome::Stopped(stop);
        }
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
        out.video = self
            .retained_picture()
            .map_or(VideoOut::None, VideoOut::Software);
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
        if kind == ResetKind::Soft {
            return Err(EventError::Unsupported);
        }
        let launch = self
            .system
            .machine()
            .power_cycle()
            .map_err(|_| EventError::Refused)?;
        let next = Marty::power_on(launch, self.instance).map_err(|_| EventError::Refused)?;
        // The machine restarts at tick zero with a fresh write counter. The
        // battery kept running, so retain the elapsed ticks and stamp base.
        self.clock_offset = self.clock_offset.saturating_add(self.cut().edge);
        if self.date_writes == Some(self.system.machine().clock().date_writes()) {
            self.date_writes = Some(next.machine().clock().date_writes());
        } else {
            self.date_writes = None;
        }
        self.system = next;
        self.floppy_revision = None;
        *self.recovery = self.system.slot();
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

/// Total main memory, including the 2 MiB on the board.
pub const RAM_KEY: &str = "marty.ram";
/// Selects the board, firmware set and console storage at launch.
pub const MODEL_KEY: &str = "marty.model";
pub const MODELS: [Model; 2] = [Model::Console, Model::Car];

const fn model_name(model: Model) -> &'static str {
    match model {
        Model::Console => "FM Towns Marty",
        Model::Car => "FM Towns Car Marty",
    }
}

/// Stable launch keys in display order, standard console first.
pub const RAM_SIZES: [(&str, RamSize); 2] =
    [("2mib", RamSize::Standard), ("4mib", RamSize::Expanded)];

/// The launch choices a host can display before starting a session.
#[must_use]
pub fn option_schema() -> Vec<OptionDef> {
    vec![
        OptionDef {
            key: RAM_KEY.into(),
            label: "Main memory".into(),
            description: "Both boards have 2 MiB. The home console can add a 2 MiB card.".into(),
            category: None,
            values: RAM_SIZES
                .into_iter()
                .map(|(key, ram)| OptionValue {
                    key: key.into(),
                    label: alloc::format!("{} MiB", ram.bytes() >> 20),
                })
                .collect(),
            default: RAM_SIZES[0].0.into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        },
        OptionDef {
            key: MODEL_KEY.into(),
            label: "Model".into(),
            description: "Car Marty uses its own firmware and has no floppy drive.".into(),
            category: None,
            values: MODELS
                .into_iter()
                .map(|model| OptionValue {
                    key: model.id().into(),
                    label: model_name(model).into(),
                })
                .collect(),
            default: Model::Console.id().into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        },
    ]
}

impl OptionSet for MartySession {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }

    fn schema(&self) -> &[OptionDef] {
        &self.options
    }

    fn value(&self, key: &str) -> Option<&str> {
        if key == MODEL_KEY {
            return Some(self.system.machine().model().id());
        }
        if key != RAM_KEY {
            return None;
        }
        let fitted = self.system.machine().memory().ram_size();
        RAM_SIZES
            .into_iter()
            .find_map(|(name, ram)| (ram == fitted).then_some(name))
    }
}

impl MemoryMap for MartySession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }

    fn view(&self, _: usize) -> Option<&[u8]> {
        None
    }
}
