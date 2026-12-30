// SPDX-License-Identifier: MPL-2.0
//! Resolve the retained prefix in application order. The board supplies
//! committed lanes (`board/evidence.rs`) and one atomic DMA per main edge
//! (`dma/evidence.rs`). Never merge adjacent CPU strobes into a guessed file.
//! A fetch pins its sample before any intervening write. Consumption joins
//! that exact receipt, including across stops, without consulting the bus.

use super::{DMA, DMA_STORES, MAIN, PLANES, PRODUCERS, ROWS, SOUND, STORES};
use crate::{
    OverlayExtent, OverlayHistory, SparseCdl,
    evidence::{Boundary, Stage},
};
use alloc::vec::Vec;
use top_core::{Time, ngcd::NgcdDebugMemory};
use top_host_api::{
    DebugError, NgcdOverlay, NgcdOverlays,
    evidence::{
        ContinuitySegment, CycleKind, CycleRole, EvidenceBacking, EvidenceKey, EvidenceKind,
        EvidenceOrigin, EvidenceRecord, EvidenceView, InstructionMapping, OccurrenceId,
        PhysicalSpan, ProducerId, StoreId,
    },
    provenance::{TransferInput, TransferKind},
};

const RAM: [StoreId; 6] = {
    let mut ids = [StoreId(0); 6];
    let mut i = 0;
    while i < ids.len() {
        ids[i] = DMA_STORES[i].cycle_store();
        i += 1;
    }
    ids
};
pub(super) const ROM: StoreId = NgcdDebugMemory::SystemRom.cycle_store();

// Keep the writer independent of the smaller rolling provenance ring.
// Otherwise splitting a run could change which images have an initiating PC.
pub(super) struct Writer {
    pub(super) index: usize,
    pub(super) kind: TransferKind,
    pub(super) pc: Option<u64>,
    pub(super) source: Option<PhysicalSpan>,
}

struct Receipt {
    id: OccurrenceId,
    event: EvidenceKey,
    writer: Option<TransferKind>,
    pc: Option<u64>,
    source: Option<PhysicalSpan>,
}

pub(super) struct Images {
    segment: ContinuitySegment,
    history: OverlayHistory<'static>,
    receipts: Vec<Receipt>,
    pub(super) origins: Vec<EvidenceOrigin>,
    starts: [Vec<(u64, usize)>; 2],
}

impl Images {
    pub(super) fn new(segment: ContinuitySegment, ordinal: u64) -> Result<Self, DebugError> {
        let cdl = SparseCdl::new(&PRODUCERS, &STORES, &PLANES, &RAM)?;
        let mut history = cdl.overlays(segment);
        history.advance_ordinal(ordinal);
        Ok(Self {
            segment,
            history,
            receipts: Vec::new(),
            origins: Vec::with_capacity(ROWS),
            starts: [Vec::new(), Vec::new()],
        })
    }

    pub(super) fn last_ordinal(&self) -> Option<u64> {
        self.history
            .images()
            .last()
            .map(|i| i.generation.occurrence.ordinal)
    }

    fn current(&self, span: PhysicalSpan) -> Option<OccurrenceId> {
        self.history
            .ranges()
            .iter()
            .find(|r| {
                r.span.store == span.store && r.span.start <= span.start && r.span.end >= span.end
            })
            .map(|r| r.occurrence)
    }

    fn install(
        &mut self,
        span: PhysicalSpan,
        bytes: &[u8],
        event: EvidenceKey,
        input: Option<&Writer>,
    ) -> Option<OccurrenceId> {
        let mut pass = self.history.begin().ok()?;
        let piece = OverlayExtent {
            span,
            bytes: Some(bytes),
        };
        let staged = pass.complete_load(input.map(|_| event), &[piece]);
        pass.retain().ok()?;
        staged.ok()?;
        let images = self.history.images();
        let id = images.last()?.generation.occurrence;
        if self.receipts.len() >= images.len() {
            self.receipts.retain(|r| {
                images
                    .binary_search_by_key(&r.id, |i| i.generation.occurrence)
                    .is_ok()
            });
        }
        self.receipts.push(Receipt {
            id,
            event,
            writer: input.map(|w| w.kind),
            pc: input.and_then(|w| w.pc),
            source: input.and_then(|w| w.source),
        });
        Some(id)
    }

