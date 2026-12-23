// SPDX-License-Identifier: MPL-2.0
//! Session-owned 3DO debugging at ADR-0013 exclusive cuts.
//!
//! DSPP addresses are word addresses in separate program and data spaces.
//! An execute stop leaves the entire tied edge pending. An access watch
//! reports the actual strobe and returns at its strict successor. Provisional
//! runs cannot publish trace, profile, pixels or samples.
//!
//! ARM function attribution follows taken link branches and software
//! interrupts. DSPP instruments follow the hardware's single SUBR level;
//! each completed sample reports its actual X25M issue budget. Partial
//! samples at the start of capture are omitted.

pub(super) mod swi;

pub use swi::{ArmMemory, SwiContext, SwiEntry, SwiEvent, SwiResolver, SwiTrace};

use alloc::{collections::BTreeMap, vec::Vec};
use core::ops::RangeInclusive;

use top_arm::armv3::{Arm60, Arm60State};
pub use top_arm::armv3::{Armv3Class, class_of};
use top_bus::{
    CycleKind, CycleStatus, ProbeEvent, Size,
    av::{AudioSink, FrameSink, PixelCode, Span},
};
use top_dspp::{DsppObserver, PipelineState};
use top_madam::SAM_PAGE_BYTES;
use top_state::{Slot, StateError};
use top_time::Time;

use super::{
    Tdo, TdoDebugExt, TdoExt, TdoFaultProbe, TdoMachine,
    bus::{TdoBus, TdoTarget},
    config::TdoExecutionProfile,
    machine::{KEY, VideoOut, drive, finish_pcm, validate_target},
    video::{NoVideo, SinkOut},
};
use top_core::{Play, System};

pub(super) trait Tap: DsppObserver {
    const FAULTS: bool = false;
    /// Whether [`Self::ram_write`] wants the writes of every master.
    const RAM_WRITES: bool = false;

