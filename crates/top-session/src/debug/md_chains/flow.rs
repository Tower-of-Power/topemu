// SPDX-License-Identifier: MPL-2.0
//! Owner maps, transfer rows and the walk from one to the other.
//!
//! A row's bytes share one continuous source. Its link names the owner of its
//! first source byte at the time it was read, and byte `n` of the row has the
//! owner `n` bytes further on. A row can therefore only link to rows that
//! already existed, whose numbers are lower, so no walk can loop.

use super::{
    Buffered, By, Operand, Pass, SH_DMAC, Spans, Step, VDP_DMA, cpu, linear, mars_store, span,
};
use crate::mdcd::debug::cdc;
use alloc::{
    boxed::Box,
    collections::{BTreeSet, VecDeque},
    vec::Vec,
};
use core::{num::NonZeroU16, ops::Range};
use top_core::{
    Time, VdpDmaKind, VdpFifoEvent, VdpSpace,
    observe::{
        MarsDmaUnit, MarsFill, MarsTransfer, mars,
        mcd::{self, CdcEvent},
    },
};
use top_host_api::{
    MD_CHAIN_DEPTH, MdCdcSource, MdChainCpu, MdChainDevice, MdChainEnd, MdChainHop,
    MdChainHopKind as Kind, MdChainLayout, MdChainQuery, MdChainSpan, MdChainStore,
    MdTransferChain,
};

const ROWS: usize = 1 << 16;
const PAGE: usize = 256;
/// CDC, VDP bus and copy DMA, two 68000s, two channels of two SH-2 DMACs.
const MOVERS: usize = 9;

/// A raw sector byte. Its disc is the same in all of a history, see
/// [`Flow::disc`], so that an owner stays small.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct DiscByte {
    sector: u64,
    lba: i32,
    /// Never at offset zero, which holds the sync pattern.
    user: Option<NonZeroU16>,
    offset: u16,
}

impl From<MdCdcSource> for DiscByte {
    fn from(source: MdCdcSource) -> Self {
        Self {
            sector: source.sector,
            lba: source.lba,
            user: source.user.and_then(NonZeroU16::new),
            offset: source.offset,
        }
    }
}

/// What is known about the byte in one memory cell.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Owner {
    Unknown,
    Lost,
    /// A cell of read-only memory.
    Origin,
    Disc(DiscByte),
    Cpu {
        cpu: MdChainCpu,
        pc: Option<u32>,
        at: Time,
    },
    Generated {
        by: MdChainDevice,
        at: Time,
    },
    /// Byte `index` of transfer `seq`.
    Hop {
        seq: u64,
        index: u32,
    },
}

impl Owner {
    fn new(by: By, at: Time) -> Self {
        match by {
            By::Cpu(cpu, pc) => Self::Cpu { cpu, pc, at },
            By::Device(by) => Self::Generated { by, at },
            By::Unknown => Self::Unknown,
        }
    }

    /// The owner of the byte `n` places after this one in the same run.
    fn advance(self, n: u32) -> Self {
        match self {
            Self::Hop { seq, index } => Self::Hop {
                seq,
                index: index + n,
            },
            Self::Disc(source) => Self::Disc(DiscByte {
                offset: source
                    .offset
                    .wrapping_add(u16::try_from(n).unwrap_or(u16::MAX)),
                ..source
            }),
            other => other,
        }
    }

    /// Whether `next` is the byte `n` places after this one in the same run.
    fn leads(self, n: u32, next: Self) -> bool {
        match (self, next) {
            (Self::Cpu { cpu, pc, .. }, Self::Cpu { cpu: c, pc: p, .. }) => (cpu, pc) == (c, p),
            (Self::Generated { by, .. }, Self::Generated { by: b, .. }) => by == b,
            _ => self.advance(n) == next,
        }
    }

    /// A run of writes by one instruction reports its latest one.
    fn update(&mut self, next: Self) {
        if let (Self::Cpu { at, .. }, Self::Cpu { at: b, .. })
        | (Self::Generated { at, .. }, Self::Generated { at: b, .. }) = (self, next)
        {
            if b.edge > at.edge {
                *at = b;
            }
        }
    }
}

/// One byte on its way: who owned it when it was read, where and when.
#[derive(Clone, Copy, Debug)]
struct Held {
    owner: Owner,
    from: Option<MdChainSpan>,
    at: Option<Time>,
}

const NOTHING: Held = Held {
    owner: Owner::Unknown,
    from: None,
    at: None,
};

