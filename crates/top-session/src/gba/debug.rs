// SPDX-License-Identifier: MPL-2.0
//! Shared typed ARM, physical bus, and stopped-cut debugger facade (ADR-0034).

mod capture;
mod cdl;
mod flow;
mod panels;
mod probe;
mod symbols;

use alloc::{collections::VecDeque, vec::Vec};
use flow::{Flow, ReturnSite, T};
use top_core::{
    CycleKind, ProbeEvent,
    gba::{
        ArmDebugEvent, GbaCut, GbaDebugExt, GbaDebugView, GbaDebugWrite, GbaEvent, GbaExt,
        GbaFieldExt, GbaGrant, GbaProbeSink, GbaRegion, GbaSnapshot, GbaStop, GbaTimebase,
        GbaWriter, MutationError, PeekError, Size,
    },
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, DebugError, DebugStop, GBA_ARM, GBA_ARM_BUS, GbaWatch,
    Rule, RuleId, StepUnit, StopDetail, StopReason, Time,
};

use super::{GbaRunError, GbaSession};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbaDebugRule {
    Pc(u32),
    Retire,
    Watch {
        start: u32,
        end: u32,
        kind: AccessKind,
        width: Option<Size>,
        value: Option<u32>,
    },
    Exception {
        irq: bool,
    },
    ArmAccess {
        address: u32,
        kind: CycleKind,
        completion: bool,
    },
    Beat {
        address: u32,
        writer: GbaWriter,
        completion: bool,
    },
}

impl GbaDebugRule {
    fn matches(self, event: GbaEvent) -> bool {
        match (self, event) {
            (
                Self::Pc(wanted),
                GbaEvent::Arm {
                    event: ProbeEvent::Insn { pc, .. },
                    ..
                },
            ) => wanted == pc,
            (Self::Retire, GbaEvent::Retired { .. }) => true,
            (
                Self::Watch {
                    start,
                    end,
                    kind,
                    width,
                    value,
                },
                event,
            ) if start <= end => {
                let watch = GbaWatch {
                    addresses: start..=end,
                    kind,
                    width,
                    value,
                };
                Access::from_event(event).is_some_and(|access| access.matches(&watch, 0))
            }
            (Self::Exception { irq }, event) => {
                handler_vector(event).is_some_and(|pc| irq == (pc == 0x18))
            }
            (
                Self::ArmAccess {
                    address,
                    kind,
                    completion: false,
                },
                GbaEvent::Arm {
                    event:
                        ProbeEvent::Before {
                            addr, kind: actual, ..
                        },
                    ..
                },
            )
            | (
                Self::ArmAccess {
                    address,
                    kind,
                    completion: true,
                },
                GbaEvent::Arm {
                    event:
                        ProbeEvent::After {
                            addr, kind: actual, ..
                        },
                    ..
                },
            ) => address == addr && kind == actual,
            (
                Self::Beat {
                    address,
                    writer,
                    completion: false,
                },
                GbaEvent::BeforeBeat(beat),
            )
            | (
                Self::Beat {
                    address,
                    writer,
                    completion: true,
                },
                GbaEvent::Beat(beat),
            ) => address == beat.address && writer == beat.writer,
            _ => false,
        }
    }
}

#[derive(Clone, Copy)]
struct Access {
    addr: u32,
    kind: AccessKind,
    size: Size,
    value: u32,
}

impl Access {
    fn from_event(event: GbaEvent) -> Option<Self> {
        match event {
            GbaEvent::Flow {
                event: ArmDebugEvent::Instruction { context, opcode },
                ..
            } => Some(Self {
                addr: context.pc,
                kind: AccessKind::Execute,
                size: if context.cpsr & T == 0 {
                    Size::Long
                } else {
                    Size::Word
                },
                value: opcode,
            }),
            GbaEvent::Arm {
                event:
                    ProbeEvent::After {
                        addr,
                        size,
                        kind,
                        data,
                        ..
                    },
                ..
            } if kind != CycleKind::Fetch => Some(Self {
                addr,
                kind: if kind.is_write() {
                    AccessKind::Write
                } else {
                    AccessKind::Read
                },
                size,
                value: data
                    & match size {
                        Size::Byte => 0xff,
                        Size::Word => 0xffff,
                        Size::Long => u32::MAX,
                    },
            }),
            _ => None,
        }
    }