    fn guest_fault(&mut self, _diagnostic: top_bus::guest::GuestDiagnostic) {}
    /// One write that DRAM or VRAM took. The machine leaves `pc` empty.
    fn ram_write(&mut self, _write: RamWrite) {}
    fn wants_swi(&self) -> bool {
        false
    }
    fn swi(&mut self, _event: SwiEvent, _memory: ArmMemory<'_>) {}
    fn dspp_tick(&mut self, _at: u64) {}
    fn arm_context(&mut self, _arm: &Arm60State) {}
    fn arm_probe(&mut self, _event: ProbeEvent) {}
    fn arm_boundary(&mut self, _at: u64, _handler: Option<u32>, _commit: u64) {}
    fn arm_transfer(
        &mut self,
        _kind: CycleKind,
        _size: Size,
        _addr: u32,
        _value: u32,
        _at: u64,
        _status: CycleStatus,
    ) {
    }
    fn ceiling(&self, target: u64) -> u64 {
        target
    }
}

impl Tap for () {}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Cpu {
    Arm,
    Dspp,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Space {
    Arm,
    Program,
    Data,
}

impl Space {
    #[must_use]
    pub const fn cpu(self) -> Cpu {
        match self {
            Self::Arm => Cpu::Arm,
            Self::Program | Self::Data => Cpu::Dspp,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    Execute,
    Read,
    Write,
    Fetch,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArmFlow {
    Plain,
    Branch,
    Call,
    Return,
    SoftwareInterrupt,
    Undefined,
}

/// Classify control flow independently of the current condition flags.
#[must_use]
pub fn arm_flow(word: u32) -> ArmFlow {
    use Armv3Class as C;
    match class_of(word) {
        C::Swi => ArmFlow::SoftwareInterrupt,
        C::Branch if word & (1 << 24) != 0 => ArmFlow::Call,
        C::Branch => ArmFlow::Branch,
        C::DpReg | C::DpImm if word & 0xf000 == 0xf000 && !matches!((word >> 21) & 15, 8..=11) => {
            let from_link = match class_of(word) {
                C::DpReg => word & 15 == 14 || (word >> 16) & 15 == 14,
                _ => (word >> 16) & 15 == 14,
            };
            if from_link || word & (1 << 20) != 0 {
                ArmFlow::Return
            } else {
                ArmFlow::Branch
            }
        }
        C::Mul if word & 0x000f_0000 == 0x000f_0000 => ArmFlow::Branch,
        C::Swp if word & 0xf000 == 0xf000 => ArmFlow::Branch,
        C::Single if word & 0x0010_f000 == 0x0010_f000 => {
            if (word >> 16) & 15 == 13 {
                ArmFlow::Return
            } else {
                ArmFlow::Branch
            }
        }
        C::Single if word & 0x000f_0000 == 0x000f_0000 && word & 0x0120_0000 != 0x0100_0000 => {
            ArmFlow::Branch
        }
        C::Block if word & 0x0010_8000 == 0x0010_8000 || word & 0x0010_ffff == 0x0010_0000 => {
            if (word >> 16) & 15 == 13 || word & (1 << 22) != 0 {
                ArmFlow::Return
            } else {
                ArmFlow::Branch
            }
        }
        C::Block if word & 0x002f_0000 == 0x002f_0000 => ArmFlow::Branch,
        C::Mrs if word & 0x0fbf_0fff != 0x010f_0000 || word & 0xf000 == 0xf000 => {
            ArmFlow::Undefined
        }
        C::MsrReg if word & 0x0fb0_fff0 != 0x0120_f000 || word & 15 == 15 => ArmFlow::Undefined,
        C::MsrImm if word & 0x0fb0_f000 != 0x0320_f000 => ArmFlow::Undefined,
        C::Coprocessor | C::Undefined => ArmFlow::Undefined,
        _ => ArmFlow::Plain,
    }
}

fn condition(word: u32, cpsr: u32) -> bool {
    let n = cpsr >> 31 != 0;
    let z = cpsr & (1 << 30) != 0;
    let c = cpsr & (1 << 29) != 0;
    let v = cpsr & (1 << 28) != 0;
    let code = word >> 28;
    let test = match code >> 1 {
        0 => z,
        1 => c,
        2 => n,
        3 => v,
        4 => c && !z,
        5 => n == v,
        6 => !z && n == v,
        _ => true,
    };
    test != (code & 1 != 0)
}

/// An instruction issue or an applied bus/pipeline access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Trace {
    pub at: Time,
    pub space: Space,
    pub access: Access,
    pub address: u32,
    /// Number of addressed units (bytes on ARM, words on DSPP).
    pub units: u8,
    pub value: u32,
    pub status: Option<CycleStatus>,
}

/// Execute stops are pre-phase. Access rules may select either side of the
/// actual ARM bus strobe or DSPP pipeline tick.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Pre,
    Post,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Rule {
    pub space: Space,
    pub access: Access,
    pub addresses: RangeInclusive<u32>,
    pub phase: Phase,
    pub value: Option<u32>,
    pub status: Option<CycleStatus>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    Into,
    Over,
    Out,
    /// Run until this instruction address is next.
    To(u32),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Stop {
    pub rule: u64,
    pub occurrence: u64,
    pub pending: bool,
    pub event: Trace,
    pub step: Option<Step>,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Outcome {
    Reached(Time),
    Stopped { cut: Time, stops: Vec<Stop> },
}

#[derive(Debug)]
pub enum Error {
    Integrity,
    InvalidTarget,
    InvalidRule,
    UnknownRule,
    Unavailable,
    /// Tracing, stops and replay need the Exact execution profile.
    PlayProfile,
    State(StateError),
}

impl From<StateError> for Error {
    fn from(error: StateError) -> Self {
        Self::State(error)
    }
}

/// Stable code/data log bits.
pub const CODE: u8 = 1;
pub const READ: u8 = 2;
pub const WRITE: u8 = 4;
pub const FETCH: u8 = 8;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SampleProfile {
    pub end: Time,
    pub budget: u64,
    pub instructions: u64,
    pub overrun: bool,
    pub instruments: BTreeMap<u16, u64>,
}

/// Debug history, keyed by ARM byte address or DSPP word address.
pub struct History {
    pub trace: Vec<Trace>,
    pub cdl: BTreeMap<(Space, u32), u8>,
    pub arm_hot_pcs: BTreeMap<u32, u64>,
    pub arm_functions: BTreeMap<u32, u64>,
    pub dspp_samples: Vec<SampleProfile>,
    sample: BTreeMap<u16, u64>,
    sample_start: Option<u64>,
}

impl History {
    const fn new() -> Self {
        Self {
            trace: Vec::new(),
            cdl: BTreeMap::new(),
            arm_hot_pcs: BTreeMap::new(),
            arm_functions: BTreeMap::new(),
            dspp_samples: Vec::new(),
            sample: BTreeMap::new(),
            sample_start: None,
        }
    }

    fn record(&mut self, item: Journal, period: u64) {
        match item {
            Journal::Trace(event, function) => self.record_trace(event, function),
            Journal::Frame(end, overrun) => {
                let start = self.sample_start.replace(end);
                let instruments = core::mem::take(&mut self.sample);
                if let Some(start) = start {
                    self.dspp_samples.push(SampleProfile {
                        end: Time::tdo(end),
                        budget: end.div_ceil(period) - start.div_ceil(period),
                        instructions: instruments.values().sum(),
                        instruments,
                        overrun,
                    });
                }
            }
        }
    }

    fn record_trace(&mut self, event: Trace, function: Option<u32>) {
        self.trace.push(event);
        let flag = match event.access {
            Access::Execute => CODE,
            Access::Read => READ,
            Access::Write => WRITE,
            Access::Fetch => FETCH,
        };
        let start = if event.space == Space::Arm && event.units == 4 {
            event.address & !3
        } else {
            event.address
        };
        for offset in 0..u32::from(event.units) {
            *self.cdl.entry((event.space, start + offset)).or_insert(0) |= flag;
        }
        if event.access != Access::Execute {
            return;
        }
        match event.space {
            Space::Arm => {
                *self.arm_hot_pcs.entry(event.address).or_insert(0) += 1;
                if let Some(entry) = function {
                    *self.arm_functions.entry(entry).or_insert(0) += 1;
                }
            }
            Space::Program => {
                let entry = function.and_then(|pc| u16::try_from(pc).ok()).unwrap_or(0);
                *self.sample.entry(entry).or_insert(0) += 1;
            }
            Space::Data => {}
        }
    }
}

#[derive(Clone, Copy)]
enum Journal {
    Trace(Trace, Option<u32>),
    Frame(u64, bool),
}

#[derive(Clone, Copy)]
struct Call {
    entry: u32,
    back: u32,
}

/// Retained ARM call depth.
const MAX_CALLS: usize = 1024;

#[derive(Clone, Copy)]
struct Goal {
    id: u64,
    cpu: Cpu,
    mode: Step,
    started: bool,
    back: Option<u32>,
    depth: usize,
}

#[derive(Clone)]
struct Navigation {
    goal: Option<Goal>,
    arm_stack: Vec<Call>,
    arm_root: Option<u32>,
    arm_current: Option<u32>,
    arm_returned: bool,
    arm_boundary: Option<(u64, Option<u32>)>,
    dspp_call: Option<Call>,
    dspp_returned: bool,
    dspp_slot_owner: Option<u32>,
}

impl Navigation {
    const fn new() -> Self {
        Self {
            goal: None,
            arm_stack: Vec::new(),
            arm_root: None,
            arm_current: None,
            arm_returned: false,
            arm_boundary: None,
            dspp_call: None,
            dspp_returned: false,
            dspp_slot_owner: None,
        }
    }
}

struct Pass<'a> {
    rules: &'a BTreeMap<u64, Rule>,
    resume: &'a [Stop],
    at_entry: u64,
    matching: bool,
    recording: bool,
    nav: Navigation,
    journal: Vec<Journal>,
    swi_batch: SwiTrace,
    candidate: Option<u64>,
    stops: Vec<Stop>,
    ordinal_at: [Option<u64>; 2],
    ordinal: [u64; 2],
    dspp_at: u64,
    arm_word: u32,
    arm_flags: u32,
    arm_values: ([u32; 4], u32, u32),
    swi_resolver: Option<SwiResolver>,
    issues: Option<Vec<Issue>>,
    touches: Option<Vec<Touch>>,
    ram_writes: Option<Vec<RamWrite>>,
    faults: Option<TdoFaultProbe>,
}

impl<'a> Pass<'a> {
    fn new(
        rules: &'a BTreeMap<u64, Rule>,
        resume: &'a [Stop],
        nav: Navigation,
        recording: bool,
        at_entry: u64,
        matching: bool,
    ) -> Self {
        Self {
            rules,
            resume,
            at_entry,
            matching,
            recording,
            nav,
            journal: Vec::new(),
            swi_batch: SwiTrace::new(),
            swi_resolver: None,
            candidate: None,
            stops: Vec::new(),
            ordinal_at: [None; 2],
            ordinal: [0; 2],
            dspp_at: 0,
            arm_word: 0,
            arm_flags: 0,
            arm_values: ([0; 4], 0, 0),
            issues: None,
            touches: None,
            ram_writes: None,
            faults: None,
        }
    }

    fn observe(&mut self, event: Trace, function: Option<u32>, step: Option<Goal>) {
        if self.recording {
            self.journal.push(Journal::Trace(event, function));
        }
        if event.access == Access::Execute
            && let Some(issues) = &mut self.issues
        {
            issues.push(Issue {
                event,
                arm: (event.space == Space::Arm).then_some(self.arm_values),
            });
        }
        if let Some(touches) = &mut self.touches
            && (event.space, event.access) != (Space::Arm, Access::Fetch)
            && event.status.is_none_or(|status| status == CycleStatus::Ok)
        {
            touches.push(Touch {
                space: event.space,
                access: event.access,
                units: event.units,
                address: event.address,
            });
        }
        self.match_stops(event, step);
    }

    fn match_stops(&mut self, event: Trace, step: Option<Goal>) {
        if !self.matching {
            return;
        }
        let edge = event.at.edge;
        let index = event.space.cpu() as usize;
        if self.ordinal_at[index] != Some(edge) {
            self.ordinal_at[index] = Some(edge);
            self.ordinal[index] = 0;
        }
        let occurrence = self.ordinal[index];
        self.ordinal[index] += 1;
        if let Some(goal) = step {
            self.hit(
                edge,
                Stop {
                    rule: goal.id,
                    occurrence,
                    pending: true,
                    event,
                    step: Some(goal.mode),
                },
            );
        }
        for (&id, rule) in self.rules {
            if rule_matches(rule, event) {
                let pending = rule.phase == Phase::Pre;
                let cut = edge.saturating_add(u64::from(!pending));
                self.hit(
                    cut,
                    Stop {
                        rule: id,
                        occurrence,
                        pending,
                        event,
                        step: None,
                    },
                );
            }
        }
    }

    fn hit(&mut self, cut: u64, stop: Stop) {
        if cut < self.at_entry || self.candidate.is_some_and(|earlier| earlier < cut) {
            return;
        }
        if stop.pending && cut == self.at_entry && self.resume.contains(&stop) {
            return;
        }
        if self.candidate != Some(cut) {
            self.stops.clear();
            self.candidate = Some(cut);
        }
        self.stops.push(stop);
    }

    fn execute_arm(&mut self, pc: u32, at: u64) {
        self.nav.arm_current = Some(pc);
        let flow = if condition(self.arm_word, self.arm_flags) {
            arm_flow(self.arm_word)
        } else {
            ArmFlow::Plain
        };
        if self.nav.arm_returned {
            if let Some(index) = self.nav.arm_stack.iter().rposition(|call| call.back == pc) {
                self.nav.arm_stack.truncate(index);
            }
        }
        let depth = self.nav.arm_stack.len();
        let boundary = self.nav.arm_boundary.take();
        let step = self.arm_goal(pc, depth, flow, boundary);
        let root = *self.nav.arm_root.get_or_insert(pc);
        let function = self.nav.arm_stack.last().map_or(root, |call| call.entry);
        self.observe(
            instruction(Space::Arm, pc, at, self.arm_word),
            Some(function),
            step,
        );
        if matches!(flow, ArmFlow::Call | ArmFlow::SoftwareInterrupt) {
            let entry = if flow == ArmFlow::Call {
                arm_branch_target(pc, self.arm_word)
            } else {
                8
            };
            let back = arm_pc(pc.wrapping_add(4), self.arm_flags);
            // A task switch leaves calls that never return.
            if self.nav.arm_stack.len() == MAX_CALLS {
                self.nav.arm_stack.remove(0);
            }
            self.nav.arm_stack.push(Call { entry, back });
        }
        self.nav.arm_returned = flow == ArmFlow::Return;
    }

    fn arm_goal(
        &mut self,
        pc: u32,
        depth: usize,
        flow: ArmFlow,
        boundary: Option<(u64, Option<u32>)>,
    ) -> Option<Goal> {
        let goal = self.nav.goal.as_mut().filter(|goal| goal.cpu == Cpu::Arm)?;
        let complete = match (goal.mode, goal.started) {
            (Step::Into, _) => boundary.is_some(),
            (Step::Over, true) => goal
                .back
                .map_or(boundary.is_some(), |back| depth <= goal.depth && pc == back),
            (Step::Out, true) => goal.back.map_or(self.nav.arm_returned, |back| {
                depth < goal.depth && pc == back
            }),
            (Step::To(target), true) => pc == target,
            _ => false,
        };
        if complete {
            return Some(*goal);
        }
        if !goal.started {
            goal.started = true;
            goal.depth = depth;
            goal.back = match goal.mode {
                Step::Over if matches!(flow, ArmFlow::Call | ArmFlow::SoftwareInterrupt) => {
                    Some(arm_pc(pc.wrapping_add(4), self.arm_flags))
                }
                Step::Out => self.nav.arm_stack.last().map(|call| call.back),
                _ => None,
            };
        }
        None
    }

    fn access(&mut self, space: Space, access: Access, address: u32, value: u32) {
        self.observe(
            Trace {
                at: Time::tdo(self.dspp_at),
                space,
                access,
                address,
                units: 1,
                value,
                status: None,
            },
            None,
            None,
        );
    }
}

fn arm_pc(address: u32, status: u32) -> u32 {
    if status & 0x10 == 0 {
        address & 0x03ff_fffc
    } else {
        address
    }
}

/// Decode the signed ARM branch displacement at the full architectural PC.
#[must_use]
pub fn arm_branch_target(pc: u32, word: u32) -> u32 {
    let shifted = i32::from_ne_bytes((word << 8).to_ne_bytes()) >> 6;
    pc.wrapping_add(8).wrapping_add_signed(shifted)
}

fn rule_matches(rule: &Rule, event: Trace) -> bool {
    let base = if event.space == Space::Arm && event.units == 4 {
        event.address & !3
    } else {
        event.address
    };
    let end = base.saturating_add(u32::from(event.units) - 1);
    let same_access = rule.access == event.access
        || (rule.space == Space::Program
            && rule.access == Access::Read
            && event.access == Access::Fetch);
    rule.space == event.space
        && same_access
        && *rule.addresses.start() <= end
        && *rule.addresses.end() >= base
        && rule.value.is_none_or(|value| value == event.value)
        && rule
            .status
            .is_none_or(|status| Some(status) == event.status)
}

fn instruction(space: Space, address: u32, at: u64, value: u32) -> Trace {
    Trace {
        at: Time::tdo(at),
        space,
        access: Access::Execute,
        address,
        units: if space == Space::Arm { 4 } else { 1 },
        value,
        status: None,
    }
}

impl Tap for Pass<'_> {
    const FAULTS: bool = true;
    const RAM_WRITES: bool = true;

    fn ram_write(&mut self, mut write: RamWrite) {
        if let Some(writes) = &mut self.ram_writes {
            if write.writer == RamWriter::Arm {
                write.pc = self.nav.arm_current;
            }
            writes.push(write);
        }
    }

    fn guest_fault(&mut self, diagnostic: top_bus::guest::GuestDiagnostic) {
        if let Some(faults) = &mut self.faults {
            faults.guest_fault(diagnostic);
        }
    }

    fn wants_swi(&self) -> bool {
        self.swi_resolver.is_some()
    }

    fn swi(&mut self, event: SwiEvent, memory: ArmMemory<'_>) {
        if let Some(resolve) = self.swi_resolver {
            self.swi_batch.push(SwiEntry {
                event,
                context: resolve(memory, event),
            });
        }
    }

    fn dspp_tick(&mut self, at: u64) {
        self.dspp_at = at;
    }

    fn arm_context(&mut self, arm: &Arm60State) {
        self.arm_word = arm.pipe[0];
        self.arm_flags = arm.cpsr;
        let [r0, r1, r2, r3, .., sp, _, _] = arm.r;
        self.arm_values = ([r0, r1, r2, r3], sp, arm.cpsr);
    }

    #[expect(
        clippy::single_match,
        reason = "The hook guard checker recognizes ProbeEvent destructuring in match arms."
    )]
    fn arm_probe(&mut self, event: ProbeEvent) {
        if let Some(faults) = &mut self.faults {
            faults.arm_probe(event);
        }
        match event {
            ProbeEvent::Insn { pc, at, .. } => self.execute_arm(pc, at),
            _ => {}
        }
    }

