// SPDX-License-Identifier: MPL-2.0
//! Resolve the retained prefix in application order. The board supplies
//! committed lanes (`board/evidence.rs`) and one atomic DMA per main edge
//! (`dma/evidence.rs`). Never merge adjacent CPU strobes into a guessed file.
//! A fetch pins its sample before any intervening write. Consumption joins
//! that exact receipt, including across stops, without consulting the bus.

use super::{
    DMA, DMA_STORES, INSTALLATIONS, MAIN, PLANES, PRODUCERS, ROWS, SOUND, STORES, loader::Name,
};
use crate::{
    OverlayExtent, OverlayHistory, OverlayRange, SparseCdl,
    debug::ym2610::samples::Read,
    evidence::{Boundary, Stage},
};
use alloc::{collections::BTreeMap, vec::Vec};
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
    pub(super) pc: Option<u32>,
    pub(super) name: Option<Name>,
    pub(super) source: Option<PhysicalSpan>,
}

struct Receipt {
    id: OccurrenceId,
    event: EvidenceKey,
    writer: Option<TransferKind>,
    pc: Option<u64>,
    name: Option<Name>,
    source: Option<PhysicalSpan>,
}

pub(super) struct Images {
    // The immutable ROM installation lasts for the whole observation.
    first_segment: ContinuitySegment,
    segment: ContinuitySegment,
    history: OverlayHistory<'static>,
    receipts: Vec<Receipt>,
    pub(super) origins: Vec<EvidenceOrigin>,
    // Within a prefix, eviction must not retroactively change the
    // mapping of a retained trace or profile entry.
    starts: [Vec<(u64, usize)>; 2],
    installations: Vec<(OccurrenceId, PhysicalSpan)>,
    // Live PCM fragments at the start of this CDL prefix, before any
    // subsequent writes in the same pass as an ADPCM key-on.
    initial_pcm: Vec<OverlayRange>,
}

impl Images {
    pub(super) fn new(segment: ContinuitySegment, ordinal: u64) -> Result<Self, DebugError> {
        let cdl = SparseCdl::new(&PRODUCERS, &STORES, &PLANES, &RAM)?;
        let mut history = cdl.overlays(segment);
        history.advance_ordinal(ordinal);
        Ok(Self {
            first_segment: segment,
            segment,
            history,
            receipts: Vec::new(),
            origins: Vec::with_capacity(ROWS),
            starts: core::array::from_fn(|_| Vec::with_capacity(ROWS)),
            installations: Vec::with_capacity(INSTALLATIONS),
            initial_pcm: Vec::with_capacity(OverlayHistory::MAX_RANGES),
        })
    }

    pub(super) fn advance_segment(&mut self, segment: ContinuitySegment) -> Result<(), DebugError> {
        self.history.advance_segment(segment)?;
        self.segment = segment;
        Ok(())
    }

    pub(super) fn segment(&self) -> ContinuitySegment {
        self.segment
    }

    pub(super) fn first_segment(&self) -> ContinuitySegment {
        self.first_segment
    }

    fn installation(&self, ordinal: u64) -> Option<(OccurrenceId, PhysicalSpan)> {
        let index = self
            .installations
            .binary_search_by_key(&ordinal, |(id, _)| id.ordinal)
            .ok()?;
        Some(self.installations[index])
    }

    pub(super) fn occurrence(&self, index: usize) -> Option<OccurrenceId> {
        let ordinal = self.origins.get(index)?.generation?;
        if ordinal == 0 {
            return Some(OccurrenceId {
                segment: self.first_segment,
                ordinal,
            });
        }
        Some(self.installation(ordinal)?.0)
    }

    pub(super) fn restart_prefix(&mut self) {
        self.origins.clear();
        // A fresh fetch can reuse a live generation without installing it
        // again. Keep its original window even if only a fragment survives.
        let live = self.history.ranges();
        self.initial_pcm.clear();
        self.initial_pcm.extend(
            live.iter()
                .filter(|r| r.span.store == NgcdDebugMemory::Pcm.cycle_store())
                .copied(),
        );
        self.installations
            .retain(|(id, _)| live.iter().any(|range| range.occurrence == *id));
        for starts in &mut self.starts {
            starts.clear();
        }
    }

    pub(super) fn video_counters(&self) -> (u64, bool) {
        (self.history.evicted(), self.history.lost_continuity())
    }

