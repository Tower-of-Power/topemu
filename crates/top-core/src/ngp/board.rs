// SPDX-License-Identifier: MPL-2.0
//! SYS §§1–5, 12. One main-bus receipt serves the TLCS and its DMA substitute.
use super::{
    CAPACITY, Config, Exec, Execution, Grid, Input, Mcu, Model, Resource, Rtc, Source, Z80,
};
use top_bus::{
    Apply, Class, CycleKind, CycleStatus, ProbeEvent, Reservation, Size, SourceId, Transaction,
};
use top_state::{MemBlock, MemClass, MemId, Pod};
use top_time::Time;
use top_tlcs900::{Bus, Cpu, Data, Descriptor, Grant, Kind, Offer, Request, period};

pub(super) const PATH: [u8; 4] = *b"NPBD";
pub(super) struct Memory {
    pub work: MemBlock,
    pub shared: MemBlock,
    pub video: MemBlock,
}

impl Memory {
    pub fn new() -> Self {
        Self {
            work: MemBlock::new(MemId { path: PATH, key: 1 }, MemClass::Durable, 0x3000),
            shared: MemBlock::new(MemId { path: PATH, key: 2 }, MemClass::Durable, 0x1000),
            // Temporary raw KxGE aperture until K2GE1 owns the individual arrays.
            video: MemBlock::new(MemId { path: PATH, key: 3 }, MemClass::Volatile, 0x4000),
        }
    }
}

#[derive(Clone, Copy, Pod, Default)]
pub(super) struct Change {
    #[id(1)]
    pub at: u64,
    #[id(2)]
    kind: u8,
    #[id(3)]
    data: u8,
}
impl Change {
    pub fn new(at: u64, input: Input) -> Self {
        let (kind, data) = match input {
            Input::Pad(bits) => (0, bits),
            Input::Power(down) => (1, u8::from(down)),
            Input::Reset => (2, 0),
        };
        Self { at, kind, data }
    }
    pub fn input(self) -> Input {
        match self.kind {
            0 => Input::Pad(self.data),
            1 => Input::Power(self.data != 0),
            _ => Input::Reset,
        }
    }
    pub fn valid(self) -> bool {
        self.at != u64::MAX && matches!((self.kind, self.data), (0, 0..=127) | (1, 0..=1) | (2, 0))
    }
}

#[derive(Clone, Copy, Pod)]
pub(super) struct Selects {
    #[id(1)]
    base_mask: [u8; 8],
    #[id(2)]
    control: [u8; 5],
}
impl Selects {
    pub fn new() -> Self {
        Self {
            base_mask: [0xff; 8],
            control: [0, 0, 0x10, 0, 0],
        }
    }
    // TMP95C061 table 3.6(4), p.57 (MCU reference 1, official).
    // MAMR0 groups A9..14, MAMR1 A9..15. CS2/3 mask A15..22.
    fn matches(self, i: usize, a: u32) -> bool {
        let c = self.control[i];
        if c & 16 == 0 {
            return false;
        }
        if i == 2 && c & 8 == 0 {
            return a >= 0x80;
        }
        let mask = u32::from(self.base_mask[i * 2 + 1]);
        let ignored = match i {
            0 | 1 => {
                let high = if i == 0 { 13 } else { 14 };
                let group = if i == 0 { 0x7e00 } else { 0xfe00 };
                ((mask & !3) << high) | (mask & 1) << 8 | if mask & 2 != 0 { group } else { 0 }
            }
            _ => (mask << 15) | 0x7fff,
        };
        ((u32::from(self.base_mask[i * 2]) << 16) ^ a) & !ignored & 0xff_ff00 == 0
    }
    pub fn select(self, a: u32) -> usize {
        (0..4).find(|&i| self.matches(i, a)).unwrap_or(4)
    }
    pub fn descriptor(self, a: u32) -> Descriptor {
        match a & 0xff_ffff {
            0..=0xff => Descriptor::NARROW,
            0x4000..=0x6fff | 0x8000..=0xbfff | 0xff_0000..=0xff_ffff => {
                Descriptor::external(true, 3)
            }
            // No programmed waits. An existing Z80 grant can hold this beat.
            0x7000..=0x7fff => Descriptor {
                wide: true,
                waits: 0,
                external: true,
            },
            address => {
                let c = self.control[self.select(address)];
                Descriptor::external(c & 4 == 0, c & 3)
            }
        }
    }
    fn index(a: u8) -> usize {
        usize::from((a & 3) | ((a >> 4) & 4))
    }
    pub fn write(&mut self, a: u8, v: u8) {
        match a {
            0x3c..=0x3f | 0x5c..=0x5f => self.base_mask[Self::index(a)] = v,
            0x68..=0x6c => self.control[usize::from(a - 0x68)] = v,
            _ => {}
        }
    }
}

