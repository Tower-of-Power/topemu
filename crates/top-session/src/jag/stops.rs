// SPDX-License-Identifier: MPL-2.0
//! Match debugger rules against scheduler phases and retain only effects
//! before the resulting exclusive cut.

use alloc::{boxed::Box, collections::VecDeque, vec::Vec};

use top_core::{
    CycleKind, CycleStatus, ProbeEvent,
    jag::debug::{self, DebugAccess, DebugEvent, Debugger, InputKind, Variant},
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AppliedWrite, DebugStop, JagDeviceCapture, Rule, RuleId,
    RuleSelector, SourceId, StepUnit, StopDetail, Time, WriterOrigin,
};

use super::{
    debug::{DSP, GPU, MAX_ADDRESS, source_space},
    metrics::{Load, Profile},
    video_debug::Recorder,
};
use crate::{M68K, debug::memory_search::Search};

const WRITES: usize = 32_768;
pub(super) const OP: SourceId = SourceId(debug::OP as u32 + 32);
pub(super) const BLITTER: SourceId = SourceId(debug::BLITTER as u32 + 32);

#[derive(Clone, Copy)]
enum Wait {
    Retirement,
    Slot(u32),
    Interrupt(Option<Time>),
    Boundary { at: u64, cut: u64, detail: Boundary },
}

#[derive(Clone, Copy)]
enum Boundary {
    Retirement,
    Handler { pc: u32, accepted_at: Option<Time> },
}

#[derive(Clone, Copy)]
pub(super) struct Step {
    pub id: RuleId,
    pub unit: StepUnit,
    wait: Wait,
}

impl Step {
    pub fn new(id: RuleId, unit: StepUnit, in_irq: bool) -> Self {
        Self {
            id,
            unit,
            wait: if in_irq {
                Wait::Interrupt(None)
            } else {
                Wait::Retirement
            },
        }
    }

    fn source(self) -> SourceId {
        match self.unit {
            StepUnit::Instruction { master } | StepUnit::BranchAndDelaySlot { master } => master,
            _ => unreachable!("only Jaguar instruction steps are installed"),
        }
    }
}

#[derive(Clone, Copy)]
struct Operand {
    master: u8,
    pc: u32,
    logical: u32,
    address: u32,
    kind: CycleKind,
}

#[derive(Clone, Default)]
struct Progress {
    step: Option<Step>,
    operands: VecDeque<Operand>,
    cpu_writer: Option<(u32, Option<u32>)>,
}

pub(super) struct Writes {
    pub from: Time,
    pub entries: VecDeque<(DebugAccess, AppliedWrite)>,
}

impl Writes {
    pub fn new(from: Time) -> Self {
        Self {
            from,
            entries: VecDeque::new(),
        }
    }

    fn push(
        &mut self,
        at: u64,
        access: DebugAccess,
        cpu_writer: Option<(u32, Option<u32>)>,
        lanes: u8,
    ) {
        let source = source(access.master);
        let at = Time::jag(at);
        let origin = if matches!(source, M68K | GPU | DSP) {
            access
                .pc
                .or_else(|| {
                    (source == M68K)
                        .then_some(cpu_writer)
                        .flatten()
                        .filter(|(sequence, _)| Some(*sequence) == access.sequence)
                        .and_then(|(_, pc)| pc)
                })
                .map_or(WriterOrigin::Unknown, |pc| WriterOrigin::Instruction { pc })
        } else {
            access
                .sequence
                .map_or(WriterOrigin::Unknown, |seq| WriterOrigin::Dma {
                    beat: u64::from(seq),
                })
        };
        if self.entries.len() == WRITES
            && let Some((_, oldest)) = self.entries.pop_front()
        {
            self.from = Time::jag(oldest.at.edge + 1);
            while self
                .entries
                .front()
                .is_some_and(|(_, write)| write.at == oldest.at)
            {
                self.entries.pop_front();
            }
        }
        let write = AppliedWrite {
            source,
            at,
            lanes,
            value: access.data,
            origin,
        };
        self.entries.push_back((access, write));
    }
}

