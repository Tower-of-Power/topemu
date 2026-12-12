// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
use top_host_api::{
    CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, VideoOut,
};

/// Single outstanding field for immediate confirmation. A stop leaves its
/// prefix open. Discard the prefix if the host loads another cut.
#[derive(Default)]
pub struct EffectJournal {
    pending: Vec<Effect>,
    field: Option<(u64, ExecutionPhase)>,
    confirmed: Option<u64>,
}

impl EffectJournal {
    pub fn discard(&mut self) {
        self.pending.clear();
        self.field = None;
    }

    #[must_use]
    pub const fn confirmed_field(&self) -> Option<u64> {
        self.confirmed
    }

    /// Drive a core with the journal installed as its edge sink. Output
    /// requests are independent of whether the pass is retained.
    pub fn run_frame<'frame>(
        &mut self,
        field_index: u64,
        core: &'frame mut dyn CoreSession,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        self.run_with(field_index, ctl.phase, out, |frame| {
            core.run_frame(ctl, frame)
        })
    }

    pub(crate) fn run_with<'frame>(
        &mut self,
        field_index: u64,
        phase: ExecutionPhase,
        out: &mut FrameOutputs<'_, 'frame>,
        run: impl FnOnce(&mut FrameOutputs<'_, 'frame>) -> RunOutcome,
    ) -> RunOutcome {
        let field = (field_index, phase);
        if self.field != Some(field) {
            self.discard();
            self.field = Some(field);
        }
        let mut frame = FrameOutputs {
            video: VideoOut::None,
            audio: out.audio,
            effects: self,
        };
        let result = run(&mut frame);
        out.video = frame.video;
        if result == RunOutcome::FrameDone
            || matches!(&result, RunOutcome::Stopped(stop) if stop.field_finalized)
        {
            self.field = None;
            if phase == ExecutionPhase::Retained {
                self.confirmed = Some(field_index);
                // All producers in the MD session stamp the MD domain.
                self.pending
                    .sort_unstable_by_key(|e| (e.time.edge, e.source.0, e.ordinal));
                for effect in self.pending.drain(..) {
                    out.effects.stage(effect);
                }
            } else {
                self.discard();
            }
        }
        result
    }
}

impl EffectSink for EffectJournal {
    fn stage(&mut self, effect: Effect) {
        self.pending.push(effect);
    }
}
