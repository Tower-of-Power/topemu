// SPDX-License-Identifier: MPL-2.0
//! Opt-in NGCD physical evidence and ordered CPU writers (ADR-0084).
//! The provenance control arms both histories. Fetches use a bounded prefix,
//! while writers keep rolling after that prefix fills. Only the observer's
//! rewindable journal sees discovery. Fold its accepted writes once at T.
//! DMA will need its own producer and transfer inputs at the commit edge.

use super::{Grid, debug::STORAGE};
use crate::{
    ProvenanceRecorder, ProvenanceSlot,
    debug::neo::{NEO_M68K, NEO_M68K_SPACE, NEO_Z80, NEO_Z80_SPACE},
    evidence::{self, Fragment, Sample, Stage},
};
use alloc::{boxed::Box, collections::VecDeque};
use core::num::NonZeroU8;
use top_core::{InputKind, ProbeEvent, Rewind, Time, ngcd::NgcdDebugMemory, observe::DecodeEvent};
use top_host_api::{
    DebugError,
    evidence::{
        EvidenceBacking, EvidenceKind, EvidencePlane, EvidenceRecord, EvidenceView, MAX_BYTES,
        MAX_RECORDS, PhysicalEvidence, ProducerDescriptor, ProducerId, ProducerKind,
        StoreDescriptor,
    },
    provenance::{
        MAX_PROVENANCE_RECORDS, ProvenanceConfig, ProvenanceView, TransferContext,
        TransferProvenance,
    },
};

const MAIN: ProducerId = ProducerId(0);
const SOUND: ProducerId = ProducerId(1);
const CPUS: [ProducerDescriptor; 2] = [
    ProducerDescriptor {
        id: MAIN,
        name: "68000",
        kind: ProducerKind::Cpu { isa: "m68000" },
        source: Some(NEO_M68K),
        space: NEO_M68K_SPACE,
        unit: NonZeroU8::MIN,
    },
    ProducerDescriptor {
        id: SOUND,
        name: "Z80",
        kind: ProducerKind::Cpu { isa: "z80" },
        source: Some(NEO_Z80),
        space: NEO_Z80_SPACE,
        unit: NonZeroU8::MIN,
    },
];

const STORES: [StoreDescriptor; STORAGE.len()] = {
    let mut stores = [StoreDescriptor {
        id: NgcdDebugMemory::Program.cycle_store(),
        name: "",
        byte_len: 0,
    }; STORAGE.len()];
    let mut i = 0;
    while i < STORAGE.len() {
        let (_, name, store) = STORAGE[i];
        stores[i] = StoreDescriptor {
            id: store.cycle_store(),
            name,
            byte_len: store.cycle_len() as u64,
        };
        i += 1;
    }
    stores
};

const PLANES: [EvidencePlane; STORES.len() + 1] = {
    let mut planes = [EvidencePlane {
        producer: SOUND,
        store: NgcdDebugMemory::SoundRam.cycle_store(),
    }; STORES.len() + 1];
    let mut i = 0;
    while i < STORES.len() {
        planes[i] = EvidencePlane {
            producer: MAIN,
            store: STORES[i].id,
        };
        i += 1;
    }
    planes
};

// A full upstream ring covers every queryable writer even after a long
// field. Budget for the live ring and both ADR-0013 checkpoints.
const WRITES: usize = MAX_PROVENANCE_RECORDS;
const ROWS: usize = Stage::MAX_ROWS
    .saturating_sub(3 * WRITES + MAX_PROVENANCE_RECORDS + ProvenanceRecorder::MAX_PASS_TRANSFERS);
const _: () = assert!(
    3 * WRITES + ROWS + MAX_PROVENANCE_RECORDS + ProvenanceRecorder::MAX_PASS_TRANSFERS + 32
        <= MAX_RECORDS
);
const _: () = assert!(
    3 * WRITES * size_of::<Write>()
        + ROWS * (size_of::<EvidenceRecord>() + size_of::<evidence::Boundary>())
        + ProvenanceRecorder::MAX_PAYLOAD_BYTES
        + 64 * 1024
        <= MAX_BYTES
);

