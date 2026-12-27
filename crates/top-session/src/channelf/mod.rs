// SPDX-License-Identifier: MPL-2.0
//! Fairchild Channel F host session: one field per frame, declared controls
//! and state files at a cut (ADR-0049 §7).
//!
//! 1. **Window.** Columns 4 to 105 and rows 4 to 61 of the cells are shown,
//!    the part a television shows by the hardware wiki, which says "about"
//!    (`docs/research/channelf/hardware.md`). Outside it a program keeps the
//!    two palette columns. A choice: the edges on a real screen vary.
//! 2. **Shape.** A dot is 78.75 ticks of the 161,079,525 Hz clock, three times
//!    as wide as a square dot of a progressive NTSC line (135/22 MHz). Each
//!    NTSC row is four lines, so a cell is 3 wide and 4 high. For PAL
//!    keep the same display aspect over five lines per row (presentation
//!    choice pending measurements, U-4080).
//! 3. **Grid.** The machine's spans count cells, so the surface has a grid of
//!    one unit for each cell (`top-machine-channelf` note 6).

use alloc::{boxed::Box, vec, vec::Vec};
use core::{
    num::{NonZeroU16, NonZeroU64},
    ops::Range,
};

use top_core::{
    Slot, System, av,
    channelf::{
        ChannelF, ChannelFExt, FieldTarget, Firmware, Image, LINE_CODES, Machine, Model,
        PowerOnError,
    },
};
use top_host_api::{
    AvInfo, CoreInfo, CoreSession, EventError, ExecutionPhase, FrameOutputs, FrameRef, HostEvent,
    HostEventKind, IntegrityReport, LayerTap, Level, MediaControl, MemoryDescriptor, MemoryMap,
    OptionCategory, OptionDef, OptionSet, PcmBatch, PortDevice, PortSet, Probe, Ratio, ResetKind,
    RunControl, RunOutcome, SessionCaps, StateContext, StateError, StateSink, StateSource,
    StateToken, Time, VideoOut,
};
use top_state::file::{self, Directory};

use crate::{
    Capture, FrameDigests, Surface,
    state::{file_error, positional_error},
    system::{SAMPLE_RATE, stopped},
    video::CHANNELF_COLOURS,
};

mod cheats;
mod debug;
mod input;
#[cfg(test)]
mod tests;

pub use input::{CHANNELF_HAND, CONSOLE, HAND};

const MAGIC: &[u8; 8] = b"TOPCHNF\x01";
/// Room for a line in the surface, which allots a pixel for every 6 units.
#[allow(clippy::cast_possible_truncation)] // 768.
const LINE_ROOM: NonZeroU16 = NonZeroU16::new(6 * LINE_CODES as u16).unwrap();
const WINDOW_CELLS: Range<usize> = 4..106;
const WINDOW_ROWS: Range<u16> = 4..62;
/// 102 cells of 3 by 58 rows of 4.
const ASPECT: Ratio = Ratio {
    numerator: 153,
    denominator: NonZeroU64::new(116).unwrap(),
};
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

/// Everything a console starts from. The console does nothing without its
/// firmware, and an empty slot is a normal start: the firmware has two games.
pub struct ChannelFBoot {
    pub model: Model,
    pub firmware: Firmware,
    pub cartridge: Option<Image>,
}

/// A running console.
pub struct ChannelFSession {
    system: System<ChannelF>,
    recovery: Box<Slot<Machine>>,
    instance: NonZeroU64,
    debugger: debug::Debugger,
    /// A stop keeps the writer's prefix and the PCM frames of this field.
    partial: Option<(FieldTarget, av::FieldPrefix)>,
    capture: Capture,
    surface: Surface,
    /// Whether the surface holds a field of the present timeline.
    shown: bool,
    digests: Option<FrameDigests>,
    devices: Vec<PortDevice>,
    cheats: top_cheats::Patches,
    memory: Vec<MemoryDescriptor>,
    info: CoreInfo,
}

