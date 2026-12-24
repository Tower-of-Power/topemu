// SPDX-License-Identifier: MPL-2.0
//! Address decode and interrupt levels of the Virtual Boy board.
//!
//! # Register / port map
//!
//! The address bus has 27 lines: address bits 31..27 are ignored, and bits
//! 26..24 select a region \[1].
//!
//! | Range | Region | Repeat inside the region |
//! |---|---|---|
//! | `0x0000_0000–0x00FF_FFFF` | VIP | every `0x8_0000` |
//! | `0x0100_0000–0x01FF_FFFF` | VSU | every `0x800` |
//! | `0x0200_0000–0x02FF_FFFF` | board registers | every `0x40` |
//! | `0x0300_0000–0x03FF_FFFF` | unmapped: reads zero, writes ignored | — |
//! | `0x0400_0000–0x04FF_FFFF` | game pak expansion | pak-defined |
//! | `0x0500_0000–0x05FF_FFFF` | work RAM, 64 KiB | every `0x1_0000` |
//! | `0x0600_0000–0x06FF_FFFF` | game pak RAM | every RAM size |
//! | `0x0700_0000–0x07FF_FFFF` | game pak ROM | every ROM size |
//!
//! Board registers are one byte, four bytes apart, and answer any access
//! width:
//!
//! | Offset | Name | Unit |
//! |---|---|---|
//! | `0x00` | CCR | link |
//! | `0x04` | CCSR | link |
//! | `0x08` | CDTR | link |
//! | `0x0C` | CDRR | link |
//! | `0x10` | SDLR | game pad |
//! | `0x14` | SDHR | game pad |
//! | `0x18` | TLR | timer |
//! | `0x1C` | THR | timer |
//! | `0x20` | TCR | timer |
//! | `0x24` | WCR | wait control |
//! | `0x28` | SCR | game pad |
//!
//! # Behaviour and quirks
//!
//! 1. **Interrupt levels** \[1]: game pad 0, timer 1, game pak
//!    2, link 3, VIP 4. The highest level wins. The handler of level `n`
//!    is `0xFFFF_FE00 + 0x10·n` and its exception code is
//!    `0xFE00 + 0x10·n`.
//! 2. **Wait control.** WCR bit 0 (ROM1W) and bit 1 (EXP1W) select one
//!    wait when set and two when clear, for ROM and for the expansion
//!    area, and the unused bits read as set. The machine decides what they
//!    cost: nothing in this revision (U-4121).
//!
//! # References
//!
//! 1. Guy Perfect, *Virtual Boy Sacred Tech Scroll*, sections "Memory map"
//!    and "CPU", read on 2026-12-23.

/// Bytes of work RAM.
pub const WORK_RAM_BYTES: usize = 0x1_0000;
/// The address lines that exist.
pub const ADDRESS_MASK: u32 = 0x07ff_ffff;
/// Where the processor starts after reset.
pub const RESET_PC: u32 = 0xffff_fff0;

/// A region of the address space.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Region {
    Vip = 0,
    Vsu = 1,
    Hardware = 2,
    Unmapped = 3,
    Expansion = 4,
    WorkRam = 5,
    PakRam = 6,
    PakRom = 7,
}

/// The region an address selects and the offset inside it (24 bits).
#[must_use]
pub const fn decode(address: u32) -> (Region, u32) {
    let region = match (address >> 24) & 7 {
        0 => Region::Vip,
        1 => Region::Vsu,
        2 => Region::Hardware,
        3 => Region::Unmapped,
        4 => Region::Expansion,
        5 => Region::WorkRam,
        6 => Region::PakRam,
        _ => Region::PakRom,
    };
    (region, address & 0x00ff_ffff)
}

/// A board register.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum HardwareRegister {
    Ccr = 0,
    Ccsr = 1,
    Cdtr = 2,
    Cdrr = 3,
    Sdlr = 4,
    Sdhr = 5,
    Tlr = 6,
    Thr = 7,
    Tcr = 8,
    Wcr = 9,
    Scr = 10,
}

/// The board register at an offset inside the hardware region, or `None`
/// for the five unused slots of the block.
#[must_use]
pub const fn hardware_register(offset: u32) -> Option<HardwareRegister> {
    Some(match (offset >> 2) & 15 {
        0 => HardwareRegister::Ccr,
        1 => HardwareRegister::Ccsr,
        2 => HardwareRegister::Cdtr,
        3 => HardwareRegister::Cdrr,
        4 => HardwareRegister::Sdlr,
        5 => HardwareRegister::Sdhr,
        6 => HardwareRegister::Tlr,
        7 => HardwareRegister::Thr,
        8 => HardwareRegister::Tcr,
        9 => HardwareRegister::Wcr,
        10 => HardwareRegister::Scr,
        _ => return None,
    })
}

/// An interrupt source, numbered by its level (behaviour 1).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
#[repr(u8)]
pub enum Interrupt {
    Pad = 0,
    Timer = 1,
    Pak = 2,
    Link = 3,
    Vip = 4,
}

impl Interrupt {
    /// The level presented to the processor, 0..4.
    #[must_use]
    pub const fn level(self) -> u8 {
        self as u8
    }

    /// The exception code the processor records.
    #[must_use]
    pub const fn code(self) -> u16 {
        0xfe00 + 0x10 * self as u16
    }

    /// The handler address.
    #[must_use]
    pub const fn handler(self) -> u32 {
        0xffff_0000 | self.code() as u32
    }
}

/// The request lines of the five sources.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Requests {
    /// One bit per source, bit `n` for level `n`.
    pub lines: u8,
}

impl Requests {
    /// Set or clear the line of one source.
    pub fn set(&mut self, source: Interrupt, asserted: bool) {
        let mask = 1 << source.level();
        self.lines = if asserted {
            self.lines | mask
        } else {
            self.lines & !mask
        };
    }

    /// The highest requesting source.
    #[must_use]
    pub const fn highest(self) -> Option<Interrupt> {
        if self.lines & 0x10 != 0 {
            Some(Interrupt::Vip)
        } else if self.lines & 0x08 != 0 {
            Some(Interrupt::Link)
        } else if self.lines & 0x04 != 0 {
            Some(Interrupt::Pak)
        } else if self.lines & 0x02 != 0 {
            Some(Interrupt::Timer)
        } else if self.lines & 0x01 != 0 {
            Some(Interrupt::Pad)
        } else {
            None
        }
    }
}

/// WCR: the wait settings of the ROM and expansion areas (behaviour 2).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WaitControl {
    /// Bit 0 ROM1W, bit 1 EXP1W.
    pub bits: u8,
}

top_state::pod_struct!(WaitControl {
    1 => bits: u8 => 0..4,
});

impl WaitControl {
    /// WCR as it reads: the six unused bits are set.
    #[must_use]
    pub const fn read(self) -> u8 {
        self.bits | 0xfc
    }

    /// Waits of a game pak ROM access.
    #[must_use]
    pub const fn rom_waits(self) -> u8 {
        if self.bits & 1 != 0 { 1 } else { 2 }
    }

    /// Waits of an expansion area access.
    #[must_use]
    pub const fn expansion_waits(self) -> u8 {
        if self.bits & 2 != 0 { 1 } else { 2 }
    }
}
