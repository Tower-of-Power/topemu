// SPDX-License-Identifier: MPL-2.0
//! Inspection never clocks the CPU or strobes a port. Watchpoints observe
//! external CRU bits and memory bytes, including either half of a word. The
//! kernel replays the prefix up to the exclusive cut and resumes past
//! matches it already reported. CRU bit addresses have their own space.

use alloc::{boxed::Box, vec::Vec};

use top_core::{
    Apply, CycleKind, Event, Flow, Inspect, Observer, Play, ProbeEvent, Rewind, RuleMatch, Slot,
    System, TableKind,
    av::{self, FrameSink, Retain},
    pyuta::{CRU_TARGET, LINE_TICKS, Machine, Pyuta, PyutaExt, Width},
    run::StopWorkspace,
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, DebugCpu, DebugError, DebugStop,
    LastWriter, Probe, PyutaProbeExt, PyutaView, Register, Rule, RuleAction, RuleId, RuleSelector,
    SourceId, StepUnit, StopDetail, StopReason, Time,
};

use super::PyutaSession;
use crate::{Pcm, system::stopped};

const CPU: SourceId = SourceId(0);
const MEMORY: AddressSpace = AddressSpace(1);
const CRU: AddressSpace = AddressSpace(2);
const VRAM: AddressSpace = AddressSpace(3);

#[derive(Default)]
struct PyutaObserver {
    rules: Vec<(RuleId, Rule)>,
    cru: bool,
}

fn hit(selector: &RuleSelector, event: &ProbeEvent, cru: bool) -> Option<StopDetail> {
    match (selector, *event) {
        (RuleSelector::Instruction { pc }, ProbeEvent::Insn { pc: at, .. }) if *pc == at => {
            Some(StopDetail::Instruction { pc: at })
        }
        (
            RuleSelector::Access {
                space,
                addresses,
                kind,
                value,
                status,
                ..
            },
            ProbeEvent::AfterWithStatus {
                addr,
                data,
                kind: cycle,
                status: result,
                ..
            },
        ) => {
            let (bus, access) = match cycle {
                CycleKind::Fetch | CycleKind::Read => (MEMORY, AccessKind::Read),
                CycleKind::Write => (MEMORY, AccessKind::Write),
                CycleKind::IoRead if cru => (CRU, AccessKind::Read),
                CycleKind::IoWrite if cru => (CRU, AccessKind::Write),
                _ => return None,
            };
            let address = u64::from(addr);
            let data = u64::from(data);
            let result = result as u32;
            (*space == AccessSpace::Architectural(bus)
                && *kind == access
                && addresses.contains(&address)
                && value.is_none_or(|v| v == data)
                && status.is_none_or(|s| s == result))
            .then_some(StopDetail::Access {
                space: *space,
                address,
                kind: access,
                lanes: 1,
                phase: AccessPhase::Post,
                value: Some(data),
                status: Some(result),
            })
        }
        _ => None,
    }
}

impl Observer for PyutaObserver {
    type Reason = Vec<RuleMatch<StopDetail>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, target: u16, _: &Apply) {
        // The machine emits Apply immediately before AfterWithStatus.
        // External instructions also signal IoWrite at address zero.
        self.cru = target == CRU_TARGET;
    }

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        let stops: Vec<_> = self
            .rules
            .iter()
            .filter_map(|(id, rule)| {
                Some(RuleMatch {
                    rule_id: *id,
                    reason: hit(&rule.selector, event, self.cru)?,
                })
            })
            .collect();
        if stops.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(stops)
        }
    }
}

impl Rewind for PyutaObserver {
    type Mark = bool;
    fn mark(&mut self) -> bool {
        self.cru
    }
    fn rewind(&mut self, mark: &bool) {
        self.cru = *mark;
    }
}

struct Output<'a, 'field> {
    video: &'a mut av::FieldWriter<'field>,
    pcm: &'a mut Pcm,
}

impl FrameSink for Output<'_, '_> {
    fn span(&mut self, span: av::Span, codes: &[av::PixelCode]) {
        self.video.span(span, codes);
    }

    fn raster_span(&mut self, origin: u64, span: av::Span, codes: &[av::PixelCode]) {
        self.video.raster_span(origin, span, codes);
    }

    fn view_span(
        &mut self,
        view: av::ViewId,
        origin: u64,
        span: av::Span,
        codes: &[av::PixelCode],
    ) {
        self.video.view_span(view, origin, span, codes);
    }

    fn field_restart(&mut self, origin: u64) {
        self.video.field_restart(origin);
    }

    fn pcm(&mut self, batch: av::PcmBatch<'_>) {
        av::AudioSink::push(self.pcm, batch);
    }
}

