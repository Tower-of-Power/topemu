// SPDX-License-Identifier: MPL-2.0
//! NES debugger commands, admission, and bounded replay history.

use alloc::{
    boxed::Box,
    collections::{BTreeMap, VecDeque},
    vec::Vec,
};
use top_core::{
    Inspect, Play, RuleMatch, RunOutcome, TableKind,
    nes::{NesEditError, NesFrameRun, NesMachine, NesMemory, NesMemoryChange},
};
use top_host_api::{
    DebugError, MemorySearchPage, MemorySearchRefinement, MemorySearchRequest,
    MemorySearchRevision, MemorySearchSummary, RuleId, StateError, Time,
};
use top_probe::{NesExpression, NesExpressionContext};
use top_state::Slot;

use super::{NesOutput, NesSession, horizon};
use crate::debug::{
    memory_search::Search,
    nes::{
        NesAccess, NesBreak, NesCdl, NesProfileEntry, NesProfileKey, NesSharedObserver, NesStep,
        NesStop, NesTraceEntry, Rule,
    },
    nes_cpu::{NesCpuView, NesListingRow},
};

const MAX_RULES: usize = 256;
const MAX_LOCKS: usize = 256;
const MAX_EDIT: usize = 4096;
const MAX_EDIT_HISTORY: usize = 32;

struct Anchor {
    slot: Slot<NesMachine>,
    cut: Time,
    opening: Time,
    prefix: NesOutput,
    retained: NesOutput,
}

/// One changing debugger transaction, with masked physical before/after bytes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NesEditRecord {
    pub cut: Time,
    pub freeze: bool,
    pub historical: bool,
    pub changes: Vec<NesMemoryChange>,
}

pub(super) struct Debugger {
    inspect: Inspect<NesSharedObserver>,
    anchor: Option<Anchor>,
    next_id: RuleId,
    freeze: BTreeMap<(NesMemory, usize), u8>,
    edits: VecDeque<NesEditRecord>,
    search: Option<(NesMemory, Search)>,
    pub(super) last_run: Option<NesFrameRun<NesStop>>,
}

impl Debugger {
    fn new() -> Self {
        let mut inspect = Inspect::trace(NesSharedObserver::new(), TableKind::Exact);
        inspect.stopping = true;
        Self {
            inspect,
            anchor: None,
            next_id: 1,
            freeze: BTreeMap::new(),
            edits: VecDeque::new(),
            search: None,
            last_run: None,
        }
    }

    fn id(&mut self) -> Result<RuleId, DebugError> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(DebugError::QueueFull)?;
        Ok(id)
    }

    pub(super) fn timeline_change(&mut self) {
        self.anchor = None;
        self.inspect.obs.history.clear();
        self.inspect.obs.step = None;
        self.inspect.obs.reset_profile_span();
        self.inspect.invalidate_history();
        self.search = None;
        self.last_run = None;
        for edit in &mut self.edits {
            edit.historical = true;
        }
    }

    pub(super) fn admitted_event(&mut self) {
        // A slot already contains admitted inputs. A later host admission
        // changes its future queue, so start a fresh reverse window.
        self.anchor = None;
        self.inspect.obs.history.clear();
    }
}

impl NesSession {
    fn debug_admit(&self) -> Result<(), DebugError> {
        self.gate.check().map_err(|_| DebugError::Refused)?;
        if self.movie.is_some() {
            return Err(DebugError::Refused);
        }
        Ok(())
    }

    fn attach_debug(&mut self) -> Result<&mut Debugger, DebugError> {
        self.debug_admit()?;
        self.gate.invalidate_cold_boot();
        self.invalidate_prediction();
        self.run_ahead = None;
        Ok(self
            .debugger
            .get_or_insert_with(|| Box::new(Debugger::new())))
    }

    /// Inspect CPU registers, jam state, raster, and interrupt lines.
    #[must_use]
    pub fn nes_cpu_view(&self) -> NesCpuView {
        NesCpuView::at(self.system.nes_debug_view())
    }

    /// Disassemble one instruction in the current CPU mapping.
    #[must_use]
    pub fn nes_disassemble(&self, pc: u16) -> Option<NesListingRow> {
        NesListingRow::at(self.system.nes_debug_view(), pc)
    }

