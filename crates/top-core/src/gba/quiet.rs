// SPDX-License-Identifier: MPL-2.0
//! Quiet stretches of the board clock.
//!
//! [`Machine::step`] evaluates every device on every oscillator edge. Most
//! edges only move the CPU, DMA and the Game Pak prefetch unit, or nothing at
//! all while a transfer waits. [`Machine::run_quiet`] runs those edges without
//! visiting the other devices and jumps over the empty ones. It ends before
//! the first edge that needs the full same-edge order of ADR-0034, with the
//! same machine state that stepping would have left. It adds no state.
//!
//! The sound unit's own edges do not end it: closing and publishing a 48 kHz
//! window and the PWM latch depend on nothing but that unit, whose inputs only
//! move at a timer overflow, which ends the stretch, or an I/O access, which
//! brings the unit up to date first. [`Machine::run_sound`] runs them late.
//!
//! The stretch ends early when a bus effect can move that edge: an I/O write,
//! an interrupt request or a new cartridge deadline.

use alloc::vec::Vec;

use top_agb_ppu::AgbPpu;
use top_arm::gba::{GbaInputs, GbaState};
use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, MasterId,
    Received, SampleAt, Size, Timing, av::FrameSink, guest::GbaMemoryWatch,
};
use top_state::{MemBlock, Stateful};
use top_time::gba::MasterCycle;

use super::{
    Board, BusPhase, CYCLE, Context, Dma, Machine, PakWindow, PixelOutput, Power, Region, Slot,
    Transfer, WAIT_PREFETCH, aligned, low_halfword, pak_wait, prefetch_beat, ram_access, read_bios,
    read_mmio_lanes,
};
use crate::gba::{GbaConsole, GbaCut, cart::CartScalars, prefetch::Prefetch};

/// Where a linked seat was before it ran ahead of the others, with the RAM
/// it has overwritten since. Buses and devices the lead cannot touch are
/// left out.
pub(in crate::gba) struct Lead {
    tick: u64,
    cpu: GbaState,
    context: Context,
    prefetch: Prefetch,
    held: Option<Transfer>,
    pak_latch: u32,
    last_dma: bool,
    lock: bool,
    protected: u32,
    dma: Dma,
    cart: CartScalars,
}

/// One RAM word before the CPU stored to it.
pub(in crate::gba) struct Overwritten {
    iwram: bool,
    addr: usize,
    word: u32,
}

impl Machine {
    /// Remember this cut before an [`Self::advance_alone`].
    pub(in crate::gba) fn lead(&self) -> Lead {
        Lead {
            tick: self.board.tick,
            cpu: self.cpu.save_state(),
            context: self.board.context,
            prefetch: self.board.prefetch,
            held: self.board.held,
            pak_latch: self.board.pak_latch,
            last_dma: self.board.last_dma,
            lock: self.board.lock,
            protected: self.firmware.protected_word,
            dma: self.dma,
            cart: self.devices.cart.scalars(),
        }
    }

    /// Return from a lead whose only actions were waiting and memory
    /// accesses, then run up to `end` again.
    pub(in crate::gba) fn fall_back(&mut self, lead: &Lead, undo: &mut Vec<Overwritten>, end: u64) {
        for old in undo.drain(..).rev() {
            let ram = if old.iwram {
                &mut self.iwram
            } else {
                &mut self.ewram
            };
            ram_access(ram, old.addr, Size::Long, Some(old.word));
        }
        self.board.tick = lead.tick;
        self.cpu.load_scalars(&lead.cpu);
        self.board.context = lead.context;
        self.board.prefetch = lead.prefetch;
        self.board.held = lead.held;
        self.board.pak_latch = lead.pak_latch;
        self.board.last_dma = lead.last_dma;
        self.board.lock = lead.lock;
        self.firmware.protected_word = lead.protected;
        self.dma = lead.dma;
        self.devices.cart.load_scalars(&lead.cart);
        while self.board.tick < end {
            if !self.advance_alone(end, undo) {
                // The first half of a split access, or a prefetched halfword.
                let (phase, _) = self.quiet_bus(&mut ());
                self.finish_edge(&phase, &mut None);
            }
        }
        undo.clear();
    }

    /// Run toward `end` as far as the CPU and memory go without any device.
    /// Returns false if the next edge has a bus effect of its own.
    pub(in crate::gba) fn advance_alone(&mut self, end: u64, undo: &mut Vec<Overwritten>) -> bool {
        if self.cpu_alone() && self.run_cpu(end, Some(undo), GbaMemoryWatch::default()) {
            return true;
        }
        let next = self.idle_until(end);
        let idle = next > self.board.tick;
        if idle {
            self.skip_to(next);
        }
        idle
    }

