// SPDX-License-Identifier: MPL-2.0
use super::PaletteEdit;
use super::sms_faults::{Anchor, PALETTE_CODE, Spacing};
use super::{
    DEBUG_PAUSE, FIELD_PAUSE, PauseHandle, VDP, Z80, Z80_SPACE, field_stop, memory_search::Search,
    z80_registers,
};
use alloc::{collections::BTreeMap, sync::Arc, vec::Vec};
use top_core::{Inspect, ProbeEvent, StopSite, System, TableKind};
use top_host_api::{
    AddressSpace, CpuAccess, CpuActivity, DebugCpu, DebugError, DebugStop, LastWriter, ListingLine,
    Location, MemorySearchPage, MemorySearchRefinement, MemorySearchRequest, MemorySearchSummary,
    Probe, Register, Rule, RuleId, RuleSelector, SourceId, StepUnit, StopDetail, StopReason, Time,
};
use top_probe::listing::{self, Cpu};

use top_core::{
    CycleKind, CycleStatus, Flow, Observer, Rewind, RuleMatch, SubmitError,
    sms::{LINE_TICKS, Sms, SmsDebugExt, SmsDebugMemory, SmsExt, SmsInput, SmsVdpRevision},
};
use top_host_api::{AccessKind, AccessPhase, AccessSpace, SmsFaultsView, SmsProbeExt, SmsVdpDebug};
use top_probe::Z80Access;

const PORTS: AddressSpace = AddressSpace(2);
const STORAGE: [(AddressSpace, &str, SmsDebugMemory); 5] = [
    (AddressSpace(3), "Cartridge ROM banks", SmsDebugMemory::Rom),
    (AddressSpace(4), "WRAM", SmsDebugMemory::Wram),
    (AddressSpace(5), "VRAM", SmsDebugMemory::Vram),
    (AddressSpace(6), "CRAM", SmsDebugMemory::Cram),
    (AddressSpace(7), "SRAM", SmsDebugMemory::Sram),
];
const SPACES: [(AddressSpace, &str); 7] = [
    (Z80_SPACE, "Z80 memory"),
    (PORTS, "Z80 I/O ports"),
    (STORAGE[0].0, STORAGE[0].1),
    (STORAGE[1].0, STORAGE[1].1),
    (STORAGE[2].0, STORAGE[2].1),
    (STORAGE[3].0, STORAGE[3].1),
    (STORAGE[4].0, STORAGE[4].1),
];
const CPUS: [DebugCpu; 1] = [DebugCpu {
    source: Z80,
    name: "Z80",
    address_digits: 4,
    space: Z80_SPACE,
    ram_start: 0xc000,
}];

#[derive(Default)]
pub(crate) struct MuxSms {
    rules: BTreeMap<RuleId, Rule>,
    step: Option<(RuleId, StepUnit)>,
    last_apply: Option<(Time, u32, u32)>,
    faults: Option<Spacing>,
}

impl MuxSms {
    fn watch_faults(&mut self, event: &ProbeEvent) {
        let Some(faults) = &mut self.faults else {
            return;
        };
        faults.event(event);
        if let ProbeEvent::After {
            at,
            addr,
            kind: CycleKind::IoRead,
            ..
        } = *event
            && self.last_apply == Some((Time::md(at), addr, CycleStatus::OpenBus as u32))
        {
            faults.unclaimed(at, addr.to_le_bytes()[0]);
        }
    }
}