    /// Evaluate an NES expression at the current cut.
    ///
    /// # Errors
    /// Refuses integrity claims, invalid expressions and unavailable operands.
    pub fn nes_evaluate(&self, text: &str) -> Result<i64, DebugError> {
        self.debug_admit()?;
        NesExpression::compile(text)
            .map_err(|_| DebugError::InvalidTarget)?
            .evaluate(NesExpressionContext {
                view: self.system.nes_debug_view(),
                tick: self.cut().edge,
                event: None,
            })
            .map_err(|_| DebugError::Unavailable)
    }

    /// Add a native rule with an optional compiled condition.
    ///
    /// # Errors
    /// Refuses invalid selectors or conditions, a full rule table, and active claims.
    pub fn nes_breakpoint(
        &mut self,
        select: NesBreak,
        condition: Option<&str>,
    ) -> Result<RuleId, DebugError> {
        self.debug_admit()?;
        self.validate_selector(&select)?;
        let condition = condition
            .map(NesExpression::compile)
            .transpose()
            .map_err(|_| DebugError::InvalidTarget)?;
        if self
            .debugger
            .as_ref()
            .is_some_and(|debug| debug.inspect.obs.rules.len() == MAX_RULES)
        {
            return Err(DebugError::QueueFull);
        }
        let debug = self.attach_debug()?;
        let id = debug.id()?;
        debug
            .inspect
            .obs
            .rules
            .insert(id, Rule { select, condition });
        Ok(id)
    }

    fn validate_selector(&self, select: &NesBreak) -> Result<(), DebugError> {
        let view = self.system.nes_debug_view();
        let valid = match select {
            NesBreak::Memory {
                space,
                range,
                access,
            } => {
                !range.is_empty()
                    && *range.end() < view.memory_len(*space)
                    && (*access != NesAccess::Execute
                        || matches!(
                            space,
                            NesMemory::CpuBus
                                | NesMemory::Wram
                                | NesMemory::PrgRam
                                | NesMemory::PrgRom
                        ))
            }
            NesBreak::PpuRegister { range, access } => {
                !range.is_empty()
                    && *range.start() >= 0x2000
                    && *range.end() <= 0x2007
                    && *access != NesAccess::Execute
            }
            NesBreak::MapperRegister { range, access } => {
                !range.is_empty() && *range.start() >= 0x4020 && *access != NesAccess::Execute
            }
            NesBreak::Raster { scanline, dot } => {
                *scanline
                    < self
                        .system
                        .nes_config()
                        .profile
                        .timebase()
                        .lines_per_frame()
                    && dot.is_none_or(|dot| dot < 341)
            }
            NesBreak::Irq | NesBreak::Nmi | NesBreak::SpriteZero => true,
        };
        valid.then_some(()).ok_or(DebugError::InvalidTarget)
    }

    /// Remove a rule and its outstanding resume key.
    ///
    /// # Errors
    /// Refuses an unknown ID or an active claim.
    pub fn nes_clear_breakpoint(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.debug_admit()?;
        let debug = self.debugger.as_mut().ok_or(DebugError::InvalidTarget)?;
        debug
            .inspect
            .obs
            .rules
            .remove(&id)
            .ok_or(DebugError::InvalidTarget)?;
        debug.inspect.invalidate_rule(id);
        Ok(())
    }

    /// Step to the next instruction, scanline start or field boundary,
    /// or report an intervening breakpoint.
    ///
    /// # Errors
    /// Refuses claim/recording mode or an invalid execution horizon.
    pub fn nes_step(&mut self, step: NesStep) -> Result<NesFrameRun<NesStop>, DebugError> {
        let target = horizon(&self.system).map_err(|_| DebugError::InvalidTarget)?;
        let start = self.cut();
        let debug = self.attach_debug()?;
        let id = debug.id()?;
        debug.inspect.obs.step = Some((id, step, start));
        loop {
            let result = self.nes_debug_continue(target)?;
            if !result.frame_cut
                || !matches!(result.outcome, RunOutcome::Reached(cut) if cut != target)
            {
                return Ok(result);
            }
        }
    }