    /// Whether the next edge stores to an I/O register.
    pub(in crate::gba) fn stores_io(&self) -> bool {
        self.board.held.is_some_and(|tx| {
            tx.due == self.board.tick && tx.region() == Region::Io && tx.req.kind.is_write()
        })
    }

    /// Run every edge before `limit` that leaves the devices alone.
    pub(in crate::gba) fn run_quiet(&mut self, limit: u64, out: &mut dyn FrameSink) {
        let end = self.devices_end(limit);
        if self.board.tick >= end {
            return;
        }
        let deadline = self.devices.cart.next_deadline();
        let facts = out.wants_gba_guest_facts();
        while self.board.tick < end {
            let mut watch = if facts {
                out.gba_memory_watch()
            } else {
                Some(GbaMemoryWatch::default())
            };
            if self.cpu_alone()
                && let Some(watch) = watch.take()
                && self.run_cpu(end, None, watch)
            {
                if self.stays_quiet(deadline) {
                    continue;
                }
                break;
            }
            if let Some(watch) = watch
                && self.run_dma(end, watch)
            {
                continue;
            }
            let next = self.idle_until(end);
            if next > self.board.tick {
                self.skip_to(next);
                continue;
            }
            if self.touches_io() {
                self.run_sound(self.board.tick, out);
            }
            let (phase, io_write) = self.quiet_bus(out);
            if io_write {
                let edge = self.firmware.power.edge(self.board.tick);
                let wire = self.devices.sio.resolve_detached(false);
                self.post_sio(edge, wire, phase.oscillator);
            }
            self.finish_edge(&phase, &mut None);
            if io_write || !self.stays_quiet(deadline) {
                break;
            }
        }
        self.settle(out);
    }

    /// Whether the last bus effect left the end of the stretch where it was.
    pub(in crate::gba) fn stays_quiet(&self, deadline: Option<GbaCut>) -> bool {
        self.board.irq.settled() && self.devices.cart.next_deadline() == deadline
    }

    /// Bring the lazily run devices to the cut after a stretch.
    pub(in crate::gba) fn settle(&mut self, out: &mut dyn FrameSink) {
        let last = self.board.tick - 1;
        self.settle_video(last, out);
        self.run_sound(last, out);
        self.devices.sound.clock_psg(MasterCycle(last));
    }

    /// Whether the next edge completes an I/O access.
    fn touches_io(&self) -> bool {
        self.board
            .held
            .is_some_and(|tx| tx.due == self.board.tick && tx.region() == Region::Io)
    }

    /// Run the sound edges up to the one of oscillator cycle `last`, in the
    /// order of [`Machine::step`]: a window closes and its sample leaves
    /// before a PWM latch on the same edge.
    fn run_sound(&mut self, last: u64, out: &mut dyn FrameSink) {
        let power = self.firmware.power;
        loop {
            let sound = &mut self.devices.sound;
            let window = sound.next_window_edge();
            let latch = sound.next_deadline().filter(|latch| latch.0 <= last);
            if window <= power.edge(latch.map_or(last, |latch| latch.0)) {
                self.publish_audio(window, out);
            } else if let Some(latch) = latch {
                sound.latch_pwm(latch);
            } else {
                return;
            }
        }
    }

    /// Pass wait states that [`Machine::idle_until`] found empty.
    pub(in crate::gba) fn skip_to(&mut self, next: u64) {
        if !self.prefetch_blocked() {
            self.board.prefetch.skip(next - self.board.tick);
        }
        self.dma.activate(next - 1);
        self.board.tick = next;
    }

    /// The first oscillator cycle, not before the current one, with work for
    /// any device, the sound unit included.
    pub(in crate::gba) fn quiet_end(&self, limit: u64) -> u64 {
        let sound = &self.devices.sound;
        self.devices_end(limit.min(sound.next_window_edge()))
            .min(sound.next_deadline().map_or(u64::MAX, |cycle| cycle.0))
    }

    /// The first oscillator cycle, not before the current one, that needs
    /// [`Machine::step`].
    fn devices_end(&self, limit: u64) -> u64 {
        let tick = self.board.tick;
        let power = self.firmware.power;
        if tick == 0 || power.waiting() || !self.board.irq.settled() {
            return tick;
        }
        let edge = [
            limit,
            self.devices
                .cart
                .next_deadline()
                .map_or(u64::MAX, GbaCut::edge),
            self.board.inputs[0].map_or(u64::MAX, |input| input.edge),
            self.board.mutation.map_or(u64::MAX, |write| write.edge),
            self.cheats.pending.map_or(u64::MAX, |set| set.at),
        ]
        .into_iter()
        .fold(u64::MAX, u64::min);
        // An edge between two oscillator edges is a step of its own.
        edge.saturating_sub(power.offset)
            .div_ceil(CYCLE)
            .min(self.devices.ppu.next_strobe().0)
            .min(self.timers.next_event())
            .min(self.devices.sio.next_clock())
    }

