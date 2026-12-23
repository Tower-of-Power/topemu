// SPDX-License-Identifier: MPL-2.0
//! RAM and ROM behind the processor bus (crate header, notes 1 and 2).

use alloc::boxed::Box;

use top_ppc::{Access, Bus, BusFault, Size};
use top_state::{MemBlock, MemClass, MemId};

use crate::map::{ROM_BYTES, Region, decode};
use crate::model::RAM_LIMIT;

/// Why a [`Memory`] could not be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MemoryError {
    /// The ROM image is not 4 MiB long.
    RomSize,
    /// The RAM size is zero or above the chipset limit.
    RamSize,
}

/// RAM and ROM of one machine.
pub struct Memory {
    ram: MemBlock,
    rom: Box<[u8]>,
    /// Accesses that selected no modelled unit, and writes to ROM.
    pub unanswered: u64,
}

impl Memory {
    /// Build the memory of a machine. `ram_id` is the savestate identity of
    /// the RAM block, assigned by integration.
    ///
    /// # Errors
    /// [`MemoryError`] when a size is not one the board can have.
    pub fn new(ram_id: MemId, ram_bytes: usize, rom: Box<[u8]>) -> Result<Self, MemoryError> {
        if rom.len() != ROM_BYTES {
            return Err(MemoryError::RomSize);
        }
        if ram_bytes == 0 || ram_bytes > RAM_LIMIT {
            return Err(MemoryError::RamSize);
        }
        Ok(Self {
            ram: MemBlock::new(ram_id, MemClass::Volatile, ram_bytes),
            rom,
            unanswered: 0,
        })
    }

    /// The RAM block, for savestates and for video scan-out.
    #[must_use]
    pub const fn ram(&self) -> &MemBlock {
        &self.ram
    }

    /// The RAM block, for savestate loading.
    pub const fn ram_mut(&mut self) -> &mut MemBlock {
        &mut self.ram
    }

    fn region(&self, address: u32) -> Region {
        // The RAM size is at most 32 MiB, so it fits 32 bits.
        decode(address, self.ram.len() as u32)
    }
}

/// Read `len` big-endian bytes at `at`, or `None` outside `bytes`.
fn read_be(bytes: &[u8], at: usize, len: usize) -> Option<u64> {
    let end = at.checked_add(len)?;
    let field = bytes.get(at..end)?;
    Some(
        field
            .iter()
            .fold(0, |value, &byte| (value << 8) | u64::from(byte)),
    )
}

impl Bus for Memory {
    fn read(&mut self, address: u32, size: Size, _access: Access) -> Result<u64, BusFault> {
        let len = size.bytes() as usize;
        let value = match self.region(address) {
            Region::Ram(offset) => read_be(self.ram.bytes(), offset as usize, len),
            Region::Rom(offset) => read_be(&self.rom, offset as usize, len),
            Region::Unknown => None,
        };
        if value.is_none() {
            self.unanswered += 1;
        }
        value.ok_or(BusFault)
    }

    fn write(&mut self, address: u32, size: Size, value: u64) -> Result<(), BusFault> {
        let len = size.bytes() as usize;
        match self.region(address) {
            Region::Ram(offset) => {
                let bytes = value.to_be_bytes();
                if self.ram.write(offset as usize, &bytes[8 - len..]) {
                    return Ok(());
                }
            }
            Region::Rom(_) => {
                self.unanswered += 1;
                return Ok(());
            }
            Region::Unknown => {}
        }
        self.unanswered += 1;
        Err(BusFault)
    }
}
