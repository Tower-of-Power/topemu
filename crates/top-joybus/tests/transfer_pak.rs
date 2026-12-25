// SPDX-License-Identifier: MPL-2.0
//! Transfer Pak (NUS-019) unit tests using a synthetic 64 KiB Game Boy bus.

use top_joybus::{
    CartridgeSlot, PAK_BLOCK_BYTES, POWER_OFF, POWER_ON, TransferPak, transfer_status,
};

struct SyntheticCart {
    bytes: Box<[u8]>,
}

impl Default for SyntheticCart {
    fn default() -> Self {
        let mut bytes = vec![0u8; 0x1_0000].into_boxed_slice();
        for (addr, slot) in bytes.iter_mut().enumerate() {
            *slot = ((addr >> 8) ^ addr).to_le_bytes()[0];
        }
        Self { bytes }
    }
}

impl CartridgeSlot for SyntheticCart {
    fn read(&mut self, address: u16) -> u8 {
        self.bytes[usize::from(address)]
    }

    fn write(&mut self, address: u16, value: u8) {
        self.bytes[usize::from(address)] = value;
    }
}

fn payload(last: u8) -> [u8; PAK_BLOCK_BYTES] {
    let mut block = [0u8; PAK_BLOCK_BYTES];
    block[PAK_BLOCK_BYTES - 1] = last;
    block
}

#[test]
fn power_control_and_ignored_values() {
    let mut pak = TransferPak::new();
    let mut cart = SyntheticCart::default();
    let mut buf = [0xAAu8; PAK_BLOCK_BYTES];

    // Powered off: all register and window reads return 0.
    for addr in [0x0000, 0x8000, 0x9000, 0xA000, 0xB000, 0xC000] {
        pak.read(addr, &mut buf, Some(&mut cart));
        assert_eq!(buf, [0; PAK_BLOCK_BYTES]);
    }

    // Bank/access writes while powered off are ignored.
    pak.write(0xA000, &payload(0x02), Some(&mut cart));
    pak.write(0xB000, &payload(0x01), Some(&mut cart));
    assert_eq!(pak.bank, 0);
    assert!(!pak.access_mode);

    // Unrecognized power byte is ignored (U-5198).
    pak.write(0x8000, &payload(0x55), Some(&mut cart));
    assert!(!pak.powered);

    // Power on sets powered and resetting.
    pak.write(0x8000, &payload(POWER_ON), Some(&mut cart));
    assert!(pak.powered);
    assert!(pak.resetting);
    pak.read(0x8000, &mut buf, Some(&mut cart));
    assert_eq!(buf, [POWER_ON; PAK_BLOCK_BYTES]);

    // Unrecognized power byte leaves powered state intact.
    pak.write(0x8000, &payload(0x99), Some(&mut cart));
    assert!(pak.powered);

    // Power off clears powered, bank, access_mode, and resetting.
    pak.write(0xA000, &payload(0x03), Some(&mut cart));
    pak.write(0xB000, &payload(0x01), Some(&mut cart));
    pak.write(0x8000, &payload(POWER_OFF), Some(&mut cart));
    assert_eq!(pak, TransferPak::new());
}

#[test]
fn status_reports_cartridge_presence_reset_pulse_and_access_mode() {
    let mut pak = TransferPak::new();
    let mut cart = SyntheticCart::default();
    let mut buf = [0u8; PAK_BLOCK_BYTES];

    // Powered on without cartridge -> 0x40.
    pak.write(0x8000, &payload(POWER_ON), None::<&mut SyntheticCart>);
    pak.read(0xB000, &mut buf, None::<&mut SyntheticCart>);
    assert_eq!(buf, [transfer_status::NO_CARTRIDGE; PAK_BLOCK_BYTES]);

    // First read with cartridge reports 0x8C and clears resetting.
    pak.read(0xB000, &mut buf, Some(&mut cart));
    assert_eq!(buf, [0x8C; PAK_BLOCK_BYTES]);
    pak.read(0xB000, &mut buf, Some(&mut cart));
    assert_eq!(buf, [0x88; PAK_BLOCK_BYTES]);

    // Enabling access mode sets bit 0 -> 0x89; after fresh power-on -> 0x8D then 0x89.
    pak.write(0xB000, &payload(0x01), Some(&mut cart));
    pak.read(0xB000, &mut buf, Some(&mut cart));
    assert_eq!(buf, [0x89; PAK_BLOCK_BYTES]);

    pak.write(0x8000, &payload(POWER_ON), Some(&mut cart));
    pak.read(0xB000, &mut buf, Some(&mut cart));
    assert_eq!(buf, [0x8D; PAK_BLOCK_BYTES]);
    pak.read(0xB000, &mut buf, Some(&mut cart));
    assert_eq!(buf, [0x89; PAK_BLOCK_BYTES]);

    // Disabling access mode clears bit 0 -> 0x88.
    pak.write(0xB000, &payload(0xFE), Some(&mut cart));
    pak.read(0xB000, &mut buf, Some(&mut cart));
    assert_eq!(buf, [0x88; PAK_BLOCK_BYTES]);
}