/// What a write does to its destination byte.
#[derive(Clone, Copy)]
enum Effect {
    Own(Owner),
    Move {
        kind: Kind,
        pc: Option<u32>,
        /// Transfers of one mover with different batches never join.
        batch: u64,
        held: Held,
    },
}

struct Row {
    seq: u64,
    kind: Kind,
    pc: Option<u32>,
    batch: u64,
    link: Owner,
    source: Option<MdChainSpan>,
    destination: MdChainSpan,
    bytes: u32,
    sampled: Option<Time>,
    first: Time,
    last: Time,
}

impl Row {
    fn extends(&self, kind: Kind, batch: u64, held: &Held, to: MdChainSpan) -> bool {
        let source = match (self.source, held.from) {
            (Some(a), Some(b)) => a.skip(self.bytes) == b,
            (None, None) => true,
            _ => false,
        };
        self.kind == kind
            && self.batch == batch
            && source
            && self.destination.skip(self.bytes) == to
            && self.link.leads(self.bytes, held.owner)
    }

    fn hop(&self, index: u32) -> MdChainHop {
        MdChainHop {
            transfer: self.seq,
            kind: self.kind,
            pc: self.pc,
            source: self.source.map(|source| source.skip(index)),
            destination: self.destination.skip(index),
            offset: index,
            length: self.bytes,
            sampled: self.sampled,
            first: self.first,
            last: self.last,
        }
    }
}

fn mover(kind: Kind) -> usize {
    match kind {
        Kind::CdcDma => 0,
        Kind::VdpDma => 1,
        Kind::VdpCopy => 2,
        Kind::CpuCopy(cpu) => 3 + usize::from(cpu == MdChainCpu::Sub),
        Kind::Sh2Dma { chip, channel } => 5 + usize::from(chip & 1) * 2 + usize::from(channel & 1),
    }
}

/// Owners of one memory, allocated as it is written.
#[derive(Default)]
struct Plane(Vec<Option<Box<[Owner; PAGE]>>>);

impl Plane {
    fn new(bytes: u32) -> Self {
        let mut pages = Vec::new();
        pages.resize_with((bytes as usize).div_ceil(PAGE), || None);
        Self(pages)
    }

    fn get(&self, offset: u32) -> Option<Owner> {
        let page = self.0.get(offset as usize / PAGE)?.as_ref()?;
        Some(page[offset as usize % PAGE])
    }

    fn set(&mut self, offset: u32, owner: Owner, baseline: Owner) {
        if let Some(page) = self.0.get_mut(offset as usize / PAGE) {
            let page = page.get_or_insert_with(|| Box::new([baseline; PAGE]));
            page[offset as usize % PAGE] = owner;
        }
    }

    fn fill(&mut self, owner: Owner, baseline: Owner) {
        for page in &mut self.0 {
            *page = (owner != baseline).then(|| Box::new([owner; PAGE]));
        }
    }
}

#[derive(Clone, Copy)]
enum Receipt {
    Unknown,
    Cpu {
        by: By,
        /// The memory a `MOVE` took the word from, and which 68000 it was.
        copy: Option<(MdChainCpu, [Held; 2])>,
    },
    Dma {
        pc: Option<u32>,
        batch: u64,
        held: [Held; 2],
    },
}

/// Words between the bus and VRAM, CRAM or VSRAM.
struct Vdp {
    /// Entries queued since the history began. If the FIFO was not empty
    /// then, the next pop reports a higher count and [`Self::sync`] corrects
    /// it.
    count: u8,
    fifo: [Receipt; 4],
    /// Last DMA read, not yet queued or copied.
    sample: Option<[Held; 2]>,
    active: Option<(Option<u32>, u64)>,
    batches: u64,
    /// Last word the CD gate latched for a DMA.
    latch: [Held; 2],
    /// The word before it, which the DMA cycle at that address receives.
    delivered: Option<(u32, [Held; 2])>,
}

impl Vdp {
    const fn new() -> Self {
        Self {
            count: 0,
            fifo: [Receipt::Unknown; 4],
            sample: None,
            active: None,
            batches: 0,
            latch: [NOTHING; 2],
            delivered: None,
        }
    }

    /// Entries queued out of sight have no receipt, and then none of the
    /// others can be placed.
    fn sync(&mut self, count: u8) {
        if self.count != count {
            self.fifo = [Receipt::Unknown; 4];
            self.count = count;
        }
    }