    fn arm_boundary(&mut self, at: u64, handler: Option<u32>, commit: u64) {
        self.nav.arm_boundary = Some((at.max(commit.saturating_add(1)), handler));
    }

    fn arm_transfer(
        &mut self,
        kind: CycleKind,
        size: Size,
        address: u32,
        value: u32,
        at: u64,
        status: CycleStatus,
    ) {
        let access = match kind {
            CycleKind::Fetch => Access::Fetch,
            CycleKind::Read | CycleKind::RmwRead => Access::Read,
            CycleKind::Write | CycleKind::RmwWrite => Access::Write,
            _ => return,
        };
        self.observe(
            Trace {
                at: Time::tdo(at),
                space: Space::Arm,
                access,
                address,
                units: if size == Size::Byte { 1 } else { 4 },
                value,
                status: Some(status),
            },
            None,
            None,
        );
    }

    fn ceiling(&self, target: u64) -> u64 {
        self.candidate
            .map_or(target, |cut| target.min(cut.saturating_add(1)))
    }
}

impl DsppObserver for Pass<'_> {
    fn instruction(&mut self, pc: u16, word: u16, delay_slot: bool, subr: u16) {
        let address = u32::from(pc);
        let returned = self.nav.dspp_returned && !delay_slot;
        if returned {
            self.nav.dspp_call = None;
            self.nav.dspp_returned = false;
        }
        let step = self.dspp_goal(pc, word, delay_slot, subr, returned);
        let active = self.nav.dspp_call.map_or(0, |call| call.entry);
        let entry = if delay_slot {
            self.nav.dspp_slot_owner.take().unwrap_or(active)
        } else {
            active
        };
        self.observe(
            instruction(Space::Program, address, self.dspp_at, u32::from(word)),
            Some(entry),
            step,
        );
        if word >> 10 == 0x22 && !delay_slot {
            self.nav.dspp_slot_owner = Some(active);
            self.nav.dspp_call = Some(Call {
                entry: u32::from(word & 0x3ff),
                back: u32::from((pc + 1) & 0x3ff),
            });
        } else if word & 0xff80 == 0x8200 {
            self.nav.dspp_returned = true;
        }
    }

    fn program_read(&mut self, address: u16, word: u16) {
        self.access(
            Space::Program,
            Access::Fetch,
            u32::from(address),
            u32::from(word),
        );
    }

    fn data_read(&mut self, address: u16, word: u16) {
        self.access(
            Space::Data,
            Access::Read,
            u32::from(address),
            u32::from(word),
        );
    }

    fn data_write(&mut self, address: u16, word: u16) {
        self.access(
            Space::Data,
            Access::Write,
            u32::from(address),
            u32::from(word),
        );
    }

    fn frame(&mut self, overrun: bool) {
        self.nav.dspp_call = None;
        self.nav.dspp_returned = false;
        self.nav.dspp_slot_owner = None;
        if self.recording {
            self.journal.push(Journal::Frame(self.dspp_at, overrun));
        }
    }
}

impl Pass<'_> {
    fn dspp_goal(
        &mut self,
        pc: u16,
        word: u16,
        delay_slot: bool,
        subr: u16,
        returned: bool,
    ) -> Option<Goal> {
        let goal = self
            .nav
            .goal
            .as_mut()
            .filter(|goal| goal.cpu == Cpu::Dspp)?;
        if goal.started {
            let at_destination = match goal.mode {
                Step::To(target) => u32::from(pc) == target,
                _ => goal
                    .back
                    .is_none_or(|back| returned && u32::from(pc) == back),
            };
            return at_destination.then_some(*goal);
        }
        goal.started = true;
        goal.back = match goal.mode {
            Step::Over if word >> 10 == 0x22 && !delay_slot => Some(u32::from((pc + 1) & 0x3ff)),
            Step::Out => Some(u32::from(subr)),
            _ => None,
        };
        None
    }
    fn finish(mut self) -> PassResult {
        self.stops.sort_by_key(|stop| {
            (
                stop.event.space.cpu(),
                stop.event.at.edge,
                stop.occurrence,
                stop.rule,
            )
        });
        PassResult {
            nav: self.nav,
            journal: self.journal,
            swi_batch: self.swi_batch,
            candidate: self.candidate,
            stops: self.stops,
            issues: self.issues.unwrap_or_default(),
            touches: self.touches.unwrap_or_default(),
            ram_writes: self.ram_writes.unwrap_or_default(),
            faults: self.faults,
        }
    }
}

struct PassResult {
    nav: Navigation,
    journal: Vec<Journal>,
    swi_batch: SwiTrace,
    candidate: Option<u64>,
    stops: Vec<Stop>,
    issues: Vec<Issue>,
    touches: Vec<Touch>,
    ram_writes: Vec<RamWrite>,
    faults: Option<TdoFaultProbe>,
}

impl Default for NoVideo {
    fn default() -> Self {
        Self
    }
}

#[derive(Default)]
struct VideoJournal {
    spans: Vec<(Span, usize)>,
    codes: Vec<PixelCode>,
}

impl VideoOut for VideoJournal {
    const EMIT: bool = true;

    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.codes.extend_from_slice(codes);
        self.spans.push((span, self.codes.len()));
    }
}

impl VideoJournal {
    fn publish(self, sink: &mut impl FrameSink) {
        let mut start = 0;
        for (span, end) in self.spans {
            sink.span(span, &self.codes[start..end]);
            start = end;
        }
    }
}

impl TdoBus {
    /// The RAM behind a physical address, past the reset overlay.
    fn ram_block(&self, address: u32) -> Option<(RamBlock, u32)> {
        let (target, offset) = self.ram_target(address)?;
        let block = match target {
            TdoTarget::Dram => RamBlock::Dram,
            TdoTarget::Vram => RamBlock::Vram,
            _ => return None,
        };
        Some((block, u32::try_from(offset).ok()?))
    }

    /// Edits contiguous, directly readable RAM and reports whether it changed.
    fn edit_arm_ram(&mut self, address: u32, bytes: &[u8]) -> Result<bool, Error> {
        if self.board.overlay_active {
            return Err(Error::Unavailable);
        }
        let Some((target, offset)) = self.ram_target(address) else {
            return Err(Error::Unavailable);
        };
        if bytes.is_empty() {
            return Ok(false);
        }
        let len_u32 = u32::try_from(bytes.len()).map_err(|_| Error::InvalidTarget)?;
        let last_addr = address
            .checked_add(len_u32 - 1)
            .ok_or(Error::InvalidTarget)?;
        let first_mib = address >> 20;
        let last_mib = last_addr >> 20;
        for mib in (first_mib + 1)..=last_mib {
            let boundary = mib << 20;
            let delta = usize::try_from(boundary - address).map_err(|_| Error::InvalidTarget)?;
            let expected = offset.checked_add(delta).ok_or(Error::InvalidTarget)?;
            if self.ram_target(boundary) != Some((target, expected)) {
                return Err(Error::InvalidTarget);
            }
        }
        let block = match target {
            TdoTarget::Dram => &mut self.dram,
            TdoTarget::Vram => &mut self.vram,
            _ => return Err(Error::Unavailable),
        };
        let end = offset
            .checked_add(bytes.len())
            .ok_or(Error::InvalidTarget)?;
        let before = block.bytes().get(offset..end).ok_or(Error::InvalidTarget)?;
        if before == bytes {
            return Ok(false);
        }
        if !block.write(offset, bytes) {
            return Err(Error::InvalidTarget);
        }
        Ok(true)
    }
}

/// A physical RAM block of the console.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RamBlock {
    Dram,
    Vram,
}

/// One committed instruction issue of an observed run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Issue {
    pub event: Trace,
    /// ARM R0 to R3, SP and CPSR before the instruction. `None` for the DSPP.
    pub arm: Option<([u32; 4], u32, u32)>,
}

