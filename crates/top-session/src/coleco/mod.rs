// SPDX-License-Identifier: MPL-2.0
//! `ColecoVision` host session: one field per frame, controllers on two
//! connectors, and state files at a field boundary (ADR-0045).
//!
//! The picture is the discrete TI source the SG-1000 uses, shown with the
//! same colours and shape. The console has a TMS9928A or TMS9929A, so the
//! component table applies.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::{NonZeroU16, NonZeroU64};

use top_core::{
    Slot, System, av,
    coleco::{
        BoardProfile, Cartridge, Coleco, ColecoExt, Config, FieldTarget, Firmware, Machine,
        PowerOnError, VideoStandard,
    },
};
use top_host_api::{
    AvInfo, CoreInfo, CoreSession, EventError, ExecutionPhase, FrameOutputs, FrameRef, HostEvent,
    HostEventKind, IntegrityReport, LayerTap, Level, MediaControl, MemoryDescriptor, MemoryMap,
    OptionCategory, OptionDef, OptionSet, PcmBatch, PortDevice, PortSet, Probe, Ratio, ResetKind,
    RunControl, RunOutcome, SessionCaps, StateContext, StateError, StateSink, StateSource,
    StateToken, StopReason, Time, VideoOut,
};
use top_state::file::{self, Directory, FileMachine};

use crate::{
    Capture, FrameDigests, Surface, TI_COMPONENT,
    save_set::{Lineage, SaveSet},
    state::{file_error, positional_error},
    system::{SAMPLE_RATE, stopped},
};

mod debug;
mod devices;
mod em1;
mod input;
mod keys;
#[cfg(test)]
mod tests;

pub use devices::{DRIVING, HAND, ROLLER, SUPER_ACTION};
pub use em1::Em1Session;
pub use input::{
    COLECO_DRIVING, COLECO_HAND, COLECO_NONE, COLECO_ROLLER, COLECO_SUPER_ACTION,
    MAX_STEPS_PER_FIELD,
};
pub use keys::{HAND_KEYS, ROLLER_KEYS, SUPER_ACTION_KEYS};

/// The first (and only) save medium of this family, owned by the cartridge.
pub const EEPROM_SAVE: top_host_api::SaveId = top_host_api::SaveId {
    console: 0,
    decl: 0,
    at: top_host_api::DevicePath::CONSOLE,
};

const MAGIC: &[u8; 8] = b"TOPCLCO\x01";
const LINE_TICKS: u16 = 10_260;
const DOT_TICKS: usize = 30;
const DOTS: usize = 284;
const LINES: u16 = 192;
const PCM_RATE: Ratio = Ratio {
    numerator: SAMPLE_RATE as u64,
    denominator: NonZeroU64::MIN,
};
const HZ: NonZeroU64 = NonZeroU64::new(161_079_525).unwrap();
/// Size of the retained picture, in ticks and lines.
const PICTURE: [NonZeroU16; 2] = [
    NonZeroU16::new(LINE_TICKS).unwrap(),
    NonZeroU16::new(LINES).unwrap(),
];
const THREE: NonZeroU64 = NonZeroU64::new(3).unwrap();

