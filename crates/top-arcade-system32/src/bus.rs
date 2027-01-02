// SPDX-License-Identifier: MPL-2.0
//! Physical strobes, mirrors and Z80 receipts. See crate notes 1–3,
//! docs/research/system32/README.md:76-153,455-495 and
//! crates/top-z80/src/engine.rs:16-32,345-352. Each Z80 transaction
//! remains pending until its data edge, including across a bank change.

use alloc::vec::Vec;

use crate::{Event, Hardware, audio::Registers, video::REG, watch::Proof};
use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, RecordPhase,
    SampleAt, Stop, Timing, Transaction,
};
use top_time::DomainId;
use top_v60::{Direct, Kind, Reply, Step, V60};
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
                self.settle();
                self.lag.wake = 0;
                self.clock.reload(
                    (port - 8) / 2,
                    u16::from_le_bytes([self.irq[pair], self.irq[pair + 1]]),
                );
            }
            12..=15 => {
                self.lag.disturb();
                self.sound.regs.signal(1, true);
            }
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
            3 => {
                let at = addr & 0x1_ffff;
                self.video.ram.bytes()[at] != value
                    && self.lag.reach.holds(&self.waiting(self.clock.tick), at)
            }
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
            3 => {
                let at = addr & 0x1_ffff;
                assert!(self.video.ram.set(at, value));
                if at >= REG {
                    self.lag.reach = self.video.reach();
                }
            }
            4 => assert!(self.video.list.set(addr & 0x1_ffff, value)),
            5 if addr & 1 == 0 => self.video.control.ports[(addr >> 1) & 7] = value,
            6 if addr & 0x1_0000 == 0 => self.video.write_colour(addr & 0xffff, value),
            6 => self.video.control.mixer[addr & 127] = value,
            7 => {
                self.lag.disturb();
                assert!(self.shared.set(addr & 0x1fff, value));
            }
            12 if addr & 1 == 0 => {
                self.lag.wake = 0;
                self.lag.disturb();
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

    pub fn main_edge(&mut self, cpu: &mut V60, sound: &mut impl Ear, emit: &mut impl FnMut(Event)) {
        cpu.set_int(self.vector().is_some());
        let mut port = Main {
            hw: self,
            sound,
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

    /// Give the byte of a Z80 cycle whose data edge is at clock `at`.
    fn transfer(&mut self, req: &CycleReq, at: u64, emit: &mut impl FnMut(Event)) -> u8 {
        let [lo, hi, ..] = req.addr.to_le_bytes();
        let port = matches!(req.kind, CycleKind::IoRead | CycleKind::IoWrite);
        let fm = port && (0x80..=0x9f).contains(&lo);
        let slot = (at + 1) / 6;
        if fm {
            self.sound.follow(slot, emit);
        }
        let data = self.sound.access(
            &self.rom,
            &mut self.shared,
            &mut self.irq[7],
            req.kind,
            u16::from_le_bytes([lo, hi]),
            req.data.to_le_bytes()[0],
        );
        if self.waits {
            if fm && req.kind == CycleKind::IoRead {
                self.sound.stamp(usize::from(lo >> 4 & 1), slot);
            }
            self.lag.watch.see(req, data, at);
        }
        data
    }

    fn sound_pins(&self) -> Z80Inputs {
        let mut pins = Z80Inputs {
            reset: self.sound.regs.reset,
            ..Z80Inputs::default()
        };
        pins.int.level = u8::from(self.sound.regs.vector().is_some());
        pins
    }

    /// Clock `now` of the Z80, which ends at crystal tick `4 * (now + 1)`.
    pub fn sound_edge(&mut self, cpu: &mut Z80, now: u64, emit: &mut impl FnMut(Event)) {
        if self.sound.regs.bus.pending_effect() == Some(now) {
            let req = *self.sound.regs.bus.req();
            let data = self.transfer(&req, now, emit);
            let bus = &mut self.sound.regs.bus;
            bus.mark_sample_taken();
            assert!(bus.apply_effect(u32::from(data), CycleStatus::Ok));
            let [lo, hi, ..] = req.addr.to_le_bytes();
            emit(Event::Sound(req.kind, u16::from_le_bytes([lo, hi]), data));
        }
        if cpu.now() > now {
            return;
        }
        let pins = self.sound_pins();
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

    /// Whether the port write under way will raise source 2 of the main CPU.
    fn replies(&self) -> bool {
        let port = self.sound.regs.bus.req().addr.to_le_bytes()[0];
        port & 0xf4 == 0xc4 && self.irq[7] & 4 == 0
    }

    /// The Z80 has come back to the head of its loop. Look for a turn that
    /// repeats, see `watch.rs`. Returns whether it found one.
    fn came_back(&mut self, cpu: &Z80) -> bool {
        let level = self.sound.regs.vector().is_some();
        let Some(turn) = self.lag.watch.turn(cpu, level) else {
            return false;
        };
        let seen = self.lag.watch.polls.map(|poll| poll.map(|poll| poll.value));
        let Some(limit) = self.sound.still(seen) else {
            self.lag.watch.doubt();
            return false;
        };
        self.lag.watch.prove(turn, limit);
        true
    }

    /// Let the whole turns of a proven loop pass that end by clock `stop`.
    /// Returns whether there were any.
    fn pass_turns(&mut self, cpu: &mut Z80, stop: u64) -> bool {
        let Some(Proof { turn, .. }) = self.lag.watch.proof() else {
            return false;
        };
        let count = (stop - self.lag.edge) / turn.clocks();
        if count == 0 || self.sound.regs.bus.phase() != RecordPhase::Idle {
            return false;
        }
        cpu.pass(turn, count);
        let clocks = count * turn.clocks();
        self.lag.edge += clocks;
        for (chip, poll) in self.lag.watch.polls.iter_mut().enumerate() {
            let Some(poll) = poll else { continue };
            poll.clock += clocks;
            let slot = (poll.clock + 1) / 6;
            self.sound.follow(slot, &mut |_| {});
            self.sound.stamp(chip, slot);
        }
        true
    }

    /// Run the Z80 up to clock `stop`, at most to its next port write or to
    /// the proof of a waiting loop. With `hold` it stays before a write that
    /// raises source 2, and the result says so. The guards are in `play.rs`.
    pub fn listen(&mut self, cpu: &mut Z80, stop: u64, hold: bool) -> bool {
        while self.lag.edge < stop {
            if self.lag.watch.met() {
                // The run ended right after that fetch.
                self.lag.edge = self.lag.edge.max(cpu.now().min(stop));
                if self.came_back(cpu) {
                    break;
                }
                continue;
            }
            if self.pass_turns(cpu, stop) {
                continue;
            }
            let now = self.lag.edge;
            let Registers { bus, reset, .. } = &self.sound.regs;
            if reset.level == 0 && cpu.reset_taken(reset.edge_id) && !bus.is_abandoned() {
                if cpu.now() > now {
                    self.lag.edge = cpu.now().min(stop);
                    continue;
                }
                if bus.phase() == RecordPhase::Idle {
                    let pins = self.sound_pins();
                    let limit = Limit {
                        until: stop,
                        steps: u32::MAX,
                    };
                    let mut port = Window {
                        hw: self,
                        until: stop,
                        ready: None,
                    };
                    if cpu.run(&mut port, &pins, limit) == Stop::Dormant {
                        cpu.skip_to(stop);
                        self.lag.edge = stop;
                    }
                    continue;
                }
            }
            let write = bus.req().kind == CycleKind::IoWrite && bus.pending_effect() == Some(now);
            if hold && write && self.replies() {
                return true;
            }
            self.sound_edge(cpu, now, &mut |_| {});
            self.lag.edge = now + 1;
            if write {
                break;
            }
        }
        false
    }

    /// First tick at which a port write of the Z80 could raise source 2.
    pub fn next_reply(&self, cpu: &Z80) -> u64 {
        let bus = &self.sound.regs.bus;
        let clock = match bus.pending_effect() {
            Some(at) if bus.req().kind == CycleKind::IoWrite => at,
            _ => cpu.now().max(self.lag.edge) + 4,
        };
        4 * (clock + 1)
    }
}

fn load(memory: &[u8], at: usize, bytes: u8) -> Option<u64> {
    let memory = memory.get(at..)?;
    Some(match bytes {
        1 => u64::from(*memory.first()?),
        2 => u64::from(u16::from_le_bytes(*memory.first_chunk()?)),
        4 => u64::from(u32::from_le_bytes(*memory.first_chunk()?)),
        _ => u64::from_le_bytes(*memory.first_chunk()?),
    })
}

/// Memory that no device changes between two edges of the field side. Writes
/// go only where neither the beam nor the sound CPU looks before the next
/// edge: a byte of video RAM is refused if it changes and a dot that waits
/// before the end of the run can read it (`Lag::lines`). A transfer across
/// the end of a mirror is refused.
impl Direct for Hardware {
    fn read(&mut self, address: u32, bytes: u8) -> Option<u64> {
        let addr = address as usize;
        match addr >> 20 {
            0 | 1 => load(self.rom.program.get(..0x20_0000)?, addr, bytes),
            2 => load(self.work.bytes(), addr & 0xffff, bytes),
            3 => load(self.video.ram.bytes(), addr & 0x1_ffff, bytes),
            4 => load(self.video.list.bytes(), addr & 0x1_ffff, bytes),
            15 => load(self.rom.program.get(..0x10_0000)?, addr & 0xf_ffff, bytes),
            _ => None,
        }
    }

    fn write(&mut self, address: u32, bytes: u8, data: u64) -> bool {
        let addr = address as usize;
        let data = data.to_le_bytes();
        let Some(data) = data.get(..usize::from(bytes)) else {
            return false;
        };
        match addr >> 20 {
            2 => self.work.write(addr & 0xffff, data),
            3 => {
                let first = addr & 0x1_ffff;
                let last = first + data.len() - 1;
                let Some(held) = self.video.ram.bytes().get(first..=last) else {
                    return false;
                };
                let seen = |at| self.lag.reach.holds(&self.lag.lines, at);
                (held == data || !(seen(first) || seen(last))) && self.video.ram.write(first, data)
            }
            4 => self.video.list.write(addr & 0x1_ffff, data),
            _ => false,
        }
    }
}

/// The same memory for a run that the board may take back.
pub(super) struct Ahead<'a> {
    pub hw: &'a mut Hardware,
    /// See `Lag::old`.
    pub old: &'a mut Vec<(u32, u8, u64)>,
}

impl Direct for Ahead<'_> {
    fn read(&mut self, address: u32, bytes: u8) -> Option<u64> {
        Direct::read(self.hw, address, bytes)
    }

    fn write(&mut self, address: u32, bytes: u8, data: u64) -> bool {
        let Some(old) = Direct::read(self.hw, address, bytes) else {
            return false;
        };
        let taken = Direct::write(self.hw, address, bytes, data);
        if taken {
            self.old.push((address, bytes, old));
        }
        taken
    }
}

/// The sound side, as far as an access of the main CPU must wait for it.
pub(super) trait Ear {
    /// Run it through every edge before the present tick.
    fn hear(&mut self, hw: &mut Hardware);
}

/// The model keeps both sides at the same tick.
impl Ear for () {
    fn hear(&mut self, _: &mut Hardware) {}
}

struct Main<'a, E> {
    hw: &'a mut Hardware,
    sound: &'a mut E,
    result: Option<Event>,
}