impl Observer for MuxSms {
    type Reason = Vec<RuleMatch<StopDetail>>;
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, _: &top_core::Event) {}
    fn apply(&mut self, _: u16, applied: &top_core::Apply) {
        if matches!(applied.source, top_core::SourceId::Master(_)) {
            self.last_apply = Some((applied.at, applied.addr, applied.status as u32));
        }
    }

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        self.watch_faults(event);
        let access = Z80Access::from_event(*event).map(|a| {
            let space = AccessSpace::Architectural(if a.port { PORTS } else { Z80_SPACE });
            let kind = match a.kind {
                CycleKind::Fetch => AccessKind::Execute,
                CycleKind::Read | CycleKind::IoRead => AccessKind::Read,
                CycleKind::Write | CycleKind::IoWrite => AccessKind::Write,
                _ => unreachable!("filtered Z80 access"),
            };
            let phase = if a.value.is_some() {
                AccessPhase::Post
            } else {
                AccessPhase::Pre
            };
            let status = match *event {
                ProbeEvent::After { at, addr, .. } => self
                    .last_apply
                    .filter(|&(stamp, address, _)| stamp == Time::md(at) && addr == address)
                    .map(|(_, _, status)| status),
                _ => None,
            };
            (
                space,
                u64::from(a.address),
                u64::from(a.bus_address),
                kind,
                phase,
                a.value.map(u64::from),
                status,
            )
        });
        let mut matches = Vec::new();
        for (&rule_id, rule) in &self.rules {
            let reason = match (&rule.selector, *event, access) {
                (RuleSelector::Instruction { pc }, ProbeEvent::Insn { pc: at, .. }, _)
                    if *pc == at =>
                {
                    StopDetail::Instruction { pc: at }
                }
                (
                    RuleSelector::Access {
                        space,
                        addresses,
                        kind,
                        phase,
                        value,
                        status,
                        ..
                    },
                    _,
                    Some((
                        actual_space,
                        address,
                        bus_address,
                        actual_kind,
                        actual_phase,
                        actual_value,
                        actual_status,
                    )),
                ) if *space == actual_space
                    && *kind == actual_kind
                    && *phase == actual_phase
                    && addresses.contains(&address)
                    && value.is_none_or(|v| actual_value == Some(v))
                    && status.is_none_or(|v| actual_status == Some(v)) =>
                {
                    StopDetail::Access {
                        space: *space,
                        address: bus_address,
                        kind: *kind,
                        lanes: 1,
                        phase: *phase,
                        value: actual_value,
                        status: actual_status,
                    }
                }
                _ => continue,
            };
            matches.push(RuleMatch { rule_id, reason });
        }
        if let Some((rule_id, unit @ StepUnit::Instruction { .. })) = self.step {
            let reason = match *event {
                ProbeEvent::InsnEnd { .. } => Some(StopDetail::Step(unit)),
                // The core adds the accepted edge when projecting the handler receipt.
                ProbeEvent::HandlerEntry { pc, .. } => Some(StopDetail::HandlerEntry {
                    pc,
                    accepted_at: None,
                }),
                _ => None,
            };
            if let Some(reason) = reason {
                matches.push(RuleMatch { rule_id, reason });
            }
        }
        if matches.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(matches)
        }
    }
}

impl Rewind for MuxSms {
    type Mark = (Option<(Time, u32, u32)>, Option<Spacing>);
    fn mark(&mut self) -> Self::Mark {
        (self.last_apply, self.faults)
    }
    fn rewind(&mut self, mark: &Self::Mark) {
        (self.last_apply, self.faults) = *mark;
    }
}

pub(crate) struct SmsDebugger {
    pub(crate) exec: Inspect<MuxSms>,
    pause: PauseHandle,
    next_id: RuleId,
    locks: [Option<u16>; 32],
    originals: [Option<u16>; 32],
    lock_retry: bool,
    search: Option<Search>,
}

impl Default for SmsDebugger {
    fn default() -> Self {
        Self {
            exec: Inspect::trace(MuxSms::default(), TableKind::Fast),
            pause: PauseHandle::default(),
            next_id: 1,
            locks: [None; 32],
            originals: [None; 32],
            lock_retry: false,
            search: None,
        }
    }
}

impl SmsDebugger {
    pub(crate) fn loaded(&mut self) {
        self.search = None;
        self.exec.invalidate_history();
        self.cancel_step();
        self.pause.update(DEBUG_PAUSE | FIELD_PAUSE, false);
        if let Some(faults) = &mut self.exec.obs.faults {
            faults.gap();
        }
    }

