// SPDX-License-Identifier: MPL-2.0
use super::{Instruction, Op, Path, Prefix, lookup, mask, tables};
use top_state::{MemBlock, Pod, StateError, Stateful, file::Continuation};

#[derive(Debug, Copy, Clone, PartialEq, Eq, Pod)]
pub struct Dma {
    #[id(1)]
    pub source: u32,
    #[id(2)]
    pub destination: u32,
    #[id(3)]
    pub count: u16,
    #[id(4)]
    pub mode: u8,
}
impl Dma {
    pub const EMPTY: Self = Self {
        source: 0,
        destination: 0,
        count: 0,
        mode: 0,
    };
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Pod)]
pub struct Registers {
    #[id(1)]
    pub pc: u32,
    #[id(2)]
    pub sr: u16,
    #[id(3)]
    pub f_alt: u8,
    #[id(4)]
    pub banks: [[u32; 4]; 4],
    /// XIX, XIY, XIZ, XSP.
    #[id(5)]
    pub index: [u32; 4],
    #[id(6)]
    pub dma: [Dma; 4],
    #[id(7)]
    pub intnest: u16,
}
impl Registers {
    pub const COLD: Self = Self {
        pc: 0,
        sr: 0xf800,
        f_alt: 0,
        banks: [[0; 4]; 4],
        index: [0, 0, 0, 256],
        dma: [Dma::EMPTY; 4],
        intnest: 0,
    };
}
impl Registers {
    #[must_use]
    pub fn bank(&self) -> u8 {
        (self.sr >> 8) as u8 & 3
    }
    pub(crate) fn set_sr(&mut self, s: u16) {
        self.sr = (s & 0x73d7) | 0x8800;
    }
    fn group(&self, r: u8) -> usize {
        match r >> 4 {
            13 => usize::from(self.bank().wrapping_sub(1) & 3),
            14 => usize::from(self.bank()),
            n => usize::from(n),
        }
    }
    #[must_use]
    pub fn read(&self, r: u8, w: u8) -> u32 {
        let i = usize::from((r >> 2) & 3);
        let v = if r >= 0xf0 {
            self.index[i]
        } else {
            self.banks
                .as_slice()
                .get(self.group(r))
                .map_or(0, |bank| bank[i])
        };
        v >> lane(r, w) & mask(w)
    }
    pub fn write(&mut self, r: u8, w: u8, v: u32) {
        let i = usize::from((r >> 2) & 3);
        let group = self.group(r);
        let dest = if r >= 0xf0 {
            &mut self.index[i]
        } else if let Some(bank) = self.banks.get_mut(group) {
            &mut bank[i]
        } else {
            return;
        };
        let shift = lane(r, w);
        *dest = (*dest & !(mask(w) << shift)) | ((v & mask(w)) << shift);
    }
    pub(crate) fn control(&mut self, r: u8, w: u8, val: Option<u32>) -> u32 {
        let ch = &mut self.dma[usize::from((r >> 2) & 3)];
        let old = match (r, w) {
            (0..=15, 4) => ch.source,
            (16..=31, 4) => ch.destination,
            (32..=47, 2) if r & 2 == 0 => u32::from(ch.count),
            (32..=47, 1) if r & 3 == 2 => u32::from(ch.mode),
            (60 | 61, 2) => u32::from(self.intnest),
            _ => return 0,
        };
        if let Some(x) = val {
            match (r, w) {
                (0..=15, _) => ch.source = x,
                (16..=31, _) => ch.destination = x,
                (32..=47, 2) => ch.count = x as u16,
                (32..=47, _) => ch.mode = x as u8,
                _ => self.intnest = x as u16,
            }
        }
        old
    }
}
fn lane(r: u8, w: u8) -> u8 {
    8 * match w {
        1 => r & 3,
        2 => r & 2,
        _ => 0,
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Pod)]
pub struct Descriptor {
    #[id(1)]
    pub wide: bool,
    #[id(2)]
    pub waits: u8,
    #[id(3)]
    pub external: bool,
}
impl Descriptor {
    /// TMP95C061 programmed wait code (CPU §7).
    #[must_use]
    pub const fn external(wide: bool, code: u8) -> Self {
        let (waits, external) = super::timing::waits(code);
        Self {
            wide,
            waits,
            external,
        }
    }

