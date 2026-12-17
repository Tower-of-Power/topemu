// SPDX-License-Identifier: MPL-2.0
//! Host debugger facet for headless Pocket execution.
//!
//! The facet drives a [`System<Ngp>`] to explicit exclusive cuts and offers, for the
//! TLCS-900/H main CPU, the read views, an opt-in instruction trace, instruction and
//! data-access rules, the four step units and a call history.
//!
//! Presentation decisions (DBG1, answering the DBG0 review):
//!
//! - **Instruction identity.** An instruction is one decode, identified by the edge at
//!   which its first byte is consumed. After a redirect that edge is later than the
//!   redirect, because decode waits for the demand fill. A trace entry carries that edge.
//!   A stop or step on the instruction is cut one edge later. The previous instruction
//!   retires on the consumption edge, ahead of the new decode, so the cut holds its
//!   registers and none of the new instruction's work. The `PC` row of a stop on an
//!   instruction shows its address, not the advanced fetch pointer. After a data-access stop
//!   the location and `Over` use the instruction in decode, which prefetch can leave behind
//!   the accessing one. `Over` then degrades to running on, never to a wrong stop.
//! - **Block repeats.** `LDIR`-style repeats decode once and iterate inside the core
//!   without a refetch. They produce one trace entry, one `Insn` event and complete in
//!   one step, unlike the Mega Drive Z80, whose repeats refetch every iteration. A
//!   breakpoint on a repeat therefore stops once. The remaining count is in the
//!   registers at that stop.
//! - **Data accesses.** A read or write rule sees each committed data or stack beat,
//!   after its effect (`Post` phase). Instruction fetches are not data accesses, and a
//!   micro-DMA beat is observed with no instruction address. A rule's value filter
//!   compares the beat's right-justified payload, so a long access is two word beats
//!   or four byte beats according to the bus width.
//! - **Call history.** It is rebuilt from the retired instruction stream while the run is
//!   observed, so it starts afresh after unobserved execution. `CALL`, `CALR` and `SWI`
//!   open a frame, `RET`, `RETD` and `RETI` close one, and a change of flow that no
//!   control instruction explains is recorded as an interrupt entry.

use alloc::{
    collections::{BTreeMap, VecDeque},
    string::String,
    vec::Vec,
};
use top_core::{
    Apply, Event, Flow, Inspect, Observer, Play, ProbeEvent, Rewind, RuleMatch, RunOutcome, Slot,
    StopRequest, StopSite, System, TableKind, Time,
    ngp::{InstructionByte, Machine, Ngp, TraceObserver, disassemble},
};
use top_host_api::observe::{StackBoundary, StackFlow, StackLevel};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, CallHistory, DebugCpu, DebugError,
    DebugStop, FreezeEntry, LastWriter, ListingLine, Location, MAX_TRACE_BYTES, MemorySearchPage,
    MemorySearchRefinement, MemorySearchRequest, MemorySearchRevision, MemorySearchSummary, Probe,
    Register, RegisterPoke, Rule, RuleId, RuleSelector, SourceId, StepUnit, StopDetail, StopReason,
    TraceConfig, TraceCpuMask, TraceEntry, TraceLogView, TraceRegisters, TranscriptView,
};

use super::trace::TraceBuffer;

mod mutation;
use mutation::{Edit, WriteJournal};
pub use mutation::{SHARED_RAM, SOUND_Z80, WORK_RAM};

/// Source number shared with the Mega Drive 68000. Probe catalogs are per system, so the
/// numbers never meet.
pub const TLCS900H: SourceId = SourceId(1);
pub const TLCS900H_SPACE: AddressSpace = AddressSpace(0);
const CPU_NAME: &str = "TLCS-900/H";
const ADDRESS_MASK: u32 = 0xff_ffff;
const CALL_HISTORY: usize = 256;

/// How one command to a cut ended.
#[derive(Debug)]
pub enum NgpRun {
    /// The target was reached with nothing armed to report.
    Reached(Time),
    /// An armed rule or step reported at an exclusive cut before the target.
    Stopped(StopReason),
    /// The core could not run to the target.
    Failed(RunOutcome<StopDetail>),
}

