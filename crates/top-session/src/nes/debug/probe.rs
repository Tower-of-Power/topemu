// SPDX-License-Identifier: MPL-2.0
//! The generic debugger contract over the native NES debugger (ADR-0013 §6).
//!
//! The adapter covers cartridges and the Famicom Disk System. Reading through
//! it changes nothing. The first rule, step, log or edit attaches the
//! debugger, and the next field after the last one is gone runs in plain
//! `Play` again (ADR-0004 §8).
//!
//! 1. A read watch reports data reads. Program fetches do not trip it.
//! 2. An access stop names the instruction that made the access, because the
//!    program counter already points into or past it.
//! 3. Rules, logs and bus writes use a cartridge's own RAM only through a flat
//!    window: `$6000-$DFFF` on the Disk System, or one unbanked window that is
//!    as large as the RAM. A banked RAM accepts rules on the processor's bus.
//! 4. Coverage has no CHR space. The raw FCEUX log keeps CHR-ROM.
//! 5. A freeze holds single bytes, so the list shows each run of neighbouring
//!    frozen bytes as one freeze, in memory order. An ID is the memory, the
//!    first offset and the length. The ID that `add_freeze` returns keeps
//!    removing its own bytes after the run has grown. The bytes are put back
//!    when a field opens between two instructions, not inside one.
//! 6. A search takes installed RAM only. A freeze also takes a bus address
//!    that a write would resolve to RAM.
//! 7. The edit history has no undo. A debugger that only an edit attached
//!    lets go at once, and its history goes with it.
//! 8. Last-writer tracking covers RAM from the cut where it was switched on.
//!    A load, a rewind or a step back starts the coverage again. The log
//!    names the instruction that was running, also for a byte that the PPU
//!    or a DMA stored meanwhile. Secondary OAM is not covered.

use alloc::{collections::VecDeque, string::String, vec, vec::Vec};
use core::{
    num::NonZeroU32,
    ops::{Range, RangeInclusive},
};
use top_core::{
    RunOutcome,
    nes::{NesDebugEvent, NesFrameRun, NesMemory, prelude::*},
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, CdlConfig, CdlFlags, CdlSummary, DebugCpu,
    DebugError, DebugStop, FreezeEntry, LastWriter, ListingLine, Location, MAX_TRACE_CAPACITY,
    MemorySearchPage, MemorySearchRefinement, MemorySearchRequest, MemorySearchRevision,
    MemorySearchSummary, MutationChange, MutationOrigin, Probe, Register, Rule, RuleAction,
    RuleHit, RuleHitCategory, RuleId, RuleOptions, RuleSelector, RuleStatus, RuleTrigger, SourceId,
    SourceView, StateError, StepUnit, StopDetail, Time, TraceConfig, TraceCpuMask, TraceLogView,
    TranscriptEntry, TranscriptView,
};
use top_probe::{NesExpression, expression::Unavailable, mos6502};

use super::{Debugger, MAX_EDIT, MAX_LOCKS, MAX_RULES, NesSession, edit_error};
use crate::debug::{
    STEP_FIELDS,
    memory_search::Search,
    nes::{
        AccessLog, CPU, NesAccess, NesBreak, NesStep, NesStop, PRG_PAGE, RamWindow,
        Rule as NativeRule, WriterLog, space_id, writer_memory,
    },
    nes_cpu::instruction_bytes,
    trace::TraceBuffer,
};

const BUS: AddressSpace = space_id(NesMemory::CpuBus);
const CPUS: [DebugCpu; 1] = [DebugCpu {
    source: CPU,
    name: "RP2A03",
    address_digits: 4,
    space: BUS,
    ram_start: 0,
}];
const SOURCES: [(SourceId, &str); 1] = [(CPU, "RP2A03")];
const SPACES: [(AddressSpace, &str); 12] = [
    (BUS, "CPU bus"),
    (space_id(NesMemory::PpuBus), "PPU bus"),
    (space_id(NesMemory::Wram), "WRAM"),
    (space_id(NesMemory::PrgRom), "PRG ROM"),
    (space_id(NesMemory::PrgRam), "PRG RAM"),
    (space_id(NesMemory::ChrRom), "CHR ROM"),
    (space_id(NesMemory::ChrRam), "CHR RAM"),
    (space_id(NesMemory::Ciram), "Nametable RAM"),
    (space_id(NesMemory::Palette), "Palette RAM"),
    (space_id(NesMemory::Oam), "OAM"),
    (space_id(NesMemory::SecondaryOam), "Secondary OAM"),
    (space_id(NesMemory::BoardRam), "Extra nametable RAM"),
];
/// The one processor's bit, outside the bits the contract names.
const MASK: TraceCpuMask = TraceCpuMask::from_bits(1 << 4);
const MAX_HITS: usize = 128;

/// A rule of the generic contract. The native rule under the same ID matches.
pub(super) struct Point {
    rule: Rule,
    action: RuleAction,
    every: Option<NonZeroU32>,
    once: bool,
    status: RuleStatus,
}

