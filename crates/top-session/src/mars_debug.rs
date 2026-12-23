// SPDX-License-Identifier: MPL-2.0
use crate::NativeSession;
use alloc::{collections::BTreeMap, vec::Vec};
use top_core::{
    Flow, Inspect, Observer, ProbeEvent, Rewind, RuleMatch, S32xMachine, Slot, TableKind,
};
use top_host_api::{
    AddressSpace, DebugCpu, DebugError, DebugStop, LastWriter, ListingLine, Location, Probe,
    Register, Rule, RuleId, RuleSelector, SourceId, StepUnit, StopDetail, StopReason, Time,
};

pub const SH_MASTER: SourceId = SourceId(3);
pub const SH_SLAVE: SourceId = SourceId(4);
pub(crate) const CPUS: [DebugCpu; 2] = [
    DebugCpu {
        source: SH_MASTER,
        name: "SH-2 master",
        space: AddressSpace(3),
        address_digits: 8,
        ram_start: 0x0600_0000,
    },
    DebugCpu {
        source: SH_SLAVE,
        name: "SH-2 slave",
        space: AddressSpace(4),
        address_digits: 8,
        ram_start: 0x0600_0000,
    },
];
pub(crate) fn chip(source: SourceId) -> Result<u8, DebugError> {
    match source {
        SH_MASTER => Ok(3),
        SH_SLAVE => Ok(4),
        _ => Err(DebugError::Unsupported),
    }
}

pub(crate) struct Breakpoints {
    source: fn(u8) -> Option<SourceId>,
    rules: BTreeMap<RuleId, Rule>,
    step: Option<(RuleId, StepUnit)>,
    next: RuleId,
    pub(crate) writers: Option<crate::mdcd::WordWriters>,
}
impl Observer for Breakpoints {
    const ENABLED: bool = true;
    const BUS_PROBES: u8 = top_core::bus_probes::NONE;
    /// The rules here match instruction, instruction-end and handler-entry
    /// probes only. `RULE_EVENTS` is for observers that also fold announced
    /// handlers and batched MD events (`md_announced_handler`, `md_finish`),
    /// and it adds register samples to the MD loops. This observer implements
    /// none of those, on the 32X and on 32X CD alike.
    const RULE_EVENTS: bool = false;
    type Reason = Vec<RuleMatch<StopDetail>>;
    fn event(&mut self, _: u8, _: &top_core::Event) {}
    fn apply(&mut self, storage: u16, effect: &top_core::Apply) {
        if storage == top_core::Storage::CdWordRam as u16
            && let Some(writers) = &mut self.writers
        {
            writers.apply(effect);
        }
    }

    fn probe(&mut self, p: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        let matches = match *p {
            ProbeEvent::Insn { master, pc, .. } => {
                let Some(source) = (self.source)(master) else {
                    return Flow::Continue;
                };
                let pc = if matches!(master, 0 | 7) {
                    pc & 0x00ff_ffff
                } else {
                    pc
                };
                if let Some(writers) = &mut self.writers {
                    writers.pc(source, pc);
                }
                self.rules
                    .iter()
                    .filter(|(_, r)| {
                        r.source == source && r.selector == RuleSelector::Instruction { pc }
                    })
                    .map(|(&id, _)| RuleMatch {
                        rule_id: id,
                        reason: StopDetail::Instruction { pc },
                    })
                    .collect::<Vec<_>>()
            }
            ProbeEvent::InsnEnd { master, .. } | ProbeEvent::HandlerEntry { master, .. } => self
                .step
                .filter(|(_, unit)| {
                    matches!(unit, StepUnit::Instruction { master: src }
                    if Some(*src) == (self.source)(master))
                })
                .map(|(id, unit)| RuleMatch {
                    rule_id: id,
                    reason: StopDetail::Step(unit),
                })
                .into_iter()
                .collect(),
            _ => return Flow::Continue,
        };
        if matches.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(matches)
        }
    }
}
impl Rewind for Breakpoints {
    type Mark = Option<crate::mdcd::WordWriterMark>;

    fn mark(&mut self) -> Self::Mark {
        self.writers.as_ref().map(crate::mdcd::WordWriters::mark)
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        if let Some((writers, mark)) = self.writers.as_mut().zip(mark.as_ref()) {
            writers.rewind(mark);
        }
    }
}

pub(crate) struct MarsDebugger<M: top_state::Stateful> {
    pub(crate) exec: Inspect<Breakpoints>,
    pub(crate) ceiling: Option<Slot<M>>,
}

impl<const PEER: bool> Default for MarsDebugger<S32xMachine<false, true, PEER>> {
    fn default() -> Self {
        Self::new(TableKind::Fast, |id| Some(SourceId(u32::from(id))))
    }
}

