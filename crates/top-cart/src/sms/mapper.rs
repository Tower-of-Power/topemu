// SPDX-License-Identifier: MPL-2.0
use top_state::pod_struct;

use super::{Board, SgWiring};

pub(super) const PAGE_SIZE: usize = 0x4000;
const PAGE_MASK: usize = PAGE_SIZE - 1;

/// Connected Sega page bits, plus the 512 KiB board's deferred page shift.
/// Eight bits are the demo's compatibility extension.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum SegaWiring {
    Pages3 = 1,
    Pages5,
    Pages5Shift,
    Pages6,
    Pages8,
}

impl SegaWiring {
    pub(super) const fn for_payload(bytes: u64) -> Self {
        match bytes {
            0..=0x2_0000 => Self::Pages3,
            0x8_0000 => Self::Pages5Shift,
            0x2_0001..=0x7_ffff => Self::Pages5,
            0x8_0001..=0x10_0000 => Self::Pages6,
            _ => Self::Pages8,
        }
    }

    pub(super) const fn mask(self) -> u8 {
        match self {
            Self::Pages3 => 0x07,
            Self::Pages5 | Self::Pages5Shift => 0x1f,
            Self::Pages6 => 0x3f,
            Self::Pages8 => 0xff,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mapper {
    Linear,
    Sega(SegaWiring),
    Codemasters,
    Korean,
    Msx,
    Nemesis,
    FourPak,
    HiCom,
    Sg(SgWiring, bool),
    SgPaged(SegaWiring),
}

/// The pending shift is encoded in the control byte. The applied shift
/// changes only on a write to one of the three page registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Latches {
    control: u8,
    pages: [u8; 3],
    shift: u8,
}

pod_struct!(Latches { 1 => control: u8, 2 => pages: [u8; 3], 3 => shift: u8 });

impl Latches {
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            control: 0,
            pages: [0, 1, 2],
            shift: 0,
        }
    }

    pub(super) const fn reset(mapper: Mapper) -> Self {
        let mut state = Self::power_on();
        match mapper {
            Mapper::Codemasters | Mapper::FourPak => state.pages[2] = 0,
            Mapper::Msx | Mapper::Nemesis => {
                state.pages = [2, 3, 4];
                state.shift = 5;
            }
            _ => {}
        }
        state
    }

    // The existing scalar fields also hold the non-Sega latches. The board
    // identity determines their interpretation. MSX uses the shift byte as
    // its fourth page and 4-Pak uses control to mark a slot 2 recomputation.
    pub(super) fn write(&mut self, mapper: Mapper, sram: bool, address: u16, value: u8) {
        match (mapper, address) {
            (Mapper::Sega(wiring), _) | (Mapper::SgPaged(wiring), 0xfffd..=0xffff) => {
                self.strobe(wiring, address, value);
            }
            (Mapper::Codemasters, 0x0000..=0x3fff) | (Mapper::HiCom, 0xffff) => {
                self.pages[0] = value;
            }
            (Mapper::Codemasters, 0x4000..=0x7fff) => {
                self.control = u8::from(sram && value & 0x80 != 0);
                if self.control == 0 {
                    self.pages[1] = if sram { value & 0x7f } else { value };
                }
            }
            (Mapper::Codemasters, 0x8000..=0xbfff) if !self.codemasters_ram(address) => {
                self.pages[2] = value;
            }
            (Mapper::Korean, 0xa000) | (Mapper::Msx | Mapper::Nemesis, 0x0000) => {
                self.pages[2] = value;
            }
            (Mapper::Msx | Mapper::Nemesis, 0x0001) => self.shift = value,
            (Mapper::Msx | Mapper::Nemesis, 0x0002..=0x0003) => {
                self.pages[usize::from(address - 2)] = value;
            }
            (Mapper::FourPak, 0x3ffe) => {
                self.pages[0] = value;
                self.control = 1;
            }
            (Mapper::FourPak, 0x7fff) => self.pages[1] = value,
            (Mapper::FourPak, 0xbfff) => {
                self.pages[2] = value;
                self.control = 1;
            }
            _ => {}
        }
    }

    pub(super) const fn codemasters_ram(self, address: u16) -> bool {
        self.control != 0 && address >= 0xa000 && address < 0xc000
    }

