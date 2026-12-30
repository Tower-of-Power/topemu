// SPDX-License-Identifier: MPL-2.0
//! Committed LSPC words. The physical cycle identifies the palette bank and
//! lanes at the strobe. The VRAM port reports its pre-increment word address.
//! Keep discovery separate from the retained ring, including loss counters.

mod history;
pub(super) use history::Picture;

use super::{NEO_M68K, NeoBoard, NeoGeoProducerPc, NeoObserver, capture, mapping};
use alloc::{boxed::Box, collections::VecDeque, vec::Vec};
use top_core::{
    CycleKind, CycleStatus, Size,
    neogeo::NeoGeoDebugMemory,
    ngcd::NgcdDebugMemory,
    observe::{EvidenceBacking, EvidenceKind, EvidenceRecord},
};
use top_host_api::{
    AddressSpace, AppliedWrite, DebugError, LastWriter, NeoGeoVideoPage, NeoGeoVideoQuery,
    NeoGeoVideoRegion, NeoGeoVideoWrite, SourceId, Time, WriterOrigin,
};

// Derived word history, independent of raw cycle and CDL subscriptions.
// Bound the retained ring, current pass and both rollback copies together.
const CAPACITY: usize = 8192;
const _: () = assert!(4 * CAPACITY * size_of::<NeoGeoVideoWrite>() < 8 * 1024 * 1024);

pub(crate) const CD_DMA: SourceId = SourceId(3);
pub(crate) const PALETTE: AddressSpace = AddressSpace(4);

#[derive(Clone, Default)]
pub(super) struct Log {
    rows: VecDeque<NeoGeoVideoWrite>,
    dropped: u64,
    from: Option<Time>,
}

impl Log {
    pub(super) fn begin(&mut self, cut: Time) {
        self.rows.clear();
        self.dropped = 0;
        self.from = Some(cut);
    }

    pub(super) fn push(&mut self, row: &NeoGeoVideoWrite) {
        if self.rows.len() == CAPACITY {
            let old = self.rows.pop_front().expect("full video history");
            self.from = Some(old.at);
            self.dropped = self.dropped.saturating_add(1);
        }
        self.rows.push_back(*row);
    }

    pub(super) fn retain(&mut self, pass: Self, cut: Time) {
        let evicted = pass.from.filter(|at| at.edge < cut.edge);
        for row in pass.rows.into_iter().filter(|row| row.at.edge < cut.edge) {
            self.push(&row);
        }
        // The discarded prefix of this pass is newer than any entries
        // displaced from the previous pass while appending its suffix.
        if let Some(from) = evicted {
            self.from = Some(from);
        }
        self.dropped = self.dropped.saturating_add(pass.dropped);
    }

    pub(super) fn page(
        &self,
        query: &NeoGeoVideoQuery,
        cut: Time,
    ) -> Result<NeoGeoVideoPage, DebugError> {
        let palette = query.region == Some(NeoGeoVideoRegion::Palette) || query.bank.is_some();
        if query
            .bank
            .is_some_and(|bank| bank > 1 || query.region == Some(NeoGeoVideoRegion::Vram))
            || query.indices.is_empty()
            || query.indices.end > if palette { 4096 } else { 0x8800 }
            || !(1..=256).contains(&query.limit)
        {
            return Err(DebugError::InvalidTarget);
        }
        let from = self.from.ok_or(DebugError::Unavailable)?;
        let mut writes = Vec::new();
        let mut matched = 0;
        for row in &self.rows {
            let region = if row.bank.is_some() {
                NeoGeoVideoRegion::Palette
            } else {
                NeoGeoVideoRegion::Vram
            };
            if query.region.is_some_and(|want| want != region)
                || query.bank.is_some_and(|bank| row.bank != Some(bank))
                || !query.indices.contains(&row.index)
            {
                continue;
            }
            if matched >= query.offset && writes.len() < query.limit {
                writes.push(*row);
            }
            matched += 1;
        }
        Ok(NeoGeoVideoPage {
            from,
            cut,
            dropped: self.dropped,
            matched,
            writes,
        })
    }

    pub(super) fn producer(&self, write: AppliedWrite) -> Option<NeoGeoProducerPc> {
        // Each main bus edge carries one CPU effect or one atomic DMA.
        // A Z80 cycle can share the edge but never writes these stores.
        let beat = match (write.source, write.origin) {
            (CD_DMA, WriterOrigin::Dma { beat }) => Some(beat),
            (NEO_M68K, WriterOrigin::Instruction { .. }) => None,
            _ => return None,
        };
        self.rows
            .iter()
            .rev()
            .find(|row| row.at == write.at && row.dma_beat == beat)?
            .producer
    }

