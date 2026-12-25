// SPDX-License-Identifier: MPL-2.0
//! Virtual Boy debugger session: the processor's registers and code, the
//! memories, breakpoints, watchpoints and steps.
//!
//! - **Addresses.** The first address space is what the processor sees, with
//!   32-bit addresses of which the board uses 27. Rules compare those 27, so a
//!   breakpoint or a watchpoint holds in every mirror of the whole map. The
//!   other spaces are single memories, counted from zero, and their rules
//!   hold wherever the memory answers.
//! - **Breakpoints** stop before the instruction. **Watchpoints** stop one
//!   processor clock after the access; there is no event before one.
//!   A word is two accesses of 16 bits, and each has its own value. Conditions,
//!   counts and marks are refused.
//! - **Registers** are those that the instruction to come will find
//!   (`top_core::vb::debug`). Between two instructions, and before an
//!   instruction has an effect, they can be edited.
//! - **Steps.** "Over" waits for the return address of a `JAL` with the same
//!   stack pointer (r3), "out" for the `JMP [r31]` or `RETI` of the present
//!   level. A step at a pending interrupt enters the handler.
//! - **Memory edits** reach the video, work and battery RAM. They write
//!   storage and make no access.
//!
//! A stop inside a frame keeps the picture and the sound so far, and the next
//! run continues the same frame.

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
    pcfx::PcfxRetirement,
    run::StopWorkspace,
    vb::{
        FrameTarget, VirtualBoy, VirtualBoyExt,
        debug::{ADDRESS_MASK, CPU as MASTER, EXCEPTION, Nvc, NvcCpu, Storage, same_address},
        machine::Machine,
    },
};
use top_host_api::{
    AccessFilter, AccessKind, AccessPhase, AccessSpace, AddressSpace, DebugCpu, DebugError,
    DebugStop, ListingLine, Location, Probe, Register, RegisterPoke, Rule, RuleAction, RuleHit,
    RuleHitCategory, RuleId, RuleOptions, RuleSelector, RuleStatus, RuleTrigger, SourceId,
    StepUnit, StopDetail, StopReason, VbProbeExt,
};
use top_probe::v810;

use super::{
    VbSession,
    colour::{Colours, Levels, Origins},
};
use crate::{
    Pcm,
    debug::{STEP_FIELDS, pcfx::Step},
    system::stopped,
};

const CPU: SourceId = SourceId(MASTER as u32);
const MAX_HITS: usize = 128;

/// What the processor addresses.
const BUS: AddressSpace = AddressSpace(0);
const VIDEO: AddressSpace = AddressSpace(1);
const WORK_RAM: AddressSpace = AddressSpace(2);
const PAK_RAM: AddressSpace = AddressSpace(3);
const PAK_ROM: AddressSpace = AddressSpace(4);
const BUS_BYTES: u64 = 1 << 32;

const CPUS: &[DebugCpu] = &[DebugCpu {
    source: CPU,
    name: "V810",
    address_digits: 8,
    space: BUS,
    ram_start: Storage::WorkRam.base(),
}];

const SPACES: &[(AddressSpace, &str)] = &[
    (BUS, "Processor bus"),
    (VIDEO, "Video memory"),
    (WORK_RAM, "Work RAM"),
    (PAK_RAM, "Game pak RAM"),
    (PAK_ROM, "Game pak ROM"),
];

/// System registers that only this processor has, or shows by number.
const OWN_REGISTERS: [(u8, &str); 3] = [(29, "SR29"), (30, "SR30"), (31, "SR31")];

fn cpu(master: SourceId) -> Result<(), DebugError> {
    if master == CPU {
        Ok(())
    } else {
        Err(DebugError::InvalidTarget)
    }
}

/// An address space and its size.
#[derive(Clone, Copy)]
enum Window {
    Bus,
    Memory { storage: Storage, len: u32 },
}

