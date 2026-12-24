// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 CPU workspace and the shared host debugger commands.

use alloc::{boxed::Box, format, string::String, sync::Arc, vec, vec::Vec};
use top_core::{
    Inspect, TableKind, Time,
    a5200::{COLOUR_TICKS, SLOT_TICKS, debug_bus::Event, prelude::*},
};
use top_host_api::{
    A5200_INTERRUPTS, A5200InterruptProfile, AddressSpace, BeamPosition, BeamTarget, CdlConfig,
    CdlFlags, CdlSummary, DebugCpu, DebugError, FreezeEntry, GtiaRenderFrame, GtiaRenderOptions,
    GtiaView, LastWriter, ListingLine, Location, MemorySearchPage, MemorySearchRefinement,
    MemorySearchRequest, MemorySearchRevision, MemorySearchSummary, MutationOrigin, PokeyMix,
    PokeyView, Probe, ProfilerView, Register, RegisterPoke, Rule, RuleHit, RuleId, RuleStatus,
    RuleTrigger, SourceId, StepUnit, TraceConfig, TraceCpuMask, TraceLogView, TranscriptView,
};
use top_probe::{
    expression::a5200::{A5200Expression, ExpressionContext},
    mos6502,
};

use super::{
    A5200Inspect, A5200Session, A5200SharedObserver,
    memory::{self, BIOS, DRAM, ROM},
    rules::{ArmedRule, Goal, PendingStep},
};

use crate::debug::{
    a2600_cdl::Cdl,
    a2600_collect::{Collected, Collector},
    memory_search::Search,
    mutation::{EntryKind, mos_register},
};

const SALLY_MASK: TraceCpuMask = TraceCpuMask::from_bits(0x10);

pub(super) const BUS: AddressSpace = AddressSpace(0);
pub(super) const SALLY: SourceId = SourceId(0);
const CPUS: &[DebugCpu] = &[DebugCpu {
    source: SALLY,
    name: "SALLY",
    address_digits: 4,
    space: BUS,
    ram_start: 0,
}];

fn new_inspect() -> A5200Inspect {
    Inspect::trace(A5200SharedObserver::default(), TableKind::Exact)
}

impl A5200Session {
    /// Explicit debugger entry, ending any active claim. Read-only access
    /// through `CoreSession::probe` never ends a claim implicitly.
    ///
    /// # Errors
    /// Refuses while run-ahead or an ordinary movie playback is active.
    pub fn open_debugger(&mut self) -> Result<&mut dyn Probe, DebugError> {
        if self.staging.ahead.is_some()
            || self.staging.playback.is_some()
                && self.active_integrity_claim() != Some(crate::IntegrityClaim::Verify)
        {
            return Err(DebugError::Refused);
        }
        if self.active_integrity_claim().is_some() {
            self.leave_integrity_claim();
        }
        Ok(self)
    }

    /// Retained physical events in the current field, if collecting with `inspect`.
    #[must_use]
    pub fn a5200_events(&self) -> &[Event] {
        self.staging
            .inspect
            .as_ref()
            .map_or(&[], |inspect| &inspect.obs.events)
    }

    pub(super) fn admit_debug(&self) -> Result<(), DebugError> {
        if self.integrity_gate.forced
            || self.staging.ahead.is_some()
            || self.staging.playback.is_some()
        {
            return Err(DebugError::Refused);
        }
        Ok(())
    }

    pub(super) fn debugger(&mut self) -> &mut A5200Inspect {
        self.staging.inspect.get_or_insert_with(new_inspect)
    }