    /// The first cycle from the current one to `end` with work for the CPU, DMA or the
    /// prefetch unit. The cycles before it only count wait states.
    pub(in crate::gba) fn idle_until(&self, end: u64) -> u64 {
        let at = self.board.tick;
        let power = self.firmware.power;
        let dma = &self.dma;
        if dma.startup.is_some()
            || dma.drain.is_some()
            || power.halt_at.is_some()
            || power.halt_wake_at.is_some()
            || power.halted && self.board.irq.wake
        {
            return at;
        }
        let mut next = end;
        let mut cpu_waits = power.halted;
        if let Some(tx) = &self.board.held {
            next = next.min(tx.due);
            cpu_waits |= tx.dma_channel.is_none() || self.board.posted.is_some();
        } else {
            if dma.unit.is_some() || dma.segment.is_some() || dma.ready().is_some() {
                return at;
            }
            next = dma
                .channels
                .iter()
                .filter_map(|channel| channel.ready)
                .fold(next, u64::min);
        }
        if !cpu_waits {
            if self.board.posted.is_some() {
                return at;
            }
            next = next.min(self.cpu.now());
        }
        if next > at && !self.prefetch_blocked() {
            next = next.min(at.saturating_add(self.board.prefetch.countdown()));
        }
        next.max(at)
    }

    /// The CPU or DMA owns the Game Pak bus.
    pub(in crate::gba) fn prefetch_blocked(&self) -> bool {
        self.board
            .held
            .as_ref()
            .is_some_and(|tx| !tx.prefetch && tx.region().cartridge())
    }

    /// Whether the CPU is next to act, or waits for its own transfer, with
    /// no DMA in sight.
    fn cpu_alone(&self) -> bool {
        let power = self.firmware.power;
        let dma = &self.dma;
        self.board.posted.is_none()
            && self
                .board
                .held
                .map_or(self.cpu.now() == self.board.tick, |tx| {
                    tx.dma_channel.is_none() && tx.index == 0
                })
            && !power.halted
            && power.halt_at.is_none()
            && power.halt_wake_at.is_none()
            && dma.startup.is_none()
            && dma.drain.is_none()
            && dma.unit.is_none()
            && dma.segment.is_none()
            && dma
                .channels
                .iter()
                .all(|channel| channel.ready.is_none() && !channel.runnable)
    }

    /// Run the CPU ahead to `end`, or to the first access that memory alone
    /// cannot answer before it. That access is left granted. Returns false
    /// if it is the one already held.
    fn run_cpu(
        &mut self,
        end: u64,
        undo: Option<&mut Vec<Overwritten>>,
        watch: GbaMemoryWatch<'_>,
    ) -> bool {
        let inputs = GbaInputs {
            irq: Received {
                level: u8::from(self.board.irq.pin),
                since: self.board.irq.pin_since,
                edge_id: 0,
            },
        };
        let held = self.board.held.take();
        let context = self.cpu.bus_context();
        let mut port = MemoryPort {
            pc: context.pc,
            thumb: context.thumb,
            ppu: &self.devices.ppu,
            dma: &self.dma,
            post: self.firmware.post,
            end,
            direct: false,
            result: None,
            undo,
            watch,
            prefetched: self.board.tick - 1,
            power: self.firmware.power,
            console: self.identity.console,
            video_mapping: self.devices.ppu.begin_read().mode(),
            board: &mut self.board,
            ewram: &mut self.ewram,
            iwram: &mut self.iwram,
            bios: &self.bios,
            protected: &mut self.firmware.protected_word,
            cart: &mut self.devices.cart,
        };
        let step = Limit {
            until: end,
            steps: 1,
        };
        if let Some(tx) = held {
            port.result = port.answer(tx);
            if port.result.is_none() {
                self.board.held = held;
                return false;
            }
            port.board.context = self.cpu.bus_context().into();
            self.cpu.run(&mut port, &inputs, step);
        }
        while self.cpu.now() < end && port.board.held.is_none() {
            port.direct = true;
            self.cpu.run(
                &mut port,
                &inputs,
                Limit {
                    until: end,
                    steps: u32::MAX,
                },
            );
            if !port.direct {
                // The access waits for the whole bus decode.
                port.board.context = self.cpu.bus_context().into();
                self.cpu.run(&mut port, &inputs, step);
            }
        }
        let tick = port.board.held.map_or(end, |tx| tx.grant + 1);
        port.prefetch_to(tick - 1);
        self.board.context = self.cpu.bus_context().into();
        self.board.tick = tick;
        true
    }

