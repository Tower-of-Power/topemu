// SPDX-License-Identifier: MPL-2.0
//! One observer and one retained history for the Atari 7800 debugger.
//!
//! Page collectors subscribe independently to the ordered board stream. Rules,
//! collector journals and recovery slots live outside the canonical machine.

use alloc::{boxed::Box, collections::BTreeMap, vec, vec::Vec};
use core::{any::Any, ops::ControlFlow};
use top_core::{
    Rewind, Time,
    a7800::{
        BoardEvent, DebugHit, DebugMatch, DebugObserver, DebugPhase, DebugRun, DebugWorkspace,
        RunError, Stop,
    },
};
use top_host_api::{
    A7800Device, A7800Page, A7800Probe, DebugError, DebugStop, DeviceFault, Diagnostic, Probe,
    Rule, RuleId, SourceId, StepUnit, StopDetail, StopReason,
};

use super::A7800Session;

pub mod audio;
mod collect;
pub mod cpu_bus;
mod disassembly;
pub mod display_list;
pub mod dma_budget;
pub mod graphics;
pub mod guest;
pub mod memory;
pub mod mutation;
pub mod symbols;

pub use collect::Capture;
use collect::{Collector as _, Collectors, Marks};

type Predicate = dyn Fn(BoardEvent) -> Option<(DebugPhase, StopDetail)> + Send + Sync;

pub(super) struct RuleCapture {
    pub(super) original: Rule,
    pub(super) matches: Box<Predicate>,
    pub(super) condition: Option<top_probe::expression::Expression>,
}

#[derive(Clone, Copy)]
pub(super) enum Step {
    Field {
        id: RuleId,
        target: Time,
    },
    Opcode {
        id: RuleId,
        unit: StepUnit,
        skip: Option<u16>,
        line: Option<(usize, u32)>,
        destination: Option<(u16, Option<u8>)>,
        return_progress: Option<ReturnProgress>,
    },
    Event {
        id: RuleId,
        unit: StepUnit,
        start: Time,
    },
}

#[derive(Clone, Copy, Default)]
pub(super) struct ReturnProgress {
    calls: u32,
    interrupts: u32,
    software_entry: bool,
    ready: bool,
}

