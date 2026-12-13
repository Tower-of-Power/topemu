// SPDX-License-Identifier: MPL-2.0
use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, Finish, InputKind, Limit, Master, ProbeEvent,
    SampleAt, SampleState, Sampled, Size, Stop, Timing,
};
use top_time::Time;

use crate::{
    Commit, Cond, DECODE, EDGE_LIST, ENTRIES, Edge, Kind, MICRO_OPS, NODE_EDGES, SPECIAL, Segment,
    Silicon, Space, TIMINGS, Target, Z80, Z80Inputs,
    alu::PV,
    operands::pair,
    state::{Decode, Pos, ResetFetch, ResultLatch, SampleInputs},
    tables::INDEXED_OPCODE_EXTRA_CLOCKS,
};

fn decode_uop(space: Space, opcode: u8, decode: Decode) -> (u16, Segment, u16) {
    let entry = DECODE[space as usize][usize::from(opcode)];
    let form = ENTRIES[usize::from(entry)];
    if decode == Decode::Im0 {
        (
            entry,
            Segment::Im0,
            form.im0_start.expect("generated IM 0 entry"),
        )
    } else {
        (entry, Segment::Normal, form.start)
    }
}

pub(crate) fn edge_for(upc: u16, cond: Cond) -> Option<Edge> {
    let span = NODE_EDGES[usize::from(upc)];
    span.get(&EDGE_LIST)
        .expect("generated Z80 edge span")
        .iter()
        .find(|edge| edge.cond.raw() == cond.raw())
        .copied()
}

const fn next_r(r: u8) -> u8 {
    (r & 0x80) | (r.wrapping_add(1) & 0x7f)
}

pub(crate) const fn bus_kind(kind: Kind) -> Option<CycleKind> {
    match kind {
        Kind::Opcode | Kind::DummyM1 => Some(CycleKind::Fetch),
        Kind::Operand | Kind::Read => Some(CycleKind::Read),
        Kind::Write => Some(CycleKind::Write),
        Kind::PortRead => Some(CycleKind::IoRead),
        Kind::PortWrite => Some(CycleKind::IoWrite),
        Kind::Acknowledge => Some(CycleKind::Iack),
        Kind::Internal | Kind::Reset => None,
    }
}

enum ResetPhase {
    Proceed,
    Spent,
    Open,
    Stop(Stop),
}

impl Master for Z80 {
    type Inputs = Z80Inputs;

    fn now(&self) -> u64 {
        self.st.now
    }

    #[allow(clippy::too_many_lines)] // One exhaustive, ordered phase dispatch.
    fn run<B: Bus>(&mut self, bus: &mut B, inputs: &Z80Inputs, limit: Limit) -> Stop {
        for _ in 0..limit.steps {
            #[cfg(feature = "phase-measurement")]
            let phase_edge = self.st.now;
            let bound = limit.until.min(bus.until());
            if inputs.reset.edge_id != self.st.reset_seen {
                match self.reset_before_phase(bus, inputs, bound) {
                    ResetPhase::Spent => {
                        #[cfg(feature = "phase-measurement")]
                        bus.phase_step(phase_edge);
                        if B::COUNT_STEPS {
                            bus.step();
                        }
                        continue;
                    }
                    ResetPhase::Stop(stop) => {
                        #[cfg(feature = "phase-measurement")]
                        if stop == Stop::Dormant {
                            bus.phase_step(phase_edge);
                        }
                        if B::COUNT_STEPS && stop == Stop::Dormant {
                            bus.step();
                        }
                        return stop;
                    }
                    ResetPhase::Open if self.st.now < bound => return Stop::Blocked,
                    ResetPhase::Proceed | ResetPhase::Open => {}
                }
            }
            let early = self.st.now >= bound;
            if early
                && (self.st.pos != Pos::Finish
                    || self.st.effect_at.is_none()
                    || inputs.reset.edge_id != self.st.reset_seen)
            {
                return Stop::Bound;
            }
            match self.st.pos {
                Pos::Boundary => {
                    if self.st.busack {
                        if !self.release_bus(bus, inputs) {
                            return Stop::Dormant;
                        }
                        #[cfg(feature = "phase-measurement")]
                        bus.phase_step(phase_edge);
                        if B::COUNT_STEPS {
                            bus.step();
                        }
                        continue;
                    }
                    self.begin_fetch(bus);
                }
                Pos::Pre => {
                    if self.st.busack {
                        if !self.release_bus(bus, inputs) {
                            return Stop::Dormant;
                        }
                        #[cfg(feature = "phase-measurement")]
                        bus.phase_step(phase_edge);
                        if B::COUNT_STEPS {
                            bus.step();
                        }
                        continue;
                    }
                    if !self.start_phase(bus) {
                        return Stop::Blocked;
                    }
                }
                Pos::Start | Pos::Open => {
                    if let Some(stop) = self.request(bus, limit.until) {
                        #[cfg(feature = "phase-measurement")]
                        if stop == Stop::Dormant {
                            bus.phase_step(phase_edge);
                        }
                        if B::COUNT_STEPS && stop == Stop::Dormant {
                            bus.step();
                        }
                        return stop;
                    }
                }
                Pos::InCycle => {
                    self.st.sample.state = SampleState::Taken;
                    self.st.sample.seen = inputs.sampled();
                    if self.st.result.is_some() || self.internal_cycle() {
                        if let Some(stop) = self.commit_cycle(bus) {
                            #[cfg(feature = "phase-measurement")]
                            bus.phase_step(phase_edge);
                            if B::COUNT_STEPS {
                                bus.step();
                            }
                            return stop;
                        }
                    } else {
                        self.await_result();
                    }
                }
                Pos::Finish => {
                    if let Some(stop) = self.finish_result(bus) {
                        if early && stop == Stop::Blocked {
                            return Stop::Bound;
                        }
                        if stop == Stop::Blocked
                            && inputs.reset.edge_id != self.st.reset_seen
                            && self.check_reset(bus, inputs, bound, true)
                        {
                            #[cfg(feature = "phase-measurement")]
                            bus.phase_step(phase_edge);
                            if B::COUNT_STEPS {
                                bus.step();
                            }
                            continue;
                        }
                        #[cfg(feature = "phase-measurement")]
                        if stop == Stop::Dormant {
                            bus.phase_step(phase_edge);
                        }
                        if B::COUNT_STEPS && stop == Stop::Dormant {
                            bus.step();
                        }
                        return stop;
                    }
                }
                Pos::EndBoundary => {
                    let sample = core::mem::take(&mut self.st.sample);
                    self.st.pos = Pos::Boundary;
                    self.end_boundary(bus, sample.seen, false, sample.edge);
                }
                Pos::Reset => {
                    if !self.exit_reset(bus, inputs, bound) {
                        return Stop::Dormant;
                    }
                }
                Pos::HaltSample => {
                    let at = self.st.now;
                    if !self.st.special_reset_pending
                        && inputs.busreq.level == 0
                        && !self.interrupt_pending(&inputs.sampled())
                    {
                        return Stop::Dormant;
                    }
                    self.st.now = at.saturating_add(self.period());
                    self.st.regs.r = next_r(self.st.regs.r);
                    self.st.seq = self.st.seq.wrapping_add(1);
                    self.st.pos = Pos::Boundary;
                    self.st.busack = inputs.busreq.level != 0;
                    self.resume_halt_for_special_reset();
                    self.end_boundary(bus, inputs.sampled(), self.st.busack, at);
                    if self.st.busack {
                        self.signal(bus, InputKind::Dormant, self.st.now);
                        #[cfg(feature = "phase-measurement")]
                        bus.phase_step(phase_edge);
                        if B::COUNT_STEPS {
                            bus.step();
                        }
                        return Stop::Dormant;
                    }
                }
            }
            #[cfg(feature = "phase-measurement")]
            bus.phase_step(phase_edge);
            if B::COUNT_STEPS {
                bus.step();
            }
        }
        Stop::Bound
    }

