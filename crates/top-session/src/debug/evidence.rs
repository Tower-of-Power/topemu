// SPDX-License-Identifier: MPL-2.0
//! Sparse physical coverage derived from retained ADR-0084 events. Only the
//! producer plane owns flags. A store read unions its planes, so an alias
//! needs neither a second table nor a mapping lookup at the debugger cut.

use super::{cdl::modified_code, overlays::OverlayHistory};
use alloc::{boxed::Box, vec::Vec};
use top_host_api::{
    CdlFlags, DebugError,
    evidence::{
        CycleKind, CycleRole, EvidenceBacking, EvidenceKind, EvidencePlane, EvidenceRecord,
        EvidenceView, MAX_BYTES, MAX_STORES, MAX_VIEW_BYTES, PhysicalSpan, ProducerDescriptor,
        ProducerId, StoreDescriptor, StoreId,
    },
};

const PAGE_BYTES: usize = 4096;

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct PageKey {
    store: StoreId,
    number: u64,
    producer: ProducerId,
}

struct Page {
    key: PageKey,
    // Empty only during admission of a split event.
    flags: Option<Box<[CdlFlags; PAGE_BYTES]>>,
}

/// Opt-in, host-only CDL for one composition. Producer IDs never index a
/// legacy CPU mask. A write that modifies previously executed storage adds
/// `MODIFIED_CODE` to the writer's plane and thus to the store union.
pub struct SparseCdl<'a> {
    producers: &'a [ProducerDescriptor],
    stores: &'a [StoreDescriptor],
    planes: &'a [EvidencePlane],
    writable: &'a [StoreId],
    pages: Vec<Page>,
    ram_code_writes: u64,
    dropped: u64,
}

// Charge the full index even when sparse, plus the borrowed writable set.
// The family must fit all journal, staging and rollback data in the balance.
const _: () = assert!(SparseCdl::MAX_PAYLOAD_BYTES + MAX_VIEW_BYTES <= MAX_BYTES);

impl<'a> SparseCdl<'a> {
    /// Shared by all stores and producers. A high offset costs one page.
    pub const MAX_PAGES: usize = 1024;
    /// Maximum coverage payload including metadata, within the ADR-0084 budget.
    pub const MAX_PAYLOAD_BYTES: usize = size_of::<Self>()
        + MAX_STORES * size_of::<StoreId>()
        + Self::MAX_PAGES * (size_of::<Page>() + size_of::<[CdlFlags; PAGE_BYTES]>());
    /// Maximum number of bytes queried at a time, including across page edges.
    pub const MAX_READ_BYTES: usize = PAGE_BYTES;

    /// Use the composition's sorted dictionaries. `writable` lists the stores
    /// that accept hardware writes, independently of debugger edit/freeze policy.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for invalid dictionaries or an
    /// unsorted, repeated or unknown writable store.
    pub fn new(
        producers: &'a [ProducerDescriptor],
        stores: &'a [StoreDescriptor],
        planes: &'a [EvidencePlane],
        writable: &'a [StoreId],
    ) -> Result<Self, DebugError> {
        EvidenceView::new(producers, stores, planes, &[], 0)?;
        if writable.len() > stores.len()
            || !writable.is_sorted_by(|a, b| a < b)
            || writable
                .iter()
                .any(|id| stores.binary_search_by_key(id, |s| s.id).is_err())
        {
            return Err(DebugError::InvalidTarget);
        }
        Ok(Self {
            producers,
            stores,
            planes,
            writable,
            pages: Vec::with_capacity(Self::MAX_PAGES),
            ram_code_writes: 0,
            dropped: 0,
        })
    }

