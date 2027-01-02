// SPDX-License-Identifier: MPL-2.0
//! DL-2829 / DL-3429 bus interface, 25 MHz SH-2.
//!
//! # Register / port map
//! See the crate map. The through window adds 20000000. BCR2/WCR at
//! FFFFFFE4/E8 supply width and wait selectors for 32 MiB areas.
//!
//! # Behaviour and quirks
//! 1. One shared external port. Grant the DMAC before the video engine
//!    and CPU. Let a posted CPU access through after a video grant.
//!    Keep a unit or TAS pair together. Internal accesses use their own
//!    port. Complete each physical beat high byte first.
//! 2. BCR2 limits area 1–3 widths. The board limits all four. WCR indexes
//!    the supplied ordinary and inter-area wait tables. The two-clock
//!    minimum excludes WAIT. Register cycles use the SH7604 baseline.
//! 3. Cartridge reads retain the request class, including line fills.
//!    Array reads and flash command responses take distinct paths. The
//!    cipher is in `cartridge.rs`.
//! 4. The model visits only the CPU edges where the board has work: a bus
//!    beat, a grant, a flash or video deadline, a DMAC start or a watchdog
//!    event. The CPU runs its private cycles up to the next one, and its
//!    whole accesses to the boot ROM, work RAM and SIMMs that end before
//!    it. Each skipped edge is one where this model would change nothing
//!    but that access.
//!    The watchdog and the DMAC run at a visited edge only when they are
//!    due, and at every cut.
//!    A beat of the video engine is no work while the DMAC has nothing to
//!    start. `Beats` then runs the edges of the engine up to each access
//!    of the CPU, and the others when the run ends. It calls `complete`
//!    and `arbitrate` as `visit` does. The run ends before a beat that can
//!    end a transfer, because that raises level 10. Three guards need no
//!    test at run time. An enabled channel that still waits for its
//!    request gets it at a serial edge, which ends the run. Beats read
//!    the cells of the data SIMMs, which a command or busy state does not
//!    hide and which change only at the flash deadline. They also use tile
//!    and colour RAM, which the CPU reaches only through an access that
//!    ends the run. No observer can stop at a beat: it reports no event.
//! 5. A write of the free-running timer and a compare match contend for the
//!    whole write cycle. The board leaves the on-chip clocks where the
//!    write found them until it ends, at a cut too. Known limit: a watchdog
//!    or serial edge inside the write brings all of them up to date, so a
//!    match in front of that edge loses the contest.
//!
//! # Known unknowns
//! U-5680/5681/5682/5691. Priority, idle insertion, IO latency and
//! pull levels on unconnected lines are provisional board model choices.
//!
//! # References
//! - `docs/research/cps3/README.md:119–175,294–321` (single-source),
//!   MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps3.cpp:1319–1382,1684–1787,2109–2177.
//! - Hitachi SH7604 manual ADE-602-085C §7.2–7.3, §11.7 (official baseline),
//!   `crates/top-sh7604/src/lib.rs:83–102`, `src/master.rs:1796–1822`.
//! - `docs/research/cps3/plan.md:67–99` (proposed clock and arbitration).

use crate::{
    Board, CLOCK, Cartridge, Event, cartridge::AccessClass, flash::Storage, state::Registers,
    video::Video,
};
use top_bus::{
    Access, AsyncIn, Bus, Cycle, CycleKind, CycleStatus, Finish, Limit, Master, Received, SampleAt,
    Size, Stop,
};
use top_sh7604::{Inputs, ProcessorRequest, ProcessorTime, Scalars};
use top_state::{MemBlock, Pod};

/// Address bit that bypasses the cache.
const THROUGH: u32 = 0x2000_0000;
const BOOT: u32 = 0;
const BOOT_END: u32 = 0x0007_ffff;
const WORK: u32 = 0x0200_0000;
const WORK_END: u32 = 0x0207_ffff;
const SIMM: u32 = 0x0600_0000;
const SIMM_END: u32 = 0x06ff_ffff;