    fn skip_to(&mut self, edge: u64) {
        let delta = edge.saturating_sub(self.st.now);
        if self.st.pos == Pos::HaltSample {
            let stride = 4 * self.period();
            let cycles = delta / stride;
            self.st.now += cycles * stride;
            let advance = cycles.to_le_bytes()[0];
            let r = self.st.regs.r;
            self.st.regs.r = (r & 0x80) | (r.wrapping_add(advance) & 0x7f);
            let [low, mid_low, mid_high, high, ..] = cycles.to_le_bytes();
            self.st.seq = self
                .st
                .seq
                .wrapping_add(u32::from_le_bytes([low, mid_low, mid_high, high]));
        } else if self.st.busack || self.st.pos == Pos::Reset {
            self.st.now += delta - delta % self.period();
        }
    }
}

impl Z80 {
    /// Whether a board-level hold may pause this phase without dropping a
    /// granted bus access, an in-cycle sample or an owed retirement.
    #[must_use]
    pub const fn can_suspend_execution(&self) -> bool {
        matches!(
            self.st.pos,
            Pos::Boundary | Pos::Pre | Pos::Start | Pos::HaltSample
        )
    }

    /// Resume an ungranted phase on a legal T-state after a board-level hold.
    ///
    /// # Panics
    /// A granted or internally timed phase must finish before this call.
    pub fn resume_suspended(&mut self, edge: u64) {
        assert!(self.can_suspend_execution());
        if self.st.now < edge {
            self.st.now = edge;
            if self.st.pos == Pos::Start {
                self.st.req.request.edge = edge;
                self.st.before_probed = false;
            }
        }
    }

    /// Clock after a dormant span; refresh and sequence counters are committed
    /// by `Master::skip_to` before the next CPU entry or canonical cut.
    #[must_use]
    pub fn skipped_now(&self, edge: u64) -> u64 {
        let stride = if self.st.pos == Pos::HaltSample {
            4 * self.period()
        } else if self.st.busack || self.st.pos == Pos::Reset {
            self.period()
        } else {
            return self.st.now;
        };
        self.st.now + edge.saturating_sub(self.st.now) / stride * stride
    }

    /// Validate the board's receipt and return the next phase edge of the CPU.
    /// `decided` is the reset capture the composition last settled with this
    /// CPU. The CPU records a capture as seen in the step that calls
    /// `abandon` or `dismiss`, so the two agree at every cut.
    ///
    /// # Errors
    /// The continuation cannot consume the board's request or timing, or
    /// the two sides disagree on the last reset capture they settled.
    pub fn validate_transaction(
        s: &crate::Z80State,
        record: &top_bus::Transaction,
        decided: u64,
    ) -> Result<u64, top_state::StateError> {
        use top_bus::RecordPhase;
        if s.reset_seen != decided {
            return Err(top_state::StateError::InvalidScalar);
        }
        let phase_kind = match s.decode {
            Decode::None => MICRO_OPS
                .get(usize::from(s.upc))
                .and_then(|op| bus_kind(op.kind)),
            Decode::M1 => Some(CycleKind::Fetch),
            Decode::Indexed => Some(CycleKind::Read),
            Decode::Im0 => Some(CycleKind::Iack),
        };
        let receipt = matches!(s.pos, Pos::Open | Pos::Finish | Pos::InCycle);
        let live = record.phase() != RecordPhase::Idle && !record.is_abandoned();
        if s.pos == Pos::Start && (phase_kind != Some(s.req.kind) || s.req.request.edge != s.now) {
            return Err(top_state::StateError::InvalidScalar);
        }
        if live {
            let timing = record.timing();
            // Every granted Z80 M-cycle has a sample. finish() can
            // acknowledge an early sample, but only after the CPU took it.
            if record.phase() != RecordPhase::Posted
                && (timing.sample == SampleAt::None && s.sample.state != SampleState::Taken
                    || matches!(s.req.kind, CycleKind::Fetch | CycleKind::Iack)
                        && timing.sample != SampleAt::Open
                        && !timing.result_first())
            {
                return Err(top_state::StateError::InvalidScalar);
            }
            // The CPU takes an in-cycle sample at its own edge. At Finish it
            // therefore holds the sample exactly when the record's sample
            // edge came before the effect; a later sample is still owed and
            // arrives with the result.
            if s.pos == Pos::Finish
                && let (SampleAt::At(sample), Some(effect)) = (timing.sample, timing.effect)
                && (s.sample.state == SampleState::Taken) != (sample < effect)
            {
                return Err(top_state::StateError::InvalidScalar);
            }
            if !(receipt || s.pos == Pos::Start)
                || receipt == (record.phase() == RecordPhase::Posted)
                || s.result.is_some()
                || record.req() != &s.req
                || phase_kind != Some(s.req.kind)
                || receipt
                    && (timing.grant != s.grant_at
                        || s.effect_at.is_some() && timing.effect != s.effect_at
                        // Only a wait the CPU saw open (Pos::Open) learns its
                        // effect after the grant.
                        || s.effect_at.is_none()
                            && timing.effect.is_some()
                            && s.pos != Pos::Open
                        || s.pos == Pos::InCycle && timing.sample != SampleAt::At(s.sample.edge))
            {
                return Err(top_state::StateError::InvalidScalar);
            }
        } else if matches!(s.pos, Pos::Open | Pos::Finish)
            || s.pos == Pos::InCycle && phase_kind.is_some() && s.result.is_none()
        {
            return Err(top_state::StateError::InvalidScalar);
        }
        Ok(s.now)
    }