    fn write(
        &mut self,
        rows: &[EvidenceRecord],
        mut span: PhysicalSpan,
        writes: &mut [TransferInput],
        writers: &[Writer],
    ) -> (usize, Option<u64>) {
        let event = rows[0].part.event;
        let mut count = 1;
        // A wrap starts a new physical interval, even within one DMA.
        if event.producer == DMA {
            for next in &rows[1..] {
                let EvidenceBacking::Physical(part) = next.backing else {
                    break;
                };
                if next.part.event.producer != DMA
                    || next.part.event.at != event.at
                    || part.store != span.store
                    || part.start != span.end
                {
                    break;
                }
                span.end = part.end;
                count += 1;
            }
        }
        let bytes: Vec<_> = rows[..count]
            .iter()
            .flat_map(|r| r.data.to_le_bytes().into_iter().take(r.size as usize))
            .collect();
        let first = writers
            .binary_search_by_key(&self.origins.len(), |w| w.index)
            .expect("one writer per committed physical strobe");
        let id = self.install(span, &bytes, event, Some(&writers[first]));
        for w in writes.iter_mut().filter(|w| {
            w.producer == event.producer
                && w.at == event.at
                && w.destination.span.store == span.store
                && w.destination.span.start >= span.start
                && w.destination.span.end <= span.end
        }) {
            w.destination.generation = id;
        }
        (count, id.map(|id| id.ordinal))
    }

    fn sample(
        &mut self,
        row: &EvidenceRecord,
        rows: &[EvidenceRecord],
        writes: &mut [TransferInput],
        writers: &[Writer],
    ) -> (usize, Option<u64>) {
        let EvidenceBacking::Physical(span) = row.backing else {
            return (1, None);
        };
        if span.store == ROM {
            return (1, Some(0));
        }
        if !RAM.contains(&span.store) {
            return (1, None);
        }
        let generation = match row.kind {
            EvidenceKind::Instruction { fetch } => fetch.and_then(|part| {
                let index = rows[..self.origins.len()]
                    .iter()
                    .rposition(|r| r.part == part)?;
                self.origins[index].generation
            }),
            EvidenceKind::Cycle { kind, .. } if kind.is_write() => {
                return self.write(&rows[self.origins.len()..], span, writes, writers);
            }
            EvidenceKind::Cycle { kind, role, .. } => {
                let mut id = self.current(span);
                // Only an actual program sample can establish an unobserved
                // initial image. Discarded prefetches never become CODE.
                if id.is_none()
                    && (kind == CycleKind::Fetch || role == CycleRole::Operand)
                    && !self.history.ranges().iter().any(|r| {
                        r.span.store == span.store
                            && r.span.start < span.end
                            && span.start < r.span.end
                    })
                {
                    id = self.install(
                        span,
                        &row.data.to_le_bytes()[..row.size as usize],
                        row.part.event,
                        None,
                    );
                }
                id.map(|id| id.ordinal)
            }
        };
        (1, generation)
    }

    pub(super) fn retain(
        &mut self,
        stage: &Stage<'_>,
        writes: &mut [TransferInput],
        writers: &[Writer],
        missed_write: Option<usize>,
    ) {
        let rows = stage.staged();
        let from = self.origins.len();
        while self.origins.len() < rows.len() {
            if missed_write == Some(self.origins.len()) {
                self.gap();
            }
            let row = &rows[self.origins.len()];
            let (count, generation) = self.sample(row, rows, writes, writers);
            let mapping_revision = match row.kind {
                EvidenceKind::Cycle { .. } => Some(row.part.event.at.edge),
                EvidenceKind::Instruction { fetch } => fetch.map(|f| f.event.at.edge),
            };
            self.origins.extend(core::iter::repeat_n(
                EvidenceOrigin {
                    generation,
                    mapping_revision,
                },
                count,
            ));
        }
        if missed_write == Some(rows.len()) {
            self.gap();
        }
        for cpu in [MAIN, SOUND] {
            self.index_starts(stage, cpu, from);
        }
    }

