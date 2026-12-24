// SPDX-License-Identifier: MPL-2.0
//! PC Engine CPU workspace and the ADR-0013 exclusive-stop runner.
//!
//! The single armed observer supplies rule matching, stepping and writer
//! coverage. A provisional pass is rewound before the core publishes retained
//! picture, sound, rule actions or writes.
//!
//! The video views and the raster log (#597) live in `video_debug`. The log is
//! one more capture consumer: it sees retained execution only, and a load or
//! rewind empties it.

use alloc::{boxed::Box, format, vec::Vec};

use top_core::{
    Inspect, Observer, ProbeEvent, RunOutcome as Core, StopRequest, StopSite, System, TableKind,
    pce::{Pce, PceRead, PceSpace, prelude::*},
    profile::{Callbacks, Hooks, Stage},
};
use top_host_api::{
    AddressSpace, DebugCpu, DebugError, DebugStop, LastWriter, ListingLine, Location, PCE_CPU_NAME,
    PCE_CPU_SOURCE, PCE_LOGICAL_SPACE, PCE_MPR_SPACE, PCE_PHYSICAL_SPACE, PceBankAddress,
    PceCodeAddress, Probe, Register, Rule, RuleHit, RuleId, RuleStatus, SourceId, StepUnit,
    StopDetail, StopReason, Time, parse_pce_bank_address, parse_pce_hex,
};
use top_probe::{huc6280, listing::pce::physical_text};

use super::{PceSession, inspection_pair};
use crate::system::stopped;

mod console;
mod memory;
mod rules;
mod symbols;
mod timing;

use self::{
    memory::{MemoryTools, memory_space, register_rows},
    rules::{RuleEntry, Step, StepTarget, Watch, Writers},
};

const CPUS: [DebugCpu; 1] = [DebugCpu {
    source: PCE_CPU_SOURCE,
    name: PCE_CPU_NAME,
    address_digits: 4,
    space: PCE_LOGICAL_SPACE,
    ram_start: 0x2000,
}];
const SOURCES: [(SourceId, &str); 1] = [(PCE_CPU_SOURCE, PCE_CPU_NAME)];
const LONGEST: usize = 7;

pub(super) struct Debugger {
    exec: Inspect<Watch>,
    next_id: RuleId,
    spaces: Vec<(AddressSpace, &'static str)>,
    memory: MemoryTools,
    source_fields: u8,
}

impl Debugger {
    pub(super) fn new(system: &System<Pce>) -> Box<Self> {
        let mut spaces: Vec<_> = system
            .pce_spaces()
            .into_iter()
            .filter(|space| space.len != 0)
            .map(|space| (AddressSpace(space.id as u32), space.name))
            .collect();
        spaces.push((PCE_MPR_SPACE, "MPR page"));
        for (space, name) in memory::EXTRA_RAM {
            if system.pce_debug_bytes(space).is_some() {
                spaces.push((AddressSpace(space as u32), name));
            }
        }
        Box::new(Self {
            exec: Inspect::trace(
                Watch::new(system.pce_debug_storage_id(PceSpace::Card)),
                TableKind::Fast,
            ),
            next_id: 1,
            spaces,
            memory: MemoryTools::default(),
            source_fields: 0,
        })
    }

    pub(super) fn armed(&self) -> bool {
        self.exec
            .obs
            .rules
            .values()
            .any(|rule| !rule.status.disabled)
            || self.exec.obs.step.is_some()
            || self.exec.obs.writers.is_some()
            || self.exec.obs.console.is_some()
    }

    pub(super) fn capturing(&self) -> bool {
        self.exec.obs.wants_pce_capture()
    }

    pub(super) fn capture_gap(&mut self) {
        self.exec.obs.capture_gap();
    }

    pub(super) fn has_freezes(&self) -> bool {
        !self.memory.freezes.is_empty()
    }

    pub(super) fn timeline_changed(&mut self, cut: Time) {
        self.exec.invalidate_history();
        self.exec.obs.restart(cut);
        self.memory.timeline_changed();
    }

    fn allocate(&mut self) -> Result<RuleId, DebugError> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(DebugError::Refused)?;
        Ok(id)
    }

