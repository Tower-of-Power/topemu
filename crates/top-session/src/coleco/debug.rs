// SPDX-License-Identifier: MPL-2.0
//! `ColecoVision` debugger session: the Z80A's registers and code, the
//! memories, breakpoints, watchpoints and steps.
//!
//! - **Reads** of a view have no side effects. In the processor's view,
//!   `$FF` stands where nothing drives the bus.
//! - **Breakpoints** stop before the instruction has done anything. The cut
//!   can be one tick into its first fetch (`top_core::coleco::debug`).
//! - **Watchpoints** cover the memory and the port space, before or after the
//!   byte moves. A port rule has the low eight address bits, which are all the
//!   board decodes. Opcode fetches, also the empty ones of `HALT`, are
//!   "execute"; the other bytes of an instruction are reads. Conditions, hit
//!   counts and marks are refused.
//! - **Steps.** "Over" and "out" follow the calls and returns that the
//!   processor reports, with the stack pointer. "Over" also runs a repeating
//!   block instruction to its end, and ends where a routine returns past the
//!   arguments behind its call. A routine that leaves with a jump to another
//!   place does not end it. A step at a pending interrupt enters the handler.
//!   A line or a field ends at a known tick.
//! - **Edits** reach both RAMs and the registers. Registers change only
//!   between two instructions: after a stop that is one tick into a fetch they
//!   are not available.
//!
//! A stop inside a field keeps the picture and the sound so far, and the next
//! run continues the same field.

use alloc::{
    boxed::Box,
    collections::{BTreeMap, VecDeque},
    string::String,
    vec::Vec,
};

use top_core::{
    Apply, CycleKind, Event, Flow, Inspect, Observer, Play, ProbeEvent, Rewind, RuleMatch, Slot,
    System, TableKind, Time,
    av::{self, FrameSink, Retain},
    coleco::{
        BoardKind, Cartridge, Coleco, ColecoExt, ControllerMode, ControllerPort, FieldTarget,
        Machine,
        debug::{DebugPokeError, DebugRegister, Storage},
    },
    observe::{StackBoundary, StackFlow},
    run::StopWorkspace,
};
use top_host_api::{
    AccessFilter, AccessKind, AccessPhase, AccessSpace, AddressSpace, BeamPosition, ColecoBankView,
    ColecoBoardView, ColecoCartridgeBoard, ColecoCartridgeView, ColecoEepromLines,
    ColecoModuleView, ColecoPortView, ColecoProbeExt, DebugCpu, DebugError, DebugStop, ListingLine,
    Location, Probe, Register, RegisterPoke, Rule, RuleAction, RuleHit, RuleHitCategory, RuleId,
    RuleOptions, RuleSelector, RuleStatus, RuleTrigger, SourceId, StepUnit, StopDetail, StopReason,
};
use top_probe::listing::{self, Cpu};

use super::{ColecoSession, DOT_TICKS, LINE_TICKS};
use crate::{
    Pcm,
    debug::{STEP_FIELDS, Z80 as CPU, Z80_SPACE as MEMORY, z80_registers},
    system::stopped,
};

const MAX_HITS: usize = 128;
/// What a read gets where nothing drives the bus.
const UNDRIVEN: u8 = 0xff;

/// The port space, for rules only: a port has no byte to look at.
const PORTS: AddressSpace = AddressSpace(2);

const CPUS: &[DebugCpu] = &[DebugCpu {
    source: CPU,
    name: "Z80A",
    address_digits: 4,
    space: MEMORY,
    ram_start: 0x7000,
}];

const SPACES: &[(AddressSpace, &str)] = &[
    (MEMORY, "Z80A memory"),
    (PORTS, "Z80A ports"),
    (AddressSpace(3), "Console RAM"),
    (AddressSpace(4), "Video RAM"),
    (AddressSpace(5), "Cartridge ROM"),
    (AddressSpace(6), "Super Game Module RAM"),
];

const fn storage_of(space: AddressSpace) -> Option<Storage> {
    match space.0 {
        3 => Some(Storage::Ram),
        4 => Some(Storage::Video),
        5 => Some(Storage::Cartridge),
        6 => Some(Storage::ModuleRam),
        _ => None,
    }
}

