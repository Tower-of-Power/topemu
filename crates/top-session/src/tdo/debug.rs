// SPDX-License-Identifier: MPL-2.0
//! The debugger probe of the session that plays.
//!
//! [`DebugState`] keeps the rules and finds the stops. This module gives it the
//! retained timeline: a field advances through it while a rule, a step or the
//! trace is on, and through the plain run otherwise. Prediction and
//! speculative fields never reach it.
//!
//! The ARM60 bus is one byte space. The DSPP counts in 16-bit words, so its
//! instruction addresses, rules and stops are word addresses. Its two memory
//! views are byte offsets into big-endian words, like every other memory view.
//!
//! A stop stands on an exclusive cut before the field ends. The session keeps
//! the picture and sound so far and goes on from there. A step that does not
//! arrive ends after [`STEP_FIELDS`] fields.
//!
//! DRAM and VRAM are also physical views, whatever the ARM60 bus maps now. The
//! memory search and the freezes work on them. A freeze is written back at the
//! start of each field, like a cheat, and rests while a movie records or plays.
//!
//! The last writer of a RAM byte can be any master (`writers.rs`). A page
//! that the VRAM serial port copies or fills belongs to the ARM60 store that
//! started it.

use alloc::{borrow::Cow, boxed::Box, string::String, vec::Vec};
use core::ops::RangeInclusive;

use top_core::tdo::{
    DRAM_LEN, TdoExecutionProfile, VRAM_LEN,
    debug::{
        Access, Cpu, DebugState, Error, Issue, Phase, RamBlock, Rule as MachineRule, Space, Step,
        Stop,
    },
    prelude::*,
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, CdlConfig, CdlFlags, CdlSummary, DebugCpu,
    DebugError, DebugStop, FreezeEntry, LastWriter, ListingLine, Location, MAX_TRACE_BYTES,
    MemorySearchPage, MemorySearchRefinement, MemorySearchRequest, MemorySearchRevision,
    MemorySearchSummary, Probe, Register, RegisterPoke, Rule, RuleAction, RuleId, RuleOptions,
    RuleSelector, RuleTrigger, SourceId, StepUnit, StopDetail, Time, TraceConfig, TraceCpuMask,
    TraceEntry, TraceLogView, TraceRegisters,
};
use top_probe::tdo as decode;

use super::{TDO_PLAY_PROFILE_DEBUG_REFUSAL, TdoSession, cdl, writers::Writers};
use crate::debug::{
    STEP_FIELDS,
    cdl::PhysicalCdl,
    memory_search::Search,
    mutation::{MAX_FREEZE_BYTES, MAX_FREEZE_ENTRIES},
    trace::TraceBuffer,
};

/// The ARM60, and its bus as a byte space.
pub const ARM60: SourceId = SourceId(0x3344_0000);
pub const ARM60_BUS: AddressSpace = AddressSpace(0x3344_0000);
/// The DSPP, its N-memory and its data addresses.
pub const DSPP: SourceId = SourceId(0x3344_0001);
pub const DSPP_PROGRAM: AddressSpace = AddressSpace(0x3344_0001);
pub const DSPP_DATA: AddressSpace = AddressSpace(0x3344_0002);
/// The other masters that write RAM. They have no registers or listing.
pub const CEL: SourceId = SourceId(0x3344_0010);
pub const AUDIO_DMA: SourceId = SourceId(0x3344_0011);
pub const PLAYER_BUS_DMA: SourceId = SourceId(0x3344_0012);
pub const XBUS_DMA: SourceId = SourceId(0x3344_0013);
/// The RAM blocks at their physical offsets.
pub const DRAM: AddressSpace = AddressSpace(0x3344_0003);
pub const VRAM: AddressSpace = AddressSpace(0x3344_0004);
/// The ROM that the ARM60 sees now, from the start of its window.
pub const ROM_WINDOW: AddressSpace = AddressSpace(0x3344_0005);

// `Probe::trace_cpu_choices` pairs these with `CPUS` in order.
pub(super) const ARM60_TRACE: TraceCpuMask = TraceCpuMask::from_bits(1 << 4);
pub(super) const DSPP_TRACE: TraceCpuMask = TraceCpuMask::from_bits(1 << 5);

