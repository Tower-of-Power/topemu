// SPDX-License-Identifier: MPL-2.0
//! Shared typed ARM, physical bus, and stopped-cut debugger facade (ADR-0034).

use alloc::{collections::VecDeque, vec::Vec};
use top_core::{
    CycleKind, ProbeEvent,
    gba::{
        GbaCut, GbaDebugView, GbaDebugWrite, GbaEvent, GbaGrant, GbaProbeSink, GbaRegion,
        GbaSnapshot, GbaStop, GbaWriter, MutationError, PeekError, Size,
    },
};

use super::{GbaRunError, GbaSession};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbaDebugRule {
    Pc(u32),
    Retire,
    ArmAccess {
        address: u32,
        kind: CycleKind,
        completion: bool,
    },
    Beat {
        address: u32,
        writer: GbaWriter,
        completion: bool,
    },
}

impl GbaDebugRule {
    fn matches(self, event: GbaEvent) -> bool {
        match (self, event) {
            (
                Self::Pc(wanted),
                GbaEvent::Arm {
                    event: ProbeEvent::Insn { pc, .. },
                    ..
                },
            ) => wanted == pc,
            (Self::Retire, GbaEvent::Retired { .. }) => true,
            (
                Self::ArmAccess {
                    address,
                    kind,
                    completion: false,
                },
                GbaEvent::Arm {
                    event:
                        ProbeEvent::Before {
                            addr, kind: actual, ..
                        },
                    ..
                },
            )
            | (
                Self::ArmAccess {
                    address,
                    kind,
                    completion: true,
                },
                GbaEvent::Arm {
                    event:
                        ProbeEvent::After {
                            addr, kind: actual, ..
                        },
                    ..
                },
            ) => address == addr && kind == actual,
            (
                Self::Beat {
                    address,
                    writer,
                    completion: false,
                },
                GbaEvent::BeforeBeat(beat),
            )
            | (
                Self::Beat {
                    address,
                    writer,
                    completion: true,
                },
                GbaEvent::Beat(beat),
            ) => address == beat.address && writer == beat.writer,
            _ => false,
        }
    }
}

/// One observer for all debugger clients. The trace is an opt-in bounded
/// history of accepted observations. Discovery never changes that history.
#[derive(Default)]
pub struct GbaDebugMux {
    rules: Vec<GbaDebugRule>,
    revision: u64,
    trace: VecDeque<GbaEvent>,
    trace_limit: usize,
    step: bool,
    last_stop: Option<GbaStop>,
}

impl GbaDebugMux {
    pub fn set_rules(&mut self, rules: Vec<GbaDebugRule>) {
        self.rules = rules;
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn set_trace_limit(&mut self, limit: usize) {
        self.trace_limit = limit;
        while self.trace.len() > limit {
            self.trace.pop_front();
        }
    }

    pub fn step_instruction(&mut self) {
        self.step = true;
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn drain_trace(&mut self) -> impl Iterator<Item = GbaEvent> + '_ {
        self.trace.drain(..)
    }

    #[must_use]
    pub const fn last_stop(&self) -> Option<&GbaStop> {
        self.last_stop.as_ref()
    }

    pub(super) fn clear_history(&mut self) {
        self.trace.clear();
        self.last_stop = None;
        self.step = false;
    }
}

impl GbaProbeSink for GbaDebugMux {
    fn rules_revision(&self) -> u64 {
        self.revision
    }

    fn should_stop(&mut self, event: GbaEvent) -> bool {
        (self.step && matches!(event, GbaEvent::Retired { .. }))
            || self.rules.iter().any(|rule| rule.matches(event))
    }

    fn committed(&mut self, event: GbaEvent) {
        if self.trace_limit == 0 {
            return;
        }
        if self.trace.len() == self.trace_limit {
            self.trace.pop_front();
        }
        self.trace.push_back(event);
    }
}

impl GbaSession {
    /// Enable Exact observation through the shared multiplexer.
    ///
    /// # Errors
    /// Refuses restricted or movie-controlled sessions.
    pub fn debugger(&mut self) -> Result<&mut GbaDebugMux, top_host_api::EventError> {
        self.gate.check()?;
        if self.recording.is_some() || self.replay.is_some() {
            return Err(top_host_api::EventError::Refused);
        }
        self.inspected = true;
        Ok(self.debugger.get_or_insert_with(GbaDebugMux::default))
    }

    pub fn detach_debugger(&mut self) {
        self.debugger = None;
        self.debug_state = None;
    }

    #[must_use]
    pub fn debug_cpu(&self) -> GbaSnapshot {
        self.system.gba_cpu()
    }

    #[must_use]
    pub fn debug_pending_grant(&self) -> Option<GbaGrant> {
        self.system.gba_pending_grant()
    }

    #[must_use]
    pub fn debug_view(&self, region: GbaRegion) -> GbaDebugView<'_> {
        self.system.debug_view(region)
    }

    /// # Errors
    /// The sample must name the current cut.
    pub fn debug_peek(&self, at: GbaCut, address: u32, size: Size) -> Result<u32, PeekError> {
        self.system.debug_peek(at, address, size)
    }

    /// # Errors
    /// Writes require an admitted stopped cut and an open integrity gate.
    pub fn debug_write(&mut self, at: GbaCut, write: GbaDebugWrite) -> Result<(), MutationError> {
        self.gate.check().map_err(|_| MutationError::NoAdmission)?;
        if self.debugger.is_none() || self.recording.is_some() || self.replay.is_some() {
            return Err(MutationError::NoAdmission);
        }
        self.system.debug_write(at, write)?;
        self.gate.record_outside_write();
        Ok(())
    }

    /// # Errors
    /// The target cannot precede the current cut.
    pub(super) fn run_debug(&mut self, target: GbaCut) -> Result<&GbaStop, GbaRunError> {
        let field = *self
            .capture
            .field
            .get_or_insert_with(|| self.system.gba_field());
        let Some(mux) = &mut self.debugger else {
            return Err(GbaRunError::PastCut);
        };
        let state = self
            .debug_state
            .get_or_insert_with(|| self.system.gba_run_state());
        let mut sink = self.capture.sink();
        let stop = self
            .system
            .run_gba_field_stoppable(field, target, state, &mut sink, mux)?;
        if stop
            .reasons
            .iter()
            .any(|event| matches!(event, GbaEvent::Retired { .. }))
        {
            mux.step = false;
        }
        Ok(mux.last_stop.insert(stop))
    }
}
