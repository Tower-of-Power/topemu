// SPDX-License-Identifier: MPL-2.0
//! Shared 5A22 DMA sequencer and channel registers.
//!
//! $420B arms MDMA after one CPU cycle and $420C supplies the HDMA enable
//! mask. Each $43x0–$43xA row holds DMAP, BBAD, A1T/A1B, DAS/DASB, A2A
//! and NLTR. DAS is the MDMA count and the HDMA indirect pointer.
//!
//! 1. Grants follow channel order. A sampled HDMA request takes the next
//!    byte boundary and cancels overlapping MDMA channels.
//! 2. HDMA first transfers data for all channels, then advances the line
//!    counters and fetches new descriptors. The descriptor probe occupies
//!    a byte slot even if the remaining count keeps the old descriptor.
//! 3. Refresh pauses a running phase and leaves its countdown intact.
//! 4. The Rev 1 collision latch and S-CPU-A INIDISP latch are provisional
//!    witnesses for U-1505. The latter lasts until the next nonzero MDMAEN
//!    write, the next frame initialization, or reset. U-1506 and U-1507
//!    track the bus decode and HDMA reload alternatives.
//!
//! ## References
//!
//! - `board.rs:244–449` for transfer phases, register state, and revision failures.
//! - ADR-0028 same-instant policy for request sampling and strobe order.

use super::{
    board::CpuStepping,
    fault_probe::{BusAccess, FaultEvent},
    machine::{BusBeat, Machine, blocked, wram_offset},
    ppu::Raster,
    witness::BusSource,
};
use top_state::{pod_enum, pod_struct};
use top_time::Time;

const BYTE: u8 = 8;
const HALF: u8 = 4;
const PATTERNS: [[u8; 4]; 8] = [
    [0, 0, 0, 0],
    [0, 1, 0, 1],
    [0, 0, 0, 0],
    [0, 0, 1, 1],
    [0, 1, 2, 3],
    [0, 1, 0, 1],
    [0, 0, 0, 0],
    [0, 0, 1, 1],
];
const UNIT: [u8; 8] = [1, 2, 2, 4, 4, 4, 2, 4];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Phase {
    #[default]
    Idle,
    Align,
    Global,
    Channel,
    Read,
    Write,
    Release,
    Hdma,
    Halt,
}
pod_enum!(Phase: u8 {
    Idle = 0, Align = 1, Global = 2, Channel = 3, Read = 4, Write = 5, Release = 6,
    Hdma = 7, Halt = 8
});

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum HdmaPhase {
    #[default]
    Align,
    Global,
    ReadData,
    WriteData,
    ReadCounter,
    CommitCounter,
    ReadLow,
    CommitLow,
    ReadHigh,
    CommitHigh,
}
pod_enum!(HdmaPhase: u8 {
    Align = 0, Global = 1, ReadData = 2, WriteData = 3, ReadCounter = 4,
    CommitCounter = 5, ReadLow = 6, CommitLow = 7, ReadHigh = 8, CommitHigh = 9
});

#[derive(Clone, Copy, Default)]
struct Request {
    at: u64,
    mask: u8,
    init: bool,
}
pod_struct!(Request { 1 => at: u64, 2 => mask: u8, 3 => init: bool });

#[derive(Clone, Copy)]
struct Hdma {
    enable: u8,
    finished: u8,
    transfer: u8,
    pending: Option<Request>,
    active: Option<Request>,
    todo: u8,
    phase: HdmaPhase,
    index: u8,
    resume: Phase,
    inidisp: bool,
}

impl Hdma {
    /// No channel enabled and no request sampled. [`Dma::reset`] returns here.
    const IDLE: Self = Self {
        // HDMAEN ($420C) clears.
        enable: 0,
        finished: 0,
        transfer: 0,
        pending: None,
        active: None,
        // The sequencer enters at its alignment phase.
        todo: 0,
        phase: HdmaPhase::Align,
        index: 0,
        resume: Phase::Idle,
        // Reset ends the S-CPU-A INIDISP latch (note 4, U-1505).
        inidisp: false,
    };
}

