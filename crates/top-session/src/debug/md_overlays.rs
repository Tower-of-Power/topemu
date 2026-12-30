// SPDX-License-Identifier: MPL-2.0
//! Resolve the bounded, retained CDL prefix at freeze time (ADR-0086).
//! Only lanes of one observed beat form an installation. An instruction
//! inherits its fetch receipt, even across a stop or an identical reload.
//! Neither discovery nor the live bus participates in this projection.

use super::writers::committed_write;
use crate::{OverlayExtent, OverlayHistory, SparseCdl};
use alloc::{collections::BTreeMap, vec::Vec};
use top_core::Time;
use top_host_api::{
    DebugError, MdOverlays, TraceEntry,
    evidence::{
        ContextDictionary, ContextId, ContinuitySegment, CycleKind, CycleRole, CycleStatus,
        EvidenceBacking as Backing, EvidenceImage, EvidenceKey, EvidenceKind as Kind,
        EvidenceOrigin, EvidencePart, EvidenceRecord as Row, EvidenceView, InstructionMapping,
        OccurrenceId, OverlayInstallation, PhysicalSpan, ProducerKind, StoreId,
    },
    provenance::TransferKind,
};

pub(crate) struct Pins {
    pub(crate) images: Vec<EvidenceImage>,
    pub(crate) origins: Vec<EvidenceOrigin>,
    pub(crate) overlays: MdOverlays,
    // Eligibility for aggregate transfer replay against the whole-store
    // cut is independent of historical installation retention.
    pub(crate) edge_current: Vec<bool>,
}

/// Excluded CPU writes are kept outside the public coverage planes.
pub(crate) struct Journal<'a> {
    pub view: EvidenceView<'a>,
    pub private: &'a [Row],
    pub sparse: &'a SparseCdl<'static>,
    pub cut: Time,
    pub write_gaps: [Option<Time>; 2],
    pub epoch: u64,
    pub stores: &'a [StoreId],
}

struct Replay<'a> {
    history: OverlayHistory<'a>,
    receipts: BTreeMap<u64, (EvidenceKey, Option<TransferKind>)>,
}

// A retained fetch can precede this pass, or be absent after a clear.
// Resolve it in the public journal's native hardware order.
fn receipt(
    records: &[Row],
    origins: &[EvidenceOrigin],
    fetch: EvidencePart,
    order: impl Fn(EvidenceKey, EvidenceKey) -> core::cmp::Ordering,
) -> Option<u64> {
    let index = records
        .binary_search_by(|row| {
            order(row.part.event, fetch.event).then_with(|| row.part.byte.cmp(&fetch.byte))
        })
        .ok()?;
    (records[index].part == fetch)
        .then_some(origins[index].generation)
        .flatten()
}

impl Replay<'_> {
    fn current(&self, span: PhysicalSpan) -> Option<u64> {
        self.history
            .ranges()
            .iter()
            .find(|r| {
                r.span.store == span.store && r.span.start <= span.start && r.span.end >= span.end
            })
            .map(|r| r.occurrence.ordinal)
    }

    fn install(
        &mut self,
        span: PhysicalSpan,
        bytes: &[u8],
        event: EvidenceKey,
        writer: Option<TransferKind>,
    ) -> Option<u64> {
        let mut pass = self.history.begin().ok()?;
        let piece = OverlayExtent {
            span,
            bytes: Some(bytes),
        };
        pass.complete_load(writer.map(|_| event), &[piece]).ok()?;
        pass.retain().ok()?;
        let images = self.history.images();
        let ordinal = images.last()?.generation.occurrence.ordinal;
        if self.receipts.len() >= images.len() {
            self.receipts.retain(|id, _| {
                images
                    .binary_search_by_key(id, |i| i.generation.occurrence.ordinal)
                    .is_ok()
            });
        }
        self.receipts.insert(ordinal, (event, writer));
        Some(ordinal)
    }

    fn images(&self) -> Result<Vec<OverlayInstallation>, DebugError> {
        self.history
            .images()
            .iter()
            .map(|image| {
                let id = image.generation.occurrence;
                let &(event, writer) = self
                    .receipts
                    .get(&id.ordinal)
                    .ok_or(DebugError::Unavailable)?;
                let mut pieces = self.history.extents(id);
                let first = pieces.next().ok_or(DebugError::Unavailable)?;
                let mut span = first.span;
                let mut bytes = first.bytes.ok_or(DebugError::Unavailable)?.to_vec();
                for piece in pieces {
                    span.end = piece.span.end;
                    bytes.extend_from_slice(piece.bytes.ok_or(DebugError::Unavailable)?);
                }
                let active = self
                    .history
                    .ranges()
                    .iter()
                    .filter(|r| r.occurrence == id)
                    .map(|r| r.span)
                    .collect();
                Ok(OverlayInstallation {
                    generation: image.generation,
                    event,
                    writer,
                    span,
                    bytes,
                    active,
                    scope: None,
                    pc: None,
                    source: None,
                    label: None,
                })
            })
            .collect()
    }
}

