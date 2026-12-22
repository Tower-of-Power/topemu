// SPDX-License-Identifier: MPL-2.0
//! Native debugger at the PC-FX session boundary. All rules, observations and
//! edit history live here. The board remains the authority for exclusive cuts.

use alloc::{boxed::Box, string::String, vec::Vec};
use top_core::{
    Inspect, Slot, System, TableKind, Time,
    pcfx::{PCFX_CPU_MASTER, Pcfx, PcfxBusState, PcfxMachine, PcfxProbeContext, PcfxSpace},
};
use top_host_api::{
    AddressSpace, AppliedWrite, CdlConfig, CdlFlags, CdlSummary, DebugCpu, DebugError, DebugStop,
    FreezeEntry, GuestFaultsView, LastWriter, ListingLine, Location, MemorySearchPage,
    MemorySearchRefinement, MemorySearchRequest, MemorySearchRevision, MemorySearchSummary, Probe,
    ProfilerView, Register, RegisterPoke, Rule, RuleHit, RuleHitCategory, RuleId, RuleSelector,
    RuleStatus, SourceId, SourceView, StepUnit, StopDetail, StopReason, TraceConfig, TraceCpuMask,
    TraceLogView, TranscriptView, WriterOrigin,
    pcfx_timing::{PcfxBusReceipt, PcfxTimingView},
};
use top_probe::{
    expression::{Context, pcfx::PcfxExpressionContext},
    listing::v810,
};

use crate::{
    PhysicalCdlSpace, PhysicalMemorySearch, PhysicalWriters,
    debug::{
        mutation::MutationLog,
        pcfx::{
            InstalledRule, MAX_HITS, MAX_RULES, Match, PcfxInspect, PcfxObserver, STEP_FIELD_LIMIT,
            Step, WriteEffect,
            capture::{Capture, V810_MASK},
            compile,
        },
    },
    system::{cd_outcome, stopped},
};

use super::{PcfxSession, present};

mod aurora;
mod memory;
mod symbols;
mod video;

pub const PCFX_V810: SourceId = SourceId(PCFX_CPU_MASTER as u32);
pub const PCFX_DRAM: AddressSpace = AddressSpace(0);
pub const PCFX_INTERNAL_BACKUP: AddressSpace = AddressSpace(1);
pub const PCFX_FXBMP: AddressSpace = AddressSpace(2);
pub const PCFX_MEMORY: AddressSpace = AddressSpace(3);
pub const PCFX_IO: AddressSpace = AddressSpace(4);
pub const PCFX_BIOS: AddressSpace = AddressSpace(5);

const CPUS: [DebugCpu; 1] = [DebugCpu {
    source: PCFX_V810,
    name: "V810",
    address_digits: 8,
    space: PCFX_MEMORY,
    ram_start: 0,
}];
const ADDRESS_BYTES: u64 = u32::MAX as u64 + 1;
const SPACES: [(AddressSpace, &str); 6] = [
    (PCFX_MEMORY, "V810 memory"),
    (PCFX_IO, "V810 I/O"),
    (PCFX_DRAM, "Main RAM"),
    (PCFX_BIOS, "BIOS"),
    (PCFX_INTERNAL_BACKUP, "Internal backup RAM"),
    (PCFX_FXBMP, "FX-BMP"),
];

pub(super) struct PcfxDebug {
    exec: PcfxInspect,
    slots: Option<(Slot<PcfxMachine>, Slot<PcfxMachine>)>,
    next_id: u64,
    pending_hits: Vec<RuleHit>,
    writers: Option<PhysicalWriters>,
    search: Option<PhysicalMemorySearch>,
    freezes: Vec<FreezeEntry>,
    journal: MutationLog,
    epoch: u64,
    events_epoch: u64,
}

impl PcfxDebug {
    fn new() -> Self {
        Self {
            exec: Inspect::trace(PcfxObserver::default(), TableKind::Exact),
            slots: None,
            next_id: 1,
            pending_hits: Vec::new(),
            writers: None,
            search: None,
            freezes: Vec::new(),
            journal: MutationLog::default(),
            epoch: 0,
            events_epoch: 0,
        }
    }