/// One successful processor access of an observed run, for a code and data log.
/// ARM fetches are left out, because the pipeline also fetches what it drops.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Touch {
    pub space: Space,
    pub access: Access,
    /// Number of addressed units (bytes on ARM, words on DSPP).
    pub units: u8,
    pub address: u32,
}

/// What wrote RAM.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RamWriter {
    /// An ARM60 store, also one that starts a page copy or fill through the
    /// VRAM serial port.
    Arm,
    Cel,
    AudioDma,
    PlayerBusDma,
    XbusDma,
}

/// One write that DRAM or VRAM took, whoever made it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RamWrite {
    pub writer: RamWriter,
    /// The instruction of an ARM60 store, when the debugger saw it start.
    pub pc: Option<u32>,
    pub block: RamBlock,
    /// Physical offset of `bytes[0]`.
    pub offset: u32,
    pub bytes: [u8; 4],
    /// The bytes that were written. Bit 0 is `bytes[0]`.
    pub lanes: u8,
    /// Master-clock edge.
    pub at: u64,
}

/// Report a write at a physical address, if it reached RAM.
pub(super) fn report_ram_write<D: Tap>(
    tap: &mut D,
    bus: &TdoBus,
    writer: RamWriter,
    address: u32,
    (bytes, lanes): ([u8; 4], u8),
    at: u64,
) {
    if D::RAM_WRITES
        && let Some((block, offset)) = bus.ram_block(address)
    {
        tap.ram_write(RamWrite {
            writer,
            pc: None,
            block,
            offset,
            bytes,
            lanes,
            at,
        });
    }
}

/// Report the VRAM page that a serial-port store wrote. `mask` is the write
/// mask of the store, one bit for each bit of a word.
pub(super) fn report_sport_page<D: Tap>(
    tap: &mut D,
    bus: &TdoBus,
    page: usize,
    mask: u32,
    at: u64,
) {
    if !D::RAM_WRITES {
        return;
    }
    let lanes = mask
        .to_be_bytes()
        .iter()
        .enumerate()
        .fold(0, |lanes, (index, byte)| {
            lanes | (u8::from(*byte != 0) << index)
        });
    let Some(words) = bus.vram.bytes().get(page..page + SAM_PAGE_BYTES) else {
        return;
    };
    let mut offset = u32::try_from(page).unwrap_or(u32::MAX);
    for word in words.chunks_exact(4) {
        if lanes != 0 {
            tap.ram_write(RamWrite {
                writer: RamWriter::Arm,
                pc: None,
                block: RamBlock::Vram,
                offset,
                bytes: [word[0], word[1], word[2], word[3]],
                lanes,
                at,
            });
        }
        offset += 4;
    }
}

/// Run to `target` and return the reported writes, after checking that they
/// explain all that changed in RAM.
#[cfg(test)]
pub(super) fn checked_ram_writes(system: &mut System<Tdo>, target: Time) -> Vec<RamWrite> {
    let bus = &system.machine().bus;
    let mut dram = bus.dram.bytes().to_vec();
    let mut vram = bus.vram.bytes().to_vec();
    let mut writes = Vec::new();
    let taps = Taps {
        ram_writes: Some(&mut writes),
        ..Taps::default()
    };
    let execution = system.tdo_config().execution;
    let outcome =
        DebugState::new(false, execution).run_with_sinks(system, target, &mut (), &mut (), taps);
    assert!(matches!(outcome, Ok(Outcome::Reached(cut)) if cut == target));
    for write in &writes {
        assert!(write.at < target.edge);
        let ram = match write.block {
            RamBlock::Dram => &mut dram,
            RamBlock::Vram => &mut vram,
        };
        for (index, byte) in write.bytes.into_iter().enumerate() {
            if write.lanes & (1 << index) != 0 {
                ram[write.offset as usize + index] = byte;
            }
        }
    }
    let bus = &system.machine().bus;
    assert!(dram == bus.dram.bytes(), "an unreported DRAM write");
    assert!(vram == bus.vram.bytes(), "an unreported VRAM write");
    writes
}

/// Observers of the retained execution, for the owner of a live session.
/// They see each committed event once, whatever the debugger runs to find it.
#[derive(Default)]
pub struct Taps<'a> {
    /// Appended in execution order when the run ends.
    pub instructions: Option<&'a mut Vec<Issue>>,
    /// Appended in execution order when the run ends.
    pub touches: Option<&'a mut Vec<Touch>>,
    /// Every write to DRAM and VRAM, by any master. Appended when the run ends.
    pub ram_writes: Option<&'a mut Vec<RamWrite>>,
    pub faults: Option<&'a mut TdoFaultProbe>,
    /// Replaces the history that [`DebugState::record_swi`] keeps.
    pub swi: Option<(&'a mut SwiTrace, SwiResolver)>,
}

/// Debugger state for a 3DO system that somebody else owns.
///
/// Every call takes the system it debugs. The owner calls [`Self::forget_cut`]
/// after it moves the system in any other way, and [`Self::rebind`] after it
/// replaces the system. Integrity and the execution profile are fixed at
/// attachment so every view, mutation and debugger command shares the gate.
pub struct DebugState {
    integrity: bool,
    execution: TdoExecutionProfile,
    recording: bool,
    rules: BTreeMap<u64, Rule>,
    nav: Navigation,
    resume: Vec<Stop>,
    history: History,
    swi_resolver: Option<SwiResolver>,
    swi_history: SwiTrace,
    recovery: Option<Slot<TdoMachine>>,
    equality: Option<Slot<TdoMachine>>,
    next_id: u64,
    arm_stop_pc: Option<u32>,
    dspp_stop_pc: Option<u32>,
}

impl DebugState {
    #[must_use]
    pub const fn new(integrity: bool, execution: TdoExecutionProfile) -> Self {
        Self {
            integrity,
            execution,
            recording: false,
            rules: BTreeMap::new(),
            nav: Navigation::new(),
            resume: Vec::new(),
            history: History::new(),
            swi_resolver: None,
            swi_history: SwiTrace::new(),
            recovery: None,
            equality: None,
            next_id: 1,
            arm_stop_pc: None,
            dspp_stop_pc: None,
        }
    }

    #[must_use]
    pub const fn integrity(&self) -> bool {
        self.integrity
    }

    #[must_use]
    pub fn armed(&self) -> bool {
        !self.integrity && (!self.rules.is_empty() || self.nav.goal.is_some())
    }

    #[must_use]
    pub const fn step_pending(&self) -> bool {
        !self.integrity && self.nav.goal.is_some()
    }

    /// Drop what describes the current cut, for an owner that moved the system
    /// without this debugger. Rules stay and a pending step is cancelled.
    pub fn forget_cut(&mut self) {
        self.resume.clear();
        self.nav = Navigation::new();
        self.arm_stop_pc = None;
        self.dspp_stop_pc = None;
    }

    /// Follow a replacement system. Recovery slots belong to one instance.
    pub fn rebind(&mut self) {
        self.forget_cut();
        self.recovery = None;
        self.equality = None;
    }

    /// Cancel a pending step.
    pub const fn cancel_step(&mut self) {
        self.nav.goal = None;
    }

    fn permit(&self) -> Result<(), Error> {
        if self.integrity {
            Err(Error::Integrity)
        } else {
            Ok(())
        }
    }

    /// Admits an operation that depends on the Exact schedule (ADR-0026).
    fn permit_exact(&self) -> Result<(), Error> {
        self.permit()?;
        match self.execution {
            TdoExecutionProfile::Exact => Ok(()),
            TdoExecutionProfile::Play => Err(Error::PlayProfile),
        }
    }

