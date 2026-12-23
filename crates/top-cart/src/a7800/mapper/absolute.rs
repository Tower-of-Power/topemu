// SPDX-License-Identifier: MPL-2.0
//! Absolute maps the first two 16 KiB banks at $4000 and fixes the last
//! 32 KiB at $8000. Only $8000 is a write hotspot. See S-A78-CART note 4
//! for the reset and bit-priority evidence.

use super::{BANK, BusMaster};

pub(super) fn offset(_master: BusMaster, address: u16, bank: u8) -> Option<usize> {
    match address {
        0x4000..=0x7fff => Some(usize::from(bank) * BANK + usize::from(address - 0x4000)),
        0x8000..=0xffff => Some(usize::from(address)),
        _ => None,
    }
}

pub(super) const fn select(address: u16, data: u8) -> Option<u8> {
    if address != 0x8000 {
        return None;
    }
    match data & 3 {
        0 => None,
        2 => Some(1),
        _ => Some(0),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{BANK, BusMaster, Rom, Scheme};

    #[test]
    fn exact_hotspot_and_bit_zero_priority() {
        // Full hotspot data decode and reset are single-source (S-A78-CART note 4).
        let payload = (0_u8..4)
            .flat_map(|bank| [bank; BANK])
            .collect::<alloc::vec::Vec<_>>();
        let mut rom = Rom::new(Scheme::Absolute, &payload).unwrap();
        assert_eq!(rom.read(BusMaster::Maria, 0x4000), Some(0));
        rom.write(0x8000, 0x82);
        rom.write(0x8001, 1);
        rom.write(0x8000, 0);
        assert_eq!(rom.read(BusMaster::Maria, 0x4000), Some(1));
        rom.write(0x8000, 3);
        assert_eq!(rom.read(BusMaster::Sally, 0x4000), Some(0));
        assert_eq!(rom.read(BusMaster::Sally, 0x8000), Some(2));
        assert_eq!(rom.read(BusMaster::Sally, 0xffff), Some(3));
    }
}
