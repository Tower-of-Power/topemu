// SPDX-License-Identifier: MPL-2.0
//! Full native SNES CPU debugger for the S-CPU (65C816) and SPC700.
//!
//! All tools are opt-in and cost nothing when off: when no rule, step, call-stack
//! tracker, Code/Data Logger or guest-fault collector is active, `run_until` runs with the no-op `()`
//! observer. Armed runs route through the shared non-generic [`SharedObserver`]
//! path with zero new generic scheduler instantiations. Logical CPU watches stay
//! strictly separate from physical DMA/HDMA beats, peeks are side-effect-free,
//! and mutations follow `docs/debug-mutation.md`.

use alloc::{
    boxed::Box,
    collections::BTreeMap,
    string::{String, ToString},
    vec::Vec,
};
use top_core::{
    ProbeEvent, System, Time,
    snes::{
        BusBeat, CpuCycleKind, CpuCycleProposal, CpuDormant, CpuRegisters, CpuWidthFlags,
        DebugObserver, DebugRequest, DebugStop as CoreStop, DmaChannel, FaultEvent, Memory, Resume,
        Snes, SnesAddressMap, SpcCycle, SpcCycleRole, SpcHalt, SpcRegisters, StopOutcome,
        logical_access, spc_disassemble,
    },
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, BeamPosition, CallHistory, CdlConfig,
    CdlFlags, CdlSummary, CpuActivity, DebugCpu, DebugError, DebugStop, LastWriter, ListingLine,
    Location, MutationOrigin, Probe, Register, RegisterPoke, Rule, RuleAction, RuleId,
    RuleSelector, SourceId, StepUnit, StopDetail, StopReason, TraceCpuMask, TranscriptView,
    snes::{ARAM, CPU, CPU_MASK, DSP, LOGICAL, ROM, SMP, SMP_LOGICAL, SMP_MASK, SRAM, WRAM},
};
use top_probe::snes::{
    BusObserver, Decoded, decode_spc, decode_with_flags, matches_access, matches_execute,
    matches_spc_access,
};

use super::access_observer::SharedObserver;
use super::mutation::EntryKind;
use super::snes_cdl::{SnesCdl, SnesWidthHint};
use super::snes_faults::{Collector as FaultCollector, Faults};
use super::snes_mutation::SnesMutations;
use super::snes_stack::{
    SnesCallFrame, SnesCallKind, SnesCallStack, stack_above_cpu, stack_above_spc,
};

#[derive(Clone, Copy)]
pub(super) struct Step {
    unit: StepUnit,
    kind: StepKind,
}

impl Step {
    const fn master(self) -> SourceId {
        match self.kind {
            StepKind::Into(master)
            | StepKind::RunTo(master, _)
            | StepKind::Over { master, .. }
            | StepKind::Out { master, .. } => master,
        }
    }
}

#[derive(Clone, Copy)]
enum StepKind {
    Into(SourceId),
    RunTo(SourceId, u32),
    Over {
        master: SourceId,
        return_pc: u32,
        caller_sp: u16,
    },
    Out {
        master: SourceId,
        caller_sp: u16,
        emulation: bool,
    },
}

#[derive(Clone, Copy)]
struct CpuFetch {
    pc: u32,
    opcode: u8,
    caller_sp: u16,
    emulation: bool,
}

#[derive(Clone, Copy)]
struct SpcFetch {
    pc: u16,
    opcode: u8,
    caller_sp: u8,
}

pub struct SnesDebugSession {
    pub(super) system: System<Snes>,
    rules: BTreeMap<RuleId, Rule>,
    pub(super) step: Option<(RuleId, Step)>,
    pub(super) resume: Option<Resume>,
    next_id: RuleId,
    call_stack_enabled: bool,
    cpu_stack: SnesCallStack,
    smp_stack: SnesCallStack,
    cdl: Option<SnesCdl>,
    cdl_epoch: u64,
    pub(super) mutations: SnesMutations,
    pub(super) faults: Option<Box<Faults>>,
    cpu_pending_fetch: Option<CpuFetch>,
    cpu_pending_hw_irq: Option<(u32, u16)>,
    smp_pending_fetch: Option<SpcFetch>,
}

impl SnesDebugSession {
    #[must_use]
    pub fn new(system: System<Snes>) -> Self {
        Self {
            system,
            rules: BTreeMap::new(),
            step: None,
            resume: None,
            next_id: 1,
            call_stack_enabled: false,
            cpu_stack: SnesCallStack::new(true),
            smp_stack: SnesCallStack::new(false),
            cdl: None,
            cdl_epoch: 0,
            mutations: SnesMutations::default(),
            faults: None,
            cpu_pending_fetch: None,
            cpu_pending_hw_irq: None,
            smp_pending_fetch: None,
        }
    }

    #[must_use]
    pub fn system(&self) -> &System<Snes> {
        &self.system
    }

    #[must_use]
    pub fn into_system(self) -> System<Snes> {
        self.system
    }

    /// Whether a rule, step, call-stack tracker, CDL collector or guest-fault
    /// collector needs the shared observer on the next run.
    #[must_use]
    pub fn is_observing(&self) -> bool {
        self.step.is_some()
            || !self.rules.is_empty()
            || self.call_stack_enabled
            || self.cdl.is_some()
            || self.faults.is_some()
    }

    /// Whether opt-in observed call-stack tracking is currently enabled.
    #[must_use]
    pub const fn call_stack_tracking(&self) -> bool {
        self.call_stack_enabled
    }