    /// Finish the held DMA read and the units behind it that end before `end`,
    /// except the last one of the burst, and start the next read. Returns
    /// false if there is none.
    ///
    /// It covers bursts from RAM or plain ROM to RAM that own the bus alone:
    /// the CPU waits for it or is halted, and no other channel is due.
    /// Clocks and data are those of [`Machine::start_dma`], `Board::begin`,
    /// `effect` and `complete_dma`. The only guest fact of such a burst is
    /// that it writes work RAM.
    fn run_dma(&mut self, end: u64, mut watch: GbaMemoryWatch<'_>) -> bool {
        let Some((index, mut n, mut read_end)) = self.dma_alone() else {
            return false;
        };
        let ch = usize::from(index);
        let size = self.dma.channels[ch].size();
        let count = if size == Size::Long { 2 } else { 1 };
        let mut at = None;
        loop {
            let channel = self.dma.channels[ch];
            if channel.remaining <= 1 || channel.control & 0x8000 == 0 {
                break;
            }
            let (source, dest) = (aligned(channel.source, size), aligned(channel.dest, size));
            let Some(write) = self.dma_ram_clocks(dest, count) else {
                break;
            };
            let done = read_end + u64::from(write);
            if done >= end {
                break;
            }
            let region = Region::at(source, self.board.wram);
            let read = match region {
                _ if source < 0x0200_0000 => break,
                Region::Ewram | Region::Iwram => self.dma_ram(region, source, size, None),
                Region::Rom(_) => {
                    let first = if n {
                        (source >> 1) & 0x00ff_ffff
                    } else {
                        self.board.pak_latch
                    };
                    let Some(data) = pak_data(&self.devices.cart, first, count) else {
                        break;
                    };
                    self.board.pak_latch = (first + u32::from(count)) & 0x00ff_ffff;
                    self.dma.pak_sequential = true;
                    data
                }
                _ => break,
            };
            let data = if size == Size::Word {
                read * 0x1_0001
            } else {
                read
            };
            self.dma.channels[ch].data = data;
            self.board.dma_latch = data;
            let lanes = if size == Size::Word {
                (data >> (8 * (channel.dest & 2))) & 0xffff
            } else {
                data
            };
            let region = Region::at(dest, self.board.wram);
            self.dma_ram(region, dest, size, Some(lanes));
            if let Some(written) = &mut watch.written {
                let (byte, mask) = written_bits(region == Region::Iwram, dest, size);
                written[byte] |= mask;
            }
            // The write, and the read before it unless that was held.
            self.dma.seq = self.dma.seq.wrapping_add(1 + u32::from(at.is_some()));
            let irq = self.dma.complete_unit(index, size);
            debug_assert_eq!(irq, 0);
            at = Some(done);

            // The next read, granted as the write ends.
            let next = self.dma.channels[ch];
            n = !self.dma.pak_sequential || next.follows_block_end(self.board.wram);
            let source = aligned(next.source, size);
            let clocks = match Region::at(source, self.board.wram) {
                Region::Rom(window) => {
                    let first = pak_wait(self.board.waitcnt, window, !n);
                    let second = pak_wait(self.board.waitcnt, window, true);
                    Some(if count == 2 { first + second } else { first })
                }
                _ => self.dma_ram_clocks(source, count),
            };
            let Some(clocks) = clocks else {
                break;
            };
            read_end = done + u64::from(clocks);
        }
        let Some(at) = at else {
            return false;
        };
        // A Game Pak source stopped the prefetch stream when it began.
        self.board.run_prefetch(
            &mut self.devices.cart,
            self.firmware.power,
            self.board.tick - 1,
            at,
        );
        self.board.held = None;
        self.board.last_dma = true;
        self.dma.unit = Some(index);
        let source = self.dma.channels[ch].source;
        self.start_dma(at, index, source, size, None, &mut None);
        self.board.tick = at + 1;
        true
    }

    /// The channel, burst start and end of a held DMA read that nothing but
    /// the end of a stretch can keep from its next unit.
    fn dma_alone(&self) -> Option<(u8, bool, u64)> {
        let tx = self.board.held.as_ref()?;
        let index = tx.dma_channel?;
        let (power, dma) = (self.firmware.power, &self.dma);
        let channel = &dma.channels[usize::from(index)];
        let cpu_waits = if power.halted {
            !self.board.irq.wake
        } else {
            self.board.posted.is_some()
        };
        let alone = cpu_waits
            && tx.index == 0
            && tx.req.kind == CycleKind::Read
            && tx.req.addr == channel.source
            && tx.req.size == channel.size()
            && power.halt_at.is_none()
            && power.halt_wake_at.is_none()
            && !self.board.lock
            && dma.segment == Some(index)
            && dma.startup.is_none()
            && dma.drain.is_none()
            && dma.ready() == Some(index)
            && dma.channels.iter().all(|other| other.ready.is_none());
        alone.then_some((index, tx.n, tx.end?))
    }