    fn allocate(&mut self) -> Result<u64, DebugError> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(DebugError::QueueFull)?;
        Ok(id)
    }

    fn remove(&mut self, id: RuleId) {
        self.exec.obs.remove(id);
        self.exec.invalidate_rule::<Match>(id);
        self.pending_hits.retain(|hit| hit.rule_id != id);
    }

    fn cancel_step(&mut self) {
        if let Some(step) = self.exec.obs.step() {
            self.remove(step.id);
        }
    }

    fn collecting(&self) -> bool {
        self.exec.obs.stopping()
            || self.exec.obs.capture.active()
            || self.exec.obs.events.is_some()
            || self.writers.is_some()
            || self.exec.obs.active_rules().next().is_some()
    }

    fn advance_writers(&mut self, cut: Time) {
        let Some(writers) = &mut self.writers else {
            return;
        };
        for effect in self.exec.obs.writes.drain(..) {
            match effect {
                WriteEffect::Write(write) if write.at.edge < cut.edge => {
                    let Some(pc) = write.pc else { continue };
                    let bytes = write.value.to_le_bytes();
                    writers.record_bytes(
                        memory::address_space(write.storage),
                        u64::from(write.offset),
                        &bytes[..write.size as usize],
                        AppliedWrite {
                            origin: WriterOrigin::Instruction { pc },
                            source: PCFX_V810,
                            lanes: (1 << write.size as u8) - 1,
                            value: u64::from(write.value),
                            at: write.at,
                        },
                    );
                }
                WriteEffect::Reset(at) if at.edge < cut.edge => writers.reset(at),
                _ => {}
            }
        }
        writers.retain(cut);
    }

    fn retain(&mut self, from: Time, cut: Time) {
        self.exec.obs.capture.retain(from, cut);
        self.advance_writers(cut);
        if from != cut {
            self.pending_hits.clear();
            self.journal.mark_historical();
        }
    }
}

impl PcfxSession {
    /// Borrow the native board at the current cut for passive debugger viewers.
    #[must_use]
    pub fn pcfx_debug_system(&self) -> Option<&System<Pcfx>> {
        (!self.integrity_mode()).then_some(&self.system)
    }

    fn debug_mut(&mut self) -> &mut PcfxDebug {
        self.debug.get_or_insert_with(|| Box::new(PcfxDebug::new()))
    }

    fn debug_capture(&self) -> Option<&Capture> {
        self.debug.as_deref().map(|debug| &debug.exec.obs.capture)
    }

    fn active_capture(&self) -> Result<&Capture, DebugError> {
        self.admit_debug()?;
        self.debug_capture().ok_or(DebugError::Unavailable)
    }

    fn capture_mut(&mut self) -> Result<&mut Capture, DebugError> {
        self.admit_debug()?;
        Ok(&mut self.debug_mut().exec.obs.capture)
    }

    fn debug_label(&self, pc: u32) -> Option<(String, u32)> {
        self.symbol_at(PCFX_V810, pc, None)
    }

    pub(super) fn debugger_take_fault(&mut self) -> Option<top_host_api::guest::GuestDiagnostic> {
        self.admit_debug().ok()?;
        self.debug.as_deref_mut()?.exec.obs.capture.take_fault()
    }

    pub(super) fn debugger_has_freezes(&self) -> bool {
        self.debug
            .as_deref()
            .is_some_and(|debug| !debug.freezes.is_empty())
    }

    pub(super) fn debugger_discontinuity(&mut self) {
        let cut = self.cut();
        if let Some(debug) = self.debug.as_deref_mut() {
            debug.exec.invalidate_history();
            debug.slots = None;
            debug.exec.obs.reset_timeline();
            if let Some(capture) = debug.exec.obs.events.as_deref_mut() {
                *capture = crate::debug::pcfx_events::Capture::new(cut.edge);
                debug.events_epoch = debug.events_epoch.wrapping_add(1);
            }
            debug.pending_hits.clear();
            debug.search = None;
            debug.epoch = debug.epoch.wrapping_add(1);
            debug.journal.mark_historical();
            if let Some(writers) = &mut debug.writers {
                writers.reset(cut);
            }
        }
    }

    pub(super) fn debugger_reset_admitted(&mut self) {
        self.debugger_unrecorded_mutation();
        if let Some(debug) = self.debug.as_deref_mut() {
            debug.exec.obs.reset_rules();
        }
    }

    fn debugger_unrecorded_mutation(&mut self) {
        if let Some(debug) = self.debug.as_deref_mut() {
            debug.search = None;
            debug.pending_hits.clear();
            debug.cancel_step();
            debug.epoch = debug.epoch.wrapping_add(1);
            debug.journal.mark_historical();
        }
    }

    fn admit_debug(&self) -> Result<(), DebugError> {
        if self.integrity_mode() || self.playback.is_some() {
            return Err(DebugError::Refused);
        }
        Ok(())
    }

