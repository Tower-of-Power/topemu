// SPDX-License-Identifier: MPL-2.0
use alloc::vec;

use top_cart::a7800::Pokey;

use super::*;

fn ram_config(capacity: u32, decode: ResolvedDecode, battery: bool) -> BoardConfig {
    BoardConfig {
        window: Window::Ram(Ram {
            capacity,
            decode,
            battery,
        }),
        ..BoardConfig::default()
    }
}

#[test]
fn unfitted_ym2151_returns_typed_unsupported() {
    let config = BoardConfig {
        ym2151: true,
        ..BoardConfig::default()
    };
    assert!(matches!(
        Slot::new(config, &vec![0; 0x8000], PowerOn::default(), None),
        Err(PowerOnError::UnsupportedScheme(actual)) if actual == config
    ));
}

#[test]
fn disconnected_sound_irq_is_independent_of_pending_chip_status() {
    let config = BoardConfig {
        pokey: Pokey::Dual0440And0450,
        ..BoardConfig::default()
    };
    let asserted = Irq {
        pokey_1: true,
        ..Irq::default()
    };
    let payload = vec![0; 0x8000];
    let disconnected = Slot::new(config, &payload, PowerOn::default(), None).unwrap();
    let connected = Slot::new(
        BoardConfig {
            irq: asserted,
            ..config
        },
        &payload,
        PowerOn::default(),
        None,
    )
    .unwrap();
    assert!(!disconnected.irq_low(asserted));
    assert!(connected.irq_low(asserted));
    assert!(!connected.irq_low(Irq {
        pokey_2: true,
        ..Irq::default()
    }));
}

#[test]
fn cartridge_ram_mirrors_are_visible_to_both_masters() {
    for (capacity, decode, written, mirror, unclaimed) in [
        (16384, ResolvedDecode::Full, 0x7fff, 0x7fff, 0x3fff),
        (8192, ResolvedDecode::HighHalf, 0x6000, 0x6000, 0x5fff),
        (8192, ResolvedDecode::MirrorA8, 0x7eff, 0x7fff, 0x3fff),
        (2048, ResolvedDecode::MirrorA8Low4K, 0x4eff, 0x4fff, 0x5000),
    ] {
        let config = BoardConfig {
            mapper: Mapper::SuperGame,
            ..ram_config(capacity, decode, false)
        };
        let mut slot = Slot::new(config, &vec![0; 0x20000], PowerOn::default(), None).unwrap();
        slot.write(written, 0x76);
        slot.write(0x8000, 2);
        for master in [BusMaster::Sally, BusMaster::Maria] {
            assert_eq!(slot.read(master, mirror), Some(0x76));
            assert_eq!(slot.read(master, unclaimed), None);
        }
        assert_eq!(slot.selected_bank(), Some(2));
    }
}

#[test]
fn linear_bankset_uses_the_masters_half_up_to_52_kib() {
    for (half, start) in [(0x8000, 0x8000), (0xc000, 0x4000), (0xd000, 0x3000)] {
        let payload = [&vec![0x11; half][..], &vec![0x22; half][..]].concat();
        let config = BoardConfig {
            bankset: true,
            ..BoardConfig::default()
        };
        let mut slot = Slot::new(config, &payload, PowerOn::default(), None).unwrap();
        slot.write(0x8000, 0xff);
        assert_eq!(slot.selected_bank(), None);
        for (master, offset, expected) in
            [(BusMaster::Sally, 0, 0x11), (BusMaster::Maria, half, 0x22)]
        {
            assert_eq!(slot.read(master, start - 1), None);
            assert_eq!(slot.read(master, start), Some(expected));
            assert_eq!(slot.read(master, 0xffff), Some(expected));
            assert_eq!(slot.rom_offset(master, start), Some(offset));
        }
    }
}

#[test]
fn bankset_supergame_shares_the_latch_and_m2_writes_target_either_page() {
    for banks in [8_u8, 16] {
        let payload: alloc::vec::Vec<_> = (0..2 * banks).flat_map(|bank| [bank; 0x4000]).collect();
        let config = BoardConfig {
            mapper: Mapper::SuperGame,
            bankset: true,
            ..ram_config(32768, ResolvedDecode::MasterSelected, false)
        };
        let mut slot = Slot::new(config, &payload, PowerOn::default(), None).unwrap();
        assert_eq!(slot.read(BusMaster::Sally, 0x8000), Some(0));
        assert_eq!(slot.read(BusMaster::Maria, 0x8000), Some(banks));
        slot.write(0xbfff, 0xfe);
        assert_eq!(slot.read(BusMaster::Sally, 0x8000), Some(banks - 2));
        assert_eq!(slot.read(BusMaster::Maria, 0x8000), Some(2 * banks - 2));
        slot.write(0x7fff, 0x51);
        slot.write(0xffff, 0x61);
        assert_eq!(slot.read(BusMaster::Sally, 0x7fff), Some(0x51));
        assert_eq!(slot.read(BusMaster::Maria, 0x7fff), Some(0x61));
        assert_eq!(slot.read(BusMaster::Sally, 0xffff), Some(banks - 1));
        assert_eq!(slot.read(BusMaster::Maria, 0xffff), Some(2 * banks - 1));
        assert_eq!(slot.selected_bank(), Some(banks - 2));
    }
}

#[test]
fn exram_x2_page_select_is_independent_of_the_rom_bank_and_restores() {
    for banks in [16_u8, 32] {
        let payload: alloc::vec::Vec<_> = (0..banks).flat_map(|bank| [bank; 0x4000]).collect();
        let config = BoardConfig {
            mapper: Mapper::SuperGame,
            ..ram_config(32768, ResolvedDecode::LatchSelected, false)
        };
        let mut slot = Slot::new(config, &payload, PowerOn::default(), None).unwrap();
        slot.write(0x4000, 0x11);
        slot.write(0x9fff, 0x3f);
        slot.write(0x4000, 0x22);
        let saved = slot.latches();
        assert_eq!(slot.read(BusMaster::Sally, 0x8000), Some(banks - 1));
        assert_eq!(slot.read(BusMaster::Maria, 0x4000), Some(0x22));
        slot.write(0x8000, 0x1f);
        assert_eq!(slot.read(BusMaster::Maria, 0x4000), Some(0x11));
        assert_eq!(slot.selected_bank(), Some(banks - 1));
        slot.restore_latches(saved);
        assert_eq!(slot.read(BusMaster::Sally, 0x4000), Some(0x22));
    }
}
