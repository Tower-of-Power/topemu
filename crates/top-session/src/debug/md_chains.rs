// SPDX-License-Identifier: MPL-2.0
//! Multi-hop transfer history, shared by the Mega Drive, Mega-CD, 32X and
//! 32X CD sessions.
//!
//! The observed run appends raw accesses to a [`Pass`] from callbacks the
//! boards already emit, and rewinds it by truncation. Only a retained pass is
//! replayed, in application order, into an owner map per memory ([`flow`]).
//! Each byte then names the transfer that wrote it, and each transfer the
//! owner its source byte had when it was read. Later writes replace owners in
//! the map and never the ones already copied, so a chain cannot pick up a
//! newer value of an intermediate buffer.
//!
//! Model facts (high confidence, from the implemented hardware):
//! 1. A 68000 `MOVE` between two memory operands reads its whole source
//!    before the first write. Equal bus data is required as well, so a value
//!    changed on the way is not taken for a copy. Both words of a long move
//!    ascend, except with a predecrement operand, which is not followed.
//! 2. A VDP data-port write or DMA beat waits in a four-word FIFO. Its source
//!    is what the bus sampled, not what the memory holds when it drains.
//! 3. A bus DMA from Word RAM on a CD board delivers the word of the previous
//!    beat. The latch outlives the DMA, so a first beat delivers the last word
//!    an earlier DMA latched, and is unresolved when none was observed.
//! 4. An SH-2 write to the framebuffer commits when the 32X VDP drains its
//!    write buffer. A DMAC block of four longs reads all of them first.
//! 5. An SH-2 may run SDRAM accesses ahead of the other processors. Those are
//!    the accesses the machine really made in that order, so the replay
//!    keeps it.
//! 6. A PCM reset by the Sub CPU clears all of wave RAM in one step.
//! 7. The reset button takes effect when the Main 68000 accepts it, which can
//!    be long after a host queued it. A running history starts over there.
//!
//! RAM cheats change Work and Sound RAM between runs, out of the observers'
//! sight. The bytes they set lose their owner with the next retained pass.
//!
//! Memory on a 64-bit host: the owner maps take at most 47 MiB, the transfer
//! rows 9 MiB and the accesses of one run 32 MiB. A test asserts all three.
//!
//! Not followed: `MOVEM` and values that pass through registers, SH-2
//! processor copies, CDC host-port reads, 68000 reads of the framebuffer, and
//! DMA from ROM windows of the CD gate or the SH-2 cartridge window. Those
//! chains end at a CPU write or unresolved.
//!
//! References: `crates/top-m68000/src/engine.rs:1207-1250`,
//! `crates/top-core/src/md/chips.rs:1843-1935`,
//! `crates/top-core/src/mcd/mod.rs:1590-1625`,
//! `crates/top-core/src/x32/pair/provenance.rs`,
//! `crates/top-sh7604/src/dma.rs:402-443`.

mod flow;
#[cfg(test)]
mod tests;

use alloc::{boxed::Box, collections::BTreeSet, vec::Vec};
use flow::Flow;
use top_core::{
    Apply, CycleKind, CycleStatus, InputKind, MdRam, MdRamWrite, ProbeEvent, Size, SourceId,
    Storage, Time, VdpFifoEvent,
    observe::{
        MarsFill, MarsTransfer, MdCartByte, MdOrigin, StoreId, mars,
        mcd::{self, CdcEvent, WordAccess, WordView},
    },
};
use top_host_api::{
    DebugError, DomainId, MdChainCpu, MdChainDevice, MdChainLayout, MdChainQuery, MdChainSpan,
    MdChainStore, MdTransferChains, evidence::ContinuitySegment,
};

/// Two SH-2s that write SDRAM all field long stay below this.
const STEPS: usize = 1 << 18;
const VDP_DMA: u8 = 2;
const SH_DMAC: u8 = 5;
const SUB: u8 = 7;
/// The Sub 68000 as the Mega-CD names it in storage events. The 32X CD
/// already uses [`SUB`] there.
const CD_SUB: u8 = 3;

const fn span(store: MdChainStore, start: u32, layout: MdChainLayout) -> MdChainSpan {
    MdChainSpan {
        store,
        start,
        layout,
    }
}

const fn linear(store: MdChainStore, start: u32) -> MdChainSpan {
    span(store, start, MdChainLayout::Linear)
}