    fn project(
        &mut self,
        system: &System<Pce>,
        hits: Vec<StopRequest<StopDetail>>,
    ) -> Vec<DebugStop> {
        self.exec.resume.replace(&hits);
        let mut stops = Vec::new();
        for hit in hits {
            if self
                .exec
                .obs
                .step
                .is_some_and(|step| step.id == hit.rule_id)
            {
                self.exec.obs.step = None;
            } else if hit.pending
                && let StopSite::Probe(event) = hit.site
            {
                self.exec
                    .obs
                    .report_pending(event, hit.rule_id, hit.at, hit.occurrence);
            }
            let pc = match hit.site {
                StopSite::Probe(ProbeEvent::Insn { pc, .. }) => {
                    u16::try_from(pc).unwrap_or_default()
                }
                _ => system.pce_cpu().registers.pc,
            };
            stops.push(DebugStop {
                source: PCE_CPU_SOURCE,
                at: hit.at,
                occurrence: hit.occurrence,
                rule_id: hit.rule_id,
                pending: hit.pending,
                detail: hit.reason,
                location: Some(location(system, &self.exec.obs.symbols, pc)),
                activity: None,
            });
        }
        stops
    }

    fn field_step(&mut self, cut: Time) -> Option<DebugStop> {
        let step = self.exec.obs.step?;
        let detail = match step.target {
            StepTarget::Field => StopDetail::Step(step.unit),
            StepTarget::Source(_) => {
                self.source_fields = self.source_fields.saturating_sub(1);
                if self.source_fields != 0 {
                    return None;
                }
                StopDetail::StepLimit {
                    unit: step.unit,
                    fields: crate::debug::STEP_FIELDS,
                }
            }
            _ => return None,
        };
        self.exec.obs.step = None;
        Some(DebugStop {
            source: PCE_CPU_SOURCE,
            at: cut,
            occurrence: 0,
            rule_id: step.id,
            pending: false,
            detail,
            location: None,
            activity: None,
        })
    }
}

const fn read(value: PceRead) -> u8 {
    match value {
        PceRead::Driven(value) | PceRead::OpenBus(value) => value,
    }
}

fn byte(system: &System<Pce>, address: u16) -> u8 {
    read(system.pce_peek_logical(address).value)
}

fn row(
    system: &System<Pce>,
    symbols: &top_probe::symbols::pce::PceSymbols,
    address: PceCodeAddress,
) -> (ListingLine, u32) {
    let mut bytes = [0; LONGEST];
    let mpr = system.pce_cpu().registers.mpr;
    let (pc, max) = match address {
        PceCodeAddress::Logical(pc) => {
            for (offset, slot) in (0u16..).zip(&mut bytes) {
                *slot = byte(system, pc.wrapping_add(offset));
            }
            (pc, LONGEST)
        }
        PceCodeAddress::Physical(physical) => {
            let max = usize::from(0x2000 - physical.offset()).min(LONGEST);
            for (offset, slot) in (0u32..).zip(&mut bytes[..max]) {
                *slot = read(system.pce_peek_physical(physical.physical() + offset).value);
            }
            (physical.offset(), max)
        }
        PceCodeAddress::Rom(offset) => {
            let pc = u16::try_from(offset & 0x1fff).unwrap_or_default();
            let source = system
                .pce_debug_bytes(PceSpace::Card)
                .and_then(|bytes| bytes.get(offset as usize..))
                .unwrap_or_default();
            let max = source.len().min(LONGEST);
            bytes[..max].copy_from_slice(&source[..max]);
            (pc, max)
        }
    };
    let decoded = huc6280::decode(pc, &bytes[..max], &mpr);
    let (length, text, target) = match decoded {
        Some(row) => {
            let target = match address {
                PceCodeAddress::Logical(_) => row.target.map(PceCodeAddress::Logical),
                _ => None,
            };
            let text = match address {
                PceCodeAddress::Logical(pc) => {
                    let physical = system.pce_resolve_address(pc).physical;
                    format!("{physical}  {}", row.text)
                }
                PceCodeAddress::Physical(physical) => physical_text(&row, physical),
                PceCodeAddress::Rom(offset) => top_probe::listing::pce::rom_text(&row, offset),
            };
            (row.bytes.len(), text, target)
        }
        None => (1, format!(".db ${:02X}", bytes[0]), None),
    };
    (
        ListingLine {
            pc: address.pc(),
            bytes: bytes[..length].to_vec(),
            label: symbols::label(system, symbols, address),
            text,
            target: target.and_then(|address| symbols::label(system, symbols, address)),
        },
        u32::try_from(length).expect("at most seven bytes"),
    )
}

fn location(
    system: &System<Pce>,
    symbols: &top_probe::symbols::pce::PceSymbols,
    pc: u16,
) -> Location {
    let (line, _) = row(system, symbols, PceCodeAddress::Logical(pc));
    Location {
        pc: line.pc,
        bytes: line.bytes,
        complete: true,
        label: line.label,
    }
}

impl PceSession {
    /// Whether the runtime has locked debugger access.
    #[must_use]
    pub const fn integrity_mode(&self) -> bool {
        self.integrity
    }