#[derive(Default)]
struct StopMatches {
    resume: Vec<DebugStop>,
    matches: Vec<DebugStop>,
    at: u64,
}

impl StopMatches {
    fn offer(&mut self, cut: u64, stop: DebugStop) {
        if self.resume.iter().any(|key| {
            key.rule_id == stop.rule_id
                && key.at == stop.at
                && key.source == stop.source
                && key.occurrence == stop.occurrence
                && key.detail == stop.detail
                && stop.pending
        }) {
            return;
        }
        if cut < self.at {
            self.matches.clear();
            self.at = cut;
        }
        if cut == self.at && !self.matches.contains(&stop) {
            self.matches.push(stop);
        }
    }
}

#[derive(Default)]
pub(super) struct Debug {
    pub faults: Option<Box<super::faults::Faults>>,
    pub retain_faults: bool,
    pub rules: Vec<(RuleId, Rule)>,
    pub writes: Option<Writes>,
    pub track_writes: bool,
    pub video: Option<Recorder>,
    pub devices: Option<(JagDeviceCapture, super::device_debug::Recorder)>,
    pub profile: Option<Box<Profile>>,
    pub load: Option<Box<Load>>,
    pub bus_timeline: Option<Box<Load>>,
    pub profile_epoch: u64,
    pub search: Option<Search>,
    next_id: RuleId,
    progress: Progress,
    trial: Progress,
    stops: StopMatches,
    host_boundary: Option<u64>,
}

impl Debug {
    pub fn active(&self) -> bool {
        !self.rules.is_empty()
            || self.progress.step.is_some()
            || self.writes.is_some()
            || self.profile.is_some()
            || self.load.is_some()
            || self.bus_timeline.is_some()
            || self.video.is_some()
            || self.devices.is_some()
            || self.faults.is_some()
    }

    pub fn sync_writes(&mut self, cut: Time) {
        if self.track_writes || self.bus_timeline.is_some() {
            self.writes.get_or_insert_with(|| Writes::new(cut));
        } else {
            self.writes = None;
        }
    }

    pub fn id(&mut self) -> RuleId {
        self.next_id += 1;
        self.next_id
    }

    pub fn set_step(&mut self, step: Step) {
        self.progress.step = Some(step);
    }

    pub fn remove(&mut self, id: RuleId) -> bool {
        if self.progress.step.is_some_and(|step| step.id == id) {
            self.progress.step = None;
            return true;
        }
        let count = self.rules.len();
        self.rules.retain(|(rule_id, _)| *rule_id != id);
        self.stops.resume.retain(|key| key.rule_id != id);
        count != self.rules.len()
    }

    pub fn step_pending(&self) -> bool {
        self.progress.step.is_some()
    }

    pub fn idle(&mut self) {
        self.progress = Progress::default();
        self.stops.resume.clear();
    }

    pub fn invalidate_resume(&mut self) {
        self.stops.resume.clear();
    }

    pub fn restored(&mut self, cut: Time, hold: (Option<u8>, u64)) {
        self.search = None;
        self.invalidate_resume();
        self.progress = Progress::default();
        self.trial = Progress::default();
        self.writes = self.writes.as_ref().map(|_| Writes::new(cut));
        if let Some(profile) = &mut self.profile {
            self.profile_epoch = self.profile_epoch.wrapping_add(1);
            profile.restart(self.profile_epoch, cut);
        }
        if let Some(load) = &mut self.load {
            **load = Load::new(cut, hold);
        }
        if let Some(timeline) = &mut self.bus_timeline {
            **timeline = Load::new(cut, hold).with_timeline();
        }
        self.video = self.video.as_ref().map(|_| Recorder::default());
        if let Some((page, recorder)) = &mut self.devices {
            *recorder = super::device_debug::Recorder::new(*page);
        }
        self.faults = self.faults.as_ref().map(|_| Box::default());
    }

    pub fn begin(&mut self, target: Time, pending_input: bool) {
        self.host_boundary = pending_input.then_some(target.edge);
        self.stops.at = target.edge;
        self.stops.matches.clear();
    }