    /// Execute at most one retained field with the installed NES debugger.
    ///
    /// # Errors
    /// Refuses an active claim or recording, or an invalid execution horizon.
    pub fn nes_debug_continue(
        &mut self,
        horizon: Time,
    ) -> Result<NesFrameRun<NesStop>, DebugError> {
        let timebase = self.system.nes_config().profile.timebase();
        if timebase.reference_bounds(self.cut(), horizon).is_none() {
            return Err(DebugError::InvalidTarget);
        }
        self.attach_debug()?;
        self.run_native_debug(horizon)
            .map_err(|_| DebugError::Unavailable)
    }

    pub(super) fn run_native_debug(
        &mut self,
        horizon: Time,
    ) -> Result<NesFrameRun<NesStop>, StateError> {
        if self.cut() == self.opening {
            self.capture_rewind()?;
        }
        self.apply_nes_freezes();
        let from = self.cut();
        let debug = self.debugger.as_mut().ok_or(StateError::Invalid)?;
        if debug
            .anchor
            .as_ref()
            .is_none_or(|anchor| anchor.opening != self.opening)
        {
            let mut slot = self.system.slot();
            self.system
                .save(&mut slot)
                .map_err(crate::state::positional_error)?;
            debug.anchor = Some(Anchor {
                slot,
                cut: from,
                opening: self.opening,
                prefix: self.prefix.clone(),
                retained: self.retained.clone(),
            });
            debug.inspect.obs.history.clear();
        }

        let raster = self.system.raster_position();
        let lines = self
            .system
            .nes_config()
            .profile
            .timebase()
            .lines_per_frame();
        let step = debug.inspect.obs.step;
        let line = step.and_then(|(id, unit, _)| {
            (unit == NesStep::Scanline).then_some((
                (raster.line + 1) % lines,
                RuleMatch {
                    rule_id: id,
                    reason: NesStop::Step(unit),
                },
            ))
        });
        let frame = step.and_then(|(id, unit, _)| {
            (unit == NesStep::Frame).then_some(RuleMatch {
                rule_id: id,
                reason: NesStop::Step(unit),
            })
        });
        let result = self.system.run_debug_frame(
            &mut debug.inspect,
            horizon,
            &mut self.states.workspace(),
            (line, frame),
            &mut self.prefix,
            Some(NesSharedObserver::observe),
        );
        let cut = match &result.outcome {
            RunOutcome::Reached(cut) => *cut,
            RunOutcome::Stopped { cut, stops } => {
                debug.inspect.resume.replace(stops);
                if stops
                    .iter()
                    .any(|stop| matches!(stop.reason, NesStop::Step(_)))
                {
                    debug.inspect.obs.step = None;
                }
                *cut
            }
            RunOutcome::StateError(_) => return Err(StateError::Invalid),
            _ => return Err(StateError::Invalid),
        };

        debug.inspect.obs.commit(cut);
        if cut != from {
            self.observed_field = true;
            self.invalidate_prediction();
        }
        if result.frame_cut {
            self.complete_field(false);
            self.apply_nes_freezes();
            self.capture_rewind()?;
        }
        Ok(result)
    }

    /// Restore the anchor slot and replay to the previous instruction opening.
    ///
    /// # Errors
    /// Refuses missing history, claim mode, or invalid replay state.
    pub fn nes_step_back(&mut self) -> Result<Time, DebugError> {
        self.debug_admit()?;
        let from = self.cut();
        let debug = self.debugger.as_mut().ok_or(DebugError::Unavailable)?;
        let anchor = debug.anchor.as_ref().ok_or(DebugError::Unavailable)?;
        let target = debug
            .inspect
            .obs
            .history
            .iter()
            .rev()
            .copied()
            .find(|cut| cut.edge < from.edge && cut.edge >= anchor.cut.edge)
            .ok_or(DebugError::Unavailable)?;
        self.system
            .save(&mut self.states.at_ceiling)
            .map_err(|_| DebugError::Unavailable)?;
        self.system
            .load(&anchor.slot)
            .map_err(|_| DebugError::Unavailable)?;
        let mut prefix = anchor.prefix.clone();
        let replay = self
            .system
            .nes_run_until_video(&mut Play, target, &mut prefix);
        if !matches!(replay, RunOutcome::Reached(at) if at == target) {
            self.system
                .load(&self.states.at_ceiling)
                .map_err(|_| DebugError::Unavailable)?;
            return Err(DebugError::Unavailable);
        }
        self.prefix = prefix;
        self.retained = anchor.retained.clone();
        self.opening = anchor.opening;
        self.observed_field = true;
        self.saves.reset_field(self.system.nes_battery_ram());
        debug.search = None;
        debug.last_run = None;
        debug.inspect.obs.history.retain(|at| at.edge < target.edge);
        debug
            .inspect
            .obs
            .trace
            .retain(|row| row.at.edge < target.edge);
        debug.inspect.obs.step = None;
        debug.inspect.obs.reset_profile_span();
        debug.inspect.invalidate_history();
        self.invalidate_prediction();
        Ok(target)
    }

