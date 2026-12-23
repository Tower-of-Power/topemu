// SPDX-License-Identifier: MPL-2.0
//! Phase-ordered rules on logical, physical and MPR page coordinates.

use alloc::{
    boxed::Box,
    collections::{BTreeMap, VecDeque},
    vec::Vec,
};

use top_core::{
    Apply, CycleKind, Event, Flow, Observer, ProbeEvent, Rewind, RuleMatch, Time,
    pce::{
        PceAccessSample, PceAddress, PceBankAddress, PceCaptureDetail, PceCpuSample, PceFact,
        PceObservation, PceResolvedAddress, StorageByte, TransferPhase, VideoOwner, cpu_translate,
    },
};
use top_host_api::{
    AccessFilter, AccessKind, AccessPhase, AccessSpace, AppliedWrite, DebugError, PCE_CPU_SOURCE,
    PCE_LOGICAL_SPACE, PCE_MPR_SPACE, PCE_PHYSICAL_SPACE, PceCodeAddress, Rule, RuleAction,
    RuleHit, RuleHitCategory, RuleId, RuleOptions, RuleSelector, RuleStatus, RuleTrigger, SourceId,
    StepUnit, StopDetail, WriterOrigin,
};
use top_probe::{
    expression::{
        Unavailable,
        pce::{PceExpression, PceExpressionContext},
    },
    symbols::pce::{PceSymbols, StorageAddress},
};

use super::super::video_debug::RasterCapture;
use super::timing::Timing;
use crate::debug::{pce_code::PceCode, pce_events::EventCapture};

pub(super) struct RuleEntry {
    pub rule: Rule,
    pub status: RuleStatus,
    filter: Filter,
    options: RuleOptions,
    condition: Option<PceExpression>,
}

enum Filter {
    Instruction(PceCodeAddress),
    Source(Vec<u32>),
    Access(AccessFilter),
}