    pub fn finish(&mut self, cut: Time) -> Vec<DebugStop> {
        if let Some(profile) = &mut self.profile {
            profile.through(cut);
        }
        if let Some(load) = &mut self.load {
            load.through(cut.edge);
        }
        if let Some(timeline) = &mut self.bus_timeline {
            timeline.through(cut.edge);
        }
        self.stops.resume.retain(|key| key.at == cut);
        if cut.edge != self.stops.at {
            return Vec::new();
        }
        let mut matches = core::mem::take(&mut self.stops.matches);
        if let Some(step) = self.progress.step
            && matches.iter().any(|hit| hit.rule_id == step.id)
        {
            self.progress.step = None;
            if matches.iter().any(|hit| hit.rule_id != step.id) {
                matches.retain(|hit| hit.rule_id != step.id);
            }
        }
        matches.sort_by_key(|hit| (hit.source.0, hit.at.edge, hit.occurrence, hit.rule_id));
        matches.dedup();
        self.stops
            .resume
            .extend(matches.iter().filter(|hit| hit.pending).cloned());
        matches
    }

    fn breakpoint(&mut self, at: u64, occurrence: u64, source: SourceId, pc: u32) {
        for (id, rule) in &self.rules {
            if rule.source == source && matches_pc(&rule.selector, pc) {
                self.stops.offer(
                    at,
                    stop(
                        *id,
                        source,
                        at,
                        occurrence,
                        true,
                        StopDetail::Instruction { pc },
                    ),
                );
            }
        }
    }

    fn watch(&mut self, at: u64, ordinal: u64, access: DebugAccess, phase: AccessPhase) {
        let source = source(access.master);
        let Ok(space) = source_space(source) else {
            return;
        };
        let space = AccessSpace::Architectural(space);
        let Some(kind) = access_kind(access.kind) else {
            return;
        };
        let pending = phase == AccessPhase::Pre;
        // Rule lanes are relative to the access, bit zero denoting its first byte.
        for (id, rule) in &self.rules {
            if rule.source != source {
                continue;
            }
            let RuleSelector::Access {
                space: wanted,
                addresses,
                kind: wanted_kind,
                lanes,
                phase: wanted_phase,
                value,
                status,
                ..
            } = &rule.selector
            else {
                continue;
            };
            if *wanted != space
                || *wanted_kind != kind
                || *wanted_phase != phase
                || value.is_some_and(|value| value != access.data)
                || status.is_some_and(|status| status != access.status as u32)
            {
                continue;
            }
            let selected = (0..access.width).any(|offset| {
                let address = (access.address + u32::from(offset)) & MAX_ADDRESS;
                access.lanes & (0x80 >> offset) != 0
                    && (*lanes == 0 || lanes & (1 << offset) != 0)
                    && addresses.contains(&u64::from(address))
            });
            if selected {
                let detail = StopDetail::Access {
                    space,
                    address: u64::from(access.address),
                    kind,
                    lanes: access.lanes.reverse_bits(),
                    phase,
                    value: (!pending || (kind == AccessKind::Write && access.sequence.is_some()))
                        .then_some(access.data),
                    status: (!pending).then_some(access.status as u32),
                };
                self.stops.offer(
                    at + u64::from(!pending),
                    stop(*id, source, at, ordinal, pending, detail),
                );
            }
        }
    }