    /// Most recent debugger outcome reached by ordinary frame execution.
    #[must_use]
    pub fn nes_last_debug_run(&self) -> Option<&NesFrameRun<NesStop>> {
        self.debugger.as_ref()?.last_run.as_ref()
    }

    /// Detach the debugger and release its rules, locks and analysis history.
    pub fn nes_detach_debugger(&mut self) {
        self.debugger = None;
    }

    /// Read bytes without touching the live CPU or PPU bus.
    ///
    /// # Errors
    /// Refuses active claims and unavailable bytes.
    pub fn nes_peek(
        &self,
        space: NesMemory,
        offset: usize,
        out: &mut [u8],
    ) -> Result<(), DebugError> {
        self.debug_admit()?;
        let view = self.system.nes_debug_view();
        let end = offset
            .checked_add(out.len())
            .ok_or(DebugError::InvalidTarget)?;
        if end > view.memory_len(space) {
            return Err(DebugError::Unavailable);
        }
        for (byte, offset) in out.iter_mut().zip(offset..end) {
            *byte = view.peek(space, offset).ok_or(DebugError::Unavailable)?;
        }
        Ok(())
    }

    /// Atomically edit writable bytes and record the physical transaction.
    ///
    /// # Errors
    /// Refuses mid-instruction edits, devices, ROM, invalid ranges, or claims.
    pub fn nes_edit(&mut self, edits: &[(NesMemory, usize, u8)]) -> Result<(), DebugError> {
        self.debug_admit()?;
        if edits.len() > MAX_EDIT {
            return Err(DebugError::InvalidTarget);
        }
        let changes = self.system.nes_debug_edit(edits).map_err(edit_error)?;
        if !changes.is_empty() {
            self.attach_debug()?;
            self.record_nes_edit(changes, false);
        }
        Ok(())
    }

    fn record_nes_edit(&mut self, changes: Vec<NesMemoryChange>, freeze: bool) {
        let cut = self.cut();
        if let Some(debug) = self.debugger.as_mut() {
            debug.admitted_event();
            debug.search = None;
            debug.inspect.invalidate_history();
            debug.inspect.obs.step = None;
            debug.inspect.obs.reset_profile_span();
            if debug.edits.len() == MAX_EDIT_HISTORY {
                debug.edits.pop_front();
            }
            debug.edits.push_back(NesEditRecord {
                cut,
                freeze,
                historical: false,
                changes,
            });
        }
        self.gate.record_outside_write();
        self.invalidate_prediction();
    }

    /// Bounded edit transcript, oldest first.
    #[must_use]
    pub fn nes_edit_log(&self) -> Option<&VecDeque<NesEditRecord>> {
        self.debugger.as_ref().map(|debug| &debug.edits)
    }

    /// Freeze one physical byte at its current value on eligible field boundaries.
    ///
    /// # Errors
    /// Refuses unavailable or non-writable physical storage, claims or a full lock table.
    pub fn nes_freeze(&mut self, space: NesMemory, offset: usize) -> Result<(), DebugError> {
        self.debug_admit()?;
        if matches!(
            space,
            NesMemory::CpuBus | NesMemory::PpuBus | NesMemory::PrgRom | NesMemory::ChrRom
        ) {
            return Err(DebugError::Refused);
        }
        let value = self
            .system
            .nes_debug_view()
            .peek(space, offset)
            .ok_or(DebugError::Unavailable)?;
        let debug = self.attach_debug()?;
        if debug.freeze.len() == MAX_LOCKS && !debug.freeze.contains_key(&(space, offset)) {
            return Err(DebugError::QueueFull);
        }
        debug.freeze.insert((space, offset), value);
        Ok(())
    }