    fn enqueue(&mut self, receipt: Receipt) {
        if self.count >= 4 {
            self.fifo.rotate_left(1);
            self.count = 3;
        }
        self.fifo[usize::from(self.count)] = receipt;
        self.count += 1;
    }

    fn pop(&mut self, left: u8, complete: bool) -> Receipt {
        self.sync(left + u8::from(complete));
        let receipt = self.fifo[0];
        if complete {
            self.fifo.rotate_left(1);
            self.fifo[3] = Receipt::Unknown;
            self.count = left;
        }
        receipt
    }

    fn take(&mut self) -> [Held; 2] {
        self.sample.take().unwrap_or([NOTHING; 2])
    }
}

/// SH-2 DMAC read that waits for its write.
#[derive(Clone, Copy)]
struct Sample {
    seq: u32,
    unit: Option<MarsDmaUnit>,
    position: usize,
    lanes: u8,
    held: [Held; 4],
}

/// Framebuffer write in the 32X VDP's buffer.
struct Delayed {
    commit: u64,
    bytes: [Option<(MdChainSpan, Effect)>; 4],
}

pub(super) struct Flow {
    cdc: cdc::Replay,
    /// Selected disc of the set. A disc change starts another history.
    disc: Option<u32>,
    /// Indexed by `MdChainStore`.
    planes: Vec<Plane>,
    /// Owner of a byte no observed access wrote.
    baseline: Owner,
    rows: VecDeque<Row>,
    capacity: usize,
    next: u64,
    /// Row each mover may still extend.
    open: [Option<u64>; MOVERS],
    operands: [[[Held; 2]; 2]; 2],
    vdp: Vdp,
    /// Chip, request sequence modulo four, first or second word strobe.
    samples: [[[Option<Sample>; 2]; 4]; 2],
    buffer: VecDeque<Delayed>,
    dropped: u64,
    gaps: u64,
}

fn planes() -> Vec<Plane> {
    MdChainStore::ALL
        .iter()
        .map(|store| Plane::new(store.tracked_bytes().unwrap_or(0)))
        .collect()
}

/// Most bytes the owner maps and the transfer rows can take.
#[cfg(test)]
pub(super) fn footprint() -> (usize, usize) {
    let pages: usize = planes().iter().map(|plane| plane.0.len()).sum();
    (pages * size_of::<[Owner; PAGE]>(), ROWS * size_of::<Row>())
}

/// Layout of a run whose transfer is not known.
fn natural(store: MdChainStore, offset: u32) -> MdChainSpan {
    let layout = if store == MdChainStore::Vram {
        MdChainLayout::Swapped
    } else {
        MdChainLayout::Linear
    };
    span(store, offset, layout)
}

// Position within the original aligned request, independent of address mode.
fn position(beat: &MarsTransfer) -> usize {
    if beat.unit.is_some_and(|unit| unit.control & 0x800 != 0) {
        beat.address as usize & 3
    } else {
        0
    }
}

/// Bytes of one VDP commit, each with its place in the queued word.
fn committed(
    space: VdpSpace,
    offset: u32,
    lanes: u8,
    complete: bool,
) -> [Option<(MdChainSpan, usize)>; 2] {
    let store = match space {
        VdpSpace::Vram => MdChainStore::Vram,
        VdpSpace::Cram => MdChainStore::Cram,
        VdpSpace::Vsram => MdChainStore::Vsram,
    };
    if lanes == 3 {
        return [0, 1].map(|i| Some((linear(store, offset + i), i as usize)));
    }
    // The high byte of a word at an even address lies on the odd one.
    let low = complete && lanes == 1;
    let layout = if store == MdChainStore::Vram && (offset & 1 == 1) != low {
        MdChainLayout::Swapped
    } else {
        MdChainLayout::Linear
    };
    [Some((span(store, offset, layout), usize::from(low))), None]
}

impl Flow {
    pub(super) fn new() -> Self {
        Self {
            cdc: cdc::Replay::new(),
            disc: None,
            planes: planes(),
            baseline: Owner::Unknown,
            rows: VecDeque::new(),
            capacity: ROWS,
            next: 0,
            open: [None; MOVERS],
            operands: [[[NOTHING; 2]; 2]; 2],
            vdp: Vdp::new(),
            samples: [[[None; 2]; 4]; 2],
            buffer: VecDeque::new(),
            dropped: 0,
            gaps: 0,
        }
    }