impl Point {
    /// Count a match, and return the hit when the rule acts on it.
    fn act(&mut self, rule_id: RuleId, at: Time) -> Option<RuleHit> {
        // One cut can hold several matches of a rule that acts once. A failed
        // condition also disables a rule, but keeps the match it met before.
        if self.once && self.status.disabled {
            return None;
        }
        self.status.matches += 1;
        let occurrence = self.status.matches;
        if self
            .every
            .is_some_and(|every| occurrence % u64::from(every.get()) != 0)
        {
            return None;
        }
        let hit = RuleHit {
            rule_id,
            source: 0,
            at,
            occurrence,
            category: match self.action {
                RuleAction::Stop => RuleHitCategory::Stop,
                RuleAction::Mark => RuleHitCategory::Mark,
            },
        };
        self.status.actions += 1;
        self.status.last = Some(hit);
        self.status.disabled |= self.once;
        Some(hit)
    }
}

/// The native form of one generic rule.
struct Plan {
    select: NesBreak,
    value: Option<u8>,
    options: RuleOptions,
}

fn memory(space: AddressSpace) -> Result<NesMemory, DebugError> {
    usize::try_from(space.0)
        .ok()
        .and_then(|index| NesMemory::ALL.get(index).copied())
        .ok_or(DebugError::InvalidTarget)
}

fn offset(address: u64) -> Result<usize, DebugError> {
    usize::try_from(address).map_err(|_| DebugError::InvalidTarget)
}

/// Whether a freeze may hold a byte of this memory: RAM only.
const fn freezable(space: NesMemory) -> bool {
    !matches!(
        space,
        NesMemory::CpuBus | NesMemory::PpuBus | NesMemory::PrgRom | NesMemory::ChrRom
    )
}

/// The ID of a run of frozen bytes: the memory's place in
/// [`NesMemory::ALL`] in the top byte, then 24 bits of length, then the
/// first offset.
fn freeze_id(space: NesMemory, start: usize, len: usize) -> Option<u64> {
    let start = u32::try_from(start).ok()?;
    let len = u32::try_from(len).ok().filter(|&len| len < 1 << 24)?;
    Some((u64::from(space_id(space).0) << 56) | (u64::from(len) << 32) | u64::from(start))
}

/// The bytes a freeze ID names.
fn frozen_range(id: u64) -> Option<(NesMemory, Range<usize>)> {
    let space = *NesMemory::ALL.get(usize::try_from(id >> 56).ok()?)?;
    let len = usize::try_from((id >> 32) & 0x00ff_ffff).ok()?;
    let start = usize::try_from(id & 0xffff_ffff).ok()?;
    let end = start.checked_add(len)?;
    (len != 0).then_some((space, start..end))
}

fn cpu(master: SourceId) -> Result<(), DebugError> {
    (master == CPU)
        .then_some(())
        .ok_or(DebugError::InvalidTarget)
}

const fn unit(step: NesStep) -> StepUnit {
    match step {
        NesStep::Instruction => StepUnit::Instruction { master: CPU },
        NesStep::Over { .. } => StepUnit::Over { master: CPU },
        NesStep::Out { .. } => StepUnit::Out { master: CPU },
        NesStep::RunTo { pc } => StepUnit::RunTo {
            master: CPU,
            pc: pc as u32,
        },
        NesStep::Scanline => StepUnit::Line,
        NesStep::Frame => StepUnit::Field,
    }
}

fn detail(reason: NesStop) -> StopDetail {
    let access = |space, address, value: u8, write| StopDetail::Access {
        space: AccessSpace::Architectural(space_id(space)),
        address,
        kind: if write {
            AccessKind::Write
        } else {
            AccessKind::Read
        },
        lanes: 1,
        phase: AccessPhase::Post,
        value: Some(value.into()),
        status: None,
    };
    match reason {
        NesStop::Step(step) => StopDetail::Step(unit(step)),
        NesStop::Hit(event) => match event {
            NesDebugEvent::Instruction(pc) => StopDetail::Instruction { pc: pc.into() },
            NesDebugEvent::Cpu {
                address,
                value,
                write,
                ..
            } => access(NesMemory::CpuBus, address.into(), value, write),
            NesDebugEvent::Dmc { address, value } => {
                access(NesMemory::CpuBus, address.into(), value, false)
            }
            NesDebugEvent::Ppu {
                address,
                value,
                write,
                ..
            } => access(NesMemory::PpuBus, address.into(), value, write),
            NesDebugEvent::Storage {
                space,
                offset,
                value,
                write,
            } => access(space, offset as u64, value, write),
            NesDebugEvent::Raster { line, .. } => StopDetail::Line { raster: line },
            NesDebugEvent::Signals(_)
            | NesDebugEvent::PpuAddr { .. }
            | NesDebugEvent::Audio { .. } => StopDetail::Event {
                kind: 0,
                claim: "NES signal",
            },
        },
    }
}

impl NesSession {
    /// Whether the generic debugger is available: no integrity claim is
    /// active and no movie is recording.
    pub(in crate::nes) fn probe_admitted(&self) -> bool {
        self.debug_admit().is_ok()
    }

    pub(in crate::nes) fn step_armed(&self) -> bool {
        self.debugger
            .as_ref()
            .is_some_and(|debug| debug.inspect.obs.step.is_some())
    }

