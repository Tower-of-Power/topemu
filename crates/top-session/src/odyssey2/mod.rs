// SPDX-License-Identifier: MPL-2.0
//! Odyssey², Videopac, C52, Brazilian Odyssey and Videopac+ host session: one
//! field per frame, two joysticks, the keyboard, and state files at a field
//! boundary (ADR-0048).
//!
//! - **Picture.** The 243 lines the chip draws, 365 half dots wide, one cell
//!   per half dot. The 366th half dot of a line is left out because the last
//!   line does not have it. The colours are those of
//!   [`crate::video::ODYSSEY2_RGBI`]. A cell has the shape that the sampling
//!   rates of ITU-R BT.601 give it: 6/7 on NTSC, about 1.04 on PAL.
//! - **Input.** An event acts at the cut it arrives at, because the runtime
//!   sends every event at the cut and a queue of our own would hold nothing.
//!   When the runtime times input inside a field, the families adopt one
//!   shared queue, as an appended state chunk with an epoch step.
//! - **Cheats.** A RAM code writes at the start of every field, before the
//!   program runs, and the program can write over it in the same field. A ROM
//!   code changes what the cartridge answers. A state file holds neither: it
//!   holds the bytes that RAM codes left, and loads whatever codes are active.
//! - **ROMs.** [`Odyssey2Boot::original`] and [`VideopacPlusBoot::original`]
//!   check board ROMs by content. The session itself runs whatever its boot
//!   holds, so that tests can use programs of our own.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::{NonZeroU16, NonZeroU64};

use top_core::{
    Slot, System, av,
    odyssey2::{
        FieldTarget, HBLANK_START, LAST_PICTURE_LINE, Machine, Odyssey2, Odyssey2Ext, VideoStandard,
    },
};
use top_host_api::{
    AvInfo, CoreInfo, CoreSession, EventError, ExecutionPhase, FrameOutputs, FrameRef, HostEvent,
    HostEventKind, IntegrityReport, LayerTap, Level, MediaControl, MemoryDescriptor, MemoryMap,
    OptionDef, OptionSet, PcmBatch, PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl,
    RunOutcome, SessionCaps, StateContext, StateError, StateSink, StateSource, StateToken,
    StopReason, Time, VideoOut,
};
use top_state::file::{self, Directory};

use crate::{
    Capture, FrameDigests, Surface,
    state::{file_error, positional_error},
    system::{SAMPLE_RATE, stopped},
    video::ODYSSEY2_RGBI,
};

mod boot;
mod cheats;
mod debug;
mod input;
mod keys;
mod processor_view;
#[cfg(test)]
mod tests;
mod video_log;
mod video_view;

use boot::Boot;
pub use boot::{Odyssey2Boot, Odyssey2Rom, Odyssey2RomError, VideopacPlusBoot};
pub use input::{
    MODELS, ODYSSEY2_JOYSTICK, ODYSSEY2_MODEL_KEY, ODYSSEY2_SWAP_JOYSTICKS_KEY, model_option,
    option_schema,
};
pub use keys::{KEYBOARD, PLUS_KEYBOARD};

const MAGIC: &[u8; 8] = b"TOPODY2\x01";
/// Size of the picture, in half dots and lines.
const COLUMNS: u16 = HBLANK_START - 1;
const LINES: u16 = LAST_PICTURE_LINE + 1;
/// Lines of the longest field, whose boundary line is there twice, and codes
/// of the longest line.
const FIELD_LINES: usize = 314;
const LINE_CODES: usize = 456;
/// Allocate one cell per half dot in the surface's six-tick allocation units.
/// The native aperture uses the board's actual period, up to 29,555 ticks.
const SURFACE: [NonZeroU16; 2] = [
    NonZeroU16::new(COLUMNS * 6).unwrap(),
    NonZeroU16::new(LINES).unwrap(),
];
const PCM_RATE: Ratio = Ratio {
    numerator: SAMPLE_RATE as u64,
    denominator: NonZeroU64::MIN,
};