    pub(super) fn video_generation(
        &self,
        stage: &Stage<'_>,
        span: PhysicalSpan,
        before: Time,
    ) -> Option<OccurrenceId> {
        if self.history.lost_continuity() {
            return None;
        }
        // The transfer ring may already have evicted the write. Locate
        // the last physical strobe first, then check its exact receipt.
        // Another lane can keep an older, superseded image pinned.
        let index = stage.staged().iter().rposition(|row| {
            row.part.event.at.edge < before.edge
                && matches!(row.kind, EvidenceKind::Cycle {kind,..} if kind.is_write())
                && matches!(row.backing, EvidenceBacking::Physical(part)
                    if part.store == span.store && part.start <= span.start && part.end >= span.end)
        });
        let id = match index {
            Some(i) => self.occurrence(i)?,
            None => self.current(span)?,
        };
        let receipt = self.receipts.binary_search_by_key(&id, |r| r.id).ok()?;
        (self.receipts[receipt].event.at.edge < before.edge).then_some(id)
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
        self.installations.push((id, span));
        self.receipts.push(Receipt {
            id,
            event,
            writer: input.map(|w| w.kind),
            pc: input.and_then(|w| w.pc).map(u64::from),
            name: input.and_then(|w| w.name),
            source: input.and_then(|w| w.source),
        });
        Some(id)
    }