    /// Run until a field ends or the debugger has a stop to report. A match a
    /// rule only counts or marks does not end the run.
    pub(in crate::nes) fn advance_reporting(
        &mut self,
        target: Time,
        observe_faults: bool,
    ) -> Result<(bool, Vec<DebugStop>), StateError> {
        self.release_idle();
        loop {
            if let Some(debug) = self.debugger.as_mut() {
                debug.last_run = None;
            }
            let completed = self.advance_to_with_faults(target, observe_faults)?;
            let halted = self
                .nes_last_debug_run()
                .is_some_and(|run| matches!(run.outcome, RunOutcome::Stopped { .. }));
            let stops = self.take_stops();
            if completed || !halted || !stops.is_empty() || self.cut().edge >= target.edge {
                return Ok((completed, stops));
            }
        }
    }

    fn take_stops(&mut self) -> Vec<DebugStop> {
        let mut out = Vec::new();
        let Some(mut debug) = self.debugger.take() else {
            return out;
        };
        let last_pc = debug.inspect.obs.last_pc;
        let here = self.current_pc(last_pc);
        let accessor = last_pc.unwrap_or(here);
        let Debugger {
            inspect,
            last_run,
            points,
            hits,
            expired,
            ..
        } = &mut *debug;
        if let Some(NesFrameRun {
            outcome: RunOutcome::Stopped { stops, .. },
            ..
        }) = &*last_run
        {
            for stop in stops {
                let id = stop.rule_id;
                if let Some(point) = points.get_mut(&id) {
                    let Some(hit) = point.act(id, stop.at) else {
                        continue;
                    };
                    if point.once {
                        if let Some(rule) = inspect.obs.rules.get_mut(&id) {
                            rule.disabled = true;
                        }
                        inspect.invalidate_rule(id);
                    }
                    push_hit(hits, hit);
                    if hit.category != RuleHitCategory::Stop {
                        continue;
                    }
                }
                let pc = match stop.reason {
                    NesStop::Hit(NesDebugEvent::Instruction(pc)) => pc,
                    NesStop::Hit(_) => accessor,
                    NesStop::Step(_) => here,
                };
                out.push(DebugStop {
                    source: CPU,
                    at: stop.at,
                    occurrence: stop.occurrence,
                    rule_id: id,
                    pending: stop.pending,
                    detail: detail(stop.reason),
                    location: Some(self.location_at(pc)),
                    activity: None,
                });
            }
        }
        if let Some((rule_id, step)) = expired.take() {
            out.push(DebugStop {
                source: CPU,
                at: self.cut(),
                occurrence: 0,
                rule_id,
                pending: false,
                detail: StopDetail::StepLimit {
                    unit: unit(step),
                    fields: STEP_FIELDS,
                },
                location: Some(self.location_at(here)),
                activity: None,
            });
        }
        self.debugger = Some(debug);
        out
    }

    /// The debugger for a generic tool. One this call attaches lets go again.
    fn attach_probe(&mut self) -> Result<&mut Debugger, DebugError> {
        self.debug_admit()?;
        let fresh = self.debugger.is_none();
        let run_ahead = self.run_ahead;
        let debug = self.attach_debug()?;
        if fresh {
            debug.transient = true;
            debug.run_ahead = run_ahead;
        }
        Ok(debug)
    }

    /// Return to plain `Play` when the generic tools have nothing left to do.
    fn release_idle(&mut self) {
        if self.debugger.as_ref().is_some_and(|debug| {
            debug.transient
                && !debug.inspect.obs.has_active_tools()
                && debug.points.is_empty()
                && debug.inspect.obs.rules.is_empty()
                && debug.freeze.is_empty()
                && debug.search.is_none()
        }) {
            self.nes_detach_debugger();
        }
    }

    /// The instruction about to run, or the one that is running if known.
    fn current_pc(&self, running: Option<u16>) -> u16 {
        let pc = self.system.nes_debug_view().registers().pc;
        if self.system.cpu_between_instructions() {
            pc
        } else {
            running.unwrap_or(pc)
        }
    }

    fn probe_pc(&self) -> u16 {
        self.current_pc(
            self.debugger
                .as_ref()
                .and_then(|debug| debug.inspect.obs.last_pc),
        )
    }

    fn name_at(&self, pc: u16, rom: Option<u32>) -> Option<(String, u32)> {
        self.symbols
            .as_ref()?
            .name_at(self.system.nes_debug_view(), pc, rom)
    }

    fn location_at(&self, pc: u16) -> Location {
        let bytes = instruction_bytes(self.system.nes_debug_view(), pc);
        Location {
            pc: pc.into(),
            bytes: bytes[..mos6502::instruction_len(bytes[0])].to_vec(),
            complete: true,
            label: self.name_at(pc, None),
        }
    }

    /// The bus window that shows all of the cartridge's RAM in order.
    fn ram_window(&self) -> Option<RamWindow> {
        let (start, end) = if self.system.nes_fds().is_some() {
            (0x6000, 0xdfff)
        } else {
            let (start, end, _) = self.system.nes_prg_ram_range()?;
            (start, end)
        };
        let len = self.system.nes_debug_view().memory_len(NesMemory::PrgRam);
        (usize::from(end - start) + 1 == len).then_some((start, len))
    }