    /// Enable or disable opt-in observed call-stack tracking for both CPUs.
    /// Disabling discards retained frames and restores zero-cost execution.
    pub fn set_call_stack_tracking(&mut self, enabled: bool) {
        if self.call_stack_enabled == enabled {
            return;
        }
        self.call_stack_enabled = enabled;
        self.cpu_stack.clear();
        self.smp_stack.clear();
    }

    /// Clear retained call-stack frames and history without changing the enabled state.
    pub fn clear_call_stack(&mut self) {
        self.cpu_stack.clear();
        self.smp_stack.clear();
    }

    /// Active observed call-stack frames (outermost caller first) for `CPU` or `SMP`,
    /// or `None` when call-stack tracking is off or `master` is unknown.
    #[must_use]
    pub fn call_stack(&self, master: SourceId) -> Option<&[SnesCallFrame]> {
        if !self.call_stack_enabled {
            return None;
        }
        match master {
            CPU => Some(self.cpu_stack.frames()),
            SMP => Some(self.smp_stack.frames()),
            _ => None,
        }
    }

    /// CDL-recorded 65C816 `(E, M, X)` width hint at a 24-bit S-CPU address, when
    /// CDL is enabled and that physical byte has been executed.
    #[must_use]
    pub fn cdl_width_hint(&self, address: u32) -> Option<SnesWidthHint> {
        let cdl = self.cdl.as_ref()?;
        let backing = self.system.snes_backing(address)?;
        cdl.width_hint(backing)
    }

    /// Effective 65C816 width flags used to disassemble `address`: live CPU flags
    /// at the current PC, or CDL-assisted flags when an unambiguous hint exists
    /// for an off-PC address.
    #[must_use]
    pub fn effective_width_flags(&self, address: u32) -> CpuWidthFlags {
        let live = CpuWidthFlags::from_registers(self.system.snes_registers());
        if address == self.system.snes_pc() {
            return live;
        }
        self.cdl_width_hint(address)
            .map_or(live, |hint| hint.resolve(live))
    }

    /// Run the native probe to an exact master or resonator cut. A stop
    /// uses the shared host debugger wire types.
    ///
    /// # Errors
    /// Refuses a foreign or backward target or an unavailable continuation.
    pub fn run_until(&mut self, target: Time) -> Result<Option<StopReason>, DebugError> {
        self.run(target, None)
    }

    /// Run with a physical bus tap carrying PPU writes and DMA channel state.
    ///
    /// # Errors
    /// Refuses a foreign or backward target or an unavailable continuation.
    pub fn run_until_observed(
        &mut self,
        target: Time,
        strobe: &mut dyn FnMut(BusBeat),
    ) -> Result<Option<StopReason>, DebugError> {
        self.run(target, Some(strobe))
    }

    #[must_use]
    pub fn dma_channel(&self, channel: usize) -> Option<DmaChannel> {
        self.system.snes_dma_channel(channel)
    }

    fn run(
        &mut self,
        target: Time,
        strobe: Option<&mut dyn FnMut(BusBeat)>,
    ) -> Result<Option<StopReason>, DebugError> {
        self.sync_guest_diagnostics();
        let start_cut = self.system.cut();
        let outcome = if self.is_observing() {
            self.run_observed(target, strobe)
        } else {
            let request = DebugRequest {
                resume: self.resume,
                ..DebugRequest::default()
            };
            if let Some(strobe) = strobe {
                let mut idle = ();
                self.system.run_snes(
                    target,
                    request,
                    &mut BusObserver {
                        debugger: &mut idle,
                        strobe,
                    },
                )
            } else {
                self.system.run_snes(target, request, &mut ())
            }
        };
        if self.system.cut() != start_cut {
            self.mutations.mark_historical();
        }
        match outcome {
            StopOutcome::Stopped(stop) => {
                self.resume = stop.resume;
                let report = self.stop_report(target, stop);
                if !report.step_pending {
                    self.step = None;
                }
                Ok(Some(report))
            }
            StopOutcome::Reached(_) => {
                self.resume = None;
                Ok(None)
            }
            StopOutcome::InvalidTarget => Err(DebugError::InvalidTarget),
            StopOutcome::InvalidResume | StopOutcome::StateError(_) => Err(DebugError::Unavailable),
        }
    }

