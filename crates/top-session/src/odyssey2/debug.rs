// SPDX-License-Identifier: MPL-2.0
//! Odyssey² debugger session: the 8048's registers and code, the memories,
//! breakpoints, watchpoints and steps.
//!
//! - **Addresses.** An address space is a [`Space`] of the machine. A code
//!   address is what the program counter holds, and a listing shows the bank
//!   that is selected now, with the offset in the cartridge image. The image
//!   is an address space of the session, and address 0 of the ports is the
//!   number of the bank.
//! - **Breakpoints** stop before the instruction. **Watchpoints** stop at the
//!   end of the machine cycle of the access; the machine reports nothing
//!   before one. The internal RAM reports only writes that change a byte
//!   (`top_core::odyssey2::debug`). An execution breakpoint in the image stops
//!   only in the bank that holds it. Conditions, counts and marks are refused.
//! - **Steps.** "Over" waits for the instruction behind a `CALL`, and "out"
//!   for an instruction with one return address less, both by the stack
//!   pointer, which has three bits: a program that uses all eight levels can
//!   end a step early. An instruction step at a pending interrupt enters the
//!   handler. A line or a field ends at a known tick.
//! - **Video log.** While it is on, the writes to the video chip in the
//!   present field are kept (`video_log`).
//! - **Edits** reach both RAMs, and A, T, PSW, F1 and PC between two
//!   instructions. They write storage and make no access.
//!
//! A stop inside a field keeps the picture and the sound so far, and the next
//! run continues the same field.

use alloc::{
    boxed::Box,
    collections::{BTreeMap, VecDeque},
    format,
    string::{String, ToString},
    vec::Vec,
};

use top_core::{
    Apply, CycleKind, Event, Flow, Inspect, Observer, Play, ProbeEvent, Rewind, RuleMatch, Slot,
    System, TableKind, Time,
    av::{self, FrameSink, Retain},
    odyssey2::{
        Board, FieldTarget, Machine, Odyssey2, Odyssey2Ext,
        debug::{Space, access_address},
    },
    run::StopWorkspace,
};
use top_host_api::{
    AccessFilter, AccessKind, AccessPhase, AccessSpace, AddressSpace, BeamPosition, DebugCpu,
    DebugError, DebugStop, ListingLine, Location, Odyssey2ProbeExt, Probe, Register, RegisterPoke,
    Rule, RuleAction, RuleHit, RuleHitCategory, RuleId, RuleOptions, RuleSelector, RuleStatus,
    RuleTrigger, SourceId, StepUnit, StopDetail, StopReason,
};

use super::{Odyssey2Session, video_log::VideoLog};
use crate::{Pcm, debug::STEP_FIELDS, system::stopped};

pub(super) const CPU: SourceId = SourceId(0);
const MAX_HITS: usize = 128;

const fn space_id(space: Space) -> AddressSpace {
    AddressSpace(space as u32)
}

const CPUS: &[DebugCpu] = &[DebugCpu {
    source: CPU,
    name: "8048",
    address_digits: 3,
    space: space_id(Space::Program),
    ram_start: 0,
}];

/// The cartridge image, whatever bank the program sees.
pub(super) const CARTRIDGE: AddressSpace = AddressSpace(0x100);

/// The cartridge comes last, for a console without one.
const SPACES: &[(AddressSpace, &str)] = &[
    (space_id(Space::Program), "Program"),
    (space_id(Space::Internal), "Internal RAM"),
    (space_id(Space::External), "External RAM"),
    (space_id(Space::Video), "Video chip"),
    (space_id(Space::Port), "Ports"),
    (CARTRIDGE, "Cartridge ROM"),
];

/// The storage behind an address space of [`SPACES`].
fn storage(space: AddressSpace) -> Result<Space, DebugError> {
    Space::ALL
        .into_iter()
        .find(|&known| space_id(known) == space)
        .filter(|_| SPACES.iter().any(|&(shown, _)| shown == space))
        .ok_or(DebugError::InvalidTarget)
}