impl Journal<'_> {
    fn row(&self, index: usize) -> &Row {
        let records = self.view.records();
        if index < records.len() {
            &records[index]
        } else {
            &self.private[index - records.len()]
        }
    }

    fn ordered_lanes(
        &self,
        order: impl Fn(EvidenceKey, EvidenceKey) -> core::cmp::Ordering,
        same_instant: impl Fn(Time, Time) -> bool,
    ) -> Vec<usize> {
        // Keep the published prefix in its original order for fetch lookup.
        let mut rows: Vec<_> = (0..self.view.records().len() + self.private.len())
            .filter(|&i| {
                matches!(self.row(i).backing, Backing::Physical(s) if self.stores.contains(&s.store))
            })
            .collect();
        if !self.private.is_empty() {
            rows.sort_unstable_by(|&a, &b| {
                let (a, b) = (self.row(a).part, self.row(b).part);
                order(a.event, b.event).then_with(|| a.byte.cmp(&b.byte))
            });
        }
        // Sampling precedes committed strobes at the same instant, even
        // when the writer ranks first or uses the other clock domain.
        let time = |i| self.row(i).part.event.at;
        for group in rows.chunk_by_mut(|&a, &b| same_instant(time(a), time(b))) {
            group.sort_by_key(|&i| committed_write(self.row(i)).is_some());
        }
        rows
    }

    // A shorter transfer can still fit after a lost write. Keep those
    // records in the CDL, but never let them inherit pre-gap bindings.
    fn known_prefix<'a>(
        &self,
        rows: &'a [usize],
        origins: &mut [EvidenceOrigin],
        gap: Option<Time>,
        compare: impl Fn(Time, Time) -> core::cmp::Ordering,
    ) -> &'a [usize] {
        let Some(at) = gap else { return rows };
        let end = rows.partition_point(|&i| compare(self.row(i).part.event.at, at).is_lt());
        for &i in &rows[end..] {
            if let Some(origin) = origins.get_mut(i) {
                origin.generation = None;
            }
        }
        &rows[..end]
    }

    pub(crate) fn resolve(
        &self,
        origins: &mut [EvidenceOrigin],
        order: impl Fn(EvidenceKey, EvidenceKey) -> core::cmp::Ordering,
        compare: impl Fn(Time, Time) -> core::cmp::Ordering,
        packed: impl Fn(&Row) -> Option<u8>,
    ) -> Result<MdOverlays, DebugError> {
        const STRIDE: u64 = 1 << 20;
        let segment = ContinuitySegment(self.epoch);
        let mut history = self.sparse.overlays(segment);
        // Reserve the low ordinals for whole-store snapshots. A journal
        // contains fewer than 2^20 lanes. Never alias another capture.
        history.advance_ordinal(self.epoch.saturating_add(1).saturating_mul(STRIDE));
        let mut replay = Replay {
            history,
            receipts: BTreeMap::new(),
        };
        let records = self.view.records();
        let row_at = |index| self.row(index);
        let rows = self.ordered_lanes(&order, |a, b| compare(a, b).is_eq());
        let gap = self
            .write_gaps
            .into_iter()
            .flatten()
            .min_by(|&a, &b| compare(a, b))
            .filter(|&t| compare(t, self.cut).is_lt());
        let mut rest = self.known_prefix(&rows, origins, gap, compare);
        while let Some(&first) = rest.first() {
            let row = row_at(first);
            let Backing::Physical(mut span) = row.backing else {
                unreachable!()
            };
            let event = row.part.event;
            let mut count = 1;
            let generation = match row.kind {
                Kind::Instruction { fetch } => {
                    fetch.and_then(|f| receipt(records, origins, f, &order))
                }
                Kind::Cycle {
                    status: CycleStatus::Ok,
                    kind,
                    role,
                } => {
                    let write = committed_write(row).is_some();
                    let program = kind == CycleKind::Fetch || role == CycleRole::Operand;
                    let current = replay.current(span);
                    if write || (program && current.is_none()) {
                        let mut bytes = [0; 4];
                        let sample = packed(row);
                        bytes[0] = sample.unwrap_or(row.data.to_le_bytes()[0]);
                        let mut width = 1;
                        for &index in rest.iter().skip(1).take(3) {
                            let next = row_at(index);
                            let Backing::Physical(lane) = next.backing else {
                                unreachable!()
                            };
                            if next.part.event != event || lane.store != span.store {
                                break;
                            }
                            // Both accepted dot strobes report the same packed
                            // byte. Give both CDL lanes one installation.
                            if write && lane == span && sample.is_some() {
                                count += 1;
                                break;
                            }
                            if lane.start != span.end || (!write && replay.current(lane).is_some())
                            {
                                break;
                            }
                            bytes[width] = packed(next).unwrap_or(next.data.to_le_bytes()[0]);
                            width += 1;
                            span.end = lane.end;
                            count += 1;
                        }
                        let writer = write.then(|| writer(self.view, event));
                        replay.install(span, &bytes[..width], event, writer)
                    } else {
                        current
                    }
                }
                Kind::Cycle { .. } => None,
            };
            for &index in &rest[..count] {
                if let Some(origin) = origins.get_mut(index) {
                    origin.generation = generation;
                }
            }
            rest = &rest[count..];
        }
        if self.view.dropped != 0 || gap.is_some() {
            if let Ok(mut pass) = replay.history.begin() {
                pass.gap();
                let _ = pass.retain();
            }
        }
        Ok(MdOverlays {
            cut: self.cut,
            segment,
            stores: self.stores.to_vec(),
            images: replay.images()?,
            dropped: self.view.dropped,
            evicted: replay.history.evicted(),
            lost_continuity: replay.history.lost_continuity(),
        })
    }
}

