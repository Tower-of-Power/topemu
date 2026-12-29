// SPDX-License-Identifier: MPL-2.0
//! Host contract and unlinked Workbench placement share a single field path.

use top_host_api::{
    AudioSink, AvInfo, ControlError, CoreInfo, CoreSession, DeviceFault, Diagnostic,
    EnhancementClass, EventError, ExecutionPhase, FrameOutputs, FrameRef, HostEvent, HostEventKind,
    IntegrityReport, LayerTap, Level, MediaControl, MemoryDescriptor, MemoryMap, OptionCategory,
    OptionDef, OptionSet, PcmBatch, PixelFormat, PortDevice, PortSet, Probe, Ratio, ResetKind,
    RunControl, RunOutcome, SessionCaps, SourceId, StateContext, StateError, StateSink,
    StateSource, StateToken, StopReason, Time, VideoOut,
};
use top_workbench::{Seat, SeatFault, SeatIdentity, SeatImage, SeatSink, TurnBound, TurnOutcome};

use crate::{Cassette, Fault, MameSession, TapeAction, wire};

const RETAIN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

impl MameSession {
    /// Select a cassette by exact device tag, or omit it for a sole deck.
    ///
    /// # Errors
    /// Refuses missing, ambiguous or empty decks and unsupported commands.
    /// A malformed reply or transport fault retires the session.
    pub fn tape(&mut self, action: TapeAction, tag: Option<&str>) -> Result<Cassette, Fault> {
        let mut body = vec![action as u8];
        if let Some(tag) = tag {
            wire::put_name(&mut body, tag)?;
        } else {
            body.push(0);
        }
        let reply = self.exchange(wire::TAPE, &body, 1 + 256 + 16 + 3)?;
        match reply.as_slice() {
            [1] => Err(Fault::NoCassette),
            [2] => Err(Fault::AmbiguousCassette),
            [3] => Err(Fault::EmptyCassette),
            _ => self.validate(wire::cassette(&reply, action, tag)),
        }
    }

    fn stage(&mut self, events: &[HostEvent]) -> Result<(), EventError> {
        if self.fault.is_some() {
            return Err(EventError::Refused);
        }
        let mut next = self.inputs;
        for event in events {
            if event.at.is_some() {
                return Err(EventError::Unsupported);
            }
            match event.kind {
                HostEventKind::Pad { port, buttons } => {
                    let i = port as usize;
                    let mask = self.masks.get(i).copied().unwrap_or(0);
                    if mask == 0 || buttons & !mask != 0 {
                        return Err(EventError::Unsupported);
                    }
                    next.pads[i] = buttons;
                }
                HostEventKind::Reset(ResetKind::Soft) => {
                    if next.soft_reset {
                        return Err(EventError::Full);
                    }
                    next.soft_reset = true;
                }
                _ => return Err(EventError::Unsupported),
            }
        }
        self.inputs = next;
        Ok(())
    }

    fn advance(&mut self) -> Result<(), Fault> {
        let reply = self.exchange(wire::FIELD, &self.inputs.encode(), wire::MAX_FIELD)?;
        let field = self.validate(wire::field(&reply, &self.hello, self.position))?;
        let count = field.end.next_sample - self.position.next_sample;
        if self.delivered.checked_add(count).is_none() {
            return self.validate(Err(Fault::BadCut));
        }
        let pixels = self.validate(wire::transform_xrgb8888(
            field.pixels,
            field.grid.width,
            field.grid.height,
            self.applied,
        ))?;
        self.inputs.soft_reset = false;
        self.position = field.end;
        self.grid = field.grid;
        self.blocks = field.blocks;
        self.pixels = pixels;
        Ok(())
    }