pod_struct!(Hdma {
    1 => enable: u8, 2 => finished: u8, 3 => transfer: u8,
    4 => pending: Option<Request>, 5 => active: Option<Request>,
    6 => todo: u8, 7 => phase: HdmaPhase, 8 => index: u8, 9 => resume: Phase,
    10 => inidisp: bool,
});

/// Side-effect-free image of one channel at a debugger cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent channel signals.
pub struct DmaChannel {
    pub registers: [u8; 12],
    pub mdma_enabled: bool,
    pub mdma_active: bool,
    pub hdma_enabled: bool,
    pub hdma_requested: bool,
    pub hdma_active: bool,
    pub hdma_finished: bool,
    pub hdma_transfer: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Dma {
    channels: [[u8; 12]; 8],
    pub(super) mask: u8,
    pub(super) phase: Phase,
    clocks: u8,
    elapsed: u32,
    speed: u8,
    data: u8,
    index: u8,
    hdma: Hdma,
}

pod_struct!(Dma {
    1 => channels: [[u8; 12]; 8], 2 => mask: u8, 3 => phase: Phase,
    4 => clocks: u8, 5 => elapsed: u32, 6 => speed: u8, 7 => data: u8, 8 => index: u8,
    9 => hdma: Hdma,
});

impl Default for Dma {
    fn default() -> Self {
        Self {
            channels: [[0xff; 12]; 8],
            mask: 0,
            phase: Phase::Idle,
            clocks: 0,
            elapsed: 0,
            speed: 6,
            data: 0,
            index: 0,
            hdma: Hdma::IDLE,
        }
    }
}

impl Dma {
    #[must_use]
    pub(super) fn valid(&self, master: u64) -> bool {
        self.index < 4
            && self.elapsed <= 8_388_608
            && matches!(self.speed, 6 | 8 | 12)
            && self.clocks <= 12
            && (matches!(self.phase, Phase::Idle | Phase::Halt) == (self.clocks == 0))
            && (self.phase != Phase::Halt || (self.hdma.pending.is_none() && self.mask == 0))
            && (self.mask != 0
                || !matches!(
                    self.phase,
                    Phase::Read | Phase::Write | Phase::Channel | Phase::Global | Phase::Align
                ))
            && self.valid_hdma(master)
    }

    fn valid_hdma(&self, master: u64) -> bool {
        let h = &self.hdma;
        if h.pending
            .is_some_and(|request| request.mask == 0 || request.at >= master)
        {
            return false;
        }
        let Some(request) = h.active else {
            return self.phase != Phase::Hdma && h.resume == Phase::Idle;
        };
        if self.phase != Phase::Hdma
            || request.at >= master
            || h.todo & !request.mask != 0
            || !matches!(
                h.resume,
                Phase::Idle | Phase::Global | Phase::Channel | Phase::Read | Phase::Release
            )
            || matches!(h.resume, Phase::Global | Phase::Channel | Phase::Read) && self.mask == 0
        {
            return false;
        }
        let Some(ch) = self.channels.get(channel(h.todo)) else {
            return false;
        };
        if matches!(h.phase, HdmaPhase::ReadData | HdmaPhase::WriteData) {
            !request.init && h.index < UNIT[usize::from(ch[0] & 7)]
        } else {
            h.index == 0
        }
    }

    pub(super) fn reset(&mut self) {
        *self = Self {
            channels: self.channels,
            ..Self::default()
        };
    }

