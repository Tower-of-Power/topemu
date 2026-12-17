// SPDX-License-Identifier: MPL-2.0
//! Bounded local-state engine. A transfer owns one descriptor snapshot.
//! Only the positive-duration part crosses the public bus interface.
use super::{
    Act, Boundary, Cpu, Cycle, Decode, Descriptor, Kind, MASK, Offer, Op, Operand, Path, Position,
    Request, Scalars, Transfer, period, tables, timing,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Data {
    pub value: u16,
    /// Bit per unspecified speculative byte, retained until consume or flush.
    pub unspecified: u8,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grant {
    Posted,
    Open,
    Granted { end: u64 },
    Done { end: u64, data: Data },
}
pub trait Bus {
    /// Observe bytes as the decoder consumes them, including bytes held in the prefetch FIFO.
    const TRACE_INSTRUCTIONS: bool = false;
    /// Byte offset zero carries the architectural state before the instruction begins.
    fn instruction_byte(
        &mut self,
        _at: u64,
        _pc: u32,
        _offset: u8,
        _byte: u8,
        _registers: &super::Registers,
    ) {
    }
    /// Observe each element boundary of a block repeat that continues. Off by default, so a
    /// bus that does not ask pays nothing for it.
    const TRACE_ITERATIONS: bool = false;
    /// A repeat finished an element and starts the next one. `pc` is the instruction's own
    /// address and `at` the edge of the boundary. The registers hold the completed element's
    /// effects, so the count register shows the elements left. Fired only when the repeat
    /// continues: a final element or an interrupted repeat is an ordinary retirement.
    fn iteration(&mut self, _at: u64, _pc: u32, _registers: &super::Registers) {}
    fn descriptor(&self, address: u32) -> Descriptor;
    /// An open wait or posted request is retried under the same ID.
    fn start(&mut self, req: Request, limit: u64) -> Grant;
    /// None means pending. Only a completed finish applies a strobe.
    fn finish(&mut self, req: Request, end: u64, limit: u64) -> Option<Data>;
    /// Non-consuming snapshot. Only the selected retirement can accept it.
    fn sample(&mut self, edge: u64) -> Offer;
    /// Independent wake pin when INT0 is masked or routed elsewhere.
    fn int0_wake(&self, _edge: u64) -> bool {
        false
    }
    /// IDLE and STOP defer even a pending DMA match until restart.
    fn gated_halt(&self) -> bool {
        false
    }
    /// Resolve and acknowledge this occurrence once, before the first
    /// vector beat. A withdrawn request maps to $28 (U-1301).
    fn acknowledge(&mut self, selected: Offer, _tick: u64) -> u8 {
        selected.vector
    }
    fn bound(&self) -> u64 {
        u64::MAX
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Progress,
    Bound,
    Pending,
    Unspecified,
    InvalidTiming,
    Retired,
    Element,
    Entry,
    Standby,
    Boundary,
}

impl Cpu {
    /// Release RESET. The composition cancels any outstanding request first.
    pub fn reset(&mut self) {
        let s = &mut self.0;
        s.regs.set_sr(0xf800 | (s.regs.sr & 255));
        s.regs.index[3] = 0x100;
        *s = Scalars {
            regs: s.regs,
            time: s.time,
            gear: s.gear,
            anchor: if s.cycle.position != Position::Ready && s.gear != s.cycle.req.gear {
                s.time
            } else {
                s.anchor
            },
            sequence: s.sequence,
            decode: Decode {
                entry: 2,
                ..Decode::EMPTY
            },
            ..Scalars::COLD
        };
    }
    /// MCU enters IDLE or STOP at the HALT retirement boundary.
    pub fn gate(&mut self) -> bool {
        let s = &mut self.0;
        if !s.halted || s.boundary != Boundary::Running || s.decode.entry != 0 || s.decode.executing
        {
            return false;
        }
        s.boundary = Boundary::Gated;
        true
    }
    /// Supply the asynchronous wake tick plus any MCU warm-up delay.
    pub fn restart_after(&mut self, deadline: u64) -> bool {
        let s = &mut self.0;
        if s.boundary != Boundary::Gated || deadline < s.time {
            return false;
        }
        let Some(edge) = s.next_edge(deadline, false) else {
            return false;
        };
        s.resume_at = edge;
        s.boundary = Boundary::Restart;
        true
    }
    /// No CPU starts or polls while the composition owns the DMA unit.
    /// Return its last effect tick on the same divider grid.
    pub fn dma_complete(&mut self, end: u64) -> bool {
        self.finish_dma(end, self.gear())
    }

    /// Commit the MCU's selected LDC tuple and any staged gear at the
    /// last effect. The next poll uses the new divider, even in HALT RUN.
    pub fn commit_dma(&mut self, end: u64, gear: u8, channel: usize, regs: super::Dma) -> bool {
        if channel >= 4 || !self.finish_dma(end, gear) {
            return false;
        }
        self.0.regs.dma[channel] = regs;
        true
    }

    fn finish_dma(&mut self, end: u64, gear: u8) -> bool {
        let s = &self.0;
        if s.boundary != Boundary::Dma || end <= s.time || (end - s.anchor) % period(s.gear) != 0 {
            return false;
        }
        let next = if gear & 7 == s.gear {
            s.next_edge(end, s.halted)
        } else {
            end.checked_add(period(gear) << u8::from(s.halted))
        };
        let Some(edge) = next else { return false };
        self.0.time = end;
        self.set_gear(gear);
        let s = &mut self.0;
        s.resume_at = edge;
        s.boundary = Boundary::AfterDma;
        s.accepted = Offer::NONE;
        true
    }
    #[must_use]
    pub fn poll(&self) -> (u64, Offer) {
        (self.0.edge, self.0.candidate)
    }
    #[must_use]
    pub fn accepted(&self) -> Offer {
        self.0.accepted
    }
    /// Advance one resumable transition, with an exclusive ADR-0019 tick limit.
    pub fn advance(&mut self, bus: &mut impl Bus, limit: u64) -> Stop {
        let s = &mut self.0;
        let limit = limit.min(bus.bound());
        if s.cycle.position != Position::Ready {
            return s.clock(bus, limit);
        }
        if s.time >= limit {
            return Stop::Bound;
        }
        match s.boundary {
            Boundary::Gated | Boundary::Dma => return Stop::Pending,
            Boundary::AfterDma | Boundary::Restart => {
                if s.resume_at >= limit {
                    return Stop::Bound;
                }
                let restart = s.boundary == Boundary::Restart;
                s.time = core::mem::take(&mut s.resume_at);
                s.boundary = Boundary::Running;
                s.capture(bus, s.time);
                if restart {
                    s.halted = false;
                }
                let repeat = s.decode.executing;
                if s.accept(false) && repeat {
                    s.redirect(s.decode.start);
                    s.decode = Decode {
                        start: s.regs.pc,
                        ..Decode::EMPTY
                    };
                }
                return Stop::Boundary;
            }
            Boundary::Running => {}
        }
        if s.transfer.len != 0 {
            return s.issue();
        }
        if s.decode.entry == 0 && !s.decode.executing {
            if s.halted {
                s.accepted = Offer::NONE;
                s.decode.entry = 8;
                // Start on either half of CLK. The first rise is strictly
                // after retirement, even if retirement was itself a rise.
                s.decode.step = u8::from((s.time - s.anchor) % (2 * period(s.gear)) != 0);
            } else {
                return s.fetch(bus);
            }
        }
        s.execute(bus)
    }
    /// Stop after at most one element, entry, HALT period or instruction.
    pub fn run(&mut self, bus: &mut impl Bus, limit: u64) -> Stop {
        loop {
            let result = self.advance(bus, limit);
            if result != Stop::Progress {
                return result;
            }
        }
    }
}

impl Scalars {
    pub(super) fn next_edge(&self, after: u64, rising: bool) -> Option<u64> {
        let stride = period(self.gear) << u8::from(rising);
        after.checked_add(stride - (after - self.anchor) % stride)
    }
    pub(super) fn sample_edge(&self) -> u64 {
        if self.decode.entry == 8 {
            self.cycle.end
        } else {
            self.cycle.end.saturating_sub(period(self.cycle.req.gear))
        }
    }
    fn capture(&mut self, bus: &mut impl Bus, edge: u64) {
        self.edge = edge;
        self.int0 = bus.int0_wake(edge);
        self.candidate = bus.sample(edge);
    }
    fn clock(&mut self, bus: &mut impl Bus, limit: u64) -> Stop {
        let c = &mut self.cycle;
        match c.position {
            Position::Start | Position::Wait => {
                if self.time >= limit {
                    return Stop::Bound;
                }
                let grant = if c.req.kind == Kind::Idle {
                    Grant::Done {
                        end: c.req.end(),
                        data: Data::default(),
                    }
                } else {
                    bus.start(c.req, limit)
                };
                match grant {
                    Grant::Posted => return Stop::Pending,
                    Grant::Open => {
                        if !c.req.descriptor.external {
                            return Stop::InvalidTiming;
                        }
                        c.position = Position::Wait;
                        return Stop::Pending;
                    }
                    Grant::Granted { end } | Grant::Done { end, .. } => {
                        if !c.req.valid_end(end) {
                            return Stop::InvalidTiming;
                        }
                        c.end = end;
                        if let Grant::Done { data, .. } = grant {
                            c.inline = true;
                            c.result = data.value;
                            c.unspecified = data.unspecified;
                        }
                        c.position = Position::InCycle;
                    }
                }
            }
            Position::InCycle => {
                if c.sample_due {
                    let edge = self.sample_edge();
                    if edge >= limit {
                        return Stop::Bound;
                    }
                    self.capture(bus, edge);
                    self.cycle.sampled = true;
                }
                self.cycle.position = if self.cycle.inline {
                    Position::Commit
                } else {
                    Position::Finish
                };
            }
            Position::Finish => {
                if c.end >= limit {
                    return Stop::Bound;
                }
                let Some(data) = bus.finish(c.req, c.end, limit) else {
                    return Stop::Pending;
                };
                c.result = data.value;
                c.unspecified = data.unspecified;
                c.position = Position::Commit;
            }
            Position::Commit => {
                if c.end >= limit {
                    return Stop::Bound;
                }
                self.commit();
            }
            Position::Ready => {}
        }
        Stop::Progress
    }
    #[allow(clippy::too_many_arguments)]
    fn begin(
        &mut self,
        bus: &impl Bus,
        kind: Kind,
        base: u32,
        len: u8,
        write: bool,
        data: u32,
        budget: u16,
    ) {
        let mut t = Transfer {
            kind,
            base: base & MASK,
            len,
            write,
            data,
            budget,
            ..Transfer::EMPTY
        };
        if kind != Kind::Idle {
            for n in 0..len {
                t.descriptors[usize::from(n)] =
                    bus.descriptor(base.wrapping_add(u32::from(n)) & MASK);
            }
        }
        self.transfer = t;
    }
    fn window(&mut self, bus: &impl Bus, states: u8) {
        let remaining = timing::window(states, &mut self.decode.debt);
        if remaining != 0 {
            self.begin(
                bus,
                Kind::Refill,
                self.regs.pc.wrapping_add(u32::from(self.count)),
                4 - self.count,
                false,
                0,
                remaining,
            );
            // Even a full queue must pay the entire residue.
            if self.transfer.len == 0 {
                self.transfer.len = 1;
                self.transfer.kind = Kind::Idle;
            }
        } else if self.decode.executing || self.decode.entry != 0 {
            self.decode.step += 1;
        }
    }
    fn final_op(&self) -> bool {
        let d = &self.decode;
        if d.entry == 8 {
            return d.step == 1;
        }
        if d.entry != 0 || !d.executing || d.instruction().is_some_and(|i| i.form.act == Act::Swi) {
            return false;
        }
        timing::final_step(d.program(), usize::from(d.step))
    }
    pub(super) fn issue(&mut self) -> Stop {
        let t = self.transfer;
        let address = (t.base + u32::from(t.offset)) & MASK;
        let desc = t.descriptors[usize::from(t.offset)];
        let quote = 2 + u16::from(desc.waits);
        let idle = t.kind == Kind::Idle
            || t.kind == Kind::Refill && !timing::refill(self.count, t.budget, quote);
        let (bytes, lanes) = if idle {
            (0, 0)
        } else {
            timing::beat(address, t.len - t.offset, desc.wide)
        };
        let req = Request {
            sequence: self.sequence,
            start: self.time,
            gear: self.gear,
            kind: if idle { Kind::Idle } else { t.kind },
            address,
            offset: t.offset,
            bytes,
            lanes,
            descriptor: desc,
            write: t.write,
            value: if t.write {
                (t.data >> (8 * t.offset)) as u16 & if bytes == 2 { 65535 } else { 255 }
            } else {
                0
            },
            states: if idle { t.budget } else { quote },
        };
        let last = idle
            || if t.kind == Kind::Refill {
                t.budget == quote
            } else {
                t.offset + bytes == t.len
            };
        // A late inline miss can consume the whole trailing window. Retain
        // the candidate until another timed step supersedes it.
        let sample_due = if t.kind == Kind::Demand {
            let d = &self.decode;
            let unresolved = d.len == 1 && tables::LEAD[usize::from(d.bytes[0])] == 255;
            !unresolved
                && timing::candidate(
                    d.len,
                    d.prefix().bytes,
                    d.instruction().map_or(0, |i| i.form.inline),
                    bytes,
                )
        } else {
            last && self.final_op()
        };
        self.cycle = Cycle {
            req,
            sample_due,
            position: Position::Start,
            ..Cycle::EMPTY
        };
        Stop::Progress
    }
    fn commit(&mut self) {
        let c = core::mem::replace(&mut self.cycle, Cycle::EMPTY);
        let req = c.req;
        self.time = c.end;
        if req.gear != self.gear {
            self.anchor = c.end;
        }
        self.sequence = self.sequence.wrapping_add(1);
        let t = &mut self.transfer;
        match req.kind {
            Kind::Idle => {}
            Kind::Demand | Kind::Refill => {
                for n in 0..req.bytes {
                    self.queue[usize::from(self.count)] = (c.result >> (n * 8)) as u8;
                    self.unknown |= ((c.unspecified >> n) & 1) << self.count;
                    self.count += 1;
                }
                if req.kind == Kind::Demand {
                    if self.decode.len != 0 {
                        self.decode.debt = self.decode.debt.saturating_add(req.states);
                    }
                    self.transfer = Transfer::EMPTY;
                    return;
                }
                t.budget -= req.states;
                t.offset += req.bytes;
                if t.budget > 0 {
                    if t.offset == t.len {
                        t.kind = Kind::Idle;
                        t.offset = 0;
                    }
                    return;
                }
            }
            _ => {
                if !t.write {
                    let value = if req.bytes == 1 {
                        c.result & 255
                    } else {
                        c.result
                    };
                    t.data |= u32::from(value) << (8 * t.offset);
                }
                t.offset += req.bytes;
                if t.offset < t.len {
                    return;
                }
                let op = self.decode.program()[usize::from(self.decode.step)];
                match op {
                    Op::De => self.decode.product = t.data,
                    Op::Read(_) | Op::Hl => self.decode.data = t.data,
                    Op::Reset | Op::Vector => self.decode.target = t.data & MASK,
                    Op::PopPc => self.decode.target = t.data,
                    Op::PopSr => {
                        self.regs.set_sr(t.data as u16);
                        // RETI still has to decrement INTNEST at retirement.
                        self.decode.applied = self
                            .decode
                            .instruction()
                            .is_some_and(|i| i.form.act == Act::Pop);
                    }
                    Op::Pop(_) => {
                        self.decode.data = t.data;
                        if self
                            .decode
                            .instruction()
                            .is_some_and(|i| i.form.act == Act::Unlk)
                        {
                            if let Some(i) = self.decode.instruction() {
                                self.regs.write(i.reg(Operand::Reg), 4, t.data);
                            }
                        } else {
                            self.regs.apply(&mut self.decode);
                            self.decode.applied = true;
                        }
                    }
                    _ => {}
                }
                if !t.write && t.kind == Kind::Stack {
                    self.regs.index[3] = self.regs.index[3].wrapping_add(u32::from(t.len));
                }
            }
        }
        self.transfer = Transfer::EMPTY;
        if self.decode.executing || self.decode.entry != 0 {
            self.decode.step += 1;
        }
    }
    fn fetch<B: Bus>(&mut self, bus: &mut B) -> Stop {
        let d = &mut self.decode;
        if d.len == 0 {
            d.start = self.regs.pc;
            if self.accepted.level != 0 && !self.accepted.dma {
                let a = self.accepted;
                let stack = bus
                    .descriptor(self.regs.index[3].wrapping_sub(4) & MASK)
                    .wide;
                let vector = bus.descriptor(0x00ff_ff00 + u32::from(a.vector)).wide;
                d.entry = match (stack, vector) {
                    (true, true) => {
                        if a.level == 7 {
                            4
                        } else {
                            3
                        }
                    }
                    (false, false) => 5,
                    (false, true) => 6,
                    (true, false) => 7,
                };
                self.selected = a;
                d.level = a.level;
                d.vector = a.vector;
                self.accepted = Offer::NONE;
                return Stop::Progress;
            }
            self.accepted = Offer::NONE;
        }
        if self.count == 0 {
            self.begin(bus, Kind::Demand, self.regs.pc, 2, false, 0, 0);
            return Stop::Progress;
        }
        if self.unknown & 1 != 0 {
            return Stop::Unspecified;
        }
        let b = self.queue[0];
        if B::TRACE_INSTRUCTIONS {
            bus.instruction_byte(self.time, d.start & MASK, d.len, b, &self.regs);
        }
        self.queue.rotate_left(1);
        self.queue[3] = 0;
        self.unknown >>= 1;
        self.count -= 1;
        d.bytes[usize::from(d.len)] = b;
        d.len += 1;
        self.regs.pc = self.regs.pc.wrapping_add(1);
        let lead = d.bytes[0];
        let prefix = tables::LEAD[usize::from(lead)];
        if prefix == 255 {
            if d.len == 1 {
                return Stop::Progress;
            }
            d.prefix = tables::selector(lead, d.bytes[1]);
            if d.prefix == 0 {
                return self.illegal();
            }
        } else {
            d.prefix = prefix;
        }
        let p = d.prefix();
        if d.len <= p.bytes {
            if d.len == p.bytes {
                d.ea = self.regs.address(d);
                if p.window != 0 {
                    self.window(bus, p.window);
                }
            }
            return Stop::Progress;
        }
        let Some(i) = d.instruction() else {
            return self.illegal();
        };
        if d.len == p.bytes + 1 + i.form.inline {
            d.executing = true;
            self.regs.select(d);
        }
        Stop::Progress
    }
    fn illegal(&mut self) -> Stop {
        self.decode.entry = 1;
        self.decode.vector = 8;
        Stop::Progress
    }
    fn apply(&mut self) {
        let d = &mut self.decode;
        if d.entry == 0 && !d.applied {
            self.regs.apply(d);
            d.applied = true;
        }
    }
    fn redirect(&mut self, pc: u32) {
        self.regs.pc = pc;
        self.queue = [0; 4];
        self.count = 0;
        self.unknown = 0;
    }
    fn vector(&mut self, bus: &mut impl Bus, op: Op) {
        let d = &self.decode;

        let vector = if d.level == 0 {
            d.vector
        } else {
            let offer = core::mem::replace(&mut self.selected, Offer::NONE);
            bus.acknowledge(offer, self.time)
        };
        let addr = 0x00ff_ff00 + u32::from(vector);
        if op == Op::Vector {
            self.regs.intnest = self.regs.intnest.wrapping_add(1);
            if d.level != 0 {
                self.regs.sr =
                    (self.regs.sr & !0x7000) | (u16::from(d.level.saturating_add(1).min(7)) << 12);
            }
        }
        self.begin(
            bus,
            Kind::Vector,
            addr,
            if op == Op::Reset { 3 } else { 4 },
            false,
            0,
            0,
        );
    }
    fn execute<B: Bus>(&mut self, bus: &mut B) -> Stop {
        let d = &self.decode;
        let Some(&op) = d.program().get(usize::from(d.step)) else {
            let stop = self.retire(self.halted && d.entry == 0 && bus.gated_halt());
            // A repeat that continues keeps its decode. An interrupted one clears it.
            if B::TRACE_ITERATIONS && stop == Stop::Element && self.decode.len != 0 {
                bus.iteration(self.time, self.decode.start & MASK, &self.regs);
            }
            return stop;
        };
        match op {
            Op::Window(n) => self.window(bus, n),
            Op::Shift(n) => {
                let extra = d.instruction().map_or(0, |i| self.regs.shift_count(i) / 4);
                self.window(bus, n + extra);
            }
            Op::Idle => self.begin(bus, Kind::Idle, 0, 1, false, 0, 1),
            Op::Redirect => {
                self.redirect(d.target);
                self.decode.step += 1;
            }
            Op::Halt => {
                self.halted = true;
                self.decode.step += 1;
            }
            Op::Read(n) | Op::Write(n) => {
                let write = matches!(op, Op::Write(_));
                let mut addr = d.ea;
                if let Some(i) = d.instruction() {
                    if (if write { i.form.left } else { i.form.right }) == Operand::Fixed {
                        addr = i.imm();
                    }
                    if write && i.form.left == Operand::Dest {
                        addr = d.target;
                    }
                }
                if write {
                    self.apply();
                }
                self.begin(
                    bus,
                    Kind::Data,
                    addr,
                    n,
                    write,
                    if write { self.decode.data } else { 0 },
                    0,
                );
            }
            Op::De | Op::Hl => self.begin(
                bus,
                Kind::Data,
                self.regs.read(if op == Op::De { 0xe8 } else { 0xec }, 4),
                2,
                false,
                0,
                0,
            ),
            Op::Vector | Op::Reset => self.vector(bus, op),
            _ => {
                let push = matches!(op, Op::Push(_) | Op::PushPc | Op::PushSr);
                let n = match op {
                    Op::Push(n) | Op::Pop(n) => n,
                    Op::PushSr | Op::PopSr => 2,
                    _ => 4,
                };
                // U-1305: PUSH XSP captures its source before reserving stack space.
                let value = match op {
                    Op::PushPc => self.regs.pc,
                    Op::PushSr => u32::from(self.regs.sr),
                    Op::Push(_) if d.instruction().is_some_and(|i| i.form.act == Act::Link) => d
                        .instruction()
                        .map_or(0, |i| self.regs.read(i.reg(Operand::Reg), 4)),
                    Op::Push(_) => {
                        self.apply();
                        self.decode.data
                    }
                    _ => 0,
                };
                if push {
                    self.regs.index[3] = self.regs.index[3].wrapping_sub(u32::from(n));
                }
                self.begin(bus, Kind::Stack, self.regs.index[3], n, push, value, 0);
            }
        }
        Stop::Progress
    }
    fn accept(&mut self, defer: bool) -> bool {
        let offer = self.candidate;
        let iff = ((self.regs.sr >> 12) & 7) as u8;
        let eligible = if offer.dma {
            iff <= 6
        } else {
            (1..=7).contains(&offer.level) && offer.level >= iff
        };
        self.accepted = Offer::NONE;
        if defer {
            return false;
        }
        if eligible {
            self.accepted = core::mem::replace(&mut self.candidate, Offer::NONE);
            if offer.dma {
                // DMA itself cannot release HALT RUN. The independent
                // INT0 wake input still can (MCU §14).
                if self.int0 {
                    self.halted = false;
                }
                self.boundary = Boundary::Dma;
                return false;
            }
        }
        if eligible || self.int0 {
            self.halted = false;
        }
        eligible
    }

    fn retire(&mut self, gated: bool) -> Stop {
        self.apply();
        let d = &self.decode;
        let i = d.instruction();
        let standby = d.entry == 8;
        let entry = d.entry != 0 && !standby;
        let repeat = d.entry == 0 && !d.other && i.is_some_and(|i| i.form.path == Path::Element);
        if usize::from(d.step) < d.program().len() {
            return Stop::Progress;
        }
        let defer = gated || entry || i.is_some_and(|i| i.form.act == Act::Swi);
        let interrupt = self.accept(defer);
        if interrupt && repeat {
            self.redirect(self.decode.start);
        }
        let d = &mut self.decode;
        if repeat && !interrupt {
            d.step = 0;
            d.applied = false;
            d.iteration = d.iteration.wrapping_add(1);
            self.regs.select(d);
        } else {
            *d = Decode {
                start: self.regs.pc,
                ..Decode::EMPTY
            };
        }
        if entry {
            Stop::Entry
        } else if standby {
            Stop::Standby
        } else if repeat {
            Stop::Element
        } else {
            Stop::Retired
        }
    }
}
