// SPDX-License-Identifier: MPL-2.0
//! Bounded, cycle-only ADR-0084 history. The observer appends in scheduler
//! order. ADR-0013 marks retain lengths, never copies of the journal.

use super::{NeoGeoSession, debug::STORAGE, mapping::Origins};
use crate::debug::{
    neo::{NEO_M68K, NEO_M68K_SPACE, NEO_Z80, NEO_Z80_SPACE},
    neo_system::cartridge_system_view,
};
use alloc::vec::Vec;
use core::num::NonZeroU8;
use top_core::{
    Rewind, System,
    neogeo::{NeoGeo, NeoGeoDebugMemory as Memory, prelude::*},
};
use top_host_api::{
    DebugError, NeoGeoCycleSeed,
    evidence::{
        EvidencePlane, EvidenceRecord, EvidenceView, MAX_BYTES, MAX_RECORDS, MAX_VIEW_BYTES,
        PhysicalEvidence, ProducerDescriptor, ProducerId, ProducerKind, StoreDescriptor,
    },
};

pub(super) const PRODUCERS: [ProducerDescriptor; 4] = [
    ProducerDescriptor {
        id: ProducerId(0),
        name: "68000",
        kind: ProducerKind::Cpu { isa: "m68000" },
        source: Some(NEO_M68K),
        space: NEO_M68K_SPACE,
        unit: NonZeroU8::MIN,
    },
    ProducerDescriptor {
        id: ProducerId(1),
        name: "Z80",
        kind: ProducerKind::Cpu { isa: "z80" },
        source: Some(NEO_Z80),
        space: NEO_Z80_SPACE,
        unit: NonZeroU8::MIN,
    },
    ProducerDescriptor {
        id: ProducerId(2),
        name: "YM2610 ADPCM-A",
        kind: ProducerKind::Device,
        source: None,
        space: top_host_api::AddressSpace(15),
        unit: NonZeroU8::MIN,
    },
    ProducerDescriptor {
        id: ProducerId(3),
        name: "YM2610 ADPCM-B",
        kind: ProducerKind::Device,
        source: None,
        space: top_host_api::AddressSpace(16),
        unit: NonZeroU8::MIN,
    },
];

pub(crate) struct Cycles {
    stores: Vec<StoreDescriptor>,
    planes: Vec<EvidencePlane>,
    records: Vec<EvidenceRecord>,
    pub(super) origins: Origins,
    limit: usize,
    dropped: u64,
    seed: Option<NeoGeoCycleSeed>,
}

const _: () = assert!(
    MAX_VIEW_BYTES + size_of::<Cycles>() + Origins::budget(MAX_RECORDS) + 128 * 1024 <= MAX_BYTES
);

pub(super) fn dictionary(
    board: &System<NeoGeo>,
) -> Result<(Vec<StoreDescriptor>, Vec<EvidencePlane>), DebugError> {
    let mut stores = Vec::new();
    let mut planes = Vec::new();
    for slot in 0..board.neogeo_slot_count() {
        let shared = board
            .neogeo_debug_pcm_regions_at(usize::from(slot))
            .1
            .is_none();
        for (_, name, memory) in STORAGE {
            let Some(id) = memory.cycle_store(slot) else {
                continue;
            };
            // Board stores are shared across every slot.
            if slot != 0 && memory.cycle_store(0) == Some(id) {
                continue;
            }
            let bytes = board.neogeo_debug_memory_at(usize::from(slot), memory);
            if bytes.is_empty() {
                continue;
            }
            if shared && memory == Memory::AdpcmB {
                continue;
            }
            if shared && memory == Memory::AdpcmA {
                planes.push(EvidencePlane {
                    producer: PRODUCERS[3].id,
                    store: id,
                });
            }
            let producer = match memory {
                Memory::AdpcmA => 2,
                Memory::AdpcmB => 3,
                Memory::SoundRam | Memory::BoardSm1 | Memory::M1 => 1,
                _ => 0,
            };
            stores.push(StoreDescriptor {
                id,
                name,
                byte_len: bytes.len() as u64,
            });
            planes.push(EvidencePlane {
                producer: PRODUCERS[producer].id,
                store: id,
            });
        }
    }
    stores.sort_unstable_by_key(|s| s.id);
    planes.sort_unstable();
    EvidenceView::new(&PRODUCERS, &stores, &planes, &[], 0)?;
    Ok((stores, planes))
}

impl Cycles {
    pub(super) fn new(board: &System<NeoGeo>) -> Result<Self, DebugError> {
        let (stores, planes) = dictionary(board)?;
        Ok(Self {
            stores,
            planes,
            records: Vec::new(),
            origins: Origins::default(),
            limit: MAX_RECORDS,
            dropped: 0,
            seed: Some(mapping(board)),
        })
    }

