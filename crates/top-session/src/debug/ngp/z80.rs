// SPDX-License-Identifier: MPL-2.0
//! The sound Z80 as a second debuggable source of the Pocket facet.
//!
//! Everything Z80-specific lives here: the read views, the observer half that matches
//! rules and steps against the Z80's probe events, the call history, the trace entries, the
//! listing, and the Z80's feeds to the Code/Data Logger and the profiler. The rule store, the
//! run loop and the conditional-rule bookkeeping are the TLCS-900/H facet's own and serve
//! both CPUs. See the header of `ngp.rs` for the contract.

use alloc::{collections::VecDeque, string::String, vec::Vec};
use top_core::{
    CycleKind, Flow, ProbeEvent, RuleMatch,
    ngp::{NgpDebugExt, SoundEvent},
    observe::{RegisterSample, StackBoundary, StackFlow, Z80Sample},
};
use top_host_api::{
    AccessKind, AccessSpace, AddressSpace, DebugError, ListingLine, Location, MAX_TRACE_BYTES,
    Register, RuleSelector, StepUnit, StopDetail, TraceCpuMask, TraceEntry, TraceRegisters,
};
use top_probe::{
    listing::{self, Cpu},
    ngp::Cpu as NameCpu,
};

use super::{CALL_HISTORY, Nav, NgpDebugSession, NgpObserver, SOUND_Z80, Step, profile};

/// The sound Z80's own 16-bit map: the shared RAM at `0000h..=0FFFh` and the mailbox latch
/// at `8000h`. The other addresses are devices or open. A peek there is
/// [`DebugError::Unavailable`], so it never strobes a latch that a bus read would.
pub const SOUND_Z80_SPACE: AddressSpace = AddressSpace(6);
/// The Z80's I/O port space, for `IN` and `OUT` cycles. A port is the low byte of the
/// 16-bit address the Z80 drives (`OUT (n),A` and `IN A,(n)` put the accumulator on the
/// high byte, `(C)` forms put `B`). A rule names the port number and the byte transferred.
/// Nothing is stored here, so a peek is [`DebugError::InvalidTarget`].
pub const SOUND_Z80_PORTS: AddressSpace = AddressSpace(7);
pub(super) const CPU_NAME: &str = "Z80";
pub(super) const MASK: u32 = 0xffff;
/// The highest port number.
pub(super) const PORT_MASK: u32 = 0xff;
/// The master number of the Z80 in the probe events.
pub(super) const MASTER: u8 = 1;
/// The longest instruction the core reports with an instruction start.
const START_BYTES: usize = 4;

/// The instruction the Z80 started most recently.
#[derive(Clone, Copy)]
pub(super) struct Current {
    pc: u16,
    /// The registers before the instruction.
    registers: Z80Sample,
}

/// The instruction the profiler is timing: where it started, how control left it and where
/// the next instruction must start if nothing but the instruction moved control.
#[derive(Clone, Copy)]
struct Measured {
    pc: u16,
    at: u64,
    /// The edge of its retirement, once it retired.
    retired: Option<u64>,
    /// The fetch pointer the last boundary left, which is where the next instruction starts
    /// unless the sound gate or a debugger poke moved the CPU.
    expect: u32,
    flow: profile::Flow,
    /// The handler an interrupt entered after the instruction retired.
    entered: Option<u32>,
}

/// What the observer keeps for the sound CPU.
#[derive(Clone, Default)]
pub(super) struct SoundState {
    current: Option<Current>,
    pub(super) calls: VecDeque<StackBoundary>,
    /// The stack pointer a return left behind, until the next boundary.
    returned: Option<u16>,
    /// Trace entries held back while a main-CPU entry is still being filled with bytes.
    pending: Vec<TraceEntry>,
    /// The instruction the profiler is timing, present only while it is on.
    measured: Option<Measured>,
    /// The next byte consumed is the first of its instruction.
    first_byte: bool,
    /// The bus cycle that follows fetched an instruction byte, so it is not a data access.
    instruction_cycle: bool,
}

/// Whether a decoded instruction opens a call frame. A conditional call that is not taken
/// opens none, which the step compares against the stack to tell.
pub(super) fn is_call(text: &str) -> bool {
    text.split_whitespace()
        .next()
        .is_some_and(|name| matches!(name, "CALL" | "RST"))
}