    fn plan(&self, selector: &RuleSelector) -> Result<Plan, DebugError> {
        let execute = |pc: u32, options: RuleOptions| {
            let pc = usize::from(u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)?);
            Ok(Plan {
                select: NesBreak::Memory {
                    space: NesMemory::CpuBus,
                    range: pc..=pc,
                    access: NesAccess::Execute,
                },
                value: None,
                options,
            })
        };
        let (space, addresses, kind, lanes, phase, value, status, options) = match selector {
            RuleSelector::Instruction { pc } => return execute(*pc, RuleOptions::default()),
            RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(pc),
                options,
            } => return execute(*pc, options.clone()),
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
                *space,
                addresses,
                *kind,
                *lanes,
                *phase,
                *value,
                *status,
                RuleOptions {
                    action: *action,
                    ..RuleOptions::default()
                },
            ),
            RuleSelector::ConditionalAccess { access, options } => (
                access.space,
                &access.addresses,
                access.kind,
                access.lanes,
                access.phase,
                access.value,
                access.status,
                options.clone(),
            ),
            _ => return Err(DebugError::Unsupported),
        };
        let AccessSpace::Architectural(space) = space else {
            return Err(DebugError::Unsupported);
        };
        if phase != AccessPhase::Post || status.is_some() {
            return Err(DebugError::Unsupported);
        }
        if lanes > 1 || (kind == AccessKind::Execute && value.is_some()) {
            return Err(DebugError::InvalidTarget);
        }
        let access = match kind {
            AccessKind::Read => NesAccess::Read,
            AccessKind::Write => NesAccess::Write,
            AccessKind::Execute => NesAccess::Execute,
        };
        let space = memory(space)?;
        let range = offset(*addresses.start())?..=offset(*addresses.end())?;
        if range.is_empty() || *range.end() >= self.system.nes_debug_view().memory_len(space) {
            return Err(DebugError::InvalidTarget);
        }
        let (space, range) = self.watched(space, range)?;
        Ok(Plan {
            select: NesBreak::Memory {
                space,
                range,
                access,
            },
            value: value
                .map(u8::try_from)
                .transpose()
                .map_err(|_| DebugError::InvalidTarget)?,
            options,
        })
    }

    /// Where the observer sees accesses to a memory. Cartridge memory the
    /// board can remap has no fixed place, and a rule there would never match.
    fn watched(
        &self,
        space: NesMemory,
        range: RangeInclusive<usize>,
    ) -> Result<(NesMemory, RangeInclusive<usize>), DebugError> {
        let view = self.system.nes_debug_view();
        let seen = match space {
            NesMemory::PrgRam => view
                .cpu_storage(0x6000, true)
                .is_some_and(|(memory, _)| memory == space),
            NesMemory::ChrRom | NesMemory::ChrRam => view
                .ppu_storage(0)
                .is_some_and(|(memory, _)| memory == space),
            _ => true,
        };
        if seen {
            return Ok((space, range));
        }
        if space != NesMemory::PrgRam {
            return Err(DebugError::RefusedBecause(
                "This board remaps its CHR memory. Watch the address on the PPU bus instead.",
            ));
        }
        let (start, _) = self.ram_window().ok_or(DebugError::RefusedBecause(
            "This board remaps its RAM. Watch the address on the CPU bus instead.",
        ))?;
        let start = usize::from(start);
        Ok((
            NesMemory::CpuBus,
            start + *range.start()..=start + *range.end(),
        ))
    }

    fn install(&mut self, rule: Rule, old: Option<RuleId>) -> Result<RuleId, DebugError> {
        self.debug_admit()?;
        cpu(rule.source)?;
        let Plan {
            select,
            value,
            options,
        } = self.plan(&rule.selector)?;
        self.validate_selector(&select)?;
        let condition = options
            .condition
            .as_deref()
            .map(NesExpression::compile)
            .transpose()
            .map_err(|error| DebugError::InvalidCondition {
                offset: error.offset,
            })?;
        let points = self.debugger.as_ref().map(|debug| &debug.points);
        if old.is_some_and(|id| !points.is_some_and(|points| points.contains_key(&id))) {
            return Err(DebugError::UnknownRule);
        }
        if old.is_none() && points.is_some_and(|points| points.len() >= MAX_RULES) {
            return Err(DebugError::QueueFull);
        }
        let debug = self.attach_probe()?;
        let id = debug.id()?;
        if let Some(old) = old {
            debug.drop_rule(old);
        }
        debug.inspect.obs.rules.insert(
            id,
            NativeRule {
                select,
                condition,
                value,
                data_only: true,
                disabled: false,
            },
        );
        debug.points.insert(
            id,
            Point {
                rule,
                action: options.action,
                every: options.every,
                once: options.once,
                status: RuleStatus::default(),
            },
        );
        Ok(id)
    }

    fn plan_step(&self, unit: StepUnit) -> Result<NesStep, DebugError> {
        let registers = self.system.nes_debug_view().registers();
        Ok(match unit {
            StepUnit::Instruction { master } => {
                cpu(master)?;
                NesStep::Instruction
            }
            StepUnit::Over { master } => {
                cpu(master)?;
                let opcode = self.system.peek_cpu(registers.pc);
                // Only a call about to run goes to its return.
                if self.system.cpu_between_instructions()
                    && mos6502::flow(opcode) == mos6502::Flow::Call
                {
                    NesStep::Over {
                        pc: registers.pc.wrapping_add(3),
                        s: registers.s,
                    }
                } else {
                    NesStep::Instruction
                }
            }
            StepUnit::Out { master } => {
                cpu(master)?;
                // A return already under way may have popped its last byte.
                let popped = !self.system.cpu_between_instructions() && self.next_returns();
                NesStep::Out {
                    s: registers.s.wrapping_sub(popped.into()),
                }
            }
            StepUnit::RunTo { master, pc } => {
                cpu(master)?;
                NesStep::RunTo {
                    pc: u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)?,
                }
            }
            StepUnit::Line => NesStep::Scanline,
            StepUnit::Field => NesStep::Frame,
            _ => return Err(DebugError::Unsupported),
        })
    }

    fn edit(&mut self, space: AddressSpace, address: u64, bytes: &[u8]) -> Result<(), DebugError> {
        self.debug_admit()?;
        let space = memory(space)?;
        let start = offset(address)?;
        if matches!(space, NesMemory::PrgRom | NesMemory::ChrRom) {
            return Err(DebugError::Refused);
        }
        let len = self.system.nes_debug_view().memory_len(space);
        if len == 0 {
            return Err(DebugError::Unavailable);
        }
        if bytes.len() > MAX_EDIT || start.checked_add(bytes.len()).is_none_or(|end| end > len) {
            return Err(DebugError::InvalidTarget);
        }
        if !self.system.cpu_between_instructions() {
            return Err(DebugError::RefusedBecause(
                "The processor is inside an instruction. Step one instruction, then write.",
            ));
        }
        let edits: Vec<_> = (start..)
            .zip(bytes)
            .map(|(at, &byte)| {
                let (space, at) = self.edited(space, at);
                (space, at, byte)
            })
            .collect();
        let changes = self.system.nes_debug_edit(&edits).map_err(edit_error)?;
        if !changes.is_empty() {
            self.attach_probe()?;
            self.record_nes_edit(changes, false);
            self.release_idle();
        }
        Ok(())
    }

    /// The cartridge RAM behind a bus address, for a write.
    fn edited(&self, space: NesMemory, at: usize) -> (NesMemory, usize) {
        if space != NesMemory::CpuBus {
            return (space, at);
        }
        let flat = self.ram_window().and_then(|(start, len)| {
            let offset = at.checked_sub(usize::from(start))?;
            (offset < len).then_some((NesMemory::PrgRam, offset))
        });
        flat.or_else(|| {
            let address = u16::try_from(at).ok()?;
            self.system.nes_debug_view().cpu_storage(address, true)
        })
        .unwrap_or((space, at))
    }

    fn access_log(&self) -> Option<&AccessLog> {
        self.debugger.as_ref()?.inspect.obs.access_log.as_ref()
    }

    fn trace_buffer(&self) -> Option<&TraceBuffer> {
        self.debugger.as_ref()?.inspect.obs.trace_log.as_ref()
    }

    fn writer_log(&self) -> Option<&WriterLog> {
        self.debugger.as_ref()?.inspect.obs.writers.as_ref()
    }
}