#[derive(Clone, Copy, Pod)]
pub struct Port {
    /// Physical bytes per beat, including the area 0 strap.
    #[id(1)]
    pub width: u8,
    /// Extra clocks per beat indexed by WCR.Wn.
    #[id(2)]
    pub waits: [u8; 4],
    /// Clocks between areas indexed by WCR.In.
    #[id(3)]
    pub idle: [u8; 4],
    /// Level of undriven pins by big-endian byte lane.
    #[id(4)]
    pub undriven: [u8; 4],
}

#[derive(Clone, Copy, Pod)]
pub struct Timing {
    #[id(1)]
    pub ports: [Port; 4],
    /// Program, sector erase and whole chip erase durations in CPU clocks.
    #[id(2)]
    pub flash_cycles: [u32; 3],
    #[id(3)]
    pub dma_cycles: u16,
    #[id(4)]
    pub list_cycles: u16,
}

impl Timing {
    pub(super) fn valid(self) -> bool {
        self.ports.iter().all(|p| matches!(p.width, 1 | 2 | 4))
            && !self.flash_cycles.contains(&0)
            && self.dma_cycles != 0
            && self.list_cycles != 0
    }
}

fn internal(kind: CycleKind) -> bool {
    matches!(kind, CycleKind::IoRead | CycleKind::IoWrite)
}

fn io_clocks(addr: u32, data: u32, kind: CycleKind) -> u16 {
    match addr {
        0xffff_fe00..=0xffff_fe19 | 0xffff_fe80..=0xffff_fe83 => 11,
        0xffff_fe92 if kind.is_write() && data & 16 != 0 => 5,
        0xffff_fe60..=0xffff_fe68 | 0xffff_fe91..=0xffff_fe92 | 0xffff_fee0..=0xffff_fee4 => 4,
        _ => 3,
    }
}

#[derive(Clone, Copy, Eq, PartialEq, Pod)]
pub(super) struct Slot {
    #[id(1)]
    start: u64,
    #[id(2)]
    seq: u32,
    #[id(3)]
    clocks: u16,
    #[id(4)]
    width: u8,
    #[id(5)]
    size: u8,
    #[id(6)]
    data: u32,
    #[id(7)]
    local: bool,
}

impl Slot {
    pub(super) const EMPTY: Self = Self {
        start: 0,
        seq: 0,
        clocks: 0,
        width: 0,
        size: 0,
        data: 0,
        local: false,
    };

    fn end(self) -> u64 {
        self.start + u64::from(self.size / self.width) * self.period()
    }

    fn period(self) -> u64 {
        u64::from(self.clocks) * CLOCK
    }

    /// First beat of an open slot after an edge.
    fn next_beat(self, at: u64) -> u64 {
        self.start + (at.saturating_sub(self.start) / self.period() + 1) * self.period()
    }

    fn timing(self) -> Access {
        Access::Granted(top_bus::Timing {
            grant: self.start,
            effect: Some(self.end()),
            end: Some(self.end()),
            sample: SampleAt::None,
        })
    }
}

