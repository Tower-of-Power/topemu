// SPDX-License-Identifier: MPL-2.0
//! Code/Data Logger for the Pocket's TLCS-900/H.
//!
//! Host-only session metadata, never serialized into a savestate. The logger is off
//! by default. While it is on, every run takes the observed path.
//!
//! Regions (the boot mapping of the memory map in `top_core::ngp`):
//!
//! - **BIOS**: 64 KiB system ROM at `$FF0000`.
//! - **Flash 0**: the first 2 MiB of the cartridge at `$200000`. A smaller image
//!   mirrors inside the window, and every mirror shares the flags of its byte.
//! - **Flash 1**: the part of a 4 MiB cartridge beyond the first 2 MiB, at `$800000`.
//! - **Work RAM**: `$004000`–`$006FFF`.
//!
//! The chip-select registers can move the flash windows. The logger keeps to the
//! boot mapping and ignores accesses it cannot place. Video RAM, the shared Z80 RAM
//! and the I/O area are outside it.
//!
//! Flags follow the Mega Drive convention. The first byte of an instruction sets
//! `CODE`, the other bytes `OPERAND`, and every flag carries `TLCS900H`. A data read
//! or write sets `DATA_READ` or `DATA_WRITE` on each byte it covers, including a
//! micro-DMA beat. A write to work RAM over a byte with `CODE` or `OPERAND` sets
//! `MODIFIED_CODE` and counts one in `ram_code_writes`. Writes to flash are command
//! cycles, not storage, so they leave no flag.
//!
//! Tables change during a pass that a rewind can still withdraw. Every new flag is
//! therefore journaled with the byte's previous value, and a mark records the journal
//! length. The journal holds at most one entry per byte and flag, so it is bounded by
//! the tables, not by the length of the run.

use alloc::{vec, vec::Vec};
use top_host_api::{
    AddressSpace, CdlConfig, CdlFlags, CdlSpaceSummary, CdlSummary, DebugError, TraceCpuMask,
};

pub(super) const BIOS: AddressSpace = AddressSpace(1);
pub(super) const FLASH0: AddressSpace = AddressSpace(2);
pub(super) const FLASH1: AddressSpace = AddressSpace(3);
pub(super) const WORK_RAM: AddressSpace = AddressSpace(4);
/// The logical start of each region, in the order of [`SPACES`].
const BASES: [u32; 4] = [0xff_0000, 0x20_0000, 0x80_0000, 0x4000];
pub(super) const SPACES: [(AddressSpace, &str); 4] = [
    (BIOS, "BIOS"),
    (FLASH0, "Cartridge flash 0"),
    (FLASH1, "Cartridge flash 1"),
    (WORK_RAM, "Work RAM"),
];
const BIOS_LEN: usize = 0x1_0000;
const FLASH_WINDOW: usize = 0x20_0000;
const WORK_LEN: usize = 0x3000;
const ADDRESS_MASK: u32 = 0xff_ffff;
const WORK: usize = 3;

/// Physical length of a region for a cartridge image of `cart_len` bytes.
#[must_use]
pub(super) fn region_len(space: AddressSpace, cart_len: usize) -> Option<usize> {
    match space {
        BIOS => Some(BIOS_LEN),
        FLASH0 => Some(cart_len.min(FLASH_WINDOW)),
        FLASH1 => Some(cart_len.saturating_sub(FLASH_WINDOW)),
        WORK_RAM => Some(WORK_LEN),
        _ => None,
    }
}

/// The logical address of a byte of a region.
#[must_use]
pub(super) fn logical(space: AddressSpace, offset: u64) -> Option<u32> {
    let index = SPACES.iter().position(|&(s, _)| s == space)?;
    u32::try_from(offset)
        .ok()
        .map(|offset| BASES[index] + offset)
}

/// A position in the journal, to return to on a rewind.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Mark {
    journal: usize,
    ram_code_writes: u64,
}

pub(super) struct Cdl {
    config: CdlConfig,
    epoch: u64,
    tables: [Vec<CdlFlags>; 4],
    cart_len: usize,
    ram_code_writes: u64,
    /// Region, offset and previous flags of every byte changed since the last commit.
    journal: Vec<(u8, u32, CdlFlags)>,
}

impl Cdl {
    pub(super) fn new(config: CdlConfig, cart_len: usize, epoch: u64) -> Self {
        let table = |space| vec![CdlFlags::NONE; region_len(space, cart_len).unwrap_or(0)];
        Self {
            config,
            epoch,
            tables: [table(BIOS), table(FLASH0), table(FLASH1), table(WORK_RAM)],
            cart_len,
            ram_code_writes: 0,
            journal: Vec::new(),
        }
    }

    pub(super) const fn config(&self) -> CdlConfig {
        self.config
    }

    pub(super) const fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Whether `config` selects the one CPU of the Pocket.
    pub(super) fn valid(config: CdlConfig) -> bool {
        config.cpus == TraceCpuMask::TLCS900H
    }

    /// Drop every flag and start a new epoch.
    pub(super) fn clear(&mut self, epoch: u64) {
        for table in &mut self.tables {
            table.fill(CdlFlags::NONE);
        }
        self.ram_code_writes = 0;
        self.journal.clear();
        self.epoch = epoch;
    }