    fn run_observed(
        &mut self,
        target: Time,
        strobe: Option<&mut dyn FnMut(BusBeat)>,
    ) -> StopOutcome {
        let mut pcs: Vec<u32> = self
            .rules
            .values()
            .filter_map(|rule| match rule.selector {
                RuleSelector::Instruction { pc } if rule.source == CPU => Some(pc),
                _ => None,
            })
            .collect();
        if let Some((
            _,
            Step {
                kind: StepKind::RunTo(CPU, pc),
                ..
            },
        )) = self.step
        {
            pcs.push(pc);
        }
        let mut apu_pcs: Vec<u16> = self
            .rules
            .values()
            .filter_map(|rule| match rule.selector {
                RuleSelector::Instruction { pc } if rule.source == SMP => u16::try_from(pc).ok(),
                _ => None,
            })
            .collect();
        if let Some((
            _,
            Step {
                kind: StepKind::RunTo(SMP, pc),
                ..
            },
        )) = self.step
            && let Ok(pc) = u16::try_from(pc)
        {
            apu_pcs.push(pc);
        }
        let has_smp_data_watch = self.rules.values().any(|rule| {
            rule.source == SMP
                && matches!(
                    rule.selector,
                    RuleSelector::Access {
                        kind: AccessKind::Read | AccessKind::Write,
                        ..
                    }
                )
        });
        let address_map = self.system.snes_address_map();
        let request = DebugRequest {
            pcs: &pcs,
            step: self
                .step
                .is_some_and(|(_, step)| matches!(step.kind, StepKind::Into(CPU))),
            apu_pcs: &apu_pcs,
            apu_step: self
                .step
                .is_some_and(|(_, step)| matches!(step.kind, StepKind::Into(SMP))),
            resume: self.resume,
            ..DebugRequest::default()
        };
        let (probe, faults) = self.faults.as_deref_mut().map_or((None, None), |faults| {
            (Some(&mut faults.probe), Some(&mut faults.collector))
        });
        let mut observer = SnesObserver {
            rules: &self.rules,
            step: self.step.map(|(_, step)| step),
            address_map,
            call_stack_enabled: self.call_stack_enabled,
            cpu_stack: &mut self.cpu_stack,
            smp_stack: &mut self.smp_stack,
            cdl: self.cdl.as_mut(),
            cpu_pending_fetch: &mut self.cpu_pending_fetch,
            cpu_pending_hw_irq: &mut self.cpu_pending_hw_irq,
            smp_pending_fetch: &mut self.smp_pending_fetch,
            has_smp_data_watch,
            faults,
        };
        let mut debugger = SharedObserver::snes(&mut observer);
        if let Some(strobe) = strobe {
            self.system.run_snes_with_fault_probe(
                target,
                request,
                &mut BusObserver {
                    debugger: &mut debugger,
                    strobe,
                },
                probe,
            )
        } else {
            self.system
                .run_snes_with_fault_probe(target, request, &mut debugger, probe)
        }
    }

    #[allow(clippy::too_many_lines)]
    fn stop_report(&self, field_target: Time, stop: CoreStop) -> StopReason {
        let mut stops = Vec::new();
        let mut push_stop =
            |source, rule_id, at, pending, detail, activity: Option<CpuActivity>| {
                stops.push(DebugStop {
                    source,
                    at,
                    occurrence: 0,
                    rule_id,
                    pending,
                    detail,
                    location: self.location(source).ok(),
                    activity,
                });
            };

        if let Some(beat) = stop.reasons.access
            && let Some(event) = logical_access(beat)
        {
            for (&id, rule) in &self.rules {
                if cpu_watch_matches(rule, &event) {
                    let kind = if beat.write {
                        AccessKind::Write
                    } else {
                        AccessKind::Read
                    };
                    push_stop(
                        CPU,
                        id,
                        beat.at,
                        false,
                        StopDetail::Access {
                            space: AccessSpace::Architectural(LOGICAL),
                            address: u64::from(beat.address),
                            kind,
                            lanes: 1,
                            phase: AccessPhase::Post,
                            value: Some(u64::from(beat.data)),
                            status: None,
                        },
                        None,
                    );
                }
            }
        }

        if let Some((at, cycle)) = stop.reasons.apu_access {
            let (kind, role, addr, data) = match cycle {
                SpcCycle::Read(addr, data) => {
                    (AccessKind::Read, SpcCycleRole::DataRead, addr, data)
                }
                SpcCycle::Write(addr, data) => {
                    (AccessKind::Write, SpcCycleRole::DataWrite, addr, data)
                }
                SpcCycle::Internal => (AccessKind::Read, SpcCycleRole::Internal, 0, 0),
            };
            for (&id, rule) in &self.rules {
                if smp_watch_matches(rule, cycle, role) {
                    push_stop(
                        SMP,
                        id,
                        at,
                        false,
                        StopDetail::Access {
                            space: AccessSpace::Architectural(SMP_LOGICAL),
                            address: u64::from(addr),
                            kind,
                            lanes: 1,
                            phase: AccessPhase::Post,
                            value: Some(u64::from(data)),
                            status: None,
                        },
                        None,
                    );
                }
            }
        }

        for (source, pc, retired) in [
            (CPU, stop.reasons.pc, stop.reasons.instruction_retired),
            (
                SMP,
                stop.reasons.apu_pc.map(u32::from),
                stop.reasons.apu_instruction_retired,
            ),
        ] {
            if let Some(pc) = pc {
                for (&id, rule) in &self.rules {
                    if rule.source != source {
                        continue;
                    }
                    match &rule.selector {
                        RuleSelector::Instruction { pc: address } if *address == pc => {
                            push_stop(
                                source,
                                id,
                                stop.cut,
                                true,
                                StopDetail::Instruction { pc },
                                None,
                            );
                        }
                        RuleSelector::Access {
                            space,
                            addresses,
                            kind: AccessKind::Execute,
                            ..
                        } if matches_execute(pc, addresses) => {
                            push_stop(
                                source,
                                id,
                                stop.cut,
                                true,
                                StopDetail::Access {
                                    space: *space,
                                    address: u64::from(pc),
                                    kind: AccessKind::Execute,
                                    lanes: 0,
                                    phase: AccessPhase::Post,
                                    value: None,
                                    status: None,
                                },
                                None,
                            );
                        }
                        _ => {}
                    }
                }
                if let Some((
                    id,
                    Step {
                        unit,
                        kind: StepKind::RunTo(master, target),
                    },
                )) = self.step
                    && source == master
                    && pc == target
                {
                    push_stop(source, id, stop.cut, true, StopDetail::Step(unit), None);
                }
            }
            if let Some(at) = retired
                && let Some((id, step)) = self.step
                && step.master() == source
                && !matches!(step.kind, StepKind::RunTo(..))
            {
                push_stop(source, id, at, false, StopDetail::Step(step.unit), None);
            }
        }

        if let Some((at, vector, _handler_pc)) = stop.reasons.cpu_interrupt
            && let Some((id, step)) = self.step
            && matches!(step.kind, StepKind::Into(CPU))
        {
            push_stop(
                CPU,
                id,
                at,
                false,
                StopDetail::Step(step.unit),
                Some(CpuActivity {
                    access: None,
                    address_registers: Vec::new(),
                    exception_vector: Some(vector.to_le_bytes()[0]),
                    interrupt_accepted: true,
                }),
            );
        }

        if let Some(at) = stop.reasons.cpu_wake
            && let Some((id, step)) = self.step
            && matches!(step.kind, StepKind::Into(CPU))
        {
            push_stop(CPU, id, at, false, StopDetail::Step(step.unit), None);
        }

        let step_pending = self
            .step
            .is_some_and(|(id, _)| stops.iter().all(|hit| hit.rule_id != id));
        StopReason {
            cut: stop.cut,
            stops,
            device_errors: Vec::new(),
            step_pending,
            field_target,
            field_finalized: false,
        }
    }