const CPUS: [DebugCpu; 2] = [
    DebugCpu {
        source: ARM60,
        name: "ARM60",
        address_digits: 8,
        space: ARM60_BUS,
        ram_start: 0,
    },
    DebugCpu {
        source: DSPP,
        name: "DSPP",
        address_digits: 3,
        space: DSPP_PROGRAM,
        ram_start: 0,
    },
];
const SOURCES: [(SourceId, &str); 6] = [
    (ARM60, "ARM60"),
    (DSPP, "DSPP"),
    (CEL, "CEL engine"),
    (AUDIO_DMA, "Audio DMA"),
    (PLAYER_BUS_DMA, "Player bus DMA"),
    (XBUS_DMA, "Expansion bus DMA"),
];
const SPACES: [(AddressSpace, &str); 6] = [
    (ARM60_BUS, "ARM60 bus"),
    (DSPP_PROGRAM, "DSPP program"),
    (DSPP_DATA, "DSPP data"),
    (DRAM, "DRAM"),
    (VRAM, "VRAM"),
    (ROM_WINDOW, "ROM window"),
];
const ARM_REGISTERS: [&str; 17] = [
    "r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8", "r9", "r10", "r11", "r12", "r13", "r14",
    "r15", "cpsr",
];
const ROM_START: u64 = 0x0300_0000;
const DSPP_WORDS: u32 = 0x400;
const DSPP_BYTES: u64 = 0x800;
/// The VRAM in the host addresses of `tdo_write_host_ram`.
pub(super) const HOST_VRAM: u32 = 0x0020_0000;

/// A step and the fields it can still run.
pub(super) struct LiveStep {
    id: RuleId,
    unit: StepUnit,
    source: SourceId,
    pub(super) remaining: u8,
}

/// The debugger of a [`TdoSession`], idle until a rule, a step or the trace.
pub(super) struct LiveDebug {
    pub(super) state: Box<DebugState>,
    rules: Vec<(RuleId, Rule)>,
    pub(super) trace: Option<TraceBuffer>,
    pub(super) cdl: Option<PhysicalCdl>,
    pub(super) writers: Option<Writers>,
    /// The last step asked for. Stale once [`DebugState`] has none pending.
    pub(super) step: Option<LiveStep>,
    search: Option<Search>,
    freezes: Vec<FreezeEntry>,
    next_freeze: u64,
    epoch: u64,
    next_seq: u64,
}

impl LiveDebug {
    pub(super) fn new(execution: TdoExecutionProfile) -> Self {
        Self {
            state: Box::new(DebugState::new(false, execution)),
            rules: Vec::new(),
            trace: None,
            cdl: None,
            writers: None,
            step: None,
            search: None,
            freezes: Vec::new(),
            next_freeze: 0,
            epoch: 0,
            next_seq: 0,
        }
    }

    /// Whether a retained field has to go through the debugger.
    pub(super) fn active(&self) -> bool {
        self.state.armed() || self.trace.is_some() || self.cdl.is_some() || self.writers.is_some()
    }

    /// The machine moved to another point of its timeline. Rules and freezes
    /// stay.
    pub(super) fn moved(&mut self) {
        self.search = None;
        self.state.forget_cut();
        self.clear_trace();
        self.split_cdl();
        self.interrupt_writers();
    }

    /// Another machine took the place of this one. Rules and freezes stay.
    pub(super) fn replaced(&mut self) {
        self.search = None;
        self.state.rebind();
        self.clear_trace();
        self.split_cdl();
        self.interrupt_writers();
    }

    pub(super) fn interrupt_writers(&mut self) {
        if let Some(writers) = &mut self.writers {
            writers.interrupt();
        }
    }

    fn clear_trace(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        if let Some(trace) = &mut self.trace {
            trace.clear(self.epoch);
        }
    }

    /// Another timeline adds to the same code and data log.
    fn split_cdl(&mut self) {
        if let Some(cdl) = &mut self.cdl {
            self.epoch = self.epoch.wrapping_add(1);
            cdl.set_epoch(self.epoch);
        }
    }
}

/// Keep an instruction if its processor is traced.
pub(super) fn record(trace: &mut TraceBuffer, issue: Issue) {
    let event = issue.event;
    let (mask, source) = match event.space.cpu() {
        Cpu::Arm => (ARM60_TRACE, ARM60),
        Cpu::Dspp => (DSPP_TRACE, DSPP),
    };
    let config = trace.config();
    if !config.cpus.contains(mask) {
        return;
    }
    let word = event.value.to_be_bytes();
    let mut bytes = [0; MAX_TRACE_BYTES];
    let len = match event.space.cpu() {
        Cpu::Arm => {
            bytes[..4].copy_from_slice(&word);
            4
        }
        Cpu::Dspp => {
            bytes[..2].copy_from_slice(&word[2..]);
            2
        }
    };
    trace.record(TraceEntry {
        context: None,
        seq: 0,
        cut: event.at,
        source,
        pc: event.address,
        bank: None,
        bytes,
        len,
        registers: issue
            .arm
            .filter(|_| config.capture_registers)
            .map(|(args, sp, cpsr)| TraceRegisters::GbaArm { args, sp, cpsr }),
        snes: None,
    });
}

fn map_error(error: &Error) -> DebugError {
    match error {
        Error::Integrity => DebugError::Refused,
        Error::PlayProfile => DebugError::RefusedBecause(TDO_PLAY_PROFILE_DEBUG_REFUSAL),
        Error::InvalidRule | Error::InvalidTarget => DebugError::InvalidTarget,
        Error::UnknownRule => DebugError::UnknownRule,
        Error::Unavailable | Error::State(_) => DebugError::Unavailable,
    }
}