    pub(super) fn last<B: NeoBoard>(
        &self,
        space: AddressSpace,
        offset: u64,
        cut: Time,
    ) -> Result<LastWriter, DebugError> {
        let from = self.from.ok_or(DebugError::Unavailable)?;
        let (bank, index) = if space == B::VRAM && offset < 0x1_1000 {
            (None, offset / 2)
        } else if space == PALETTE && offset < 0x4000 {
            (Some(u8::from(offset >= 0x2000)), (offset & 0x1fff) / 2)
        } else {
            return Err(DebugError::InvalidTarget);
        };
        let lane = 2 >> (offset & 1);
        let Some(row) =
            self.rows.iter().rev().find(|row| {
                row.bank == bank && u64::from(row.index) == index && row.lanes & lane != 0
            })
        else {
            return Ok(LastWriter::UnknownBeforeCoverage { from, through: cut });
        };
        let (source, origin) = match row.dma_beat {
            Some(beat) => (CD_DMA, WriterOrigin::Dma { beat }),
            None => (
                NEO_M68K,
                row.producer
                    .map_or(WriterOrigin::Unknown, |pc| WriterOrigin::Instruction {
                        pc: pc.pc,
                    }),
            ),
        };
        let [hi, lo] = row.value.to_be_bytes();
        let write = AppliedWrite {
            source,
            origin,
            lanes: row.lanes,
            value: u64::from(if lane == 2 { hi } else { lo }),
            at: row.at,
        };
        Ok(LastWriter::Covered {
            from,
            through: cut,
            write,
        })
    }
}

/// The CD uses the same 68000 prefetch queue as the cartridge. Its physical
/// spans come from the CD decoder, including the ROM vector overlay.
#[derive(Clone, Default)]
pub(super) struct Stage {
    pub(super) pass: Log,
    pub(super) picture: Picture,
    pub(super) cd: Option<Box<mapping::Shadow>>,
    segment: u64,
}

impl Stage {
    pub(super) fn new(cd: bool) -> Self {
        Self {
            cd: cd.then(Box::default),
            ..Self::default()
        }
    }

    pub(super) fn invalidate(&mut self) {
        if let Some(cd) = &mut self.cd {
            **cd = mapping::Shadow::default();
            self.segment = self.segment.saturating_add(1);
        }
    }

    pub(super) fn cd_cycle(&mut self, row: &EvidenceRecord) {
        let Some(cd) = &mut self.cd else { return };
        if row.part.event.producer.0 == 0
            && matches!(
                row.kind,
                EvidenceKind::Cycle {
                    kind: CycleKind::Fetch,
                    ..
                }
            )
        {
            cd.main_fetch(row, capture::opcode_mapping(row, self.segment));
        }
    }
}

impl NeoObserver {
    pub(super) fn video_start(&self) -> Option<u64> {
        self.cart
            .as_ref()
            .map(|cart| &cart.shadow)
            .or_else(|| self.video.as_ref()?.cd.as_deref())
            .and_then(|shadow| shadow.instruction(0))
            .map(|(edge, _)| edge)
    }

    pub(super) fn video_pc(&self) -> Option<NeoGeoProducerPc> {
        self.cart
            .as_ref()
            .map(|cart| &cart.shadow)
            .or_else(|| self.video.as_ref()?.cd.as_deref())
            .and_then(|shadow| shadow.pc(0))
            .or_else(|| self.pcs[0].map(|pc| NeoGeoProducerPc { pc, mapping: None }))
    }

    pub(super) fn palette_write(&mut self, parts: &[EvidenceRecord], skipped: u64) {
        let Some(first) = parts.first() else { return };
        let EvidenceKind::Cycle {
            kind,
            status: CycleStatus::Ok,
            ..
        } = first.kind
        else {
            return;
        };
        if !kind.is_write() {
            return;
        }
        let EvidenceBacking::Physical(span) = first.backing else {
            return;
        };
        let store = if self.ngcd.is_some() {
            Some(NgcdDebugMemory::Palette.cycle_store())
        } else {
            NeoGeoDebugMemory::Palette.cycle_store(0)
        };
        if Some(span.store) != store {
            return;
        }
        let producer = self.video_pc();
        let instruction_edge = self.video_start();
        let Some(stage) = &mut self.video else { return };
        let pass = &mut stage.pass;
        let at = first.part.event.at;
        let dma = first.part.event.producer.0 == 2;
        // The final lap covers the complete bank. Earlier laps contribute
        // loss but cannot invalidate another store's writer.
        pass.dropped = pass.dropped.saturating_add(skipped);
        // A single expansion can present two separate source fragments
        // for one destination word. Reassemble only adjacent physical lanes.
        let mut parts = parts;
        while let Some((part, rest)) = parts.split_first() {
            parts = rest;
            let EvidenceBacking::Physical(span) = part.backing else {
                continue;
            };
            let [hi, lo, ..] = part.data.to_le_bytes();
            let (value, lanes) = if part.size == Size::Word {
                (u16::from_be_bytes([hi, lo]), 3)
            } else if dma {
                let Some((low, tail)) = rest.split_first() else {
                    return;
                };
                let EvidenceBacking::Physical(next) = low.backing else {
                    return;
                };
                if low.size != Size::Byte || next.store != span.store || next.start != span.end {
                    return;
                }
                parts = tail;
                (u16::from_be_bytes([hi, low.data.to_le_bytes()[0]]), 3)
            } else if span.start & 1 == 0 {
                (u16::from(hi) << 8, 2)
            } else {
                (u16::from(hi), 1)
            };
            let dma_beat = dma.then(|| {
                pass.rows
                    .back()
                    .filter(|row| row.at == at)
                    .and_then(|row| row.dma_beat)
                    .map_or(skipped, |beat| beat + 1)
            });
            pass.push(&NeoGeoVideoWrite {
                at,
                producer,
                instruction_edge,
                index: u16::try_from((span.start & 0x1fff) / 2).unwrap(),
                bank: Some(u8::from(span.start >= 0x2000)),
                value,
                lanes,
                dma_beat,
            });
        }
    }
}
