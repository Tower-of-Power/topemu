// SPDX-License-Identifier: MPL-2.0
//! The cartridge board built around a 3853 (crate header quirk 7, plan
//! ticket CHF-CART1).
//!
//! Later cartridges replace the row of 3851 chips by one 3853 static memory
//! interface with ordinary memory behind it. The 3853 keeps the address
//! registers and tells the board which address each cycle uses; the board
//! decodes that address onto its ROM and, where fitted, its RAM. The one
//! layout with RAM found in documentation is 6 KiB of ROM from `0800` and
//! 2 KiB of RAM at `2800` to `2FFF` (`docs/research/channelf/hardware.md`,
//! "Cartridges").
//!
//! Choices and gaps:
//!
//! - The RAM starts filled with zero. Real static RAM powers up with
//!   arbitrary contents; a fixed fill keeps runs reproducible.
//! - Where ROM and RAM overlap, the ROM answers and the RAM is not written.
//! - The light of that board, switched by a write in the `3800` block, and
//!   the bank latch of the multi-cartridge are not modelled yet (plan ticket
//!   CHF-CART3).
//! - The interrupt pins of the 3853 are taken as unconnected to anything
//!   but the INT REQ line of the connector.

use alloc::{boxed::Box, vec};

use top_f8::{BusUse, Romc, Smi3853, SmiPins};

use crate::slot::Cartridge;

/// The address of the first ROM byte of every cartridge.
pub const ROM_BASE: u16 = 0x0800;
/// The first address of the RAM in the documented layout.
pub const RAM_BASE: u16 = 0x2800;
/// The length of the RAM in the documented layout.
pub const RAM_LEN: usize = 0x0800;

/// Nothing on the external interrupt pin, and the priority input asserted
/// so that the device can answer the acknowledge for its own timer.
const PINS: SmiPins = SmiPins {
    ext_int: false,
    priority_in: true,
};

/// A 3853 with ROM and optional RAM behind it.
pub struct SmiBoard {
    smi: Smi3853,
    rom: Box<[u8]>,
    ram_base: u16,
    ram: Box<[u8]>,
}

impl SmiBoard {
    /// A board with only ROM: `rom` holds the bytes from `0800` on. Bytes
    /// beyond address `FFFF` are never reached.
    #[must_use]
    pub fn rom_only(rom: Box<[u8]>) -> Self {
        Self::with_ram(rom, 0, 0)
    }

    /// A board with ROM from `0800` and `ram_len` bytes of RAM from
    /// `ram_base`.
    #[must_use]
    pub fn with_ram(rom: Box<[u8]>, ram_base: u16, ram_len: usize) -> Self {
        Self {
            smi: Smi3853::new(),
            rom,
            ram_base,
            ram: vec![0; ram_len].into_boxed_slice(),
        }
    }

    /// The 3853, for savestates and the debugger.
    #[must_use]
    pub const fn smi(&self) -> &Smi3853 {
        &self.smi
    }

    /// Savestate and debugger access.
    pub fn smi_mut(&mut self) -> &mut Smi3853 {
        &mut self.smi
    }

    /// The RAM contents, empty on a board without RAM.
    #[must_use]
    pub fn ram(&self) -> &[u8] {
        &self.ram
    }

    /// Savestate, battery and debugger access.
    pub fn ram_mut(&mut self) -> &mut [u8] {
        &mut self.ram
    }

    fn rom_offset(&self, address: u16) -> Option<usize> {
        let offset = usize::from(address.checked_sub(ROM_BASE)?);
        (offset < self.rom.len()).then_some(offset)
    }

    fn ram_offset(&self, address: u16) -> Option<usize> {
        if self.rom_offset(address).is_some() {
            return None;
        }
        let offset = usize::from(address.checked_sub(self.ram_base)?);
        (offset < self.ram.len()).then_some(offset)
    }

    /// The board's decode: the address is inside its ROM or its RAM.
    fn serves(&self, address: u16) -> bool {
        self.rom_offset(address).is_some() || self.ram_offset(address).is_some()
    }

    fn read(&self, address: u16) -> Option<u8> {
        if let Some(offset) = self.rom_offset(address) {
            Some(self.rom[offset])
        } else {
            self.ram_offset(address).map(|offset| self.ram[offset])
        }
    }
}

impl Cartridge for SmiBoard {
    fn drive(&self, romc: Romc) -> Option<u8> {
        match self.smi.bus_use(romc) {
            BusUse::MemoryRead(address) => self.read(address),
            _ => self.smi.drive(romc, PINS, |address| self.serves(address)),
        }
    }

    fn commit(&mut self, romc: Romc, phi: u8, data: u8) {
        // The address is read before the device ends the cycle, which moves
        // its registers on.
        if let BusUse::MemoryWrite(address) = self.smi.bus_use(romc)
            && let Some(offset) = self.ram_offset(address)
        {
            self.ram[offset] = data;
        }
        self.smi.commit(romc, phi, data, PINS);
    }

    fn int_req(&self) -> bool {
        self.smi.int_req()
    }
}
