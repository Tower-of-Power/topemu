// SPDX-License-Identifier: MPL-2.0
//! Code/Data Logger for the Atari 2600's 6507, keyed by cartridge bank.
//!
//! Host-only session metadata, never serialized into a savestate. The logger is off by
//! default. While it is on, every run takes the observed path.
//!
//! The core says which storage each bus cycle reached (`Observer::cycle_backing`), with
//! the cartridge's live bank mapping already applied. A byte of the ROM image therefore
//! carries the same flags whichever bank window or mirror the program used to reach it.
//!
//! Spaces (the memory views of the same names): [`ROM`] is the image of the mounted game
//! in bank order, [`CART_RAM`] the cartridge's RAM in bank order and [`RAM`] the 128 bytes
//! of RIOT RAM. A cartridge whose data is no plain image offset (the Supercharger, the DPC
//! chip, the 4A50 and the ARM boards) leaves no flag in the ROM or cartridge RAM view. Its
//! cycles in RIOT RAM are logged as usual.
//!
//! Flags follow the Mega Drive convention. The first byte of an instruction sets `CODE`
//! and the operand bytes `OPERAND`. A data or stack read sets `DATA_READ` and a data or
//! stack write sets `DATA_WRITE`. Dummy cycles (the read after an implied opcode, an
//! indexed page-cross read, the first write of a read-modify-write) are not logged, because
//! the program does not ask for them. A write over a RAM byte that already has `CODE` or
//! `OPERAND` sets `MODIFIED_CODE` and counts one in `ram_code_writes`. There is one CPU,
//! so no CPU bit is set.
//!
//! Tables change during a pass that a rewind can still withdraw. Every new flag is
//! journaled with the byte's previous value, and a mark records the journal length. The
//! journal holds at most one entry per byte and flag, so it is bounded by the tables.

use alloc::{vec, vec::Vec};
use top_core::{
    CycleBacking,
    a2600::{BACKING_CART_RAM, BACKING_RIOT_RAM, BACKING_ROM},
};
use top_host_api::{AddressSpace, CdlConfig, CdlFlags, CdlSpaceSummary, CdlSummary, DebugError};

use super::a2600::{CART_RAM, RAM, ROM};

/// The spaces in table order.
const SPACES: [AddressSpace; 3] = [RAM, ROM, CART_RAM];

/// A position in the journal, to return to on a rewind.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Mark {
    journal: usize,
    ram_code_writes: u64,
}

pub(crate) struct Cdl {
    config: CdlConfig,
    epoch: u64,
    tables: Vec<(u8, AddressSpace, Vec<CdlFlags>)>,
    ram_code_writes: u64,
    committed_writes: u64,
    /// Table, offset and previous flags of every byte changed since the last commit.
    journal: Vec<(u8, u32, CdlFlags)>,
}

impl Cdl {
    pub(crate) fn new(config: CdlConfig, rom_len: usize, cart_ram_len: usize, epoch: u64) -> Self {
        Self::with_spaces(config, SPACES, [0x80, rom_len, cart_ram_len], epoch)
    }

    /// The backing IDs are RAM, ROM, and secondary storage in that order.
    pub(crate) fn with_spaces(
        config: CdlConfig,
        spaces: [AddressSpace; 3],
        lengths: [usize; 3],
        epoch: u64,
    ) -> Self {
        Self::with_backings(
            config,
            [BACKING_RIOT_RAM, BACKING_ROM, BACKING_CART_RAM]
                .into_iter()
                .zip(spaces)
                .zip(lengths)
                .map(|((backing, space), len)| (backing, space, len)),
            epoch,
        )
    }

    pub(crate) fn with_backings(
        config: CdlConfig,
        spaces: impl IntoIterator<Item = (u8, AddressSpace, usize)>,
        epoch: u64,
    ) -> Self {
        Self {
            config,
            epoch,
            tables: spaces
                .into_iter()
                .map(|(backing, space, len)| (backing, space, vec![CdlFlags::NONE; len]))
                .collect(),
            ram_code_writes: 0,
            committed_writes: 0,
            journal: Vec::new(),
        }
    }

    pub(crate) const fn config(&self) -> CdlConfig {
        self.config
    }

    #[cfg(test)]
    /// Whether `config` selects the one CPU of the console.
    pub(crate) fn valid(config: CdlConfig) -> bool {
        config.cpus == top_host_api::TraceCpuMask::M6507
    }

    /// Drop every flag and start a new epoch.
    pub(crate) fn clear(&mut self, epoch: u64) {
        for (_, _, table) in &mut self.tables {
            table.fill(CdlFlags::NONE);
        }
        self.ram_code_writes = 0;
        self.committed_writes = 0;
        self.journal.clear();
        self.epoch = epoch;
    }