/// Timing stand-in for K2GE1. Blanking outputs change even while the MCU sleeps.
#[derive(Clone, Copy, Pod)]
pub(super) struct Raster {
    #[id(1)]
    pub next: u64,
    #[id(2)]
    pub line: u8,
    #[id(3)]
    pub terminal: u8,
    #[id(4)]
    control: u8,
    #[id(5)]
    horizontal: bool,
    #[id(6)]
    drawing_end: bool,
}
impl Raster {
    pub(super) fn valid_at(self, cut: u64) -> bool {
        if self.control & 0x3f != 0 || self.terminal < 152 {
            return false;
        }
        let limit = match (self.line, self.drawing_end, self.horizontal) {
            (0..=150, true, false) => 960,
            (0..=150, false, true) => 70,
            // The terminal flag was sampled on line entry. A write to
            // $8006 can change the terminal byte before the next line.
            (151, false, false) | (152.., false, _) => Grid::LINE,
            _ => return false,
        };
        self.next >= cut && self.next - cut < limit
    }
    fn pins(self, mcu: &mut Mcu) {
        mcu.pin(Source::Int4, self.line < 152 || self.control & 128 == 0);
        mcu.timer_input(0, !self.horizontal || self.control & 64 == 0);
    }
    pub fn advance(&mut self, mcu: &mut Mcu, at: u64) {
        if self.drawing_end {
            self.horizontal = true;
            self.drawing_end = false;
            self.next = at.saturating_add(70);
        } else {
            self.line = if self.line >= self.terminal {
                0
            } else {
                self.line + 1
            };
            self.horizontal = self.line == self.terminal;
            self.drawing_end = self.line <= 150;
            self.next = at.saturating_add(if self.drawing_end { 960 } else { Grid::LINE });
        }
        self.pins(mcu);
    }
}

#[derive(Clone, Copy, Pod)]
pub(super) struct Beat {
    #[id(1)]
    pub req: Request,
    #[id(2)]
    pub end: u64,
    #[id(3)]
    pub abandoned: bool,
    #[id(4)]
    pub mode_write: bool,
}

#[derive(Clone, Copy, Pod)]
pub struct Board {
    #[id(1)]
    pub(super) selects: Selects,
    #[id(2)]
    pub(super) events: [Option<Change>; CAPACITY],
    #[id(3)]
    pub(super) pad: u8,
    #[id(4)]
    pub(super) power: bool,
    #[id(5)]
    pub(super) io: [u8; 6],
    #[id(6)]
    pub(super) mailbox: u8,
    #[id(7)]
    pub(super) enabled: bool,
    #[id(8)]
    pub(super) nmi: u64,
    #[id(9)]
    pub(super) beat: Option<Beat>,
    #[id(10)]
    pub(super) sound: Transaction,
    #[id(11)]
    pub(super) retry: u64,
    #[id(12)]
    pub(super) shared_until: u64,
    #[id(13)]
    pub(super) raster: Raster,
    #[id(14)]
    pub(super) audio: [u8; 4],
    #[id(15)]
    pub(super) psg: bool,
    /// Early M1 data edge. The RAM grant remains occupied through M1 end.
    #[id(16)]
    pub(super) shared_m1_tail: Option<u64>,
}