impl ChannelFSession {
    /// Power the console on.
    ///
    /// # Errors
    /// Refuses a firmware mismatch or an invalid machine state.
    pub fn boot(boot: ChannelFBoot, instance: NonZeroU64) -> Result<Self, PowerOnError> {
        let ChannelFBoot {
            model,
            firmware,
            cartridge,
        } = boot;
        let system = ChannelF::power_on(model, firmware, cartridge, instance)?;
        let timing = model.timing();
        let height = u16::try_from(timing.lines_per_frame())
            .ok()
            .and_then(NonZeroU16::new)
            .unwrap_or(NonZeroU16::MIN);
        let repeat = u16::try_from(timing.lines_per_row).unwrap_or(1);
        let mut surface = Surface::new(LINE_ROOM, height, ASPECT);
        surface.set_native_aperture(1, LINE_CODES);
        surface.start_grid(1);
        surface.set_rectangle(
            WINDOW_CELLS,
            WINDOW_ROWS.start * repeat..WINDOW_ROWS.end * repeat,
        );
        let lines = usize::from(height.get());
        Ok(Self {
            recovery: Box::new(system.slot()),
            memory: cheats::descriptors(system.machine()),
            cheats: top_cheats::Patches::new(),
            system,
            instance,
            debugger: debug::Debugger::default(),
            partial: None,
            capture: Capture::with_capacity(lines, lines, lines * LINE_CODES),
            surface,
            shown: false,
            digests: None,
            devices: input::devices(),
            info: CoreInfo {
                name: "TopEmu Channel F".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Channel F".into()],
                content_types: vec!["chf".into(), "bin".into(), "rom".into()],
            },
        })
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    #[must_use]
    pub fn ticks_per_second(&self) -> NonZeroU64 {
        NonZeroU64::new(self.system.machine().timing().tick_rate).unwrap_or(NonZeroU64::MIN)
    }

    #[must_use]
    pub const fn system(&self) -> &System<ChannelF> {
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

    /// Run to the next field boundary. A field entered at a restored cut
    /// that is not a boundary comes out incomplete.
    fn run_field(&mut self) -> Result<Option<top_host_api::StopReason>, top_host_api::StopReason> {
        let from = self.cut();
        self.digests = None;
        self.capture.view = None;
        self.shown = false;
        let open = self.partial.take();
        let Some(field) = open
            .map(|(field, _)| field)
            .or_else(|| self.system.channelf_field_target())
        else {
            return Err(stopped(from, from));
        };
        let period = u64::from(self.system.machine().timing().ticks_per_frame());
        if open.is_none() && from.edge % period == 0 {
            self.apply_cheats()
                .map_err(|_| stopped(from, field.target))?;
        }
        let pcm = &mut self.capture.pcm;
        let mut writer = av::FieldWriter::new(
            &mut self.capture.lines,
            &mut self.capture.spans,
            &mut self.capture.codes,
        );
        if let Some((_, prefix)) = open {
            writer.resume(prefix);
        } else {
            pcm.first = self.system.channelf_audio_position();
            pcm.frames.clear();
            pcm.complete = true;
        }
        let stop = self.debugger.play(
            &mut self.system,
            field.target,
            &mut self.recovery,
            &mut av::AvSink {
                video: &mut writer,
                audio: pcm,
            },
        )?;
        if self.system.cut() != field.target {
            self.partial = Some((field, writer.prefix()));
            return Err(stop.unwrap_or_else(|| stopped(self.system.cut(), field.target)));
        }
        let Some(captured) = self.system.channelf_finish_field(field, writer) else {
            return Err(stopped(self.system.cut(), field.target));
        };
        let position = self.system.channelf_audio_position();
        pcm.complete &= pcm.first + pcm.frames.len() as u64 == position;
        self.digests = captured
            .digest()
            .filter(|_| captured.info.complete)
            .zip(pcm.digest())
            .map(|(vid2, aud1)| FrameDigests { vid2, aud1 });
        self.capture.projected.clear();
        let info = crate::project_in_domain(&captured, &mut self.capture.projected, from.domain);
        self.capture.view = Some((info, captured.spans.len(), captured.codes.len()));
        Ok(stop)
    }

    /// Forget what belongs to the timeline that was left.
    fn after_restore(&mut self) {
        self.partial = None;
        self.debugger.timeline_changed();
        self.capture.view = None;
        self.shown = false;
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
            .channelf_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut bytes = MAGIC.to_vec();
        bytes.resize(MAGIC.len() + bound, 0);
        let len = self
            .system
            .channelf_save_file(&mut bytes[MAGIC.len()..], &mut scratch)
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
            .channelf_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut directory = Directory::try_new(chunks).map_err(file_error)?;
        self.system
            .channelf_load_file(bytes, &mut scratch, &mut directory)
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

impl CoreSession for ChannelFSession {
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
        AvInfo {
            width,
            height,
            max_width: width,
            max_height: height,
            aspect: self.surface.aspect(),
            fps: Ratio {
                numerator: self.ticks_per_second().get(),
                denominator: NonZeroU64::new(u64::from(
                    self.system.machine().timing().ticks_per_frame(),
                ))
                .unwrap_or(NonZeroU64::MIN),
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

    /// Input acts at the cut; the machine takes no later timestamp.
    fn push_event(&mut self, event: HostEvent) -> Result<(), EventError> {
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
            _ => Err(EventError::Unsupported),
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
            self.surface.resolve_grid(&field, CHANNELF_COLOURS, 1);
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

    /// The reset button, and the power switch with the cartridge left in.
    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        match kind {
            ResetKind::Soft => self
                .system
                .channelf_reset()
                .map_err(|_| EventError::Refused),
            ResetKind::PowerOn => {
                self.system = ChannelF::power_cycle(&self.system, self.instance)
                    .map_err(|_| EventError::Refused)?;
                *self.recovery = self.system.slot();
                self.after_restore();
                Ok(())
            }
        }
    }

    fn integrity(&self) -> IntegrityReport {
        let mut report = IntegrityReport::default();
        if !self.cheats.is_empty() {
            report
                .enhancements
                .push(top_host_api::EnhancementClass::MachineAltering);
        }
        report
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        Some(self)
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl OptionSet for ChannelFSession {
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

impl MemoryMap for ChannelFSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &self.memory
    }

    fn view(&self, region: usize) -> Option<&[u8]> {
        let machine = self.system.machine();
        match region {
            0 => Some(&machine.board().cpu().registers().scratchpad),
            1 => Some(machine.slot().ram()?.bytes()),
            _ => None,
        }
    }
}