    fn observe(&mut self, at: u64, ordinal: u64, event: DebugEvent, progress: &mut Progress) {
        match event {
            DebugEvent::Reset => {
                progress.operands.clear();
                progress.cpu_writer = None;
                if let Some(step) = &mut progress.step {
                    step.wait = Wait::Retirement;
                }
            }
            DebugEvent::Cpu(ProbeEvent::Insn { pc, .. }) => {
                self.breakpoint(at, ordinal, M68K, pc & MAX_ADDRESS);
            }
            DebugEvent::RiscStart { variant, pc, .. } => {
                self.breakpoint(at, ordinal, source(risc_master(variant)), pc);
            }
            DebugEvent::CpuWriteIssue { sequence, pc } => {
                progress.cpu_writer = Some((sequence, pc));
            }
            DebugEvent::RiscOperand {
                variant,
                pc,
                logical,
                address,
                kind,
                width,
            } => {
                let master = risc_master(variant);
                progress.operands.push_back(Operand {
                    master,
                    pc,
                    logical,
                    address,
                    kind,
                });
                self.watch(
                    at,
                    ordinal,
                    DebugAccess {
                        master,
                        address: logical,
                        width,
                        lanes: u8::MAX << (8 - width),
                        kind,
                        data: 0,
                        status: CycleStatus::Ok,
                        sequence: None,
                        pc: Some(pc),
                    },
                    AccessPhase::Pre,
                );
            }
            DebugEvent::AccessStart(access) => self.watch(at, ordinal, access, AccessPhase::Pre),
            DebugEvent::Access(access) => self.watch(at, ordinal, access, AccessPhase::Post),
            DebugEvent::RiscAccess(mut access) => {
                if let Some(index) = progress.operands.iter().position(|op| {
                    op.master == access.master
                        && Some(op.pc) == access.pc
                        && op.address == access.address
                        && op.kind == access.kind
                }) && let Some(operand) = progress.operands.remove(index)
                {
                    access.address = operand.logical;
                    self.watch(at, ordinal, access, AccessPhase::Post);
                }
            }
            _ => {}
        }
    }

    fn step_boundary(&mut self, step: Step) {
        let Wait::Boundary { at, cut, detail } = step.wait else {
            return;
        };
        let detail = match detail {
            Boundary::Retirement => StopDetail::Step(step.unit),
            Boundary::Handler { pc, accepted_at } => StopDetail::HandlerEntry { pc, accepted_at },
        };
        self.stops.offer(
            cut,
            stop(step.id, step.source(), at, u64::MAX, false, detail),
        );
    }
}

impl Debugger for Debug {
    fn audio_enabled(&self) -> bool {
        matches!(self.devices, Some((JagDeviceCapture::Audio, _)))
    }

    fn cd_enabled(&self) -> bool {
        matches!(
            self.devices,
            Some((JagDeviceCapture::Cd | JagDeviceCapture::CdBios, _))
        )
    }

    fn cd_bios_returns(&self) -> Option<Vec<u32>> {
        let (_, recorder) = self.devices.as_ref()?;
        Some(recorder.calls.as_ref()?.returns())
    }

    fn faults_enabled(&self) -> bool {
        self.retain_faults && self.faults.is_some()
    }

    fn load_enabled(&self) -> bool {
        self.load.is_some() || self.bus_timeline.is_some()
    }

    fn bus_timeline_enabled(&self) -> bool {
        self.bus_timeline.is_some()
    }

    fn check(&mut self, at: u64, events: &[DebugEvent]) -> Option<u64> {
        // A host event due at this boundary has not reached the board yet.
        // Discover pending starts after the session admits that event.
        let events = if self.host_boundary == Some(at) {
            &[]
        } else {
            events
        };
        let mut progress = self.progress.clone();
        let mut ordinals = [0; 3];
        for &event in events {
            let master = match event {
                DebugEvent::RiscStart { variant, .. } | DebugEvent::RiscOperand { variant, .. } => {
                    Some(risc_master(variant))
                }
                DebugEvent::AccessStart(access)
                | DebugEvent::Access(access)
                | DebugEvent::RiscAccess(access) => Some(access.master),
                DebugEvent::Cpu(ProbeEvent::Insn { .. }) => Some(debug::CPU),
                _ => None,
            };
            let ordinal = master
                .and_then(|master| ordinals.get_mut(usize::from(master)))
                .map_or(0, |next| {
                    let ordinal = *next;
                    *next += 1;
                    ordinal
                });
            self.observe(at, ordinal, event, &mut progress);
            if let Some(step) = &mut progress.step {
                advance_step(step, at, event);
            }
        }
        if let Some(step) = progress.step {
            self.step_boundary(step);
        }
        self.trial = progress;
        (!self.stops.matches.is_empty()).then_some(self.stops.at)
    }