    /// Give the detectors the raster position and VDP state the next run starts from.
    pub(crate) fn anchor_faults(&mut self, system: &System<Sms>) {
        if let Some(faults) = &mut self.exec.obs.faults {
            let vdp = system.sms_debug_vdp();
            faults.anchor(Anchor {
                field_origin: system.sms_field_origin(),
                field_ticks: system.sms_board().field_ticks(),
                height: vdp.height,
                r1: vdp.registers[1],
                command: vdp
                    .second_command_byte
                    .then_some(vdp.address.to_le_bytes()[0]),
                palette: vdp.code == PALETTE_CODE,
            });
        }
    }

    pub(crate) fn clear_palette_edits(&mut self) {
        self.locks.fill(None);
        self.originals.fill(None);
        self.lock_retry = false;
    }

    fn allocate(&mut self) -> Result<RuleId, DebugError> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(DebugError::QueueFull)?;
        Ok(id)
    }

    fn cancel_step(&mut self) {
        if let Some((id, _)) = self.exec.obs.step.take() {
            self.exec.invalidate_rule(id);
        }
    }

    pub(crate) fn cpu_armed(&self) -> bool {
        self.exec.obs.faults.is_some()
            || self
                .exec
                .obs
                .step
                .is_some_and(|(_, unit)| matches!(unit, StepUnit::Instruction { .. }))
            || self
                .exec
                .obs
                .rules
                .values()
                .any(|rule| !matches!(rule.selector, RuleSelector::Field { .. }))
    }

    pub(crate) fn take_pause(&self) -> bool {
        self.pause.update(DEBUG_PAUSE, false)
    }

    pub(crate) fn take_field_pause(&self) -> bool {
        self.pause.update(FIELD_PAUSE, false)
    }

    pub(crate) fn horizon(&self, system: &System<Sms>, target: Time) -> Time {
        let from = system.cut().edge;
        let mut edge = if Arc::strong_count(&self.pause.0) > 1 {
            target.edge.min(from.saturating_add(32_768))
        } else {
            target.edge
        };
        if let Some((_, StepUnit::Line)) = self.exec.obs.step {
            let ticks = u64::from(LINE_TICKS);
            let remaining = ticks - (from - system.sms_field_origin()) % ticks;
            edge = edge.min(from.saturating_add(remaining));
        }
        Time::md(edge)
    }

    pub(crate) fn timing_stops(
        &mut self,
        system: &System<Sms>,
        start: Time,
        reason: &mut StopReason,
    ) {
        let cut = reason.cut;
        let offset = cut.edge - system.sms_field_origin();
        let board = system.sms_board();
        if start != cut
            && let Some((id, StepUnit::Line)) = self.exec.obs.step
            && offset % u64::from(LINE_TICKS) == 0
        {
            reason.stops.push(DebugStop {
                detail: StopDetail::Line {
                    raster: system.sms_debug_vdp().raster[1],
                },
                ..field_stop(id, cut)
            });
            self.cancel_step();
        }
        let field_ticks = board.field_ticks();
        if start != cut && cut == reason.field_target && offset != 0 && offset % field_ticks == 0 {
            let index = (cut.edge - field_ticks) / field_ticks;
            for (&id, rule) in &self.exec.obs.rules {
                if rule.selector == (RuleSelector::Field { index }) {
                    reason.stops.push(field_stop(id, cut));
                }
            }
            if let Some((id, StepUnit::Field)) = self.exec.obs.step {
                reason.stops.push(field_stop(id, cut));
                self.cancel_step();
            }
        }
        reason.step_pending = self.exec.obs.step.is_some();
    }

    pub(crate) fn project(
        &mut self,
        system: &System<Sms>,
        hits: Vec<top_core::StopRequest<StopDetail>>,
        reason: &mut StopReason,
    ) {
        self.exec.resume.replace(&hits);
        for hit in hits {
            if self.exec.obs.step.is_some_and(|(id, _)| id == hit.rule_id) {
                self.cancel_step();
            }
            let detail = match hit.site {
                StopSite::HandlerEntry {
                    pc, accepted_at, ..
                } => StopDetail::HandlerEntry { pc, accepted_at },
                _ => hit.reason,
            };
            let pc = match detail {
                StopDetail::Instruction { pc } | StopDetail::HandlerEntry { pc, .. } => Some(pc),
                _ => system.sms_debug_pc().map(u32::from),
            };
            reason.stops.push(DebugStop {
                source: Z80,
                at: hit.at,
                occurrence: hit.occurrence,
                rule_id: hit.rule_id,
                pending: hit.pending,
                detail,
                location: pc.map(|pc| location(system, pc)),
                activity: hit.activity.map(|activity| CpuActivity {
                    access: activity.access.map(|access| CpuAccess {
                        address: access.address,
                        kind: access.kind,
                        pending: access.pending,
                    }),
                    address_registers: Vec::new(),
                    exception_vector: activity.exception_vector,
                    interrupt_accepted: activity.interrupt_accepted,
                }),
            });
        }
    }

    /// Reattempt pending locks at the next retained field. Report the first
    /// queue failure so a persistently full queue does not flood the desktop.
    pub(crate) fn reapply_locks(&mut self, system: &mut System<Sms>) -> bool {
        let at = system.cut();
        let full = (0_u8..32).zip(self.locks).any(|(index, lock)| {
            lock.is_some_and(|word| {
                palette_word(system, index) != word
                    && system
                        .submit_input(at, SmsInput::DebugColour { index, word })
                        .is_err()
            })
        });
        let previously_full = core::mem::replace(&mut self.lock_retry, full);
        full && !previously_full
    }

    fn reset_colours(&mut self, system: &mut System<Sms>) -> Result<(), DebugError> {
        if self.originals.iter().flatten().count() > system.sms_input_slots_remaining() {
            return Err(DebugError::QueueFull);
        }
        let at = system.cut();
        for (index, original) in (0_u8..32).zip(self.originals) {
            if let Some(word) = original {
                system
                    .submit_input(at, SmsInput::DebugColour { index, word })
                    .map_err(submit_error)?;
            }
        }
        self.originals.fill(None);
        self.locks.fill(None);
        Ok(())
    }
}