const fn cpu(master: u8) -> Option<MdChainCpu> {
    Some(match master {
        0 => MdChainCpu::Main,
        1 => MdChainCpu::Z80,
        3 => MdChainCpu::MasterSh2,
        4 => MdChainCpu::SlaveSh2,
        SUB => MdChainCpu::Sub,
        _ => return None,
    })
}

/// The 68000s, whose copies are followed.
const fn mover(master: u8) -> Option<usize> {
    match master {
        0 => Some(0),
        SUB => Some(1),
        _ => None,
    }
}

fn mars_store(store: StoreId) -> Option<MdChainStore> {
    Some(match store {
        mars::SDRAM => MdChainStore::Sdram,
        s if s == mars::PAGE[0] => MdChainStore::Frame0,
        s if s == mars::PAGE[1] => MdChainStore::Frame1,
        mars::PALETTE => MdChainStore::Palette,
        mars::FIFO => MdChainStore::DreqFifo,
        _ => return None,
    })
}

type Spans = [Option<MdChainSpan>; 2];

/// Who wrote a byte that no transfer brought.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum By {
    Cpu(MdChainCpu, Option<u32>),
    Device(MdChainDevice),
    Unknown,
}

/// Operand word `unit` of the current `MOVE` of 68000 `cpu`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Operand {
    cpu: usize,
    unit: usize,
}

#[derive(Clone, Copy)]
enum Step {
    Cdc(CdcEvent),
    Read {
        operand: Operand,
        from: Spans,
        at: Time,
    },
    /// The CD gate latched a word for the VDP.
    Latch {
        address: u32,
        from: Spans,
        at: Time,
    },
    Write {
        by: By,
        to: Spans,
        /// Bits of each byte that changed.
        masks: [u8; 2],
        copy: Option<Operand>,
        at: Time,
    },
    Vdp {
        event: VdpFifoEvent,
        /// Sources of a DMA sample.
        from: Spans,
        pc: Option<u32>,
        copy: Option<Operand>,
    },
    Mars {
        beat: MarsTransfer,
        store: MdChainStore,
        pc: Option<u32>,
        copy: Option<Operand>,
    },
    Fill(MarsFill),
    PcmClear,
    /// The reset button took effect.
    Reset,
}

/// Progress of one memory-to-memory `MOVE`.
#[derive(Clone, Copy, Default)]
struct Move {
    /// Bytes per bus word. Zero when the instruction is not a copy.
    width: u8,
    units: u8,
    reads: u8,
    writes: u8,
    from: u32,
    to: Option<u32>,
    values: [u32; 2],
}

impl Move {
    fn decode(opcode: u16) -> Self {
        let (width, units) = match opcode >> 12 {
            1 => (1, 1),
            2 => (2, 2),
            3 => (2, 1),
            _ => return Self::default(),
        };
        // Mode 7 holds the two absolute modes, then the PC-relative ones, which
        // only a source can have, then the immediate.
        let memory = |mode: u16, register: u16, last: u16| {
            matches!(mode & 7, 2..=6) || mode & 7 == 7 && register & 7 <= last
        };
        let mode = opcode >> 6 & 7;
        let copies = memory(opcode >> 3, opcode, 3) && memory(mode, opcode >> 9, 1);
        if !copies || units == 2 && mode == 4 {
            return Self::default();
        }
        Self {
            width,
            units,
            ..Self::default()
        }
    }

    fn read(&mut self, width: u8, address: u32, value: u32) -> Option<usize> {
        let unit = usize::from(self.reads);
        let next = unit == 0 || address == self.from.wrapping_add(2);
        if self.width != width || self.reads >= self.units || !next {
            *self = Self::default();
            return None;
        }
        if unit == 0 {
            self.from = address;
        }
        self.values[unit] = value;
        self.reads += 1;
        Some(unit)
    }

    /// `address` is absent for a device port, which has no neighbour to write
    /// by mistake.
    fn write(&mut self, width: u8, address: Option<u32>, value: u32) -> Option<usize> {
        let unit = usize::from(self.writes);
        let next = unit == 0
            || match (self.to, address) {
                (Some(first), Some(second)) => second == first.wrapping_add(2),
                (first, second) => first == second,
            };
        if self.width != width
            || self.reads != self.units
            || self.writes >= self.units
            || self.values[unit] != value
            || !next
        {
            *self = Self::default();
            return None;
        }
        if unit == 0 {
            self.to = address;
        }
        self.writes += 1;
        Some(unit)
    }
}