impl RuleEntry {
    pub(super) fn compile(mut rule: Rule, symbols: &PceSymbols) -> Result<Self, DebugError> {
        if rule.source != PCE_CPU_SOURCE {
            return Err(DebugError::InvalidTarget);
        }
        let (filter, options) = match &mut rule.selector {
            RuleSelector::Instruction { pc }
            | RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(pc),
                ..
            } => {
                let address = PceCodeAddress::from_pc(*pc).ok_or(DebugError::InvalidTarget)?;
                let options = match &rule.selector {
                    RuleSelector::Conditional { options, .. } => options.clone(),
                    _ => RuleOptions::default(),
                };
                (Filter::Instruction(address), options)
            }
            RuleSelector::SourceLine {
                file,
                line,
                bound_line,
            } => {
                let pcs = crate::debug::source::bind(symbols.source(), file, *line, bound_line)?;
                (Filter::Source(pcs), RuleOptions::default())
            }
            RuleSelector::Access {
                space,
                addresses,
                kind,
                lanes,
                phase,
                value,
                status,
                action,
            } => (
                Filter::Access(AccessFilter {
                    space: *space,
                    addresses: addresses.clone(),
                    kind: *kind,
                    lanes: *lanes,
                    phase: *phase,
                    value: *value,
                    status: *status,
                }),
                RuleOptions {
                    action: *action,
                    ..RuleOptions::default()
                },
            ),
            RuleSelector::ConditionalAccess { access, options } => {
                (Filter::Access(access.clone()), options.clone())
            }
            _ => return Err(DebugError::Unsupported),
        };
        if let Filter::Access(access) = &filter {
            let max = match access.space {
                AccessSpace::Architectural(PCE_LOGICAL_SPACE) => 0xffff,
                AccessSpace::Architectural(PCE_PHYSICAL_SPACE) => 0x1f_ffff,
                AccessSpace::Architectural(PCE_MPR_SPACE) => 7,
                _ => return Err(DebugError::Unsupported),
            };
            if access.addresses.is_empty()
                || *access.addresses.end() > max
                || access.lanes > 1
                || access.value.is_some_and(|value| value > 0xff)
                || access
                    .status
                    .is_some_and(|status| status != 0 && status != 2)
            {
                return Err(DebugError::InvalidTarget);
            }
            if access.kind == AccessKind::Execute && access.status.is_some()
                || access.phase == AccessPhase::Pre
                    && (access.status.is_some()
                        || access.kind == AccessKind::Read && access.value.is_some())
            {
                return Err(DebugError::Unsupported);
            }
        }
        let condition = options
            .condition
            .as_deref()
            .map(PceExpression::compile)
            .transpose()
            .map_err(|error| DebugError::InvalidCondition {
                offset: error.offset,
            })?;
        Ok(Self {
            rule,
            status: RuleStatus::default(),
            filter,
            options,
            condition,
        })
    }

    fn detail(&self, sample: Sample, rom: Option<u32>) -> Option<StopDetail> {
        let PceAddress::Mapped { logical, physical } = sample.address else {
            return None;
        };
        match &self.filter {
            Filter::Instruction(address) if sample.kind == AccessKind::Execute => {
                let pc = address.pc();
                let matched = match *address {
                    PceCodeAddress::Logical(wanted) => logical == wanted,
                    PceCodeAddress::Physical(wanted) => physical == wanted.physical(),
                    PceCodeAddress::Rom(wanted) => rom == Some(wanted),
                };
                matched.then_some(StopDetail::Instruction { pc })
            }
            Filter::Source(pcs) if sample.kind == AccessKind::Execute => {
                let physical =
                    PceCodeAddress::Physical(PceBankAddress::from_physical(physical)?).pc();
                let pc = [
                    rom.map(|offset| PceCodeAddress::Rom(offset).pc()),
                    Some(physical),
                    Some(u32::from(logical)),
                ]
                .into_iter()
                .flatten()
                .find(|pc| pcs.contains(pc))?;
                Some(StopDetail::Instruction { pc })
            }
            Filter::Access(access) if access.kind == sample.kind => {
                let address = match access.space {
                    AccessSpace::Architectural(PCE_LOGICAL_SPACE) => u64::from(logical),
                    AccessSpace::Architectural(PCE_PHYSICAL_SPACE) => u64::from(physical),
                    AccessSpace::Architectural(PCE_MPR_SPACE) => u64::from(logical >> 13),
                    _ => return None,
                };
                let value = sample.data.map(u64::from);
                let status = sample.status;
                if !access.addresses.contains(&address)
                    || sample.kind != AccessKind::Execute && access.phase != sample.phase
                    || access.value.is_some_and(|wanted| value != Some(wanted))
                    || access.status.is_some_and(|wanted| status != Some(wanted))
                {
                    return None;
                }
                Some(StopDetail::Access {
                    space: access.space,
                    address,
                    kind: sample.kind,
                    phase: access.phase,
                    lanes: 1,
                    value,
                    status,
                })
            }
            _ => None,
        }
    }

    fn transition(
        &self,
        sample: Sample,
        rom: Option<u32>,
        cpu: PceCpuSample,
        peek: &dyn Fn(bool, u32) -> Option<u8>,
    ) -> Option<(RuleStatus, Option<RuleHitCategory>, StopDetail)> {
        if self.status.disabled {
            return None;
        }
        let detail = self.detail(sample, rom)?;
        let mut status = self.status;
        if let Some(condition) = &self.condition {
            let context = PceExpressionContext {
                cpu,
                tick: sample.at,
                address: sample.address,
                data: sample.data,
                status: sample.status,
                peek,
            };
            match condition.evaluate(context) {
                Ok(0) => return None,
                Ok(_) => {}
                Err(error) => {
                    status.unavailable = status.unavailable.saturating_add(1);
                    status.disabled = true;
                    let reason = match error.reason {
                        Unavailable::DivisionByZero => "division by zero",
                        Unavailable::ByteBudget => "peek byte budget",
                        _ => "operand unavailable",
                    };
                    return Some((
                        status,
                        Some(RuleHitCategory::Unavailable {
                            offset: error.offset,
                            reason,
                        }),
                        detail,
                    ));
                }
            }
        }
        status.matches = status.matches.saturating_add(1);
        let every = self.options.every.map_or(1, |n| u64::from(n.get()));
        if status.matches % every != 0 {
            return Some((status, None, detail));
        }
        status.actions = status.actions.saturating_add(1);
        status.disabled = self.options.once;
        let category = match self.options.action {
            RuleAction::Stop => RuleHitCategory::Stop,
            RuleAction::Mark => RuleHitCategory::Mark,
        };
        Some((status, Some(category), detail))
    }
}

#[derive(Clone, Copy)]
struct Sample {
    at: u64,
    address: PceAddress,
    kind: AccessKind,
    phase: AccessPhase,
    data: Option<u8>,
    status: Option<u32>,
}

