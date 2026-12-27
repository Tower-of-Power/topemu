// SPDX-License-Identifier: MPL-2.0
//! Intellivision debugger session: the CP1610's registers and code, the
//! memories, breakpoints, watchpoints and steps.
//!
//! - **Addresses.** The processor counts in 16-bit words. Code addresses,
//!   breakpoints and watchpoints are word addresses, and a watchpoint has the
//!   whole word. The memory views are byte offsets, like every other memory
//!   view: a word is two bytes, the high one first, and a memory of eight bits
//!   is one byte for each word. The 64K words of the bus are two views.
//! - **Reads** of a view show what the storage holds, also while the STIC
//!   keeps the processor out (`Board::peek`).
//! - **Breakpoints** stop before the instruction. **Watchpoints** stop at the
//!   end of the machine cycle of the access; the machine reports nothing
//!   before one. Conditions, counts and marks are refused.
//! - **Steps.** "Over" and "out" follow the calls and returns that the machine
//!   reports, so "over" also ends where a routine returns past the arguments
//!   behind its call. The processor has no return instruction: a jump through
//!   a register looks like one, and can end the step early. An instruction
//!   step at a pending interrupt enters the handler. A line or a field ends
//!   at a known tick.
//! - **Listing.** `SDBD` makes the immediate operand of the next instruction
//!   one word longer. A listing that starts right behind one takes the latch
//!   of the processor at the program counter, and elsewhere guesses from the
//!   sixteen words before.
//! - **Edits** reach the RAMs, those of the cartridge too, and the registers
//!   between two instructions. They write storage and make no access.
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
    intv::{
        FieldTarget, Intellivision, IntellivisionExt, Machine,
        debug::{FLOW, Instruction},
    },
    run::StopWorkspace,
};
use top_host_api::{
    AccessFilter, AccessKind, AccessPhase, AccessSpace, AddressSpace, BeamPosition, DebugCpu,
    DebugError, DebugStop, IntvProbeExt, IntvSoundView, IntvSpeechView, IntvSticView, ListingLine,
    Location, Probe, Register, RegisterFlag, RegisterPoke, Rule, RuleAction, RuleHit,
    RuleHitCategory, RuleId, RuleOptions, RuleSelector, RuleStatus, RuleTrigger, SourceId,
    StepUnit, StopDetail, StopReason,
};

use super::IntvSession;
use crate::{Pcm, debug::STEP_FIELDS, system::stopped};

const CPU: SourceId = SourceId(0);
const MAX_HITS: usize = 128;
/// Byte lanes of a word.
const WORD_LANES: u8 = 3;

/// The bus of the processor. As the space of a rule it takes word addresses.
pub(super) const BUS: AddressSpace = AddressSpace(0);
pub(super) const SYSTEM_RAM: AddressSpace = AddressSpace(2);
pub(super) const SCRATCH_RAM: AddressSpace = AddressSpace(3);
pub(super) const GRAM: AddressSpace = AddressSpace(4);

const CPUS: &[DebugCpu] = &[DebugCpu {
    source: CPU,
    name: "CP1610",
    address_digits: 4,
    space: BUS,
    // System RAM.
    ram_start: 0x0400,
}];

/// A memory view.
struct View {
    /// Bus address of its first word.
    start: u16,
    words: u32,
    /// Bytes shown for each word.
    width: u32,
    editable: bool,
}

const SPACES: &[(AddressSpace, &str)] = &[
    (BUS, "Bus $0000-$7FFF"),
    (AddressSpace(1), "Bus $8000-$FFFF"),
    (SYSTEM_RAM, "System RAM"),
    (SCRATCH_RAM, "Scratch RAM"),
    (GRAM, "Graphics RAM"),
    (AddressSpace(5), "Graphics ROM"),
];

/// The views of [`SPACES`], in the same order.
const VIEWS: [View; SPACES.len()] = [
    View::new(0x0000, 0x8000, 2, true),
    View::new(0x8000, 0x8000, 2, true),
    View::new(0x0200, 0x0160, 2, true),
    View::new(0x0100, 0x00f0, 1, true),
    View::new(0x3800, 0x0200, 1, true),
    View::new(0x3000, 0x0800, 1, false),
];

impl View {
    const fn new(start: u16, words: u32, width: u32, editable: bool) -> Self {
        Self {
            start,
            words,
            width,
            editable,
        }
    }