impl NgpRun {
    /// The cut a successful command ends at.
    #[must_use]
    pub const fn cut(&self) -> Option<Time> {
        match self {
            Self::Reached(cut) => Some(*cut),
            Self::Stopped(reason) => Some(reason.cut),
            Self::Failed(_) => None,
        }
    }
}

/// Read views, rules, steps and opt-in main-CPU tracing for a system driven to explicit cuts.
pub struct NgpDebugSession {
    system: System<Ngp>,
    recovery: Slot<Machine>,
    ceiling: Slot<Machine>,
    exec: Inspect<NgpObserver>,
    trace: Option<TraceBuffer>,
    epoch: u64,
    next_seq: u64,
    next_id: RuleId,
    observed_until: Option<Time>,
    /// The instruction a stop at an `Insn` site is about to execute.
    stop_pc: Option<(Time, u32)>,
    /// Edits, freezes, search and last-writer tables. See `mutation.rs`.
    edit: Edit,
}

impl NgpDebugSession {
    #[must_use]
    pub fn new(system: System<Ngp>) -> Self {
        let recovery = system.slot();
        let ceiling = system.slot();
        Self {
            system,
            recovery,
            ceiling,
            exec: Inspect::trace(NgpObserver::default(), TableKind::Fast),
            trace: None,
            epoch: 0,
            next_seq: 0,
            next_id: 1,
            observed_until: None,
            stop_pc: None,
            edit: Edit::default(),
        }
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    /// Whether a rule or a step makes the next run take the stoppable path.
    fn armed_rules(&self) -> bool {
        !self.exec.obs.rules.is_empty() || self.exec.obs.step.is_some()
    }

    /// One run to an exclusive target or to the earliest armed stop before it.
    fn run_core(&mut self, target: Time) -> NgpRun {
        let armed = self.armed_rules();
        self.stop_pc = None;
        if !armed && self.trace.is_none() && self.exec.obs.writes.is_none() {
            self.observed_until = None;
            return match self.system.run_until(&mut Play, target, &mut self.recovery) {
                RunOutcome::Reached(cut) => NgpRun::Reached(cut),
                other => NgpRun::Failed(retype(other)),
            };
        }
        self.exec.obs.begin_pass(self.trace.as_ref());
        let outcome = if armed {
            self.exec.stopping = true;
            let outcome = self.system.run_ngp_stoppable(
                &mut self.exec,
                target,
                &mut self.recovery,
                &mut self.ceiling,
            );
            self.exec.stopping = false;
            outcome
        } else {
            self.exec.stopping = false;
            retype_stopped(self.system.run_ngp_traced(
                &mut self.exec.obs,
                target,
                &mut self.recovery,
            ))
        };
        let retained = matches!(
            outcome,
            RunOutcome::Reached(_)
                | RunOutcome::Stopped { .. }
                | RunOutcome::UnknownHardware { .. }
        );
        let pass = self.exec.obs.end_pass();
        if retained {
            self.observed_until = Some(self.system.cut());
            if let (Some(log), Some((buffer, carry))) = (self.trace.as_mut(), pass) {
                if let (Some(last), Some(carry)) = (log.entries.back_mut(), carry) {
                    *last = carry;
                }
                log.append(buffer);
            }
        } else {
            self.observed_until = None;
        }
        match outcome {
            RunOutcome::Reached(cut) => NgpRun::Reached(cut),
            RunOutcome::Stopped { cut, stops } => NgpRun::Stopped(self.project(cut, target, stops)),
            other => NgpRun::Failed(other),
        }
    }

    fn project(
        &mut self,
        cut: Time,
        target: Time,
        stops: Vec<StopRequest<StopDetail>>,
    ) -> StopReason {
        self.exec.resume.replace(&stops);
        let mut reported = Vec::with_capacity(stops.len());
        for stop in stops {
            if self
                .exec
                .obs
                .step
                .as_ref()
                .is_some_and(|s| s.id == stop.rule_id)
            {
                self.cancel_step();
            }
            let pc = match stop.site {
                StopSite::Probe(ProbeEvent::Insn { pc, .. }) => {
                    self.stop_pc.get_or_insert((cut, pc));
                    pc
                }
                StopSite::Probe(ProbeEvent::After { pc: Some(pc), .. }) => pc,
                _ => self.system.ngp_instruction_address(),
            };
            reported.push(DebugStop {
                source: TLCS900H,
                at: stop.at,
                occurrence: stop.occurrence,
                rule_id: stop.rule_id,
                pending: stop.pending,
                detail: stop.reason,
                location: Some(self.location_at(pc)),
                activity: None,
            });
        }
        StopReason {
            cut,
            stops: reported,
            device_errors: Vec::new(),
            step_pending: self.exec.obs.step.is_some(),
            field_target: target,
            field_finalized: false,
        }
    }

    /// Where the CPU stands: the instruction a stop is about to execute, else the one in decode.
    fn current_pc(&self) -> u32 {
        self.stop_pc
            .filter(|&(at, _)| at == self.cut())
            .map_or_else(|| self.system.ngp_instruction_address(), |(_, pc)| pc)
    }

    fn location_at(&self, pc: u32) -> Location {
        let (bytes, _, complete) = self.decode(pc);
        Location {
            pc,
            bytes,
            label: None,
            complete,
        }
    }

    fn cancel_step(&mut self) {
        if let Some(step) = self.exec.obs.step.take() {
            self.exec.invalidate_rule::<StopDetail>(step.id);
        }
    }

    fn allocate(&mut self) -> Result<RuleId, DebugError> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(DebugError::QueueFull)?;
        Ok(id)
    }