fn push_hit(hits: &mut VecDeque<RuleHit>, hit: RuleHit) {
    if hits.len() == MAX_HITS {
        hits.pop_front();
    }
    hits.push_back(hit);
}

const fn diagnostic(reason: Unavailable) -> &'static str {
    match reason {
        Unavailable::DivisionByZero => "division by zero",
        Unavailable::ByteBudget => "peek byte limit",
        Unavailable::Storage(_) => "peek address unavailable",
        _ => "not captured",
    }
}

impl Debugger {
    /// Record the conditions that the retained run could not evaluate. The
    /// observer already switched their rules off.
    pub(super) fn record_failures(&mut self) {
        for failure in self.inspect.obs.failures.drain(..) {
            let mut hit = RuleHit {
                rule_id: failure.rule_id,
                source: 0,
                at: failure.at,
                occurrence: 0,
                category: RuleHitCategory::Unavailable {
                    offset: failure.error.offset,
                    reason: diagnostic(failure.error.reason),
                },
            };
            if let Some(point) = self.points.get_mut(&failure.rule_id) {
                hit.occurrence = point.status.matches;
                point.status.unavailable += 1;
                point.status.disabled = true;
                point.status.last = Some(hit);
            }
            push_hit(&mut self.hits, hit);
        }
    }

    /// Switch every rule on again with a fresh history, for a new timeline.
    pub(super) fn restart_rules(&mut self) {
        self.hits.clear();
        for rule in self.inspect.obs.rules.values_mut() {
            rule.disabled = false;
        }
        for point in self.points.values_mut() {
            point.status = RuleStatus::default();
        }
    }

    fn drop_rule(&mut self, id: RuleId) -> bool {
        self.inspect.invalidate_rule(id);
        let native = self.inspect.obs.rules.remove(&id).is_some();
        self.points.remove(&id).is_some() || native
    }
}

impl Probe for NesSession {
    fn nes_ext(&self) -> Option<&dyn top_host_api::NesProbeExt> {
        Some(self)
    }

    fn nes_ext_mut(&mut self) -> Option<&mut dyn top_host_api::NesProbeExt> {
        Some(self)
    }

    fn cpus(&self) -> &[DebugCpu] {
        &CPUS
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &SOURCES
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &SPACES
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        let len = self.system.nes_debug_view().memory_len(memory(space).ok()?);
        (len != 0).then_some(len as u64)
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        [
            NesMemory::Wram,
            NesMemory::PrgRam,
            NesMemory::ChrRam,
            NesMemory::Ciram,
            NesMemory::Palette,
            NesMemory::Oam,
            NesMemory::SecondaryOam,
            NesMemory::BoardRam,
        ]
        .map(space_id)
        .into_iter()
        .filter(|&space| Probe::memory_len(self, space).is_some())
        .collect()
    }