    fn gap(&mut self) {
        if let Ok(mut pass) = self.history.begin() {
            pass.gap();
            let _ = pass.retain();
        }
    }

    fn index_starts(&mut self, stage: &Stage<'_>, cpu: ProducerId, from: usize) {
        let starts = &mut self.starts[usize::from(cpu.0)];
        starts.clear();
        let mut boundaries = stage
            .boundaries()
            .iter()
            .filter_map(|b| match b {
                Boundary::Start { key, pc } if key.producer == cpu => Some((*key, *pc)),
                _ => None,
            })
            .peekable();
        let mut start = None;
        for (index, row) in stage.staged().iter().enumerate().skip(from) {
            let key = row.part.event;
            if key.producer != cpu
                || row.part.byte != 0
                || !matches!(row.kind, EvidenceKind::Instruction { fetch: Some(_) })
            {
                continue;
            }
            while boundaries
                .peek()
                .is_some_and(|(k, _)| (k.at.edge, k.ordinal) < (key.at.edge, key.ordinal))
            {
                start = boundaries.next();
            }
            if let Some((first, _)) = start.take().filter(|(_, pc)| u64::from(*pc) == row.logical) {
                starts.push((first.at.edge, index));
            }
        }
    }

    pub(super) fn mapping(
        &self,
        stage: &Stage<'_>,
        cpu: usize,
        edge: u64,
    ) -> Option<InstructionMapping> {
        let starts = self.starts.get(cpu)?;
        let index = starts[starts.binary_search_by_key(&edge, |s| s.0).ok()?].1;
        let row = stage.staged().get(index)?;
        let EvidenceBacking::Physical(span) = row.backing else {
            return None;
        };
        let ordinal = self.origins[index].generation?;
        // System ROM mirrors every 512 KiB, except for the low vector
        // overlay. RAM mappings are limited to the proven fetch span.
        let (first, span) = if span.store == ROM {
            let end = if row.logical < 0x80 {
                0x80
            } else {
                STORES[1].byte_len
            };
            (
                row.logical.checked_sub(span.start)?,
                PhysicalSpan {
                    start: 0,
                    end,
                    ..span
                },
            )
        } else {
            (row.logical, span)
        };
        let view = EvidenceView::new(&PRODUCERS, &STORES, &PLANES, &[], 0).ok()?;
        let scope = view
            .location_scope(
                row.part.event.producer,
                first,
                span,
                OccurrenceId {
                    segment: self.segment,
                    ordinal,
                },
            )
            .ok()?;
        Some(InstructionMapping {
            scope,
            bank: None,
            slot: None,
        })
    }

    pub(super) fn snapshot(&self, cut: Time, dropped: u64) -> NgcdOverlays {
        let images = self
            .history
            .images()
            .iter()
            .zip(&self.receipts)
            .map(|(image, receipt)| {
                let id = image.generation.occurrence;
                debug_assert_eq!(id, receipt.id);
                let mut pieces = self.history.extents(id);
                let first = pieces.next().expect("sealed extent");
                let mut span = first.span;
                let mut bytes = first.bytes.expect("complete sample").to_vec();
                for part in pieces {
                    span.end = part.span.end;
                    bytes.extend_from_slice(part.bytes.expect("complete sample"));
                }
                let active = self
                    .history
                    .ranges()
                    .iter()
                    .filter(|r| r.occurrence == id)
                    .map(|r| r.span)
                    .collect();
                NgcdOverlay {
                    generation: image.generation,
                    span,
                    bytes,
                    active,
                    event: receipt.event,
                    writer: receipt.writer,
                    pc: receipt.pc,
                    source: receipt.source,
                    label: None,
                }
            })
            .collect();
        NgcdOverlays {
            cut,
            segment: self.segment,
            images,
            evicted: self.history.evicted(),
            dropped,
            lost_continuity: self.history.lost_continuity(),
        }
    }
}