    /// Local I/O timing, including synchronization at ALE rise (CPU §7).
    #[must_use]
    pub const fn io(clk_high: bool) -> Self {
        Self {
            wide: false,
            waits: clk_high as u8,
            external: false,
        }
    }

    pub const NARROW: Self = Self {
        wide: false,
        waits: 0,
        external: false,
    };
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Pod)]
pub struct Offer {
    #[id(1)]
    pub level: u8,
    #[id(2)]
    pub vector: u8,
    #[id(3)]
    pub id: u64,
    #[id(4)]
    pub dma: bool,
}
impl Offer {
    pub const NONE: Self = Self {
        level: 0,
        vector: 0,
        id: 0,
        dma: false,
    };
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum Kind {
    Idle = 0,
    Demand = 1,
    Refill = 2,
    Data = 3,
    Stack = 4,
    Vector = 5,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq, Pod)]
pub struct Request {
    #[id(1)]
    pub sequence: u64,
    #[id(2)]
    pub start: u64,
    #[id(3)]
    pub gear: u8,
    #[id(4)]
    pub kind: Kind,
    #[id(5)]
    pub address: u32,
    #[id(6)]
    pub offset: u8,
    #[id(7)]
    pub bytes: u8,
    #[id(8)]
    pub lanes: u8,
    #[id(9)]
    pub descriptor: Descriptor,
    #[id(10)]
    pub write: bool,
    /// Right-justified, low-address byte first.
    #[id(11)]
    pub value: u16,
    #[id(12)]
    pub states: u16,
}
/// ADR-0019 grid ticks per local state. Codes 5–7 are provisional (U-1306).
#[must_use]
pub const fn period(gear: u8) -> u64 {
    4 << (gear & 7)
}

impl Request {
    /// Earliest completion, before external WAIT holds.
    #[must_use]
    pub fn end(self) -> u64 {
        self.start
            .saturating_add(u64::from(self.states) * period(self.gear))
    }

    #[must_use]
    pub fn valid_end(self, end: u64) -> bool {
        end >= self.end()
            && end > self.start
            && (end - self.start) % period(self.gear) == 0
            && (end == self.end() || self.descriptor.external)
    }

    pub const IDLE: Self = Self {
        sequence: 0,
        start: 0,
        gear: 0,
        kind: Kind::Idle,
        address: 0,
        offset: 0,
        bytes: 0,
        lanes: 0,
        descriptor: Descriptor::NARROW,
        write: false,
        value: 0,
        states: 0,
    };
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum Position {
    Ready = 0,
    Start = 1,
    InCycle = 2,
    Finish = 3,
    Commit = 4,
    Wait = 5,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Pod)]