impl Window {
    fn new(machine: &Machine, space: AddressSpace) -> Result<Self, DebugError> {
        let storage = match space {
            BUS => return Ok(Self::Bus),
            VIDEO => Storage::Video,
            WORK_RAM => Storage::WorkRam,
            PAK_RAM => Storage::PakRam,
            PAK_ROM => Storage::PakRom,
            _ => return Err(DebugError::InvalidTarget),
        };
        let len = machine
            .storage_len(storage)
            .ok_or(DebugError::Unavailable)?;
        Ok(Self::Memory { storage, len })
    }

    fn len(self) -> u64 {
        match self {
            Self::Bus => BUS_BYTES,
            Self::Memory { len, .. } => len.into(),
        }
    }

    /// The processor's address of the first of `count` bytes in the space.
    fn address(self, at: u64, count: usize) -> Result<u32, DebugError> {
        let base = match self {
            Self::Bus => 0,
            Self::Memory { storage, .. } => storage.base(),
        };
        u64::try_from(count)
            .ok()
            .and_then(|count| at.checked_add(count))
            .filter(|&end| end <= self.len())
            .and_then(|_| u32::try_from(at).ok())
            .map(|at| base + at)
            .ok_or(DebugError::InvalidTarget)
    }

    /// Whether the byte at a processor address is one of `wanted`.
    fn covers(self, wanted: &core::ops::RangeInclusive<u64>, address: u32) -> bool {
        match self {
            // The range is shorter than a mirror, so one comparison of the
            // distance from its start is enough.
            Self::Bus => {
                let [start, end] = [*wanted.start(), *wanted.end()];
                let distance = u64::from(address).wrapping_sub(start) & u64::from(ADDRESS_MASK);
                distance <= end - start
            }
            Self::Memory { storage, len } => Storage::at(address).is_some_and(|(at, offset)| {
                at == storage && wanted.contains(&u64::from(offset % len))
            }),
        }
    }

    /// A processor address that [`Self::covers`] accepted, in the space.
    fn offset(self, address: u32) -> u64 {
        match self {
            Self::Bus => address.into(),
            Self::Memory { len, .. } => {
                Storage::at(address).map_or(0, |(_, offset)| u64::from(offset % len))
            }
        }
    }
}

/// What a rule waits for.
enum Trigger {
    Pc(u32),
    Access(Window, AccessFilter),
}

