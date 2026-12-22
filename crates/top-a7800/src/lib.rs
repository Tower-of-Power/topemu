// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 cartridge mapping. The slot contract and evidence are in
//! `top-core/src/a7800/cart/mod.rs` (S-A78-CART). The console supplies the
//! bus master and calls writes only when the bus strobe takes effect.

#![no_std]

extern crate alloc;

mod absolute;
mod activision;
mod flat;
mod ram;
mod supergame;

use alloc::boxed::Box;

pub use ram::RamDecode;

const BANK: usize = 0x4000;

/// The master driving the cartridge address bus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BusMaster {
    Sally,
    Maria,
}

/// ROM selected in SuperGame's low window when RAM or an external device
/// does not claim it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LowRom {
    Unclaimed,
    Extra,
    Penultimate,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scheme {
    Flat,
    SuperGame(LowRom),
    Absolute,
    Activision,
}

/// Passive ROM and its bank latch. RAM and external device priority are
/// supplied by the slot.
pub struct Rom {
    bytes: Box<[u8]>,
    scheme: Scheme,
    bank: u8,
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
        };
        valid.then(|| Self {
            bytes: Box::from(bytes),
            scheme,
            bank: 0,
        })
    }

    /// The payload bank number currently selected by the latch.
    #[must_use]
    pub const fn selected_bank(&self) -> Option<u8> {
        match self.scheme {
            Scheme::Flat => None,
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
        }
    }

    #[must_use]
    pub fn read(&self, master: BusMaster, address: u16) -> Option<u8> {
        self.bytes.get(self.rom_offset(master, address)?).copied()
    }

    /// Apply a granted SALLY write.
    pub fn write(&mut self, address: u16, data: u8) {
        let bank = match self.scheme {
            Scheme::Flat => None,
            Scheme::SuperGame(low) => supergame::select(address, data, low, self.bytes.len()),
            Scheme::Absolute => absolute::select(address, data),
            Scheme::Activision => activision::select(address),
        };
        if let Some(bank) = bank {
            self.bank = bank;
        }
    }

    /// Validate a saved bank before restoring it.
    #[must_use]
    pub fn valid_bank(&self, bank: u8) -> bool {
        valid_bank(self.scheme, self.bytes.len(), bank)
    }

    /// Restore a latch from a validated continuation.
    #[must_use]
    pub fn restore_bank(&mut self, bank: u8) -> bool {
        if !self.valid_bank(bank) {
            return false;
        }
        self.bank = bank;
        true
    }
}

/// Check the latch against immutable mapper geometry.
#[must_use]
pub const fn valid_bank(scheme: Scheme, len: usize, bank: u8) -> bool {
    match scheme {
        Scheme::Flat => bank == 0,
        Scheme::SuperGame(_) => (bank as usize) < len / BANK,
        Scheme::Absolute => bank < 2,
        Scheme::Activision => bank < 8,
    }
}
