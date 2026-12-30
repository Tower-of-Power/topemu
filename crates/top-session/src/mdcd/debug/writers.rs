// SPDX-License-Identifier: MPL-2.0
//! Mega CD writer history. Key each nibble separately so a masked dot
//! or stamp store preserves the writer of its neighbour.

use super::{
    AddressSpace, DebugError, LastWriter, MdCd, ProbeEvent, SourceId, System, Time, WORD_RAM_LEN,
    WORD_RAM_SPACE, WordWriters, slot_of,
};
use top_core::observe::mcd::WordAccess;
use top_host_api::{AppliedWrite, MdWordWriter, WriterOrigin};

pub(super) fn offset(space: AddressSpace, offset: u64) -> Result<u32, DebugError> {
    if space != WORD_RAM_SPACE {
        return Err(DebugError::Unsupported);
    }
    u32::try_from(offset)
        .ok()
        .filter(|&offset| offset < WORD_RAM_LEN)
        .ok_or(DebugError::InvalidTarget)
}

impl WordWriters<MdWordWriter> {
    pub(super) fn boundary(&mut self, event: &ProbeEvent) {
        let (ProbeEvent::InsnEnd { master, .. }
        | ProbeEvent::Accept {
            master,
            kind: top_core::InputKind::Reset | top_core::InputKind::Interrupt,
            ..
        }) = *event
        else {
            return;
        };
        if let Some(slot) = slot_of(master) {
            self.pcs[slot] = None;
        }
    }

    pub(super) fn word(&mut self, access: &WordAccess) {
        let req = access.req;
        if !req.kind.is_write() {
            return;
        }
        let source = SourceId(u32::from(
            top_core::S32xCd::debugger_source(req.master).expect("CD master"),
        ));
        let origin = if let Some(slot) = slot_of(req.master) {
            self.pcs[slot].map_or(WriterOrigin::Unknown, |pc| WriterOrigin::Instruction { pc })
        } else {
            WriterOrigin::Dma {
                beat: access.at.edge,
            }
        };
        for (i, lane) in access.lanes.iter().enumerate() {
            let Some(lane) = lane else { continue };
            let writer = MdWordWriter {
                write: AppliedWrite {
                    source,
                    origin,
                    at: access.at,
                    lanes: 1,
                    value: u64::from(lane.packed),
                },
                logical: req.addr + u32::from(i != 0),
                offset: lane.offset,
                mask: lane.mask,
                view: access.view,
                bank: access.bank,
                priority: access.priority,
            };
            for (pixel, mask) in [(0, 0xf0), (1, 0x0f)] {
                if lane.mask & mask != 0 {
                    self.journal.push((lane.offset * 2 + pixel, writer));
                }
            }
        }
    }

    pub(super) fn pixels(&self, offset: u32) -> [Option<MdWordWriter>; 2] {
        [0, 1].map(|i| self.retained.get(&(offset * 2 + i)).copied())
    }

    pub(super) fn latest(&self, offset: u32, through: Time, system: &System<MdCd>) -> LastWriter {
        let latest = self.pixels(offset).into_iter().flatten().max_by(|a, b| {
            system
                .compare_cd_cuts(a.write.at, b.write.at)
                .expect("MD and CD clocks")
        });
        let from = self.from;
        match latest {
            Some(writer) => LastWriter::Covered {
                from,
                through,
                write: writer.write,
            },
            None => LastWriter::UnknownBeforeCoverage { from, through },
        }
    }
}