/// Whether `sp` is above `base` on a stack that grows down and can wrap.
const fn above(sp: u16, base: u16) -> bool {
    matches!(sp.wrapping_sub(base), 1..0x8000)
}

/// What a rule waits for.
#[derive(Clone)]
enum Trigger {
    Pc(u16),
    Access(AccessFilter),
}

impl Trigger {
    /// The trigger of a rule and whether it acts only once.
    fn new(rule: &Rule) -> Result<(Self, bool), DebugError> {
        if rule.source != CPU {
            return Err(DebugError::InvalidTarget);
        }
        let plain = RuleOptions::default();
        let (trigger, options) = match &rule.selector {
            RuleSelector::Instruction { pc } => (Self::pc(*pc)?, &plain),
            RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(pc),
                options,
            } => (Self::pc(*pc)?, options),
            RuleSelector::ConditionalAccess { access, options } => (Self::access(access)?, options),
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
                Self::access(&AccessFilter {
                    space: *space,
                    addresses: addresses.clone(),
                    kind: *kind,
                    lanes: *lanes,
                    phase: *phase,
                    value: *value,
                    status: *status,
                })?,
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

    fn pc(pc: u32) -> Result<Self, DebugError> {
        u16::try_from(pc)
            .ok()
            .map(Self::Pc)
            .ok_or(DebugError::InvalidTarget)
    }

    fn access(filter: &AccessFilter) -> Result<Self, DebugError> {
        let last = match filter.space {
            AccessSpace::Architectural(MEMORY) => 0xffff,
            AccessSpace::Architectural(PORTS) if filter.kind != AccessKind::Execute => 0xff,
            _ => return Err(DebugError::Unsupported),
        };
        let pre = filter.phase == AccessPhase::Pre;
        if pre && filter.value.is_some() || filter.status.is_some() {
            return Err(DebugError::Unsupported);
        }
        if filter.addresses.is_empty()
            || *filter.addresses.end() > last
            || filter.lanes > 1
            || filter.value.is_some_and(|value| value > 0xff)
        {
            return Err(DebugError::InvalidTarget);
        }
        Ok(Self::Access(filter.clone()))
    }

    fn matches(&self, event: &ProbeEvent) -> Option<StopDetail> {
        let (addr, kind, value) = match (self, *event) {
            (Self::Pc(want), ProbeEvent::Insn { pc, .. }) => {
                return (pc == u32::from(*want)).then_some(StopDetail::Instruction { pc });
            }
            (Self::Access(_), ProbeEvent::Before { addr, kind, .. }) => (addr, kind, None),
            (
                Self::Access(_),
                ProbeEvent::After {
                    addr, kind, data, ..
                },
            ) => (addr, kind, Some(u64::from(data))),
            _ => return None,
        };
        let Self::Access(filter) = self else {
            return None;
        };
        let (space, kind) = match kind {
            CycleKind::Fetch => (MEMORY, AccessKind::Execute),
            CycleKind::Read => (MEMORY, AccessKind::Read),
            CycleKind::Write => (MEMORY, AccessKind::Write),
            CycleKind::IoRead => (PORTS, AccessKind::Read),
            CycleKind::IoWrite => (PORTS, AccessKind::Write),
            _ => return None,
        };
        let address = u64::from(if space == PORTS { addr & 0xff } else { addr });
        let phase = if value.is_some() {
            AccessPhase::Post
        } else {
            AccessPhase::Pre
        };
        (filter.space == AccessSpace::Architectural(space)
            && (kind, phase) == (filter.kind, filter.phase)
            && filter.addresses.contains(&address)
            && filter.value.is_none_or(|want| value == Some(want)))
        .then_some(StopDetail::Access {
            space: filter.space,
            address,
            kind,
            lanes: 1,
            phase,
            value,
            status: None,
        })
    }
}

struct Armed {
    original: Rule,
    trigger: Trigger,
    once: bool,
    status: RuleStatus,
}

/// Where a step ends. All but a tick are looked at when an instruction starts.
#[derive(Clone, Copy)]
enum Goal {
    /// The next instruction, or the one behind it if it is a call.
    Next { over: bool },
    /// This address.
    AtPc(u16),
    /// This address or a return, with the stack pointer back at `sp`.
    Back { pc: u16, sp: u16 },
    /// A return that leaves the stack pointer above this.
    Out(u16),
    /// A cut.
    Tick(Time),
}

#[derive(Clone, Copy)]
struct Step {
    id: RuleId,
    unit: StepUnit,
    goal: Goal,
    start: u64,
    fields: u8,
}

impl Step {
    fn stop(&self, at: Time, detail: StopDetail) -> DebugStop {
        DebugStop {
            source: CPU,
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

/// The step and what it follows. A discarded pass brings it back.
#[derive(Clone, Copy, Default)]
pub(super) struct Progress {
    step: Option<Step>,
    /// Stack pointer after the last instruction or interrupt entry.
    sp: u16,
    /// That was a return.
    returned: bool,
    /// Address of the instruction that started last.
    running: u16,
}

impl Progress {
    fn reached(&self, pc: u16, at: u64) -> Option<RuleMatch<Found>> {
        let step = self.step.filter(|step| at > step.start)?;
        let there = match step.goal {
            Goal::Next { .. } => true,
            Goal::AtPc(want) => pc == want,
            Goal::Back { pc: want, sp } => {
                (self.returned || pc == want) && (self.sp == sp || above(self.sp, sp))
            }
            Goal::Out(sp) => self.returned && above(self.sp, sp),
            Goal::Tick(_) => false,
        };
        there.then_some(RuleMatch {
            rule_id: step.id,
            reason: Found {
                detail: StopDetail::Step(step.unit),
                pc,
            },
        })
    }
}

/// A match, and the instruction it belongs to. An access can be the end of its
/// instruction, so the processor may stand at the next one when the machine
/// has stopped. An access of an interrupt entry has the instruction before it.
#[derive(Clone, Copy)]
pub(super) struct Found {
    detail: StopDetail,
    pc: u16,
}

#[derive(Default)]
pub(super) struct ColecoObserver {
    rules: BTreeMap<RuleId, Armed>,
    progress: Progress,
}

impl ColecoObserver {
    /// Whether a run has to look for stops.
    fn stopping(&self) -> bool {
        self.progress
            .step
            .is_some_and(|step| !matches!(step.goal, Goal::Tick(_)))
            || self.rules.values().any(|rule| !rule.status.disabled)
    }
}

impl Observer for ColecoObserver {
    type Reason = Vec<RuleMatch<Found>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;
    const STACK_BOUNDARIES: bool = true;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn md_stack(&mut self, _: u8, boundary: StackBoundary, _: u16) {
        let low = |value: u32| (value & 0xffff) as u16;
        self.progress.sp = low(boundary.level.sp);
        self.progress.returned = matches!(boundary.flow, StackFlow::Return { .. });
        if let StackFlow::Call { return_pc, caller } = boundary.flow
            && let Some(step) = &mut self.progress.step
            && matches!(step.goal, Goal::Next { over: true })
        {
            step.goal = Goal::Back {
                pc: low(return_pc),
                sp: low(caller.sp),
            };
        }
    }

    /// The kernel drops the matches that the last stop already reported.
    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        if let ProbeEvent::Insn { pc, .. } = *event {
            self.progress.running = (pc & 0xffff) as u16;
        }
        let pc = self.progress.running;
        let mut stops: Vec<_> = self
            .rules
            .iter()
            .filter(|(_, rule)| !rule.status.disabled)
            .filter_map(|(&rule_id, rule)| {
                let detail = rule.trigger.matches(event)?;
                let reason = Found { detail, pc };
                Some(RuleMatch { rule_id, reason })
            })
            .collect();
        if let ProbeEvent::Insn { at, .. } = *event {
            stops.extend(self.progress.reached(pc, at));
        }
        if stops.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(stops)
        }
    }
}

impl Rewind for ColecoObserver {
    type Mark = Progress;