    #[cfg(test)]
    pub(super) fn with_capacity(capacity: usize) -> Self {
        Self {
            capacity,
            ..Self::new()
        }
    }

    /// The write buffer keeps no producer, so what it still holds stays
    /// unresolved once it drains.
    pub(super) fn inherit(&mut self, buffer: Vec<Buffered>) {
        for write in buffer {
            let Some(store) = mars_store(write.store) else {
                continue;
            };
            let bytes = [0, 1, 2, 3].map(|i| {
                (i < u32::from(write.bytes))
                    .then(|| (linear(store, write.start + i), Effect::Own(Owner::Unknown)))
            });
            self.buffer.push_back(Delayed {
                commit: write.at,
                bytes,
            });
        }
    }

    /// Something out of sight wrote `cells`.
    pub(super) fn forget(&mut self, cells: BTreeSet<(MdChainStore, u32)>) {
        for (store, offset) in cells {
            self.planes[store as usize].set(offset, Owner::Unknown, self.baseline);
        }
    }

    /// Replay the pass and the framebuffer commits before tick `md`. Returns
    /// whether a reset started the history over on the way.
    pub(super) fn retain(&mut self, pass: &mut Pass, md: Time, disc: Option<u32>) -> bool {
        self.disc = disc;
        let mut restarted = false;
        for step in pass.steps.drain(..) {
            restarted |= matches!(step, Step::Reset);
            self.apply(step);
        }
        if let Some(edge) = md.edge.checked_sub(1) {
            self.drain(edge);
        }
        let lost = core::mem::take(&mut pass.lost);
        if lost != 0 {
            self.lose(lost);
        }
        restarted
    }

    /// Start over, as a capture opened at this point would. Writes that still
    /// wait in the 32X VDP's buffer lose their producer.
    fn restart(&mut self) {
        let mut buffer = core::mem::take(&mut self.buffer);
        for (_, effect) in buffer
            .iter_mut()
            .flat_map(|write| write.bytes.iter_mut().flatten())
        {
            *effect = Effect::Own(Owner::Unknown);
        }
        *self = Self {
            disc: self.disc,
            capacity: self.capacity,
            buffer,
            ..Self::new()
        };
    }

    /// Any byte may have changed out of sight.
    fn lose(&mut self, lost: u64) {
        self.dropped = self.dropped.saturating_add(lost);
        self.gaps += 1;
        self.cdc.lose();
        self.planes = planes();
        self.baseline = Owner::Lost;
        self.open = [None; MOVERS];
        self.operands = [[[NOTHING; 2]; 2]; 2];
        self.vdp = Vdp {
            batches: self.vdp.batches,
            ..Vdp::new()
        };
        self.samples = [[[None; 2]; 4]; 2];
        self.buffer.clear();
    }

    fn owner(&self, at: MdChainSpan) -> Owner {
        match at.store {
            MdChainStore::Program | MdChainStore::Bios => Owner::Origin,
            MdChainStore::Sram | MdChainStore::Backup => Owner::Unknown,
            store => self.planes[store as usize]
                .get(at.start)
                .unwrap_or(self.baseline),
        }
    }

    fn hold(&self, from: Option<MdChainSpan>, at: Time) -> Held {
        Held {
            owner: from.map_or(Owner::Unknown, |from| self.owner(from)),
            from,
            at: Some(at),
        }
    }

    fn put(&mut self, to: MdChainSpan, effect: Effect, at: Time) {
        let owner = match effect {
            Effect::Own(owner) => owner,
            Effect::Move {
                kind,
                pc,
                batch,
                held,
            } => self.transfer(kind, (pc, batch), &held, to, at),
        };
        self.planes[to.store as usize].set(to.start, owner, self.baseline);
    }

    fn row(&self, seq: u64) -> Option<&Row> {
        let first = self.rows.front()?.seq;
        self.rows
            .get(usize::try_from(seq.checked_sub(first)?).ok()?)
    }