    // The raw journal and the instruction stage share ADR-0084's bounds.
    // Preserve a whole prefix and account for any displaced suffix.
    pub(super) fn share_budget(&mut self, logging: bool) {
        self.limit = if logging {
            super::cdl::RAW_ROWS
        } else {
            MAX_RECORDS
        };
        if self.records.len() > self.limit {
            let end = self.limit - usize::from(self.records[self.limit].part.byte != 0);
            self.dropped = self
                .dropped
                .saturating_add((self.records.len() - end) as u64);
            self.records.truncate(end);
        }
        self.origins.extend(self.records.len(), None);
        self.origins.reserve(self.limit);
        self.records.shrink_to(self.limit);
        self.records.reserve_exact(self.limit - self.records.len());
    }

    pub(crate) fn clear(&mut self) {
        self.seed = None;
        self.origins.clear();
        self.records.clear();
        self.dropped = 0;
    }

    pub(super) fn begin(&mut self, board: &System<NeoGeo>) {
        self.seed.get_or_insert_with(|| mapping(board));
    }

    pub(super) fn seed(&self, board: &System<NeoGeo>) -> NeoGeoCycleSeed {
        self.seed.unwrap_or_else(|| mapping(board))
    }

    pub(crate) fn record(
        &mut self,
        row: &EvidenceRecord,
        pc: Option<top_host_api::NeoGeoProducerPc>,
    ) {
        self.append(row);
        self.origins.extend(self.records.len(), pc);
    }

    fn append(&mut self, row: &EvidenceRecord) {
        // Keep a contiguous prefix even when withdrawing a split frees a slot.
        if self.dropped == 0 && self.records.len() < self.limit {
            self.records.push(*row);
            return;
        }
        // A split word arrives as two adjacent callbacks in one effect.
        // If only the high byte fit, withdraw it too before publishing.
        if self.dropped == 0
            && row.part.byte != 0
            && self
                .records
                .last()
                .is_some_and(|last| last.part.event == row.part.event)
        {
            self.records.pop();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.dropped = self.dropped.saturating_add(1);
    }
}

fn mapping(board: &System<NeoGeo>) -> NeoGeoCycleSeed {
    let view = cartridge_system_view(board);
    NeoGeoCycleSeed {
        cut: view.cut,
        latch_bits: view.latch_irq.latch_bits,
        banks: view.banks,
    }
}

impl Rewind for Cycles {
    type Mark = (usize, u64, (usize, usize));
    fn mark(&mut self) -> Self::Mark {
        (self.records.len(), self.dropped, self.origins.mark())
    }
    fn rewind(&mut self, mark: &Self::Mark) {
        self.records.truncate(mark.0);
        self.dropped = mark.1;
        self.origins.rewind(mark.2);
    }
}

impl PhysicalEvidence for NeoGeoSession {
    fn freeze(&self) -> Result<top_host_api::evidence::EvidenceCut<'_>, DebugError> {
        self.admit_debug()?;
        self.debug
            .exec
            .obs
            .cart_cdl
            .as_ref()
            .ok_or(DebugError::Unsupported)?
            .freeze(self)
    }

    fn read(&self) -> Result<EvidenceView<'_>, DebugError> {
        self.admit_debug()?;
        let obs = &self.debug.exec.obs;
        let Some(cycles) = &obs.cycles else {
            return obs.cart_cdl.as_ref().ok_or(DebugError::Unavailable)?.view();
        };
        EvidenceView::new(
            &PRODUCERS,
            &cycles.stores,
            &cycles.planes,
            &cycles.records,
            cycles.dropped,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::evidence::{
        CycleKind, CycleRole, CycleStatus, EvidenceBacking, EvidenceKey, EvidenceKind,
        EvidencePart, Size,
    };

    #[test]
    fn split_word_at_capacity_withdraws_both_lanes_and_rewinds_loss() {
        let session = crate::neogeo::tests::boot_aes();
        let mut cycles = Cycles::new(&session.system).unwrap();
        let lane = |edge, byte| EvidenceRecord {
            part: EvidencePart {
                event: EvidenceKey {
                    at: top_host_api::Time::ng_aes(edge),
                    producer: PRODUCERS[0].id,
                    ordinal: 0,
                },
                byte,
            },
            logical: 0x34_0000,
            kind: EvidenceKind::Cycle {
                kind: CycleKind::Read,
                status: if byte == 0 {
                    CycleStatus::Ok
                } else {
                    CycleStatus::OpenBus
                },
                role: CycleRole::Data,
            },
            backing: EvidenceBacking::Unbacked,
            size: Size::Byte,
            data: 0,
        };
        for edge in 0..MAX_RECORDS as u64 - 1 {
            cycles.append(&lane(edge, 0));
        }
        let mark = cycles.mark();
        cycles.append(&lane(MAX_RECORDS as u64, 0));
        cycles.append(&lane(MAX_RECORDS as u64, 1));
        assert_eq!(cycles.records.len(), MAX_RECORDS - 1);
        assert_eq!(cycles.dropped, 2);
        cycles.append(&lane(MAX_RECORDS as u64 + 1, 0));
        assert_eq!(cycles.records.len(), MAX_RECORDS - 1);
        assert_eq!(cycles.dropped, 3);
        cycles.rewind(&mark);
        assert_eq!(cycles.dropped, 0);
        cycles.append(&lane(MAX_RECORDS as u64 + 1, 0));
        assert_eq!(cycles.records.len(), MAX_RECORDS);
    }
}