    pub(crate) fn mark(&self) -> Mark {
        Mark {
            journal: self.journal.len(),
            ram_code_writes: self.ram_code_writes,
        }
    }

    /// Withdraw everything recorded after `mark`.
    pub(crate) fn rewind(&mut self, mark: Mark) {
        while self.journal.len() > mark.journal {
            let (table, offset, old) = self.journal.pop().expect("journal is longer than the mark");
            self.tables[usize::from(table)].2[offset as usize] = old;
        }
        self.ram_code_writes = mark.ram_code_writes;
    }

    /// Keep what the pass recorded.
    pub(crate) fn commit(&mut self) {
        self.committed_writes = self.ram_code_writes;
        self.journal.clear();
    }

    /// Withdraw the whole pass.
    pub(crate) fn abort(&mut self) {
        self.rewind(Mark {
            journal: 0,
            ram_code_writes: self.committed_writes,
        });
    }

    /// The table and offset of a byte, if the logger covers it.
    fn place(&self, backing: CycleBacking) -> Option<(usize, usize)> {
        let table = self
            .tables
            .iter()
            .position(|&(id, _, _)| id == backing.space)?;
        let offset = usize::try_from(backing.offset).ok()?;
        (offset < self.tables[table].2.len()).then_some((table, offset))
    }

    fn set(&mut self, table: usize, offset: usize, flags: CdlFlags) {
        let slot = &mut self.tables[table].2[offset];
        let old = *slot;
        let new = old | flags;
        if new != old {
            *slot = new;
            self.journal.push((
                u8::try_from(table).expect("backing IDs fit in a byte"),
                u32::try_from(offset).expect("table offsets fit in 32 bits"),
                old,
            ));
        }
    }

    /// One byte of an executed instruction, in decode order.
    pub(crate) fn instruction_byte(&mut self, backing: Option<CycleBacking>, first: bool) {
        if let Some((table, offset)) = backing.and_then(|b| self.place(b)) {
            self.set(
                table,
                offset,
                if first {
                    CdlFlags::CODE
                } else {
                    CdlFlags::OPERAND
                },
            );
        }
    }

    /// A data or stack access the program asked for.
    pub(crate) fn access(&mut self, backing: Option<CycleBacking>, write: bool) {
        let Some((table, offset)) = backing.and_then(|b| self.place(b)) else {
            return;
        };
        if !write {
            self.set(table, offset, CdlFlags::DATA_READ);
            return;
        }
        let mut flags = CdlFlags::DATA_WRITE;
        if backing.is_some_and(|backing| backing.space != BACKING_ROM)
            && self.tables[table].2[offset].intersects(CdlFlags::CODE | CdlFlags::OPERAND)
        {
            flags |= CdlFlags::MODIFIED_CODE;
            self.ram_code_writes = self.ram_code_writes.saturating_add(1);
        }
        self.set(table, offset, flags);
    }

