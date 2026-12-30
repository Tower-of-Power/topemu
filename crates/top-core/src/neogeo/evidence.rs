// SPDX-License-Identifier: MPL-2.0
//! ADR-0084 cycle fragments. The decoder marks a lane only where it actually
//! indexes storage. A receipt lives for one effect, never across a cut.

use super::{MAIN, NeoGeoDebugMemory as Memory};
use top_bus::{
    CycleKind, CycleReq, CycleRole, CycleStatus, Observer, Size,
    observe::{
        EvidenceBacking, EvidenceKey, EvidenceKind, EvidencePart, EvidenceRecord, PhysicalSpan,
        ProducerId, StoreId, emit_evidence,
    },
};
use top_time::Time;

impl Memory {
    /// Stable physical stores. Board aliases share an ID. Each slot has a
    /// separate ID range even if two cartridges contain identical bytes.
    #[must_use]
    pub const fn cycle_store(self, slot: u8) -> Option<StoreId> {
        let base = 0x100 + 16 * slot as u16;
        Some(StoreId(match self {
            Self::Bios => 1,
            Self::Work => 2,
            Self::BoardSm1 => 3,
            Self::SoundRam => 4,
            Self::Backup => 5,
            Self::Card => 6,
            Self::Palette => 7,
            _ if slot >= super::slots::MAX_SLOTS => return None,
            Self::Program => base,
            Self::M1 => base + 1,
            Self::CartRam => base + 2,
            Self::PvcRam => base + 3,
            Self::AdpcmA => base + 4,
            // A shared B bus uses the A store instead (no separate V_B).
            Self::AdpcmB => base + 5,
            _ => return None,
        }))
    }
}

pub(super) struct Selection {
    slot: u8,
    lanes: [EvidenceBacking; 2],
    open: [bool; 2],
}

impl Selection {
    pub(super) const fn new(slot: u8) -> Self {
        Self {
            slot,
            lanes: [EvidenceBacking::Unbacked; 2],
            open: [false; 2],
        }
    }

    pub(super) fn first_span(&self) -> Option<PhysicalSpan> {
        match self.lanes[0] {
            EvidenceBacking::Physical(span) => Some(span),
            _ => None,
        }
    }

    pub(super) fn ignored(&mut self) {
        self.lanes = [EvidenceBacking::IgnoredWrite; 2];
    }

    pub(super) fn open(&mut self, hi: bool, lo: bool) {
        self.open = [hi, lo];
    }

    pub(super) fn select(&mut self, byte: usize, memory: Memory, offset: usize) {
        let start = offset as u64;
        self.lanes[byte] = EvidenceBacking::Physical(PhysicalSpan {
            store: memory.cycle_store(self.slot).expect("CPU store"),
            start,
            end: start + 1,
        });
    }

    pub(super) fn write(&mut self, memory: Memory, offset: usize, word: bool) {
        self.select(0, memory, offset);
        if word {
            self.select(1, memory, offset | 1);
        }
    }

    pub(super) fn emit(
        self,
        observer: &mut impl Observer,
        req: &CycleReq,
        at: Time,
        data: u32,
        status: CycleStatus,
    ) {
        // Each master has one transaction and can commit at most one cycle
        // per edge. No instruction events are emitted on this channel yet.
        let event = EvidenceKey {
            producer: ProducerId(u16::from(req.master)),
            at,
            ordinal: 0,
        };
        let [lo, hi, ..] = data.to_le_bytes();
        let fragment = |observer: &mut _, byte, size, data, backing, open| {
            emit_evidence(observer, || EvidenceRecord {
                part: EvidencePart { event, byte },
                logical: u64::from(req.addr),
                kind: EvidenceKind::Cycle {
                    kind: req.kind,
                    status: if open { CycleStatus::OpenBus } else { status },
                    role: match req.kind {
                        CycleKind::Fetch => CycleRole::Opcode,
                        CycleKind::Pin => CycleRole::Dummy,
                        _ => CycleRole::Data,
                    },
                },
                backing,
                size,
                data,
            });
        };
        let [first, second] = self.lanes;
        if req.master != MAIN || req.size != Size::Word {
            fragment(observer, 0, Size::Byte, u32::from(lo), first, false);
            return;
        }
        let joined = match (first, second) {
            (EvidenceBacking::Physical(a), EvidenceBacking::Physical(b))
                if a.store == b.store && a.end == b.start =>
            {
                Some(EvidenceBacking::Physical(PhysicalSpan { end: b.end, ..a }))
            }
            (EvidenceBacking::Physical(_), EvidenceBacking::Physical(_)) => None,
            _ if first == second => Some(first),
            _ => None,
        };
        if let Some(backing) = joined
            && self.open[0] == self.open[1]
        {
            fragment(
                observer,
                0,
                Size::Word,
                u32::from(u16::from_le_bytes([hi, lo])),
                backing,
                self.open[0],
            );
        } else {
            fragment(observer, 0, Size::Byte, u32::from(hi), first, self.open[0]);
            fragment(observer, 1, Size::Byte, u32::from(lo), second, self.open[1]);
        }
    }
}
