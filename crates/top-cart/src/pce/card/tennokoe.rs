// SPDX-License-Identifier: MPL-2.0
//! Tennokoe Bank card, board specification note 14.
//!
//! Pages 40–47 alias the same 8 KiB. Writes at offset zero in pages
//! 78–7F control access (nonzero opens, zero closes). Closed reads drive
//! FF. Reset closes the gate and retains SRAM. Box 4 is seeded from ROM
//! bytes 8800–8FFF on first use. These are the single-source M6 defaults
//! from the board's reference list (U-1647).

use top_state::{MemBlock, MemClass, MemId};

use super::{CardRead, CardWrite, PAGE, PATH, storage};

pub const RAM: MemId = MemId { path: PATH, key: 2 };

pub(super) struct Tennokoe {
    pub ram: MemBlock,
    pub open: bool,
}

impl Tennokoe {
    pub fn new(rom: &[u8]) -> Self {
        let mut ram = MemBlock::new(RAM, MemClass::Durable, PAGE);
        assert!(ram.fill(0, PAGE, 0xff));
        if let Some(seed) = rom.get(0x8800..0x9000) {
            assert!(ram.write(0x1800, seed));
        }
        Self { ram, open: false }
    }

    pub fn peek(&self, offset: usize) -> CardRead {
        if self.open {
            CardRead::stored(self.ram.bytes()[offset], storage(RAM, offset))
        } else {
            CardRead::driven(0xff)
        }
    }

    pub fn write(&mut self, address: usize, data: u8) -> CardWrite {
        match (address / PAGE, address % PAGE) {
            (0x78..=0x7f, 0) => self.open = data != 0,
            (0x40..=0x47, offset) if self.open => {
                assert!(self.ram.write(offset, &[data]));
                return CardWrite {
                    storage: Some(storage(RAM, offset)),
                };
            }
            _ => {}
        }
        CardWrite::IGNORED
    }
}