    fn width(self) -> u32 {
        u32::from(self.size as u8)
    }

    fn lanes(self) -> u8 {
        let start = (self.addr & 3) & !(self.width() - 1);
        ((1_u8 << self.width()) - 1) << start
    }

    fn matches(self, watch: &GbaWatch, lanes: u8) -> bool {
        self.kind == watch.kind
            && self.addr <= *watch.addresses.end()
            && self.addr.saturating_add(self.width() - 1) >= *watch.addresses.start()
            && watch.width.is_none_or(|width| width == self.size)
            && watch.value.is_none_or(|value| value == self.value)
            && (lanes == 0 || lanes & self.lanes() != 0)
    }

    fn detail(self) -> StopDetail {
        StopDetail::Access {
            space: AccessSpace::Architectural(GBA_ARM_BUS),
            address: u64::from(self.addr),
            kind: self.kind,
            lanes: self.lanes(),
            phase: if self.kind == AccessKind::Execute {
                AccessPhase::Pre
            } else {
                AccessPhase::Post
            },
            value: Some(u64::from(self.value)),
            status: None,
        }
    }
}

fn handler_vector(event: GbaEvent) -> Option<u32> {
    match event {
        GbaEvent::Arm {
            event: ProbeEvent::HandlerEntry { pc, .. },
            ..
        } => Some(pc),
        _ => None,
    }
}

enum Selector {
    Pc(u32),
    Source(Vec<u32>),
    Watch(GbaWatch, u8),
}

impl Selector {
    fn detail(&self, event: GbaEvent) -> Option<StopDetail> {
        match self {
            Self::Pc(_) | Self::Source(_) => match event {
                GbaEvent::Arm {
                    event: ProbeEvent::Insn { pc, .. },
                    ..
                } if match self {
                    Self::Pc(wanted) => pc == *wanted,
                    Self::Source(pcs) => pcs.contains(&pc),
                    Self::Watch(..) => false,
                } =>
                {
                    Some(StopDetail::Instruction { pc })
                }
                _ => None,
            },
            Self::Watch(watch, lanes) => {
                let access = Access::from_event(event)?;
                access.matches(watch, *lanes).then(|| access.detail())
            }
        }
    }
}

struct HostRule {
    id: RuleId,
    rule: Rule,
    selector: Selector,
}

#[derive(Clone, Copy)]
enum Goal {
    Retire,
    Return(ReturnSite),
    Pc(u32),
    Source(u32),
}

#[derive(Clone, Copy)]
struct Step {
    id: RuleId,
    unit: StepUnit,
    goal: Goal,
    fields: u8,
}

const STEP_LIMIT: u8 = 8;
const EXCEPTION_STOP_ID: RuleId = RuleId::MAX;

impl Step {
    fn reached(self, event: GbaEvent, symbols: &top_probe::symbols::gba::GbaSymbols) -> bool {
        match (self.goal, event) {
            (Goal::Retire, GbaEvent::Retired { .. }) => true,
            (
                Goal::Source(start),
                GbaEvent::Arm {
                    event: ProbeEvent::Insn { pc, .. },
                    ..
                },
            ) => symbols
                .source()
                .line_for(pc)
                .is_some_and(|line| Some(line) != symbols.source().line_for(start)),
            // IRQ acceptance preempts the instruction. The handler boundary
            // completes the step even though the preempted opcode never retires.
            (Goal::Retire, event) => handler_vector(event) == Some(0x18),
            (
                Goal::Return(site),
                GbaEvent::Flow {
                    event: ArmDebugEvent::Instruction { context, .. },
                    ..
                },
            ) => site.matches(context),
            (
                Goal::Pc(wanted),
                GbaEvent::Arm {
                    event: ProbeEvent::Insn { pc, .. },
                    ..
                },
            ) => wanted == pc,
            _ => false,
        }
    }
}