    /// Start an independent, opt-in RAM history using the same validated
    /// composition. The workspace supplies a fresh segment on every attach.
    #[must_use]
    pub fn overlays(
        &self,
        segment: top_host_api::evidence::ContinuitySegment,
    ) -> OverlayHistory<'a> {
        OverlayHistory::new(
            segment,
            self.producers,
            self.stores,
            self.planes,
            self.writable,
        )
    }

    /// Apply a newly retained batch once, in semantic order. Supply all
    /// fragments of each event together, after discovery/replay is settled.
    /// A full directory drops the whole offending event, never an old page.
    ///
    /// # Errors
    /// Invalid evidence rejects the entire batch before changing any flags.
    pub fn retain(&mut self, records: &[EvidenceRecord]) -> Result<(), DebugError> {
        let view = EvidenceView::new(self.producers, self.stores, self.planes, records, 0)?;
        for event in view.records().chunk_by(|a, b| a.part.event == b.part.event) {
            if !self.admit(event) {
                self.dropped = self.dropped.saturating_add(event.len() as u64);
                continue;
            }
            for row in event {
                if let Some(span) = classified_span(row) {
                    self.mark(row, span);
                }
            }
        }
        Ok(())
    }

    fn admit(&mut self, event: &[EvidenceRecord]) -> bool {
        let original_len = self.pages.len();
        for row in event {
            let Some(span) = classified_span(row) else {
                continue;
            };
            for number in page_number(span.start)..=page_number(span.end - 1) {
                let key = PageKey {
                    store: span.store,
                    number,
                    producer: row.part.event.producer,
                };
                if let Err(index) = self.pages.binary_search_by_key(&key, |p| p.key) {
                    if self.pages.len() == Self::MAX_PAGES {
                        if self.pages.len() != original_len {
                            self.pages.retain(|p| p.flags.is_some());
                        }
                        return false;
                    }
                    self.pages.insert(index, Page { key, flags: None });
                }
            }
        }
        true
    }

    fn mark(&mut self, row: &EvidenceRecord, span: PhysicalSpan) {
        let writable = self.writable.binary_search(&span.store).is_ok();
        for offset in span.start..span.end {
            let flags = match row.kind {
                EvidenceKind::Instruction { .. } if row.part.byte == 0 && offset == span.start => {
                    CdlFlags::CODE
                }
                EvidenceKind::Instruction { .. } => CdlFlags::OPERAND,
                EvidenceKind::Cycle { kind, .. } if kind.is_write() => {
                    let prior = self.flags(span.store, None, offset);
                    CdlFlags::DATA_WRITE | modified_code(prior, writable, &mut self.ram_code_writes)
                }
                EvidenceKind::Cycle { .. } => CdlFlags::DATA_READ,
            };
            let key = PageKey {
                store: span.store,
                number: page_number(offset),
                producer: row.part.event.producer,
            };
            let index = self
                .pages
                .binary_search_by_key(&key, |p| p.key)
                .expect("admitted page");
            let page = self.pages[index]
                .flags
                .get_or_insert_with(|| Box::new([CdlFlags::NONE; PAGE_BYTES]));
            page[within_page(offset)] |= flags;
        }
    }

    fn flags(&self, store: StoreId, producer: Option<ProducerId>, offset: u64) -> CdlFlags {
        let key = (store, page_number(offset));
        let start = self
            .pages
            .partition_point(|p| (p.key.store, p.key.number) < key);
        self.pages[start..]
            .iter()
            .take_while(|p| (p.key.store, p.key.number) == key)
            .filter(|p| producer.is_none_or(|id| p.key.producer == id))
            .filter_map(|p| p.flags.as_ref())
            .fold(CdlFlags::NONE, |flags, page| {
                flags | page[within_page(offset)]
            })
    }

    /// Read one advertised producer plane, or the physical union for `None`.
    /// Untouched bytes return empty flags without allocating a page.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for unknown stores, undeclared
    /// planes, oversized reads or ranges outside the physical byte length.
    pub fn read(
        &self,
        store: StoreId,
        producer: Option<ProducerId>,
        offset: u64,
        out: &mut [CdlFlags],
    ) -> Result<(), DebugError> {
        let index = self
            .stores
            .binary_search_by_key(&store, |s| s.id)
            .map_err(|_| DebugError::InvalidTarget)?;
        if out.len() > Self::MAX_READ_BYTES
            || offset
                .checked_add(out.len() as u64)
                .is_none_or(|end| end > self.stores[index].byte_len)
            || producer.is_some_and(|producer| {
                self.planes
                    .binary_search(&EvidencePlane { producer, store })
                    .is_err()
            })
        {
            return Err(DebugError::InvalidTarget);
        }
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = self.flags(store, producer, offset + i as u64);
        }
        Ok(())
    }

    /// Number of resident producer pages across the composition.
    #[must_use]
    pub fn pages(&self) -> usize {
        self.pages.len()
    }

    /// Fragments lost to page exhaustion, separate from upstream journal loss.
    #[must_use]
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Count byte writes, including repeated writes of the same value.
    #[must_use]
    pub const fn ram_code_writes(&self) -> u64 {
        self.ram_code_writes
    }

    /// Release all pages and reset history on a clear or discontinuity.
    pub fn clear(&mut self) {
        self.pages.clear();
        self.dropped = 0;
        self.ram_code_writes = 0;
    }
}