/// Instruction context of the running accesses.
#[derive(Clone, Copy, Default)]
struct Live {
    pcs: [Option<u32>; 8],
    moves: [Move; 2],
}

/// Accesses of the running pass.
pub(crate) struct Pass {
    /// The board has a Mega-CD, whose stores reuse the 32X identifiers.
    cd: bool,
    steps: Vec<Step>,
    lost: u64,
    limit: usize,
    live: Live,
    /// `live` where this pass began.
    base: Live,
}

#[derive(Clone, Copy)]
pub(crate) struct Mark {
    steps: usize,
    lost: u64,
    live: Live,
}

impl Pass {
    fn new(cd: bool, limit: usize) -> Self {
        Self {
            cd,
            steps: Vec::new(),
            lost: 0,
            limit,
            live: Live::default(),
            base: Live::default(),
        }
    }

    pub(crate) fn mark(&self) -> Mark {
        Mark {
            steps: self.steps.len(),
            lost: self.lost,
            live: self.live,
        }
    }

    pub(crate) fn rewind(&mut self, mark: &Mark) {
        self.steps.truncate(mark.steps);
        self.lost = mark.lost;
        self.live = mark.live;
    }

    /// The machine went back to where this pass began.
    pub(crate) fn discard(&mut self) {
        self.steps.clear();
        self.lost = 0;
        self.live = self.base;
    }

    /// Nothing after a lost step can be attributed, so the rest only counts.
    fn push(&mut self, step: Step) {
        if self.lost == 0 && self.steps.len() < self.limit {
            self.steps.push(step);
        } else {
            self.lost += 1;
        }
    }

    fn pc(&self, master: u8) -> Option<u32> {
        self.live.pcs.get(usize::from(master)).copied().flatten()
    }

    fn by(&self, master: u8) -> By {
        cpu(master).map_or(By::Unknown, |cpu| By::Cpu(cpu, self.pc(master)))
    }

    fn time(&self, master: u8, edge: u64) -> Time {
        if self.cd && master == SUB {
            Time {
                domain: DomainId::Cd,
                edge,
            }
        } else {
            Time::md(edge)
        }
    }

    fn store(&self, byte: MdCartByte) -> Option<MdChainSpan> {
        let (store, offset) = match byte {
            MdCartByte::Program { offset, .. } => (MdChainStore::Program, offset),
            MdCartByte::Sram(offset) => (MdChainStore::Sram, offset),
            MdCartByte::CdBackup(offset) => (MdChainStore::Backup, offset),
            MdCartByte::Storage(id, offset) => {
                let store = match id {
                    mcd::WORK => MdChainStore::WorkRam,
                    mcd::ZRAM => MdChainStore::SoundRam,
                    mcd::BIOS if self.cd => MdChainStore::Bios,
                    mcd::PRG if self.cd => MdChainStore::PrgRam,
                    mcd::PCM if self.cd => MdChainStore::PcmRam,
                    _ => return None,
                };
                (store, offset)
            }
            MdCartByte::IgnoredWrite | MdCartByte::Unbacked | MdCartByte::Unknown => return None,
        };
        Some(linear(store, offset))
    }

    fn copied(
        &mut self,
        master: u8,
        width: u8,
        address: Option<u32>,
        value: u32,
    ) -> Option<Operand> {
        let cpu = mover(master)?;
        let value = value & if width == 1 { 0xff } else { 0xffff };
        let unit = self.live.moves[cpu].write(width, address, value)?;
        Some(Operand { cpu, unit })
    }

    fn read(&mut self, master: u8, address: u32, value: u32, from: Spans, at: Time) {
        let Some(cpu) = mover(master) else { return };
        let (width, mask) = if from[1].is_some() {
            (2, 0xffff)
        } else {
            (1, 0xff)
        };
        if from[0].is_none() {
            return;
        }
        if let Some(unit) = self.live.moves[cpu].read(width, address, value & mask) {
            let operand = Operand { cpu, unit };
            self.push(Step::Read { operand, from, at });
        }
    }

