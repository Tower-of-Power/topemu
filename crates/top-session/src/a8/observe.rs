// SPDX-License-Identifier: MPL-2.0
//! Native SALLY probes and retained output at an exclusive stop.

use alloc::{vec, vec::Vec};
use top_core::{
    Apply, Event, Flow, Inspect, Observer, ProbeEvent, Rewind, RuleMatch, TableKind,
    a8::A8Ext,
    av::{self, FrameSink, Retain},
    run::StopWorkspace,
};
use top_host_api::{DebugStop, SourceId, StopDetail, StopReason, Time};

use super::{A8Operation, A8Refusal, A8Session, A8Staging};
use crate::{Pcm, system::stopped};

const MAX_PROBES: usize = 4 * 114 * 312;
const RULE: u64 = 1;

#[derive(Default)]
pub(super) struct A8Observer {
    pub journal: Vec<ProbeEvent>,
    pub stop_pc: Option<u16>,
}

impl Observer for A8Observer {
    type Reason = Vec<RuleMatch<StopDetail>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        if self.journal.len() < MAX_PROBES {
            self.journal.push(*event);
        }
        if let ProbeEvent::Insn { pc, .. } = *event
            && !resumed
            && self.stop_pc.map(u32::from) == Some(pc)
        {
            return Flow::Stop(vec![RuleMatch {
                rule_id: RULE,
                reason: StopDetail::Instruction { pc },
            }]);
        }
        Flow::Continue
    }
}

impl Rewind for A8Observer {
    type Mark = usize;

    fn mark(&mut self) -> usize {
        self.journal.len()
    }

    fn rewind(&mut self, len: &usize) {
        self.journal.truncate(*len);
    }
}

impl A8Session {
    /// Enable native probes. An optional SALLY program counter arms an
    /// exclusive instruction stop. The trace holds the current field only.
    ///
    /// # Errors
    /// Refuses interactive stops in a claim and inspection with run-ahead.
    pub fn inspect(&mut self, stop_pc: Option<u16>) -> Result<(), A8Refusal> {
        self.check_operation(if stop_pc.is_some() {
            A8Operation::DebugAttach
        } else {
            A8Operation::DebugTrace
        })?;
        if self.staging.ahead.is_some() {
            return Err(A8Refusal {
                claim: self.active_integrity_claim(),
                reason: super::A8RefusalReason::Prediction,
            });
        }
        let inspect = self
            .staging
            .inspect
            .get_or_insert_with(|| Inspect::trace(A8Observer::default(), TableKind::Exact));
        if inspect.obs.stop_pc != stop_pc {
            inspect.invalidate_rule(RULE);
        }
        inspect.obs.stop_pc = stop_pc;
        inspect.stopping = stop_pc.is_some();
        Ok(())
    }

    pub fn detach_inspect(&mut self) {
        self.staging.inspect = None;
    }

    #[must_use]
    pub fn observer_journal(&self) -> &[ProbeEvent] {
        self.staging
            .inspect
            .as_ref()
            .map_or(&[], |inspect| &inspect.obs.journal)
    }
}

struct Output<'a, 'field> {
    video: &'a mut av::FieldWriter<'field>,
    pcm: &'a mut Pcm,
}

impl FrameSink for Output<'_, '_> {
    fn span(&mut self, span: av::Span, codes: &[av::PixelCode]) {
        self.video.span(span, codes);
    }

    fn raster_span(&mut self, origin: u64, span: av::Span, codes: &[av::PixelCode]) {
        self.video.raster_span(origin, span, codes);
    }

    fn pcm(&mut self, batch: av::PcmBatch<'_>) {
        av::AudioSink::push(self.pcm, batch);
    }
}

impl Retain for Output<'_, '_> {
    type Mark = (av::FieldPrefix, usize, bool);

    fn mark(&self) -> Self::Mark {
        (
            self.video.prefix(),
            self.pcm.frames.len(),
            self.pcm.complete,
        )
    }

    fn resume(&mut self, (prefix, frames, complete): Self::Mark) {
        self.video.resume(prefix);
        self.pcm.frames.truncate(frames);
        self.pcm.complete = complete;
    }
}

pub(super) fn play(
    system: &mut top_core::System<top_core::a8::A8>,
    staging: &mut A8Staging,
    target: Time,
    video: &mut av::FieldWriter<'_>,
    pcm: &mut Pcm,
) -> Result<(), StopReason> {
    let mut output = Output { video, pcm };
    let Some(inspect) = &mut staging.inspect else {
        return crate::SessionSystem::play(system, target, staging, output.video, output.pcm);
    };
    if !inspect.stopping {
        return match system.run_a8_with_output(inspect, target, &mut staging.recovery, &mut output)
        {
            top_core::RunOutcome::Reached(cut) if cut == target => Ok(()),
            _ => Err(stopped(system.cut(), target)),
        };
    }
    let result = system.run_a8_stoppable(
        inspect,
        target,
        StopWorkspace {
            recovery: &mut staging.recovery,
            equality: &mut staging.equality,
            receipts: None,
        },
        &mut output,
    );
    match result {
        top_core::RunOutcome::Reached(cut) if cut == target => Ok(()),
        top_core::RunOutcome::Stopped { cut, stops } => {
            inspect.resume.replace(&stops);
            Err(StopReason {
                stops: stops
                    .into_iter()
                    .map(|stop| DebugStop {
                        source: SourceId(0),
                        at: stop.at,
                        occurrence: stop.occurrence,
                        rule_id: stop.rule_id,
                        pending: stop.pending,
                        detail: stop.reason,
                        location: None,
                        activity: None,
                    })
                    .collect(),
                ..stopped(cut, target)
            })
        }
        _ => Err(stopped(system.cut(), target)),
    }
}
