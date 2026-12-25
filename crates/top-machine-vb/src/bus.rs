// SPDX-License-Identifier: MPL-2.0
//! The parts on the Virtual Boy bus and the routing of one processor beat
//! (behaviours 2 to 5 of the crate header).

use top_cart::vb::Pak;
use top_state::MemId;
use top_v810::{Beat, BusResult, Width};
use top_vb::board::Board;
use top_vb::map::{Region, WaitControl, decode, hardware_register};
use top_vip::Vip;
use top_vsu::Vsu;

/// Processor clocks one bus beat waits on top of the processor's own count
/// (behaviour 2). Revision 1 of the timing charges none: the reference
/// emulator charges none and no measurement exists (U-4121). This is the only
/// place that decides it. Another answer changes the behaviour epoch.
#[must_use]
pub const fn wait_clocks(region: Region, wait: WaitControl) -> u32 {
    let _ = (region, wait);
    0
}

/// The one memory of the unit at a path.
const fn memory(unit: u8) -> MemId {
    MemId {
        path: [unit, 0, 0, 0],
        key: 1,
    }
}

const WORK_RAM: MemId = memory(0);
const VIDEO_MEMORY: MemId = memory(2);
/// Where a pak's battery RAM is saved.
pub const PAK_RAM: MemId = memory(4);
pub(crate) const PICTURE: MemId = memory(8);

/// Everything the processor can address.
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
            vip: Vip::new(VIDEO_MEMORY),
            vsu: Vsu::new(),
            board: Board::new(WORK_RAM),
            pak,
        }
    }

    /// Clocks the beat at an address waits, with WCR as it stands.
    #[must_use]
    pub const fn wait_clocks(&self, address: u32) -> u32 {
        wait_clocks(decode(address).0, self.board.wait)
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

    /// Write one byte, with nothing on the other lane.
    pub fn write_byte(&mut self, address: u32, value: u8) {
        let (region, offset) = decode(address);
        match region {
            Region::Vip => self.vip.write_byte(offset, u16::from(value)),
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
    /// `register` is the whole source register of a store, which the video
    /// chip reads on a byte write (behaviour 4).
    pub fn apply(&mut self, beat: Beat, register: Option<u32>) -> BusResult {
        let address = beat.address;
        if let Some(data) = beat.write {
            let [b0, b1, b2, b3] = data.to_le_bytes();
            match beat.width {
                Width::Byte => {
                    if let (Region::Vip, offset) = decode(address) {
                        let [low, high, _, _] = register.unwrap_or(data).to_le_bytes();
                        self.vip.write_byte(offset, u16::from_le_bytes([low, high]));
                    } else {
                        self.write_byte(address, b0);
                    }
                }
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