    fn allocate(&mut self) -> Result<RuleId, DebugError> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(DebugError::QueueFull)?;
        Ok(id)
    }

    fn decode_source(&self, master: SourceId, pc: u32) -> Option<Decoded> {
        match master {
            CPU => decode_with_flags(&self.system, pc, self.effective_width_flags(pc)),
            SMP => decode_spc(&self.system, pc),
            _ => None,
        }
    }

    fn validate_rule(rule: &Rule) -> Result<(), DebugError> {
        if !matches!(rule.source, CPU | SMP) {
            return Err(DebugError::InvalidTarget);
        }
        let max_addr: u64 = if rule.source == CPU {
            0xff_ffff
        } else {
            0xffff
        };
        let expected_space = if rule.source == CPU {
            AccessSpace::Architectural(LOGICAL)
        } else {
            AccessSpace::Architectural(SMP_LOGICAL)
        };
        match &rule.selector {
            RuleSelector::Instruction { pc } => {
                if u64::from(*pc) > max_addr {
                    return Err(DebugError::InvalidTarget);
                }
                Ok(())
            }
            RuleSelector::Access {
                space,
                addresses,
                kind,
                lanes,
                phase: AccessPhase::Post,
                value,
                status: None,
                action: RuleAction::Stop,
            } => {
                if *space != expected_space {
                    return Err(DebugError::Unsupported);
                }
                if addresses.is_empty() || *addresses.end() > max_addr {
                    return Err(DebugError::InvalidTarget);
                }
                let ok = match kind {
                    AccessKind::Execute => *lanes == 0 && value.is_none(),
                    AccessKind::Read | AccessKind::Write => {
                        *lanes == 1 && value.is_none_or(|v| v <= 0xff)
                    }
                };
                if ok {
                    Ok(())
                } else {
                    Err(DebugError::InvalidTarget)
                }
            }
            _ => Err(DebugError::Unsupported),
        }
    }
}

struct SnesObserver<'a> {
    rules: &'a BTreeMap<RuleId, Rule>,
    step: Option<Step>,
    address_map: SnesAddressMap,
    call_stack_enabled: bool,
    cpu_stack: &'a mut SnesCallStack,
    smp_stack: &'a mut SnesCallStack,
    cdl: Option<&'a mut SnesCdl>,
    cpu_pending_fetch: &'a mut Option<CpuFetch>,
    cpu_pending_hw_irq: &'a mut Option<(u32, u16)>,
    smp_pending_fetch: &'a mut Option<SpcFetch>,
    has_smp_data_watch: bool,
    faults: Option<&'a mut FaultCollector>,
}