impl Sample {
    fn new(event: ProbeEvent, cpu: PceCpuSample, access: Option<PceAccessSample>) -> Option<Self> {
        let (at, kind, phase) = match event {
            ProbeEvent::Insn { at, .. } => {
                return Some(Self {
                    at,
                    address: PceAddress::Mapped {
                        logical: cpu.pc,
                        physical: cpu_translate(&cpu.mpr, cpu.pc),
                    },
                    kind: AccessKind::Execute,
                    phase: AccessPhase::Pre,
                    data: None,
                    status: None,
                });
            }
            ProbeEvent::Before { at, kind, .. } => (at, kind, AccessPhase::Pre),
            ProbeEvent::AfterWithStatus { at, kind, .. } => (at, kind, AccessPhase::Post),
            _ => return None,
        };
        if kind == CycleKind::Fetch {
            return None;
        }
        let access = access?;
        Some(Self {
            at,
            address: access.address,
            kind: if kind.is_write() {
                AccessKind::Write
            } else {
                AccessKind::Read
            },
            phase,
            data: access.data,
            status: access.status.map(|status| status as u32),
        })
    }
}

#[derive(Clone, Copy)]
pub(super) enum StepTarget {
    Next,
    Address(PceCodeAddress),
    Source(u32),
    Over { pc: u16, stack: u8 },
    Out { stack: u8 },
    Line,
    Field,
}

#[derive(Clone, Copy)]
pub(super) struct Step {
    pub id: RuleId,
    pub unit: StepUnit,
    pub target: StepTarget,
    pub start: u64,
}

impl Step {
    fn instruction(
        self,
        at: u64,
        cpu: PceCpuSample,
        opcode: Option<u8>,
        rom: Option<u32>,
        symbols: &PceSymbols,
    ) -> bool {
        if at <= self.start {
            return false;
        }
        match self.target {
            StepTarget::Next => true,
            StepTarget::Address(PceCodeAddress::Logical(wanted)) => cpu.pc == wanted,
            StepTarget::Address(PceCodeAddress::Physical(wanted)) => {
                cpu_translate(&cpu.mpr, cpu.pc) == wanted.physical()
            }
            StepTarget::Address(PceCodeAddress::Rom(wanted)) => rom == Some(wanted),
            StepTarget::Source(start) => {
                let physical = PceBankAddress::from_physical(cpu_translate(&cpu.mpr, cpu.pc));
                let next = super::symbols::source_coordinate(symbols, cpu.pc, physical, rom);
                next.is_some_and(|next| {
                    symbols.source().line_for(next) != symbols.source().line_for(start)
                })
            }
            StepTarget::Over { pc, stack } => cpu.pc == pc && cpu.s == stack,
            StepTarget::Out { stack } => {
                matches!(opcode, Some(0x40 | 0x60))
                    && (1..=127).contains(&cpu.s.wrapping_sub(stack))
            }
            StepTarget::Line | StepTarget::Field => false,
        }
    }
}

#[derive(Clone, Copy)]
struct Transition {
    id: RuleId,
    status: RuleStatus,
    category: Option<RuleHitCategory>,
    detail: StopDetail,
}

#[derive(Default)]
pub(super) struct Watch {
    pub rules: BTreeMap<RuleId, RuleEntry>,
    pub step: Option<Step>,
    pub writers: Option<Writers>,
    pub symbols: alloc::sync::Arc<PceSymbols>,
    pub rom_store: Option<top_core::MemId>,
    pub console: Option<super::console::Console>,
    pub timing: Option<Box<Timing>>,
    pub code: Option<Box<PceCode>>,
    /// The raster log while it records (#597).
    pub raster: RasterCapture,
    /// The line × dot event capture (#603).
    pub events: EventCapture,
    pub capture_only: bool,
    pub hits: VecDeque<RuleHit>,
    transitions: Vec<Transition>,
    next_fetch: Option<Fetch>,
    fetch: Option<Fetch>,
    step_hit: bool,
    changes: Vec<(RuleId, RuleStatus)>,
    hit_journal: Vec<RuleHit>,
    writer_journal: Vec<(StorageByte, RecordedWrite)>,
    reported: Vec<(ProbeEvent, RuleId)>,
}

#[derive(Clone, Copy)]
pub(super) struct Fetch {
    address: PceResolvedAddress,
    opcode: Option<u8>,
}

#[derive(Clone, Copy)]
struct RecordedWrite {
    write: AppliedWrite,
    instruction: Option<PceResolvedAddress>,
}

pub(super) struct Writers {
    pub from: Time,
    pub through: Time,
    bytes: BTreeMap<StorageAddress, RecordedWrite>,
}