    fn decode(&self, pc: u32) -> (Vec<u8>, String, bool) {
        let bytes: [u8; MAX_TRACE_BYTES] = core::array::from_fn(|offset| {
            self.system
                .ngp_peek(pc + u32::try_from(offset).expect("bounded instruction length"))
        });
        let mut text = String::new();
        let len = disassemble(pc, &bytes, &mut text).expect("formatting into String");
        (bytes[..len.max(1)].to_vec(), text, len != 0)
    }

    fn install(&mut self, rule: Rule, old: Option<RuleId>) -> Result<RuleId, DebugError> {
        let valid = match &rule.selector {
            RuleSelector::Instruction { pc } => rule.source == TLCS900H && *pc <= ADDRESS_MASK,
            RuleSelector::Access {
                space: AccessSpace::Architectural(TLCS900H_SPACE),
                addresses,
                kind: AccessKind::Read | AccessKind::Write,
                lanes: 0,
                phase: AccessPhase::Post,
                value,
                status: None,
                action: top_host_api::RuleAction::Stop,
            } => {
                rule.source == TLCS900H
                    && *addresses.end() <= u64::from(ADDRESS_MASK)
                    && value.is_none_or(|v| u32::try_from(v).is_ok())
            }
            RuleSelector::Access { .. } => false,
            _ => return Err(DebugError::Unsupported),
        };
        if !valid {
            return Err(DebugError::InvalidTarget);
        }
        if old.is_some_and(|id| !self.exec.obs.rules.contains_key(&id)) {
            return Err(DebugError::UnknownRule);
        }
        let id = self.allocate()?;
        if let Some(old) = old {
            self.exec.obs.rules.remove(&old);
            self.exec.invalidate_rule::<StopDetail>(old);
        }
        self.exec.obs.rules.insert(id, rule);
        Ok(id)
    }

    /// Whether the instruction at `pc` opens a call frame, and where it ends.
    fn call_at(&self, pc: u32) -> Option<u32> {
        let (bytes, text, complete) = self.decode(pc);
        let len = u32::try_from(bytes.len()).expect("bounded instruction length");
        (complete && Class::of(&text) == Class::Call).then_some((pc + len) & ADDRESS_MASK)
    }
}