impl Registers {
    pub(super) fn valid_bus(&self, cpu: &Scalars, video: bool, timing: Timing) -> bool {
        let mut occupied = video;
        for (i, pending) in cpu.pending_transfers().into_iter().enumerate() {
            let slot = self.slots[i];
            if let Some(p) = pending {
                let r = p.req;
                if usize::from(r.master) != i
                    || r.request.edge > self.tick
                    || r.request.edge % CLOCK != 0
                    || (i == 1 && !matches!(r.kind, CycleKind::Read | CycleKind::Write))
                    || r.addr & (r.size as u32 - 1) != 0
                    || !matches!(
                        r.kind,
                        CycleKind::Read
                            | CycleKind::Write
                            | CycleKind::RmwRead
                            | CycleKind::RmwWrite
                            | CycleKind::Fetch
                            | CycleKind::IoRead
                            | CycleKind::IoWrite
                    )
                {
                    return false;
                }
                if p.granted {
                    if !matches!(slot.width, 1 | 2 | 4)
                        || slot.width > slot.size
                        || slot.size != r.size as u8
                        || slot.seq != r.seq
                        || slot.local != internal(r.kind)
                        || slot.start < r.request.edge
                        || slot.start > self.tick + CLOCK * 255
                        || slot.start % CLOCK != 0
                        || !(2..=257).contains(&slot.clocks)
                        || slot.end() < self.tick
                        || slot.end() != p.next
                    {
                        return false;
                    }
                    // The partially assembled data can contain only the bytes
                    // that have already crossed the external pins before this cut.
                    let elapsed = self.tick.saturating_sub(slot.start).saturating_sub(1);
                    let bytes = elapsed / slot.period() * u64::from(slot.width);
                    if u64::from(slot.data) >> (bytes * 8) != 0 {
                        return false;
                    }
                    if !slot.local {
                        let port = timing.ports[area(r.addr)];
                        if occupied
                            || self.free != slot.end()
                            || usize::from(self.area) != area(r.addr)
                            || slot.width > port.width
                            || !port.waits.contains(&(slot.clocks - 2).to_le_bytes()[0])
                        {
                            return false;
                        }
                        occupied = true;
                    } else if i != 0
                        || slot.clocks != io_clocks(r.addr, r.data, r.kind)
                        || slot.width != slot.size
                    {
                        return false;
                    }
                    continue;
                }
            }
            if slot != Slot::EMPTY {
                return false;
            }
        }
        self.area <= 4 && self.free <= self.tick + CLOCK * 1283 && self.free % CLOCK == 0
    }

    fn pins(&self) -> Inputs {
        let reset = self.reset_edge.saturating_sub(1).next_multiple_of(CLOCK);
        Inputs {
            external_break: Inputs::BREAK_LOW,
            reset: AsyncIn {
                level: 0,
                edge_id: self.reset_edge,
                since: reset,
                released: (self.reset_edge != 0).then_some(reset),
            },
            nmi: Inputs::NMI_HIGH,
            irl: Received {
                level: 15 ^ self.level(),
                since: self.irl_since,
                edge_id: self.irl_id,
            },
        }
    }
}

fn area(addr: u32) -> usize {
    ((addr >> 25) & 3) as usize
}

/// The arrays behind the port that no other part of the board changes
/// between two events, and that answer the same at any time until the next.
struct Arrays<'a> {
    cartridge: &'a Cartridge,
    boot: &'a [u8],
    work: &'a mut MemBlock,
    flash: &'a mut Storage,
    bank: u16,
}

impl Arrays<'_> {
    fn holds(req: &ProcessorRequest) -> bool {
        let a = req.addr & !THROUGH;
        let array = match req.kind {
            CycleKind::Read | CycleKind::Fetch => {
                matches!(a, BOOT..=BOOT_END | WORK..=WORK_END | SIMM..=SIMM_END)
            }
            CycleKind::Write => matches!(a, WORK..=WORK_END),
            _ => false,
        };
        array && req.master == 0
    }

    fn read(&mut self, a: u32, class: AccessClass) -> u8 {
        let decode = |byte| (self.cartridge.decode)(self.cartridge.key, class, a, byte);
        match a {
            BOOT..=BOOT_END => decode(self.boot[a as usize]),
            WORK..=WORK_END => self.work.bytes()[a as usize & 0x7_ffff],
            _ => match self.flash.read(a, self.bank) {
                (byte, true) => decode(byte),
                (byte, false) => byte,
            },
        }
    }

    fn write(&mut self, a: u32, b: u8) {
        assert!(self.work.set(a as usize & 0x7_ffff, b));
    }
}

/// The video engine while the CPU runs past its beats.
struct Beats<'a> {
    video: &'a mut Video,
    clocks: u16,
    /// First edge after the visit.
    from: u64,
}