impl Retain for Output<'_, '_> {
    type Mark = (av::FieldPrefix, usize, bool);

    fn mark(&self) -> Self::Mark {
        (
            self.video.prefix(),
            self.pcm.frames.len(),
            self.pcm.complete,
        )
    }

    fn resume(&mut self, (prefix, len, complete): Self::Mark) {
        self.video.resume(prefix);
        self.pcm.frames.truncate(len);
        self.pcm.complete = complete;
    }
}

#[derive(Default)]
pub(super) struct Debugger {
    inspect: Option<Box<Inspect<PyutaObserver>>>,
    equality: Option<Box<Slot<Machine>>>,
    next_id: RuleId,
    step: Option<(RuleId, StepUnit, Time)>,
}

impl Debugger {
    pub(super) fn timeline_changed(&mut self) {
        self.step = None;
        self.equality = None;
        if let Some(inspect) = &mut self.inspect {
            inspect.invalidate_history();
            inspect.obs.cru = false;
        }
    }

    pub(super) fn run(
        &mut self,
        system: &mut System<Pyuta>,
        end: Time,
        recovery: &mut Slot<Machine>,
        video: &mut av::FieldWriter<'_>,
        pcm: &mut Pcm,
    ) -> Option<StopReason> {
        let target = self.step.map_or(end, |(_, _, at)| at);
        let mut output = Output { video, pcm };
        let mut stops = Vec::new();
        if let Some(inspect) = &mut self.inspect {
            let equality = self.equality.get_or_insert_with(|| Box::new(system.slot()));
            let workspace = StopWorkspace {
                recovery,
                equality,
                receipts: None,
            };
            inspect.stopping = true;
            match system.run_pyuta_stoppable(inspect, target, workspace, &mut output) {
                top_core::RunOutcome::Reached(_) => {}
                top_core::RunOutcome::Stopped { stops: found, .. } => {
                    inspect.resume.replace(&found);
                    stops.extend(found.into_iter().map(|stop| DebugStop {
                        source: CPU,
                        at: stop.at,
                        occurrence: stop.occurrence,
                        rule_id: stop.rule_id,
                        pending: stop.pending,
                        detail: stop.reason,
                        location: None,
                        activity: None,
                    }));
                }
                _ => return Some(stopped(system.cut(), end)),
            }
        } else if system.run_pyuta_with_output(&mut Play, target, recovery, &mut output)
            != top_core::RunOutcome::Reached(target)
        {
            return Some(stopped(system.cut(), end));
        }
        if let Some((id, unit, at)) = self.step.take_if(|step| step.2 == system.cut()) {
            stops.push(DebugStop {
                source: CPU,
                at,
                occurrence: 0,
                rule_id: id,
                pending: false,
                detail: StopDetail::Step(unit),
                location: None,
                activity: None,
            });
        }
        (!stops.is_empty()).then(|| StopReason {
            stops,
            step_pending: self.step.is_some(),
            ..stopped(system.cut(), end)
        })
    }
}

fn byte(machine: &Machine, addr: u16) -> u8 {
    if let Some(value) = machine.cpu().peek(addr, Width::Byte) {
        return value.to_le_bytes()[0];
    }
    machine.board().peek(addr, machine.video()).unwrap_or(0xff)
}

impl PyutaProbeExt for PyutaSession {
    fn pyuta_view(&self) -> PyutaView {
        let machine = self.system.machine();
        let cpu = machine.cpu();
        let regs = cpu.registers();
        let sound = machine.sound().view();
        let cart = self
            .boot
            .cartridge
            .as_ref()
            .map(top_core::pyuta::Cartridge::geometry);
        let word =
            |at: u16| u16::from_be_bytes([byte(machine, at), byte(machine, at.wrapping_add(1))]);
        PyutaView {
            wp: regs.wp,
            pc: regs.pc,
            st: regs.st,
            workspace: core::array::from_fn(|i| {
                word(regs.workspace(u16::try_from(i).expect("sixteen workspace words")))
            }),
            prefetched: cpu.prefetched(),
            flags: cpu.flags(),
            mid: cpu.mid(),
            decrementer: word(0xfffa),
            contacts: machine.board().inputs.rows(),
            cartridge: [0x4000, 0x8000, 0xa000].map(|at| cart.and_then(|board| board.offset(at))),
            video_status: machine.video().peek_status(),
            video_int: machine.video().irq_asserted(),
            next_dot: machine.video().next_dot(),
            sound_release: machine.board().sound_release(),
            tone_periods: sound.periods,
            attenuation: sound.atten,
            noise_control: sound.noise_ctrl,
        }
    }
}