    fn deliver(&mut self, ctl: RunControl, audio: &mut dyn AudioSink) -> VideoOut<'_> {
        let av = self.av_info();
        if ctl.audio {
            for block in &self.blocks {
                let frames: Vec<_> = block.samples.iter().map(|pair| pair.map(pcm)).collect();
                audio.push(PcmBatch {
                    first: self.delivered,
                    rate: av.sample_rate,
                    frames: &frames,
                });
                self.delivered += frames.len() as u64;
            }
        }
        if !ctl.video {
            return VideoOut::None;
        }
        VideoOut::Software(FrameRef {
            pixels: &self.pixels,
            width: av.width,
            height: av.height,
            pitch: av.width * 4,
            format: PixelFormat::Xrgb8888,
            aspect: av.aspect,
            field: None,
        })
    }

    fn stopped(&self, evidence: &'static str) -> RunOutcome {
        let cut = self.cut();
        RunOutcome::Stopped(StopReason {
            cut,
            stops: Vec::new(),
            device_errors: vec![DeviceFault {
                source: SourceId(0),
                code: 1,
                diagnostics: vec![Diagnostic::Evidence(evidence)],
            }],
            step_pending: false,
            field_target: Time {
                edge: cut.edge.saturating_add(1),
                ..cut
            },
            field_finalized: false,
        })
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "wire samples are finite and playback rounds and clamps to the i16 range"
)]
fn pcm(sample: f32) -> i16 {
    (sample * 32768.0)
        .round()
        .clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
}

impl CoreSession for MameSession {
    fn info(&self) -> &CoreInfo {
        &self.hello.info
    }

    fn caps(&self) -> &SessionCaps {
        &SessionCaps {
            probe: false,
            layers: false,
            timestamped_input: false,
            managed_states: false,
            determinism_claim: false,
            preserves_state_on_load_failure: false,
        }
    }

    fn av_info(&self) -> AvInfo {
        self.grid.av_for(self.applied)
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

    fn push_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        self.stage(&[ev])
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        if ctl.phase != ExecutionPhase::Retained {
            return self.stopped("MAME requires retained execution");
        }
        if self.advance().is_err() {
            return self.stopped("MAME reference fault");
        }
        out.video = self.deliver(ctl, out.audio);
        RunOutcome::FrameDone
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        self.save(ctx, sink)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        self.load(ctx, src)
    }

    fn release_state(&mut self, _: StateToken) {}

    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Reset(kind),
        })
    }

    fn integrity(&self) -> IntegrityReport {
        IntegrityReport {
            options: vec![("reference".into(), "mame:non-canonical".into())],
            hacks: Vec::new(),
            enhancements: vec![EnhancementClass::MachineAltering],
        }
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        None
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl OptionSet for MameSession {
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

impl PortSet for MameSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if self.masks.get(port as usize).is_some_and(|&mask| mask != 0) {
            &self.devices
        } else {
            &[]
        }
    }

    fn device(&self, port: u32) -> Option<u32> {
        self.devices(port).first().map(|d| d.id)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.device(port) == Some(device) {
            Ok(())
        } else {
            Err(ControlError::Unsupported)
        }
    }
}

impl MemoryMap for MameSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }

    fn view(&self, _: usize) -> Option<&[u8]> {
        None
    }
}

impl Seat for MameSession {
    fn rate(&self) -> Ratio {
        // Workbench placement uses one fixed clock for the life of the seat.
        self.hello.grid.av_for(self.applied).fps
    }

    fn cut(&self) -> Time {
        // Hosted convention: a local field ordinal on a seat-specific grid.
        Time {
            edge: self.field_index(),
            ..Time::default()
        }
    }

    fn identity(&self) -> SeatIdentity {
        self.identity.clone()
    }

    fn admit(&mut self, events: &[HostEvent]) -> Result<(), EventError> {
        self.stage(events)
    }

    fn turn(&mut self, bound: TurnBound, out: &mut dyn SeatSink) -> TurnOutcome {
        if bound != TurnBound::Field {
            return TurnOutcome::Failed(SeatFault::Contract);
        }
        if let Err(fault) = self.advance() {
            return TurnOutcome::Failed(SeatFault::Reported(format!("MAME reference: {fault:?}")));
        }
        let picture = self.deliver(RETAIN, out.outputs().audio);
        out.video(picture);
        TurnOutcome::Reached
    }

    fn checkpoint(&mut self) -> Result<SeatImage, StateError> {
        Err(StateError::Unsupported)
    }

    fn restore(&mut self, _: &SeatImage) -> Result<(), StateError> {
        Err(StateError::Unsupported)
    }
}

#[test]
fn playback_rounds_half_steps_and_clips_at_both_rails() {
    let half_step = 0.5 / 32768.0;
    assert_eq!(pcm(half_step), 1);
    assert_eq!(pcm(-half_step), -1);
    assert_eq!(pcm(0.0), 0);
    assert_eq!(pcm(1.0), i16::MAX);
    assert_eq!(pcm(-1.0), i16::MIN);
    assert_eq!(pcm(f32::MAX), i16::MAX);
    assert_eq!(pcm(f32::MIN), i16::MIN);
}