    /// If the active DMA/HDMA phase will issue an A-bus read on this master
    /// edge, return the 24-bit A-bus address before executing the strobe.
    #[must_use]
    pub(super) fn pending_a_bus_read(&self) -> Option<u32> {
        if self.clocks != 1 {
            return None;
        }
        match self.phase {
            Phase::Read => {
                let ch = self.channels.get(self.channel())?;
                if ch[0] & 0x80 != 0 {
                    return None;
                }
                let addr = bank_address(ch, 2, 4);
                (!blocked(addr)).then_some(addr)
            }
            Phase::Hdma => {
                self.hdma.active?;
                let ch = self.channels.get(channel(self.hdma.todo))?;
                match self.hdma.phase {
                    HdmaPhase::ReadData => {
                        if ch[0] & 0x80 != 0 {
                            return None;
                        }
                        let (low, bank) = if ch[0] & 0x40 != 0 { (5, 7) } else { (8, 4) };
                        let addr = bank_address(ch, low, bank);
                        (!blocked(addr)).then_some(addr)
                    }
                    HdmaPhase::ReadCounter | HdmaPhase::ReadLow | HdmaPhase::ReadHigh => {
                        let addr = bank_address(ch, 8, 4);
                        (!blocked(addr)).then_some(addr)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn register(address: u16) -> Option<(usize, usize)> {
        let reg = address & 0x0f;
        let channel = usize::from((address >> 4) & 7);
        match reg {
            0..=11 => Some((channel, usize::from(reg))),
            15 => Some((channel, 11)),
            _ => None,
        }
    }

    #[must_use]
    pub(super) fn peek(&self, address: u16, mdr: u8) -> u8 {
        Self::register(address).map_or(mdr, |(ch, reg)| self.channels[ch][reg])
    }

    #[must_use]
    pub(super) fn channel_view(&self, channel: usize) -> Option<DmaChannel> {
        self.channels
            .get(channel)
            .map(|&registers| self.view(channel, registers))
    }

    pub(super) fn channels_view(&self) -> [DmaChannel; 8] {
        core::array::from_fn(|channel| self.view(channel, self.channels[channel]))
    }

    fn view(&self, channel: usize, registers: [u8; 12]) -> DmaChannel {
        let bit = 1 << channel;
        let h = &self.hdma;
        DmaChannel {
            registers,
            mdma_enabled: self.mask & bit != 0,
            mdma_active: matches!(self.phase, Phase::Channel | Phase::Read | Phase::Write)
                && self.channel() == channel,
            hdma_enabled: h.enable & bit != 0,
            hdma_requested: h.pending.is_some_and(|request| request.mask & bit != 0),
            hdma_active: h.active.is_some() && self::channel(h.todo) == channel,
            hdma_finished: h.finished & bit != 0,
            hdma_transfer: h.transfer & bit != 0,
        }
    }

    pub(super) fn write(&mut self, address: u16, value: u8) {
        if let Some((ch, reg)) = Self::register(address) {
            self.channels[ch][reg] = value;
        }
    }

    #[must_use]
    pub(super) const fn inidisp_pending(&self) -> bool {
        self.hdma.inidisp
    }

    pub(super) fn arm(&mut self, mask: u8) {
        self.mask = if mask != 0 && core::mem::take(&mut self.hdma.inidisp) {
            0
        } else {
            mask
        };
    }

    pub(super) const fn hdma_enabled(&self) -> bool {
        self.hdma.enable != 0
    }

    pub(super) const fn has_pending_hdma(&self) -> bool {
        self.hdma.pending.is_some()
    }

    pub(super) const fn idle_clocks(&self) -> u8 {
        self.clocks.saturating_sub(1)
    }

    pub(super) fn advance_idle(&mut self, delta: u8) {
        self.elapsed += u32::from(delta);
        self.clocks -= delta;
    }

    pub(super) fn enable_hdma(&mut self, mask: u8) {
        self.hdma.enable = mask;
    }

    pub(super) fn sample_hdma(
        &mut self,
        now: u64,
        line_start: u64,
        beam: Raster,
        cpu: CpuStepping,
    ) {
        let offset = u16::from(line_start.to_le_bytes()[0] & 7);
        let init_clock = if cpu == CpuStepping::SCpuRev1 {
            20 - offset
        } else {
            12 + offset
        };
        let init = beam.v == 0 && beam.h == init_clock;
        if init {
            self.hdma.finished = 0;
            self.hdma.transfer = 0;
            self.hdma.inidisp = false;
        }
        let line = beam.h == 1104 && beam.v < beam.display_end;
        if (init || line) && self.hdma.enable != 0 && self.phase != Phase::Halt {
            self.hdma.pending = Some(Request {
                at: now,
                mask: self.hdma.enable,
                init,
            });
        }
    }

    pub(super) fn start(&mut self, now: u64, speed: u8) {
        self.schedule(Phase::Align, alignment(now));
        self.elapsed = 0;
        self.speed = speed;
    }

    #[must_use]
    fn channel(&self) -> usize {
        // The trailing-zero count fits in the low byte, including the zero-mask sentinel.
        channel(self.mask)
    }

    fn schedule(&mut self, phase: Phase, clocks: u8) {
        self.phase = phase;
        self.clocks = clocks;
    }

    fn schedule_hdma(&mut self, phase: HdmaPhase, clocks: u8) {
        self.hdma.phase = phase;
        self.schedule(Phase::Hdma, clocks);
    }

    fn release(&mut self) {
        let modulo = (self.elapsed % u32::from(self.speed)).to_le_bytes()[0];
        self.schedule(Phase::Release, self.speed - modulo);
    }

    fn finish_byte(&mut self) {
        let channel = self.channel();
        let ch = &mut self.channels[channel];
        if ch[0] & 8 == 0 {
            let address = word(ch, 2);
            let address = if ch[0] & 0x10 == 0 {
                address.wrapping_add(1)
            } else {
                address.wrapping_sub(1)
            };
            set_word(ch, 2, address);
        }
        let count = word(ch, 5).wrapping_sub(1);
        set_word(ch, 5, count);
        if count == 0 {
            self.mask &= !(1 << channel);
            self.index = 0;
            if self.mask == 0 {
                self.release();
            } else {
                self.schedule(Phase::Channel, BYTE);
            }
        } else {
            self.index = (self.index + 1) & 3;
            self.schedule(Phase::Read, HALF);
        }
    }

    #[must_use]
    pub(super) fn grant_hdma(&mut self, now: u64, speed: u8) -> bool {
        let Some(request) = self.hdma.pending.take() else {
            return false;
        };
        let current = self.channel();
        self.mask &= !request.mask;
        let mut resume = self.phase;
        if resume != Phase::Idle && self.mask == 0 {
            resume = Phase::Release;
        } else if resume == Phase::Read && current != self.channel() {
            self.index = 0;
            resume = Phase::Channel;
        }
        self.hdma.resume = resume;
        self.hdma.active = Some(request);
        self.hdma.todo = request.mask;
        self.hdma.index = 0;
        if resume == Phase::Idle {
            self.elapsed = 0;
            self.speed = speed;
            self.schedule_hdma(HdmaPhase::Align, alignment(now));
        } else {
            self.schedule_hdma(HdmaPhase::Global, BYTE);
        }
        true
    }

    fn finish_hdma(&mut self) {
        self.hdma.active = None;
        match self.hdma.resume {
            Phase::Global => self.schedule(Phase::Global, BYTE),
            Phase::Channel => self.schedule(Phase::Channel, BYTE),
            Phase::Read => self.schedule(Phase::Read, HALF),
            _ => self.release(),
        }
        self.hdma.resume = Phase::Idle;
    }

    fn next_data(&mut self, mask: u8) {
        self.hdma.todo = mask;
        self.hdma.index = 0;
        if mask == 0 {
            // The counter pass starts only after all channels' data effects.
            self.next_counter_pass();
        } else {
            self.schedule_hdma(HdmaPhase::ReadData, HALF);
        }
    }

    fn next_counter_pass(&mut self) {
        if let Some(request) = self.hdma.active {
            self.next_counter(request.mask & !self.hdma.finished, request.init);
        }
    }

    fn next_counter(&mut self, mask: u8, init: bool) {
        self.hdma.todo = mask;
        if mask == 0 {
            self.finish_hdma();
            return;
        }
        let ch = &mut self.channels[channel(mask)];
        if init {
            let address = word(ch, 2);
            set_word(ch, 8, address);
        } else {
            ch[10] = ch[10].wrapping_sub(1);
        }
        self.schedule_hdma(HdmaPhase::ReadCounter, HALF);
    }

    fn commit_counter(&mut self, request: Request, index: usize) {
        let bit = 1 << index;
        let ch = &mut self.channels[index];
        if !request.init && ch[10] & 0x7f != 0 {
            self.hdma.transfer = (self.hdma.transfer & !bit) | ((ch[10] >> 7) << index);
            self.next_counter(self.hdma.todo & !bit, false);
            return;
        }
        step_word(ch, 8);
        ch[10] = self.data;
        self.hdma.transfer |= bit;
        if ch[10] == 0 {
            self.hdma.finished |= bit;
        }
        if ch[0] & 0x40 == 0 {
            self.next_counter(self.hdma.todo & !bit, request.init);
        } else if ch[10] == 0 && (request.init || self.hdma.todo & !bit == 0) {
            ch[5] = 0;
            self.schedule_hdma(HdmaPhase::ReadHigh, HALF);
        } else {
            self.schedule_hdma(HdmaPhase::ReadLow, HALF);
        }
    }
}

fn channel(mask: u8) -> usize {
    usize::from(mask.trailing_zeros().to_le_bytes()[0])
}

fn alignment(now: u64) -> u8 {
    BYTE - (now.to_le_bytes()[0] & 7)
}

fn word(ch: &[u8; 12], low: usize) -> u16 {
    u16::from_le_bytes([ch[low], ch[low + 1]])
}

fn set_word(ch: &mut [u8; 12], low: usize, value: u16) {
    [ch[low], ch[low + 1]] = value.to_le_bytes();
}

fn step_word(ch: &mut [u8; 12], low: usize) {
    let next = word(ch, low).wrapping_add(1);
    set_word(ch, low, next);
}

fn bank_address(ch: &[u8; 12], low: usize, bank: usize) -> u32 {
    u32::from_le_bytes([ch[low], ch[low + 1], ch[bank], 0])
}

#[derive(Clone, Copy)]
struct Transfer {
    a: u32,
    b: u32,
    reverse: bool,
    source: BusSource,
}

impl Transfer {
    fn new(ch: &[u8; 12], a: u32, index: u8, source: BusSource) -> Self {
        let pattern = PATTERNS[usize::from(ch[0] & 7)][usize::from(index)];
        Self {
            a,
            b: 0x2100 | u32::from(ch[1].wrapping_add(pattern)),
            reverse: ch[0] & 0x80 != 0,
            source,
        }
    }

    fn read<B: BusAccess>(self, m: &mut Machine, now: u64, bus: &mut B) -> u8 {
        if self.reverse {
            if self.wram_conflict() {
                0xff
            } else {
                m.dma_read(self.b, self.source, now, bus)
            }
        } else {
            m.dma_read_a(self.a, self.source, now, bus)
        }
    }

    fn write<B: BusAccess>(self, m: &mut Machine, now: u64, bus: &mut B) -> bool {
        let conflict = self.wram_conflict();
        if conflict {
            bus.fault(FaultEvent::WramConflict {
                at: Time::snes_master(now),
                source: self.source,
                a: self.a,
                reverse: self.reverse,
            });
        }
        if self.reverse && blocked(self.a) {
            bus.fault(FaultEvent::DmaForbidden {
                at: Time::snes_master(now),
                source: self.source,
                a: self.a,
                reverse: true,
            });
            return false;
        }
        if !self.reverse && conflict {
            return false;
        }
        let address = if self.reverse { self.a } else { self.b };
        let data = m.state.dma.data;
        let dma_channel = if B::WANTS_METADATA {
            m.dma_channel_at_strobe(self.source)
        } else {
            None
        };
        bus.write(
            m,
            BusBeat {
                at: Time::snes_master(now),
                address,
                data,
                write: true,
                dma: true,
                kind: None,
                source: self.source,
                raster_write: None,
                dma_channel,
            },
            false,
        );
        true
    }

    fn wram_conflict(self) -> bool {
        self.b == 0x2180 && wram_offset(self.a).is_some()
    }
}

impl Machine {
    fn dma_channel_at_strobe(&self, source: BusSource) -> Option<DmaChannel> {
        self.state.dma.channel_view(usize::from(source.channel()?))
    }

    fn dma_read<B: BusAccess>(
        &mut self,
        address: u32,
        source: BusSource,
        now: u64,
        bus: &mut B,
    ) -> u8 {
        let dma_channel = if B::WANTS_METADATA {
            self.dma_channel_at_strobe(source)
        } else {
            None
        };
        bus.read(
            self,
            BusBeat {
                at: Time::snes_master(now),
                address,
                data: 0,
                write: false,
                dma: true,
                kind: None,
                source,
                raster_write: None,
                dma_channel,
            },
        )
    }

    fn dma_read_a<B: BusAccess>(
        &mut self,
        address: u32,
        source: BusSource,
        now: u64,
        bus: &mut B,
    ) -> u8 {
        if blocked(address) {
            bus.fault(FaultEvent::DmaForbidden {
                at: Time::snes_master(now),
                source,
                a: address,
                reverse: false,
            });
            self.state.mdr
        } else {
            self.dma_read(address, source, now, bus)
        }
    }

    pub(super) fn tick_dma<B: BusAccess>(&mut self, now: u64, bus: &mut B) {
        let d = &mut self.state.dma;
        if d.phase == Phase::Halt {
            return;
        }
        d.elapsed += 1;
        d.clocks -= 1;
        if d.clocks != 0 {
            return;
        }
        match d.phase {
            Phase::Idle | Phase::Halt => return,
            Phase::Hdma => {
                self.tick_hdma(now, bus);
                return;
            }
            Phase::Align => d.schedule(Phase::Global, BYTE),
            Phase::Global => d.schedule(Phase::Channel, BYTE),
            Phase::Channel => d.schedule(Phase::Read, HALF),
            Phase::Read => {
                let transfer = self.mdma_transfer();
                let value = transfer.read(self, now, bus);
                self.state.mdr = value;
                self.state.dma.data = value;
                self.state.dma.schedule(Phase::Write, HALF);
                return;
            }
            Phase::Write => {
                let transfer = self.mdma_transfer();
                let _ = transfer.write(self, now, bus);
                let d = &mut self.state.dma;
                d.finish_byte();
                if d.mask == 0
                    && self.board.cpu() == CpuStepping::SCpuRev1
                    && d.hdma.pending.is_some_and(|request| request.at == now)
                {
                    d.hdma.pending = None;
                    d.schedule(Phase::Halt, 0);
                    bus.fault(FaultEvent::DmaHalt {
                        at: Time::snes_master(now),
                        board: self.board,
                        source: transfer.source,
                    });
                    return;
                }
            }
            Phase::Release => {
                d.phase = Phase::Idle;
                self.state.irq_lock = true;
            }
        }
        let speed = self.state.dma.speed;
        let _ = self.state.dma.grant_hdma(now, speed);
    }

    fn mdma_transfer(&self) -> Transfer {
        let d = &self.state.dma;
        let ch = &d.channels[d.channel()];
        let number = d.mask.trailing_zeros().to_le_bytes()[0];
        Transfer::new(ch, bank_address(ch, 2, 4), d.index, BusSource::Mdma(number))
    }

    fn tick_hdma<B: BusAccess>(&mut self, now: u64, bus: &mut B) {
        let d = &mut self.state.dma;
        let Some(request) = d.hdma.active else { return };
        match d.hdma.phase {
            HdmaPhase::Align => d.schedule_hdma(HdmaPhase::Global, BYTE),
            HdmaPhase::Global if request.init => {
                d.hdma.transfer = u8::MAX;
                d.next_counter_pass();
            }
            HdmaPhase::Global => d.next_data(request.mask & !d.hdma.finished & d.hdma.transfer),
            HdmaPhase::ReadData | HdmaPhase::WriteData => self.tick_hdma_data(now, bus),
            phase => self.tick_hdma_table(now, bus, request, phase),
        }
    }

    fn tick_hdma_data<B: BusAccess>(&mut self, now: u64, bus: &mut B) {
        let d = &self.state.dma;
        let index = channel(d.hdma.todo);
        let number = d.hdma.todo.trailing_zeros().to_le_bytes()[0];
        let ch = &d.channels[index];
        let indirect = ch[0] & 0x40 != 0;
        let (low, bank) = if indirect { (5, 7) } else { (8, 4) };
        let transfer = Transfer::new(
            ch,
            bank_address(ch, low, bank),
            d.hdma.index,
            BusSource::Hdma(number),
        );
        if d.hdma.phase == HdmaPhase::ReadData {
            let value = transfer.read(self, now, bus);
            self.state.mdr = value;
            let d = &mut self.state.dma;
            d.data = value;
            d.schedule_hdma(HdmaPhase::WriteData, HALF);
        } else {
            let applied = transfer.write(self, now, bus);
            let d = &mut self.state.dma;
            let ch = &mut d.channels[index];
            if applied
                && !transfer.reverse
                && transfer.b == 0x2100
                && ch[1] == 0
                && self.board.cpu() == CpuStepping::SCpuA
            {
                d.hdma.inidisp = true;
            }
            step_word(ch, low);
            d.hdma.index += 1;
            if d.hdma.index == UNIT[usize::from(ch[0] & 7)] {
                d.next_data(d.hdma.todo & !(1 << index));
            } else {
                d.schedule_hdma(HdmaPhase::ReadData, HALF);
            }
        }
    }

    fn tick_hdma_table<B: BusAccess>(
        &mut self,
        now: u64,
        bus: &mut B,
        request: Request,
        phase: HdmaPhase,
    ) {
        let d = &mut self.state.dma;
        let index = channel(d.hdma.todo);
        match phase {
            HdmaPhase::ReadCounter | HdmaPhase::ReadLow | HdmaPhase::ReadHigh => {
                let address = bank_address(&d.channels[index], 8, 4);
                let source = BusSource::Hdma(d.hdma.todo.trailing_zeros().to_le_bytes()[0]);
                let value = self.dma_read_a(address, source, now, bus);
                self.state.mdr = value;
                let d = &mut self.state.dma;
                d.data = value;
                let next = match phase {
                    HdmaPhase::ReadCounter => HdmaPhase::CommitCounter,
                    HdmaPhase::ReadLow => HdmaPhase::CommitLow,
                    _ => HdmaPhase::CommitHigh,
                };
                d.schedule_hdma(next, HALF);
            }
            HdmaPhase::CommitCounter => d.commit_counter(request, index),
            HdmaPhase::CommitLow | HdmaPhase::CommitHigh => {
                let ch = &mut d.channels[index];
                step_word(ch, 8);
                if phase == HdmaPhase::CommitLow {
                    ch[5] = d.data;
                    d.schedule_hdma(HdmaPhase::ReadHigh, HALF);
                } else {
                    ch[6] = d.data;
                    d.next_counter(d.hdma.todo & !(1 << index), request.init);
                }
            }
            _ => {}
        }
    }
}
