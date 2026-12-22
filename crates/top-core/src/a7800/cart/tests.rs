// SPDX-License-Identifier: MPL-2.0
use alloc::vec;
use core::num::NonZeroU64;

use top_6502::Direction;
use top_cart::a7800::Pokey;

use super::*;
use crate::{
    System,
    a7800::{
        A7800, Config,
        board::Bios,
        decode::{Control, Decode, Target},
    },
};

fn board(config: BoardConfig, payload: &[u8], battery: Option<&[u8]>) -> System<A7800> {
    System::<A7800>::power_on(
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
fn tier_two_returns_typed_unsupported() {
    for config in [
        BoardConfig {
            bankset: true,
            ..BoardConfig::default()
        },
        BoardConfig {
            mapper: Mapper::Souper,
            ..BoardConfig::default()
        },
        ram_config(32768, ResolvedDecode::MasterSelected, false),
        BoardConfig {
            mapper: Mapper::SuperGame,
            ..ram_config(32768, ResolvedDecode::LatchSelected, false)
        },
        BoardConfig {
            ym2151: true,
            ..BoardConfig::default()
        },
    ] {
        let payload = vec![
            0;
            if config.mapper == Mapper::SuperGame {
                0x20000
            } else {
                0x8000
            }
        ];
        assert!(matches!(
            Slot::new(config, &payload, PowerOn::default(), None),
            Err(PowerOnError::UnsupportedScheme(actual)) if actual == config
        ));
    }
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
fn activision_write_under_bios_changes_the_following_dma_view() {
    let mut payload = vec![0; 0x20000];
    payload[5 * 0x4000] = 5;
    let config = BoardConfig {
        mapper: Mapper::Activision,
        ..BoardConfig::default()
    };
    let mut system = board(config, &payload, None);
    let machine = &mut system.machine.sys;
    machine.bus.control = Control { bits: 2, writes: 1 };
    let dma = Decode::new(machine.bus.control, 0xa000, BusMaster::Maria, true);
    let hotspot = Decode::new(machine.bus.control, 0xff8d, BusMaster::Sally, false);
    assert_eq!(hotspot.target, Target::Cart);
    assert_eq!(machine.peek(dma, 0xa000, BusMaster::Maria), 0);
    machine.transfer(hotspot, 0xff8d, Direction::Write(0), 0);
    assert_eq!(machine.peek(dma, 0xa000, BusMaster::Maria), 5);
    assert_eq!(system.a7800_peek(BusMaster::Maria, 0xff8d), 0xea);
    assert_eq!(system.a7800_cartridge().selected_bank(), Some(5));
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
    cold.machine.sys.bus.cart.write(0x7fff, 0x42);
    cold.a7800_encode(&mut wire, &mut scratch).unwrap();
    cold.machine.sys.bus.cart.write(0x7fff, 0x91);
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
    source.machine.sys.bus.cart.write(0x8000, 1);
    let mut scratch = source.state_scratch();
    let mut wire = vec![0; source.a7800_positional_len()];
    source.a7800_encode(&mut wire, &mut scratch).unwrap();
    source.machine.sys.bus.cart.write(0x8000, 6);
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
    other.machine.sys.bus.cart.write(0x8000, 2);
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
