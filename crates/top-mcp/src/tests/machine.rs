// SPDX-License-Identifier: MPL-2.0
//! Run synthetic sessions through the MCP server with their real debugger.
use std::cell::RefCell;
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, HostEvent, PcmBatch,
    RunControl, RunOutcome, StateContext, StateError, StateSink, StateSource, StopReason, Time,
    VideoOut,
};
use top_session::FrameDigests;

use crate::{AudioChunk, Machine, MachineInfo, Picture, ProbeOperation, Result, ToolError};

struct Silent;

struct Capture<'a>(&'a mut Vec<AudioChunk>);

impl AudioSink for Capture<'_> {
    #[allow(clippy::cast_precision_loss)]
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0.push(AudioChunk {
            sample_rate: batch.rate.numerator as f64 / batch.rate.denominator.get() as f64,
            samples: batch.frames.to_vec(),
        });
    }
}

impl EffectSink for Silent {
    fn stage(&mut self, _: Effect) {}
}

pub(super) struct BytesSink(pub(super) Vec<u8>);

impl StateSink for BytesSink {
    fn write(&mut self, bytes: &[u8]) -> std::result::Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

pub(super) struct TestMachine<C> {
    pub(super) system: &'static str,
    pub(super) core: RefCell<C>,
    pub(super) audio: Vec<AudioChunk>,
    pub(super) cut_of: fn(&C) -> Time,
    pub(super) digests_of: fn(&C) -> Option<FrameDigests>,
}

impl<C: CoreSession> Machine for TestMachine<C> {
    fn info(&self) -> MachineInfo {
        MachineInfo {
            system: self.system.into(),
            game: "synthetic".into(),
        }
    }

    fn cut(&self) -> Time {
        (self.cut_of)(&self.core.borrow())
    }

    fn field_digests(&self) -> Option<(u64, u64)> {
        (self.digests_of)(&self.core.borrow()).map(|d| (d.vid2, d.aud1))
    }

    fn input(&mut self, event: HostEvent) -> Result<()> {
        self.core
            .get_mut()
            .push_event(event)
            .map_err(|error| ToolError(format!("Input({error:?})")))
    }

    fn probe(&mut self, operation: ProbeOperation) -> Result<()> {
        let probe = self
            .core
            .get_mut()
            .probe()
            .ok_or_else(|| ToolError::new("No debugger probe available."))?;
        operation(probe);
        Ok(())
    }

    fn run_field(&mut self) -> Result<Option<StopReason>> {
        let control = RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        };
        let outcome = self.core.get_mut().run_frame(
            control,
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut Capture(&mut self.audio),
                effects: &mut Silent,
            },
        );
        match outcome {
            RunOutcome::FrameDone => Ok(None),
            RunOutcome::Stopped(reason) => Ok(Some(reason)),
        }
    }

    fn take_audio(&mut self) -> Vec<AudioChunk> {
        std::mem::take(&mut self.audio)
    }

    fn picture(&mut self) -> Result<Picture> {
        Ok(Picture {
            width: 320,
            height: 224,
            rgb: vec![0; 320 * 224 * 3],
        })
    }

    fn save_state(&mut self) -> Result<Vec<u8>> {
        let mut sink = BytesSink(Vec::new());
        self.core
            .get_mut()
            .save_state(StateContext::File, &mut sink)
            .map_err(|error| ToolError(format!("SaveState({error:?})")))?;
        Ok(sink.0)
    }

    fn load_state(&mut self, state: Vec<u8>) -> Result<()> {
        self.core
            .get_mut()
            .load_state(StateContext::File, StateSource::Bytes(&state))
            .map_err(|error| ToolError(format!("LoadState({error:?})")))
    }
}