impl Beats<'_> {
    /// Next edge where a beat ends or can start.
    fn next(&self, regs: &Registers) -> u64 {
        match self.video.beat_end() {
            Some(due) => due,
            None if self.video.waiting() => self.from.max(regs.free),
            None => u64::MAX,
        }
    }

    /// What `visit` does for the engine at one edge.
    fn edge(
        &mut self,
        at: u64,
        waiting: bool,
        regs: &Registers,
        flash: &Storage,
        emit: &mut impl FnMut(u64, Event),
    ) {
        let servicing = self.video.busy();
        let done = self.video.complete(at, regs.crystal(at).0, flash, emit);
        debug_assert_eq!(done, [None; 2], "the run ends before a transfer");
        self.video
            .arbitrate(at, regs.free, servicing && waiting, self.clocks);
    }

    /// The edges before `end`, where no access of the CPU waits.
    fn pass(
        &mut self,
        end: u64,
        regs: &Registers,
        flash: &Storage,
        emit: &mut impl FnMut(u64, Event),
    ) {
        loop {
            let at = self.next(regs);
            if at >= end {
                return;
            }
            self.edge(at, false, regs, flash, emit);
        }
    }

    /// The edge before `until` where the engine leaves the port to an
    /// access that the CPU asks for at `at`.
    fn port(
        &mut self,
        at: u64,
        until: u64,
        regs: &Registers,
        flash: &Storage,
        emit: &mut impl FnMut(u64, Event),
    ) -> Option<u64> {
        // A beat that starts at the same edge is first.
        self.pass(at + 1, regs, flash, emit);
        let Some(due) = self.video.beat_end() else {
            return Some(at);
        };
        if due >= until {
            return None;
        }
        self.edge(due, true, regs, flash, emit);
        Some(due)
    }
}

struct Pins<'a, E> {
    /// Present while the board has nothing to do before `until`.
    arrays: Option<Arrays<'a>>,
    /// Present while the engine needs no visit before `until`.
    beats: Option<Beats<'a>>,
    emit: &'a mut E,
    regs: &'a mut Registers,
    timing: Timing,
    bcr2: u16,
    wcr: u16,
    held: bool,
    until: u64,
}

impl<E: FnMut(u64, Event)> Pins<'_, E> {
    /// A whole access to an array that ends before the board has work. The
    /// slot stays free, as it is after the last beat.
    fn whole(&mut self, r: &ProcessorRequest, s: Slot) -> Option<Cycle> {
        let arrays = self.arrays.as_mut()?;
        if s.end() >= self.until || self.regs.reset_words < 2 || !Arrays::holds(r) {
            return None;
        }
        let class = if r.kind == CycleKind::Fetch {
            AccessClass::Instruction
        } else {
            AccessClass::Operand
        };
        let bytes = r.data.to_be_bytes();
        let mut data = 0;
        for offset in (0..s.size).step_by(usize::from(s.width)) {
            let address = r.addr.wrapping_add(u32::from(offset));
            let mut value = 0;
            for i in offset..offset + s.width {
                let a = r.addr.wrapping_add(u32::from(i)) & !THROUGH;
                let byte = if r.kind.is_write() {
                    let b = bytes[usize::from(4 - s.size + i)];
                    arrays.write(a, b);
                    b
                } else {
                    arrays.read(a, class)
                };
                value = (value << 8) | u32::from(byte);
                data = (data << 8) | u32::from(byte);
            }
            let beat = u64::from(offset / s.width) + 1;
            (self.emit)(
                s.start + beat * s.period(),
                Event::Strobe {
                    master: r.master,
                    kind: r.kind,
                    address,
                    size: beat_size(s.width),
                    data: value,
                },
            );
        }
        Some(Cycle {
            grant: s.start,
            effect: s.end(),
            end: s.end(),
            sample: SampleAt::None,
            data,
            status: CycleStatus::Ok,
        })
    }
}

fn beat_size(width: u8) -> Size {
    match width {
        1 => Size::Byte,
        2 => Size::Word,
        _ => Size::Long,
    }
}