impl Probe for PyutaSession {
    fn pyuta_ext(&self) -> Option<&dyn PyutaProbeExt> {
        Some(self)
    }

    fn pyuta_ext_mut(&mut self) -> Option<&mut dyn PyutaProbeExt> {
        Some(self)
    }

    fn cpus(&self) -> &[DebugCpu] {
        &[DebugCpu {
            source: CPU,
            name: "TMS9995",
            address_digits: 4,
            space: MEMORY,
            ram_start: 0xf000,
        }]
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(CPU, "TMS9995")]
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &[
            (MEMORY, "TMS9995 memory"),
            (CRU, "CRU bits"),
            (VRAM, "Video RAM"),
        ]
    }

    fn io_space(&self, master: SourceId) -> Option<AddressSpace> {
        (master == CPU).then_some(CRU)
    }

    fn io_address_mask(&self, _: SourceId) -> u64 {
        0x7fff
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        match space {
            MEMORY => Some(0x1_0000),
            CRU => Some(0x8000),
            VRAM => Some(self.system.machine().video().vram().len() as u64),
            _ => None,
        }
    }

    fn field(&self) -> Option<top_host_api::Field<'_>> {
        self.capture.field()
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        let limit = self.memory_len(space).ok_or(DebugError::InvalidTarget)?;
        if address > limit || out.len() as u64 > limit - address {
            return Err(DebugError::InvalidTarget);
        }
        let machine = self.system.machine();
        for (addr, dest) in (address..).zip(out) {
            let addr = u16::try_from(addr).map_err(|_| DebugError::InvalidTarget)?;
            *dest = match space {
                MEMORY => byte(machine, addr),
                CRU => u8::from(machine.cpu().peek_cru(addr).unwrap_or(false)),
                VRAM => machine.video().vram()[usize::from(addr)],
                _ => return Err(DebugError::InvalidTarget),
            };
        }
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        if master != CPU {
            return Err(DebugError::InvalidTarget);
        }
        let regs = self.system.machine().cpu().registers();
        Ok([("WP", regs.wp), ("PC", regs.pc), ("ST", regs.st)]
            .map(|(name, value)| Register {
                name,
                value: u64::from(value),
                bits: 16,
            })
            .into())
    }

    fn armed(&self) -> bool {
        self.debug.inspect.is_some() || self.debug.step.is_some()
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.debug
            .inspect
            .as_ref()
            .map_or_else(Vec::new, |i| i.obs.rules.clone())
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        if rule.source != CPU {
            return Err(DebugError::InvalidTarget);
        }
        match &rule.selector {
            RuleSelector::Instruction { pc: 0..=0xffff } => {}
            RuleSelector::Access {
                space: AccessSpace::Architectural(space),
                addresses,
                kind: AccessKind::Read | AccessKind::Write,
                lanes: 0 | 1,
                phase: AccessPhase::Post,
                action: RuleAction::Stop,
                ..
            } if matches!(*space, MEMORY | CRU) => {
                let last = if *space == CRU { 0x7fff } else { 0xffff };
                if addresses.is_empty() || *addresses.end() > last {
                    return Err(DebugError::InvalidTarget);
                }
            }
            _ => return Err(DebugError::Unsupported),
        }
        self.debug.next_id += 1;
        let id = self.debug.next_id;
        let inspect = self.debug.inspect.get_or_insert_with(|| {
            Box::new(Inspect::trace(PyutaObserver::default(), TableKind::Exact))
        });
        inspect.obs.rules.push((id, rule));
        Ok(id)
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        if self.debug.step.take_if(|step| step.0 == id).is_some() {
            return Ok(());
        }
        let inspect = self.debug.inspect.as_mut().ok_or(DebugError::UnknownRule)?;
        let rules = &mut inspect.obs.rules;
        let index = rules
            .iter()
            .position(|rule| rule.0 == id)
            .ok_or(DebugError::UnknownRule)?;
        rules.remove(index);
        if rules.is_empty() {
            self.debug.inspect = None;
            self.debug.equality = None;
        } else {
            inspect.invalidate_rule(id);
        }
        Ok(())
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        let period = match unit {
            StepUnit::Line => LINE_TICKS,
            StepUnit::Field => super::FIELD_TICKS,
            _ => return Err(DebugError::Unsupported),
        };
        let at = Time::md((self.cut().edge / period + 1) * period);
        self.debug.next_id += 1;
        self.debug.step = Some((self.debug.next_id, unit, at));
        Ok(self.debug.next_id)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.debug.step = None;
        Ok(self.cut())
    }

    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}