impl Trigger {
    /// The trigger of a rule and whether it acts only once.
    fn new(machine: &Machine, rule: &Rule) -> Result<(Self, bool), DebugError> {
        cpu(rule.source)?;
        let plain = RuleOptions::default();
        let (trigger, options) = match &rule.selector {
            RuleSelector::Instruction { pc } => (Self::pc(*pc)?, &plain),
            RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(pc),
                options,
            } => (Self::pc(*pc)?, options),
            RuleSelector::ConditionalAccess { access, options } => {
                (Self::access(machine, access)?, options)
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
                    machine,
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

    const fn pc(pc: u32) -> Result<Self, DebugError> {
        if pc & 1 == 0 {
            Ok(Self::Pc(pc))
        } else {
            Err(DebugError::InvalidTarget)
        }
    }

    fn access(machine: &Machine, filter: &AccessFilter) -> Result<Self, DebugError> {
        let AccessSpace::Architectural(space) = filter.space else {
            return Err(DebugError::Unsupported);
        };
        let window = Window::new(machine, space)?;
        let [start, end] = [*filter.addresses.start(), *filter.addresses.end()];
        if start > end
            || end >= window.len()
            || end - start > u64::from(ADDRESS_MASK)
            || filter.lanes > 3
            || filter.value.is_some_and(|value| value > 0xffff)
        {
            return Err(DebugError::InvalidTarget);
        }
        if filter.status.is_some()
            || filter.kind == AccessKind::Execute
            || filter.phase != AccessPhase::Post
        {
            return Err(DebugError::Unsupported);
        }
        Ok(Self::Access(window, filter.clone()))
    }

    fn matches(&self, event: &ProbeEvent) -> Option<StopDetail> {
        match (self, *event) {
            (Self::Pc(want), ProbeEvent::Insn { pc, .. }) if same_address(*want, pc) => {
                Some(StopDetail::Instruction { pc })
            }
            (
                Self::Access(window, filter),
                ProbeEvent::After {
                    addr,
                    size,
                    data,
                    kind,
                    ..
                },
            ) => {
                let kind = match kind {
                    CycleKind::Read | CycleKind::IoRead => AccessKind::Read,
                    CycleKind::Write | CycleKind::IoWrite => AccessKind::Write,
                    _ => return None,
                };
                let bytes = size as u32;
                // The bus is 16 bits wide.
                let lanes = if bytes == 1 { 1 << (addr & 1) } else { 3 };
                let value = u64::from(data);
                (kind == filter.kind
                    && (filter.lanes == 0 || filter.lanes & lanes != 0)
                    && filter.value.is_none_or(|want| want == value)
                    && (0..bytes)
                        .any(|byte| window.covers(&filter.addresses, addr.wrapping_add(byte))))
                .then_some(StopDetail::Access {
                    space: filter.space,
                    address: window.offset(addr),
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

/// A step in progress.
#[derive(Clone, Copy)]
pub(super) struct Walk {
    step: Step,
    /// Where it began. What happens at that clock is already on the screen.
    start: u64,
    /// The last instruction of the step retired.
    done: bool,
}

impl Walk {
    /// Whether the step ends before the instruction at `pc`.
    fn reached(&self, pc: u32, at: u64) -> bool {
        let there = match self.step.unit {
            StepUnit::RunTo { pc: want, .. } => same_address(want, pc),
            _ => self.done,
        };
        there && at > self.start
    }

    fn stop(&self, at: Time, detail: StopDetail) -> DebugStop {
        DebugStop {
            source: CPU,
            at,
            occurrence: 0,
            rule_id: self.step.id,
            pending: false,
            detail,
            location: None,
            activity: None,
        }
    }
}

#[derive(Default)]
pub(super) struct VbObserver {
    rules: BTreeMap<RuleId, Armed>,
    walk: Option<Walk>,
}

impl VbObserver {
    /// Whether a run has to look for stops.
    fn stopping(&self) -> bool {
        self.walk
            .is_some_and(|walk| walk.step.needs_scheduler_stop())
            || self.rules.values().any(|rule| !rule.status.disabled)
    }

    /// The step, for what happens after the clock where it began.
    fn walk_after(&mut self, at: u64) -> Option<&mut Walk> {
        self.walk.as_mut().filter(|walk| at > walk.start)
    }
}

impl Observer for VbObserver {
    type Reason = Vec<RuleMatch<StopDetail>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;

    fn event(&mut self, _: u8, _: &Event) {}

    fn apply(&mut self, resource: u16, effect: &Apply) {
        if resource == EXCEPTION
            && effect.sampled != 0
            && let Some(walk) = self.walk_after(effect.at.edge)
        {
            walk.step.exception();
        }
    }

    /// The record of a V810 instruction, which has the PC-FX's name.
    fn pcfx_retired(&mut self, retired: PcfxRetirement) {
        if let Some(walk) = self.walk_after(retired.at.edge) {
            walk.done |= walk.step.retirement(retired);
        }
    }

    /// The kernel drops the matches that the last stop already reported.
    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        let mut stops: Vec<_> = self
            .rules
            .iter()
            .filter(|(_, rule)| !rule.status.disabled)
            .filter_map(|(&rule_id, rule)| {
                let reason = rule.trigger.matches(event)?;
                Some(RuleMatch { rule_id, reason })
            })
            .collect();
        if let ProbeEvent::Insn { pc, at, .. } = *event
            && let Some(walk) = self.walk.filter(|walk| walk.reached(pc, at))
        {
            stops.push(RuleMatch {
                rule_id: walk.step.id,
                reason: StopDetail::Step(walk.step.unit),
            });
        }
        if stops.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(stops)
        }
    }
}

impl Rewind for VbObserver {
    type Mark = Option<Walk>;

    fn mark(&mut self) -> Self::Mark {
        self.walk
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.walk = *mark;
    }
}

/// The debugger's side of a session. None of it is machine state.
#[derive(Default)]
pub(super) struct Debugger {
    inspect: Option<Box<Inspect<VbObserver>>>,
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

    fn watch(&mut self) -> &mut VbObserver {
        &mut self.inspect.get_or_insert_with(|| Box::new(trace())).obs
    }

    fn walk(&self) -> Option<Walk> {
        self.inspect.as_ref()?.obs.walk
    }

    fn end_step(&mut self) {
        if let Some(inspect) = &mut self.inspect {
            inspect.obs.walk = None;
            if inspect.obs.rules.is_empty() {
                self.inspect = None;
            }
        }
    }

    fn next_id(&mut self) -> RuleId {
        self.serial += 1;
        self.serial
    }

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
            source: MASTER.into(),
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

    /// A frame ended, and with it a step of one frame. A step that finds no
    /// goal ends after a bounded number of them.
    pub(super) fn frame_ended(&mut self, end: Time, reason: &mut Option<StopReason>) {
        let Some(walk) = self
            .inspect
            .as_mut()
            .and_then(|inspect| inspect.obs.walk.as_mut())
        else {
            return;
        };
        let (unit, fields) = (walk.step.unit, walk.step.fields.saturating_add(1));
        walk.step.fields = fields;
        let detail = if unit == StepUnit::Field {
            StopDetail::Step(unit)
        } else if fields < STEP_FIELDS {
            return;
        } else {
            StopDetail::StepLimit { unit, fields }
        };
        let ended = walk.stop(end, detail);
        self.end_step();
        let reason = reason.get_or_insert_with(|| stopped(end, end));
        reason.step_pending = false;
        reason.stops.push(ended);
    }
}

fn trace() -> Inspect<VbObserver> {
    Inspect::trace(VbObserver::default(), TableKind::Exact)
}

/// Picture and sound of one frame, in a form that a stop can shorten.
struct Output<'a, 'frame> {
    video: &'a mut av::ViewWriter<'frame, 2>,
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

    fn pcm(&mut self, batch: av::PcmBatch<'_>) {
        av::AudioSink::push(self.pcm, batch);
    }
}

impl Retain for Output<'_, '_> {
    type Mark = ([av::FieldPrefix; 2], usize, bool);

    fn mark(&self) -> Self::Mark {
        (self.video.mark(), self.pcm.frames.len(), self.pcm.complete)
    }

    fn resume(&mut self, (video, frames, complete): Self::Mark) {
        self.video.resume(video);
        self.pcm.frames.truncate(frames);
        self.pcm.complete = complete;
    }
}

/// Run to the end of a frame, or to an earlier stop of the debugger. A stop
/// can come at the end of the frame too.
pub(super) fn play(
    system: &mut System<VirtualBoy>,
    debugger: &mut Debugger,
    frame: &FrameTarget,
    recovery: &mut Slot<Machine>,
    video: &mut av::ViewWriter<'_, 2>,
    (colours, origins): (&mut Colours, bool),
    pcm: &mut Pcm,
) -> Result<(), StopReason> {
    let target = frame.target;
    let mut output = Output { video, pcm };
    let mut found = Vec::new();
    let reached = match &mut debugger.inspect {
        Some(inspect) if inspect.obs.stopping() => {
            let equality = debugger
                .equality
                .get_or_insert_with(|| Box::new(system.slot()));
            inspect.stopping = true;
            let outcome = system.run_vb_stoppable(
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
                top_core::RunOutcome::Stopped { stops, .. } => {
                    inspect.resume.replace(&stops);
                    found = stops;
                    true
                }
                _ => false,
            }
        }
        _ => {
            let outcome = if origins {
                let mut tap = Origins(colours);
                system.run_vb_tapped(&mut Play, target, recovery, &mut output, &mut tap)
            } else {
                let mut tap = Levels(colours);
                system.run_vb_tapped(&mut Play, target, recovery, &mut output, &mut tap)
            };
            outcome == top_core::RunOutcome::Reached(target)
        }
    };
    if !reached {
        return Err(stopped(system.cut(), target));
    }
    if found.is_empty() {
        return Ok(());
    }
    let stops: Vec<_> = found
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
    if debugger
        .walk()
        .is_some_and(|walk| stops.iter().any(|stop| stop.rule_id == walk.step.id))
    {
        debugger.end_step();
    }
    Err(StopReason {
        step_pending: debugger.walk().is_some(),
        stops,
        ..stopped(system.cut(), target)
    })
}

/// The registers a debugger shows, with their width.
fn register_file(cpu: &NvcCpu) -> Vec<Register> {
    let word = |name, value: u32| Register {
        name,
        value: value.into(),
        bits: 32,
    };
    let psw = cpu.system_register(v810::PSW_REGISTER);
    let general = v810::GPRS.into_iter().zip(cpu.registers());
    let system = v810::SYSTEM_REGISTERS.into_iter().chain(OWN_REGISTERS);
    [word("PC", cpu.pc())]
        .into_iter()
        .chain(general.map(|(name, &value)| word(name, value)))
        .chain(system.map(|(id, name)| word(name, cpu.system_register(id))))
        .chain(v810::FLAGS.into_iter().map(|(name, mask)| Register {
            name,
            value: u64::from(psw & mask != 0),
            bits: 1,
        }))
        .collect()
}

/// Set a register by its name in [`register_file`]. False if the processor
/// does not take the value now.
fn set_register(cpu: &mut NvcCpu, name: &str, value: u32) -> bool {
    let own = OWN_REGISTERS.into_iter().find(|&(_, own)| own == name);
    if name == "PC" {
        value & 1 == 0 && cpu.set_pc(value)
    } else if let Some(&(_, mask)) = v810::FLAGS.iter().find(|&&(flag, _)| flag == name) {
        let psw = cpu.system_register(v810::PSW_REGISTER) & !mask;
        cpu.set_system_register(v810::PSW_REGISTER, psw | if value == 0 { 0 } else { mask })
    } else if let Some(id) = v810::general_register(name) {
        cpu.set_register(id, value)
    } else {
        own.map(|(id, _)| id)
            .or_else(|| v810::system_register(name))
            .is_some_and(|id| cpu.set_system_register(id, value))
    }
}

impl VbSession {
    pub(super) const fn machine(&self) -> &Machine {
        self.system.machine()
    }

    /// Fill in where the processor stands at each stop.
    pub(super) fn locate(&self, reason: &mut StopReason) {
        let pc = self.machine().settled_cpu().pc();
        for stop in &mut reason.stops {
            stop.location = Some(self.location_at(pc));
        }
    }

    fn code(&self, pc: u32) -> v810::Decoded {
        let settled = self.machine().settled();
        let peek = |at| Some(self.machine().settled_byte(&settled, at));
        v810::decode_as::<Nvc>(pc & !1, peek).expect("every address of the bus reads")
    }

    fn location_at(&self, pc: u32) -> Location {
        Location {
            pc,
            bytes: self.code(pc).bytes,
            complete: true,
            label: None,
        }
    }

    fn install(&mut self, rule: Rule, old: Option<RuleId>) -> Result<RuleId, DebugError> {
        let (trigger, once) = Trigger::new(self.machine(), &rule)?;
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
}

impl Probe for VbSession {
    fn vb_ext(&self) -> Option<&dyn VbProbeExt> {
        Some(self)
    }

    fn vb_ext_mut(&mut self) -> Option<&mut dyn VbProbeExt> {
        Some(self)
    }

    fn cpus(&self) -> &[DebugCpu] {
        CPUS
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(CPU, "V810")]
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        SPACES
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        Window::new(self.machine(), space).ok().map(Window::len)
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        [BUS, VIDEO, WORK_RAM, PAK_RAM]
            .into_iter()
            .filter(|&space| self.memory_len(space).is_some())
            .collect()
    }

    fn supports_navigation(&self, master: SourceId) -> bool {
        master == CPU
    }

    fn steps_fields(&self) -> bool {
        true
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.install(rule, None)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.install(rule, Some(id))
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        if self.debugger.walk().is_some_and(|walk| walk.step.id == id) {
            self.debugger.end_step();
            return Ok(());
        }
        self.remove(id)?;
        if self.debugger.walk().is_none() {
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
        match unit {
            StepUnit::RunTo { pc, .. } if pc & 1 != 0 => return Err(DebugError::InvalidTarget),
            StepUnit::Instruction { master }
            | StepUnit::Over { master }
            | StepUnit::Out { master }
            | StepUnit::RunTo { master, .. } => cpu(master)?,
            StepUnit::Field => {}
            _ => return Err(DebugError::Unsupported),
        }
        let settled = self.machine().settled_cpu();
        let start = self.cut().edge;
        let id = self.debugger.next_id();
        let step = Step::new(
            id,
            unit,
            settled.registers()[3],
            settled.system_register(v810::PSW_REGISTER),
        );
        self.debugger.watch().walk = Some(Walk {
            step,
            start,
            done: false,
        });
        Ok(id)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.debugger.end_step();
        Ok(self.cut())
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        let window = Window::new(self.machine(), space)?;
        let address = window.address(address, out.len())?;
        let machine = self.machine();
        let settled = machine.settled();
        for (at, byte) in (0..).zip(out) {
            *byte = machine.settled_byte(&settled, address.wrapping_add(at));
        }
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        cpu(master)?;
        Ok(register_file(&self.machine().settled_cpu()))
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        cpu(master)?;
        Ok(self.location_at(self.machine().settled_cpu().pc()))
    }

    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        cpu(master)?;
        if pc & 1 != 0 {
            return Err(DebugError::InvalidTarget);
        }
        let settled = self.machine().settled();
        let peek = |at| Some(self.machine().settled_byte(&settled, at));
        Ok(v810::listing_as::<Nvc>(pc, rows, peek)
            .into_iter()
            .map(|row| ListingLine {
                pc: row.pc,
                bytes: row.bytes,
                label: None,
                text: row.text,
                target: None,
            })
            .collect())
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        cpu(master).ok()?;
        let peek = |at: u32| bytes.get(at.wrapping_sub(pc) as usize).copied();
        v810::decode_as::<Nvc>(pc, peek).map(|row| row.text)
    }

    /// The last whole frame. [`Probe::field`] has room for one picture, and a
    /// frame has two, so it stays empty.
    fn field_info(&self) -> Option<top_host_api::FieldInfo> {
        let info = self.picture.info()?;
        Some(top_host_api::FieldInfo {
            index: info.index,
            start: Time::pcfx(info.start),
            end: Time::pcfx(info.end),
            parity: info.parity,
            aligned: info.aligned,
            start_cut: info.start_cut,
            complete: info.complete,
            standard: info.standard,
            aperture: info.aperture,
        })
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
        self.edit_memory(space, address, bytes)
    }

    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        let window = Window::new(self.machine(), space)?;
        let address = window.address(address, bytes.len())?;
        self.system
            .vb_edit_memory(address, bytes)
            .map_err(|_| DebugError::Refused)
    }

    fn poke_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        let shown = register_file(&self.machine().settled_cpu());
        let mut values = Vec::with_capacity(pokes.len());
        for poke in pokes {
            cpu(poke.master)?;
            let value = shown
                .iter()
                .find(|shown| shown.name == poke.name && poke.value >> shown.bits == 0)
                .and_then(|_| u32::try_from(poke.value).ok())
                .ok_or(DebugError::InvalidTarget)?;
            values.push((poke.name, value));
        }
        self.system
            .vb_edit_cpu(|cpu| {
                values
                    .iter()
                    .all(|&(name, value)| set_register(cpu, name, value))
            })
            .map_err(|_| DebugError::Refused)
    }
}

#[cfg(test)]
#[path = "debug_tests.rs"]
mod tests;