fn address(value: u64) -> Result<u32, DebugError> {
    u32::try_from(value).map_err(|_| DebugError::InvalidTarget)
}

fn cpu(source: SourceId) -> Result<Cpu, DebugError> {
    match source {
        ARM60 => Ok(Cpu::Arm),
        DSPP => Ok(Cpu::Dspp),
        _ => Err(DebugError::InvalidTarget),
    }
}

fn space(id: AddressSpace) -> Result<Space, DebugError> {
    match id {
        ARM60_BUS => Ok(Space::Arm),
        DSPP_PROGRAM => Ok(Space::Program),
        DSPP_DATA => Ok(Space::Data),
        _ => Err(DebugError::InvalidTarget),
    }
}

const fn ram_block(id: AddressSpace) -> Option<RamBlock> {
    match id {
        DRAM => Some(RamBlock::Dram),
        VRAM => Some(RamBlock::Vram),
        _ => None,
    }
}

const fn space_id(space: Space) -> AddressSpace {
    match space {
        Space::Arm => ARM60_BUS,
        Space::Program => DSPP_PROGRAM,
        Space::Data => DSPP_DATA,
    }
}

/// An instruction address that `cpu` can hold.
fn check_pc(cpu: Cpu, pc: u32) -> Result<(), DebugError> {
    let valid = match cpu {
        Cpu::Arm => pc.trailing_zeros() >= 2,
        Cpu::Dspp => pc < DSPP_WORDS,
    };
    valid.then_some(()).ok_or(DebugError::InvalidTarget)
}

/// The rule of [`DebugState`] that `rule` asks for.
fn compile(rule: &Rule) -> Result<MachineRule, DebugError> {
    let cpu = cpu(rule.source)?;
    let execute = |pc: u32| -> Result<MachineRule, DebugError> {
        check_pc(cpu, pc)?;
        Ok(MachineRule {
            space: match cpu {
                Cpu::Arm => Space::Arm,
                Cpu::Dspp => Space::Program,
            },
            access: Access::Execute,
            addresses: pc..=pc,
            phase: Phase::Pre,
            value: None,
            status: None,
        })
    };
    match &rule.selector {
        RuleSelector::Instruction { pc } => execute(*pc),
        RuleSelector::Conditional {
            trigger: RuleTrigger::Pc(pc),
            options,
        } if *options == RuleOptions::default() => execute(*pc),
        RuleSelector::Access {
            space: AccessSpace::Architectural(id),
            addresses,
            kind,
            lanes: 0,
            phase,
            value,
            status: None,
            action: RuleAction::Stop,
        } => {
            let space = space(*id)?;
            if space.cpu() != cpu {
                return Err(DebugError::InvalidTarget);
            }
            Ok(MachineRule {
                space,
                access: match kind {
                    AccessKind::Read => Access::Read,
                    AccessKind::Write => Access::Write,
                    AccessKind::Execute => Access::Execute,
                },
                addresses: address(*addresses.start())?..=address(*addresses.end())?,
                // An instruction stop always stands before the instruction.
                phase: match (kind, phase) {
                    (AccessKind::Execute, _) | (_, AccessPhase::Pre) => Phase::Pre,
                    (_, AccessPhase::Post) => Phase::Post,
                },
                value: value.map(address).transpose()?,
                status: None,
            })
        }
        _ => Err(DebugError::Unsupported),
    }
}

fn stop_detail(stop: &Stop, source: SourceId) -> StopDetail {
    let event = stop.event;
    if let Some(step) = stop.step {
        return StopDetail::Step(match step {
            Step::Into => StepUnit::Instruction { master: source },
            Step::Over => StepUnit::Over { master: source },
            Step::Out => StepUnit::Out { master: source },
            Step::To(pc) => StepUnit::RunTo { master: source, pc },
        });
    }
    if event.access == Access::Execute {
        return StopDetail::Instruction { pc: event.address };
    }
    StopDetail::Access {
        space: AccessSpace::Architectural(space_id(event.space)),
        address: u64::from(event.address),
        kind: if event.access == Access::Write {
            AccessKind::Write
        } else {
            AccessKind::Read
        },
        lanes: match (event.space, event.units) {
            (Space::Arm, 1) => 8 >> (event.address & 3),
            (Space::Arm, _) => 15,
            _ => 3,
        },
        phase: if stop.pending {
            AccessPhase::Pre
        } else {
            AccessPhase::Post
        },
        value: Some(u64::from(event.value)),
        status: event.status.map(|status| status as u32),
    }
}

impl TdoSession {
    /// Whether this session lets a debugger in. Every debugger entry asks
    /// here, except a pause, so a machine that cannot be debugged (such as one
    /// that runs a fast profile, ADR-0026) is refused in this one place.
    pub(super) fn admit_debug(&self) -> Result<(), DebugError> {
        if self.integrity_mode() {
            return Err(DebugError::Refused);
        }
        if self.settings.execution == TdoExecutionProfile::Play {
            return Err(DebugError::RefusedBecause(TDO_PLAY_PROFILE_DEBUG_REFUSAL));
        }
        Ok(())
    }