impl Writers {
    pub(super) fn new(cut: Time) -> Self {
        Self {
            from: cut,
            through: cut,
            bytes: BTreeMap::new(),
        }
    }

    pub(super) fn query(&self, storage: StorageByte) -> top_host_api::LastWriter {
        self.bytes.get(&StorageAddress::from(storage)).map_or(
            top_host_api::LastWriter::UnknownBeforeCoverage {
                from: self.from,
                through: self.through,
            },
            |record| top_host_api::LastWriter::Covered {
                from: self.from,
                through: self.through,
                write: record.write,
            },
        )
    }

    pub(super) fn instruction(&self, storage: StorageByte) -> Option<PceResolvedAddress> {
        self.bytes.get(&StorageAddress::from(storage))?.instruction
    }

    pub(super) fn record(&mut self, storage: StorageByte, write: AppliedWrite) {
        self.insert(
            storage,
            RecordedWrite {
                write,
                instruction: None,
            },
        );
    }

    fn insert(&mut self, storage: StorageByte, write: RecordedWrite) {
        self.bytes.insert(StorageAddress::from(storage), write);
    }
}

impl Watch {
    pub(super) fn new(rom_store: Option<top_core::MemId>) -> Self {
        Self {
            rom_store,
            ..Self::default()
        }
    }

    pub(super) fn retained(&mut self, cut: Time) {
        self.capture_retained(cut);
        self.changes.clear();
        if let Some(console) = &mut self.console {
            console.retain();
        }
        for hit in self.hit_journal.drain(..) {
            if self.hits.len() == 128 {
                self.hits.pop_front();
            }
            self.hits.push_back(hit);
        }
        if let Some(writers) = &mut self.writers {
            writers.through = cut;
            for (storage, write) in self.writer_journal.drain(..) {
                writers.insert(storage, write);
            }
        }
        self.reported
            .retain(|(event, _)| event_edge(*event) >= cut.edge);
    }

    pub(super) fn report_pending(
        &mut self,
        event: ProbeEvent,
        id: RuleId,
        at: Time,
        occurrence: u64,
    ) {
        let Some(rule) = self.rules.get(&id) else {
            return;
        };
        let mut status = rule.status;
        status.matches = status.matches.saturating_add(1);
        status.actions = status.actions.saturating_add(1);
        status.disabled = rule.options.once;
        self.change_status(id, status, Some(RuleHitCategory::Stop), at, occurrence);
        self.reported.push((event, id));
    }

    pub(super) fn restart(&mut self, cut: Time) {
        self.step = None;
        self.capture_gap();
        self.raster.clear();
        self.events.clear();
        self.reported.clear();
        self.changes.clear();
        self.hits.clear();
        self.hit_journal.clear();
        for rule in self.rules.values_mut() {
            rule.status = RuleStatus::default();
        }
        if let Some(console) = &mut self.console {
            console.clear();
        }
        self.fetch = None;
        if self.writers.is_some() {
            self.writers = Some(Writers::new(cut));
        }
    }

    pub(super) fn capture_retained(&mut self, cut: Time) {
        if let Some(code) = &mut self.code {
            code.retained(cut);
        }
    }

    pub(super) fn capture_gap(&mut self) {
        if let Some(code) = &mut self.code
            && code.active()
        {
            code.gap();
        }
        if let Some(timing) = &mut self.timing
            && timing.recording
        {
            timing.gap();
        }
    }

    pub(super) fn forget_fetch(&mut self) {
        self.fetch = None;
    }

    fn change_status(
        &mut self,
        id: RuleId,
        mut status: RuleStatus,
        category: Option<RuleHitCategory>,
        at: Time,
        occurrence: u64,
    ) {
        let rule = self.rules.get_mut(&id).expect("an installed rule");
        self.changes.push((id, rule.status));
        if let Some(category) = category {
            let hit = RuleHit {
                rule_id: id,
                source: 0,
                at,
                occurrence,
                category,
            };
            status.last = Some(hit);
            self.hit_journal.push(hit);
        }
        rule.status = status;
    }
}

impl Observer for Watch {
    type Reason = Vec<RuleMatch<StopDetail>>;
    const ENABLED: bool = true;
    const PCE_DEBUG: bool = true;
    const PCE_CAPTURE: bool = true;

    fn wants_pce_capture(&self) -> bool {
        self.timing.as_ref().is_some_and(|timing| timing.recording)
            || self.code.as_ref().is_some_and(|code| code.active())
            || self.raster.recording()
            || self.events.recording()
    }

