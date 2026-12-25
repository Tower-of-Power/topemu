// SPDX-License-Identifier: MPL-2.0
//! NES debugger commands, admission, and bounded replay history.

use alloc::{
    boxed::Box,
    collections::{BTreeMap, VecDeque},
    string::String,
    vec::Vec,
};
use core::num::NonZeroU8;
use top_core::nes::prelude::*;
use top_core::{
    Inspect, Play, RuleMatch, RunOutcome, TableKind,
    nes::{NesChrBankSelect, NesEditError, NesFrameRun, NesMachine, NesMemory, NesMemoryChange},
};
use top_host_api::{
    DebugError, MemorySearchPage, MemorySearchRefinement, MemorySearchRequest,
    MemorySearchRevision, MemorySearchSummary, RuleHit, RuleId, SourceView, StateError, Time,
};
use top_probe::{
    NesExpression, NesExpressionContext,
    symbols::nes::{NesSymbol, NesSymbols},
};
use top_state::Slot;

use super::{NesOutput, NesSession, horizon};
use crate::{
    debug::{
        STEP_FIELDS,
        memory_search::Search,
        nes::{
            NesAccess, NesBreak, NesCdl, NesProfileEntry, NesProfileKey, NesSharedObserver,
            NesStep, NesStop, NesTraceEntry, Rule, returns,
        },
        nes_apu::{NesApuMix, NesApuView, NesDmcFetchLogView, build_apu_view},
        nes_board::{NesA12LogView, NesBoardView, build_board_view, initial_a12_high},
        nes_cpu::{NesCpuView, NesListingRow},
        nes_events::NesEventsView,
        nes_ppu::{
            NesChrPaletteSelect, NesChrView, NesNametableView, NesOamView, NesPaletteView,
            NesPpuView, build_chr_view, build_nametable_view, build_oam_view, build_palette_view,
            build_ppu_view,
        },
        nes_symbols::Symbols,
    },
    nes_video::NesPalette,
};

mod probe;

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
    /// Fields left before an armed step gives up.
    step_fields: u8,
    /// A step that gave up in the last run.
    expired: Option<(RuleId, NesStep)>,
    /// Attached by the generic probe, which lets go when it has nothing armed.
    transient: bool,
    /// Prediction depth to restore when a transient debugger lets go.
    pub(super) run_ahead: Option<NonZeroU8>,
    points: BTreeMap<RuleId, probe::Point>,
    hits: VecDeque<RuleHit>,
}

impl Debugger {
    fn new(next_id: RuleId) -> Self {
        let mut inspect = Inspect::trace(NesSharedObserver::new(), TableKind::Exact);
        inspect.stopping = true;
        Self {
            inspect,
            anchor: None,
            next_id,
            freeze: BTreeMap::new(),
            edits: VecDeque::new(),
            search: None,
            last_run: None,
            step_fields: 0,
            expired: None,
            transient: false,
            run_ahead: None,
            points: BTreeMap::new(),
            hits: VecDeque::new(),
        }
    }

