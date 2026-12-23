// SPDX-License-Identifier: MPL-2.0
//! Linear cartridges drive the last 8–48 KiB of the 16-bit address space.
//! See S-A78-CART note 1 for the map, evidence and unclaimed bus behavior.

use super::BusMaster;

pub(super) fn offset(_master: BusMaster, address: u16, len: usize) -> Option<usize> {
    usize::from(address).checked_sub(0x1_0000 - len)
}

#[cfg(test)]
mod tests {
    use super::super::{BusMaster, Rom, Scheme};

    #[test]
    fn aligns_top_and_leaves_lower_addresses_unclaimed() {
        let mut rom = Rom::new(Scheme::Flat, &[0x5a; 0x2000]).unwrap();
        rom.write(0xe000, 0x12);
        for master in [BusMaster::Sally, BusMaster::Maria] {
            assert_eq!(rom.read(master, 0xdfff), None);
            assert_eq!(rom.read(master, 0xe000), Some(0x5a));
            assert_eq!(rom.read(master, 0xffff), Some(0x5a));
        }
    }
}