fn palette_word(system: &System<Sms>, index: u8) -> u16 {
    let v = system.sms_debug_vdp();
    let index = usize::from(index);
    if system.sms_board().is_gg() {
        u16::from_le_bytes([v.cram[index * 2], v.cram[index * 2 + 1]])
    } else {
        u16::from(v.cram[index])
    }
}

fn location(system: &System<Sms>, pc: u32) -> Location {
    let pc = u16::try_from(pc).expect("Z80 address");
    let (bytes, complete) =
        listing::read_z80_instruction(pc, |address| system.sms_debug_byte(address));
    Location {
        pc: u32::from(pc),
        bytes,
        complete,
        label: None,
    }
}

impl crate::SmsSession {
    /// # Errors
    /// Refuses a closed integrity gate.
    pub fn pause_handle(&self) -> Result<PauseHandle, DebugError> {
        self.admit_sms_debug()?;
        Ok(self.staging.debug.pause.clone())
    }

    /// The active ADR-0005 integrity claim, if one is currently held.
    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<crate::IntegrityClaim> {
        self.integrity_gate.active_claim()
    }

    /// End the active integrity claim immediately. Re-entering requires a
    /// fresh cold boot so no claim spans a gap.
    pub const fn leave_integrity_claim(&mut self) {
        self.integrity_gate.leave();
    }