impl<M: top_state::Stateful> MarsDebugger<M> {
    pub(crate) fn new(table: TableKind, source: fn(u8) -> Option<SourceId>) -> Self {
        let mut exec = Inspect::trace(
            Breakpoints {
                source,
                rules: BTreeMap::new(),
                step: None,
                next: 0,
                writers: None,
            },
            table,
        );
        exec.stopping = true;
        Self {
            exec,
            ceiling: None,
        }
    }

    pub(crate) fn reset_timeline(&mut self) {
        self.exec.obs.step = None;
        self.exec.obs.writers = None;
        self.exec.invalidate_history();
    }

    pub(crate) fn detach(&mut self) {
        self.reset_timeline();
        self.exec.obs.rules.clear();
    }

    pub(crate) fn armed(&self) -> bool {
        !self.exec.obs.rules.is_empty() || self.step_pending()
    }

    pub(crate) fn step_pending(&self) -> bool {
        self.exec.obs.step.is_some()
    }

    pub(crate) fn finish_field(&mut self, reason: &mut StopReason) {
        if let Some((id, StepUnit::Field)) = self.exec.obs.step {
            let _ = self.clear_rule(id);
            reason.stops.push(crate::debug::field_stop(id, reason.cut));
        }
        reason.step_pending = self.step_pending();
        reason.field_finalized = true;
    }

    pub(crate) fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.exec
            .obs
            .rules
            .iter()
            .map(|(&id, rule)| (id, rule.clone()))
            .collect()
    }

    pub(crate) fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        if !matches!(rule.selector, RuleSelector::Instruction { .. }) {
            return Err(DebugError::Unsupported);
        }
        let obs = &mut self.exec.obs;
        obs.next += 1;
        obs.rules.insert(obs.next, rule);
        Ok(obs.next)
    }

    pub(crate) fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        if !self.exec.obs.rules.contains_key(&id) {
            return Err(DebugError::UnknownRule);
        }
        let next = self.set_rule(rule)?;
        self.clear_rule(id)?;
        Ok(next)
    }

    pub(crate) fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        let exec = &mut self.exec;
        if exec.obs.step.is_some_and(|(step, _)| step == id) {
            exec.obs.step = None;
        } else if exec.obs.rules.remove(&id).is_none() {
            return Err(DebugError::UnknownRule);
        }
        exec.invalidate_rule(id);
        Ok(())
    }

    pub(crate) fn step(&mut self, unit: StepUnit) -> RuleId {
        let exec = &mut self.exec;
        if let Some((old, _)) = exec.obs.step.take() {
            exec.invalidate_rule(old);
        }
        exec.obs.next += 1;
        exec.obs.step = Some((exec.obs.next, unit));
        exec.obs.next
    }

    pub(crate) fn stop(
        &mut self,
        cut: Time,
        target: Time,
        hits: Vec<top_core::StopRequest<StopDetail>>,
    ) -> StopReason {
        self.exec.resume.replace(&hits);
        let mut reason = crate::system::stopped(cut, target);
        self.project_stops(&mut reason, hits);
        reason
    }

    pub(crate) fn project_stops(
        &mut self,
        reason: &mut StopReason,
        hits: Vec<top_core::StopRequest<StopDetail>>,
    ) {
        for hit in hits {
            let top_core::SourceId::Master(id) = hit.source else {
                continue;
            };
            let Some(source) = (self.exec.obs.source)(id) else {
                continue;
            };
            if self.exec.obs.step.is_some_and(|(id, _)| id == hit.rule_id) {
                let _ = self.clear_rule(hit.rule_id);
            }
            let detail = match hit.site {
                top_core::StopSite::HandlerEntry {
                    pc, accepted_at, ..
                } => StopDetail::HandlerEntry { pc, accepted_at },
                _ => hit.reason,
            };
            reason.stops.push(DebugStop {
                source,
                at: hit.at,
                occurrence: hit.occurrence,
                rule_id: hit.rule_id,
                pending: hit.pending,
                detail,
                location: None,
                activity: hit.activity.map(crate::debug::cpu_activity),
            });
        }
        reason.step_pending = self.step_pending();
    }
}