    pub(super) fn mark(&self) -> Mark {
        Mark {
            journal: self.journal.len(),
            ram_code_writes: self.ram_code_writes,
        }
    }

    /// Withdraw everything recorded after `mark`.
    pub(super) fn rewind(&mut self, mark: Mark) {
        while self.journal.len() > mark.journal {
            let (space, offset, old) = self.journal.pop().expect("journal is longer than the mark");
            self.tables[usize::from(space)][offset as usize] = old;
        }
        self.ram_code_writes = mark.ram_code_writes;
    }

    /// Keep what the pass recorded.
    pub(super) fn commit(&mut self) {
        self.journal.clear();
    }

    /// Withdraw the whole pass.
    pub(super) fn abort(&mut self) {
        self.rewind(Mark::default());
    }

    /// The region and offset of a logical byte, if the logger covers it.
    fn place(&self, address: u32) -> Option<(usize, usize)> {
        let address = address & ADDRESS_MASK;
        let (region, offset) = match address {
            0xff_0000..=0xff_ffff => (0, address as usize & 0xffff),
            0x20_0000..=0x3f_ffff => {
                let len = self.cart_len.min(FLASH_WINDOW);
                (1, (address as usize).checked_rem(len)?)
            }
            0x80_0000..=0x9f_ffff => (2, address as usize & (FLASH_WINDOW - 1)),
            0x4000..=0x6fff => (WORK, address as usize - 0x4000),
            _ => return None,
        };
        (offset < self.tables[region].len()).then_some((region, offset))
    }

    fn set(&mut self, region: usize, offset: usize, flags: CdlFlags) {
        let slot = &mut self.tables[region][offset];
        let old = *slot;
        let new = old | flags;
        if new != old {
            *slot = new;
            self.journal.push((
                u8::try_from(region).expect("four regions"),
                u32::try_from(offset).expect("region offsets fit in 32 bits"),
                old,
            ));
        }
    }

    /// One byte of an executed instruction, in decode order.
    pub(super) fn instruction_byte(&mut self, address: u32, first: bool) {
        if let Some((region, offset)) = self.place(address) {
            let kind = if first {
                CdlFlags::CODE
            } else {
                CdlFlags::OPERAND
            };
            self.set(region, offset, kind | CdlFlags::TLCS900H);
        }
    }

    /// A committed data or stack access of `size` bytes.
    pub(super) fn access(&mut self, address: u32, size: u32, write: bool) {
        for i in 0..size {
            let Some((region, offset)) = self.place(address.wrapping_add(i)) else {
                continue;
            };
            let mut flags = CdlFlags::TLCS900H;
            if write {
                if region != WORK {
                    continue;
                }
                flags |= CdlFlags::DATA_WRITE;
                if self.tables[region][offset].intersects(CdlFlags::CODE | CdlFlags::OPERAND) {
                    flags |= CdlFlags::MODIFIED_CODE;
                    self.ram_code_writes = self.ram_code_writes.saturating_add(1);
                }
            } else {
                flags |= CdlFlags::DATA_READ;
            }
            self.set(region, offset, flags);
        }
    }

    pub(super) fn read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        let index = SPACES
            .iter()
            .position(|&(s, _)| s == space)
            .ok_or(DebugError::InvalidTarget)?;
        let start = usize::try_from(offset).map_err(|_| DebugError::InvalidTarget)?;
        let end = start.checked_add(len).ok_or(DebugError::InvalidTarget)?;
        self.tables[index]
            .get(start..end)
            .map(<[CdlFlags]>::to_vec)
            .ok_or(DebugError::InvalidTarget)
    }

    pub(super) fn summary(&self) -> CdlSummary {
        CdlSummary {
            config: Some(self.config),
            epoch: self.epoch,
            ram_code_writes: self.ram_code_writes,
            spaces: SPACES
                .iter()
                .zip(&self.tables)
                .filter(|(_, table)| !table.is_empty())
                .map(|(&(space, _), table)| summarize(space, table))
                .collect(),
        }
    }
}