const CAPS: SessionCaps = SessionCaps {
    probe: true,
    layers: false,
    timestamped_input: false,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

/// Everything a power cycle starts from.
#[derive(Clone)]
pub struct ColecoBoot {
    pub config: Config,
    /// The 8 KiB console ROM. The console does nothing without it.
    pub firmware: Option<Firmware>,
    pub cartridge: Cartridge,
}

/// A running console.
pub struct ColecoSession {
    system: System<Coleco>,
    recovery: Box<Slot<Machine>>,
    boot: ColecoBoot,
    saves: SaveSet,
    instance: NonZeroU64,
    capture: Capture,
    surface: Surface,
    /// Whether the surface holds a field of the present timeline.
    shown: bool,
    /// The field that a debugger stop interrupted, and its picture so far.
    partial: Option<(FieldTarget, av::FieldPrefix)>,
    debugger: debug::Debugger,
    digests: Option<FrameDigests>,
    devices: Vec<PortDevice>,
    info: CoreInfo,
}

impl ColecoSession {
    /// Power the console on.
    ///
    /// # Errors
    /// Refuses a missing firmware image or one of the wrong size.
    pub fn boot(boot: ColecoBoot, instance: NonZeroU64) -> Result<Self, PowerOnError> {
        Self::boot_with_save(boot, instance, None)
    }

    /// Start with the cartridge's raw EEPROM image, or erased memory.
    ///
    /// # Errors
    /// As for [`Self::boot`], also refusing a save of the wrong size.
    pub fn boot_with_save(
        boot: ColecoBoot,
        instance: NonZeroU64,
        eeprom: Option<&[u8]>,
    ) -> Result<Self, PowerOnError> {
        let system = power_on(&boot, instance, eeprom)?;
        let mut saves = SaveSet::new();
        if let Some(bytes) = system.machine().board().eeprom_bytes() {
            saves.add(EEPROM_SAVE, bytes);
        }
        let mut surface = Surface::new(
            PICTURE[0],
            PICTURE[1],
            Ratio {
                numerator: 4,
                denominator: THREE,
            },
        );
        surface.set_native_aperture(DOT_TICKS, DOT_TICKS * DOTS);
        surface.start_grid(DOT_TICKS);
        let lines = usize::from(LINES);
        Ok(Self {
            recovery: Box::new(system.slot()),
            system,
            saves,
            boot,
            instance,
            // A field entered at a restored cut can split one line.
            capture: Capture::with_capacity(lines, lines + 1, lines * DOTS),
            surface,
            shown: false,
            partial: None,
            debugger: debug::Debugger::default(),
            digests: None,
            devices: input::device_list(),
            info: CoreInfo {
                name: "TopEmu ColecoVision".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["ColecoVision".into()],
                content_types: vec!["col".into(), "rom".into()],
            },
        })
    }

    /// The runtime writes confirmed images through this set (ADR-0070).
    #[must_use]
    pub const fn saves(&mut self) -> &mut SaveSet {
        &mut self.saves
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
    pub const fn system(&self) -> &System<Coleco> {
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
        let (info, ..) = self.capture.view.as_ref().filter(|_| self.shown)?;
        Some(self.surface.frame(info))
    }

    /// Board profile of this session.
    #[must_use]
    pub const fn profile(&self) -> BoardProfile {
        self.boot.config.profile
    }

    const fn video(&self) -> VideoStandard {
        self.boot.config.profile.video()
    }

    /// The field that is open, or the next one.
    fn field_target(&self) -> Option<FieldTarget> {
        self.partial
            .map(|(field, _)| field)
            .or_else(|| self.system.coleco_field_target())
    }

    /// Run to the next field boundary, or to an earlier stop of the debugger.
    /// A stop at the boundary itself is returned with a finished field. A
    /// field entered at a restored cut that is not a boundary comes out
    /// incomplete.
    fn run_field(&mut self) -> Result<Option<StopReason>, StopReason> {
        let from = self.cut();
        let open = self.partial.take();
        if open.is_none() {
            self.digests = None;
            self.capture.view = None;
            self.shown = false;
        }
        let field = open.map(|(field, _)| field);
        let Some(field) = field.or_else(|| self.system.coleco_field_target()) else {
            return Err(stopped(from, from));
        };
        let pcm = &mut self.capture.pcm;
        if open.is_none() {
            pcm.first = self.system.coleco_audio_position();
            pcm.frames.clear();
            pcm.complete = true;
        }
        let mut writer = av::FieldWriter::new(
            &mut self.capture.lines,
            &mut self.capture.spans,
            &mut self.capture.codes,
        );
        if let Some((_, prefix)) = open {
            writer.resume(prefix);
        }
        let result = debug::play(
            &mut self.system,
            &mut self.debugger,
            &field,
            &mut self.recovery,
            &mut writer,
            pcm,
        );
        let mut stop = result.err();
        if self.system.cut() != field.target {
            self.partial = Some((field, writer.prefix()));
            let mut stop = stop.unwrap_or_else(|| stopped(self.system.cut(), field.target));
            self.locate(&mut stop);
            return Err(stop);
        }
        let Some(captured) = self.system.coleco_finish_field(field, writer) else {
            return Err(stopped(self.system.cut(), field.target));
        };
        let position = self.system.coleco_audio_position();
        pcm.complete &= pcm.first + pcm.frames.len() as u64 == position;
        self.digests = captured
            .digest()
            .filter(|_| captured.info.complete)
            .zip(pcm.digest())
            .map(|(vid2, aud1)| FrameDigests { vid2, aud1 });
        self.capture.projected.clear();
        let info = crate::project(&captured, &mut self.capture.projected);
        self.capture.view = Some((info, captured.spans.len(), captured.codes.len()));
        self.debugger.expire_step(field.target, &mut stop);
        if let Some(stop) = &mut stop {
            stop.field_finalized = true;
            self.locate(stop);
        }
        Ok(stop)
    }

    /// Forget what belongs to the timeline that was left.
    fn after_restore(&mut self) {
        self.capture.view = None;
        self.shown = false;
        self.partial = None;
        self.debugger.timeline_changed();
        self.digests = None;
        self.surface.clear();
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
            .coleco_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut bytes = MAGIC.to_vec();
        bytes.resize(MAGIC.len() + bound, 0);
        let len = self
            .system
            .coleco_save_file(&mut bytes[MAGIC.len()..], &mut scratch)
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
        let epoch = file::image_epoch(bytes).map_err(file_error)?;
        let machine = self.system.machine();
        if epoch != self.system.behaviour_epoch()
            && (context != StateContext::File || machine.prior_file_fingerprint(epoch).is_none())
        {
            return Err(StateError::Incompatible);
        }
        let mut scratch = self.system.state_scratch();
        let (_, chunks) = self
            .system
            .coleco_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut directory = Directory::try_new(chunks).map_err(file_error)?;
        self.system
            .coleco_load_file(bytes, &mut scratch, &mut directory)
            .map_err(file_error)?;
        self.after_restore();
        if let Some(bytes) = self.system.machine().board().eeprom_bytes() {
            let lineage = match context {
                StateContext::SameInstance => Lineage::Retained,
                _ => Lineage::Foreign,
            };
            self.saves.restored(EEPROM_SAVE, bytes, lineage);
        }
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

fn power_on(
    boot: &ColecoBoot,
    instance: NonZeroU64,
    saved: Option<&[u8]>,
) -> Result<System<Coleco>, PowerOnError> {
    Coleco::power_on_with_save(
        boot.config,
        boot.firmware.clone(),
        boot.cartridge.clone(),
        saved,
        instance,
    )
}

impl CoreSession for ColecoSession {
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
        let (width, height) = (self.surface.width(), self.surface.height());
        let (numerator, denominator) = self.video().field_rate();
        AvInfo {
            width,
            height,
            max_width: width,
            max_height: height,
            aspect: self.surface.aspect(),
            fps: Ratio {
                numerator,
                denominator: NonZeroU64::new(denominator).expect("field length"),
            },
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
        match event.kind {
            HostEventKind::Reset(ResetKind::Soft) => self.press_reset(event.at),
            HostEventKind::Reset(kind) if event.at.is_none_or(|at| at == self.cut()) => {
                self.reset(kind)
            }
            kind => self.controller_event(event.at, &kind),
        }
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        let stop = match self.run_field() {
            Ok(stop) => stop,
            Err(stop) => return RunOutcome::Stopped(stop),
        };
        let shown = ctl.phase != ExecutionPhase::Speculative;
        if shown && let Some(bytes) = self.system.machine().board().eeprom_bytes() {
            self.saves.confirm(EEPROM_SAVE, bytes);
        }
        if ctl.video
            && shown
            && let Some(field) = self.capture.field()
        {
            self.surface.resolve(&field, TI_COMPONENT);
            self.shown = true;
        }
        if ctl.audio && shown && self.capture.pcm.complete {
            out.audio.push(PcmBatch {
                first: self.capture.pcm.first,
                rate: PCM_RATE,
                frames: &self.capture.pcm.frames,
            });
        }
        out.video = self
            .retained_picture()
            .map_or(VideoOut::None, VideoOut::Software);
        stop.map_or(RunOutcome::FrameDone, RunOutcome::Stopped)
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

    /// `Soft` is the console's reset button, `PowerOn` its power switch.
    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        if kind == ResetKind::Soft {
            return self.press_reset(None);
        }
        // The units stay plugged in, released.
        let mut boot = self.boot.clone();
        boot.config.controllers = input::released(&self.system);
        let saved = self.system.machine().board().eeprom_bytes();
        self.system = power_on(&boot, self.instance, saved).map_err(|_| EventError::Refused)?;
        self.boot = boot;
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

impl OptionSet for ColecoSession {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }

    fn schema(&self) -> &[OptionDef] {
        &[]
    }

    fn value(&self, _: &str) -> Option<&str> {
        None
    }
}

impl MemoryMap for ColecoSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }

    fn view(&self, _: usize) -> Option<&[u8]> {
        None
    }
}
