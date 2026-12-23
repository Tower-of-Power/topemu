// SPDX-License-Identifier: MPL-2.0
//! BankSet gives SALLY the first half of the payload and MARIA the second.
//! Each half has its own fixed ROM and shares the bank-number latch.
//! See S-A78-CART note 5 for the HALT wiring and EXRAM/M2 evidence.

use super::{BANK, BusMaster, LowRom, flat, supergame};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BankSet {
    Linear,
    SuperGame(LowRom),
}

pub(super) const fn valid_len(map: BankSet, len: usize) -> bool {
    match map {
        BankSet::Linear => matches!(len, 0x1_0000 | 0x1_8000 | 0x1_a000),
        BankSet::SuperGame(low) => {
            let banks = supergame::main_banks(low, len / 2);
            len % 2 == 0 && matches!(banks, 8 | 16) && supergame::valid_len(low, len / 2)
        }
    }
}

pub(super) fn offset(
    map: BankSet,
    master: BusMaster,
    address: u16,
    bank: u8,
    len: usize,
) -> Option<usize> {
    let half = len / 2;
    let offset = match map {
        BankSet::Linear => flat::offset(master, address, half),
        BankSet::SuperGame(low) => supergame::offset(master, address, bank, low, half),
    }?;
    Some(offset + side(master) * half)
}

pub(super) const fn side(master: BusMaster) -> usize {
    match master {
        BusMaster::Sally => 0,
        BusMaster::Maria => 1,
    }
}

pub(super) fn ram_read_offset(master: BusMaster, address: u16) -> Option<usize> {
    (0x4000..=0x7fff)
        .contains(&address)
        .then(|| side(master) * BANK + usize::from(address - 0x4000))
}

pub(super) fn ram_write_offset(address: u16) -> Option<usize> {
    match address {
        0x4000..=0x7fff => Some(usize::from(address - 0x4000)),
        0xc000..=0xffff => Some(BANK + usize::from(address - 0xc000)),
        _ => None,
    }
}