/// One observer for all debugger clients. The trace is an opt-in bounded
/// history of accepted observations. Discovery never changes that history.
#[derive(Default)]
pub struct GbaDebugMux {
    rules: Vec<GbaDebugRule>,
    revision: u64,
    trace: VecDeque<GbaEvent>,
    trace_limit: usize,
    step: Option<Step>,
    host_rules: Vec<HostRule>,
    next_id: u64,
    host_stops: Vec<DebugStop>,
    irq: bool,
    exception: bool,
    flow: Flow,
    symbols: alloc::sync::Arc<top_probe::symbols::gba::GbaSymbols>,
    cdl: cdl::Cdl,
    capture: capture::Capture,
    last_stop: Option<GbaStop>,
    raster: panels::RasterCapture,
    pub(super) monitor: panels::AudioMonitor,
}

impl GbaDebugMux {
    pub fn set_rules(&mut self, rules: Vec<GbaDebugRule>) {
        self.rules = rules;
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn set_trace_limit(&mut self, limit: usize) {
        self.trace_limit = limit;
        while self.trace.len() > limit {
            self.trace.pop_front();
        }
    }

    pub fn step_instruction(&mut self) {
        self.step = Some(Step {
            id: 0,
            unit: StepUnit::Instruction { master: GBA_ARM },
            goal: Goal::Retire,
            fields: 0,
        });
    }

    pub fn drain_trace(&mut self) -> impl Iterator<Item = GbaEvent> + '_ {
        self.trace.drain(..)
    }

    #[must_use]
    pub const fn last_stop(&self) -> Option<&GbaStop> {
        self.last_stop.as_ref()
    }

    pub(super) fn clear_history(&mut self, cut: GbaCut) {
        self.trace.clear();
        self.last_stop = None;
        self.host_stops.clear();
        self.step = None;
        self.flow.clear();
        self.cdl.clear();
        self.raster.clear();
        self.monitor.clear();
        self.capture.clear(cut.into());
    }

    fn id(&mut self) -> Result<RuleId, DebugError> {
        self.next_id = self
            .next_id
            .checked_add(1)
            .filter(|id| *id != EXCEPTION_STOP_ID)
            .ok_or(DebugError::QueueFull)?;
        Ok(self.next_id)
    }

    fn exception_detail(&self, event: GbaEvent) -> Option<StopDetail> {
        let pc = handler_vector(event)?;
        (if pc == 0x18 { self.irq } else { self.exception }).then_some(StopDetail::HandlerEntry {
            pc,
            accepted_at: None,
        })
    }

    fn report(&mut self, stop: &GbaStop, field_finalized: bool) {
        self.host_stops.clear();
        let mut step_done = false;
        for &event in &stop.reasons {
            for rule in &self.host_rules {
                if let Some(detail) = rule.selector.detail(event) {
                    self.host_stops.push(host_stop(rule.id, event, detail));
                }
            }
            if let Some(detail) = self.exception_detail(event) {
                self.host_stops
                    .push(host_stop(EXCEPTION_STOP_ID, event, detail));
            }
            if let Some(step) = self.step
                && step.reached(event, &self.symbols)
            {
                self.host_stops
                    .push(host_stop(step.id, event, StopDetail::Step(step.unit)));
                step_done = true;
            }
        }
        if let Some(step) = &mut self.step
            && field_finalized
            && !step_done
        {
            step.fields = step.fields.saturating_add(1);
            if step.fields >= STEP_LIMIT {
                let mut hit = host_stop(
                    step.id,
                    GbaEvent::Retired {
                        at: stop.cut,
                        clock: 0,
                    },
                    StopDetail::StepLimit {
                        unit: step.unit,
                        fields: step.fields,
                    },
                );
                hit.pending = false;
                self.host_stops.push(hit);
                step_done = true;
            }
        }
        if step_done {
            self.step = None;
        }
    }
}

impl GbaProbeSink for GbaDebugMux {
    fn rules_revision(&self) -> u64 {
        self.revision
    }

    fn should_stop(&mut self, event: GbaEvent) -> bool {
        self.step
            .is_some_and(|step| step.reached(event, &self.symbols))
            || self.rules.iter().any(|rule| rule.matches(event))
            || self
                .host_rules
                .iter()
                .any(|rule| rule.selector.detail(event).is_some())
            || self.exception_detail(event).is_some()
    }

    fn raster_capture(&self) -> bool {
        self.raster.enabled
    }

    fn raster_events(&mut self, field: u64, line: u8, cycle: u16, events: &[GbaEvent]) {
        self.raster.observe(field, line, cycle, events);
    }