    fn install_rule(&mut self, mut rule: Rule, old: Option<RuleId>) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        let rule = match self.bind_source(&mut rule)? {
            Some(code) => ArmedRule::at(rule, code)?,
            None => ArmedRule::new(rule)?,
        };
        if let Some(old) = old {
            let inspect = self.debugger();
            if inspect.obs.rules.remove(&old).is_none() {
                return Err(DebugError::UnknownRule);
            }
            inspect.obs.statuses.remove(&old);
        }
        Ok(self.arm(rule))
    }

    pub(super) fn arm(&mut self, rule: ArmedRule) -> RuleId {
        let id = self.new_debug_id();
        self.debugger().obs.rules.insert(id, rule);
        id
    }

    /// Forget the breakpoints and the source step bound to a replaced table.
    pub(super) fn drop_symbol_rules(&mut self) {
        let Some(inspect) = &mut self.staging.inspect else {
            return;
        };
        let obs = &mut inspect.obs;
        obs.rules.retain(|_, rule| !rule.uses_symbols());
        let rules = &obs.rules;
        obs.statuses.retain(|id, _| rules.contains_key(id));
        if obs
            .step
            .is_some_and(|step| matches!(step.goal, Goal::Source { .. }))
        {
            obs.step = None;
        }
        obs.symbols = Arc::default();
        self.detach_idle_observer();
    }

    pub(super) fn debug_location(&self, pc: u16) -> Location {
        let bytes = self.instruction_bytes(pc);
        let len = mos6502::instruction_len(bytes[0]);
        Location {
            pc: u32::from(pc),
            bytes: bytes[..len].to_vec(),
            complete: true,
            label: self.name_at(pc).or_else(|| self.bank_label(pc)),
        }
    }

    fn bank_label(&self, pc: u16) -> Option<(String, u32)> {
        let window = self.system.a5200_window(pc)?;
        Some((
            format!("Bank {} · ROM ${:05X}", window.bank, window.offset),
            0,
        ))
    }

    fn instruction_bytes(&self, pc: u16) -> [u8; 3] {
        [pc, pc.wrapping_add(1), pc.wrapping_add(2)].map(|at| self.system.a5200_peek(at))
    }

    fn step_goal(&self, unit: StepUnit) -> Result<Goal, DebugError> {
        let registers = self.system.a5200_registers();
        match unit {
            StepUnit::Instruction { master: SALLY } => Ok(Goal::Instruction),
            StepUnit::Over { master: SALLY } => {
                let opcode = self.system.a5200_peek(registers.pc);
                if self.system.a5200_between_instructions()
                    && mos6502::flow(opcode) == mos6502::Flow::Call
                {
                    Ok(Goal::AtPc {
                        pc: registers.pc.wrapping_add(3),
                        stack: Some(registers.s.into()),
                    })
                } else {
                    Ok(Goal::Instruction)
                }
            }
            StepUnit::Out { master: SALLY } => Ok(Goal::Out { stack: registers.s }),
            StepUnit::RunTo { master: SALLY, pc } => {
                let pc = u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)?;
                Ok(Goal::AtPc { pc, stack: None })
            }
            // Without a line to leave, a source step is one instruction.
            StepUnit::Source { master: SALLY } => Ok(self
                .line_key(registers.pc)
                .map_or(Goal::Instruction, |line| Goal::Source { line })),
            StepUnit::Line => Ok(Goal::Line),
            StepUnit::Field => {
                let edge = self
                    .staging
                    .partial
                    .map(|(field, _)| field)
                    .or_else(|| self.system.a5200_predict_field())
                    .ok_or(DebugError::Unavailable)?
                    .target
                    .edge;
                Ok(Goal::Timing(Time::md(edge)))
            }
            StepUnit::Beam(BeamTarget::Wsync) => Ok(Goal::Wsync),
            StepUnit::Beam(BeamTarget::Position { line, clock }) if line < 262 && clock < 228 => {
                Ok(Goal::Beam { line, clock })
            }
            _ => Err(DebugError::Unsupported),
        }
    }
}

impl Probe for A5200Session {
    fn a5200_faults_tracking(&self) -> Option<bool> {
        Some(
            self.staging
                .inspect
                .as_ref()
                .is_some_and(|inspect| inspect.obs.faults.is_some()),
        )
    }

    fn set_a5200_faults(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        if enabled && self.a5200_faults_tracking() == Some(false) {
            let cold = !self.integrity_gate.is_tainted(self.system.cut().edge);
            let ranges = self.system.a5200_bank_write_ranges().collect();
            let single_line = self.system.a5200_antic_memory_layout().single_line;
            self.debugger().obs.faults = Some(Box::new(super::faults::Capture::new(
                cold,
                ranges,
                single_line,
            )));
        } else if !enabled && let Some(inspect) = &mut self.staging.inspect {
            inspect.obs.faults = None;
            self.detach_idle_observer();
        }
        Ok(())
    }