    fn retain(&mut self, at: u64, events: &[DebugEvent]) {
        self.stops.resume.retain(|key| key.at.edge > at);
        if let Some(writes) = &mut self.writes {
            for event in events {
                if let DebugEvent::DramWrite { access, lanes } = *event {
                    writes.push(at, access, self.progress.cpu_writer, lanes);
                }
            }
        }
        if let Some(profile) = &mut self.profile {
            for &event in events {
                profile.event(at, event);
            }
        }
        if let Some(load) = &mut self.load {
            for &event in events {
                load.event(at, event);
            }
        }
        if let Some(timeline) = &mut self.bus_timeline {
            for &event in events {
                timeline.event(at, event);
            }
        }
        if let Some(video) = &mut self.video {
            for &event in events {
                video.retain(at, event);
            }
        }
        if let Some((_, recorder)) = &mut self.devices {
            for &event in events {
                recorder.retain(at, event);
            }
        }
        if self.retain_faults
            && let Some(faults) = &mut self.faults
        {
            for &event in events {
                faults.retain(at, event);
            }
        }
        core::mem::swap(&mut self.progress, &mut self.trial);
    }
}

fn advance_step(step: &mut Step, at: u64, event: DebugEvent) {
    if matches!(step.wait, Wait::Boundary { .. }) {
        return;
    }
    let source_id = step.source();
    match event {
        DebugEvent::RiscIrq { variant, .. }
        | DebugEvent::RiscHandler { variant, .. }
        | DebugEvent::RiscRetire { variant, .. }
            if source(risc_master(variant)) != source_id =>
        {
            return;
        }
        _ => {}
    }
    match (source_id, event) {
        (
            M68K,
            DebugEvent::Cpu(ProbeEvent::Accept {
                kind: InputKind::Interrupt,
                ..
            }),
        )
        | (_, DebugEvent::RiscIrq { .. }) => {
            step.wait = Wait::Interrupt(Some(Time::jag(at)));
        }
        (
            M68K,
            DebugEvent::CpuBoundary {
                at,
                commit,
                handler,
            },
        ) => {
            let cut = at.max(commit + 1);
            let detail = if let Some(pc) = handler {
                let accepted_at = match step.wait {
                    Wait::Interrupt(at) => at,
                    _ => None,
                };
                Boundary::Handler { pc, accepted_at }
            } else if matches!(step.wait, Wait::Interrupt(_)) {
                return;
            } else {
                Boundary::Retirement
            };
            step.wait = Wait::Boundary { at, cut, detail };
        }
        (_, DebugEvent::RiscHandler { pc, .. }) => {
            let accepted_at = match step.wait {
                Wait::Interrupt(at) => at,
                _ => None,
            };
            step.wait = Wait::Boundary {
                at,
                cut: at + 1,
                detail: Boundary::Handler { pc, accepted_at },
            };
        }
        (_, DebugEvent::RiscRetire { pc, branch, .. }) => match step.wait {
            Wait::Retirement
                if branch && matches!(step.unit, StepUnit::BranchAndDelaySlot { .. }) =>
            {
                step.wait = Wait::Slot((pc + 2) & MAX_ADDRESS);
            }
            Wait::Slot(slot) if slot != pc => {}
            Wait::Interrupt(_) => {}
            _ => {
                step.wait = Wait::Boundary {
                    at,
                    cut: at + 1,
                    detail: Boundary::Retirement,
                }
            }
        },
        _ => {}
    }
}

fn matches_pc(rule: &RuleSelector, pc: u32) -> bool {
    match rule {
        RuleSelector::Instruction { pc: wanted }
        | RuleSelector::Conditional {
            trigger: top_host_api::RuleTrigger::Pc(wanted),
            ..
        } => *wanted == pc,
        RuleSelector::Access {
            addresses,
            kind: AccessKind::Execute,
            ..
        } => addresses.contains(&u64::from(pc)),
        _ => false,
    }
}

