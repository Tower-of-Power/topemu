// SPDX-License-Identifier: MPL-2.0
#![allow(clippy::cast_possible_truncation)]

use top_bus::{
    Access, Bus, CycleKind, CycleReq, CycleStatus, Finish, InputKind, Limit, Master, ProbeEvent,
    Received, SampleAt, SampleState, Sampled, Size as BusSize, Stop,
};
use top_state::{MemBlock, StateError, Stateful};
use top_time::Time;

use crate::state::{
    Completed, INACTIVE_COND, Position, RunState, SR_MASK, SUPERVISOR, Store, TRACE,
};
use crate::{
    Act, BusErrorTarget, Cond, Config, DECODE, EDGE_LIST, ENTRIES, EXCEPTIONS, Entry, Exit,
    FunctionCode, Inputs, Kind, MICRO_OPS, NODE_EDGES, Registers, Scalars, Span, Target,
    TransferSize, Uop, UopFlags,
};

#[derive(Clone, Copy)]
enum AddrSource {
    Latch,
    Au,
    Target,
    Pin,
}

#[derive(Clone, Copy)]
struct RequestTemplate {
    kind: CycleKind,
    size: BusSize,
    fc: [u8; 2],
    addr: AddrSource,
    data_mask: u16,
}

impl RequestTemplate {
    const fn new(uop: Uop) -> Option<Self> {
        if uop.kind.is_pin() {
            return Some(Self {
                kind: CycleKind::Pin,
                size: BusSize::Byte,
                fc: [0; 2],
                addr: AddrSource::Pin,
                data_mask: u16::MAX,
            });
        }
        let Some(shape) = uop.kind.bus() else {
            return None;
        };
        let fc = match shape.function {
            FunctionCode::CurrentProgram => [2, 6],
            FunctionCode::CurrentData => [1, 5],
            FunctionCode::SupervisorProgram => [6; 2],
            FunctionCode::SupervisorData => [5; 2],
            FunctionCode::Cpu => [7; 2],
        };
        let kind = match uop.kind {
            Kind::Fetch | Kind::SupervisorFetch => CycleKind::Fetch,
            Kind::Iack => CycleKind::Iack,
            Kind::RmwRead => CycleKind::RmwRead,
            Kind::RmwWrite => CycleKind::RmwWrite,
            Kind::Idle
            | Kind::Pin
            | Kind::StopEnter
            | Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::WriteByte
            | Kind::WriteWord
            | Kind::WriteHigh
            | Kind::WriteLow
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::RmwIdle => match shape.direction {
                crate::Direction::Read => CycleKind::Read,
                crate::Direction::Write => CycleKind::Write,
            },
        };
        let size = match shape.size {
            TransferSize::Byte => BusSize::Byte,
            TransferSize::Word => BusSize::Word,
        };

        let addr = if uop.flags.contains(UopFlags::ADDR_AU) {
            AddrSource::Au
        } else if uop.flags.contains(UopFlags::ADDR_T) {
            AddrSource::Target
        } else {
            AddrSource::Latch
        };
        let data_mask = if kind.is_write() {
            match size {
                BusSize::Byte => 0xff,
                _ => 0xffff,
            }
        } else {
            0
        };
        Some(Self {
            kind,
            size,
            fc,
            addr,
            data_mask,
        })
    }
}

// Derived from the sealed micro-program. This table carries only request
// fields that are independent of the current registers and continuation.
static REQUESTS: [Option<RequestTemplate>; MICRO_OPS.len()] = {
    let mut list = [None; MICRO_OPS.len()];
    let mut i = 0;
    while i < list.len() {
        list[i] = RequestTemplate::new(MICRO_OPS[i]);
        i += 1;
    }
    list
};

/// Coverage for request construction and retirement in unobserved Play.
#[cfg(feature = "fold-coverage")]
#[derive(Clone, Copy, Default)]
pub struct CompletionCoverage {
    pub requests: u64,
    pub plain_done: u64,
    pub first_edges: u64,
}

/// One MC68000, independent of the bus composition.
pub struct M68000 {
    pub(crate) st: Scalars,
    cfg: Config,
    #[cfg(feature = "fold-coverage")]
    folded_starts: u64,
    #[cfg(feature = "fold-coverage")]
    completion_coverage: CompletionCoverage,
}

// tablegen: selector
#[derive(Clone, Copy)]
enum ResetPulseAction {
    Asserted,
    Fetch,
}

fn reset_pulse_action(act: Act) -> Option<ResetPulseAction> {
    [
        (Act::ResetWaitIdle, ResetPulseAction::Asserted),
        (Act::ResetStep64Pin, ResetPulseAction::Asserted),
        (Act::ResetStep65Fetch, ResetPulseAction::Fetch),
    ]
    .into_iter()
    .find_map(|(key, phase)| (key.raw() == act.raw()).then_some(phase))
}

impl M68000 {
    /// Clock after a dormant span, without materializing the CPU state.
    /// Uses the same arithmetic and eligibility as `Master::skip_to`.
    #[must_use]
    pub fn skipped_now(&self, edge: u64) -> u64 {
        if self.st.run_state == RunState::Running {
            self.st.now
        } else {
            let period = u64::from(self.cfg.clock.period.get());
            self.st.now + edge.saturating_sub(self.st.now) / period * period
        }
    }

    /// Delay uncommitted execution for an external bus owner's budget.
    /// The composition must first retire any live bus receipt. A buffered
    /// result keeps its sample edge and resumes at the delayed end.
    pub fn delay_execution(&mut self, clocks: u32) {
        let period = u64::from(self.cfg.clock.period.get());
        let phase = u64::from(self.cfg.clock.phase);
        let ticks = u64::from(clocks) * period;
        let delayed = |edge: u64| {
            edge.checked_add(ticks)
                .unwrap_or_else(|| u64::MAX - (u64::MAX - phase) % period)
        };
        if let Some(result) = &mut self.st.completed {
            result.end = delayed(result.end);
        } else {
            self.st.now = delayed(self.st.now);
        }
    }

    /// Start at a prefilled instruction boundary. The caller supplies an edge on the clock grid.
    #[must_use]
    pub fn from_registers(cfg: Config, regs: Registers, now: u64) -> Self {
        Self {
            st: Scalars::new(regs, now),
            cfg,
            #[cfg(feature = "fold-coverage")]
            folded_starts: 0,
            #[cfg(feature = "fold-coverage")]
            completion_coverage: CompletionCoverage::default(),
        }
    }

    /// Number of Pre phases that continued directly to Start in this rig.
    #[cfg(feature = "fold-coverage")]
    #[must_use]
    pub fn folded_starts(&self) -> u64 {
        self.folded_starts
    }