    fn a5200_faults_view(&self) -> Result<top_host_api::GuestFaultsView, DebugError> {
        self.admit_debug()?;
        self.staging
            .inspect
            .as_ref()
            .and_then(|inspect| inspect.obs.faults.as_deref())
            .map(super::faults::Capture::view)
            .ok_or(DebugError::Unavailable)
    }

    fn clear_a5200_faults(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        let faults = self
            .staging
            .inspect
            .as_mut()
            .and_then(|inspect| inspect.obs.faults.as_deref_mut())
            .ok_or(DebugError::Unavailable)?;
        faults.clear();
        Ok(())
    }

    fn a5200_video_tracking(&self) -> Option<bool> {
        Some(
            self.staging
                .inspect
                .as_ref()
                .is_some_and(|inspect| inspect.obs.video.is_some()),
        )
    }

    fn set_a5200_video_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        if enabled {
            self.debugger()
                .obs
                .video
                .get_or_insert_with(Default::default);
        } else if let Some(inspect) = &mut self.staging.inspect {
            inspect.obs.video = None;
            self.detach_idle_observer();
        }
        Ok(())
    }

    fn a5200_display_list(&self) -> Result<top_host_api::A5200DisplayListView, DebugError> {
        self.admit_debug()?;
        Ok(self.display_list_view())
    }

    fn a5200_dma(&self) -> Result<top_host_api::A5200DmaView, DebugError> {
        self.admit_debug()?;
        Ok(self.dma_view())
    }

    fn cpus(&self) -> &[DebugCpu] {
        CPUS
    }
    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(SALLY, "SALLY")]
    }
    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        memory::SPACES
    }
    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        self.memory_len_at(space).map(|len| len as u64)
    }
    fn editable_spaces(&self) -> Vec<AddressSpace> {
        vec![DRAM]
    }

    fn io_space(&self, master: SourceId) -> Option<AddressSpace> {
        (master == SALLY).then_some(BUS)
    }
    fn io_address_mask(&self, _: SourceId) -> u64 {
        0xffff
    }
    fn supports_navigation(&self, master: SourceId) -> bool {
        master == SALLY
    }
    fn supports_conditional_access(&self, master: SourceId) -> bool {
        master == SALLY
    }
    fn steps_fields(&self) -> bool {
        true
    }

    fn interrupt_breaks(&self, master: SourceId) -> &'static [(&'static str, RuleTrigger)] {
        if master == SALLY {
            A5200_INTERRUPTS
        } else {
            &[]
        }
    }

    fn beam(&self) -> Option<BeamPosition> {
        let position = self.system.a5200_position();
        Some(BeamPosition {
            frame: position.frame,
            line: position.scanline,
            clock: u16::from(position.cycle) * 2
                + u16::from(self.cut().edge % SLOT_TICKS >= COLOUR_TICKS),
            held: self.system.a5200_wsync(),
        })
    }

    fn evaluate_expression(&self, master: SourceId, text: &str) -> Result<i64, DebugError> {
        self.admit_debug()?;
        if master != SALLY {
            return Err(DebugError::InvalidTarget);
        }
        let expression =
            A5200Expression::compile(text).map_err(|error| DebugError::InvalidCondition {
                offset: error.offset,
            })?;
        let r = self.system.a5200_registers();
        expression
            .evaluate(ExpressionContext {
                registers: [
                    r.pc,
                    r.a.into(),
                    r.x.into(),
                    r.y.into(),
                    r.s.into(),
                    r.p.into(),
                ],
                position: self.system.a5200_position(),
                peek: &|address| self.system.a5200_peek(address),
                tick: self.cut().edge,
                address: None,
                value: None,
            })
            .map_err(|_| DebugError::Unavailable)
    }

    fn evaluate_address(&self, space: AddressSpace, text: &str) -> Result<u64, DebugError> {
        let limit = self.memory_len(space).ok_or(DebugError::InvalidTarget)?;
        u64::try_from(self.evaluate_expression(SALLY, text)?)
            .ok()
            .filter(|value| *value < limit)
            .ok_or(DebugError::InvalidTarget)
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.install_rule(rule, None)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.install_rule(rule, Some(id))
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.admit_debug()?;
        let Some(inspect) = &mut self.staging.inspect else {
            return Err(DebugError::UnknownRule);
        };
        if inspect.obs.step.is_some_and(|step| step.id == id) {
            inspect.obs.step = None;
        } else if inspect.obs.rules.remove(&id).is_some() {
            inspect.obs.statuses.remove(&id);
        } else {
            return Err(DebugError::UnknownRule);
        }
        self.detach_idle_observer();
        Ok(())
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.staging
            .inspect
            .as_ref()
            .map_or_else(Vec::new, |inspect| {
                inspect
                    .obs
                    .rules
                    .iter()
                    .map(|(&id, rule)| (id, rule.original.clone()))
                    .collect()
            })
    }

    fn rule_status(&self, id: RuleId) -> Option<RuleStatus> {
        let observer = &self.staging.inspect.as_ref()?.obs;
        observer
            .rules
            .contains_key(&id)
            .then(|| observer.statuses.get(&id).copied().unwrap_or_default())
    }

    fn rule_hits(&self) -> Vec<RuleHit> {
        self.staging
            .inspect
            .as_ref()
            .map_or_else(Vec::new, |inspect| {
                inspect.obs.hits.iter().copied().collect()
            })
    }

    /// A held freeze counts because it changes the machine. A memory search does
    /// not, because it only reads.
    fn armed(&self) -> bool {
        self.staging
            .inspect
            .as_ref()
            .is_some_and(|inspect| inspect.obs.stopping())
            || !self.frozen_dram().is_empty()
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        let goal = self.step_goal(unit)?;
        let start = self.cut();
        let id = self.new_debug_id();
        let symbols = Arc::clone(&self.staging.symbols);
        self.debugger().obs.symbols = symbols;
        self.debugger().obs.step = Some(PendingStep {
            id,
            unit,
            goal,
            start,
            fields: 0,
        });
        Ok(id)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.admit_debug()?;
        if let Some(inspect) = &mut self.staging.inspect {
            inspect.obs.step = None;
        }
        self.detach_idle_observer();
        Ok(self.cut())
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.peek_memory(space, address, out)
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        self.admit_debug()?;
        if master != SALLY {
            return Err(DebugError::InvalidTarget);
        }
        let r = self.system.a5200_registers();
        Ok([
            ("PC", 16, r.pc.into()),
            ("A", 8, r.a.into()),
            ("X", 8, r.x.into()),
            ("Y", 8, r.y.into()),
            ("S", 8, r.s.into()),
            ("P", 8, r.p.into()),
        ]
        .into_iter()
        .map(|(name, bits, value)| Register { name, bits, value })
        .collect())
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        self.admit_debug()?;
        if master != SALLY {
            return Err(DebugError::InvalidTarget);
        }
        Ok(self.debug_location(self.system.a5200_registers().pc))
    }

    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        self.admit_debug()?;
        if master != SALLY {
            return Err(DebugError::InvalidTarget);
        }
        let mut pc = u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)?;
        (0..rows)
            .map(|_| {
                let bytes = self.instruction_bytes(pc);
                let row = mos6502::decode(pc, &bytes).ok_or(DebugError::Unavailable)?;
                let line = ListingLine {
                    pc: u32::from(pc),
                    bytes: row.bytes.to_vec(),
                    label: self.name_at(pc).or_else(|| self.bank_label(pc)),
                    text: row.marked_text(),
                    target: row.target.and_then(|target| self.name_at(target)),
                };
                pc = pc.wrapping_add(u16::try_from(row.bytes.len()).unwrap_or_default());
                Ok(line)
            })
            .collect()
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        self.admit_debug().ok()?;
        if master != SALLY {
            return None;
        }
        mos6502::decode(u16::try_from(pc).ok()?, bytes).map(|row| row.marked_text())
    }

    fn supports_labels(&self, master: SourceId) -> bool {
        master == SALLY && !self.staging.symbols.is_empty()
    }

    fn break_at_label(&mut self, name: &str) -> Result<RuleId, DebugError> {
        self.break_at_name(name)
    }

    fn symbol_at(&self, master: SourceId, pc: u32, bank: Option<u16>) -> Option<(String, u32)> {
        (master == SALLY)
            .then(|| u16::try_from(pc).ok())
            .flatten()
            .and_then(|pc| self.name_in_bank(pc, bank))
    }

    fn space_symbol(&self, space: AddressSpace, offset: u64) -> Option<(String, u32)> {
        (space == BUS)
            .then(|| u16::try_from(offset).ok())
            .flatten()
            .and_then(|at| self.name_at(at))
    }

    fn source_view(
        &self,
        master: SourceId,
        pc: Option<u32>,
        interleaved: bool,
    ) -> Option<top_host_api::SourceView> {
        if master != SALLY || self.admit_debug().is_err() {
            return None;
        }
        self.source_excerpt(pc, interleaved)
    }

    fn gtia_supported(&self) -> bool {
        true
    }
    fn gtia_view(&self) -> Result<GtiaView, DebugError> {
        self.gtia_snapshot()
    }
    fn gtia_render(&self) -> Option<GtiaRenderOptions> {
        Some(self.gtia_render_options())
    }
    fn set_gtia_render(&mut self, options: GtiaRenderOptions) -> Result<(), DebugError> {
        self.set_gtia_render_options(options)
    }
    fn gtia_render_frame(&self) -> Result<GtiaRenderFrame, DebugError> {
        self.gtia_frame()
    }
    fn pokey_supported(&self) -> bool {
        true
    }
    fn pokey_view(&self) -> Result<PokeyView, DebugError> {
        self.pokey_snapshot()
    }
    fn set_pokey_mix(&mut self, mix: PokeyMix) -> Result<(), DebugError> {
        self.set_pokey_presentation(mix)
    }

    fn field(&self) -> Option<top_host_api::Field<'_>> {
        self.native_field()
    }

    fn write(
        &mut self,
        space: AddressSpace,
        address: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError> {
        self.admit_mutation()?;
        let [high, low] = u16::try_from(value)
            .map_err(|_| DebugError::InvalidTarget)?
            .to_be_bytes();
        let bytes: &[u8] = match lanes {
            1 => &[low],
            2 => &[high],
            3 => &[high, low],
            _ => return Err(DebugError::InvalidTarget),
        };
        self.write_bytes(space, address, bytes, at)
    }

    fn write_bytes(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        self.admit_mutation()?;
        let cut = self.cut();
        if at.domain != cut.domain || at.edge > cut.edge {
            return Err(DebugError::InvalidTarget);
        }
        if at.edge < cut.edge {
            return Err(DebugError::Refused);
        }
        self.mutate_ram(space, address, bytes, MutationOrigin::GdbWrite)
    }

    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.mutate_ram(space, address, bytes, MutationOrigin::UserEdit)
    }

    fn poke_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        self.admit_mutation()?;
        let plan = pokes
            .iter()
            .map(|poke| {
                if poke.master != SALLY {
                    return Err(DebugError::InvalidTarget);
                }
                Ok((
                    mos_register(poke.name)?,
                    u32::try_from(poke.value).map_err(|_| DebugError::InvalidTarget)?,
                ))
            })
            .collect::<Result<Vec<_>, DebugError>>()?;
        self.mutate_registers(&plan, EntryKind::Normal)
    }

    fn mutation_transcript(&self) -> Option<TranscriptView> {
        self.admit_debug().ok().map(|()| self.memory_edit_history())
    }

    fn undo_mutation(&mut self) -> Result<(), DebugError> {
        self.reverse_memory_edit(true)
    }

    fn redo_mutation(&mut self) -> Result<(), DebugError> {
        self.reverse_memory_edit(false)
    }

    fn add_freeze(
        &mut self,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        self.freeze_dram(space, address, len)
    }

    fn remove_freeze(&mut self, id: u64) -> Result<(), DebugError> {
        self.unfreeze_dram(id)
    }

    fn freezes(&self) -> Vec<FreezeEntry> {
        self.frozen_dram().to_vec()
    }

    fn clear_freezes(&mut self) -> Result<(), DebugError> {
        self.admit_mutation()?;
        self.staging.memory.clear_freezes();
        Ok(())
    }

    fn memory_search_start(
        &mut self,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_debug()?;
        if request.space != DRAM {
            return Err(DebugError::InvalidTarget);
        }
        let search = Search::start(request, self.cut(), self.system.a5200_dram())?;
        let summary = search.summary();
        self.staging.memory.search = Some(Box::new(search));
        Ok(summary)
    }

    fn memory_search_refine(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_debug()?;
        let cut = self.cut();
        self.staging
            .memory
            .search
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .refine(refinement, cut, self.system.a5200_dram())
    }

    fn memory_search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.admit_debug()?;
        self.staging
            .memory
            .search
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .page(offset, limit)
    }

    fn memory_search_clear(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.staging.memory.search = None;
        Ok(())
    }

    fn freeze_memory_search_result(
        &mut self,
        revision: &MemorySearchRevision,
        address: u64,
    ) -> Result<u64, DebugError> {
        self.admit_mutation()?;
        let search = self
            .staging
            .memory
            .search
            .as_ref()
            .ok_or(DebugError::Unavailable)?;
        let len = search.verify_freeze(revision, self.cut(), address, self.system.a5200_dram())?;
        self.freeze_dram(DRAM, address, len)
    }

    fn last_writer_tracking(&self) -> Option<bool> {
        Some(self.staging.memory.tracking())
    }

    fn set_last_writer_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        let cut = self.cut();
        let staging = &mut *self.staging;
        if enabled || staging.inspect.is_some() {
            let inspect = staging.inspect.get_or_insert_with(new_inspect);
            staging
                .memory
                .set_tracking(&mut inspect.obs.memory, cut, enabled);
        }
        self.detach_idle_observer();
        Ok(())
    }

    fn last_writer_storage(
        &self,
        space: AddressSpace,
        address: u64,
    ) -> Option<(AddressSpace, u64)> {
        memory::writer_storage(space, address)
    }

    fn last_writer(&self, space: AddressSpace, address: u64) -> Result<LastWriter, DebugError> {
        self.admit_debug()?;
        self.staging.memory.writer(space, address)
    }

    fn trace_cpus(&self) -> TraceCpuMask {
        SALLY_MASK
    }

    fn trace_config(&self) -> Option<TraceConfig> {
        self.staging.memory.collected.trace_config()
    }

    fn set_trace_logging(&mut self, config: Option<TraceConfig>) -> Result<(), DebugError> {
        self.admit_trace()?;
        if config.is_some_and(|config| !config.is_valid_for(SALLY_MASK)) {
            return Err(DebugError::InvalidTarget);
        }
        let staging = &mut *self.staging;
        if config.is_some() || staging.inspect.is_some() {
            let inspect = staging.inspect.get_or_insert_with(new_inspect);
            staging.memory.collected.set_trace(
                &mut inspect.obs.memory.collector,
                config,
                SALLY_MASK,
            )?;
        }
        self.detach_idle_observer();
        Ok(())
    }

    fn trace_log(&self) -> Result<TraceLogView, DebugError> {
        self.admit_trace()?;
        Ok(self.staging.memory.collected.trace_view())
    }

    fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        self.admit_trace()?;
        self.staging.memory.collected.clear_trace()
    }

    fn cdl_config(&self) -> Option<CdlConfig> {
        self.cdl().map(Cdl::config)
    }

    fn set_cdl_logging(&mut self, config: Option<CdlConfig>) -> Result<(), DebugError> {
        self.admit_debug()?;
        if config.is_some_and(|config| config.cpus != SALLY_MASK) {
            return Err(DebugError::InvalidTarget);
        }
        let lengths = [
            self.system.a5200_dram().len(),
            self.system.a5200_rom().len(),
            self.system.a5200_bios().len(),
        ];
        let staging = &mut *self.staging;
        if config.is_some() || staging.inspect.is_some() {
            let inspect = staging.inspect.get_or_insert_with(new_inspect);
            staging.memory.collected.configure_cdl(
                &mut inspect.obs.memory.collector,
                config,
                SALLY_MASK,
                |config, epoch| Cdl::with_spaces(config, [DRAM, ROM, BIOS], lengths, epoch),
            )?;
        }
        self.detach_idle_observer();
        Ok(())
    }

    fn cdl_read(
        &self,
        space: AddressSpace,
        address: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        self.admit_debug()?;
        self.cdl()
            .ok_or(DebugError::Unavailable)?
            .read(space, address, len)
    }

    fn cdl_summary(&self) -> Result<CdlSummary, DebugError> {
        self.admit_debug()?;
        Ok(self.cdl().map_or_else(CdlSummary::default, Cdl::summary))
    }

    fn cdl_export_source(&self) -> Result<String, DebugError> {
        self.export_cart_source(top_probe::a5200::export::Dialect::Ca65)
    }

    fn a5200_cdl_export_mads(&self) -> Result<String, DebugError> {
        self.export_cart_source(top_probe::a5200::export::Dialect::Mads)
    }

    fn clear_cdl(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        let staging = &mut *self.staging;
        let inspect = staging.inspect.as_mut().ok_or(DebugError::Unavailable)?;
        staging
            .memory
            .collected
            .clear_cdl(&mut inspect.obs.memory.collector)
    }

    fn profiler_enabled(&self) -> Option<bool> {
        Some(self.staging.memory.collected.profiler_enabled())
    }

    fn set_profiler(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        let staging = &mut *self.staging;
        if enabled || staging.inspect.is_some() {
            let inspect = staging.inspect.get_or_insert_with(new_inspect);
            staging
                .memory
                .collected
                .set_profiler(&mut inspect.obs.memory.collector, enabled);
        }
        self.detach_idle_observer();
        Ok(())
    }

    fn profiler_view(&self) -> Result<ProfilerView, DebugError> {
        self.admit_debug()?;
        let view = self.staging.memory.collected.profiler_view()?;
        Ok(ProfilerView {
            epoch: view.epoch,
            through: view.through,
            gaps: view.gaps,
            tick_label: "",
            cpus: vec![(SALLY, view.m6507)],
        })
    }

    fn a5200_interrupt_profile(&self) -> Result<Vec<A5200InterruptProfile>, DebugError> {
        self.admit_debug()?;
        self.staging.memory.collected.interrupt_profile()
    }

    fn clear_profiler(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        let staging = &mut *self.staging;
        let inspect = staging.inspect.as_mut().ok_or(DebugError::Unavailable)?;
        staging
            .memory
            .collected
            .clear_profiler(&mut inspect.obs.memory.collector)
    }
}