impl<E: FnMut(u64, Event)> Bus<ProcessorTime> for Pins<'_, E> {
    fn cycle(&mut self, r: &ProcessorRequest) -> Access {
        // The Arcade grid has seven ticks per SH-2 clock too.
        debug_assert_eq!(r.request.edge % CLOCK, 0);
        // A new request can come from an edge that the board did not visit.
        let at = self.regs.tick.max(r.request.edge);
        let open = self.regs.slots[usize::from(r.master)];
        if open.width != 0 {
            debug_assert_eq!(open.seq, r.seq);
            return open.timing();
        }
        let size = r.size as u8;
        let local = internal(r.kind);
        let mut start = at;
        let mut width = size;
        let clocks = if local {
            io_clocks(r.addr, r.data, r.kind)
        } else {
            if let (Some(beats), Some(arrays)) = (&mut self.beats, &self.arrays) {
                let Some(edge) = beats.port(at, self.until, self.regs, arrays.flash, self.emit)
                else {
                    return Access::Posted;
                };
                start = edge;
            }
            if self.held || self.regs.free > start {
                return Access::Posted;
            }
            let n = area(r.addr);
            let port = self.timing.ports[n];
            width = size.min(port.width);
            if n != 0 {
                width = width.min(match (self.bcr2 >> (n * 2)) & 3 {
                    1 => 1,
                    2 => 2,
                    _ => 4,
                });
            }
            if self.regs.area != 4 && usize::from(self.regs.area) != n {
                let idle = port.idle[usize::from((self.wcr >> (8 + 2 * n)) & 3)];
                start = start.max(self.regs.free + CLOCK * u64::from(idle));
            }
            self.regs.area = n.to_le_bytes()[0];
            2 + u16::from(port.waits[usize::from((self.wcr >> (2 * n)) & 3)])
        };
        let slot = Slot {
            start,
            seq: r.seq,
            clocks,
            width,
            size,
            data: 0,
            local,
        };
        if !local {
            self.regs.free = slot.end();
        }
        if let Some(cycle) = self.whole(r, slot) {
            return Access::Done(cycle);
        }
        self.regs.slots[usize::from(r.master)] = slot;
        slot.timing()
    }

    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        let s = &mut self.regs.slots[usize::from(master)];
        if s.width == 0 || s.seq != seq || s.end() > self.regs.tick {
            return Finish::Pending;
        }
        let cycle = Cycle {
            grant: s.start,
            effect: s.end(),
            end: s.end(),
            sample: SampleAt::None,
            data: s.data,
            status: CycleStatus::Ok,
        };
        *s = Slot::EMPTY;
        Finish::Done(cycle)
    }

    fn granted(&self, master: u8, seq: u32) -> bool {
        let s = self.regs.slots[usize::from(master)];
        s.width != 0 && s.seq == seq
    }

    fn abandon(&mut self, master: u8, at: u64) -> u64 {
        self.regs.slots[usize::from(master)] = Slot::EMPTY;
        at.max(self.regs.free)
    }
    fn dismiss(&mut self, _: u8, _: u64) {}
    fn until(&self) -> u64 {
        self.until
    }
    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal)
    }
}