    /// Lock or unlock debugger access. A lock retires all previously armed
    /// debugger rules, steps and freezes.
    pub fn set_pce_integrity_mode(&mut self, enabled: bool) {
        if enabled && !self.integrity {
            for (id, _) in self.rules() {
                let _ = self.clear_rule(id);
            }
            if let Some(step) = self.debugger.exec.obs.step {
                let _ = self.clear_rule(step.id);
            }
            self.debugger.memory.freezes.clear();
        }
        self.integrity = enabled;
    }

    /// Install a dedicated rule so remote detach cannot remove a matching
    /// desktop rule or a second remote request's rule.
    ///
    /// # Errors
    /// Refuses a rule during integrity mode, or an invalid rule.
    pub fn install_pce_debug_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        let entry = RuleEntry::compile(rule, &self.debugger.exec.obs.symbols)?;
        self.install_pce_rule_entry(entry)
    }

    fn install_pce_rule_entry(&mut self, entry: RuleEntry) -> Result<RuleId, DebugError> {
        if self.integrity {
            return Err(DebugError::Refused);
        }
        let id = self.debugger.allocate()?;
        self.debugger.exec.obs.rules.insert(id, entry);
        Ok(id)
    }

    /// The observed instruction that last wrote a byte, including its
    /// resolved store and MPR image at instruction start.
    #[must_use]
    pub fn pce_last_writer_instruction(
        &self,
        space: AddressSpace,
        address: u64,
    ) -> Option<top_core::pce::PceResolvedAddress> {
        let (space, address) = self.last_writer_storage(space, address)?;
        let storage = memory::storage(&self.system, memory_space(space)?, address)?;
        self.debugger
            .exec
            .obs
            .writers
            .as_ref()?
            .instruction(storage)
    }

    fn pce_code(&mut self, enable: bool) -> Option<&mut crate::debug::pce_code::PceCode> {
        let slot = &mut self.debugger.exec.obs.code;
        if slot.is_none() && enable {
            *slot = Some(Box::new(crate::debug::pce_code::PceCode::new(&self.system)));
        }
        slot.as_deref_mut()
    }

    /// Reuse the armed observer's scheduler instantiation for capture-only runs.
    pub(super) fn run_observed(
        &mut self,
        target: Option<Time>,
        profiling: Option<Callbacks>,
    ) -> Option<Time> {
        let mut capture = self.take_capture()?;
        let exec = &mut self.debugger.exec;
        exec.stopping = false;
        exec.obs.capture_only = true;
        let _scope = profiling.map(|hooks| hooks.scope(Stage::Scheduler));
        let outcome = exec.with_profiling(profiling, |exec| match target {
            Some(target) => self.system.run_pce(exec, target, &mut capture),
            None => self.system.run_pce_field(exec, &mut capture),
        });
        exec.obs.capture_only = false;
        self.capture = Some(capture);
        if let Core::Reached(cut) = outcome {
            exec.obs.capture_retained(cut);
            Some(cut)
        } else {
            self.debugger.capture_gap();
            None
        }
    }

    /// Run the current field to its rollover with the debugger armed.
    /// `predicted` is the rollover expected at the start, for a stop reason.
    /// `Ok` holds the stop that lands on the rollover, if one does.
    ///
    /// # Errors
    /// The stop, when a rule or a step ends the run before the field does.
    pub(super) fn run_armed(&mut self, predicted: Time) -> Result<Option<StopReason>, StopReason> {
        loop {
            let from = self.cut();
            let Some(mut capture) = self.take_capture() else {
                return Err(stopped(from, predicted));
            };
            let [recovery, endpoint] = self
                .inspection_slots
                .get_or_insert_with(|| inspection_pair(&self.system))
                .as_mut();
            self.debugger.exec.stopping = true;
            let outcome = self.system.run_pce_field_stoppable(
                &mut self.debugger.exec,
                recovery,
                endpoint,
                &mut capture,
            );
            self.capture = Some(capture);
            let (reached, hits) = match outcome {
                Core::Reached(_) => (true, Vec::new()),
                Core::Stopped { stops, .. } => (false, stops),
                _ => {
                    self.debugger.capture_gap();
                    return Err(stopped(self.cut(), predicted));
                }
            };
            let cut = self.cut();
            let rolled = reached
                || cut != from
                    && self
                        .system
                        .pce_field_info(cut)
                        .is_some_and(|info| info.start == cut.edge);
            let mut stops = self.debugger.project(&self.system, hits);
            if rolled {
                stops.extend(self.debugger.field_step(cut));
            }
            self.debugger.exec.obs.retained(cut);
            if !stops.is_empty() {
                let reason = StopReason {
                    stops,
                    step_pending: self.debugger.exec.obs.step.is_some(),
                    ..stopped(cut, predicted)
                };
                return if rolled {
                    Ok(Some(reason))
                } else {
                    Err(reason)
                };
            }
            if rolled {
                return Ok(None);
            }
            if self.pause.take_debug_pause() {
                return Err(stopped(cut, predicted));
            }
        }
    }
}