impl A5200Session {
    fn admit_trace(&self) -> Result<(), DebugError> {
        if self.active_integrity_claim() == Some(crate::IntegrityClaim::Verify) {
            return Ok(());
        }
        self.admit_debug()
    }

    fn export_cart_source(
        &self,
        dialect: top_probe::a5200::export::Dialect,
    ) -> Result<String, DebugError> {
        let cart = self.system.a5200_cartridge();
        let flags = self.cdl_read(ROM, 0, cart.rom().len())?;
        top_probe::a5200::export::export_source(cart, &flags, self.symbols(), dialect)
            .map_err(|_| DebugError::InvalidTarget)
    }

    fn cdl(&self) -> Option<&Cdl> {
        let collector: &Collector = self
            .staging
            .inspect
            .as_ref()?
            .obs
            .memory
            .collector
            .as_deref()?;
        Collected::cdl(Some(collector))
    }

    fn new_debug_id(&mut self) -> RuleId {
        self.staging.debug_serial += 1;
        self.staging.debug_serial
    }

    pub(super) fn detach_idle_observer(&mut self) {
        if let Some(inspect) = &mut self.staging.inspect
            && !inspect.obs.collect
            && !inspect.obs.memory.enabled()
            && inspect.obs.video.is_none()
            && inspect.obs.faults.is_none()
            && inspect.obs.stop_address.is_none()
            && inspect.obs.rules.is_empty()
            && inspect.obs.step.is_none()
            && inspect.obs.render.is_none()
            && inspect.obs.monitor.is_none()
        {
            self.staging.inspect = None;
        }
    }
}

pub(super) fn project_stop(
    system: &top_core::System<top_core::a5200::A5200>,
    cut: Time,
    stop: &top_core::StopRequest<top_host_api::StopDetail>,
) -> top_host_api::DebugStop {
    use top_host_api::{CpuAccess, CpuActivity};
    let interrupt_accepted = matches!(stop.site, top_core::StopSite::HandlerEntry { .. });
    let activity = if !stop.pending && stop.at.edge + 1 == cut.edge {
        system.a5200_cpu_access().map(|(address, kind)| CpuAccess {
            address: u32::from(address),
            kind,
            pending: true,
        })
    } else {
        None
    };
    top_host_api::DebugStop {
        source: SALLY,
        at: stop.at,
        occurrence: stop.occurrence,
        rule_id: stop.rule_id,
        pending: stop.pending,
        detail: stop.reason,
        location: None,
        activity: (activity.is_some() || interrupt_accepted).then_some(CpuActivity {
            access: activity,
            address_registers: Vec::new(),
            exception_vector: None,
            interrupt_accepted,
        }),
    }
}