    fn install(&mut self, rule: Rule, old: Option<RuleId>) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        let installed = if matches!(rule.selector, RuleSelector::SourceLine { .. }) {
            cpu(rule.source)?;
            let mut rule = rule;
            let pcs = self.bind_source_line(&mut rule)?;
            let debug = self.debug_mut();
            if let Some(id) = debug.exec.obs.line_rule(&pcs, old) {
                return if old.is_none() {
                    Ok(id)
                } else {
                    Err(DebugError::InvalidTarget)
                };
            }
            InstalledRule::lines(rule, pcs)
        } else {
            InstalledRule::compile(rule)?
        };
        let debug = self.debug_mut();
        if let Some(old) = old {
            if !debug.exec.obs.rules.contains_key(&old) {
                return Err(DebugError::UnknownRule);
            }
        } else if debug.exec.obs.rules.len() == MAX_RULES {
            return Err(DebugError::QueueFull);
        }
        let id = debug.allocate()?;
        if let Some(old) = old {
            debug.remove(old);
        }
        debug.exec.obs.rules.insert(id, installed);
        Ok(id)
    }

    fn location_at(&self, pc: u32) -> Location {
        let peek = |address| self.system.pcfx_debug_byte(PcfxSpace::Fetch, address);
        if let Some(row) = v810::decode(pc, peek) {
            return Location {
                pc,
                bytes: row.bytes,
                complete: true,
                label: self.debug_label(pc),
            };
        }
        let bytes = (0..4).map_while(|i| peek(pc.wrapping_add(i))).collect();
        Location {
            pc,
            bytes,
            complete: false,
            label: self.debug_label(pc),
        }
    }

    /// Run one retained field (or the next canonical stop within it) with one
    /// rewindable observer. A/V and observer output use the same replay mark.
    pub(super) fn debugger_run(&mut self, target: Time) -> Result<Option<StopReason>, StopReason> {
        if self.integrity_mode()
            || self.playback.is_some()
            || self
                .debug
                .as_deref()
                .is_none_or(|debug| !debug.collecting())
        {
            return Ok(None);
        }
        self.open_capture();
        let from = self.cut();
        let Some(debug) = self.debug.as_deref_mut() else {
            return Ok(None);
        };
        let field = self.capture.field;
        let (video, pcm) = self.capture.sinks();
        let mut output = present::DebugOutput { video, pcm };
        debug.exec.obs.capture.begin();
        debug.exec.stopping = debug.exec.obs.stopping();
        let outcome = if debug.exec.stopping {
            let (recovery, endpoint) = debug
                .slots
                .get_or_insert_with(|| (self.system.slot(), self.system.slot()));
            Ok(self.system.run_pcfx_field_stoppable(
                &mut debug.exec,
                field,
                recovery,
                endpoint,
                &mut output,
            ))
        } else {
            // Passive collection needs one retained pass and no snapshots.
            match self
                .system
                .run_pcfx_field(&mut debug.exec, field, &mut output)
            {
                top_core::RunOutcome::Reached(cut) => Ok(top_core::RunOutcome::Reached(cut)),
                outcome => Err(outcome),
            }
        };
        self.capture.prefix = Some(output.video.prefix());
        let cut = self.cut();
        let Some(debug) = self.debug.as_deref_mut() else {
            return Ok(None);
        };
        if let Some(capture) = debug.exec.obs.events.as_deref_mut() {
            capture.finish(cut, self.system.pcfx_event_field());
        }
        debug.retain(from, cut);
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(outcome) => return cd_outcome(outcome, cut, target, 0).map(|()| None),
        };
        let mut reason = stopped(cut, target);
        match outcome {
            top_core::RunOutcome::Reached(_) => Ok(None),
            top_core::RunOutcome::Stopped { stops, .. } => {
                debug.exec.resume.replace(&stops);
                reason.step_pending = debug
                    .exec
                    .obs
                    .step()
                    .is_some_and(|step| !stops.iter().any(|stop| stop.rule_id == step.id));
                if !reason.step_pending {
                    debug.cancel_step();
                }
                for stop in &stops {
                    if stop.pending && debug.exec.obs.rules.contains_key(&stop.rule_id) {
                        let hit = RuleHit {
                            rule_id: stop.rule_id,
                            source: u16::from(PCFX_CPU_MASTER),
                            at: stop.at,
                            occurrence: stop.occurrence,
                            category: RuleHitCategory::Stop,
                        };
                        if !debug.pending_hits.contains(&hit) {
                            debug.pending_hits.push(hit);
                        }
                    }
                }
                for stop in stops {
                    let pc = stop
                        .reason
                        .instruction_pc
                        .unwrap_or_else(|| self.system.pcfx_v810().pc());
                    reason.stops.push(DebugStop {
                        source: PCFX_V810,
                        at: stop.at,
                        occurrence: stop.occurrence,
                        rule_id: stop.rule_id,
                        pending: stop.pending,
                        detail: stop.reason.detail,
                        location: Some(self.location_at(pc)),
                        activity: None,
                    });
                }
                Ok(Some(reason))
            }
            outcome => cd_outcome(outcome, cut, target, 0).map(|()| None),
        }
    }

    pub(super) fn debugger_field_end(&mut self, target: Time, report: &mut Option<StopReason>) {
        let cut = self.cut();
        let Some(debug) = self.debug.as_deref_mut() else {
            return;
        };
        let Some(step) = debug.exec.obs.step_mut().as_mut() else {
            return;
        };
        step.fields = step.fields.saturating_add(1);
        let detail = if step.unit == StepUnit::Field {
            StopDetail::Step(step.unit)
        } else if step.fields >= STEP_FIELD_LIMIT {
            StopDetail::StepLimit {
                unit: step.unit,
                fields: step.fields,
            }
        } else {
            return;
        };
        let id = step.id;
        debug.cancel_step();
        let reason = report.get_or_insert_with(|| stopped(cut, target));
        reason.step_pending = false;
        reason.stops.push(DebugStop {
            source: PCFX_V810,
            at: cut,
            occurrence: 0,
            rule_id: id,
            pending: false,
            detail,
            location: Some(self.location_at(self.system.pcfx_v810().pc())),
            activity: None,
        });
    }
}