impl Probe for PceSession {
    fn trace_cpus(&self) -> top_host_api::TraceCpuMask {
        top_host_api::PCE_TRACE_CPU
    }

    fn trace_config(&self) -> Option<top_host_api::TraceConfig> {
        self.debugger
            .exec
            .obs
            .code
            .as_ref()
            .and_then(|code| code.trace_config())
    }

    fn set_trace_logging(
        &mut self,
        config: Option<top_host_api::TraceConfig>,
    ) -> Result<(), DebugError> {
        if config.is_some_and(|cfg| !cfg.is_valid_for(top_host_api::PCE_TRACE_CPU)) {
            return Err(DebugError::InvalidTarget);
        }
        if let Some(code) = self.pce_code(config.is_some()) {
            code.set_trace(config);
        }
        Ok(())
    }

    fn trace_log(&self) -> Result<top_host_api::TraceLogView, DebugError> {
        Ok(self
            .debugger
            .exec
            .obs
            .code
            .as_ref()
            .map_or_else(top_host_api::TraceLogView::default, |code| code.trace()))
    }

    fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        self.pce_code(false)
            .ok_or(DebugError::Unavailable)?
            .clear_trace()
    }

    fn disassemble_trace(&self, entry: &top_host_api::TraceEntry) -> Option<alloc::string::String> {
        check_source(entry.source).ok()?;
        let pc = u16::try_from(entry.pc).ok()?;
        let mut mpr = match entry.registers {
            Some(top_host_api::TraceRegisters::Huc6280 { mpr, .. }) => mpr,
            _ => [0; 8],
        };
        mpr[usize::from(pc >> 13)] = entry.bank.unwrap_or_default().to_le_bytes()[0];
        Some(huc6280::decode(pc, entry.instruction_bytes(), &mpr)?.text)
    }

    fn cdl_config(&self) -> Option<top_host_api::CdlConfig> {
        self.debugger
            .exec
            .obs
            .code
            .as_ref()
            .and_then(|code| code.cdl_config())
    }

    fn set_cdl_logging(
        &mut self,
        config: Option<top_host_api::CdlConfig>,
    ) -> Result<(), DebugError> {
        if config.is_some_and(|cfg| !cfg.cpus.is_valid_for(top_host_api::PCE_TRACE_CPU)) {
            return Err(DebugError::InvalidTarget);
        }
        let slot = &mut self.debugger.exec.obs.code;
        if config.is_some() && slot.is_none() {
            *slot = Some(Box::new(crate::debug::pce_code::PceCode::new(&self.system)));
        }
        if let Some(code) = slot {
            code.set_cdl(&self.system, config);
        }
        Ok(())
    }

    fn cdl_summary(&self) -> Result<top_host_api::CdlSummary, DebugError> {
        Ok(self
            .debugger
            .exec
            .obs
            .code
            .as_ref()
            .map_or_else(top_host_api::CdlSummary::default, |code| code.cdl_summary()))
    }

    fn cdl_read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<top_host_api::CdlFlags>, DebugError> {
        self.debugger
            .exec
            .obs
            .code
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .cdl_read(space, offset, len)
    }

    fn clear_cdl(&mut self) -> Result<(), DebugError> {
        self.pce_code(false)
            .ok_or(DebugError::Unavailable)?
            .clear_cdl()
    }

    fn cdl_export_source(&self) -> Result<alloc::string::String, DebugError> {
        self.debugger
            .exec
            .obs
            .code
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .export(&self.system)
    }

    fn profiler_enabled(&self) -> Option<bool> {
        Some(
            self.debugger
                .exec
                .obs
                .code
                .as_ref()
                .is_some_and(|code| code.profiling()),
        )
    }

    fn set_profiler(&mut self, enabled: bool) -> Result<(), DebugError> {
        if let Some(code) = self.pce_code(enabled) {
            code.set_profiler(enabled);
        }
        Ok(())
    }

    fn profiler_view(&self) -> Result<top_host_api::ProfilerView, DebugError> {
        self.debugger
            .exec
            .obs
            .code
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .profile()
    }

    fn clear_profiler(&mut self) -> Result<(), DebugError> {
        self.pce_code(false)
            .ok_or(DebugError::Unavailable)?
            .clear_profile()
    }

    fn pce_faults_tracking(&self) -> Option<bool> {
        Some(
            self.debugger
                .exec
                .obs
                .code
                .as_ref()
                .is_some_and(|code| code.finding_faults()),
        )
    }

    fn set_pce_faults(&mut self, enabled: bool) -> Result<(), DebugError> {
        if let Some(code) = self.pce_code(enabled) {
            code.set_faults(enabled);
        }
        Ok(())
    }

    fn pce_faults_view(&self) -> Result<top_host_api::PceFaultsView, DebugError> {
        self.debugger
            .exec
            .obs
            .code
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .faults()
    }

    fn clear_pce_faults(&mut self) -> Result<(), DebugError> {
        self.pce_code(false)
            .ok_or(DebugError::Unavailable)?
            .clear_faults()
    }

    fn pce_video_supported(&self) -> bool {
        self.system.pce_video().is_some()
    }

    fn pce_video_view(&self, chip: u8) -> Result<top_host_api::PceVideoDebug, DebugError> {
        super::video_debug::snapshot(&self.system, chip)
    }

    fn pce_raster_tracking(&self) -> Option<bool> {
        self.system
            .pce_video()
            .is_some()
            .then(|| self.debugger.exec.obs.raster.recording())
    }

    fn set_pce_raster_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.debugger.exec.obs.raster.set(enabled);
        Ok(())
    }

    fn clear_pce_raster_history(&mut self) -> Result<(), DebugError> {
        self.debugger.exec.obs.raster.clear();
        Ok(())
    }

    fn pce_raster_log(&self) -> Result<top_host_api::PceRasterLog, DebugError> {
        self.debugger
            .exec
            .obs
            .raster
            .log()
            .ok_or(DebugError::Refused)
    }

    fn pce_events_tracking(&self) -> Option<bool> {
        Some(self.debugger.exec.obs.events.recording())
    }

    fn set_pce_events(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.debugger.exec.obs.events.set(enabled);
        Ok(())
    }

    fn clear_pce_events(&mut self) -> Result<(), DebugError> {
        self.debugger.exec.obs.events.clear();
        Ok(())
    }

    fn pce_events_view(&self) -> Result<top_host_api::PceEventsView, DebugError> {
        self.debugger
            .exec
            .obs
            .events
            .view(self.system.pce_vdc(1).is_some())
            .ok_or(DebugError::Refused)
    }

    fn pce_timing_supported(&self) -> bool {
        true
    }

    fn pce_timing(&self) -> Option<top_host_api::PceTimingView> {
        Some(
            self.debugger
                .exec
                .obs
                .timing
                .as_ref()
                .map_or_else(top_host_api::PceTimingView::default, |timing| timing.view()),
        )
    }

    fn set_pce_timing(&mut self, enabled: bool) -> Result<(), DebugError> {
        let slot = &mut self.debugger.exec.obs.timing;
        if enabled {
            slot.get_or_insert_with(Box::default).recording = true;
        } else if let Some(timing) = slot
            && timing.recording
        {
            timing.gap();
            timing.recording = false;
        }
        Ok(())
    }

    fn clear_pce_timing(&mut self) -> Result<(), DebugError> {
        if let Some(timing) = &mut self.debugger.exec.obs.timing {
            timing.clear();
        }
        Ok(())
    }

    fn pce_audio_supported(&self) -> bool {
        true
    }

    fn pce_cd_supported(&self) -> bool {
        self.system.pce_cd_board().is_some()
    }

    fn pce_audio_view(&self) -> Result<top_host_api::PceAudioView, DebugError> {
        Ok(crate::debug::pce_audio_cd::audio(
            &self.system,
            self.psg_muted,
        ))
    }

    fn pce_cd_debug(&self) -> Result<top_host_api::PceCdView, DebugError> {
        crate::debug::pce_audio_cd::cd(&self.system).ok_or(DebugError::Unsupported)
    }

    fn set_pce_psg_mute(&mut self, muted: [bool; 6]) -> Result<(), DebugError> {
        self.psg_muted = muted;
        Ok(())
    }

    fn set_pce_cd_trace(&mut self, enabled: bool) -> Result<(), DebugError> {
        if self.system.pce_trace_cd(enabled) {
            Ok(())
        } else {
            Err(DebugError::Unsupported)
        }
    }

    fn cpus(&self) -> &[DebugCpu] {
        &CPUS
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &SOURCES
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &self.debugger.spaces
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        memory::length(&self.system, space)
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        self.debugger
            .spaces
            .iter()
            .filter_map(|&(id, _)| memory::editable(&self.system, id).map(|_| id))
            .collect()
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        check_source(master)?;
        Ok(location(
            &self.system,
            &self.debugger.exec.obs.symbols,
            self.system.pce_cpu().registers.pc,
        ))
    }

    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        check_source(master)?;
        let mut address = PceCodeAddress::from_pc(pc).ok_or(DebugError::InvalidTarget)?;
        let mut out = Vec::new();
        for _ in 0..rows {
            if symbols::check_rom(&self.system, address).is_err() {
                if out.is_empty() {
                    return Err(DebugError::InvalidTarget);
                }
                break;
            }
            let (line, length) = row(&self.system, &self.debugger.exec.obs.symbols, address);
            out.push(line);
            let next = match address {
                PceCodeAddress::Logical(pc) => u16::try_from(u32::from(pc) + length)
                    .ok()
                    .map(PceCodeAddress::Logical),
                PceCodeAddress::Physical(physical) => {
                    PceBankAddress::from_physical(physical.physical() + length)
                        .map(PceCodeAddress::Physical)
                }
                PceCodeAddress::Rom(offset) => Some(PceCodeAddress::Rom(offset + length)),
            };
            let Some(next) = next else { break };
            address = next;
        }
        Ok(out)
    }

    fn disassemble(
        &self,
        master: SourceId,
        pc: u32,
        bytes: &[u8],
    ) -> Option<alloc::string::String> {
        check_source(master).ok()?;
        let mpr = self.system.pce_cpu().registers.mpr;
        match PceCodeAddress::from_pc(pc)? {
            PceCodeAddress::Logical(pc) => huc6280::decode(pc, bytes, &mpr).map(|row| row.text),
            PceCodeAddress::Physical(physical) => huc6280::decode(physical.offset(), bytes, &mpr)
                .map(|row| physical_text(&row, physical)),
            PceCodeAddress::Rom(offset) => huc6280::decode(
                u16::try_from(offset & 0x1fff).unwrap_or_default(),
                bytes,
                &mpr,
            )
            .map(|row| top_probe::listing::pce::rom_text(&row, offset)),
        }
    }

    fn symbol_at(
        &self,
        master: SourceId,
        pc: u32,
        bank: Option<u16>,
    ) -> Option<(alloc::string::String, u32)> {
        check_source(master).ok()?;
        let address = PceCodeAddress::from_pc(pc)?;
        let symbols = &self.debugger.exec.obs.symbols;
        if let (PceCodeAddress::Logical(pc), Some(bank)) = (address, bank) {
            return symbols::recorded_label(&self.system, symbols, pc, bank);
        }
        symbols::label(&self.system, symbols, address)
    }

    fn space_symbol(
        &self,
        space: AddressSpace,
        offset: u64,
    ) -> Option<(alloc::string::String, u32)> {
        if space.0 != PceSpace::Card as u32 {
            return None;
        }
        let offset = u32::try_from(offset).ok()?;
        self.debugger
            .exec
            .obs
            .symbols
            .resolve(PceCodeAddress::Rom(offset))
            .map(|(name, distance)| (name.into(), distance))
    }

    fn source_view(
        &self,
        master: SourceId,
        pc: Option<u32>,
        interleaved: bool,
    ) -> Option<top_host_api::SourceView> {
        check_source(master).ok()?;
        symbols::view(self, pc, interleaved)
    }

    fn break_at_label(&mut self, name: &str) -> Result<RuleId, DebugError> {
        let address = self
            .debugger
            .exec
            .obs
            .symbols
            .named(name)
            .ok_or(DebugError::InvalidTarget)?;
        symbols::check_rom(&self.system, address)?;
        self.set_rule(Rule {
            source: PCE_CPU_SOURCE,
            selector: top_host_api::RuleSelector::Instruction { pc: address.pc() },
        })
    }

    fn pce_print_address(&self) -> Option<PceCodeAddress> {
        self.debugger
            .exec
            .obs
            .console
            .as_ref()
            .map(|console| console.address)
    }

    fn set_pce_print_address(&mut self, address: Option<PceCodeAddress>) -> Result<(), DebugError> {
        if matches!(address, Some(PceCodeAddress::Rom(_))) {
            return Err(DebugError::InvalidTarget);
        }
        if address != self.pce_print_address() {
            self.debugger.exec.obs.console = address.map(console::Console::new);
        }
        Ok(())
    }

    fn kdebug_console(&self) -> Option<top_host_api::ConsoleView> {
        Some(
            self.debugger
                .exec
                .obs
                .console
                .as_ref()
                .map_or_else(top_host_api::ConsoleView::default, console::Console::view),
        )
    }

    fn clear_kdebug_console(&mut self) -> Result<(), DebugError> {
        if let Some(console) = &mut self.debugger.exec.obs.console {
            console.clear();
        }
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        check_source(master)?;
        Ok(register_rows(self.system.pce_cpu()))
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        memory::peek(&self.system, space, address, out)
    }

    fn evaluate_address(&self, space: AddressSpace, text: &str) -> Result<u64, DebugError> {
        let len = self.memory_len(space).ok_or(DebugError::Unsupported)?;
        let text = text.trim();
        let address = if space == PCE_PHYSICAL_SPACE && text.contains(':') {
            parse_pce_bank_address(text).map(|address| u64::from(address.physical()))
        } else {
            parse_pce_hex(text)
        };
        address
            .filter(|&address| address < len)
            .ok_or(DebugError::InvalidTarget)
    }

    /// A held freeze counts because it changes the machine. A memory search does
    /// not, because it only reads.
    fn armed(&self) -> bool {
        self.debugger.armed() || self.debugger.has_freezes()
    }

    fn supports_navigation(&self, master: SourceId) -> bool {
        master == PCE_CPU_SOURCE
    }

    fn io_space(&self, master: SourceId) -> Option<AddressSpace> {
        (master == PCE_CPU_SOURCE).then_some(PCE_PHYSICAL_SPACE)
    }

    fn io_address_mask(&self, _: SourceId) -> u64 {
        0x1f_ffff
    }

    fn supports_conditional_access(&self, master: SourceId) -> bool {
        master == PCE_CPU_SOURCE
    }

    fn rule_status(&self, id: RuleId) -> Option<RuleStatus> {
        self.debugger
            .exec
            .obs
            .rules
            .get(&id)
            .map(|rule| rule.status)
    }

    fn rule_hits(&self) -> Vec<RuleHit> {
        self.debugger.exec.obs.hits.iter().copied().collect()
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.debugger
            .exec
            .obs
            .rules
            .iter()
            .map(|(&id, entry)| (id, entry.rule.clone()))
            .collect()
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        let entry = RuleEntry::compile(rule, &self.debugger.exec.obs.symbols)?;
        if let Some((&id, _)) = self
            .debugger
            .exec
            .obs
            .rules
            .iter()
            .find(|(_, installed)| installed.rule == entry.rule && !installed.status.disabled)
        {
            return Ok(id);
        }
        self.install_pce_rule_entry(entry)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        let entry = RuleEntry::compile(rule, &self.debugger.exec.obs.symbols)?;
        if !self.debugger.exec.obs.rules.contains_key(&id) {
            return Err(DebugError::UnknownRule);
        }
        let new = self.debugger.allocate()?;
        self.debugger.exec.invalidate_rule(id);
        self.debugger.exec.obs.rules.remove(&id);
        self.debugger.exec.obs.rules.insert(new, entry);
        Ok(new)
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        if self
            .debugger
            .exec
            .obs
            .step
            .is_some_and(|step| step.id == id)
        {
            self.debugger.exec.obs.step = None;
        } else if self.debugger.exec.obs.rules.remove(&id).is_none() {
            return Err(DebugError::UnknownRule);
        }
        self.debugger.exec.invalidate_rule(id);
        Ok(())
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        let registers = self.system.pce_cpu().registers;
        let target = match unit {
            StepUnit::Instruction { master } => {
                check_source(master)?;
                StepTarget::Next
            }
            StepUnit::Over { master } => {
                check_source(master)?;
                let opcode = huc6280::opcode(byte(&self.system, registers.pc));
                if matches!(opcode.mnemonic, "JSR" | "BSR") {
                    StepTarget::Over {
                        pc: registers.pc.wrapping_add(u16::from(opcode.bytes)),
                        stack: registers.s,
                    }
                } else {
                    StepTarget::Next
                }
            }
            StepUnit::Out { master } => {
                check_source(master)?;
                StepTarget::Out { stack: registers.s }
            }
            StepUnit::RunTo { master, pc } => {
                check_source(master)?;
                let address = PceCodeAddress::from_pc(pc).ok_or(DebugError::InvalidTarget)?;
                symbols::check_rom(&self.system, address)?;
                StepTarget::Address(address)
            }
            StepUnit::Source { master } => {
                check_source(master)?;
                let table = &self.debugger.exec.obs.symbols;
                let origin = self.system.pce_resolve_address(registers.pc);
                symbols::logical_source(&self.system, table, origin)
                    .map_or(StepTarget::Next, StepTarget::Source)
            }
            StepUnit::Line => StepTarget::Line,
            StepUnit::Field => StepTarget::Field,
            _ => return Err(DebugError::Unsupported),
        };
        let id = self.debugger.allocate()?;
        let start = self.cut().edge;
        self.debugger.source_fields = crate::debug::STEP_FIELDS;
        self.debugger.exec.obs.step = Some(Step {
            id,
            unit,
            target,
            start,
        });
        Ok(id)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.pause.take_debug_pause();
        self.pause.take_field_pause();
        self.debugger.exec.obs.step = None;
        Ok(self.cut())
    }

    fn last_writer_tracking(&self) -> Option<bool> {
        Some(self.debugger.exec.obs.writers.is_some())
    }

    fn set_last_writer_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled != self.debugger.exec.obs.writers.is_some() {
            self.debugger.exec.obs.writers = enabled.then(|| Writers::new(self.cut()));
            self.debugger.exec.obs.forget_fetch();
        }
        Ok(())
    }

    fn last_writer_storage(
        &self,
        space: AddressSpace,
        address: u64,
    ) -> Option<(AddressSpace, u64)> {
        if space == PCE_LOGICAL_SPACE || space == PCE_PHYSICAL_SPACE {
            let (_, storage) = memory::mapped(&self.system, space, address)?;
            let id = self.system.pce_storage_space(storage.id)?;
            Some((AddressSpace(id as u32), u64::from(storage.offset)))
        } else {
            memory::storage(&self.system, memory_space(space)?, address)?;
            Some((space, address))
        }
    }

    fn last_writer(&self, space: AddressSpace, address: u64) -> Result<LastWriter, DebugError> {
        let (space, address) = self
            .last_writer_storage(space, address)
            .ok_or(DebugError::InvalidTarget)?;
        let storage = memory::storage(
            &self.system,
            memory_space(space).ok_or(DebugError::InvalidTarget)?,
            address,
        )
        .ok_or(DebugError::InvalidTarget)?;
        let writers = self
            .debugger
            .exec
            .obs
            .writers
            .as_ref()
            .ok_or(DebugError::Unavailable)?;
        Ok(writers.query(storage))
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
        let cut = self.cut();
        if at.domain != cut.domain || at.edge > cut.edge {
            return Err(DebugError::InvalidTarget);
        }
        if at.edge < cut.edge {
            return Err(DebugError::Refused);
        }
        self.edit_pce_memory(
            space,
            address,
            bytes,
            top_host_api::MutationOrigin::GdbWrite,
        )
    }

    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.edit_pce_memory(
            space,
            address,
            bytes,
            top_host_api::MutationOrigin::UserEdit,
        )
    }

    fn poke_registers(&mut self, pokes: &[top_host_api::RegisterPoke]) -> Result<(), DebugError> {
        self.edit_pce_registers(pokes)
    }

    fn undo_mutation(&mut self) -> Result<(), DebugError> {
        self.restore_pce_edit(true)
    }

    fn redo_mutation(&mut self) -> Result<(), DebugError> {
        self.restore_pce_edit(false)
    }

    fn mutation_transcript(&self) -> Option<top_host_api::TranscriptView> {
        Some(self.debugger.memory.transcript(&self.system))
    }

    fn add_freeze(
        &mut self,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        self.debugger
            .memory
            .add_freeze(&self.system, space, address, len)
    }

    fn remove_freeze(&mut self, id: u64) -> Result<(), DebugError> {
        self.debugger.memory.remove_freeze(id)
    }

    fn freezes(&self) -> Vec<top_host_api::FreezeEntry> {
        self.debugger.memory.freezes.clone()
    }

    fn clear_freezes(&mut self) -> Result<(), DebugError> {
        self.debugger.memory.freezes.clear();
        Ok(())
    }

    fn memory_search_start(
        &mut self,
        request: top_host_api::MemorySearchRequest,
    ) -> Result<top_host_api::MemorySearchSummary, DebugError> {
        self.debugger.memory.search_start(&self.system, request)
    }

    fn memory_search_refine(
        &mut self,
        refinement: top_host_api::MemorySearchRefinement,
    ) -> Result<top_host_api::MemorySearchSummary, DebugError> {
        self.debugger.memory.search_refine(&self.system, refinement)
    }

    fn memory_search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<top_host_api::MemorySearchPage, DebugError> {
        self.debugger
            .memory
            .search
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .page(offset, limit)
    }

    fn memory_search_clear(&mut self) -> Result<(), DebugError> {
        self.debugger.memory.search = None;
        Ok(())
    }

    fn freeze_memory_search_result(
        &mut self,
        revision: &top_host_api::MemorySearchRevision,
        address: u64,
    ) -> Result<u64, DebugError> {
        self.debugger
            .memory
            .freeze_result(&self.system, revision, address)
    }
}

const fn check_source(source: SourceId) -> Result<(), DebugError> {
    if source.0 == PCE_CPU_SOURCE.0 {
        Ok(())
    } else {
        Err(DebugError::InvalidTarget)
    }
}