    /// Release a physical byte freeze.
    ///
    /// # Errors
    /// Refuses an active claim or missing freeze.
    pub fn nes_unfreeze(&mut self, space: NesMemory, offset: usize) -> Result<(), DebugError> {
        self.debug_admit()?;
        self.debugger
            .as_mut()
            .and_then(|debug| debug.freeze.remove(&(space, offset)))
            .map(|_| ())
            .ok_or(DebugError::InvalidTarget)
    }

    fn apply_nes_freezes(&mut self) {
        let Some(debug) = self
            .debugger
            .as_ref()
            .filter(|debug| !debug.freeze.is_empty())
        else {
            return;
        };
        if self.cut() != self.opening || !self.system.cpu_between_instructions() {
            return;
        }
        let edits: Vec<_> = debug
            .freeze
            .iter()
            .map(|(&(space, offset), &value)| (space, offset, value))
            .collect();
        if let Ok(changes) = self.system.nes_debug_edit(&edits)
            && !changes.is_empty()
        {
            self.record_nes_edit(changes, true);
        }
    }

    /// Start a search over a physical RAM snapshot.
    ///
    /// # Errors
    /// Refuses absent storage, invalid ranges, or claims.
    pub fn nes_search(
        &mut self,
        space: NesMemory,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.debug_admit()?;
        let search = Search::start(
            request,
            self.cut(),
            self.system.nes_debug_view().storage(space),
        )?;
        let summary = search.summary();
        self.attach_debug()?.search = Some((space, search));
        Ok(summary)
    }

    /// Refine the current search against the current retained cut.
    ///
    /// # Errors
    /// Refuses a missing search, invalid value or active claim.
    pub fn nes_search_refine(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.debug_admit()?;
        let cut = self.cut();
        let (space, search) = self
            .debugger
            .as_mut()
            .and_then(|debug| debug.search.as_mut())
            .ok_or(DebugError::Unavailable)?;
        search.refine(
            refinement,
            cut,
            self.system.nes_debug_view().storage(*space),
        )
    }