impl Probe for NgpDebugSession {
    fn cpus(&self) -> &[DebugCpu] {
        &[DebugCpu {
            source: TLCS900H,
            name: CPU_NAME,
            address_digits: 6,
            space: TLCS900H_SPACE,
            ram_start: 0x4000,
        }]
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(TLCS900H, CPU_NAME)]
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &mutation::SPACES
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        if space != TLCS900H_SPACE
            || address.saturating_add(out.len() as u64) > u64::from(ADDRESS_MASK) + 1
        {
            return Err(DebugError::InvalidTarget);
        }
        let base = u32::try_from(address).expect("bounded logical address");
        for (addr, byte) in (base..).zip(out) {
            *byte = self.system.ngp_peek(addr);
        }
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        const BANKS: [[&str; 4]; 4] = [
            ["XWA.0", "XBC.0", "XDE.0", "XHL.0"],
            ["XWA.1", "XBC.1", "XDE.1", "XHL.1"],
            ["XWA.2", "XBC.2", "XDE.2", "XHL.2"],
            ["XWA.3", "XBC.3", "XDE.3", "XHL.3"],
        ];
        if master != TLCS900H {
            return Err(DebugError::InvalidTarget);
        }
        let regs = self.system.ngp_registers();
        let reg = |name, value, bits| Register { name, value, bits };
        let mut out = alloc::vec![
            reg(
                "PC",
                u64::from(
                    self.stop_pc
                        .filter(|&(at, _)| at == self.cut())
                        .map_or(regs.pc, |(_, pc)| pc)
                        & ADDRESS_MASK,
                ),
                24,
            ),
            reg("SR", regs.sr.into(), 16),
            reg("F'", regs.f_alt.into(), 8),
            reg("RFP", regs.bank().into(), 2),
        ];
        out.extend(
            BANKS
                .into_iter()
                .flatten()
                .chain(["XIX", "XIY", "XIZ", "XSP"])
                .zip(regs.banks.into_iter().flatten().chain(regs.index))
                .map(|(name, value)| reg(name, value.into(), 32)),
        );
        Ok(out)
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        if master != TLCS900H {
            return Err(DebugError::InvalidTarget);
        }
        Ok(self.location_at(self.current_pc()))
    }

    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        if master != TLCS900H {
            return Err(DebugError::InvalidTarget);
        }
        let mut pc = pc & ADDRESS_MASK;
        Ok((0..rows)
            .map(|_| {
                let (bytes, text, _) = self.decode(pc);
                let row = ListingLine {
                    pc,
                    bytes,
                    label: None,
                    text,
                    target: None,
                };
                let len = u32::try_from(row.bytes.len()).expect("bounded instruction length");
                pc = (pc + len) & ADDRESS_MASK;
                row
            })
            .collect())
    }

    fn call_history(&self, master: SourceId) -> Option<CallHistory> {
        if master != TLCS900H {
            return None;
        }
        // Unobserved execution since the last view leaves a gap, so show none.
        let mut events = Vec::new();
        if self.observed_until == Some(self.cut()) {
            events.extend(self.exec.obs.calls.iter().map(|&b| (b, 0)));
        }
        Some(CallHistory {
            events,
            approximate: false,
        })
    }

    fn trace_cpus(&self) -> TraceCpuMask {
        TraceCpuMask::TLCS900H
    }

    fn trace_config(&self) -> Option<TraceConfig> {
        self.trace.as_ref().map(TraceBuffer::config)
    }

    fn set_trace_logging(&mut self, config: Option<TraceConfig>) -> Result<(), DebugError> {
        match config {
            Some(config) if !config.is_valid_for(self.trace_cpus()) => {
                Err(DebugError::InvalidTarget)
            }
            Some(config) => {
                if let Some(log) = &mut self.trace {
                    let epoch = self.epoch.wrapping_add(1);
                    if log.reconfigure(config, epoch) {
                        self.epoch = epoch;
                    }
                } else {
                    self.trace = Some(TraceBuffer::new(config, self.epoch, self.next_seq));
                }
                Ok(())
            }
            None => {
                if let Some(log) = self.trace.take() {
                    self.next_seq = log.next_seq();
                    self.epoch = self.epoch.wrapping_add(1);
                }
                Ok(())
            }
        }
    }

    fn trace_log(&self) -> Result<TraceLogView, DebugError> {
        Ok(self.trace.as_ref().map_or_else(
            || TraceLogView {
                epoch: self.epoch,
                ..TraceLogView::default()
            },
            TraceBuffer::view,
        ))
    }

    fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        let log = self.trace.as_mut().ok_or(DebugError::Unavailable)?;
        self.epoch = self.epoch.wrapping_add(1);
        log.clear(self.epoch);
        Ok(())
    }

    fn armed(&self) -> bool {
        self.armed_rules()
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.exec
            .obs
            .rules
            .iter()
            .map(|(&id, rule)| (id, rule.clone()))
            .collect()
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.install(rule, None)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.install(rule, Some(id))
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        if self.exec.obs.step.as_ref().is_some_and(|s| s.id == id) {
            self.cancel_step();
        } else {
            self.exec
                .obs
                .rules
                .remove(&id)
                .ok_or(DebugError::UnknownRule)?;
            self.exec.invalidate_rule::<StopDetail>(id);
        }
        Ok(())
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        let sp = self.system.ngp_registers().index[3];
        let nav = match unit {
            StepUnit::Instruction { master }
            | StepUnit::Over { master }
            | StepUnit::Out { master }
            | StepUnit::RunTo { master, .. }
                if master != TLCS900H =>
            {
                return Err(DebugError::InvalidTarget);
            }
            StepUnit::Instruction { .. } => Nav::Into,
            // A taken call runs to its return address at the original stack. Anything
            // else (including a jump or a return) is one instruction.
            StepUnit::Over { .. } => self
                .call_at(self.current_pc())
                .map_or(Nav::Into, |pc| Nav::Over { pc, sp }),
            StepUnit::Out { .. } => Nav::Out { sp },
            StepUnit::RunTo { pc, .. } if pc <= ADDRESS_MASK => Nav::RunTo { pc },
            StepUnit::RunTo { .. } => return Err(DebugError::InvalidTarget),
            StepUnit::Line | StepUnit::Field => return Err(DebugError::Unsupported),
        };
        let id = self.allocate()?;
        self.cancel_step();
        self.exec.obs.step = Some(Step { id, unit, nav });
        Ok(id)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        Ok(self.cut())
    }

    fn last_writer_tracking(&self) -> Option<bool> {
        Some(self.tracking_impl())
    }

    fn set_last_writer_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.set_tracking_impl(enabled);
        Ok(())
    }

    fn last_writer_storage(
        &self,
        space: AddressSpace,
        address: u64,
    ) -> Option<(AddressSpace, u64)> {
        Self::writer_storage_impl(space, address)
    }

    fn last_writer(&self, storage: AddressSpace, offset: u64) -> Result<LastWriter, DebugError> {
        self.last_writer_impl(storage, offset)
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        Self::memory_len_impl(space)
    }

    fn memory_search_start(
        &mut self,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.search_start_impl(request)
    }

    fn memory_search_refine(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.search_refine_impl(refinement)
    }

    fn memory_search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.search_page_impl(offset, limit)
    }

    fn memory_search_clear(&mut self) -> Result<(), DebugError> {
        self.search_clear_impl();
        Ok(())
    }

    fn freeze_memory_search_result(
        &mut self,
        revision: &MemorySearchRevision,
        address: u64,
    ) -> Result<u64, DebugError> {
        self.freeze_result_impl(revision, address)
    }

    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.edit_memory_impl(space, address, bytes)
    }

    fn undo_mutation(&mut self) -> Result<(), DebugError> {
        self.undo_redo_impl(true)
    }

    fn redo_mutation(&mut self) -> Result<(), DebugError> {
        self.undo_redo_impl(false)
    }

    fn mutation_transcript(&self) -> Option<TranscriptView> {
        Some(self.transcript_impl())
    }

    fn poke_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        self.poke_registers_impl(pokes)
    }

    fn add_freeze(
        &mut self,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        self.add_freeze_impl(space, address, len)
    }

    fn remove_freeze(&mut self, id: u64) -> Result<(), DebugError> {
        self.remove_freeze_impl(id)
    }

    fn freezes(&self) -> Vec<FreezeEntry> {
        self.freezes_impl()
    }

    fn clear_freezes(&mut self) -> Result<(), DebugError> {
        self.clear_freezes_impl();
        Ok(())
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}