fn cpu(master: SourceId) -> Result<(), DebugError> {
    if master != PCFX_V810 {
        return Err(DebugError::InvalidTarget);
    }
    Ok(())
}

impl Probe for PcfxSession {
    fn pcfx_audio_cd_supported(&self) -> bool {
        self.admit_debug().is_ok()
    }

    fn pcfx_audio_view(&self) -> Result<top_host_api::PcfxAudioView, DebugError> {
        self.admit_debug()?;
        let system = self.pcfx_debug_system().ok_or(DebugError::Refused)?;
        Ok(crate::debug::pcfx_audio_cd::audio(
            system,
            self.debug_capture().and_then(Capture::audio_cd_counters),
        ))
    }

    fn pcfx_cd_view(&self) -> Result<top_host_api::PcfxCdView, DebugError> {
        self.admit_debug()?;
        let system = self.pcfx_debug_system().ok_or(DebugError::Refused)?;
        Ok(crate::debug::pcfx_audio_cd::cd(
            system,
            self.debug_capture().and_then(Capture::audio_cd_counters),
        ))
    }

    fn set_pcfx_psg_mute(&mut self, muted: [bool; 6]) -> Result<(), DebugError> {
        self.admit_debug()?;
        let mut mix = self.system.pcfx_audio_mix();
        mix.psg = muted
            .into_iter()
            .enumerate()
            .fold(0, |mask, (i, muted)| mask | (u8::from(!muted) << i));
        self.system.set_pcfx_audio_mix(mix);
        Ok(())
    }