    pub(super) fn mapped_offset(
        self,
        mapper: Mapper,
        address: u16,
        len: usize,
        wrap_mask: usize,
    ) -> usize {
        const SMALL_PAGE: usize = PAGE_SIZE / 2;
        const LARGE_PAGE: usize = PAGE_SIZE * 2;
        let offset = usize::from(address);
        let slot = offset / PAGE_SIZE;
        match mapper {
            Mapper::Sg(SgWiring::SplitRom, _) if len <= 0x4000 => match offset {
                0..=0x7fff => offset % 0x2000,
                0x8000..=0x9fff => offset - 0x6000,
                _ => len,
            },
            Mapper::Sg(..) | Mapper::Linear => offset,
            Mapper::Sega(wiring) | Mapper::SgPaged(wiring) => {
                self.rom_offset(wiring, address, wrap_mask)
            }
            Mapper::Codemasters | Mapper::Korean => {
                (usize::from(self.pages[slot]) & wrap_mask) * PAGE_SIZE + offset % PAGE_SIZE
            }
            Mapper::FourPak => {
                let page = if slot != 2 {
                    usize::from(self.pages[slot])
                } else if self.control == 0 {
                    2
                } else {
                    usize::from(self.pages[2]) + usize::from(self.pages[0] & 0x30)
                };
                (page & wrap_mask) * PAGE_SIZE + offset % PAGE_SIZE
            }
            Mapper::Msx | Mapper::Nemesis => {
                let page = match offset / SMALL_PAGE {
                    0 if mapper == Mapper::Nemesis => len.div_ceil(SMALL_PAGE).saturating_sub(1),
                    0 => 0,
                    1 => 1,
                    5 => usize::from(self.shift),
                    window => usize::from(self.pages[window - 2]),
                };
                (page & wrap_mask) * SMALL_PAGE + offset % SMALL_PAGE
            }
            Mapper::HiCom if offset < LARGE_PAGE => {
                let banks = len.div_ceil(LARGE_PAGE).max(1);
                (usize::from(self.pages[0]) % banks) * LARGE_PAGE + offset
            }
            Mapper::HiCom => len,
        }
    }

    #[must_use]
    pub fn valid_for(self, board: Board) -> bool {
        match board.mapper() {
            Mapper::Linear | Mapper::Sg(..) => self == Self::power_on(),
            Mapper::SgPaged(_) => self.shift == 0 && self.control == 0,
            Mapper::Sega(SegaWiring::Pages5Shift) => matches!(self.shift, 0 | 8 | 16 | 24),
            Mapper::Sega(_) => self.shift == 0,
            Mapper::Codemasters => {
                let ram = board.geometry().is_some();
                self.control <= u8::from(ram) && (!ram || self.pages[1] < 0x80) && self.shift == 0
            }
            Mapper::Msx | Mapper::Nemesis => self.control == 0,
            Mapper::Korean => self.control == 0 && self.pages[..2] == [0, 1] && self.shift == 0,
            Mapper::FourPak => {
                self.shift == 0
                    && (self.control == 1
                        || (self.control == 0 && self.pages[0] == 0 && self.pages[2] == 0))
            }
            Mapper::HiCom => self.control == 0 && self.pages[1..] == [1, 2] && self.shift == 0,
        }
    }

    pub(super) fn strobe(&mut self, wiring: SegaWiring, address: u16, value: u8) {
        match address {
            0xfffc => self.control = value,
            0xfffd..=0xffff => {
                self.pages[usize::from(address - 0xfffd)] = value;
                if wiring == SegaWiring::Pages5Shift {
                    self.shift = [0, 24, 16, 8][usize::from(self.control & 3)];
                }
            }
            _ => {}
        }
    }

    pub(super) const fn slot_two_ram(self) -> bool {
        self.control & 8 != 0
    }

    pub(super) const fn upper_ram(self) -> bool {
        self.control & 16 != 0
    }

    pub(super) const fn slot_two_offset(self, address: u16) -> usize {
        let bank = ((self.control >> 2) & 1) as usize;
        bank * PAGE_SIZE + (address as usize & PAGE_MASK)
    }

    pub(super) fn rom_offset(self, wiring: SegaWiring, address: u16, wrap_mask: usize) -> usize {
        let offset = usize::from(address);
        if offset < 0x0400 {
            return offset;
        }
        let page = self.pages[offset / PAGE_SIZE].wrapping_add(self.shift) & wiring.mask();
        (usize::from(page) & wrap_mask) * PAGE_SIZE + (offset & PAGE_MASK)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sms::BoardChoice;

    #[test]
    fn cartridge_latches_reject_impossible_extended_mapper_state() {
        for key in [
            "sms-codemasters",
            "sms-codemasters-sram",
            "sms-korean",
            "sms-msx",
            "sms-nemesis",
            "sms-4-pak",
            "sms-hi-com",
        ] {
            let board = BoardChoice::parse_key(key).unwrap().select(0x10000).board;
            let good = Latches::reset(board.mapper());
            assert!(good.valid_for(board), "{key} power-on");
            let mut bad = good;
            bad.control = 0xff;
            assert!(!bad.valid_for(board), "{key} control");
        }
    }
}