/// Change the stop reason of an outcome that cannot carry stops.
fn retype<A, B>(outcome: RunOutcome<A>) -> RunOutcome<B> {
    match outcome {
        RunOutcome::Reached(cut) => RunOutcome::Reached(cut),
        RunOutcome::Stopped { .. } => unreachable!("this run has no stop requests"),
        RunOutcome::DeviceStopped { cut, errors, .. } => RunOutcome::DeviceStopped {
            cut,
            errors,
            stops: Vec::new(),
        },
        RunOutcome::UnknownHardware { cut, evidence } => {
            RunOutcome::UnknownHardware { cut, evidence }
        }
        RunOutcome::MediaFault { cut, fault } => RunOutcome::MediaFault { cut, fault },
        RunOutcome::InvalidTarget => RunOutcome::InvalidTarget,
        RunOutcome::InvalidPolicy => RunOutcome::InvalidPolicy,
        RunOutcome::AuditError(error) => RunOutcome::AuditError(error),
        RunOutcome::StateError(error) => RunOutcome::StateError(error),
    }
}

fn retype_stopped(outcome: RunOutcome<Vec<RuleMatch<StopDetail>>>) -> RunOutcome<StopDetail> {
    retype(outcome)
}

/// The control-flow class of a retired instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Class {
    Call,
    Return,
    /// A jump, branch or loop. The next instruction's address is its own business.
    Jump,
    Other,
}

