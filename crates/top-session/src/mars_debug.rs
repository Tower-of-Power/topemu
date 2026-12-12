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
const CPUS: [DebugCpu; 2] = [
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
fn chip(source: SourceId) -> Result<u8, DebugError> {
    match source {
        SH_MASTER => Ok(3),
        SH_SLAVE => Ok(4),
        _ => Err(DebugError::Unsupported),
    }
}

#[derive(Default)]
pub(crate) struct Breakpoints {
    rules: BTreeMap<RuleId, Rule>,
    step: Option<(RuleId, SourceId)>,
    next: RuleId,
}
impl Observer for Breakpoints {
    const ENABLED: bool = true;
    const RULE_EVENTS: bool = true;
    type Reason = Vec<RuleMatch<StopDetail>>;
    fn event(&mut self, _: u8, _: &top_core::Event) {}
    fn apply(&mut self, _: u16, _: &top_core::Apply) {}
    fn probe(&mut self, p: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        if resumed {
            return Flow::Continue;
        }
        let matches = match *p {
            ProbeEvent::Insn { master, pc, .. } => self
                .rules
                .iter()
                .filter(|(_, r)| {
                    r.source.0 == u32::from(master)
                        && r.selector == RuleSelector::Instruction { pc }
                })
                .map(|(&id, _)| RuleMatch {
                    rule_id: id,
                    reason: StopDetail::Instruction { pc },
                })
                .collect::<Vec<_>>(),
            ProbeEvent::InsnEnd { master, .. } => self
                .step
                .filter(|(_, src)| src.0 == u32::from(master))
                .map(|(id, master)| RuleMatch {
                    rule_id: id,
                    reason: StopDetail::Step(StepUnit::Instruction { master }),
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
    type Mark = ();
    fn mark(&mut self) {}
    fn rewind(&mut self, (): &()) {}
}
pub(crate) struct MarsDebugger<const PEER: bool> {
    pub(crate) exec: Inspect<Breakpoints>,
    pub(crate) ceiling: Option<Slot<S32xMachine<false, true, PEER>>>,
}
impl<const PEER: bool> Default for MarsDebugger<PEER> {
    fn default() -> Self {
        let mut exec = Inspect::trace(Breakpoints::default(), TableKind::Fast);
        exec.stopping = true;
        Self {
            exec,
            ceiling: None,
        }
    }
}
impl<const PEER: bool> MarsDebugger<PEER> {
    pub(crate) fn reset_timeline(&mut self) {
        self.exec.obs.step = None;
        self.exec.invalidate_history();
    }

    pub(crate) fn armed(&self) -> bool {
        !self.exec.obs.rules.is_empty() || self.exec.obs.step.is_some()
    }
    pub(crate) fn stop(
        &mut self,
        cut: Time,
        target: Time,
        hits: Vec<top_core::StopRequest<StopDetail>>,
    ) -> StopReason {
        let mut reason = crate::system::stopped(cut, target);
        self.exec.resume.replace(&hits);
        for hit in hits {
            let top_core::SourceId::Master(id) = hit.source else {
                continue;
            };
            if self.exec.obs.step.is_some_and(|(id, _)| id == hit.rule_id) {
                self.exec.obs.step = None;
                self.exec.invalidate_rule(hit.rule_id);
            }
            reason.stops.push(DebugStop {
                source: SourceId(u32::from(id)),
                at: hit.at,
                occurrence: hit.occurrence,
                rule_id: hit.rule_id,
                pending: hit.pending,
                detail: hit.reason,
                location: None,
                activity: None,
            });
        }
        reason.step_pending = self.exec.obs.step.is_some();
        reason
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
        self.staging
            .debugger
            .exec
            .obs
            .rules
            .iter()
            .map(|(&id, r)| (id, r.clone()))
            .collect()
    }
    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        if self.integrity_mode() {
            return Err(DebugError::Refused);
        }
        chip(rule.source)?;
        if !matches!(rule.selector, RuleSelector::Instruction { .. }) {
            return Err(DebugError::Unsupported);
        }
        let obs = &mut self.staging.debugger.exec.obs;
        obs.next += 1;
        obs.rules.insert(obs.next, rule);
        Ok(obs.next)
    }
    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        if !self.staging.debugger.exec.obs.rules.contains_key(&id) {
            return Err(DebugError::UnknownRule);
        }
        let next = self.set_rule(rule)?;
        self.clear_rule(id)?;
        Ok(next)
    }
    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        let exec = &mut self.staging.debugger.exec;
        if exec.obs.step.is_some_and(|(n, _)| n == id) {
            exec.obs.step = None;
        } else if exec.obs.rules.remove(&id).is_none() {
            return Err(DebugError::UnknownRule);
        }
        exec.invalidate_rule(id);
        Ok(())
    }
    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        if self.integrity_mode() {
            return Err(DebugError::Refused);
        }
        let StepUnit::Instruction { master } = unit else {
            return Err(DebugError::Unsupported);
        };
        chip(master)?;
        let exec = &mut self.staging.debugger.exec;
        if let Some((old, _)) = exec.obs.step.take() {
            exec.invalidate_rule(old);
        }
        exec.obs.next += 1;
        exec.obs.step = Some((exec.obs.next, master));
        Ok(exec.obs.next)
    }
    fn pause(&mut self) -> Result<Time, DebugError> {
        Ok(self.cut())
    }
    fn registers(&self, source: SourceId) -> Result<Vec<Register>, DebugError> {
        let chip = usize::from(chip(source)? - 3);
        let view = self.system.inspect_32x();
        let regs = view.sh[chip].regs;
        let names = [
            "R0", "R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "R9", "R10", "R11", "R12", "R13",
            "R14", "R15",
        ];
        Ok(names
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
            .chain(view.sh_private_clocks.map(|clocks| Register {
                name: "Local tick",
                value: clocks[chip],
                bits: 64,
            }))
            .collect())
    }
    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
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
        let master = chip(source)?;
        Ok((0..rows)
            .map_while(|i| {
                let address = pc.checked_add(u32::try_from(i).ok()?.checked_mul(2)?)?;
                let bytes = [
                    self.system.debug_sh_byte(master, address)?,
                    self.system.debug_sh_byte(master, address.checked_add(1)?)?,
                ];
                Some(ListingLine {
                    pc: address,
                    bytes: bytes.to_vec(),
                    text: crate::sh_listing::instruction(address, u16::from_be_bytes(bytes)),
                    label: None,
                    target: None,
                })
            })
            .collect())
    }
    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}