    /// Admission of an edit. A movie holds the only inputs of its timeline.
    fn admit_edit(&self) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.recording.is_some() || self.playback.is_some() {
            return Err(DebugError::RefusedBecause(
                "A 3DO movie is recording or playing.",
            ));
        }
        Ok(())
    }

    /// Edits made by a host or a debugger since power-on.
    #[must_use]
    pub const fn outside_writes(&self) -> u64 {
        self.gate.outside_writes
    }

    /// Write the frozen bytes back at the start of a field. `log` keeps them for
    /// the last writer.
    pub(super) fn apply_freezes(&mut self, log: bool) {
        if self.debug.freezes.is_empty() || self.recording.is_some() || self.playback.is_some() {
            return;
        }
        let mut changed = false;
        let cut = self.system.cut();
        let debug = &mut self.debug;
        let mut writers = debug.writers.as_mut().filter(|_| log);
        for freeze in &debug.freezes {
            let Ok(offset) = u32::try_from(freeze.address) else {
                continue;
            };
            let (ram, base, block) = if freeze.space == VRAM {
                (self.system.tdo_vram(), HOST_VRAM, RamBlock::Vram)
            } else {
                (self.system.tdo_dram(), 0, RamBlock::Dram)
            };
            let start = offset as usize;
            if ram.get(start..start + freeze.bytes.len()) != Some(freeze.bytes.as_slice()) {
                changed |= self.system.tdo_write_host_ram(base + offset, &freeze.bytes);
                if let Some(writers) = writers.as_mut() {
                    writers.record_host(block, offset, &freeze.bytes, cut);
                }
            }
        }
        if changed {
            self.gate.record_outside_write();
        }
    }

    /// The bytes of a view that a search or a freeze can use.
    fn storage(&self, space: AddressSpace) -> Result<Cow<'_, [u8]>, DebugError> {
        match space {
            DRAM => Ok(Cow::Borrowed(self.system.tdo_dram())),
            VRAM => Ok(Cow::Borrowed(self.system.tdo_vram())),
            DSPP_PROGRAM => {
                let mut bytes = [0; 0x800];
                self.peek(space, 0, &mut bytes)?;
                Ok(Cow::Owned(bytes.to_vec()))
            }
            ARM60_BUS => Err(DebugError::RefusedBecause(
                "Use the DRAM or VRAM memory instead of the ARM60 bus.",
            )),
            _ => Err(DebugError::InvalidTarget),
        }
    }

    fn edited(&mut self, changed: Result<bool, Error>) -> Result<(), DebugError> {
        if changed.map_err(|error| map_error(&error))? {
            self.gate.record_outside_write();
        }
        Ok(())
    }

    /// A RAM edit through the debugger. `place` is where its first byte landed.
    fn edited_ram(
        &mut self,
        changed: Result<bool, Error>,
        place: Option<(RamBlock, u32)>,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        if matches!(changed, Ok(true))
            && let Some(writers) = &mut self.debug.writers
            && let Some((block, offset)) = place
        {
            writers.record_host(block, offset, bytes, self.system.cut());
        }
        self.edited(changed)
    }

    /// Describe the stops at the current cut.
    pub(super) fn debug_stops(&self, stops: &[Stop]) -> Vec<DebugStop> {
        stops
            .iter()
            .map(|stop| {
                let source = match stop.event.space.cpu() {
                    Cpu::Arm => ARM60,
                    Cpu::Dspp => DSPP,
                };
                DebugStop {
                    source,
                    at: stop.event.at,
                    occurrence: stop.occurrence,
                    rule_id: stop.rule,
                    pending: stop.pending,
                    detail: stop_detail(stop, source),
                    location: self.location(source).ok(),
                    activity: None,
                }
            })
            .collect()
    }

    /// Count a finished field against a pending step. The step that used its
    /// last one is cancelled, and the stop that says so comes back.
    pub(super) fn step_limit(&mut self) -> Option<DebugStop> {
        if !self.debug.state.step_pending() {
            self.debug.step = None;
        }
        let step = self.debug.step.as_mut()?;
        step.remaining = step.remaining.saturating_sub(1);
        if step.remaining != 0 {
            return None;
        }
        let step = self.debug.step.take()?;
        self.debug.state.cancel_step();
        Some(DebugStop {
            source: step.source,
            at: self.cut(),
            occurrence: 0,
            rule_id: step.id,
            pending: false,
            detail: StopDetail::StepLimit {
                unit: step.unit,
                fields: STEP_FIELDS,
            },
            location: self.location(step.source).ok(),
            activity: None,
        })
    }

    fn peek_unit(&self, space: Space, address: u32) -> Result<u32, DebugError> {
        self.debug
            .state
            .peek(&self.system, space, address)
            .map_err(|error| map_error(&error))
    }

    /// The bytes of the instruction word at `pc`.
    fn instruction_bytes(&self, cpu: Cpu, pc: u32) -> Result<Vec<u8>, DebugError> {
        check_pc(cpu, pc)?;
        match cpu {
            Cpu::Arm => {
                let mut bytes = [0; 4];
                self.peek(ARM60_BUS, u64::from(pc), &mut bytes)?;
                Ok(bytes.to_vec())
            }
            Cpu::Dspp => {
                let mut bytes = [0; 2];
                self.peek(DSPP_PROGRAM, u64::from(pc) * 2, &mut bytes)?;
                Ok(bytes.to_vec())
            }
        }
    }

    fn edit_dspp_program(&mut self, offset: u64, bytes: &[u8]) -> Result<(), DebugError> {
        let end = offset
            .checked_add(bytes.len() as u64)
            .ok_or(DebugError::InvalidTarget)?;
        if offset % 2 != 0 || bytes.len() % 2 != 0 || end > DSPP_BYTES {
            return Err(DebugError::InvalidTarget);
        }
        let first = u16::try_from(offset / 2).map_err(|_| DebugError::InvalidTarget)?;
        let mut changed = false;
        let mut result = Ok(());
        for (word, pair) in (first..).zip(bytes.chunks_exact(2)) {
            let value = u16::from_be_bytes([pair[0], pair[1]]);
            match self
                .debug
                .state
                .write_dspp_program(&mut self.system, word, value)
            {
                Ok(new) => changed |= new,
                Err(error) => {
                    result = Err(map_error(&error));
                    break;
                }
            }
        }
        // One edit, however many words it has.
        self.edited(Ok(changed))?;
        result
    }
}