pub(crate) struct Transfer {
    #[id(1)]
    pub base: u32,
    #[id(2)]
    pub descriptors: [Descriptor; 4],
    #[id(3)]
    pub len: u8,
    #[id(4)]
    pub offset: u8,
    #[id(5)]
    pub kind: Kind,
    #[id(6)]
    pub write: bool,
    #[id(7)]
    pub data: u32,
    #[id(8)]
    pub budget: u16,
}
impl Transfer {
    pub const EMPTY: Self = Self {
        base: 0,
        descriptors: [Descriptor::NARROW; 4],
        len: 0,
        offset: 0,
        kind: Kind::Idle,
        write: false,
        data: 0,
        budget: 0,
    };
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Pod)]
pub(crate) struct Cycle {
    #[id(1)]
    pub req: Request,
    #[id(2)]
    pub end: u64,
    #[id(3)]
    pub sample_due: bool,
    #[id(4)]
    pub sampled: bool,
    #[id(5)]
    pub inline: bool,
    #[id(6)]
    pub result: u16,
    #[id(7)]
    pub unspecified: u8,
    #[id(8)]
    pub position: Position,
}
impl Cycle {
    pub const EMPTY: Self = Self {
        req: Request::IDLE,
        end: 0,
        sample_due: false,
        sampled: false,
        inline: false,
        result: 0,
        unspecified: 0,
        position: Position::Ready,
    };
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Pod)]
pub(crate) struct Decode {
    #[id(1)]
    pub start: u32,
    #[id(2)]
    pub bytes: [u8; 10],
    #[id(3)]
    pub len: u8,
    #[id(4)]
    pub prefix: u8,
    #[id(6)]
    pub ea: u32,
    #[id(7)]
    pub target: u32,
    #[id(8)]
    pub executing: bool,
    #[id(9)]
    pub other: bool,
    #[id(10)]
    pub step: u8,
    #[id(11)]
    pub applied: bool,
    #[id(12)]
    pub debt: u16,
    #[id(13)]
    pub data: u32,
    #[id(14)]
    pub product: u32,
    #[id(15)]
    pub iteration: u32,
    #[id(16)]
    pub entry: u8,
    #[id(17)]
    pub vector: u8,
    #[id(18)]
    pub level: u8,
}
impl Decode {
    pub const EMPTY: Self = Self {
        start: 0,
        bytes: [0; 10],
        len: 0,
        prefix: 0,
        ea: 0,
        target: 0,
        executing: false,
        other: false,
        step: 0,
        applied: false,
        debt: 0,
        data: 0,
        product: 0,
        iteration: 0,
        entry: 0,
        vector: 0,
        level: 0,
    };
}

impl Decode {
    pub fn prefix(&self) -> Prefix {
        tables::PREFIXES[usize::from(self.prefix)]
    }
    pub fn instruction(&self) -> Option<Instruction<'_>> {
        let prefix = self.prefix();
        let (_, form) = lookup(prefix, self.bytes[usize::from(prefix.bytes)])?;
        Some(Instruction {
            bytes: &self.bytes,
            prefix,
            form,
        })
    }
    pub fn program(&self) -> &'static [Op] {
        if self.entry != 0 {
            return tables::ENTRIES[usize::from(self.entry - 1)].0;
        }
        self.instruction().map_or(&[], |i| {
            if self.other {
                i.form.other
            } else {
                i.form.body
            }
        })
    }
}
#[derive(Debug, Copy, Clone, PartialEq, Eq, Pod)]
#[repr(u8)]
pub(crate) enum Boundary {
    Running = 0,
    Dma = 1,
    AfterDma = 2,
    Gated = 3,
    Restart = 4,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Pod)]
pub struct Scalars {
    #[id(1)]
    pub(crate) regs: Registers,
    #[id(2)]
    pub(crate) queue: [u8; 4],
    #[id(3)]
    pub(crate) unknown: u8,
    #[id(4)]
    pub(crate) count: u8,
    #[id(5)]
    pub(crate) decode: Decode,
    #[id(6)]
    pub(crate) transfer: Transfer,
    #[id(7)]
    pub(crate) cycle: Cycle,
    #[id(8)]
    pub(crate) time: u64,
    #[id(9)]
    pub(crate) sequence: u64,
    #[id(10)]
    pub(crate) gear: u8,
    #[id(11)]
    pub(crate) halted: bool,
    #[id(12)]
    pub(crate) candidate: Offer,
    #[id(13)]
    pub(crate) edge: u64,
    #[id(14)]
    pub(crate) accepted: Offer,
    #[id(15)]
    pub(crate) anchor: u64,
    #[id(16)]
    pub(crate) boundary: Boundary,
    #[id(17)]
    pub(crate) resume_at: u64,
    #[id(18)]
    pub(crate) selected: Offer,
    #[id(19)]
    pub(crate) int0: bool,
}
impl Scalars {
    pub const COLD: Self = Self {
        regs: Registers::COLD,
        queue: [0; 4],
        unknown: 0,
        count: 0,
        decode: Decode::EMPTY,
        transfer: Transfer::EMPTY,
        cycle: Cycle::EMPTY,
        time: 0,
        sequence: 0,
        gear: 4,
        halted: false,
        candidate: Offer::NONE,
        edge: 0,
        accepted: Offer::NONE,
        anchor: 0,
        boundary: Boundary::Running,
        resume_at: 0,
        selected: Offer::NONE,
        int0: false,
    };
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Cpu(pub(crate) Scalars);
impl Default for Cpu {
    fn default() -> Self {
        Self(Scalars::COLD)
    }
}
impl Cpu {
    /// Start reset-vector acquisition after the board has held RESET.
    #[must_use]
    pub fn power_on(release: u64, gear: u8) -> Self {
        let mut cpu = Self::default();
        cpu.0.time = release;
        cpu.0.anchor = release;
        cpu.set_gear(gear);
        cpu.reset();
        cpu
    }