    fn transfer(
        &mut self,
        kind: Kind,
        (pc, batch): (Option<u32>, u64),
        held: &Held,
        to: MdChainSpan,
        at: Time,
    ) -> Owner {
        let slot = mover(kind);
        let first = self.rows.front().map_or(self.next, |row| row.seq);
        let open = self.open[slot]
            .and_then(|seq| seq.checked_sub(first))
            .and_then(|i| self.rows.get_mut(usize::try_from(i).ok()?))
            .filter(|row| row.extends(kind, batch, held, to));
        if let Some(row) = open {
            let index = row.bytes;
            row.bytes += 1;
            row.last = at;
            row.link.update(held.owner);
            return Owner::Hop {
                seq: row.seq,
                index,
            };
        }
        let seq = self.next;
        self.next += 1;
        if self.rows.len() == self.capacity {
            self.rows.pop_front();
        }
        self.rows.push_back(Row {
            seq,
            kind,
            pc,
            batch,
            link: held.owner,
            source: held.from,
            destination: to,
            bytes: 1,
            sampled: held.at,
            first: at,
            last: at,
        });
        self.open[slot] = Some(seq);
        Owner::Hop { seq, index: 0 }
    }

    fn apply(&mut self, step: Step) {
        match step {
            Step::Cdc(event) => self.cdc(event),
            Step::Read { operand, from, at } => {
                self.operands[operand.cpu][operand.unit] = from.map(|from| self.hold(from, at));
            }
            Step::Latch { address, from, at } => {
                let latch = from.map(|from| self.hold(from, at));
                let delivered = core::mem::replace(&mut self.vdp.latch, latch);
                self.vdp.delivered = Some((address, delivered));
            }
            Step::Write {
                by,
                to,
                masks,
                copy,
                at,
            } => self.write(by, to, masks, copy, at),
            Step::Vdp {
                event,
                from,
                pc,
                copy,
            } => self.vdp(event, from, pc, copy),
            Step::Mars {
                beat,
                store,
                pc,
                copy,
            } => self.mars(&beat, store, pc, copy),
            Step::Fill(fill) => self.fill(fill),
            Step::PcmClear => {
                self.planes[MdChainStore::PcmRam as usize].fill(Owner::Unknown, self.baseline);
            }
            Step::Reset => self.restart(),
        }
    }

    fn cdc(&mut self, event: CdcEvent) {
        let CdcEvent::Commit {
            at,
            store,
            offset,
            interleaved,
        } = event
        else {
            self.cdc.apply(event);
            return;
        };
        let staged = self.cdc.staged();
        self.cdc.apply(event);
        let (store, bytes) = match store {
            mcd::PRG => (MdChainStore::PrgRam, 2),
            mcd::WORD => (MdChainStore::WordRam, 2),
            _ => (MdChainStore::PcmRam, 1),
        };
        let layout = if interleaved {
            MdChainLayout::Interleaved
        } else {
            MdChainLayout::Linear
        };
        for (source, start) in staged.into_iter().zip(offset..offset + bytes) {
            let held = Held {
                owner: source.map_or(Owner::Unknown, |source| Owner::Disc(source.into())),
                ..NOTHING
            };
            let effect = Effect::Move {
                kind: Kind::CdcDma,
                pc: None,
                batch: 0,
                held,
            };
            self.put(span(store, start, layout), effect, at);
        }
    }

    fn copy(&self, operand: Operand) -> (MdChainCpu, [Held; 2]) {
        let cpu = if operand.cpu == 0 {
            MdChainCpu::Main
        } else {
            MdChainCpu::Sub
        };
        (cpu, self.operands[operand.cpu][operand.unit])
    }

    fn write(&mut self, by: By, to: Spans, masks: [u8; 2], copy: Option<Operand>, at: Time) {
        let copy = copy.map(|operand| self.copy(operand));
        let own = Owner::new(by, at);
        let [first, second] = to.map(|to| to.map(|to| to.start));
        // Both pixels of a packed byte count as one write.
        let joined = first.is_some() && first == second;
        for (i, to) in to.into_iter().enumerate() {
            let Some(to) = to.filter(|_| i == 0 || !joined) else {
                continue;
            };
            let mask = if joined {
                masks[0] | masks[1]
            } else {
                masks[i]
            };
            let effect = match copy {
                Some((cpu, held)) => Effect::Move {
                    kind: Kind::CpuCopy(cpu),
                    pc: match by {
                        By::Cpu(_, pc) => pc,
                        _ => None,
                    },
                    batch: 0,
                    held: held[i],
                },
                // Half a byte of another writer is left.
                None if mask != 0xff && !self.owner(to).leads(0, own) => {
                    Effect::Own(Owner::Unknown)
                }
                None => Effect::Own(own),
            };
            self.put(to, effect, at);
        }
    }