impl Probe for TdoSession {
    fn tdo_ext(&self) -> Option<&dyn top_host_api::TdoProbeExt> {
        self.admit_debug().ok()?;
        Some(self)
    }

    fn tdo_ext_mut(&mut self) -> Option<&mut dyn top_host_api::TdoProbeExt> {
        self.admit_debug().ok()?;
        Some(self)
    }

    fn cpus(&self) -> &[DebugCpu] {
        if self.admit_debug().is_err() {
            return &[];
        }
        &CPUS
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        if self.admit_debug().is_err() {
            return &[];
        }
        &SOURCES
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        if self.admit_debug().is_err() {
            return &[];
        }
        &SPACES
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        self.admit_debug().ok()?;
        match space {
            ARM60_BUS => Some(1 << 32),
            DSPP_PROGRAM | DSPP_DATA => Some(DSPP_BYTES),
            DRAM => Some(DRAM_LEN as u64),
            VRAM => Some(VRAM_LEN as u64),
            ROM_WINDOW => Some(cdl::ROM_BYTES as u64),
            _ => None,
        }
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        if self.admit_debug().is_err() {
            return Vec::new();
        }
        [DRAM, VRAM, DSPP_PROGRAM].into()
    }

    fn ram_write_watch(&self, master: SourceId) -> Option<(RangeInclusive<u64>, u8)> {
        self.admit_debug().ok()?;
        (master == ARM60).then_some((0..=u64::from(u32::MAX), 0))
    }

    fn supports_navigation(&self, master: SourceId) -> bool {
        self.admit_debug().is_ok() && cpu(master).is_ok()
    }

    fn steps_fields(&self) -> bool {
        false
    }

    /// A held freeze counts because it changes the machine. A memory search does
    /// not, because it only reads.
    fn armed(&self) -> bool {
        self.debug.state.armed() || !self.debug.freezes.is_empty()
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.debug.rules.clone()
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        let compiled = compile(&rule)?;
        let id = self
            .debug
            .state
            .set_rule(compiled)
            .map_err(|error| map_error(&error))?;
        self.debug.rules.push((id, rule));
        Ok(id)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        if !self.debug.rules.iter().any(|(known, _)| *known == id) {
            return Err(DebugError::UnknownRule);
        }
        let fresh = self.set_rule(rule)?;
        self.clear_rule(id)?;
        Ok(fresh)
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug
            .state
            .clear_rule(id)
            .map_err(|error| map_error(&error))?;
        self.debug.rules.retain(|(known, _)| *known != id);
        Ok(())
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        let (master, step) = match unit {
            StepUnit::Instruction { master } => (master, Step::Into),
            StepUnit::Over { master } => (master, Step::Over),
            StepUnit::Out { master } => (master, Step::Out),
            StepUnit::RunTo { master, pc } => {
                check_pc(cpu(master)?, pc)?;
                (master, Step::To(pc))
            }
            _ => return Err(DebugError::Unsupported),
        };
        let id = self
            .debug
            .state
            .step(&self.system, cpu(master)?, step)
            .map_err(|error| map_error(&error))?;
        self.debug.step = Some(LiveStep {
            id,
            unit,
            source: master,
            remaining: STEP_FIELDS,
        });
        Ok(id)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        // The host's own pause comes through here, also during a claim.
        self.debug.state.cancel_step();
        Ok(self.cut())
    }

