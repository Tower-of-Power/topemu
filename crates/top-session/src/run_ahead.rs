// SPDX-License-Identifier: MPL-2.0
use alloc::sync::Arc;
use core::{mem, num::NonZeroU8};
use top_core::{DiagnosticMachine as _, Md, MdMachine, Slot};
use top_host_api::{
    CoreSession, ExecutionPhase, FrameOutputs, OptionSet, RunControl, RunOutcome, VideoOut,
};

use crate::{
    Capture, EffectJournal, NativeSession, SealedField, sealed::MdDisplay, settings::RUN_AHEAD_KEY,
};

pub(crate) struct RunAhead {
    slot: Slot<MdMachine>,
    capture: Capture,
    picture: Option<(Arc<SealedField>, u16)>,
    pub(crate) published: bool,
}

impl NativeSession<Md> {
    /// The depth selected from the native setting, if run-ahead is available.
    #[must_use]
    pub fn run_ahead_depth(&self) -> Option<NonZeroU8> {
        self.settings.value(RUN_AHEAD_KEY)?.parse().ok()
    }

    /// The predicted picture from the latest native iteration and its active height.
    #[must_use]
    pub fn predicted_video(&self) -> Option<(Arc<SealedField>, u16)> {
        let state = self
            .staging
            .run_ahead
            .as_ref()
            .filter(|state| state.published)?;
        state.picture.clone()
    }

    /// Drive one retained field and optionally predict ahead in a private slot.
    ///
    /// The native host supplies input once at the entry cut. The MD holds that
    /// sample across the predicted cuts. Normal hosts use [`Self::run_ahead_depth`]
    /// for the depth. The explicit depth also lets headless tests and measurements
    /// exercise depths that the setting does not offer.
    ///
    /// With prediction enabled, video is available through [`Self::predicted_video`]
    /// or, on fallback, [`Self::sealed_video`]. The retained picture is kept for
    /// save-slot thumbnails and for rows the next retained field does not replace.
    ///
    /// # Panics
    /// Panics if the core rejects restoration of its freshly saved private slot.
    pub fn run_native_field<'frame>(
        &'frame mut self,
        depth: Option<NonZeroU8>,
        journal: &mut EffectJournal,
        index: u64,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        let depth = depth.filter(|_| {
            self.palette.is_none()
                && ctl.video
                && ctl.phase == ExecutionPhase::Retained
                && !self.integrity_mode()
                && !self.staging.debug.armed()
                && self.staging.partial.is_none()
                && self
                    .staging
                    .observation
                    .as_ref()
                    .is_none_or(|journal| !journal.is_active())
        });
        if let Some(depth) = depth {
            self.defer_video(None);
            out.video = VideoOut::None;
            return self.predict(depth, journal, index, ctl, out, Self::run_native_pass);
        }
        journal.run_frame(index, self, ctl, out)
    }

    pub(crate) fn run_native_pass<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        if ctl.phase == ExecutionPhase::Retained {
            return self.run_frame(ctl, out);
        }
        // Seal only the requested prediction, before the private restore.
        // Leave debugger state and asynchronous pause requests for the retained path.
        self.run_frame_checked_parts::<false>(
            RunControl {
                video: false,
                ..ctl
            },
            out,
            false,
            |_, target| target,
        )
    }

    pub(crate) fn predict(
        &mut self,
        depth: NonZeroU8,
        journal: &mut EffectJournal,
        index: u64,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, '_>,
        mut run: impl for<'a> FnMut(&'a mut Self, RunControl, &mut FrameOutputs<'_, 'a>) -> RunOutcome,
    ) -> RunOutcome {
        let mut state = self.staging.run_ahead.take();
        if let Some(state) = &mut state {
            state.published = false;
            let spare = state.picture.take().map(|(picture, _)| picture);
            self.defer_video(spare);
        }
        let outcome = journal.run_with(
            index,
            ctl.phase,
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: out.audio,
                effects: out.effects,
            },
            |frame| run(self, ctl, frame),
        );
        if outcome != RunOutcome::FrameDone {
            self.staging.run_ahead = state;
            return outcome;
        }

        let mut state = state.unwrap_or_else(|| RunAhead {
            slot: self.system.slot(),
            capture: Capture::new(),
            picture: None,
            published: false,
        });
        if self.system.save(&mut state.slot).is_ok() {
            let retained_index = self.next_index;
            let retained_digests = self.digests;
            let retained_epoch = self.system.debug_epoch();
            mem::swap(&mut self.capture, &mut state.capture);
            let observation_mark = self
                .staging
                .observation
                .as_deref_mut()
                .filter(|journal| journal.is_active())
                .map(crate::observe::Observation::suspend_prediction);

            self.system.suspend_diagnostics(true);
            for lead in 1..=depth.get() {
                if self.staging.debug.field_pause_pending() {
                    break;
                }
                let predicted = RunControl {
                    video: lead == depth.get(),
                    audio: false,
                    audio_never_needed: false,
                    phase: ExecutionPhase::Speculative,
                };
                let result = journal.run_with(
                    index.wrapping_add(u64::from(lead)),
                    predicted.phase,
                    &mut FrameOutputs {
                        video: VideoOut::None,
                        audio: out.audio,
                        effects: out.effects,
                    },
                    |frame| run(self, predicted, frame),
                );
                if result != RunOutcome::FrameDone {
                    journal.discard();
                    break;
                }
                if predicted.video
                    && let Some(field) = self.capture.field()
                {
                    let display = MdDisplay {
                        rows: self.system.video_field_rows(field.info.parity),
                        active: self.crop_active.then(|| self.system.video_active_area()),
                        aim: Some((
                            self.system.video_active_area(),
                            u16::from(self.system.video_columns()) * 8,
                        )),
                        profile: self.profile,
                    };
                    let packet = self.staging.deferred.build(&field, display, &self.surface);
                    state.picture = Some((packet, self.active_video_lines()));
                    state.published = true;
                }
            }

            self.system
                .load(&mut state.slot)
                .expect("private run-ahead slot");
            self.staging.debug.restore_profiler_prediction(
                self.cut(),
                retained_epoch,
                self.system.debug_epoch(),
            );
            self.system.suspend_diagnostics(false);
            if let Some(mark) = observation_mark {
                if let Some(journal) = &mut self.staging.observation {
                    journal.restore_prediction(&mark);
                }
            }
            self.next_index = retained_index;
            self.digests = retained_digests;
            self.staging.partial = None;
            mem::swap(&mut self.capture, &mut state.capture);
        }
        self.staging.run_ahead = Some(state);
        outcome
    }
}