    /// Clocks of a DMA access of `count` halfwords, or of one word, to RAM.
    fn dma_ram_clocks(&self, addr: u32, count: u8) -> Option<u8> {
        match Region::at(addr, self.board.wram) {
            Region::Iwram => Some(1),
            Region::Ewram => {
                let wait = self.board.wait(Region::Ewram, false, self.identity.console);
                (wait != 0).then_some(wait * count)
            }
            _ => None,
        }
    }

    fn dma_ram(&mut self, region: Region, addr: u32, size: Size, write: Option<u32>) -> u32 {
        let (ram, mask) = if region == Region::Iwram {
            (&mut self.iwram, 0x7fff)
        } else {
            (&mut self.ewram, 0x3ffff)
        };
        ram_access(ram, (addr & mask) as usize, size, write)
    }

    /// The bus phase of [`Machine::step`] without its device phases. Also
    /// returns whether an I/O write may have scheduled device work.
    pub(in crate::gba) fn quiet_bus(&mut self, out: &mut dyn FrameSink) -> (BusPhase, bool) {
        let at = self.board.tick;
        let irq = self.prefetch_edge(at, &mut None);
        self.board.irq.request(irq);
        let mut phase = BusPhase {
            oscillator: true,
            gated: false,
            result: None,
        };
        let Some(tx) = self.board.held.as_ref().filter(|tx| tx.due == at) else {
            return (phase, false);
        };
        let region = tx.region();
        let io_write = region == Region::Io && tx.req.kind.is_write();
        if matches!(region, Region::Video(_) | Region::Io) {
            self.settle_video(at, out);
        }
        phase.result = self.apply_held(at, out, &mut None);
        if io_write {
            let edge = self.firmware.power.edge(at);
            if let Some(ports) = &mut self.log_ports {
                ports.drain(edge, out);
            }
            phase.gated = self.firmware.power.stopped;
            if phase.gated {
                self.devices.sound.enter_stop_at(GbaCut::new(edge));
            }
        }
        (phase, io_write)
    }

    fn settle_video(&mut self, at: u64, out: &mut dyn FrameSink) {
        let cycle = MasterCycle(at);
        if self.devices.ppu.settled_cycle() < cycle {
            let mut pixels = PixelOutput::new(out, self.firmware.power);
            let signals = self.devices.ppu.advance_edge(cycle, &mut pixels);
            debug_assert_eq!(signals, top_agb_ppu::ports::PpuSignals::default());
        }
    }
}

impl Board {
    /// Run the prefetch clocks after `from` up to `to`, while no access holds
    /// the Game Pak bus.
    fn run_prefetch(&mut self, cart: &mut Slot, power: Power, from: u64, to: u64) {
        let enabled = self.waitcnt & WAIT_PREFETCH != 0;
        let image = &*cart;
        if !self
            .prefetch
            .advance(to - from, enabled, &mut self.pak_latch, |addr, len| {
                image.plain_run(addr, len)
            })
        {
            self.step_prefetch(cart, power, from, to, enabled);
        }
    }

    /// [`Self::run_prefetch`] for a cartridge that has to see each read.
    #[cold]
    fn step_prefetch(
        &mut self,
        cart: &mut Slot,
        power: Power,
        mut from: u64,
        to: u64,
        enabled: bool,
    ) {
        while from < to {
            let idle = self.prefetch.countdown().min(to - from);
            self.prefetch.skip(idle);
            from += idle;
            if from < to {
                from += 1;
                let latch = &mut self.pak_latch;
                self.prefetch.step(enabled, |read| {
                    prefetch_beat(cart, latch, power, from, read, &mut None).data
                });
            }
        }
    }
}

/// Where [`GbaMemoryWatch::written`] keeps an aligned RAM access: the index of
/// its byte and the bits in it.
const fn written_bits(iwram: bool, addr: u32, size: Size) -> (usize, u8) {
    let offset = if iwram {
        0x40000 + (addr & 0x7fff)
    } else {
        addr & 0x3ffff
    } as usize;
    (offset / 8, ((1_u8 << size as u8) - 1) << (offset & 7))
}