    /// Start at the instruction `pc` with this stack once the board releases
    /// RESET, without a reset-vector fetch. A board uses it to continue with
    /// firmware that never lost its RAM.
    #[must_use]
    pub fn power_on_at(release: u64, gear: u8, pc: u32, stack: u32) -> Self {
        let mut regs = Registers::COLD;
        regs.pc = pc & 0xff_ffff;
        regs.index[3] = stack;
        let mut cpu = Self::new(regs);
        cpu.0.time = release;
        cpu.0.anchor = release;
        cpu.set_gear(gear);
        cpu
    }

    /// Next finite phase, excluding DMA and the board's asynchronous wake.
    #[must_use]
    pub fn next_phase(&self) -> Option<u64> {
        let s = &self.0;
        match s.boundary {
            Boundary::Gated | Boundary::Dma => None,
            Boundary::AfterDma | Boundary::Restart => Some(s.resume_at),
            Boundary::Running => Some(match s.cycle.position {
                Position::InCycle if s.cycle.sample_due => s.sample_edge(),
                Position::InCycle | Position::Finish | Position::Commit => s.cycle.end,
                _ => s.time,
            }),
        }
    }

    /// Instruction origin, independent of fetch lookahead.
    #[must_use]
    pub fn instruction_address(&self) -> u32 {
        self.0.decode.start & 0xff_ffff
    }

    /// An issued request awaiting its first grant.
    #[must_use]
    pub fn starting(&self) -> Option<Request> {
        let c = self.0.cycle;
        (c.position == Position::Start && c.req.kind != Kind::Idle).then_some(c.req)
    }

    /// Board receipt expected at an exclusive cut.
    #[must_use]
    pub fn outstanding(&self) -> Option<(Request, u64)> {
        let c = self.0.cycle;
        (!c.inline && matches!(c.position, Position::InCycle | Position::Finish))
            .then_some((c.req, c.end))
    }

    /// Seal all generated continuation families, including prefix and entry paths.
    #[must_use]
    pub fn continuation_digest() -> u64 {
        use top_state::xxh64;
        let mut hash = xxh64(0, &tables::BEHAVIOUR_REV.to_le_bytes());
        for p in &tables::PREFIXES {
            hash = xxh64(hash, &p.digest.to_le_bytes());
        }
        for (_, digest) in &tables::ENTRIES {
            hash = xxh64(hash, &digest.to_le_bytes());
        }
        for (id, digest) in &tables::DIGESTS {
            hash = xxh64(xxh64(hash, &id.to_le_bytes()), &digest.to_le_bytes());
        }
        hash
    }

