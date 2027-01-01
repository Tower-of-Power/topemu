// SPDX-License-Identifier: MPL-2.0
//! Physical strobes, mirrors and Z80 receipts. See crate notes 1–3,
//! docs/research/system32/README.md:76-153,455-495 and
//! crates/top-z80/src/engine.rs:16-32,345-352. Each Z80 transaction
//! remains pending until its data edge, including across a bank change.

use crate::{Event, Hardware};
use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, RecordPhase,
    SampleAt, Stop, Timing, Transaction,
};
use top_time::DomainId;
use top_v60::{Kind, Reply, Step, V60};
use top_z80::{Z80, Z80Inputs};

impl Hardware {
    pub fn vector(&self) -> Option<u8> {
        let eligible = self.irq[7] & !self.irq[6] & 31;
        (eligible != 0).then(|| self.irq[eligible.trailing_zeros() as usize])
    }

    fn controller(&mut self, port: usize, value: u8) {
        match port {
            7 => self.irq[7] &= value,
            8..=11 => {
                self.irq[port] = value;
                let pair = port & !1;
                self.clock.reload(
                    (port - 8) / 2,
                    u16::from_le_bytes([self.irq[pair], self.irq[pair + 1]]),
                );
            }
            12..=15 => self.sound.regs.signal(1, true),
            _ => self.irq[port] = value,
        }
    }

    // Bits 23..20 select the aperture. Mask off its unconnected
    // address lines within that aperture on both reads and writes.
    pub fn read(&mut self, addr: usize) -> u8 {
        match addr >> 20 {
            0 | 1 => self.rom.program[addr],
            2 => self.work.bytes()[addr & 0xffff],
            3 => self.video.ram.bytes()[addr & 0x1_ffff],
            4 => self.video.list.bytes()[addr & 0x1_ffff],
            5 if addr & 1 == 0 => self.video.control.read((addr >> 1) & 7),
            6 if addr & 0x1_0000 == 0 => self.video.colour(addr & 0xffff),
            6 => self.video.control.mixer[addr & 127],
            7 => self.shared.bytes()[addr & 0x1fff],
            12 if addr & 1 == 0 => self.io.read(self.cabinet, self.config.dips, addr & 127),
            15 => self.rom.program[addr & 0xf_ffff],
            _ => 0xff,
        }
    }

    /// Whether a byte changes what the beam draws from here on.
    fn redraws(&self, addr: usize, value: u8) -> bool {
        match addr >> 20 {
            3 => self.video.ram.bytes()[addr & 0x1_ffff] != value,
            // Shared colour control can send the byte to both halves.
            6 if addr & 0x1_0000 == 0 => [0, 0x4000]
                .iter()
                .any(|half| self.video.colour((addr & 0xffff) ^ half) != value),
            6 => self.video.control.mixer[addr & 127] != value,
            12 => addr & 1 == 0,
            _ => false,
        }
    }

    pub fn write(&mut self, addr: usize, value: u8) {
        if self.redraws(addr, value) {
            self.scan();
        }
        match addr >> 20 {
            2 => assert!(self.work.set(addr & 0xffff, value)),
            3 => assert!(self.video.ram.set(addr & 0x1_ffff, value)),
            4 => assert!(self.video.list.set(addr & 0x1_ffff, value)),
            5 if addr & 1 == 0 => self.video.control.ports[(addr >> 1) & 7] = value,
            6 if addr & 0x1_0000 == 0 => self.video.write_colour(addr & 0xffff, value),
            6 => self.video.control.mixer[addr & 127] = value,
            7 => assert!(self.shared.set(addr & 0x1fff, value)),
            12 if addr & 1 == 0 => {
                self.io
                    .write(self.cabinet, addr & 127, value, self.clock.tick);
                self.sound.regs.reset_line(
                    !self.io.pins.released(),
                    self.clock.tick.saturating_sub(1) / 4,
                );
            }
            13 if addr & 0x8_0000 == 0 => self.controller(addr & 15, value),
            _ => {}
        }
    }

    pub fn main_edge(&mut self, cpu: &mut V60, emit: &mut impl FnMut(Event)) {
        cpu.set_int(self.vector().is_some());
        let mut port = Main {
            hw: self,
            result: None,
        };
        let step = cpu.step(&mut port);
        if let Some(event) = port.result {
            emit(event);
            if let Step::Unsupported { opcode, format } = step {
                emit(Event::Unsupported { opcode, format });
            }
        }
    }