    fn period(&self) -> u64 {
        u64::from(self.cfg.period.get())
    }

    fn signal<B: Bus>(&self, bus: &mut B, kind: InputKind, at: u64) {
        if B::OBSERVED {
            bus.probe(&ProbeEvent::Accept {
                master: self.cfg.master,
                kind,
                at,
            });
        }
    }

    fn set_entry(&mut self, entry: u16) {
        if let Some(form) = ENTRIES.get(usize::from(entry)) {
            self.st.entry = entry;
            self.st.segment = Segment::Normal;
            self.st.upc = form.start;
            self.st.decode = Decode::None;
            self.st.pos = Pos::Pre;
        }
    }

    fn reset_before_phase<B: Bus>(
        &mut self,
        bus: &mut B,
        inputs: &Z80Inputs,
        bound: u64,
    ) -> ResetPhase {
        if self.st.pos == Pos::Start && bus.granted(self.cfg.master, self.st.seq) {
            self.request(bus, bound);
            return ResetPhase::Spent;
        }
        let open = self.st.pos == Pos::Open;
        if open
            || (self.st.pos == Pos::InCycle
                && self.st.effect_at.is_none()
                && self.st.result.is_none()
                && !self.internal_cycle())
        {
            // A reissue starts nothing for a granted record; it returns where
            // the record stands (ADR-0007 §5). Take any change before deciding.
            match bus.cycle(&self.st.req) {
                Access::Granted(timing) if timing.effect.is_some() => {
                    self.accept_timing(timing, false);
                    return ResetPhase::Spent;
                }
                Access::Done(cycle) => {
                    self.note_grant(cycle.grant);
                    return self
                        .take_result(bus, cycle)
                        .map_or(ResetPhase::Spent, ResetPhase::Stop);
                }
                Access::Granted(_) | Access::Posted => {}
            }
        }
        if self.check_reset(bus, inputs, bound, open) {
            ResetPhase::Spent
        } else if open {
            ResetPhase::Open
        } else {
            ResetPhase::Proceed
        }
    }

    fn check_reset<B: Bus>(
        &mut self,
        bus: &mut B,
        inputs: &Z80Inputs,
        bound: u64,
        refused: bool,
    ) -> bool {
        let reset = inputs.reset;
        let halted = self.st.pos == Pos::HaltSample;
        let t2 = if halted && reset.since > self.st.now {
            // HaltSample is T4 of a dummy M1. A dormant core has begun the
            // next one, so a later capture is read against its T2.
            Some(self.st.now.saturating_add(2 * self.period()))
        } else if halted {
            self.st.now.checked_sub(2 * self.period())
        } else {
            self.st.m1_t2
        };
        let at_t2 = t2 == Some(reset.since);
        let decision = reset
            .since
            .saturating_add(if at_t2 { self.period() } else { 0 });
        let at = self.st.now.max(decision);
        if at >= bound
            || (at_t2 && self.st.now < decision && !refused && self.st.pos != Pos::HaltSample)
        {
            return false;
        }

        if at_t2 && reset.released == Some(decision) {
            bus.dismiss(self.cfg.master, at);
            self.st.reset_seen = reset.edge_id;
            self.st.special_reset_pending = true;
            if halted && at > self.st.now {
                // §1.2: the dummy M1 that saw the pulse completes. Its own
                // HaltSample, after the decision, takes the special reset.
                let stride = 4 * self.period();
                let ahead = (at - self.st.now).div_ceil(stride) * stride;
                self.skip_to(self.st.now.saturating_add(ahead));
            }
        } else {
            let free = bus.abandon(self.cfg.master, at);
            let seq = self.st.seq.wrapping_add(1);
            self.st = Self::new(self.cfg, self.st.regs, free).st;
            self.st.seq = seq;
            self.st.reset_seen = reset.edge_id;
            self.st.nmi_accepted = inputs.nmi.edge_id;
            let reset = ENTRIES[usize::from(SPECIAL.reset)].start;
            self.prepare(MICRO_OPS[usize::from(reset)].act.into());
            self.st.pos = Pos::Reset;
            bus.interrupt_at(None);
            if B::OBSERVED {
                bus.probe_reset(self.cfg.master, at, free);
            }
        }
        true
    }

    fn exit_reset<B: Bus>(&mut self, bus: &mut B, inputs: &Z80Inputs, bound: u64) -> bool {
        let exit = self.st.now.max(inputs.reset.released.unwrap_or(0));
        if inputs.reset.level != 0 || exit >= bound {
            return false;
        }
        bus.exit_reset(self.cfg.master, exit);
        self.st.now = exit;
        self.st.nmi_accepted = inputs.nmi.edge_id;
        self.signal(bus, InputKind::Wake, exit);
        self.st.busack = inputs.busreq.level != 0;
        self.st.pos = Pos::Boundary;
        if self.st.busack {
            self.signal(bus, InputKind::Dormant, exit);
        }
        true
    }

    fn begin_fetch<B: Bus>(&mut self, bus: &mut B) {
        if self.st.special_reset_pending && self.st.reset_fetch != ResetFetch::HaltOpcode {
            self.st.special_reset_pending = false;
            self.st.halt = false;
            self.st.reset_fetch = ResetFetch::Dummy;
            self.set_entry(SPECIAL.halt);
        } else if self.st.halt {
            if self.cfg.private_ram_halt && self.st.regs.pc < 0x4000 {
                self.st.now = self.st.now.saturating_add(3 * self.period());
                self.st.pos = Pos::HaltSample;
            } else {
                self.set_entry(SPECIAL.halt);
            }
        } else {
            if !self.st.instruction_active {
                self.st.instruction_active = true;
                self.st.instruction_pc = u32::from(self.st.regs.pc);
                if B::OBSERVED {
                    if B::RULE_REGISTERS
                        && bus.wants_pc_registers(self.cfg.master, u32::from(self.st.regs.pc))
                    {
                        bus.pc_registers(self.st.regs.sample());
                    }
                    bus.probe(&ProbeEvent::Insn {
                        master: self.cfg.master,
                        pc: u32::from(self.st.regs.pc),
                        at: self.st.now,
                    });
                }
            }
            self.st.pos = Pos::Pre;
            self.st.space = Space::Base;
            self.st.decode = Decode::M1;
        }
    }