impl Class {
    fn of(text: &str) -> Self {
        let name = text.split(|c: char| !c.is_ascii_alphabetic()).next();
        match name {
            Some("CALL" | "CALR" | "SWI") => Self::Call,
            Some("RET" | "RETD" | "RETI") => Self::Return,
            Some("JP" | "JR" | "JRL" | "DJNZ") => Self::Jump,
            _ => Self::Other,
        }
    }
}

/// The instruction in decode and the one that retired before it.
#[derive(Clone, Copy)]
struct Current {
    pc: u32,
    sp: u32,
    len: u8,
    bytes: [u8; MAX_TRACE_BYTES],
}

#[derive(Clone, Copy)]
struct Retired {
    returned: bool,
    sp: u32,
}

#[derive(Clone, Copy)]
enum Nav {
    Into,
    Over { pc: u32, sp: u32 },
    Out { sp: u32 },
    RunTo { pc: u32 },
}

#[derive(Clone, Copy)]
struct Step {
    id: RuleId,
    unit: StepUnit,
    nav: Nav,
}

/// Command-local trace output. The log merges it once the command is retained.
struct TracePass {
    entries: TraceBuffer,
    real: usize,
    carry: Option<TraceEntry>,
}

#[derive(Clone)]
struct Snapshot {
    trace: Option<((u64, u64, u64), Option<TraceEntry>)>,
    current: Option<Current>,
    retired: Option<Retired>,
    calls: VecDeque<StackBoundary>,
    writes: usize,
}

/// Matches rules against the instruction stream and keeps the retained call history.
#[derive(Default)]
struct NgpObserver {
    rules: BTreeMap<RuleId, Rule>,
    step: Option<Step>,
    pass: Option<TracePass>,
    current: Option<Current>,
    retired: Option<Retired>,
    calls: VecDeque<StackBoundary>,
    /// Write beats for last-writer tracking, present only while it is on.
    writes: Option<WriteJournal>,
}

impl NgpObserver {
    fn begin_pass(&mut self, log: Option<&TraceBuffer>) {
        self.pass = log.map(|log| {
            let config = log.config();
            TracePass {
                entries: TraceBuffer::pass(config, log.next_seq()),
                real: config.capacity,
                carry: log.entries.back().copied(),
            }
        });
    }