impl DebugObserver for SnesObserver<'_> {
    fn wants_trace(&self) -> bool {
        self.call_stack_enabled
            || self.cdl.is_some()
            || self.step.is_some()
            || self.has_smp_data_watch
            || self.faults.is_some()
    }

    fn cpu_execute(&self, pc: u32) -> bool {
        self.rules.values().any(|rule| {
            rule.source == CPU
                && matches!(
                    &rule.selector,
                    RuleSelector::Access {
                        addresses,
                        kind: AccessKind::Execute,
                        ..
                    } if matches_execute(pc, addresses)
                )
        })
    }

    fn apu_execute(&self, pc: u16) -> bool {
        self.rules.values().any(|rule| {
            rule.source == SMP
                && matches!(
                    &rule.selector,
                    RuleSelector::Access {
                        addresses,
                        kind: AccessKind::Execute,
                        ..
                    } if matches_execute(u32::from(pc), addresses)
                )
        })
    }

    fn bus(&mut self, beat: BusBeat) {
        if beat.dma {
            return;
        }
        let Some(cdl) = self.cdl.as_deref_mut() else {
            return;
        };
        let Some(kind) = beat.kind else {
            return;
        };
        match kind {
            CpuCycleKind::ValidProgramRead => {
                cdl.record_cpu_operand(self.address_map.backing(beat.address));
            }
            CpuCycleKind::ValidDataRead => {
                cdl.record_cpu_data(self.address_map.backing(beat.address), false);
            }
            CpuCycleKind::ValidDataWrite => {
                cdl.record_cpu_data(self.address_map.backing(beat.address), true);
            }
            _ => {}
        }
    }

    fn fault(&mut self, event: FaultEvent) {
        if let Some(faults) = self.faults.as_deref_mut() {
            faults.board(event);
        }
    }

    fn cpu_access(&mut self, beat: BusBeat) -> bool {
        let Some(event) = logical_access(beat) else {
            return false;
        };
        self.rules
            .values()
            .any(|rule| cpu_watch_matches(rule, &event))
    }

    fn cpu_fetch(
        &mut self,
        _at: Time,
        pc: u32,
        opcode: u8,
        pins: CpuCycleProposal,
        pre_regs: CpuRegisters,
    ) {
        if let Some(faults) = self.faults.as_deref_mut() {
            faults.cpu_fetch(pc);
        }
        let flags = CpuWidthFlags {
            e: pins.emulation,
            m: pins.m_flag,
            x: pins.x_flag,
        };
        if let Some(cdl) = self.cdl.as_deref_mut() {
            cdl.record_cpu_fetch(self.address_map.backing(pc), flags);
        }
        *self.cpu_pending_fetch = Some(CpuFetch {
            pc,
            opcode,
            caller_sp: pre_regs.s,
            emulation: pre_regs.e,
        });
    }

    fn cpu_interrupt_start(&mut self, pre_pc: u32, pre_s: u16) {
        *self.cpu_pending_hw_irq = Some((pre_pc, pre_s));
    }

    fn cpu_retired(
        &mut self,
        at: Time,
        next_pc: u32,
        regs: CpuRegisters,
        _dormant: CpuDormant,
    ) -> bool {
        let fetched = self.cpu_pending_fetch.take();
        if self.call_stack_enabled
            && let Some(fetch) = fetched
        {
            match fetch.opcode {
                0x20 | 0xfc => {
                    let return_pc = (fetch.pc & 0xff_0000) | (fetch.pc.wrapping_add(3) & 0xffff);
                    self.cpu_stack.push_call(SnesCallFrame {
                        kind: SnesCallKind::Call,
                        call_pc: fetch.pc,
                        target_pc: next_pc,
                        return_pc,
                        caller_sp: fetch.caller_sp,
                        entry_sp: regs.s,
                        at: at.edge,
                    });
                }
                0x22 => {
                    let return_pc = (fetch.pc & 0xff_0000) | (fetch.pc.wrapping_add(4) & 0xffff);
                    self.cpu_stack.push_call(SnesCallFrame {
                        kind: SnesCallKind::LongCall,
                        call_pc: fetch.pc,
                        target_pc: next_pc,
                        return_pc,
                        caller_sp: fetch.caller_sp,
                        entry_sp: regs.s,
                        at: at.edge,
                    });
                }
                0x00 | 0x02 => {
                    let return_pc = (fetch.pc & 0xff_0000) | (fetch.pc.wrapping_add(2) & 0xffff);
                    self.cpu_stack.push_call(SnesCallFrame {
                        kind: SnesCallKind::SoftwareInterrupt(fetch.opcode),
                        call_pc: fetch.pc,
                        target_pc: next_pc,
                        return_pc,
                        caller_sp: fetch.caller_sp,
                        entry_sp: regs.s,
                        at: at.edge,
                    });
                }
                0x40 | 0x60 | 0x6b => {
                    self.cpu_stack
                        .pop_return(at.edge, next_pc, regs.s, fetch.emulation);
                }
                _ => {}
            }
        }
        match self.step.map(|step| step.kind) {
            Some(StepKind::Over {
                master: CPU,
                return_pc,
                caller_sp,
            }) => next_pc == return_pc && regs.s == caller_sp,
            Some(StepKind::Out {
                master: CPU,
                caller_sp,
                emulation,
            }) => {
                fetched.is_some_and(|fetch| matches!(fetch.opcode, 0x40 | 0x60 | 0x6b))
                    && stack_above_cpu(caller_sp, regs.s, emulation)
            }
            _ => false,
        }
    }

    fn cpu_interrupt(
        &mut self,
        at: Time,
        vector: u16,
        handler_pc: u32,
        regs: CpuRegisters,
    ) -> bool {
        let origin = self.cpu_pending_hw_irq.take();
        *self.cpu_pending_fetch = None;
        if vector == 0xfffc {
            if self.call_stack_enabled {
                self.cpu_stack.clear();
            }
            return matches!(self.step.map(|step| step.kind), Some(StepKind::Into(CPU)));
        }
        if self.call_stack_enabled {
            let (call_pc, caller_sp) = origin.unwrap_or((handler_pc, regs.s));
            self.cpu_stack.push_call(SnesCallFrame {
                kind: SnesCallKind::HardwareInterrupt(vector.to_le_bytes()[0]),
                call_pc,
                target_pc: handler_pc,
                return_pc: call_pc,
                caller_sp,
                entry_sp: regs.s,
                at: at.edge,
            });
        }
        matches!(self.step.map(|step| step.kind), Some(StepKind::Into(CPU)))
    }

    fn cpu_wake(&mut self, _at: Time, _next_pc: u32, _regs: CpuRegisters) -> bool {
        matches!(self.step.map(|step| step.kind), Some(StepKind::Into(CPU)))
    }

    fn apu_access(
        &mut self,
        at: Time,
        cycle: SpcCycle,
        role: SpcCycleRole,
        ipl_enabled: bool,
        pre_regs: SpcRegisters,
    ) -> bool {
        if let Some(cdl) = self.cdl.as_deref_mut() {
            cdl.record_spc_cycle(cycle, role, ipl_enabled);
        }
        if let Some(faults) = self.faults.as_deref_mut() {
            faults.spc(at, cycle, role, ipl_enabled, pre_regs.psw);
        }
        if role == SpcCycleRole::OpcodeFetch
            && let SpcCycle::Read(pc, opcode) = cycle
        {
            *self.smp_pending_fetch = Some(SpcFetch {
                pc,
                opcode,
                caller_sp: pre_regs.sp,
            });
        }
        self.has_smp_data_watch
            && self
                .rules
                .values()
                .any(|rule| smp_watch_matches(rule, cycle, role))
    }

    fn apu_retired(&mut self, at: Time, regs: SpcRegisters, _halted: Option<SpcHalt>) -> bool {
        let fetched = self.smp_pending_fetch.take();
        if self.call_stack_enabled
            && let Some(fetch) = fetched
        {
            let call = if fetch.opcode == 0x3f {
                Some((SnesCallKind::Call, 3u16))
            } else if fetch.opcode == 0x4f {
                Some((SnesCallKind::PageCall, 2u16))
            } else if fetch.opcode & 0x0f == 0x01 {
                Some((SnesCallKind::TableCall(fetch.opcode >> 4), 1u16))
            } else if fetch.opcode == 0x0f {
                Some((SnesCallKind::SoftwareInterrupt(0x0f), 1u16))
            } else {
                None
            };
            if let Some((kind, len)) = call {
                self.smp_stack.push_call(SnesCallFrame {
                    kind,
                    call_pc: u32::from(fetch.pc),
                    target_pc: u32::from(regs.pc),
                    return_pc: u32::from(fetch.pc.wrapping_add(len)),
                    caller_sp: u16::from(fetch.caller_sp),
                    entry_sp: u16::from(regs.sp),
                    at: at.edge,
                });
            } else if matches!(fetch.opcode, 0x6f | 0x7f) {
                self.smp_stack
                    .pop_return(at.edge, u32::from(regs.pc), u16::from(regs.sp), false);
            }
        }
        match self.step.map(|step| step.kind) {
            Some(StepKind::Over {
                master: SMP,
                return_pc,
                caller_sp,
            }) => u32::from(regs.pc) == return_pc && u16::from(regs.sp) == caller_sp,
            Some(StepKind::Out {
                master: SMP,
                caller_sp,
                ..
            }) => {
                fetched.is_some_and(|fetch| matches!(fetch.opcode, 0x6f | 0x7f))
                    && stack_above_spc(caller_sp.to_le_bytes()[0], regs.sp)
            }
            _ => false,
        }
    }

    fn apu_reset(&mut self, _at: Time) {
        if let Some(faults) = self.faults.as_deref_mut() {
            faults.reset();
        }
        *self.smp_pending_fetch = None;
        if self.call_stack_enabled {
            self.smp_stack.clear();
        }
    }
}

