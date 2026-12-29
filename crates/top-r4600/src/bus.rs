// SPDX-License-Identifier: MPL-2.0
//! `SysAD` transactions. Lane zero is the lowest byte address, regardless
//! of CPU byte order. The CPU swaps guest values at the cache boundary.
use crate::Cpu;
use top_state::Pod;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reset {
    ColdReset,
    SoftReset,
    Nmi,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Pins {
    /// Bits 0 through 5 drive IP2 through IP7 respectively.
    pub interrupts: u8,
    /// A pulse sampled on this processor clock.
    pub reset: Option<Reset>,
}

pub(crate) const FETCH: u8 = 1;
pub(crate) const LOAD: u8 = 2;
pub(crate) const STORE: u8 = 3;
pub(crate) const I_FILL: u8 = 4;
pub(crate) const D_FILL: u8 = 5;
pub(crate) const WRITEBACK: u8 = 6;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Request {
    #[id(1)]
    pub address: u64,
    /// 1, 2, 4 or 8 bytes, aligned to the transfer size.
    #[id(2)]
    pub width: u8,
    /// One bit per enabled byte relative to address.
    #[id(3)]
    pub mask: u8,
    #[id(4)]
    pub data: u64,
    #[id(5)]
    pub beat: u8,
    #[id(6)]
    pub(crate) kind: u8,
}
impl Request {
    pub(crate) const IDLE: Self = Self {
        address: 0,
        width: 0,
        mask: 0,
        data: 0,
        beat: 0,
        kind: 0,
    };
    #[must_use]
    pub fn is_write(self) -> bool {
        matches!(self.kind, STORE | WRITEBACK)
    }
    #[must_use]
    pub fn is_fetch(self) -> bool {
        matches!(self.kind, FETCH | I_FILL)
    }
    #[must_use]
    pub fn is_burst(self) -> bool {
        self.kind >= I_FILL
    }
    fn valid(self) -> bool {
        if self.kind == 0 {
            return self == Self::IDLE;
        }
        self.kind <= WRITEBACK
            && matches!(self.width, 1 | 2 | 4 | 8)
            && self.address < 1 << 36
            && self.address & u64::from(self.width - 1) == 0
            && self.mask != 0
            && u16::from(self.mask) < 1 << self.width
            && if self.is_burst() {
                self.beat < 4 && self.width == 8 && self.mask == 255
            } else {
                self.beat == 0
            }
    }
}

/// A board can delay acceptance and completion independently. Only the
/// completion hooks may commit externally visible reads and writes.
pub trait R4600Bus {
    fn pins(&self) -> Pins {
        Pins::default()
    }
    fn accept(&mut self, _request: Request) -> bool {
        true
    }
    fn valid(&mut self, _request: Request) -> bool {
        true
    }
    /// Return bytes packed at bits 7:0, 15:8, ... in address order.
    fn read(&mut self, request: Request) -> u64;
    /// Commit only enabled lanes, including on partial word stores.
    fn write(&mut self, request: Request);
    fn fill(&mut self, request: Request) -> u64 {
        self.read(request)
    }
    fn writeback(&mut self, request: Request) {
        self.write(request);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Port {
    #[id(1)]
    pub req: Request,
    #[id(2)]
    accepted: bool,
    #[id(3)]
    pub result: Option<u64>,
    #[id(4)]
    pub slot: u16,
    #[id(5)]
    buffer: [u64; 4],
    #[id(6)]
    pub explicit_fill: bool,
}
impl Port {
    pub const EMPTY: Self = Self {
        req: Request::IDLE,
        accepted: false,
        result: None,
        slot: 0,
        buffer: [0; 4],
        explicit_fill: false,
    };
    pub fn idle(&self) -> bool {
        self.req.kind == 0
    }
    pub fn valid(&self) -> bool {
        self.req.valid()
            && self.slot < 512
            && (!self.accepted || !self.idle())
            && (self.result.is_none() || self.idle())
    }
    pub fn flush(&mut self, address: u64, data: [u64; 4]) {
        self.buffer = data;
        self.req = Request {
            address,
            width: 8,
            mask: 255,
            data: data[0],
            beat: 0,
            kind: WRITEBACK,
        };
    }
    pub fn fill(&mut self, slot: usize, pa: u64, kind: u8) {
        self.slot = slot as u16;
        self.req = Request {
            address: pa & !7,
            width: 8,
            mask: 255,
            data: 0,
            beat: 0,
            kind,
        };
    }
}

impl Cpu {
    pub(crate) fn service(&mut self, bus: &mut impl R4600Bus) {
        let p = &mut self.port;
        let req = p.req;
        if p.idle() {
            return;
        }
        if !p.accepted {
            p.accepted = bus.accept(req);
            if !p.accepted {
                return;
            }
        }
        if !bus.valid(req) {
            return;
        }
        p.accepted = false;
        match req.kind {
            FETCH | LOAD => p.result = Some(bus.read(req)),
            STORE => bus.write(req),
            WRITEBACK => bus.writeback(req),
            _ => {
                let cache = if req.kind == I_FILL {
                    &mut self.icache
                } else {
                    &mut self.dcache
                };
                cache.receive(usize::from(p.slot), req.address, bus.fill(req));
            }
        }
        if req.is_burst() && req.beat < 3 {
            p.req.beat += 1;
            p.req.address = (req.address & !31) | ((req.address + 8) & 31);
            if req.kind == WRITEBACK {
                p.req.data = p.buffer[usize::from(p.req.beat)];
            }
        } else {
            p.req = Request::IDLE;
        }
    }
}
