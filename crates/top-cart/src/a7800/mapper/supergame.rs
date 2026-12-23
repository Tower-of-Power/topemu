// SPDX-License-Identifier: MPL-2.0
//! SuperGame uses 16 KiB banks. The $8000–$bfff write strobe selects the
//! middle window and the final bank always drives $c000–$ffff.
//! See S-A78-CART note 2 for low-window wiring and the single-source
//! EXROM cold latch and bank mask.

use super::{BANK, BusMaster, LowRom};

const fn extra(low: LowRom) -> usize {
    if matches!(low, LowRom::Extra) { 1 } else { 0 }
}

pub(super) const fn main_banks(low: LowRom, len: usize) -> usize {
    (len / BANK).saturating_sub(extra(low))
}

pub(super) const fn valid_len(low: LowRom, len: usize) -> bool {
    let banks = main_banks(low, len);
    len % BANK == 0
        && match low {
            LowRom::LatchSelectedRam => matches!(banks, 16 | 32),
            _ => matches!(banks, 4 | 8 | 16 | 32),
        }
}

pub(super) fn offset(
    _master: BusMaster,
    address: u16,
    bank: u8,
    low: LowRom,
    len: usize,
) -> Option<usize> {
    let count = len / BANK;
    let selected = match address {
        0x4000..=0x7fff => match low {
            LowRom::Unclaimed | LowRom::LatchSelectedRam => return None,
            LowRom::Extra => 0,
            LowRom::Penultimate => count - 2,
        },
        0x8000..=0xbfff => usize::from(bank),
        0xc000..=0xffff => count - 1,
        _ => return None,
    };
    Some(selected * BANK + (usize::from(address) & (BANK - 1)))
}

pub(super) fn select(address: u16, data: u8, low: LowRom, len: usize) -> Option<u8> {
    if !(0x8000..=0xbfff).contains(&address) {
        return None;
    }
    let prefix = extra(low);
    let main_mask = main_banks(low, len) - 1;
    u8::try_from((usize::from(data) & main_mask) + prefix).ok()
}

#[cfg(test)]
mod tests {
    use super::super::{BANK, BusMaster, LowRom, Rom, Scheme};

    #[test]
    fn exrom_cold_bank_and_hotspot_dma_order() {
        // Cold EXROM/reset and masked writes are single-source (S-A78-CART note 2).
        let payload = (0_u8..9)
            .flat_map(|bank| [bank; BANK])
            .collect::<alloc::vec::Vec<_>>();
        let mut rom = Rom::new(Scheme::SuperGame(LowRom::Extra), &payload).unwrap();
        assert_eq!(rom.read(BusMaster::Maria, 0x8000), Some(0));
        let cold = rom.sally_rom_windows().unwrap();
        assert_eq!(rom.read_sally_window(&cold, 0x8000), Some(0));
        rom.write(0xbfff, 0);
        assert_eq!(rom.read(BusMaster::Maria, 0x8000), Some(1));
        rom.write(0x8000, 0xff);
        assert_eq!(rom.read(BusMaster::Sally, 0xbfff), Some(8));
        assert_eq!(rom.read(BusMaster::Maria, 0x4000), Some(0));
        assert_eq!(rom.read(BusMaster::Sally, 0xc000), Some(8));
        let selected = rom.sally_rom_windows().unwrap();
        for address in [0x3fff, 0x4000, 0x7fff, 0x8000, 0xbfff, 0xc000, 0xffff] {
            assert_eq!(
                rom.read_sally_window(&selected, address),
                rom.read(BusMaster::Sally, address)
            );
        }
    }

    #[test]
    fn exfix_uses_the_penultimate_main_bank() {
        let mut payload = alloc::vec![0; 8 * BANK];
        payload[6 * BANK] = 6;
        payload[7 * BANK] = 7;
        let mut rom = Rom::new(Scheme::SuperGame(LowRom::Penultimate), &payload).unwrap();
        rom.write(0x9000, 7);
        assert_eq!(rom.read(BusMaster::Sally, 0x4000), Some(6));
        assert_eq!(rom.read(BusMaster::Maria, 0x8000), Some(7));
    }
}
