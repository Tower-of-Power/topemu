// SPDX-License-Identifier: MPL-2.0
//! Clocked CPU, pipeline sequencer and shared port arbitration.
use crate::bus::{Access, Beat, Pins, Request, Requester, Strobe, Tms320c3xBus, Transfer};
use crate::decode::{Form, Op, decode};
use crate::issue::{Issue, Slot};
use crate::peripherals::{Dma, Peripherals};
use crate::regs::{CC, CE, CF, EDGE, GIE, IE, IF, IOF, MASK, RC, RE, RM, RS, Registers, SP, ST};
use top_state::{MemBlock, Pod, StateError, Stateful};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
pub struct Config {
    pub revision_2: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Boundary {
    Reset,
    Instruction { pc: u32, word: u32 },
    Interrupt(u8),
    SoftwareInterrupt,
    Undefined { pc: u32, word: u32 },
    MissingBootRom(u16),
    ReservedAddress(u32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pipeline {
    pub fetch: u32,
    pub decode: Option<u32>,
    pub read: Option<u32>,
    pub execute: Option<u32>,
    pub delay_slots: u8,
    pub redirect: Option<u32>,
    pub external: Option<Beat>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Cache {
    #[id(1)]
    words: [u32; 64],
    #[id(2)]
    tags: [u32; 2],
    #[id(3)]
    present: [u32; 2],
    #[id(4)]
    victim: u8,
}

impl Cache {
    const EMPTY: Self = Self {
        words: [0; 64],
        tags: [0; 2],
        present: [0; 2],
        victim: 0,
    };
    fn segment(&self, address: u32) -> Option<usize> {
        self.tags
            .iter()
            .zip(self.present)
            .position(|(&tag, valid)| tag == address >> 5 && valid != 0)
    }
    fn hit(&mut self, address: u32, st: u32) -> Option<u32> {
        if st & CE == 0 {
            return None;
        }
        let segment = self.segment(address)?;
        let offset = (address & 31) as usize;
        if self.present[segment] & (1 << offset) == 0 {
            return None;
        }
        if st & CF == 0 {
            self.victim = 1 - segment as u8;
        }
        Some(self.words[segment * 32 + offset])
    }
    fn fill(&mut self, address: u32, data: u32, st: u32) {
        if st & (CE | CF) != CE {
            return;
        }
        let segment = self.segment(address).unwrap_or_else(|| {
            let i = usize::from(self.victim);
            self.tags[i] = address >> 5;
            self.present[i] = 0;
            i
        });
        let offset = (address & 31) as usize;
        self.words[segment * 32 + offset] = data;
        self.present[segment] |= 1 << offset;
        self.victim = 1 - segment as u8;
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[allow(clippy::struct_excessive_bools)]
pub struct Scalars {
    #[id(1)]
    regs: Registers,
    #[id(2)]
    ram: [u32; 512],
    #[id(3)]
    cache: Cache,
    #[id(4)]
    ports: Peripherals,
    #[id(5)]
    external: Option<Transfer>,
    #[id(6)]
    fetch: u32,
    #[id(7)]
    decode: Option<Slot>,
    #[id(8)]
    read: Option<Slot>,
    #[id(9)]
    operand: Option<Issue>,
    #[id(10)]
    execute: Option<Issue>,
    #[id(11)]
    delay: u8,
    #[id(12)]
    redirect: Option<u32>,
    #[id(13)]
    single: bool,
    #[id(14)]
    held: Option<u32>,
    #[id(15)]
    repeats: Option<u32>,
    #[id(16)]
    idle: u8,
    #[id(17)]
    slow: bool,
    #[id(18)]
    divider: u8,
    #[id(19)]
    reset: bool,
    #[id(20)]
    mcbl: bool,
    #[id(21)]
    prgw: bool,
    #[id(22)]
    last_int: u8,
    #[id(23)]
    turn: bool,
    #[id(24)]
    last_strobe: u8,
    #[id(25)]
    bubble: bool,
    #[id(26)]
    delay_end: u32,
}

impl Scalars {
    fn new(prgw: bool, mcbl: bool) -> Self {
        Self {
            regs: Registers::reset(prgw),
            ram: [0; 512],
            cache: Cache::EMPTY,
            ports: Peripherals::reset(prgw),
            external: None,
            fetch: 0,
            decode: None,
            read: None,
            operand: None,
            execute: None,
            delay: 0,
            redirect: None,
            single: false,
            held: None,
            repeats: None,
            idle: 0,
            slow: false,
            divider: 0,
            reset: true,
            mcbl,
            prgw,
            last_int: 0,
            turn: false,
            last_strobe: 0,
            bubble: false,
            delay_end: 0,
        }
    }
    fn flush(&mut self, target: u32) {
        self.fetch = target & MASK;
        self.decode = None;
        self.read = None;
        self.operand = None;
        self.regs.pc = self.fetch;
    }
    fn event(&mut self, events: u32) {
        self.regs.low[IF] |= events & 0xf3f;
        self.ports.sync(events, self.regs.low[IE]);
    }
    fn irq(&self) -> u8 {
        if self.regs.low[ST] & GIE == 0 || self.delay != 0 || self.single {
            return 0;
        }
        let pending = self.regs.low[IE] & self.regs.low[IF] & 0xf3f;
        if pending == 0 {
            0
        } else {
            pending.trailing_zeros() as u8 + 1
        }
    }
    fn fetch_blocked(&self) -> bool {
        [self.decode, self.read, self.execute.map(|x| x.slot)]
            .into_iter()
            .flatten()
            .any(|slot| slot.irq != 0)
    }
    fn valid_external(&self) -> bool {
        // A launched external DMA phase owns the shared port until its
        // last beat, including when START has since been cleared.
        for (channel, owner) in self
            .ports
            .dma
            .iter()
            .zip([Requester::Dma0, Requester::Dma1])
        {
            let pending = channel
                .request()
                .filter(|req| channel.active && req.resource(self.mcbl) == 32);
            let latched = self.external.filter(|transfer| transfer.owner == owner);
            if pending != latched.map(|transfer| transfer.request) {
                return false;
            }
        }
        let Some(transfer) = self.external else {
            return true;
        };
        let req = transfer.request;
        if !transfer.valid() || req.access == Access::Signal || req.resource(self.mcbl) != 32 {
            return false;
        }
        if self.reset {
            return transfer.owner == Requester::Cpu && req == Request::read(0, Access::Vector);
        }
        match transfer.owner {
            Requester::Dma0 | Requester::Dma1 => true,
            Requester::Fetch => {
                self.idle == 0
                    && self.decode.is_none()
                    && self.operand.is_none()
                    && !self.fetch_blocked()
                    && req == Request::read(self.fetch, Access::Program)
            }
            Requester::Cpu => {
                let write = req.write.is_some();
                let issue = if write { self.execute } else { self.operand };
                self.idle == 0
                    && (write || self.execute.is_none())
                    && issue
                        .and_then(|issue| issue.pending(write))
                        .is_some_and(|(_, pending)| pending == req)
            }
        }
    }
    fn enqueue(&mut self, word: u32, irq: u8) {
        let pc = self.fetch;
        self.decode = Some(Slot { pc, word, irq });
        if irq != 0 {
            return;
        }
        self.fetch = pc.wrapping_add(1) & MASK;
        if self.single && pc == self.regs.low[RS] {
            self.held = Some(word);
        }
        if self.regs.low[ST] & RM != 0 && pc == self.regs.low[RE] {
            if let Some(count) = self.repeats {
                let left = count.wrapping_sub(1);
                self.repeats = (left as i32 >= 0).then_some(left);
                if self.repeats.is_some() {
                    self.fetch = self.regs.low[RS] & MASK;
                }
            }
        }
        // At branch execution the first two slots are already in flight.
        if self.delay != 0 && pc == self.delay_end {
            if let Some(target) = self.redirect {
                self.fetch = target;
            }
        }
    }

    fn retire(&mut self, issue: Issue, op: Op, form: Form) -> Boundary {
        let Slot { pc, word, irq } = issue.slot;
        let next = pc.wrapping_add(1) & MASK;
        let target = issue.args[0] as u32 & MASK;
        let delayed =
            op == Op::Brd || (matches!(op, Op::Branch | Op::Decrement) && word & (1 << 21) != 0);
        let in_delay = self.delay != 0;
        let repeat_end = self.regs.low[ST] & RM != 0 && self.regs.low[RE] == pc && irq == 0;
        self.regs.pc = next;
        issue.commit(&mut self.regs, op, form);
        if self.regs.low[ST] & CC != 0 {
            self.cache.present = [0; 2];
            self.cache.victim = 0;
            self.regs.low[ST] &= !CC;
        }
        if op == Op::Decrement {
            let ar = &mut self.regs.low[8 + ((word >> 22) & 7) as usize];
            *ar = (*ar & !MASK) | (ar.wrapping_sub(1) & MASK);
        }
        if delayed {
            self.delay = 3;
            self.delay_end = pc.wrapping_add(3) & MASK;
            self.redirect = issue.taken.then_some(target);
        } else if issue.taken {
            match op {
                Op::Br | Op::Branch | Op::Decrement => self.flush(target),
                Op::Call | Op::CallCond | Op::Trap => {
                    self.regs.low[SP] = self.regs.low[SP].wrapping_add(1);
                    if op == Op::Trap && irq == 0 {
                        self.regs.low[ST] &= !GIE;
                    }
                    self.flush(target);
                    self.bubble = op == Op::CallCond;
                    if irq != 0 {
                        return Boundary::Interrupt(irq);
                    }
                }
                Op::Reti | Op::Rets => {
                    self.regs.low[SP] = self.regs.low[SP].wrapping_sub(1);
                    if op == Op::Reti {
                        self.regs.low[ST] |= GIE;
                        // The handler may have consumed its own RPTB. The
                        // refill uses the restored RS/RE and committed RC.
                        self.repeats = (self.regs.low[ST] & RM != 0).then_some(self.regs.low[RC]);
                    }
                    self.flush(target);
                }
                Op::Rptb | Op::Rpts => {
                    self.single = op == Op::Rpts;
                    self.held = None;
                    self.regs.low[ST] |= RM;
                    self.regs.low[RS] = next;
                    self.regs.low[RE] = if self.single { next } else { target };
                    if self.single {
                        self.regs.low[RC] = issue.args[0] as u32;
                    }
                    self.repeats = Some(self.regs.low[RC]);
                    self.flush(next);
                }
                Op::Idle => {
                    self.idle = 1 + (word & 1) as u8;
                    self.regs.low[ST] |= GIE;
                    self.flush(next);
                }
                Op::Speed => self.slow = word & 1 != 0,
                Op::Swi => return Boundary::SoftwareInterrupt,
                _ => {}
            }
        }
        if repeat_end {
            let count = self.regs.low[RC].wrapping_sub(1);
            self.regs.low[RC] = count;
            if count as i32 >= 0 {
                self.regs.pc = self.regs.low[RS] & MASK;
            } else {
                self.regs.low[ST] &= !RM;
                self.held = None;
                self.single = false;
                self.repeats = None;
            }
        }
        if in_delay {
            self.delay -= 1;
            if self.delay == 0 {
                if let Some(address) = self.redirect.take() {
                    self.regs.pc = address;
                }
            }
        }
        Boundary::Instruction { pc, word }
    }
}

/// One processor instance. Supply the board's matching state when restoring.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Tms320c3x {
    config: Config,
    state: Scalars,
}

impl Tms320c3x {
    #[must_use]
    pub fn power_on(config: Config) -> Self {
        Self {
            config,
            state: Scalars::new(false, false),
        }
    }
    #[must_use]
    pub fn registers(&self) -> &Registers {
        &self.state.regs
    }
    #[must_use]
    pub fn scalars(&self) -> Scalars {
        self.state
    }
    #[must_use]
    pub fn dma(&self) -> &[Dma; 2] {
        &self.state.ports.dma
    }
    #[must_use]
    pub fn serial_output(&self) -> bool {
        self.state.ports.tx()
    }
    #[must_use]
    pub fn pipeline(&self) -> Pipeline {
        let s = &self.state;
        Pipeline {
            fetch: s.fetch,
            decode: s.decode.map(|x| x.pc),
            read: s.read.map(|x| x.pc),
            execute: s.execute.map(|x| x.slot.pc),
            delay_slots: s.delay,
            redirect: s.redirect,
            external: s.external.map(Transfer::beat),
        }
    }
    #[must_use]
    pub fn inspect(&self, address: u32) -> Option<u32> {
        match address {
            0x87_fe00..=0x87_ffff => Some(self.state.ram[address as usize & 511]),
            0x80_8000..=0x80_97ff => Some(self.state.ports.read(address as usize & 0x7fff)),
            _ => None,
        }
    }
    /// Conservative number of full-speed H1 ticks to the next internal edge.
    /// IDLE2 has no internal wake source.
    #[must_use]
    pub fn next_deadline(&self) -> Option<u32> {
        (self.state.idle != 2).then_some(u32::from(self.state.divider) + 1)
    }
}

impl Stateful for Tms320c3x {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"C32X";
    const VERSION: u16 = 1;
    fn config(&self) -> &Config {
        &self.config
    }
    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.state;
    }
    fn load_scalars(&mut self, s: &Scalars) {
        self.state = *s;
    }
    fn validate(s: &Scalars, config: &Config) -> Result<(), StateError> {
        let valid_issue = |issue: Issue| {
            let slot = issue.slot;
            issue.valid()
                && slot.pc <= MASK
                && slot.irq <= 12
                && (slot.irq != 0 || decode(slot.word, config.revision_2).is_some())
        };
        if s.cache.victim > 1
            || s.delay > 3
            || s.divider > 15
            || s.idle > 2
            || s.fetch > MASK
            || s.delay_end > MASK
            || s.redirect.is_some_and(|target| target > MASK)
            || s.operand.is_some_and(|issue| Some(issue.slot) != s.read)
            || s.regs.pc > MASK
            || !s.ports.valid()
            || !s.valid_external()
            || s.operand.is_some_and(|x| !valid_issue(x))
            || s.execute.is_some_and(|x| !valid_issue(x))
            || [s.decode, s.read]
                .into_iter()
                .flatten()
                .any(|x| x.irq > 12 || x.pc > MASK)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}

// Resource use is local to one H1. An external transfer may span many H1s.
struct Cycle<'a, B> {
    bus: &'a mut B,
    used: u8,
    twice: u8,
    dma_port: u8,
    xf1_high: bool,
    turn: bool,
    last_strobe: u8,
    fault: Option<Boundary>,
}

impl<B: Tms320c3xBus> Cycle<'_, B> {
    fn access(&mut self, s: &mut Scalars, owner: Requester, req: Request) -> Option<u32> {
        let port = req.resource(s.mcbl);
        if req.access == Access::Signal {
            s.regs.low[IOF] &= !4;
            if self.xf1_high {
                return None;
            }
            s.regs.low[IOF] |= 4;
            return Some(0);
        }
        if matches!(req.access, Access::Interlock | Access::InterlockFloat)
            && matches!(port, 8 | 32)
        {
            if req.write.is_some() {
                s.regs.low[IOF] |= 4;
            } else {
                s.regs.low[IOF] &= !4;
                if self.xf1_high {
                    return None;
                }
            }
        }
        if req.access == Access::Iack && port != 32 {
            return Some(0);
        }
        let dual = self.dma_port != port
            && port & 6 != 0
            && matches!(owner, Requester::Cpu | Requester::Fetch);
        if self.used & port != 0 && (!dual || self.twice & port != 0) {
            return None;
        }
        self.twice |= self.used & port;
        self.used |= port;
        match port {
            1 => {
                let offset = req.address as u16;
                let data = self.bus.boot_word(offset);
                if data.is_none() {
                    self.fault = Some(Boundary::MissingBootRom(offset));
                }
                data
            }
            2 | 4 => {
                let cell = &mut s.ram[req.address as usize & 511];
                if let Some(value) = req.write {
                    *cell = value;
                }
                Some(*cell)
            }
            8 => Some(s.ports.access(req)),
            16 => {
                self.fault = Some(Boundary::ReservedAddress(req.address));
                None
            }
            _ => {
                let strobe = Strobe::at(req.address).index() as u8;
                let switch = self.last_strobe != 0
                    && self.last_strobe != strobe
                    && s.ports.strobes[1] & (1 << 22) != 0;
                let mut transfer = s.external.unwrap_or_else(|| {
                    Transfer::new(
                        owner,
                        req,
                        s.ports.strobe(req.address),
                        s.prgw,
                        self.turn || switch,
                    )
                });
                if transfer.owner != owner || transfer.request != req {
                    self.used &= !port;
                    return None;
                }
                let response = transfer.clock(self.bus);
                if response.is_some() {
                    s.external = None;
                    s.turn = req.write.is_some();
                    s.last_strobe = strobe;
                } else {
                    s.external = Some(transfer);
                }
                response
            }
        }
    }

    fn dma(&mut self, s: &mut Scalars, i: usize, req: Request) {
        let owner = if i == 0 {
            Requester::Dma0
        } else {
            Requester::Dma1
        };
        if self.used & req.resource(s.mcbl) != 0
            || (req.resource(s.mcbl) == 32 && s.external.is_some_and(|t| t.owner != owner))
        {
            return;
        }
        self.dma_port = req.resource(s.mcbl);
        s.ports.dma[i].begin();
        if let Some(data) = self.access(s, owner, req) {
            if s.ports.dma[i].complete(data) {
                s.event(0x400 << i);
            }
            s.ports.next_dma = if s.ports.dma[0].control & 0x4000 == 0 {
                1 - i as u8
            } else {
                0
            };
        }
    }

    fn fetch(&mut self, s: &mut Scalars, config: Config) {
        let address = s.fetch;
        let req = Request::read(address, Access::Program);
        let external = req.resource(s.mcbl) == 32;
        let resume = s.external.is_some_and(|x| x.owner == Requester::Fetch);
        if !resume {
            let control_in_flight = [s.read, s.execute.map(|x| x.slot)]
                .into_iter()
                .flatten()
                .any(|slot| {
                    decode(slot.word, config.revision_2).is_some_and(|(op, _)| op.control())
                });
            let irq = if control_in_flight { 0 } else { s.irq() };
            if irq != 0 {
                s.enqueue(0, irq);
                return;
            }
            if s.single && address == s.regs.low[RS] {
                if let Some(word) = s.held {
                    s.enqueue(word, 0);
                    return;
                }
            }
            if external {
                if let Some(word) = s.cache.hit(address, s.regs.low[ST]) {
                    s.enqueue(word, 0);
                    return;
                }
            }
        }
        if let Some(word) = self.access(s, Requester::Fetch, req) {
            if external {
                s.cache.fill(address, word, s.regs.low[ST]);
            }
            s.enqueue(word, 0);
        }
    }

    fn memory(&mut self, s: &mut Scalars, issue: &mut Issue, write: bool) -> bool {
        while let Some((i, req)) = issue.pending(write) {
            let Some(data) = self.access(s, Requester::Cpu, req) else {
                return false;
            };
            issue.accept(i, data);
        }
        true
    }

    fn cpu(&mut self, s: &mut Scalars, config: Config) -> Option<Boundary> {
        if s.reset {
            let pc = self.access(s, Requester::Cpu, Request::read(0, Access::Vector))?;
            s.reset = false;
            s.flush(pc);
            return Some(Boundary::Reset);
        }
        if s.idle != 0 {
            if s.irq() == 0 {
                return None;
            }
            s.idle = 0;
        }
        if s.external.is_some_and(|t| t.owner == Requester::Fetch) {
            self.fetch(s, config);
            return None;
        }
        let decoded = |slot: Slot| {
            if slot.irq == 0 {
                decode(slot.word, config.revision_2)
            } else {
                Some((Op::Trap, Form::Flow))
            }
        };
        let mut boundary = None;
        if let Some(mut issue) = s.execute.take() {
            let (op, form) = decoded(issue.slot).expect("validated issue");
            if !self.memory(s, &mut issue, true) {
                s.execute = Some(issue);
                return None;
            }
            boundary = Some(s.retire(issue, op, form));
            if s.idle != 0
                || issue.slot.irq != 0
                || (issue.taken
                    && matches!(
                        op,
                        Op::Br
                            | Op::Call
                            | Op::CallCond
                            | Op::Reti
                            | Op::Rets
                            | Op::Trap
                            | Op::Rptb
                            | Op::Rpts
                    ))
                || (issue.taken && matches!(op, Op::Branch | Op::Decrement) && s.delay == 0)
            {
                return boundary;
            }
        }
        if s.bubble {
            s.bubble = false;
            return boundary;
        }
        if let Some(slot) = s.read {
            let invalid = Boundary::Undefined {
                pc: slot.pc,
                word: slot.word,
            };
            let Some((op, form)) = decoded(slot) else {
                return boundary.or(Some(invalid));
            };
            if s.delay != 0 && op.control() {
                return boundary.or(Some(invalid));
            }
            let mut issue = s.operand.take().unwrap_or_else(|| {
                // Older writes have retired. A resumed vector read must not
                // acknowledge a second edge on the same input (U-6345).
                if slot.irq != 0 {
                    s.regs.low[ST] &= !GIE;
                    s.regs.low[IF] &= !(1 << (slot.irq - 1));
                }
                Issue::new(slot, &s.regs, op, form)
            });
            if !self.memory(s, &mut issue, false) {
                s.operand = Some(issue);
                return boundary;
            }
            s.execute = Some(issue);
        }
        s.read = s.decode.take();
        if !s.fetch_blocked() {
            self.fetch(s, config);
        }
        boundary
    }
}

impl Tms320c3x {
    /// Advance one undivided H1 period, returning the retirement or first
    /// unsupported effect. Stop on diagnostics. Supply pin events for one tick.
    pub fn clock(&mut self, bus: &mut impl Tms320c3xBus, pins: Pins) -> Option<Boundary> {
        let s = &mut self.state;
        if pins.reset {
            let ram = s.ram;
            *s = Scalars::new(pins.prgw, pins.mcbl);
            s.ram = ram;
            return None;
        }
        if s.reset && s.external.is_none() {
            if pins.prgw != s.prgw {
                s.ports = Peripherals::reset(pins.prgw);
                s.regs = Registers::reset(pins.prgw);
            }
            s.prgw = pins.prgw;
            s.mcbl = pins.mcbl;
        }
        let asserted = pins.int & 15;
        let inputs = if s.regs.low[ST] & EDGE != 0 {
            asserted & !s.last_int
        } else {
            asserted
        };
        s.last_int = asserted;
        s.event(u32::from(inputs) | u32::from(pins.events & 0xf30));
        if s.idle == 2 && asserted == 0 {
            return None;
        }
        if s.divider != 0 {
            s.divider -= 1;
            return None;
        }
        if s.slow {
            s.divider = 15;
        }
        let previous_xf1 = s.regs.low[IOF] & 128 != 0;
        s.regs.low[IOF] = (s.regs.low[IOF] & 0x66)
            | (u32::from(pins.xf & 1) << 3)
            | (u32::from(pins.xf & 2) << 6);
        let events = s.ports.clock(pins);
        s.event(events);
        let mut cycle = Cycle {
            bus,
            used: 0,
            twice: 0,
            dma_port: 0,
            xf1_high: previous_xf1,
            turn: s.turn,
            last_strobe: s.last_strobe,
            fault: None,
        };
        s.turn = false;
        s.last_strobe = 0;
        let first = match s.external.map(|t| t.owner) {
            Some(Requester::Dma0) => 0,
            Some(Requester::Dma1) => 1,
            _ => usize::from(s.ports.next_dma),
        };
        let dma = [first, 1 - first]
            .into_iter()
            .find_map(|i| s.ports.dma[i].request().map(|r| (i, r)));
        let mut before = false;
        if let Some((i, req)) = dma {
            let priority = (s.ports.dma[i].control >> 12) & 3;
            before = s.ports.dma[i].active || priority == 3 || (priority == 1 && s.ports.alternate);
            if before {
                cycle.dma(s, i, req);
            }
        }
        let boundary = cycle.cpu(s, self.config);
        s.ports.alternate = false;
        if let Some((i, req)) = dma {
            if !before {
                let conflict = cycle.used & req.resource(s.mcbl) != 0;
                s.ports.alternate = conflict;
                if !conflict && s.ports.dma[i].request() == Some(req) {
                    cycle.dma(s, i, req);
                }
            }
        }
        cycle.fault.or(boundary)
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
