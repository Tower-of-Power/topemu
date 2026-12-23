// SPDX-License-Identifier: MPL-2.0
use alloc::vec;
use core::num::NonZeroU64;

use top_6502::Direction;
use top_a7800::cart::Slot;
use top_cart::a7800::{Mapper, Pokey, Ram, RamDecode as ResolvedDecode, Window};
use top_state::file::PowerOn;

use super::{
    A7800, A7800Ext, A7800StateExt, Bios, BoardConfig, BusMaster, CartridgeInspect, Config,
    PowerOnError, System, cartridge_battery_key,
    decode::{Control, Decode, Target},
    tests::tamper,
};

fn board(config: BoardConfig, payload: &[u8], battery: Option<&[u8]>) -> System<A7800> {
    A7800::power_on_with_bios(
        Config {
            cartridge: config,
            ..Config::default()
        },
        payload,
        Bios::synthetic(&[0xea; 4096]),
        NonZeroU64::MIN,
        battery,
    )
    .unwrap()
}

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
fn activision_write_under_bios_changes_the_following_dma_view() {
    let mut payload = vec![0; 0x20000];
    payload[5 * 0x4000] = 5;
    let config = BoardConfig {
        mapper: Mapper::Activision,
        ..BoardConfig::default()
    };
    let mut system = board(config, &payload, None);
    tamper(&mut system, |machine| {
        machine.bus.control = Control { bits: 2, writes: 1 };
        let dma = Decode::new(machine.bus.control, 0xa000, BusMaster::Maria, true);
        let hotspot = Decode::new(machine.bus.control, 0xff8d, BusMaster::Sally, false);
        assert_eq!(hotspot.target, Target::Cart);
        assert_eq!(machine.peek(dma, 0xa000, BusMaster::Maria, 0), 0);
        machine.transfer(hotspot, 0xff8d, Direction::Write(0), 0);
        assert_eq!(machine.peek(dma, 0xa000, BusMaster::Maria, 0), 5);
    });
    assert_eq!(system.a7800_peek(BusMaster::Maria, 0xff8d), 0xea);
    assert_eq!(system.a7800_cartridge().selected_bank(), Some(5));
}

#[test]
fn exrom_drives_reads_with_a_write_only_pokey_overlay() {
    let config = BoardConfig {
        mapper: Mapper::SuperGame,
        window: Window::ExRom,
        pokey: Pokey::At4000,
        ..BoardConfig::default()
    };
    let mut payload = vec![0; 0x24000];
    payload[0x3fff] = 0x41;
    payload[0x4000] = 0x81;
    let mut system = board(config, &payload, None);
    tamper(&mut system, |machine| {
        let control = Control { bits: 2, writes: 1 };
        machine.bus.control = control;
        let sally = Decode::new(control, 0x7fff, BusMaster::Sally, true);
        assert_eq!(machine.peek(sally, 0x7fff, BusMaster::Sally, 0), 0x41);
        let before = machine.bus.sound.snapshot();
        let pokey_write = Decode::new(control, 0x7fff, BusMaster::Sally, false);
        machine.transfer(pokey_write, 0x7fff, Direction::Write(3), 0);
        assert_ne!(machine.bus.sound.snapshot(), before);
        let bank_write = Decode::new(control, 0x8000, BusMaster::Sally, false);
        machine.transfer(bank_write, 0x8000, Direction::Write(0), 0);
    });
    assert_eq!(system.a7800_peek(BusMaster::Maria, 0x7fff), 0x41);
    assert_eq!(system.a7800_peek(BusMaster::Maria, 0x8000), 0x81);
}