impl<E: Ear> top_v60::Bus for Main<'_, E> {
    fn cycle(&mut self, req: top_v60::Cycle) -> Reply {
        let meets = match (req.address >> 20) & 15 {
            7 => matches!(req.kind, Kind::Fetch | Kind::Read | Kind::Write),
            12 | 13 => req.kind == Kind::Write,
            _ => false,
        };
        if meets {
            self.sound.hear(self.hw);
        }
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

/// The bus while nothing outside the Z80 can change before clock `until`. A
/// data edge inside the window needs no receipt.
struct Window<'a> {
    hw: &'a mut Hardware,
    until: u64,
    ready: Option<Cycle>,
}

impl Bus for Window<'_> {
    fn cycle(&mut self, req: &CycleReq) -> Access {
        let (timing, cost) = grant(req);
        let effect = timing.effect.unwrap_or(timing.grant);
        if req.kind == CycleKind::IoWrite {
            self.until = self.until.min(effect);
        }
        if effect >= self.until {
            return post(&mut self.hw.sound.regs.bus, req, timing, cost);
        }
        let data = self.hw.transfer(req, effect, &mut |_| {});
        if self.hw.lag.watch.met() {
            self.until = effect + 1;
        }
        let cycle = Cycle {
            grant: timing.grant,
            sample: SampleAt::None,
            effect,
            end: timing.end.unwrap_or(effect),
            data: u32::from(data),
            status: CycleStatus::Ok,
        };
        if timing.result_first() {
            return Access::Done(Cycle {
                sample: timing.sample,
                ..cycle
            });
        }
        self.ready = Some(cycle);
        Access::Granted(timing)
    }

    fn finish(&mut self, _: u8, _: u32) -> Finish {
        self.ready.take().map_or(Finish::Pending, Finish::Done)
    }

    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        at
    }

    fn dismiss(&mut self, _: u8, _: u64) {}

    fn granted(&self, _: u8, _: u32) -> bool {
        false
    }

    fn until(&self) -> u64 {
        self.until
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }
}

fn post(receipt: &mut Transaction, req: &CycleReq, timing: Timing, cost: u32) -> Access {
    *receipt = Transaction::posted(*req);
    assert!(receipt.grant(0, timing, cost));
    Access::Granted(timing)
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
        post(self.receipt, req, timing, cost)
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
