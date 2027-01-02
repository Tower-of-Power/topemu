// SPDX-License-Identifier: MPL-2.0
//! Arcade debugger session. A board with a [`Debuggable`] view gets its
//! registers, code and memories, breakpoints, watchpoints, steps and edits.
//! Any other board shows its durable memory, the tick and the switches.
//!
//! - **Addresses.** A processor is the source with its index in the view, and
//!   an address space has the index that it has there. Space 0 is the durable
//!   memory on every board.
//! - **Breakpoints** stop before the instruction. **Watchpoints** stop at the
//!   tick after the access. A watchpoint on a memory sees the accesses through
//!   every address that leads there, and one on a bus sees the address only.
//!   Conditions and counts are refused.
//! - **Lanes.** On a 16-bit bus, lane 1 is the even byte and lane 2 the odd
//!   one. An 8-bit bus has lane 1. Mask 0 takes every lane.
//! - **Steps.** "Over" and "out" end at the first instruction behind a return
//!   with the stack as high as at the start, or higher. So "over" also works
//!   when a subroutine skips arguments behind the call. A line or a field
//!   ends at a known tick.
//! - **Edits** write storage and make no access.
//!
//! A stop inside a frame keeps the sound so far, and the next run continues
//! the same frame.
use super::ArcadeSession;
use crate::{
    debug::STEP_FIELDS,
    system::{cd_outcome, stopped},
};
use alloc::{
    boxed::Box,
    collections::{BTreeMap, VecDeque},
    string::String,
    vec,
    vec::Vec,
};
use top_core::{
    Apply, CycleKind, Event, Flow, Inspect, Observer, Play, ProbeEvent, Rewind, RuleMatch, Size,
    Slot, System, TableKind, WithWorkers,
    arcade::{
        Arcade, ArcadeExt, ArcadeMachine,
        debug::{Cpu, Debuggable, EditError, Isa, STACK, Space, event_address},
    },
    run::StopWorkspace,
    work::Workers,
};
use top_host_api::{
    AccessFilter, AccessKind, AccessPhase, AccessSpace, AddressSpace, BeamPosition, DebugCpu,
    DebugError, DebugStop, LastWriter, ListingLine, Location, Probe, Register, RegisterPoke, Rule,
    RuleAction, RuleHit, RuleHitCategory, RuleId, RuleOptions, RuleSelector, RuleStatus,
    RuleTrigger, SourceId, StepUnit, StopDetail, StopReason, Time,
};
use top_probe::{mos6502, t11};

const MAX_HITS: usize = 128;
/// More processors than any board has.
const MASTERS: usize = 4;

const fn space_id(index: u8) -> AddressSpace {
    AddressSpace(index as u32)
}

fn returns(isa: Isa, opcode: u16) -> bool {
    match isa {
        Isa::T11 => t11::returns(opcode),
        Isa::Mos6502 => mos6502::flow(opcode.to_le_bytes()[0]) == mos6502::Flow::Return,
    }
}

/// An instruction as a debugger shows it.
struct Code {
    bytes: Vec<u8>,
    text: String,
    next: u16,
    call: bool,
}

fn decode(isa: Isa, pc: u16, peek: impl Fn(u16) -> Option<u8>) -> Option<Code> {
    match isa {
        Isa::T11 => t11::decode(pc, peek).map(|row| Code {
            bytes: row.bytes,
            text: row.text,
            next: row.next,
            call: row.flow == t11::Flow::Call,
        }),
        Isa::Mos6502 => {
            let bytes: Vec<u8> = (0..3).map_while(|at| peek(pc.wrapping_add(at))).collect();
            let row = mos6502::decode(pc, &bytes)?;
            Some(Code {
                bytes: row.bytes.to_vec(),
                text: row.marked_text(),
                next: pc.wrapping_add(u16::try_from(row.bytes.len()).ok()?),
                call: row.flow == mos6502::Flow::Call,
            })
        }
    }
}

/// What a rule waits for.
#[derive(Clone)]
enum Trigger {
    Pc { master: u8, pc: u16 },
    Execute { master: u8, filter: AccessFilter },
    Access { space: u8, filter: AccessFilter },
}