impl ReturnProgress {
    fn record(&mut self, event: BoardEvent) {
        use top_core::a7800::SallyAccessKind;
        match event {
            BoardEvent::CpuInterrupt { .. } if !self.software_entry => {
                self.interrupts = self.interrupts.saturating_add(1);
            }
            BoardEvent::CpuIssue { proposal, .. } if proposal.kind == SallyAccessKind::Opcode => {
                self.software_entry = false;
            }
            BoardEvent::CpuStrobe { proposal, data, .. }
                if proposal.kind == SallyAccessKind::Opcode =>
            {
                match data {
                    0x00 => {
                        self.interrupts = self.interrupts.saturating_add(1);
                        self.software_entry = true;
                    }
                    0x20 => self.calls = self.calls.saturating_add(1),
                    0x60 if self.calls != 0 => self.calls -= 1,
                    0x60 if self.interrupts == 0 => self.ready = true,
                    0x40 if self.interrupts != 0 => self.interrupts -= 1,
                    0x40 if self.calls == 0 => self.ready = true,
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

impl Step {
    pub(super) const fn id(self) -> RuleId {
        match self {
            Self::Field { id, .. } | Self::Event { id, .. } | Self::Opcode { id, .. } => id,
        }
    }

    fn matches(self, event: BoardEvent) -> Option<DebugMatch<StopDetail>> {
        let Self::Event { id, start, unit } = self else {
            return None;
        };
        let phase = match (unit, event) {
            (StepUnit::Line, BoardEvent::MariaDot { sample, .. })
                if sample.beam.dot == 0 && event.edge() > start.edge =>
            {
                DebugPhase::Before
            }
            (
                StepUnit::Beam(top_host_api::BeamTarget::Position { line, clock }),
                BoardEvent::MariaDot { sample, .. },
            ) if sample.beam.line == line
                && sample.beam.dot == clock
                && event.edge() > start.edge =>
            {
                DebugPhase::Before
            }
            (
                StepUnit::Beam(top_host_api::BeamTarget::Wsync),
                BoardEvent::CpuHold {
                    wait: top_core::a7800::CpuWait::Rdy,
                    ..
                },
            ) => DebugPhase::After,
            (StepUnit::MariaZone, BoardEvent::DmaRead { zone: Some(_), .. })
            | (StepUnit::MariaDli, BoardEvent::Dli { .. }) => DebugPhase::After,
            _ => return None,
        };
        Some(DebugMatch {
            rule: id,
            phase,
            reason: StopDetail::Step(unit),
        })
    }
}

/// The only subscriber to the observed Atari 7800 scheduler in this session.
#[derive(Default)]
pub struct A7800SharedObserver {
    collectors: Collectors,
    pub(super) rules: BTreeMap<RuleId, RuleCapture>,
    pub(super) step: Option<Step>,
    waived: Vec<(BoardEvent, RuleId)>,
    pub(super) symbols: symbols::A7800Symbols,
}

/// Reversible append positions for the registered collectors.
pub struct ObserverMark(Marks, Option<Step>);

impl Rewind for A7800SharedObserver {
    type Mark = ObserverMark;

    fn mark(&mut self) -> Self::Mark {
        ObserverMark(self.collectors.mark(), self.step)
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.collectors.rewind(&mark.0);
        self.step = mark.1;
    }
}

impl DebugObserver for A7800SharedObserver {
    type Reason = StopDetail;

    fn guest_evidence(&self) -> bool {
        self.collectors.guest.active() || self.collectors.cpu_bus.active()
    }

    fn event(
        &mut self,
        event: BoardEvent,
        matching: bool,
        inspection: Option<&dyn A7800Probe>,
        matches: &mut Vec<DebugMatch<StopDetail>>,
    ) {
        self.collectors.record(event);
        if let Some(Step::Opcode {
            id,
            unit,
            skip,
            line,
            destination,
            return_progress,
        }) = &mut self.step
            && let Some((pc, image)) = symbols::opcode(event)
            && skip.take() != Some(pc)
            && matching
            && return_progress.is_none_or(|progress| progress.ready && progress.interrupts == 0)
            && destination.is_none_or(|(target, stack)| {
                matches!(event, BoardEvent::CpuIssue { registers, .. }
                    if target == pc && stack.is_none_or(|s| s == registers.s))
            })
            && (line.is_none()
                || symbols::line_key(&self.symbols, pc, image)
                    .is_some_and(|next| Some(next) != *line))
        {
            matches.push(DebugMatch {
                rule: *id,
                phase: DebugPhase::Before,
                reason: StopDetail::Step(*unit),
            });
        }
        if let Some(Step::Opcode {
            return_progress: Some(progress),
            ..
        }) = &mut self.step
        {
            progress.record(event);
        }
        if matching && !matches!(event, BoardEvent::Guest { .. }) {
            if let Some(step) = self.step.and_then(|step| step.matches(event)) {
                matches.push(step);
            }
            for (&rule, capture) in &self.rules {
                if !self.waived.contains(&(event, rule))
                    && let Some((phase, reason)) = (capture.matches)(event)
                    && capture.condition.as_ref().is_none_or(|condition| {
                        inspection.is_some_and(|view| {
                            condition
                                .evaluate(&top_probe::expression::Context::A7800(view))
                                .is_ok_and(|value| value != 0)
                        })
                    })
                {
                    matches.push(DebugMatch {
                        rule,
                        phase,
                        reason,
                    });
                }
            }
        }
    }
}

impl A7800SharedObserver {
    fn stopping(&self) -> bool {
        !self.rules.is_empty()
            || matches!(self.step, Some(Step::Event { .. } | Step::Opcode { .. }))
    }

    fn active(&self) -> bool {
        self.collectors.active() || self.stopping() || self.step.is_some()
    }

    fn finish_run(&mut self, cut: Time, hits: &[DebugHit<StopDetail>]) {
        self.waived.retain(|(event, _)| event.edge() == cut.edge);
        self.waived.extend(
            hits.iter()
                .filter(|hit| hit.pending)
                .map(|hit| (hit.event, hit.rule)),
        );
        if self
            .step
            .is_some_and(|step| hits.iter().any(|hit| hit.rule == step.id()))
        {
            self.step = None;
        }
    }
}

#[derive(Default)]
pub(super) struct Debugger {
    pub(super) observer: A7800SharedObserver,
    workspace: Option<Box<DebugWorkspace>>,
    next_id: RuleId,
    mutation: mutation::Journal,
}

impl Debugger {
    pub(super) fn new_id(&mut self) -> Result<RuleId, DebugError> {
        self.next_id = self.next_id.checked_add(1).ok_or(DebugError::Refused)?;
        Ok(self.next_id)
    }

    pub(super) fn active(&self) -> bool {
        self.observer.active()
    }

    pub(super) fn clear_field(&mut self, cut: Time) {
        self.observer.collectors.memory.finish_field();
        self.observer.collectors.clear(cut);
    }

    pub(super) fn clear_history(&mut self, cut: Time) {
        // Clear the old field before discarding the evidence it contributes.
        self.clear_field(cut);
        self.observer.collectors.memory.reset_history();
        self.mutation.restored();
        self.observer.collectors.guest.restart(false);
        self.invalidate_resume();
        self.observer.step = None;
    }

    pub(super) fn clear_freezes(&mut self) {
        self.mutation.freezes.clear();
    }

    pub(super) fn power_cycled(&mut self, unpatched: bool) {
        self.workspace = None;
        self.observer.collectors.guest.restart(unpatched);
        self.mutation = mutation::Journal::default();
    }

    pub(super) fn invalidate_resume(&mut self) {
        self.observer.waived.clear();
    }

    pub(super) fn forget_rule(&mut self, id: RuleId) {
        self.observer.waived.retain(|&(_, rule)| rule != id);
    }

    pub(super) fn end_field_step(&mut self, cut: Time) -> Option<DebugStop> {
        if let Some(Step::Field { id, target }) = self.observer.step
            && target == cut
        {
            self.observer.step = None;
            Some(DebugStop {
                source: SourceId::from(A7800Device::Maria),
                at: cut,
                occurrence: 0,
                rule_id: id,
                pending: false,
                detail: StopDetail::Step(StepUnit::Field),
                location: None,
                activity: None,
            })
        } else {
            None
        }
    }
}

impl A7800Session {
    /// Enter the debugger explicitly, ending an active integrity claim.
    /// Passive probe discovery does not end a claim.
    ///
    /// # Errors
    /// Refuses a speculative cut, movie recording or active run-ahead.
    pub fn open_debugger(&mut self) -> Result<&mut dyn Probe, DebugError> {
        self.check_debug_cut()?;
        self.integrity_gate.leave();
        Ok(self)
    }

    fn check_debug_cut(&self) -> Result<(), DebugError> {
        if self.speculative || self.movie.is_some() || self.run_ahead.is_some() {
            return Err(DebugError::Refused);
        }
        Ok(())
    }

    pub(super) fn admit_debug(&self) -> Result<(), DebugError> {
        self.check_debug_cut()?;
        if self.integrity_gate.forced {
            return Err(DebugError::Refused);
        }
        Ok(())
    }

    /// The currently held claim, if any.
    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<crate::IntegrityClaim> {
        self.integrity_gate.active_claim()
    }

    /// Admit the runtime's local Hardcore claim at a qualified cold boot.
    ///
    /// # Errors
    /// Refuses unqualified content, an altered timeline or a debugger session.
    pub fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), DebugError> {
        if !enabled {
            self.integrity_gate.leave();
            return Ok(());
        }
        self.integrity_gate.check_entry(self.cut().edge)?;
        self.check_debug_cut()?;
        if !self.catalogued_stock || !self.patches.is_empty() || self.debug_active() {
            return Err(DebugError::Refused);
        }
        self.disable_rewind();
        self.integrity_gate.enter(crate::IntegrityClaim::Hardcore);
        Ok(())
    }

    pub(super) fn debug_active(&self) -> bool {
        self.capture.audio_mix().is_some()
            || self.has_debug_freezes()
            || self.debugger.as_deref().is_some_and(Debugger::active)
    }

    pub(super) fn debugger(&mut self) -> &mut Debugger {
        self.debugger.get_or_insert_with(Default::default)
    }

    pub(super) fn set_page_capture(
        &mut self,
        page: A7800Page,
        enabled: bool,
    ) -> Result<(), DebugError> {
        self.admit_debug()?;
        let cut = self.cut();
        let start_dma = page == A7800Page::DmaBudget
            && enabled
            && self
                .debugger
                .as_ref()
                .is_none_or(|debugger| !debugger.observer.collectors.dma_budget.active());
        if enabled || self.debugger.is_some() {
            let patched = !self.patches.is_empty();
            let collectors = &mut self.debugger().observer.collectors;
            collectors.set_enabled(page, enabled, cut);
            if page == A7800Page::Guest && patched {
                collectors.guest.forget_ram();
            }
        }
        if start_dma {
            self.seed_dma_budget();
        }
        Ok(())
    }

    pub(super) fn seed_dma_budget(&mut self) {
        if self
            .debugger
            .as_ref()
            .is_none_or(|debugger| !debugger.observer.collectors.dma_budget.active())
        {
            return;
        }
        let config = self.system.a7800_cartridge().configuration();
        let ticks = self.nominal_maria_field_ticks();
        let cut = self.cut();
        let slot = self.system.a7800_debug_cpu_slot();
        let zone = self.zone();
        if let Some(debugger) = &mut self.debugger {
            debugger
                .observer
                .collectors
                .dma_budget
                .configure(config, ticks, cut, slot, zone);
        }
    }

    pub(super) fn advance_debug(&mut self, target: Time, pixels: bool) -> DebugRun<StopDetail> {
        let debugger = self.debugger.as_mut().expect("active Atari 7800 debugger");
        let run = if debugger.observer.stopping() {
            let workspace = debugger
                .workspace
                .get_or_insert_with(|| Box::new(DebugWorkspace::new(&self.system)));
            self.capture.run_debug(
                &mut self.system,
                target,
                pixels,
                &mut debugger.observer,
                workspace,
            )
        } else if debugger.observer.collectors.active() {
            let guest = debugger.observer.guest_evidence();
            let run =
                self.capture
                    .run_observed(&mut self.system, target, pixels, guest, &mut |event| {
                        debugger.observer.collectors.record(event);
                        ControlFlow::Continue(())
                    });
            DebugRun {
                board: run,
                hits: Vec::new(),
            }
        } else {
            DebugRun {
                board: self.capture.run(&mut self.system, target, pixels),
                hits: Vec::new(),
            }
        };
        debugger
            .observer
            .collectors
            .dma_budget
            .finish(self.system.cut());
        debugger.observer.finish_run(self.system.cut(), &run.hits);
        run
    }
}

impl A7800Probe for A7800Session {
    fn byte(&self, device: A7800Device, address: u32) -> Option<u8> {
        self.admit_debug().ok()?;
        self.system
            .a7800_device_byte(device, u16::try_from(address).ok()?)
    }

    fn memory_cut(&self) -> Option<Time> {
        self.admit_debug().ok()?;
        Some(self.cut())
    }

    fn region_len(&self, region: top_host_api::A7800MemoryRegion) -> Option<usize> {
        self.admit_debug().ok()?;
        self.system.a7800_debug_region_len(region)
    }

    fn region_byte(&self, region: top_host_api::A7800MemoryRegion, offset: usize) -> Option<u8> {
        self.admit_debug().ok()?;
        self.system.a7800_debug_region_byte(region, offset)
    }

    fn beam(&self) -> Option<(u16, u16)> {
        self.admit_debug().ok()?;
        let beam = self.system.a7800_maria().beam();
        Some((beam.dot, beam.line))
    }

    fn frame(&self) -> Option<u64> {
        self.admit_debug().ok()?;
        Some(self.cut().edge / self.system.a7800_timebase().maria_field())
    }

    fn zone(&self) -> Option<u16> {
        self.admit_debug().ok()?;
        self.system
            .a7800_maria()
            .display_dma()
            .then(|| self.system.a7800_maria().zone().dll)
    }

    fn page(&self, page: A7800Page) -> Option<&dyn Any> {
        self.admit_debug().ok()?;
        self.debugger.as_ref()?.observer.collectors.page(page)
    }
}

pub(super) fn project_hits(mut hits: Vec<DebugHit<StopDetail>>) -> Vec<DebugStop> {
    hits.sort_unstable_by_key(|hit| {
        let (source, site, ordinal) = ordering(hit.event);
        (source as u8, hit.event.edge(), site, ordinal, hit.rule)
    });
    hits.dedup_by_key(|hit| (hit.event, hit.rule));
    hits.into_iter()
        .map(|hit| {
            let (source, _, occurrence) = ordering(hit.event);
            DebugStop {
                source: SourceId::from(source),
                at: Time::a7800(hit.event.edge()),
                occurrence: u64::from(occurrence),
                rule_id: hit.rule,
                pending: hit.pending,
                detail: hit.reason,
                location: None,
                activity: cpu_bus::activity(hit.event, hit.pending),
            }
        })
        .collect()
}

fn ordering(event: BoardEvent) -> (A7800Device, u8, u16) {
    use A7800Device::{Maria, Riot, Sally};
    match event {
        BoardEvent::CpuStrobe { .. } => (Sally, 0, 0),
        BoardEvent::CpuSample { .. } => (Sally, 1, 0),
        BoardEvent::CpuIssue { .. } => (Sally, 2, 0),
        BoardEvent::CpuHold { .. } => (Sally, 3, 0),
        BoardEvent::DmaRelease { .. } => (Maria, 0, 0),
        BoardEvent::Dli { .. } => (Maria, 1, 0),
        BoardEvent::MariaDot { .. } => (Maria, 2, 0),
        BoardEvent::DmaRead { access, .. } => (Maria, 3, access.ordinal),
        BoardEvent::DmaComplete { .. } => (Maria, 4, 0),
        BoardEvent::Input { ordinal, .. } => (Riot, 0, u16::from(ordinal)),
        BoardEvent::Guest { .. } => (Sally, 4, 0),
        BoardEvent::CpuInterrupt { .. } => (Sally, 5, 0),
    }
}

pub(super) fn board_stop(error: RunError, cut: Time, target: Time, finalized: bool) -> StopReason {
    let (code, evidence) = match error {
        RunError::Stopped {
            reason: Stop::Atari2600Mode,
            ..
        } => (1, "Atari 7800 locked into Atari 2600 mode"),
        RunError::Stopped {
            reason: Stop::TiaVideo,
            ..
        } => (2, "Atari 7800 selected TIA video"),
        RunError::Stopped {
            reason: Stop::TimeExhausted,
            ..
        } => (3, "Atari 7800 reference time exhausted"),
        RunError::Stopped {
            reason: Stop::MariaDmaRead,
            ..
        } => (4, "Atari 7800 stopped between MARIA DMA reads"),
        RunError::InvalidTarget => (5, "Invalid Atari 7800 target cut"),
        RunError::State(_) => (6, "Invalid Atari 7800 continuation"),
    };
    StopReason {
        field_finalized: finalized,
        device_errors: vec![DeviceFault {
            source: SourceId::from(top_host_api::A7800Device::Maria),
            code,
            diagnostics: vec![Diagnostic::Evidence(evidence)],
        }],
        ..crate::system::stopped(cut, target)
    }
}
