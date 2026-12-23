// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 cartridge mapping. The slot contract and evidence are in
//! `top-core/src/a7800/cart/mod.rs` (S-A78-CART). The console supplies the
//! bus master and calls writes only when the bus strobe takes effect.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod absolute;
mod activision;
mod bankset;
mod flat;
mod ram;
mod souper;
mod supergame;

use alloc::boxed::Box;

pub use bankset::BankSet;
pub use ram::RamDecode;

const BANK: usize = 0x4000;

/// The master driving the cartridge address bus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BusMaster {
    Sally,
    Maria,
}

/// SuperGame low-window wiring relevant to the ROM and RAM latches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LowRom {
    Unclaimed,
    Extra,
    Penultimate,
    LatchSelectedRam,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scheme {
    Flat,
    SuperGame(LowRom),
    Absolute,
    Activision,
    BankSet(BankSet),
    Souper,
}

/// Saved mapper latches in wire order: ROM bank, EXRAM/X2 page, Souper
/// character A and B, Souper mode, and Souper EXRAM pages A and B.
pub type Latches = [u8; 7];

/// Current fully mapped 16 KiB windows of a linear or SuperGame ROM.
/// Reacquire after a mapper write or latch restore. The slot must apply
/// its other devices' read priority before using the ROM projection.
#[derive(Clone, Copy)]
pub struct SallyRomWindows([usize; 4]);

/// Passive ROM and its mapper latches. RAM storage and external device priority are
/// supplied by the slot.
pub struct Rom {
    bytes: Box<[u8]>,
    scheme: Scheme,
    bank: u8,
    ram_page: u8,
    souper: souper::Registers,
}

impl Rom {
    /// Construct a mapper with its cold latch. An empty flat image denotes
    /// an empty slot.
    #[must_use]
    pub fn new(scheme: Scheme, bytes: &[u8]) -> Option<Self> {
        let valid = match scheme {
            Scheme::Flat => bytes.is_empty() || (0x2000..=0xc000).contains(&bytes.len()),
            Scheme::SuperGame(low) => supergame::valid_len(low, bytes.len()),
            Scheme::Absolute => bytes.len() == 0x1_0000,
            Scheme::Activision => bytes.len() == 0x2_0000,
            Scheme::BankSet(map) => bankset::valid_len(map, bytes.len()),
            Scheme::Souper => bytes.len() == souper::BANKS * BANK,
        };
        valid.then(|| Self {
            bytes: Box::from(bytes),
            scheme,
            bank: 0,
            ram_page: 0,
            souper: souper::Registers::default(),
        })
    }

    /// Header-stripped physical payload in mapper order.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The payload bank number currently selected by the latch.
    #[must_use]
    pub const fn selected_bank(&self) -> Option<u8> {
        match self.scheme {
            Scheme::Flat | Scheme::BankSet(BankSet::Linear) => None,
            _ => Some(self.bank),
        }
    }

    #[must_use]
    pub fn rom_offset(&self, master: BusMaster, address: u16) -> Option<usize> {
        let len = self.bytes.len();
        match self.scheme {
            Scheme::Flat => flat::offset(master, address, len),
            Scheme::SuperGame(low) => supergame::offset(master, address, self.bank, low, len),
            Scheme::Absolute => absolute::offset(master, address, self.bank),
            Scheme::Activision => activision::offset(master, address, self.bank),
            Scheme::BankSet(map) => bankset::offset(map, master, address, self.bank, len),
            Scheme::Souper => self.souper.rom_offset(master, address, self.bank),
        }
    }

    #[must_use]
    pub fn read(&self, master: BusMaster, address: u16) -> Option<u8> {
        self.bytes.get(self.rom_offset(master, address)?).copied()
    }

    /// Resolve whole linear windows once for a burst of Sally reads.
    #[must_use]
    pub fn sally_rom_windows(&self) -> Option<SallyRomWindows> {
        if !matches!(self.scheme, Scheme::Flat | Scheme::SuperGame(_)) {
            return None;
        }
        Some(SallyRomWindows(core::array::from_fn(|i| {
            let start = u16::try_from(i).unwrap_or_default() << 14;
            self.rom_offset(BusMaster::Sally, start)
                .filter(|&offset| offset + BANK <= self.bytes.len())
                .unwrap_or(usize::MAX)
        })))
    }