impl Board {
    // U-1327. Preserve the request and its original start while an older
    // Z80 grant owns RAM. Retry on the first eligible local state edge.
    pub(super) fn grant(&self, req: Request) -> u64 {
        if !(0x7000..0x8000).contains(&req.address) {
            return req.start;
        }
        let stride = period(req.gear);
        let delay = self.shared_until.saturating_sub(req.start).div_ceil(stride);
        req.start.saturating_add(delay.saturating_mul(stride))
    }
    pub(super) fn main_deadline(&self, mcu: &Mcu, cpu: &Cpu) -> Option<u64> {
        if let Some(req) = mcu.starting().or_else(|| cpu.starting()) {
            return Some(self.grant(req));
        }
        mcu.dma_deadline().or_else(|| cpu.next_phase())
    }
    pub(super) fn new() -> Self {
        Self {
            selects: Selects::new(),
            events: [None; CAPACITY],
            pad: 0,
            power: false,
            io: [0; 6],
            mailbox: 0,
            enabled: false,
            nmi: 0,
            beat: None,
            sound: Transaction::default(),
            retry: 0,
            shared_until: 0,
            raster: Raster {
                next: 0,
                line: 151,
                terminal: 198,
                control: 0,
                horizontal: false,
                drawing_end: false,
            },
            audio: [0; 4],
            psg: false,
            shared_m1_tail: None,
        }
    }
    pub(super) fn read(&self, c: &Config, m: &Memory, mcu: &Mcu, rtc: &Rtc, a: u32) -> u8 {
        match a {
            0x3c..=0x3f | 0x5c..=0x5f => self.selects.base_mask[Selects::index(a.to_le_bytes()[0])],
            0..=0x80 => mcu.read(a.to_le_bytes()[0]),
            0x90..=0x97 => rtc.read(a.to_le_bytes()[0]),
            0xb0 => self.pad,
            0xb1 => 6 | u8::from(!self.power),
            0xb2..=0xb7 => self.io[a as usize - 0xb2],
            0xbc => self.mailbox,
            0x81..=0xff => 0,
            0x4000..=0x6fff => m.work.bytes()[a as usize - 0x4000],
            0x7000..=0x7fff => m.shared.bytes()[a as usize - 0x7000],
            0x8000 => self.raster.control,
            0x8006 => self.raster.terminal,
            0x8009 => self.raster.line,
            0x8010 => u8::from(self.raster.line >= 152) << 6,
            0x8001..=0x8005 | 0x8007..=0x8008 | 0x800a..=0x800f | 0x8011..=0xbfff => {
                m.video.bytes()[a as usize - 0x8000]
            }
            0xff_0000..=0xff_ffff => c.bios[a as usize & 0xffff],
            _ => {
                let chip = self.selects.select(a);
                let len = c.cart.len().min(0x20_0000);
                if chip > 1 || chip * 0x20_0000 >= c.cart.len() {
                    return 0;
                }
                c.cart[chip * 0x20_0000 + (a as usize % len)]
            }
        }
    }
    pub(super) fn sample_main(
        &self,
        c: &Config,
        m: &Memory,
        mcu: &Mcu,
        rtc: &Rtc,
        at: u64,
    ) -> Data {
        let mut data = Data::default();
        if let Some(Beat { req, .. }) = self.beat.filter(|b| b.end == at && !b.req.write) {
            for i in 0..req.bytes {
                data.value |=
                    u16::from(self.read(c, m, mcu, rtc, (req.address + u32::from(i)) & 0xff_ffff))
                        << (8 * i);
            }
        }
        data
    }
}

