// SPDX-License-Identifier: MPL-2.0
//! SYS §§1–5, 12. One main-bus receipt serves the TLCS and its DMA substitute.
use super::{
    Audio, CAPACITY, Config, Exec, Execution, Input, Mcu, Model, Off, Resource, Rtc, Source, Z80,
    link::Link,
    trace::{self, Tracing},
};
use crate::profile::Hooks;
use core::marker::PhantomData;
use top_bus::{
    Apply, Class, CycleKind, CycleStatus, ProbeEvent, Reservation, Size, SourceId, Transaction,
};
use top_cart::ngp::{Flash, Profile};
use top_k2ge::{Kge, Write};
use top_state::{MemBlock, MemClass, MemId, Pod};
use top_time::Time;
use top_tlcs900::{Bus, Cpu, Data, Descriptor, Grant, Kind, Offer, Request, period};

pub(super) const PATH: [u8; 4] = *b"NPBD";
/// Instance path of the cartridge flash arrays (ADR-0019 NFLA / NPFL).
pub(super) const FLASH_PATH: [u8; 4] = *b"NPFL";

pub(super) struct Memory {
    pub work: MemBlock,
    pub shared: MemBlock,
    pub video: MemBlock,
    /// The normalized array of each fitted select, keys 1 and 2.
    pub flash: [Option<MemBlock>; 2],
}

impl Memory {
    pub fn new(profile: &Profile, cart: &[u8]) -> Self {
        let images = top_cart::ngp::normalize(profile, cart);
        Self {
            flash: [0, 1].map(|select| {
                let key = u8::try_from(select).ok()? + 1;
                let id = MemId {
                    path: FLASH_PATH,
                    key,
                };
                Some(MemBlock::media_backed(id, images[select].clone()?))
            }),
            work: MemBlock::new(MemId { path: PATH, key: 1 }, MemClass::Durable, 0x3000),
            shared: MemBlock::new(MemId { path: PATH, key: 2 }, MemClass::Durable, 0x1000),
            // The raw KxGE aperture. `top-k2ge` classifies every access.
            video: {
                let mut video =
                    MemBlock::new(MemId { path: PATH, key: 3 }, MemClass::Volatile, 0x4000);
                for (offset, value) in top_k2ge::register_defaults() {
                    assert!(video.write(offset, &[value]));
                }
                video
            },
        }
    }
}

impl Memory {
    /// Complete every timed flash operation due at `at` (Flash §5).
    pub fn settle_flash(&mut self, flash: &mut Flash, profile: &Profile, at: u64) {
        for select in 0..2 {
            let Some(block) = self.flash[select].as_mut() else {
                continue;
            };
            let effect = flash.settle(profile, select, block.bytes(), at);
            if let (Some(effect), Some(chip)) = (effect, profile.chip(select)) {
                effect.apply(chip, block);
            }
        }
    }
}

/// The cartridge decode of the main bus: whatever the fixed windows leave over.
pub(super) fn cart_window(a: u32) -> bool {
    !(a < 0x100 || (0x4000..0xc000).contains(&a) || a >= 0xff_0000)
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

/// Blanking outputs change even while the MCU sleeps.
pub(super) fn pins(kge: &Kge, mcu: &mut Mcu) {
    mcu.pin(Source::Int4, kge.vint_idle());
    mcu.timer_input(0, kge.hint_idle());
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
    /// Early M1 data edge. The RAM grant remains occupied through M1 end.
    #[id(16)]
    pub(super) shared_m1_tail: Option<u64>,
    /// K1GE/K2GE timing, line latches and the partial line (replaces the
    /// raster stand-in, id 13, of epoch 3).
    #[id(17)]
    pub(super) kge: Kge,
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
            kge: Kge::new(),
            shared_m1_tail: None,
        }
    }
    /// The fitted flash select of a cartridge address.
    pub(super) fn flash_select(&self, c: &Config, a: u32) -> Option<usize> {
        let select = self.selects.select(a);
        (cart_window(a) && select < 2 && c.profile.chip(select).is_some()).then_some(select)
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn read(
        &self,
        c: &Config,
        m: &Memory,
        mcu: &Mcu,
        link: Option<&Link>,
        rtc: &Rtc,
        flash: &Flash,
        a: u32,
        at: u64,
    ) -> u8 {
        match a {
            0x3c..=0x3f | 0x5c..=0x5f => self.selects.base_mask[Selects::index(a.to_le_bytes()[0])],
            0..=0x80 => mcu.read_link(a.to_le_bytes()[0], link),
            0x90..=0x97 => rtc.read(a.to_le_bytes()[0]),
            0xb0 => self.pad,
            0xb1 => {
                let sense = link.is_none_or(|l| l.inputs.sense_high);
                (u8::from(sense) << 2) | 2 | u8::from(!self.power)
            }
            0xb2..=0xb7 => self.io[a as usize - 0xb2],
            0xbc => self.mailbox,
            0x81..=0xff => 0,
            0x4000..=0x6fff => m.work.bytes()[a as usize - 0x4000],
            0x7000..=0x7fff => m.shared.bytes()[a as usize - 0x7000],
            0x8000..=0xbfff => {
                self.kge
                    .read(c.model.kind(), m.video.bytes(), a as usize - 0x8000, at)
            }
            0xff_0000..=0xff_ffff => c.bios[a as usize & 0xffff],
            _ => {
                // A missing chip answers $00 (Flash §0 baseline). Reads
                // repeat a smaller array through the whole window.
                let Some(select) = self.flash_select(c, a) else {
                    return 0;
                };
                let array = m.flash[select].as_ref().map_or(&[][..], MemBlock::bytes);
                flash.read(&c.profile, select, array, a & (top_cart::ngp::WINDOW - 1))
            }
        }
    }
    pub(super) fn sample_main(&self, machine: &super::Machine, at: u64) -> Data {
        let mut data = Data::default();
        if let Some(Beat { req, .. }) = self.beat.filter(|b| b.end == at && !b.req.write) {
            // The flash sees the bytes of a wide read as successive strobes.
            let mut strobes = machine.flash;
            for i in 0..req.bytes {
                let a = (req.address + u32::from(i)) & 0xff_ffff;
                data.value |= u16::from(self.read(
                    &machine.config,
                    &machine.memory,
                    &machine.mcu,
                    machine.link.as_deref(),
                    &machine.rtc,
                    &strobes,
                    a,
                    at,
                )) << (8 * i);
                if let Some(select) = self.flash_select(&machine.config, a) {
                    strobes.commit_read(&machine.config.profile, select);
                }
            }
        }
        data
    }
}