    fn start_phase<B: Bus>(&mut self, bus: &mut B) -> bool {
        self.st.cond = Cond::Next.raw();
        self.st.result = None;
        self.st.effect_at = None;
        self.st.sample = Sampled::default();
        self.st.before_probed = false;
        let (kind, extra) = match self.st.decode {
            Decode::M1 => (Kind::Opcode, 0),
            Decode::Indexed => (Kind::Operand, INDEXED_OPCODE_EXTRA_CLOCKS),
            Decode::Im0 => (Kind::Acknowledge, 0),
            Decode::None => {
                let Some(uop) = MICRO_OPS.get(usize::from(self.st.upc)) else {
                    return false;
                };
                let timing = TIMINGS[usize::from(uop.timing)];
                self.st.cond = self.prepare(uop.act.into()).raw();
                if bus_kind(uop.kind).is_none() {
                    // Reset pin qualification belongs to the physical clock grid.
                    let clocks = u64::from(if uop.kind.is_reset() {
                        u32::from(timing.t)
                    } else {
                        bus.charge(u16::from(timing.t))
                    });
                    self.st.next_edge = self.st.now.saturating_add(clocks * self.period());
                    if timing.busreq_t.is_some() {
                        self.sample_due(self.st.next_edge.saturating_sub(self.period()));
                    } else {
                        self.st.now = self.st.next_edge;
                        self.st.pos = Pos::Reset;
                    }
                    return true;
                }
                (uop.kind, timing.extra_clocks)
            }
        };
        let Some(cycle_kind) = bus_kind(kind) else {
            return false;
        };
        let addr = if kind.uses_pc() {
            self.st.regs.pc
        } else {
            self.st.addr
        };
        // R is incremented at commit (ADR-0004 §4). Only its low seven bits drive refresh.
        let refresh = kind
            .refreshes()
            .then(|| pair(self.st.regs.i, self.st.regs.r & 0x7f));
        self.st.req = CycleReq {
            master: self.cfg.master,
            seq: self.st.seq,
            kind: cycle_kind,
            addr: u32::from(addr),
            size: Size::Byte,
            data: if cycle_kind.is_write() {
                u32::from(self.st.write)
            } else {
                0
            },
            request: Time {
                domain: self.cfg.domain,
                edge: self.st.now,
            },
            fc: 0,
            refresh,
            extra_clocks: extra,
        };
        self.st.pos = Pos::Start;
        true
    }

    fn request<B: Bus>(&mut self, bus: &mut B, until: u64) -> Option<Stop> {
        let req = self.st.req;
        if !self.st.before_probed {
            if B::ACCESS_PROBES {
                bus.probe(&ProbeEvent::Before {
                    master: req.master,
                    addr: req.addr,
                    kind: req.kind,
                    at: req.request.edge,
                });
                if self.st.now >= until.min(bus.until()) {
                    return Some(Stop::Bound);
                }
            }
            self.st.before_probed = true;
        }
        let was_open = self.st.pos == Pos::Open;
        match bus.cycle(&req) {
            Access::Posted => Some(Stop::Blocked),
            Access::Granted(timing) => self.accept_timing(timing, was_open),
            Access::Done(cycle) => {
                self.note_grant(cycle.grant);
                self.take_result(bus, cycle)
            }
        }
    }

    fn accept_timing(&mut self, timing: Timing, was_open: bool) -> Option<Stop> {
        self.note_grant(timing.grant);
        self.st.grant_at = timing.grant;
        self.st.effect_at = timing.effect;
        if self.st.sample.state != SampleState::Taken {
            self.check_cycle_sample(timing);
            if let SampleAt::At(at) = timing.sample {
                if !timing.result_first() {
                    self.sample_due(at);
                    return None;
                }
            } else if timing.effect.is_none() {
                self.st.now = timing.grant;
                self.st.pos = Pos::Open;
                return was_open.then_some(Stop::Blocked);
            }
        } else if timing.effect.is_none() {
            return Some(Stop::Blocked);
        }
        self.await_result();
        None
    }

    fn note_grant(&mut self, grant: u64) {
        if self.st.req.kind == CycleKind::Fetch {
            self.st.m1_t2 = Some(grant.saturating_add(self.period()));
            if self.st.reset_fetch == ResetFetch::Dummy {
                // The request has already latched the pre-reset PC.
                self.st.regs.pc = 0;
            }
        }
    }

    fn check_cycle_sample(&self, timing: Timing) {
        debug_assert!(
            timing.sample != SampleAt::None,
            "Z80 bus cycle needs a sample"
        );
        if matches!(self.st.req.kind, CycleKind::Fetch | CycleKind::Iack) {
            debug_assert!(
                timing.sample == SampleAt::Open || timing.result_first(),
                "data-timed Z80 cycle needs its result before its sample"
            );
        }
    }

    fn await_result(&mut self) {
        self.st.now = self.st.effect_at.unwrap_or(self.st.grant_at);
        self.st.pos = Pos::Finish;
    }

    fn sample_due(&mut self, edge: u64) {
        self.st.now = edge;
        self.st.sample = Sampled {
            state: SampleState::Due,
            edge,
            seen: SampleInputs::default(),
        };
        self.st.pos = Pos::InCycle;
    }

    fn finish_result<B: Bus>(&mut self, bus: &mut B) -> Option<Stop> {
        match bus.finish(self.cfg.master, self.st.seq) {
            Finish::Done(cycle) => self.take_result(bus, cycle),
            Finish::Pending => {
                if self.st.effect_at.is_none() {
                    self.st.pos = Pos::Open;
                }
                Some(Stop::Blocked)
            }
        }
    }