    fn audio_monitor(&self) -> bool {
        self.monitor.active()
    }

    fn monitor_audio_edge(
        &mut self,
        at: GbaCut,
        sound: &top_core::gba::Sound,
        pwm: Option<top_core::gba::sound::MonitorPwm>,
    ) {
        self.monitor.advance(at, sound, pwm);
    }

    fn committed(&mut self, event: GbaEvent) {
        if let GbaEvent::Flow { at, event, .. } = event {
            self.flow.observe(at, event);
        }
        self.cdl.observe(event);
        self.capture.observe(event, &self.flow);
        if self.trace_limit == 0 {
            return;
        }
        if self.trace.len() == self.trace_limit {
            self.trace.pop_front();
        }
        self.trace.push_back(event);
    }
}

impl GbaSession {
    /// Enable Exact observation through the shared multiplexer.
    ///
    /// # Errors
    /// Refuses restricted or movie-controlled sessions.
    pub fn debugger(&mut self) -> Result<&mut GbaDebugMux, top_host_api::EventError> {
        self.gate.check()?;
        if self.recording.is_some() || self.replay.is_some() {
            return Err(top_host_api::EventError::Refused);
        }
        self.inspected = true;
        Ok(self.debugger.get_or_insert_with(|| GbaDebugMux {
            symbols: self.symbols.clone(),
            ..GbaDebugMux::default()
        }))
    }

    /// Optionally capture byte writes at a guest-selected ARM bus address.
    /// The observed write still reaches the mapped device.
    ///
    /// # Errors
    /// Refuses restricted or movie-controlled sessions.
    pub fn set_guest_console(&mut self, address: Option<u32>) -> Result<(), DebugError> {
        let capture = &mut self.debugger().map_err(|_| DebugError::Refused)?.capture;
        if address != capture.console_address {
            capture.console_address = address;
            capture.console = address.map(|_| crate::debug::byte_console::ByteConsole::default());
        }
        Ok(())
    }

    pub fn detach_debugger(&mut self) {
        self.debugger = None;
        self.freezes.clear();
        self.debug_state = None;
    }

    #[must_use]
    pub fn debug_cpu(&self) -> GbaSnapshot {
        self.system.gba_cpu()
    }

    #[must_use]
    pub fn debug_pending_grant(&self) -> Option<GbaGrant> {
        self.system.gba_pending_grant()
    }