    fn allocate_id(&mut self) -> Result<u64, Error> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(Error::Unavailable)?;
        Ok(id)
    }

    /// # Errors
    /// Refuses integrity sessions, the Play profile, or selectors outside the CPU's address space.
    pub fn set_rule(&mut self, rule: Rule) -> Result<u64, Error> {
        self.permit_exact()?;
        let valid = match (rule.space, rule.access) {
            (Space::Arm, _) => true,
            (Space::Data, Access::Read | Access::Write)
            | (Space::Program, Access::Execute | Access::Read | Access::Fetch) => {
                *rule.addresses.end() <= 0x3ff
            }
            _ => false,
        };
        let phase_valid = if rule.access == Access::Execute {
            rule.phase == Phase::Pre
        } else {
            rule.phase == Phase::Post
                || (rule.status.is_none() && (rule.access == Access::Write || rule.value.is_none()))
        };
        if !valid || !phase_valid || rule.addresses.is_empty() {
            return Err(Error::InvalidRule);
        }
        let id = self.allocate_id()?;
        self.rules.insert(id, rule);
        Ok(id)
    }

    /// # Errors
    /// Refuses integrity sessions or unknown IDs.
    pub fn clear_rule(&mut self, rule: u64) -> Result<(), Error> {
        self.permit()?;
        if self.nav.goal.is_some_and(|goal| goal.id == rule) {
            self.nav.goal = None;
        } else if self.rules.remove(&rule).is_none() {
            return Err(Error::UnknownRule);
        }
        self.resume.retain(|stop| stop.rule != rule);
        Ok(())
    }

    /// # Errors
    /// Refuses integrity sessions, the Play profile, or exhausted rule IDs.
    pub fn step(&mut self, system: &System<Tdo>, cpu: Cpu, mode: Step) -> Result<u64, Error> {
        self.permit_exact()?;
        let id = self.allocate_id()?;
        // Standing before the target already, a run to it goes round once more.
        let standing = match cpu {
            Cpu::Arm => self.arm_next(system),
            Cpu::Dspp => self.dspp_stop_pc,
        };
        if self
            .nav
            .arm_boundary
            .is_some_and(|(at, _)| at <= system.cut().edge)
        {
            self.nav.arm_boundary = None;
        }
        self.nav.goal = Some(Goal {
            id,
            cpu,
            mode,
            started: matches!(mode, Step::To(target) if standing != Some(target)),
            back: None,
            depth: 0,
        });
        Ok(id)
    }

    /// # Errors
    /// Refuses integrity sessions or the Play profile.
    pub fn record(&mut self, enabled: bool) -> Result<(), Error> {
        self.permit_exact()?;
        if enabled != self.recording {
            self.history.sample_start = None;
            self.history.sample.clear();
        }
        self.recording = enabled;
        Ok(())
    }

    /// Enable SWI tracing with a passive guest metadata resolver, or suspend it.
    ///
    /// # Errors
    /// Refuses integrity sessions or the Play profile.
    pub fn record_swi(&mut self, resolver: Option<SwiResolver>) -> Result<(), Error> {
        self.permit_exact()?;
        self.swi_resolver = resolver;
        Ok(())
    }

    /// # Errors
    /// Refuses integrity sessions.
    pub fn swi_trace(&self) -> Result<&SwiTrace, Error> {
        self.permit()?;
        Ok(&self.swi_history)
    }

    /// # Errors
    /// Refuses integrity sessions.
    pub fn history(&self) -> Result<&History, Error> {
        self.permit()?;
        Ok(&self.history)
    }

    /// # Errors
    /// Refuses integrity sessions.
    pub fn dspp_registers<'a>(&self, system: &'a System<Tdo>) -> Result<&'a PipelineState, Error> {
        self.permit()?;
        Ok(system.tdo_dspp().peek_pipeline())
    }

    /// Returns the visible registers, with the address from
    /// [`Self::arm_instruction`] in R15. Without one, R15 is the raw fetch
    /// address, which is ahead of the instruction in progress.
    ///
    /// # Errors
    /// Refuses integrity sessions.
    ///
    /// # Panics
    /// Never panics; index 15 is always within `[u32; 16]`.
    pub fn arm_registers(&self, system: &System<Tdo>) -> Result<([u32; 16], u32), Error> {
        self.permit()?;
        let state = system.tdo_registers();
        let mut regs = state.r;
        if let Some(pc) = self.arm_instruction(system)? {
            regs[15] = pc;
        }
        Ok((regs, state.cpsr))
    }

    /// The ARM instruction in progress, or the next one between instructions.
    /// `None` while reset is held.
    ///
    /// # Errors
    /// Refuses integrity sessions.
    pub fn arm_instruction(&self, system: &System<Tdo>) -> Result<Option<u32>, Error> {
        self.permit()?;
        Ok(self
            .arm_observed_next(system)
            .or(self.nav.arm_current)
            .or_else(|| system.machine().arm.current_pc()))
    }

    /// The ARM instruction that has yet to start at a cut between instructions.
    fn arm_next(&self, system: &System<Tdo>) -> Option<u32> {
        self.arm_observed_next(system)
            .or_else(|| match self.nav.arm_current {
                Some(_) => None,
                None => system.machine().arm.synchronous_pc(),
            })
    }

    fn arm_observed_next(&self, system: &System<Tdo>) -> Option<u32> {
        self.arm_stop_pc.or_else(|| {
            let (at, handler) = self.nav.arm_boundary?;
            if at > system.cut().edge {
                return None;
            }
            handler.or_else(|| {
                let state = system.tdo_registers();
                let [.., pc] = state.r;
                Some(arm_pc(pc.wrapping_sub(8), state.cpsr))
            })
        })
    }

    /// The physical RAM behind each of the first three MiB of the ARM bus.
    /// `None` where no RAM answers, or while the reset overlay covers it.
    #[must_use]
    pub fn ram_map(system: &System<Tdo>) -> [Option<(RamBlock, u32)>; 3] {
        [0, 0x0010_0000, 0x0020_0000].map(|address| Self::ram_at(system, address))
    }

    /// The RAM that the ARM60 bus maps at an address now, if any.
    #[must_use]
    pub fn ram_at(system: &System<Tdo>, address: u32) -> Option<(RamBlock, u32)> {
        let bus = &system.machine().bus;
        if bus.board.overlay_active {
            return None;
        }
        bus.ram_block(address)
    }

    /// The program word the DSPP issues next at a debugger stop. At any other
    /// cut, the next word it fetches, which can be an operand.
    ///
    /// # Errors
    /// Refuses integrity sessions.
    pub fn dspp_instruction(&self, system: &System<Tdo>) -> Result<u32, Error> {
        let pipe = self.dspp_registers(system)?;
        Ok(self
            .dspp_stop_pc
            .unwrap_or_else(|| u32::from(pipe.branch_slot().unwrap_or_else(|| pipe.pc()))))
    }

    /// # Errors
    /// Refuses integrity sessions and unavailable logical addresses.
    pub fn peek(&self, system: &System<Tdo>, space: Space, address: u32) -> Result<u32, Error> {
        self.permit()?;
        let bus = &system.machine().bus;
        match space {
            Space::Arm if bus.classify_target(address, false) != TdoTarget::Unclaimed => {
                Ok(u32::from(bus.peek_byte(address)))
            }
            Space::Program => u16::try_from(address)
                .ok()
                .and_then(|word_addr| bus.dspp.peek_n(word_addr))
                .map(u32::from)
                .ok_or(Error::Unavailable),
            Space::Data if address <= 0x3ff => {
                let word_addr = u16::try_from(address).map_err(|_| Error::Unavailable)?;
                let word = if address < 0x300 {
                    bus.dspp.peek_data(word_addr)
                } else {
                    bus.dspp.peek_eo(word_addr)
                };
                Ok(u32::from(word))
            }
            _ => Err(Error::Unavailable),
        }
    }

    /// Edit a contiguous range in directly readable ARM RAM and report
    /// whether it changed.
    ///
    /// # Errors
    /// Refuses integrity mode, overlay-covered RAM and unmapped or read-only addresses.
    /// Returns a state error if the machine is provisional.
    pub fn write_arm_ram(
        &mut self,
        system: &mut System<Tdo>,
        address: u32,
        bytes: &[u8],
    ) -> Result<bool, Error> {
        self.permit()?;
        let changed = system.access(&KEY).edit(|machine| {
            let changed = machine.bus.edit_arm_ram(address, bytes)?;
            Ok::<_, Error>((changed, changed))
        })?;
        if changed {
            self.resume.clear();
            self.nav.goal = None;
        }
        Ok(changed)
    }

    /// Edit a physical RAM block, whatever the ARM bus maps now, and report
    /// whether it changed.
    ///
    /// # Errors
    /// Refuses integrity mode and ranges outside the block.
    /// Returns a state error if the machine is provisional.
    pub fn write_ram(
        &mut self,
        system: &mut System<Tdo>,
        block: RamBlock,
        offset: usize,
        bytes: &[u8],
    ) -> Result<bool, Error> {
        self.permit()?;
        let changed = system.access(&KEY).edit(|machine| {
            let ram = match block {
                RamBlock::Dram => &mut machine.bus.dram,
                RamBlock::Vram => &mut machine.bus.vram,
            };
            let end = offset
                .checked_add(bytes.len())
                .ok_or(Error::InvalidTarget)?;
            let before = ram.bytes().get(offset..end).ok_or(Error::InvalidTarget)?;
            let changed = before != bytes;
            if changed && !ram.write(offset, bytes) {
                return Err(Error::InvalidTarget);
            }
            Ok::<_, Error>((changed, changed))
        })?;
        if changed {
            self.resume.clear();
            self.nav.goal = None;
        }
        Ok(changed)
    }

    /// Edit a DSPP program word. A prefetched branch slot retains its
    /// already latched opcode until it issues. Reports whether the word changed.
    ///
    /// # Errors
    /// Refuses integrity sessions and addresses outside the N-memory window.
    /// Returns a state error if the machine is provisional.
    pub fn write_dspp_program(
        &mut self,
        system: &mut System<Tdo>,
        address: u16,
        word: u16,
    ) -> Result<bool, Error> {
        self.permit()?;
        let dspp = system.tdo_dspp();
        let old = dspp.peek_n(address).ok_or(Error::InvalidTarget)?;
        if old != word {
            system.access(&KEY).edit(|machine| {
                machine.bus.dspp.write_n(address, word);
                Ok::<_, Error>(((), true))
            })?;
            self.resume.clear();
            self.nav.goal = None;
        }
        Ok(old != word)
    }

    /// Apply a complete ARM register batch atomically. Mode switches and
    /// edits to reserved CPSR bits are refused. Reports whether anything changed.
    ///
    /// # Errors
    /// Refuses integrity mode, invalid registers, unaligned PCs, unsupported
    /// status changes and PC changes during an outstanding transfer.
    /// Returns a state error if the machine is provisional.
    pub fn poke_arm(
        &mut self,
        system: &mut System<Tdo>,
        values: &[(usize, u32)],
    ) -> Result<bool, Error> {
        self.permit()?;
        let mut next = *system.tdo_registers();
        let mut pc = None;
        for &(index, value) in values {
            match index {
                0..=14 => *next.r.get_mut(index).ok_or(Error::InvalidTarget)? = value,
                15 if value.trailing_zeros() >= 2 && arm_pc(value, next.cpsr) == value => {
                    pc = Some(value);
                }
                16 if (next.cpsr ^ value) & !0xf000_00c0 == 0 => next.cpsr = value,
                _ => return Err(Error::InvalidTarget),
            }
        }
        let mut arm = Arm60::from_state(TdoMachine::arm_config(), next);
        if let Some(pc) = pc {
            if !arm.jump_to(pc) {
                return Err(Error::Unavailable);
            }
        }
        let changed = arm.state() != system.tdo_registers();
        if changed {
            system.access(&KEY).edit(|machine| {
                machine.arm = arm;
                Ok::<_, Error>(((), true))
            })?;
            self.resume.clear();
            self.nav = Navigation::new();
            self.arm_stop_pc = pc;
        }
        Ok(changed)
    }

    /// Advance the system and discard audiovisual output.
    ///
    /// # Errors
    /// Returns a target or state error if the requested cut cannot be reached.
    pub fn run_until(&mut self, system: &mut System<Tdo>, target: Time) -> Result<Outcome, Error> {
        self.run(
            system,
            target,
            &mut NoVideo,
            &mut (),
            Capture::None,
            Taps::default(),
        )
    }

    /// Advance with instruction tracking for an attached ARM debugger.
    ///
    /// # Errors
    /// Refuses integrity sessions, the Play profile, or an invalid target or state.
    pub fn run_for_arm_debugger(
        &mut self,
        system: &mut System<Tdo>,
        target: Time,
    ) -> Result<Outcome, Error> {
        self.permit_exact()?;
        self.run(
            system,
            target,
            &mut NoVideo,
            &mut (),
            Capture::ArmPc,
            Taps::default(),
        )
    }

    /// Advance and publish only retained pixels, indexed audio and taps.
    ///
    /// # Errors
    /// Returns a target or state error if the requested cut cannot be reached.
    pub fn run_with_sinks(
        &mut self,
        system: &mut System<Tdo>,
        target: Time,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
        taps: Taps<'_>,
    ) -> Result<Outcome, Error> {
        if !self.observes(&taps) {
            let from = validate_target(system, target)?;
            if from != target {
                self.play(system, from, target, &mut SinkOut(video), audio, true);
            }
            return Ok(Outcome::Reached(target));
        }
        let mut journal = VideoJournal::default();
        let outcome = self.run(system, target, &mut journal, audio, Capture::Pcm, taps)?;
        journal.publish(video);
        Ok(outcome)
    }

    fn observes(&self, taps: &Taps<'_>) -> bool {
        self.armed()
            || self.recording
            || self.swi_resolver.is_some()
            || taps.instructions.is_some()
            || taps.touches.is_some()
            || taps.ram_writes.is_some()
            || taps.faults.is_some()
            || taps.swi.is_some()
    }

    fn play(
        &mut self,
        system: &mut System<Tdo>,
        from: Time,
        target: Time,
        video: &mut impl VideoOut,
        audio: &mut impl AudioSink,
        pcm: bool,
    ) {
        drive(&mut Play, system, from, target, video, pcm, &mut ());
        self.nav = Navigation::new();
        self.arm_stop_pc = None;
        self.dspp_stop_pc = None;
        finish_pcm(system, pcm, audio);
    }

    fn run<V: VideoOut + Default>(
        &mut self,
        system: &mut System<Tdo>,
        target: Time,
        video: &mut V,
        audio: &mut impl AudioSink,
        capture: Capture,
        taps: Taps<'_>,
    ) -> Result<Outcome, Error> {
        let pcm = matches!(capture, Capture::Pcm);
        let from = validate_target(system, target)?;
        if from == target {
            return Ok(Outcome::Reached(from));
        }

        let armed = self.armed();
        if !self.observes(&taps) && !matches!(capture, Capture::ArmPc) {
            self.play(system, from, target, video, audio, pcm);
            return Ok(Outcome::Reached(target));
        }
        if armed {
            let slot = self.recovery.get_or_insert_with(|| system.slot());
            system.save(slot)?;
        }

        let mut result = self.pass(system, from, target, video, pcm, armed, &taps);
        let mut cut = target;
        let mut stops = Vec::new();
        if let Some(candidate) = result.candidate {
            cut = Time::tdo(candidate.min(target.edge));
            stops = core::mem::take(&mut result.stops);
            if system.cut() != cut {
                let slot = self.recovery.as_mut().ok_or(Error::Unavailable)?;
                system.access(&KEY).restore_recovery(slot)?;
                *video = V::default();
                result = self.pass(system, from, cut, video, pcm, false, &taps);
            }
        }

        if armed
            && cut == target
            && system.machine().debug_edge_due(target.edge)
            && !stops.iter().any(|stop| stop.pending)
        {
            let ties = match self.check_ceiling(system, from, target, &result.nav) {
                Ok(ties) => ties,
                Err(error) => {
                    let slot = self.recovery.as_mut().ok_or(Error::Unavailable)?;
                    system.access(&KEY).restore_recovery(slot)?;
                    finish_pcm(system, false, audio);
                    return Err(error);
                }
            };
            stops.extend(ties);
        }
        finish_pcm(system, pcm, audio);
        let period = system.machine().bus.dspp_period;
        if from != cut {
            self.resume.clear();
        }
        self.commit(result, &stops, period, taps);
        if stops.is_empty() {
            Ok(Outcome::Reached(cut))
        } else {
            Ok(Outcome::Stopped { cut, stops })
        }
    }

    /// Keep the results of the pass that reached the published cut.
    fn commit(&mut self, result: PassResult, stops: &[Stop], period: u64, taps: Taps<'_>) {
        if self.recording {
            for item in result.journal {
                self.history.record(item, period);
            }
        }
        if let Some(sink) = taps.instructions {
            sink.extend(result.issues);
        }
        if let Some(sink) = taps.touches {
            sink.extend(result.touches);
        }
        if let Some(sink) = taps.ram_writes {
            sink.extend(result.ram_writes);
        }
        if let (Some(kept), Some(faults)) = (taps.faults, result.faults) {
            *kept = faults;
        }
        match taps.swi {
            Some((trace, _)) => trace.append(result.swi_batch),
            None => self.swi_history.append(result.swi_batch),
        }
        self.nav = result.nav;
        let pending = |space| {
            stops
                .iter()
                .find(|stop| {
                    stop.pending
                        && stop.event.space == space
                        && stop.event.access == Access::Execute
                })
                .map(|stop| stop.event.address)
        };
        self.arm_stop_pc = pending(Space::Arm);
        self.dspp_stop_pc = pending(Space::Program);
        self.resume
            .extend(stops.iter().filter(|stop| stop.pending).cloned());
        if stops.iter().any(|stop| stop.step.is_some()) {
            self.nav.goal = None;
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "One private pass over one interval."
    )]
    fn pass(
        &self,
        system: &mut System<Tdo>,
        from: Time,
        target: Time,
        video: &mut impl VideoOut,
        pcm: bool,
        matching: bool,
        taps: &Taps<'_>,
    ) -> PassResult {
        let mut pass = Pass::new(
            &self.rules,
            &self.resume,
            self.nav.clone(),
            self.recording,
            from.edge,
            matching,
        );
        pass.swi_resolver = taps
            .swi
            .as_ref()
            .map(|(_, resolve)| *resolve)
            .or(self.swi_resolver);
        pass.issues = taps.instructions.is_some().then(Vec::new);
        pass.touches = taps.touches.is_some().then(Vec::new);
        pass.ram_writes = taps.ram_writes.is_some().then(Vec::new);
        pass.faults = taps.faults.as_deref().cloned();
        drive(&mut Play, system, from, target, video, pcm, &mut pass);
        pass.finish()
    }

    fn check_ceiling(
        &mut self,
        system: &mut System<Tdo>,
        from: Time,
        target: Time,
        nav: &Navigation,
    ) -> Result<Vec<Stop>, Error> {
        let Some(next) = target.edge.checked_add(1) else {
            return Ok(Vec::new());
        };
        let slot = self.equality.get_or_insert_with(|| system.slot());
        system.save(slot)?;
        // Keep the retained PCM batch armed. The equality pass can append to
        // it, so lend a fresh capture while probing the single speculative edge.
        let pcm = system.access(&KEY).with_auxiliary(|machine| {
            core::mem::replace(&mut machine.bus.pcm, super::audio::TdoPcmCapture::new())
        });
        let mut pass = Pass::new(
            &self.rules,
            &self.resume,
            nav.clone(),
            false,
            from.edge,
            true,
        );
        drive(
            &mut Play,
            system,
            target,
            Time::tdo(next),
            &mut NoVideo,
            false,
            &mut pass,
        );
        let result = pass.finish();
        let slot = self.equality.as_mut().ok_or(Error::Unavailable)?;
        let mut access = system.access(&KEY);
        let restored = access.restore_recovery(slot);
        access.with_auxiliary(|machine| machine.bus.pcm = pcm);
        restored?;
        Ok(if result.candidate == Some(target.edge) {
            result.stops
        } else {
            Vec::new()
        })
    }
}