    fn take_result<B: Bus>(&mut self, bus: &mut B, cycle: Cycle) -> Option<Stop> {
        let res = result(cycle);
        if B::OBSERVED
            && B::INSTRUCTION_BYTES
            && self.st.instruction_active
            && ((match self.st.decode {
                Decode::M1 | Decode::Indexed => true,
                Decode::None | Decode::Im0 => false,
            }) || self.st.decode == Decode::None
                && (match MICRO_OPS[usize::from(self.st.upc)].kind {
                    Kind::Operand => true,
                    Kind::Opcode
                    | Kind::Read
                    | Kind::Write
                    | Kind::PortRead
                    | Kind::PortWrite
                    | Kind::Internal
                    | Kind::Acknowledge
                    | Kind::DummyM1
                    | Kind::Reset => false,
                }))
        {
            bus.instruction_bytes(self.st.req.addr, &[res.data]);
        }
        if B::ACCESS_PROBES {
            bus.probe(&ProbeEvent::After {
                master: self.cfg.master,
                addr: self.st.req.addr,
                size: self.st.req.size,
                pc: self
                    .st
                    .instruction_active
                    .then(|| self.debug_location(false))
                    .flatten()
                    .map(u32::from),
                data: if self.st.req.kind.is_write() {
                    self.st.req.data
                } else {
                    u32::from(res.data)
                },
                kind: self.st.req.kind,
                at: res.effect,
            });
        }
        self.st.grant_at = cycle.grant;
        self.st.effect_at = Some(cycle.effect);
        self.st.result = Some(res);
        self.st.next_edge = cycle.end;
        let decode = self.st.decode;
        let mut extension = 0;
        if decode != Decode::None {
            let (entry, segment, start) = decode_uop(self.st.space, res.data, decode);
            self.st.opcode = res.data;
            self.st.entry = entry;
            self.st.segment = segment;
            self.st.upc = start;
            if decode != Decode::Indexed {
                let timing = MICRO_OPS[usize::from(start)].timing;
                let extra = TIMINGS[usize::from(timing)].extra_clocks;
                if extra != 0 {
                    extension = u64::from(bus.charge(extra)) * self.period();
                    self.st.next_edge = cycle.end.saturating_add(extension);
                }
            }
        }
        if let SampleAt::At(sample) = cycle.sample {
            debug_assert!(cycle.effect <= sample && self.st.sample.state != SampleState::Taken);
            self.sample_due(sample.saturating_add(extension));
            return None;
        }
        debug_assert_eq!(cycle.sample, SampleAt::None);
        debug_assert_eq!(
            self.st.sample.state,
            SampleState::Taken,
            "missing Z80 bus sample"
        );
        self.commit_cycle(bus)
    }

    fn internal_cycle(&self) -> bool {
        self.st.decode == Decode::None && MICRO_OPS[usize::from(self.st.upc)].kind.is_internal()
    }

    fn commit_cycle<B: Bus>(&mut self, bus: &mut B) -> Option<Stop> {
        let commit = if B::OBSERVED {
            self.st
                .now
                .max(self.st.result.map_or(0, |result| result.effect))
        } else {
            0
        };
        if B::OBSERVED {
            bus.committed(commit);
        }
        self.st.now = self.st.next_edge;
        let data = self.st.result.take().map_or(0, |res| {
            self.st.seq = self.st.seq.wrapping_add(1);
            res.data
        });
        let sampled = core::mem::take(&mut self.st.sample);
        self.st.m1_t2 = None;
        if self.st.reset_fetch == ResetFetch::Dummy {
            self.st.reset_fetch = ResetFetch::None;
            self.st.pos = Pos::Boundary;
            self.st.busack = sampled.seen.busreq.level != 0;
            self.end_boundary(bus, sampled.seen, self.st.busack, sampled.edge);
            return self.stop_for_busack(bus);
        }
        let was_decoding = self.st.decode;
        self.st.decode = Decode::None;
        let uop = MICRO_OPS[usize::from(self.st.upc)];
        self.commit_byte(uop.kind.commit(), data);
        if uop.kind.is_dummy_m1() {
            self.resume_halt_for_special_reset();
        }
        if was_decoding == Decode::Im0 {
            self.st.regs.wz = u16::from(data);
        }
        let prepared = Cond::from_raw(self.st.cond).expect("validated Z80 condition");
        // A taken CALL/RST replaces the live return PC on its last push.
        let return_pc = self.st.regs.pc;
        let cond = self.complete(uop.act.into(), data).unwrap_or(prepared);
        self.st.cond = cond.raw();
        let edge = edge_for(self.st.upc, cond)
            .expect("generated outcome for Z80 action or validated continuation");
        self.st.pos = Pos::Pre;
        self.st.busack = sampled.seen.busreq.level != 0;
        match edge.target {
            Target::Pc(index) => self.st.upc = index,
            Target::Prefix(space) => {
                self.st.space = space;
                if matches!(space, Space::Ddcb | Space::Fdcb) {
                    self.set_entry(SPECIAL.index_displacement);
                } else {
                    self.st.decode = Decode::M1;
                }
            }
            Target::IndexedOpcode => self.st.decode = Decode::Indexed,
            Target::Boundary | Target::Repeat | Target::Halt | Target::Handler => {
                let was_halted = self.st.halt;
                self.st.halt =
                    edge.target.is_halt() && self.st.reset_fetch != ResetFetch::HaltOpcode;
                self.st.pos = Pos::Boundary;
                self.st.space = Space::Base;
                let announce = B::OBSERVED || self.st.now > bus.boundary_horizon();
                let entry = edge.target.is_handler() || self.st.segment == Segment::Im0;
                if B::STACK_BOUNDARIES && (entry || self.st.instruction_active) {
                    bus.stack_boundary(self.stack_boundary(uop.act, entry, return_pc));
                }
                self.st.segment = Segment::Normal;
                if announce && entry {
                    bus.boundary(
                        self.cfg.master,
                        self.st.now,
                        Some(u32::from(self.st.regs.pc)),
                        commit,
                    );
                }
                let retired = core::mem::take(&mut self.st.instruction_active);
                if retired {
                    bus.instruction_retired(self.st.now);
                }
                if retired && announce {
                    bus.boundary(self.cfg.master, self.st.now, None, commit);
                }
                if edge.interrupts {
                    self.st.boundary_owed = self.st.busack;
                    if !self.st.busack
                        && !self.st.special_reset_pending
                        && self.interrupt_pending(&sampled.seen)
                    {
                        self.st.sample = sampled;
                        self.st.pos = Pos::EndBoundary;
                    }
                }
                // ADR-0007 §10: `Halted` is a Z80 that has executed HALT.
                if self.st.halt && !was_halted && self.st.pos != Pos::EndBoundary {
                    self.signal(bus, InputKind::Halted, self.st.now);
                }
            }
            Target::ResetHeld => self.st.pos = Pos::Reset,
        }
        self.stop_for_busack(bus)
    }