impl Trigger {
    /// The trigger of a rule and whether it acts only once.
    fn new(rule: &Rule, board: &dyn Debuggable) -> Result<(Self, bool), DebugError> {
        let master = master(board, rule.source)?;
        let plain = RuleOptions::default();
        let (trigger, options) = match &rule.selector {
            RuleSelector::Instruction { pc } => (Self::pc(board, master, *pc)?, &plain),
            RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(pc),
                options,
            } => (Self::pc(board, master, *pc)?, options),
            RuleSelector::ConditionalAccess { access, options } => {
                (Self::access(board, master, access)?, options)
            }
            RuleSelector::Access {
                space,
                addresses,
                kind,
                lanes,
                phase,
                value,
                status,
                action: RuleAction::Stop,
            } => (
                Self::access(
                    board,
                    master,
                    &AccessFilter {
                        space: *space,
                        addresses: addresses.clone(),
                        kind: *kind,
                        lanes: *lanes,
                        phase: *phase,
                        value: *value,
                        status: *status,
                    },
                )?,
                &plain,
            ),
            _ => return Err(DebugError::Unsupported),
        };
        if options.condition.is_some()
            || options.every.is_some()
            || options.action != RuleAction::Stop
        {
            return Err(DebugError::Unsupported);
        }
        Ok((trigger, options.once))
    }

    fn pc(board: &dyn Debuggable, master: u8, pc: u32) -> Result<Self, DebugError> {
        let odd = board.cpus()[usize::from(master)].isa == Isa::T11 && pc & 1 != 0;
        u16::try_from(pc)
            .ok()
            .filter(|_| !odd)
            .map(|pc| Self::Pc { master, pc })
            .ok_or(DebugError::InvalidTarget)
    }

    fn access(
        board: &dyn Debuggable,
        master: u8,
        filter: &AccessFilter,
    ) -> Result<Self, DebugError> {
        let AccessSpace::Architectural(id) = filter.space else {
            return Err(DebugError::Unsupported);
        };
        let (space, info) = space(board, id)?;
        let execute = filter.kind == AccessKind::Execute;
        let lanes = if execute { 0 } else { 3 };
        if filter.addresses.is_empty()
            || *filter.addresses.end() >= u64::from(info.size)
            || filter.lanes > lanes
            || filter.value.is_some_and(|value| value > 0xffff)
        {
            return Err(DebugError::InvalidTarget);
        }
        if filter.status.is_some() || filter.phase != AccessPhase::Post {
            return Err(DebugError::Unsupported);
        }
        let filter = filter.clone();
        if !execute {
            return Ok(Self::Access { space, filter });
        }
        if space != board.cpus()[usize::from(master)].bus || filter.value.is_some() {
            return Err(DebugError::Unsupported);
        }
        Ok(Self::Execute { master, filter })
    }

    fn matches(&self, event: &ProbeEvent, cpus: &[Cpu]) -> Option<StopDetail> {
        match (self, *event) {
            (Self::Pc { master, pc: want }, ProbeEvent::Insn { master: by, pc, .. }) => {
                ((by, pc) == (*master, u32::from(*want))).then_some(StopDetail::Instruction { pc })
            }
            (Self::Execute { master, filter }, ProbeEvent::Insn { master: by, pc, .. }) => {
                let address = u64::from(pc);
                (by == *master && filter.addresses.contains(&address)).then_some(
                    StopDetail::Access {
                        space: filter.space,
                        address,
                        kind: AccessKind::Execute,
                        lanes: 0,
                        phase: AccessPhase::Post,
                        value: None,
                        status: None,
                    },
                )
            }
            (
                Self::Access { space, filter },
                ProbeEvent::After {
                    master,
                    addr,
                    size,
                    data,
                    kind,
                    ..
                },
            ) => {
                if addr >> 24 != u32::from(*space) {
                    return None;
                }
                let kind = if kind == CycleKind::Write {
                    AccessKind::Write
                } else {
                    AccessKind::Read
                };
                let address = u64::from(addr & 0x00ff_ffff);
                let last = address + size as u64 - 1;
                let narrow = cpus
                    .get(usize::from(master))
                    .is_some_and(|cpu| cpu.isa == Isa::Mos6502);
                let lanes = match size {
                    _ if narrow => 1,
                    Size::Byte => 1 << (address & 1),
                    Size::Word | Size::Long => 3,
                };
                let value = u64::from(data);
                (kind == filter.kind
                    && (filter.lanes == 0 || filter.lanes & lanes != 0)
                    && *filter.addresses.start() <= last
                    && *filter.addresses.end() >= address
                    && filter.value.is_none_or(|want| want == value))
                .then_some(StopDetail::Access {
                    space: filter.space,
                    address,
                    kind,
                    lanes,
                    phase: AccessPhase::Post,
                    value: Some(value),
                    status: None,
                })
            }
            _ => None,
        }
    }
}