/// The CPU's bus while nothing else can act before `end`: a memory access
/// completes in the call that grants it.
struct MemoryPort<'a> {
    end: u64,
    /// Only [`Self::shortcut`] may answer. Cleared when it cannot, and the
    /// CPU then asks again with the bus context of that access.
    direct: bool,
    /// The CPU's program counter, which gates the BIOS and the Game Pak
    /// turnaround, and its state.
    pc: u32,
    thumb: bool,
    ppu: &'a AgbPpu,
    dma: &'a Dma,
    post: bool,
    /// The transfer that was held when the CPU's turn began.
    result: Option<(u32, Cycle)>,
    /// Collects overwritten RAM for a seat that may have to fall back.
    undo: Option<&'a mut Vec<Overwritten>>,
    /// Accesses that must go through the whole bus decode to be reported.
    watch: GbaMemoryWatch<'a>,
    /// The last cycle whose prefetch clock has run. It may lie behind the CPU
    /// until [`Self::prefetch_to`].
    prefetched: u64,
    power: Power,
    console: GbaConsole,
    video_mapping: u8,
    board: &'a mut Board,
    ewram: &'a mut MemBlock,
    iwram: &'a mut MemBlock,
    bios: &'a [u8],
    protected: &'a mut u32,
    cart: &'a mut Slot,
}

