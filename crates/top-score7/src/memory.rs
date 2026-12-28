// SPDX-License-Identifier: MPL-2.0
//! Byte lanes, line fills and retirement. A rejected transfer cannot
//! update the base register, combine latch or destination.

use crate::alu::extend;
use crate::{Boundary, Bus, Cause, Kind, Reply, Request, Score7, Site};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Line {
    pub(crate) base: Option<u32>,
    pub(crate) words: [u32; 4],
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Set {
    pub(crate) ways: [Line; 2],
    pub(crate) locked: bool,
    pub(crate) victim: usize,
}

impl Set {
    fn find(&self, address: u32) -> Option<usize> {
        self.ways
            .iter()
            .position(|line| line.base == Some(address & !15))
    }

    fn hit(&mut self, address: u32) -> Option<&mut u32> {
        let way = self.find(address)?;
        self.victim = 1 - way;
        Some(&mut self.ways[way].words[(address as usize >> 2) & 3])
    }

    fn install(&mut self, address: u32, words: [u32; 4], lock: bool) {
        let hit = self.find(address);
        let way = if lock {
            self.locked = true;
            if hit == Some(1) {
                self.ways[1].base = None;
            }
            0
        } else {
            hit.unwrap_or(if self.locked { 1 } else { self.victim })
        };
        self.ways[way] = Line {
            base: Some(address & !15),
            words,
        };
        self.victim = 1 - way;
    }

    fn invalidate(&mut self, address: u32) {
        if let Some(way) = self.find(address) {
            self.ways[way].base = None;
            self.victim = way;
            if way == 0 {
                self.locked = false;
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Cache(pub(crate) [Set; 128]);

impl Default for Cache {
    fn default() -> Self {
        Self([Set::default(); 128])
    }
}

impl Cache {
    fn set(&mut self, address: u32) -> &mut Set {
        &mut self.0[(address as usize >> 4) & 127]
    }

    pub(super) fn invalidate(&mut self, request: Request) {
        self.set(request.address).invalidate(request.physical());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Posted {
    pub(crate) request: Request,
    pub(crate) site: Site,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WriteBuffer {
    pub(crate) queue: [Option<Posted>; 4],
    pub(crate) len: usize,
    pub(crate) age: u8,
}

impl WriteBuffer {
    pub(super) fn age(&mut self) {
        if self.len > 0 {
            self.age = self.age.saturating_add(1);
        }
    }

    fn push(&mut self, request: Request, site: Site) {
        self.queue[self.len] = Some(Posted { request, site });
        self.len += 1;
    }

    fn pop(&mut self) {
        self.queue.rotate_left(1);
        self.len -= 1;
        self.queue[self.len] = None;
        self.age = 0;
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Target {
    Fetch,
    Load { dst: usize, bits: u32, signed: bool },
    Store,
    Atomic(usize),
    LoadCombine { dst: Option<usize>, shift: u32 },
    StoreCombine(u32),
    Prefetch { instruction: bool, lock: bool },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Access {
    pub(crate) request: Request,
    pub(crate) target: Target,
    pub(crate) update: Option<(usize, u32)>,
    pub(crate) alignment: u32,
}

impl Access {
    pub(super) fn fetch(pc: u32) -> Self {
        Self {
            request: Request::read(pc & !3, Kind::Fetch),
            target: Target::Fetch,
            update: None,
            alignment: 0,
        }
    }

    pub(super) fn prefetch(address: u32, instruction: bool, lock: bool) -> Self {
        Self {
            request: Request::read(address, Kind::Load),
            target: Target::Prefetch { instruction, lock },
            update: None,
            alignment: 0,
        }
    }

    pub(super) fn normal(op: u32, address: u32, dst: usize, value: u32) -> Self {
        let bits = match op {
            0 | 4 => 32,
            1 | 2 | 5 => 16,
            _ => 8,
        };
        let shift = (address & 3) * 8;
        let store = matches!(op, 4 | 5 | 7);
        let target = if store {
            Target::Store
        } else {
            Target::Load {
                dst,
                bits,
                signed: matches!(op, 1 | 3),
            }
        };
        let request = Request {
            address,
            kind: if store { Kind::Store } else { Kind::Load },
            mask: (u32::MAX >> (32 - bits)) << shift,
            data: if store { value << shift } else { 0 },
        };
        Self {
            request,
            target,
            update: None,
            alignment: bits / 8 - 1,
        }
    }

    pub(super) fn atomic(address: u32, dst: usize, value: u32, store: bool) -> Self {
        let mut access = Self::normal(u32::from(store) * 4, address, dst, value);
        access.target = Target::Atomic(dst);
        access
    }

    pub(super) fn indexed(mut self, base: usize, result: u32) -> Self {
        self.update = Some((base, result));
        self
    }

    pub(super) fn combine(op: u32, address: u32, dst: usize, value: u32, previous: u32) -> Self {
        // The stream crosses from the low bytes of the previous word to
        // the high bytes of the current one (Programming Guide, Fig. 2-1).
        let shift = (3 - (address & 3)) * 8;
        let mut request = Request::read(address & !3, Kind::Load);
        let target = if op & 4 == 0 {
            if op == 51 && shift == 0 {
                request.mask = 0;
            }
            Target::LoadCombine {
                dst: (op != 48).then_some(dst),
                shift,
            }
        } else {
            let low = u32::MAX >> shift;
            let source = value.rotate_right(shift);
            request.kind = Kind::Store;
            request.data = (source & low) | (previous & !low);
            match op {
                52 => request.mask = low,
                55 => request.mask = !low,
                _ => {}
            }
            if op == 55 {
                Target::Store
            } else {
                Target::StoreCombine(source)
            }
        };
        Self {
            request,
            target,
            update: None,
            alignment: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Fill {
    pub(crate) access: Access,
    pub(crate) words: [u32; 4],
    pub(crate) index: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AfterDrain {
    Continue,
    Toggle,
    Sleep,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Phase {
    #[default]
    Start,
    Access(Access),
    Fill(Fill),
    Commit(Access, u32),
    Drain(AfterDrain),
}

impl Score7 {
    fn cache(&mut self, target: Target) -> &mut Cache {
        if matches!(
            target,
            Target::Fetch
                | Target::Prefetch {
                    instruction: true,
                    ..
                }
        ) {
            &mut self.instruction
        } else {
            &mut self.data
        }
    }

    fn bus_error(&mut self, request: Request, posted: Option<Site>) -> Boundary {
        let cause = if request.kind == Kind::Fetch {
            Cause::FetchBus
        } else {
            Cause::DataBus
        };
        self.fault(cause, Some(request), posted)
    }

    pub(super) fn drain(&mut self, bus: &mut impl Bus) -> Option<Boundary> {
        let Some(posted) = self.writes.queue[0] else {
            match self.phase {
                Phase::Drain(AfterDrain::Toggle) => self.regs.cr[4] ^= 1,
                Phase::Drain(AfterDrain::Sleep) => self.sleeping = true,
                _ => {}
            }
            return Some(self.advance());
        };
        match bus.transfer(posted.request) {
            Reply::Wait => {}
            Reply::Ready(_) => self.writes.pop(),
            Reply::Error => {
                self.writes.pop();
                return Some(self.bus_error(posted.request, Some(posted.site)));
            }
        }
        None
    }

    pub(super) fn access(&mut self, bus: &mut impl Bus, access: Access) -> Option<Boundary> {
        let req = access.request;
        if req.mask == 0 {
            self.phase = Phase::Commit(access, 0);
            return None;
        }
        if req.address & access.alignment != 0 || self.regs.protected(req.address) {
            self.regs.cr[6] = req.address;
            return Some(self.raise(if req.kind == Kind::Store {
                Cause::StoreAddress
            } else {
                Cause::LoadAddress
            }));
        }
        if matches!(access.target, Target::Prefetch { .. }) && !req.cached() {
            return Some(self.advance());
        }
        if let Target::Atomic(dst) = access.target {
            if req.kind == Kind::Store && !self.atomic {
                self.regs.gpr[dst] = 0;
                return Some(self.advance());
            }
        }
        let buffered = req.kind == Kind::Store
            && req.cached()
            && self.regs.cr[4] & 1 != 0
            && !matches!(access.target, Target::Atomic(_));
        // Provisional service window. Order data reads, uncached stores
        // and maintenance after posted writes. Never starve on a hot loop.
        if self.writes.len != 0
            && (self.writes.len == 4
                || self.writes.age >= 8
                || (!buffered && access.target != Target::Fetch))
        {
            return self.drain(bus);
        }
        if buffered {
            self.writes.push(req, self.site());
            self.phase = Phase::Commit(access, 0);
        } else if req.cached() && req.kind != Kind::Store {
            let set = self.cache(access.target).set(req.address);
            if !matches!(access.target, Target::Prefetch { .. }) {
                if let Some(&mut value) = set.hit(req.physical()) {
                    self.phase = Phase::Commit(access, value);
                    return None;
                }
            }
            self.phase = Phase::Fill(Fill {
                access,
                words: [0; 4],
                index: 0,
            });
        } else {
            match bus.transfer(req) {
                Reply::Wait => {}
                Reply::Ready(word) => self.phase = Phase::Commit(access, word),
                Reply::Error => return Some(self.bus_error(req, None)),
            }
        }
        None
    }

    pub(super) fn refill(&mut self, bus: &mut impl Bus, mut fill: Fill) -> Option<Boundary> {
        let req = fill.access.request;
        let beat = Request::read((req.address & !15) + 4 * fill.index, req.kind);
        match bus.transfer(beat) {
            Reply::Wait => {}
            Reply::Error => return Some(self.bus_error(beat, None)),
            Reply::Ready(word) => {
                fill.words[fill.index as usize] = word;
                fill.index += 1;
                if fill.index == 4 {
                    let lock = matches!(fill.access.target, Target::Prefetch { lock: true, .. });
                    self.cache(fill.access.target).set(req.address).install(
                        req.physical(),
                        fill.words,
                        lock,
                    );
                    let value = fill.words[(req.address as usize >> 2) & 3];
                    self.phase = Phase::Commit(fill.access, value);
                } else {
                    self.phase = Phase::Fill(fill);
                }
            }
        }
        None
    }

    pub(super) fn commit(&mut self, access: Access, word: u32) -> Option<Boundary> {
        let req = access.request;
        if req.kind == Kind::Store && req.cached() && req.mask != 0 {
            if let Some(value) = self.data.set(req.address).hit(req.physical()) {
                *value = req.merge(*value);
            }
        }
        if let Some((base, value)) = access.update {
            self.regs.gpr[base] = value;
        }
        match access.target {
            Target::Fetch => return self.execute(word),
            Target::Load { dst, bits, signed } => {
                let value = (word & req.mask) >> ((req.address & 3) * 8);
                self.regs.gpr[dst] = if signed { extend(value, bits) } else { value };
            }
            Target::Atomic(dst) => {
                self.atomic = req.kind == Kind::Load;
                self.regs.gpr[dst] = if self.atomic { word } else { 1 };
            }
            Target::LoadCombine { dst, shift } => {
                if let Some(index) = dst {
                    let tail = if shift == 0 { 0 } else { word >> (32 - shift) };
                    self.regs.gpr[index] = (self.regs.sr[1] << shift) | tail;
                }
                if req.mask != 0 {
                    self.regs.sr[1] = word;
                }
            }
            Target::StoreCombine(value) => self.regs.sr[2] = value,
            Target::Store | Target::Prefetch { .. } => {}
        }
        Some(self.advance())
    }
}