impl SoundState {
    pub(super) fn clear(&mut self) {
        self.current = None;
        self.returned = None;
        self.pending.clear();
        self.measured = None;
        self.first_byte = false;
        self.instruction_cycle = false;
    }
}

fn spec_matches(rule: &top_host_api::Rule, pc: u32) -> bool {
    rule.source == SOUND_Z80 && rule.selector == (RuleSelector::Instruction { pc })
}

impl NgpObserver {
    /// Match the Z80's probe events against its rules, conditional rules and step.
    pub(super) fn probe_sound(
        &mut self,
        event: &ProbeEvent,
        resumed: bool,
    ) -> Flow<Vec<RuleMatch<StopDetail>>> {
        self.log_sound_access(event);
        if self.rules.is_empty() && self.conds.is_empty() && self.step.is_none() {
            return Flow::Continue;
        }
        let mut matches = Vec::new();
        match *event {
            ProbeEvent::Insn { pc, at, .. } => {
                for (&rule_id, rule) in &self.rules {
                    if spec_matches(rule, pc) {
                        matches.push(RuleMatch {
                            rule_id,
                            reason: StopDetail::Instruction { pc },
                        });
                    }
                }
                for (&rule_id, spec) in &self.conds {
                    if spec.z80 && spec.pc == pc && !self.sound_false_at(spec, pc, at) {
                        matches.push(RuleMatch {
                            rule_id,
                            reason: StopDetail::Instruction { pc },
                        });
                    }
                }
                // The stop being resumed is the instruction a step starts from.
                if !resumed
                    && let Some(step) = self.step
                    && step.source == SOUND_Z80
                    && self.sound_step_hits(step.nav, pc)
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
                // A memory cycle is in the Z80's map. An `IN` or `OUT` cycle is in the port
                // space, at the port number the low address byte names. The same rules
                // hold for both: the effect is done and the byte is the value.
                let (space, kind, first) = match kind {
                    CycleKind::Read => (SOUND_Z80_SPACE, AccessKind::Read, u64::from(addr)),
                    CycleKind::Write => (SOUND_Z80_SPACE, AccessKind::Write, u64::from(addr)),
                    CycleKind::IoRead => (
                        SOUND_Z80_PORTS,
                        AccessKind::Read,
                        u64::from(addr & PORT_MASK),
                    ),
                    CycleKind::IoWrite => (
                        SOUND_Z80_PORTS,
                        AccessKind::Write,
                        u64::from(addr & PORT_MASK),
                    ),
                    _ => return Flow::Continue,
                };
                let last = first + (size as u64).saturating_sub(1);
                for (&rule_id, rule) in &self.rules {
                    if rule.source == SOUND_Z80
                        && let RuleSelector::Access {
                            space: AccessSpace::Architectural(wanted_space),
                            addresses,
                            kind: wanted,
                            value,
                            ..
                        } = &rule.selector
                        && *wanted_space == space
                        && *wanted == kind
                        && *addresses.start() <= last
                        && first <= *addresses.end()
                        && value.is_none_or(|v| v == u64::from(data))
                    {
                        matches.push(RuleMatch {
                            rule_id,
                            reason: StopDetail::Access {
                                space: AccessSpace::Architectural(space),
                                address: first,
                                kind,
                                lanes: 1,
                                phase: top_host_api::AccessPhase::Post,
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

    /// Whether the condition of `spec` is decidably false at the Z80 instruction at `pc`.
    /// Only a condition that reads no memory can be decided here.
    fn sound_false_at(&self, spec: &super::Spec, pc: u32, at: u64) -> bool {
        let Some(condition) = spec.condition.as_ref().filter(|c| !c.peeks()) else {
            return false;
        };
        let Some(current) = self.z80.current.filter(|c| u32::from(c.pc) == pc) else {
            return false;
        };
        let context = super::condition::Context {
            registers: super::condition::Regs::Z80(&current.registers),
            pc,
            tick: at,
            peek: &|_| None,
        };
        matches!(condition.evaluate(&context), Ok(0))
    }

    fn sound_step_hits(&self, nav: Nav, pc: u32) -> bool {
        match nav {
            Nav::Into => true,
            Nav::Over {
                pc: target,
                sp: depth,
            } => {
                pc == target
                    && self
                        .z80
                        .current
                        .is_some_and(|c| u32::from(c.registers.sp) == depth)
            }
            // The stack pointer after the return is above the step's own frame, within
            // half the 16-bit stack, so a return from a deeper call does not count.
            Nav::Out { sp: depth } => self.z80.returned.is_some_and(|after| {
                (1..0x8000).contains(&after.wrapping_sub(u16::try_from(depth).unwrap_or(0)))
            }),
            Nav::RunTo { pc: target } => pc == target,
        }
    }

    /// The sound CPU's start-of-instruction registers when it started the instruction at `pc`.
    pub(super) fn sound_sample_at(&self, pc: u32) -> Option<Z80Sample> {
        self.z80
            .current
            .filter(|c| u32::from(c.pc) == pc)
            .map(|c| c.registers)
    }

    /// One observation of the Z80, delivered in the order the CPU produces it.
    pub(super) fn sound_observation(&mut self, event: SoundEvent) {
        match event {
            SoundEvent::Instruction {
                at,
                pc,
                bytes,
                registers,
            } => {
                self.z80.current = Some(Current { pc, registers });
                self.z80.first_byte = true;
                self.z80.instruction_cycle = false;
                self.profile_sound_start(at, pc);
                self.trace_sound(at, pc, bytes, &registers);
            }
            SoundEvent::Byte { addr } => {
                if let Some(cdl) = &mut self.cdl {
                    cdl.z80_instruction_byte(addr, self.z80.first_byte);
                }
                self.z80.first_byte = false;
                self.z80.instruction_cycle = true;
            }
            SoundEvent::Stack(boundary) => {
                self.profile_sound_boundary(boundary);
                self.z80.returned = match boundary.flow {
                    StackFlow::Return { popped } => u16::try_from(popped.sp).ok(),
                    _ => None,
                };
                if boundary.flow != StackFlow::Ordinary {
                    if self.z80.calls.len() == CALL_HISTORY {
                        self.z80.calls.pop_front();
                    }
                    self.z80.calls.push_back(boundary);
                }
            }
        }
    }

    /// Feed a Z80 data access to the Code/Data Logger. The bus cycle that fetched an
    /// instruction byte is not a data access, and the port cycles are outside the logger.
    fn log_sound_access(&mut self, event: &ProbeEvent) {
        let ProbeEvent::After { addr, kind, .. } = *event else {
            return;
        };
        let instruction_cycle = core::mem::take(&mut self.z80.instruction_cycle);
        if instruction_cycle {
            return;
        }
        if let (Some(cdl), Ok(addr)) = (&mut self.cdl, u16::try_from(addr)) {
            match kind {
                CycleKind::Read => cdl.z80_access(addr, false),
                CycleKind::Write => cdl.z80_access(addr, true),
                _ => {}
            }
        }
    }

    /// An instruction starts: finish the one before it, and begin timing this one.
    ///
    /// The previous instruction costs the edges up to this start, so interrupt entry and
    /// halted time charge it. When this instruction did not start where the previous one
    /// left the fetch pointer, something else moved the CPU (the sound gate reset it, or a
    /// debugger poke), so the previous instruction costs only its own time and the stack
    /// context goes. One that never retired is dropped for the same reason.
    fn profile_sound_start(&mut self, at: u64, next: u16) {
        let Some(stages) = self.stage.as_mut() else {
            self.z80.measured = None;
            return;
        };
        if let Some(prev) = self.z80.measured.take() {
            let pc = u32::from(prev.pc);
            let record = match prev.retired {
                None => profile::Retired::abandoned(pc),
                Some(retired) if prev.expect != u32::from(next) => profile::Retired {
                    pc,
                    ticks: retired.saturating_sub(prev.at),
                    flow: profile::Flow::Lost,
                    entered: None,
                },
                Some(_) => {
                    let (flow, entered) = match (prev.flow, prev.entered) {
                        (profile::Flow::Plain, Some(handler)) => {
                            (profile::Flow::Interrupt(handler), None)
                        }
                        other => other,
                    };
                    profile::Retired {
                        pc,
                        ticks: at.saturating_sub(prev.at),
                        flow,
                        entered,
                    }
                }
            };
            stages.z80.push(record);
        }
        self.z80.measured = Some(Measured {
            pc: next,
            at,
            retired: None,
            expect: 0,
            flow: profile::Flow::Plain,
            entered: None,
        });
    }

    /// A boundary of the instruction being timed: its retirement, and how control left it.
    fn profile_sound_boundary(&mut self, boundary: StackBoundary) {
        let Some(measured) = self.z80.measured.as_mut() else {
            return;
        };
        measured.expect = boundary.pc;
        measured.retired.get_or_insert(boundary.at);
        match boundary.flow {
            StackFlow::Call { .. } => measured.flow = profile::Flow::Call(boundary.pc),
            StackFlow::Return { .. } => measured.flow = profile::Flow::Return,
            // A handler entry that pushed a return address opens a frame. One that did not
            // (an IM 0 opcode that is no call) is not a routine.
            StackFlow::Interrupt if boundary.interrupt_frame.is_some() => {
                measured.entered = Some(boundary.pc);
            }
            StackFlow::Interrupt | StackFlow::Ordinary | StackFlow::Exception { .. } => {}
        }
    }

    fn trace_sound(&mut self, at: u64, pc: u16, bytes: [u8; START_BYTES], sample: &Z80Sample) {
        let Some(pass) = self.pass.as_mut() else {
            return;
        };
        let config = pass.entries.config();
        if !config.cpus.contains(TraceCpuMask::Z80) {
            return;
        }
        let len = listing::decode(Cpu::Z80, u32::from(pc), &bytes)
            .map_or(START_BYTES, |row| row.bytes.len());
        let mut captured = [0; MAX_TRACE_BYTES];
        captured[..len].copy_from_slice(&bytes[..len]);
        let [af, bc, de, hl] = sample.pairs;
        let entry = TraceEntry {
            context: None,
            snes: None,
            seq: 0,
            cut: top_core::Time::ngp(at),
            source: SOUND_Z80,
            pc: u32::from(pc),
            bank: None,
            bytes: captured,
            len: u8::try_from(len).unwrap_or(0),
            registers: config.capture_registers.then_some(TraceRegisters::Z80 {
                af,
                bc,
                de,
                hl,
                ix: sample.ix,
                iy: sample.iy,
                sp: sample.sp,
                i: sample.i,
                r: sample.r,
                iff1: sample.iff1,
                iff2: sample.iff2,
                im: sample.im,
            }),
        };
        // A main-CPU entry that is still receiving bytes must stay the newest one. The Z80's
        // entry waits until it is complete, so the order of the log follows the edges.
        if self.main_entry_open() {
            self.z80.pending.push(entry);
        } else if let Some(pass) = self.pass.as_mut() {
            pass.entries.record(entry);
        }
    }

    /// Whether the main CPU's newest trace entry still lacks bytes.
    fn main_entry_open(&self) -> bool {
        self.current.is_some_and(|cur| {
            let mut text = String::new();
            top_core::ngp::disassemble(cur.pc, &cur.bytes[..usize::from(cur.len)], &mut text)
                .is_ok_and(|len| len == 0)
        })
    }

    /// Move the held-back entries into the log once the main-CPU entry is complete, or at
    /// once when `force` says it will not receive more bytes.
    pub(super) fn flush_sound_trace(&mut self, force: bool) {
        if self.z80.pending.is_empty() || (!force && self.main_entry_open()) {
            return;
        }
        let pending = core::mem::take(&mut self.z80.pending);
        if let Some(pass) = self.pass.as_mut() {
            for entry in pending {
                pass.entries.record(entry);
            }
        }
    }
}

impl NgpDebugSession {
    /// The address of the Z80 instruction a stop is about to execute, else the one in flight.
    pub(super) fn sound_pc(&self) -> u16 {
        self.stop_sound_pc
            .filter(|&(at, _)| at == self.cut())
            .map_or_else(|| self.system.ngp_sound_instruction_address(), |(_, pc)| pc)
    }

    /// The bytes at `pc` as the Z80 reads them, and whether they hold a whole instruction.
    /// An address no storage answers reads as zero, as the core's bus does.
    fn sound_bytes(&self, pc: u16) -> (Vec<u8>, bool) {
        listing::read_z80_instruction(pc, |address| {
            self.system.ngp_sound_peek(address).unwrap_or(0)
        })
    }

    pub(super) fn sound_location(&self, pc: u16) -> Location {
        let (bytes, complete) = self.sound_bytes(pc);
        Location {
            pc: u32::from(pc),
            bytes,
            label: self.name_at(NameCpu::Z80, u32::from(pc)),
            complete,
        }
    }

    /// The decoded text and length of the instruction at `pc`.
    pub(super) fn sound_decode(&self, pc: u16) -> (Vec<u8>, String) {
        let (bytes, complete) = self.sound_bytes(pc);
        let row = complete
            .then(|| listing::decode(Cpu::Z80, u32::from(pc), &bytes))
            .flatten();
        let text = row
            .as_ref()
            .map_or_else(|| String::from("??"), |row| row.instruction.clone());
        (bytes, text)
    }

    /// The target of the relative jump at `pc`, when `bytes` hold a whole one. The listing
    /// decoder reports relative targets only, so an absolute `JP` or `CALL` has none.
    pub(super) fn sound_branch_target(pc: u16, bytes: &[u8]) -> Option<u32> {
        listing::decode(Cpu::Z80, u32::from(pc), bytes)?
            .relative_target
            .map(|target| target & MASK)
    }

    pub(super) fn sound_listing(&self, pc: u32, rows: usize) -> Vec<ListingLine> {
        let mut pc = u16::try_from(pc & MASK).expect("masked to 16 bits");
        (0..rows)
            .map(|_| {
                let (bytes, text) = self.sound_decode(pc);
                let row = ListingLine {
                    pc: u32::from(pc),
                    label: self.name_at(NameCpu::Z80, u32::from(pc)),
                    target: Self::sound_branch_target(pc, &bytes)
                        .and_then(|target| self.name_at(NameCpu::Z80, target)),
                    bytes,
                    text,
                };
                pc = pc.wrapping_add(u16::try_from(row.bytes.len()).unwrap_or(1));
                row
            })
            .collect()
    }

    pub(super) fn sound_register_rows(&self) -> Vec<Register> {
        let mut rows = crate::debug::z80_registers(self.system.ngp_sound_registers());
        // The PC row names the instruction, not the fetch pointer, which runs ahead of it
        // while an instruction is in flight.
        if let Some(pc) = rows.iter_mut().find(|row| row.name == "PC") {
            pc.value = u64::from(self.sound_pc());
        }
        rows
    }

    pub(super) fn sound_peek(&self, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        if address.saturating_add(out.len() as u64) > u64::from(MASK) + 1 {
            return Err(DebugError::InvalidTarget);
        }
        let base = u16::try_from(address).expect("bounded Z80 address");
        for (offset, byte) in (0..).zip(out) {
            *byte = self
                .system
                .ngp_sound_peek(base.wrapping_add(offset))
                .ok_or(DebugError::Unavailable)?;
        }
        Ok(())
    }

    /// Where a call at `pc` returns to, when the instruction there opens a call frame.
    pub(super) fn sound_call_at(&self, pc: u16) -> Option<u32> {
        let (bytes, text) = self.sound_decode(pc);
        let len = u16::try_from(bytes.len()).ok()?;
        is_call(&text).then_some(u32::from(pc.wrapping_add(len)))
    }

    /// The navigation of a step of the Z80.
    pub(super) fn sound_step(&self, unit: StepUnit) -> Result<Step, DebugError> {
        let sp = u32::from(self.system.ngp_sound_registers().sp);
        let nav = match unit {
            StepUnit::Instruction { .. } => Nav::Into,
            // A call runs to its return address at the stack it left. Anything else
            // (including a jump or a return) is one instruction.
            StepUnit::Over { .. } => self
                .sound_call_at(self.sound_pc())
                .map_or(Nav::Into, |pc| Nav::Over { pc, sp }),
            StepUnit::Out { .. } => Nav::Out { sp },
            StepUnit::RunTo { pc, .. } if pc <= MASK => Nav::RunTo { pc },
            StepUnit::RunTo { .. } => return Err(DebugError::InvalidTarget),
            StepUnit::Line
            | StepUnit::Field
            | StepUnit::Beam(_)
            | StepUnit::Source { .. }
            | StepUnit::MariaZone
            | StepUnit::MariaDli
            | StepUnit::BranchAndDelaySlot { .. } => {
                return Err(DebugError::Unsupported);
            }
        };
        Ok(Step {
            id: 0,
            unit,
            nav,
            source: SOUND_Z80,
        })
    }
}

/// The registers the Z80 had at the start of the instruction at `pc`: the observer's sample
/// when it saw the instruction start, else the live registers.
pub(super) fn register_sample(
    obs: &NgpObserver,
    system: &top_core::System<top_core::ngp::Ngp>,
    pc: u32,
) -> Z80Sample {
    obs.sound_sample_at(pc)
        .unwrap_or_else(|| match system.ngp_sound_registers().sample() {
            RegisterSample::Z80(sample) => sample,
            RegisterSample::M68k { .. } => unreachable!("the Z80 samples as a Z80"),
        })
}