    #[cfg(feature = "fold-coverage")]
    #[must_use]
    pub fn completion_coverage(&self) -> CompletionCoverage {
        self.completion_coverage
    }

    /// Construct the scalar codec's seed for this initial state.
    #[must_use]
    pub fn scalar_seed(regs: Registers, now: u64) -> Scalars {
        Scalars::new(regs, now)
    }

    /// Start with explicit power-on contents and execute the reset sequence.
    #[must_use]
    pub fn power_on(cfg: Config, regs: Registers, now: u64) -> Self {
        let mut cpu = Self::from_registers(cfg, regs, now);
        cpu.enter(EXCEPTIONS.reset);
        cpu
    }

    /// Power on with RESET already asserted, before any vector fetch.
    #[must_use]
    pub fn power_on_held(cfg: Config, regs: Registers, now: u64) -> Self {
        let mut cpu = Self::from_registers(cfg, regs, now);
        cpu.st.run_state = RunState::InReset;
        cpu
    }

    #[must_use]
    pub const fn held_in_reset(&self) -> bool {
        matches!(self.st.run_state, RunState::InReset)
    }

    #[must_use]
    pub const fn debug_location(&self, retirement_owed: bool) -> Option<u32> {
        if retirement_owed {
            Some(self.st.instr_pc)
        } else if self.held_in_reset() || (self.st.exception && self.st.entry == EXCEPTIONS.reset) {
            None
        } else {
            Some(self.debug_pc())
        }
    }

    #[must_use]
    pub const fn debug_pc(&self) -> u32 {
        if matches!(self.st.pos, Position::Boundary) {
            self.st.au.wrapping_sub(4)
        } else {
            self.st.instr_pc
        }
    }

    #[must_use]
    pub fn registers(&self) -> Registers {
        let s = &self.st;
        let (usp, ssp) = if s.sr & SUPERVISOR != 0 {
            (s.inactive_sp, s.a[7])
        } else {
            (s.a[7], s.inactive_sp)
        };
        let [a0, a1, a2, a3, a4, a5, a6, _] = s.a;
        Registers {
            d: s.d,
            a: [a0, a1, a2, a3, a4, a5, a6],
            usp,
            ssp,
            sr: s.sr,
            au: s.au,
            ird: if s.pos == Position::Boundary
                && s.run_state == RunState::Running
                && !s.stop_pending
            {
                s.ir
            } else {
                s.ird
            },
            irc: s.irc,
        }
    }

    /// Exception currently being entered, for a debugger at a canonical cut.
    #[must_use]
    pub const fn exception_vector(&self) -> Option<u8> {
        let s = &self.st;
        if !s.exception || s.entry == EXCEPTIONS.interrupt || s.entry == EXCEPTIONS.reset {
            return None;
        }
        // An odd access can charge clocks before the first frame action
        // latches its vector. The selected exception entry is already known.
        Some(if s.entry == EXCEPTIONS.address_error {
            3
        } else if s.entry == EXCEPTIONS.bus_error {
            2
        } else if s.entry == EXCEPTIONS.privilege {
            8
        } else if s.entry == EXCEPTIONS.trace {
            9
        } else {
            s.vector
        })
    }