const CAPS: SessionCaps = SessionCaps {
    probe: true,
    layers: false,
    timestamped_input: false,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

/// A running console.
pub struct Odyssey2Session {
    system: System<Odyssey2>,
    recovery: Box<Slot<Machine>>,
    boot: Boot,
    instance: NonZeroU64,
    capture: Capture,
    surface: Surface,
    /// Whether the surface holds a field of the present timeline.
    shown: bool,
    /// The field that a debugger stop interrupted, and its picture so far.
    partial: Option<(FieldTarget, av::FieldPrefix)>,
    debugger: debug::Debugger,
    digests: Option<FrameDigests>,
    cheats: top_cheats::Patches,
    held: input::Held,
    swapped: bool,
    devices: Vec<PortDevice>,
    options: Vec<OptionDef>,
    info: CoreInfo,
}

impl Odyssey2Session {
    /// Power the console on.
    ///
    /// # Errors
    /// Returns the kernel's error for a state layout it cannot represent.
    pub fn boot(boot: Odyssey2Boot, instance: NonZeroU64) -> Result<Self, top_state::StateError> {
        Self::start(Boot::Base(boot), instance)
    }

    /// Power on a Videopac+ G7400 or Jopac with both character generators.
    ///
    /// # Errors
    /// Returns the kernel's error for a state layout it cannot represent.
    pub fn boot_plus(
        boot: VideopacPlusBoot,
        instance: NonZeroU64,
    ) -> Result<Self, top_state::StateError> {
        Self::start(Boot::Plus(boot), instance)
    }

    fn start(boot: Boot, instance: NonZeroU64) -> Result<Self, top_state::StateError> {
        let system = boot.power_on(instance)?;
        let period = half_dot(&system);
        let mut surface = Surface::new(SURFACE[0], SURFACE[1], aspect(&system));
        surface.set_native_aperture(period, period * usize::from(COLUMNS));
        surface.start_grid(period);
        let options = input::session_options(system.machine().model());
        Ok(Self {
            recovery: Box::new(system.slot()),
            system,
            boot,
            instance,
            capture: Capture::with_capacity(FIELD_LINES, FIELD_LINES, FIELD_LINES * LINE_CODES),
            surface,
            shown: false,
            partial: None,
            debugger: debug::Debugger::default(),
            digests: None,
            cheats: top_cheats::Patches::new(),
            held: input::Held::default(),
            swapped: false,
            devices: input::devices(),
            options,
            info: CoreInfo {
                name: "TopEmu Odyssey²".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Odyssey²".into(), "Videopac".into()],
                content_types: vec!["bin".into()],
            },
        })
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    /// Ticks per second, rounded: the NTSC rate is 945,000,000/44.
    #[must_use]
    pub fn ticks_per_second(&self) -> NonZeroU64 {
        let (ticks, seconds) = self.system.machine().timebase().rate();
        NonZeroU64::new((ticks + seconds / 2) / seconds).unwrap_or(NonZeroU64::MIN)
    }

    #[must_use]
    pub const fn system(&self) -> &System<Odyssey2> {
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

    /// The field that is open, or the next one.
    fn field_target(&self) -> Option<FieldTarget> {
        self.partial
            .map(|(field, _)| field)
            .or_else(|| self.system.odyssey2_field_target())
    }

    /// Run to the next field boundary, or to an earlier stop of the debugger.
    /// A stop at the boundary itself is returned with a finished field. A
    /// field entered at a restored cut that is not a boundary comes out
    /// incomplete.
    fn run_field(&mut self) -> Result<Option<StopReason>, StopReason> {
        let from = self.cut();
        let open = self.partial.take();
        if open.is_none() {
            // Known: a stop at the very end of the 64-bit time grid still
            // drops the retained picture here, before the field is refused.
            self.digests = None;
            self.capture.view = None;
            self.shown = false;
        }
        let field = open.map(|(field, _)| field);
        let Some(field) = field.or_else(|| self.system.odyssey2_field_target()) else {
            return Err(stopped(from, from));
        };
        let pcm = &mut self.capture.pcm;
        if open.is_none() {
            if cheats::apply_ram(&mut self.system, &self.cheats).is_err() {
                return Err(stopped(from, field.target));
            }
            pcm.first = self.system.odyssey2_audio_position();
            pcm.frames.clear();
            pcm.complete = true;
            self.debugger.open_field(&self.system);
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
        let Some(captured) = self.system.odyssey2_finish_field(field, writer) else {
            return Err(stopped(self.system.cut(), field.target));
        };
        let position = self.system.odyssey2_audio_position();
        pcm.complete &= pcm.first + pcm.frames.len() as u64 == position;
        self.digests = captured
            .digest()
            .filter(|_| captured.info.complete)
            .zip(pcm.digest())
            .map(|(vid2, aud1)| FrameDigests { vid2, aud1 });
        self.capture.projected.clear();
        let info = crate::project_in_domain(&captured, &mut self.capture.projected, from.domain);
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
        self.held.reset = false;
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
            .odyssey2_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut bytes = MAGIC.to_vec();
        bytes.resize(MAGIC.len() + bound, 0);
        let len = self
            .system
            .odyssey2_save_file(&mut bytes[MAGIC.len()..], &mut scratch)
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
            .odyssey2_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut directory = Directory::try_new(chunks).map_err(file_error)?;
        self.system
            .odyssey2_load_file(bytes, &mut scratch, &mut directory)
            .map_err(file_error)?;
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
}

const fn check_context(context: StateContext) -> Result<(), StateError> {
    match context {
        StateContext::File | StateContext::SameBinary | StateContext::SameInstance => Ok(()),
        StateContext::Netplay | StateContext::SameInstanceManaged => Err(StateError::Unsupported),
    }
}

fn half_dot(system: &System<Odyssey2>) -> usize {
    usize::try_from(system.machine().timebase().half_dot()).expect("at most 29,555 ticks")
}

/// Shape of the picture. A cell is square at 135/22 MHz on a 60 Hz raster
/// without interlace, and at 59/8 MHz on a 50 Hz one: half the rates that
/// BT.601 leads to for the interlaced rasters.
fn aspect(system: &System<Odyssey2>) -> Ratio {
    let grid = system.machine().timebase();
    let (ticks, seconds) = grid.rate();
    let (square, parts) = match system.machine().model().video_standard() {
        VideoStandard::Ntsc | VideoStandard::PalM => (135_000_000, 22),
        VideoStandard::Pal => (59_000_000, 8),
    };
    // The width in square cells is the time of the line's picture times the
    // square rate.
    Ratio {
        numerator: u64::from(COLUMNS) * grid.half_dot() * seconds * square,
        denominator: NonZeroU64::new(u64::from(LINES) * ticks * parts).expect("picture size"),
    }
}

impl CoreSession for Odyssey2Session {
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
        let grid = self.system.machine().timebase();
        let (ticks, seconds) = grid.rate();
        AvInfo {
            width,
            height,
            max_width: width,
            max_height: height,
            aspect: self.surface.aspect(),
            fps: Ratio {
                numerator: ticks,
                denominator: NonZeroU64::new(seconds * grid.field()).expect("field length"),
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
        // `Keys` runs its own `admit_keys` checks (ADR-0067 N2: future timestamps
        // and undeclared codes are `Refused`, paths without keys are `Unsupported`).
        if let HostEventKind::Keys { path, down } = event.kind {
            return self.keys_event(event.at, path, down);
        }
        let cut = self.cut();
        match event.at {
            Some(at) if at.domain == cut.domain && at.edge < cut.edge => {
                return Err(EventError::Past);
            }
            Some(at) if at != cut => return Err(EventError::Unsupported),
            _ => {}
        }
        match event.kind {
            HostEventKind::Reset(kind) => self.reset(kind),
            kind => self.control_event(&kind),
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
        if ctl.video
            && shown
            && let Some(field) = self.capture.field()
        {
            let period = half_dot(&self.system);
            self.surface.resolve_grid(&field, ODYSSEY2_RGBI, period);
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

    /// The RESET key, or the power switch with every key released.
    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        if kind == ResetKind::Soft {
            return self.press_reset();
        }
        self.system = self
            .boot
            .power_on(self.instance)
            .map_err(|_| EventError::Refused)?;
        cheats::install(&mut self.system, &self.cheats);
        *self.recovery = self.system.slot();
        self.held = input::Held::default();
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

impl MemoryMap for Odyssey2Session {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }

    fn view(&self, _: usize) -> Option<&[u8]> {
        None
    }
}