pub(super) struct MainPort<'a, 'e, X: Exec> {
    pub exec: &'a mut Execution<'e, X>,
    pub board: &'a mut Board,
    pub memory: &'a mut Memory,
    pub mcu: &'a mut Mcu,
    pub rtc: &'a mut Rtc,
    pub model: Model,
    pub instruction_address: u32,
    pub prior: Mcu,
    pub data: Data,
    pub sound: &'a mut Z80,
}

impl<X: Exec> MainPort<'_, '_, X> {
    pub(super) fn write(&mut self, a: u32, v: u8, at: u64) {
        let b = &mut *self.board;
        match a {
            0x3c..=0x3f | 0x5c..=0x5f | 0x68..=0x6c => b.selects.write(a.to_le_bytes()[0], v),
            0..=0x80 => self.mcu.write(a.to_le_bytes()[0], v),
            0x90..=0x97 => self.rtc.write(a.to_le_bytes()[0], v),
            0xa0..=0xa3 => b.audio[a as usize - 0xa0] = v,
            0xb2 => b.io[0] = v & 1,
            0xb3 => b.io[1] = v & 4,
            0xb4..=0xb7 => b.io[a as usize - 0xb2] = v,
            0xb8 if matches!(v, 0x55 | 0xaa) => b.psg = v == 0x55,
            0xb9 => b.gate(self.mcu, self.sound, v, at),
            0xba => b.strobe(self.sound),
            0xbc => b.mailbox = v,
            0x4000..=0x6fff => assert!(self.memory.work.write(a as usize - 0x4000, &[v])),
            0x7000..=0x7fff => assert!(self.memory.shared.write(a as usize - 0x7000, &[v])),
            0x8000 => {
                b.raster.control = v & 0xc0;
                b.raster.pins(self.mcu);
            }
            0x8006 => b.raster.terminal = v.max(152),
            0x87e2 => {
                if b.beat.is_some_and(|beat| beat.mode_write) {
                    assert!(self.memory.video.write(0x7e2, &[v & 0x80]));
                }
            }
            0x8001..=0x8005 | 0x8007 | 0x800a..=0x800f | 0x8011..=0x87e1 | 0x87e3..=0xbfff => {
                assert!(self.memory.video.write(a as usize - 0x8000, &[v]));
            }
            _ => {} // ROM, unconnected space and read-only flash until CART1.
        }
    }
    pub fn commit_abandoned(&mut self, at: u64) {
        if let Some(beat) = self.board.beat.filter(|b| b.abandoned && b.end == at) {
            self.commit(beat.req, at);
        }
    }
    fn commit(&mut self, r: Request, end: u64) {
        for i in 0..r.bytes {
            let addr = (r.address + u32::from(i)) & 0xff_ffff;
            if r.write {
                self.write(addr, r.value.to_le_bytes()[usize::from(i)], end);
            } else if let Ok(reg) = u8::try_from(addr) {
                self.mcu.commit_read(reg);
            }
        }
        self.board.beat = None;
        if X::OBSERVED && matches!(r.kind, Kind::Data | Kind::Stack) {
            self.exec.probe(&ProbeEvent::After {
                master: 0,
                addr: r.address & 0xff_ffff,
                size: match r.bytes {
                    1 => Size::Byte,
                    2 => Size::Word,
                    _ => Size::Long,
                },
                // A micro-DMA transfer has no originating instruction.
                pc: (!self.mcu.dma_active()).then_some(self.instruction_address),
                data: if r.write {
                    r.value.into()
                } else {
                    self.data.value.into()
                },
                kind: if r.write {
                    CycleKind::Write
                } else {
                    CycleKind::Read
                },
                at: end,
            });
        }
        self.exec.apply(
            Resource::Main as u16,
            &Apply {
                source: SourceId::Master(0),
                class: if r.write {
                    Class::Change
                } else {
                    Class::Sample
                },
                at: Time::ngp(end),
                order: 0,
                addr: r.address,
                written: r.value.into(),
                sampled: self.data.value.into(),
                status: CycleStatus::Ok,
            },
        );
    }
}
impl<X: Exec> super::mcu::MainBus for MainPort<'_, '_, X> {
    fn mcu(&mut self) -> &mut Mcu {
        self.mcu
    }
}
impl<X: Exec> Bus for MainPort<'_, '_, X> {
    const TRACE_INSTRUCTIONS: bool = X::NGP_TRACE || X::OBSERVED;