    fn supports_navigation(&self, master: SourceId) -> bool {
        master == CPU
    }

    fn supports_conditional_access(&self, master: SourceId) -> bool {
        master == CPU
    }

    fn ram_write_watch(&self, master: SourceId) -> Option<(RangeInclusive<u64>, u8)> {
        (master == CPU).then_some((0..=0xffff, 1))
    }

    /// A freeze counts because it changes the machine. A memory search does
    /// not, because it only reads.
    fn armed(&self) -> bool {
        self.debugger
            .as_ref()
            .is_some_and(|debug| debug.inspect.obs.has_active_tools() || !debug.freeze.is_empty())
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.debugger.as_ref().map_or_else(Vec::new, |debug| {
            debug
                .points
                .iter()
                .map(|(&id, point)| (id, point.rule.clone()))
                .collect()
        })
    }

    fn rule_status(&self, id: RuleId) -> Option<RuleStatus> {
        Some(self.debugger.as_ref()?.points.get(&id)?.status)
    }

    fn rule_hits(&self) -> Vec<RuleHit> {
        self.debugger
            .as_ref()
            .map_or_else(Vec::new, |debug| debug.hits.iter().copied().collect())
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.install(rule, None)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.install(rule, Some(id))
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.debug_admit()?;
        let debug = self.debugger.as_mut().ok_or(DebugError::UnknownRule)?;
        if debug
            .inspect
            .obs
            .step
            .is_some_and(|(step, _, _)| step == id)
        {
            debug.inspect.obs.step = None;
        } else if !debug.drop_rule(id) {
            return Err(DebugError::UnknownRule);
        }
        self.release_idle();
        Ok(())
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        self.debug_admit()?;
        let step = self.plan_step(unit)?;
        let start = self.cut();
        let returning = self.next_returns();
        self.attach_probe()?.arm(step, start, returning)
    }