    fn entry(&self) -> &'static Entry {
        &ENTRIES[usize::from(self.st.entry)]
    }

    fn allowed(&self, bus: &impl Bus, limit: Limit) -> bool {
        self.now() < limit.until.min(bus.until())
    }

    fn poll(&mut self, ipl: Received) {
        self.st.polled_ipl = ipl;
        let level = ipl.level & 7;
        let mask = ((self.st.sr >> 8) & 7) as u8;
        let nmi = level == 7
            && (ipl.edge_id != self.st.accepted
                || (self.st.mask_raised > ipl.since && self.st.mask_raised > self.st.acknowledged));
        self.st.pending = if level > mask || nmi { level } else { 0 };
    }

    fn accept_interrupt<B: Bus>(&mut self, bus: &mut B, during_stop: bool) {
        let s = &mut self.st;
        s.inl = s.pending;
        s.pending = 0;
        if s.inl == 7 {
            s.accepted = s.polled_ipl.edge_id;
            s.acknowledged = s.now;
        }
        s.frame_pc = if during_stop {
            s.au
        } else {
            s.au.wrapping_sub(4)
        };
        self.enter(EXCEPTIONS.interrupt);
        bus.interrupt_at(Some(self.st.now));
        if B::OBSERVED {
            bus.probe(&ProbeEvent::Accept {
                master: self.cfg.master,
                kind: InputKind::Interrupt,
                at: self.st.now,
            });
        }
    }

    fn decide_reset<B: Bus>(&mut self, bus: &mut B, inputs: Inputs, bound: u64) -> bool {
        let reset = inputs.reset;
        if self.st.reset_pulse {
            return false;
        }
        let mut now = self.now();
        if self.st.pos == Position::Finish
            && MICRO_OPS[usize::from(self.st.upc)].kind.is_pin()
            && let Some(effect) = self.st.finish_at
        {
            if reset.since >= effect {
                // The routed effect commits before a start on the same edge.
                return false;
            }
            // Unlike bus occupancy, an unapplied pin transaction is revocable.
            now = self.st.now;
        }
        let at = now.max(reset.since);
        if at >= bound {
            return false;
        }
        // Only a capture deferred by the CPU's own pulse is dismissible.
        // A short external pulse at any other stop point is accepted.
        if self.after_reset_pulse()
            && reset.since < at
            && reset.released.is_some_and(|edge| edge <= at)
        {
            bus.dismiss(self.cfg.master, at);
            self.st.reset_seen = reset.edge_id;
        } else {
            let free = bus.abandon(self.cfg.master, at);
            let seq = self.st.seq.wrapping_add(1);
            self.st = Scalars::new(self.registers(), free);
            self.st.seq = seq;
            self.st.reset_seen = reset.edge_id;
            self.st.accepted = inputs.ipl.edge_id;
            self.st.run_state = RunState::InReset;
            bus.interrupt_at(None);
            if B::OBSERVED {
                bus.probe_reset(self.cfg.master, at, free);
            }
        }
        true
    }

    fn after_reset_pulse(&self) -> bool {
        self.st.pos == Position::Pre
            && match reset_pulse_action(MICRO_OPS[usize::from(self.st.upc)].act) {
                Some(ResetPulseAction::Fetch) => true,
                Some(ResetPulseAction::Asserted) | None => false,
            }
    }

    fn request(&self) -> Option<CycleReq> {
        let s = &self.st;
        let t = (*REQUESTS.get(usize::from(s.upc))?)?;
        let addr = match t.addr {
            AddrSource::Au => s.au & 0xff_ffff,
            AddrSource::Target => s.target & 0xff_ffff,
            AddrSource::Latch => s.addr & 0xff_ffff,
            AddrSource::Pin => crate::RESET_PIN,
        };
        let (data, extra_clocks) = if t.kind == CycleKind::Pin {
            (s.out, Kind::Pin.clocks())
        } else {
            (s.out & u32::from(t.data_mask), 0)
        };
        Some(CycleReq {
            master: self.cfg.master,
            seq: s.seq,
            kind: t.kind,
            addr,
            size: t.size,
            data,
            request: Time {
                domain: self.cfg.clock.domain,
                edge: s.now,
            },
            fc: t.fc[usize::from(s.sr & SUPERVISOR != 0)],
            refresh: None,
            extra_clocks,
        })
    }

    fn charge(&mut self, bus: &mut impl Bus, clocks: u16) {
        let edges = u64::from(bus.charge(clocks)) * u64::from(self.cfg.clock.period.get());
        self.st.now = self.st.now.saturating_add(edges);
    }

    fn clear_phase(&mut self) {
        let s = &mut self.st;
        s.pre = Sampled::default();
        s.inside = Sampled::default();
        s.sample_edge_known = false;
        s.grant_at = 0;
        s.finish_at = None;
        s.completed = None;
        s.commit_reg = None;
        s.commit_flags = None;
        s.store = Store::None.raw();
        s.announced = false;
    }

    fn begin(&mut self, entry: u16) {
        self.clear_phase();
        let s = &mut self.st;
        s.entry = entry;
        s.accesses = 0;
        s.run_state = RunState::Running;
        s.result_reg = None;
        s.result_flags = None;
        s.count = 0;
        s.mask = 0;
        s.seg = 0;
        s.temp = 0;
        s.operand = 0;
        s.ea = 0;
        s.target = 0;
        self.segment();
    }

    fn enter(&mut self, entry: u16) {
        self.st.trace = false;
        self.st.exception = true;
        self.st.group0 = [
            EXCEPTIONS.reset,
            EXCEPTIONS.bus_error,
            EXCEPTIONS.address_error,
        ]
        .contains(&entry);
        self.begin(entry);
    }

    fn segment(&mut self) {
        let entry = self.entry();
        while self.st.seg < 2 {
            if let Some(pc) = entry.segments[usize::from(self.st.seg)].pc(0) {
                self.st.upc = pc;
                self.st.pos = Position::Pre;
                return;
            }
            self.st.seg += 1;
        }
        let cond = entry.select.map_or(Cond::Next, |act| {
            self.st.dispatch(
                act,
                entry,
                Uop {
                    kind: Kind::Idle,
                    flags: UopFlags(0),
                    act,
                },
            )
        });
        self.follow(entry.execute, cond);
    }

    fn follow(&mut self, span: Span, cond: Cond) -> Option<Exit> {
        let start = usize::from(span.start);
        let target = EDGE_LIST[start..start + usize::from(span.len)]
            .iter()
            .find(|edge| edge.cond.raw() == cond.raw())
            .map_or(Target::Exit(Exit::Halt), |edge| edge.target);
        match target {
            Target::Pc(pc) => {
                self.st.upc = pc;
                self.st.pos = Position::Pre;
                None
            }
            Target::Exit(exit) => Some(exit),
        }
    }

    fn stack_boundary(&self) -> top_bus::observe::StackBoundary {
        use top_bus::observe::{StackBoundary, StackFlow, StackLevel};
        let s = &self.st;
        let level = StackLevel {
            sp: s.a[7],
            supervisor: s.sr & SUPERVISOR != 0,
        };
        let flow = if s.entry == EXCEPTIONS.interrupt {
            StackFlow::Interrupt
        } else if s.exception {
            let supervisor = s.frame_sr & SUPERVISOR != 0;
            let sp = if supervisor {
                level.sp.wrapping_add(if s.group0 { 14 } else { 6 })
            } else {
                s.inactive_sp
            };
            StackFlow::Exception {
                vector: s.vector,
                return_pc: s.frame_pc & 0xff_ffff,
                caller: StackLevel { sp, supervisor },
            }
        } else if s.ird & 0xff00 == 0x6100 || s.ird & 0xffc0 == 0x4e80 {
            // BSR and JSR use the same return addresses as branch/control_ea.
            let return_pc = if s.ird & 0xff00 == 0x6100 {
                s.temp
            } else {
                s.instr_pc
                    .wrapping_add(2 + 2 * u32::from(Scalars::ext_count(self.entry().ea)))
            };
            StackFlow::Call {
                return_pc: return_pc & 0xff_ffff,
                caller: StackLevel {
                    sp: level.sp.wrapping_add(4),
                    ..level
                },
            }
        } else if matches!(s.ird, 0x4e73 | 0x4e75 | 0x4e77) {
            let popped = if s.ird == 0x4e73 && !level.supervisor {
                StackLevel {
                    sp: s.inactive_sp,
                    supervisor: true,
                }
            } else {
                level
            };
            StackFlow::Return { popped }
        } else {
            StackFlow::Ordinary
        };
        StackBoundary {
            at: s.now,
            pc: s.au.wrapping_sub(4) & 0xff_ffff,
            level,
            flow,
        }
    }

    fn boundary<B: Bus>(&mut self, bus: &mut B, limit: Limit) {
        let stopped = core::mem::take(&mut self.st.stop_pending);
        if self.st.trace {
            self.st.frame_pc = if stopped {
                self.st.au
            } else {
                self.st.au.wrapping_sub(4)
            };
            self.enter(EXCEPTIONS.trace);
            return;
        }
        if self.st.pending != 0 {
            self.accept_interrupt(bus, stopped);
            return;
        }
        let pc = self.st.au.wrapping_sub(4);
        if !self.st.announced {
            self.st.announced = true;
            if B::OBSERVED {
                if B::RULE_REGISTERS && bus.wants_pc_registers(self.cfg.master, pc) {
                    bus.pc_registers(self.registers().sample(Some(pc & 0x00ff_ffff)));
                }
                bus.probe(&ProbeEvent::Insn {
                    master: self.cfg.master,
                    pc,
                    at: self.st.now,
                });
                if B::INSTRUCTION_BYTES {
                    bus.instruction_bytes(pc, &self.st.ir.to_be_bytes());
                }
            }
        }
        if !self.allowed(bus, limit) {
            return;
        }
        let st = &mut self.st;
        st.retiring = true;
        st.instr_pc = pc;
        st.trace = st.sr & TRACE != 0;
        let entry = DECODE[usize::from(st.ir)];
        if st.sr & SUPERVISOR == 0 && ENTRIES[usize::from(entry)].privileged {
            st.ird = st.ir;
            self.enter(EXCEPTIONS.privilege);
        } else {
            self.begin(entry);
        }
    }

    fn fault<B: Bus>(&mut self, bus: &mut B, entry: u16, req: CycleReq, uop: Uop) {
        let s = &mut self.st;
        if entry == EXCEPTIONS.halt {
            self.halt(bus);
            return;
        }
        s.fault_addr = if uop.flags.contains(UopFlags::ADDR_T) {
            s.target
        } else if uop.flags.contains(UopFlags::ADDR_AU) {
            s.au
        } else {
            s.addr
        };
        s.capture_fault(req, uop, entry == EXCEPTIONS.address_error);
        self.enter(entry);
    }

    fn halt<B: Bus>(&mut self, bus: &mut B) {
        self.clear_phase();
        self.st.pos = Position::Boundary;
        self.st.run_state = RunState::Halted;
        if B::OBSERVED {
            bus.probe(&ProbeEvent::Accept {
                master: self.cfg.master,
                kind: InputKind::Halted,
                at: self.st.now,
            });
        }
    }

    fn timing(&mut self, timing: top_bus::Timing) {
        let s = &mut self.st;
        s.grant_at = timing.grant;
        s.finish_at = timing.effect;
        if s.inside.state != SampleState::Taken {
            match timing.sample {
                SampleAt::None => {}
                SampleAt::At(edge) => {
                    s.inside.edge = edge;
                    s.inside.state = SampleState::Due;
                    s.sample_edge_known = true;
                }
                SampleAt::Open => s.inside.state = SampleState::Due,
            }
        }
        s.pos = if timing.result_first() {
            Position::Finish
        } else {
            Position::InCycle
        };
    }

    fn sample_due_here(&self) -> bool {
        self.st.inside.state == SampleState::Due && self.st.sample_edge_known
    }

    fn access<B: Bus>(&mut self, bus: &mut B, req: CycleReq, uop: Uop) -> bool {
        match bus.cycle(&req) {
            Access::Posted => false,
            Access::Granted(timing) => {
                let first_receipt = self.st.pos == Position::Start;
                self.timing(timing);
                first_receipt || self.st.pos == Position::Finish || self.sample_due_here()
            }
            Access::Done(cycle) => {
                // Ordinary inline results have no outstanding sample or special
                // pin/IACK work. Commit in the same step as the general path.
                if !B::OBSERVED
                    && !B::COUNT_STEPS
                    && cycle.status == CycleStatus::Ok
                    && cycle.sample == SampleAt::None
                    && !matches!(req.kind, CycleKind::Pin | CycleKind::Iack)
                {
                    #[cfg(feature = "fold-coverage")]
                    {
                        self.completion_coverage.plain_done += 1;
                    }
                    self.st.now = cycle.end;
                    self.st.seq = self.st.seq.wrapping_add(1);
                    self.st.accesses = self.st.accesses.saturating_add(1);
                    self.st.data = cycle.data;
                    self.commit_latches(uop, cycle.data, false);
                    // Unobserved only: `take_result` passes 0 here too.
                    self.advance(bus, 0);
                } else {
                    self.take_result(bus, uop, req, cycle);
                }
                true
            }
        }
    }

    fn finish<B: Bus>(&mut self, bus: &mut B, uop: Uop) -> bool {
        let Some(req) = self.request() else {
            return false;
        };
        let Finish::Done(cycle) = bus.finish(self.cfg.master, self.st.seq) else {
            if self.st.finish_at.is_none() {
                self.st.pos = Position::InCycle;
            }
            return false;
        };
        self.take_result(bus, uop, req, cycle);
        true
    }

    fn take_result<B: Bus>(&mut self, bus: &mut B, uop: Uop, req: CycleReq, cycle: top_bus::Cycle) {
        if B::ACCESS_PROBES {
            let event = ProbeEvent::After {
                master: self.cfg.master,
                addr: req.addr,
                size: req.size,
                pc: self.st.retiring.then_some(self.st.instr_pc),
                data: if req.kind.is_write() {
                    req.data
                } else {
                    cycle.data
                },
                kind: req.kind,
                at: cycle.effect,
            };
            if B::ACCESS_PROBE_STATUS {
                bus.completed_probe(event, cycle.status);
            } else {
                bus.probe(&event);
            }
        }
        let result = Completed {
            end: cycle.end,
            effect: cycle.effect,
            data: cycle.data,
            status: cycle.status,
        };
        match cycle.sample {
            SampleAt::At(edge) => {
                debug_assert!(cycle.effect <= edge && self.st.inside.state != SampleState::Taken);
                self.st.completed = Some(result);
                self.st.grant_at = cycle.grant;
                self.st.finish_at = Some(cycle.effect);
                self.st.inside.edge = edge;
                self.st.inside.state = SampleState::Due;
                self.st.sample_edge_known = true;
                self.st.pos = Position::InCycle;
            }
            SampleAt::None => self.complete(bus, uop, req, result),
            SampleAt::Open => unreachable!("a completed cycle has fixed timing"),
        }
    }

    fn complete<B: Bus>(&mut self, bus: &mut B, uop: Uop, req: CycleReq, result: Completed) {
        let commit = if B::OBSERVED {
            result.effect.max(self.st.inside.edge)
        } else {
            0
        };
        self.st.now = result.end;
        self.st.seq = self.st.seq.wrapping_add(1);
        if uop.kind.is_iack() && self.st.inl == 7 {
            self.st.acknowledged = result.effect;
        }
        if result.status == CycleStatus::BusError && req.kind != CycleKind::Pin {
            if B::OBSERVED {
                bus.committed(commit);
            }
            // A Pin has no decode and no /BERR (ADR-0007 §7.3 b). Halting on
            // one would leave the pulse mask set and the core unresettable.
            match NODE_EDGES[usize::from(self.st.upc)].fault.bus_error() {
                Some(BusErrorTarget::Entry(entry)) => self.fault(bus, entry, req, uop),
                Some(BusErrorTarget::SpuriousVector24) => {
                    self.st.vector = 24;
                    self.advance(bus, commit);
                }
                None => self.halt(bus),
            }
        } else {
            if req.kind == CycleKind::Pin {
                self.st.reset_pulse = req.data != 0;
            } else {
                self.st.accesses = self.st.accesses.saturating_add(1);
            }
            self.commit(uop, result.data);
            self.advance(bus, commit);
        }
    }

    fn commit(&mut self, uop: Uop, data: u32) {
        let s = &mut self.st;
        if uop.kind.bus().is_some() {
            s.data = data;
        }
        self.commit_latches(uop, data, uop.kind.is_iack());
    }

    fn commit_latches(&mut self, uop: Uop, data: u32, iack: bool) {
        let s = &mut self.st;
        if uop.flags.contains(UopFlags::SHIFT) {
            s.ir = s.irc;
        }
        if uop.flags.contains(UopFlags::LOAD_IRC) {
            s.irc = data as u16;
        }
        if uop.flags.contains(UopFlags::ADV) {
            s.au = if uop.flags.contains(UopFlags::ADDR_T) {
                s.target
            } else {
                s.au
            }
            .wrapping_add(2);
        }
        if iack {
            s.vector = data as u8;
        }
        let store = Store::from_raw(s.store).expect("validated 68000 commit destination");
        match store {
            Store::None => {}
            Store::Operand => s.operand = data,
            Store::OperandHigh => s.operand = data << 16,
            Store::OperandLow => s.operand |= data,
            Store::TargetHigh => s.target = data << 16,
            Store::TargetLow => s.target |= data,
            Store::MovepByte => s.operand = (s.operand << 8) | data,
            Store::MovemWord => s.write_reg(
                (s.mask.trailing_zeros() & 15) as u8,
                crate::alu::sign_word(data as u16),
            ),
            Store::MovemHigh => {
                let reg = (s.mask.trailing_zeros() & 15) as u8;
                s.write_reg(reg, (data << 16) | (s.reg(reg) & 0xffff));
            }
            Store::MovemLow => {
                let reg = (s.mask.trailing_zeros() & 15) as u8;
                s.write_reg(reg, (s.reg(reg) & 0xffff_0000) | data);
            }
            Store::SspLow => s.a[7] = s.operand | data,
        }
        if store.completes_movem_register() {
            s.mask &= s.mask.wrapping_sub(1);
        }
        if let Some(write) = s.commit_reg {
            s.write_reg(write.reg, write.value);
        }
        if let Some(sr) = s.commit_flags {
            s.set_sr(sr);
        }
    }

    // With the first-edge test and the inline-commit call site, LLVM
    // otherwise outlines the `Play` copy: a call per bus cycle.
    #[allow(clippy::inline_always)] // Measured: −0.006 to −0.019 G/s on `full`.
    #[inline(always)]
    fn advance<B: Bus>(&mut self, bus: &mut B, commit: u64) {
        if B::OBSERVED {
            bus.committed(commit);
        }
        let span = NODE_EDGES[usize::from(self.st.upc)].success;
        self.st.pos = Position::Pre;
        let exit = if ((!B::OBSERVED && !B::COUNT_STEPS) || bus.fold_start())
            && span.len != 0
            && let Some(first) = EDGE_LIST.get(usize::from(span.start))
            && first.cond.raw() == self.st.cond
        {
            #[cfg(feature = "fold-coverage")]
            {
                self.completion_coverage.first_edges += 1;
            }
            match first.target {
                Target::Pc(pc) => {
                    self.st.upc = pc;
                    None
                }
                Target::Exit(exit) => Some(exit),
            }
        } else {
            match Cond::from_raw(self.st.cond) {
                Some(cond) => self.follow(span, cond),
                None => Some(Exit::Halt),
            }
        };
        self.clear_phase();
        match exit {
            None => {}
            Some(Exit::Segment) => {
                self.st.seg += 1;
                self.segment();
            }
            Some(Exit::Boundary | Exit::Stop) => {
                let stop = exit.is_some_and(Exit::is_stop);
                if let Some(write) = self.st.result_reg.take() {
                    self.st.write_reg(write.reg, write.value);
                }
                if let Some(sr) = self.st.result_flags.take() {
                    self.st.set_sr(sr);
                }
                self.st.pos = Position::Boundary;
                if B::STACK_BOUNDARIES && self.st.entry != EXCEPTIONS.reset {
                    bus.stack_boundary(self.stack_boundary());
                }
                self.st.group0 = false;
                self.st.exception = false;
                self.st.stop_pending = stop;
                let retired = core::mem::take(&mut self.st.retiring);
                if retired {
                    bus.instruction_retired(self.st.now);
                }
                if retired && (B::OBSERVED || self.st.now > bus.boundary_horizon()) {
                    bus.boundary(self.cfg.master, self.st.now, None, commit);
                }
                if self.st.entry == EXCEPTIONS.interrupt
                    && (B::OBSERVED || self.st.now > bus.boundary_horizon())
                {
                    bus.boundary(
                        self.cfg.master,
                        self.st.now,
                        Some(self.st.au.wrapping_sub(4)),
                        commit,
                    );
                }
                if stop && !self.st.trace && self.st.pending == 0 {
                    self.st.stop_pending = false;
                    self.st.run_state = RunState::Stopped;
                    if B::OBSERVED {
                        bus.probe(&ProbeEvent::Accept {
                            master: self.cfg.master,
                            kind: InputKind::Dormant,
                            at: self.st.now,
                        });
                    }
                }
            }
            Some(Exit::Halt) => self.halt(bus),
        }
    }

    fn start<B: Bus>(&mut self, bus: &mut B, limit: Limit, uop: Uop) -> Stop {
        let Some(req) = self.request() else {
            let commit = if B::OBSERVED { self.st.now } else { 0 };
            self.charge(bus, uop.kind.clocks());
            self.commit(uop, 0);
            self.advance(bus, commit);
            return Stop::Bound;
        };
        #[cfg(feature = "fold-coverage")]
        if !B::OBSERVED && !B::COUNT_STEPS {
            self.completion_coverage.requests += 1;
        }
        if req.size == BusSize::Word
            && req.addr & 1 != 0
            && let Some(entry) = NODE_EDGES[usize::from(self.st.upc)].fault.address_error()
        {
            // An aborted read has no returned bus value.
            if B::ACCESS_PROBES {
                bus.probe(&ProbeEvent::AddressError {
                    attempted: req,
                    clocks: uop.kind.clocks(),
                });
            }
            self.charge(bus, uop.kind.clocks());
            self.fault(bus, entry, req, uop);
            return Stop::Bound;
        }
        if !self.st.announced {
            self.st.announced = true;
            if B::ACCESS_PROBES {
                bus.probe(&ProbeEvent::Before {
                    master: req.master,
                    addr: req.addr,
                    kind: req.kind,
                    at: req.request.edge,
                });
            }
        }
        if (B::ACCESS_PROBES && !self.allowed(bus, limit)) || self.access(bus, req, uop) {
            Stop::Bound
        } else {
            Stop::Blocked
        }
    }

    fn dormant<B: Bus>(&mut self, bus: &mut B, inputs: Inputs, bound: u64) -> bool {
        let s = &mut self.st;
        match s.run_state {
            RunState::Running => true,
            RunState::InReset if inputs.reset.level == 0 => {
                let exit = s.now.max(inputs.reset.released.unwrap_or(0));
                if exit >= bound {
                    return false;
                }
                bus.exit_reset(self.cfg.master, exit);
                s.now = exit;
                s.accepted = inputs.ipl.edge_id;
                s.acknowledged = s.now;
                s.pending = 0;
                s.inl = 0;
                if B::OBSERVED {
                    bus.probe(&ProbeEvent::Accept {
                        master: self.cfg.master,
                        kind: InputKind::Wake,
                        at: exit,
                    });
                }
                self.enter(EXCEPTIONS.reset);
                true
            }
            RunState::Stopped => {
                self.poll(inputs.ipl);
                if self.st.pending == 0 {
                    return false;
                }
                self.st.pre = Sampled {
                    state: SampleState::Taken,
                    edge: self.st.now,
                    seen: inputs.ipl,
                };
                self.accept_interrupt(bus, true);
                true
            }
            RunState::Halted | RunState::InReset => false,
        }
    }
}