fn cpu_watch_matches(rule: &Rule, event: &ProbeEvent) -> bool {
    if rule.source != CPU {
        return false;
    }
    if let RuleSelector::Access {
        addresses,
        kind: kind @ (AccessKind::Read | AccessKind::Write),
        value,
        ..
    } = &rule.selector
    {
        matches_access(event, addresses, *kind == AccessKind::Write, *value)
    } else {
        false
    }
}

fn smp_watch_matches(rule: &Rule, cycle: SpcCycle, role: SpcCycleRole) -> bool {
    if rule.source != SMP {
        return false;
    }
    if let RuleSelector::Access {
        addresses,
        kind: kind @ (AccessKind::Read | AccessKind::Write),
        value,
        ..
    } = &rule.selector
    {
        matches_spc_access(cycle, role, addresses, *kind == AccessKind::Write, *value)
    } else {
        false
    }
}

fn memory(space: AddressSpace) -> Option<Memory> {
    match space {
        WRAM => Some(Memory::Wram),
        SRAM => Some(Memory::Sram),
        ROM => Some(Memory::Rom),
        ARAM => Some(Memory::Aram),
        _ => None,
    }
}

impl Probe for SnesDebugSession {
    fn call_history(&self, master: SourceId) -> Option<CallHistory> {
        if !self.call_stack_enabled {
            return None;
        }
        match master {
            CPU => Some(self.cpu_stack.history()),
            SMP => Some(self.smp_stack.history()),
            _ => None,
        }
    }