    fn peek(&self, id: AddressSpace, start: u64, out: &mut [u8]) -> Result<(), DebugError> {
        self.admit_debug()?;
        if let Some(block) = ram_block(id) {
            let ram = match block {
                RamBlock::Dram => self.system.tdo_dram(),
                RamBlock::Vram => self.system.tdo_vram(),
            };
            let bytes = usize::try_from(start)
                .ok()
                .and_then(|start| ram.get(start..start.checked_add(out.len())?))
                .ok_or(DebugError::InvalidTarget)?;
            out.copy_from_slice(bytes);
            return Ok(());
        }
        if id == ROM_WINDOW {
            return start
                .checked_add(out.len() as u64)
                .filter(|end| *end <= cdl::ROM_BYTES as u64)
                .ok_or(DebugError::InvalidTarget)
                .and_then(|_| self.peek(ARM60_BUS, ROM_START + start, out));
        }
        let space = space(id)?;
        let len = self.memory_len(id).ok_or(DebugError::InvalidTarget)?;
        if start
            .checked_add(out.len() as u64)
            .is_none_or(|end| end > len)
        {
            return Err(DebugError::InvalidTarget);
        }
        let mut bytes = Vec::with_capacity(out.len());
        for offset in (start..len).take(out.len()) {
            bytes.push(if space == Space::Arm {
                self.peek_unit(space, address(offset)?)?.to_be_bytes()[3]
            } else {
                let word = self.peek_unit(space, address(offset / 2)?)?.to_be_bytes();
                word[if offset % 2 == 0 { 2 } else { 3 }]
            });
        }
        out.copy_from_slice(&bytes);
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        self.admit_debug()?;
        let state = &self.debug.state;
        match cpu(master)? {
            Cpu::Arm => {
                let (regs, cpsr) = state
                    .arm_registers(&self.system)
                    .map_err(|error| map_error(&error))?;
                Ok(ARM_REGISTERS
                    .into_iter()
                    .zip(regs.into_iter().chain([cpsr]))
                    .map(|(name, value)| Register {
                        name,
                        value: u64::from(value),
                        bits: 32,
                    })
                    .collect())
            }
            Cpu::Dspp => {
                let pc = state
                    .dspp_instruction(&self.system)
                    .map_err(|error| map_error(&error))?;
                let pipe = state
                    .dspp_registers(&self.system)
                    .map_err(|error| map_error(&error))?;
                let (rbase, rmap) = pipe.register_mapping();
                let acc = u32::from_ne_bytes(pipe.accumulator().to_ne_bytes()) & 0xf_ffff;
                Ok([
                    ("PC", u64::from(pc), 10),
                    ("NR", u64::from(pipe.nr()), 16),
                    ("SUBR", u64::from(pipe.subr()), 10),
                    ("RBASE", u64::from(rbase), 8),
                    ("RMAP", u64::from(rmap), 3),
                    ("OP_MASK", u64::from(pipe.operand_mask()), 5),
                    ("ACC", u64::from(acc), 20),
                    ("FLAGS", u64::from(pipe.flags()), 5),
                ]
                .into_iter()
                .map(|(name, value, bits)| Register { name, value, bits })
                .collect())
            }
        }
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        self.admit_debug()?;
        let cpu = cpu(master)?;
        let state = &self.debug.state;
        let pc = match cpu {
            Cpu::Arm => state
                .arm_instruction(&self.system)
                .map_err(|error| map_error(&error))?
                .ok_or(DebugError::Unavailable)?,
            Cpu::Dspp => state
                .dspp_instruction(&self.system)
                .map_err(|error| map_error(&error))?,
        };
        let bytes = self.instruction_bytes(cpu, pc).unwrap_or_default();
        Ok(Location {
            pc,
            complete: !bytes.is_empty(),
            bytes,
            label: None,
        })
    }

