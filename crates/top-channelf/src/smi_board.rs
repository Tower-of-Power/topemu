// SPDX-License-Identifier: MPL-2.0
//! The cartridge boards built around a 3853 (crate header quirk 7, plan
//! tickets CHF-CART1 and CHF-CART3).
//!
//! Later cartridges replace the row of 3851 chips by one 3853 static memory
//! interface with ordinary memory behind it. The 3853 keeps the address
//! registers and tells the board which address each cycle uses; the board
//! decodes that address onto its ROM and, where fitted, its RAM.
//!
//! ```text
//! Board              ROM                    RAM         Write-only
//! ROM only           0800 up                -           -
//! ROM and RAM        0800 up                2800-2FFF   3800 light off, 8000 light on
//! multi-cartridge    0800-27FF, one bank    2800-2FFF   3000-3FFF bank latch
//! ```
//!
//! The bank latch takes bits 4 to 0 as the 8 KiB bank and bit 5 as an extra
//! 4 KiB; both are 0 at power-on \[1]. The two light addresses are from one
//! emulator \[2], where the documentation only says that a write in the
//! `3800` block changes the light (single-source, U-4101).
//!
//! Choices and gaps:
//!
//! - The RAM starts filled with zero. Real static RAM powers up with
//!   arbitrary contents; a fixed fill keeps runs reproducible.
//! - Where ROM and RAM overlap, the ROM answers and the RAM is not written.
//! - The interrupt pins of the 3853 are taken as unconnected to anything
//!   but the INT REQ line of the connector.
//!
//! References, read for behaviour only:
//!
//! 1. MAME at commit `43299ee947b34307404b8c726a19cefd1357d1ad`,
//!    `src/devices/bus/chanf/rom.cpp` (bank arithmetic) and
//!    `src/mame/fairchild/channelf.cpp` (addresses).
//! 2. `BizHawk` at commit `b477505714cbfb0656f2022e3c904c007dbe2ab1`,
//!    `src/BizHawk.Emulation.Cores/Consoles/Fairchild/ChannelF/Cart/MapperSCHACH.cs:32`.

use alloc::boxed::Box;

use top_f8::{BusUse, Romc, Smi3853, SmiPins};
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};

use crate::slot::Cartridge;

/// The address of the first ROM byte of every cartridge.
pub const ROM_BASE: u16 = 0x0800;
/// The first address of the RAM in the documented layout.
pub const RAM_BASE: u16 = 0x2800;
/// The length of the RAM in the documented layout.
pub const RAM_LEN: usize = 0x0800;

/// Bytes of ROM a multi-cartridge shows at a time.
const BANK_WINDOW: usize = 0x2000;
const LIGHT_OFF: u16 = 0x3800;
const LIGHT_ON: u16 = 0x8000;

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
    ram: Option<MemBlock>,
    banked: bool,
    latches: BoardLatches,
}

/// The latches on the board outside the 3853.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct BoardLatches {
    /// The bank latch of a multi-cartridge.
    #[id(1)]
    pub bank: u8,
    /// The light is on.
    #[id(2)]
    pub light: bool,
}

/// The latch a cartridge board has.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum LatchKind {
    None,
    Light,
    Bank,
}

impl BoardLatches {
    /// Bank 0, light off.
    pub const POWER_ON: Self = Self {
        bank: 0,
        light: false,
    };

