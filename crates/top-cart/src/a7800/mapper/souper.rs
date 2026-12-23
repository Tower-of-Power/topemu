// SPDX-License-Identifier: MPL-2.0
//! Souper maps 512 KiB ROM and 32 KiB EXRAM. SALLY writes the bank,
//! character, mode and page registers at $8000–$8005. MARIA can see
//! the EXRAM and character graphics through separate upper windows.
//! The separate audio command port at $8007 does not change mapper state.
//! See S-A78-CART note 6 and U-1833 for the modeled map and evidence.

use super::{BANK, BusMaster};

pub(super) const BANKS: usize = 32;

#[derive(Clone, Copy, Default)]
pub(super) struct Registers {
    pub(super) characters: [u8; 2],
    pub(super) mode: u8,
    pub(super) pages: [u8; 2],
}

impl Registers {
    pub(super) fn write(&mut self, address: u16, data: u8) {
        match address {
            0x8001 => self.characters[0] = data,
            0x8002 => self.characters[1] = data,
            0x8003 => self.mode = data,
            0x8004 => self.pages[0] = data & 7,
            0x8005 => self.pages[1] = data & 7,
            _ => {}
        }
    }

    pub(super) fn rom_offset(self, master: BusMaster, address: u16, bank: u8) -> Option<usize> {
        let fixed = (BANKS - 1) * BANK;
        if master == BusMaster::Maria && self.mode & 1 != 0 {
            match address {
                0xc000..=0xffff => return None,
                0x8000..=0x9fff if self.mode & 2 != 0 => {
                    return Some(fixed + usize::from(address - 0x8000));
                }
                0xa000..=0xbfff if self.mode & 2 != 0 => {
                    let selector = usize::from(self.characters[usize::from(address >> 7 & 1)]);
                    return Some(
                        ((selector >> 1) << 12)
                            | ((selector & 1) << 7)
                            | (usize::from(address) & 0x0f7f),
                    );
                }
                _ => {}
            }
        }
        match address {
            0x8000..=0xbfff => Some(usize::from(bank) * BANK + usize::from(address - 0x8000)),
            0xc000..=0xffff => Some(fixed + usize::from(address - 0xc000)),
            _ => None,
        }
    }

    pub(super) fn ram_offset(self, master: BusMaster, address: u16) -> Option<usize> {
        let address = match address {
            0x4000..=0x7fff => address,
            0xc000..=0xffff if master == BusMaster::Maria && self.mode & 1 != 0 => address - 0x8000,
            _ => return None,
        };
        let offset = usize::from(address - 0x4000);
        let page = offset >> 12;
        if self.mode & 4 != 0 && page >= 2 {
            Some(usize::from(self.pages[page - 2]) * 0x1000 + (offset & 0xfff))
        } else {
            Some(offset)
        }
    }
}