    fn cpus(&self) -> &[DebugCpu] {
        const CPUS: [DebugCpu; 2] = [
            DebugCpu {
                source: CPU,
                name: "S-CPU",
                address_digits: 6,
                space: LOGICAL,
                ram_start: 0x7e_0000,
            },
            DebugCpu {
                source: SMP,
                name: "SPC700",
                address_digits: 4,
                space: SMP_LOGICAL,
                ram_start: 0,
            },
        ];
        &CPUS
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(CPU, "S-CPU"), (SMP, "SPC700")]
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &[
            (LOGICAL, "S-CPU"),
            (WRAM, "WRAM"),
            (SRAM, "SRAM"),
            (ROM, "ROM"),
            (ARAM, "ARAM (physical)"),
            (SMP_LOGICAL, "SPC700 (logical)"),
            (DSP, "S-DSP registers"),
        ]
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        [WRAM, SRAM, ARAM]
            .into_iter()
            .filter(|&space| self.memory_len(space).is_some_and(|len| len != 0))
            .collect()
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        match space {
            SMP_LOGICAL => Some(0x1_0000),
            DSP => Some(128),
            _ => u64::try_from(self.system.snes_memory(memory(space)?).len()).ok(),
        }
    }

    fn beam(&self) -> Option<BeamPosition> {
        let beam = self.system.snes_beam();
        Some(BeamPosition {
            frame: beam.frame,
            line: beam.v,
            clock: beam.master_clock,
            held: false,
        })
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        let pc = match master {
            CPU => self.system.snes_pc(),
            SMP => u32::from(self.system.snes_spc_pc()),
            _ => return Err(DebugError::InvalidTarget),
        };
        let row = self
            .decode_source(master, pc)
            .ok_or(DebugError::Unavailable)?;
        Ok(Location {
            pc,
            bytes: row.bytes,
            complete: true,
            label: None,
        })
    }

    fn listing(
        &self,
        master: SourceId,
        mut pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        if !matches!(master, CPU | SMP) || rows > 4096 {
            return Err(DebugError::InvalidTarget);
        }
        (0..rows)
            .map(|_| {
                let row = self
                    .decode_source(master, pc)
                    .ok_or(DebugError::InvalidTarget)?;
                pc = row.next;
                Ok(ListingLine {
                    pc: row.pc,
                    bytes: row.bytes,
                    label: None,
                    text: row.text,
                    target: None,
                })
            })
            .collect()
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        match master {
            CPU => self
                .system
                .snes_disassemble_bytes_with_flags(pc, bytes, self.effective_width_flags(pc))
                .map(|op| op.to_string()),
            SMP => self
                .system
                .snes_spc_disassemble_bytes(u16::try_from(pc).ok()?, bytes)
                .map(|(_, text)| text),
            _ => None,
        }
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        if master == SMP {
            let reg = self.system.snes_spc_registers();
            return Ok([
                ("PC", u64::from(reg.pc), 16),
                ("A", reg.a.into(), 8),
                ("X", reg.x.into(), 8),
                ("Y", reg.y.into(), 8),
                ("SP", reg.sp.into(), 8),
                ("PSW", reg.psw.into(), 8),
            ]
            .into_iter()
            .map(|(name, value, bits)| Register { name, value, bits })
            .collect());
        }
        if master != CPU {
            return Err(DebugError::InvalidTarget);
        }
        let reg = self.system.snes_registers();
        let beam = self.system.snes_beam();
        Ok([
            ("PC", u64::from(reg.k) << 16 | u64::from(reg.pc), 24),
            ("A", reg.a.into(), 16),
            ("X", reg.x.into(), 16),
            ("Y", reg.y.into(), 16),
            ("S", reg.s.into(), 16),
            ("D", reg.d.into(), 16),
            ("DBR", reg.dbr.into(), 8),
            ("P", reg.p.into(), 8),
            ("E", reg.e.into(), 1),
            ("M", u64::from(reg.p & 0x20 != 0), 1),
            ("XF", u64::from(reg.p & 0x10 != 0), 1),
            ("V", beam.v.into(), 9),
            ("H", beam.h.into(), 9),
        ]
        .into_iter()
        .map(|(name, value, bits)| Register { name, value, bits })
        .collect())
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        let address = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let end = address
            .checked_add(out.len())
            .ok_or(DebugError::InvalidTarget)?;
        if let Some(region) = memory(space) {
            let bytes = self
                .system
                .snes_memory(region)
                .get(address..end)
                .ok_or(DebugError::InvalidTarget)?;
            out.copy_from_slice(bytes);
        } else if space == SMP_LOGICAL && end <= 0x1_0000 {
            for (addr, byte) in (address..end).zip(out) {
                *byte = self
                    .system
                    .snes_spc_peek(u16::try_from(addr).map_err(|_| DebugError::InvalidTarget)?);
            }
        } else if space == DSP && end <= 128 {
            for (addr, byte) in (address..end).zip(out) {
                *byte = self
                    .system
                    .snes_dsp_peek(u8::try_from(addr).map_err(|_| DebugError::InvalidTarget)?);
            }
        } else if space == LOGICAL && end <= 0x100_0000 {
            let start = u32::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
            for (addr, byte) in (start..).zip(out) {
                *byte = self
                    .system
                    .snes_peek(addr)
                    .ok_or(DebugError::InvalidTarget)?;
            }
        } else {
            return Err(DebugError::InvalidTarget);
        }
        Ok(())
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        Self::validate_rule(&rule)?;
        let id = self.allocate()?;
        self.rules.insert(id, rule);
        Ok(id)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        Self::validate_rule(&rule)?;
        if !self.rules.contains_key(&id) {
            return Err(DebugError::UnknownRule);
        }
        let fresh = self.allocate()?;
        let _ = self.rules.remove(&id);
        self.rules.insert(fresh, rule);
        Ok(fresh)
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        if self.step.is_some_and(|(step_id, _)| id == step_id) {
            self.step = None;
            self.resume = None;
        } else if self.rules.remove(&id).is_none() {
            return Err(DebugError::UnknownRule);
        }
        Ok(())
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.rules
            .iter()
            .map(|(id, rule)| (*id, rule.clone()))
            .collect()
    }

    fn armed(&self) -> bool {
        self.is_observing()
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        let kind = match unit {
            StepUnit::Instruction { master } if matches!(master, CPU | SMP) => {
                StepKind::Into(master)
            }
            StepUnit::RunTo { master: CPU, pc } if pc <= 0xff_ffff => StepKind::RunTo(CPU, pc),
            StepUnit::RunTo { master: SMP, pc } if u16::try_from(pc).is_ok() => {
                StepKind::RunTo(SMP, pc)
            }
            StepUnit::Over { master: CPU } => {
                if self.system.snes_at_instruction_start()
                    && self.system.snes_dormant() == CpuDormant::Running
                {
                    let pc = self.system.snes_pc();
                    if let Some((instr, _)) = self.system.snes_disassemble(pc)
                        && (instr.is_call() || instr.is_software_interrupt())
                    {
                        let return_pc = (pc & 0xff_0000)
                            | (pc.wrapping_add(u32::from(instr.byte_len())) & 0xffff);
                        StepKind::Over {
                            master: CPU,
                            return_pc,
                            caller_sp: self.system.snes_registers().s,
                        }
                    } else {
                        StepKind::Into(CPU)
                    }
                } else {
                    StepKind::Into(CPU)
                }
            }
            StepUnit::Over { master: SMP } => {
                if self.system.snes_spc_at_instruction_start()
                    && self.system.snes_spc_halted().is_none()
                {
                    let pc = self.system.snes_spc_pc();
                    let opcode = self.system.snes_spc_peek(pc);
                    if spc_disassemble::is_call(opcode)
                        || spc_disassemble::is_software_interrupt(opcode)
                    {
                        let len = spc_disassemble::instruction_len(opcode);
                        StepKind::Over {
                            master: SMP,
                            return_pc: u32::from(pc.wrapping_add(u16::from(len))),
                            caller_sp: u16::from(self.system.snes_spc_registers().sp),
                        }
                    } else {
                        StepKind::Into(SMP)
                    }
                } else {
                    StepKind::Into(SMP)
                }
            }
            StepUnit::Out { master: CPU } => {
                let regs = self.system.snes_registers();
                StepKind::Out {
                    master: CPU,
                    caller_sp: regs.s,
                    emulation: regs.e,
                }
            }
            StepUnit::Out { master: SMP } => StepKind::Out {
                master: SMP,
                caller_sp: u16::from(self.system.snes_spc_registers().sp),
                emulation: false,
            },
            StepUnit::Instruction { .. }
            | StepUnit::RunTo { .. }
            | StepUnit::Over { .. }
            | StepUnit::Out { .. } => return Err(DebugError::InvalidTarget),
            StepUnit::Line | StepUnit::Field | StepUnit::Beam(_) | StepUnit::Source { .. } => {
                return Err(DebugError::Unsupported);
            }
        };
        let id = self.allocate()?;
        self.step = Some((id, Step { unit, kind }));
        Ok(id)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.step = None;
        Ok(self.system.cut())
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
        self.gdb_write(space, address, lanes, value, at)
    }

    fn write_bytes(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        self.gdb_write_bytes(space, address, bytes, at)
    }

    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.edit_memory_with_origin(space, address, bytes, MutationOrigin::UserEdit)
    }

    fn undo_mutation(&mut self) -> Result<(), DebugError> {
        self.undo_or_redo(true)
    }

    fn redo_mutation(&mut self) -> Result<(), DebugError> {
        self.undo_or_redo(false)
    }

    fn mutation_transcript(&self) -> Option<TranscriptView> {
        Some(
            self.mutations
                .view(self.system.cut(), self.system.snes_debug_epoch()),
        )
    }

    fn poke_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        let _ = self.poke_registers_with_origin(
            pokes,
            MutationOrigin::RegisterPoke,
            EntryKind::Normal,
        )?;
        Ok(())
    }

    fn trace_cpus(&self) -> TraceCpuMask {
        CPU_MASK.union(SMP_MASK)
    }

    fn cdl_config(&self) -> Option<CdlConfig> {
        self.cdl.as_ref().map(SnesCdl::config)
    }

    fn set_cdl_logging(&mut self, config: Option<CdlConfig>) -> Result<(), DebugError> {
        match config {
            None => {
                if let Some(cdl) = self.cdl.take() {
                    self.cdl_epoch = cdl.epoch().wrapping_add(1);
                }
            }
            Some(config) if !SnesCdl::valid(config) => return Err(DebugError::InvalidTarget),
            Some(config) => {
                let rom_len = self.system.snes_memory(Memory::Rom).len();
                let sram_len = self.system.snes_memory(Memory::Sram).len();
                if let Some(cdl) = &mut self.cdl {
                    let next_epoch = cdl.epoch().wrapping_add(1);
                    if cdl.reconfigure(config, rom_len, sram_len, next_epoch) {
                        self.cdl_epoch = next_epoch;
                    }
                } else {
                    self.cdl = Some(SnesCdl::new(config, rom_len, sram_len, self.cdl_epoch));
                }
            }
        }
        Ok(())
    }

    fn cdl_read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        self.cdl
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .read(space, offset, len)
    }

    fn cdl_summary(&self) -> Result<CdlSummary, DebugError> {
        Ok(self.cdl.as_ref().map_or_else(
            || CdlSummary {
                epoch: self.cdl_epoch,
                ..CdlSummary::default()
            },
            SnesCdl::summary,
        ))
    }

    fn clear_cdl(&mut self) -> Result<(), DebugError> {
        let cdl = self.cdl.as_mut().ok_or(DebugError::Unavailable)?;
        self.cdl_epoch = cdl.epoch().wrapping_add(1);
        cdl.clear(self.cdl_epoch);
        Ok(())
    }
}