#[test]
fn souper_dma_modes_and_latches_survive_positional_and_file_restore() {
    let config = BoardConfig {
        mapper: Mapper::Souper,
        ..ram_config(32768, ResolvedDecode::SouperPaged, false)
    };
    let mut payload = vec![0; 0x80000];
    payload[0x00000] = 0x10;
    payload[0x08000] = 0x12;
    payload[0x7c000] = 0x31;
    let mut system = board(config, &payload, None);
    tamper(&mut system, |machine| {
        let slot = &mut machine.bus.cart;
        assert_eq!(slot.read(BusMaster::Maria, 0x8000), Some(0x10));
        assert_eq!(slot.read(BusMaster::Maria, 0xc000), Some(0x31));
        slot.write(0x8000, 0xe2);
        slot.write(0x8001, 0x35);
        slot.write(0x8002, 0xa2);
        slot.write(0x8003, 2);
        assert_eq!(slot.read(BusMaster::Maria, 0x8000), Some(0x12));
        assert_eq!(slot.read(BusMaster::Maria, 0xc000), Some(0x31));
        slot.write(0x8003, 1);
        slot.write(0x6000, 0x23);
        assert_eq!(slot.read(BusMaster::Maria, 0x8000), Some(0x12));
        assert_eq!(slot.read(BusMaster::Maria, 0xe000), Some(0x23));
        slot.write(0x8004, 0xfe);
        slot.write(0x8005, 0x0f);
        slot.write(0x8003, 7);
        slot.write(0x6000, 0x26);
        slot.write(0x7fff, 0x27);
        slot.write(0xe000, 0xff);
        slot.write(0x8007, 0xff);
        assert_souper_views(slot);
    });

    let mut scratch = system.state_scratch();
    let mut wire = vec![0; system.a7800_positional_len()];
    system.a7800_encode(&mut wire, &mut scratch).unwrap();
    let mut file_tools = system.a7800_file_tools().unwrap();
    let mut file = vec![0; file_tools.bound];
    let len = system.a7800_save_file(&mut file, &mut file_tools).unwrap();
    tamper(&mut system, |m| m.bus.cart.restore_latches([0; 7]));
    system.a7800_decode(&wire, &mut scratch).unwrap();
    assert_souper_views(&system.machine().bus.cart);
    tamper(&mut system, |m| m.bus.cart.restore_latches([0; 7]));
    system
        .a7800_load_file(&file[..len], &mut file_tools)
        .unwrap();
    assert_souper_views(&system.machine().bus.cart);
}

fn assert_souper_views(slot: &Slot) {
    assert_eq!(slot.selected_bank(), Some(2));
    assert_eq!(slot.read(BusMaster::Sally, 0x8000), Some(0x12));
    assert_eq!(slot.read(BusMaster::Sally, 0xc000), Some(0x31));
    assert_eq!(slot.read(BusMaster::Maria, 0x8000), Some(0x31));
    assert_eq!(slot.rom_offset(BusMaster::Maria, 0xab07), Some(0x1ab87));
    assert_eq!(slot.rom_offset(BusMaster::Maria, 0xab87), Some(0x51b07));
    assert_eq!(slot.rom_offset(BusMaster::Maria, 0xe000), None);
    assert_eq!(slot.read(BusMaster::Maria, 0x6000), Some(0x26));
    assert_eq!(slot.read(BusMaster::Maria, 0xe000), Some(0x26));
    assert_eq!(slot.read(BusMaster::Maria, 0xffff), Some(0x27));
}

#[test]
fn battery_exposes_only_the_wired_window_and_restores_working_bytes() {
    let config = ram_config(32768, ResolvedDecode::Full, true);
    let payload = vec![0; 0x8000];
    let mut cold = board(config, &payload, None);
    assert_eq!(cold.a7800_cartridge_battery(), Some(&[0xff; 16384][..]));
    assert!(matches!(
        Slot::new(config, &payload, PowerOn::default(), Some(&[0; 8])),
        Err(PowerOnError::BatterySize {
            expected: Some(16384),
            actual: 8
        })
    ));
    let mut scratch = cold.state_scratch();
    let mut wire = vec![0; cold.a7800_positional_len()];
    tamper(&mut cold, |m| m.bus.cart.write(0x7fff, 0x42));
    cold.a7800_encode(&mut wire, &mut scratch).unwrap();
    tamper(&mut cold, |m| m.bus.cart.write(0x7fff, 0x91));
    cold.a7800_decode(&wire, &mut scratch).unwrap();
    assert_eq!(cold.a7800_cartridge_battery().unwrap()[16383], 0x42);

    let warm = board(config, &payload, cold.a7800_cartridge_battery());
    assert_eq!(
        warm.a7800_cartridge_battery(),
        cold.a7800_cartridge_battery()
    );
    assert_ne!(warm.a7800_fingerprint(), cold.a7800_fingerprint());
    assert_ne!(
        cartridge_battery_key(config, &payload),
        cartridge_battery_key(ram_config(16384, ResolvedDecode::Full, true), &payload)
    );
}