pub(super) struct MainPort<'a, 'e, X: Exec, P> {
    /// Selects the [`Tracing`] policy of the pass.
    pub tracing: PhantomData<P>,
    pub exec: &'a mut Execution<'e, X>,
    pub board: &'a mut Board,
    pub memory: &'a mut Memory,
    pub mcu: &'a mut Mcu,
    pub link: Option<&'a mut Link>,
    pub rtc: &'a mut Rtc,
    pub off: &'a mut Off,
    pub flash: &'a mut Flash,
    pub profile: Profile,
    pub model: Model,
    pub instruction_address: u32,
    pub prior: Mcu,
    pub data: Data,
    pub sound: &'a mut Z80,
    pub audio: &'a mut Audio,
}

impl<X: Exec, P> MainPort<'_, '_, X, P> {
    pub(super) fn write(&mut self, a: u32, v: u8, at: u64) {
        let b = &mut *self.board;
        match a {
            0x3c..=0x3f | 0x5c..=0x5f | 0x68..=0x6c => b.selects.write(a.to_le_bytes()[0], v),
            0..=0x80 => self
                .mcu
                .write_link(a.to_le_bytes()[0], v, self.link.as_deref_mut()),
            0x90..=0x9b => {
                self.rtc.write(a.to_le_bytes()[0], v);
                // The alarm line is INT0 itself (MCU §21, U-1322).
                self.mcu.pin(Source::Int0, self.rtc.line());
            }
            0xa0..=0xa3 | 0xb8 => self.audio.main_write(a, v, at, self.exec.policy().hooks()),
            0xb2 => {
                if b.io[0] != v & 1
                    && let Some(link) = &mut self.link
                {
                    link.rts(at, v & 1 != 0);
                }
                b.io[0] = v & 1;
            }
            0xb3 => b.io[1] = v & 4,
            0xb6 => {
                b.io[4] = v;
                self.off.b6(v, at, self.instruction_address >= 0xff_0000);
            }
            0xb4 | 0xb5 | 0xb7 => b.io[a as usize - 0xb2] = v,
            0xb9 => b.gate(self.mcu, self.sound, v, at),
            0xba => b.strobe(self.sound),
            0xbc => b.mailbox = v,
            0x4000..=0x6fff => assert!(self.memory.work.write(a as usize - 0x4000, &[v])),
            0x7000..=0x7fff => assert!(self.memory.shared.write(a as usize - 0x7000, &[v])),
            0x8000..=0xbfff => self.video_write(a as usize - 0x8000, v, at),
            _ if cart_window(a) => self.cart_write(a, v, at),
            _ => {}
        }
    }
    /// One byte strobe of a cartridge command cycle.
    fn cart_write(&mut self, a: u32, v: u8, at: u64) {
        let select = self.board.selects.select(a);
        if select > 1 {
            return;
        }
        let Some(block) = self.memory.flash[select].as_mut() else {
            return;
        };
        let offset = a & (top_cart::ngp::WINDOW - 1);
        let effect = self
            .flash
            .write(&self.profile, select, block.bytes(), offset, v, at);
        if let (Some(effect), Some(chip)) = (effect, self.profile.chip(select)) {
            effect.apply(chip, block);
        }
    }
    /// The side effects of a read strobe on the cartridge.
    pub(super) fn cart_read(&mut self, a: u32) {
        let select = self.board.selects.select(a);
        if select < 2 {
            self.flash.commit_read(&self.profile, select);
        }
    }
    /// One byte of the `$8000` aperture. MODE needs the privileged beat.
    fn video_write(&mut self, off: usize, v: u8, at: u64) {
        if off == 0x7e2 && !self.board.beat.is_some_and(|beat| beat.mode_write) {
            return;
        }
        self.hle_video_write(off, v, at);
    }
    /// Privileged BIOS video write (bypasses the game-PC check on MODE `$87E2`).
    pub(super) fn hle_video_write(&mut self, off: usize, v: u8, at: u64) {
        let kind = self.model.kind();
        match self
            .board
            .kge
            .write(kind, self.memory.video.bytes(), off, v, at)
        {
            Write::Ignore => {}
            Write::Store(at, byte) => assert!(self.memory.video.write(at, &[byte])),
            Write::Control => pins(&self.board.kge, self.mcu),
            Write::Reset => {
                for (at, byte) in top_k2ge::register_defaults() {
                    assert!(self.memory.video.write(at, &[byte]));
                }
                pins(&self.board.kge, self.mcu);
            }
        }
    }
    /// Side-effect-free bus read for HLE BIOS routines (e.g. `VECT_FLASHWRITE`,
    /// `VECT_COMCREATEBUFDATA`).
    pub(super) fn hle_read_byte(&self, config: &Config, a: u32, at: u64) -> u8 {
        self.board.read(
            config,
            self.memory,
            self.mcu,
            self.link.as_deref(),
            self.rtc,
            self.flash,
            a & 0xff_ffff,
            at,
        )
    }
    /// Bus write for HLE BIOS routines writing into guest memory (e.g.
    /// `VECT_RTCGET`, `VECT_COMGETBUFDATA`). Writes outside work RAM
    /// (`$4000–$6FFF`), shared RAM (`$7000–$7FFF`), and `KxGE` video
    /// (`$8000–$BFFF`) — such as ROM or unmapped guest pointers — are
    /// deliberately ignored.
    pub(super) fn hle_write_byte(&mut self, a: u32, v: u8, at: u64) {
        match a & 0xff_ffff {
            0x4000..=0x6fff => assert!(self.memory.work.write(a as usize - 0x4000, &[v])),
            0x7000..=0x7fff => assert!(self.memory.shared.write(a as usize - 0x7000, &[v])),
            0x8000..=0xbfff => self.hle_video_write(a as usize - 0x8000, v, at),
            _ => {}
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
                if reg == 0x50
                    && let Some(link) = &mut self.link
                {
                    link.wire.unread = false;
                }
                self.mcu.commit_read(reg);
            } else if cart_window(addr) {
                self.cart_read(addr);
            }
        }
        self.board.beat = None;
        if X::OBSERVED && matches!(r.kind, Kind::Data | Kind::Stack) {
            trace::probe(
                self.exec,
                &ProbeEvent::After {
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
                },
            );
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
impl<'a, 'e, X: Exec, P: Tracing<X>> super::mcu::MainBus for MainPort<'a, 'e, X, P> {
    fn mcu(&mut self) -> &mut Mcu {
        self.mcu
    }
    fn dma_hooks(&self) -> impl Hooks + use<'a, 'e, X, P> {
        self.exec.policy().hooks()
    }
}
impl<X: Exec, P: Tracing<X>> Bus for MainPort<'_, '_, X, P> {
    const TRACE_INSTRUCTIONS: bool = P::BYTES || X::OBSERVED;
    const TRACE_ITERATIONS: bool = P::ITERATIONS;

    fn iteration(&mut self, at: u64, pc: u32, registers: &top_tlcs900::Registers) {
        if !P::wants_iterations(self.exec.policy_mut()) {
            return;
        }
        P::iteration(
            self.exec.policy_mut(),
            super::InstructionIteration {
                at: Time::ngp(at),
                pc,
                registers,
            },
        );
        // Stamped like an instruction start: the cut one edge on holds the completed element
        // and none of the next one's work.
        if X::OBSERVED {
            trace::probe(
                self.exec,
                &ProbeEvent::Insn {
                    master: 0,
                    pc,
                    at: at + 1,
                },
            );
        }
    }

    fn instruction_byte(
        &mut self,
        at: u64,
        pc: u32,
        offset: u8,
        byte: u8,
        registers: &top_tlcs900::Registers,
    ) {
        if P::BYTES {
            P::instruction_byte(
                self.exec.policy_mut(),
                super::InstructionByte {
                    at: Time::ngp(at),
                    pc,
                    offset,
                    byte,
                    registers,
                },
            );
        }
        // The previous instruction retires on the same edge that decode takes this
        // instruction's first byte, ahead of it. The site is stamped one edge later so the
        // exclusive cut at it holds that retirement and not yet any of this instruction's work.
        if X::OBSERVED && offset == 0 {
            trace::probe(
                self.exec,
                &ProbeEvent::Insn {
                    master: 0,
                    pc,
                    at: at + 1,
                },
            );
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