    fn wants_pce_detail(&self, detail: PceCaptureDetail) -> bool {
        let timing = self.timing.as_ref().is_some_and(|timing| timing.recording);
        match detail {
            PceCaptureDetail::Timing => timing,
            PceCaptureDetail::Instruction => {
                timing
                    || self.events.recording()
                    || self
                        .code
                        .as_ref()
                        .is_some_and(|code| code.needs_instructions())
            }
            PceCaptureDetail::ActivePalette => {
                self.code.as_ref().is_some_and(|code| code.finding_faults())
            }
        }
    }

    fn pce_capture(&mut self, _: u8, observation: PceObservation) {
        self.raster.observe(observation);
        self.events.observe(observation);
        if let Some(code) = &mut self.code
            && code.active()
        {
            code.observe(observation);
        }
        if let Some(timing) = &mut self.timing
            && timing.recording
        {
            timing.observe(observation);
        }
    }

    fn wants_pce_instruction_storage(&self) -> bool {
        if self.capture_only {
            return false;
        }
        self.step.is_some_and(|step| {
            matches!(
                step.target,
                StepTarget::Source(_) | StepTarget::Address(PceCodeAddress::Rom(_))
            )
        }) || self.rules.values().any(|rule| {
            !rule.status.disabled
                && matches!(
                    rule.filter,
                    Filter::Source(_) | Filter::Instruction(PceCodeAddress::Rom(_))
                )
        })
    }

    fn pce_debug(
        &mut self,
        event: &ProbeEvent,
        cpu: PceCpuSample,
        access: Option<PceAccessSample>,
        peek: &dyn Fn(bool, u32) -> Option<u8>,
    ) {
        if self.capture_only {
            return;
        }
        self.transitions.clear();
        self.next_fetch = None;
        self.step_hit = false;
        if let ProbeEvent::AfterWithStatus {
            kind: CycleKind::Fetch,
            ..
        } = event
            && let Some(PceAccessSample {
                address: PceAddress::Mapped { logical, physical },
                data,
                storage,
                ..
            }) = access
            && let Some(physical) = PceBankAddress::from_physical(physical)
        {
            self.next_fetch = Some(Fetch {
                address: PceResolvedAddress {
                    logical,
                    page: logical.to_be_bytes()[0] >> 5,
                    physical,
                    storage,
                    mpr: cpu.mpr,
                },
                opcode: data,
            });
        }
        let Some(mut sample) = Sample::new(*event, cpu, access) else {
            return;
        };
        let rom = access
            .and_then(|sample| sample.storage)
            .map(StorageAddress::from)
            .filter(|storage| Some(storage.store) == self.rom_store)
            .map(|storage| storage.offset);
        if sample.kind == AccessKind::Execute {
            if self.rules.values().any(|rule| {
                matches!(
                    &rule.filter, Filter::Access(access) if access.kind == AccessKind::Execute
                )
            }) {
                sample.data = peek(false, u32::from(cpu.pc));
            }
            self.step_hit = self.step.is_some_and(|step| {
                step.instruction(
                    sample.at,
                    cpu,
                    self.fetch.and_then(|fetch| fetch.opcode),
                    rom,
                    &self.symbols,
                )
            });
        }
        for (&id, rule) in &self.rules {
            if !self.reported.contains(&(*event, id))
                && let Some((status, category, detail)) = rule.transition(sample, rom, cpu, peek)
            {
                self.transitions.push(Transition {
                    id,
                    status,
                    category,
                    detail,
                });
            }
        }
    }

