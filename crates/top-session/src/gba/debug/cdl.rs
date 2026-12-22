// SPDX-License-Identifier: MPL-2.0
//! Bounded logical ARM code/data coverage, keyed by issued byte address.

use alloc::{boxed::Box, collections::BTreeMap, vec, vec::Vec};
use top_core::gba::{GbaEvent, GbaWriter, Size};
use top_host_api::{
    AccessKind, CdlConfig, CdlFlags, CdlSpaceSummary, CdlSummary, DebugError, GBA_ARM_BUS,
    GBA_CDL_ARM, GBA_CDL_THUMB,
};

use super::Access;

pub(super) const ADDRESS_LEN: u64 = 1 << 32;
const PAGE_LEN: usize = 1024;
const MAX_PAGES: usize = top_host_api::MAX_CDL_ROM_BYTES / PAGE_LEN;
const FLAGS: [CdlFlags; 5] = [
    CdlFlags::CODE,
    CdlFlags::OPERAND,
    CdlFlags::DATA_READ,
    CdlFlags::DATA_WRITE,
    CdlFlags::MODIFIED_CODE,
];

#[derive(Default)]
pub(super) struct Cdl {
    pub config: Option<CdlConfig>,
    pages: BTreeMap<u32, Box<[CdlFlags; PAGE_LEN]>>,
    epoch: u64,
    counts: [u64; 5],
    classified: u64,
    code_writes: u64,
}

impl Cdl {
    pub fn clear(&mut self) {
        self.pages.clear();
        self.epoch = self.epoch.wrapping_add(1);
        self.counts = [0; 5];
        self.classified = 0;
        self.code_writes = 0;
    }

    pub fn observe(&mut self, event: GbaEvent) {
        if self.config.is_none() {
            return;
        }
        let access = match event {
            GbaEvent::Beat(beat)
                if beat.writer != GbaWriter::Arm && beat.writer != GbaWriter::Prefetch =>
            {
                Some(Access {
                    addr: beat.address,
                    kind: if beat.kind.is_write() {
                        AccessKind::Write
                    } else {
                        AccessKind::Read
                    },
                    size: beat.size,
                    value: beat.data,
                })
            }
            _ => Access::from_event(event),
        };
        let Some(access) = access else { return };
        let mode = if access.kind == AccessKind::Execute {
            if access.size == Size::Word {
                GBA_CDL_THUMB
            } else {
                GBA_CDL_ARM
            }
        } else {
            CdlFlags::NONE
        };
        for offset in 0..access.width() {
            let Some(addr) = access.addr.checked_add(offset) else {
                break;
            };
            let flag = match access.kind {
                AccessKind::Execute if offset == 0 => CdlFlags::CODE,
                AccessKind::Execute => CdlFlags::OPERAND,
                AccessKind::Read => CdlFlags::DATA_READ,
                AccessKind::Write => CdlFlags::DATA_WRITE,
            };
            self.mark(addr, flag.union(mode));
        }
    }

    fn mark(&mut self, addr: u32, mut flag: CdlFlags) {
        let (page, offset) = page_offset(addr);
        if self.pages.len() >= MAX_PAGES && !self.pages.contains_key(&page) {
            return;
        }
        let data = self
            .pages
            .entry(page)
            .or_insert_with(|| Box::new([CdlFlags::NONE; PAGE_LEN]));
        let previous = data[offset];
        if flag == CdlFlags::DATA_WRITE
            && matches!(addr >> 24, 2 | 3)
            && previous.intersects(CdlFlags::CODE.union(CdlFlags::OPERAND))
        {
            flag = flag.union(CdlFlags::MODIFIED_CODE);
            self.code_writes = self.code_writes.saturating_add(1);
        }
        self.classified += u64::from(previous.is_empty());
        for (count, bit) in self.counts.iter_mut().zip(FLAGS) {
            *count += u64::from(flag.contains(bit) && !previous.contains(bit));
        }
        data[offset] = previous.union(flag);
    }

    pub fn flags(&self, addr: u32) -> CdlFlags {
        let (page, offset) = page_offset(addr);
        self.pages
            .get(&page)
            .map_or(CdlFlags::NONE, |page| page[offset])
    }

    pub fn read(&self, offset: u64, len: usize) -> Result<Vec<CdlFlags>, DebugError> {
        if self.config.is_none() {
            return Err(DebugError::Unavailable);
        }
        let end = offset
            .checked_add(len as u64)
            .filter(|end| *end <= ADDRESS_LEN)
            .ok_or(DebugError::InvalidTarget)?;
        if len > MAX_PAGES * PAGE_LEN {
            return Err(DebugError::InvalidTarget);
        }
        (offset..end)
            .map(|addr| {
                u32::try_from(addr)
                    .map_err(|_| DebugError::InvalidTarget)
                    .map(|addr| self.flags(addr))
            })
            .collect()
    }

    pub fn summary(&self) -> CdlSummary {
        let [code, operand, read, write, modified] = self.counts;
        CdlSummary {
            config: self.config,
            epoch: self.epoch,
            ram_code_writes: self.code_writes,
            spaces: self.config.map_or_else(Vec::new, |_| {
                vec![CdlSpaceSummary {
                    space: GBA_ARM_BUS,
                    total_bytes: ADDRESS_LEN,
                    code_bytes: code,
                    operand_bytes: operand,
                    data_read_bytes: read,
                    data_write_bytes: write,
                    modified_code_bytes: modified,
                    unclassified_bytes: ADDRESS_LEN - self.classified,
                }]
            }),
        }
    }
}

fn page_offset(addr: u32) -> (u32, usize) {
    (addr >> 10, (addr as usize) & (PAGE_LEN - 1))
}
