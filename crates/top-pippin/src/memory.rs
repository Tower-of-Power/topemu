// SPDX-License-Identifier: MPL-2.0
//! RAM, frame buffer, ROM and host bridge behind the processor bus (crate
//! header, notes 1 and 2).

use alloc::boxed::Box;

use top_ppc::{Access, Bus, BusFault, Size};
use top_state::{MemBlock, MemClass, MemId};

use crate::bridge::HostBridge;
use crate::map::{BANKS, FRAME_BUFFER_BYTES, ROM_BYTES, Region, decode};
use crate::model::{BANK_MIB, MIB};

/// Why a [`Memory`] could not be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MemoryError {
    /// The ROM image is not 4 MiB long.
    RomSize,
    /// The first bank is absent, or a bank has a size that does not exist.
    RamSize,
}

/// Savestate identities of the two memories, assigned by integration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryIds {
    pub ram: MemId,
    pub frame_buffer: MemId,
}

/// RAM, frame buffer, ROM and host bridge of one machine.
pub struct Memory {
    /// The installed banks one after the other.
    ram: MemBlock,
    banks: [u32; BANKS],
    frame_buffer: MemBlock,
    rom: Box<[u8]>,
    /// The host bridge, which says where the I/O controller answers.
    pub bridge: HostBridge,
    /// Accesses that selected no modelled unit, and writes to ROM.
    pub unanswered: u64,
}

impl Memory {
    /// Build the memory of a machine whose banks hold `banks` bytes.
    ///
    /// # Errors
    /// [`MemoryError`] when a size is not one the board can have.
    pub fn new(ids: MemoryIds, banks: [u32; BANKS], rom: Box<[u8]>) -> Result<Self, MemoryError> {
        if rom.len() != ROM_BYTES {
            return Err(MemoryError::RomSize);
        }
        let exists =
            |&bytes: &u32| BANK_MIB.contains(&(bytes as usize / MIB)) && bytes as usize % MIB == 0;
        if banks[0] == 0 || !banks.iter().all(|bytes| *bytes == 0 || exists(bytes)) {
            return Err(MemoryError::RamSize);
        }
        let ram_bytes = banks.iter().sum::<u32>() as usize;
        Ok(Self {
            ram: MemBlock::new(ids.ram, MemClass::Volatile, ram_bytes),
            banks,
            frame_buffer: MemBlock::new(ids.frame_buffer, MemClass::Volatile, FRAME_BUFFER_BYTES),
            rom,
            bridge: HostBridge::new(),
            unanswered: 0,
        })
    }

    /// The image in the socket, for a power cycle.
    #[must_use]
    pub fn rom(&self) -> &[u8] {
        &self.rom
    }

    /// The RAM block, for savestates.
    #[must_use]
    pub const fn ram(&self) -> &MemBlock {
        &self.ram
    }

    /// The RAM block, for savestate loading.
    pub const fn ram_mut(&mut self) -> &mut MemBlock {
        &mut self.ram
    }

    /// The frame buffer, for savestates and for video scan-out.
    #[must_use]
    pub const fn frame_buffer(&self) -> &MemBlock {
        &self.frame_buffer
    }

    /// The frame buffer, for savestate loading.
    pub const fn frame_buffer_mut(&mut self) -> &mut MemBlock {
        &mut self.frame_buffer
    }

    /// The region that holds all of an access. The banks are adjacent in the
    /// block and not in the address space, so an access must not run from
    /// one into the next.
    #[must_use]
    pub fn region(&self, address: u32, size: Size) -> Region {
        let len = size.bytes();
        let io_base = self.bridge.io_base();
        let decode = |address| decode(address, &self.banks, io_base);
        let region = decode(address);
        match region {
            Region::Ram(offset)
                if decode(address.wrapping_add(len - 1)) != Region::Ram(offset + len - 1) =>
            {
                Region::BankHole
            }
            region => region,
        }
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
    fn read(&mut self, address: u32, size: Size, access: Access) -> Result<u64, BusFault> {
        let len = size.bytes() as usize;
        let value = match self.region(address, size) {
            Region::Ram(offset) => read_be(self.ram.bytes(), offset as usize, len),
            Region::FrameBuffer(offset) => read_be(self.frame_buffer.bytes(), offset as usize, len),
            Region::Rom(offset) => read_be(&self.rom, offset as usize, len),
            Region::BankHole | Region::Unknown if access != Access::Fetch => {
                self.unanswered += 1;
                return Ok(u64::MAX >> (64 - 8 * len));
            }
            Region::Device(unit, offset) => self.bridge.read(unit, offset, size),
            Region::BankHole | Region::Unknown => None,
        };
        if value.is_none() {
            self.unanswered += 1;
        }
        value.ok_or(BusFault)
    }

    fn write(&mut self, address: u32, size: Size, value: u64) -> Result<(), BusFault> {
        let all = value.to_be_bytes();
        let bytes = &all[8 - size.bytes() as usize..];
        let done = match self.region(address, size) {
            Region::Ram(offset) => self.ram.write(offset as usize, bytes),
            Region::FrameBuffer(offset) => self.frame_buffer.write(offset as usize, bytes),
            Region::BankHole | Region::Unknown | Region::Rom(_) => {
                self.unanswered += 1;
                return Ok(());
            }
            Region::Device(unit, offset) => self.bridge.write(unit, offset, size, value),
        };
        if done {
            return Ok(());
        }
        self.unanswered += 1;
        Err(BusFault)
    }
}
