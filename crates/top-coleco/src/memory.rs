// SPDX-License-Identifier: MPL-2.0
//! `ColecoVision` memory decode, firmware socket and fitted RAM.
//!
//! A 74LS138 on A15–A13 splits the address space into eight 8 KiB selects.
//! The console uses two of them itself, sends two to the expansion connector
//! and four to the cartridge slot. An expansion unit can take over the
//! selects below `$8000`. See the address map in `lib.rs`.
//!
//! 1. The RAM chips see only A9–A0, so the 1 KiB appears eight times in
//!    `$6000–7FFF`.
//! 2. A write under the firmware select reaches nothing.
//! 3. With no expansion unit, `$2000–5FFF` selects nothing and a read is not
//!    driven. What the CPU then samples is U-4008.

extern crate alloc;

use alloc::sync::Arc;

use top_state::{MemBlock, MemClass, MemId, file::PowerOn};

use crate::{
    profile::{FirmwareRole, LaunchError},
    sgm::SgmState,
};

/// Bytes of the console firmware ROM.
pub const FIRMWARE_LEN: usize = 0x2000;
/// Bytes of fitted static RAM.
pub const RAM_LEN: usize = 0x400;
/// First address of the RAM select.
pub const RAM_BASE: u16 = 0x6000;
/// Address at which the firmware and software address the RAM.
pub const RAM_NOMINAL_BASE: u16 = 0x7000;
/// First address of the cartridge selects.
pub const CARTRIDGE_BASE: u16 = 0x8000;
/// First address handed to the expansion connector.
pub const EXPANSION_BASE: u16 = 0x2000;

const RAM_MASK: u16 = 0x03ff;
const FIRMWARE_MASK: u16 = 0x1fff;
const _: () = assert!(RAM_MASK as usize == RAM_LEN - 1 && RAM_LEN.is_power_of_two());
const _: () = assert!(FIRMWARE_MASK as usize == FIRMWARE_LEN - 1);

/// Physical select for one bus access. The decode is the same for a read
/// and a write; what a device does with the strobe is its own business.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Region {
    /// Firmware ROM, with the offset inside it.
    Firmware(u16),
    /// Console RAM, with the offset inside the 1 KiB.
    Ram(u16),
    /// A select sent to the expansion connector with nothing answering.
    Expansion(u16),
    /// Super Game Module RAM, with the CPU address.
    ModuleRam(u16),
    /// One of the four cartridge selects, with the CPU address.
    Cartridge(u16),
}

/// Decode an address with the stock console map, or with the latches of a
/// fitted Super Game Module.
#[must_use]
pub const fn decode(address: u16, module: Option<SgmState>) -> Region {
    if address >= CARTRIDGE_BASE {
        return Region::Cartridge(address);
    }
    if let Some(module) = module {
        if address < EXPANSION_BASE {
            if module.firmware_hidden() {
                return Region::ModuleRam(address);
            }
        } else if module.upper_ram() {
            return Region::ModuleRam(address);
        }
    }
    if address < EXPANSION_BASE {
        Region::Firmware(address & FIRMWARE_MASK)
    } else if address < RAM_BASE {
        Region::Expansion(address)
    } else {
        Region::Ram(address & RAM_MASK)
    }
}

/// Firmware socket and RAM of the main logic board.
pub struct Memory {
    firmware: Arc<[u8]>,
    ram: MemBlock,
}

impl Memory {
    /// Fit the resolved firmware image and fill RAM from the durable
    /// power-on seed.
    ///
    /// # Errors
    ///
    /// Refuses a missing firmware image and one that is not 8 KiB.
    pub fn new(
        firmware: Option<Arc<[u8]>>,
        power: PowerOn,
        ram_id: MemId,
    ) -> Result<Self, LaunchError> {
        let role = FirmwareRole::Console;
        let firmware = firmware.ok_or(LaunchError::MissingFirmware { role })?;
        if firmware.len() != FIRMWARE_LEN {
            return Err(LaunchError::WrongFirmwareSize {
                role,
                actual: firmware.len(),
                expected: FIRMWARE_LEN,
            });
        }
        let mut ram = MemBlock::new(ram_id, MemClass::Volatile, RAM_LEN);
        for offset in 0..RAM_LEN {
            let byte = power.byte(ram_id.path, 0, u16::from(ram_id.key), offset as u64);
            let written = ram.set(offset, byte);
            debug_assert!(written);
        }
        Ok(Self { firmware, ram })
    }

    /// Firmware byte at an offset from [`Region::Firmware`].
    #[must_use]
    pub fn firmware(&self, offset: u16) -> u8 {
        self.firmware[usize::from(offset & FIRMWARE_MASK)]
    }

    /// RAM byte at an offset from [`Region::Ram`].
    #[must_use]
    pub fn read_ram(&self, offset: u16) -> u8 {
        self.ram.bytes()[usize::from(offset & RAM_MASK)]
    }

    /// Store a RAM byte at an offset from [`Region::Ram`].
    pub fn write_ram(&mut self, offset: u16, value: u8) {
        let written = self.ram.set(usize::from(offset & RAM_MASK), value);
        debug_assert!(written);
    }

    #[must_use]
    pub const fn ram(&self) -> &MemBlock {
        &self.ram
    }

    /// Fitted writable block for the state visitor.
    pub const fn ram_mut(&mut self) -> &mut MemBlock {
        &mut self.ram
    }
}