impl MemoryPort<'_> {
    /// Bring the prefetch stream to `cycle`. Nothing but a Game Pak access
    /// reads it or moves it otherwise, so other accesses leave it behind.
    #[inline]
    fn prefetch_to(&mut self, cycle: u64) {
        if self.prefetched < cycle {
            self.board
                .run_prefetch(self.cart, self.power, self.prefetched, cycle);
            self.prefetched = cycle;
        }
    }

    fn ram(&mut self, iwram: bool, addr: u32, size: Size, write: Option<u32>) -> u32 {
        let (ram, mask) = if iwram {
            (&mut *self.iwram, 0x7fff)
        } else {
            (&mut *self.ewram, 0x3ffff)
        };
        let addr = (addr & mask) as usize;
        if write.is_some() {
            if let Some(undo) = &mut self.undo {
                let addr = addr & !3;
                let word = ram_access(ram, addr, Size::Long, None);
                undo.push(Overwritten { iwram, addr, word });
            }
        }
        ram_access(ram, addr, size, write)
    }

    /// Whether a RAM access raises a guest fact, as in
    /// [`Machine::observe_guest_access`]. Records the bytes it writes.
    fn reports_ram(&mut self, iwram: bool, req: &CycleReq) -> bool {
        if self.reports_misaligned(req) {
            return true;
        }
        let Some(written) = &mut self.watch.written else {
            return false;
        };
        let (byte, mask) = written_bits(iwram, aligned(req.addr, req.size), req.size);
        let bits = &mut written[byte];
        if req.kind.is_write() {
            *bits |= mask;
            false
        } else {
            req.kind != CycleKind::Fetch && *bits & mask != mask
        }
    }

    fn reports_misaligned(&self, req: &CycleReq) -> bool {
        self.watch.misaligned_word
            && req.addr & 3 != 0
            && req.size == Size::Long
            && matches!(req.kind, CycleKind::Read | CycleKind::Write)
    }

    /// An opcode fetch that the prefetch unit does not have, as in
    /// [`Board::begin`] and [`Self::complete`]. Returns its clocks and data.
    fn fetch_rom(&mut self, req: &CycleReq, window: PakWindow, at: u64) -> Option<(u8, u32)> {
        let board = &mut *self.board;
        let addr = aligned(req.addr, req.size);
        if board.prefetch.force_n {
            return None;
        }
        let n = req.fc & 1 == 0 || addr & 0x1fffe == 0 || board.last_dma;
        let sequential = pak_wait(board.waitcnt, window, true);
        let mut clocks = pak_wait(board.waitcnt, window, !n);
        let count = if req.size == Size::Long { 2 } else { 1 };
        if count == 2 {
            clocks += sequential;
        }
        let end = at + u64::from(clocks);
        if end >= self.end {
            return None;
        }
        let first = if n {
            (addr >> 1) & 0x00ff_ffff
        } else {
            board.pak_latch
        };
        let data = pak_data(self.cart, first, count)?;
        board.pak_latch = (first + u32::from(count)) & 0x00ff_ffff;
        if board.waitcnt & WAIT_PREFETCH != 0 {
            board.prefetch.arm(
                addr.wrapping_add(req.size as u32),
                req.size,
                sequential * count,
            );
        } else {
            board.prefetch.stop(false, false);
        }
        self.prefetched = end;
        Some((clocks, data))
    }

    /// A data read from the Game Pak, which takes its bus from the prefetch
    /// unit, as in [`Board::begin`] and [`Self::complete`].
    fn read_rom(&mut self, req: &CycleReq, window: PakWindow, at: u64) -> Option<(u8, u32)> {
        self.prefetch_to(at);
        let board = &mut *self.board;
        let addr = aligned(req.addr, req.size);
        let n = req.fc & 1 == 0 || addr & 0x1fffe == 0 || board.last_dma;
        let in_rom = matches!(Region::at(self.pc, board.wram), Region::Rom(_));
        let count = if req.size == Size::Long { 2 } else { 1 };
        let mut clocks = pak_wait(board.waitcnt, window, !n);
        if count == 2 {
            clocks += pak_wait(board.waitcnt, window, true);
        }
        clocks += board.prefetch.turnaround(in_rom, self.thumb);
        let end = at + u64::from(clocks);
        if end >= self.end {
            return None;
        }
        let first = if n {
            (addr >> 1) & 0x00ff_ffff
        } else {
            board.pak_latch
        };
        let mut data = pak_data(self.cart, first, count)?;
        if req.size == Size::Byte {
            data = (data >> (8 * (addr & 1))) & 0xff;
        }
        board.pak_latch = (first + u32::from(count)) & 0x00ff_ffff;
        board.prefetch.stop(false, false);
        self.prefetched = end;
        Some((clocks, data))
    }

    /// An I/O read whose value no device can change before the stretch ends.
    /// The rest, and reads that leave a lane to the open bus, wait for the
    /// whole decode. So does a seat that runs ahead: another may still raise
    /// an interrupt or end a transfer under it.
    fn read_io(&self, addr: u32, size: Size) -> Option<u32> {
        if self.undo.is_some() || addr & 0x00ff_0000 != 0 {
            return None;
        }
        let offset = low_halfword(addr);
        let reply = match offset {
            0..=0x57 => self.ppu.peek_unsettled(offset, size),
            0xb0..=0xdf | 0x130..=0x133 | 0x200..=0x20b | 0x300..=0x303 => {
                read_mmio_lanes(offset, size, |lane| {
                    self.board.latched_io(self.dma, self.post, lane)
                })
            }
            _ => return None,
        };
        (reply.decoded_lanes == (1 << size as u8) - 1).then_some(reply.value)
    }

    /// Answer the common accesses without a [`Transfer`]: the Game Pak's ROM,
    /// the CPU's RAM, the BIOS from inside and latched I/O registers.
    fn shortcut(&mut self, req: &CycleReq, at: u64) -> Option<Cycle> {
        let (size, addr) = (req.size, aligned(req.addr, req.size));
        let (clocks, data) = match Region::at(req.addr, self.board.wram) {
            Region::Rom(window) if req.kind == CycleKind::Fetch => 'fetch: {
                self.prefetch_to(at);
                let Some(clocks) = self.board.prefetch.wait(addr, size) else {
                    break 'fetch self.fetch_rom(req, window, at)?;
                };
                let end = at + u64::from(clocks);
                if end >= self.end {
                    return None;
                }
                let data = if let Some(data) = self.board.prefetch.take(addr) {
                    data
                } else {
                    self.prefetch_to(end);
                    self.board.prefetch.take(addr).unwrap_or_default()
                };
                (clocks, data)
            }
            // From outside, the read is a fault that the slow way reports.
            Region::Bios
                if at + 1 < self.end
                    && matches!(req.kind, CycleKind::Fetch | CycleKind::Read)
                    && (size != Size::Long || addr == req.addr)
                    && Region::at(self.pc, self.board.wram) == Region::Bios =>
            {
                let data = read_bios(self.bios, self.protected, true, addr, size);
                (1, data)
            }
            Region::Io
                if at + 1 < self.end
                    && req.kind == CycleKind::Read
                    && (size != Size::Long || addr == req.addr) =>
            {
                (1, self.read_io(addr, size)?)
            }
            // The rare unaligned word goes the way that reports it.
            Region::Rom(window)
                if req.kind == CycleKind::Read && (size != Size::Long || addr == req.addr) =>
            {
                self.read_rom(req, window, at)?
            }
            Region::Iwram
                if at + 1 < self.end
                    && !matches!(req.kind, CycleKind::RmwRead | CycleKind::RmwWrite) =>
            {
                if self.reports_ram(true, req) {
                    return None;
                }
                let write = req.kind.is_write().then_some(req.data);
                (1, self.ram(true, addr, size, write))
            }
            Region::Ewram if !matches!(req.kind, CycleKind::RmwRead | CycleKind::RmwWrite) => {
                let clocks = self.board.wait(Region::Ewram, false, self.console);
                let clocks = if size == Size::Long {
                    2 * clocks
                } else {
                    clocks
                };
                if clocks == 0 || at + u64::from(clocks) >= self.end || self.reports_ram(false, req)
                {
                    return None;
                }
                let write = req.kind.is_write().then_some(req.data);
                (clocks, self.ram(false, addr, size, write))
            }
            _ => return None,
        };
        self.board.last_dma = false;
        let end = at + u64::from(clocks);
        Some(Cycle {
            grant: at,
            sample: SampleAt::None,
            effect: end,
            end,
            data,
            status: CycleStatus::Ok,
        })
    }

    /// Complete a granted transfer now if it ends in time.
    fn answer(&mut self, mut tx: Transfer) -> Option<(u32, Cycle)> {
        let end = tx.end.filter(|&end| end < self.end)?;
        let data = self.complete(&mut tx, end)?;
        let cycle = Cycle {
            grant: tx.grant,
            sample: SampleAt::None,
            effect: end,
            end,
            data,
            status: tx.status,
        };
        Some((tx.req.seq, cycle))
    }

    /// Complete a granted transfer at `end`, or leave everything as it was.
    ///
    /// Its arms mirror `effect` in `board.rs`; change both together.
    fn complete(&mut self, tx: &mut Transfer, end: u64) -> Option<u32> {
        let size = tx.req.size;
        let addr = aligned(tx.req.addr, size);
        let write = tx.req.kind.is_write().then_some(tx.req.data);
        let region = tx.region();
        let reported = match region {
            Region::Iwram | Region::Ewram => self.reports_ram(region == Region::Iwram, &tx.req),
            Region::Bios => {
                self.reports_misaligned(&tx.req)
                    || self.watch.protected_bios
                        && Region::at(tx.context.pc, tx.wram) != Region::Bios
            }
            _ => !tx.prefetch && self.reports_misaligned(&tx.req),
        };
        if reported {
            return None;
        }
        let data = match region {
            Region::Iwram => self.ram(true, addr, size, write),
            Region::Ewram => self.ram(false, addr, size, write),
            Region::Bios if write.is_none() => {
                read_bios(self.bios, self.protected, tx.in_bios(), addr, size)
            }
            Region::Rom(_) if tx.prefetch => {
                self.prefetch_to(end);
                if tx.buffered {
                    tx.data
                } else {
                    self.board.prefetch.take(tx.req.addr).unwrap_or_default()
                }
            }
            Region::Rom(_) if write.is_none() => {
                let first = if tx.n {
                    (addr >> 1) & 0x00ff_ffff
                } else {
                    self.board.pak_latch
                };
                let mut data = pak_data(self.cart, first, tx.count)?;
                if size == Size::Byte {
                    data = (data >> (8 * (addr & 1))) & 0xff;
                }
                self.board.pak_latch = (first + u32::from(tx.count)) & 0x00ff_ffff;
                // The transfer owns the Game Pak bus, so prefetch stands still.
                self.prefetched = end;
                tx.index = tx.count - 1;
                self.board.arm_prefetch(tx);
                data
            }
            _ => return None,
        };
        self.board.last_dma = false;
        if tx.req.kind == CycleKind::RmwWrite {
            self.board.lock = false;
        }
        Some(data)
    }
}

