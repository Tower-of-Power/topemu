// SPDX-License-Identifier: MPL-2.0
//! CDC ring and strobe provenance, shared by the Mega CD and 32X CD sessions.
//!
//! The observed run appends raw data-path steps to a [`Pass`], which rewinds
//! by truncation. Only a retained pass is replayed into the ring's owner map
//! and the bounded histories, so a discarded one can never publish a row or
//! leave a stale owner behind.
//!
//! A byte is attributed when it leaves the ring for the FIFO, not when it
//! reaches its destination: the decoder can overwrite the ring in between.

use alloc::{
    boxed::Box,
    collections::{BTreeMap, VecDeque},
    sync::Arc,
    vec,
    vec::Vec,
};
use core::cell::RefCell;
use top_core::{
    CdMedia, Time,
    observe::mcd::{self, CdcEvent},
};
use top_host_api::{
    DebugError, MD_CDC_RING_BYTES, MdCdcBlock, MdCdcDestination, MdCdcGeneration, MdCdcProvenance,
    MdCdcRequest, MdCdcSector, MdCdcSource, MdCdcTransfer, MdCdcTransferKind as Kind, MdDiscFiles,
    MdDiscFilesStatus, MdOverlays,
    evidence::{ContinuitySegment, PhysicalSpan, StoreId},
};

use crate::debug::md_evidence;

mod files;

/// One field takes about 3,000 ring stores at single speed, and a request
/// moves at most 4,096 bytes in as many strobes.
const EVENTS: usize = 1 << 16;
const SECTORS: usize = 1024;
const TRANSFERS: usize = 4096;
/// Mask of a physical ring address.
const RING: u16 = 0x3fff;
const _: () = assert!(RING as u32 + 1 == MD_CDC_RING_BYTES);

/// Steps of the running pass.
pub(crate) struct Pass {
    events: Vec<CdcEvent>,
    lost: u64,
    limit: usize,
}

#[derive(Clone, Copy)]
pub(crate) struct Mark(usize, u64);

impl Pass {
    fn new(limit: usize) -> Self {
        Self {
            events: Vec::new(),
            lost: 0,
            limit,
        }
    }

    /// Once a step is lost the ones after it cannot be attributed, so the
    /// rest of the pass only counts.
    pub(crate) fn push(&mut self, event: CdcEvent) {
        if self.lost == 0 && self.events.len() < self.limit {
            self.events.push(event);
        } else {
            self.lost += 1;
        }
    }

    pub(crate) fn mark(&self) -> Mark {
        Mark(self.events.len(), self.lost)
    }