struct Armed {
    original: Rule,
    trigger: Trigger,
    once: bool,
    status: RuleStatus,
}

#[derive(Clone, Copy)]
enum Goal {
    /// The next instruction of a processor starts.
    Instruction { master: u8 },
    /// An instruction starts at this address.
    AtPc { master: u8, pc: u16 },
    /// An instruction behind a return starts. Its stack pointer is above this
    /// one or, for a step over the call at `origin`, the same.
    Return {
        master: u8,
        stack: u16,
        origin: Option<u16>,
    },
    /// A cut.
    Tick(Time),
}

#[derive(Clone, Copy)]
struct Step {
    id: RuleId,
    unit: StepUnit,
    goal: Goal,
    /// The step ends after this tick.
    start: u64,
    fields: u8,
}

impl Step {
    fn stop(&self, at: Time, detail: StopDetail) -> DebugStop {
        let source = match self.goal {
            Goal::Instruction { master }
            | Goal::AtPc { master, .. }
            | Goal::Return { master, .. } => master,
            Goal::Tick(_) => 0,
        };
        DebugStop {
            source: SourceId(source.into()),
            at,
            occurrence: 0,
            rule_id: self.id,
            pending: false,
            detail,
            location: None,
            activity: None,
        }
    }
}

/// The last instruction that a processor started.
#[derive(Clone, Copy, Default)]
pub(super) struct Track {
    at: u64,
    stack: u16,
    /// It is a return.
    returns: bool,
    /// The one before it was a return.
    returned: bool,
}

pub(super) struct ArcadeObserver {
    rules: BTreeMap<RuleId, Armed>,
    step: Option<Step>,
    cpus: &'static [Cpu],
    tracks: [Track; MASTERS],
    /// Where the last observed run ended.
    seen: Option<Time>,
}

impl ArcadeObserver {
    const fn new(cpus: &'static [Cpu]) -> Self {
        Self {
            rules: BTreeMap::new(),
            step: None,
            cpus,
            tracks: [Track {
                at: 0,
                stack: 0,
                returns: false,
                returned: false,
            }; MASTERS],
            seen: None,
        }
    }

    /// Whether a run has to look for stops.
    fn stopping(&self) -> bool {
        self.step
            .is_some_and(|step| !matches!(step.goal, Goal::Tick(_)))
            || self.rules.values().any(|rule| !rule.status.disabled)
    }

    fn track(&mut self, master: u8, at: u64, data: u32) {
        let index = usize::from(master);
        let (Some(track), Some(cpu)) = (self.tracks.get_mut(index), self.cpus.get(index)) else {
            return;
        };
        // A run that starts at a stop reports its instruction again.
        if track.at != at {
            track.returned = track.returns;
            track.at = at;
        }
        let [a, b, c, d] = data.to_le_bytes();
        track.stack = u16::from_le_bytes([a, b]);
        track.returns = returns(cpu.isa, u16::from_le_bytes([c, d]));
    }

    fn reached(&self, step: &Step, event: &ProbeEvent) -> bool {
        let ProbeEvent::Insn {
            master: by, pc, at, ..
        } = *event
        else {
            return false;
        };
        at > step.start
            && match step.goal {
                Goal::Instruction { master } => by == master,
                Goal::AtPc { master, pc: want } => by == master && pc == u32::from(want),
                Goal::Return {
                    master,
                    stack,
                    origin,
                } => {
                    let index = usize::from(by);
                    let (Some(track), Some(cpu)) = (self.tracks.get(index), self.cpus.get(index))
                    else {
                        return false;
                    };
                    let half = match cpu.isa {
                        Isa::T11 => 0x7fff,
                        Isa::Mos6502 => 0x7f,
                    };
                    let up = track.stack.wrapping_sub(stack) & (half * 2 + 1);
                    let level = match origin {
                        // An interrupt before the call returns to it.
                        Some(origin) => pc != u32::from(origin) && up <= half,
                        None => (1..=half).contains(&up),
                    };
                    by == master && track.returned && level
                }
                Goal::Tick(_) => false,
            }
    }
}