    fn event(&mut self, master: u8, event: &Event) {
        if self.capture_only {
            return;
        }
        let Event::Pce(observation) = *event else {
            return;
        };
        if let Some(console) = &mut self.console {
            console.event(observation);
        }
        if self.writers.is_none() {
            return;
        }
        let at = observation.at;
        let instruction = self.fetch.map(|fetch| fetch.address);
        let origin =
            instruction.map_or(WriterOrigin::Unknown, |address| WriterOrigin::Instruction {
                pc: PceCodeAddress::Physical(address.physical).pc(),
            });
        match observation.fact {
            PceFact::Transfer {
                write: true,
                phase:
                    TransferPhase::Strobe {
                        data,
                        storage: Some(storage),
                        ..
                    },
                ..
            } => {
                let write = AppliedWrite {
                    origin,
                    source: PCE_CPU_SOURCE,
                    lanes: 1,
                    value: top_probe::pce::video_write(event)
                        .map_or(u64::from(data), |write| u64::from(write.value)),
                    at,
                };
                self.writer_journal
                    .push((storage, RecordedWrite { write, instruction }));
            }
            PceFact::StorageWrite { storage, data } => {
                let write = AppliedWrite {
                    origin: WriterOrigin::Unknown,
                    source: SourceId(u32::from(master)),
                    lanes: 1,
                    value: u64::from(data),
                    at,
                };
                self.writer_journal.push((
                    storage,
                    RecordedWrite {
                        write,
                        instruction: None,
                    },
                ));
            }
            PceFact::VideoBus {
                address,
                word,
                write: true,
                owner,
                storage: Some(id),
            } => {
                let (origin, source) = if owner == VideoOwner::CpuPort {
                    // The queued VRAM service may follow the initiating instruction.
                    (WriterOrigin::Unknown, PCE_CPU_SOURCE)
                } else {
                    (
                        WriterOrigin::Dma {
                            beat: u64::from(address),
                        },
                        SourceId(u32::from(master)),
                    )
                };
                for (lane, data) in (0u8..).zip(word.to_le_bytes()) {
                    let storage = StorageByte {
                        id,
                        offset: u32::from(address) * 2 + u32::from(lane),
                        lane,
                    };
                    let write = AppliedWrite {
                        origin,
                        source,
                        lanes: 1 << lane,
                        value: u64::from(data),
                        at,
                    };
                    self.writer_journal.push((
                        storage,
                        RecordedWrite {
                            write,
                            instruction: None,
                        },
                    ));
                }
            }
            PceFact::Reset | PceFact::IrqAccept => self.fetch = None,
            _ => {}
        }
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        if self.capture_only {
            return Flow::Continue;
        }
        let mut matches = Vec::new();
        if let ProbeEvent::Before {
            kind: CycleKind::Pin,
            at,
            ..
        } = *event
        {
            if let Some(step) = self
                .step
                .filter(|step| matches!(step.target, StepTarget::Line) && at > step.start)
            {
                matches.push(RuleMatch {
                    rule_id: step.id,
                    reason: StopDetail::Step(step.unit),
                });
            }
            return outcome(matches);
        }
        if !matches!(
            event,
            ProbeEvent::Insn { .. }
                | ProbeEvent::Before { .. }
                | ProbeEvent::AfterWithStatus { .. }
        ) {
            return Flow::Continue;
        }
        if let Some(fetch) = self.next_fetch {
            self.fetch = Some(fetch);
        }
        if self.step_hit
            && let Some(step) = self.step
        {
            matches.push(RuleMatch {
                rule_id: step.id,
                reason: StopDetail::Step(step.unit),
            });
        }
        let at = Time::pce(event_edge(*event));
        for index in 0..self.transitions.len() {
            let transition = self.transitions[index];
            self.change_status(transition.id, transition.status, transition.category, at, 0);
            if transition.category == Some(RuleHitCategory::Stop) && !resumed {
                matches.push(RuleMatch {
                    rule_id: transition.id,
                    reason: transition.detail,
                });
            }
        }
        outcome(matches)
    }
}

fn outcome(matches: Vec<RuleMatch<StopDetail>>) -> Flow<Vec<RuleMatch<StopDetail>>> {
    if matches.is_empty() {
        Flow::Continue
    } else {
        Flow::Stop(matches)
    }
}

const fn event_edge(event: ProbeEvent) -> u64 {
    match event {
        ProbeEvent::Insn { at, .. }
        | ProbeEvent::Before { at, .. }
        | ProbeEvent::AfterWithStatus { at, .. } => at,
        _ => 0,
    }
}

impl Rewind for Watch {
    type Mark = (usize, usize, usize, Option<Fetch>, usize);

    fn mark(&mut self) -> Self::Mark {
        (
            self.changes.len(),
            self.hit_journal.len(),
            self.writer_journal.len(),
            self.fetch,
            self.console
                .as_ref()
                .map_or(0, super::console::Console::mark),
        )
    }

    fn rewind(&mut self, &(changes, hits, writers, fetch, console): &Self::Mark) {
        for (id, status) in self.changes.drain(changes..).rev() {
            if let Some(rule) = self.rules.get_mut(&id) {
                rule.status = status;
            }
        }
        self.hit_journal.truncate(hits);
        self.writer_journal.truncate(writers);
        self.fetch = fetch;
        if let Some(output) = &mut self.console {
            output.rewind(console);
        }
    }
}