/// Non-generic controller for an owned 3DO system.
pub struct Debugger {
    pub(super) system: System<Tdo>,
    state: DebugState,
}

impl Debugger {
    #[must_use]
    pub fn new(system: System<Tdo>, integrity: bool) -> Self {
        let execution = system.tdo_config().execution;
        Self {
            system,
            state: DebugState::new(integrity, execution),
        }
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    #[must_use]
    pub const fn integrity(&self) -> bool {
        self.state.integrity()
    }

    #[must_use]
    pub fn armed(&self) -> bool {
        self.state.armed()
    }

    #[must_use]
    pub const fn step_pending(&self) -> bool {
        self.state.step_pending()
    }

    #[must_use]
    pub fn next_field_cut(&self) -> Time {
        self.system.next_tdo_field_cut()
    }

    /// # Errors
    /// See [`DebugState::set_rule`].
    pub fn set_rule(&mut self, rule: Rule) -> Result<u64, Error> {
        self.state.set_rule(rule)
    }

    /// # Errors
    /// See [`DebugState::clear_rule`].
    pub fn clear_rule(&mut self, rule: u64) -> Result<(), Error> {
        self.state.clear_rule(rule)
    }

    /// # Errors
    /// See [`DebugState::step`].
    pub fn step(&mut self, cpu: Cpu, mode: Step) -> Result<u64, Error> {
        self.state.step(&self.system, cpu, mode)
    }

    /// # Errors
    /// See [`DebugState::record`].
    pub fn record(&mut self, enabled: bool) -> Result<(), Error> {
        self.state.record(enabled)
    }

    /// # Errors
    /// See [`DebugState::record_swi`].
    pub fn record_swi(&mut self, resolver: Option<SwiResolver>) -> Result<(), Error> {
        self.state.record_swi(resolver)
    }

    /// # Errors
    /// See [`DebugState::swi_trace`].
    pub fn swi_trace(&self) -> Result<&SwiTrace, Error> {
        self.state.swi_trace()
    }

    /// # Errors
    /// Refuses integrity sessions.
    pub fn system_view(&self) -> Result<&System<Tdo>, Error> {
        self.state.permit()?;
        Ok(&self.system)
    }

    /// # Errors
    /// See [`DebugState::history`].
    pub fn history(&self) -> Result<&History, Error> {
        self.state.history()
    }

    /// # Errors
    /// See [`DebugState::dspp_registers`].
    pub fn dspp_registers(&self) -> Result<&PipelineState, Error> {
        self.state.dspp_registers(&self.system)
    }

    /// # Errors
    /// See [`DebugState::arm_registers`].
    pub fn arm_registers(&self) -> Result<([u32; 16], u32), Error> {
        self.state.arm_registers(&self.system)
    }

    /// # Errors
    /// See [`DebugState::peek`].
    pub fn peek(&self, space: Space, address: u32) -> Result<u32, Error> {
        self.state.peek(&self.system, space, address)
    }

    /// # Errors
    /// See [`DebugState::write_arm_ram`].
    pub fn write_arm_ram(&mut self, address: u32, bytes: &[u8]) -> Result<(), Error> {
        self.state
            .write_arm_ram(&mut self.system, address, bytes)
            .map(drop)
    }

    /// # Errors
    /// See [`DebugState::write_dspp_program`].
    pub fn write_dspp_program(&mut self, address: u16, word: u16) -> Result<(), Error> {
        self.state
            .write_dspp_program(&mut self.system, address, word)
            .map(drop)
    }

    /// # Errors
    /// See [`DebugState::poke_arm`].
    pub fn poke_arm(&mut self, values: &[(usize, u32)]) -> Result<(), Error> {
        self.state.poke_arm(&mut self.system, values).map(drop)
    }

    /// # Errors
    /// See [`DebugState::run_until`].
    pub fn run_until(&mut self, target: Time) -> Result<Outcome, Error> {
        self.state.run_until(&mut self.system, target)
    }

    /// # Errors
    /// See [`DebugState::run_for_arm_debugger`].
    pub fn run_for_arm_debugger(&mut self, target: Time) -> Result<Outcome, Error> {
        self.state.run_for_arm_debugger(&mut self.system, target)
    }

    /// # Errors
    /// See [`DebugState::run_with_sinks`].
    pub fn run_with_sinks(
        &mut self,
        target: Time,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> Result<Outcome, Error> {
        self.state
            .run_with_sinks(&mut self.system, target, video, audio, Taps::default())
    }
}

#[derive(Clone, Copy)]
enum Capture {
    None,
    ArmPc,
    Pcm,
}

/// Delivery of 3DO system events to an observer that subscribes to them.
pub(super) trait TdoObserve {
    fn tdo_system(
        &mut self,
        stamp: top_bus::tdo_observe::TdoRasterStamp,
        event: top_bus::tdo_observe::TdoSystemEvent,
    );
}

impl<X: top_core::Exec> TdoObserve for top_core::Execution<'_, X> {
    fn tdo_system(
        &mut self,
        stamp: top_bus::tdo_observe::TdoRasterStamp,
        event: top_bus::tdo_observe::TdoSystemEvent,
    ) {
        if X::OBSERVED && <X::Obs as top_bus::Observer>::TDO_SYSTEM {
            self.observe(|obs| top_bus::Observer::tdo_system(obs, stamp, event));
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;
    use core::num::NonZeroU64;

    use super::*;
    use crate::{ROM_LEN, TdoConfig, TdoFirmware, TdoProfile, tests::tamper};
    use top_core::RunOutcome;

    const ROM_PC: u32 = 0x0300_0040;
    const HORIZON: Time = Time::tdo(32_000_000);

    fn fixture() -> System<Tdo> {
        let mut rom = vec![0; ROM_LEN].into_boxed_slice();
        for (offset, word) in [
            (0, 0xe59f_f010_u32), // ldr pc, [pc, #16]
            (8, 0xe1b0_f00e),     // movs pc, lr
            (0x18, ROM_PC),
            (0x40, 0xef00_000b), // swi #11
            (0x44, 0xe3a0_0007), // mov r0, #7
            (0x48, 0xeaff_fffe), // b .
        ] {
            rom[offset..offset + 4].copy_from_slice(&word.to_be_bytes());
        }
        let firmware = TdoFirmware::synthetic(rom, None).unwrap();
        System::tdo_power_on(
            TdoConfig::stock(TdoProfile::Fz1Usa),
            firmware,
            NonZeroU64::MIN,
        )
        .unwrap()
    }

    fn rule(space: Space, access: Access, address: u32) -> Rule {
        Rule {
            space,
            access,
            addresses: address..=address,
            phase: if access == Access::Execute {
                Phase::Pre
            } else {
                Phase::Post
            },
            value: None,
            status: None,
        }
    }

    fn stopped(outcome: Outcome) -> (Time, Vec<Stop>) {
        match outcome {
            Outcome::Stopped { cut, stops } => (cut, stops),
            Outcome::Reached(cut) => panic!("expected debugger stop at or before {cut:?}"),
        }
    }

    #[test]
    fn exclusive_swi_step_over_and_tied_one_use_resume() {
        let mut debug = Debugger::new(fixture(), false);
        debug.record(true).unwrap();
        let bp = debug
            .set_rule(rule(Space::Arm, Access::Execute, ROM_PC))
            .unwrap();
        let (cut, hits) = stopped(debug.run_until(HORIZON).unwrap());
        assert_eq!(
            (hits[0].rule, hits[0].event.at, hits[0].pending),
            (bp, cut, true)
        );
        assert_eq!(debug.arm_registers().unwrap().0[15], ROM_PC);
        assert!(!debug.history().unwrap().arm_hot_pcs.contains_key(&ROM_PC));
        assert_eq!(debug.run_until(cut).unwrap(), Outcome::Reached(cut));

        let added = debug
            .set_rule(rule(Space::Arm, Access::Execute, ROM_PC))
            .unwrap();
        let (same, hits) = stopped(debug.run_until(HORIZON).unwrap());
        assert_eq!((same, hits.len(), hits[0].rule), (cut, 1, added));

        let step = debug.step(Cpu::Arm, Step::Over).unwrap();
        let (_, hits) = stopped(debug.run_until(HORIZON).unwrap());
        assert_eq!((hits[0].rule, hits[0].event.address), (step, ROM_PC + 4));
        assert_eq!(debug.arm_registers().unwrap().0[0], 0);
        let history = debug.history().unwrap();
        assert_eq!(history.arm_hot_pcs.get(&ROM_PC), Some(&1));
        assert_eq!(history.arm_functions.get(&8), Some(&1));
    }

    #[test]
    fn swi_step_into_and_out_stand_before_the_next_instruction() {
        let mut debug = Debugger::new(fixture(), false);
        debug
            .set_rule(rule(Space::Arm, Access::Execute, ROM_PC))
            .unwrap();
        let _ = stopped(debug.run_until(HORIZON).unwrap());
        debug.step(Cpu::Arm, Step::Into).unwrap();
        let (_, handler) = stopped(debug.run_until(HORIZON).unwrap());
        assert_eq!(handler[0].event.address, 8);
        debug.step(Cpu::Arm, Step::Out).unwrap();
        let (_, resumed) = stopped(debug.run_until(HORIZON).unwrap());
        assert_eq!(resumed[0].event.address, ROM_PC + 4);
        assert_eq!(debug.arm_registers().unwrap().0[0], 0);
    }

    fn dsp_fixture() -> System<Tdo> {
        let mut system = fixture();
        tamper(&mut system, |m| {
            let dspp = &mut m.bus.dspp;
            for (pc, word) in [(0, 0x9920), (1, 0xc05a), (2, 0x8380)] {
                dspp.write_n(pc, word);
            }
            dspp.set_running(true);
            dspp.set_reload(10);
        });
        system
    }

    #[test]
    fn dspp_write_watch_retains_one_strobe_and_matches_play_at_the_cut() {
        let mut debug = Debugger::new(dsp_fixture(), false);
        debug.record(true).unwrap();
        let execute = debug
            .set_rule(rule(Space::Program, Access::Execute, 0))
            .unwrap();
        let write = debug
            .set_rule(rule(Space::Data, Access::Write, 0x120))
            .unwrap();
        let (entry, stops) = stopped(debug.run_until(HORIZON).unwrap());
        assert_eq!(stops[0].rule, execute);
        assert_eq!(debug.peek(Space::Data, 0x120).unwrap(), 0);

        let (cut, stops) = stopped(debug.run_until(HORIZON).unwrap());
        assert!(cut.edge > entry.edge);
        assert_eq!(cut.edge, stops[0].event.at.edge + 1);
        assert_eq!(
            (stops[0].rule, stops[0].event.value, stops[0].pending),
            (write, 0x5a, false)
        );
        assert_eq!(debug.peek(Space::Data, 0x120).unwrap(), 0x5a);
        let history = debug.history().unwrap();
        assert_eq!(history.cdl.get(&(Space::Data, 0x120)), Some(&WRITE));

        let mut play = dsp_fixture();
        let mut recovery = play.slot();
        assert_eq!(
            play.run_until(&mut Play, cut, &mut recovery),
            RunOutcome::Reached(cut)
        );
        let (mut scratch, mut cache) = play.hash_tools();
        let (mut debug_scratch, mut debug_cache) = debug.system.hash_tools();
        assert_eq!(
            play.state_hash(&mut scratch, &mut cache).unwrap(),
            debug
                .system
                .state_hash(&mut debug_scratch, &mut debug_cache)
                .unwrap(),
        );
    }

    #[test]
    fn exclusive_horizon_collects_all_rules_without_retaining_the_issue() {
        let mut finder = Debugger::new(fixture(), false);
        finder
            .set_rule(rule(Space::Arm, Access::Execute, ROM_PC))
            .unwrap();
        let (horizon, _) = stopped(finder.run_until(HORIZON).unwrap());

        let mut debug = Debugger::new(fixture(), false);
        debug.record(true).unwrap();
        let first = debug
            .set_rule(rule(Space::Arm, Access::Execute, ROM_PC))
            .unwrap();
        let second = debug
            .set_rule(rule(Space::Arm, Access::Execute, ROM_PC))
            .unwrap();
        let (cut, hits) = stopped(debug.run_until(horizon).unwrap());
        assert_eq!(horizon, cut);
        assert!(hits.iter().all(|hit| hit.pending));
        assert_eq!(
            hits.iter().map(|hit| hit.rule).collect::<Vec<_>>(),
            [first, second]
        );
        assert!(!debug.history().unwrap().arm_hot_pcs.contains_key(&ROM_PC));
    }

    #[test]
    fn dspp_sample_profiler_counts_subroutine_issues_against_the_reload_budget() {
        let mut system = dsp_fixture();
        tamper(&mut system, |m| {
            for (pc, word) in [
                (0, 0x8804),
                (1, 0x8000),
                (2, 0x8380),
                (4, 0x8200),
                (5, 0x8000),
            ] {
                m.bus.dspp.write_n(pc, word);
            }
        });
        let mut debug = Debugger::new(system, false);
        debug.record(true).unwrap();
        assert_eq!(debug.run_until(HORIZON).unwrap(), Outcome::Reached(HORIZON));
        let sample = debug.history().unwrap().dspp_samples.last().unwrap();
        assert_eq!(sample.budget, 13);
        assert!(!sample.overrun);
        assert!(sample.instruments.get(&4).is_some_and(|&issues| issues > 0));
        assert_eq!(
            sample.instructions,
            sample.instruments.values().sum::<u64>()
        );
    }

    #[test]
    fn integrity_refuses_debug_operations_and_allows_ordinary_execution() {
        let mut debug = Debugger::new(fixture(), true);
        assert!(matches!(
            debug.set_rule(rule(Space::Arm, Access::Execute, ROM_PC)),
            Err(Error::Integrity)
        ));
        assert!(matches!(
            debug.step(Cpu::Dspp, Step::Into),
            Err(Error::Integrity)
        ));
        assert!(matches!(debug.record(true), Err(Error::Integrity)));
        assert!(matches!(
            debug.peek(Space::Arm, ROM_PC),
            Err(Error::Integrity)
        ));
        assert!(matches!(debug.poke_arm(&[(0, 1)]), Err(Error::Integrity)));
        assert!(matches!(debug.dspp_registers(), Err(Error::Integrity)));
        assert_eq!(debug.run_until(HORIZON).unwrap(), Outcome::Reached(HORIZON));
        assert!(debug.state.recovery.is_none() && debug.state.equality.is_none());
    }

    #[test]
    fn debugger_edits_advance_the_debug_epoch_and_host_levels_do_not() {
        let mut debug = Debugger::new(fixture(), false);
        tamper(&mut debug.system, |m| {
            m.bus.board.overlay_active = false;
            m.bus.madam.write_word(0x0004, 0x41);
        });
        let start = debug.system.debug_epoch();

        assert!(debug.system.tdo_set_pad(0, Some(1)));
        debug.system.tdo_open_tray();
        debug.system.tdo_schedule_tray_close_empty(1_000);
        assert!(debug.system.tdo_write_host_ram(0x10, &[0x55]));
        assert_eq!(debug.system.tdo_dram()[0x10], 0x55);
        assert_eq!(debug.system.debug_epoch(), start);

        debug.write_arm_ram(0x10, &[0xAA]).unwrap();
        assert_eq!(debug.system.debug_epoch(), start + 1);
        debug.write_dspp_program(0, 0x8380).unwrap();
        assert_eq!(debug.system.debug_epoch(), start + 2);
        debug.poke_arm(&[(0, 0x1234)]).unwrap();
        assert_eq!(debug.system.debug_epoch(), start + 3);

        // Writing the values already present is not an edit.
        debug.write_arm_ram(0x10, &[0xAA]).unwrap();
        debug.write_dspp_program(0, 0x8380).unwrap();
        debug.poke_arm(&[(0, 0x1234)]).unwrap();
        assert_eq!(debug.system.debug_epoch(), start + 3);
    }

    #[test]
    fn a_run_to_an_address_stops_before_it_and_goes_round_when_already_there() {
        let mut debug = Debugger::new(fixture(), false);
        let first = debug.step(Cpu::Arm, Step::To(ROM_PC + 8)).unwrap();
        let (cut, hits) = stopped(debug.run_until(HORIZON).unwrap());
        assert_eq!((hits[0].rule, hits[0].event.address), (first, ROM_PC + 8));
        assert!(!debug.step_pending());
        assert_eq!(debug.arm_registers().unwrap().0[0], 7);

        // The instruction there branches to itself.
        debug.step(Cpu::Arm, Step::To(ROM_PC + 8)).unwrap();
        let (again, hits) = stopped(debug.run_until(HORIZON).unwrap());
        assert!(again.edge > cut.edge);
        assert_eq!(hits[0].event.address, ROM_PC + 8);
    }

    #[test]
    fn taps_see_each_instruction_once_across_a_stop() {
        let mut free = Vec::new();
        let mut system = fixture();
        let mut state = DebugState::new(false, TdoExecutionProfile::Exact);
        let run = |state: &mut DebugState, system: &mut System<Tdo>, seen: &mut Vec<u32>| {
            let mut issues = Vec::new();
            let outcome = state
                .run_with_sinks(
                    system,
                    HORIZON,
                    &mut (),
                    &mut (),
                    Taps {
                        instructions: Some(&mut issues),
                        ..Taps::default()
                    },
                )
                .unwrap();
            seen.extend(issues.iter().map(|issue| issue.event.address));
            outcome
        };
        assert_eq!(
            run(&mut state, &mut system, &mut free),
            Outcome::Reached(HORIZON)
        );

        let mut split = Vec::new();
        let mut system = fixture();
        let mut state = DebugState::new(false, TdoExecutionProfile::Exact);
        let id = state
            .set_rule(rule(Space::Arm, Access::Execute, ROM_PC + 4))
            .unwrap();
        let _ = stopped(run(&mut state, &mut system, &mut split));
        assert_eq!(split.last(), Some(&8));
        state.clear_rule(id).unwrap();
        run(&mut state, &mut system, &mut split);
        assert_eq!(split, free);
    }

    #[test]
    fn write_arm_ram_follows_live_msysbits_and_rejects_window_crossings() {
        let mut debug = Debugger::new(fixture(), false);
        tamper(&mut debug.system, |m| m.bus.board.overlay_active = false);

        // MSYSBits = 0x22: 1 MiB DRAM set 0, 2 MiB declared VRAM (1 MiB fitted at 0x0010_0000).
        tamper(&mut debug.system, |m| m.bus.madam.write_word(0x0004, 0x22));
        assert!(
            debug
                .write_arm_ram(0x0010_0004, &[0x12, 0x34, 0x56, 0x78])
                .is_ok()
        );
        assert_eq!(
            &debug.system.machine().bus.vram.bytes()[4..8],
            &[0x12, 0x34, 0x56, 0x78]
        );
        assert_eq!(
            &debug.system.machine().bus.dram.bytes()[0x0010_0004..0x0010_0008],
            &[0; 4]
        );
        assert_eq!(debug.peek(Space::Arm, 0x0010_0004).unwrap(), 0x12);
        assert!(matches!(
            debug.write_arm_ram(0x0020_0000, &[0xAA]),
            Err(Error::Unavailable)
        ));
        assert!(matches!(
            debug.write_arm_ram(0x000F_FFFE, &[1, 2, 3, 4]),
            Err(Error::InvalidTarget)
        ));

        // MSYSBits = 0x41: 4 MiB declared DRAM set 0 mirrored every 1 MiB onto physical DRAM set 0.
        tamper(&mut debug.system, |m| m.bus.madam.write_word(0x0004, 0x41));
        assert!(debug.write_arm_ram(0x0010_0010, &[0xDE, 0xAD]).is_ok());
        assert_eq!(
            &debug.system.machine().bus.dram.bytes()[0x10..0x12],
            &[0xDE, 0xAD]
        );
        assert_eq!(debug.peek(Space::Arm, 0x0000_0010).unwrap(), 0xDE);
        assert!(matches!(
            debug.write_arm_ram(0x000F_FFFE, &[1, 2, 3, 4]),
            Err(Error::InvalidTarget)
        ));

        // MSYSBits = 0x29: contiguous 2 MiB DRAM allows crossing 1 MiB; DRAM->VRAM fails.
        tamper(&mut debug.system, |m| m.bus.madam.write_word(0x0004, 0x29));
        assert!(debug.write_arm_ram(0x000F_FFFE, &[9, 8, 7, 6]).is_ok());
        assert_eq!(
            &debug.system.machine().bus.dram.bytes()[0x000F_FFFE..0x0010_0002],
            &[9, 8, 7, 6]
        );
        assert!(matches!(
            debug.write_arm_ram(0x001F_FFFE, &[1, 2, 3, 4]),
            Err(Error::InvalidTarget)
        ));
    }
}
