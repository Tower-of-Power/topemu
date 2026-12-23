// SPDX-License-Identifier: MPL-2.0
//! Activision selects a 16 KiB middle window with address bits 0–2 on
//! writes to $ff80–$ff8f. Four 8 KiB windows are wired to fixed ROM.
//! See S-A78-CART note 4 for the full map and hotspot evidence.

use super::{BANK, BusMaster};

pub(super) fn offset(_master: BusMaster, address: u16, bank: u8) -> Option<usize> {
    let base = match address {
        0x4000..=0x5fff => 0x1a000,
        0x6000..=0x7fff => 0x18000,
        0x8000..=0x9fff => 0x1e000,
        0xa000..=0xdfff => return Some(usize::from(bank) * BANK + usize::from(address - 0xa000)),
        0xe000..=0xffff => 0x1c000,
        _ => return None,
    };
    Some(base + usize::from(address & 0x1fff))
}

pub(super) fn select(address: u16) -> Option<u8> {
    if (0xff80..=0xff8f).contains(&address) {
        Some(address.to_le_bytes()[0] & 7)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::super::{BusMaster, Rom, Scheme};

    #[test]
    fn address_drives_the_latch_and_fixed_windows_keep_payload_order() {
        // Full hotspot extent and reset are single-source (S-A78-CART note 4).
        let payload = (0_u8..16)
            .flat_map(|page| [page; 0x2000])
            .collect::<alloc::vec::Vec<_>>();
        let mut rom = Rom::new(Scheme::Activision, &payload).unwrap();
        assert_eq!(rom.read(BusMaster::Maria, 0xa000), Some(0));
        rom.write(0xff8d, 0);
        rom.write(0xff90, 7);
        assert_eq!(rom.read(BusMaster::Maria, 0xa000), Some(10));
        assert_eq!(rom.read(BusMaster::Sally, 0xdfff), Some(11));
        for (addr, page) in [(0x4000, 13), (0x6000, 12), (0x8000, 15), (0xe000, 14)] {
            assert_eq!(rom.read(BusMaster::Sally, addr), Some(page));
        }
    }
}