    // Classify the action that actually retired, so an untaken conditional
    // call or return is ordinary, and ignored prefixes need no special case.
    // The Ordinary arm lists every remaining Act variant (ADR-0007 §12.2).
    #[allow(clippy::too_many_lines)]
    fn stack_boundary(
        &self,
        act: crate::Act,
        entry: bool,
        return_pc: u16,
    ) -> top_bus::observe::StackBoundary {
        use crate::Act;
        use top_bus::observe::{StackBoundary, StackFlow, StackLevel};
        let regs = &self.st.regs;
        let level = StackLevel {
            sp: u32::from(regs.sp),
            supervisor: false,
        };
        let pushed_sp = u32::from(regs.sp.wrapping_add(2));
        let flow = if entry {
            StackFlow::Interrupt
        } else {
            match act {
                Act::CallPushLowStep5 | Act::RstPushLowStep3 => StackFlow::Call {
                    return_pc: u32::from(return_pc),
                    caller: StackLevel {
                        sp: pushed_sp,
                        ..level
                    },
                },
                Act::RetStackHighStep3
                | Act::RetConditionalStackHighStep3
                | Act::ReturnInterruptStackHighStep3 => StackFlow::Return { popped: level },
                Act::AdcByteDataStep2
                | Act::AdcByteDataStep4
                | Act::AdcByteDisplacementStep2
                | Act::AdcByteImmediateStep2
                | Act::AdcByteIndexAddressStep3
                | Act::AdcByteOpcodeStep1
                | Act::AdcWordAluHighStep3
                | Act::AdcWordAluLowStep2
                | Act::AdcWordOpcodeStep1
                | Act::AddByteDataStep2
                | Act::AddByteDataStep4
                | Act::AddByteDisplacementStep2
                | Act::AddByteImmediateStep2
                | Act::AddByteIndexAddressStep3
                | Act::AddByteOpcodeStep1
                | Act::AddWordAluHighStep3
                | Act::AddWordAluLowStep2
                | Act::AddWordOpcodeStep1
                | Act::AndByteDataStep2
                | Act::AndByteDataStep4
                | Act::AndByteDisplacementStep2
                | Act::AndByteImmediateStep2
                | Act::AndByteIndexAddressStep3
                | Act::AndByteOpcodeStep1
                | Act::BitDataStep2
                | Act::BitIndexedOpcodeStep1
                | Act::BitOpcodeStep1
                | Act::BlockCompareBlockSourceStep2
                | Act::BlockCompareCompareStep3
                | Act::BlockCompareCompareStep3Select
                | Act::BlockCompareOpcodeStep1
                | Act::BlockCompareRewindStep4
                | Act::BlockInputBlockDestinationStep3
                | Act::BlockInputBlockDestinationStep3Select
                | Act::BlockInputOpcodeStep1
                | Act::BlockInputPortDataStep2
                | Act::BlockInputRewindStep4
                | Act::BlockOutputBlockSourceStep2
                | Act::BlockOutputOpcodeStep1
                | Act::BlockOutputPortStoreStep3
                | Act::BlockOutputPortStoreStep3Select
                | Act::BlockOutputRewindStep4
                | Act::BlockTransferBlockDestinationStep3
                | Act::BlockTransferBlockDestinationStep3Select
                | Act::BlockTransferBlockSourceStep2
                | Act::BlockTransferOpcodeStep1
                | Act::BlockTransferRewindStep4
                | Act::CallImmediateHighStep3
                | Act::CallImmediateLowStep2
                | Act::CallImmediateLowStep2Select
                | Act::CallOpcodeStep1
                | Act::CallPushHighStep4
                | Act::CcfOpcodeStep1
                | Act::CpByteDataStep2
                | Act::CpByteDataStep4
                | Act::CpByteDisplacementStep2
                | Act::CpByteImmediateStep2
                | Act::CpByteIndexAddressStep3
                | Act::CpByteOpcodeStep1
                | Act::CplOpcodeStep1
                | Act::DaaOpcodeStep1
                | Act::DecByteDataStep2
                | Act::DecByteDataStep4
                | Act::DecByteDisplacementStep2
                | Act::DecByteIndexAddressStep3
                | Act::DecByteOpcodeStep1
                | Act::DecByteStoreStep3
                | Act::DecByteStoreStep5
                | Act::DecWordOpcodeStep1
                | Act::DiOpcodeStep1
                | Act::DjnzOpcodeStep1
                | Act::DjnzRelativeOffsetStep2Select
                | Act::DjnzRelativeTargetStep3
                | Act::EiOpcodeStep1
                | Act::ExchangeAfOpcodeStep1
                | Act::ExchangeDeHlOpcodeStep1
                | Act::ExchangeStackExchangeWriteFirstStep4
                | Act::ExchangeStackExchangeWriteSecondStep5
                | Act::ExchangeStackOpcodeStep1
                | Act::ExchangeStackStackHighStep3
                | Act::ExchangeStackStackLowStep2
                | Act::ExxOpcodeStep1
                | Act::HaltIdleDummyOpcodeStep1
                | Act::HaltOpcodeStep1
                | Act::Im0RstPushHighStep2
                | Act::Im0RstPushLowStep3
                | Act::Im0RstVectorByteStep1
                | Act::Im1IgnoreVectorStep1
                | Act::Im1PushHighStep2
                | Act::Im1PushLowStep3
                | Act::Im2PushHighStep2
                | Act::Im2PushLowStep3
                | Act::Im2VectorByteStep1
                | Act::Im2VectorHighStep5
                | Act::Im2VectorLowStep4
                | Act::ImOpcodeStep1
                | Act::InBcOpcodeStep1
                | Act::InBcPortDataStep2
                | Act::InImmediateImmediateStep2
                | Act::InImmediateOpcodeStep1
                | Act::InImmediatePortDataStep3
                | Act::IncByteDataStep2
                | Act::IncByteDataStep4
                | Act::IncByteDisplacementStep2
                | Act::IncByteIndexAddressStep3
                | Act::IncByteOpcodeStep1
                | Act::IncByteStoreStep3
                | Act::IncByteStoreStep5
                | Act::IncWordOpcodeStep1
                | Act::IndexCbDisplacementStep1
                | Act::JpImmediateHighStep3
                | Act::JpImmediateLowStep2
                | Act::JpOpcodeStep1
                | Act::JrOpcodeStep1
                | Act::JrRelativeOffsetStep2
                | Act::JrRelativeOffsetStep2Select
                | Act::JrRelativeTargetStep3
                | Act::LoadAToSpecialOpcodeStep1
                | Act::LoadByteDataStep2
                | Act::LoadByteDataStep4
                | Act::LoadByteDisplacementStep2
                | Act::LoadByteImmediateHighStep3
                | Act::LoadByteImmediateLowStep2
                | Act::LoadByteImmediateStep2
                | Act::LoadByteImmediateStep3
                | Act::LoadByteIndexAddressStep3
                | Act::LoadByteOpcodeStep1
                | Act::LoadByteStoreStep2
                | Act::LoadByteStoreStep3
                | Act::LoadByteStoreStep4
                | Act::LoadSpecialToAOpcodeStep1
                | Act::LoadStackPointerDataStep4
                | Act::LoadStackPointerDataStep5
                | Act::LoadStackPointerImmediateHighStep3
                | Act::LoadStackPointerImmediateLowStep2
                | Act::LoadStackPointerOpcodeStep1
                | Act::LoadWordDataHighStep5
                | Act::LoadWordDataLowStep4
                | Act::LoadWordImmediateHighStep3
                | Act::LoadWordImmediateLowStep2
                | Act::LoadWordOpcodeStep1
                | Act::LoadWordStoreHighStep5
                | Act::LoadWordStoreLowStep4
                | Act::NegOpcodeStep1
                | Act::NmiDummyOpcodeStep1
                | Act::NmiPushHighStep2
                | Act::NmiPushLowStep3
                | Act::NopOpcodeStep1
                | Act::OrByteDataStep2
                | Act::OrByteDataStep4
                | Act::OrByteDisplacementStep2
                | Act::OrByteImmediateStep2
                | Act::OrByteIndexAddressStep3
                | Act::OrByteOpcodeStep1
                | Act::OutBcOpcodeStep1
                | Act::OutBcPortStoreStep2
                | Act::OutImmediateImmediateStep2
                | Act::OutImmediateOpcodeStep1
                | Act::OutImmediatePortStoreStep3
                | Act::PopOpcodeStep1
                | Act::PopStackHighStep3
                | Act::PopStackLowStep2
                | Act::PrefixPrefixByteStep1
                | Act::PushOpcodeStep1
                | Act::PushPushHighStep2
                | Act::PushPushLowStep3
                | Act::ResDataStep2
                | Act::ResIndexedOpcodeStep1
                | Act::ResOpcodeStep1
                | Act::ResStoreStep3
                | Act::ResetAssertStep1
                | Act::RetConditionalOpcodeStep1Select
                | Act::RetConditionalStackLowStep2
                | Act::RetOpcodeStep1
                | Act::RetStackLowStep2
                | Act::ReturnInterruptOpcodeStep1
                | Act::ReturnInterruptStackLowStep2
                | Act::RlDataStep2
                | Act::RlIndexedOpcodeStep1
                | Act::RlOpcodeStep1
                | Act::RlStoreStep3
                | Act::RlaOpcodeStep1
                | Act::RlcDataStep2
                | Act::RlcIndexedOpcodeStep1
                | Act::RlcOpcodeStep1
                | Act::RlcStoreStep3
                | Act::RlcaOpcodeStep1
                | Act::RldDataStep2
                | Act::RldOpcodeStep1
                | Act::RldRotateDigitsStep3
                | Act::RldStoreStep4
                | Act::RrDataStep2
                | Act::RrIndexedOpcodeStep1
                | Act::RrOpcodeStep1
                | Act::RrStoreStep3
                | Act::RraOpcodeStep1
                | Act::RrcDataStep2
                | Act::RrcIndexedOpcodeStep1
                | Act::RrcOpcodeStep1
                | Act::RrcStoreStep3
                | Act::RrcaOpcodeStep1
                | Act::RrdDataStep2
                | Act::RrdOpcodeStep1
                | Act::RrdRotateDigitsStep3
                | Act::RrdStoreStep4
                | Act::RstOpcodeStep1
                | Act::RstPushHighStep2
                | Act::SbcByteDataStep2
                | Act::SbcByteDataStep4
                | Act::SbcByteDisplacementStep2
                | Act::SbcByteImmediateStep2
                | Act::SbcByteIndexAddressStep3
                | Act::SbcByteOpcodeStep1
                | Act::SbcWordAluHighStep3
                | Act::SbcWordAluLowStep2
                | Act::SbcWordOpcodeStep1
                | Act::ScfOpcodeStep1
                | Act::SetDataStep2
                | Act::SetIndexedOpcodeStep1
                | Act::SetOpcodeStep1
                | Act::SetStoreStep3
                | Act::SlaDataStep2
                | Act::SlaIndexedOpcodeStep1
                | Act::SlaOpcodeStep1
                | Act::SlaStoreStep3
                | Act::SllDataStep2
                | Act::SllIndexedOpcodeStep1
                | Act::SllOpcodeStep1
                | Act::SllStoreStep3
                | Act::SraDataStep2
                | Act::SraIndexedOpcodeStep1
                | Act::SraOpcodeStep1
                | Act::SraStoreStep3
                | Act::SrlDataStep2
                | Act::SrlIndexedOpcodeStep1
                | Act::SrlOpcodeStep1
                | Act::SrlStoreStep3
                | Act::SubByteDataStep2
                | Act::SubByteDataStep4
                | Act::SubByteDisplacementStep2
                | Act::SubByteImmediateStep2
                | Act::SubByteIndexAddressStep3
                | Act::SubByteOpcodeStep1
                | Act::XorByteDataStep2
                | Act::XorByteDataStep4
                | Act::XorByteDisplacementStep2
                | Act::XorByteImmediateStep2
                | Act::XorByteIndexAddressStep3
                | Act::XorByteOpcodeStep1 => StackFlow::Ordinary,
            }
        };
        StackBoundary {
            at: self.st.now,
            pc: u32::from(regs.pc),
            level,
            flow,
        }
    }

