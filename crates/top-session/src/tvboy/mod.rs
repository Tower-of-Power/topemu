// SPDX-License-Identifier: MPL-2.0
//! Gakken TV Boy host boundary (ADR-0081). One Exact field per frame,
//! with audio integrated across field edges. The native digest covers
//! all 456 × 262 dot slots before any presentation choices.
//!
//! The runtime supplies whole-device levels at the published cut
//! (ADR-0065). They take effect before the next MCU sample. The board
//! owns those levels, so there is no second input queue to save.

use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::{
    Play, Slot, System, av,
    tvboy::{
        Cartridge, FIELD_TICKS, Firmware, Machine, TICKS_PER_SECOND, TvBoy, TvBoyExt, Variant,
        video,
    },
};
use top_host_api::{
    AvInfo, CoreInfo, CoreSession, EnhancementClass, EventError, ExecutionPhase, FieldInfo,
    FrameOutputs, FrameRef, HostEvent, HostEventKind, IntegrityReport, LayerTap, Level,
    MediaControl, MemoryDescriptor, MemoryMap, OptionCategory, OptionDef, OptionSet, OptionValue,
    PcmBatch, PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome, SessionCaps,
    StateContext, StateError, StateSink, StateSource, StateToken, StopReason, Time, VideoOut,
};

use crate::{
    Capture, FrameDigests, HostedRewindPicture,
    system::{SAMPLE_RATE, stopped},
};

mod debug;
mod input;
mod picture;
mod state;
#[cfg(test)]
mod tests;

pub use input::{PANEL, STICK, STICK_ID, STICK_LABEL};

const PCM_RATE: Ratio = Ratio {
    numerator: SAMPLE_RATE as u64,
    denominator: NonZeroU64::MIN,
};
const HZ: NonZeroU64 = NonZeroU64::new(TICKS_PER_SECOND).unwrap();
const PERIOD: NonZeroU64 = NonZeroU64::new(FIELD_TICKS).unwrap();