    #[must_use]
    pub fn new(mut regs: Registers) -> Self {
        regs.set_sr(regs.sr);
        regs.f_alt &= 0xd7;
        Self(Scalars {
            decode: Decode {
                start: regs.pc,
                ..Decode::EMPTY
            },
            regs,
            ..Scalars::COLD
        })
    }
    #[must_use]
    pub fn registers(&self) -> &Registers {
        &self.0.regs
    }
    #[must_use]
    pub fn time(&self) -> u64 {
        self.0.time
    }
    #[must_use]
    pub fn resume_at(&self) -> Option<u64> {
        (self.0.resume_at != 0).then_some(self.0.resume_at)
    }
    #[must_use]
    pub fn halted(&self) -> bool {
        self.0.halted
    }
    #[must_use]
    pub fn position(&self) -> Position {
        self.0.cycle.position
    }
    /// Change at a committed boundary or stage the new rate until the
    /// already issued beat commits. Rewriting the rate preserves phase.
    pub fn set_gear(&mut self, gear: u8) {
        let s = &mut self.0;
        if s.gear != gear & 7 {
            s.gear = gear & 7;
            if s.cycle.position == Position::Ready {
                s.anchor = s.time;
            }
        }
    }
    #[must_use]
    pub fn anchor(&self) -> u64 {
        self.0.anchor
    }
    #[must_use]
    pub fn gear(&self) -> u8 {
        self.0.gear
    }