impl<const PEER: bool> Probe for NativeSession<top_core::S32xProfile<false, true, PEER>> {
    fn cpus(&self) -> &[DebugCpu] {
        &CPUS
    }
    fn armed(&self) -> bool {
        self.staging.debugger.armed()
    }
    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.staging.debugger.rules()
    }
    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        if self.has_accelerator() || self.integrity_mode() {
            return Err(DebugError::Refused);
        }
        chip(rule.source)?;
        self.staging.debugger.set_rule(rule)
    }
    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        if self.has_accelerator() || self.integrity_mode() {
            return Err(DebugError::Refused);
        }
        chip(rule.source)?;
        self.staging.debugger.replace_rule(id, rule)
    }
    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        if self.has_accelerator() || self.integrity_mode() {
            return Err(DebugError::Refused);
        }
        self.staging.debugger.clear_rule(id)
    }
    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        if self.has_accelerator() || self.integrity_mode() {
            return Err(DebugError::Refused);
        }
        let StepUnit::Instruction { master } = unit else {
            return Err(DebugError::Unsupported);
        };
        chip(master)?;
        Ok(self.staging.debugger.step(unit))
    }
    fn pause(&mut self) -> Result<Time, DebugError> {
        if self.has_accelerator() || self.integrity_mode() {
            return Err(DebugError::Refused);
        }
        Ok(self.cut())
    }
    fn registers(&self, source: SourceId) -> Result<Vec<Register>, DebugError> {
        if self.has_accelerator() || self.integrity_mode() {
            return Err(DebugError::Refused);
        }
        let chip = usize::from(chip(source)? - 3);
        let view = self.system.inspect_32x();
        let regs = view.sh[chip].regs;
        Ok(sh_registers(
            regs,
            view.sh_private_clocks.map(|clocks| clocks[chip]),
        ))
    }
    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        if self.has_accelerator() || self.integrity_mode() {
            return Err(DebugError::Refused);
        }
        let master = chip(SourceId(space.0))?;
        let start = u32::try_from(address).map_err(|_| DebugError::Unavailable)?;
        let bytes = (0..out.len())
            .map(|i| {
                self.system
                    .debug_sh_byte(master, start.checked_add(u32::try_from(i).ok()?)?)
            })
            .collect::<Option<Vec<_>>>()
            .ok_or(DebugError::Unavailable)?;
        out.copy_from_slice(&bytes);
        Ok(())
    }
    fn location(&self, source: SourceId) -> Result<Location, DebugError> {
        if self.has_accelerator() || self.integrity_mode() {
            return Err(DebugError::Refused);
        }
        let pc = self.system.inspect_32x().sh[usize::from(chip(source)? - 3)]
            .regs
            .pc;
        let bytes = self
            .listing(source, pc, 1)?
            .into_iter()
            .next()
            .map_or_else(Vec::new, |l| l.bytes);
        Ok(Location {
            pc,
            complete: bytes.len() == 2,
            bytes,
            label: None,
        })
    }
    fn listing(
        &self,
        source: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        if self.has_accelerator() || self.integrity_mode() {
            return Err(DebugError::Refused);
        }
        let master = chip(source)?;
        Ok(sh_listing(pc, rows, |address| {
            self.system.debug_sh_byte(master, address)
        }))
    }
    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        if self.has_accelerator() || self.integrity_mode() {
            return Err(DebugError::Refused);
        }
        Err(DebugError::Unsupported)
    }
    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        if self.has_accelerator() || self.integrity_mode() {
            return Err(DebugError::Refused);
        }
        Err(DebugError::Unsupported)
    }
}

pub(crate) fn sh_registers(regs: top_core::Sh2Registers, clock: Option<u64>) -> Vec<Register> {
    let names = [
        "R0", "R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "R9", "R10", "R11", "R12", "R13",
        "R14", "R15",
    ];
    names
        .into_iter()
        .zip(regs.r)
        .chain([
            ("PC", regs.pc),
            ("SR", regs.sr),
            ("PR", regs.pr),
            ("GBR", regs.gbr),
            ("VBR", regs.vbr),
            ("MACH", regs.mach),
            ("MACL", regs.macl),
        ])
        .map(|(name, v)| Register {
            name,
            value: u64::from(v),
            bits: 32,
        })
        .chain(clock.map(|value| Register {
            name: "Local tick",
            value,
            bits: 64,
        }))
        .collect()
}

pub(crate) fn sh_listing(
    pc: u32,
    rows: usize,
    peek: impl Fn(u32) -> Option<u8>,
) -> Vec<ListingLine> {
    (0..rows)
        .map_while(|i| {
            let address = pc.checked_add(u32::try_from(i).ok()?.checked_mul(2)?)?;
            let bytes = [peek(address)?, peek(address.checked_add(1)?)?];
            Some(ListingLine {
                pc: address,
                bytes: bytes.to_vec(),
                text: crate::sh_listing::instruction(address, u16::from_be_bytes(bytes)),
                label: None,
                target: None,
            })
        })
        .collect()
}