    fn end_pass(&mut self) -> Option<(TraceBuffer, Option<TraceEntry>)> {
        let mut pass = self.pass.take()?;
        pass.entries.settle(pass.real);
        Some((pass.entries, pass.carry))
    }

    /// Classify an instruction whose successor starts at `next_pc` and, when it changes
    /// the call stack, describe the change.
    fn classify(cur: &Current, next_pc: u32, at: u64) -> (Class, Option<StackBoundary>) {
        let mut text = String::new();
        let decoded = disassemble(cur.pc, &cur.bytes, &mut text).unwrap_or(0);
        let class = if decoded == 0 {
            Class::Other
        } else {
            Class::of(&text)
        };
        let fall = (cur.pc + u32::from(cur.len)) & ADDRESS_MASK;
        let level = StackLevel {
            sp: cur.sp,
            supervisor: false,
        };
        let (pc, flow, interrupt_frame) = match class {
            Class::Call => (
                cur.pc,
                StackFlow::Call {
                    return_pc: fall,
                    caller: level,
                },
                None,
            ),
            Class::Return => (cur.pc, StackFlow::Return { popped: level }, None),
            Class::Other if next_pc != fall => (next_pc, StackFlow::Interrupt, Some((fall, level))),
            Class::Jump | Class::Other => return (class, None),
        };
        (
            class,
            Some(StackBoundary {
                at,
                pc,
                level,
                flow,
                interrupt_frame,
            }),
        )
    }

    /// Record the instruction that just ended.
    fn retire(&mut self, next_pc: u32, at: u64) {
        let Some(cur) = self.current.take() else {
            return;
        };
        let (class, boundary) = Self::classify(&cur, next_pc, at);
        self.retired = Some(Retired {
            returned: class == Class::Return,
            sp: cur.sp,
        });
        if let Some(boundary) = boundary {
            if self.calls.len() == CALL_HISTORY {
                self.calls.pop_front();
            }
            self.calls.push_back(boundary);
        }
    }

    fn step_hits(&self, nav: Nav, pc: u32) -> bool {
        let sp = self.current.map_or(0, |c| c.sp);
        match nav {
            Nav::Into => true,
            Nav::Over {
                pc: target,
                sp: depth,
            } => pc == target && sp == depth,
            Nav::Out { sp: depth } => self.retired.is_some_and(|r| r.returned && r.sp >= depth),
            Nav::RunTo { pc: target } => pc == target,
        }
    }
}

impl Observer for NgpObserver {
    type Reason = Vec<RuleMatch<StopDetail>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        if let Some(journal) = self.writes.as_mut() {
            journal.record(event);
        }
        if self.rules.is_empty() && self.step.is_none() {
            return Flow::Continue;
        }
        let mut matches = Vec::new();
        match *event {
            ProbeEvent::Insn { pc, .. } => {
                for (&rule_id, rule) in &self.rules {
                    if rule.selector == (RuleSelector::Instruction { pc }) {
                        matches.push(RuleMatch {
                            rule_id,
                            reason: StopDetail::Instruction { pc },
                        });
                    }
                }
                // The stop being resumed is the instruction a step starts from.
                if !resumed
                    && let Some(step) = self.step
                    && self.step_hits(step.nav, pc)
                {
                    matches.push(RuleMatch {
                        rule_id: step.id,
                        reason: StopDetail::Step(step.unit),
                    });
                }
            }
            ProbeEvent::After {
                addr,
                size,
                data,
                kind,
                ..
            } => {
                let kind = match kind {
                    top_core::CycleKind::Read => AccessKind::Read,
                    top_core::CycleKind::Write => AccessKind::Write,
                    _ => return Flow::Continue,
                };
                let first = u64::from(addr);
                let last = first + (size as u64).saturating_sub(1);
                for (&rule_id, rule) in &self.rules {
                    if let RuleSelector::Access {
                        addresses,
                        kind: wanted,
                        value,
                        ..
                    } = &rule.selector
                        && *wanted == kind
                        && *addresses.start() <= last
                        && first <= *addresses.end()
                        && value.is_none_or(|v| v == u64::from(data))
                    {
                        matches.push(RuleMatch {
                            rule_id,
                            reason: StopDetail::Access {
                                space: AccessSpace::Architectural(TLCS900H_SPACE),
                                address: first,
                                kind,
                                lanes: 0,
                                phase: AccessPhase::Post,
                                value: Some(u64::from(data)),
                                status: None,
                            },
                        });
                    }
                }
            }
            _ => {}
        }
        if matches.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(matches)
        }
    }
}