fn writer(view: EvidenceView<'_>, event: EvidenceKey) -> TransferKind {
    match view
        .producers()
        .iter()
        .find(|p| p.id == event.producer)
        .map(|p| p.kind)
    {
        Some(ProducerKind::Cpu { isa: "sh2" }) => TransferKind::Unknown,
        Some(ProducerKind::Cpu { .. }) => TransferKind::CpuWrite,
        Some(ProducerKind::Dma) => TransferKind::DmaCopy,
        _ => TransferKind::DeviceTransfer,
    }
}

/// Z80 consumption can follow the instruction start. Locate the start in
/// the same CPU's trace interval and require the observed PC and first byte.
/// A missing receipt (including one before attach) never gets a context.
pub(super) fn qualify<'a>(
    trace: &(impl Iterator<Item = (&'a TraceEntry, &'a core::cell::Cell<Option<ContextId>>)> + Clone),
    contexts: &mut ContextDictionary,
    pins: &Pins,
    view: EvidenceView<'_>,
    md_time: impl Fn(Time) -> Time,
) {
    for producer in view.producers() {
        let Some(source) = producer.source else {
            continue;
        };
        let mut starts = trace.clone().filter(|(e, _)| e.source == source).peekable();
        let mut current = starts.next();
        for (row, origin) in view.records().iter().zip(&pins.origins) {
            if row.part.event.producer != producer.id
                || row.part.byte != 0
                || !matches!(row.kind, Kind::Instruction { fetch: Some(_) })
            {
                continue;
            }
            let edge = md_time(row.part.event.at).edge;
            while starts.peek().is_some_and(|(e, _)| e.cut.edge <= edge) {
                current = starts.next();
            }
            let Some((entry, context)) = current else {
                break;
            };
            let (Backing::Physical(span), Some(ordinal)) = (row.backing, origin.generation) else {
                continue;
            };
            if context.get().is_some()
                || entry.cut.edge > edge
                || u64::from(entry.pc) != row.logical
                || entry.instruction_bytes().first() != Some(&row.data.to_le_bytes()[0])
                || !pins.overlays.stores.contains(&span.store)
            {
                continue;
            }
            let occurrence = OccurrenceId {
                segment: pins.overlays.segment,
                ordinal,
            };
            if let Ok(scope) = view.location_scope(producer.id, row.logical, span, occurrence) {
                let mapping = InstructionMapping {
                    scope,
                    bank: None,
                    slot: None,
                };
                context.set(contexts.project_mapping(entry.pc, mapping).context);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debug::md_evidence::{CPUS, MAIN, SOUND, WORK};
    use top_host_api::evidence::{EvidencePlane, Size, StoreDescriptor};

    fn work_log() -> SparseCdl<'static> {
        SparseCdl::new(
            &CPUS,
            &[StoreDescriptor {
                id: WORK,
                name: "Work RAM",
                byte_len: 65536,
            }],
            &[
                EvidencePlane {
                    producer: MAIN,
                    store: WORK,
                },
                EvidencePlane {
                    producer: SOUND,
                    store: WORK,
                },
            ],
            &[WORK],
        )
        .unwrap()
    }

    fn beat(edge: u64, kind: CycleKind) -> Row {
        Row {
            part: EvidencePart {
                event: EvidenceKey {
                    producer: MAIN,
                    at: Time::md(edge),
                    ordinal: 0,
                },
                byte: 0,
            },
            logical: 0xff_0000,
            backing: Backing::Physical(PhysicalSpan {
                store: WORK,
                start: 0,
                end: 1,
            }),
            size: Size::Byte,
            data: 0x70,
            kind: Kind::Cycle {
                kind,
                status: CycleStatus::Ok,
                role: CycleRole::Data,
            },
        }
    }

    #[test]
    fn queued_fetch_keeps_the_first_installation_through_an_identical_reload() {
        let sparse = work_log();
        let fetch = beat(2, CycleKind::Fetch);
        // The sound CPU ranks first at this edge. Its write still takes
        // effect only after the main CPU has sampled the queued opcode.
        let mut reload = beat(2, CycleKind::Write);
        reload.part.event.producer = SOUND;
        let rows = [
            beat(1, CycleKind::Write),
            reload,
            fetch,
            Row {
                kind: Kind::Instruction {
                    fetch: Some(fetch.part),
                },
                ..beat(4, CycleKind::Read)
            },
        ];
        let mut origins = [EvidenceOrigin {
            generation: None,
            mapping_revision: None,
        }; 4];
        let mut journal = Journal {
            view: sparse.view(&rows, 0).unwrap(),
            private: &[],
            sparse: &sparse,
            cut: Time::md(5),
            write_gaps: [None; 2],
            epoch: 1,
            stores: &[WORK],
        };
        let key = |k: EvidenceKey| (k.at.edge, k.producer == MAIN);
        let order = |a, b| key(a).cmp(&key(b));
        let history = journal
            .resolve(&mut origins, order, |a, b| a.edge.cmp(&b.edge), |_| None)
            .unwrap();
        assert_eq!(history.images.len(), 2);
        assert_eq!(origins[0], origins[3]);
        assert_ne!(origins[0], origins[1]);
        assert_eq!(origins[0], origins[2]);
        assert_eq!(
            history.images[0].generation.digest,
            history.images[1].generation.digest
        );
        journal.epoch += 1;
        journal.view = sparse.view(&rows, 1).unwrap();
        let after = journal
            .resolve(&mut origins, order, |a, b| a.edge.cmp(&b.edge), |_| None)
            .unwrap();
        assert!(after.lost_continuity);
        assert!(after.images.iter().all(|i| i.active.is_empty()));
        assert!(
            after.images[0].generation.occurrence.ordinal
                > history.images[1].generation.occurrence.ordinal
        );
    }

    #[test]
    fn missing_receipt_is_unavailable() {
        let sparse = work_log();
        let mut replay = Replay {
            history: sparse.overlays(ContinuitySegment(1)),
            receipts: BTreeMap::new(),
        };
        let row = beat(1, CycleKind::Fetch);
        let Backing::Physical(span) = row.backing else {
            unreachable!()
        };
        replay.install(span, &[0x70], row.part.event, None).unwrap();
        replay.receipts.clear();
        assert_eq!(replay.images(), Err(DebugError::Unavailable));
    }

    #[test]
    fn dropped_wide_write_keeps_a_later_byte_fetch_unqualified() {
        use crate::debug::md_evidence::Pass;
        use top_core::observe::{CycleReq, MdCartByte, MdOrigin};
        let sparse = work_log();
        let mut pass = Pass::empty(2);
        let cycle = |at, kind, size| MdOrigin::Cartridge {
            req: CycleReq {
                kind,
                size,
                addr: 0xff_0000,
                ..CycleReq::default()
            },
            at,
            data: 0x70,
            status: CycleStatus::Ok,
            lanes: [MdCartByte::Storage(WORK, 0), MdCartByte::Storage(WORK, 1)],
        };
        let _ = pass.observe(cycle(1, CycleKind::Write, Size::Byte), true);
        let mark = pass.mark();
        let _ = pass.observe(cycle(2, CycleKind::Write, Size::Word), true);
        let _ = pass.observe(cycle(3, CycleKind::Fetch, Size::Byte), true);
        assert_eq!(pass.records().len(), 2);
        let journal = Journal {
            view: sparse.view(pass.records(), 1).unwrap(),
            private: &[],
            sparse: &sparse,
            cut: Time::md(4),
            write_gaps: pass.write_gaps(),
            epoch: 1,
            stores: &[WORK],
        };
        let mut origins = [EvidenceOrigin {
            generation: Some(1),
            mapping_revision: None,
        }; 2];
        let history = journal
            .resolve(
                &mut origins,
                |a, b| a.at.edge.cmp(&b.at.edge),
                |a, b| a.edge.cmp(&b.edge),
                |_| None,
            )
            .unwrap();
        assert_eq!(history.images.len(), 1);
        assert!(history.lost_continuity);
        assert_eq!(
            origins[0].generation,
            Some(history.images[0].generation.occurrence.ordinal)
        );
        assert_eq!(origins[1].generation, None);
        pass.rewind(&mark);
        assert_eq!(pass.write_gaps(), [None; 2]);
    }

    #[test]
    fn trace_context_ids_outlive_ring_eviction_until_clear() {
        use crate::debug::trace::TraceBuffer;
        use top_host_api::{TraceConfig, TraceCpuMask};
        let sparse = work_log();
        let mut rows = Vec::new();
        for edge in [1, 3, 5] {
            let fetch = beat(edge, CycleKind::Fetch);
            rows.push(fetch);
            rows.push(Row {
                kind: Kind::Instruction {
                    fetch: Some(fetch.part),
                },
                ..beat(edge + 1, CycleKind::Read)
            });
        }
        let view = sparse.view(&rows, 0).unwrap();
        let pins = Pins {
            edge_current: Vec::new(),
            images: Vec::new(),
            origins: [1, 1, 2, 2, 3, 3]
                .map(|n| EvidenceOrigin {
                    generation: Some(n),
                    mapping_revision: None,
                })
                .to_vec(),
            overlays: MdOverlays {
                cut: Time::md(7),
                segment: ContinuitySegment(1),
                stores: alloc::vec![WORK],
                images: Vec::new(),
                evicted: 0,
                dropped: 0,
                lost_continuity: false,
            },
        };
        let config = TraceConfig {
            capacity: 2,
            ..TraceConfig::for_cpus(TraceCpuMask::M68K)
        };
        let mut ring = TraceBuffer::new(config, 1, 0);
        let start = |edge| TraceEntry {
            context: None,
            seq: 0,
            cut: Time::md(edge),
            source: crate::M68K,
            pc: 0xff_0000,
            bank: None,
            bytes: [0x70; top_host_api::MAX_TRACE_BYTES],
            len: 1,
            registers: None,
            snes: None,
        };
        ring.record_md(None, start(2));
        ring.record_md(None, start(4));
        ring.bind_md(&pins, view, |t| t);
        let first = ring.view();
        assert_eq!(first.contexts.rows().len(), 2);
        ring.record_md(None, start(6));
        ring.bind_md(&pins, view, |t| t);
        let next = ring.view();
        assert_eq!(next.entries[0].context, first.entries[1].context);
        assert_eq!(next.contexts.rows().len(), 3);
        assert!(next.contexts.rows().starts_with(first.contexts.rows()));
        assert!(!ring.reconfigure(config, 2));
        assert_eq!(ring.view(), next);
        ring.clear(2);
        assert!(ring.view().contexts.rows().is_empty());
    }
}