    pub fn sound_edge(&mut self, cpu: &mut Z80, emit: &mut impl FnMut(Event)) {
        let now = self.clock.tick.saturating_sub(1) / 4;
        if self.sound.regs.bus.pending_effect() == Some(now) {
            let req = *self.sound.regs.bus.req();
            let [lo, hi, ..] = req.addr.to_le_bytes();
            let address = u16::from_le_bytes([lo, hi]);
            let data = self.sound.access(
                &self.rom,
                &mut self.shared,
                &mut self.irq[7],
                req.kind,
                address,
                req.data.to_le_bytes()[0],
            );
            let bus = &mut self.sound.regs.bus;
            bus.mark_sample_taken();
            assert!(bus.apply_effect(u32::from(data), CycleStatus::Ok));
            emit(Event::Sound(req.kind, address, data));
        }
        if cpu.now() > now {
            return;
        }
        let mut pins = Z80Inputs {
            reset: self.sound.regs.reset,
            ..Z80Inputs::default()
        };
        pins.int.level = u8::from(self.sound.regs.vector().is_some());
        let until = now + 1;
        let mut port = Local {
            receipt: &mut self.sound.regs.bus,
            until,
        };
        if cpu.run(
            &mut port,
            &pins,
            Limit {
                until,
                steps: u32::MAX,
            },
        ) == Stop::Dormant
        {
            cpu.skip_to(until);
        }
    }
}

struct Main<'a> {
    hw: &'a mut Hardware,
    result: Option<Event>,
}

impl top_v60::Bus for Main<'_> {
    fn cycle(&mut self, req: top_v60::Cycle) -> Reply {
        let mut data = req.data.to_le_bytes();
        match req.kind {
            Kind::Acknowledge => data[0] = self.hw.vector().unwrap_or(0xff),
            Kind::IoRead => data.fill(0xff),
            Kind::IoWrite => {}
            kind => {
                for (lane, byte) in data.iter_mut().enumerate() {
                    if req.enables & (1 << lane) == 0 {
                        continue;
                    }
                    let addr = (req.address as usize + lane) & 0xff_ffff;
                    if kind == Kind::Write {
                        self.hw.write(addr, *byte);
                    } else {
                        *byte = self.hw.read(addr);
                    }
                }
            }
        }
        let value = u32::from_le_bytes(data);
        self.result = Some(Event::Main(req, value));
        Reply::Ready(value)
    }
}

fn grant(req: &CycleReq) -> (Timing, u32) {
    let (base, tail) = match req.kind {
        CycleKind::Fetch => (4, 2),
        CycleKind::Iack => (6, 2),
        CycleKind::IoRead | CycleKind::IoWrite => (4, 0),
        _ => (3, 0),
    };
    let clocks = base + u32::from(req.extra_clocks);
    let start = req.request.edge;
    let end = start.saturating_add(u64::from(clocks));
    (
        Timing {
            grant: start,
            sample: SampleAt::At(end - 1),
            effect: Some(end - tail),
            end: Some(end),
        },
        clocks,
    )
}

pub(super) fn valid(receipt: &Transaction, clock: u64) -> bool {
    if receipt.phase() == RecordPhase::Idle {
        return *receipt == Transaction::default();
    }
    let req = receipt.req();
    let (timing, cost) = grant(req);
    let mut expected = Transaction::posted(*req);
    // clock names the next unprocessed edge. The post must be in the
    // past, but an effect exactly at that edge is still pending.
    if req.master != 1
        || req.request.domain != DomainId::Arcade
        || req.request.edge >= clock
        || !expected.grant(0, timing, cost)
        || expected.pending_effect().is_none_or(|at| at < clock)
    {
        return false;
    }
    if receipt.is_abandoned() {
        let _ = expected.abandon();
    }
    expected == *receipt
}

struct Local<'a> {
    receipt: &'a mut Transaction,
    until: u64,
}

impl Bus for Local<'_> {
    fn cycle(&mut self, req: &CycleReq) -> Access {
        if req.kind == CycleKind::Pin {
            let grant = req.request.edge;
            return Access::Done(Cycle {
                grant,
                effect: grant,
                end: grant,
                data: req.data,
                sample: SampleAt::None,
                status: CycleStatus::Ok,
            });
        }
        let (timing, cost) = grant(req);
        *self.receipt = Transaction::posted(*req);
        assert!(self.receipt.grant(0, timing, cost));
        Access::Granted(timing)
    }

    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        if self.granted(master, seq) {
            self.receipt.retire().map_or(Finish::Pending, Finish::Done)
        } else {
            Finish::Pending
        }
    }

    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        self.receipt.abandon().unwrap_or(at).max(at)
    }

    fn dismiss(&mut self, _: u8, _: u64) {}

    fn granted(&self, master: u8, seq: u32) -> bool {
        self.receipt.granted(master, seq)
    }

    fn until(&self) -> u64 {
        self.until
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }
}
