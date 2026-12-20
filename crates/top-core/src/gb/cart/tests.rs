// SPDX-License-Identifier: MPL-2.0

use alloc::vec;
use core::num::NonZeroU64;
use top_bus::av::RumbleMotor;
use top_state::{MachineIdentity, Synced};
use top_time::{GbTimebase, Time};

use super::*;

const RAM: MemId = MemId {
    path: [7, 0, 0, 0],
    key: 1,
};
const SECOND: u64 = GbTimebase::TICKS_PER_SECOND;

fn cart(mapper: MapperKind, rom_banks: u16, ram_bytes: usize, battery: bool) -> GbCart {
    let mut rom = vec![0; usize::from(rom_banks) * 0x4000];
    for bank in 0..rom_banks {
        let start = usize::from(bank) * 0x4000;
        rom[start..start + 2].copy_from_slice(&bank.to_le_bytes());
    }
    let config = GbCartConfig {
        mapper,
        rom_banks,
        ram_bytes,
        battery,
        cgb_flag: 0,
        header_checksum: 0,
    };
    GbCart::with_config(config, rom.into_boxed_slice(), None, RAM).unwrap()
}

#[test]
fn mapperless_apertures_and_mbc1_wiring() {
    let mut linear = cart(MapperKind::RomOnly, 2, 0, false);
    assert_eq!(linear.active_rom_banks(), [0, 1]);
    linear.write_ram(0xa000, 0x99);
    assert_eq!(linear.read_ram(0xa000, 0x57), 0x57);
    let mut ram = cart(MapperKind::RomRam, 2, 2048, false);
    ram.write_ram(0xa000, 0x73);
    assert_eq!(ram.read_ram(0xa800, 0), 0x73);
    assert!(!ram.battery_dirty());
    ram.reset();
    assert_eq!(ram.read_ram(0xa000, 0), 0xff);

    for (mapper, shift) in [(MapperKind::Mbc1, 5), (MapperKind::Mbc1m, 4)] {
        let mut mbc = cart(mapper, 128, 32768, true);
        for high in 0..4 {
            let base = u16::from(high) << shift;
            mbc.write_rom(0x6000, 0);
            mbc.write_rom(0x4000, high);
            mbc.write_rom(0x2000, 0);
            assert_eq!(mbc.active_rom_banks(), [0, base + 1]);
            mbc.write_rom(0x6000, 1);
            assert_eq!(mbc.active_rom_banks(), [base, base + 1]);
            assert_eq!(
                mbc.active_ram_bank(),
                Some(if shift == 4 { 0 } else { high })
            );
            if shift == 4 {
                mbc.write_rom(0x2000, 0x10);
                assert_eq!(mbc.active_rom_banks(), [base, base]);
            }
        }
    }
}

#[test]
fn mbc2_decodes_a8_and_mirrors_low_nibble_ram() {
    let mut cart = cart(MapperKind::Mbc2, 4, 512, true);
    assert_eq!(cart.active_rom_banks(), [0, 1]);
    cart.write_rom(0x0100, 4);
    assert_eq!(cart.active_rom_banks(), [0, 0]);
    cart.write_rom(0x4100, 3);
    assert_eq!(cart.active_rom_banks(), [0, 0]);
    assert_eq!(cart.read_ram(0xa011, 0x5a), 0x5a);
    cart.write_ram(0xa011, 0x4b);
    assert_eq!(cart.dirty_generation(), None);
    cart.write_rom(0x2000, 0xfa);
    assert_eq!(cart.read_ram(0xa011, 0), 0xff);
    cart.write_ram(0xa011, 0x4b);
    assert_eq!(cart.read_ram(0xbe11, 0), 0xfb);
    assert_eq!(cart.durable_snapshot().unwrap().sram[0x11], 0x0b);
    assert_eq!(cart.import_sram(&[0x23; 256]).missing_bytes, 0);
    assert_eq!(cart.read_ram(0xa000, 0), 0xf3);
    assert_eq!(cart.read_ram(0xa001, 0), 0xf2);
    assert!(!cart.battery_dirty());
}

#[test]
fn mbc30_widens_banks_and_no_clock_mappers_have_no_rtc_gate() {
    for mapper in [MapperKind::Mbc3, MapperKind::Mbc30, MapperKind::Mbc30Rtc] {
        let mut cart = cart(mapper, 256, 65536, true);
        cart.write_rom(0x2000, 0xff);
        assert_eq!(
            cart.read_rom(0x4000),
            if mapper.is_mbc30() { 255 } else { 127 }
        );
        cart.write_rom(0x0000, 0x9a);
        cart.write_rom(0x4000, 7);
        assert_eq!(
            cart.active_ram_bank(),
            Some(if mapper.is_mbc30() { 7 } else { 3 })
        );
        cart.write_ram(0xa000, 0x73);
        cart.write_rom(0x4000, 8);
        cart.write_rom(0x6000, 0);
        cart.write_rom(0x6000, 1);
        assert_eq!(
            cart.read_ram(0xa000, 0x71),
            if mapper.has_mbc3_clock() { 0 } else { 0xff }
        );
        assert_eq!(cart.rtc_snapshot().is_some(), mapper.has_mbc3_clock());
    }
}