    pub(crate) fn probe(&mut self, event: &ProbeEvent) {
        let (master, pc) = match *event {
            ProbeEvent::Insn { master, pc, .. } => {
                let mask = match master {
                    0 | SUB => 0xff_ffff,
                    1 => 0xffff,
                    _ => u32::MAX,
                };
                (master, Some(pc & mask))
            }
            ProbeEvent::Accept {
                master,
                kind: InputKind::Interrupt | InputKind::Reset,
                ..
            } => (master, None),
            _ => return,
        };
        if let Some(slot) = self.live.pcs.get_mut(usize::from(master)) {
            *slot = pc;
        }
        if let Some(slot) = mover(master) {
            self.live.moves[slot] = Move::default();
        }
        let button = matches!(
            *event,
            ProbeEvent::Accept {
                master: 0,
                kind: InputKind::Reset,
                ..
            }
        );
        if button {
            // The Sub 68000 runs on, but what it has read is forgotten.
            self.live.moves = [Move::default(); 2];
            self.push(Step::Reset);
        }
    }

    pub(crate) fn bytes(&mut self, master: u8, address: u32, bytes: &[u8]) {
        let (Some(slot), &[hi, lo, ..]) = (mover(master), bytes) else {
            return;
        };
        if self.pc(master) == Some(address & 0xff_ffff) {
            self.live.moves[slot] = Move::decode(u16::from_be_bytes([hi, lo]));
        }
    }

    pub(crate) fn ram_write(&mut self, write: MdRamWrite) {
        let offset = u32::from(write.offset);
        let (store, to) = match write.storage {
            MdRam::Work => (
                MdChainStore::WorkRam,
                (write.lanes == 3).then_some((offset + 1) & 0xffff),
            ),
            MdRam::Sound => (MdChainStore::SoundRam, None),
        };
        let to = [Some(offset), to].map(|to| to.map(|offset| linear(store, offset)));
        let width = if to[1].is_some() { 2 } else { 1 };
        let copy = self.copied(
            write.master,
            width,
            Some(write.address),
            u32::from(write.value),
        );
        self.push(Step::Write {
            by: self.by(write.master),
            to,
            masks: [0xff; 2],
            copy,
            at: write.at,
        });
    }

    /// Work and sound RAM writes also arrive here on some boards. They are
    /// taken from [`Self::ram_write`], which every board reports.
    pub(crate) fn origin(&mut self, origin: &MdOrigin) {
        let MdOrigin::Cartridge {
            req,
            at,
            data,
            status: CycleStatus::Ok,
            lanes,
        } = *origin
        else {
            return;
        };
        if cpu(req.master).is_none() {
            return;
        }
        let word = req.size == Size::Word;
        let mut spans = lanes.map(|lane| self.store(lane));
        if !word {
            spans[1] = None;
        }
        let at = self.time(req.master, at);
        if req.kind == CycleKind::Read {
            if !word || spans[1].is_some() {
                self.read(req.master, req.addr, data, spans, at);
            }
            return;
        }
        if !req.kind.is_write() {
            return;
        }
        let to = spans.map(|to| {
            to.filter(|to| matches!(to.store, MdChainStore::PrgRam | MdChainStore::PcmRam))
        });
        if to == [None; 2] {
            return;
        }
        let copy = self.copied(req.master, if word { 2 } else { 1 }, Some(req.addr), data);
        self.push(Step::Write {
            by: self.by(req.master),
            to,
            masks: [0xff; 2],
            copy,
            at,
        });
    }

    pub(crate) fn word(&mut self, access: &WordAccess) {
        let req = &access.req;
        let layout = if access.bank.is_some() {
            MdChainLayout::Interleaved
        } else {
            MdChainLayout::Linear
        };
        let spans = access
            .lanes
            .map(|lane| lane.map(|lane| span(MdChainStore::WordRam, lane.offset, layout)));
        // The other views have no whole byte per bus lane.
        let whole = access.view != WordView::Dot;
        let word = req.size == Size::Word;
        let by = match access.view {
            // Followed through the CDC events.
            WordView::Dma => return,
            WordView::Stamp => By::Device(MdChainDevice::Stamp),
            _ => self.by(req.master),
        };
        if req.kind.is_write() {
            if spans == [None; 2] {
                return;
            }
            let width = if word { 2 } else { 1 };
            let copy = if whole && by != By::Device(MdChainDevice::Stamp) {
                self.copied(req.master, width, Some(req.addr), access.data)
            } else {
                None
            };
            self.push(Step::Write {
                by,
                to: spans,
                masks: access.lanes.map(|lane| lane.map_or(0, |lane| lane.mask)),
                copy,
                at: access.at,
            });
        } else if req.master == VDP_DMA {
            self.push(Step::Latch {
                address: req.addr,
                from: spans,
                at: access.at,
            });
        } else if whole && req.kind == CycleKind::Read && word == spans[1].is_some() {
            self.read(req.master, req.addr, access.data, spans, access.at);
        }
    }