    /// Close or open the integrity gate. Delegates to
    /// [`Self::enter_integrity_claim`] on a clean cold boot; on a tainted or
    /// cheat-modified timeline, closes the mutation gate without minting a claim.
    ///
    /// # Errors
    /// Refuses a machine booted with Enhanced PSG active.
    pub fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            crate::IntegrityGate::check_enhanced_psg(self.settings.enhanced_psg())?;
            if self.integrity_gate.active_claim().is_some() {
                return Ok(());
            }
            if self
                .enter_integrity_claim(crate::IntegrityClaim::Hardcore)
                .is_err()
            {
                self.clear_cheats_for_integrity();
                self.staging.debug.loaded();
                self.staging.debug.exec.obs.rules.clear();
                self.staging.debug.exec.obs.faults = None;
                self.staging.debug.clear_palette_edits();
                self.system.sms_discard_debug_edits();
                self.disable_rewind();
                self.integrity_gate.force_without_claim();
            }
        } else {
            self.leave_integrity_claim();
        }
        Ok(())
    }

    /// Enter one of the clean-boot integrity claims in ADR-0005.
    ///
    /// # Errors
    /// Refuses Enhanced PSG, active cheats, or a machine without clean
    /// cold-boot provenance.
    pub fn enter_integrity_claim(
        &mut self,
        claim: crate::IntegrityClaim,
    ) -> Result<(), DebugError> {
        crate::IntegrityGate::check_enhanced_psg(self.settings.enhanced_psg())?;
        if !self.cheats.is_empty() {
            return Err(DebugError::IntegrityOption(
                "Cheats must be disabled for an integrity claim.",
            ));
        }
        self.integrity_gate.check_entry(self.cut().edge)?;
        crate::execution::check_session(self, claim)?;
        self.clear_cheats_for_integrity();
        self.staging.debug.loaded();
        self.staging.debug.exec.obs.rules.clear();
        self.staging.debug.exec.obs.faults = None;
        self.staging.debug.clear_palette_edits();
        self.system.sms_discard_debug_edits();
        self.disable_rewind();
        self.integrity_gate.enter(claim);
        Ok(())
    }

    /// # Errors
    /// Refuses invalid colours and a closed integrity gate or full event queue.
    pub fn edit_palette(&mut self, edit: PaletteEdit) -> Result<(), DebugError> {
        self.admit_sms_debug()?;
        match edit {
            PaletteEdit::ResetLocks => self.staging.debug.reset_colours(&mut self.system)?,
            PaletteEdit::Set {
                index,
                word,
                locked,
            } => {
                self.system
                    .submit_input(self.cut(), SmsInput::DebugColour { index, word })
                    .map_err(submit_error)?;
                let original = &mut self.staging.debug.originals[usize::from(index)];
                original.get_or_insert_with(|| palette_word(&self.system, index));
                self.staging.debug.locks[usize::from(index)] = locked.then_some(word);
                self.integrity_gate.record_outside_write();
            }
        }
        // The picture that the host holds has the old colours.
        self.staging.eyes.forget_shown();
        Ok(())
    }

    fn admit_sms_debug(&self) -> Result<(), DebugError> {
        if self.board().is_discrete_ti() {
            return Err(DebugError::Refused);
        }
        self.integrity_gate.check().map_err(|_| DebugError::Refused)
    }

    /// Apply one physical memory edit at the current cut (docs/debug-mutation.md
    /// §2). An edit that leaves the memory as it was counts nothing.
    fn write_storage(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.admit_sms_debug()?;
        self.system
            .state()
            .canonical()
            .map_err(|_| DebugError::Refused)?;
        let &(.., memory) = STORAGE
            .iter()
            .find(|&&(id, ..)| id == space)
            .ok_or(DebugError::Unsupported)?;
        if matches!(memory, SmsDebugMemory::Rom) {
            return Err(DebugError::Refused);
        }
        let len = self.system.sms_debug_memory(memory).len();
        if len == 0 {
            return Err(DebugError::Unavailable);
        }
        let start = usize::try_from(address)
            .ok()
            .filter(|start| {
                bytes.len() <= super::mutation::MAX_SINGLE_TXN_BYTES
                    && start.checked_add(bytes.len()).is_some_and(|end| end <= len)
            })
            .ok_or(DebugError::InvalidTarget)?;
        if self
            .system
            .sms_debug_write(memory, start, bytes)
            .map_err(|_| DebugError::Refused)?
        {
            self.integrity_gate.record_outside_write();
            self.staging.debug.cancel_step();
            self.staging.debug.exec.invalidate_history();
            // The picture that the host holds shows the old video memory.
            if matches!(memory, SmsDebugMemory::Vram | SmsDebugMemory::Cram) {
                self.staging.eyes.forget_shown();
            }
        }
        Ok(())
    }

    fn install_sms_rule(&mut self, rule: Rule, old: Option<RuleId>) -> Result<RuleId, DebugError> {
        self.admit_sms_debug()?;
        let valid = match &rule.selector {
            RuleSelector::Instruction { pc } => rule.source == Z80 && *pc <= 0xffff,
            RuleSelector::Access {
                space: AccessSpace::Architectural(space),
                addresses,
                kind,
                lanes,
                phase,
                value,
                status,
                action: top_host_api::RuleAction::Stop,
            } => {
                let bound = match *space {
                    Z80_SPACE => 0xffff,
                    PORTS if *kind != AccessKind::Execute => 0xff,
                    _ => return Err(DebugError::Unsupported),
                };
                rule.source == Z80
                    && !addresses.is_empty()
                    && *addresses.end() <= bound
                    && *lanes == 1
                    && status.is_none_or(|v| *phase == AccessPhase::Post && matches!(v, 0 | 2))
                    && value.is_none_or(|v| *phase == AccessPhase::Post && v <= 255)
            }
            RuleSelector::Field { .. } => rule.source == VDP,
            _ => return Err(DebugError::Unsupported),
        };
        if !valid {
            return Err(DebugError::InvalidTarget);
        }
        let debug = &mut self.staging.debug;
        if old.is_some_and(|id| !debug.exec.obs.rules.contains_key(&id)) {
            return Err(DebugError::UnknownRule);
        }
        let id = debug.allocate()?;
        if let Some(old) = old {
            debug.exec.obs.rules.remove(&old);
            debug.exec.invalidate_rule(old);
        }
        debug.exec.obs.rules.insert(id, rule);
        Ok(id)
    }
}