#[test]
fn bank_switching_and_window_reads_and_writes() {
    let mut pak = TransferPak::new();
    let mut cart = SyntheticCart::default();
    let mut buf = [0u8; PAK_BLOCK_BYTES];

    pak.write(0x8000, &payload(POWER_ON), Some(&mut cart));

    // Window reads 0 and ignores writes while access_mode is disabled.
    let sentinel = [0x5Au8; PAK_BLOCK_BYTES];
    pak.write(0xC100, &sentinel, Some(&mut cart));
    assert_ne!(&cart.bytes[0x0100..0x0120], &sentinel);
    pak.read(0xC100, &mut buf, Some(&mut cart));
    assert_eq!(buf, [0; PAK_BLOCK_BYTES]);

    // Enable access mode and check all 4 banks (bank masked to 2 bits).
    pak.write(0xB000, &payload(0x01), Some(&mut cart));
    for raw_bank in 0u8..8 {
        let bank = raw_bank & 0x03;
        pak.write(0xA000, &payload(raw_bank), Some(&mut cart));
        pak.read(0xA000, &mut buf, Some(&mut cart));
        assert_eq!(buf, [bank; PAK_BLOCK_BYTES]);

        let gb_base = usize::from(bank) * 0x4000 + 0x0100;
        pak.read(0xC100, &mut buf, Some(&mut cart));
        assert_eq!(buf, cart.bytes[gb_base..gb_base + PAK_BLOCK_BYTES]);
    }

    // Write through bank 2 (0x8000..=0xBFFF) at N64 0xE000 -> GB 0xA000.
    pak.write(0xA000, &payload(2), Some(&mut cart));
    pak.write(0xE000, &sentinel, Some(&mut cart));
    assert_eq!(&cart.bytes[0xA000..0xA020], &sentinel);
    pak.read(0xE000, &mut buf, Some(&mut cart));
    assert_eq!(buf, sentinel);

    // Lower unmapped addresses ignore writes and return 0.
    pak.write(0x0000, &sentinel, Some(&mut cart));
    pak.read(0x0000, &mut buf, Some(&mut cart));
    assert_eq!(buf, [0; PAK_BLOCK_BYTES]);
    pak.read(0x9000, &mut buf, Some(&mut cart));
    assert_eq!(buf, [0; PAK_BLOCK_BYTES]);
}

#[test]
fn unit_cartridge_slot_reads_ff_and_window_wraps_inside_bank() {
    let mut pak = TransferPak::new();
    let mut buf = [0u8; PAK_BLOCK_BYTES];
    let mut empty = ();

    pak.write(0x8000, &payload(POWER_ON), Some(&mut empty));
    pak.write(0xB000, &payload(0x01), Some(&mut empty));
    pak.read(0xFFE0, &mut buf, Some(&mut empty));
    assert_eq!(buf, [0xFF; PAK_BLOCK_BYTES]);

    // Reading across 0xFFF0 on bank 1 wraps inside that 16 KiB bank:
    // GB 0x7FF0..=0x7FFF followed by GB 0x4000..=0x400F.
    let mut cart = SyntheticCart::default();
    pak.write(0xA000, &payload(1), Some(&mut cart));
    pak.read(0xFFF0, &mut buf, Some(&mut cart));
    let mut expected = [0u8; PAK_BLOCK_BYTES];
    expected[..16].copy_from_slice(&cart.bytes[0x7FF0..=0x7FFF]);
    expected[16..].copy_from_slice(&cart.bytes[0x4000..=0x400F]);
    assert_eq!(buf, expected);

    // Missing cartridge returns 0 even with power and access mode enabled.
    pak.read(0xC000, &mut buf, None::<&mut ()>);
    assert_eq!(buf, [0; PAK_BLOCK_BYTES]);
}