impl Rewind for NgpObserver {
    type Mark = Snapshot;

    /// Settles the trace pass at its real size first (see [`TraceBuffer::checkpoint`]), so
    /// a later rollback never needs an entry that was evicted.
    fn mark(&mut self) -> Snapshot {
        Snapshot {
            trace: self
                .pass
                .as_mut()
                .map(|pass| (pass.entries.checkpoint(pass.real), pass.carry)),
            current: self.current,
            retired: self.retired,
            calls: self.calls.clone(),
            writes: self.writes.as_ref().map_or(0, WriteJournal::mark),
        }
    }

    fn rewind(&mut self, mark: &Snapshot) {
        if let (Some(pass), Some((counters, carry))) = (self.pass.as_mut(), mark.trace) {
            pass.entries.rollback(counters);
            pass.carry = carry;
        }
        self.current = mark.current;
        self.retired = mark.retired;
        self.calls.clone_from(&mark.calls);
        if let Some(journal) = self.writes.as_mut() {
            journal.rewind(mark.writes);
        }
    }
}

impl TraceObserver for NgpObserver {
    fn instruction_byte(&mut self, event: InstructionByte<'_>) {
        if event.offset == 0 {
            self.retire(event.pc, event.at.edge);
            self.current = Some(Current {
                pc: event.pc,
                sp: event.registers.index[3],
                len: 0,
                bytes: [0; MAX_TRACE_BYTES],
            });
        }
        if let Some(cur) = self.current.as_mut()
            && cur.pc == event.pc
            && cur.len == event.offset
            && let Some(slot) = cur.bytes.get_mut(usize::from(event.offset))
        {
            *slot = event.byte;
            cur.len += 1;
        }
        let Some(pass) = self.pass.as_mut() else {
            return;
        };
        if event.offset == 0 {
            let regs = event.registers;
            let registers =
                pass.entries
                    .config()
                    .capture_registers
                    .then_some(TraceRegisters::Tlcs900h {
                        banks: regs.banks,
                        index: regs.index,
                        sr: regs.sr,
                        f_alt: regs.f_alt,
                    });
            let mut bytes = [0; MAX_TRACE_BYTES];
            bytes[0] = event.byte;
            pass.entries.record(TraceEntry {
                seq: 0,
                cut: event.at,
                source: TLCS900H,
                pc: event.pc,
                bytes,
                len: 1,
                registers,
            });
        } else if let Some(entry) = pass.entries.entries.back_mut().or(pass.carry.as_mut())
            && entry.pc == event.pc
            && entry.len == event.offset
            && let Some(byte) = entry.bytes.get_mut(usize::from(event.offset))
        {
            *byte = event.byte;
            entry.len += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Class;

    #[test]
    fn control_flow_classes_follow_the_disassembler_mnemonics() {
        for (text, class) in [
            ("CALL FF0020h", Class::Call),
            ("CALR FF0100h", Class::Call),
            ("SWI 1", Class::Call),
            ("RET", Class::Return),
            ("RETD 4", Class::Return),
            ("RETI", Class::Return),
            ("JP T,FF0000h", Class::Jump),
            ("JR NZ,FF0010h", Class::Jump),
            ("JRL FF0000h", Class::Jump),
            ("DJNZ BC,FF0000h", Class::Jump),
            ("LD XWA,12345678h", Class::Other),
            ("RETIX", Class::Other),
        ] {
            assert_eq!(Class::of(text), class, "{text}");
        }
    }
}