    #[must_use]
    pub fn debug_view(&self, region: GbaRegion) -> GbaDebugView<'_> {
        self.system.debug_view(region)
    }

    /// # Errors
    /// The sample must name the current cut.
    pub fn debug_peek(&self, at: GbaCut, address: u32, size: Size) -> Result<u32, PeekError> {
        self.system.debug_peek(at, address, size)
    }

    /// # Errors
    /// Writes require an admitted stopped cut and an open integrity gate.
    pub fn debug_write(&mut self, at: GbaCut, write: GbaDebugWrite) -> Result<(), MutationError> {
        self.gate.check().map_err(|_| MutationError::NoAdmission)?;
        if self.debugger.is_none() || self.recording.is_some() || self.replay.is_some() {
            return Err(MutationError::NoAdmission);
        }
        self.system.debug_write(at, write)?;
        if let Some(faults) = &mut self.faults {
            faults.invalidate_wram();
        }
        self.gate.record_outside_write();
        Ok(())
    }

    /// # Errors
    /// The target cannot precede the current cut.
    pub(super) fn run_debug(&mut self, target: GbaCut) -> Result<&GbaStop, GbaRunError> {
        let field = *self
            .capture
            .field
            .get_or_insert_with(|| self.system.gba_field());
        let cut = self.cut();
        let Some(mux) = &mut self.debugger else {
            return Err(GbaRunError::PastCut);
        };
        let state = self
            .debug_state
            .get_or_insert_with(|| self.system.gba_run_state());
        mux.host_stops.clear();
        mux.monitor.initialize(self.system.gba_sound(), cut);
        let mut sink = self.capture.sink_with_faults(self.faults.as_mut());
        let freezes: Vec<_> = self
            .freezes
            .iter()
            .map(|freeze| top_core::gba::GbaRamFreeze {
                region: if freeze.space == capture::EWRAM {
                    GbaRegion::Ewram
                } else {
                    GbaRegion::Iwram
                },
                offset: usize::try_from(freeze.address).unwrap_or_default(),
                bytes: &freeze.bytes,
            })
            .collect();
        let stop = self
            .system
            .run_gba_field_with_freezes(field, target, state, &mut sink, mux, &freezes)?;
        mux.monitor.retain(stop.cut);
        mux.capture.retain(stop.cut.into());
        if core::mem::take(&mut mux.capture.freeze_applied) {
            self.gate.record_outside_write();
        }
        mux.report(&stop, self.system.gba_field_target(field) == stop.cut);
        Ok(mux.last_stop.insert(stop))
    }

    pub(super) fn debugger_permitted(&self) -> bool {
        self.gate.check().is_ok() && self.recording.is_none() && self.replay.is_none()
    }

    pub(super) fn debugger_has_host_stop(&self) -> bool {
        self.debugger
            .as_ref()
            .is_some_and(|mux| !mux.host_stops.is_empty())
    }

    pub(super) fn debug_stop_reason(&self, field_finalized: bool) -> StopReason {
        let cut = self.cut();
        StopReason {
            cut: cut.into(),
            stops: self
                .debugger
                .as_ref()
                .map_or_else(Vec::new, |mux| mux.host_stops.clone()),
            device_errors: Vec::new(),
            step_pending: self.debugger.as_ref().is_some_and(|mux| mux.step.is_some()),
            field_target: self
                .capture
                .field
                .map_or(cut, |field| self.system.gba_field_target(field))
                .into(),
            field_finalized,
        }
    }

    /// Drive one bounded remote-debugger slice, including any completed field.
    ///
    /// # Errors
    /// Refuses restricted or movie-controlled sessions or an invalid machine cut.
    pub fn advance_debugger(&mut self) -> Result<Option<StopReason>, DebugError> {
        let slice = 4096 * GbaTimebase::MASTER_CYCLE;
        self.advance_debugger_to(GbaCut::new(self.cut().edge().saturating_add(slice)))
    }

    /// Drive one remote-debugger slice without crossing the caller's horizon.
    ///
    /// # Errors
    /// Refuses restricted or movie-controlled sessions or a past horizon.
    pub fn advance_debugger_to(
        &mut self,
        horizon: GbaCut,
    ) -> Result<Option<StopReason>, DebugError> {
        if horizon < self.cut() {
            return Err(DebugError::InvalidTarget);
        }
        self.debugger().map_err(|_| DebugError::Refused)?;
        let slice = 4096 * GbaTimebase::MASTER_CYCLE;
        let limit = horizon.min(GbaCut::new(self.cut().edge().saturating_add(slice)));
        let stopped = !self
            .run_debug(limit)
            .map_err(|_| DebugError::Unavailable)?
            .reasons
            .is_empty();
        let complete = self.adopt_field().is_some();
        if complete {
            self.retained_cut = self.cut();
        }
        let reason = self.debug_stop_reason(complete);
        Ok((stopped || !reason.stops.is_empty()).then_some(reason))
    }
}

fn host_stop(id: RuleId, event: GbaEvent, detail: StopDetail) -> DebugStop {
    DebugStop {
        source: GBA_ARM,
        at: Time::from(event.at()),
        rule_id: id,
        occurrence: 0,
        pending: !event.committed(),
        detail,
        location: None,
        activity: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instruction_step_completes_at_irq_entry_without_an_instruction_retirement() {
        let at = GbaCut::new(1200);
        let step = Step {
            id: 1,
            unit: StepUnit::Instruction { master: GBA_ARM },
            goal: Goal::Retire,
            fields: 0,
        };
        let entry = |pc| GbaEvent::Arm {
            at,
            event: ProbeEvent::HandlerEntry {
                master: 0,
                pc,
                at: at.edge(),
            },
            committed: true,
        };
        let symbols = top_probe::symbols::gba::GbaSymbols::default();
        assert!(!step.reached(GbaEvent::IrqRequest { at, bits: 8 }, &symbols));
        assert!(!step.reached(entry(8), &symbols));
        assert!(step.reached(entry(0x18), &symbols));
    }
}