    /// Return one page of search results.
    ///
    /// # Errors
    /// Refuses a missing search, invalid page or active claim.
    pub fn nes_search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.debug_admit()?;
        self.debugger
            .as_ref()
            .and_then(|debug| debug.search.as_ref())
            .ok_or(DebugError::Unavailable)?
            .1
            .page(offset, limit)
    }

    /// Freeze a search row after verifying its revision and live bytes.
    ///
    /// # Errors
    /// Refuses stale rows, absent storage and a full freeze table.
    pub fn nes_freeze_search(
        &mut self,
        revision: &MemorySearchRevision,
        address: u64,
    ) -> Result<(), DebugError> {
        self.debug_admit()?;
        let debug = self.debugger.as_mut().ok_or(DebugError::Unavailable)?;
        let (space, search) = debug.search.as_ref().ok_or(DebugError::Unavailable)?;
        let space = *space;
        let bytes = self.system.nes_debug_view().storage(space);
        let width = search.verify_freeze(revision, self.system.cut(), address, bytes)?;
        let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let end = start + usize::try_from(width).map_err(|_| DebugError::InvalidTarget)?;
        let needed = (start..end)
            .filter(|&offset| !debug.freeze.contains_key(&(space, offset)))
            .count();
        if debug.freeze.len() + needed > MAX_LOCKS {
            return Err(DebugError::QueueFull);
        }
        for (offset, &value) in (start..end).zip(&bytes[start..end]) {
            debug.freeze.insert((space, offset), value);
        }
        Ok(())
    }

    /// Enable or disable retained instruction tracing.
    ///
    /// # Errors
    /// Refuses active claims and recording.
    pub fn nes_trace_enabled(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.attach_debug()?.inspect.obs.tracing = enabled;
        Ok(())
    }

    /// Retained instruction trace, oldest first.
    #[must_use]
    pub fn nes_trace(&self) -> Option<&VecDeque<NesTraceEntry>> {
        self.debugger.as_ref().map(|debug| &debug.inspect.obs.trace)
    }

    /// Start collecting PRG and CHR ROM usage into a fresh log.
    ///
    /// # Errors
    /// Refuses unsupported ROM storage, active claims and recording.
    pub fn nes_start_cdl(&mut self) -> Result<(), DebugError> {
        self.debug_admit()?;
        let view = self.system.nes_debug_view();
        if view.memory_len(NesMemory::PrgRom) == 0 {
            return Err(DebugError::Unsupported);
        }
        let cdl = NesCdl::new(view);
        self.attach_debug()?.inspect.obs.cdl = Some(cdl);
        Ok(())
    }

    /// Code/data log for the mounted ROM.
    #[must_use]
    pub fn nes_cdl(&self) -> Option<&NesCdl> {
        self.debugger.as_ref()?.inspect.obs.cdl.as_ref()
    }

    /// Load a standard raw CDL file for this cartridge.
    ///
    /// # Errors
    /// Refuses an incompatible file, disabled logging, claims or recording.
    pub fn nes_import_cdl(&mut self, bytes: &[u8]) -> Result<(), DebugError> {
        self.debug_admit()?;
        self.debugger
            .as_mut()
            .and_then(|debug| debug.inspect.obs.cdl.as_mut())
            .ok_or(DebugError::Unavailable)?
            .import(bytes)
    }

    /// Enable or disable cycle profiling.
    ///
    /// # Errors
    /// Refuses active claims and recording.
    pub fn nes_profile_enabled(&mut self, enabled: bool) -> Result<(), DebugError> {
        let obs = &mut self.attach_debug()?.inspect.obs;
        obs.profiling = enabled;
        obs.reset_profile_span();
        Ok(())
    }

    /// Accumulated instructions and cycles by code location.
    #[must_use]
    pub fn nes_profile(&self) -> Option<&BTreeMap<NesProfileKey, NesProfileEntry>> {
        self.debugger
            .as_ref()
            .map(|debug| &debug.inspect.obs.profile)
    }
}

