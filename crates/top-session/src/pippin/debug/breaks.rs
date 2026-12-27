// SPDX-License-Identifier: MPL-2.0
//! Host-only breakpoints. A candidate cut may still fail while settling
//! devices. Advance hit counts and consume a step only at the published cut.

use alloc::vec::Vec;

use top_core::pippin::{Machine, observe::History};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, DebugError, DebugStop, PIPPIN_CPU, PIPPIN_INSTRUCTION,
    PIPPIN_PHYSICAL, Rule, RuleAction, RuleHit, RuleHitCategory, RuleId, RuleSelector, RuleStatus,
    StepUnit, StopDetail, StopReason, Time,
};

use super::{check_cpu, check_pc, location, translate};
use crate::system::stopped;

struct Breakpoint {
    id: RuleId,
    rule: Rule,
    status: RuleStatus,
}

impl Breakpoint {
    fn validate(rule: &Rule) -> Result<(), DebugError> {
        check_cpu(rule.source)?;
        match &rule.selector {
            RuleSelector::Instruction { pc } => check_pc(*pc),
            RuleSelector::Access {
                space: AccessSpace::Architectural(PIPPIN_INSTRUCTION | PIPPIN_PHYSICAL),
                addresses,
                kind: AccessKind::Execute,
                lanes: 0,
                phase: AccessPhase::Pre,
                value: None,
                status: None,
                action: RuleAction::Stop,
            } => {
                if addresses.is_empty() || *addresses.end() > u64::from(u32::MAX) {
                    return Err(DebugError::InvalidTarget);
                }
                // Compare the address of the first byte of a fetch.
                if addresses.start().next_multiple_of(4) > *addresses.end() {
                    return Err(DebugError::InvalidTarget);
                }
                Ok(())
            }
            _ => Err(DebugError::Unsupported),
        }
    }

    fn detail(&self, machine: &Machine) -> Option<StopDetail> {
        // Continuing from a stop skips only the rules already reported
        // at this boundary. A branch back to the same PC has a later time.
        if self.status.last.is_some_and(|hit| hit.at == machine.now()) {
            return None;
        }
        let cpu = machine.cpu();
        let pc = cpu.reg.pc;
        match &self.rule.selector {
            RuleSelector::Instruction { pc: at } if *at == pc => {
                Some(StopDetail::Instruction { pc })
            }
            RuleSelector::Access {
                space, addresses, ..
            } => {
                let address = if *space == AccessSpace::Architectural(PIPPIN_PHYSICAL) {
                    translate(cpu, pc, AccessKind::Execute).physical.ok()?
                } else {
                    pc
                };
                let address = u64::from(address);
                addresses.contains(&address).then_some(StopDetail::Access {
                    space: *space,
                    address,
                    kind: AccessKind::Execute,
                    phase: AccessPhase::Pre,
                    lanes: 0,
                    value: None,
                    status: None,
                })
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
struct Step {
    id: RuleId,
    unit: StepUnit,
    start: u64,
}

impl Step {
    fn reached(self, machine: &Machine) -> bool {
        match self.unit {
            StepUnit::Instruction { .. } => machine.clock() > self.start,
            StepUnit::RunTo { pc, .. } => !machine.is_halted() && machine.cpu().reg.pc == pc,
            _ => false,
        }
    }
}

#[derive(Default)]
pub(crate) struct Debugger {
    pub(crate) history: History,
    last_id: RuleId,
    rules: Vec<Breakpoint>,
    step: Option<Step>,
}

impl Debugger {
    pub(crate) fn armed(&self) -> bool {
        self.step.is_some() || !self.rules.is_empty()
    }

    fn next_id(&mut self) -> Result<RuleId, DebugError> {
        self.last_id = self.last_id.checked_add(1).ok_or(DebugError::QueueFull)?;
        Ok(self.last_id)
    }

    pub(super) fn install(
        &mut self,
        replace: Option<RuleId>,
        rule: Rule,
    ) -> Result<RuleId, DebugError> {
        Breakpoint::validate(&rule)?;
        let index = replace.map(|id| self.index(id)).transpose()?;
        let id = self.next_id()?;
        let point = Breakpoint {
            id,
            rule,
            status: RuleStatus::default(),
        };
        if let Some(index) = index {
            self.rules[index] = point;
        } else {
            self.rules.push(point);
        }
        Ok(id)
    }

    fn index(&self, id: RuleId) -> Result<usize, DebugError> {
        self.rules
            .iter()
            .position(|point| point.id == id)
            .ok_or(DebugError::UnknownRule)
    }

    pub(super) fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.rules.iter().map(|p| (p.id, p.rule.clone())).collect()
    }

    pub(super) fn status(&self, id: RuleId) -> Option<RuleStatus> {
        Some(self.rules[self.index(id).ok()?].status)
    }

    pub(super) fn clear(&mut self, id: RuleId) -> Result<(), DebugError> {
        if self.step.is_some_and(|step| step.id == id) {
            self.cancel_step();
        } else {
            self.rules.remove(self.index(id)?);
        }
        Ok(())
    }

    pub(super) fn step(&mut self, unit: StepUnit, machine: &Machine) -> Result<RuleId, DebugError> {
        match unit {
            StepUnit::Instruction { master } => check_cpu(master)?,
            StepUnit::RunTo { master, pc } => {
                check_cpu(master)?;
                check_pc(pc)?;
            }
            _ => return Err(DebugError::Unsupported),
        }
        if machine.is_halted() {
            return Err(DebugError::Unavailable);
        }
        let id = self.next_id()?;
        self.step = Some(Step {
            id,
            unit,
            start: machine.clock(),
        });
        Ok(id)
    }

    pub(crate) fn cancel_step(&mut self) {
        self.step = None;
    }

    pub(crate) fn after_restore(&mut self) {
        self.history.clear();
        self.cancel_step();
        for point in &mut self.rules {
            point.status = RuleStatus::default();
        }
    }

    pub(crate) fn matches(&self, machine: &Machine) -> bool {
        self.step.is_some_and(|step| step.reached(machine))
            || (!machine.is_halted() && self.rules.iter().any(|p| p.detail(machine).is_some()))
    }

    pub(crate) fn finish(&mut self, machine: &Machine, target: Time) -> StopReason {
        let cut = machine.now();
        let mut reason = stopped(cut, target);
        let location = location(machine);
        let mut report = |rule_id, occurrence, detail| {
            reason.stops.push(DebugStop {
                source: PIPPIN_CPU,
                at: cut,
                occurrence,
                rule_id,
                pending: !matches!(detail, StopDetail::Step(_)),
                detail,
                location: Some(location.clone()),
                activity: None,
            });
        };
        if let Some(step) = self.step.filter(|step| step.reached(machine)) {
            report(step.id, 1, StopDetail::Step(step.unit));
            self.cancel_step();
        }
        if !machine.is_halted() {
            for point in &mut self.rules {
                if let Some(detail) = point.detail(machine) {
                    let status = &mut point.status;
                    status.matches = status.matches.saturating_add(1);
                    status.actions = status.matches;
                    status.last = Some(RuleHit {
                        rule_id: point.id,
                        source: 0,
                        at: cut,
                        occurrence: status.matches,
                        category: RuleHitCategory::Stop,
                    });
                    report(point.id, status.matches, detail);
                }
            }
        }
        reason.step_pending = self.step.is_some();
        reason
    }
}