    fn id(&mut self) -> Result<RuleId, DebugError> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(DebugError::QueueFull)?;
        Ok(id)
    }

    /// A fresh log epoch. Epochs and rule IDs share one counter, which the
    /// session carries from one debugger to the next.
    const fn epoch(&mut self) -> u64 {
        let epoch = self.next_id;
        self.next_id = epoch.saturating_add(1);
        epoch
    }

    fn arm(&mut self, step: NesStep, start: Time, returning: bool) -> Result<RuleId, DebugError> {
        let id = self.id()?;
        self.inspect.obs.step = Some((id, step, start));
        self.inspect.obs.returning = returning;
        self.step_fields = STEP_FIELDS;
        self.expired = None;
        Ok(id)
    }

    /// Mark a break in the generic logs. A trace starts over. Coverage of a
    /// ROM stays true on every timeline, so the code/data log keeps it.
    fn break_logs(&mut self) {
        let epoch = self.epoch();
        let obs = &mut self.inspect.obs;
        obs.last_pc = None;
        if let Some(log) = obs.trace_log.as_mut() {
            log.clear(epoch);
        }
        if let Some(log) = obs.access_log.as_mut() {
            log.table.set_epoch(epoch);
        }
        if let Some(log) = obs.writers.as_mut() {
            log.discontinuity();
        }
    }

    fn has_active_state(&self) -> bool {
        self.inspect.obs.has_active_tools()
            || !self.inspect.obs.rules.is_empty()
            || !self.freeze.is_empty()
            || !self.edits.is_empty()
            || self.search.is_some()
    }

    pub(super) fn timeline_change(&mut self) {
        self.anchor = None;
        self.inspect.obs.history.clear();
        self.inspect.obs.step = None;
        self.inspect.obs.reset_profile_span();
        self.inspect.obs.discontinuity_events();
        self.inspect.obs.discontinuity_a12();
        self.inspect.obs.discontinuity_apu();
        self.inspect.invalidate_history();
        self.search = None;
        self.last_run = None;
        self.expired = None;
        self.restart_rules();
        self.break_logs();
        for edit in &mut self.edits {
            edit.historical = true;
        }
    }

    pub(super) fn clear_search(&mut self) {
        self.search = None;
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
        let next_id = self.next_debug_id;
        Ok(self
            .debugger
            .get_or_insert_with(|| Box::new(Debugger::new(next_id))))
    }

    /// Inspect CPU registers, jam state, raster, and interrupt lines.
    #[must_use]
    pub fn nes_cpu_view(&self) -> NesCpuView {
        NesCpuView::at(self.system.nes_debug_view())
    }

    /// Disassemble one instruction in the current CPU mapping.
    #[must_use]
    pub fn nes_disassemble(&self, pc: u16) -> Option<NesListingRow> {
        let view = self.system.nes_debug_view();
        self.symbols.as_ref().map_or_else(
            || NesListingRow::at(view, pc),
            |symbols| symbols.disassemble(view, pc),
        )
    }

    /// Discover debugger sidecars for an image and replace the session's symbol table.
    ///
    /// Pass the original 16-byte iNES header. An empty slice assumes a
    /// trainerless iNES layout. The sidecar reader receives basenames and a
    /// byte limit. It reads beside the image and returns `Ok(None)` for a
    /// missing file. The source reader resolves and validates recorded paths under that same
    /// directory. Returns import messages, retaining other sidecars when one fails.
    pub fn nes_load_symbols(
        &mut self,
        image_name: &str,
        header: &[u8],
        read: impl FnMut(&str, usize) -> Result<Option<Vec<u8>>, String>,
        source: impl FnMut(&str, Option<&str>, usize) -> Result<String, String>,
    ) -> Vec<String> {
        let view = self.system.nes_debug_view();
        let prg_len = u32::try_from(view.memory_len(NesMemory::PrgRom)).unwrap_or(u32::MAX);
        let (symbols, messages) = Symbols::load(image_name, header, prg_len, read, source);
        self.symbols = Some(Box::new(symbols));
        messages
    }

    /// The loaded table, including exact name lookup across physical banks.
    #[must_use]
    pub fn nes_symbols(&self) -> Option<&NesSymbols> {
        Some(&self.symbols.as_ref()?.table)
    }

    /// Labels and comments visible at this address in the current CPU mapping.
    pub fn nes_symbols_at(&self, pc: u16) -> impl Iterator<Item = &NesSymbol> {
        let view = self.system.nes_debug_view();
        self.symbols
            .iter()
            .flat_map(move |symbols| symbols.at(view, pc))
    }

    /// Source excerpt for a CPU address in the current mapping.
    #[must_use]
    pub fn nes_source_view(&self, pc: u16, interleaved: bool) -> Option<SourceView> {
        self.symbols
            .as_ref()?
            .source_view(self.system.nes_debug_view(), pc, interleaved)
    }

    /// Evaluate an NES expression at the current cut.
    ///
    /// # Errors
    /// Refuses integrity claims, invalid expressions and unavailable operands.
    pub fn nes_evaluate(&self, text: &str) -> Result<i64, DebugError> {
        self.debug_admit()?;
        NesExpression::compile(text)
            .map_err(|error| DebugError::InvalidCondition {
                offset: error.offset,
            })?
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
        debug.inspect.obs.rules.insert(
            id,
            Rule {
                select,
                condition,
                value: None,
                data_only: false,
                disabled: false,
            },
        );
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

    /// Whether the instruction about to run, or running now, is a return.
    fn next_returns(&self) -> bool {
        let view = self.system.nes_debug_view();
        let pc = if self.system.cpu_between_instructions() {
            Some(view.registers().pc)
        } else {
            self.debugger
                .as_ref()
                .and_then(|debug| debug.inspect.obs.last_pc)
        };
        pc.is_some_and(|pc| returns(view, pc))
    }

    /// Run to the end of `step`, or to an intervening breakpoint. A step that
    /// does not end within 60 fields gives up.
    ///
    /// # Errors
    /// Refuses claim/recording mode or an invalid execution horizon.
    pub fn nes_step(&mut self, step: NesStep) -> Result<NesFrameRun<NesStop>, DebugError> {
        self.debug_admit()?;
        let start = self.cut();
        let returning = self.next_returns();
        self.attach_debug()?.arm(step, start, returning)?;
        loop {
            let target = horizon(&self.system).map_err(|_| DebugError::InvalidTarget)?;
            let result = self.nes_debug_continue(target)?;
            let debug = self.debugger.as_mut().ok_or(DebugError::Unavailable)?;
            let expired = debug.expired.take().is_some();
            if expired || !matches!(result.outcome, RunOutcome::Reached(_)) {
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
        let unavailable = |_| DebugError::Unavailable;
        let result = self.run_native_debug(horizon, true).map_err(unavailable)?;
        if result.frame_cut {
            // The host does not see this field end.
            self.capture_rewind_for_worker().map_err(unavailable)?;
        }
        Ok(result)
    }

    fn ensure_debug_anchor(&mut self, from: Time) -> Result<(), StateError> {
        let initial_a12 = initial_a12_high(self.system.nes_debug_view());
        let debug = self.debugger.as_mut().ok_or(StateError::Invalid)?;
        debug.inspect.obs.ensure_a12_baseline(initial_a12);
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
        Ok(())
    }

    pub(super) fn run_native_debug(
        &mut self,
        horizon: Time,
        observe_faults: bool,
    ) -> Result<NesFrameRun<NesStop>, StateError> {
        if self.cut() == self.opening {
            self.open_rewind()?;
            if horizon.domain == self.opening.domain && horizon.edge > self.opening.edge {
                self.apply_cheats_at_cut();
            }
        }
        self.apply_nes_freezes();
        let from = self.cut();
        let config = self.system.nes_config();
        let aligned_resampler = self
            .system
            .nes_debug_view()
            .mixer_snapshot()
            .align_silence();
        self.ensure_debug_anchor(from)?;
        let debug = self.debugger.as_mut().ok_or(StateError::Invalid)?;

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
        let result = self.system.run_debug_frame_with_faults(
            &mut debug.inspect,
            horizon,
            &mut self.states.workspace(),
            (line, frame),
            &mut self.prefix,
            (
                Some(NesSharedObserver::observe),
                self.faults.as_deref_mut().filter(|_| observe_faults),
            ),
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
            _ => return Err(StateError::Invalid),
        };

        let frame_seq = self.system.raster_position().frame;
        debug.inspect.obs.commit(
            from,
            cut,
            result.frame_cut,
            frame_seq,
            config,
            aligned_resampler,
        );
        debug.record_failures();
        if result.frame_cut
            && let Some((id, step, _)) = debug.inspect.obs.step
        {
            debug.step_fields = debug.step_fields.saturating_sub(1);
            if debug.step_fields == 0 {
                debug.inspect.obs.step = None;
                debug.expired = Some((id, step));
            }
        }
        if cut != from {
            self.observed_field = true;
            self.invalidate_prediction();
        }
        if result.frame_cut {
            self.complete_field(false);
            self.apply_nes_freezes();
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
        let anchor = debug.anchor.as_mut().ok_or(DebugError::Unavailable)?;
        let target = debug
            .inspect
            .obs
            .history
            .iter()
            .rev()
            .copied()
            .find(|cut| cut.edge.saturating_add(1) < from.edge && cut.edge >= anchor.cut.edge)
            .ok_or(DebugError::Unavailable)?;
        self.system
            .save(&mut self.states.at_ceiling)
            .map_err(|_| DebugError::Unavailable)?;
        self.system
            .load(&mut anchor.slot)
            .map_err(|_| DebugError::Unavailable)?;
        let mut prefix = anchor.prefix.clone();
        let replay = self
            .system
            .nes_run_until_video(&mut Play, target, &mut prefix);
        if !matches!(replay, RunOutcome::Reached(at) if at == target) {
            self.system
                .load(&mut self.states.at_ceiling)
                .map_err(|_| DebugError::Unavailable)?;
            return Err(DebugError::Unavailable);
        }
        self.prefix = prefix;
        self.retained = anchor.retained.clone();
        self.opening = anchor.opening;
        self.observed_field = true;
        self.saves.reset_field(self.system.nes_battery_ram());
        self.saves.reset_disk(self.system.nes_fds());
        debug.search = None;
        debug.last_run = None;
        debug.inspect.obs.history.retain(|at| at.edge < target.edge);
        debug
            .inspect
            .obs
            .trace
            .retain(|row| row.at.edge < target.edge);
        debug.inspect.obs.step = None;
        debug.break_logs();
        debug.inspect.obs.reset_profile_span();
        let baseline_a12 = initial_a12_high(self.system.nes_debug_view());
        debug.inspect.obs.truncate_events_from(target);
        debug.inspect.obs.truncate_a12_from(target, baseline_a12);
        debug.inspect.obs.truncate_apu_from(target);
        debug.inspect.invalidate_history();
        self.invalidate_nes_faults(true);
        self.invalidate_prediction();
        self.desktop.clear_shutter_history();
        Ok(target)
    }

    /// Most recent debugger outcome reached by ordinary frame execution.
    #[must_use]
    pub fn nes_last_debug_run(&self) -> Option<&NesFrameRun<NesStop>> {
        self.debugger.as_ref()?.last_run.as_ref()
    }

    /// Detach the debugger and release its rules, locks and analysis history.
    pub fn nes_detach_debugger(&mut self) {
        if let Some(debug) = self.debugger.take() {
            self.next_debug_id = debug.next_id;
            if debug.transient {
                self.run_ahead = debug.run_ahead;
            }
        }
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
        self.invalidate_nes_faults(false);
        let cut = self.cut();
        if let Some(debug) = self.debugger.as_mut() {
            debug.admitted_event();
            // A freeze repeats at every field. Dropping the search there would
            // end it right after its first result is frozen.
            if !freeze {
                debug.search = None;
            }
            debug.inspect.invalidate_history();
            debug.inspect.obs.step = None;
            debug.inspect.obs.reset_profile_span();
            if let Some(log) = debug.inspect.obs.writers.as_mut() {
                for change in &changes {
                    log.record_edit(change.space, change.offset, change.after, cut);
                }
            }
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

    /// Peek-only palette viewer covering all 32 palette RAM entries (`$3F00–$3F1F`),
    /// grayscale masking, and normalized emphasis preview via the `#683` RGB888 palette.
    ///
    /// # Errors
    /// Refuses active `ADR-0005` integrity claims and movie recording.
    pub fn nes_palette_view(
        &self,
        palette: Option<&NesPalette>,
    ) -> Result<NesPaletteView, DebugError> {
        self.debug_admit()?;
        let snapshot = self.system.nes_debug_view().ppu_snapshot();
        Ok(build_palette_view(&snapshot, palette))
    }

    /// Peek-only 4-nametable viewer with active mirroring, fine/coarse scroll-window
    /// overlay (`v`/`t`/`x`/`w`), and attribute-table grids.
    ///
    /// # Errors
    /// Refuses active `ADR-0005` integrity claims and movie recording.
    pub fn nes_nametable_view(
        &self,
        palette: Option<&NesPalette>,
    ) -> Result<NesNametableView, DebugError> {
        self.debug_admit()?;
        let snapshot = self.system.nes_debug_view().ppu_snapshot();
        Ok(build_nametable_view(&snapshot, palette))
    }

    /// Peek-only CHR pattern-table viewer by mapped window or physical bank and
    /// selectable palette, without clocking `MMC2`/`MMC4` latches or `MMC3` `A12` filters.
    ///
    /// # Errors
    /// Refuses active `ADR-0005` integrity claims, movie recording, out-of-range
    /// selectors, and unmapped physical CHR-ROM banks.
    pub fn nes_chr_view(
        &self,
        selection: NesChrBankSelect,
        palette_select: NesChrPaletteSelect,
        palette: Option<&NesPalette>,
    ) -> Result<NesChrView, DebugError> {
        self.debug_admit()?;
        let invalid_selection = matches!(
            selection,
            NesChrBankSelect::MappedPatternTable(table) if table >= 2
        ) || matches!(
            selection,
            NesChrBankSelect::MappedSlot1k(slot) if slot >= 8
        );
        let invalid_palette = matches!(
            palette_select,
            NesChrPaletteSelect::Background(idx) | NesChrPaletteSelect::Sprite(idx) if idx >= 4
        );
        if invalid_selection || invalid_palette {
            return Err(DebugError::InvalidTarget);
        }
        build_chr_view(
            self.system.nes_debug_view(),
            selection,
            palette_select,
            palette,
        )
        .ok_or(DebugError::Unavailable)
    }

    /// Peek-only OAM / sprite viewer for all 64 sprites (8×8 and 8×16 modes) plus
    /// per-scanline sprite counts and `> 8` overflow markers.
    ///
    /// # Errors
    /// Refuses active `ADR-0005` integrity claims and movie recording.
    pub fn nes_oam_view(&self, palette: Option<&NesPalette>) -> Result<NesOamView, DebugError> {
        self.debug_admit()?;
        let snapshot = self.system.nes_debug_view().ppu_snapshot();
        Ok(build_oam_view(&snapshot, palette))
    }

    /// Combined peek-only snapshot of all four NES PPU viewers (nametables,
    /// CHR tables 0 and 1, OAM/sprites, and palette RAM).
    ///
    /// # Errors
    /// Refuses active `ADR-0005` integrity claims and movie recording.
    pub fn nes_ppu_view(&self, palette: Option<&NesPalette>) -> Result<NesPpuView, DebugError> {
        self.debug_admit()?;
        let snapshot = self.system.nes_debug_view().ppu_snapshot();
        Ok(build_ppu_view(&snapshot, palette))
    }

    /// Enable or disable the opt-in per-field NES event viewer on the profile-sized
    /// dot grid (`341×262` NTSC, `341×312` PAL/Dendy).
    ///
    /// Disabling clears retained events and detaches the debugger when no other
    /// debugger tools are active so subsequent frames run in zero-overhead `Play`.
    ///
    /// # Errors
    /// Refuses active `ADR-0005` integrity claims and movie recording.
    pub fn nes_events_enabled(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.debug_admit()?;
        let timing = self.system.nes_config().profile.timing();
        let cut = self.cut();
        if enabled {
            self.attach_debug()?
                .inspect
                .obs
                .set_events_enabled(true, timing, cut);
        } else if let Some(debug) = self.debugger.as_mut() {
            debug.inspect.obs.set_events_enabled(false, timing, cut);
            if !debug.has_active_state() {
                self.nes_detach_debugger();
            }
        }
        Ok(())
    }

    /// Whether the opt-in NES event viewer is currently collecting events.
    #[must_use]
    pub fn nes_events_active(&self) -> bool {
        self.debugger
            .as_ref()
            .is_some_and(|debug| debug.inspect.obs.events_enabled())
    }

    /// Owned snapshot of finalized and live partial fields captured by the NES event viewer.
    ///
    /// # Errors
    /// Refuses active `ADR-0005` integrity claims, movie recording, or disabled collection.
    pub fn nes_events_view(&self) -> Result<NesEventsView, DebugError> {
        self.debug_admit()?;
        let cut = self.cut();
        self.debugger
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .inspect
            .obs
            .events_view(cut)
    }

    /// Clear retained event-viewer fields and advance the capture epoch.
    ///
    /// # Errors
    /// Refuses active `ADR-0005` integrity claims, movie recording, or disabled collection.
    pub fn nes_clear_events(&mut self) -> Result<(), DebugError> {
        self.debug_admit()?;
        let cut = self.cut();
        self.debugger
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .inspect
            .obs
            .clear_events(cut)
    }

    /// Peek-only NES board panel view: live PRG/CHR/nametable bank maps across
    /// all merged boards, mapper IRQ counter/reload state, board latches, and
    /// the optional passive `A12` edge log.
    ///
    /// # Errors
    /// Refuses active `ADR-0005` integrity claims and movie recording.
    pub fn nes_board_view(&self) -> Result<NesBoardView, DebugError> {
        self.debug_admit()?;
        let cut = self.cut();
        let a12_log = self
            .debugger
            .as_ref()
            .and_then(|debug| debug.inspect.obs.a12_log_view(cut));
        Ok(build_board_view(self.system.nes_debug_view(), cut, a12_log))
    }

    /// Enable or disable passive PPU `A12` edge logging into the bounded ring buffer.
    ///
    /// Disabling detaches the debugger when no other debugger tools are active
    /// so subsequent frames run in zero-overhead `Play`.
    ///
    /// # Errors
    /// Refuses active `ADR-0005` integrity claims and movie recording.
    pub fn nes_a12_log_enabled(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.debug_admit()?;
        let initial_high = initial_a12_high(self.system.nes_debug_view());
        if enabled {
            self.attach_debug()?
                .inspect
                .obs
                .set_a12_log_enabled(true, initial_high);
        } else if let Some(debug) = self.debugger.as_mut() {
            debug.inspect.obs.set_a12_log_enabled(false, initial_high);
            if !debug.has_active_state() {
                self.nes_detach_debugger();
            }
        }
        Ok(())
    }

    /// Whether passive PPU `A12` edge logging is currently enabled.
    #[must_use]
    pub fn nes_a12_log_active(&self) -> bool {
        self.debugger
            .as_ref()
            .is_some_and(|debug| debug.inspect.obs.a12_log_enabled())
    }

    /// Owned snapshot of passively captured PPU `A12` transitions.
    ///
    /// # Errors
    /// Refuses active `ADR-0005` integrity claims, movie recording, or disabled logging.
    pub fn nes_a12_log_view(&self) -> Result<NesA12LogView, DebugError> {
        self.debug_admit()?;
        let cut = self.cut();
        self.debugger
            .as_ref()
            .and_then(|debug| debug.inspect.obs.a12_log_view(cut))
            .ok_or(DebugError::Unavailable)
    }

    /// Clear retained `A12` edge entries and advance the capture epoch.
    ///
    /// # Errors
    /// Refuses active `ADR-0005` integrity claims, movie recording, or disabled logging.
    pub fn nes_clear_a12_log(&mut self) -> Result<(), DebugError> {
        self.debug_admit()?;
        let initial_high = initial_a12_high(self.system.nes_debug_view());
        self.debugger
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .inspect
            .obs
            .clear_a12_log(initial_high)
    }

    /// Peek-only NES APU and expansion-audio panel view: 2A03/2A07 channels,
    /// frame counter, DMC DMA state and fetch log, Namco `163` / Sunsoft `5B`
    /// expansion channels, and tool-only per-channel mute outputs.
    ///
    /// # Errors
    /// Refuses active `ADR-0005` integrity claims and movie recording.
    pub fn nes_apu_view(&self) -> Result<NesApuView, DebugError> {
        self.debug_admit()?;
        let cut = self.cut();
        let mix = self.nes_apu_mix();
        let dmc_fetches = self
            .debugger
            .as_ref()
            .and_then(|debug| debug.inspect.obs.dmc_log_view(cut));
        Ok(build_apu_view(
            self.system.nes_debug_view(),
            cut,
            mix,
            dmc_fetches,
        ))
    }

    /// Current tool-only per-channel mute/solo mask (`all_audible` when detached).
    #[must_use]
    pub fn nes_apu_mix(&self) -> NesApuMix {
        self.debugger
            .as_ref()
            .map_or_else(NesApuMix::all_audible, |debug| debug.inspect.obs.apu_mix())
    }

    /// Update the debugger tool-only per-channel mute/solo mask.
    ///
    /// Never alters deterministic core simulation state, IRQ flags, DMC fetches,
    /// savestates, or `StateHash`. Restoring [`NesApuMix::all_audible`] detaches
    /// the debugger when no other debugger tools are active.
    ///
    /// # Errors
    /// Refuses active `ADR-0005` integrity claims and movie recording.
    pub fn nes_set_apu_mix(&mut self, mix: NesApuMix) -> Result<(), DebugError> {
        self.debug_admit()?;
        if !mix.is_all_audible() {
            self.attach_debug()?.inspect.obs.set_apu_mix(mix);
        } else if let Some(debug) = self.debugger.as_mut() {
            debug.inspect.obs.set_apu_mix(mix);
            if !debug.has_active_state() {
                self.nes_detach_debugger();
            }
        }
        Ok(())
    }

    /// Enable or disable passive DMC sample-fetch ring-buffer logging.
    ///
    /// # Errors
    /// Refuses active `ADR-0005` integrity claims and movie recording.
    pub fn nes_dmc_log_enabled(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.debug_admit()?;
        if enabled {
            self.attach_debug()?.inspect.obs.set_dmc_log_enabled(true);
        } else if let Some(debug) = self.debugger.as_mut() {
            debug.inspect.obs.set_dmc_log_enabled(false);
            if !debug.has_active_state() {
                self.nes_detach_debugger();
            }
        }
        Ok(())
    }

    /// Whether passive DMC sample-fetch logging is currently enabled.
    #[must_use]
    pub fn nes_dmc_log_active(&self) -> bool {
        self.debugger
            .as_ref()
            .is_some_and(|debug| debug.inspect.obs.dmc_log_enabled())
    }

    /// Owned snapshot of passively captured DMC DMA sample fetches.
    ///
    /// # Errors
    /// Refuses active `ADR-0005` integrity claims, movie recording, or disabled logging.
    pub fn nes_dmc_log_view(&self) -> Result<NesDmcFetchLogView, DebugError> {
        self.debug_admit()?;
        let cut = self.cut();
        self.debugger
            .as_ref()
            .and_then(|debug| debug.inspect.obs.dmc_log_view(cut))
            .ok_or(DebugError::Unavailable)
    }

    /// Clear retained DMC sample-fetch entries and advance the capture epoch.
    ///
    /// # Errors
    /// Refuses active `ADR-0005` integrity claims, movie recording, or disabled logging.
    pub fn nes_clear_dmc_log(&mut self) -> Result<(), DebugError> {
        self.debug_admit()?;
        self.debugger
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .inspect
            .obs
            .clear_dmc_log()
    }

    /// 48 kHz PCM for debugger tool / host presentation: returns tool-remixed
    /// PCM with muted channels zeroed when [`Self::nes_apu_mix`] has active
    /// mutes or solos, or canonical [`Self::retained_output`] PCM otherwise.
    #[must_use]
    pub fn nes_apu_tool_pcm(&self) -> Option<(u64, &[[i16; 2]])> {
        if let Some(debug) = self.debugger.as_ref()
            && !debug.inspect.obs.apu_mix().is_all_audible()
        {
            return debug.inspect.obs.apu_tool_pcm();
        }
        self.retained.pcm()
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
    fn nes_symbol_sidecars_feed_disassembly_and_source_views() {
        let mut session = program();
        let dbg = concat!(
            "version\tmajor=2,minor=0\n",
            "file\tid=0,name=\"main.c\"\n",
            "seg\tid=0,start=0xC000,ooffs=16\n",
            "span\tid=0,seg=0,start=0,size=5\n",
            "line\tid=0,file=0,line=2,type=1,span=0\n",
        );
        let messages = session.nes_load_symbols(
            "/demo/game.nes",
            &[],
            |name, _| {
                Ok(match name {
                    "game.dbg" => Some(dbg.as_bytes().to_vec()),
                    "game.mlb" => Some(b"P:0000:Initialize:First instruction\n".to_vec()),
                    "game.nes.ram.nl" => Some(b"$0801#MirroredScratch#RAM mirror\n".to_vec()),
                    "game.nes.0.nl" => Some(b"$C00D#Loop#Stable loop\n".to_vec()),
                    "game.lst" => Some(b"unrecognized listing".to_vec()),
                    _ => None,
                })
            },
            |path, _, _| {
                assert_eq!(path, "main.c");
                Ok("void init(void) {\n    scratch = 0x42;\n}\n".into())
            },
        );
        assert_eq!(messages.len(), 1);
        assert!(messages[0].starts_with("game.lst:"));
        let row = session.nes_disassemble(0xc000).unwrap();
        assert_eq!(
            row.label.as_ref().map(|(name, delta)| (&**name, *delta)),
            Some(("Initialize", 0))
        );
        assert_eq!(row.comment.as_deref(), Some("First instruction"));
        // NROM-128 maps the same physical PRG bytes in both CPU windows.
        assert_eq!(session.nes_disassemble(0x8000).unwrap().label, row.label);
        assert_eq!(
            session
                .nes_disassemble(0xc002)
                .unwrap()
                .operand_label
                .as_ref()
                .map(|(name, delta)| (&**name, *delta)),
            Some(("MirroredScratch", 0)),
        );
        assert_eq!(
            session
                .nes_symbols_at(0xc00d)
                .next()
                .unwrap()
                .name
                .as_deref(),
            Some("Loop")
        );
        assert!(
            session
                .nes_symbols()
                .unwrap()
                .lookup("Initialize")
                .next()
                .is_some()
        );
        let Some(SourceView::Excerpt {
            file,
            current_line,
            lines,
            diagnostic,
        }) = session.nes_source_view(0xc002, true)
        else {
            panic!("expected interleaved C source");
        };
        assert_eq!(
            (file.as_str(), current_line, diagnostic),
            ("main.c", 2, None)
        );
        let code = &lines[1].listing;
        assert_eq!(
            code.iter().map(|row| row.pc).collect::<Vec<_>>(),
            [0xc000, 0xc002]
        );
    }

    #[test]
    fn nes_symbols_follow_the_mapped_bank_at_the_same_cpu_address() {
        let mut rom = vec![0xea; 16 + 4 * 0x4000 + 0x2000];
        let (header, payload) = rom.split_at_mut(16);
        header.fill(0);
        header[..7].copy_from_slice(b"NES\x1a\x04\x01\x20");
        // UxROM's bank register is written from fixed PRG. Put $FF at the
        // switched window's write address so bus conflicts preserve the value.
        payload[0] = 0xff;
        let fixed = &mut payload[3 * 0x4000..4 * 0x4000];
        fixed[..8].copy_from_slice(&[0xa9, 1, 0x8d, 0, 0x80, 0x4c, 5, 0xc0]);
        fixed[0x3ffa..].copy_from_slice(&[0, 0xc0, 0, 0xc0, 0, 0xc0]);
        let mut session = NesSession::from_system(
            top_core::System::nes_power_on_ines(NesConfig::ntsc(), &rom, NonZeroU64::MIN).unwrap(),
        );
        let dbg = concat!(
            "version\tmajor=2,minor=0\n",
            "file\tid=0,name=\"banks.s\"\n",
            "seg\tid=0,start=0x8000,ooffs=16\n",
            "seg\tid=1,start=0x8000,ooffs=16400\n",
            "span\tid=0,seg=0,start=0,size=1\n",
            "span\tid=1,seg=1,start=0,size=1\n",
            "line\tid=0,file=0,line=1,span=0\n",
            "line\tid=1,file=0,line=2,span=1\n",
        );
        assert!(
            session
                .nes_load_symbols(
                    "banked.nes",
                    &rom[..16],
                    |name, _| Ok(match name {
                        "banked.nes.0.nl" => Some(b"$8000#BankZero#".to_vec()),
                        "banked.nes.1.nl" => Some(b"$8000#BankOne#".to_vec()),
                        "banked.dbg" => Some(dbg.as_bytes().to_vec()),
                        _ => None,
                    }),
                    |_, _, _| Ok(".db $FF\nnop\n".into()),
                )
                .is_empty()
        );
        let symbols = session.nes_symbols().unwrap();
        assert!(symbols.lookup("BankZero").next().is_some());
        assert!(symbols.lookup("BankOne").next().is_some());
        assert_mapped_symbol(&session, "BankZero", 1, 0);

        let id = session
            .nes_breakpoint(
                NesBreak::Memory {
                    space: NesMemory::CpuBus,
                    range: 0xc005..=0xc005,
                    access: NesAccess::Execute,
                },
                None,
            )
            .unwrap();
        run_until_rule(&mut session, id);
        let before = session.state_hash().unwrap();
        assert_mapped_symbol(&session, "BankOne", 2, 0x4000);
        assert_eq!(session.state_hash().unwrap(), before);
    }

    fn assert_mapped_symbol(session: &NesSession, expected: &str, line: u32, offset: usize) {
        let view = session.system().nes_debug_view();
        assert_eq!(view.memory_len(NesMemory::PrgRom), 0x1_0000);
        assert_eq!(
            view.cpu_storage(0x8000, false),
            Some((NesMemory::PrgRom, offset))
        );
        assert_eq!(view.cpu_storage(0x8000, true), None);
        assert_eq!(
            view.peek(NesMemory::PrgRom, offset),
            view.peek(NesMemory::CpuBus, 0x8000)
        );
        assert_eq!(view.peek(NesMemory::PrgRom, 0xc000), Some(0xa9));
        assert_eq!(view.peek(NesMemory::PrgRom, 0x1_0000), None);
        let row = session.nes_disassemble(0x8000).unwrap();
        assert_eq!(row.label.as_ref().map(|(name, _)| &**name), Some(expected));
        assert!(matches!(
            session.nes_source_view(0x8000, false),
            Some(SourceView::Excerpt { current_line, .. }) if current_line == line
        ));
    }

    #[test]
    fn nes_symbol_views_preserve_pending_irqs_and_ppu_latches() {
        // Set the scroll write latch and spin with IRQs masked.
        let mut session = session(&[0xa9, 0x42, 0x8d, 0x05, 0x20, 0x4c, 0x05, 0xc0]);
        for _ in 0..2 {
            session.nes_step(NesStep::Frame).unwrap();
        }
        let id = session
            .nes_breakpoint(
                NesBreak::Raster {
                    scanline: 242,
                    dot: Some(12),
                },
                None,
            )
            .unwrap();
        run_until_rule(&mut session, id);
        let before = session.nes_cpu_view();
        let cut = session.cut();
        assert!(before.ppu.raster.vblank);
        let read = |session: &NesSession, address| {
            let mut byte = [0];
            session
                .nes_peek(NesMemory::CpuBus, address, &mut byte)
                .unwrap();
            byte[0]
        };
        let status = read(&session, 0x4015);
        assert_ne!(status & 0x40, 0);
        let ppu_status = read(&session, 0x2002);
        assert_ne!(ppu_status & 0x80, 0);

        let messages = session.nes_load_symbols(
            "game.nes",
            &[],
            |name, _| {
                Ok((name == "game.mlb").then(|| b"G:2002:PPUSTATUS\nG:4015:APUSTATUS".to_vec()))
            },
            |_, _, _| Err("fixture has no source files".into()),
        );
        assert!(messages.is_empty());
        for address in [0x2002, 0x2007, 0x4015, 0x4016, 0x4017, 0xc005] {
            assert!(session.nes_disassemble(address).is_some());
            let _ = session.nes_source_view(address, true);
            let _ = session.nes_symbols_at(address).count();
        }
        assert_eq!(session.nes_cpu_view(), before);
        assert_eq!(session.cut(), cut);
        assert_eq!(read(&session, 0x4015), status);
        assert_eq!(read(&session, 0x2002), ppu_status);
        assert_eq!(before.dwarf_register(0), Some(0x42));
        assert_eq!(before.dwarf_register(5), Some(before.registers.pc));
        assert_eq!(before.dwarf_register(6), None);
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
    fn a_debugger_run_keeps_the_fields_that_end_inside_it() {
        let mut plain = program();
        let mut cuts = vec![(plain.cut(), plain.state_hash().unwrap())];
        let mut session = program();
        session.configure_rewind(1 << 20, 8).unwrap();
        for _ in 0..3 {
            plain.run_frame().unwrap();
            cuts.push((plain.cut(), plain.state_hash().unwrap()));
            let target = tick(&session);
            assert!(session.nes_debug_continue(target).unwrap().frame_cut);
        }
        assert_eq!(session.rewind_available(), 3);
        for &cut in cuts.iter().rev().skip(1) {
            session.rewind(1).unwrap();
            assert_eq!((session.cut(), session.state_hash().unwrap()), cut);
        }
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
