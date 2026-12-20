// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};
use top_core::{
    Apply, Event, Flow, Inspect, Observer, ProbeEvent, Rewind, RuleMatch, System, TableKind,
    av::FieldWriter, lynx::Lynx,
};
use top_host_api::{DebugError, DebugStop, SourceId, StopDetail, StopReason, Time};

use super::{LynxSession, Pcm, state::States};
use crate::system::stopped;

pub(super) struct Mux {
    address: u32,
    pub(super) after: u64,
}

impl Observer for Mux {
    const ENABLED: bool = true;
    type Reason = Vec<RuleMatch<()>>;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        if matches!(*event, ProbeEvent::Before { addr, at, .. } if addr == self.address && at >= self.after)
        {
            Flow::Stop(vec![RuleMatch {
                rule_id: 1,
                reason: (),
            }])
        } else {
            Flow::Continue
        }
    }
}

impl Rewind for Mux {
    type Mark = ();

    fn mark(&mut self) {}
    fn rewind(&mut self, (): &()) {}
}

impl LynxSession {
    /// Attach the native bus access watcher. The stop is exclusive of the
    /// matched bus operation.
    ///
    /// # Errors
    /// Refuses claims and an active recording or speculative lane.
    pub fn attach_debugger(&mut self, address: u16) -> Result<(), DebugError> {
        self.allow_mutation()?;
        if self.movie.is_some() || self.speculative {
            return Err(DebugError::Refused);
        }
        let mut inspect = Inspect::trace(
            Mux {
                address: u32::from(address),
                after: 0,
            },
            TableKind::Exact,
        );
        inspect.stopping = true;
        self.debugger = Some(inspect);
        self.prediction = None;
        self.states.endpoint = Some(self.system.slot());
        self.gate.invalidate_cold_boot();
        Ok(())
    }

    /// Detach while retaining any incomplete frame's cut and prefix.
    pub fn detach_debugger(&mut self) {
        self.debugger = None;
        self.states.endpoint = None;
    }

    /// # Errors
    /// Refuses claims and writes while a movie is recording.
    pub fn debug_write_dram(&mut self, address: u16, value: u8) -> Result<(), DebugError> {
        self.allow_mutation()?;
        if self.movie.is_some() {
            return Err(DebugError::Refused);
        }
        self.system.lynx_write_dram(address, value);
        self.gate.record_outside_write();
        Ok(())
    }
}

pub(super) fn run(
    system: &mut System<Lynx>,
    inspect: &mut Inspect<Mux>,
    target: Time,
    states: &mut States,
    writer: &mut FieldWriter<'_>,
    pcm: &mut Pcm,
) -> Option<StopReason> {
    let endpoint = states
        .endpoint
        .as_mut()
        .expect("attached Lynx debugger has an endpoint slot");
    match system.run_lynx_stoppable_with_av(
        inspect,
        target,
        &mut states.recovery,
        endpoint,
        writer,
        pcm,
    ) {
        top_core::RunOutcome::Reached(cut) if cut == target => None,
        top_core::RunOutcome::Stopped { cut, stops } => {
            inspect.resume.replace(&stops);
            let mut reason = stopped(cut, target);
            reason.stops = stops
                .into_iter()
                .map(|request| DebugStop {
                    source: match request.source {
                        top_core::SourceId::Master(id) => SourceId(u32::from(id)),
                        _ => SourceId(0),
                    },
                    at: request.at,
                    occurrence: request.occurrence,
                    rule_id: request.rule_id,
                    pending: request.pending,
                    detail: StopDetail::Event {
                        kind: 0,
                        claim: "Lynx bus access",
                    },
                    location: None,
                    activity: None,
                })
                .collect();
            Some(reason)
        }
        _ => Some(stopped(system.cut(), target)),
    }
}