impl Master for M68000 {
    type Inputs = Inputs;

    fn now(&self) -> u64 {
        match self.st.pos {
            Position::InCycle if self.sample_due_here() => self.st.inside.edge,
            Position::InCycle => self.st.grant_at,
            Position::Finish => self.st.finish_at.unwrap_or(self.st.grant_at),
            Position::Boundary | Position::Pre | Position::Start => self.st.now,
        }
    }

    #[allow(clippy::too_many_lines)] // One exhaustive, ordered phase dispatch.
    fn run<B: Bus>(&mut self, bus: &mut B, inputs: &Inputs, limit: Limit) -> Stop {
        let mut steps = 0..limit.steps;
        while steps.next().is_some() {
            #[cfg(feature = "phase-measurement")]
            let phase_edge = self.now();
            let bound = limit.until.min(bus.until());
            let mut open_refusal = false;
            if inputs.reset.edge_id != self.st.reset_seen {
                let awaiting_grant =
                    self.st.pos == Position::Start && bus.granted(self.cfg.master, self.st.seq);
                if awaiting_grant
                    || (self.st.pos == Position::InCycle
                        && self.st.finish_at.is_none()
                        && self.st.completed.is_none())
                {
                    let uop = MICRO_OPS[usize::from(self.st.upc)];
                    if let Some(req) = self.request() {
                        self.access(bus, req, uop);
                        if awaiting_grant || self.st.finish_at.is_some() {
                            #[cfg(feature = "phase-measurement")]
                            bus.phase_step(phase_edge);
                            if B::COUNT_STEPS {
                                bus.step();
                            }
                            continue; // Take the receipt before qualifying the capture.
                        }
                        open_refusal = !self.sample_due_here();
                    }
                }
                if self.decide_reset(bus, *inputs, bound) {
                    #[cfg(feature = "phase-measurement")]
                    bus.phase_step(phase_edge);
                    if B::COUNT_STEPS {
                        bus.step();
                    }
                    continue;
                }
            }
            let early = self.now() >= bound;
            if early
                && (self.st.pos != Position::Finish
                    || self.st.finish_at.is_none()
                    || inputs.reset.edge_id != self.st.reset_seen)
            {
                break;
            }
            if open_refusal {
                return Stop::Blocked;
            }
            if self.st.run_state != RunState::Running {
                if !self.dormant(bus, *inputs, bound) {
                    return Stop::Dormant;
                }
                #[cfg(feature = "phase-measurement")]
                bus.phase_step(phase_edge);
                if B::COUNT_STEPS {
                    bus.step();
                }
                continue;
            }
            if self.st.pos == Position::Boundary {
                self.boundary(bus, limit);
                #[cfg(feature = "phase-measurement")]
                bus.phase_step(phase_edge);
                if B::COUNT_STEPS {
                    bus.step();
                }
                continue;
            }
            let uop = MICRO_OPS[usize::from(self.st.upc)];
            match self.st.pos {
                Position::Boundary => {}
                Position::Pre | Position::Start => {
                    if self.st.pos == Position::Pre {
                        if uop.flags.contains(UopFlags::LOAD_IRD) {
                            self.st.ird = self.st.ir;
                        }
                        if uop.flags.contains(UopFlags::POLL) {
                            self.poll(inputs.ipl);
                            self.st.pre = Sampled {
                                state: SampleState::Taken,
                                edge: self.st.now,
                                seen: inputs.ipl,
                            };
                        }
                        if uop.flags.contains(UopFlags::INL) && self.st.pending != 0 {
                            self.st.inl = self.st.pending;
                        }
                        // The dispatch consumes operands from IRC, including an
                        // interleaved absolute-long low word on the write phase.
                        // Report the latched stream position; the issuing opcode's
                        // length excludes lookahead into the following instruction.
                        if B::OBSERVED
                            && B::INSTRUCTION_BYTES
                            && self.st.retiring
                            && !self.st.exception
                        {
                            bus.instruction_bytes(
                                self.st.au.wrapping_sub(2),
                                &self.st.irc.to_be_bytes(),
                            );
                        }
                        self.st.cond = self.st.dispatch(uop.act, self.entry(), uop).raw();
                        self.st.pos = Position::Start;
                        // The action neither calls the bus nor moves time. Start has
                        // the same bound and inputs. A pending reset must still
                        // qualify against the new position before taking a receipt.
                        #[cfg(feature = "phase-measurement")]
                        bus.phase_step(phase_edge);
                        if B::COUNT_STEPS {
                            bus.step();
                        }
                        if ((B::OBSERVED || B::COUNT_STEPS) && !bus.fold_start())
                            || inputs.reset.edge_id != self.st.reset_seen
                        {
                            continue;
                        }
                        if steps.next().is_none() {
                            break;
                        }
                        #[cfg(feature = "fold-coverage")]
                        {
                            self.folded_starts += 1;
                        }
                    }
                    if self.start(bus, limit, uop) == Stop::Blocked {
                        return Stop::Blocked;
                    }
                }
                Position::InCycle if !self.sample_due_here() => {
                    if self.request().is_none_or(|req| !self.access(bus, req, uop)) {
                        return Stop::Blocked;
                    }
                }
                Position::InCycle => {
                    self.st.inside.state = SampleState::Taken;
                    self.st.inside.seen = inputs.ipl;
                    if let Some(completed) = self.st.completed
                        && let Some(req) = self.request()
                    {
                        self.complete(bus, uop, req, completed);
                    } else {
                        self.st.pos = Position::Finish;
                    }
                }
                Position::Finish => {
                    if !self.finish(bus, uop) {
                        return if early { Stop::Bound } else { Stop::Blocked };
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
        if self.st.run_state != RunState::Running {
            let period = u64::from(self.cfg.clock.period.get());
            let elapsed = edge.saturating_sub(self.st.now);
            self.st.now += elapsed / period * period;
        }
    }
}

impl Stateful for M68000 {
    type Scalars = Scalars;
    type Config = Config;

    const CHUNK: [u8; 4] = *b"M68K";
    const VERSION: u16 = 4;

    fn config(&self) -> &Config {
        &self.cfg
    }
    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.st;
        if !out.has_selected_form() {
            out.clear_inactive_form();
        }
    }
    fn load_scalars(&mut self, src: &Scalars) {
        self.st = *src;
    }

    fn validate(s: &Scalars, cfg: &Config) -> Result<(), StateError> {
        let form_valid = if s.has_selected_form() {
            match s.run_state {
                RunState::Running => ENTRIES
                    .get(usize::from(s.entry))
                    .and_then(|entry| entry.segments.get(usize::from(s.seg)))
                    .is_some_and(|span| span.step(s.upc).is_some()),
                RunState::Stopped | RunState::Halted | RunState::InReset => false,
            }
        } else {
            (s.entry, s.upc, s.seg, s.cond) == (0, 0, 0, INACTIVE_COND)
        };
        if !form_valid || Store::from_raw(s.store).is_none() || Cond::from_raw(s.cond).is_none() {
            return Err(StateError::InvalidScalar);
        }
        if s.sr & !SR_MASK != 0
            || s.now % u64::from(cfg.clock.period.get()) != u64::from(cfg.clock.phase)
            || (s.pos == Position::InCycle
                && s.finish_at.is_some()
                && !(s.inside.state == SampleState::Due && s.sample_edge_known))
            || (s.pos == Position::Finish
                && (s.completed.is_some()
                    || s.finish_at.is_none() && s.inside.state != SampleState::Taken
                    || s.inside.state == SampleState::Due
                        && (!s.sample_edge_known
                            || s.finish_at.is_none_or(|effect| effect > s.inside.edge))))
            || s.reset_pulse != Self::in_reset_pulse(s)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}
}

impl M68000 {
    /// Check the composition's receipt against an already decoded continuation.
    /// `decided` is the reset capture the composition last settled with this
    /// CPU. The CPU records a capture as seen in the step that calls
    /// `abandon` or `dismiss`, where the composition settles it, so the two
    /// agree at every cut.
    /// Returns the CPU's next phase edge for scheduling at the restored cut.
    ///
    /// # Errors
    /// The CPU and board disagree on the request, on who holds its result,
    /// or on the last reset capture they settled.
    pub fn validate_transaction(
        s: &Scalars,
        cfg: Config,
        record: &top_bus::Transaction,
        decided: u64,
    ) -> Result<u64, StateError> {
        use top_bus::RecordPhase;
        if s.reset_seen != decided {
            return Err(StateError::InvalidScalar);
        }
        let cpu = Self {
            st: *s,
            cfg,
            #[cfg(feature = "fold-coverage")]
            folded_starts: 0,
            #[cfg(feature = "fold-coverage")]
            completion_coverage: CompletionCoverage::default(),
        };
        let retry = matches!(
            s.pos,
            Position::Start | Position::InCycle | Position::Finish
        );
        let receipt = matches!(s.pos, Position::InCycle | Position::Finish);
        let live = record.phase() != RecordPhase::Idle && !record.is_abandoned();
        if live {
            let req = cpu.request();
            let timing = record.timing();
            if !retry
                || receipt == (record.phase() == RecordPhase::Posted)
                || req.as_ref() != Some(record.req())
                || s.completed.is_some()
                || receipt
                    && (s.grant_at != timing.grant
                        || s.finish_at.is_some() && s.finish_at != timing.effect
                        || s.inside.state == SampleState::Due
                            && s.sample_edge_known
                            && timing.sample != SampleAt::At(s.inside.edge))
            {
                return Err(StateError::InvalidScalar);
            }
        } else if receipt
            && (s.completed.is_none() || !cpu.sample_due_here() || cpu.request().is_none())
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(cpu.now())
    }

    /// Whether the CPU holds the bus lock of a read-modify-write: from the
    /// grant of its `RmwRead` to the grant of its `RmwWrite`. `record` is
    /// its transaction record. A step before its receipt is granted once
    /// the record says so; a receipt with no live record was granted and
    /// retired at once.
    #[must_use]
    pub fn holds_bus_lock(s: &Scalars, record: &top_bus::Transaction) -> bool {
        use top_bus::RecordPhase;
        if s.run_state != RunState::Running || s.pos == Position::Boundary {
            return false;
        }
        let Some(uop) = MICRO_OPS.get(usize::from(s.upc)) else {
            return false;
        };
        let granted = if record.phase() != RecordPhase::Idle && !record.is_abandoned() {
            matches!(record.phase(), RecordPhase::Granted | RecordPhase::Effected)
        } else {
            matches!(s.pos, Position::InCycle | Position::Finish)
        };
        let kind = uop.kind;
        if kind.is_rmw_read() {
            granted
        } else if kind.is_rmw_write() {
            !granted
        } else {
            kind.is_rmw_idle()
        }
    }

    /// The positions from the commit of `RESET`'s first `Pin` to the commit
    /// of its second, where the own-pulse mask holds (ADR-0007 §5).
    fn in_reset_pulse(s: &Scalars) -> bool {
        s.run_state == RunState::Running
            && s.pos != Position::Boundary
            && MICRO_OPS.get(usize::from(s.upc)).is_some_and(|uop| {
                match reset_pulse_action(uop.act) {
                    Some(ResetPulseAction::Asserted) => true,
                    Some(ResetPulseAction::Fetch) | None => false,
                }
            })
    }
}

impl crate::Scalars {
    /// Whether the CPU is held in reset, waiting for the release.
    #[must_use]
    pub const fn in_reset(&self) -> bool {
        matches!(self.run_state, RunState::InReset)
    }

    /// Restore a resolved address in the File decoder's scratch image.
    pub(crate) fn restore_file_indices(&mut self, entry: u16, pc: u16) {
        self.entry = entry;
        self.upc = pc;
    }
}

#[cfg(test)]
mod tests {
    use core::num::NonZeroU32;

    use top_state::Stateful;
    use top_time::{ClockDef, DomainId, Ratio};

    use super::{Act, DECODE, M68000, MICRO_OPS, Position};
    use crate::{Config, Registers};

    fn fixture() -> (Config, Registers) {
        let cfg = Config {
            master: 0,
            clock: ClockDef {
                domain: DomainId::Md,
                period: NonZeroU32::MIN,
                phase: 0,
                cost: Ratio::IDENTITY,
            },
        };
        let regs = Registers {
            d: [0; 8],
            a: [0; 7],
            usp: 0,
            ssp: 0x8000,
            sr: 0x2700,
            au: 0x1004,
            ird: 0x4e70,
            irc: 0x4e71,
        };
        (cfg, regs)
    }

    #[test]
    fn dormant_span_keeps_clock_phase_and_running_eligibility() {
        use crate::state::RunState;
        use top_bus::Master;
        let (mut cfg, regs) = fixture();
        cfg.clock.period = NonZeroU32::new(21).unwrap();
        cfg.clock.phase = 13;
        for state in [
            RunState::Running,
            RunState::InReset,
            RunState::Stopped,
            RunState::Halted,
        ] {
            let mut cpu = M68000::from_registers(cfg, regs, 13);
            cpu.st.run_state = state;
            for edge in [0, 12, 13, 14, 33, 34, 35, 101, u64::MAX] {
                let expected = cpu.skipped_now(edge);
                cpu.skip_to(edge);
                assert_eq!(cpu.st.now, expected);
                if state == RunState::Running {
                    assert_eq!(cpu.st.now, 13);
                } else {
                    assert_eq!((cpu.st.now - 13) % 21, 0);
                }
            }
        }
    }

    #[test]
    fn request_templates_match_the_micro_program() {
        use super::{CycleKind, FunctionCode, Kind, UopFlags};
        use crate::{Direction, TransferSize};
        use top_bus::{CycleReq, Size};
        use top_time::Time;

        let (mut cfg, regs) = fixture();
        cfg.master = 2;
        cfg.clock.domain = DomainId::Cd;
        let mut cpu = M68000::from_registers(cfg, regs, 267);
        cpu.st.addr = 0xff12_3457;
        cpu.st.au = 0xff23_4568;
        cpu.st.target = 0xff34_5679;
        cpu.st.out = 0xfedc_ba98;
        cpu.st.seq = u32::MAX;

        for (sr, supervisor) in [(0, 0), (crate::state::SUPERVISOR, 4)] {
            cpu.st.sr = sr;
            for (pc, uop) in MICRO_OPS.iter().enumerate() {
                cpu.st.upc = u16::try_from(pc).unwrap();
                let mut expected = CycleReq {
                    master: 2,
                    seq: u32::MAX,
                    request: Time {
                        domain: DomainId::Cd,
                        edge: 267,
                    },
                    ..CycleReq::default()
                };
                if uop.kind.is_pin() {
                    expected.kind = CycleKind::Pin;
                    expected.addr = crate::RESET_PIN;
                    expected.size = Size::Byte;
                    expected.data = 0xfedc_ba98;
                    expected.extra_clocks = Kind::Pin.clocks();
                } else if let Some(shape) = uop.kind.bus() {
                    let write = shape.direction == Direction::Write;
                    expected.kind = match uop.kind {
                        Kind::Fetch | Kind::SupervisorFetch => CycleKind::Fetch,
                        Kind::Iack => CycleKind::Iack,
                        Kind::RmwRead => CycleKind::RmwRead,
                        Kind::RmwWrite => CycleKind::RmwWrite,
                        _ if write => CycleKind::Write,
                        _ => CycleKind::Read,
                    };
                    (expected.size, expected.data) = match shape.size {
                        TransferSize::Byte => (Size::Byte, if write { 0x98 } else { 0 }),
                        TransferSize::Word => (Size::Word, if write { 0xba98 } else { 0 }),
                    };
                    expected.fc = match shape.function {
                        FunctionCode::CurrentProgram => 2 | supervisor,
                        FunctionCode::CurrentData => 1 | supervisor,
                        FunctionCode::SupervisorProgram => 6,
                        FunctionCode::SupervisorData => 5,
                        FunctionCode::Cpu => 7,
                    };
                    expected.addr = if uop.flags.contains(UopFlags::ADDR_AU) {
                        0x23_4568
                    } else if uop.flags.contains(UopFlags::ADDR_T) {
                        0x34_5679
                    } else {
                        0x12_3457
                    };
                } else {
                    assert_eq!(cpu.request(), None, "micro-op {pc}");
                    continue;
                }
                assert_eq!(cpu.request(), Some(expected), "micro-op {pc}");
            }
        }
        cpu.st.upc = u16::MAX;
        assert!(cpu.request().is_none());
    }

    #[test]
    fn a_receipt_belongs_to_one_sequence_number() {
        let (cfg, regs) = fixture();
        let mut cpu = M68000::power_on(cfg, regs, 0);
        // Select the reset microprogram's first vector read. The retry
        // token is the only latch changed after the bus takes the request.
        let span = cpu.entry().segments[2];
        cpu.st.seg = 2;
        cpu.st.upc = (0..span.len)
            .filter_map(|step| span.pc(step))
            .find(|&pc| MICRO_OPS[usize::from(pc)].kind.bus().is_some())
            .unwrap();
        cpu.st.pos = Position::Start;
        let req = cpu.request().unwrap();
        let tx = top_bus::Transaction::posted(req);
        assert!(M68000::validate_transaction(&cpu.st, cfg, &tx, 0).is_ok());
        cpu.st.seq = cpu.st.seq.wrapping_add(1);
        assert!(M68000::validate_transaction(&cpu.st, cfg, &tx, 0).is_err());
    }

    #[test]
    fn a_reset_capture_is_settled_on_both_sides() {
        let (cfg, regs) = fixture();
        let mut cpu = M68000::power_on(cfg, regs, 0);
        let idle = top_bus::Transaction::default();
        assert!(M68000::validate_transaction(&cpu.st, cfg, &idle, 0).is_ok());
        // The board still offers a capture this CPU has already taken.
        cpu.st.reset_seen = 1;
        assert!(M68000::validate_transaction(&cpu.st, cfg, &idle, 0).is_err());
        assert!(M68000::validate_transaction(&cpu.st, cfg, &idle, 1).is_ok());
    }

    #[test]
    fn validate_ties_the_pulse_mask_to_the_reset_pulse() {
        let (cfg, regs) = fixture();
        let boundary = M68000::scalar_seed(regs, 0);
        assert!(M68000::validate(&boundary, &cfg).is_ok());
        let mut masked = boundary;
        masked.reset_pulse = true;
        assert!(M68000::validate(&masked, &cfg).is_err());

        // Mid-pulse: RESET's execute segment, at the first wait idle.
        let mut wait = boundary;
        wait.entry = DECODE[0x4e70];
        wait.seg = 2;
        wait.pos = Position::Pre;
        wait.upc = MICRO_OPS
            .iter()
            .position(|uop| matches!(uop.act, Act::ResetWaitIdle))
            .and_then(|upc| u16::try_from(upc).ok())
            .unwrap();
        assert!(M68000::validate(&wait, &cfg).is_err());
        wait.reset_pulse = true;
        assert!(M68000::validate(&wait, &cfg).is_ok());
    }
}