impl Board {
    /// Process the CPU edge at the current tick, then let the CPU run its
    /// private cycles. Returns the next edge where the board has work, at
    /// most `last`. From `last` on the caller decides, so the answer there
    /// is the following edge.
    pub(super) fn bus_edge(&mut self, last: u64, emit: &mut impl FnMut(u64, Event)) -> u64 {
        let at = self.tick();
        let near = at + CLOCK;
        let stop = self.visit(at >= last, emit);
        let inputs = self.regs.pins();
        if at >= last
            || self.cpu.external_reset_pending(&inputs)
            || self.cpu.state().tas_between_transfers()
        {
            return near;
        }
        let (mut next, alone) = self.horizon(last);
        if stop == Stop::Dormant {
            next = next.min(self.wake());
        } else if self.cpu.now() < next && self.cpu.state().pending_transfers()[0].is_none() {
            // No client can start before `next`, so arbitration stays as the
            // edge left it. A register write ends the run at its own slot.
            let limit = Limit {
                until: next,
                steps: u32::MAX,
            };
            let mut bus = Pins {
                arrays: Some(Arrays {
                    cartridge: &self.cartridge,
                    boot: &self.boot,
                    work: &mut self.work,
                    flash: &mut self.flash,
                    bank: self.video.bank(),
                }),
                held: !alone && (self.video.busy() || self.cpu.dma_retains_bus()),
                beats: alone.then_some(Beats {
                    video: &mut self.video,
                    clocks: self.config.timing.dma_cycles,
                    from: near,
                }),
                emit: &mut *emit,
                timing: self.config.timing,
                bcr2: self.cpu.state().peripherals.bcr2(),
                wcr: self.cpu.state().peripherals.wcr(),
                until: next,
                regs: &mut self.regs,
            };
            if self.cpu.run(&mut bus, &inputs, limit) == Stop::Dormant {
                next = next.min(self.wake());
            }
            next = next.min(self.transfer(0));
        }
        let next = next.max(near).next_multiple_of(CLOCK);
        if alone {
            let mut beats = Beats {
                video: &mut self.video,
                clocks: self.config.timing.dma_cycles,
                from: near,
            };
            beats.pass(next, &self.regs, &self.flash, emit);
        }
        next
    }

    /// First work of the board after this edge, except what the CPU asks
    /// for on the way. An early answer only costs a visit. Also whether the
    /// video engine shares the port with the CPU alone until then, so that
    /// its beats are no work.
    fn horizon(&self, last: u64) -> (u64, bool) {
        let near = self.tick() + CLOCK;
        let start = near.max(self.regs.free);
        let dmac = self
            .cpu
            .next_dma_start(near)
            .unwrap_or(u64::MAX)
            .min(self.transfer(1));
        let next = [
            self.video.capture_end(),
            self.cpu.next_sci_edge(),
            self.cpu.next_watchdog_event(),
        ]
        .into_iter()
        .flatten()
        .fold(last, u64::min)
        .min(self.flash.regs.next)
        .min(self.transfer(0))
        .min(dmac);
        let alone = dmac == u64::MAX && !self.cpu.dma_retains_bus();
        let video = if alone {
            let clocks = self.config.timing.dma_cycles;
            self.video.quiet_until(start, next, clocks)
        } else if self.video.waiting() {
            start
        } else {
            self.video.beat_end().unwrap_or(u64::MAX)
        };
        (next.min(video), alone)
    }

    /// Next beat of a granted transfer, or the first edge that can grant a
    /// posted one. An open video beat holds the port until its deadline.
    fn transfer(&self, master: usize) -> u64 {
        match self.cpu.state().pending_transfers()[master] {
            Some(p) if p.granted => self.regs.slots[master].next_beat(self.tick()),
            Some(p) => self.video.beat_end().unwrap_or_else(|| {
                let asked = self.tick().max(p.req.request.edge);
                self.regs.free.max(asked + CLOCK)
            }),
            None => u64::MAX,
        }
    }

    /// Next edge that can wake a sleeping CPU. The interrupt pins pass a
    /// filter of five samples, after which only the chip's own clocks count.
    fn wake(&self) -> u64 {
        if self.cpu.now() < self.regs.irl_since + 5 * CLOCK {
            0
        } else {
            self.cpu.dormant_deadline()
        }
    }