    pub(crate) fn cdc(&mut self, event: CdcEvent) {
        self.push(Step::Cdc(event));
    }

    pub(crate) fn vdp(&mut self, event: VdpFifoEvent) {
        let mut from = [None; 2];
        let (pc, copy) = match event {
            VdpFifoEvent::FifoWait { .. } | VdpFifoEvent::BusHold { .. } => return,
            VdpFifoEvent::Enqueue { master, value, .. } if master < VDP_DMA => (
                self.pc(master),
                self.copied(master, 2, None, u32::from(value)),
            ),
            VdpFifoEvent::DmaStart { master, .. } => (self.pc(master), None),
            VdpFifoEvent::DmaSample {
                work_offset, cart, ..
            } => {
                from = work_offset.map_or_else(
                    || cart.map(|byte| self.store(byte)),
                    |base| {
                        [base, base.wrapping_add(1)]
                            .map(|at| Some(linear(MdChainStore::WorkRam, u32::from(at))))
                    },
                );
                (None, None)
            }
            _ => (None, None),
        };
        self.push(Step::Vdp {
            event,
            from,
            pc,
            copy,
        });
    }

    pub(crate) fn mars(&mut self, beat: MarsTransfer) {
        let Some(store) = mars_store(beat.store) else {
            return;
        };
        if !beat.write && beat.unit.is_none() {
            return;
        }
        let copy = if beat.write && beat.master == 0 {
            self.copied(0, beat.size as u8, Some(beat.address), beat.data)
        } else {
            None
        };
        self.push(Step::Mars {
            beat,
            store,
            pc: self.pc(beat.master),
            copy,
        });
    }

    pub(crate) fn fill(&mut self, fill: MarsFill) {
        self.push(Step::Fill(fill));
    }

    /// A PCM reset writes every byte of wave RAM in address order. The first
    /// one stands for all. DMA from the CDC also reports here, and is followed
    /// through its own events.
    pub(crate) fn applied(&mut self, storage: u16, effect: &Apply) {
        if storage == Storage::CdWaveRam as u16
            && effect.addr == 0
            && matches!(effect.source, SourceId::Master(CD_SUB | SUB))
        {
            self.push(Step::PcmClear);
        }
    }
}

/// Cells of Work and Sound RAM set by cheats.
#[derive(Default)]
struct Cheated(BTreeSet<(MdChainStore, u32)>);

impl Cheated {
    /// All `bytes` at a 68000 address, or none where they leave the memory.
    fn mark(&mut self, address: u32, bytes: u32) {
        for (store, base) in [
            (MdChainStore::WorkRam, 0xff_0000),
            (MdChainStore::SoundRam, 0xa0_0000),
        ] {
            let len = store.tracked_bytes().unwrap_or(0);
            let start = address.checked_sub(base).filter(|at| at + bytes <= len);
            if let Some(start) = start {
                self.0.extend((start..start + bytes).map(|at| (store, at)));
            }
        }
    }
}

impl top_cheats::Memory for Cheated {
    fn write_byte(&mut self, address: u32, _: u8) {
        self.mark(address, 1);
    }

    fn write_word(&mut self, address: u32, _: [u8; 2]) {
        self.mark(address, 2);
    }
}

/// A framebuffer write already in the 32X VDP's buffer when recording began.
#[derive(Clone, Copy)]
pub(crate) struct Buffered {
    pub(crate) at: u64,
    pub(crate) store: StoreId,
    pub(crate) start: u32,
    pub(crate) bytes: u16,
}

struct Log {
    running: bool,
    /// No run was observed yet, so the write buffer is still unknown.
    fresh: bool,
    /// Where the history ends.
    through: Time,
    revision: u64,
    cd: bool,
    /// Idle between runs. The observer holds it during one.
    pass: Option<Box<Pass>>,
    /// Set since the last retained pass.
    cheated: Cheated,
    flow: Box<Flow>,
}

/// The capture switch. Its segments never repeat, so a cursor into a
/// discarded history cannot select a chain of a later one.
#[derive(Default)]
pub(crate) struct Recorder {
    segment: u64,
    log: Option<Log>,
}