    pub(crate) fn rewind(&mut self, mark: &Mark) {
        self.events.truncate(mark.0);
        self.lost = mark.1;
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Taken {
    ring: u16,
    owner: Option<MdCdcSource>,
}

/// One byte on its way into the transfer history.
struct Delivery {
    at: Time,
    kind: Kind,
    request: Option<MdCdcRequest>,
    taken: Option<Taken>,
    destination: Option<MdCdcDestination>,
}

/// A complete word or PCM byte, in transfer order, that waits for its host
/// read or gate DMA slot. The next request can arrive before it leaves.
#[derive(Clone, Copy, Default)]
struct Latch {
    bytes: [Option<Taken>; 2],
    request: Option<MdCdcRequest>,
}

pub(crate) struct Replay {
    /// Selected disc of the set. It cannot change during a run.
    disc: Option<u32>,
    owners: Box<[Option<MdCdcSource>]>,
    /// Absent bytes entered the gate before the recording did.
    fifo: VecDeque<Option<Taken>>,
    /// First byte of a word still in the gate.
    pair: Option<Taken>,
    latch: Latch,
    requests: u64,
    request: Option<MdCdcRequest>,
    /// The next delivery starts a new row whatever its addresses.
    split: bool,
    sectors: VecDeque<MdCdcSector>,
    next_sector: u64,
    transfers: VecDeque<MdCdcTransfer>,
    next_transfer: u64,
    dropped: u64,
    gaps: u64,
}

fn push_bounded<T>(rows: &mut VecDeque<T>, row: T, limit: usize) {
    if rows.len() == limit {
        rows.pop_front();
    }
    rows.push_back(row);
}

/// Whether `next` continues the last row.
fn extends(last: &MdCdcTransfer, next: &Delivery, source: Option<MdCdcSource>) -> bool {
    let index = last.bytes;
    let ring = match (last.ring, next.taken) {
        (Some(start), Some(taken)) => u32::from(start) + index == u32::from(taken.ring),
        (None, None) => true,
        _ => false,
    };
    let source = match (last.source, source) {
        (Some(a), Some(b)) => {
            a.sector == b.sector && u32::from(a.offset) + index == u32::from(b.offset)
        }
        (None, None) => true,
        _ => false,
    };
    let destination = match (last.destination, next.destination) {
        (Some(a), Some(b)) => {
            (a.store, a.interleaved) == (b.store, b.interleaved) && a.offset(index) == b.start
        }
        (None, None) => true,
        _ => false,
    };
    last.kind == next.kind && last.request == next.request && ring && source && destination
}

impl Replay {
    pub(crate) fn new() -> Self {
        Self {
            disc: None,
            owners: vec![None; usize::from(RING) + 1].into_boxed_slice(),
            fifo: VecDeque::new(),
            pair: None,
            latch: Latch::default(),
            requests: 0,
            request: None,
            split: false,
            sectors: VecDeque::new(),
            next_sector: 0,
            transfers: VecDeque::new(),
            next_transfer: 0,
            dropped: 0,
            gaps: 0,
        }
    }

    fn retain(&mut self, pass: &mut Pass) {
        for event in pass.events.drain(..) {
            self.apply(event);
        }
        let lost = core::mem::take(&mut pass.lost);
        if lost != 0 {
            self.dropped = self.dropped.saturating_add(lost);
            self.gaps += 1;
            self.lose();
        }
    }

    /// Steps went by unseen.
    pub(crate) fn lose(&mut self) {
        self.owners.fill(None);
        self.release();
    }

    /// Disc positions of the word or PCM byte the next commit takes.
    pub(crate) fn staged(&self) -> [Option<MdCdcSource>; 2] {
        self.latch
            .bytes
            .map(|taken| taken.and_then(|taken| taken.owner))
    }

    /// Forget everything between the ring and the destination.
    fn release(&mut self) {
        self.fifo.clear();
        self.pair = None;
        self.latch = Latch::default();
        self.request = None;
        self.split = true;
    }

    fn take(&self, ring: u16) -> Taken {
        Taken {
            ring,
            owner: self.owners[usize::from(ring)],
        }
    }

    pub(crate) fn apply(&mut self, event: CdcEvent) {
        match event {
            CdcEvent::Store {
                at,
                lba,
                user,
                index,
                ring,
            } => self.store(at, (lba, user), index, ring & RING),
            CdcEvent::Block {
                at,
                ring,
                header,
                subheader,
                status,
                control,
            } => self.block(
                ring & RING,
                MdCdcBlock {
                    at,
                    header,
                    subheader,
                    status,
                    control,
                },
            ),
            CdcEvent::Trigger {
                at, ring, length, ..
            } => {
                // A staged word keeps its slot, see `top_mcd::cdc`.
                self.fifo.clear();
                self.pair = None;
                self.requests += 1;
                self.request = Some(MdCdcRequest {
                    id: self.requests,
                    at,
                    ring,
                    length,
                });
            }
            CdcEvent::Abort { .. } => self.release(),
            CdcEvent::Strobe {
                destination,
                fetch,
                fetched,
                buffered,
                latched,
                ..
            } => self.strobe(destination, fetch, [fetched, buffered], latched),
            CdcEvent::Commit {
                at,
                store,
                offset,
                interleaved,
            } => self.commit(at, store, offset, interleaved),
            CdcEvent::HostRead { at, main } => {
                let kind = if main { Kind::MainHost } else { Kind::SubHost };
                let Latch { bytes, request } = core::mem::take(&mut self.latch);
                for taken in bytes {
                    self.deliver(&Delivery {
                        at,
                        kind,
                        request,
                        taken,
                        destination: None,
                    });
                }
            }
        }
    }

    fn store(&mut self, at: Time, (lba, user): (i32, Option<u16>), index: u16, ring: u16) {
        let disc = self.disc;
        let continues = |row: &&mut MdCdcSector| {
            (row.disc, row.lba) == (disc, lba)
                && row.start + row.bytes == index
                && row.ring.wrapping_add(row.bytes) & RING == ring
        };
        let seq = if let Some(row) = self.sectors.back_mut().filter(continues) {
            row.bytes += 1;
            row.last = at;
            row.seq
        } else {
            let seq = self.next_sector;
            self.next_sector += 1;
            let row = MdCdcSector {
                seq,
                disc,
                lba,
                user,
                first: at,
                last: at,
                ring,
                start: index,
                bytes: 1,
                block: None,
            };
            push_bounded(&mut self.sectors, row, SECTORS);
            seq
        };
        self.owners[usize::from(ring)] = Some(MdCdcSource {
            sector: seq,
            disc,
            lba,
            user,
            offset: index,
        });
    }

    // The block's first ring byte names its sector, which with P/Q correction
    // is not the one that just arrived.
    fn block(&mut self, ring: u16, block: MdCdcBlock) {
        let Some(owner) = self.owners[usize::from(ring)].filter(|owner| owner.offset == 0) else {
            return;
        };
        let row = self
            .sectors
            .binary_search_by_key(&owner.sector, |row| row.seq);
        if let Ok(i) = row {
            self.sectors[i].block.get_or_insert(block);
        }
    }

    fn strobe(&mut self, destination: u8, fetch: u16, counts: [u8; 2], latched: bool) {
        let [fetched, buffered] = counts.map(u16::from);
        if self.fifo.len() != usize::from(buffered) {
            // Observation began with the FIFO in use. The program may have
            // moved DAC since, so it does not tell where these bytes were.
            self.fifo.clear();
            self.fifo.resize(usize::from(buffered), None);
        }
        for i in 0..fetched {
            let taken = self.take(fetch.wrapping_add(i) & RING);
            self.fifo.push_back(Some(taken));
        }
        let Some(taken) = self.fifo.pop_front() else {
            return;
        };
        if !latched {
            self.pair = taken;
            return;
        }
        self.latch = Latch {
            bytes: if destination == 4 {
                [taken, None]
            } else {
                [self.pair.take(), taken]
            },
            request: self.request,
        };
    }

    fn commit(&mut self, at: Time, store: StoreId, offset: u32, interleaved: bool) {
        let (kind, bytes) = match store {
            mcd::PRG => (Kind::PrgDma, 2),
            mcd::WORD => (Kind::WordDma, 2),
            _ => (Kind::PcmDma, 1),
        };
        let latch = core::mem::take(&mut self.latch);
        for (taken, start) in latch.bytes.into_iter().zip(offset..offset + bytes) {
            self.deliver(&Delivery {
                at,
                kind,
                request: latch.request,
                taken,
                destination: Some(MdCdcDestination {
                    store,
                    start,
                    interleaved,
                }),
            });
        }
    }

    fn deliver(&mut self, next: &Delivery) {
        let source = next.taken.and_then(|taken| taken.owner);
        let split = core::mem::take(&mut self.split);
        if let Some(last) = self
            .transfers
            .back_mut()
            .filter(|last| !split && extends(last, next, source))
        {
            last.bytes += 1;
            last.last = next.at;
            return;
        }
        let row = MdCdcTransfer {
            seq: self.next_transfer,
            kind: next.kind,
            request: next.request,
            first: next.at,
            last: next.at,
            bytes: 1,
            ring: next.taken.map(|taken| taken.ring),
            source,
            destination: next.destination,
        };
        self.next_transfer += 1;
        push_bounded(&mut self.transfers, row, TRANSFERS);
    }

    /// Match overlay installations to the beats that wrote them. Both use the
    /// CDC's commit edge, and there is one gate DMA circuit.
    fn generations(&self, overlays: &MdOverlays) -> Vec<MdCdcGeneration> {
        let writes: Vec<_> = self
            .transfers
            .iter()
            .filter(|row| matches!(row.kind, Kind::PrgDma | Kind::WordDma))
            .collect();
        let mut rows = Vec::new();
        for image in overlays
            .images
            .iter()
            .filter(|image| image.event.producer == md_evidence::CDC)
        {
            let edge = image.event.at.edge;
            let from = writes.partition_point(|row| row.last.edge < edge);
            for row in writes[from..]
                .iter()
                .take_while(|row| row.first.edge <= edge)
            {
                let Some(to) = row.destination.filter(|to| to.store == image.span.store) else {
                    continue;
                };
                let bytes = || {
                    (image.span.start..image.span.end).filter_map(|at| {
                        let index = to.index(u32::try_from(at).ok()?)?;
                        (index < row.bytes).then_some((index, at))
                    })
                };
                let (Some((offset, start)), Some((_, last))) =
                    (bytes().next(), bytes().next_back())
                else {
                    continue;
                };
                let current = |at: u64| image.active.iter().any(|s| (s.start..s.end).contains(&at));
                let active = bytes().filter(|&(_, at)| current(at)).count();
                rows.push(MdCdcGeneration {
                    transfer: row.seq,
                    generation: image.generation.occurrence,
                    offset,
                    span: PhysicalSpan {
                        store: to.store,
                        start,
                        end: last + 1,
                    },
                    active: u32::try_from(active).expect("a beat has two bytes"),
                });
            }
        }
        rows.sort_unstable_by_key(|row| (row.transfer, row.generation, row.offset));
        rows
    }
}

/// Overlay segment and generations of a history. `None` without overlays.
pub(crate) type Joins = Option<(ContinuitySegment, Vec<MdCdcGeneration>)>;

struct Log {
    running: bool,
    /// Where the history ends.
    through: Time,
    /// Idle between runs. The observer holds it during one.
    pass: Option<Box<Pass>>,
    /// Taken by the stop. The live overlays move on after it.
    joins: Joins,
    replay: Replay,
}

/// The capture switch. Its segments never repeat, so a cursor into a
/// discarded history cannot select a row of a later one.
#[derive(Default)]
pub(crate) struct Recorder {
    segment: u64,
    log: Option<Log>,
}

/// Files of each disc of a session's set that was asked for. The set and its
/// images never change, so this lies outside the debugger, which a session can
/// be without, and outside the machine and its states.
#[derive(Default)]
pub(crate) struct DiscFiles(RefCell<BTreeMap<u32, Arc<MdDiscFiles>>>);

impl DiscFiles {
    /// Files of member `disc` of the set `discs` returns.
    pub(crate) fn of<'a>(
        &self,
        disc: u32,
        discs: impl FnOnce() -> &'a [Arc<CdMedia>],
    ) -> Result<Arc<MdDiscFiles>, DebugError> {
        let known = self.0.borrow().get(&disc).cloned();
        if let Some(files) = known {
            return Ok(files);
        }
        let member = usize::try_from(disc).ok();
        let media = member
            .and_then(|member| discs().get(member))
            .ok_or(DebugError::InvalidTarget)?;
        let files = Arc::new(files::index(media, files::BLOCKS));
        // A host read can work the next time.
        if files.status != MdDiscFilesStatus::Unreadable {
            self.0.borrow_mut().insert(disc, files.clone());
        }
        Ok(files)
    }
}

impl Recorder {
    /// Open a fresh history at `cut`, whatever came before.
    pub(crate) fn start(&mut self, cut: Time) {
        self.segment = self.segment.checked_add(1).expect("CDC segments");
        self.log = Some(Log {
            running: true,
            through: cut,
            pass: Some(Box::new(Pass::new(EVENTS))),
            joins: None,
            replay: Replay::new(),
        });
    }