fn write_clock(cart: &mut GbCart, select: u8, value: u8) {
    cart.write_rom(0x4000, select);
    cart.write_ram(0xa000, value);
}

#[test]
fn rtc_latch_is_exact_live_writes_are_masked_and_halt_preserves_phase() {
    let mut cart = cart(MapperKind::Mbc3Rtc, 2, 0, true);
    cart.write_rom(0, 0x0a);
    write_clock(&mut cart, 8, 0xfc);
    cart.write_rom(0x6000, 1);
    assert_eq!(cart.read_ram(0xa000, 0x41), 0);
    cart.write_rom(0x6000, 0);
    cart.write_rom(0x6000, 0x81);
    cart.write_rom(0x6000, 1);
    assert_eq!(cart.read_ram(0xa000, 0x41), 0);
    cart.write_rom(0x6000, 0);
    cart.write_rom(0x6000, 1);
    assert_eq!(cart.read_ram(0xa000, 0x41), 60);

    cart.tick_rtc(SECOND / 2);
    write_clock(&mut cart, 9, 0xfe);
    write_clock(&mut cart, 12, 0x40);
    cart.tick_rtc(6 * SECOND);
    cart.advance_rtc_offline(u64::MAX);
    assert_eq!(u64::from(cart.rtc_snapshot().unwrap().phase), SECOND / 2);
    write_clock(&mut cart, 12, 0);
    cart.tick_rtc(SECOND / 2);
    assert_eq!(cart.rtc_snapshot().unwrap().live, [61, 62, 0, 0, 0]);
    write_clock(&mut cart, 8, 63);
    cart.tick_rtc(SECOND - 1);
    assert_eq!(cart.rtc_snapshot().unwrap().live[0], 63);
    cart.tick_rtc(1);
    assert_eq!(cart.rtc_snapshot().unwrap().live[..2], [0, 62]);
    assert_eq!(cart.rtc_snapshot().unwrap().latched[0], 60);
    cart.write_rom(0, 0);
    assert_eq!(cart.read_ram(0xa000, 0x41), 0x41);
}

#[test]
fn rtc_rollovers_match_invalid_widths_and_offline_large_deltas() {
    let mut cart = cart(MapperKind::Mbc30Rtc, 2, 0, true);
    for (start, delta, expected) in [
        ([59, 63, 23, 0, 0], 1, [0, 0, 23, 0, 0]),
        ([59, 59, 31, 0, 0], 1, [0, 0, 0, 0, 0]),
        ([59, 59, 23, 255, 0], 1, [0, 0, 0, 0, 1]),
        ([59, 59, 23, 255, 1], 1, [0, 0, 0, 0, 128]),
        ([0, 0, 0, 0, 0], u64::MAX, [15, 0, 7, 137, 128]),
    ] {
        cart.set_rtc_start(RtcSnapshot {
            live: start,
            ..RtcSnapshot::default()
        })
        .unwrap();
        cart.advance_rtc_offline(delta);
        let rtc = cart.rtc_snapshot().unwrap();
        assert_eq!(rtc.live, expected);
        assert_eq!(rtc.latched, [0; 5]);
        cart.reset();
        assert_eq!(cart.rtc_snapshot(), Some(rtc));
    }
}

#[test]
fn mbc5_rumble_and_confirmed_writer_keep_independent_state() {
    let mut cart = cart(MapperKind::Mbc5Rumble, 512, 65536, true);
    cart.write_rom(0x2000, 0);
    cart.write_rom(0x3000, 1);
    assert_eq!(cart.active_rom_banks(), [0, 256]);
    cart.write_rom(0x3000, 0);
    assert_eq!(cart.active_rom_banks(), [0, 0]);
    cart.write_rom(0x0000, 0x1a);
    cart.write_ram(0xa000, 0x41);
    assert!(!cart.battery_dirty());
    cart.write_rom(0x0000, 0x0a);
    cart.write_rom(0x5fff, 0x0f);
    assert_eq!(cart.active_ram_bank(), Some(7));
    assert_eq!(
        cart.rumble_level(0),
        Some(Level::Rumble {
            port: 0,
            motor: RumbleMotor::Strong,
            strength: u16::MAX
        })
    );
    assert!(!cart.battery_dirty());
    cart.write_ram(0xa000, 0x41);
    let first = cart.durable_snapshot().unwrap();
    cart.write_rom(0x4000, 7);
    assert_eq!(cart.durable_snapshot(), Some(first.clone()));
    cart.write_ram(0xa000, 0x42);
    assert_eq!(first.sram[7 * 0x2000], 0x41);
    assert!(!cart.confirm_saved(first.generation));
    let recent = cart.dirty_generation().unwrap();
    assert!(cart.confirm_saved(recent));
    assert_eq!(cart.durable_snapshot(), None);
}

