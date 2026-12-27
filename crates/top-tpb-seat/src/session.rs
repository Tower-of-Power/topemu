// SPDX-License-Identifier: MPL-2.0
//! Host contract and unlinked Workbench placement share a single field path.

use std::hash::RandomState;

use serde_json::json;
use top_host_api::{
    AudioSink, AvInfo, ControlError, CoreInfo, CoreSession, DeviceFault, Diagnostic, EventError,
    ExecutionPhase, FrameOutputs, HostEvent, HostEventKind, IntegrityReport, LayerTap, Level,
    MediaControl, MemoryDescriptor, MemoryMap, OptionCategory, OptionDef, OptionSet, PcmBatch,
    PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome, SessionCaps, SourceId,
    StateContext, StateError, StateSink, StateSource, StateToken, StopReason, Time, VideoOut,
};
use top_workbench::{Seat, SeatFault, SeatIdentity, SeatImage, SeatSink, TurnBound, TurnOutcome};

use crate::{
    Fault, TpbSession, mark_reference,
    wire::{self, Observation},
};

const RETAIN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

impl TpbSession {
    fn stage(&mut self, events: &[HostEvent]) -> Result<(), EventError> {
        if self.fault().is_some() {
            return Err(EventError::Refused);
        }
        let mut held = self.held;
        let mut reset = false;
        for event in events {
            if event.at.is_some() {
                return Err(EventError::Unsupported);
            }
            match event.kind {
                HostEventKind::Pad { port, buttons } => {
                    let i = port as usize;
                    let pad = self.pads.get(i).ok_or(EventError::Unsupported)?;
                    if pad.mask == 0 || buttons & !pad.mask != 0 {
                        return Err(EventError::Unsupported);
                    }
                    held[i] = buttons;
                }
                HostEventKind::Reset(ResetKind::PowerOn) => {
                    if reset {
                        return Err(EventError::Full);
                    }
                    reset = true;
                }
                _ => return Err(EventError::Unsupported),
            }
        }
        if reset {
            self.peer
                .call(&json!({"cmd":"reset"}), vec![], |reply| {
                    if wire::number(&reply.header_only()?, "frame_count")? != 0 {
                        return Err(Fault::BadCut);
                    }
                    Ok(())
                })
                .map_err(|_| EventError::Refused)?;
            // A direct sampled event can reset the child too. No seat time
            // elapses, even when the bench did not explicitly re-anchor it.
            self.origin = self.cut().edge;
            self.current = Observation::cold(self.hello.initial);
            self.state_check = RandomState::new();
        }
        self.held = held;
        Ok(())
    }

    fn advance(&mut self) -> Result<(), Fault> {
        if self.cut().edge == u64::MAX {
            return Err(Fault::BadCut);
        }
        for (player, pad) in self.pads.iter().enumerate() {
            if pad.mask == 0 {
                continue;
            }
            let buttons: Vec<_> = pad
                .names
                .iter()
                .filter(|(bit, _)| self.held[player] & bit != 0)
                .map(|(_, name)| name)
                .collect();
            let request = json!({"cmd":"set_input","player":player,"buttons":buttons});
            self.peer
                .call(&request, vec![], |reply| reply.header_only().map(drop))?;
        }

        let frame = self.current.frame + 1;
        let stride = self.hello.stride;
        let delivered = self.delivered;
        self.current = self
            .peer
            .call(&json!({"cmd":"step","frames":1}), vec![], |reply| {
                let update = Observation::decode(reply, stride, frame, None)?;
                delivered
                    .checked_add(update.samples.len() as u64)
                    .ok_or(Fault::BadCut)?;
                Ok(update)
            })?;
        Ok(())
    }

    fn deliver(&mut self, ctl: RunControl, audio: &mut dyn AudioSink) -> VideoOut<'_> {
        if ctl.audio && !self.current.samples.is_empty() {
            audio.push(PcmBatch {
                first: self.delivered,
                rate: self.av_info().sample_rate,
                frames: &self.current.samples,
            });
            self.delivered += self.current.samples.len() as u64;
        }
        if ctl.video {
            self.picture().map_or(VideoOut::None, VideoOut::Software)
        } else {
            VideoOut::None
        }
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

impl CoreSession for TpbSession {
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
        self.hello.av(self.current.size)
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
            return self.stopped("TPB1 requires retained execution");
        }
        if self.advance().is_err() {
            return self.stopped("TPB1 reference fault");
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
        let mut report = IntegrityReport::default();
        mark_reference(&mut report);
        report
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        None
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl OptionSet for TpbSession {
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

impl PortSet for TpbSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if self
            .pads
            .get(port as usize)
            .is_some_and(|pad| pad.mask != 0)
        {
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

impl MemoryMap for TpbSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }

    fn view(&self, _: usize) -> Option<&[u8]> {
        None
    }
}

impl Seat for TpbSession {
    fn rate(&self) -> Ratio {
        self.av_info().fps
    }

    fn cut(&self) -> Time {
        // Hosted convention: a local field ordinal on a seat-specific grid.
        Time {
            edge: self.origin + self.current.frame,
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
            return TurnOutcome::Failed(SeatFault::Reported(format!("TPB1 reference: {fault:?}")));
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
