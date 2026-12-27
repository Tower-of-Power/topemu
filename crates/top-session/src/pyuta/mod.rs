// SPDX-License-Identifier: MPL-2.0
//! Tomy Pyūta Jr. host session. An Exact run delivers one NTSC field of
//! TMS9918A composite codes and the corresponding 48 kHz mono samples.
//! Contacts, pending transitions and mixer phase live in the machine.
//! No host setting or presentation buffer changes its file identity.

use alloc::{boxed::Box, sync::Arc, vec};
use core::num::{NonZeroU16, NonZeroU64};

use top_core::{
    Slot, System, av,
    pyuta::{
        ACTIVE_LINES, Cartridge, DOT_TICKS, FIELD_TICKS, FieldTarget, Firmware, LINE_TICKS,
        Machine, PICTURE_DOTS, Pyuta, PyutaExt, TICKS_PER_SECOND,
    },
};
use top_host_api::{
    AvInfo, CoreInfo, CoreSession, EventError, ExecutionPhase, FieldInfo, FrameOutputs, FrameRef,
    HostEvent, HostEventKind, IntegrityReport, LayerTap, Level, MediaControl, MemoryDescriptor,
    MemoryMap, OptionCategory, OptionDef, OptionSet, PcmBatch, PortDevice, PortSet, Probe, Ratio,
    ResetKind, RunControl, RunOutcome, SessionCaps, StateContext, StateError, StateSink,
    StateSource, StateToken, StopReason, Time, VideoOut,
};

use crate::{
    Capture, FrameDigests, HostedRewindPicture, Surface, TI_COMPOSITE,
    system::{SAMPLE_RATE, stopped},
};

mod debug;
mod input;
mod state;
#[cfg(test)]
mod tests;

pub use input::{DISC, DISC_ID, DISC_LABEL, PANEL};

const PCM_RATE: Ratio = Ratio {
    numerator: SAMPLE_RATE as u64,
    denominator: NonZeroU64::MIN,
};
const HZ: NonZeroU64 = NonZeroU64::new(TICKS_PER_SECOND).unwrap();
const PERIOD: NonZeroU64 = NonZeroU64::new(FIELD_TICKS).unwrap();
const ASPECT: Ratio = Ratio {
    numerator: 4,
    denominator: NonZeroU64::new(3).unwrap(),
};
const HEIGHT: NonZeroU16 = NonZeroU16::new(ACTIVE_LINES).unwrap();