#[test]
fn states_refuse_another_configuration_of_the_same_payload_atomically() {
    let payload = vec![0; 0x20000];
    let config = BoardConfig {
        mapper: Mapper::SuperGame,
        ..BoardConfig::default()
    };
    let mut source = board(config, &payload, None);
    tamper(&mut source, |m| m.bus.cart.write(0x8000, 1));
    let mut scratch = source.state_scratch();
    let mut wire = vec![0; source.a7800_positional_len()];
    source.a7800_encode(&mut wire, &mut scratch).unwrap();
    tamper(&mut source, |m| m.bus.cart.write(0x8000, 6));
    source.a7800_decode(&wire, &mut scratch).unwrap();
    assert_eq!(source.a7800_cartridge().selected_bank(), Some(1));

    let mut other = board(
        BoardConfig {
            window: Window::ExFix,
            ..config
        },
        &payload,
        None,
    );
    tamper(&mut other, |m| m.bus.cart.write(0x8000, 2));
    let mut scratch = other.state_scratch();
    assert!(other.a7800_decode(&wire, &mut scratch).is_err());
    assert_eq!(other.a7800_cartridge().selected_bank(), Some(2));

    let mut tools = source.a7800_file_tools().unwrap();
    let mut file = vec![0; tools.bound];
    let len = source.a7800_save_file(&mut file, &mut tools).unwrap();
    let mut tools = other.a7800_file_tools().unwrap();
    assert!(other.a7800_load_file(&file[..len], &mut tools).is_err());
    assert_eq!(other.a7800_cartridge().selected_bank(), Some(2));
}

#[test]
fn high_score_overlays_extended_bankset_for_both_masters() {
    use crate::a7800::{HscMedia, expansion::HighScore};
    use top_cart::a7800::Expansion;

    let mut payload = vec![0x11; 0x1a000];
    payload[0xd000..].fill(0x22);
    let hsc = HighScore::with_sram(HscMedia {
        rom: Some(&[0x76; 4096]),
        sram: None,
    })
    .unwrap();
    let mut system = A7800::assemble(
        Config {
            cartridge: BoardConfig {
                bankset: true,
                expansion: Expansion::HighScore,
                controllers: [
                    top_cart::a7800::Controller::ProLine,
                    top_cart::a7800::Controller::AtariVox,
                ],
                ..BoardConfig::default()
            },
            ..Config::default()
        },
        &payload,
        Bios::synthetic(&[0xea; 4096]),
        NonZeroU64::MIN,
        None,
        Some(hsc),
        None,
        None,
        None,
    )
    .unwrap();
    assert_eq!(
        system.a7800_eeprom().unwrap().len(),
        crate::a7800::EEPROM_LEN
    );
    let mut scratch = system.state_scratch();
    let mut wire = vec![0; system.a7800_positional_len()];
    system.a7800_encode(&mut wire, &mut scratch).unwrap();
    let mut tools = system.a7800_file_tools().unwrap();
    let mut file = vec![0; tools.bound];
    let len = system.a7800_save_file(&mut file, &mut tools).unwrap();
    for positional in [true, false] {
        tamper(&mut system, |m| {
            m.bus.hsc.as_mut().unwrap().write_sram(0x1000, 0x42);
        });
        if positional {
            system.a7800_decode(&wire, &mut scratch).unwrap();
        } else {
            system.a7800_load_file(&file[..len], &mut tools).unwrap();
        }
        assert_eq!(system.a7800_hsc_sram().unwrap()[0], 0xff);
    }

    tamper(&mut system, |machine| {
        machine.bus.control = Control { bits: 7, writes: 2 };
        for (address, value) in [(0x1000, 0x42), (0x17ff, 0x88), (0x3fff, 0)] {
            let decode = Decode::new(machine.bus.control, address, BusMaster::Sally, false);
            machine.transfer(decode, address, Direction::Write(value), 0);
        }
    });
    for (master, game) in [(BusMaster::Sally, 0x11), (BusMaster::Maria, 0x22)] {
        assert_eq!(system.a7800_peek(master, 0x1000), 0x42);
        assert_eq!(system.a7800_peek(master, 0x17ff), 0x88);
        assert_eq!(system.a7800_peek(master, 0x3000), 0x76);
        assert_eq!(system.a7800_peek(master, 0x3fff), 0x76);
        assert_eq!(system.a7800_peek(master, 0x4000), game);
    }
}