    fn stop_for_busack<B: Bus>(&self, bus: &mut B) -> Option<Stop> {
        if self.st.busack {
            self.signal(bus, InputKind::Dormant, self.st.now);
            return Some(Stop::Dormant);
        }
        None
    }

    fn commit_byte(&mut self, stage: Commit, data: u8) {
        let r = &mut self.st.regs;
        match stage {
            Commit::OpcodePcR => {
                if self.st.reset_fetch == ResetFetch::HaltOpcode {
                    self.st.reset_fetch = ResetFetch::None;
                } else {
                    r.pc = r.pc.wrapping_add(1);
                }
                r.r = next_r(r.r);
            }
            Commit::OperandPc => {
                r.pc = r.pc.wrapping_add(1);
                self.st.byte = data;
            }
            Commit::AcknowledgeR => {
                r.r = next_r(r.r);
                self.st.byte = data;
            }
            Commit::ReadData => self.st.byte = data,
            Commit::DummyR => r.r = next_r(r.r),
            Commit::None => {}
        }
    }

    fn resume_halt_for_special_reset(&mut self) {
        if self.st.halt && self.st.special_reset_pending {
            // §1.2: run the post-HALT opcode with its PC increment inhibited,
            // then take the dummy fetch when that instruction completes.
            self.st.halt = false;
            self.st.reset_fetch = ResetFetch::HaltOpcode;
        }
    }

    fn release_bus<B: Bus>(&mut self, bus: &mut B, inputs: &Z80Inputs) -> bool {
        if inputs.busreq.level != 0 {
            return false;
        }
        self.st.busack = false;
        self.signal(bus, InputKind::Wake, self.st.now);
        if self.st.boundary_owed {
            self.end_boundary(bus, inputs.sampled(), false, self.st.now);
        }
        true
    }