fn submit_error(error: SubmitError) -> DebugError {
    match error {
        SubmitError::Full => DebugError::QueueFull,
        _ => DebugError::InvalidTarget,
    }
}

fn storage(system: &System<Sms>, space: AddressSpace) -> Option<&[u8]> {
    let index = STORAGE.iter().position(|&(id, ..)| id == space)?;
    Some(system.sms_debug_memory(STORAGE[index].2))
}

impl SmsProbeExt for crate::SmsSession {
    fn sms_faults_tracking(&self) -> Option<bool> {
        self.admit_sms_debug().ok()?;
        Some(self.staging.debug.exec.obs.faults.is_some())
    }

    fn set_sms_faults(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_sms_debug()?;
        let game_gear = self.board().is_gg();
        let faults = &mut self.staging.debug.exec.obs.faults;
        if enabled != faults.is_some() {
            *faults = enabled.then(|| Spacing::new(game_gear));
        }
        Ok(())
    }

    fn sms_faults_view(&self) -> Result<SmsFaultsView, DebugError> {
        self.admit_sms_debug()?;
        self.staging
            .debug
            .exec
            .obs
            .faults
            .as_ref()
            .map(Spacing::view)
            .ok_or(DebugError::Unavailable)
    }

    fn clear_sms_faults(&mut self) -> Result<(), DebugError> {
        self.admit_sms_debug()?;
        self.staging
            .debug
            .exec
            .obs
            .faults
            .as_mut()
            .map(Spacing::clear)
            .ok_or(DebugError::Unavailable)
    }
}