impl Observer for ArcadeObserver {
    type Reason = Vec<RuleMatch<StopDetail>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    /// The kernel drops the matches that the last stop already reported.
    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        if let ProbeEvent::After {
            master,
            addr,
            data,
            at,
            ..
        } = *event
            && addr == event_address(STACK, 0)
        {
            self.track(master, at, data);
            return Flow::Continue;
        }
        let mut stops: Vec<_> = self
            .rules
            .iter()
            .filter(|(_, rule)| !rule.status.disabled)
            .filter_map(|(&rule_id, rule)| {
                let reason = rule.trigger.matches(event, self.cpus)?;
                Some(RuleMatch { rule_id, reason })
            })
            .collect();
        if let Some(step) = self.step
            && self.reached(&step, event)
        {
            stops.push(RuleMatch {
                rule_id: step.id,
                reason: StopDetail::Step(step.unit),
            });
        }
        if stops.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(stops)
        }
    }
}

impl Rewind for ArcadeObserver {
    type Mark = [Track; MASTERS];

    fn mark(&mut self) -> Self::Mark {
        self.tracks
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.tracks = *mark;
    }
}

fn trace(cpus: &'static [Cpu]) -> Inspect<ArcadeObserver> {
    Inspect::trace(ArcadeObserver::new(cpus), TableKind::Exact)
}