    fn interrupt_pending(&self, inputs: &SampleInputs) -> bool {
        inputs.nmi.edge_id != self.st.nmi_accepted
            || (inputs.int.level != 0 && self.st.regs.iff1 && !self.st.regs.ei)
    }

    fn end_boundary<B: Bus>(&mut self, bus: &mut B, inputs: SampleInputs, busack: bool, at: u64) {
        self.st.boundary_owed = busack;
        if busack || self.st.special_reset_pending || !self.interrupt_pending(&inputs) {
            return;
        }

        bus.interrupt_at(Some(at));
        self.signal(bus, InputKind::Interrupt, at);
        self.st.halt = false;
        let r = &mut self.st.regs;
        r.iff1 = false;
        r.ei = false;
        r.q = 0;
        if r.p && self.cfg.silicon != Silicon::Cmos {
            r.f &= !PV;
        }
        r.p = false;
        if inputs.nmi.edge_id != self.st.nmi_accepted {
            self.st.nmi_accepted = inputs.nmi.edge_id;
            self.set_entry(SPECIAL.nmi);
            return;
        }
        r.iff2 = false;
        match r.im {
            1 => self.set_entry(SPECIAL.im1),
            2 => self.set_entry(SPECIAL.im2),
            _ => {
                self.st.space = Space::Base;
                self.st.decode = Decode::Im0;
                self.st.pos = Pos::Pre;
            }
        }
    }
}

fn result(cycle: Cycle) -> ResultLatch {
    ResultLatch {
        effect: cycle.effect,
        data: cycle.data.to_le_bytes()[0],
        status: cycle.status,
    }
}

impl crate::Z80State {
    /// Restore a resolved address in the File decoder's scratch image.
    pub(crate) fn restore_file_indices(&mut self, entry: u16, pc: u16) {
        self.entry = entry;
        self.upc = pc;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Registers, Z80Config};
    use core::num::NonZeroU32;
    use top_state::Stateful;
    use top_time::DomainId;

    #[test]
    fn dormant_span_preserves_clock_refresh_and_sequence_carries() {
        let cfg = Z80Config {
            master: 0,
            domain: DomainId::Md,
            period: NonZeroU32::new(45).unwrap(),
            silicon: Silicon::Nmos,
            private_ram_halt: false,
        };
        for (pos, ack) in [
            (Pos::HaltSample, false),
            (Pos::Reset, false),
            (Pos::Reset, true),
        ] {
            let mut eager = Z80::new(cfg, Registers::power_on(), 17);
            eager.st.pos = pos;
            eager.st.busack = ack;
            eager.st.regs.r = 0xfe;
            eager.st.seq = u32::MAX - 2;
            let mut span = Z80::new(cfg, Registers::power_on(), 17);
            span.st = eager.st;
            for cut in [
                16,
                17,
                18,
                61,
                62,
                196,
                197,
                198,
                180 * (u64::from(u32::MAX) + 129),
                u64::MAX,
            ] {
                let expected = eager.skipped_now(cut);
                eager.skip_to(cut);
                assert_eq!(eager.st.now, expected);
            }
            span.skip_to(u64::MAX);
            assert_eq!(span.st.now, eager.st.now);
            assert_eq!(span.st.seq, eager.st.seq);
            assert_eq!(span.st.regs.r, eager.st.regs.r);
        }
    }

    #[test]
    fn validates_the_saved_condition_before_commit() {
        let cfg = Z80Config {
            master: 0,
            domain: DomainId::Md,
            period: NonZeroU32::MIN,
            silicon: Silicon::Nmos,
            private_ram_halt: false,
        };
        let mut st = Z80::new(cfg, Registers::power_on(), 0).st;
        st.pos = Pos::Open;

        // NOP already has its sole outcome. RET NZ substitutes its
        // taken/fallthrough result at commit.
        for opcode in [0x00_u8, 0xc0] {
            st.entry = DECODE[0][usize::from(opcode)];
            st.upc = ENTRIES[usize::from(st.entry)].start;
            st.cond = Cond::Next.raw();
            assert!(Z80::validate(&st, &cfg).is_ok());
            st.cond = Cond::Taken.raw();
            assert!(Z80::validate(&st, &cfg).is_err());
        }
    }

    #[test]
    fn a_decoded_fetch_stands_at_the_start_of_its_form() {
        let cfg = Z80Config {
            master: 0,
            domain: DomainId::Md,
            period: NonZeroU32::MIN,
            silicon: Silicon::Nmos,
            private_ram_halt: false,
        };
        // The opcode byte of RET NZ has arrived and its sample is still due.
        let mut st = Z80::new(cfg, Registers::power_on(), 0).st;
        let (entry, segment, start) = decode_uop(Space::Base, 0xc0, Decode::M1);
        st.pos = Pos::InCycle;
        st.decode = Decode::M1;
        st.opcode = 0xc0;
        st.entry = entry;
        st.segment = segment;
        st.upc = start;
        st.cond = Cond::Next.raw();
        st.result = Some(crate::state::ResultLatch {
            effect: 0,
            data: 0xc0,
            status: top_bus::CycleStatus::Ok,
        });
        st.effect_at = Some(0);
        st.sample = top_bus::Sampled {
            state: SampleState::Due,
            edge: st.now,
            seen: crate::state::SampleInputs::default(),
        };
        st.next_edge = st.now;
        assert!(Z80::validate(&st, &cfg).is_ok());
        // One micro-op further on, the commit finds no edge for its outcome.
        let mut moved = st;
        moved.upc += 1;
        assert!(ENTRIES[usize::from(entry)].code(segment).unwrap().len > 1);
        assert!(Z80::validate(&moved, &cfg).is_err());
        // Another byte selects another form.
        let mut other = st;
        other.result.as_mut().unwrap().data = 0x00;
        assert!(Z80::validate(&other, &cfg).is_err());
    }

    #[test]
    fn a_reset_capture_is_settled_on_both_sides() {
        let cfg = Z80Config {
            master: 0,
            domain: DomainId::Md,
            period: NonZeroU32::MIN,
            silicon: Silicon::Nmos,
            private_ram_halt: false,
        };
        let mut st = Z80::new(cfg, Registers::power_on(), 0).st;
        let idle = top_bus::Transaction::default();
        assert!(Z80::validate_transaction(&st, &idle, 0).is_ok());
        // The board still offers a capture this CPU has already taken.
        st.reset_seen = 1;
        assert!(Z80::validate_transaction(&st, &idle, 0).is_err());
        assert!(Z80::validate_transaction(&st, &idle, 1).is_ok());
    }
}