    fn set_pcfx_audio_cd_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            self.capture_mut()?.set_audio_cd_tracking(true);
        } else {
            if let Some(debug) = self.debug.as_deref_mut() {
                debug.exec.obs.capture.set_audio_cd_tracking(false);
            }
            let mut mix = self.system.pcfx_audio_mix();
            if mix.psg != top_core::pcfx::soundbox::AudioMix::ALL.psg {
                mix.psg = top_core::pcfx::soundbox::AudioMix::ALL.psg;
                self.system.set_pcfx_audio_mix(mix);
            }
        }
        Ok(())
    }

    fn pcfx_video_supported(&self) -> bool {
        self.pcfx_debug_system().is_some()
    }

    fn pcfx_video_view(
        &self,
        request: top_host_api::PcfxVideoRequest,
    ) -> Result<top_host_api::PcfxVideoView, DebugError> {
        let system = self.pcfx_debug_system().ok_or(DebugError::Refused)?;
        Ok(video::capture(system, request))
    }

    fn pcfx_aurora_supported(&self) -> bool {
        self.pcfx_debug_system()
            .is_some_and(|system| system.pcfx_aurora().is_some())
    }

    fn pcfx_aurora_view(
        &self,
        request: top_host_api::PcfxAuroraRequest,
    ) -> Result<top_host_api::PcfxAuroraView, DebugError> {
        let system = self.pcfx_debug_system().ok_or(DebugError::Refused)?;
        let recent = self
            .debug
            .as_deref()
            .and_then(|debug| debug.exec.obs.events.as_deref());
        aurora::capture(system, request, self.pcfx_events_tracking(), recent)
    }

    fn pcfx_events_tracking(&self) -> Option<bool> {
        self.admit_debug().is_ok().then(|| {
            self.debug
                .as_deref()
                .is_some_and(|debug| debug.exec.obs.events.is_some())
        })
    }

    fn set_pcfx_events(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        let cut = self.cut();
        if enabled {
            self.debug_mut()
                .exec
                .obs
                .events
                .get_or_insert_with(|| Box::new(crate::debug::pcfx_events::Capture::new(cut.edge)));
        } else if let Some(debug) = self.debug.as_deref_mut()
            && debug.exec.obs.events.take().is_some()
        {
            debug.events_epoch = debug.events_epoch.wrapping_add(1);
        }
        Ok(())
    }

    fn clear_pcfx_events(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        let cut = self.cut();
        if let Some(debug) = self.debug.as_deref_mut()
            && let Some(capture) = debug.exec.obs.events.as_deref_mut()
        {
            *capture = crate::debug::pcfx_events::Capture::new(cut.edge);
            debug.events_epoch = debug.events_epoch.wrapping_add(1);
        }
        Ok(())
    }

    fn pcfx_events_view(&self) -> Result<top_host_api::PcfxEventsView, DebugError> {
        self.admit_debug()?;
        let debug = self.debug.as_deref().ok_or(DebugError::Unsupported)?;
        debug
            .exec
            .obs
            .events
            .as_deref()
            .map(|capture| {
                capture.view(self.cut(), debug.events_epoch, self.pcfx_aurora_supported())
            })
            .ok_or(DebugError::Unsupported)
    }

    fn cpus(&self) -> &[DebugCpu] {
        &CPUS
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(PCFX_V810, "V810")]
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &SPACES[..if self.profile().fxbmp() {
            SPACES.len()
        } else {
            SPACES.len() - 1
        }]
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        match space {
            PCFX_MEMORY | PCFX_IO => Some(ADDRESS_BYTES),
            _ => self
                .debug_storage(space)
                .ok()
                .map(|bytes| bytes.len() as u64),
        }
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        memory::WRITABLE
            .into_iter()
            .filter(|&space| self.debug_storage(space).is_ok())
            .collect()
    }

    fn io_space(&self, source: SourceId) -> Option<AddressSpace> {
        (source == PCFX_V810).then_some(PCFX_IO)
    }

    fn io_address_mask(&self, source: SourceId) -> u64 {
        if source == PCFX_V810 {
            u64::from(u32::MAX)
        } else {
            0
        }
    }

    fn supports_conditional_access(&self, source: SourceId) -> bool {
        source == PCFX_V810
    }

    fn supports_navigation(&self, source: SourceId) -> bool {
        source == PCFX_V810
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        cpu(master)?;
        Ok(self.location_at(self.system.pcfx_v810().pc()))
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
        Ok(v810::listing(pc, rows, |addr| {
            self.system.pcfx_debug_byte(PcfxSpace::Fetch, addr)
        })
        .into_iter()
        .map(|row| ListingLine {
            label: self.name_at(row.pc),
            target: row.target.and_then(|target| self.name_at(target)),
            pc: row.pc,
            bytes: row.bytes,
            text: row.text,
        })
        .collect())
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        cpu(master).ok()?;
        v810::decode_bytes(pc, bytes).map(|row| row.text)
    }

    fn symbol_at(&self, master: SourceId, pc: u32, _bank: Option<u16>) -> Option<(String, u32)> {
        cpu(master).ok()?;
        self.name_at(pc)
    }

    fn space_symbol(&self, space: AddressSpace, offset: u64) -> Option<(String, u32)> {
        self.name_in_space(space, offset)
    }

    fn source_view(
        &self,
        master: SourceId,
        pc: Option<u32>,
        interleaved: bool,
    ) -> Option<SourceView> {
        self.source_excerpt(master, pc, interleaved)
    }

    fn break_at_label(&mut self, name: &str) -> Result<RuleId, DebugError> {
        self.break_at_name(name)
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        cpu(master)?;
        let cpu = self.system.pcfx_v810();
        let reg = |name, value| Register {
            name,
            value: u64::from(value),
            bits: 32,
        };
        let mut out = Vec::with_capacity(
            v810::GPRS.len() + v810::SYSTEM_REGISTERS.len() + v810::FLAGS.len() + 1,
        );
        out.push(reg("PC", cpu.pc()));
        out.extend(
            v810::GPRS
                .into_iter()
                .zip(cpu.registers())
                .map(|(name, &value)| reg(name, value)),
        );
        out.extend(
            v810::SYSTEM_REGISTERS
                .into_iter()
                .map(|(id, name)| reg(name, cpu.system_register(id))),
        );
        let psw = cpu.system_register(v810::PSW_REGISTER);
        out.extend(v810::FLAGS.into_iter().map(|(name, mask)| Register {
            name,
            value: u64::from(psw & mask != 0),
            bits: 1,
        }));
        Ok(out)
    }

    fn evaluate_expression(&self, master: SourceId, text: &str) -> Result<i64, DebugError> {
        cpu(master)?;
        let expr = compile(text)?;
        let cpu = self.system.pcfx_v810();
        expr.evaluate(&Context::Pcfx(PcfxExpressionContext {
            cpu: PcfxProbeContext {
                pc: cpu.pc(),
                registers: cpu.registers(),
                system_register: &|id| cpu.system_register(id),
                peek: &|io, addr| {
                    self.system
                        .pcfx_debug_byte(if io { PcfxSpace::Io } else { PcfxSpace::Memory }, addr)
                },
                size: None,
                value: None,
            },
            tick: self.cut().edge,
            address: None,
            status: None,
            lanes: None,
        }))
        .map_err(|_| DebugError::Unavailable)
    }

    fn evaluate_address(&self, space: AddressSpace, text: &str) -> Result<u64, DebugError> {
        let value = self.evaluate_expression(PCFX_V810, text)?;
        let limit = self.memory_len(space).ok_or(DebugError::InvalidTarget)?;
        u64::try_from(value)
            .ok()
            .filter(|&address| address < limit)
            .ok_or(DebugError::InvalidTarget)
    }

    fn field_info(&self) -> Option<top_host_api::FieldInfo> {
        self.picture.info
    }

    fn trace_cpus(&self) -> TraceCpuMask {
        V810_MASK
    }

    fn trace_config(&self) -> Option<TraceConfig> {
        self.debug_capture().and_then(Capture::trace_config)
    }

    fn set_trace_logging(&mut self, config: Option<TraceConfig>) -> Result<(), DebugError> {
        if config.is_some_and(|config| !config.is_valid_for(V810_MASK)) {
            return Err(DebugError::InvalidTarget);
        }
        let cut = self.cut();
        let capture = self.capture_mut()?;
        capture.set_trace(config);
        capture.admit_start(cut);
        Ok(())
    }

    fn trace_log(&self) -> Result<TraceLogView, DebugError> {
        self.admit_debug()?;
        Ok(self
            .debug_capture()
            .map_or_else(TraceLogView::default, Capture::trace_view))
    }

    fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        self.capture_mut()?.clear_trace()
    }

    fn cdl_config(&self) -> Option<CdlConfig> {
        self.debug_capture().and_then(Capture::cdl_config)
    }

    fn set_cdl_logging(&mut self, config: Option<CdlConfig>) -> Result<(), DebugError> {
        self.admit_debug()?;
        if config.is_some_and(|config| !config.cpus.is_valid_for(V810_MASK)) {
            return Err(DebugError::InvalidTarget);
        }
        let spaces: Vec<_> = [PCFX_DRAM, PCFX_BIOS, PCFX_INTERNAL_BACKUP, PCFX_FXBMP]
            .into_iter()
            .filter_map(|space| {
                Some(PhysicalCdlSpace {
                    space,
                    len: self.debug_storage(space).ok()?.len(),
                    writable: space != PCFX_BIOS,
                })
            })
            .collect();
        self.capture_mut()?.set_cdl(config, &spaces);
        Ok(())
    }

    fn cdl_read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        self.active_capture()?.cdl_read(space, offset, len)
    }

    fn cdl_summary(&self) -> Result<CdlSummary, DebugError> {
        self.admit_debug()?;
        Ok(self
            .debug_capture()
            .map_or_else(CdlSummary::default, Capture::cdl_summary))
    }

    fn clear_cdl(&mut self) -> Result<(), DebugError> {
        self.capture_mut()?.clear_cdl()
    }

    fn profiler_enabled(&self) -> Option<bool> {
        Some(self.debug_capture().is_some_and(Capture::profiler_enabled))
    }

    fn set_profiler(&mut self, enabled: bool) -> Result<(), DebugError> {
        let cut = self.cut();
        let capture = self.capture_mut()?;
        capture.set_profiler(enabled);
        capture.admit_start(cut);
        Ok(())
    }

    fn profiler_view(&self) -> Result<ProfilerView, DebugError> {
        let mut view = self.active_capture()?.profiler_view()?;
        for (_, cpu) in &mut view.cpus {
            for function in &mut cpu.functions {
                function.symbol = self.debug_label(function.entry.pc).map(|(mut name, _)| {
                    let mut end = name.len().min(top_host_api::MAX_PROFILE_SYMBOL_BYTES);
                    while !name.is_char_boundary(end) {
                        end -= 1;
                    }
                    name.truncate(end);
                    name
                });
            }
        }
        Ok(view)
    }

    fn clear_profiler(&mut self) -> Result<(), DebugError> {
        self.capture_mut()?.clear_profiler()
    }

    fn pcfx_timing_tracking(&self) -> Option<bool> {
        Some(self.debug_capture().is_some_and(Capture::timing_enabled))
    }

    fn set_pcfx_timing(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.capture_mut()?.set_timing(enabled);
        Ok(())
    }

    fn pcfx_timing_view(&self) -> Result<PcfxTimingView, DebugError> {
        let mut view = self.active_capture()?.timing_view()?;
        let cpu = self.system.pcfx_v810();
        (view.cache_valid_entries, view.cache_valid_subblocks) = cpu.icache_occupancy();
        view.cache_enabled = cpu.system_register(24) & 2 != 0;
        view.receipt = self
            .system
            .pcfx_bus_state()
            .and_then(|(state, grant, effect)| {
                let (beat, applied) = match state {
                    PcfxBusState::Granted(granted) => (granted.beat, false),
                    PcfxBusState::Applied(granted, _) => (granted.beat, true),
                    PcfxBusState::Request(_) => return None,
                };
                Some(PcfxBusReceipt {
                    address: beat.address,
                    grant,
                    effect,
                    applied,
                })
            });
        Ok(view)
    }

    fn clear_pcfx_timing(&mut self) -> Result<(), DebugError> {
        self.capture_mut()?.clear_timing()
    }

    fn pcfx_faults_tracking(&self) -> Option<bool> {
        Some(self.debug_capture().is_some_and(Capture::faults_enabled))
    }

    fn set_pcfx_faults(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.capture_mut()?.set_faults(enabled);
        Ok(())
    }

    fn pcfx_faults_view(&self) -> Result<GuestFaultsView, DebugError> {
        self.active_capture()?.fault_view()
    }

    fn clear_pcfx_faults(&mut self) -> Result<(), DebugError> {
        if self.pcfx_faults_tracking() != Some(true) {
            return Err(DebugError::Unavailable);
        }
        self.capture_mut()?.clear_faults();
        Ok(())
    }

    fn armed(&self) -> bool {
        !self.integrity_mode()
            && self.playback.is_none()
            && self.debug.as_deref().is_some_and(|debug| {
                debug.collecting() || debug.exec.obs.step().is_some() || !debug.freezes.is_empty()
            })
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.debug.as_deref().map_or_else(Vec::new, |debug| {
            debug
                .exec
                .obs
                .rules
                .iter()
                .map(|(&id, rule)| (id, rule.rule.clone()))
                .collect()
        })
    }

    fn rule_status(&self, id: RuleId) -> Option<RuleStatus> {
        let debug = self.debug.as_deref()?;
        let mut status = debug.exec.obs.rule_status(id)?;
        for &hit in debug.pending_hits.iter().filter(|hit| hit.rule_id == id) {
            status.matches = status.matches.saturating_add(1);
            status.actions = status.actions.saturating_add(1);
            status.disabled = debug
                .exec
                .obs
                .rules
                .get(&id)
                .is_some_and(InstalledRule::once);
            status.last = Some(hit);
        }
        Some(status)
    }

    fn rule_hits(&self) -> Vec<RuleHit> {
        let Some(debug) = self.debug.as_deref() else {
            return Vec::new();
        };
        let mut hits: Vec<_> = debug
            .exec
            .obs
            .hits()
            .chain(debug.pending_hits.iter().copied())
            .collect();
        if hits.len() > MAX_HITS {
            hits.drain(..hits.len() - MAX_HITS);
        }
        hits
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.install(rule, None)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.install(rule, Some(id))
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.admit_debug()?;
        let debug = self.debug.as_deref_mut().ok_or(DebugError::UnknownRule)?;
        if !debug.exec.obs.rules.contains_key(&id)
            && debug.exec.obs.step().is_none_or(|step| step.id != id)
        {
            return Err(DebugError::UnknownRule);
        }
        debug.remove(id);
        Ok(())
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        match unit {
            StepUnit::Instruction { master }
            | StepUnit::Over { master }
            | StepUnit::Out { master }
            | StepUnit::RunTo { master, .. } => cpu(master)?,
            StepUnit::Field => {}
            _ => return Err(DebugError::Unsupported),
        }
        if matches!(unit, StepUnit::RunTo { pc, .. } if pc & 1 != 0) {
            return Err(DebugError::InvalidTarget);
        }
        let sp = self.system.pcfx_v810().registers()[3];
        let psw = self.system.pcfx_v810().system_register(v810::PSW_REGISTER);
        let debug = self.debug_mut();
        let id = debug.allocate()?;
        debug.cancel_step();
        *debug.exec.obs.step_mut() = Some(Step::new(id, unit, sp, psw));
        Ok(id)
    }

    fn steps_fields(&self) -> bool {
        true
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.admit_debug()?;
        if let Some(debug) = self.debug.as_deref_mut() {
            debug.cancel_step();
        }
        Ok(self.cut())
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        self.debug_peek(space, address, out)
    }

    fn last_writer_tracking(&self) -> Option<bool> {
        Some(
            self.debug
                .as_deref()
                .is_some_and(|debug| debug.writers.is_some()),
        )
    }

    fn set_last_writer_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.set_pcfx_writers(enabled)
    }

    fn last_writer_storage(
        &self,
        space: AddressSpace,
        address: u64,
    ) -> Option<(AddressSpace, u64)> {
        self.writer_storage(space, address)
    }

    fn last_writer(&self, space: AddressSpace, address: u64) -> Result<LastWriter, DebugError> {
        self.debug
            .as_deref()
            .and_then(|debug| debug.writers.as_ref())
            .ok_or(DebugError::Unavailable)?
            .last_writer(space, address)
    }

    fn write(
        &mut self,
        space: AddressSpace,
        address: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError> {
        self.timed_debug_write(space, address, lanes, value, at)
    }

    fn write_bytes(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        self.debug_write_bytes(space, address, bytes, at)
    }

    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.debug_edit_memory(
            space,
            address,
            bytes,
            top_host_api::MutationOrigin::UserEdit,
        )
    }

    fn poke_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        self.debug_poke_registers(pokes)
    }

    fn undo_mutation(&mut self) -> Result<(), DebugError> {
        self.debug_undo_redo(true)
    }

    fn redo_mutation(&mut self) -> Result<(), DebugError> {
        self.debug_undo_redo(false)
    }

    fn mutation_transcript(&self) -> Option<TranscriptView> {
        Some(
            self.debug
                .as_deref()
                .map_or_else(TranscriptView::default, |debug| {
                    debug.journal.view(self.cut(), debug.epoch)
                }),
        )
    }

    fn add_freeze(
        &mut self,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        self.debug_add_freeze(space, address, len)
    }

    fn remove_freeze(&mut self, id: u64) -> Result<(), DebugError> {
        self.admit_debug()?;
        let debug = self.debug.as_deref_mut().ok_or(DebugError::InvalidTarget)?;
        let index = debug
            .freezes
            .iter()
            .position(|entry| entry.id == id)
            .ok_or(DebugError::InvalidTarget)?;
        debug.freezes.remove(index);
        Ok(())
    }

    fn freezes(&self) -> Vec<FreezeEntry> {
        self.debug
            .as_deref()
            .map_or_else(Vec::new, |debug| debug.freezes.clone())
    }

    fn clear_freezes(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        if let Some(debug) = self.debug.as_deref_mut() {
            debug.freezes.clear();
        }
        Ok(())
    }

    fn memory_search_start(
        &mut self,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.debug_search_start(request)
    }

    fn memory_search_refine(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.debug_search_refine(refinement)
    }

    fn memory_search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.debug
            .as_deref()
            .and_then(|debug| debug.search.as_ref())
            .ok_or(DebugError::Unavailable)?
            .page(offset, limit)
    }

    fn memory_search_clear(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        if let Some(debug) = self.debug.as_deref_mut() {
            debug.search = None;
        }
        Ok(())
    }

    fn freeze_memory_search_result(
        &mut self,
        revision: &MemorySearchRevision,
        address: u64,
    ) -> Result<u64, DebugError> {
        self.debug_freeze_result(revision, address)
    }
}