    /// Read from a whole window resolved by [`Self::sally_rom_windows`].
    /// Partial and unclaimed windows return `None` for the regular lookup.
    #[must_use]
    #[inline]
    pub fn read_sally_window(&self, windows: &SallyRomWindows, address: u16) -> Option<u8> {
        let address = usize::from(address);
        let base = windows.0[address >> 14];
        if base == usize::MAX {
            return None;
        }
        self.bytes.get(base + (address & (BANK - 1))).copied()
    }

    /// Apply a granted SALLY write.
    pub fn write(&mut self, address: u16, data: u8) {
        let bank = match self.scheme {
            Scheme::Flat | Scheme::BankSet(BankSet::Linear) => None,
            Scheme::SuperGame(low) => supergame::select(address, data, low, self.bytes.len()),
            Scheme::Absolute => absolute::select(address, data),
            Scheme::Activision => activision::select(address),
            Scheme::BankSet(BankSet::SuperGame(low)) => {
                supergame::select(address, data, low, self.bytes.len() / 2)
            }
            Scheme::Souper => {
                self.souper.write(address, data);
                (address == 0x8000).then_some(data & 0x1f)
            }
        };
        if let Some(bank) = bank {
            self.bank = bank;
            if has_ram_latch(self.scheme) {
                self.ram_page = data >> 5 & 1;
            }
        }
    }

    /// Cartridge RAM selected by a read from either master.
    #[must_use]
    pub fn ram_read_offset(
        &self,
        decode: RamDecode,
        master: BusMaster,
        address: u16,
    ) -> Option<usize> {
        match decode {
            RamDecode::MasterSelected => bankset::ram_read_offset(master, address),
            RamDecode::LatchSelected => RamDecode::Full
                .offset(address)
                .map(|offset| usize::from(self.ram_page) * BANK + offset),
            RamDecode::SouperPaged => self.souper.ram_offset(master, address),
            _ => decode.offset(address),
        }
    }

    /// Cartridge RAM selected by a granted SALLY write.
    #[must_use]
    pub fn ram_write_offset(&self, decode: RamDecode, address: u16) -> Option<usize> {
        if decode == RamDecode::MasterSelected {
            bankset::ram_write_offset(address)
        } else {
            self.ram_read_offset(decode, BusMaster::Sally, address)
        }
    }

    #[must_use]
    pub const fn latches(&self) -> Latches {
        let [a, b] = self.souper.characters;
        let [page_a, page_b] = self.souper.pages;
        [
            self.bank,
            self.ram_page,
            a,
            b,
            self.souper.mode,
            page_a,
            page_b,
        ]
    }

    /// Restore mapper state after checking all latches against the fitted board.
    #[must_use]
    pub fn restore_latches(&mut self, latches: Latches) -> bool {
        if !valid_latches(self.scheme, self.bytes.len(), latches) {
            return false;
        }
        let [bank, ram_page, a, b, mode, page_a, page_b] = latches;
        self.bank = bank;
        self.ram_page = ram_page;
        self.souper = souper::Registers {
            characters: [a, b],
            mode,
            pages: [page_a, page_b],
        };
        true
    }
}

const fn has_ram_latch(scheme: Scheme) -> bool {
    matches!(
        scheme,
        Scheme::SuperGame(LowRom::LatchSelectedRam)
            | Scheme::BankSet(BankSet::SuperGame(LowRom::LatchSelectedRam))
    )
}

/// Check the latches against immutable mapper geometry.
#[must_use]
pub fn valid_latches(scheme: Scheme, len: usize, latches: Latches) -> bool {
    let [bank, ram_page, a, b, mode, page_a, page_b] = latches;
    let valid_bank = match scheme {
        Scheme::Flat | Scheme::BankSet(BankSet::Linear) => bank == 0,
        Scheme::SuperGame(_) => usize::from(bank) < len / BANK,
        Scheme::BankSet(BankSet::SuperGame(_)) => usize::from(bank) < len / 2 / BANK,
        Scheme::Absolute => bank < 2,
        Scheme::Activision => bank < 8,
        Scheme::Souper => usize::from(bank) < souper::BANKS,
    };
    valid_bank
        && (ram_page == 0 || (has_ram_latch(scheme) && ram_page == 1))
        && if scheme == Scheme::Souper {
            page_a < 8 && page_b < 8
        } else {
            [a, b, mode, page_a, page_b] == [0; 5]
        }
}