    /// The operand words of a DSPP instruction get rows of their own, decoded
    /// as instructions: how many follow depends on the operand mask at run time.
    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        self.admit_debug()?;
        let cpu = cpu(master)?;
        let (mut pc, step) = match cpu {
            Cpu::Arm => (pc & !3, 4),
            Cpu::Dspp => (pc, 1),
        };
        let mut lines = Vec::new();
        while lines.len() < rows {
            let bytes = match self.instruction_bytes(cpu, pc) {
                Ok(bytes) => bytes,
                Err(error) if lines.is_empty() => return Err(error),
                Err(_) => break,
            };
            let text = self.disassemble(master, pc, &bytes).unwrap_or_default();
            lines.push(ListingLine {
                pc,
                bytes,
                label: None,
                text,
                target: None,
            });
            let Some(next) = pc.checked_add(step) else {
                break;
            };
            pc = next;
        }
        Ok(lines)
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        self.admit_debug().ok()?;
        match cpu(master).ok()? {
            Cpu::Arm => decode::arm(pc, bytes).map(|row| row.text),
            Cpu::Dspp => {
                let word = u16::from_be_bytes(bytes.get(..2)?.try_into().ok()?);
                Some(decode::dspp(word).text)
            }
        }
    }

    fn last_writer_tracking(&self) -> Option<bool> {
        self.admit_debug().ok()?;
        Some(self.debug.writers.is_some())
    }

    fn set_last_writer_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        if enabled {
            self.debug.writers.get_or_insert_with(Writers::new);
        } else {
            self.debug.writers = None;
        }
        Ok(())
    }

    fn last_writer_storage(&self, space: AddressSpace, start: u64) -> Option<(AddressSpace, u64)> {
        self.admit_debug().ok()?;
        if space == ARM60_BUS {
            let (block, offset) = DebugState::ram_at(&self.system, u32::try_from(start).ok()?)?;
            let space = match block {
                RamBlock::Dram => DRAM,
                RamBlock::Vram => VRAM,
            };
            return Some((space, u64::from(offset)));
        }
        ram_block(space)?;
        (start < self.memory_len(space)?).then_some((space, start))
    }

    fn last_writer(&self, space: AddressSpace, start: u64) -> Result<LastWriter, DebugError> {
        self.admit_debug()?;
        let (space, offset) = self
            .last_writer_storage(space, start)
            .ok_or(DebugError::InvalidTarget)?;
        let block = ram_block(space).ok_or(DebugError::InvalidTarget)?;
        self.debug
            .writers
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .last(block, address(offset)?, self.cut())
            .ok_or(DebugError::InvalidTarget)
    }

    fn write(
        &mut self,
        _space: AddressSpace,
        _address: u64,
        _lanes: u8,
        _value: u64,
        _at: Time,
    ) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    fn write_bytes(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        self.admit_edit()?;
        if at != self.cut() {
            return Err(DebugError::InvalidTarget);
        }
        self.edit_memory(space, address, bytes)
    }

    fn edit_memory(
        &mut self,
        id: AddressSpace,
        start: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.admit_edit()?;
        if id == ROM_WINDOW {
            return Err(DebugError::RefusedBecause("The ROM is read-only."));
        }
        if let Some(block) = ram_block(id) {
            let offset = usize::try_from(start).map_err(|_| DebugError::InvalidTarget)?;
            let changed = self
                .debug
                .state
                .write_ram(&mut self.system, block, offset, bytes);
            return self.edited_ram(changed, Some((block, address(start)?)), bytes);
        }
        match space(id)? {
            Space::Arm => {
                let start = address(start)?;
                let place = DebugState::ram_at(&self.system, start);
                let changed = self
                    .debug
                    .state
                    .write_arm_ram(&mut self.system, start, bytes);
                self.edited_ram(changed, place, bytes)
            }
            Space::Program => self.edit_dspp_program(start, bytes),
            Space::Data => Err(DebugError::RefusedBecause(
                "The DSPP data addresses are read-only here.",
            )),
        }
    }

    fn poke_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        self.admit_edit()?;
        let mut values = Vec::with_capacity(pokes.len());
        for poke in pokes {
            if cpu(poke.master)? != Cpu::Arm {
                return Err(DebugError::RefusedBecause(
                    "The DSPP registers are read-only here.",
                ));
            }
            let index = ARM_REGISTERS
                .iter()
                .position(|name| *name == poke.name)
                .ok_or(DebugError::InvalidTarget)?;
            values.push((index, address(poke.value)?));
        }
        let changed = self.debug.state.poke_arm(&mut self.system, &values);
        self.edited(changed)
    }

    fn memory_search_start(
        &mut self,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_debug()?;
        let search = Search::start(request, self.cut(), &self.storage(request.space)?)?;
        let summary = search.summary();
        self.debug.search = Some(search);
        Ok(summary)
    }

    fn memory_search_refine(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_debug()?;
        let mut search = self.debug.search.take().ok_or(DebugError::Unavailable)?;
        let result = self
            .storage(search.space())
            .and_then(|storage| search.refine(refinement, self.cut(), &storage));
        self.debug.search = Some(search);
        result
    }

    fn memory_search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.admit_debug()?;
        self.debug
            .search
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .page(offset, limit)
    }

    fn memory_search_clear(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.search = None;
        Ok(())
    }

    fn freeze_memory_search_result(
        &mut self,
        revision: &MemorySearchRevision,
        address: u64,
    ) -> Result<u64, DebugError> {
        self.admit_debug()?;
        let search = self.debug.search.as_ref().ok_or(DebugError::Unavailable)?;
        let space = search.space();
        let len = search.verify_freeze(revision, self.cut(), address, &self.storage(space)?)?;
        self.add_freeze(space, address, len)
    }

    fn add_freeze(
        &mut self,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        self.admit_edit()?;
        if space == DSPP_PROGRAM {
            return Err(DebugError::RefusedBecause(
                "A freeze works on DRAM and VRAM only.",
            ));
        }
        let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let len = usize::try_from(len)
            .ok()
            .filter(|len| (1..=MAX_FREEZE_BYTES).contains(len))
            .ok_or(DebugError::InvalidTarget)?;
        let end = start.checked_add(len).ok_or(DebugError::InvalidTarget)?;
        let bytes = self
            .storage(space)?
            .get(start..end)
            .ok_or(DebugError::InvalidTarget)?
            .to_vec();
        let debug = &mut self.debug;
        let frozen: usize = debug.freezes.iter().map(|entry| entry.bytes.len()).sum();
        if debug.freezes.len() >= MAX_FREEZE_ENTRIES || frozen + len > MAX_FREEZE_BYTES {
            return Err(DebugError::QueueFull);
        }
        let id = debug
            .next_freeze
            .checked_add(1)
            .ok_or(DebugError::QueueFull)?;
        debug.next_freeze = id;
        debug.freezes.push(FreezeEntry {
            id,
            space,
            address,
            bytes,
        });
        Ok(id)
    }

    fn remove_freeze(&mut self, id: u64) -> Result<(), DebugError> {
        self.admit_debug()?;
        let freezes = &mut self.debug.freezes;
        let index = freezes
            .iter()
            .position(|entry| entry.id == id)
            .ok_or(DebugError::InvalidTarget)?;
        freezes.remove(index);
        Ok(())
    }

    fn freezes(&self) -> Vec<FreezeEntry> {
        self.debug.freezes.clone()
    }

    fn clear_freezes(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.freezes.clear();
        Ok(())
    }

    fn trace_cpus(&self) -> TraceCpuMask {
        if self.admit_debug().is_err() {
            return TraceCpuMask::NONE;
        }
        ARM60_TRACE.union(DSPP_TRACE)
    }

    fn cdl_config(&self) -> Option<CdlConfig> {
        self.admit_debug().ok()?;
        self.debug.cdl.as_ref().map(PhysicalCdl::config)
    }

    fn set_cdl_logging(&mut self, config: Option<CdlConfig>) -> Result<(), DebugError> {
        self.admit_debug()?;
        let supported = self.trace_cpus();
        let debug = &mut self.debug;
        let Some(mut config) = config else {
            debug.split_cdl();
            debug.cdl = None;
            return Ok(());
        };
        if config == CdlConfig::default() {
            config.cpus = supported;
        }
        if !config.cpus.is_valid_for(supported) {
            return Err(DebugError::InvalidTarget);
        }
        let epoch = debug.epoch.wrapping_add(1);
        if let Some(log) = &mut debug.cdl {
            if log.reconfigure(config, epoch) {
                debug.epoch = epoch;
            }
        } else {
            debug.cdl = Some(cdl::new(config, epoch));
            debug.epoch = epoch;
        }
        Ok(())
    }

    fn cdl_read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        self.admit_debug()?;
        self.debug
            .cdl
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .read(space, offset, len)
    }

    fn cdl_summary(&self) -> Result<CdlSummary, DebugError> {
        self.admit_debug()?;
        Ok(self
            .debug
            .cdl
            .as_ref()
            .map_or_else(CdlSummary::default, PhysicalCdl::summary))
    }

    fn clear_cdl(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        let debug = &mut self.debug;
        let log = debug.cdl.as_mut().ok_or(DebugError::Unavailable)?;
        debug.epoch = debug.epoch.wrapping_add(1);
        log.clear(debug.epoch);
        Ok(())
    }

    fn trace_config(&self) -> Option<TraceConfig> {
        self.admit_debug().ok()?;
        self.debug.trace.as_ref().map(TraceBuffer::config)
    }

    fn set_trace_logging(&mut self, config: Option<TraceConfig>) -> Result<(), DebugError> {
        self.admit_debug()?;
        let supported = self.trace_cpus();
        let debug = &mut self.debug;
        let Some(config) = config else {
            if let Some(trace) = debug.trace.take() {
                debug.next_seq = trace.next_seq();
                debug.epoch = debug.epoch.wrapping_add(1);
            }
            return Ok(());
        };
        if !config.is_valid_for(supported) {
            return Err(DebugError::InvalidTarget);
        }
        let epoch = debug.epoch.wrapping_add(1);
        if let Some(trace) = &mut debug.trace {
            if trace.reconfigure(config, epoch) {
                debug.epoch = epoch;
            }
        } else {
            debug.trace = Some(TraceBuffer::new(config, epoch, debug.next_seq));
            debug.epoch = epoch;
        }
        Ok(())
    }

    fn trace_log(&self) -> Result<TraceLogView, DebugError> {
        self.admit_debug()?;
        Ok(self
            .debug
            .trace
            .as_ref()
            .map_or_else(TraceLogView::default, TraceBuffer::view))
    }

    fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.debug.trace.is_none() {
            return Err(DebugError::Unavailable);
        }
        self.debug.clear_trace();
        Ok(())
    }
}