    /// Initialize an instruction boundary with a known FIFO, head first.
    /// # Errors
    /// More than four queued bytes cannot be represented.
    pub fn queued(regs: Registers, bytes: &[u8]) -> Result<Self, StateError> {
        let mut cpu = Self::new(regs);
        let Some(slots) = cpu.0.queue.get_mut(..bytes.len()) else {
            return Err(StateError::InvalidScalar);
        };
        slots.copy_from_slice(bytes);
        cpu.0.count = bytes.len() as u8;
        Ok(cpu)
    }
    #[must_use]
    pub fn continuation(&self) -> Continuation {
        self.0.key()
    }
    /// # Errors
    /// Reject mismatched File identities before loading any scalars.
    pub fn restore(&mut self, mut state: Scalars, key: Continuation) -> Result<(), StateError> {
        Self::validate(&state, &())?;
        if state.key() != key && tables::resume_previous(&mut state, key).is_none() {
            return Err(StateError::Identity);
        }
        self.0 = state;
        Ok(())
    }
}
impl Scalars {
    fn validate_cycle(&self) -> Result<(), StateError> {
        let cycle = &self.cycle;
        let transfer = &self.transfer;
        if cycle.position != Position::Ready {
            let starting = matches!(cycle.position, Position::Start | Position::Wait);
            if starting && (cycle.end != 0 || cycle.inline)
                || cycle.position == Position::Wait && !cycle.req.descriptor.external
                || !starting && !cycle.req.valid_end(cycle.end)
                || cycle.position == Position::Finish && cycle.inline
                || cycle.sampled && self.edge != self.sample_edge()
            {
                return Err(StateError::InvalidScalar);
            }
            let mut check = *self;
            check.gear = cycle.req.gear;
            check.issue();
            if check.cycle.req != cycle.req
                || check.cycle.sample_due != cycle.sample_due
                || cycle.sampled
                    != (matches!(cycle.position, Position::Finish | Position::Commit)
                        && cycle.sample_due)
            {
                return Err(StateError::InvalidScalar);
            }
        }
        if cycle.position != Position::Ready
            && (cycle.req.sequence != self.sequence
                || cycle.req.start != self.time
                || cycle.req.states == 0
                || cycle.req.offset != transfer.offset
                || transfer.offset + cycle.req.bytes > transfer.len
                || cycle.req.kind != Kind::Idle && cycle.req.bytes == 0
                || !matches!(cycle.position, Position::Start | Position::Wait)
                    && cycle.end <= self.time)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
    fn valid_selection(&self) -> bool {
        let d = &self.decode;
        // The occurrence lives from dispatch through the last stack
        // commit. Acknowledgement precedes the first vector request.
        if (3..=7).contains(&d.entry) {
            if !(1..=7).contains(&d.level) {
                return false;
            }
            if d.step < 3 || d.step == 3 && self.transfer.len == 0 {
                return !self.selected.dma
                    && self.selected.level == d.level
                    && self.selected.vector == d.vector;
            }
        }
        self.selected == Offer::NONE
    }
    fn valid_clock(&self) -> bool {
        let active = if self.cycle.position == Position::Ready {
            self.gear
        } else {
            self.cycle.req.gear
        };
        if self.gear > 7
            || self.anchor > self.time
            || (self.time - self.anchor) % period(active) != 0
            || self.boundary != Boundary::Running
                && (self.transfer.len != 0 || self.decode.entry != 0)
            || (self.boundary == Boundary::Dma) != self.accepted.dma
        {
            return false;
        }
        match self.boundary {
            Boundary::AfterDma => self.next_edge(self.time, self.halted) == Some(self.resume_at),
            Boundary::Restart => {
                self.halted
                    && self.resume_at > self.time
                    && (self.resume_at - self.anchor) % period(self.gear) == 0
            }
            Boundary::Gated => self.halted && self.resume_at == 0,
            _ => self.resume_at == 0,
        }
    }
    fn key(&self) -> Continuation {
        let d = &self.decode;
        let (form, digest, segment, step) = if d.entry != 0 {
            (
                127 + u16::from(d.entry),
                tables::ENTRIES[usize::from(d.entry - 1)].1,
                if d.entry == 8 { 3 } else { 2 },
                d.step,
            )
        } else if self.halted && !d.executing {
            (135, tables::ENTRIES[7].1, 3, 0)
        } else if d.executing {
            let p = d.prefix();
            let first = lookup(p, d.bytes[usize::from(p.bytes)]).map_or(0, |e| e.0);
            let id = (1 + u16::from(d.prefix)) * 256 + u16::from(first);
            let digest = tables::DIGESTS
                .binary_search_by_key(&id, |x| x.0)
                .map_or(0, |i| tables::DIGESTS[i].1);
            (id, digest, 1, d.step | (u8::from(d.other) * 128))
        } else {
            (u16::from(d.prefix), d.prefix().digest, 0, d.len)
        };
        Continuation {
            form,
            digest,
            behaviour_rev: tables::BEHAVIOUR_REV,
            segment,
            step: u16::from(step),
            position: self.cycle.position as u8,
        }
    }
}
impl Stateful for Cpu {
    type Scalars = Scalars;
    type Config = ();
    const CHUNK: [u8; 4] = *b"T9H ";
    const VERSION: u16 = 3;
    fn config(&self) -> &() {
        &()
    }
    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.0;
    }
    fn load_scalars(&mut self, src: &Scalars) {
        self.0 = *src;
    }
    fn validate(state: &Scalars, (): &()) -> Result<(), StateError> {
        let decode = &state.decode;
        let transfer = &state.transfer;
        let cycle = &state.cycle;
        if state.count > 4
            || state.regs.f_alt & 0x28 != 0
            || state.unknown >> state.count != 0
            || !state.valid_clock()
            || !state.valid_selection()
            || decode.len > 9
            || usize::from(decode.prefix) >= tables::PREFIXES.len()
            || decode.entry > 8
            || transfer.len > 4
            || transfer.len != 0 && transfer.offset >= transfer.len
            || transfer.base > super::MASK
            || transfer.len == 0 && (transfer.offset != 0 || cycle.position != Position::Ready)
            || transfer.kind == Kind::Demand
                && (state.count != 0 || transfer.offset != 0 || transfer.len != 2)
            || matches!(transfer.kind, Kind::Refill | Kind::Idle)
                && transfer.len != 0
                && transfer.budget == 0
            || transfer.kind == Kind::Refill && state.count + transfer.len - transfer.offset > 4
            || cycle.req.bytes > 2
            || cycle.req.gear > 7
            || state.regs.sr & 0x8c28 != 0x8800
        {
            return Err(StateError::InvalidScalar);
        }
        let lead = tables::LEAD[usize::from(decode.bytes[0])];
        let expected = match (decode.len, lead) {
            (0, _) | (1, 255) => 0,
            (_, 255) => tables::selector(decode.bytes[0], decode.bytes[1]),
            (_, v) => v,
        };
        if decode.prefix != expected
            || decode.entry == 0
                && !decode.executing
                && (decode.step != 0
                    || decode.len > 8
                    || !(decode.len == 1 && lead == 255)
                        && decode.len > decode.prefix().bytes
                        && decode
                            .instruction()
                            .is_none_or(|i| decode.len > i.prefix.bytes + i.form.inline))
        {
            return Err(StateError::InvalidScalar);
        }
        if matches!(transfer.kind, Kind::Data | Kind::Stack | Kind::Vector)
            && (!decode.executing && decode.entry == 0
                || usize::from(decode.step) >= decode.program().len())
        {
            return Err(StateError::InvalidScalar);
        }
        if decode.executing
            && decode.entry == 0
            && decode.instruction().is_none_or(|i| {
                decode.len != i.prefix.bytes + 1 + i.form.inline
                    || decode.other && i.form.path == Path::Normal
            })
        {
            return Err(StateError::InvalidScalar);
        }
        if (decode.entry != 0 || decode.executing)
            && usize::from(decode.step) > decode.program().len()
        {
            return Err(StateError::InvalidScalar);
        }
        state.validate_cycle()
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}

use top_state::file::{CpuFile, Error, FileMachine, Key, Schema, Visitor};

impl CpuFile for Scalars {
    fn has_continuation(&self) -> bool {
        self.decode.entry != 0
            || self.decode.len != 0
            || self.transfer.len != 0
            || self.halted
            || self.boundary != Boundary::Running
            || self.accepted != Offer::NONE
    }
    fn indices(&self) -> (u16, u16) {
        (0, u16::from(self.decode.step))
    }
    fn set_indices(&mut self, (_, step): (u16, u16)) {
        self.decode.step = step as u8;
    }
    fn address(&self, _: Key) -> Result<Continuation, Error> {
        Cpu::validate(self, &()).map_err(|_| Error::Malformed)?;
        Ok(self.key())
    }
    fn previous(&mut self, a: Continuation) -> Option<(u16, u16)> {
        tables::resume_previous(self, a)
    }
    fn current(form: u16) -> Option<(u64, u32)> {
        let digest = match form {
            0..=127 => tables::PREFIXES.as_slice().get(usize::from(form))?.digest,
            128..=135 => tables::ENTRIES[usize::from(form - 128)].1,
            _ => {
                let i = tables::DIGESTS.binary_search_by_key(&form, |x| x.0).ok()?;
                tables::DIGESTS[i].1
            }
        };
        Some((digest, tables::BEHAVIOUR_REV))
    }
    fn exact(a: Continuation) -> Option<(u16, u16)> {
        match (a.segment, a.form) {
            (0, 0..=127) if a.step <= 9 => Some((0, 0)),
            (1, 256..) if a.step & !0x8f == 0 => Some((0, a.step & 0x7f)),
            (2, 128..=134) | (3, 135) if a.step <= 8 => Some((0, a.step)),
            _ => None,
        }
    }
}
impl Scalars {
    /// Visit this CPU at its composition path.
    /// # Errors
    /// Rejects incompatible forms, versions and impossible phase combinations.
    pub fn visit_file<V: Visitor>(&mut self, path: [u8; 4], v: &mut V) -> Result<(), Error> {
        self.visit_cpu(
            path,
            &Schema {
                tag: Cpu::CHUNK,
                version: Cpu::VERSION,
                previous: None,
            },
            v,
        )
    }
}
impl FileMachine for Cpu {
    fn visit<V: Visitor>(s: &mut Scalars, v: &mut V) -> Result<(), Error> {
        s.visit_file([0; 4], v)
    }
}