fn page_number(offset: u64) -> u64 {
    offset / PAGE_BYTES as u64
}

fn within_page(offset: u64) -> usize {
    usize::try_from(offset % PAGE_BYTES as u64).expect("bounded page offset")
}

// The view already checked status, span, store, producer and provenance.
// Speculative fetches and operand reads alone are not executions or data.
fn classified_span(row: &EvidenceRecord) -> Option<PhysicalSpan> {
    let EvidenceBacking::Physical(span) = row.backing else {
        return None;
    };
    if let EvidenceKind::Cycle { kind, role, .. } = row.kind
        && !kind.is_write()
        && (kind == CycleKind::Fetch || role != CycleRole::Data)
    {
        return None;
    }
    Some(span)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PhysicalCdl, PhysicalCdlSpace};
    use alloc::vec;
    use core::num::NonZeroU8;
    use top_host_api::{
        AddressSpace, CdlConfig, Time, TraceCpuMask,
        evidence::{CycleStatus, EvidenceKey, EvidencePart, ProducerKind, Size},
    };

    const A: ProducerId = ProducerId(7);
    const B: ProducerId = ProducerId(9);
    const DMA: ProducerId = ProducerId(500);
    const RAM: StoreId = StoreId(1);
    const ROM: StoreId = StoreId(400);
    const CPU: ProducerDescriptor = ProducerDescriptor {
        id: A,
        name: "left",
        kind: ProducerKind::Cpu { isa: "test16" },
        source: None,
        space: AddressSpace(0),
        unit: NonZeroU8::MIN,
    };
    const PRODUCERS: [ProducerDescriptor; 3] = [
        CPU,
        ProducerDescriptor {
            id: B,
            name: "right",
            ..CPU
        },
        ProducerDescriptor {
            id: DMA,
            name: "copy",
            kind: ProducerKind::Dma,
            unit: NonZeroU8::new(2).unwrap(),
            ..CPU
        },
    ];
    const STORES: [StoreDescriptor; 2] = [
        StoreDescriptor {
            id: RAM,
            name: "scratch",
            byte_len: u64::MAX,
        },
        StoreDescriptor {
            id: ROM,
            name: "bank",
            byte_len: 32 << 20,
        },
    ];
    const PLANES: [EvidencePlane; 4] = [
        EvidencePlane {
            producer: A,
            store: RAM,
        },
        EvidencePlane {
            producer: A,
            store: ROM,
        },
        EvidencePlane {
            producer: B,
            store: RAM,
        },
        EvidencePlane {
            producer: DMA,
            store: RAM,
        },
    ];

    fn log() -> SparseCdl<'static> {
        SparseCdl::new(&PRODUCERS, &STORES, &PLANES, &[RAM]).unwrap()
    }

    fn cycle(
        producer: ProducerId,
        ordinal: u32,
        kind: CycleKind,
        store: StoreId,
        start: u64,
    ) -> EvidenceRecord {
        EvidenceRecord {
            part: EvidencePart {
                event: EvidenceKey {
                    producer,
                    at: Time::md(10),
                    ordinal,
                },
                byte: 0,
            },
            logical: 0x1000,
            kind: EvidenceKind::Cycle {
                kind,
                status: CycleStatus::Ok,
                role: CycleRole::Data,
            },
            backing: EvidenceBacking::Physical(PhysicalSpan {
                store,
                start,
                end: start + 1,
            }),
            size: Size::Byte,
            data: 0x52,
        }
    }

    fn instruction(store: StoreId, start: u64, size: Size) -> EvidenceRecord {
        let row = cycle(A, 2, CycleKind::Fetch, store, start);
        let mut fetch = row.part;
        fetch.event.ordinal = 1;
        EvidenceRecord {
            kind: EvidenceKind::Instruction { fetch: Some(fetch) },
            backing: EvidenceBacking::Physical(PhysicalSpan {
                store,
                start,
                end: start + size as u64,
            }),
            size,
            ..row
        }
    }

    fn read<const N: usize>(
        log: &SparseCdl<'_>,
        store: StoreId,
        producer: Option<ProducerId>,
        offset: u64,
    ) -> [CdlFlags; N] {
        let mut out = [CdlFlags::NONE; N];
        log.read(store, producer, offset, &mut out).unwrap();
        out
    }

    #[test]
    fn aliases_share_one_store_but_equal_offsets_and_same_isa_producers_stay_distinct() {
        let mut log = log();
        let alias = EvidenceRecord {
            logical: 0x9000,
            ..cycle(A, 3, CycleKind::Read, RAM, 7)
        };
        log.retain(&[
            instruction(RAM, 7, Size::Byte),
            alias,
            cycle(B, 0, CycleKind::Read, RAM, 7),
            cycle(A, 4, CycleKind::Read, ROM, 7),
        ])
        .unwrap();
        assert_eq!(log.pages(), 3);
        assert_eq!(
            read(&log, RAM, Some(A), 7),
            [CdlFlags::CODE | CdlFlags::DATA_READ]
        );
        assert_eq!(read(&log, RAM, Some(B), 7), [CdlFlags::DATA_READ]);
        assert_eq!(read(&log, RAM, Some(DMA), 7), [CdlFlags::NONE]);
        assert_eq!(read(&log, ROM, None, 7), [CdlFlags::DATA_READ]);
        assert_eq!(
            log.read(ROM, Some(B), 0, &mut []),
            Err(DebugError::InvalidTarget)
        );
    }

    #[test]
    fn later_dma_writes_count_each_operand_write_without_claiming_execution() {
        let mut log = log();
        let mut operand = instruction(RAM, 4096, Size::Byte);
        operand.part.byte = 1;
        log.retain(&[
            cycle(DMA, 0, CycleKind::Write, RAM, 4095),
            instruction(RAM, 4095, Size::Byte),
            operand,
            cycle(B, 0, CycleKind::Read, RAM, 4096),
        ])
        .unwrap();
        assert_eq!(log.ram_code_writes(), 0);
        let write = EvidenceRecord {
            size: Size::Word,
            backing: EvidenceBacking::Physical(PhysicalSpan {
                store: RAM,
                start: 4096,
                end: 4098,
            }),
            ..cycle(DMA, 1, CycleKind::RmwWrite, RAM, 4096)
        };
        log.retain(&[write, cycle(DMA, 2, CycleKind::Write, RAM, 4096)])
            .unwrap();
        let modified = CdlFlags::DATA_WRITE | CdlFlags::MODIFIED_CODE;
        assert_eq!(
            read(&log, RAM, None, 4095),
            [
                CdlFlags::CODE | CdlFlags::DATA_WRITE,
                CdlFlags::OPERAND | CdlFlags::DATA_READ | modified,
                CdlFlags::DATA_WRITE,
            ]
        );
        assert_eq!(read(&log, RAM, Some(A), 4096), [CdlFlags::OPERAND]);
        assert_eq!(read(&log, RAM, Some(B), 4096), [CdlFlags::DATA_READ]);
        assert_eq!(read(&log, RAM, Some(DMA), 4096), [modified]);
        assert_eq!(log.ram_code_writes(), 2);
        log.clear();
        assert_eq!((log.pages(), log.ram_code_writes()), (0, 0));
        assert_eq!(read(&log, RAM, None, 4096), [CdlFlags::NONE]);
    }

    #[test]
    fn only_consumed_instructions_and_backed_data_classify_bytes() {
        let mut log = log();
        let mut rows = vec![cycle(A, 0, CycleKind::Fetch, RAM, 0)];
        for (ordinal, role) in [
            (1, CycleRole::Opcode),
            (2, CycleRole::Operand),
            (3, CycleRole::Dummy),
        ] {
            rows.push(EvidenceRecord {
                kind: EvidenceKind::Cycle {
                    kind: CycleKind::Read,
                    status: CycleStatus::Ok,
                    role,
                },
                ..cycle(A, ordinal, CycleKind::Read, RAM, 0)
            });
        }
        for (ordinal, backing) in [
            (4, EvidenceBacking::IgnoredWrite),
            (5, EvidenceBacking::Unbacked),
            (6, EvidenceBacking::Unknown),
        ] {
            rows.push(EvidenceRecord {
                backing,
                ..cycle(A, ordinal, CycleKind::Write, RAM, 0)
            });
        }
        log.retain(&rows).unwrap();
        assert_eq!((log.pages(), log.dropped()), (0, 0));

        // A physically committed dummy write is still a storage effect.
        let mut write = cycle(A, 7, CycleKind::Write, RAM, 0);
        write.kind = EvidenceKind::Cycle {
            kind: CycleKind::Write,
            status: CycleStatus::Ok,
            role: CycleRole::Dummy,
        };
        log.retain(&[write]).unwrap();
        assert_eq!(read(&log, RAM, None, 0), [CdlFlags::DATA_WRITE]);
    }

    #[test]
    fn high_banks_sparse_holes_and_last_byte_do_not_allocate_the_address_span() {
        let mut log = log();
        let high = (16 << 20) - 1;
        log.retain(&[
            instruction(ROM, high, Size::Long),
            cycle(A, 3, CycleKind::Write, ROM, high),
            cycle(B, 0, CycleKind::RmwRead, RAM, u64::MAX - 1),
        ])
        .unwrap();
        assert_eq!(log.pages(), 3);
        assert_eq!(
            read(&log, ROM, None, high),
            [
                CdlFlags::CODE | CdlFlags::DATA_WRITE,
                CdlFlags::OPERAND,
                CdlFlags::OPERAND,
                CdlFlags::OPERAND,
            ]
        );
        assert_eq!(log.ram_code_writes(), 0);
        assert_eq!(read(&log, RAM, None, u64::MAX - 1), [CdlFlags::DATA_READ]);
        assert_eq!(read(&log, RAM, None, 1 << 48), [CdlFlags::NONE; 4]);
        assert_eq!(read(&log, ROM, None, 0), [CdlFlags::NONE]);
        assert_eq!(log.pages(), 3);
    }

    #[test]
    fn invalid_storage_ranges_and_batches_leave_no_partial_coverage() {
        let empty = StoreDescriptor {
            byte_len: 0,
            ..STORES[0]
        };
        assert!(SparseCdl::new(&PRODUCERS, &[empty], &[], &[]).is_err());
        assert!(SparseCdl::new(&PRODUCERS, &[], &[], &[RAM]).is_err());
        let mut log = log();
        let mut out = [CdlFlags::CODE];
        let mut buffer = vec![CdlFlags::NONE; SparseCdl::MAX_READ_BYTES + 1];
        log.read(RAM, None, 1, &mut buffer[1..]).unwrap();
        for (store, offset) in [(StoreId(0), 0), (RAM, u64::MAX), (ROM, STORES[1].byte_len)] {
            assert_eq!(
                log.read(store, None, offset, &mut out),
                Err(DebugError::InvalidTarget)
            );
        }
        assert_eq!(out, [CdlFlags::CODE]);
        assert_eq!(
            log.read(RAM, None, 0, &mut buffer),
            Err(DebugError::InvalidTarget)
        );
        let valid = cycle(A, 0, CycleKind::Read, RAM, 0);
        let overflow = EvidenceRecord {
            backing: EvidenceBacking::Physical(PhysicalSpan {
                store: RAM,
                start: u64::MAX,
                end: 0,
            }),
            ..valid
        };
        for bad in [overflow, cycle(B, 0, CycleKind::Write, ROM, 0)] {
            assert_eq!(log.retain(&[valid, bad]), Err(DebugError::InvalidTarget));
        }
        assert_eq!((log.pages(), log.dropped()), (0, 0));
    }

    #[test]
    fn shared_page_ceiling_refuses_complete_events_and_clear_restores_capacity() {
        let mut log = log();
        let limit = SparseCdl::MAX_PAGES;
        assert_eq!(limit, 1024);
        let rows: Vec<_> = (0..u32::try_from(limit - 1).unwrap())
            .map(|n| cycle(B, n, CycleKind::Read, RAM, u64::from(n) * 4096))
            .collect();
        log.retain(&rows).unwrap();
        assert_eq!(log.pages(), limit - 1);

        // Room for only the first of two new pages. Withdraw both fragments.
        let mut second = instruction(ROM, 0, Size::Byte);
        second.part.byte = 1;
        log.retain(&[instruction(RAM, 0, Size::Byte), second])
            .unwrap();
        assert_eq!((log.pages(), log.dropped()), (limit - 1, 2));
        assert_eq!(read(&log, RAM, Some(A), 0), [CdlFlags::NONE]);
        log.retain(&[cycle(DMA, 0, CycleKind::Write, RAM, 0)])
            .unwrap();
        assert_eq!((log.pages(), log.dropped()), (limit, 2));
        assert_eq!(read(&log, RAM, Some(DMA), 0), [CdlFlags::DATA_WRITE]);
        let refused = cycle(A, 3, CycleKind::Read, ROM, 0);
        log.retain(&[refused]).unwrap();
        assert_eq!((log.pages(), log.dropped()), (limit, 3));
        assert_eq!(read(&log, ROM, None, 0), [CdlFlags::NONE]);
        log.retain(&[cycle(DMA, 1, CycleKind::Read, RAM, 1)])
            .unwrap();
        assert_eq!(read(&log, RAM, Some(DMA), 1), [CdlFlags::DATA_READ]);
        assert_eq!(log.pages() * PAGE_BYTES, 4 * 1024 * 1024);
        let payload = core::mem::size_of_val(&log)
            + MAX_STORES * size_of::<StoreId>()
            + log.pages.capacity() * size_of::<Page>()
            + log.pages() * PAGE_BYTES;
        assert_eq!(payload, SparseCdl::MAX_PAYLOAD_BYTES);
        assert!(payload + MAX_VIEW_BYTES <= MAX_BYTES);
        log.clear();
        log.retain(&[refused]).unwrap();
        assert_eq!((log.pages(), log.dropped()), (1, 0));
        assert_eq!(read(&log, ROM, None, 0), [CdlFlags::DATA_READ]);
    }

    #[test]
    fn v1_projection_keeps_raw_cpu_flags_and_unrelated_mask_bits() {
        let space = AddressSpace(31);
        let mut legacy = PhysicalCdl::new(
            CdlConfig {
                cpus: TraceCpuMask::from_bits(0xa3),
            },
            &[PhysicalCdlSpace {
                space,
                len: 2,
                writable: true,
            }],
            0,
        );
        legacy.mark(space, 0, CdlFlags::CODE | CdlFlags::M68K, false);
        legacy.mark(space, 1, CdlFlags::OPERAND | CdlFlags::M68K, false);
        legacy.mark(space, 1, CdlFlags::DATA_WRITE | CdlFlags::Z80, true);
        let mut sparse = log();
        sparse
            .retain(&[
                instruction(RAM, 0, Size::Word),
                cycle(B, 0, CycleKind::Write, RAM, 1),
            ])
            .unwrap();
        assert_eq!(
            read(&sparse, RAM, None, 0).map(CdlFlags::bits),
            [0x01, 0x4a]
        );
        assert_eq!(legacy.config().cpus.bits(), 0xa3);
        assert_eq!(
            legacy
                .read(space, 0, 2)
                .unwrap()
                .iter()
                .map(|f| f.bits())
                .collect::<Vec<_>>(),
            [0x11, 0x7a]
        );
        assert_eq!(legacy.summary().ram_code_writes, 1);
    }
}