    fn mark(&mut self) -> Progress {
        self.progress
    }

    fn rewind(&mut self, mark: &Progress) {
        self.progress = *mark;
    }
}

/// The debugger's side of a session. None of it is machine state.
#[derive(Default)]
pub(super) struct Debugger {
    inspect: Option<Box<Inspect<ColecoObserver>>>,
    equality: Option<Box<Slot<Machine>>>,
    hits: VecDeque<RuleHit>,
    serial: RuleId,
}

impl Debugger {
    /// Forget what belongs to a timeline that was left. The rules stay.
    pub(super) fn timeline_changed(&mut self) {
        self.hits.clear();
        if let Some(inspect) = &mut self.inspect {
            let rules = core::mem::take(&mut inspect.obs.rules);
            // A new policy has no resume history.
            **inspect = trace();
            inspect.obs.rules = rules;
            for rule in inspect.obs.rules.values_mut() {
                rule.status = RuleStatus::default();
            }
        }
    }

    fn watch(&mut self) -> &mut ColecoObserver {
        &mut self.inspect.get_or_insert_with(|| Box::new(trace())).obs
    }

    fn step(&self) -> Option<Step> {
        self.inspect.as_ref()?.obs.progress.step
    }

    fn end_step(&mut self) {
        if let Some(inspect) = &mut self.inspect {
            inspect.obs.progress.step = None;
            if inspect.obs.rules.is_empty() {
                self.inspect = None;
            }
        }
    }