impl Probe for crate::SmsSession {
    fn sms_ext(&self) -> Option<&dyn SmsProbeExt> {
        Some(self)
    }
    fn sms_ext_mut(&mut self) -> Option<&mut dyn SmsProbeExt> {
        Some(self)
    }
    fn sms_vdp(&self) -> Option<SmsVdpDebug<'_>> {
        self.admit_sms_debug().ok()?;
        let v = self.system.sms_debug_vdp();
        Some(SmsVdpDebug {
            revision: match v.revision {
                SmsVdpRevision::Sms1 => top_host_api::SmsVdpRevision::Sms1,
                SmsVdpRevision::Sms2 => top_host_api::SmsVdpRevision::Sms2,
                SmsVdpRevision::GameGear3155377 => top_host_api::SmsVdpRevision::GameGear,
            },
            vram: v.vram,
            cram: v.cram,
            registers: v.registers,
            raster: v.raster,
            height: v.height,
            status: v.status,
            irq: v.irq,
            address: v.address,
            read_buffer: v.read_buffer,
            second_command_byte: v.second_command_byte,
            h_latch: v.h_latch,
            colour_latch: v.colour_latch,
            sprite_line: v.sprite_line,
            sprite_selected: v.sprite_selected,
        })
    }

    fn vdp_palette_locks(&self) -> [Option<u16>; 64] {
        let mut locks = [None; 64];
        locks[..32].copy_from_slice(&self.staging.debug.locks);
        locks
    }

    fn cpus(&self) -> &[DebugCpu] {
        &CPUS
    }
    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(VDP, "VDP"), (Z80, "Z80")]
    }
    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &SPACES
    }
    fn io_space(&self, master: SourceId) -> Option<AddressSpace> {
        (master == Z80).then_some(PORTS)
    }
    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        Some(storage(&self.system, space)?.len() as u64)
    }
    fn editable_spaces(&self) -> Vec<AddressSpace> {
        let mut spaces = self.searchable_spaces();
        spaces.retain(|&space| space != STORAGE[0].0);
        spaces
    }
    /// The search also reads the cartridge ROM, which takes no edit.
    fn searchable_spaces(&self) -> Vec<AddressSpace> {
        if self.admit_sms_debug().is_err() {
            return Vec::new();
        }
        STORAGE
            .iter()
            .filter(|&&(.., memory)| !self.system.sms_debug_memory(memory).is_empty())
            .map(|&(id, ..)| id)
            .collect()
    }
    fn field_info(&self) -> Option<top_host_api::FieldInfo> {
        self.field_info
    }
    fn armed(&self) -> bool {
        self.staging.debug.exec.obs.step.is_some()
            || !self.staging.debug.exec.obs.rules.is_empty()
            || self.staging.debug.locks.iter().any(Option::is_some)
    }
    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.staging
            .debug
            .exec
            .obs
            .rules
            .iter()
            .map(|(&id, rule)| (id, rule.clone()))
            .collect()
    }
    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.install_sms_rule(rule, None)
    }
    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.install_sms_rule(rule, Some(id))
    }
    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.admit_sms_debug()?;
        let debug = &mut self.staging.debug;
        if debug.exec.obs.step.is_some_and(|(step, _)| step == id) {
            debug.cancel_step();
        } else {
            debug
                .exec
                .obs
                .rules
                .remove(&id)
                .ok_or(DebugError::UnknownRule)?;
            debug.exec.invalidate_rule(id);
        }
        Ok(())
    }
    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        self.admit_sms_debug()?;
        if unit.navigation_cpu().is_some()
            || matches!(
                unit,
                StepUnit::Beam(_)
                    | StepUnit::Source { .. }
                    | StepUnit::MariaZone
                    | StepUnit::MariaDli
                    | StepUnit::BranchAndDelaySlot { .. }
            )
        {
            return Err(DebugError::Unsupported);
        }
        if matches!(unit, StepUnit::Instruction { master } if master != Z80) {
            return Err(DebugError::InvalidTarget);
        }
        let debug = &mut self.staging.debug;
        let id = debug.allocate()?;
        debug.cancel_step();
        debug.exec.obs.step = Some((id, unit));
        Ok(id)
    }
    fn pause(&mut self) -> Result<Time, DebugError> {
        self.admit_sms_debug()?;
        self.staging.debug.take_pause();
        self.staging.debug.take_field_pause();
        Ok(self.cut())
    }
    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        self.admit_sms_debug()?;
        let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let end = start
            .checked_add(out.len())
            .ok_or(DebugError::InvalidTarget)?;
        if space == Z80_SPACE {
            if end > 65_536 {
                return Err(DebugError::InvalidTarget);
            }
            for (dst, address) in out.iter_mut().zip(start..end) {
                *dst = self.system.sms_debug_byte(u16::try_from(address).unwrap());
            }
        } else {
            let bytes = storage(&self.system, space).ok_or(DebugError::Unsupported)?;
            out.copy_from_slice(bytes.get(start..end).ok_or(DebugError::Unavailable)?);
        }
        Ok(())
    }
    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        self.admit_sms_debug()?;
        if master != Z80 {
            return Err(DebugError::InvalidTarget);
        }
        Ok(z80_registers(self.system.sms_debug_registers()))
    }
    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        self.admit_sms_debug()?;
        if master != Z80 {
            return Err(DebugError::InvalidTarget);
        }
        self.system
            .sms_debug_pc()
            .map(|pc| location(&self.system, u32::from(pc)))
            .ok_or(DebugError::Unavailable)
    }
    fn listing(
        &self,
        master: SourceId,
        mut pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        self.admit_sms_debug()?;
        if master != Z80 || pc > 0xffff {
            return Err(DebugError::InvalidTarget);
        }
        let mut lines = Vec::new();
        for _ in 0..rows {
            let location = location(&self.system, pc);
            let Some(row) = listing::decode(Cpu::Z80, pc, &location.bytes) else {
                break;
            };
            let next = (pc + u32::try_from(row.bytes.len()).unwrap()) & 0xffff;
            let text = row.instruction;
            lines.push(ListingLine {
                pc,
                bytes: location.bytes,
                label: None,
                text,
                target: None,
            });
            pc = next;
        }
        Ok(lines)
    }
    fn memory_search_start(
        &mut self,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_sms_debug()?;
        let bytes = storage(&self.system, request.space).ok_or(DebugError::InvalidTarget)?;
        let search = Search::start(request, self.cut(), bytes)?;
        let summary = search.summary();
        self.staging.debug.search = Some(search);
        Ok(summary)
    }
    fn memory_search_refine(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_sms_debug()?;
        let cut = self.cut();
        let search = self
            .staging
            .debug
            .search
            .as_mut()
            .ok_or(DebugError::Unavailable)?;
        let bytes = storage(&self.system, search.space()).ok_or(DebugError::Unavailable)?;
        search.refine(refinement, cut, bytes)
    }
    fn memory_search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.admit_sms_debug()?;
        let search = self.staging.debug.search.as_ref();
        search.ok_or(DebugError::Unavailable)?.page(offset, limit)
    }
    fn memory_search_clear(&mut self) -> Result<(), DebugError> {
        self.admit_sms_debug()?;
        self.staging.debug.search = None;
        Ok(())
    }
    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn write(
        &mut self,
        space: AddressSpace,
        address: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError> {
        self.admit_sms_debug()?;
        if space != STORAGE[3].0 {
            return Err(DebugError::Unsupported);
        }
        // CRAM edits address palette entries, with the full packed colour in value.
        if lanes != if self.board().is_gg() { 3 } else { 1 } {
            return Err(DebugError::InvalidTarget);
        }
        let index = u8::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let word = u16::try_from(value).map_err(|_| DebugError::InvalidTarget)?;
        self.system
            .submit_input(at, SmsInput::DebugColour { index, word })
            .map_err(submit_error)?;
        self.integrity_gate.record_outside_write();
        Ok(())
    }
    fn write_bytes(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        self.admit_sms_debug()?;
        let cut = self.cut();
        if at.domain != cut.domain || at.edge > cut.edge {
            return Err(DebugError::InvalidTarget);
        }
        if at != cut {
            return Err(DebugError::Refused);
        }
        self.write_storage(space, address, bytes)
    }
    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.write_storage(space, address, bytes)
    }
}
