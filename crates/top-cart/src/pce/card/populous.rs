// SPDX-License-Identifier: MPL-2.0
//! Populous card RAM, board specification note 8.
//!
//! 32 KiB of volatile RAM on pages `40`–`5F`, at offset
//! `((p - 0x40) % 4) * 0x2000 + o`, so pages 40 and 44 alias. The ROM keeps
//! its linear decode elsewhere. Capacity and aperture are single-source
//! (U-1645). Board reset clears it; the card has no battery.

use top_state::{MemBlock, MemClass};

use super::{super::POPULOUS_RAM_LEN, CardRead, CardWrite, PAGE, RAM, storage};

pub(super) struct Populous {
    ram: MemBlock,
}

impl Populous {
    pub fn new() -> Self {
        Self {
            ram: MemBlock::new(RAM, MemClass::Volatile, POPULOUS_RAM_LEN),
        }
    }

    pub fn peek(&self, bank: u8, offset: usize) -> CardRead {
        let index = usize::from(bank) * PAGE + offset;
        CardRead::stored(self.ram.bytes()[index], storage(RAM, index))
    }

    pub fn write(&mut self, bank: u8, offset: usize, data: u8) -> CardWrite {
        let index = usize::from(bank) * PAGE + offset;
        assert!(
            self.ram.write(index, &[data]),
            "the plan has four RAM banks"
        );
        CardWrite {
            storage: Some(storage(RAM, index)),
        }
    }

    pub fn reset(&mut self) {
        assert!(
            self.ram.fill(0, POPULOUS_RAM_LEN, 0),
            "reset covers the fixed card RAM"
        );
    }

    pub const fn ram(&self) -> &MemBlock {
        &self.ram
    }

    pub const fn ram_mut(&mut self) -> &mut MemBlock {
        &mut self.ram
    }
}