    /// Fields are atomic without a stop, so a pause only cancels the step.
    fn pause(&mut self) -> Result<Time, DebugError> {
        self.debug_admit()?;
        if let Some(debug) = self.debugger.as_mut() {
            debug.inspect.obs.step = None;
        }
        self.release_idle();
        Ok(self.cut())
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        self.debug_admit()?;
        let (memory, start) = (memory(space)?, offset(address)?);
        let len = self.system.nes_debug_view().memory_len(memory);
        if len != 0 && start.checked_add(out.len()).is_none_or(|end| end > len) {
            return Err(DebugError::InvalidTarget);
        }
        self.nes_peek(memory, start, out)
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        self.debug_admit()?;
        cpu(master)?;
        let r = self.system.nes_debug_view().registers();
        Ok([
            ("PC", 16, u64::from(r.pc)),
            ("A", 8, r.a.into()),
            ("X", 8, r.x.into()),
            ("Y", 8, r.y.into()),
            ("S", 8, r.s.into()),
            ("P", 8, r.p.into()),
        ]
        .into_iter()
        .map(|(name, bits, value)| Register { name, value, bits })
        .collect())
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        self.debug_admit()?;
        cpu(master)?;
        Ok(self.location_at(self.probe_pc()))
    }

    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        self.debug_admit()?;
        cpu(master)?;
        let mut pc = u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)?;
        let mut out = Vec::new();
        while out.len() < rows {
            let row = self.nes_disassemble(pc).ok_or(DebugError::Unavailable)?;
            let next = pc.checked_add(row.len.into());
            out.push(row.into());
            let Some(next) = next else { break };
            pc = next;
        }
        Ok(out)
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        cpu(master).ok()?;
        mos6502::decode(u16::try_from(pc).ok()?, bytes).map(|row| row.marked_text())
    }

    fn symbol_at(&self, master: SourceId, pc: u32, bank: Option<u16>) -> Option<(String, u32)> {
        cpu(master).ok()?;
        let pc = u16::try_from(pc).ok()?;
        let rom = bank
            .map(|bank| u32::try_from(usize::from(bank) * PRG_PAGE + usize::from(pc) % PRG_PAGE))
            .transpose()
            .ok()?;
        self.name_at(pc, rom)
    }

    fn source_view(
        &self,
        master: SourceId,
        pc: Option<u32>,
        interleaved: bool,
    ) -> Option<SourceView> {
        cpu(master).ok()?;
        let pc = pc.map_or(Some(self.probe_pc()), |pc| u16::try_from(pc).ok())?;
        self.nes_source_view(pc, interleaved)
    }

    fn evaluate_address(&self, space: AddressSpace, text: &str) -> Result<u64, DebugError> {
        self.debug_admit()?;
        if space != BUS {
            return Err(DebugError::Unsupported);
        }
        match self.nes_evaluate(text) {
            Ok(value) => u16::try_from(value)
                .map(u64::from)
                .map_err(|_| DebugError::InvalidTarget),
            Err(error) => self
                .symbols
                .as_ref()
                .and_then(|symbols| symbols.address_of(self.system.nes_debug_view(), text))
                .map(u64::from)
                .ok_or(error),
        }
    }

    fn evaluate_expression(&self, master: SourceId, text: &str) -> Result<i64, DebugError> {
        cpu(master)?;
        self.nes_evaluate(text)
    }

    fn last_writer_tracking(&self) -> Option<bool> {
        Some(self.writer_log().is_some())
    }

    fn set_last_writer_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.debug_admit()?;
        if enabled {
            if self.writer_log().is_none() {
                let ram = self.ram_window();
                let cut = self.cut();
                let log = WriterLog::new(self.system.nes_debug_view(), ram, cut);
                self.attach_probe()?.inspect.obs.writers = Some(log);
            }
        } else if let Some(debug) = self.debugger.as_mut() {
            debug.inspect.obs.writers = None;
            self.release_idle();
        }
        Ok(())
    }

    fn last_writer_storage(
        &self,
        space: AddressSpace,
        address: u64,
    ) -> Option<(AddressSpace, u64)> {
        let space = memory(space).ok()?;
        let at = offset(address).ok()?;
        let (space, at) = if space == NesMemory::PpuBus {
            let address = u16::try_from(at).ok()?;
            self.system.nes_debug_view().ppu_storage(address)?
        } else {
            self.edited(space, at)
        };
        writer_memory(space).then_some((space_id(space), at as u64))
    }

    fn last_writer(&self, storage: AddressSpace, at: u64) -> Result<LastWriter, DebugError> {
        self.debug_admit()?;
        self.writer_log()
            .ok_or(DebugError::Unavailable)?
            .last_writer(storage, at)
    }

    fn write(
        &mut self,
        space: AddressSpace,
        address: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError> {
        if lanes != 1 {
            return Err(DebugError::InvalidTarget);
        }
        let byte = u8::try_from(value).map_err(|_| DebugError::InvalidTarget)?;
        self.write_bytes(space, address, &[byte], at)
    }

    fn write_bytes(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        self.debug_admit()?;
        let cut = self.cut();
        if at.domain != cut.domain || at.edge > cut.edge {
            return Err(DebugError::InvalidTarget);
        }
        if at.edge < cut.edge {
            return Err(DebugError::Refused);
        }
        self.edit(space, address, bytes)
    }

    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.edit(space, address, bytes)
    }

    fn mutation_transcript(&self) -> Option<TranscriptView> {
        if !self.probe_admitted() {
            return None;
        }
        let entries = self.debugger.as_ref().map_or_else(Vec::new, |debug| {
            (0_u64..)
                .zip(&debug.edits)
                .map(|(seq, record)| TranscriptEntry {
                    seq,
                    cut: record.cut,
                    // The native history counts no mutation epochs.
                    epoch: 0,
                    origin: if record.freeze {
                        MutationOrigin::Freeze
                    } else {
                        MutationOrigin::UserEdit
                    },
                    changes: record
                        .changes
                        .iter()
                        .map(|change| MutationChange::Memory {
                            space: space_id(change.space),
                            address: change.offset as u64,
                            before: vec![change.before],
                            after: vec![change.after],
                        })
                        .collect(),
                })
                .collect()
        });
        Some(TranscriptView {
            entries,
            ..TranscriptView::default()
        })
    }

    fn add_freeze(
        &mut self,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        self.debug_admit()?;
        let logical = memory(space)?;
        let first = offset(address)?;
        let len = usize::try_from(len).map_err(|_| DebugError::InvalidTarget)?;
        if len == 0 {
            return Err(DebugError::InvalidTarget);
        }
        if len > MAX_LOCKS {
            return Err(DebugError::QueueFull);
        }
        let (space, start) = self.edited(logical, first);
        if !freezable(space) {
            return Err(DebugError::Refused);
        }
        let view = self.system.nes_debug_view();
        if view.memory_len(space) == 0 {
            return Err(DebugError::Unavailable);
        }
        let mut image = Vec::with_capacity(len);
        for step in 0..len {
            let at = first.checked_add(step).ok_or(DebugError::InvalidTarget)?;
            let byte = start.checked_add(step).ok_or(DebugError::InvalidTarget)?;
            // A bus range has to stay on one run of the RAM behind it.
            if self.edited(logical, at) != (space, byte) {
                return Err(DebugError::InvalidTarget);
            }
            image.push(view.peek(space, byte).ok_or(DebugError::InvalidTarget)?);
        }
        let id = freeze_id(space, start, len).ok_or(DebugError::InvalidTarget)?;
        let (held, repeated) = self.debugger.as_ref().map_or((0, 0), |debug| {
            let repeated = (start..start + len)
                .filter(|&at| debug.freeze.contains_key(&(space, at)))
                .count();
            (debug.freeze.len(), repeated)
        });
        if held + len - repeated > MAX_LOCKS {
            return Err(DebugError::QueueFull);
        }
        let debug = self.attach_probe()?;
        for (at, value) in (start..).zip(image) {
            debug.freeze.insert((space, at), value);
        }
        Ok(id)
    }

    fn remove_freeze(&mut self, id: u64) -> Result<(), DebugError> {
        self.debug_admit()?;
        let (space, range) = frozen_range(id).ok_or(DebugError::InvalidTarget)?;
        let debug = self.debugger.as_mut().ok_or(DebugError::InvalidTarget)?;
        if !range
            .clone()
            .all(|at| debug.freeze.contains_key(&(space, at)))
        {
            return Err(DebugError::InvalidTarget);
        }
        for at in range {
            debug.freeze.remove(&(space, at));
        }
        self.release_idle();
        Ok(())
    }

    fn freezes(&self) -> Vec<FreezeEntry> {
        let Some(debug) = self.debugger.as_ref() else {
            return Vec::new();
        };
        let mut runs: Vec<(NesMemory, usize, Vec<u8>)> = Vec::new();
        for (&(space, at), &value) in &debug.freeze {
            if let Some(run) = runs
                .last_mut()
                .filter(|run| run.0 == space && run.1 + run.2.len() == at)
            {
                run.2.push(value);
            } else {
                runs.push((space, at, vec![value]));
            }
        }
        runs.into_iter()
            .filter_map(|(space, start, bytes)| {
                Some(FreezeEntry {
                    id: freeze_id(space, start, bytes.len())?,
                    space: space_id(space),
                    address: start as u64,
                    bytes,
                })
            })
            .collect()
    }

    fn clear_freezes(&mut self) -> Result<(), DebugError> {
        self.debug_admit()?;
        if let Some(debug) = self.debugger.as_mut() {
            debug.freeze.clear();
            self.release_idle();
        }
        Ok(())
    }

    fn memory_search_start(
        &mut self,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.debug_admit()?;
        let space = memory(request.space)?;
        let search = Search::start(
            request,
            self.cut(),
            self.system.nes_debug_view().storage(space),
        )?;
        let summary = search.summary();
        self.attach_probe()?.search = Some((space, search));
        Ok(summary)
    }

    fn memory_search_refine(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.nes_search_refine(refinement)
    }

    fn memory_search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.nes_search_page(offset, limit)
    }

    fn memory_search_clear(&mut self) -> Result<(), DebugError> {
        self.debug_admit()?;
        if let Some(debug) = self.debugger.as_mut() {
            debug.search = None;
            self.release_idle();
        }
        Ok(())
    }

    fn freeze_memory_search_result(
        &mut self,
        revision: &MemorySearchRevision,
        address: u64,
    ) -> Result<u64, DebugError> {
        self.nes_freeze_search(revision, address)?;
        let (space, search) = self
            .debugger
            .as_ref()
            .and_then(|debug| debug.search.as_ref())
            .ok_or(DebugError::Unavailable)?;
        let width = search.summary().format.width.bytes();
        freeze_id(*space, offset(address)?, width).ok_or(DebugError::InvalidTarget)
    }

    fn trace_cpus(&self) -> TraceCpuMask {
        MASK
    }

    fn trace_config(&self) -> Option<TraceConfig> {
        self.trace_buffer().map(TraceBuffer::config)
    }

    fn set_trace_logging(&mut self, config: Option<TraceConfig>) -> Result<(), DebugError> {
        self.debug_admit()?;
        if config.is_some_and(|config| {
            !config.is_valid_for(MASK) || !(1..=MAX_TRACE_CAPACITY).contains(&config.capacity)
        }) {
            return Err(DebugError::InvalidTarget);
        }
        if let Some(config) = config {
            let debug = self.attach_probe()?;
            let epoch = debug.epoch();
            if let Some(log) = debug.inspect.obs.trace_log.as_mut() {
                log.reconfigure(config, epoch);
            } else {
                debug.inspect.obs.trace_log = Some(TraceBuffer::new(config, epoch, 0));
            }
        } else if let Some(debug) = self.debugger.as_mut() {
            debug.inspect.obs.trace_log = None;
            self.release_idle();
        }
        Ok(())
    }

    fn trace_log(&self) -> Result<TraceLogView, DebugError> {
        self.debug_admit()?;
        Ok(self
            .trace_buffer()
            .map_or_else(TraceLogView::default, TraceBuffer::view))
    }

    fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        self.debug_admit()?;
        let debug = self.debugger.as_mut().ok_or(DebugError::Unavailable)?;
        let epoch = debug.epoch();
        debug
            .inspect
            .obs
            .trace_log
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .clear(epoch);
        Ok(())
    }

    fn cdl_config(&self) -> Option<CdlConfig> {
        self.access_log().map(|log| log.table.config())
    }

    fn set_cdl_logging(&mut self, config: Option<CdlConfig>) -> Result<(), DebugError> {
        self.debug_admit()?;
        if config.is_some_and(|config| config.cpus != MASK) {
            return Err(DebugError::InvalidTarget);
        }
        if let Some(config) = config {
            if self.access_log().is_some() {
                return Ok(());
            }
            let ram = self.ram_window();
            let epoch = self.attach_probe()?.epoch();
            let log = AccessLog::new(self.system.nes_debug_view(), config, ram, epoch);
            self.attach_probe()?.inspect.obs.access_log = Some(log);
        } else if let Some(debug) = self.debugger.as_mut() {
            debug.inspect.obs.access_log = None;
            self.release_idle();
        }
        Ok(())
    }

    fn cdl_read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        self.debug_admit()?;
        self.access_log()
            .ok_or(DebugError::Unavailable)?
            .table
            .read(space, offset, len)
    }

    fn cdl_summary(&self) -> Result<CdlSummary, DebugError> {
        self.debug_admit()?;
        Ok(self
            .access_log()
            .map_or_else(CdlSummary::default, |log| log.table.summary()))
    }

    fn clear_cdl(&mut self) -> Result<(), DebugError> {
        self.debug_admit()?;
        let debug = self.debugger.as_mut().ok_or(DebugError::Unavailable)?;
        let epoch = debug.epoch();
        debug
            .inspect
            .obs
            .access_log
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .table
            .clear(epoch);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
