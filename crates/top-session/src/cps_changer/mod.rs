// SPDX-License-Identifier: MPL-2.0
//! CPS Changer console session, two pads and no cabinet controls.
use crate::{PauseHandle, md::NoMemory, save_set::Lineage, set_output::Output, system::stopped};
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_core::{
    Slot, System,
    arcade::{GameDef, LoadedRegions, Sink},
    cps_changer::{
        AUDIO_HZ, CpsChanger, CpsChangerExt, FRAME_TICKS, HEIGHT, MASTER_HZ, Machine,
        Output as Event, WIDTH,
    },
};
use top_host_api::{
    AvInfo, ControlError, CoreInfo, CoreSession, DeviceControls, DeviceInput, DevicePath,
    EventError, ExecutionPhase, FrameOutputs, FrameRef, HostEvent, HostEventKind, IntegrityReport,
    LayerTap, Level, MediaControl, MemoryMap, OptionCategory, OptionDef, OptionSet, PcmBatch,
    PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome, SessionCaps,
    StateContext, StateError, StateSink, StateSource, StateToken, StopReason, Time, VideoOut,
    controls::admit_device,
};
pub mod devices;
mod state;
pub const PAD_ID: u32 = 1;
const PCM_RATE: Ratio = ratio(AUDIO_HZ as u64, 1);
const ASPECT: Ratio = ratio(4, 3);
const CAPS: SessionCaps = SessionCaps {
    probe: false,
    layers: false,
    timestamped_input: false,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

pub struct CpsChangerSession {
    system: System<CpsChanger>,
    recovery: Slot<Machine>,
    video: Output,
    info: CoreInfo,
    ports: [PortDevice; 1],
    pause: PauseHandle,
    history: Option<state::Timeline>,
    frame_ticks: u64,
}
impl CpsChangerSession {
    /// Start a game unit with both pads at rest.
    ///
    /// # Errors
    /// Rejects cabinet profiles or malformed regions.
    pub fn boot(
        game: &'static GameDef,
        regions: &LoadedRegions,
        instance: NonZeroU64,
    ) -> Result<Self, top_state::StateError> {
        let system = CpsChanger::from_game(game, regions, instance)?;
        Ok(Self {
            recovery: system.slot(),
            system,
            video: Output {
                width: 384,
                height: 224,
                aspect: ASPECT,
                orientation: game.driver.screen.orientation,
                pixels: vec![0; WIDTH * HEIGHT * 4].into(),
                samples: Vec::new(),
            },
            info: CoreInfo {
                name: "TopEmu CPS Changer".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Capcom - CPS Changer".into()],
                content_types: vec!["zip".into(), "7z".into()],
            },
            ports: [PortDevice {
                id: PAD_ID,
                label: "CPS Fighter".into(),
            }],
            pause: PauseHandle::default(),
            history: None,
            frame_ticks: FRAME_TICKS,
        })
    }
    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }
    fn frame_number(&self) -> u64 {
        self.cut().edge.saturating_sub(1) / self.frame_ticks
    }
    #[must_use]
    pub fn pause_handle(&self) -> PauseHandle {
        self.pause.clone()
    }
    #[must_use]
    pub fn retained_picture(&self) -> FrameRef<'_> {
        self.video.frame()
    }
    fn restored(&mut self, _: Option<&crate::HostedRewindPicture>, _: Lineage) {
        self.video.samples.clear();
        self.video.restore_rgb(self.system.machine().frame_rgb());
    }
    fn advance(&mut self) -> Result<(), StopReason> {
        let from = self.cut();
        let next = from
            .edge
            .checked_add(self.frame_ticks - from.edge % self.frame_ticks)
            .ok_or_else(|| stopped(from, from))?;
        let target = Time::arcade(next);
        self.video.samples.clear();
        match self.system.run_changer_with_output(
            &mut top_core::Play,
            target,
            &mut self.recovery,
            |tick, event| match event {
                Event::Frame(pixels) => Sink::frame(&mut self.video, tick, pixels),
                Event::Sample(sample) => self.video.audio(tick, [sample; 2]),
            },
        ) {
            top_core::RunOutcome::Reached(_) => Ok(()),
            _ => Err(stopped(self.cut(), target)),
        }
    }
}
impl CoreSession for CpsChangerSession {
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
            width: self.video.width.into(),
            height: self.video.height.into(),
            max_width: self.video.width.into(),
            max_height: self.video.height.into(),
            aspect: self.video.aspect,
            fps: ratio(u64::from(MASTER_HZ), FRAME_TICKS),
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
        &NoMemory
    }
    fn levels(&self) -> Option<&[Level]> {
        None
    }

    fn push_event(&mut self, event: HostEvent) -> Result<(), EventError> {
        let cut = self.cut();
        match event.at {
            Some(at) if at.domain != cut.domain || at.edge > cut.edge => {
                return Err(EventError::Unsupported);
            }
            Some(at) if at.edge < cut.edge => return Err(EventError::Past),
            _ => {}
        }
        let mut pads = self.system.machine().pads();
        match event.kind {
            HostEventKind::Pad {
                port: port @ 0..=1,
                buttons,
            } => pads[port as usize] = devices::pad(buttons),
            HostEventKind::Device { path, input } => {
                admit_device(&*self, cut, event.at, path, &input)?;
                let pad = pads
                    .get_mut(path.port as usize)
                    .ok_or(EventError::Unsupported)?;
                *pad = devices::decode(input.actions);
            }
            HostEventKind::Reset(ResetKind::Soft) => {
                return self.system.changer_reset().map_err(|_| EventError::Refused);
            }
            _ => return Err(EventError::Unsupported),
        }
        self.system
            .changer_set_inputs(pads)
            .map_err(|_| EventError::Refused)
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        let cut = self.cut();
        let retained = ctl.phase == ExecutionPhase::Retained;
        if retained && self.pause.take_debug_pause() {
            return RunOutcome::Stopped(stopped(cut, cut));
        }
        let result = self.advance();
        let pcm = &self.video.samples;
        if ctl.audio && !pcm.is_empty() {
            out.audio.push(PcmBatch {
                first: u64::try_from(
                    u128::from(cut.edge) * u128::from(AUDIO_HZ) / u128::from(MASTER_HZ),
                )
                .unwrap_or(u64::MAX),
                rate: PCM_RATE,
                frames: pcm,
            });
        }
        if let Err(stop) = result {
            return RunOutcome::Stopped(stop);
        }
        let pause = retained && self.pause.take_field_pause();
        let cut = self.cut();
        if ctl.video {
            out.video = VideoOut::Software(self.video.frame());
        }
        if pause {
            // The player's pause keeps the frame it finished.
            return RunOutcome::Stopped(StopReason {
                field_finalized: true,
                ..stopped(cut, cut)
            });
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
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Reset(kind),
        })
    }

    fn integrity(&self) -> IntegrityReport {
        IntegrityReport::default()
    }
    fn probe(&mut self) -> Option<&mut dyn Probe> {
        None
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}
impl OptionSet for CpsChangerSession {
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
impl PortSet for CpsChangerSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port < 2 { &self.ports } else { &[] }
    }
    fn device(&self, port: u32) -> Option<u32> {
        (port < 2).then_some(PAD_ID)
    }
    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if port < 2 && device == PAD_ID {
            Ok(())
        } else {
            Err(ControlError::Unsupported)
        }
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        (path == DevicePath::port(0) || path == DevicePath::port(1)).then_some(&devices::PAD)
    }
    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        self.controls(path)?;
        Some(DeviceInput {
            actions: devices::encode(self.system.machine().pads()[path.port as usize]),
            ..DeviceInput::default()
        })
    }
}