    pub(crate) fn running(&self) -> bool {
        self.log.as_ref().is_some_and(|log| log.running)
    }

    /// The generations of a running history in `overlays`, or those a stopped
    /// one kept.
    pub(crate) fn joins(&self, overlays: Option<&MdOverlays>) -> Joins {
        let log = self.log.as_ref()?;
        if !log.running {
            return log.joins.clone();
        }
        overlays.map(|history| (history.segment, log.replay.generations(history)))
    }

    /// Freeze a running history with its `joins`. A stopped one keeps its own.
    pub(crate) fn stop(&mut self, joins: Joins) {
        if let Some(log) = self.log.as_mut().filter(|log| log.running) {
            log.running = false;
            log.pass = None;
            log.joins = joins;
        }
    }

    /// The machine moved to another timeline at `cut`. A running capture
    /// restarts there, a frozen one has nothing left to describe.
    pub(crate) fn reset_timeline(&mut self, cut: Time) {
        if self.running() {
            self.start(cut);
        } else {
            self.log = None;
        }
    }

    pub(crate) fn detach(&mut self) {
        self.log = None;
    }

    /// Hand the pass to the observer of a run that starts at `cut`.
    pub(crate) fn begin(&mut self, cut: Time) -> Option<Box<Pass>> {
        let through = self.log.as_ref().filter(|log| log.running)?.through;
        if through != cut {
            self.start(cut);
        }
        self.log.as_mut()?.pass.take()
    }