    fn vdp(&mut self, event: VdpFifoEvent, from: Spans, pc: Option<u32>, copy: Option<Operand>) {
        match event {
            VdpFifoEvent::DmaStart { .. } => {
                self.vdp.batches += 1;
                self.vdp.active = Some((pc, self.vdp.batches));
                self.vdp.sample = None;
            }
            VdpFifoEvent::DmaEnd { .. } => {
                self.vdp.active = None;
                self.vdp.sample = None;
            }
            VdpFifoEvent::DmaSample { address, at, .. } => {
                let delivered = self.vdp.delivered.take();
                let held = if from == [None; 2] {
                    delivered
                        .filter(|(latched, _)| *latched == address)
                        .map_or([NOTHING; 2], |(_, held)| held)
                } else {
                    from.map(|from| self.hold(from, at))
                };
                self.vdp.sample = Some(held);
            }
            VdpFifoEvent::CopyRead { offset, at, .. } => {
                let from = span(MdChainStore::Vram, offset, MdChainLayout::Swapped);
                self.vdp.sample = Some([self.hold(Some(from), at), NOTHING]);
            }
            VdpFifoEvent::Enqueue {
                master, fifo_count, ..
            } => {
                let receipt = if master == VDP_DMA {
                    let held = self.vdp.take();
                    self.vdp
                        .active
                        .map_or(Receipt::Unknown, |(pc, batch)| Receipt::Dma {
                            pc,
                            batch,
                            held,
                        })
                } else {
                    Receipt::Cpu {
                        by: cpu(master).map_or(By::Unknown, |cpu| By::Cpu(cpu, pc)),
                        copy: copy.map(|operand| self.copy(operand)),
                    }
                };
                // A DMA beat does not report the count.
                if fifo_count != u8::MAX {
                    self.vdp.sync(fifo_count.saturating_sub(1));
                }
                self.vdp.enqueue(receipt);
            }
            VdpFifoEvent::Pop {
                space,
                offset,
                lanes,
                entry_complete,
                fifo_count,
                at,
                ..
            } => {
                let receipt = self.vdp.pop(fifo_count, entry_complete);
                let Some(space) = space else { return };
                let bytes = committed(space, offset, lanes, entry_complete);
                self.commit(receipt, bytes, at);
            }
            VdpFifoEvent::InternalCommit {
                kind,
                space,
                offset,
                lanes,
                suppressed,
                at,
                ..
            } => {
                let held = self.vdp.take();
                let Some(space) = space.filter(|_| !suppressed) else {
                    return;
                };
                self.internal(kind, committed(space, offset, lanes, false), held[0], at);
            }
            VdpFifoEvent::FifoWait { .. } | VdpFifoEvent::BusHold { .. } => {}
        }
    }

    fn commit(&mut self, receipt: Receipt, bytes: [Option<(MdChainSpan, usize)>; 2], at: Time) {
        for (to, half) in bytes.into_iter().flatten() {
            let effect = match receipt {
                Receipt::Unknown => Effect::Own(Owner::Unknown),
                Receipt::Cpu { by, copy: None } => Effect::Own(Owner::new(by, at)),
                Receipt::Cpu {
                    by,
                    copy: Some((cpu, held)),
                } => Effect::Move {
                    kind: Kind::CpuCopy(cpu),
                    pc: match by {
                        By::Cpu(_, pc) => pc,
                        _ => None,
                    },
                    batch: 0,
                    held: held[half],
                },
                Receipt::Dma { pc, batch, held } => Effect::Move {
                    kind: Kind::VdpDma,
                    pc,
                    batch,
                    held: held[half],
                },
            };
            self.put(to, effect, at);
        }
    }

    fn internal(
        &mut self,
        kind: VdpDmaKind,
        bytes: [Option<(MdChainSpan, usize)>; 2],
        held: Held,
        at: Time,
    ) {
        for (to, _) in bytes.into_iter().flatten() {
            let effect = match (kind, self.vdp.active) {
                (VdpDmaKind::Fill, _) => Effect::Own(Owner::Generated {
                    by: MdChainDevice::VdpFill,
                    at,
                }),
                (VdpDmaKind::Copy, active) => {
                    let (pc, batch) = active.unwrap_or((None, 0));
                    Effect::Move {
                        kind: Kind::VdpCopy,
                        pc,
                        batch,
                        held,
                    }
                }
                (VdpDmaKind::Bus, _) => Effect::Own(Owner::Unknown),
            };
            // Copies walk VRAM byte by byte in address order.
            let to = if to.store == MdChainStore::Vram {
                natural(to.store, to.start)
            } else {
                to
            };
            self.put(to, effect, at);
        }
    }

