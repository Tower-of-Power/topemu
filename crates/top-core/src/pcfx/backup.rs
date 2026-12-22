// SPDX-License-Identifier: MPL-2.0
//! Internal battery RAM and optional FX-BMP, with the CPU low-lane wiring,
//! gate and initial FAT12 contents from [board notes 18–21](super::board).
//! U-1717 and U-1718 track aperture, gating and lane questions.

use top_state::{MemBlock, MemClass, MemId};
use top_v810::Width;

use super::{
    Pcfx,
    board::{PCFX_BACKUP_SIZE, PCFX_FXBMP_SIZE},
};
use crate::System;

pub(super) const INTERNAL_PATH: [u8; 4] = *b"BKUP";
pub(super) const CARD_PATH: [u8; 4] = *b"BMP0";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum PcfxSaveStore {
    Internal = 0,
    FxBmp = 1,
}

impl PcfxSaveStore {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Internal => "internal",
            Self::FxBmp => "fxbmp",
        }
    }
}

pub(super) struct Backup {
    pub cells: MemBlock,
    pub generation: u64,
    store: PcfxSaveStore,
}

impl Backup {
    pub fn new(store: PcfxSaveStore) -> Self {
        let (path, len, maker, root, sectors, fat) = match store {
            PcfxSaveStore::Internal => (
                INTERNAL_PATH,
                PCFX_BACKUP_SIZE,
                b"PCFXSram",
                64u16,
                256u16,
                3u16,
            ),
            PcfxSaveStore::FxBmp => (CARD_PATH, PCFX_FXBMP_SIZE, b"PCFXCard", 252, 1024, 12),
        };
        let mut cells = MemBlock::new(MemId { path, key: 1 }, MemClass::Volatile, len);
        let mut boot = [0; 27];
        boot[..3].copy_from_slice(&[0x24, 0x8a, 0xdf]);
        boot[3..11].copy_from_slice(maker);
        boot[11..13].copy_from_slice(&128u16.to_le_bytes());
        boot[13..17].copy_from_slice(&[1, 1, 0, 1]);
        boot[17..19].copy_from_slice(&root.to_le_bytes());
        boot[19..21].copy_from_slice(&sectors.to_le_bytes());
        boot[21] = 0xf9;
        boot[22..24].copy_from_slice(&fat.to_le_bytes());
        boot[24..27].copy_from_slice(&[1, 0, 1]);
        assert!(cells.write(0, &boot));
        assert!(cells.write(128, &[0xf9, 0xff, 0xff]));
        Self {
            cells,
            generation: 0,
            store,
        }
    }

    fn carry(&mut self, previous: &Self) {
        assert!(self.cells.write(0, previous.cells.bytes()));
        self.generation = previous.generation;
    }

    pub(super) fn cell(&self, address: u32, width: Width) -> Option<usize> {
        if self.store == PcfxSaveStore::Internal && width == Width::Byte && address & 1 != 0 {
            return None;
        }
        Some(((address >> 1) as usize) & (self.cells.bytes().len() - 1))
    }

    pub fn read(&self, address: u32, width: Width) -> u8 {
        self.cell(address, width)
            .and_then(|i| self.cells.get(i))
            .unwrap_or(0xff)
    }

    pub fn write(&mut self, address: u32, width: Width, value: u8, gate: u8) {
        if gate & (1 << self.store as u8) != 0
            && let Some(i) = self.cell(address, width)
            && self.cells.get(i) != Some(value)
        {
            assert!(self.cells.set(i, value));
            self.generation += 1;
        }
    }
}

impl System<Pcfx> {
    /// The backup memories are battery-backed: a power cycle copies their cells
    /// and write generation from the console being switched off into this one.
    pub fn pcfx_carry_backups(&mut self, previous: &Self) {
        let (to, from) = (&mut self.machine.sys.bus, &previous.machine.sys.bus);
        to.internal.carry(&from.internal);
        if let (Some(to), Some(from)) = (&mut to.card, &from.card) {
            to.carry(from);
        }
    }
}