#[test]
fn gbct_snapshot_round_trip_invalidates_stale_save_tokens() {
    let mut cart = cart(MapperKind::Mbc3Rtc, 4, 8192, true);
    cart.write_rom(0, 0x0a);
    cart.write_ram(0xa010, 0xcc);
    cart.tick_rtc(SECOND / 2);
    let booked = cart.durable_snapshot().unwrap();
    let mut saved = cart.scalars();
    let identity = MachineIdentity {
        fingerprint: [0; 16],
        behaviour_epoch: 2,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    let mut synced = Synced::new(cart, NonZeroU64::MIN, &identity).unwrap();
    synced.set_cut(Time::gb(0));
    let mut slot = top_state::Slot::new(&synced, saved);
    top_state::save(&mut synced, &mut slot).unwrap();
    synced.sys.write_ram(0xa010, 0xdd);
    synced.sys.tick_rtc(SECOND);
    top_state::load(&mut synced, &mut slot).unwrap();
    assert_eq!(synced.sys.scalars(), saved);
    assert_eq!(synced.sys.read_ram(0xa010, 0), 0xcc);
    assert!(!synced.sys.confirm_saved(booked.generation));
    assert_ne!(synced.sys.dirty_generation(), Some(booked.generation));
    assert_eq!(synced.sys.durable_snapshot().unwrap().sram[0x10], 0xcc);
    saved.rtc.live[4] = 0xff;
    assert_eq!(synced.sys.restore(&saved), Err(StateError::InvalidScalar));
    assert_eq!(synced.sys.read_ram(0xa010, 0), 0xcc);
}

#[test]
fn mbc5_without_rumble_uses_four_ram_bank_bits() {
    let mut cart = cart(MapperKind::Mbc5, 2, 131_072, false);
    cart.write_rom(0, 0x0a);
    cart.write_rom(0x4000, 8);
    assert_eq!(cart.active_ram_bank(), Some(8));
    cart.write_ram(0xa011, 0x42);
    assert_eq!(cart.ram_bytes()[8 * 0x2000 + 0x11], 0x42);
    assert_eq!(cart.rumble_level(0), None);
    assert_eq!(cart.dirty_generation(), None);
}

#[test]
fn rumble_duty_is_normalized_at_each_field_without_dirtying_the_save() {
    let mut cart = cart(MapperKind::Mbc5Rumble, 2, 8192, true);
    cart.tick_rumble(3);
    cart.write_rom(0x4000, 8);
    cart.tick_rumble(1);
    cart.finish_rumble_field();
    assert_eq!(
        cart.rumble_field_level(0),
        Some(Level::Rumble {
            port: 0,
            motor: RumbleMotor::Strong,
            strength: u16::MAX / 4
        })
    );
    assert_eq!(cart.dirty_generation(), None);
    cart.tick_rumble(1);
    cart.finish_rumble_field();
    assert_eq!(cart.rumble_field_level(0), cart.rumble_level(0));
}

#[test]
fn board_rtc_second_remains_pending_at_an_exclusive_cut() {
    use crate::{
        Play, RunOutcome, System,
        gb::{Gb, GbConfig},
    };

    let mut rom = vec![0; 0x8000];
    rom[0x147] = 0x0f;
    let mut sys = System::<Gb>::gb_power_on(
        GbConfig::dmg_handover(),
        rom.into_boxed_slice(),
        None,
        NonZeroU64::MIN,
    )
    .unwrap();
    sys.gb_set_rtc_start(RtcSnapshot {
        phase: u32::try_from(SECOND - 4).unwrap(),
        ..RtcSnapshot::default()
    })
    .unwrap();
    assert_eq!(
        sys.gb_run_until_video(&mut Play, Time::gb(4), &mut ()),
        RunOutcome::Reached(Time::gb(4))
    );
    assert_eq!(sys.gb_cart().rtc_snapshot().unwrap().live[0], 0);
    assert_eq!(
        sys.gb_run_until_video(&mut Play, Time::gb(5), &mut ()),
        RunOutcome::Reached(Time::gb(5))
    );
    assert_eq!(sys.gb_cart().rtc_snapshot().unwrap().live[0], 1);
}