    fn write(
        &mut self,
        rows: &[EvidenceRecord],
        mut span: PhysicalSpan,
        writes: &mut [TransferInput],
        metadata: &[Writer],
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
        let Ok(first) = metadata.binary_search_by_key(&self.origins.len(), |w| w.index) else {
            // An unaccounted write can supersede an earlier binding.
            self.gap();
            return (count, None);
        };
        let id = self.install(span, &bytes, event, Some(&metadata[first]));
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
        metadata: &[Writer],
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
                return self.write(&rows[self.origins.len()..], span, writes, metadata);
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
        metadata: &[Writer],
        missed_write: Option<usize>,
    ) {
        let rows = stage.staged();
        let from = self.origins.len();
        while self.origins.len() < rows.len() {
            if missed_write == Some(self.origins.len()) {
                self.gap();
            }
            let row = &rows[self.origins.len()];
            let (count, generation) = self.sample(row, rows, writes, metadata);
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
        // Each new index points at a distinct newly retained opcode.
        if from == stage.staged().len() {
            return;
        }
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

    pub(super) fn continuous(&self) -> bool {
        !self.history.lost_continuity()
    }

    // The final overlay map may include replacements *after* the strobe.
    // Use only the admitted prefix observed at that point, including
    // earlier same-tick strobes. Each DMA fragment has its load's ordinal.
    pub(super) fn pcm_start(&self, rows: &[EvidenceRecord], address: u32) -> Option<OccurrenceId> {
        let address = u64::from(address);
        let index = rows.iter().rposition(|row| {
            matches!(row.kind, EvidenceKind::Cycle { kind, .. } if kind.is_write())
                && matches!(row.backing, EvidenceBacking::Physical(span)
                    if span.store == NgcdDebugMemory::Pcm.cycle_store()
                        && (span.start..span.end).contains(&address))
        });
        match index {
            Some(i) => self.occurrence(i),
            None => self
                .initial_pcm
                .iter()
                .find(|r| (r.span.start..r.span.end).contains(&address))
                .map(|r| r.occurrence),
        }
    }

    // The same rule as `pcm_start` for every fetch of a pass, in one sweep.
    // A pass only appends rows, so the prefixes never go back. An upload can
    // hold far more bytes than a pass reads, so follow only the bytes read.
    pub(super) fn resolve_pcm(&self, rows: &[EvidenceRecord], reads: &mut [Read]) {
        let mut installed: BTreeMap<u64, Option<OccurrenceId>> = reads
            .iter()
            .filter(|read| read.prefix.is_some())
            .map(|read| (read.event.address.into(), None))
            .collect();
        for live in &self.initial_pcm {
            for (_, current) in installed.range_mut(live.span.start..live.span.end) {
                *current = Some(live.occurrence);
            }
        }
        let mut next = 0;
        for read in reads {
            let Some(prefix) = read.prefix.filter(|&n| n <= rows.len()) else {
                continue;
            };
            while next < prefix {
                let row = &rows[next];
                if let (EvidenceKind::Cycle { kind, .. }, EvidenceBacking::Physical(span)) =
                    (row.kind, row.backing)
                {
                    if kind.is_write() && span.store == NgcdDebugMemory::Pcm.cycle_store() {
                        for (_, current) in installed.range_mut(span.start..span.end) {
                            *current = self.occurrence(next);
                        }
                    }
                }
                next += 1;
            }
            read.generation = installed
                .get(&u64::from(read.event.address))
                .copied()
                .flatten();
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
        let ordinal = self.origins.get(index)?.generation?;
        // System ROM mirrors every 512 KiB, except for the low vector
        // overlay. RAM uses the original installation, even after a
        // partial overwrite. Preserve the logical alias of the fetch.
        let (first, span, id) = if span.store == ROM {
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
                self.occurrence(index)?,
            )
        } else {
            let (id, original) = self.installation(ordinal)?;
            if original.store != span.store || span.end > original.end {
                return None;
            }
            let offset = span.start.checked_sub(original.start)?;
            (row.logical.checked_sub(offset)?, original, id)
        };
        let view = EvidenceView::new(&PRODUCERS, &STORES, &PLANES, &[], 0).ok()?;
        let scope = view
            .location_scope(row.part.event.producer, first, span, id)
            .ok()?;
        Some(InstructionMapping {
            scope,
            bank: None,
            slot: None,
        })
    }

    pub(super) fn snapshot(&self, cut: Time, dropped: u64) -> Result<NgcdOverlays, DebugError> {
        if self.history.images().len() != self.receipts.len() {
            return Err(DebugError::Unavailable);
        }
        let images = self
            .history
            .images()
            .iter()
            .zip(&self.receipts)
            .map(|(image, receipt)| {
                let id = image.generation.occurrence;
                if id != receipt.id {
                    return Err(DebugError::Unavailable);
                }
                let mut pieces = self.history.extents(id);
                let first = pieces.next().ok_or(DebugError::Unavailable)?;
                let mut span = first.span;
                let mut bytes = first.bytes.ok_or(DebugError::Unavailable)?.to_vec();
                for part in pieces {
                    if part.span.store != span.store || part.span.start != span.end {
                        return Err(DebugError::Unavailable);
                    }
                    span.end = part.span.end;
                    bytes.extend_from_slice(part.bytes.ok_or(DebugError::Unavailable)?);
                }
                let active = self
                    .history
                    .ranges()
                    .iter()
                    .filter(|r| r.occurrence == id)
                    .map(|r| r.span)
                    .collect();
                let producer = match span.store {
                    store if store == NgcdDebugMemory::Program.cycle_store() => Some(MAIN),
                    store if store == NgcdDebugMemory::SoundRam.cycle_store() => Some(SOUND),
                    _ => None,
                };
                let scope = producer
                    .map(|cpu| {
                        EvidenceView::new(&PRODUCERS, &STORES, &PLANES, &[], 0)?
                            .location_scope(cpu, span.start, span, id)
                    })
                    .transpose()?;
                Ok(NgcdOverlay {
                    scope,
                    generation: image.generation,
                    span,
                    bytes,
                    active,
                    event: receipt.event,
                    writer: receipt.writer,
                    pc: receipt.pc,
                    source: receipt.source,
                    label: receipt.name.map(Name::label),
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(NgcdOverlays {
            cut,
            segment: self.segment,
            images,
            evicted: self.history.evicted(),
            dropped,
            lost_continuity: self.history.lost_continuity(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::Capture;
    use super::*;
    use top_core::{ProbeEvent, observe::DecodeEvent};
    use top_host_api::{
        evidence::{ContextDictionary, CycleStatus, EvidencePart, Size},
        provenance::{ProvenanceConfig, TransferProvenance},
    };

    fn word(
        producer: ProducerId,
        tick: u64,
        kind: CycleKind,
        address: u64,
        data: u32,
    ) -> EvidenceRecord {
        EvidenceRecord {
            part: EvidencePart {
                event: EvidenceKey {
                    producer,
                    at: Time::ngcd(tick),
                    ordinal: 0,
                },
                byte: 0,
            },
            logical: address,
            kind: EvidenceKind::Cycle {
                kind,
                status: CycleStatus::Ok,
                role: if kind == CycleKind::Fetch {
                    CycleRole::Opcode
                } else {
                    CycleRole::Data
                },
            },
            backing: EvidenceBacking::Physical(PhysicalSpan {
                store: RAM[0],
                start: address,
                end: address + 2,
            }),
            size: Size::Word,
            data,
        }
    }

    fn execute(capture: &mut Capture, at: u64, pc: u32, opcode: u16) {
        capture.probe(&ProbeEvent::Insn { master: 0, pc, at });
        capture.decode(
            Time::ngcd(at),
            DecodeEvent::M68kWord {
                address: pc,
                word: opcode,
            },
        );
        capture.probe(&ProbeEvent::InsnEnd {
            master: 0,
            at: at + 1,
        });
    }

    #[test]
    fn missing_writer_metadata_invalidates_bindings_without_publishing_a_replacement() {
        let mut images = Images::new(ContinuitySegment(1), 0).unwrap();
        let row = word(MAIN, 1, CycleKind::Write, 0x400, 0x0170);
        let EvidenceBacking::Physical(span) = row.backing else {
            unreachable!();
        };
        let _ = images
            .install(span, &[0x70, 0], row.part.event, None)
            .unwrap();
        assert_eq!(images.write(&[row], span, &mut [], &[]), (1, None));
        let history = images.snapshot(Time::ngcd(2), 0).unwrap();
        assert!(history.lost_continuity);
        assert_eq!(history.images.len(), 1);
        assert!(history.images[0].active.is_empty());
        images.receipts.clear();
        assert_eq!(
            images.snapshot(Time::ngcd(2), 0),
            Err(DebugError::Unavailable)
        );
    }

    #[test]
    fn retained_starts_share_the_original_dma_window_across_partial_replacement() {
        let mut capture = Capture::new(Time::ngcd(0));
        capture
            .set_config(Some(ProvenanceConfig::default()))
            .unwrap();
        capture.cycle(0, &[word(DMA, 1, CycleKind::Write, 0x400, 0x0170)]);
        capture.cycle(1, &[word(DMA, 1, CycleKind::Write, 0x402, 0x754e)]);
        capture.cycle(2, &[word(MAIN, 2, CycleKind::Fetch, 0x400, 0x0170)]);
        capture.cycle(3, &[word(MAIN, 3, CycleKind::Fetch, 0x402, 0x754e)]);
        execute(&mut capture, 4, 0x400, 0x7001);
        capture.finish(Time::ngcd(5), true);
        let journal = capture.journal.as_ref().unwrap();
        let original = journal.images.mapping(&journal.stage, 0, 4).unwrap();
        assert_eq!(original.scope.logical(), 0x400..0x404);
        assert_eq!(original.scope.physical_start(), 0x400);

        // The sound observer still needs both the original DMA window
        // and the queued fetch when the transfer ring starts a new segment.
        capture.start_sound(Time::ngcd(5)).unwrap();
        capture.clear().unwrap();
        capture.cycle(4, &[word(MAIN, 5, CycleKind::Write, 0x400, 0x0270)]);
        capture.cycle(5, &[word(MAIN, 6, CycleKind::Fetch, 0x404, 0)]);
        execute(&mut capture, 7, 0x402, 0x4e75);
        capture.finish(Time::ngcd(8), true);
        let journal = capture.journal.as_ref().unwrap();
        assert_eq!(journal.images.mapping(&journal.stage, 0, 4), Some(original));
        let next = journal.images.mapping(&journal.stage, 0, 7).unwrap();
        assert_eq!(next, original);
        assert_eq!(journal.images.starts[0].len(), 2);
        let mut dictionary = ContextDictionary::default();
        let first = dictionary.project_mapping(0x400, original);
        let second = dictionary.project_mapping(0x402, next);
        assert_eq!(first.context, second.context);
        assert_eq!(dictionary.rows(), &[original]);
        let history = capture.overlays().unwrap();
        assert_eq!(history.images[0].active[0].start, 0x402);
        assert_eq!(
            history.images[0].generation.occurrence,
            original.scope.occurrence()
        );
        assert!(history.segment > original.scope.occurrence().segment);
        assert_eq!(
            history.images[1].generation.occurrence.segment,
            history.segment
        );
        capture.stop_sound();
        capture.clear().unwrap();
        let journal = capture.journal.as_ref().unwrap();
        assert!(journal.images.mapping(&journal.stage, 0, 4).is_none());
    }
}