#[derive(Clone, Copy)]
struct Write {
    row: EvidenceRecord,
    pc: Option<u64>,
}

struct Journal {
    stage: Stage<'static>,
    writes: VecDeque<Write>,
    evicted: u64,
}

impl Journal {
    fn new() -> Result<Self, DebugError> {
        Ok(Self {
            stage: Stage::new(&CPUS, &STORES, &PLANES, ROWS)?,
            writes: VecDeque::with_capacity(WRITES),
            evicted: 0,
        })
    }

    fn retain(&mut self, slot: &mut ProvenanceSlot<'_>, cut: Time) -> Result<(), DebugError> {
        for cpu in [MAIN, SOUND] {
            self.stage.source(cpu).unwrap().finish(cut);
        }
        // The generic recorder stages 128 transfers. Partition only after
        // replay, never between the two CPU effects of the same edge.
        slot.account_evicted_prefix(self.evicted, self.writes.len())?;
        let mut writes: &[Write] = self.writes.make_contiguous();
        loop {
            let mut n = writes.len().min(ProvenanceRecorder::MAX_PASS_TRANSFERS);
            let until = if n == writes.len() {
                cut
            } else {
                let edge = writes[n].row.part.event.at;
                if writes[n - 1].row.part.event.at == edge {
                    n -= 1;
                }
                edge
            };
            let mut pass = slot
                .begin(slot.cut(), &Grid)?
                .ok_or(DebugError::Unavailable)?;
            for write in &writes[..n] {
                pass.record_evidence_write(
                    &write.row,
                    None,
                    TransferContext {
                        pc: write.pc,
                        ..TransferContext::default()
                    },
                )?;
            }
            pass.retain(until)?;
            writes = &writes[n..];
            if writes.is_empty() {
                break;
            }
        }
        self.writes.clear();
        self.evicted = 0;
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct Mark {
    stage: evidence::Mark,
    writes: VecDeque<Write>,
    evicted: u64,
}

pub(crate) struct Capture {
    slot: ProvenanceSlot<'static>,
    journal: Option<Box<Journal>>,
}

impl Capture {
    pub(super) fn new(cut: Time) -> Self {
        let view = EvidenceView::new(&CPUS, &STORES, &PLANES, &[], 0).expect("NGCD dictionary");
        Self {
            slot: ProvenanceSlot::new(view, cut).expect("validated dictionary"),
            journal: None,
        }
    }

    pub(crate) fn enabled(&self) -> bool {
        self.journal.is_some()
    }

    pub(crate) fn disable(&mut self) {
        self.slot.set_config(None).expect("disable capture");
        self.journal = None;
    }

    pub(crate) fn sync(&mut self, cut: Time) {
        if self.slot.cut() != cut {
            self.reset(cut);
        }
    }

    pub(crate) fn reset(&mut self, cut: Time) {
        if self.slot.discontinuity(cut).is_err() {
            self.disable();
        } else if self.enabled() {
            self.journal = Some(Box::new(Journal::new().expect("validated dictionary")));
        }
    }

    pub(crate) fn mark(&mut self) -> Option<Mark> {
        let journal = self.journal.as_mut()?;
        Some(Mark {
            stage: journal.stage.mark(),
            writes: journal.writes.clone(),
            evicted: journal.evicted,
        })
    }

    pub(crate) fn rewind(&mut self, mark: &Mark) {
        let journal = self.journal.as_mut().unwrap();
        journal.stage.rewind(&mark.stage);
        journal.writes.clear();
        journal.writes.extend(mark.writes.iter().copied());
        journal.evicted = mark.evicted;
    }

    pub(crate) fn probe(&mut self, event: &ProbeEvent) {
        let Some(journal) = &mut self.journal else {
            return;
        };
        let master = match *event {
            ProbeEvent::Insn { master, .. }
            | ProbeEvent::InsnEnd { master, .. }
            | ProbeEvent::Accept { master, .. } => master,
            _ => return,
        };
        // A board reset announces only MAIN, but replaces both CPUs.
        if matches!(
            event,
            ProbeEvent::Accept {
                master: 0,
                kind: InputKind::Reset,
                ..
            }
        ) {
            journal.stage.source(SOUND).unwrap().invalidate();
        }
        if let Some(mut source) = journal.stage.source(ProducerId(u16::from(master))) {
            source.probe(Time::ngcd(0).domain, event);
        }
    }

    pub(crate) fn decode(&mut self, at: Time, event: DecodeEvent) {
        let cpu = match event {
            DecodeEvent::M68kWord { .. } => MAIN,
            DecodeEvent::Z80Byte { .. } => SOUND,
        };
        if let Some(journal) = &mut self.journal {
            journal.stage.source(cpu).unwrap().decode(at, event);
        }
    }

    pub(crate) fn cycle(&mut self, seq: u32, parts: &[EvidenceRecord]) {
        let Some(journal) = &mut self.journal else {
            return;
        };
        let first = parts[0];
        let EvidenceKind::Cycle { kind, role, .. } = first.kind else {
            return;
        };
        let event = first.part.event;
        let mut source = journal.stage.source(event.producer).unwrap();
        let fragment = |row: EvidenceRecord| {
            let EvidenceKind::Cycle { status, .. } = row.kind else {
                unreachable!()
            };
            Fragment {
                byte: row.part.byte,
                size: row.size,
                data: row.data,
                status,
                backing: row.backing,
            }
        };
        let mut fragments = [fragment(first); 2];
        if let Some(second) = parts.get(1) {
            fragments[1] = fragment(*second);
        }
        source.cycle(
            event.at,
            Sample {
                seq,
                logical: first.logical,
                kind,
                role,
                fragments: &fragments[..parts.len()],
            },
        );
        if !kind.is_write() {
            return;
        }
        for row in parts {
            if !matches!(row.backing, EvidenceBacking::Physical(_)) {
                continue;
            }
            if journal.writes.len() == WRITES {
                journal.writes.pop_front();
                journal.evicted = journal.evicted.saturating_add(1);
            }
            // A write never consumes a fetch. Its cycle is still the last
            // key even when the fetch journal had no room for the row.
            let mut row = *row;
            row.part.event = source.last_key().expect("ordered NGCD write");
            journal.writes.push_back(Write {
                row,
                pc: source.open_pc().map(u64::from),
            });
        }
    }

    pub(crate) fn finish(&mut self, cut: Time, retained: bool) {
        let Some(journal) = &mut self.journal else {
            return;
        };
        // The kernel restores the entry mark on error, so keep the prefix.
        if retained && journal.retain(&mut self.slot, cut).is_err() {
            self.reset(cut);
        }
    }
}

impl TransferProvenance for Capture {
    fn config(&self) -> Option<ProvenanceConfig> {
        self.slot.config()
    }

    fn set_config(&mut self, config: Option<ProvenanceConfig>) -> Result<(), DebugError> {
        self.slot.set_config(config)?;
        self.journal = config.map(|_| Journal::new().map(Box::new)).transpose()?;
        Ok(())
    }

    fn clear(&mut self) -> Result<(), DebugError> {
        self.slot.clear()?;
        self.journal = Some(Box::new(Journal::new()?));
        Ok(())
    }

    fn view(&self) -> Result<ProvenanceView<'_>, DebugError> {
        self.slot.view()
    }
}

impl PhysicalEvidence for Capture {
    fn read(&self) -> Result<EvidenceView<'_>, DebugError> {
        self.journal
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .stage
            .view()
    }
}