    /// Framebuffer writes the 32X VDP has committed by `edge`.
    fn drain(&mut self, edge: u64) {
        while self
            .buffer
            .front()
            .is_some_and(|write| write.commit <= edge)
        {
            let Some(write) = self.buffer.pop_front() else {
                return;
            };
            for (to, effect) in write.bytes.into_iter().flatten() {
                self.put(to, effect, Time::md(write.commit));
            }
        }
    }

    fn mars(
        &mut self,
        beat: &MarsTransfer,
        store: MdChainStore,
        pc: Option<u32>,
        copy: Option<Operand>,
    ) {
        // Only SDRAM is reached ahead of the board's own order.
        if beat.store != mars::SDRAM {
            self.drain(beat.at);
        }
        let layout = if store == MdChainStore::DreqFifo {
            MdChainLayout::Ring
        } else {
            MdChainLayout::Linear
        };
        let lane = |i: u32| {
            (i < beat.size as u32 && beat.lanes & (1 << i) != 0)
                .then(|| span(store, beat.offset + i, layout))
        };
        let spans = [0, 1, 2, 3].map(lane);
        let at = Time::md(beat.at);
        if !beat.write {
            self.sample(beat, spans, at);
            return;
        }
        let commit = Time::md(beat.commit);
        let bytes = core::array::from_fn(|i| {
            let to = spans[i]?;
            let copied = copy.filter(|_| i < 2).map(|operand| self.copy(operand));
            let effect = if let Some((cpu, held)) = copied {
                Effect::Move {
                    kind: Kind::CpuCopy(cpu),
                    pc,
                    batch: 0,
                    held: held[i],
                }
            } else if let Some(cpu) = cpu(beat.master) {
                Effect::Own(Owner::Cpu {
                    cpu,
                    pc,
                    at: commit,
                })
            } else {
                self.dmac(beat, i)
            };
            Some((to, effect))
        });
        if beat.commit > beat.at {
            self.buffer.push_back(Delayed {
                commit: beat.commit,
                bytes,
            });
            return;
        }
        for (to, effect) in bytes.into_iter().flatten() {
            self.put(to, effect, commit);
        }
    }

    fn sample(&mut self, beat: &MarsTransfer, spans: [Option<MdChainSpan>; 4], at: Time) {
        let position = position(beat);
        let held = spans.map(|from| self.hold(from, at));
        let Some(chip) = beat.master.checked_sub(SH_DMAC) else {
            return;
        };
        if let Some(chip) = self.samples.get_mut(usize::from(chip)) {
            chip[beat.seq as usize & 3][position / 2] = Some(Sample {
                seq: beat.seq,
                unit: beat.unit,
                position,
                lanes: beat.lanes,
                held,
            });
        }
    }

    /// What the SH-2 DMAC stores in byte `lane` of a write.
    fn dmac(&self, beat: &MarsTransfer, lane: usize) -> Effect {
        let (Some(unit), Some(chip)) = (beat.unit, beat.master.checked_sub(SH_DMAC)) else {
            return Effect::Own(Owner::Unknown);
        };
        // A block reads its four longs before it writes the first.
        let distance = if unit.control & 0xc00 == 0xc00 { 4 } else { 1 };
        let seq = beat.seq.wrapping_sub(distance);
        let byte = position(beat) + lane;
        let held = self
            .samples
            .get(usize::from(chip))
            .and_then(|chip| {
                chip[seq as usize & 3].iter().flatten().find_map(|read| {
                    let index = byte.checked_sub(read.position)?;
                    (read.seq == seq
                        && read.unit == beat.unit
                        && index < 4
                        && read.lanes & (1 << index) != 0)
                        .then(|| read.held[index])
                })
            })
            .unwrap_or(NOTHING);
        Effect::Move {
            kind: Kind::Sh2Dma {
                chip,
                channel: unit.channel,
            },
            pc: None,
            batch: 0,
            held,
        }
    }

    fn fill(&mut self, fill: MarsFill) {
        self.drain(fill.at);
        let Some(store) = mars_store(mars::PAGE[usize::from(fill.page)]) else {
            return;
        };
        let at = Time::md(fill.at);
        let owner = Owner::Generated {
            by: MdChainDevice::MarsFill,
            at,
        };
        for word in 0..fill.words.min(256) {
            let low = (u64::from(fill.start) + word) & 0xff;
            let word = u32::from(fill.start & 0xff00) | u32::try_from(low).unwrap_or(0);
            for byte in [word * 2, word * 2 + 1] {
                self.put(linear(store, byte), Effect::Own(owner), at);
            }
        }
    }