fn stop(
    id: RuleId,
    source: SourceId,
    at: u64,
    occurrence: u64,
    pending: bool,
    detail: StopDetail,
) -> DebugStop {
    DebugStop {
        source,
        at: Time::jag(at),
        occurrence,
        rule_id: id,
        pending,
        detail,
        location: None,
        activity: None,
    }
}

pub(super) fn source(master: u8) -> SourceId {
    match master {
        debug::CPU => M68K,
        debug::GPU => GPU,
        debug::DSP => DSP,
        _ => SourceId(u32::from(master) + 32),
    }
}

pub(super) const fn risc_master(variant: Variant) -> u8 {
    match variant {
        Variant::Gpu => debug::GPU,
        Variant::Dsp => debug::DSP,
    }
}

fn access_kind(kind: CycleKind) -> Option<AccessKind> {
    match kind {
        CycleKind::Fetch | CycleKind::Iack | CycleKind::Pin => None,
        kind if kind.is_write() => Some(AccessKind::Write),
        _ => Some(AccessKind::Read),
    }
}

pub(super) fn covers(access: DebugAccess, address: u64) -> bool {
    let Some(offset) = address.checked_sub(u64::from(access.address)) else {
        return false;
    };
    offset < u64::from(access.width) && access.lanes & (0x80 >> offset) != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jag::GPU_SPACE;
    use top_host_api::RuleAction;

    const BRANCH: u32 = 0xf0_3000;
    const SLOT: u32 = BRANCH + 2;

    fn start(pc: u32) -> DebugEvent {
        DebugEvent::RiscStart {
            variant: Variant::Gpu,
            pc,
            word: 0,
        }
    }

    fn retirement(pc: u32, branch: bool) -> DebugEvent {
        DebugEvent::RiscRetire {
            variant: Variant::Gpu,
            pc,
            branch,
        }
    }

    #[test]
    fn only_rules_reported_at_the_pending_occurrence_are_waived() {
        let rule = Rule {
            source: GPU,
            selector: RuleSelector::Instruction { pc: BRANCH },
        };
        let mut debug = Debug::default();
        debug.rules.push((1, rule.clone()));
        debug.begin(Time::jag(50), false);
        assert_eq!(debug.check(10, &[start(BRANCH)]), Some(10));
        assert_eq!(debug.finish(Time::jag(10))[0].rule_id, 1);

        debug.rules.push((2, rule));
        debug.begin(Time::jag(50), false);
        assert_eq!(debug.check(10, &[start(BRANCH)]), Some(10));
        assert_eq!(debug.finish(Time::jag(10))[0].rule_id, 2);

        debug.begin(Time::jag(50), false);
        assert_eq!(debug.check(10, &[start(BRANCH)]), None);
        debug.retain(10, &[start(BRANCH)]);
        assert_eq!(debug.check(20, &[start(BRANCH)]), Some(20));
        assert_eq!(debug.finish(Time::jag(20)).len(), 2);
    }

    #[test]
    fn single_step_stops_on_branch_and_pair_step_waits_for_slot() {
        let mut debug = Debug::default();
        debug.set_step(Step::new(1, StepUnit::Instruction { master: GPU }, false));
        debug.begin(Time::jag(50), false);
        assert_eq!(debug.check(10, &[retirement(BRANCH, true)]), Some(11));
        debug.retain(10, &[retirement(BRANCH, true)]);
        assert_eq!(debug.finish(Time::jag(11))[0].rule_id, 1);

        debug.set_step(Step::new(
            2,
            StepUnit::BranchAndDelaySlot { master: GPU },
            false,
        ));
        debug.begin(Time::jag(50), false);
        assert_eq!(debug.check(10, &[retirement(BRANCH, true)]), None);
        debug.retain(10, &[retirement(BRANCH, true)]);
        assert_eq!(debug.check(20, &[retirement(SLOT, false)]), Some(21));
        debug.retain(20, &[retirement(SLOT, false)]);
        assert_eq!(debug.finish(Time::jag(21))[0].rule_id, 2);
    }

    #[test]
    fn post_watch_wins_a_step_tie_and_only_strobed_dram_bytes_have_a_writer() {
        let mut debug = Debug {
            writes: Some(Writes::new(Time::jag(0))),
            ..Debug::default()
        };
        debug.rules.push((
            1,
            Rule {
                source: GPU,
                selector: RuleSelector::Access {
                    space: AccessSpace::Architectural(GPU_SPACE),
                    addresses: 0x1901..=0x1901,
                    kind: AccessKind::Write,
                    lanes: 0,
                    phase: AccessPhase::Post,
                    value: Some(0x1234),
                    status: None,
                    action: RuleAction::Stop,
                },
            },
        ));
        debug.set_step(Step::new(
            2,
            StepUnit::BranchAndDelaySlot { master: GPU },
            false,
        ));
        debug.begin(Time::jag(50), false);
        debug.rules.push((
            3,
            Rule {
                source: GPU,
                selector: RuleSelector::Instruction { pc: SLOT },
            },
        ));
        let branch = [retirement(BRANCH, true)];
        assert_eq!(debug.check(10, &branch), None);
        debug.retain(10, &branch);
        let operand = [
            start(SLOT),
            DebugEvent::RiscOperand {
                variant: Variant::Gpu,
                pc: SLOT,
                logical: 0x1901,
                address: 0x1900,
                width: 2,
                kind: CycleKind::Write,
            },
        ];
        assert_eq!(debug.check(12, &operand), Some(12));
        assert_eq!(debug.finish(Time::jag(12))[0].rule_id, 3);
        assert!(debug.progress.operands.is_empty());

        debug.begin(Time::jag(50), false);
        assert_eq!(debug.check(12, &operand), None);
        debug.retain(12, &operand);

        let access = DebugAccess {
            master: debug::GPU,
            address: 0x1900,
            width: 2,
            lanes: 0x80,
            kind: CycleKind::Write,
            data: 0x1234,
            status: top_core::CycleStatus::Ok,
            sequence: Some(3),
            pc: Some(SLOT),
        };
        let effects = [
            DebugEvent::DramWrite {
                access,
                lanes: 0x10,
            },
            DebugEvent::RiscAccess(access),
            retirement(SLOT, false),
        ];
        assert_eq!(debug.check(20, &effects), Some(21));
        debug.retain(20, &effects);
        let stops = debug.finish(Time::jag(21));
        assert_eq!(stops.len(), 1);
        assert_eq!(stops[0].rule_id, 1);
        assert!(!debug.step_pending());
        let history = debug.writes.unwrap();
        assert_eq!(history.entries.len(), 1);
        let (beat, writer) = history.entries[0];
        assert!(covers(beat, 0x1900));
        assert!(!covers(beat, 0x1901));
        assert_eq!(writer.source, GPU);
        assert_eq!(writer.lanes, 0x10);
        assert_eq!(writer.origin, WriterOrigin::Instruction { pc: SLOT });
    }

    #[test]
    fn interrupt_entry_selected_before_the_slot_keeps_the_acceptance_edge() {
        let mut debug = Debug::default();
        debug.set_step(Step::new(
            1,
            StepUnit::BranchAndDelaySlot { master: GPU },
            false,
        ));
        debug.begin(Time::jag(50), false);
        let branch = [retirement(BRANCH, true)];
        let irq = [DebugEvent::RiscIrq {
            variant: Variant::Gpu,
            source: 2,
        }];
        assert_eq!(debug.check(10, &branch), None);
        debug.retain(10, &branch);
        assert_eq!(debug.check(12, &irq), None);
        debug.retain(12, &irq);
        let handler = [DebugEvent::RiscHandler {
            variant: Variant::Gpu,
            pc: 0xf0_3020,
        }];
        assert_eq!(debug.check(17, &handler), Some(18));
        debug.retain(17, &handler);
        assert_eq!(
            debug.finish(Time::jag(18))[0].detail,
            StopDetail::HandlerEntry {
                pc: 0xf0_3020,
                accepted_at: Some(Time::jag(12))
            }
        );
    }
}