const CAPS: SessionCaps = SessionCaps {
    probe: true,
    layers: false,
    timestamped_input: false,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

/// Resolved sockets, shared across power cycles.
#[derive(Clone)]
pub struct PyutaBoot {
    pub firmware: Firmware,
    pub cartridge: Option<Cartridge>,
}

impl PyutaBoot {
    fn start(&self, instance: NonZeroU64) -> Result<System<Pyuta>, top_state::StateError> {
        Pyuta::power_on(self.firmware.clone(), self.cartridge.clone(), instance)
    }
}

pub struct PyutaSession {
    system: System<Pyuta>,
    recovery: Box<Slot<Machine>>,
    boot: PyutaBoot,
    instance: NonZeroU64,
    devices: [PortDevice; 1],
    info: CoreInfo,
    capture: Capture,
    partial: Option<(FieldTarget, av::FieldPrefix)>,
    surface: Surface,
    shown: bool,
    restored: Option<(Arc<HostedRewindPicture>, FieldInfo)>,
    digests: Option<FrameDigests>,
    history: Option<state::Timeline>,
    debug: debug::Debugger,
}

impl PyutaSession {
    /// Start at the reset vector, including when the slot is empty.
    ///
    /// # Errors
    /// Reports an invalid machine layout.
    pub fn boot(boot: PyutaBoot, instance: NonZeroU64) -> Result<Self, top_state::StateError> {
        let system = boot.start(instance)?;
        let line = u16::try_from(LINE_TICKS)
            .ok()
            .and_then(NonZeroU16::new)
            .ok_or(top_state::StateError::Layout)?;
        let dot = usize::try_from(DOT_TICKS).map_err(|_| top_state::StateError::Layout)?;
        let mut surface = Surface::new(line, HEIGHT, ASPECT);
        let width = usize::from(PICTURE_DOTS);
        let lines = usize::from(ACTIVE_LINES);
        surface.set_native_aperture(dot, dot * width);
        surface.start_grid(dot);
        Ok(Self {
            recovery: Box::new(system.slot()),
            system,
            boot,
            instance,
            devices: [PortDevice {
                id: DISC_ID,
                label: DISC_LABEL.into(),
            }],
            info: CoreInfo {
                name: "TopEmu Pyūta Jr.".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Pyūta Jr.".into()],
                content_types: vec!["pyuta".into(), "bin".into(), "rom".into()],
            },
            capture: Capture::with_capacity(lines, lines + 1, lines * width),
            surface,
            shown: false,
            partial: None,
            restored: None,
            digests: None,
            history: None,
            debug: debug::Debugger::default(),
        })
    }

    #[must_use]
    pub const fn system(&self) -> &System<Pyuta> {
        &self.system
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
    pub const fn digests(&self) -> Option<FrameDigests> {
        self.digests
    }

    #[must_use]
    pub fn retained_picture(&self) -> Option<FrameRef<'_>> {
        if let Some((picture, info)) = &self.restored {
            return Some(FrameRef {
                field: Some(info),
                ..picture.as_frame()
            });
        }
        let (info, ..) = self.capture.view.as_ref().filter(|_| self.shown)?;
        Some(self.surface.frame(info))
    }

    fn clear_output(&mut self) {
        self.digests = None;
        self.shown = false;
        self.restored = None;
        self.capture.view = None;
    }

    fn after_restore(&mut self) {
        self.clear_output();
        self.partial = None;
        self.surface.clear();
        self.debug.timeline_changed();
    }

    fn run_field(&mut self) -> Result<Option<StopReason>, StopReason> {
        let field = self
            .partial
            .map(|p| p.0)
            .or_else(|| self.system.pyuta_field_target())
            .ok_or_else(|| stopped(self.cut(), self.cut()))?;
        self.clear_output();
        let pcm = &mut self.capture.pcm;
        let mut writer = av::FieldWriter::new(
            &mut self.capture.lines,
            &mut self.capture.spans,
            &mut self.capture.codes,
        );
        if let Some((_, prefix)) = self.partial.take() {
            writer.resume(prefix);
        } else {
            pcm.frames.clear();
            pcm.first = self.system.machine().audio_position();
            pcm.complete = true;
        }
        let mut stop = self.debug.run(
            &mut self.system,
            field.target,
            &mut self.recovery,
            &mut writer,
            pcm,
        );
        if self.system.cut() != field.target {
            self.partial = Some((field, writer.prefix()));
            return Err(stop.unwrap_or_else(|| stopped(self.system.cut(), field.target)));
        }
        let captured = self
            .system
            .pyuta_finish_field(field, writer)
            .ok_or_else(|| stopped(self.system.cut(), field.target))?;
        pcm.complete &=
            pcm.first + pcm.frames.len() as u64 == self.system.machine().audio_position();
        self.digests = captured
            .digest()
            .filter(|_| captured.info.complete)
            .zip(pcm.digest())
            .map(|(vid2, aud1)| FrameDigests { vid2, aud1 });
        self.capture.projected.clear();
        let info = crate::project(&captured, &mut self.capture.projected);
        self.capture.view = Some((info, captured.spans.len(), captured.codes.len()));
        if let Some(stop) = &mut stop {
            stop.field_finalized = true;
        }
        Ok(stop)
    }
}

impl CoreSession for PyutaSession {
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
        let width = self.surface.width();
        let height = self.surface.height();
        AvInfo {
            width,
            height,
            max_width: width,
            max_height: height,
            aspect: ASPECT,
            fps: Ratio {
                numerator: TICKS_PER_SECOND,
                denominator: PERIOD,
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
        if let HostEventKind::Reset(kind) = event.kind {
            top_host_api::controls::admit_path(
                self.cut(),
                event.at,
                top_host_api::DevicePath::CONSOLE,
            )?;
            return self.reset(kind);
        }
        self.input(&event)
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        let stop = match self.run_field() {
            Ok(stop) => stop,
            Err(reason) => return RunOutcome::Stopped(reason),
        };
        if ctl.phase != ExecutionPhase::Speculative {
            if ctl.video
                && let Some(field) = self.capture.field()
            {
                self.surface.resolve(&field, TI_COMPOSITE);
                self.shown = true;
                out.video = self
                    .retained_picture()
                    .map_or(VideoOut::None, VideoOut::Software);
            }
            if ctl.audio && self.capture.pcm.complete {
                out.audio.push(PcmBatch {
                    first: self.capture.pcm.first,
                    rate: PCM_RATE,
                    frames: &self.capture.pcm.frames,
                });
            }
        }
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

    /// The Jr. panel has no separate reset key. Both host reset requests
    /// restart from the same sockets, with all contacts open.
    fn reset(&mut self, _: ResetKind) -> Result<(), EventError> {
        self.system = self
            .boot
            .start(self.instance)
            .map_err(|_| EventError::Refused)?;
        *self.recovery = self.system.slot();
        if let Some(history) = &mut self.history {
            history.restart(&self.system);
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

impl OptionSet for PyutaSession {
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

impl MemoryMap for PyutaSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }

    fn view(&self, _: usize) -> Option<&[u8]> {
        None
    }
}