const CAPS: SessionCaps = SessionCaps {
    probe: true,
    layers: false,
    timestamped_input: false,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

pub const MCU_KEY: &str = "tvboy.mcu";

#[must_use]
pub fn options() -> Vec<OptionDef> {
    vec![OptionDef {
        key: MCU_KEY.into(),
        label: "Cartridge processor".into(),
        description: "Choose the fitted processor for an unlisted 4 KiB cartridge.".into(),
        category: None,
        values: [
            ("auto", "Automatic"),
            ("u4", "MC6801U4"),
            ("v0p", "HD6801V0P"),
        ]
        .map(|(key, label)| OptionValue {
            key: key.into(),
            label: label.into(),
        })
        .into(),
        default: "auto".into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    }]
}

pub struct TvBoySession {
    system: System<TvBoy>,
    recovery: Box<Slot<Machine>>,
    instance: NonZeroU64,
    info: CoreInfo,
    devices: [PortDevice; 1],
    options: Vec<OptionDef>,
    capture: Capture,
    picture: Arc<HostedRewindPicture>,
    shown: Option<FieldInfo>,
    digests: Option<FrameDigests>,
    history: Option<state::Timeline>,
}

impl TvBoySession {
    /// Start with the cartridge and character generator resolved by the host.
    ///
    /// # Errors
    /// Reports an unrepresentable state layout.
    pub fn boot(
        cartridge: Cartridge,
        firmware: &Firmware,
        instance: NonZeroU64,
    ) -> Result<Self, top_state::StateError> {
        let system = TvBoy::power_on(cartridge, firmware, instance)?;
        Ok(Self {
            recovery: Box::new(system.slot()),
            system,
            instance,
            info: CoreInfo {
                name: "TopEmu TV Boy".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Gakken Compact Vision TV Boy".into()],
                content_types: vec!["ctvboy".into(), "bin".into(), "rom".into()],
            },
            devices: [PortDevice {
                id: STICK_ID,
                label: STICK_LABEL.into(),
            }],
            options: options(),
            capture: Capture::with_capacity(
                video::LINES_PER_FIELD,
                video::LINES_PER_FIELD,
                video::DOTS_PER_FIELD as usize,
            ),
            picture: picture::blank(),
            shown: None,
            digests: None,
            history: None,
        })
    }

    #[must_use]
    pub const fn system(&self) -> &System<TvBoy> {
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
        Some(FrameRef {
            field: Some(self.shown.as_ref()?),
            ..self.picture.as_frame()
        })
    }

    fn clear_output(&mut self) {
        self.capture.view = None;
        self.capture.projected.clear();
        self.shown = None;
        self.digests = None;
    }

    fn run_field(&mut self, draw: bool) -> Result<(), StopReason> {
        let from = self.cut();
        let field = self
            .system
            .tvboy_field_target()
            .ok_or_else(|| stopped(from, from))?;
        self.clear_output();
        let pcm = &mut self.capture.pcm;
        pcm.first = self.system.tvboy_audio_position();
        pcm.frames.clear();
        pcm.complete = true;
        let mut writer = av::FieldWriter::new(
            &mut self.capture.lines,
            &mut self.capture.spans,
            &mut self.capture.codes,
        );
        let outcome = self.system.run_tvboy_with_output(
            &mut Play,
            field.target,
            &mut self.recovery,
            &mut av::AvSink {
                video: &mut writer,
                audio: pcm,
            },
        );
        if outcome != top_core::RunOutcome::Reached(field.target) {
            return Err(stopped(self.cut(), field.target));
        }
        let captured = self
            .system
            .tvboy_finish_field(field, writer)
            .ok_or_else(|| stopped(from, field.target))?;
        pcm.complete &= pcm.first + pcm.frames.len() as u64 == self.system.tvboy_audio_position();
        self.digests = captured
            .digest()
            .filter(|_| captured.info.complete)
            .zip(pcm.digest())
            .map(|(vid2, aud1)| FrameDigests { vid2, aud1 });
        if draw {
            picture::draw(&mut self.picture, &captured);
            let info =
                crate::project_in_domain(&captured, &mut self.capture.projected, from.domain);
            self.capture.view = Some((info, captured.spans.len(), captured.codes.len()));
            self.shown = Some(info);
        }
        Ok(())
    }
}

impl CoreSession for TvBoySession {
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
            width: self.picture.width,
            height: self.picture.height,
            max_width: self.picture.width,
            max_height: self.picture.height,
            aspect: self.picture.aspect,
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
        match event.kind {
            HostEventKind::Device { path, input } => self.input(event.at, path, &input),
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
        let publish = ctl.phase != ExecutionPhase::Speculative;
        if let Err(stop) = self.run_field(publish && ctl.video) {
            return RunOutcome::Stopped(stop);
        }
        if publish && ctl.audio && self.capture.pcm.complete {
            out.audio.push(PcmBatch {
                first: self.capture.pcm.first,
                rate: PCM_RATE,
                frames: &self.capture.pcm.frames,
            });
        }
        if let Some(frame) = self.retained_picture() {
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
        if kind == ResetKind::Soft {
            return self.system.tvboy_reset().map_err(|_| EventError::Refused);
        }
        self.system =
            TvBoy::power_cycle(&self.system, self.instance).map_err(|_| EventError::Refused)?;
        *self.recovery = self.system.slot();
        if let Some(history) = &mut self.history {
            history.restart(&self.system);
        }
        self.clear_output();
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

impl OptionSet for TvBoySession {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }

    fn schema(&self) -> &[OptionDef] {
        &self.options
    }

    fn value(&self, key: &str) -> Option<&str> {
        (key == MCU_KEY).then(|| match self.system.machine().board().mcu().variant() {
            Variant::Mc6801U4 => "u4",
            Variant::Hd6801V0P => "v0p",
            // No cartridge has it.
            Variant::Mc6803 => "mc6803",
        })
    }
}

impl MemoryMap for TvBoySession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }

    fn view(&self, _: usize) -> Option<&[u8]> {
        None
    }
}