    fn next_id(&mut self) -> RuleId {
        self.serial += 1;
        self.serial
    }
}

fn trace() -> Inspect<ColecoObserver> {
    Inspect::trace(ColecoObserver::default(), TableKind::Exact)
}

/// Picture and sound of one field, in a form that a stop can shorten.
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

    fn view_span(
        &mut self,
        view: av::ViewId,
        origin: u64,
        span: av::Span,
        codes: &[av::PixelCode],
    ) {
        self.video.view_span(view, origin, span, codes);
    }

    fn field_restart(&mut self, origin: u64) {
        self.video.field_restart(origin);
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

fn byte_at(machine: &Machine, address: u16) -> u8 {
    machine.board().peek_memory(address).unwrap_or(UNDRIVEN)
}

fn location_at(machine: &Machine, pc: u16) -> Location {
    let (bytes, complete) = listing::read_z80_instruction(pc, |address| byte_at(machine, address));
    Location {
        pc: pc.into(),
        bytes,
        complete,
        label: None,
    }
}

/// Run to the end of a field, or to an earlier stop of the debugger. A stop
/// can come at the end of the field too.
pub(super) fn play(
    system: &mut System<Coleco>,
    debugger: &mut Debugger,
    field: &FieldTarget,
    recovery: &mut Slot<Machine>,
    video: &mut av::FieldWriter<'_>,
    pcm: &mut Pcm,
) -> Result<(), StopReason> {
    let end = field.target;
    // A step to a known tick shortens the run instead of observing it.
    let timed = debugger.step().and_then(|step| match step.goal {
        Goal::Tick(at) if at.edge <= end.edge => Some((step, at)),
        _ => None,
    });
    let target = timed.map_or(end, |(_, at)| at);
    let mut output = Output { video, pcm };
    let mut stops = Vec::new();
    let reached = match &mut debugger.inspect {
        Some(inspect) if inspect.obs.stopping() => {
            let equality = debugger
                .equality
                .get_or_insert_with(|| Box::new(system.slot()));
            inspect.stopping = true;
            inspect.obs.progress.running = system.coleco_instruction_address();
            let outcome = system.run_coleco_stoppable(
                &mut **inspect,
                target,
                StopWorkspace {
                    recovery,
                    equality: &mut **equality,
                    receipts: None,
                },
                &mut output,
            );
            match outcome {
                top_core::RunOutcome::Reached(cut) => cut == target,
                top_core::RunOutcome::Stopped { stops: found, .. } => {
                    inspect.resume.replace(&found);
                    stops = found;
                    true
                }
                _ => false,
            }
        }
        _ => {
            let outcome = system.run_coleco_with_output(&mut Play, target, recovery, &mut output);
            outcome == top_core::RunOutcome::Reached(target)
        }
    };
    if !reached {
        return Err(stopped(system.cut(), end));
    }
    let mut stops: Vec<_> = stops
        .into_iter()
        .map(|stop| {
            debugger.record(stop.rule_id, stop.at, stop.occurrence);
            DebugStop {
                source: CPU,
                at: stop.at,
                occurrence: stop.occurrence,
                rule_id: stop.rule_id,
                pending: stop.pending,
                detail: stop.reason.detail,
                location: Some(location_at(system.machine(), stop.reason.pc)),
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

impl Debugger {
    fn record(&mut self, id: RuleId, at: Time, occurrence: u64) {
        let Some(rule) = self
            .inspect
            .as_mut()
            .and_then(|inspect| inspect.obs.rules.get_mut(&id))
        else {
            return;
        };
        let hit = RuleHit {
            rule_id: id,
            source: 0,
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

    /// A field ended. A step that finds no goal ends after a bounded number
    /// of them.
    pub(super) fn expire_step(&mut self, end: Time, reason: &mut Option<StopReason>) {
        let Some(step) = self
            .inspect
            .as_mut()
            .and_then(|inspect| inspect.obs.progress.step.as_mut())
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

impl ColecoSession {
    fn machine(&self) -> &Machine {
        self.system.machine()
    }

    /// Give the stops without an instruction the one the processor stands at.
    pub(super) fn locate(&self, reason: &mut StopReason) {
        for stop in &mut reason.stops {
            stop.location
                .get_or_insert_with(|| self.location_at(self.pc()));
        }
    }

    fn pc(&self) -> u16 {
        self.system.coleco_instruction_address()
    }

    fn byte(&self, address: u16) -> u8 {
        byte_at(self.machine(), address)
    }

    fn location_at(&self, pc: u16) -> Location {
        location_at(self.machine(), pc)
    }

    fn install(&mut self, rule: Rule, old: Option<RuleId>) -> Result<RuleId, DebugError> {
        let (trigger, once) = Trigger::new(&rule)?;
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

    /// The first cut at which a later raster line has begun.
    fn next_line(&self) -> Result<Time, DebugError> {
        let line = u64::from(LINE_TICKS);
        (self.cut().edge / line + 1)
            .checked_mul(line)
            .map(|edge| Time { edge, ..self.cut() })
            .ok_or(DebugError::Unavailable)
    }

    /// Where a step over the present instruction ends. A block instruction
    /// that repeats starts again at its own address.
    fn over(&self) -> Goal {
        let pc = self.pc();
        let repeats = self.byte(pc) == 0xed
            && matches!(self.byte(pc.wrapping_add(1)), 0xb0..=0xb3 | 0xb8..=0xbb);
        if repeats {
            Goal::AtPc(pc.wrapping_add(2))
        } else {
            Goal::Next { over: true }
        }
    }

    fn goal(&self, unit: StepUnit) -> Result<Goal, DebugError> {
        match unit {
            StepUnit::Instruction { master: CPU } => Ok(Goal::Next { over: false }),
            StepUnit::Over { master: CPU } => Ok(self.over()),
            StepUnit::Out { master: CPU } => Ok(Goal::Out(self.machine().cpu_registers().sp)),
            StepUnit::RunTo { master: CPU, pc } => u16::try_from(pc)
                .map(Goal::AtPc)
                .map_err(|_| DebugError::InvalidTarget),
            StepUnit::Line => self.next_line().map(Goal::Tick),
            StepUnit::Field => self
                .field_target()
                .map(|field| Goal::Tick(field.target))
                .ok_or(DebugError::Unavailable),
            _ => Err(DebugError::Unsupported),
        }
    }

    fn write_storage(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        let start = self.range(space, address, bytes.len())?;
        let board = self.machine().board();
        let writes: Option<Vec<_>> = (start..)
            .zip(bytes)
            .map(|(offset, &byte)| {
                let (storage, offset) = match storage_of(space) {
                    Some(storage) => (storage, offset),
                    None => board.ram_at(u16::try_from(offset).ok()?)?,
                };
                Some((storage, offset, byte))
            })
            .collect();
        self.system
            .coleco_write_ram(&writes.ok_or(DebugError::Refused)?)
            .map_err(|_| DebugError::Refused)
    }

    /// The first offset of a range that lies inside a view.
    fn range(&self, space: AddressSpace, address: u64, len: usize) -> Result<usize, DebugError> {
        let size = self.memory_len(space).ok_or(DebugError::InvalidTarget)?;
        address
            .checked_add(len as u64)
            .filter(|&end| end <= size)
            .and_then(|_| usize::try_from(address).ok())
            .ok_or(DebugError::InvalidTarget)
    }
}

/// The register a poke names, among those [`z80_registers`] shows.
fn poked(name: &str) -> Result<DebugRegister, DebugError> {
    Ok(match name {
        "A" => DebugRegister::A,
        "F" => DebugRegister::F,
        "I" => DebugRegister::I,
        "R" => DebugRegister::R,
        "IM" => DebugRegister::Im,
        "BC" => DebugRegister::Bc,
        "DE" => DebugRegister::De,
        "HL" => DebugRegister::Hl,
        "IX" => DebugRegister::Ix,
        "IY" => DebugRegister::Iy,
        "PC" => DebugRegister::Pc,
        "SP" => DebugRegister::Sp,
        "WZ" => DebugRegister::Wz,
        "AF'" => DebugRegister::AfAlt,
        "BC'" => DebugRegister::BcAlt,
        "DE'" => DebugRegister::DeAlt,
        "HL'" => DebugRegister::HlAlt,
        "IFF1" => DebugRegister::Iff1,
        "IFF2" => DebugRegister::Iff2,
        _ => return Err(DebugError::InvalidTarget),
    })
}

fn cartridge_view(machine: &Machine) -> Option<ColecoCartridgeView> {
    let cartridge = machine.board().cartridge();
    let board = match cartridge.kind()? {
        BoardKind::Standard => ColecoCartridgeBoard::Standard,
        BoardKind::MegaCart => ColecoCartridgeBoard::MegaCart,
        BoardKind::Activision => ColecoCartridgeBoard::Activision,
    };
    let bank = machine.board().cartridge_bank();
    let eeprom = if let Cartridge::Activision(board) = cartridge {
        let lines = board.state().lines();
        Some(ColecoEepromLines {
            clock: lines.scl,
            data: lines.sda,
        })
    } else {
        None
    };
    Some(ColecoCartridgeView {
        board,
        bank: bank.map(|(bank, banks)| ColecoBankView { bank, banks }),
        eeprom,
    })
}

impl ColecoProbeExt for ColecoSession {
    fn coleco_board(&self) -> Result<ColecoBoardView, DebugError> {
        let machine = self.machine();
        let board = machine.board();
        let tick = self.cut().edge;
        let port = |port| ColecoPortView {
            joystick: board.controller_byte(port, ControllerMode::Joystick, tick),
            keypad: board.controller_byte(port, ControllerMode::Keypad, tick),
            pulse: board.one_shot(port, tick),
        };
        let module = board.module().map(|module| {
            let (sound_register, sound_registers) =
                board.module_sound_registers().unwrap_or_default();
            ColecoModuleView {
                upper_ram: module.state().upper_ram(),
                firmware_hidden: module.state().firmware_hidden(),
                sound_register,
                sound_registers,
            }
        });
        Ok(ColecoBoardView {
            keypad_half: board.controller_mode() == ControllerMode::Keypad,
            video_interrupt: board.nmi_asserted(),
            controller_interrupt: board.int_asserted(tick),
            reset: machine.reset_held(),
            ports: [port(ControllerPort::One), port(ControllerPort::Two)],
            cartridge: cartridge_view(machine),
            module,
        })
    }
}

impl Probe for ColecoSession {
    fn coleco_ext(&self) -> Option<&dyn ColecoProbeExt> {
        Some(self)
    }

    fn coleco_ext_mut(&mut self) -> Option<&mut dyn ColecoProbeExt> {
        Some(self)
    }

    fn cpus(&self) -> &[DebugCpu] {
        CPUS
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(CPU, "Z80A")]
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        SPACES
    }

    fn io_space(&self, master: SourceId) -> Option<AddressSpace> {
        (master == CPU).then_some(PORTS)
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        if space == MEMORY {
            return Some(0x1_0000);
        }
        let bytes = self.machine().board().storage(storage_of(space)?)?;
        Some(bytes.len() as u64)
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        let editable = |space: &AddressSpace| {
            let ram = matches!(storage_of(*space), Some(Storage::Ram | Storage::ModuleRam));
            *space == MEMORY || ram && self.memory_len(*space).is_some()
        };
        SPACES
            .iter()
            .map(|&(space, _)| space)
            .filter(editable)
            .collect()
    }

    fn supports_navigation(&self, master: SourceId) -> bool {
        master == CPU
    }

    fn steps_fields(&self) -> bool {
        true
    }

    /// The clock is the dot of the line. Line 0 is the first with a picture.
    fn beam(&self) -> Option<BeamPosition> {
        let field = self.video().field_ticks();
        let entered = self.cut().edge % field;
        let line = u64::from(LINE_TICKS);
        Some(BeamPosition {
            frame: self.cut().edge / field,
            line: u16::try_from(entered / line).ok()?,
            clock: u16::try_from(entered % line / DOT_TICKS as u64).ok()?,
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
        let goal = self.goal(unit)?;
        let id = self.debugger.next_id();
        let start = self.cut().edge;
        let sp = self.machine().cpu_registers().sp;
        self.debugger.watch().progress = Progress {
            step: Some(Step {
                id,
                unit,
                goal,
                start,
                fields: 0,
            }),
            sp,
            returned: false,
            running: self.pc(),
        };
        Ok(id)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.debugger.end_step();
        Ok(self.cut())
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        let start = self.range(space, address, out.len())?;
        if let Some(storage) = storage_of(space) {
            let bytes = self.machine().board().storage(storage);
            out.copy_from_slice(&bytes.ok_or(DebugError::InvalidTarget)?[start..][..out.len()]);
            return Ok(());
        }
        for (offset, byte) in (start..).zip(out) {
            *byte = self.byte(u16::try_from(offset).map_err(|_| DebugError::InvalidTarget)?);
        }
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        if master != CPU {
            return Err(DebugError::InvalidTarget);
        }
        Ok(z80_registers(*self.machine().cpu_registers()))
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        if master != CPU {
            return Err(DebugError::InvalidTarget);
        }
        Ok(self.location_at(self.pc()))
    }

    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        if master != CPU {
            return Err(DebugError::InvalidTarget);
        }
        let mut pc = u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)?;
        let mut lines = Vec::with_capacity(rows);
        for _ in 0..rows {
            let Location { bytes, .. } = self.location_at(pc);
            let Some(row) = listing::decode(Cpu::Z80, pc.into(), &bytes) else {
                break;
            };
            let text = row.instruction;
            let next = pc.wrapping_add(u16::try_from(bytes.len()).unwrap_or(1));
            lines.push(ListingLine {
                pc: pc.into(),
                bytes,
                label: None,
                text,
                target: None,
            });
            pc = next;
        }
        Ok(lines)
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        if master != CPU {
            return None;
        }
        listing::decode(Cpu::Z80, pc, bytes).map(|row| row.instruction)
    }

    fn field(&self) -> Option<top_host_api::Field<'_>> {
        self.capture.field()
    }

    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<top_host_api::LastWriter, DebugError> {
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
        match (lanes, u8::try_from(value)) {
            (1, Ok(byte)) => self.write_bytes(space, address, &[byte], at),
            _ => Err(DebugError::InvalidTarget),
        }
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

    fn poke_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        let shown = z80_registers(*self.machine().cpu_registers());
        let changes: Vec<_> = pokes
            .iter()
            .map(|poke| {
                let bits = shown
                    .iter()
                    .find(|shown| poke.master == CPU && shown.name == poke.name)
                    .map(|shown| shown.bits)
                    .ok_or(DebugError::InvalidTarget)?;
                if poke.value >> bits != 0 {
                    return Err(DebugError::InvalidTarget);
                }
                Ok((poked(poke.name)?, poke.value))
            })
            .collect::<Result<_, _>>()?;
        self.system
            .coleco_edit_registers(&changes)
            .map_err(|error| match error {
                DebugPokeError::Unavailable => DebugError::Unavailable,
                DebugPokeError::Refused => DebugError::Refused,
                DebugPokeError::InvalidTarget => DebugError::InvalidTarget,
            })
    }
}

#[cfg(test)]
#[path = "debug_tests.rs"]
mod tests;