    /// One CPU edge. The on-chip clocks and the DMAC are brought up to date
    /// when they have work here, and at a cut, unless the CPU is writing the
    /// free-running timer.
    fn visit(&mut self, cut: bool, emit: &mut impl FnMut(u64, Event)) -> Stop {
        let at = self.tick();
        self.flash.settle(at);
        let mut tas = self.cpu.state().tas_between_transfers();
        let transfers = self.cpu.state().pending_transfers();
        let waiting = transfers[0].is_some_and(|p| !p.granted && !internal(p.req.kind));
        let servicing_video = self.video.busy();
        for pending in transfers.into_iter().flatten() {
            if pending.granted {
                tas |= pending.req.kind == CycleKind::RmwRead;
                self.strobe(pending.req, emit);
            }
        }
        for kind in self
            .video
            .complete(at, 0, &self.flash, emit)
            .into_iter()
            .flatten()
        {
            emit(at, Event::DmaComplete(kind));
            if kind != crate::Transfer::List {
                self.set_irq(self.regs.irqs | 1, emit);
            }
        }
        let timing = self.config.timing;
        let limit = Limit {
            until: at + 1,
            steps: u32::MAX,
        };
        let inputs = self.regs.pins();
        let mut bus = Pins {
            arrays: None,
            beats: None,
            emit: &mut *emit,
            regs: &mut self.regs,
            timing,
            bcr2: self.cpu.state().peripherals.bcr2(),
            wcr: self.cpu.state().peripherals.wcr(),
            held: self.video.busy() || tas,
            until: limit.until,
        };
        let reset = self.cpu.external_reset_pending(&inputs);
        // A serial edge can raise the request that starts the DMAC.
        let clocks = [self.cpu.next_watchdog_event(), self.cpu.next_sci_edge()]
            .into_iter()
            .flatten()
            .any(|edge| edge <= at);
        let timer_write = transfers[0].is_some_and(|p| {
            p.granted
                && p.req.kind == CycleKind::IoWrite
                && (0xffff_fe10..=0xffff_fe19).contains(&p.req.addr)
        });
        let settle = cut && !timer_write || reset || clocks;
        if settle && self.cpu.service_watchdog(&mut bus, &inputs, at) || reset {
            bus.regs.reset_words = 0;
        }
        // `dma_due` leaves out a unit that the program stopped with no beat
        // open. A beat ends and the next one starts at the same visit here,
        // so that takes a loaded state. The DMAC then lets go of the bus.
        if cut || self.cpu.dma_retains_bus() || self.cpu.dma_due(at, at + 1) {
            self.cpu.run_dma_at(&mut bus, 1, limit, at);
        }
        let retained = self.cpu.dma_retains_bus();
        if !(tas || retained) {
            let cpu_first = servicing_video && waiting;
            self.video
                .arbitrate(at, bus.regs.free, cpu_first, timing.dma_cycles);
        }
        bus.held = self.video.busy() || (retained && !tas);
        self.cpu.skip_to(at);
        self.cpu.run(&mut bus, &inputs, limit)
    }

    fn strobe(&mut self, req: ProcessorRequest, emit: &mut impl FnMut(u64, Event)) {
        let at = self.tick();
        let index = usize::from(req.master);
        let s = self.regs.slots[index];
        if s.local || at <= s.start || at > s.end() || (at - s.start) % s.period() != 0 {
            return;
        }
        let offset = ((at - s.start) / s.period() - 1).to_le_bytes()[0] * s.width;
        let address = req.addr.wrapping_add(u32::from(offset));
        let class = if req.master == 1 {
            AccessClass::Dma
        } else if req.kind == CycleKind::Fetch {
            AccessClass::Instruction
        } else if self.regs.reset_words < 2 && req.addr == u32::from(self.regs.reset_words) * 4 {
            AccessClass::Reset
        } else {
            AccessClass::Operand
        };
        let mut value = 0;
        for i in offset..offset + s.width {
            let a = req.addr.wrapping_add(u32::from(i)) & !THROUGH;
            let byte = if req.kind.is_write() {
                let b = req.data.to_be_bytes()[usize::from(4 - s.size + i)];
                self.write(a, b, emit);
                b
            } else {
                self.read(a, class)
            };
            value = (value << 8) | u32::from(byte);
            self.regs.slots[index].data = (self.regs.slots[index].data << 8) | u32::from(byte);
        }
        if class == AccessClass::Reset && at == s.end() {
            self.regs.reset_words += 1;
        }
        emit(
            at,
            Event::Strobe {
                master: req.master,
                kind: req.kind,
                address,
                size: beat_size(s.width),
                data: value,
            },
        );
    }