    fn find(space: AddressSpace) -> Result<&'static Self, DebugError> {
        VIEWS.get(space.0 as usize).ok_or(DebugError::InvalidTarget)
    }

    const fn len(&self) -> u64 {
        self.words as u64 * self.width as u64
    }

    /// The word behind a byte, and which of its bytes it is.
    fn locate(&self, offset: u64) -> Result<(u16, usize), DebugError> {
        let offset = u32::try_from(offset)
            .ok()
            .filter(|&offset| u64::from(offset) < self.len())
            .ok_or(DebugError::InvalidTarget)?;
        let word = u16::try_from(offset / self.width).map_err(|_| DebugError::InvalidTarget)?;
        // A view of one byte shows the low one.
        let byte = if self.width == 1 { 1 } else { offset % 2 };
        Ok((self.start + word, byte as usize))
    }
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
        let AccessSpace::Architectural(space) = filter.space else {
            return Err(DebugError::Unsupported);
        };
        if space != BUS
            || filter.addresses.is_empty()
            || *filter.addresses.end() > u64::from(u16::MAX)
            || filter
                .value
                .is_some_and(|value| value > u64::from(u16::MAX))
        {
            return Err(DebugError::InvalidTarget);
        }
        // Every access drives both bytes of the word.
        if filter.lanes > WORD_LANES
            || filter.status.is_some()
            || filter.kind == AccessKind::Execute
            || filter.phase != AccessPhase::Post
        {
            return Err(DebugError::Unsupported);
        }
        Ok(Self::Access(filter.clone()))
    }

    fn matches(&self, event: &ProbeEvent) -> Option<StopDetail> {
        match (self, *event) {
            (Self::Pc(want), ProbeEvent::Insn { pc, .. }) if pc == u32::from(*want) => {
                Some(StopDetail::Instruction { pc })
            }
            (
                Self::Access(filter),
                ProbeEvent::After {
                    addr, data, kind, ..
                },
            ) => {
                let kind = if kind == CycleKind::Write {
                    AccessKind::Write
                } else {
                    AccessKind::Read
                };
                let address = u64::from(addr);
                let value = u64::from(data);
                (kind == filter.kind
                    && filter.addresses.contains(&address)
                    && filter.value.is_none_or(|want| want == value))
                .then_some(StopDetail::Access {
                    space: filter.space,
                    address,
                    kind,
                    lanes: WORD_LANES,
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
    /// An instruction starts at this address.
    AtPc(u16),
    /// An instruction starts at this call level or one further out. The level
    /// is 0 where the step begins.
    Level(i32),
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
pub(super) struct IntvObserver {
    rules: BTreeMap<RuleId, Armed>,
    step: Option<Step>,
    /// Calls since the step began, less the returns.
    level: i32,
}

impl IntvObserver {
    /// Whether a run has to look for stops.
    fn stopping(&self) -> bool {
        self.step
            .is_some_and(|step| !matches!(step.goal, Goal::Tick(_)))
            || self.rules.values().any(|rule| !rule.status.disabled)
    }
}

impl Observer for IntvObserver {
    type Reason = Vec<RuleMatch<StopDetail>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    /// The kernel drops the matches that the last stop already reported.
    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        if let ProbeEvent::After {
            addr: FLOW, data, ..
        } = *event
        {
            let change = if data == 0 { -1 } else { 1 };
            self.level = self.level.saturating_add(change);
            return Flow::Continue;
        }
        let mut stops: Vec<_> = self
            .rules
            .iter()
            .filter(|(_, rule)| !rule.status.disabled)
            .filter_map(|(&rule_id, rule)| {
                let reason = rule.trigger.matches(event)?;
                Some(RuleMatch { rule_id, reason })
            })
            .collect();
        if let Some(step) = self.step {
            let reached = match (step.goal, *event) {
                (Goal::Boundary, ProbeEvent::InsnEnd { at, .. }) => at > step.start,
                (Goal::AtPc(want), ProbeEvent::Insn { pc, at, .. }) => {
                    at > step.start && pc == u32::from(want)
                }
                (Goal::Level(level), ProbeEvent::Insn { at, .. }) => {
                    at > step.start && self.level <= level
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

impl Rewind for IntvObserver {
    type Mark = i32;

    fn mark(&mut self) -> i32 {
        self.level
    }

    fn rewind(&mut self, mark: &i32) {
        self.level = *mark;
    }
}

/// The debugger's side of a session. None of it is machine state.
#[derive(Default)]
pub(super) struct Debugger {
    inspect: Option<Box<Inspect<IntvObserver>>>,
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

    fn watch(&mut self) -> &mut IntvObserver {
        &mut self.inspect.get_or_insert_with(|| Box::new(trace())).obs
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
}

fn trace() -> Inspect<IntvObserver> {
    Inspect::trace(IntvObserver::default(), TableKind::Exact)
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
    system: &mut System<Intellivision>,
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
            let outcome = system.run_intv_stoppable(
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
            let outcome = system.run_intv_with_output(&mut Play, target, recovery, &mut output);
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

impl IntvSession {
    pub(super) fn machine(&self) -> &Machine {
        self.system.machine()
    }

    /// Fill in where the processor stands at each stop.
    pub(super) fn locate(&self, reason: &mut StopReason) {
        let pc = self.pc();
        for stop in &mut reason.stops {
            stop.location = Some(self.location_at(pc));
        }
    }

    fn pc(&self) -> u16 {
        self.machine().cpu().registers().r[7]
    }

    fn label(&self, pc: u16) -> Option<(String, u32)> {
        let offset = self.machine().board().cartridge_offset(pc)?;
        Some((format!("Cartridge ${offset:04X}"), 0))
    }

    fn location_at(&self, pc: u16) -> Location {
        Location {
            pc: pc.into(),
            bytes: bytes(&self.machine().instruction_at(pc)),
            complete: true,
            label: self.label(pc),
        }
    }

    const fn admit_debug(&self) -> Result<(), DebugError> {
        if self.gate.forced {
            Err(DebugError::Refused)
        } else {
            Ok(())
        }
    }

    fn install(&mut self, rule: Rule, old: Option<RuleId>) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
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
        let line = self.video().ticks_per_line();
        (self.cut().edge / line + 1)
            .checked_mul(line)
            .map(|edge| Time { edge, ..self.cut() })
            .ok_or(DebugError::Unavailable)
    }

    fn goal(&self, unit: StepUnit) -> Result<Goal, DebugError> {
        match unit {
            StepUnit::Instruction { master: CPU } => Ok(Goal::Boundary),
            StepUnit::Over { master: CPU } => {
                let machine = self.machine();
                let call =
                    machine.starts_instruction() && machine.instruction_at(self.pc()).is_call();
                Ok(if call { Goal::Level(0) } else { Goal::Boundary })
            }
            StepUnit::Out { master: CPU } => Ok(Goal::Level(-1)),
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
        self.admit_debug()?;
        let view = View::find(space)?;
        if !view.editable {
            return Err(DebugError::Refused);
        }
        let mut writes: Vec<(u16, u16)> = Vec::new();
        for (offset, &byte) in (address..).zip(bytes) {
            let (word, lane) = view.locate(offset)?;
            if writes.last().is_none_or(|&(last, _)| last != word) {
                writes.push((word, self.machine().board().peek(word)));
            }
            if let Some((_, value)) = writes.last_mut() {
                let mut pair = value.to_be_bytes();
                pair[lane] = byte;
                *value = u16::from_be_bytes(pair);
            }
        }
        self.system
            .intv_write_ram(&writes)
            .map_err(|_| DebugError::Refused)?;
        if !bytes.is_empty() {
            self.gate.record_outside_write();
            self.sync_system_ram();
        }
        Ok(())
    }
}

/// The words of an instruction, high byte first.
fn bytes(instruction: &Instruction) -> Vec<u8> {
    instruction
        .words()
        .iter()
        .flat_map(|word| word.to_be_bytes())
        .collect()
}

/// The registers a debugger shows, with their width.
fn register_file(machine: &Machine) -> [Register; 11] {
    let registers = machine.cpu().registers();
    let general = |index: usize| u64::from(registers.r[index]);
    [
        ("R0", 16, general(0)),
        ("R1", 16, general(1)),
        ("R2", 16, general(2)),
        ("R3", 16, general(3)),
        ("R4", 16, general(4)),
        ("R5", 16, general(5)),
        ("R6", 16, general(6)),
        ("R7", 16, general(7)),
        (STATUS, 8, registers.flags.into()),
        ("I", 1, registers.interrupt_enable.into()),
        ("D", 1, registers.double_byte.into()),
    ]
    .map(|(name, bits, value)| Register { name, value, bits })
}

/// The flags, in the bits that `GSWD` stores.
const STATUS: &str = "SW";
const STATUS_FLAGS: &[RegisterFlag] = &[
    RegisterFlag { name: "S", bit: 7 },
    RegisterFlag { name: "Z", bit: 6 },
    RegisterFlag { name: "O", bit: 5 },
    RegisterFlag { name: "C", bit: 4 },
];

impl IntvProbeExt for IntvSession {
    fn intv_stic(&self) -> Result<IntvSticView, DebugError> {
        Ok(super::stic_view::view(self.machine().board()))
    }

    fn intv_sound(&self) -> Result<IntvSoundView, DebugError> {
        Ok(super::sound_view::view(self.machine().board()))
    }

    fn intv_speech_attached(&self) -> bool {
        self.machine().board().voice().is_some()
    }

    fn intv_speech(&self) -> Result<IntvSpeechView, DebugError> {
        super::speech_view::view(self.machine().board())
    }
}

impl Probe for IntvSession {
    fn cpus(&self) -> &[DebugCpu] {
        CPUS
    }

    fn intv_ext(&self) -> Option<&dyn IntvProbeExt> {
        Some(self)
    }

    fn intv_ext_mut(&mut self) -> Option<&mut dyn IntvProbeExt> {
        Some(self)
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(CPU, "CP1610")]
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        SPACES
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        View::find(space).ok().map(View::len)
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        SPACES
            .iter()
            .zip(&VIEWS)
            .filter_map(|(&(space, _), view)| view.editable.then_some(space))
            .collect()
    }

    fn supports_navigation(&self, master: SourceId) -> bool {
        master == CPU
    }

    fn steps_fields(&self) -> bool {
        true
    }

    /// The clock is the pixel of the line.
    fn beam(&self) -> Option<BeamPosition> {
        let video = self.video();
        let field_ticks = video.ticks_per_frame();
        let line = video.ticks_per_line();
        let pixel = video.ticks_per_crystal();
        let end = self.system.intv_field_target()?.target.edge;
        let left = end - self.cut().edge;
        let entered = field_ticks - left;
        Some(BeamPosition {
            frame: end / field_ticks,
            line: u16::try_from(entered / line).ok()?,
            clock: u16::try_from(entered % line / pixel).ok()?,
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
        self.admit_debug()?;
        let goal = self.goal(unit)?;
        let id = self.debugger.next_id();
        let start = self.cut().edge;
        let watch = self.debugger.watch();
        watch.level = 0;
        watch.step = Some(Step {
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
        let view = View::find(space)?;
        // Nothing is written for a range that leaves the view.
        if let Some(last) = (out.len() as u64).checked_sub(1) {
            let last = address.checked_add(last).ok_or(DebugError::InvalidTarget)?;
            view.locate(last)?;
        }
        for (offset, byte) in (address..).zip(out) {
            let (word, lane) = view.locate(offset)?;
            *byte = self.machine().board().peek(word).to_be_bytes()[lane];
        }
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        if master != CPU {
            return Err(DebugError::InvalidTarget);
        }
        Ok(register_file(self.machine()).to_vec())
    }

    fn register_flags(&self, master: SourceId, register: &str) -> &'static [RegisterFlag] {
        if master == CPU && register == STATUS {
            STATUS_FLAGS
        } else {
            &[]
        }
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
        let pc = u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)?;
        let mut instruction = self.machine().instruction_at(pc);
        Ok((0..rows)
            .map(|_| {
                let line = ListingLine {
                    pc: instruction.address().into(),
                    bytes: bytes(&instruction),
                    label: self.label(instruction.address()),
                    text: instruction.to_string(),
                    target: None,
                };
                instruction = self.machine().instruction_after(&instruction);
                line
            })
            .collect())
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        if master != CPU {
            return None;
        }
        let words: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect();
        Instruction::from_words(u16::try_from(pc).ok()?, &words).map(|it| it.to_string())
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
        // One byte of a view, or a whole word.
        let bytes = u16::try_from(value)
            .map_err(|_| DebugError::InvalidTarget)?
            .to_be_bytes();
        match lanes {
            1 if bytes[0] == 0 => self.write_bytes(space, address, &bytes[1..], at),
            WORD_LANES => self.write_bytes(space, address, &bytes, at),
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
        self.admit_debug()?;
        if !self.machine().between_instructions() {
            return Err(DebugError::Unavailable);
        }
        let mut registers = *self.machine().cpu().registers();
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
                STATUS => registers.flags = byte,
                "I" => registers.interrupt_enable = byte != 0,
                "D" => registers.double_byte = byte != 0,
                name => {
                    let register = name
                        .strip_prefix('R')
                        .and_then(|index| registers.r.get_mut(index.parse::<usize>().ok()?))
                        .ok_or(DebugError::InvalidTarget)?;
                    *register = word;
                }
            }
        }
        self.system
            .intv_edit_registers(&registers)
            .map_err(|_| DebugError::Refused)?;
        if !pokes.is_empty() {
            self.gate.record_outside_write();
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "debug_tests.rs"]
mod tests;
