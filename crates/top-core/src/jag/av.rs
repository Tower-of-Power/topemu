// SPDX-License-Identifier: MPL-2.0
//! Canonical Jaguar output from the scheduler's retained interval.

use alloc::vec::Vec;
use core::ops::Range;
use top_bus::{
    Observer,
    av::{AudioSink, FrameSink, PcmBatch, PixelCode, Span},
};
use top_state::Slot;
use top_time::Time;

use super::{Jag, JagMachine, stages::Samples};
use crate::{
    Exec, ProfiledPlay, Rewind, RunOutcome, System,
    profile::{Callbacks, Hooks, Stage},
};

#[derive(Default)]
pub(super) struct AvCapture {
    pub video: VideoCapture,
    pub audio: AudioCapture,
}

impl AvCapture {
    pub fn enable(&mut self, video: bool) {
        self.video.enabled = video;
        self.audio.enabled = true;
    }

    pub fn publish(&mut self, video: &mut impl FrameSink, audio: &mut impl AudioSink) {
        self.video.enabled = false;
        self.audio.enabled = false;
        for (span, codes) in self.video.spans.drain(..) {
            video.span(span, &self.video.codes[codes]);
        }
        for (first, frames) in self.audio.runs.drain(..) {
            audio.push(PcmBatch {
                first,
                rate: top_audio::RATE,
                frames: &self.audio.frames[frames],
            });
        }
        self.begin_pass();
    }

    pub fn begin_pass(&mut self) {
        self.video.spans.clear();
        self.video.codes.clear();
        self.audio.runs.clear();
        self.audio.frames.clear();
    }
}

#[derive(Default)]
pub(super) struct VideoCapture {
    enabled: bool,
    spans: Vec<(Span, Range<usize>)>,
    codes: Vec<PixelCode>,
}

impl FrameSink for VideoCapture {
    fn wants_pixels(&self) -> bool {
        self.enabled
    }

    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        if self.enabled && !codes.is_empty() {
            let start = self.codes.len();
            self.codes.extend_from_slice(codes);
            self.spans.push((span, start..self.codes.len()));
        }
    }
}

#[derive(Default)]
pub(super) struct AudioCapture {
    enabled: bool,
    runs: Vec<(u64, Range<usize>)>,
    frames: Vec<[i16; 2]>,
}

impl AudioCapture {
    pub fn frame(&mut self, index: u64, sample: [i16; 2]) {
        if !self.enabled {
            return;
        }
        let start = self.frames.len();
        self.frames.push(sample);
        if let Some((first, range)) = self.runs.last_mut()
            && first.checked_add(range.len() as u64) == Some(index)
        {
            range.end += 1;
        } else {
            self.runs.push((index, start..start + 1));
        }
    }
}

impl AudioSink for AudioCapture {
    fn push(&mut self, batch: PcmBatch<'_>) {
        debug_assert_eq!(batch.rate, top_audio::RATE);
        for (index, &sample) in (batch.first..).zip(batch.frames) {
            self.frame(index, sample);
        }
    }
}

impl System<Jag> {
    /// Profile the ordinary retained run. Sampled captures count flat component
    /// scopes in pairs. Exhaustive captures still see every transition.
    pub fn jag_run_profiled_until_av(
        &mut self,
        hooks: Callbacks,
        target: Time,
        recovery: &mut Slot<JagMachine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<core::convert::Infallible> {
        let _scheduler = hooks.scope(Stage::Scheduler);
        if let Some(callbacks) = hooks.sampling {
            let samples = Samples::new(callbacks);
            let result =
                self.jag_run_until_av(&mut ProfiledPlay(&samples), target, recovery, video, audio);
            samples.finish();
            result
        } else {
            self.jag_run_until_av(&mut ProfiledPlay(hooks), target, recovery, video, audio)
        }
    }

    /// Advance to an exclusive cut and deliver only the scheduler's retained
    /// spans and canonical PCM. A replay of a shorter accepted prefix replaces
    /// the provisional pass's capture.
    pub fn jag_run_until_av<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<JagMachine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        self.machine.sys.av.enable(video.wants_pixels());
        let outcome = self.run_until(exec, target, recovery);
        let av = &mut self.machine.sys.av;
        if matches!(
            outcome,
            RunOutcome::Reached(_)
                | RunOutcome::Stopped { .. }
                | RunOutcome::DeviceStopped { .. }
                | RunOutcome::MediaFault { .. }
                | RunOutcome::UnknownHardware { .. }
        ) {
            av.publish(video, audio);
            self.machine.sys.board.cart.publish_text(video);
        } else {
            av.video.enabled = false;
            av.audio.enabled = false;
            av.begin_pass();
        }
        outcome
    }
}