const fn edit_error(error: NesEditError) -> DebugError {
    match error {
        NesEditError::Refused => DebugError::Refused,
        NesEditError::Unavailable => DebugError::Unavailable,
        NesEditError::InvalidAddress => DebugError::InvalidTarget,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use core::num::NonZeroU64;
    use top_core::{
        StopSite,
        nes::{NesConfig, NesDebugEvent},
    };
    use top_host_api::{
        AddressSpace, MemorySearchEndian, MemorySearchFormat, MemorySearchInitial,
        MemorySearchSignedness, MemorySearchWidth,
    };

    fn session(code: &[u8]) -> NesSession {
        let mut rom = vec![0xea; 16 + 0x4000 + 0x2000];
        rom[..16].fill(0);
        rom[..4].copy_from_slice(b"NES\x1a");
        rom[4] = 1;
        rom[5] = 1;
        rom[16..16 + code.len()].copy_from_slice(code);
        rom[16 + 0x3ffa..16 + 0x4000].copy_from_slice(&[0, 0xc0, 0, 0xc0, 0, 0xc0]);
        NesSession::boot(NesConfig::ntsc(), &rom, NonZeroU64::MIN).unwrap()
    }

    fn program() -> NesSession {
        // LDA #$42; STA $0801; LDA $01; BIT $2002; STA $8000; JMP $C00D.
        session(&[
            0xa9, 0x42, 0x8d, 1, 8, 0xa5, 1, 0x2c, 2, 0x20, 0x8d, 0, 0x80, 0x4c, 13, 0xc0,
        ])
    }

    fn tick(session: &NesSession) -> Time {
        horizon(session.system()).unwrap()
    }

    fn run_until_rule(session: &mut NesSession, id: RuleId) -> NesStop {
        let deadline = tick(session);
        match session.nes_debug_continue(deadline).unwrap().outcome {
            RunOutcome::Stopped { stops, .. } => {
                stops
                    .into_iter()
                    .find(|stop| stop.rule_id == id)
                    .unwrap()
                    .reason
            }
            other => panic!("expected debugger stop, got {other:?}"),
        }
    }

    #[test]
    fn debugger_expressions_capture_cpu_ppu_and_peek_at_instruction_start() {
        let mut session = program();
        let id = session
            .nes_breakpoint(
                NesBreak::Memory {
                    space: NesMemory::CpuBus,
                    range: 0xc005..=0xc005,
                    access: NesAccess::Execute,
                },
                Some("pc == $c005 && a == $42 && peek8(wram, 1) == $42 && !nmi && !sprite0"),
            )
            .unwrap();
        assert!(matches!(
            run_until_rule(&mut session, id),
            NesStop::Hit(NesDebugEvent::Instruction(0xc005))
        ));
        assert_eq!(
            session.nes_evaluate("ppu.v == 0 && ppu.t == 0 && ppu.x == 0 && dot > 0 && frame == 0"),
            Ok(1)
        );
        assert_eq!(session.nes_evaluate("0 && peek8(cpu, $10000)"), Ok(0));
        assert_eq!(
            session.nes_evaluate("peek8(cpu, $10000)"),
            Err(DebugError::Unavailable)
        );
    }

    #[test]
    fn access_watchpoints_distinguish_mirrors_and_registers() {
        let mut session = program();
        for (selector, condition, expected) in [
            (
                NesBreak::Memory {
                    space: NesMemory::Wram,
                    range: 1..=1,
                    access: NesAccess::Write,
                },
                "address == $0801 && value == $42",
                0x0801,
            ),
            (
                NesBreak::Memory {
                    space: NesMemory::CpuBus,
                    range: 1..=1,
                    access: NesAccess::Read,
                },
                "address == 1 && value == $42",
                1,
            ),
            (
                NesBreak::PpuRegister {
                    range: 0x2002..=0x2002,
                    access: NesAccess::Read,
                },
                "address == $2002",
                0x2002,
            ),
            (
                NesBreak::MapperRegister {
                    range: 0x8000..=0x8000,
                    access: NesAccess::Write,
                },
                "address == $8000",
                0x8000,
            ),
        ] {
            let id = session.nes_breakpoint(selector, Some(condition)).unwrap();
            assert!(matches!(run_until_rule(&mut session, id),
                NesStop::Hit(NesDebugEvent::Cpu { address, .. }) if address == expected));
            session.nes_clear_breakpoint(id).unwrap();
        }
    }

    #[test]
    fn raster_and_signal_selector_phases() {
        let mut session = program();
        let id = session
            .nes_breakpoint(
                NesBreak::Raster {
                    scanline: 1,
                    dot: Some(12),
                },
                Some("line == 1 && dot == 12"),
            )
            .unwrap();
        assert_eq!(
            run_until_rule(&mut session, id),
            NesStop::Hit(NesDebugEvent::Raster { line: 1, dot: 12 })
        );
        assert_eq!(session.nes_cpu_view().ppu.raster.dot, 12);
        let view = session.system().nes_debug_view();
        for (selector, expected) in [
            (NesBreak::Irq, 1),
            (NesBreak::Nmi, 2),
            (NesBreak::SpriteZero, 4),
        ] {
            for bits in 1..8 {
                assert_eq!(
                    selector.matches(view, NesDebugEvent::Signals(bits)),
                    bits & expected != 0
                );
            }
        }
    }

    #[test]
    fn step_units_and_reverse_replay_preserve_execution() {
        let mut session = program();
        let first = session.nes_step(NesStep::Instruction).unwrap();
        assert!(matches!(first.outcome, RunOutcome::Stopped { .. }));
        let second = session.nes_step(NesStep::Instruction).unwrap();
        assert!(matches!(second.outcome, RunOutcome::Stopped { .. }));
        let before = session.cut();
        let hash = session.state_hash().unwrap();
        let earlier = session.nes_step_back().unwrap();
        assert!(earlier.edge < before.edge);
        assert!(
            matches!(session.nes_debug_continue(before).unwrap().outcome, RunOutcome::Reached(at) if at == before)
        );
        assert_eq!(session.state_hash().unwrap(), hash);

        let line = session.nes_step(NesStep::Scanline).unwrap();
        assert!(matches!(line.outcome, RunOutcome::Stopped { stops, .. }
            if stops.iter().any(|stop| matches!(stop.site, StopSite::LineStart { .. }))));
        let frame = session.nes_step(NesStep::Frame).unwrap();
        assert!(frame.frame_cut);
        assert!(matches!(frame.outcome, RunOutcome::Stopped { stops, .. }
            if stops.iter().any(|stop| stop.site == StopSite::FieldEnd)));
    }

    #[test]
    fn edits_validate_atomically_and_search_revisions_admit_freezes() {
        let mut session = program();
        session.nes_step(NesStep::Instruction).unwrap();
        let bad = [
            (NesMemory::Wram, 7, 0x42),
            (NesMemory::CpuBus, 0x2000, 0xff),
        ];
        assert_eq!(session.nes_edit(&bad), Err(DebugError::Refused));
        assert_eq!(session.system().peek_cpu(7), 0);
        session
            .nes_edit(&[
                (NesMemory::CpuBus, 0x0807, 0x42),
                (NesMemory::Palette, 0x10, 0xff),
            ])
            .unwrap();
        assert_eq!(
            session.nes_evaluate("peek8(wram, 7) == $42 && peek8(palette, 0) == $3f"),
            Ok(1)
        );
        assert_eq!(session.nes_edit_log().unwrap().len(), 1);
        let summary = session
            .nes_search(
                NesMemory::Wram,
                MemorySearchRequest {
                    space: AddressSpace(2),
                    address: 0,
                    len: 11,
                    format: MemorySearchFormat {
                        width: MemorySearchWidth::Long,
                        endian: MemorySearchEndian::Little,
                        signedness: MemorySearchSignedness::Unsigned,
                    },
                    initial: MemorySearchInitial::Exact(0x42),
                },
            )
            .unwrap();
        assert_eq!(summary.total, 1);
        assert_eq!(session.nes_search_page(0, 1).unwrap().rows[0].address, 7);
        session.nes_freeze_search(&summary.revision, 7).unwrap();
        for offset in 7..11 {
            session.nes_unfreeze(NesMemory::Wram, offset).unwrap();
        }
    }

    #[test]
    fn freeze_reasserts_once_at_an_instruction_safe_field_boundary() {
        // Store $42 once in $07, then execute a three-cycle branch-free loop.
        let mut session = session(&[0xa9, 0x42, 0x85, 7, 0x4c, 4, 0xc0]);
        session.nes_freeze(NesMemory::Wram, 7).unwrap();
        for _ in 0..10 {
            session.run_frame().unwrap();
            if session.nes_edit_log().is_some_and(|log| !log.is_empty()) {
                break;
            }
        }
        let log = session.nes_edit_log().unwrap();
        assert_eq!(log.len(), 1);
        assert!(log[0].freeze);
        assert_eq!(log[0].changes[0].before, 0x42);
        assert_eq!(session.system().peek_cpu(7), 0);
    }

    #[test]
    fn trace_cdl_and_profiler_keep_only_retained_facts() {
        let mut session = program();
        session.nes_trace_enabled(true).unwrap();
        session.nes_start_cdl().unwrap();
        session.nes_profile_enabled(true).unwrap();
        let first = session.nes_step(NesStep::Instruction).unwrap();
        assert!(matches!(first.outcome, RunOutcome::Stopped { .. }));
        let deadline = tick(&session);
        session.nes_debug_continue(deadline).unwrap();
        let trace = session.nes_trace().unwrap();
        assert_eq!(trace[0].bytes[..2], [0xa9, 0x42]);
        assert!(
            trace
                .iter()
                .zip(trace.iter().skip(1))
                .all(|(a, b)| a.at.edge < b.at.edge)
        );
        let cdl = session.nes_cdl().unwrap().export();
        assert_eq!(cdl.len(), 0x6000);
        assert_eq!(&cdl[..2], &[0x09, 0x09]);
        assert_eq!(session.nes_profile().unwrap()[&(0xc000, Some(0))].cycles, 2);
        session.nes_start_cdl().unwrap();
        session.nes_import_cdl(&cdl).unwrap();
        assert_eq!(session.nes_cdl().unwrap().export(), cdl);
        assert_eq!(
            session.nes_import_cdl(&cdl[..3]),
            Err(DebugError::InvalidTarget)
        );
        assert_eq!(session.nes_cdl().unwrap().export(), cdl);
    }
}