impl Recorder {
    /// Open a fresh history at `cut`, whatever came before.
    pub(crate) fn start(&mut self, cut: Time, cd: bool) {
        self.segment = self.segment.checked_add(1).expect("chain segments");
        self.log = Some(Log {
            running: true,
            fresh: true,
            through: cut,
            revision: 0,
            cd,
            pass: Some(Box::new(Pass::new(cd, STEPS))),
            cheated: Cheated::default(),
            flow: Box::new(Flow::new()),
        });
    }

    pub(crate) fn running(&self) -> bool {
        self.log.as_ref().is_some_and(|log| log.running)
    }

    /// Freeze a running history. It stays readable.
    pub(crate) fn stop(&mut self) {
        if let Some(log) = &mut self.log {
            log.running = false;
            log.pass = None;
        }
    }

    /// The machine moved to another timeline at `cut`. A running capture
    /// restarts there, a frozen one has nothing left to describe.
    pub(crate) fn reset_timeline(&mut self, cut: Time) {
        match &self.log {
            Some(log) if log.running => self.start(cut, log.cd),
            _ => self.log = None,
        }
    }

    /// The debugger, the drive or a reset at this cut changed the machine
    /// outside the observed accesses. Every known owner may be stale, so a
    /// running capture starts over. A frozen one ended before the change. A
    /// reset queued for later restarts it from [`Pass::probe`] instead.
    pub(crate) fn disturbed(&mut self) {
        if let Some(log) = self.log.as_ref().filter(|log| log.running) {
            self.start(log.through, log.cd);
        }
    }

    /// Cheats set RAM just before a run. Only a retained run shows it, since
    /// any other one takes its machine back.
    pub(crate) fn patched(&mut self, patches: &top_cheats::Patches) {
        if let Some(log) = self.log.as_mut().filter(|log| log.running) {
            top_cheats::apply_ram(top_cheats::System::MegaDrive, patches, &mut log.cheated);
        }
    }

    pub(crate) fn detach(&mut self) {
        self.log = None;
    }

    /// Hand the pass to the observer of a run that starts at `cut`. `buffer`
    /// reads the 32X write buffer there.
    pub(crate) fn begin(
        &mut self,
        cut: Time,
        buffer: impl FnOnce() -> Vec<Buffered>,
    ) -> Option<Box<Pass>> {
        let log = self.log.as_ref().filter(|log| log.running)?;
        if log.through != cut {
            self.start(cut, log.cd);
        }
        let log = self.log.as_mut()?;
        if core::mem::take(&mut log.fresh) {
            log.flow.inherit(buffer());
        }
        let mut pass = log.pass.take()?;
        pass.base = pass.live;
        Some(pass)
    }

    /// Fold a pass that ended at `cut`. `md` is the first Mega Drive tick at
    /// or after it, the clock of the framebuffer commits. A CD deadline can
    /// put the cut itself between two ticks. `disc` is the selected disc of the
    /// set, which cannot change during a run.
    pub(crate) fn retain(
        &mut self,
        cut: Time,
        md: Time,
        disc: Option<u32>,
        pass: Option<Box<Pass>>,
    ) {
        let (Some(log), Some(mut pass)) = (&mut self.log, pass) else {
            return;
        };
        log.flow.forget(core::mem::take(&mut log.cheated.0));
        if log.flow.retain(&mut pass, md, disc) {
            self.segment = self.segment.checked_add(1).expect("chain segments");
            log.revision = 0;
        }
        log.pass = Some(pass);
        log.through = cut;
        log.revision += 1;
    }

    pub(crate) fn view(
        &self,
        cut: Time,
        query: &MdChainQuery,
    ) -> Result<MdTransferChains, DebugError> {
        let log = self.log.as_ref().ok_or(DebugError::Unavailable)?;
        if log.running && log.through != cut {
            return Err(DebugError::Unavailable);
        }
        if !query.is_valid() {
            return Err(DebugError::InvalidTarget);
        }
        let (chains, next) = log.flow.chains(query);
        let (transfers, transfers_evicted) = log.flow.transfers();
        let (dropped, gaps) = log.flow.losses();
        Ok(MdTransferChains {
            segment: ContinuitySegment(self.segment),
            revision: log.revision,
            cut: log.through,
            running: log.running,
            chains,
            next,
            transfers,
            transfers_evicted,
            dropped,
            gaps,
        })
    }
}
