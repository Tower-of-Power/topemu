// SPDX-License-Identifier: MPL-2.0
//! Descriptor-driven x16 NOR commands (cartridge.md, NOR flash-save).

use top_state::{MemBlock, pod_enum};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SectorRegion {
    pub count: u16,
    pub bytes_per_sector: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlashBank {
    /// Odd byte on /TIME.
    pub register: u32,
    pub select: u8,
    pub window_start: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flash {
    pub bytes: u32,
    pub aperture: u32,
    /// Use the image's upper quadrant as independent ROM, even if the
    /// flash die has physical but unmapped bytes at the same offsets.
    pub upper_rom: bool,
    pub unlock: [u32; 2],
    pub query_address: u32,
    pub autoselect: &'static [(u32, u16)],
    pub query: &'static [(u32, u16)],
    pub sectors: &'static [SectorRegion],
    pub save_start: u32,
    pub save_end: u32,
    pub bank: Option<FlashBank>,
}

impl Flash {
    pub(crate) fn valid(self) -> bool {
        self.bytes != 0
            && self.bytes <= 0x80_0000
            && self.aperture <= self.bytes
            && (!self.upper_rom || self.aperture <= 0x40_0000)
            && self.aperture != 0
            && self.aperture & 1 == 0
            && self.bytes & 1 == 0
            && self.save_start <= self.save_end
            && self.save_end < self.bytes
            && self
                .sectors
                .iter()
                .all(|r| r.count != 0 && r.bytes_per_sector != 0)
            && self.sectors.iter().try_fold(0u32, |total, r| {
                total.checked_add(u32::from(r.count).checked_mul(r.bytes_per_sector)?)
            }) == Some(self.bytes)
            && self.bank.is_none_or(|bank| {
                (0xa1_3001..=0xa1_30ff).contains(&bank.register)
                    && bank.register & 1 != 0
                    && (bank.window_start | self.save_start) & 1 == 0
                    && self.save_end & 1 == 1
                    && bank
                        .window_start
                        .checked_add(self.save_end - self.save_start)
                        .is_some_and(|end| end < self.aperture)
            })
    }

    pub(crate) fn translate(self, addr: u32, selected: bool) -> Option<u32> {
        if addr >= self.aperture {
            return None;
        }
        if let Some(bank) = self.bank.filter(|_| selected)
            && let Some(offset) = addr.checked_sub(bank.window_start)
            && offset <= self.save_end - self.save_start
        {
            return Some(self.save_start + offset);
        }
        Some(addr)
    }

    fn sector(self, addr: u32) -> Option<(usize, usize)> {
        let mut at = 0;
        for region in self.sectors {
            let size = region.bytes_per_sector;
            let end = at + u32::from(region.count) * size;
            if addr < end {
                return Some(((at + (addr - at) / size * size) as usize, size as usize));
            }
            at = end;
        }
        None
    }
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Mode {
    Array,
    Unlock1,
    Unlock2,
    Program,
    Erase1,
    Erase2,
    Erase3,
    Id,
    Query,
}
pod_enum!(Mode: u8 { Array = 0, Unlock1 = 1, Unlock2 = 2, Program = 3, Erase1 = 4,
    Erase2 = 5, Erase3 = 6, Id = 7, Query = 8 });

impl Mode {
    pub(crate) fn read(self, address: u32, cfg: Flash, mem: &MemBlock) -> Option<u8> {
        let table = match self {
            Self::Id => cfg.autoselect,
            Self::Query => cfg.query,
            _ => return mem.get(address as usize),
        };
        let word = table
            .iter()
            .find(|&&(slot, _)| slot == address / 2)
            .map_or(0, |&(_, value)| value);
        word.to_be_bytes().get((address & 1) as usize).copied()
    }

    pub(crate) fn write(
        &mut self,
        address: u32,
        data: u16,
        mask: u16,
        cfg: Flash,
        mem: &mut MemBlock,
    ) {
        if matches!(self, Self::Program) {
            for (lane, (&value, &enabled)) in data
                .to_be_bytes()
                .iter()
                .zip(&mask.to_be_bytes())
                .enumerate()
            {
                let i = address as usize + lane;
                if enabled != 0
                    && let Some(old) = mem.get(i)
                {
                    let _ = mem.set(i, old & value);
                }
            }
            *self = Self::Array;
            return;
        }
        if mask.to_le_bytes()[0] == 0 {
            return;
        }
        let command = data.to_le_bytes()[0];
        let word = address / 2;
        let [first, second] = cfg.unlock;
        *self = match (*self, command) {
            (_, 0xf0) => Self::Array,
            (Self::Array | Self::Unlock1 | Self::Unlock2, 0xaa) if word == first => Self::Unlock1,
            (Self::Unlock1, 0x55) if word == second => Self::Unlock2,
            (Self::Unlock2, 0xa0) if word == first => Self::Program,
            (Self::Unlock2, 0x80) if word == first => Self::Erase1,
            (Self::Unlock2, 0x90) if word == first => Self::Id,
            (Self::Array | Self::Unlock2, 0x98) if word == cfg.query_address => Self::Query,
            (Self::Erase1, 0xaa) if word == first => Self::Erase2,
            (Self::Erase2, 0x55) if word == second => Self::Erase3,
            (Self::Erase3, 0x30) => {
                if let Some((start, len)) = cfg.sector(address) {
                    let _ = mem.fill(start, len, 0xff);
                }
                Self::Array
            }
            (Self::Erase3, 0x10) if word == first => {
                let _ = mem.fill(0, mem.len(), 0xff);
                Self::Array
            }
            (Self::Id | Self::Query, _) => *self,
            _ => Self::Array,
        };
    }
}