    pub(super) fn transfers(&self) -> (u64, u64) {
        (self.next, self.next - self.rows.len() as u64)
    }

    pub(super) const fn losses(&self) -> (u64, u64) {
        (self.dropped, self.gaps)
    }

    pub(super) fn chains(
        &self,
        query: &MdChainQuery,
    ) -> (Vec<MdTransferChain>, Option<(MdChainStore, u32)>) {
        let mut chains = Vec::new();
        for store in MdChainStore::ALL {
            let Some(bytes) = store.tracked_bytes() else {
                continue;
            };
            if query.store.is_some_and(|only| only != store) {
                continue;
            }
            let range = query.range.clone().unwrap_or(0..bytes);
            let mut at = match query.from {
                Some((from, _)) if store < from => continue,
                Some((from, offset)) if store == from => range.start.max(offset),
                _ => range.start,
            };
            while at < range.end {
                if query.min_hops != 0 && self.planes[store as usize].get(at).is_none() {
                    at = (at / 256 + 1) * 256;
                    continue;
                }
                if let Some(chain) = self.chain(store, at, &range, query) {
                    if chains.len() == query.limit {
                        return (chains, Some((store, at)));
                    }
                    chains.push(chain);
                }
                at += 1;
            }
        }
        (chains, None)
    }

    /// The chain that starts at `at`, unless that byte continues another one
    /// or the query leaves it out.
    fn chain(
        &self,
        store: MdChainStore,
        at: u32,
        range: &Range<u32>,
        query: &MdChainQuery,
    ) -> Option<MdTransferChain> {
        let mut owner = self.owner(linear(store, at));
        let row = match owner {
            Owner::Hop { seq, .. } => self.row(seq),
            _ if query.min_hops != 0 => return None,
            _ => None,
        };
        let destination = row.map_or_else(
            || natural(store, at),
            |row| span(store, at, row.destination.layout),
        );
        // Each layout steps back one byte from its start like this, or far
        // out of range at the start of the memory.
        let before = destination.offset(u32::MAX);
        if range.contains(&before) && self.owner(linear(store, before)).leads(1, owner) {
            return None;
        }
        let first = owner;
        let mut bytes = 1;
        loop {
            let next = destination.offset(bytes);
            if !range.contains(&next) {
                break;
            }
            let next = self.owner(linear(store, next));
            if !first.leads(bytes, next) {
                break;
            }
            owner.update(next);
            bytes += 1;
        }
        let (hops, count, end) = self.walk(owner, query.depth);
        (query.min_hops..=query.max_hops)
            .contains(&count)
            .then_some(MdTransferChain {
                destination,
                bytes,
                hops,
                end,
            })
    }

    /// The first `depth` hops, the number of known ones up to the deepest
    /// chain, and why the list ends.
    fn walk(&self, mut owner: Owner, depth: u32) -> (Vec<MdChainHop>, u32, MdChainEnd) {
        let mut hops = Vec::new();
        let mut count = 0;
        let end = loop {
            match owner {
                Owner::Hop { seq, index } => {
                    let Some(row) = self.row(seq) else {
                        break MdChainEnd::Evicted;
                    };
                    if count == MD_CHAIN_DEPTH {
                        break MdChainEnd::Depth;
                    }
                    if count < depth {
                        hops.push(row.hop(index));
                    }
                    count += 1;
                    owner = row.link.advance(index);
                }
                Owner::Unknown => break MdChainEnd::Unresolved,
                Owner::Lost => break MdChainEnd::Loss,
                Owner::Origin => {
                    break hops
                        .last()
                        .and_then(|hop| hop.source)
                        .map_or(MdChainEnd::Unresolved, MdChainEnd::Origin);
                }
                Owner::Disc(byte) => {
                    break MdChainEnd::Disc(MdCdcSource {
                        sector: byte.sector,
                        disc: self.disc,
                        lba: byte.lba,
                        user: byte.user.map(NonZeroU16::get),
                        offset: byte.offset,
                    });
                }
                Owner::Cpu { cpu, pc, at } => break MdChainEnd::CpuWrite { cpu, pc, at },
                Owner::Generated { by, at } => break MdChainEnd::Generated { by, at },
            }
        };
        let end = if count > depth {
            MdChainEnd::Depth
        } else {
            end
        };
        (hops, count, end)
    }
}