/// `count` halfwords of plain ROM from a latched address.
fn pak_data(cart: &Slot, first: u32, count: u8) -> Option<u32> {
    let low = u32::from(cart.plain_read(first)?);
    if count != 2 {
        return Some(low);
    }
    let high = cart.plain_read((first + 1) & 0x00ff_ffff)?;
    Some(low | u32::from(high) << 16)
}

impl Bus for MemoryPort<'_> {
    fn arm_execute(&mut self, _: MasterId, _: u64, _: u32, pc: u32) {
        self.pc = pc;
    }

    fn cycle(&mut self, req: &CycleReq) -> Access {
        let at = req.request.edge;
        if req.kind == CycleKind::Fetch {
            self.thumb = req.size == Size::Word;
        }
        if self.direct {
            if let Some(cycle) = self.shortcut(req, at) {
                return Access::Done(cycle);
            }
            self.direct = false;
            return Access::Posted;
        }
        self.prefetch_to(at);
        let context = self.board.context;
        let tx = self
            .board
            .begin(*req, context, at, None, self.console, self.video_mapping);
        if let Some((_, cycle)) = self.answer(tx) {
            return Access::Done(cycle);
        }
        self.board.held = Some(tx);
        Access::Granted(Timing {
            grant: at,
            sample: SampleAt::None,
            effect: tx.end,
            end: tx.end,
        })
    }

    fn finish(&mut self, _: MasterId, seq: u32) -> Finish {
        match self.result.take_if(|(token, _)| *token == seq) {
            Some((_, cycle)) => Finish::Done(cycle),
            None => Finish::Pending,
        }
    }

    fn granted(&self, _: MasterId, seq: u32) -> bool {
        self.result.is_some_and(|(token, _)| token == seq)
    }

    fn abandon(&mut self, _: MasterId, at: u64) -> u64 {
        at
    }

    fn dismiss(&mut self, _: MasterId, _: u64) {}

    fn until(&self) -> u64 {
        self.end
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal)
    }
}