    fn arrays(&mut self) -> Arrays<'_> {
        Arrays {
            cartridge: &self.cartridge,
            boot: &self.boot,
            work: &mut self.work,
            flash: &mut self.flash,
            bank: self.video.bank(),
        }
    }

    pub(super) fn read(&mut self, a: u32, class: AccessClass) -> u8 {
        let index = a as usize;
        let floating = self.config.timing.ports[area(a)].undriven[index & 3];
        match a {
            BOOT..=BOOT_END | WORK..=WORK_END | SIMM..=SIMM_END => self.arrays().read(a, class),
            0x0300_0000..=0x0300_03ff if a & 1 != 0 => self
                .flash
                .fram
                .as_ref()
                .map_or(floating, |mem| mem.bytes()[(index >> 1) & 511]),
            0x0400_0000..=0x040c_00af | 0x0410_0000..=0x041f_ffff | 0x0504_0000..=0x0504_ffff => {
                self.video.read(index, floating)
            }
            0x040e_0000..=0x040e_0201 => self.audio.read(index & 0xfff, floating),
            0x0420_0000..=0x043f_ffff => self.flash.read(a, self.video.bank()).0,
            0x0500_0000..=0x0500_0007 => {
                self.regs.inputs.ports(self.regs.outputs)[(index >> 2) & 1].to_be_bytes()[index & 3]
            }
            0x0500_1100..=0x0500_117f => {
                let i = index & 0x7e;
                let image = self.flash.eeprom.bytes();
                self.flash.regs.latch = u16::from_be_bytes([image[i], image[i + 1]]);
                0
            }
            0x0500_1200..=0x0500_1201 => 0,
            0x0500_1202..=0x0500_1203 => self.flash.regs.latch.to_be_bytes()[index & 1],
            0x0500_0a00..=0x0500_0a1f => 255,
            0x0514_0000..=0x0514_0003 if a & 1 != 0 => {
                let at = self.regs.tick;
                let disc = self.disc.as_mut();
                disc.map_or(floating, |disc| disc.read(at, a & 2 != 0))
            }
            _ => floating,
        }
    }

    pub(super) fn write(&mut self, a: u32, b: u8, emit: &mut impl FnMut(u64, Event)) {
        let at = self.tick();
        let index = a as usize;
        let timing = self.config.timing;
        match a {
            WORK..=WORK_END => self.arrays().write(a, b),
            0x0300_0000..=0x0300_03ff if a & 1 != 0 => {
                if let Some(fram) = &mut self.flash.fram {
                    assert!(fram.set((index >> 1) & 511, b));
                }
            }
            0x0400_0000..=0x040c_00af | 0x0410_0000..=0x041f_ffff | 0x0504_0000..=0x0505_002b => {
                self.video.write(index, b, at, timing.list_cycles);
            }
            0x040e_0000..=0x040e_02ff => self.audio.write(index & 0xfff, b),
            0x0420_0000..=0x043f_ffff | 0x0600_0000..=0x06ff_ffff => {
                self.flash
                    .write(a, self.video.bank(), b, at, timing.flash_cycles);
            }
            0x0500_0009 => self.coin_outputs(b),
            0x0500_1080..=0x0500_10ff => assert!(self.flash.eeprom.set(index & 127, b)),
            0x0510_0000..=0x0510_0003 => self.set_irq(self.regs.irqs & !2, emit),
            0x0511_0000..=0x0511_0003 => self.set_irq(self.regs.irqs & !1, emit),
            0x0514_0000..=0x0514_0003 if a & 1 != 0 => {
                if let Some(disc) = &mut self.disc {
                    disc.write(at, a & 2 != 0, b);
                }
            }
            _ => (),
        }
    }
}
