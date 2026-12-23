// SPDX-License-Identifier: MPL-2.0
//! The parts on the Virtual Boy bus and the routing of one processor beat
//! (behaviours 2 to 5 of the crate header).

use top_v810::{Beat, BusResult, Width};
use top_vb::board::Board;
use top_vb::map::{Region, decode, hardware_register};
use top_vb::pak::Pak;
use top_vip::{Target, Vip};
use top_vsu::Vsu;

/// Everything the processor can address.
#[derive(Clone, Debug)]
pub struct Parts {
    pub vip: Vip,
    pub vsu: Vsu,
    pub board: Board,
    pub pak: Pak,
}

impl Parts {
    /// Cold power around a game pak.
    #[must_use]
    pub fn new(pak: Pak) -> Self {
        Self {
            vip: Vip::new(),
            vsu: Vsu::new(),
            board: Board::new(),
            pak,
        }
    }

    /// Read one byte. Reads have no side effects on any part today.
    #[must_use]
    pub fn read_byte(&self, address: u32) -> u8 {
        let (region, offset) = decode(address);
        match region {
            Region::Vip => {
                let [low, high] = self.vip.read(offset & !1).to_le_bytes();
                if offset & 1 == 0 { low } else { high }
            }
            // The sound chip is write-only; the unmapped region reads
            // zero; no retail pak answers in the expansion area.
            Region::Vsu | Region::Unmapped | Region::Expansion => 0,
            Region::Hardware => {
                if offset.trailing_zeros() >= 2 {
                    self.board.read_register(hardware_register(offset))
                } else {
                    0
                }
            }
            Region::WorkRam => self.board.read_ram(offset),
            Region::PakRam => self.pak.read_ram(offset),
            Region::PakRom => self.pak.read_rom(offset),
        }
    }

    /// Write one byte.
    pub fn write_byte(&mut self, address: u32, value: u8) {
        let (region, offset) = decode(address);
        match region {
            Region::Vip => self.write_vip_byte(offset, value),
            Region::Vsu => {
                let [low, high, _, _] = offset.to_le_bytes();
                self.vsu.write(u16::from_le_bytes([low, high]), value);
            }
            Region::Hardware => {
                if offset.trailing_zeros() >= 2 {
                    self.board.write_register(hardware_register(offset), value);
                }
            }
            Region::WorkRam => self.board.write_ram(offset, value),
            Region::PakRam => self.pak.write_ram(offset, value),
            Region::Unmapped | Region::Expansion | Region::PakRom => {}
        }
    }

    fn write_vip_byte(&mut self, offset: u32, value: u8) {
        match top_vip::decode(offset) {
            Target::Memory(_) => {
                let [low, high] = self.vip.read(offset & !1).to_le_bytes();
                let merged = if offset & 1 == 0 {
                    [value, high]
                } else {
                    [low, value]
                };
                self.vip.write(offset & !1, u16::from_le_bytes(merged));
            }
            Target::Register(_) => {
                // Behaviour 4.
                if offset & 1 == 0 {
                    self.vip.write(offset, u16::from(value));
                }
            }
            Target::Unmapped => {}
        }
    }

    /// Read one little-endian halfword at an even address.
    #[must_use]
    pub fn read_half(&self, address: u32) -> u16 {
        let (region, offset) = decode(address);
        if region == Region::Vip {
            self.vip.read(offset)
        } else {
            u16::from_le_bytes([
                self.read_byte(address),
                self.read_byte(address.wrapping_add(1)),
            ])
        }
    }

    /// Write one little-endian halfword at an even address.
    pub fn write_half(&mut self, address: u32, value: u16) {
        let (region, offset) = decode(address);
        if region == Region::Vip {
            self.vip.write(offset, value);
        } else {
            let [low, high] = value.to_le_bytes();
            self.write_byte(address, low);
            self.write_byte(address.wrapping_add(1), high);
        }
    }

    /// Apply one processor beat and return what the processor receives.
    /// The fetch, memory and I/O spaces share one map (behaviour 3). The
    /// wiring never asks for a word beat; one is served as two halfwords.
    pub fn apply(&mut self, beat: Beat) -> BusResult {
        let address = beat.address;
        if let Some(data) = beat.write {
            let [b0, b1, b2, b3] = data.to_le_bytes();
            match beat.width {
                Width::Byte => self.write_byte(address, b0),
                Width::Half => self.write_half(address, u16::from_le_bytes([b0, b1])),
                Width::Word => {
                    self.write_half(address, u16::from_le_bytes([b0, b1]));
                    self.write_half(address.wrapping_add(2), u16::from_le_bytes([b2, b3]));
                }
            }
            BusResult::Written
        } else {
            BusResult::Read(match beat.width {
                Width::Byte => u32::from(self.read_byte(address)),
                Width::Half => u32::from(self.read_half(address)),
                Width::Word => {
                    let [b0, b1] = self.read_half(address).to_le_bytes();
                    let [b2, b3] = self.read_half(address.wrapping_add(2)).to_le_bytes();
                    u32::from_le_bytes([b0, b1, b2, b3])
                }
            })
        }
    }
}