    /// # Errors
    /// Rejects a latch the board does not have.
    pub const fn validate(&self, kind: LatchKind) -> Result<(), StateError> {
        let bank = matches!(kind, LatchKind::Bank) || self.bank == 0;
        let light = matches!(kind, LatchKind::Light) || !self.light;
        if bank && light {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

impl SmiBoard {
    /// A board with only ROM: `rom` holds the bytes from `0800` on. Bytes
    /// beyond address `FFFF` are never reached.
    #[must_use]
    pub fn rom_only(rom: Box<[u8]>) -> Self {
        Self {
            smi: Smi3853::new(),
            rom,
            ram_base: 0,
            ram: None,
            banked: false,
            latches: BoardLatches::POWER_ON,
        }
    }

    /// A board with ROM from `0800` and `ram_len` bytes of RAM from
    /// `ram_base`. `ram` names the RAM block.
    #[must_use]
    pub fn with_ram(rom: Box<[u8]>, ram_base: u16, ram_len: usize, ram: MemId) -> Self {
        Self {
            ram_base,
            ram: (ram_len > 0).then(|| MemBlock::new(ram, MemClass::Volatile, ram_len)),
            ..Self::rom_only(rom)
        }
    }

    /// The multi-cartridge: a banked ROM and the documented RAM.
    #[must_use]
    pub fn multi(rom: Box<[u8]>, ram: MemId) -> Self {
        Self {
            banked: true,
            ..Self::with_ram(rom, RAM_BASE, RAM_LEN, ram)
        }
    }

    #[must_use]
    pub const fn latches(&self) -> &BoardLatches {
        &self.latches
    }

    /// Savestate and debugger access.
    pub fn latches_mut(&mut self) -> &mut BoardLatches {
        &mut self.latches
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

    /// The RAM, if the board has any.
    #[must_use]
    pub const fn ram(&self) -> Option<&MemBlock> {
        self.ram.as_ref()
    }

    /// Savestate and debugger access.
    pub fn ram_mut(&mut self) -> Option<&mut MemBlock> {
        self.ram.as_mut()
    }

    /// Which of the latches this board can change.
    #[must_use]
    pub const fn latch_kind(&self) -> LatchKind {
        if self.banked {
            LatchKind::Bank
        } else {
            LatchKind::Light
        }
    }

    fn rom_offset(&self, address: u16) -> Option<usize> {
        let mut offset = usize::from(address.checked_sub(ROM_BASE)?);
        if self.banked {
            if offset >= BANK_WINDOW {
                return None;
            }
            let bank = usize::from(self.latches.bank);
            offset += (bank & 0x1f) * BANK_WINDOW + ((bank >> 5) & 1) * (BANK_WINDOW / 2);
        }
        (offset < self.rom.len()).then_some(offset)
    }

    /// Start of the RAM window on the bus.
    #[must_use]
    pub const fn ram_base(&self) -> u16 {
        self.ram_base
    }

    /// Physical byte of writable RAM decoded at this bus address.
    #[must_use]
    pub fn ram_offset(&self, address: u16) -> Option<usize> {
        if self.rom_offset(address).is_some() {
            return None;
        }
        let offset = usize::from(address.checked_sub(self.ram_base)?);
        self.ram
            .as_ref()
            .is_some_and(|ram| offset < ram.len())
            .then_some(offset)
    }

    /// The board's decode: the address is inside its ROM or its RAM.
    fn serves(&self, address: u16) -> bool {
        self.rom_offset(address).is_some() || self.ram_offset(address).is_some()
    }

    /// Read the current ROM bank or RAM without moving the address registers.
    #[must_use]
    pub fn read(&self, address: u16) -> Option<u8> {
        if let Some(offset) = self.rom_offset(address) {
            Some(self.rom[offset])
        } else {
            self.ram.as_ref()?.get(self.ram_offset(address)?)
        }
    }
}

impl SmiBoard {
    fn write(&mut self, address: u16, data: u8) {
        if let Some(offset) = self.ram_offset(address) {
            let stored = self.ram.as_mut().is_some_and(|ram| ram.set(offset, data));
            debug_assert!(stored, "the decode keeps the offset in range");
        } else if self.banked {
            if address >> 12 == 3 {
                self.latches.bank = data;
            }
        } else if address == LIGHT_OFF {
            self.latches.light = false;
        } else if address == LIGHT_ON {
            self.latches.light = true;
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
        if let BusUse::MemoryWrite(address) = self.smi.bus_use(romc) {
            self.write(address, data);
        }
        self.smi.commit(romc, phi, data, PINS);
    }

    fn int_req(&self) -> bool {
        self.smi.int_req(PINS.priority_in)
    }
}
