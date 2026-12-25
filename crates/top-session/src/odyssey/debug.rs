// SPDX-License-Identifier: MPL-2.0
//! The debugger probe. The console has no processor and no memory, so there
//! are signals to look at and two steps:
//!
//! - **Line** evaluates one line and stops where it ends. From a cut inside a
//!   line, which a field edge of the free profile gives, it first finishes
//!   that line.
//! - **Field** stops at the next vertical edge.

use alloc::vec::Vec;

use top_core::odyssey::LINE_STEPPER;
use top_host_api::{
    AddressSpace, DebugError, DebugStop, LastWriter, OdysseyProbeExt, OdysseySignalView, Probe,
    Register, Rule, RuleId, SourceId, StepUnit, StopDetail, StopReason, Time,
};

use super::{OdysseySession, signal_view};
use crate::system::stopped;

/// An armed step and the tick where it ends.
#[derive(Clone, Copy)]
pub(super) struct Step {
    id: RuleId,
    unit: StepUnit,
    pub(super) at: Time,
}

impl Step {
    pub(super) fn stop(self, field_target: Time) -> StopReason {
        let mut reason = stopped(self.at, field_target);
        reason.stops.push(DebugStop {
            source: SourceId(u32::from(LINE_STEPPER)),
            at: self.at,
            occurrence: 0,
            rule_id: self.id,
            pending: false,
            detail: StopDetail::Step(self.unit),
            location: None,
            activity: None,
        });
        reason
    }
}

impl Probe for OdysseySession {
    fn odyssey_ext(&self) -> Option<&dyn OdysseyProbeExt> {
        Some(self)
    }

    fn odyssey_ext_mut(&mut self) -> Option<&mut dyn OdysseyProbeExt> {
        Some(self)
    }

    fn field(&self) -> Option<top_host_api::Field<'_>> {
        self.capture.field()
    }

    fn armed(&self) -> bool {
        self.step.is_some()
    }

    fn set_rule(&mut self, _: Rule) -> Result<RuleId, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.step
            .take_if(|step| step.id == id)
            .map(|_| ())
            .ok_or(DebugError::UnknownRule)
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        let at = match unit {
            StepUnit::Line => {
                let board = self.system.machine().board();
                Time::md(board.beam.line_start + board.timing.line_ticks)
            }
            StepUnit::Field => self.field_target().ok_or(DebugError::Unavailable)?.target,
            _ => return Err(DebugError::Unsupported),
        };
        let id = self.next_rule;
        self.next_rule += 1;
        self.step = Some(Step { id, unit, at });
        Ok(id)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.step = None;
        Ok(self.cut())
    }

    fn peek(&self, _: AddressSpace, _: u64, _: &mut [u8]) -> Result<(), DebugError> {
        Err(DebugError::InvalidTarget)
    }

    fn registers(&self, _: SourceId) -> Result<Vec<Register>, DebugError> {
        Err(DebugError::InvalidTarget)
    }

    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::InvalidTarget)
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::InvalidTarget)
    }
}

impl OdysseyProbeExt for OdysseySession {
    fn odyssey_signals(&self) -> Result<OdysseySignalView, DebugError> {
        Ok(signal_view(self.system.machine()))
    }
}