    fn instruction_byte(
        &mut self,
        at: u64,
        pc: u32,
        offset: u8,
        byte: u8,
        registers: &top_tlcs900::Registers,
    ) {
        if X::NGP_TRACE {
            self.exec.exec.ngp_instruction_byte(super::InstructionByte {
                at: Time::ngp(at),
                pc,
                offset,
                byte,
                registers,
            });
        }
        // The previous instruction retires on the same edge that decode takes this
        // instruction's first byte, ahead of it. The site is stamped one edge later so the
        // exclusive cut at it holds that retirement and not yet any of this instruction's work.
        if X::OBSERVED && offset == 0 {
            self.exec.probe(&ProbeEvent::Insn {
                master: 0,
                pc,
                at: at + 1,
            });
        }
    }

    fn descriptor(&self, a: u32) -> Descriptor {
        self.board.selects.descriptor(a)
    }
    fn start(&mut self, req: Request, limit: u64) -> Grant {
        let grant = self.board.grant(req);
        if grant >= limit {
            return Grant::Posted;
        }
        let end = grant.saturating_add(period(req.gear) * u64::from(req.states));
        self.board.beat = Some(Beat {
            req,
            end,
            abandoned: false,
            mode_write: req.write
                && req.address == 0x87e2
                && self.model == Model::Ngpc
                && !self.mcu.dma_active()
                && self.instruction_address >= 0xff_0000,
        });
        self.exec.reserve(
            Resource::Main as u16,
            &Reservation {
                master: 0,
                // Observation IDs wrap independently of the 64-bit main receipt.
                #[allow(clippy::cast_possible_truncation)]
                seq: req.sequence as u32,
                grant: Time::ngp(grant),
                end: Some(Time::ngp(end)),
            },
        );
        Grant::Granted { end }
    }
    fn finish(&mut self, r: Request, end: u64, _: u64) -> Option<Data> {
        debug_assert!(self.board.beat.is_some_and(|b| b.req == r && b.end == end));
        self.commit(r, end);
        Some(self.data)
    }
    fn sample(&mut self, _: u64) -> Offer {
        self.mcu.sample_before(self.prior)
    }
    fn int0_wake(&self, _: u64) -> bool {
        self.prior.int0_wake()
    }
    fn gated_halt(&self) -> bool {
        self.mcu.gated_halt()
    }
    fn acknowledge(&mut self, offer: Offer, _: u64) -> u8 {
        self.mcu.acknowledge(offer)
    }
}

impl Default for Beat {
    fn default() -> Self {
        Self {
            req: Request::IDLE,
            end: 0,
            abandoned: false,
            mode_write: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raster_cut_rejects_inconsistent_phase() {
        let mut raster = Raster {
            next: 960,
            line: 42,
            terminal: 198,
            control: 0xc0,
            horizontal: false,
            drawing_end: true,
        };
        assert!(raster.valid_at(1));
        assert!(
            !Raster {
                control: 0xc1,
                ..raster
            }
            .valid_at(1)
        );
        assert!(
            !Raster {
                horizontal: true,
                ..raster
            }
            .valid_at(1)
        );
        assert!(
            !Raster {
                line: 151,
                ..raster
            }
            .valid_at(1)
        );

        raster.drawing_end = false;
        raster.horizontal = true;
        assert!(raster.valid_at(891));
        assert!(!raster.valid_at(890));
        assert!(
            !Raster {
                horizontal: false,
                ..raster
            }
            .valid_at(891)
        );
        // A terminal write during blanking does not refresh the output latch.
        assert!(
            Raster {
                line: 198,
                terminal: 152,
                ..raster
            }
            .valid_at(1)
        );
    }
}