fn summarize(space: AddressSpace, table: &[CdlFlags]) -> CdlSpaceSummary {
    let count = |flag: CdlFlags| table.iter().filter(|f| f.contains(flag)).count() as u64;
    CdlSpaceSummary {
        space,
        total_bytes: table.len() as u64,
        code_bytes: count(CdlFlags::CODE),
        operand_bytes: count(CdlFlags::OPERAND),
        data_read_bytes: count(CdlFlags::DATA_READ),
        data_write_bytes: count(CdlFlags::DATA_WRITE),
        modified_code_bytes: count(CdlFlags::MODIFIED_CODE),
        unclassified_bytes: table.iter().filter(|f| f.is_empty()).count() as u64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cdl(cart_len: usize) -> Cdl {
        Cdl::new(
            CdlConfig {
                cpus: TraceCpuMask::TLCS900H,
            },
            cart_len,
            0,
        )
    }

    fn flags(cdl: &Cdl, space: AddressSpace, offset: u64) -> CdlFlags {
        cdl.read(space, offset, 1).unwrap()[0]
    }

    #[test]
    fn regions_follow_the_cartridge_size() {
        let small = cdl(0x8_0000);
        assert_eq!(small.summary().spaces.len(), 3);
        let big = cdl(0x40_0000);
        let lens: Vec<_> = big.summary().spaces.iter().map(|s| s.total_bytes).collect();
        assert_eq!(lens, [0x1_0000, 0x20_0000, 0x20_0000, 0x3000]);
        assert_eq!(cdl(0).summary().spaces.len(), 2);
    }

    #[test]
    fn instruction_bytes_and_data_accesses_are_classified_per_region() {
        let mut log = cdl(0x8_0000);
        log.instruction_byte(0xff_0010, true);
        log.instruction_byte(0xff_0011, false);
        // A 512 KiB image mirrors inside the window.
        log.instruction_byte(0x20_0040, true);
        log.access(0x20_0040 + 0x8_0000, 1, false);
        log.access(0x4000, 2, true);
        log.access(0x4001, 1, false);
        // Outside the logger: I/O, video RAM, an absent second chip.
        log.access(0x80, 1, false);
        log.access(0x8000, 1, true);
        log.access(0x80_0000, 1, false);
        let tlcs = CdlFlags::TLCS900H;
        assert_eq!(flags(&log, BIOS, 0x10), CdlFlags::CODE | tlcs);
        assert_eq!(flags(&log, BIOS, 0x11), CdlFlags::OPERAND | tlcs);
        assert_eq!(
            flags(&log, FLASH0, 0x40),
            CdlFlags::CODE | CdlFlags::DATA_READ | tlcs
        );
        assert_eq!(flags(&log, WORK_RAM, 0), CdlFlags::DATA_WRITE | tlcs);
        assert_eq!(
            flags(&log, WORK_RAM, 1),
            CdlFlags::DATA_WRITE | CdlFlags::DATA_READ | tlcs
        );
        let summary = log.summary();
        assert_eq!(summary.ram_code_writes, 0);
        assert_eq!(summary.spaces.iter().map(|s| s.code_bytes).sum::<u64>(), 2);
        assert_eq!(log.read(FLASH1, 0, 1), Err(DebugError::InvalidTarget));
        assert_eq!(
            log.read(WORK_RAM, 0x2fff, 2),
            Err(DebugError::InvalidTarget)
        );
    }

    #[test]
    fn a_write_over_executed_ram_marks_modified_code() {
        let mut log = cdl(0x8_0000);
        log.instruction_byte(0x5000, true);
        log.instruction_byte(0x5001, false);
        log.access(0x5000, 2, true);
        log.access(0x5002, 1, true);
        assert_eq!(log.summary().ram_code_writes, 2);
        let first = flags(&log, WORK_RAM, 0x1000);
        assert!(first.contains(CdlFlags::CODE | CdlFlags::MODIFIED_CODE | CdlFlags::DATA_WRITE));
        let operand = flags(&log, WORK_RAM, 0x1001);
        assert!(operand.contains(CdlFlags::OPERAND | CdlFlags::MODIFIED_CODE));
        assert!(!flags(&log, WORK_RAM, 0x1002).contains(CdlFlags::MODIFIED_CODE));
    }

    #[test]
    fn a_rewind_withdraws_only_what_followed_the_mark() {
        let mut log = cdl(0x8_0000);
        log.instruction_byte(0xff_0000, true);
        log.access(0x4000, 1, false);
        log.commit();
        let mark = log.mark();
        log.access(0x4000, 1, true);
        log.instruction_byte(0x4000, true);
        log.instruction_byte(0xff_0001, true);
        log.access(0x4000, 1, true);
        assert_eq!(log.summary().ram_code_writes, 1);
        log.rewind(mark);
        assert_eq!(log.summary().ram_code_writes, 0);
        assert_eq!(
            flags(&log, WORK_RAM, 0),
            CdlFlags::DATA_READ | CdlFlags::TLCS900H
        );
        assert_eq!(flags(&log, BIOS, 1), CdlFlags::NONE);
        assert_eq!(flags(&log, BIOS, 0), CdlFlags::CODE | CdlFlags::TLCS900H);
        log.access(0x4001, 1, false);
        log.abort();
        assert_eq!(flags(&log, WORK_RAM, 1), CdlFlags::NONE);
        assert_eq!(flags(&log, BIOS, 0), CdlFlags::CODE | CdlFlags::TLCS900H);
    }

    #[test]
    fn commit_keeps_and_clear_resets_with_a_new_epoch() {
        let mut log = cdl(0x8_0000);
        log.access(0x4000, 1, true);
        log.commit();
        log.abort();
        assert_ne!(flags(&log, WORK_RAM, 0), CdlFlags::NONE);
        log.clear(7);
        assert_eq!(log.summary().epoch, 7);
        assert_eq!(flags(&log, WORK_RAM, 0), CdlFlags::NONE);
        assert!(!Cdl::valid(CdlConfig {
            cpus: TraceCpuMask::BOTH
        }));
    }
}