use top_core::sms::GgPairMachine;

pub(crate) struct PairPrediction {
    slot: Slot<GgPairMachine>,
    presentation: crate::gg_pair::PairPresentation,
}

impl crate::GgPairSession {
    /// Retain the current pair field, then optionally predict a composite
    /// picture from private state. Only the retained field delivers PCM and
    /// can confirm battery writes.
    ///
    /// # Panics
    /// Panics if the core rejects restoration of its freshly saved slot.
    pub fn run_native_field<'frame>(
        &'frame mut self,
        depth: Option<NonZeroU8>,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        let depth = depth.filter(|_| {
            ctl.video
                && ctl.phase == ExecutionPhase::Retained
                && !self.gate.forced
                && !self.presentation.stopped_mid_field()
        });
        let result = self.advance_field(ctl, out.audio);
        let complete = result == RunOutcome::FrameDone
            && self.presentation.info.is_some_and(|info| info.complete);
        let predicted = if let Some(depth) = depth.filter(|_| complete) {
            self.predict_pair(depth)
        } else {
            false
        };
        out.video = if predicted {
            self.prediction.as_ref().unwrap().presentation.frame()
        } else if ctl.video {
            self.presentation.frame()
        } else {
            VideoOut::None
        };
        result
    }

    fn predict_pair(&mut self, depth: NonZeroU8) -> bool {
        let mut prediction = self.prediction.take().unwrap_or_else(|| {
            alloc::boxed::Box::new(PairPrediction {
                slot: self.system.slot(),
                presentation: crate::gg_pair::PairPresentation::new(),
            })
        });
        if self.system.save(&mut prediction.slot).is_err() {
            self.prediction = Some(prediction);
            return false;
        }
        prediction.presentation.discard();
        prediction
            .presentation
            .copy_picture_from(&self.presentation);
        mem::swap(&mut self.presentation, &mut prediction.presentation);
        let ctl = RunControl {
            video: true,
            audio: false,
            audio_never_needed: true,
            phase: ExecutionPhase::Speculative,
        };
        let complete = (0..depth.get())
            .all(|_| self.advance_field(ctl, &mut PairSilent) == RunOutcome::FrameDone);
        self.system
            .load(&mut prediction.slot)
            .expect("restore native pair prediction");
        mem::swap(&mut self.presentation, &mut prediction.presentation);
        self.prediction = Some(prediction);
        complete
    }
}

struct PairSilent;

impl top_host_api::AudioSink for PairSilent {
    fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
}

/// Run an isolated prediction and restore the authoritative cut before
/// handing its presentation result back to the caller.
pub(crate) fn with_private_slot<C: top_core::Composition, T>(
    system: &mut top_core::System<C>,
    slot: &mut Slot<C::Machine>,
    speculate: impl FnOnce(&mut top_core::System<C>) -> T,
) -> Option<T> {
    system.save(slot).ok()?;
    let result = speculate(system);
    system.load(slot).expect("private run-ahead slot");
    Some(result)
}