    pub(crate) fn read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        let (_, _, bytes) = self
            .tables
            .iter()
            .find(|&&(_, id, _)| id == space)
            .ok_or(DebugError::InvalidTarget)?;
        let start = usize::try_from(offset).map_err(|_| DebugError::InvalidTarget)?;
        let end = start.checked_add(len).ok_or(DebugError::InvalidTarget)?;
        bytes
            .get(start..end)
            .map(<[CdlFlags]>::to_vec)
            .ok_or(DebugError::InvalidTarget)
    }

    pub(crate) fn summary(&self) -> CdlSummary {
        CdlSummary {
            config: Some(self.config),
            epoch: self.epoch,
            ram_code_writes: self.ram_code_writes,
            spaces: self
                .tables
                .iter()
                .filter(|(_, _, table)| !table.is_empty())
                .map(|(_, space, table)| summarize(*space, table))
                .collect(),
        }
    }

    /// Start a new epoch and keep the flags.
    pub(crate) const fn set_epoch(&mut self, epoch: u64) {
        self.epoch = epoch;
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
    use top_host_api::TraceCpuMask;

    fn cdl(rom: usize, ram: usize) -> Cdl {
        Cdl::new(
            CdlConfig {
                cpus: TraceCpuMask::M6507,
            },
            rom,
            ram,
            0,
        )
    }

    #[allow(clippy::unnecessary_wraps)] // The logger takes the report of a cycle, which can be none.
    fn at(space: u8, offset: u32) -> Option<CycleBacking> {
        Some(CycleBacking {
            space,
            offset,
            bank: 0,
        })
    }

    fn flags(cdl: &Cdl, space: AddressSpace, offset: u64) -> CdlFlags {
        cdl.read(space, offset, 1).unwrap()[0]
    }

    #[test]
    fn spaces_follow_the_cartridge_and_a_cartridge_without_ram_has_no_ram_row() {
        let log = cdl(0x2000, 0);
        let spaces: Vec<_> = log.summary().spaces.iter().map(|s| s.space).collect();
        assert_eq!(spaces, [RAM, ROM]);
        let log = cdl(0x1000, 128);
        assert_eq!(log.summary().spaces.len(), 3);
        assert_eq!(log.read(CART_RAM, 0, 129), Err(DebugError::InvalidTarget));
        assert_eq!(
            log.read(AddressSpace(9), 0, 1),
            Err(DebugError::InvalidTarget)
        );
    }

    #[test]
    fn instruction_bytes_and_data_accesses_are_classified_per_space() {
        let mut log = cdl(0x2000, 128);
        log.instruction_byte(at(BACKING_ROM, 0x1010), true);
        log.instruction_byte(at(BACKING_ROM, 0x1011), false);
        log.access(at(BACKING_ROM, 0x1010), false);
        log.access(at(BACKING_RIOT_RAM, 3), true);
        log.access(at(BACKING_RIOT_RAM, 3), false);
        // A write the cartridge does not take, a register and an unbacked cycle.
        log.access(at(BACKING_ROM, 0x1011), true);
        log.access(None, false);
        log.instruction_byte(None, true);
        assert_eq!(
            flags(&log, ROM, 0x1010),
            CdlFlags::CODE | CdlFlags::DATA_READ
        );
        assert_eq!(
            flags(&log, ROM, 0x1011),
            CdlFlags::OPERAND | CdlFlags::DATA_WRITE
        );
        assert_eq!(
            flags(&log, RAM, 3),
            CdlFlags::DATA_WRITE | CdlFlags::DATA_READ
        );
        assert_eq!(log.summary().ram_code_writes, 0);
    }

    #[test]
    fn a_write_over_executed_ram_marks_modified_code_but_a_rom_write_does_not() {
        let mut log = cdl(0x1000, 0);
        log.instruction_byte(at(BACKING_RIOT_RAM, 0), true);
        log.instruction_byte(at(BACKING_RIOT_RAM, 1), false);
        log.access(at(BACKING_RIOT_RAM, 0), true);
        log.access(at(BACKING_RIOT_RAM, 2), true);
        assert_eq!(log.summary().ram_code_writes, 1);
        assert!(flags(&log, RAM, 0).contains(CdlFlags::CODE | CdlFlags::MODIFIED_CODE));
        assert!(!flags(&log, RAM, 2).contains(CdlFlags::MODIFIED_CODE));
        log.instruction_byte(at(BACKING_ROM, 5), true);
        log.access(at(BACKING_ROM, 5), true);
        assert!(!flags(&log, ROM, 5).contains(CdlFlags::MODIFIED_CODE));
    }

    #[test]
    fn abort_preserves_the_committed_ram_code_write_count() {
        let mut log = cdl(0x1000, 0);
        log.instruction_byte(at(BACKING_RIOT_RAM, 0), true);
        log.access(at(BACKING_RIOT_RAM, 0), true);
        log.commit();
        log.access(at(BACKING_RIOT_RAM, 0), true);
        log.abort();
        assert_eq!(log.summary().ram_code_writes, 1);
    }

    #[test]
    fn a_rewind_withdraws_only_what_followed_the_mark() {
        let mut log = cdl(0x1000, 0);
        log.instruction_byte(at(BACKING_ROM, 0), true);
        log.commit();
        let mark = log.mark();
        log.access(at(BACKING_RIOT_RAM, 0), true);
        log.instruction_byte(at(BACKING_RIOT_RAM, 0), true);
        log.instruction_byte(at(BACKING_ROM, 1), true);
        log.access(at(BACKING_RIOT_RAM, 0), true);
        assert_eq!(log.summary().ram_code_writes, 1);
        log.rewind(mark);
        assert_eq!(log.summary().ram_code_writes, 0);
        assert_eq!(flags(&log, RAM, 0), CdlFlags::NONE);
        assert_eq!(flags(&log, ROM, 1), CdlFlags::NONE);
        assert_eq!(flags(&log, ROM, 0), CdlFlags::CODE);
        log.access(at(BACKING_ROM, 2), false);
        log.abort();
        assert_eq!(flags(&log, ROM, 2), CdlFlags::NONE);
        log.clear(7);
        assert_eq!(log.summary().epoch, 7);
        assert_eq!(flags(&log, ROM, 0), CdlFlags::NONE);
        assert!(!Cdl::valid(CdlConfig {
            cpus: TraceCpuMask::BOTH
        }));
    }
}