/// The debugger's side of a session. None of it is machine state.
pub(super) struct Debugger {
    processors: &'static [Cpu],
    cpus: Vec<DebugCpu>,
    sources: Vec<(SourceId, &'static str)>,
    spaces: Vec<(AddressSpace, &'static str)>,
    inspect: Option<Box<Inspect<ArcadeObserver>>>,
    equality: Option<Box<Slot<ArcadeMachine>>>,
    hits: VecDeque<RuleHit>,
    serial: RuleId,
}

impl Debugger {
    pub(super) fn new(machine: &ArcadeMachine) -> Self {
        let board = machine.debuggable();
        let processors = board.map(Debuggable::cpus).unwrap_or_default();
        let spaces = board.map(Debuggable::spaces).unwrap_or_default();
        let cpus: Vec<_> = (0..)
            .zip(processors)
            .map(|(index, cpu)| DebugCpu {
                source: SourceId(index),
                name: cpu.name,
                address_digits: 4,
                space: space_id(cpu.bus),
                ram_start: 0,
            })
            .collect();
        Self {
            processors,
            sources: cpus.iter().map(|cpu| (cpu.source, cpu.name)).collect(),
            cpus,
            spaces: (0..)
                .zip(spaces)
                .map(|(index, space)| (AddressSpace(index), space.name))
                .collect(),
            inspect: None,
            equality: None,
            hits: VecDeque::new(),
            serial: 0,
        }
    }

    /// Forget what belongs to a timeline that was left. The rules stay.
    pub(super) fn timeline_changed(&mut self) {
        self.hits.clear();
        if let Some(inspect) = &mut self.inspect {
            let rules = core::mem::take(&mut inspect.obs.rules);
            // A new policy has no resume history.
            **inspect = trace(self.processors);
            inspect.obs.rules = rules;
            for rule in inspect.obs.rules.values_mut() {
                rule.status = RuleStatus::default();
            }
        }
    }

    fn watch(&mut self) -> &mut ArcadeObserver {
        let processors = self.processors;
        &mut self
            .inspect
            .get_or_insert_with(|| Box::new(trace(processors)))
            .obs
    }

    fn step(&self) -> Option<Step> {
        self.inspect.as_ref()?.obs.step
    }

    fn end_step(&mut self) {
        if let Some(inspect) = &mut self.inspect {
            inspect.obs.step = None;
            if inspect.obs.rules.is_empty() {
                self.inspect = None;
            }
        }
    }

    fn next_id(&mut self) -> RuleId {
        self.serial += 1;
        self.serial
    }

    fn record(&mut self, id: RuleId, master: u8, at: Time, occurrence: u64) {
        let Some(rule) = self
            .inspect
            .as_mut()
            .and_then(|inspect| inspect.obs.rules.get_mut(&id))
        else {
            return;
        };
        let hit = RuleHit {
            rule_id: id,
            source: master.into(),
            at,
            occurrence,
            category: RuleHitCategory::Stop,
        };
        rule.status.matches += 1;
        rule.status.actions += 1;
        rule.status.last = Some(hit);
        rule.status.disabled = rule.once;
        if self.hits.len() == MAX_HITS {
            self.hits.pop_front();
        }
        self.hits.push_back(hit);
    }

    /// A frame ended. A step that finds no goal ends after a bounded number
    /// of them.
    pub(super) fn expire_step(&mut self, end: Time, reason: &mut Option<StopReason>) {
        let Some(step) = self
            .inspect
            .as_mut()
            .and_then(|inspect| inspect.obs.step.as_mut())
        else {
            return;
        };
        step.fields = step.fields.saturating_add(1);
        if step.fields < STEP_FIELDS {
            return;
        }
        let expired = step.stop(
            end,
            StopDetail::StepLimit {
                unit: step.unit,
                fields: step.fields,
            },
        );
        self.end_step();
        let reason = reason.get_or_insert_with(|| stopped(end, end));
        reason.step_pending = false;
        reason.stops.push(expired);
    }
}

/// The stops of the debugger that ended a run, none at the target. Any other
/// end is an error that keeps its cause: a disc that the host cannot read must
/// not look like a pause.
pub(super) fn stops_of<R>(
    outcome: top_core::RunOutcome<R>,
    cut: Time,
    target: Time,
) -> Result<Vec<top_core::StopRequest<R>>, StopReason> {
    match outcome {
        top_core::RunOutcome::Stopped { stops, .. } => Ok(stops),
        outcome => cd_outcome(outcome, cut, target, 0).map(|()| Vec::new()),
    }
}

/// Run to the end of a frame, or to an earlier stop of the debugger. A stop
/// can come at the end of the frame too.
pub(super) fn play(
    system: &mut System<Arcade>,
    debugger: &mut Debugger,
    end: Time,
    recovery: &mut Slot<ArcadeMachine>,
    output: &mut crate::set_output::Output,
    workers: &dyn Workers,
) -> Result<(), StopReason> {
    // A step to a known tick shortens the run instead of observing it.
    let timed = debugger.step().and_then(|step| match step.goal {
        Goal::Tick(at) if at.edge <= end.edge => Some((step, at)),
        _ => None,
    });
    let target = timed.map_or(end, |(_, at)| at);
    let mut stops = Vec::new();
    match &mut debugger.inspect {
        Some(inspect) if inspect.obs.stopping() => {
            let equality = debugger
                .equality
                .get_or_insert_with(|| Box::new(system.slot()));
            if inspect.obs.seen != Some(system.cut()) {
                inspect.obs.tracks = [Track::default(); MASTERS];
            }
            inspect.stopping = true;
            let outcome = system.run_arcade_stoppable(
                &mut **inspect,
                target,
                StopWorkspace {
                    recovery,
                    equality: &mut **equality,
                    receipts: None,
                },
                output,
            );
            inspect.obs.seen = Some(system.cut());
            stops = stops_of(outcome, system.cut(), target)?;
            if !stops.is_empty() {
                inspect.resume.replace(&stops);
            }
        }
        _ => {
            let mut exec = WithWorkers {
                exec: Play,
                workers,
            };
            let outcome = system.run_arcade_with_output(&mut exec, target, recovery, output);
            stops_of(outcome, system.cut(), target)?;
        }
    }
    let mut stops: Vec<_> = stops
        .into_iter()
        .map(|stop| {
            let master = match stop.source {
                top_core::SourceId::Master(master) => master,
                _ => 0,
            };
            debugger.record(stop.rule_id, master, stop.at, stop.occurrence);
            DebugStop {
                source: SourceId(master.into()),
                at: stop.at,
                occurrence: stop.occurrence,
                rule_id: stop.rule_id,
                pending: stop.pending,
                detail: stop.reason,
                location: None,
                activity: None,
            }
        })
        .collect();
    if let Some((step, at)) = timed
        && system.cut() == at
    {
        stops.push(step.stop(at, StopDetail::Step(step.unit)));
    }
    if debugger
        .step()
        .is_some_and(|step| stops.iter().any(|stop| stop.rule_id == step.id))
    {
        debugger.end_step();
    }
    if stops.is_empty() {
        return Ok(());
    }
    Err(StopReason {
        step_pending: debugger.step().is_some(),
        stops,
        ..stopped(system.cut(), end)
    })
}

fn master(board: &dyn Debuggable, source: SourceId) -> Result<u8, DebugError> {
    u8::try_from(source.0)
        .ok()
        .filter(|&master| usize::from(master) < board.cpus().len())
        .ok_or(DebugError::InvalidTarget)
}

fn space(board: &dyn Debuggable, id: AddressSpace) -> Result<(u8, Space), DebugError> {
    let index = u8::try_from(id.0).map_err(|_| DebugError::InvalidTarget)?;
    let space = board.spaces().get(usize::from(index));
    Ok((index, *space.ok_or(DebugError::InvalidTarget)?))
}

fn bits(isa: Isa, register: &str) -> u8 {
    let narrow = match isa {
        Isa::T11 => register == "PS",
        Isa::Mos6502 => register != "PC",
    };
    if narrow { 8 } else { 16 }
}

fn register(board: &dyn Debuggable, master: u8, name: &str) -> u16 {
    board
        .registers(master)
        .into_iter()
        .find_map(|(known, value)| (known == name).then_some(value))
        .unwrap_or_default()
}

fn pc(board: &dyn Debuggable, master: u8) -> u16 {
    register(board, master, "PC")
}

fn code(board: &dyn Debuggable, master: u8, pc: u16) -> Option<Code> {
    let cpu = board.cpus()[usize::from(master)];
    decode(cpu.isa, pc, |at| board.peek(cpu.bus, at.into()))
}

fn location_at(board: &dyn Debuggable, master: u8) -> Location {
    let pc = pc(board, master);
    let code = code(board, master, pc);
    Location {
        pc: pc.into(),
        complete: code.is_some(),
        bytes: code.map(|code| code.bytes).unwrap_or_default(),
        label: None,
    }
}

const fn edit_error(error: EditError) -> DebugError {
    match error {
        EditError::Invalid => DebugError::InvalidTarget,
        EditError::Busy => DebugError::Unavailable,
    }
}

impl ArcadeSession {
    fn board(&self) -> Result<&dyn Debuggable, DebugError> {
        self.system
            .machine()
            .debuggable()
            .ok_or(DebugError::Unsupported)
    }

    /// Fill in where the processor stands at each stop.
    pub(super) fn locate(&self, reason: &mut StopReason) {
        let Ok(board) = self.board() else {
            return;
        };
        for stop in &mut reason.stops {
            stop.location = master(board, stop.source)
                .ok()
                .map(|master| location_at(board, master));
        }
    }

    fn install(&mut self, rule: Rule, old: Option<RuleId>) -> Result<RuleId, DebugError> {
        let (trigger, once) = Trigger::new(&rule, self.board()?)?;
        if let Some(old) = old {
            self.remove(old)?;
        }
        let id = self.debugger.next_id();
        self.debugger.watch().rules.insert(
            id,
            Armed {
                original: rule,
                trigger,
                once,
                status: RuleStatus::default(),
            },
        );
        Ok(id)
    }

    fn remove(&mut self, id: RuleId) -> Result<(), DebugError> {
        let inspect = self
            .debugger
            .inspect
            .as_mut()
            .ok_or(DebugError::UnknownRule)?;
        inspect
            .obs
            .rules
            .remove(&id)
            .ok_or(DebugError::UnknownRule)?;
        inspect.invalidate_rule(id);
        Ok(())
    }

    /// The goal of a step, and the tick that it has to pass.
    fn goal(&self, unit: StepUnit) -> Result<(Goal, u64), DebugError> {
        let board = self.board()?;
        let cut = self.cut().edge;
        let source = match unit {
            StepUnit::Instruction { master }
            | StepUnit::Over { master }
            | StepUnit::Out { master }
            | StepUnit::RunTo { master, .. } => master,
            StepUnit::Line => return Ok((Goal::Tick(Time::arcade(board.next_line())), cut)),
            StepUnit::Field => {
                let end = self.frame_end().ok_or(DebugError::Unavailable)?;
                return Ok((Goal::Tick(end), cut));
            }
            _ => return Err(DebugError::Unsupported),
        };
        let master = master(board, source)?;
        // The instruction that starts next is the one to step.
        let ready = board.between_instructions(master);
        let start = if ready { board.next_at(master) } else { cut };
        let stack = match board.cpus()[usize::from(master)].isa {
            Isa::T11 => register(board, master, "SP"),
            Isa::Mos6502 => register(board, master, "S"),
        };
        let goal = match unit {
            StepUnit::Over { .. } => {
                let origin = pc(board, master);
                if ready && code(board, master, origin).is_some_and(|code| code.call) {
                    Goal::Return {
                        master,
                        stack,
                        origin: Some(origin),
                    }
                } else {
                    Goal::Instruction { master }
                }
            }
            StepUnit::Out { .. } => Goal::Return {
                master,
                stack,
                origin: None,
            },
            StepUnit::RunTo { pc, .. } => match Trigger::pc(board, master, pc)? {
                Trigger::Pc { master, pc } => Goal::AtPc { master, pc },
                _ => return Err(DebugError::InvalidTarget),
            },
            _ => Goal::Instruction { master },
        };
        Ok((goal, start))
    }

    /// Writes every byte or none.
    fn write_storage(
        &mut self,
        id: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        let (index, info) = space(self.board()?, id)?;
        let end = u64::try_from(bytes.len())
            .ok()
            .and_then(|len| address.checked_add(len));
        if end.is_none_or(|end| end > u64::from(info.size)) {
            return Err(DebugError::InvalidTarget);
        }
        let start = u32::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        self.system
            .arcade_edit(|board| {
                let mut old = Vec::with_capacity(bytes.len());
                for (at, &byte) in (start..).zip(bytes) {
                    let before = board.peek(index, at).ok_or(EditError::Invalid)?;
                    if !board.poke(index, at, byte) {
                        for (at, byte) in old.into_iter().rev() {
                            board.poke(index, at, byte);
                        }
                        return Err(EditError::Invalid);
                    }
                    old.push((at, before));
                }
                Ok(())
            })
            .map_err(|error| match error {
                // The address is there, but it leads to no memory.
                EditError::Invalid => DebugError::Refused,
                EditError::Busy => DebugError::Unavailable,
            })
    }
}

impl Probe for ArcadeSession {
    fn cpus(&self) -> &[DebugCpu] {
        &self.debugger.cpus
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &self.debugger.sources
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &self.debugger.spaces
    }

    fn memory_len(&self, id: AddressSpace) -> Option<u64> {
        let (_, space) = space(self.board().ok()?, id).ok()?;
        Some(space.size.into())
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        let spaces = self.board().map(Debuggable::spaces).unwrap_or_default();
        (0..)
            .zip(spaces)
            .filter(|(_, space)| space.memory)
            .map(|(index, _)| AddressSpace(index))
            .collect()
    }

    fn supports_navigation(&self, source: SourceId) -> bool {
        self.board()
            .is_ok_and(|board| master(board, source).is_ok())
    }

    fn steps_fields(&self) -> bool {
        self.board().is_ok()
    }

    /// The clock is the dot of the line.
    fn beam(&self) -> Option<BeamPosition> {
        let (line, clock) = self.board().ok()?.beam();
        let driver = self.system.machine().game().driver;
        Some(BeamPosition {
            frame: driver.frames_at(self.cut().edge),
            line,
            clock,
            held: false,
        })
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.install(rule, None)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.install(rule, Some(id))
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        if self.debugger.step().is_some_and(|step| step.id == id) {
            self.debugger.end_step();
            return Ok(());
        }
        self.remove(id)?;
        if self.debugger.step().is_none() {
            self.debugger.end_step();
        }
        Ok(())
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.debugger.inspect.as_ref().map_or_else(Vec::new, |it| {
            let rules = it.obs.rules.iter();
            rules
                .map(|(&id, rule)| (id, rule.original.clone()))
                .collect()
        })
    }

    fn rule_status(&self, id: RuleId) -> Option<RuleStatus> {
        let inspect = self.debugger.inspect.as_ref()?;
        inspect.obs.rules.get(&id).map(|rule| rule.status)
    }

    fn rule_hits(&self) -> Vec<RuleHit> {
        self.debugger.hits.iter().copied().collect()
    }

    fn armed(&self) -> bool {
        self.debugger
            .inspect
            .as_ref()
            .is_some_and(|inspect| inspect.obs.stopping())
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        let (goal, start) = self.goal(unit)?;
        let id = self.debugger.next_id();
        self.debugger.watch().step = Some(Step {
            id,
            unit,
            goal,
            start,
            fields: 0,
        });
        Ok(id)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.debugger.end_step();
        Ok(self.cut())
    }

    fn peek(&self, id: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        if let Ok(board) = self.board() {
            let (index, _) = space(board, id)?;
            for (address, byte) in (address..).zip(out) {
                *byte = u32::try_from(address)
                    .ok()
                    .and_then(|address| board.peek(index, address))
                    .ok_or(DebugError::InvalidTarget)?;
            }
            return Ok(());
        }
        if id != AddressSpace(0) {
            return Err(DebugError::InvalidTarget);
        }
        let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let bytes = self
            .system
            .machine()
            .nvram()
            .get(start..)
            .and_then(|tail| tail.get(..out.len()))
            .ok_or(DebugError::InvalidTarget)?;
        out.copy_from_slice(bytes);
        Ok(())
    }

    fn registers(&self, source: SourceId) -> Result<Vec<Register>, DebugError> {
        if let Ok(board) = self.board() {
            let master = master(board, source)?;
            let isa = board.cpus()[usize::from(master)].isa;
            let registers = board.registers(master).into_iter();
            return Ok(registers
                .map(|(name, value)| Register {
                    name,
                    value: value.into(),
                    bits: bits(isa, name),
                })
                .collect());
        }
        if source != SourceId(0) {
            return Err(DebugError::InvalidTarget);
        }
        Ok(vec![
            Register {
                name: "tick",
                value: self.cut().edge,
                bits: 64,
            },
            Register {
                name: "switches",
                value: u64::from(self.system.machine().inputs().switches.bits),
                bits: 8,
            },
        ])
    }

    fn location(&self, source: SourceId) -> Result<Location, DebugError> {
        let board = self.board()?;
        Ok(location_at(board, master(board, source)?))
    }

    fn listing(
        &self,
        source: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        let board = self.board()?;
        let master = master(board, source)?;
        let Trigger::Pc { mut pc, .. } = Trigger::pc(board, master, pc)? else {
            return Err(DebugError::InvalidTarget);
        };
        (0..rows)
            .map(|_| {
                let code = code(board, master, pc).ok_or(DebugError::Unavailable)?;
                let line = ListingLine {
                    pc: pc.into(),
                    bytes: code.bytes,
                    label: None,
                    text: code.text,
                    target: None,
                };
                pc = code.next;
                Ok(line)
            })
            .collect()
    }

    fn disassemble(&self, source: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        let board = self.board().ok()?;
        let isa = board.cpus()[usize::from(master(board, source).ok()?)].isa;
        let pc = u16::try_from(pc).ok()?;
        let peek = |at: u16| bytes.get(usize::from(at.wrapping_sub(pc))).copied();
        decode(isa, pc, peek).map(|code| code.text)
    }

    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn write(
        &mut self,
        space: AddressSpace,
        address: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError> {
        let bytes = value.to_le_bytes();
        let len = match lanes {
            1 => 1,
            3 => 2,
            _ => return Err(DebugError::InvalidTarget),
        };
        if bytes[len..].iter().any(|&byte| byte != 0) {
            return Err(DebugError::InvalidTarget);
        }
        self.write_bytes(space, address, &bytes[..len], at)
    }

    fn write_bytes(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        if at != self.cut() {
            return Err(DebugError::Refused);
        }
        self.write_storage(space, address, bytes)
    }

    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.write_storage(space, address, bytes)
    }

    /// Changes every register or none.
    fn poke_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        let board = self.board()?;
        let edits = pokes
            .iter()
            .map(|poke| {
                let value = u32::try_from(poke.value).map_err(|_| DebugError::InvalidTarget)?;
                Ok((master(board, poke.master)?, poke.name, value))
            })
            .collect::<Result<Vec<_>, DebugError>>()?;
        self.system
            .arcade_edit(|board| {
                let mut old = Vec::with_capacity(edits.len());
                for &(master, name, value) in &edits {
                    let before = register(board, master, name);
                    if let Err(error) = board.set_register(master, name, value) {
                        for (master, name, value) in old.into_iter().rev() {
                            board.set_register(master, name, value)?;
                        }
                        return Err(error);
                    }
                    old.push((master, name, u32::from(before)));
                }
                Ok(())
            })
            .map_err(edit_error)
    }
}
