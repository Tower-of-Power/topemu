// SPDX-License-Identifier: MPL-2.0
//! Physical storage behind a bus address, for guest diagnostics. Resolution
//! follows the board map, including fitted overlays and aliases.

use top_cart::a7800::mapper::BusMaster;

use crate::{
    board::Bus,
    decode::{Decode, Target},
};

/// Physical volatile byte after mirrors and cartridge page selection.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum GuestRam {
    Board(u16),
    Riot(u16),
    Cartridge(usize),
}

impl Bus {
    pub fn guest_cart_overlay(&self, address: u16, read: bool) -> (bool, bool) {
        let hsc = self.control.maria()
            && self.hsc.is_some()
            && matches!(address, 0x1000..=0x17ff | 0x3000..=0x3fff);
        let pokey = if read {
            self.sound.read(address).is_some()
        } else {
            self.sound.selects_write(address)
        };
        (hsc, pokey)
    }

    pub fn guest_storage(
        &self,
        decode: Decode,
        master: BusMaster,
        read: bool,
    ) -> (Option<GuestRam>, bool) {
        match decode.target {
            Target::Sram => (Some(GuestRam::Board(decode.address)), true),
            Target::Riot if decode.address & 0x200 == 0 => {
                (Some(GuestRam::Riot(decode.address & 0x7f)), true)
            }
            Target::Bios => (None, self.guest_bios_contains(decode.address)),
            Target::Cart => {
                let (hsc, pokey) = self.guest_cart_overlay(decode.address, read);
                if hsc || pokey {
                    return (None, hsc);
                }
                if let Some((offset, volatile)) =
                    self.cart.debug_ram_offset(master, decode.address, read)
                {
                    return (volatile.then_some(GuestRam::Cartridge(offset)), true);
                }
                (
                    None,
                    read && self
                        .cart
                        .mapped_rom_offset(master, decode.address)
                        .is_some(),
                )
            }
            _ => (None, false),
        }
    }

    fn guest_bios_contains(&self, address: u16) -> bool {
        usize::from(address) >= 0x1_0000 - self.bios.bytes().len()
    }
}