/// What a rule waits for.
#[derive(Clone)]
enum Trigger {
    Pc(u16),
    Access(Space, AccessFilter),
    /// Instructions in a part of the cartridge image, or anywhere in program
    /// memory.
    Execute(AccessFilter),
}

/// How the program sees the cartridge.
#[derive(Clone, Copy)]
pub(super) struct Window {
    board: Board,
    bank: u8,
}

impl Window {
    fn of(machine: &Machine) -> Option<Self> {
        machine.cartridge().map(|(board, _)| Self {
            board,
            bank: machine.cartridge_bank(),
        })
    }

    fn offset(self, pc: u32) -> Option<u64> {
        let pc = u16::try_from(pc).ok()?;
        let offset = self.board.offset_in(self.bank.into(), pc)?;
        u64::try_from(offset).ok()
    }
}

impl Trigger {
    /// The trigger of a rule and whether it acts only once.
    fn new(rule: &Rule, image: u64) -> Result<(Self, bool), DebugError> {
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
            RuleSelector::ConditionalAccess { access, options } => {
                (Self::access(access, image)?, options)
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
                    &AccessFilter {
                        space: *space,
                        addresses: addresses.clone(),
                        kind: *kind,
                        lanes: *lanes,
                        phase: *phase,
                        value: *value,
                        status: *status,
                    },
                    image,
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

    fn pc(pc: u32) -> Result<Self, DebugError> {
        u16::try_from(pc)
            .ok()
            .filter(|&pc| pc < Space::Program.addresses())
            .map(Self::Pc)
            .ok_or(DebugError::InvalidTarget)
    }

    /// `image` is the length of the cartridge image.
    fn access(filter: &AccessFilter, image: u64) -> Result<Self, DebugError> {
        let AccessSpace::Architectural(space) = filter.space else {
            return Err(DebugError::Unsupported);
        };
        if filter.kind == AccessKind::Execute {
            return Self::execute(filter, space, image);
        }
        if space == CARTRIDGE {
            return Err(DebugError::Unsupported);
        }
        let space = storage(space)?;
        if filter.addresses.is_empty()
            || *filter.addresses.end() >= u64::from(space.addresses())
            || filter.value.is_some_and(|value| value > 0xff)
        {
            return Err(DebugError::InvalidTarget);
        }
        if filter.lanes > 1
            || filter.status.is_some()
            || filter.phase != AccessPhase::Post
            // The part does not show reads of its own RAM.
            || (space == Space::Internal && filter.kind == AccessKind::Read)
        {
            return Err(DebugError::Unsupported);
        }
        Ok(Self::Access(space, filter.clone()))
    }

    fn execute(filter: &AccessFilter, space: AddressSpace, image: u64) -> Result<Self, DebugError> {
        let len = if space == CARTRIDGE {
            image
        } else if space == space_id(Space::Program) {
            Space::Program.addresses().into()
        } else {
            return Err(DebugError::Unsupported);
        };
        if filter.addresses.is_empty() || *filter.addresses.end() >= len {
            return Err(DebugError::InvalidTarget);
        }
        if filter.lanes != 0
            || filter.value.is_some()
            || filter.status.is_some()
            || filter.phase != AccessPhase::Post
        {
            return Err(DebugError::Unsupported);
        }
        Ok(Self::Execute(filter.clone()))
    }

    fn matches(&self, event: &ProbeEvent, window: Option<Window>) -> Option<StopDetail> {
        match (self, *event) {
            (Self::Execute(filter), ProbeEvent::Insn { pc, .. }) => {
                let address = if filter.space == AccessSpace::Architectural(CARTRIDGE) {
                    window?.offset(pc)?
                } else {
                    pc.into()
                };
                filter
                    .addresses
                    .contains(&address)
                    .then_some(StopDetail::Access {
                        space: filter.space,
                        address,
                        kind: AccessKind::Execute,
                        lanes: 0,
                        phase: AccessPhase::Post,
                        value: None,
                        status: None,
                    })
            }
            (Self::Pc(want), ProbeEvent::Insn { pc, .. }) if pc == u32::from(*want) => {
                Some(StopDetail::Instruction { pc })
            }
            (
                Self::Access(space, filter),
                ProbeEvent::After {
                    addr, data, kind, ..
                },
            ) => {
                let kind = if kind == CycleKind::Write {
                    AccessKind::Write
                } else {
                    AccessKind::Read
                };
                let address = u64::from(addr.checked_sub(access_address(*space, 0))?);
                let value = u64::from(data);
                (kind == filter.kind
                    && filter.addresses.contains(&address)
                    && filter.value.is_none_or(|want| want == value))
                .then_some(StopDetail::Access {
                    space: filter.space,
                    address,
                    kind,
                    lanes: 1,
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
    /// An instruction or an interrupt entry ends.
    Boundary,
    /// An instruction starts at this address with this stack pointer, if one
    /// is given.
    AtPc(u16, Option<u8>),
    /// An instruction starts with this stack pointer.
    Stack(u8),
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

#[derive(Default)]
pub(super) struct Odyssey2Observer {
    rules: BTreeMap<RuleId, Armed>,
    step: Option<Step>,
    /// Stack pointer of the instruction that starts next.
    stack: u8,
    window: Option<Window>,
    /// Writes to the video chip in the present field, while the log is on.
    log: Option<VideoLog>,
}

impl Odyssey2Observer {
    /// Whether a run has to look for stops.
    fn stopping(&self) -> bool {
        self.step
            .is_some_and(|step| !matches!(step.goal, Goal::Tick(_)))
            || self.rules.values().any(|rule| !rule.status.disabled)
    }
}

impl Observer for Odyssey2Observer {
    type Reason = Vec<RuleMatch<StopDetail>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    /// The kernel drops the matches that the last stop already reported.
    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        if let ProbeEvent::After { addr, data, .. } = *event
            && addr == access_address(Space::Stack, 0)
        {
            self.stack = data.to_le_bytes()[0];
            return Flow::Continue;
        }
        if let (ProbeEvent::After { addr, data, .. }, Some(window)) = (*event, &mut self.window)
            && addr == access_address(Space::Port, 0)
        {
            window.bank = data.to_le_bytes()[0];
        }
        if let (
            ProbeEvent::After {
                addr,
                pc,
                data,
                kind: CycleKind::Write,
                at,
                ..
            },
            Some(log),
        ) = (*event, &mut self.log)
        {
            let address = addr.wrapping_sub(access_address(Space::Video, 0));
            if let Ok(address) = u8::try_from(address) {
                log.record(at.edge, pc, address, data.to_le_bytes()[0]);
            }
        }
        let mut stops: Vec<_> = self
            .rules
            .iter()
            .filter(|(_, rule)| !rule.status.disabled)
            .filter_map(|(&rule_id, rule)| {
                let reason = rule.trigger.matches(event, self.window)?;
                Some(RuleMatch { rule_id, reason })
            })
            .collect();
        if let Some(step) = self.step {
            let reached = match (step.goal, *event) {
                (Goal::Boundary, ProbeEvent::InsnEnd { at, .. }) => at > step.start,
                (Goal::AtPc(want, stack), ProbeEvent::Insn { pc, at, .. }) => {
                    at > step.start
                        && pc == u32::from(want)
                        && stack.is_none_or(|stack| stack == self.stack)
                }
                (Goal::Stack(stack), ProbeEvent::Insn { at, .. }) => {
                    at > step.start && stack == self.stack
                }
                _ => false,
            };
            if reached {
                stops.push(RuleMatch {
                    rule_id: step.id,
                    reason: StopDetail::Step(step.unit),
                });
            }
        }
        if stops.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(stops)
        }
    }
}

impl Rewind for Odyssey2Observer {
    type Mark = (u8, Option<Window>, usize);

    fn mark(&mut self) -> Self::Mark {
        let writes = self.log.as_ref().map_or(0, VideoLog::len);
        (self.stack, self.window, writes)
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        let writes;
        (self.stack, self.window, writes) = *mark;
        if let Some(log) = &mut self.log {
            log.truncate(writes);
        }
    }
}

/// The debugger's side of a session. None of it is machine state.
#[derive(Default)]
pub(super) struct Debugger {
    inspect: Option<Box<Inspect<Odyssey2Observer>>>,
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
            let logging = inspect.obs.log.is_some();
            // A new policy has no resume history.
            **inspect = trace();
            inspect.obs.rules = rules;
            inspect.obs.log = logging.then(VideoLog::default);
            for rule in inspect.obs.rules.values_mut() {
                rule.status = RuleStatus::default();
            }
        }
    }

    fn watch(&mut self) -> &mut Odyssey2Observer {
        &mut self.inspect.get_or_insert_with(|| Box::new(trace())).obs
    }

    /// A new field starts at the present cut.
    pub(super) fn open_field(&mut self, system: &System<Odyssey2>) {
        if let Some(log) = self
            .inspect
            .as_mut()
            .and_then(|inspect| inspect.obs.log.as_mut())
        {
            log.begin(system.cut(), system.machine().video());
        }
    }

    pub(super) fn log(&self) -> Option<&VideoLog> {
        self.inspect.as_ref()?.obs.log.as_ref()
    }

    /// Switch the log of writes to the video chip.
    pub(super) fn set_log(&mut self, on: bool, system: &System<Odyssey2>) {
        if on {
            self.watch().log = Some(VideoLog::default());
            self.open_field(system);
        } else if let Some(inspect) = &mut self.inspect {
            inspect.obs.log = None;
        }
    }

    fn step(&self) -> Option<Step> {
        self.inspect.as_ref()?.obs.step
    }

    fn end_step(&mut self) {
        if let Some(inspect) = &mut self.inspect {
            inspect.obs.step = None;
            if inspect.obs.rules.is_empty() && inspect.obs.log.is_none() {
                self.inspect = None;
            }
        }
    }

    fn next_id(&mut self) -> RuleId {
        self.serial += 1;
        self.serial
    }
}

fn trace() -> Inspect<Odyssey2Observer> {
    Inspect::trace(Odyssey2Observer::default(), TableKind::Exact)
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

/// Run to the end of a field, or to an earlier stop of the debugger. A stop
/// can come at the end of the field too.
pub(super) fn play(
    system: &mut System<Odyssey2>,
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
            inspect.obs.stack = system.machine().cpu().registers().stack_pointer();
            inspect.obs.window = Window::of(system.machine());
            inspect.stopping = true;
            let outcome = system.run_odyssey2_stoppable(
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
        Some(inspect) if inspect.obs.log.is_some() => {
            inspect.stopping = false;
            let outcome =
                system.run_odyssey2_with_output(&mut **inspect, target, recovery, &mut output);
            matches!(outcome, top_core::RunOutcome::Reached(cut) if cut == target)
        }
        _ => {
            let outcome = system.run_odyssey2_with_output(&mut Play, target, recovery, &mut output);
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

impl Odyssey2Session {
    fn machine(&self) -> &Machine {
        self.system.machine()
    }

    /// The cartridge as the board reads it.
    fn image(&self) -> Option<&[u8]> {
        self.machine().cartridge().map(|(_, image)| image)
    }

    /// Fill in where the processor stands at each stop.
    pub(super) fn locate(&self, reason: &mut StopReason) {
        let pc = self.machine().cpu().registers().pc;
        for stop in &mut reason.stops {
            stop.location = Some(self.location_at(pc));
        }
    }

    fn label(&self, pc: u16) -> Option<(String, u32)> {
        let offset = self.machine().cartridge_offset(pc)?;
        let bank = self.machine().cartridge_bank();
        Some((format!("Cartridge ${offset:04X}, bank {bank}"), 0))
    }

    fn location_at(&self, pc: u16) -> Location {
        let instruction = self.machine().instruction_at(pc);
        Location {
            pc: pc.into(),
            bytes: instruction.bytes[..usize::from(instruction.length())].to_vec(),
            complete: true,
            label: self.label(pc),
        }
    }

    fn install(&mut self, rule: Rule, old: Option<RuleId>) -> Result<RuleId, DebugError> {
        let image = self.image().map_or(0, <[u8]>::len);
        let image = u64::try_from(image).map_err(|_| DebugError::Unavailable)?;
        let (trigger, once) = Trigger::new(&rule, image)?;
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
        let grid = self.machine().timebase();
        // Power-on is one half dot into line 0.
        let position = self.cut().edge + grid.half_dot();
        let line = (position / grid.line() + 1)
            .checked_mul(grid.line())
            .ok_or(DebugError::Unavailable)?;
        Ok(Time {
            edge: (line - grid.half_dot()).next_multiple_of(grid.machine_cycle()),
            ..self.cut()
        })
    }

    fn goal(&self, unit: StepUnit) -> Result<Goal, DebugError> {
        let machine = self.machine();
        let registers = machine.cpu().registers();
        let stack = registers.stack_pointer();
        match unit {
            StepUnit::Instruction { master: CPU } => Ok(Goal::Boundary),
            StepUnit::Over { master: CPU } => {
                let instruction = machine.instruction_at(registers.pc);
                let call = machine.between_instructions()
                    && !machine.cpu().takes_interrupt()
                    && instruction.is_call();
                Ok(if call {
                    Goal::AtPc(instruction.next(), Some(stack))
                } else {
                    Goal::Boundary
                })
            }
            StepUnit::Out { master: CPU } => Ok(Goal::Stack(stack.wrapping_sub(1) & 7)),
            StepUnit::RunTo { master: CPU, pc } => match Trigger::pc(pc)? {
                Trigger::Pc(pc) => Ok(Goal::AtPc(pc, None)),
                Trigger::Access(..) | Trigger::Execute(_) => Err(DebugError::InvalidTarget),
            },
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
        if space == CARTRIDGE {
            return Err(DebugError::Refused);
        }
        let space = storage(space)?;
        let first = match space {
            Space::Internal => 0,
            Space::External => Space::Internal.addresses(),
            _ => return Err(DebugError::Refused),
        };
        let fits = u64::try_from(bytes.len())
            .ok()
            .and_then(|len| address.checked_add(len))
            .is_some_and(|end| end <= u64::from(space.addresses()));
        let start = u8::try_from(address + u64::from(first))
            .ok()
            .filter(|_| fits)
            .ok_or(DebugError::InvalidTarget)?;
        self.system
            .odyssey2_apply_ram_patches((start..=u8::MAX).zip(bytes.iter().copied()))
            .map_err(|_| DebugError::Refused)
    }
}

/// The registers a debugger shows, with their width.
fn register_file(machine: &Machine) -> [Register; 13] {
    let r = machine.cpu().registers();
    let base = usize::from(r.bank_base());
    let general = |index: usize| u64::from(r.ram[base + index]);
    [
        ("PC", 12, r.pc.into()),
        ("A", 8, r.a.into()),
        ("PSW", 8, r.psw_read().into()),
        ("T", 8, r.timer.into()),
        ("F1", 1, r.f1.into()),
        ("R0", 8, general(0)),
        ("R1", 8, general(1)),
        ("R2", 8, general(2)),
        ("R3", 8, general(3)),
        ("R4", 8, general(4)),
        ("R5", 8, general(5)),
        ("R6", 8, general(6)),
        ("R7", 8, general(7)),
    ]
    .map(|(name, bits, value)| Register { name, value, bits })
}

impl Probe for Odyssey2Session {
    fn cpus(&self) -> &[DebugCpu] {
        CPUS
    }

    fn odyssey2_ext(&self) -> Option<&dyn Odyssey2ProbeExt> {
        Some(self)
    }

    fn odyssey2_ext_mut(&mut self) -> Option<&mut dyn Odyssey2ProbeExt> {
        Some(self)
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(CPU, "8048")]
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        if self.image().is_some() {
            SPACES
        } else {
            &SPACES[..SPACES.len() - 1]
        }
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        if space == CARTRIDGE {
            return u64::try_from(self.image()?.len()).ok();
        }
        storage(space).ok().map(|space| space.addresses().into())
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        [Space::Internal, Space::External].map(space_id).to_vec()
    }

    fn supports_navigation(&self, master: SourceId) -> bool {
        master == CPU
    }

    fn steps_fields(&self) -> bool {
        true
    }

    /// The clock is the half dot of the line.
    fn beam(&self) -> Option<BeamPosition> {
        let grid = self.machine().timebase();
        let video = self.machine().video().registers();
        Some(BeamPosition {
            frame: self.cut().edge / grid.field(),
            line: video.line,
            clock: video.half_dot,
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

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        if space == CARTRIDGE {
            let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
            let image = self.image().ok_or(DebugError::InvalidTarget)?;
            let bytes = image.get(start..).and_then(|rest| rest.get(..out.len()));
            out.copy_from_slice(bytes.ok_or(DebugError::InvalidTarget)?);
            return Ok(());
        }
        let space = storage(space)?;
        for (address, byte) in (address..).zip(out) {
            *byte = u16::try_from(address)
                .ok()
                .and_then(|address| self.machine().peek(space, address))
                .ok_or(DebugError::InvalidTarget)?;
        }
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        if master != CPU {
            return Err(DebugError::InvalidTarget);
        }
        Ok(register_file(self.machine()).to_vec())
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        if master != CPU {
            return Err(DebugError::InvalidTarget);
        }
        Ok(self.location_at(self.machine().cpu().registers().pc))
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
        let Trigger::Pc(mut pc) = Trigger::pc(pc)? else {
            return Err(DebugError::InvalidTarget);
        };
        Ok((0..rows)
            .map(|_| {
                let instruction = self.machine().instruction_at(pc);
                let Location { bytes, label, .. } = self.location_at(pc);
                pc = instruction.next();
                ListingLine {
                    pc: instruction.address.into(),
                    bytes,
                    label,
                    text: instruction.to_string(),
                    target: None,
                }
            })
            .collect())
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        if master != CPU {
            return None;
        }
        let mut instruction = self.machine().instruction_at(u16::try_from(pc).ok()?);
        instruction.bytes = [*bytes.first()?, bytes.get(1).copied().unwrap_or(0)];
        (bytes.len() >= usize::from(instruction.length())).then(|| instruction.to_string())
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
        let value = u8::try_from(value).map_err(|_| DebugError::InvalidTarget)?;
        if lanes != 1 {
            return Err(DebugError::InvalidTarget);
        }
        self.write_bytes(space, address, &[value], at)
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
        if !self.machine().between_instructions() {
            return Err(DebugError::Unavailable);
        }
        let mut registers = self.machine().cpu().snapshot();
        for poke in pokes {
            let shown = register_file(self.machine())
                .into_iter()
                .find(|shown| poke.master == CPU && shown.name == poke.name)
                .ok_or(DebugError::InvalidTarget)?;
            if poke.value >> shown.bits != 0 {
                return Err(DebugError::InvalidTarget);
            }
            let word = u16::try_from(poke.value).map_err(|_| DebugError::InvalidTarget)?;
            let byte = word.to_le_bytes()[0];
            match poke.name {
                "PC" => registers.pc = word,
                "A" => registers.a = byte,
                // Bit 3 is no storage and always reads as one.
                "PSW" => registers.psw = byte & !0x08,
                "T" => registers.timer = byte,
                "F1" => registers.f1 = byte != 0,
                name => {
                    let index = name
                        .strip_prefix('R')
                        .and_then(|index| index.parse::<u8>().ok())
                        .ok_or(DebugError::InvalidTarget)?;
                    registers.ram[usize::from(registers.bank_base() + index)] = byte;
                }
            }
        }
        self.system
            .odyssey2_edit_cpu(&registers)
            .map_err(|_| DebugError::Refused)
    }
}

#[cfg(test)]
#[path = "debug_tests.rs"]
mod tests;