    /// Take in the pass of a run that ended at `cut` with `disc` selected.
    pub(crate) fn retain(&mut self, cut: Time, disc: Option<u32>, pass: Option<Box<Pass>>) {
        let (Some(log), Some(mut pass)) = (&mut self.log, pass) else {
            return;
        };
        log.replay.disc = disc;
        log.replay.retain(&mut pass);
        log.pass = Some(pass);
        log.through = cut;
    }

    pub(crate) fn view(
        &self,
        cut: Time,
        overlays: Option<&MdOverlays>,
    ) -> Result<MdCdcProvenance, DebugError> {
        let log = self.log.as_ref().ok_or(DebugError::Unavailable)?;
        if log.running && log.through != cut {
            return Err(DebugError::Unavailable);
        }
        let replay = &log.replay;
        let (overlays, generations) = self.joins(overlays).unzip();
        Ok(MdCdcProvenance {
            segment: ContinuitySegment(self.segment),
            cut: log.through,
            running: log.running,
            sectors: replay.sectors.iter().copied().collect(),
            transfers: replay.transfers.iter().copied().collect(),
            sectors_evicted: replay.next_sector - replay.sectors.len() as u64,
            transfers_evicted: replay.next_transfer - replay.transfers.len() as u64,
            dropped: replay.dropped,
            gaps: replay.gaps,
            overlays,
            generations: generations.unwrap_or_default(),
        })
    }
}

#[cfg(test)]
mod tests;
