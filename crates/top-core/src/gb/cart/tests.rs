// SPDX-License-Identifier: MPL-2.0

use alloc::vec;
use core::num::NonZeroU64;
use top_bus::{DevicePath, av::RumbleMotor};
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
        menu_at_start: false,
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
            ..RtcSnapshot::ZERO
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
            at: DevicePath::port(0),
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
            at: DevicePath::port(0),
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
        gb::{Gb, GbConfig, GbExt},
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
        ..RtcSnapshot::ZERO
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

#[test]
fn huc1_writes_sram_in_ram_mode_and_selects_bank_zero() {
    let mut device = cart(MapperKind::Huc1, 64, 32768, true);
    assert_eq!(device.active_rom_banks(), [0, 1]);
    device.write_rom(0x2000, 0x40);
    assert_eq!(device.read_rom(0x4000), 0);
    device.write_rom(0x4000, 7);
    device.write_ram(0xa000, 0x42);
    assert_eq!(device.ram_bytes()[0x6000], 0x42);
    device.write_rom(0, 0xfe);
    assert_eq!(device.read_ram(0xbfff, 0), 0xc0);
    device.set_ir_input(true);
    assert_eq!(device.read_ram(0xa000, 0), 0xc1);
    device.set_ir_input(false);
    device.write_ram(0xa000, 1);
    assert_eq!(device.ir_output(), Some(true));
    assert_eq!(device.read_ram(0xa000, 0), 0xc1);
    device.write_rom(0, 0);
    assert_eq!(device.read_ram(0xa000, 0), 0x42);
}

fn huc_command(device: &mut GbCart, command: u8) -> u8 {
    device.write_rom(0, 0xb);
    device.write_ram(0xa000, command);
    device.write_rom(0, 0xd);
    assert_eq!(device.read_ram(0xa000, 0) & 1, 1);
    device.write_ram(0xa000, 0xfe);
    device.write_rom(0, 0xc);
    device.read_ram(0xa000, 0)
}

fn huc_seek(device: &mut GbCart, index: u8) {
    huc_command(device, 0x40 | (index & 15));
    huc_command(device, 0x50 | (index >> 4));
}

#[test]
fn huc3_commits_mailbox_ticks_clock_and_emits_tone() {
    let mut device = cart(MapperKind::Huc3, 128, 32768, true);
    device.write_rom(0x2000, 0x85);
    assert_eq!(device.read_rom(0x4000), 5);
    device.write_rom(0x4000, 3);
    device.write_ram(0xa000, 0);
    assert_eq!(device.read_ram(0xa000, 0), 0xff);
    device.write_rom(0, 0xa);
    device.write_ram(0xa000, 0x44);
    device.write_rom(0, 0);
    assert_eq!(device.read_ram(0xa000, 0), 0x44);
    device.write_rom(0, 0xe);
    device.write_ram(0xa000, 1);
    assert_eq!(device.ir_output(), Some(true));
    device.set_ir_input(true);
    assert_eq!(device.read_ram(0xa000, 0), 1);

    device.write_rom(0, 0xb);
    device.write_ram(0xa000, 0x62);
    device.write_rom(0, 0xc);
    assert_eq!(device.read_ram(0xa000, 0), 0x80);
    assert_eq!(huc_command(&mut device, 0x62), 0xe1);
    huc_seek(&mut device, 0x26);
    huc_command(&mut device, 0x33);
    huc_command(&mut device, 0x31);
    huc_command(&mut device, 0x6e);
    assert_eq!(device.take_tone(), None);
    huc_command(&mut device, 0x6e);
    assert_eq!(device.take_tone(), Some(3));

    device.tick_rtc(59 * SECOND);
    assert_eq!(device.scalars.huc.mcu[0x10], 0);
    device.advance_rtc_offline(61);
    huc_command(&mut device, 0x60);
    huc_seek(&mut device, 0);
    assert_eq!(huc_command(&mut device, 0x10), 0x92);

    let epoch = 1_800_000_000;
    let encoded = device.durable_now().encode(epoch).unwrap();
    let mut loaded = cart(MapperKind::Huc3, 128, 32768, true);
    let report = loaded.import_durable(&encoded).unwrap();
    assert_eq!((report.warning, report.stamp), (None, Some(epoch)));
    assert_eq!(loaded.scalars.huc.mcu, device.scalars.huc.mcu);
    assert_eq!(loaded.ram_bytes(), device.ram_bytes());
    assert!(!loaded.battery_dirty());
}

fn tama_reg(device: &mut GbCart, index: u8, value: u8) {
    device.write_ram(0xbfff, index);
    device.write_ram(0xbffe, value);
}

fn tama_command(device: &mut GbCart, mode: u8, addr: u8, payload: u8) {
    tama_reg(device, 4, payload & 15);
    tama_reg(device, 5, payload >> 4);
    tama_reg(device, 6, (mode << 1) | (addr >> 4));
    tama_reg(device, 7, addr & 15);
}

fn tama_result(device: &mut GbCart) -> u8 {
    device.write_ram(0xa001, 0xc);
    let low = device.read_ram(0xa000, 0) & 15;
    device.write_ram(0xa001, 0xd);
    let high = device.read_ram(0xa000, 0) & 15;
    low | (high << 4)
}

#[test]
fn tama5_banks_saves_and_rolls_over_leap_day() {
    let mut device = cart(MapperKind::Tama5, 32, 32, true);
    assert_eq!(device.active_rom_banks(), [0, 0]);
    tama_reg(&mut device, 1, 1);
    tama_reg(&mut device, 0, 9);
    assert_eq!(device.read_rom(0x4000), 25);
    device.write_rom(0x2000, 4);
    assert_eq!(device.read_ram(0xa001, 0), 0xff);
    device.write_ram(0xa001, 0xa);
    assert_eq!(device.read_ram(0xa000, 0), 0xf1);
    tama_command(&mut device, 0, 31, 0xc7);
    tama_command(&mut device, 1, 31, 0);
    assert_eq!(tama_result(&mut device), 0xc7);

    tama_command(&mut device, 4, 4, 0xb2);
    tama_command(&mut device, 4, 5, 2);
    assert_eq!(tama_result(&mut device), 0x0b);
    tama_command(&mut device, 4, 1, 2);
    assert_eq!(tama_result(&mut device), 0);
    tama_command(&mut device, 4, 0, 0x87);
    tama_command(&mut device, 4, 0, 0x28);
    tama_command(&mut device, 4, 0, 0x29);
    tama_command(&mut device, 2, 4, 0x59);
    tama_command(&mut device, 2, 5, 0x23);
    tama_command(&mut device, 2, 1, 0);
    device.tick_rtc(60 * SECOND);
    tama_command(&mut device, 4, 1, 7);
    assert_eq!(tama_result(&mut device), 9);
    tama_command(&mut device, 2, 7, 0);
    assert_eq!(tama_result(&mut device), 0);
    let epoch = 1_800_000_000;
    let encoded = device.durable_snapshot().unwrap().encode(epoch).unwrap();
    assert_eq!(encoded.len(), 72);
    let mut loaded = cart(MapperKind::Tama5, 32, 32, true);
    loaded.import_durable(&encoded).unwrap();
    loaded.advance_rtc_offline(86400);
    assert!(!loaded.battery_dirty());
    assert_eq!(loaded.ram_bytes()[31], 0xc7);
    assert_eq!(loaded.scalars.tama5.clock.pages[7..10], [1, 0, 3]);
    tama_command(&mut loaded, 2, 0, 0);
    let halted = loaded.scalars.tama5.clock;
    loaded.advance_rtc_offline(u64::MAX);
    assert_eq!(loaded.scalars.tama5.clock, halted);
}

fn flash_unlock(device: &mut GbCart, command: u8) {
    device.write_rom(0x5555, 0xaa);
    device.write_rom(0x6aaa, 0x55);
    device.write_rom(0x5555, command);
}

fn flash_program_setup(device: &mut GbCart) {
    device.write_rom(0x0c00, 1);
    device.write_rom(0x2800, 8);
    device.write_rom(0x3800, 8);
    device.write_rom(0x3000, 1);
    flash_unlock(device, 0xa0);
}

#[test]
fn mbc6_split_banks_and_flash_page_survive_a_savestate() {
    let mut device = cart(MapperKind::Mbc6, 64, 32768, true);
    device.write_rom(0x3000, 6);
    assert_eq!(device.read_rom(0x6000), 3);
    device.write_rom(0, 0x0a);
    device.write_rom(0x0400, 2);
    device.write_rom(0x0800, 4);
    device.write_ram(0xa001, 0x12);
    device.write_ram(0xb001, 0x54);
    assert_eq!(device.ram_bytes()[0x2001], 0x12);
    assert_eq!(device.ram_bytes()[0x4001], 0x54);
    device.write_rom(0x2800, 8);
    assert_eq!(device.read_rom(0x4000), 0xff);
    flash_program_setup(&mut device);
    device.write_rom(0x3000, 17);
    device.write_rom(0x6000, 0x37);

    let identity = MachineIdentity {
        fingerprint: [0; 16],
        behaviour_epoch: 2,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    let saved = device.scalars();
    let mut synced = Synced::new(device, NonZeroU64::MIN, &identity).unwrap();
    synced.set_cut(Time::gb(0));
    let mut slot = top_state::Slot::new(&synced, saved);
    top_state::save(&mut synced, &mut slot).unwrap();
    synced.sys.write_rom(0x6000, 0);
    synced.sys.write_rom(0x6000, 0xf0);
    assert_eq!(synced.sys.read_rom(0x6000), 0x37);
    top_state::load(&mut synced, &mut slot).unwrap();
    assert_eq!(synced.sys.scalars(), saved);
    assert_eq!(synced.sys.read_rom(0x6000), 0xff);
    synced.sys.write_rom(0x6000, 0);
    assert_eq!(synced.sys.read_rom(0x6000) & 0x80, 0x80);
    synced.sys.write_rom(0x6000, 0xf0);
    let encoded = synced.sys.durable_snapshot().unwrap().encode(0).unwrap();
    let mut copy = cart(MapperKind::Mbc6, 64, 32768, true);
    copy.import_durable(&encoded).unwrap();
    assert_eq!(copy.ram_bytes()[0x4001], 0x54);
    assert_eq!(copy.flash_and_hidden()[17 * 0x2000], 0x37);
    let mut invalid = saved;
    invalid.mbc6.rom_banks[0] = 128;
    assert_eq!(synced.sys.restore(&invalid), Err(StateError::InvalidScalar));
    assert_eq!(
        copy.import_durable(&encoded[..encoded.len() - 1]),
        Err(CartError::InvalidDurableSave)
    );
}

#[test]
fn mbc6_id_protection_and_chip_erase() {
    let mut device = cart(MapperKind::Mbc6, 2, 32768, true);
    flash_program_setup(&mut device);
    device.write_rom(0x4000, 0);
    device.write_rom(0x4000, 0);
    assert_eq!(device.read_rom(0x4000) & 0x10, 0x10);
    device.write_rom(0x4000, 0xf0);
    flash_unlock(&mut device, 0x90);
    assert_eq!(device.read_rom(0x4000), 0xc2);
    assert_eq!(device.read_rom(0x4001), 0x81);
    device.write_rom(0x4000, 0xf0);
    device.write_rom(0x1000, 1);
    flash_unlock(&mut device, 0x60);
    flash_unlock(&mut device, 0x20);
    assert!(device.scalars.mbc6.protected);
    device.reset();
    assert!(device.scalars.mbc6.protected);
    device.write_rom(0x1000, 1);
    flash_program_setup(&mut device);
    device.write_rom(0x4000, 0xf0);
    flash_unlock(&mut device, 0x60);
    flash_unlock(&mut device, 0x40);
    assert!(!device.scalars.mbc6.protected);
    device.write_rom(0x4000, 0xf0);
    flash_unlock(&mut device, 0xa0);
    device.write_rom(0x4000, 0x51);
    device.write_rom(0x4000, 0);
    device.write_rom(0x4000, 0xf0);
    assert_eq!(device.read_rom(0x4000), 0x51);
    flash_unlock(&mut device, 0x80);
    flash_unlock(&mut device, 0x10);
    device.write_rom(0x4000, 0xf0);
    assert_eq!(device.read_rom(0x4000), 0xff);
}

#[test]
fn mmm01_menu_layout_and_one_way_lock_masks() {
    let mut device = cart(MapperKind::Mmm01, 8, 32768, true);
    assert_eq!(device.active_rom_banks(), [6, 7]);
    assert_eq!(device.read_rom(0), 6);
    let mut legacy = GbCart::with_config(
        GbCartConfig {
            menu_at_start: true,
            ..device.config()
        },
        Box::from(device.rom()),
        None,
        RAM,
    )
    .unwrap();
    assert_eq!(legacy.read_rom(0), 0);
    assert_eq!(legacy.read_rom(0x4000), 1);
    legacy.write_rom(0, 0x40);
    assert_eq!(legacy.read_rom(0), 2);

    device.write_rom(0x2000, 4);
    device.write_rom(0x6000, 0x38);
    device.write_rom(0x4000, 2);
    device.write_rom(0, 0x6a);
    assert_eq!(device.active_rom_banks(), [4, 5]);
    device.write_rom(0x2000, 0);
    device.write_rom(0x4000, 0);
    assert_eq!(device.active_rom_banks(), [4, 5]);
    assert_eq!(device.active_ram_bank(), Some(2));
    device.write_rom(0, 0);
    assert_eq!(device.active_rom_banks(), [4, 5]);
    device.reset();
    assert_eq!(device.active_rom_banks(), [6, 7]);
}

#[test]
fn address_latch_and_one_shot_multicarts_map_both_windows() {
    let mut wisdom = cart(MapperKind::WisdomTree, 8, 0, false);
    wisdom.write_rom(0x7f02, 0x55);
    assert_eq!(wisdom.active_rom_banks(), [4, 5]);
    let mut m161 = cart(MapperKind::M161, 8, 0, false);
    m161.write_rom(0x6000, 0xfb);
    m161.write_rom(0, 0);
    assert_eq!(m161.active_rom_banks(), [6, 7]);
    m161.reset();
    assert_eq!(m161.active_rom_banks(), [0, 1]);
}

#[test]
fn sachen_scrambles_header_with_one_or_two_unlock_stages() {
    for mapper in [MapperKind::SachenMmc1, MapperKind::SachenMmc2] {
        let mut rom = vec![0; 0x10_0000];
        rom[0x190] = 0x55;
        rom[0x110] = 0x33;
        let ram_bytes = if mapper == MapperKind::SachenMmc2 {
            8192
        } else {
            0
        };
        let mut device = GbCart::with_config(
            GbCartConfig {
                mapper,
                ram_bytes,
                ..cart(mapper, 64, 0, false).config()
            },
            rom.into_boxed_slice(),
            None,
            RAM,
        )
        .unwrap();
        assert_eq!(device.read_rom(0x102), 0x55);
        if mapper == MapperKind::SachenMmc2 {
            device.observe_bus(0xc000, false);
            device.write_ram(0xa000, 0x37);
            assert_eq!(device.read_ram(0xa000, 0), 0x37);
        }
        for _ in 0..48 {
            device.observe_bus(0x102, true);
        }
        assert_eq!(device.read_rom(0x102), 0x55);
        device.observe_bus(0x102, true);
        assert_eq!(device.read_rom(0x102), 0x33);
        device.write_rom(0, 0x20);
        assert_eq!(device.active_rom_banks(), [0, 1]);
        device.write_rom(0x2000, 0x30);
        device.write_rom(0, 0x20);
        device.write_rom(0x4000, 0x30);
        device.write_rom(0x2000, 2);
        assert_eq!(device.active_rom_banks(), [32, 34]);
    }
}

#[test]
fn li_cheng_and_bbd_family_register_decoding() {
    let mut li_cheng = cart(MapperKind::LiCheng, 8, 8192, false);
    li_cheng.write_rom(0x2100, 2);
    li_cheng.write_rom(0x2101, 7);
    assert_eq!(li_cheng.read_rom(0x4000), 2);
    for mapper in [MapperKind::Bbd, MapperKind::Hitek] {
        let mut device = cart(mapper, 8, 8192, false);
        device.write_rom(0x2001, 0);
        device.write_rom(0x2080, 0);
        device.write_rom(0x2100, 3);
        assert_eq!(device.read_rom(0x4000), 3);
        device.write_rom(0x0300, 0x0a);
        assert_eq!(device.ram_enabled(), mapper == MapperKind::Bbd);
        device.restore(&device.scalars()).unwrap();
    }
}

#[test]
fn nt_old_multicart_base_bank_width_and_rumble() {
    for (mapper, expected) in [(MapperKind::NtOld1, 3), (MapperKind::NtOld2, 35)] {
        let mut device = cart(mapper, 128, 8192, false);
        device.write_rom(0x5001, 0x88);
        device.write_rom(0x2000, 0x23);
        assert_eq!(device.active_rom_banks(), [16, 16 + expected]);
        device.write_rom(0, 0x1a);
        assert!(device.ram_enabled());
        device.write_rom(0x4000, 2);
        let rumble = device.rumble_level(0);
        let on = Level::Rumble {
            at: DevicePath::port(0),
            motor: RumbleMotor::Strong,
            strength: u16::MAX,
        };
        assert_eq!(rumble, (mapper == MapperKind::NtOld2).then_some(on));
    }
}

#[test]
fn nt_new_split_banks_and_sintax_xor_are_window_local() {
    let mut nt = cart(MapperKind::NtNew, 8, 8192, false);
    nt.write_rom(0x1400, 0);
    nt.write_rom(0x2000, 0);
    nt.write_rom(0x2400, 6);
    assert_eq!(nt.read_rom(0x4000), 1);
    assert_eq!(nt.read_rom(0x6000), 3);
    let mut sintax = cart(MapperKind::Sintax, 8, 8192, true);
    sintax.write_rom(0x7040, 0xe7);
    sintax.write_rom(0x2000, 6);
    assert_eq!(sintax.read_rom(0), 0);
    assert_eq!(sintax.read_rom(0x4000), 6 ^ 0xe7);
    sintax.write_rom(0x5010, 0xf);
    assert_eq!(sintax.read_rom(0x4000), 6 ^ 0xe7);

    for device in [&mut nt, &mut sintax] {
        let saved = device.scalars();
        device.reset();
        device.restore(&saved).unwrap();
        assert_eq!(device.scalars(), saved);
        let mut invalid = saved;
        invalid.huc.mcu[0] = 16;
        assert_eq!(device.restore(&invalid), Err(StateError::InvalidScalar));
    }
}

#[test]
fn mbc6_hidden_flash_is_independent_of_chip_erase() {
    let mut device = cart(MapperKind::Mbc6, 2, 32768, true);
    device.write_rom(0x1000, 1);
    flash_program_setup(&mut device);
    device.write_rom(0x4000, 0xf0);
    flash_unlock(&mut device, 0x60);
    flash_unlock(&mut device, 0xe0);
    device.write_rom(0x6010, 0x5b);
    device.write_rom(0x6010, 0);
    device.write_rom(0x4000, 0xf0);
    flash_unlock(&mut device, 0x80);
    flash_unlock(&mut device, 0x10);
    device.write_rom(0x4000, 0xf0);
    flash_unlock(&mut device, 0x77);
    flash_unlock(&mut device, 0x77);
    assert_eq!(device.read_rom(0x6010), 0x5b);
    device.write_rom(0x4000, 0xf0);
    flash_unlock(&mut device, 0x60);
    flash_unlock(&mut device, 0x04);
    device.write_rom(0x4000, 0xf0);
    flash_unlock(&mut device, 0x77);
    flash_unlock(&mut device, 0x77);
    assert_eq!(device.read_rom(0x6010), 0xff);
}

#[test]
fn mmm01_multiplex_routes_rom_and_ram_to_different_latches() {
    let mut device = cart(MapperKind::Mmm01, 128, 32768, false);
    device.write_rom(0x2000, 0x40);
    device.write_rom(0x4000, 3);
    device.write_rom(0x6000, 0x40);
    device.write_rom(0, 0x5a);
    assert_eq!(device.active_rom_banks(), [32, 97]);
    assert_eq!(device.active_ram_bank(), Some(2));
    device.write_rom(0x6000, 1);
    assert_eq!(device.active_rom_banks(), [96, 97]);
    device.write_rom(0x4000, 0);
    assert_eq!(device.active_rom_banks(), [32, 33]);
    assert_eq!(device.active_ram_bank(), Some(2));
}

fn camera_set_uniform_dither(device: &mut GbCart, r0: u8, r1: u8, r2: u8) {
    device.write_rom(0x4000, 0x10);
    for cell in 0..16u16 {
        let base = 0xa006 + cell * 3;
        device.write_ram(base, r0);
        device.write_ram(base + 1, r1);
        device.write_ram(base + 2, r2);
    }
}

fn camera_read_shade(device: &GbCart, x: usize, y: usize) -> u8 {
    let tile_x = x / 8;
    let tile_y = y / 8;
    let row = y % 8;
    let shift = 7 - (x % 8);
    let offset = 0x0100 + (tile_y * 16 + tile_x) * 16 + row * 2;
    let ram = device.ram_bytes();
    let lo = (ram[offset] >> shift) & 1;
    let hi = (ram[offset + 1] >> shift) & 1;
    (hi << 1) | lo
}

#[test]
fn pocket_camera_banking_ram_vs_reg_mode_and_busy_lockout() {
    let mut device = cart(MapperKind::Camera, 64, 131_072, true);
    let features = device.cartridge_features();
    assert!(features.camera && features.battery && features.sram_bytes == 131_072);
    assert_eq!(device.active_rom_banks(), [0, 1]);
    device.write_rom(0x2000, 0);
    assert_eq!(device.active_rom_banks(), [0, 0]);
    device.write_rom(0x2000, 0x7f);
    assert_eq!(device.active_rom_banks(), [0, 63]);

    // SRAM reads work without RAMG == $xA; writes require RAMG == $xA.
    assert!(!device.ram_enabled());
    assert_eq!(device.active_ram_bank(), Some(0));
    assert_eq!(device.read_ram(0xa000, 0x55), 0xff);
    device.write_ram(0xa000, 0x42);
    assert_eq!(device.read_ram(0xa000, 0x55), 0xff);
    assert!(!device.battery_dirty());
    device.write_rom(0x0000, 0xfa);
    assert!(device.ram_enabled());
    device.write_ram(0xa000, 0x42);
    assert_eq!(device.read_ram(0xa000, 0x55), 0x42);
    assert!(device.battery_dirty());
    device.confirm_battery();

    // Bit 4 of $4000-$5FFF maps CAM registers mirrored every $80 bytes;
    // only $00 is readable (bits 2..0), and RAMG does not gate CAM registers.
    device.write_rom(0x0000, 0x00);
    device.write_rom(0x4000, 0x10);
    assert_eq!(device.active_ram_bank(), None);
    assert!(!device.ram_enabled());
    device.write_ram(0xa001, 0x1f); // N=0, gain=31
    device.write_ram(0xa002, 0x00);
    device.write_ram(0xa003, 0x10); // exposure = 16
    assert_eq!(device.read_ram(0xa001, 0x77), 0x00);
    assert_eq!(device.read_ram(0xa081, 0x77), 0x00);
    assert_eq!(device.read_ram(0xa000, 0x77), 0x00);

    // Start capture: expected M-cycles = 32_448 + 512 (N=0) + 16*16 + 0 (phi_half=0) = 33_216.
    device.write_ram(0xa080, 0x05);
    assert!(device.camera_capturing());
    assert_eq!(device.read_ram(0xa000, 0x77), 0x05);
    // Mid-capture cancellation is ignored (bit 0 stays 1).
    device.write_ram(0xa000, 0x00);
    assert_eq!(device.read_ram(0xa000, 0x77) & 1, 1);

    // While capturing, SRAM reads in any bank return $00 and writes are ignored.
    device.write_rom(0x0000, 0x0a);
    device.write_rom(0x4000, 0x00);
    assert_eq!(device.read_ram(0xa000, 0x77), 0x00);
    device.write_ram(0xa000, 0x99);
    device.write_rom(0x4000, 0x03);
    assert_eq!(device.read_ram(0xa000, 0x77), 0x00);

    device.clock_phi(33_215);
    assert!(device.camera_capturing());
    assert_eq!(device.read_ram(0xa000, 0x77), 0x00);

    device.clock_phi(1);
    assert!(!device.camera_capturing());
    assert!(device.battery_dirty());
    device.write_rom(0x4000, 0x00);
    assert_eq!(device.read_ram(0xa000, 0x77), 0x42);
    device.write_rom(0x4000, 0x10);
    assert_eq!(device.read_ram(0xa000, 0x77) & 1, 0);

    // Verify N=1 saves 512 M-cycles and odd phi_half adds 1 M-cycle.
    device.clock_phi(1); // phi_half becomes 1 (33_216 was even)
    device.write_ram(0xa001, 0x80); // N=1
    device.write_ram(0xa002, 0x00);
    device.write_ram(0xa003, 0x00); // exposure = 0
    device.write_ram(0xa000, 0x01);
    device.clock_phi(32_448);
    assert!(device.camera_capturing());
    device.clock_phi(1);
    assert!(!device.camera_capturing());
}

#[test]
fn pocket_camera_sensor_gain_exposure_invert_edge_and_dither() {
    let mut device = cart(MapperKind::Camera, 64, 131_072, true);
    camera_set_uniform_dither(&mut device, 64, 128, 192);

    // Exposure and gain scaling: L8=128 at exposure=$1000 gives ~113 (shade 2) at gain=0
    // and ~213 (shade 0) at gain=31.
    let mid_grey = [128u8; camera::FRAME_PIXELS];
    device.set_camera_frame(&mid_grey);
    device.write_rom(0x4000, 0x10);
    device.write_ram(0xa001, 0x00); // gain=0
    device.write_ram(0xa002, 0x10);
    device.write_ram(0xa003, 0x00);
    device.write_ram(0xa004, 0x00);
    device.write_ram(0xa000, 0x01);
    device.clock_phi(120_000);
    assert_eq!(camera_read_shade(&device, 10, 10), 2);

    device.write_ram(0xa001, 0x1f); // gain=31
    device.write_ram(0xa000, 0x01);
    device.clock_phi(120_000);
    assert_eq!(camera_read_shade(&device, 10, 10), 0);

    // Inversion ($A004 bit 3): zero exposure produces shade 3 normally, shade 0 inverted.
    device.write_ram(0xa002, 0x00);
    device.write_ram(0xa003, 0x00);
    device.write_ram(0xa004, 0x00);
    device.write_ram(0xa000, 0x01);
    device.clock_phi(40_000);
    assert_eq!(camera_read_shade(&device, 0, 0), 3);

    device.write_ram(0xa004, 0x08); // I=1
    device.write_ram(0xa000, 0x01);
    device.clock_phi(40_000);
    assert_eq!(camera_read_shade(&device, 0, 0), 0);

    // 2D edge enhancement boosts an isolated bright pixel relative to flat grey surround.
    let mut impulse = [100u8; camera::FRAME_PIXELS];
    impulse[5 * camera::FRAME_WIDTH + 5] = 140;
    device.set_camera_frame(&impulse);
    device.write_ram(0xa001, 0xe0); // N=1, VH=11 (2D enhancement), gain=0
    device.write_ram(0xa002, 0x10);
    device.write_ram(0xa003, 0x00);
    device.write_ram(0xa004, 0x40); // alpha=2.0, E3=0, I=0
    device.write_ram(0xa000, 0x01);
    device.clock_phi(120_000);
    assert!(camera_read_shade(&device, 5, 5) < camera_read_shade(&device, 5, 6));

    // 1D horizontal filtering responds to horizontal steps while ignoring vertical-only steps.
    let mut step_h = [100u8; camera::FRAME_PIXELS];
    for y in 0..camera::FRAME_HEIGHT {
        for x in 10..camera::FRAME_WIDTH {
            step_h[y * camera::FRAME_WIDTH + x] = 140;
        }
    }
    device.set_camera_frame(&step_h);
    device.write_ram(0xa001, 0x20); // N=0, VH=01 (horizontal), gain=0
    device.write_ram(0xa004, 0x60); // alpha=4.0
    device.write_ram(0xa000, 0x01);
    device.clock_phi(120_000);
    assert_eq!(camera_read_shade(&device, 10, 8), 0);
    assert_eq!(camera_read_shade(&device, 9, 8), 3);

    // 4x4 Bayer threshold matrix selects per-cell shades independently.
    let flat = [128u8; camera::FRAME_PIXELS];
    device.set_camera_frame(&flat);
    device.write_ram(0xa001, 0x00); // gain=0 -> scaled ~113
    device.write_ram(0xa004, 0x00);
    for cy in 0..4u16 {
        for cx in 0..4u16 {
            let base = 0xa006 + (cx + cy * 4) * 3;
            let (r0, r1, r2) = match (cx + cy) & 3 {
                0 => (200, 220, 240), // 113 < 200 -> shade 3
                1 => (50, 200, 240),  // 50 <= 113 < 200 -> shade 2
                2 => (50, 80, 200),   // 80 <= 113 < 200 -> shade 1
                _ => (20, 40, 80),    // 113 >= 80 -> shade 0
            };
            device.write_ram(base, r0);
            device.write_ram(base + 1, r1);
            device.write_ram(base + 2, r2);
        }
    }
    device.write_ram(0xa000, 0x01);
    device.clock_phi(120_000);
    assert_eq!(camera_read_shade(&device, 0, 0), 3);
    assert_eq!(camera_read_shade(&device, 1, 0), 2);
    assert_eq!(camera_read_shade(&device, 2, 0), 1);
    assert_eq!(camera_read_shade(&device, 3, 0), 0);
}

#[test]
fn pocket_camera_latch_isolation_fallback_and_savestate_round_trip() {
    // Capture latches atomically at 0->1; updating host preview mid-capture
    // affects only the subsequent capture.
    let mut device = cart(MapperKind::Camera, 64, 131_072, true);
    camera_set_uniform_dither(&mut device, 64, 128, 192);
    device.write_rom(0x4000, 0x10);
    device.write_ram(0xa001, 0x1f);
    device.write_ram(0xa002, 0x10);
    device.write_ram(0xa003, 0x00);

    device.set_camera_frame(&[255u8; camera::FRAME_PIXELS]);
    device.write_ram(0xa000, 0x01);
    device.clock_phi(10_000);
    device.set_camera_frame(&[0u8; camera::FRAME_PIXELS]);

    // Save mid-capture state into a Slot and verify restore finishes identically.
    let identity = MachineIdentity {
        fingerprint: [0; 16],
        behaviour_epoch: 2,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    let saved = device.scalars();
    let mut synced = Synced::new(device, NonZeroU64::MIN, &identity).unwrap();
    synced.set_cut(Time::gb(0));
    let mut slot = top_state::Slot::new(&synced, saved);
    top_state::save(&mut synced, &mut slot).unwrap();

    synced.sys.clock_phi(110_000);
    assert!(!synced.sys.camera_capturing());
    assert_eq!(camera_read_shade(&synced.sys, 4, 4), 0); // latched bright frame won
    let first_tiles = synced.sys.ram_bytes()[0x0100..0x0f00].to_vec();

    // Triggering again now latches the dark preview submitted during capture 1.
    synced.sys.write_ram(0xa000, 0x01);
    synced.sys.clock_phi(120_000);
    assert_eq!(camera_read_shade(&synced.sys, 4, 4), 3);

    // Restoring mid-capture slot reproduces capture 1 bit-for-bit.
    top_state::load(&mut synced, &mut slot).unwrap();
    assert!(synced.sys.camera_capturing());
    synced.sys.clock_phi(110_000);
    assert_eq!(
        &synced.sys.ram_bytes()[0x0100..0x0f00],
        first_tiles.as_slice()
    );

    // Invalid camera scalar domains are rejected.
    let mut bad = saved;
    bad.camera.rom_bank = 64;
    assert_eq!(synced.sys.restore(&bad), Err(StateError::InvalidScalar));
    let mut bad_ram = saved;
    bad_ram.camera.ram_bank = 16;
    assert_eq!(synced.sys.restore(&bad_ram), Err(StateError::InvalidScalar));

    // Deterministic synthetic fallback when no host frame is attached.
    let mut f1 = cart(MapperKind::Camera, 64, 131_072, true);
    let mut f2 = cart(MapperKind::Camera, 64, 131_072, true);
    for dev in [&mut f1, &mut f2] {
        camera_set_uniform_dither(dev, 64, 128, 192);
        dev.write_rom(0x4000, 0x10);
        dev.write_ram(0xa001, 0x10);
        dev.write_ram(0xa002, 0x10);
        dev.write_ram(0xa000, 0x01);
        dev.clock_phi(120_000);
    }
    assert_eq!(
        &f1.ram_bytes()[0x0100..0x0f00],
        &f2.ram_bytes()[0x0100..0x0f00]
    );
}

fn mbc7_axes(device: &GbCart) -> [u16; 2] {
    [0xa020, 0xa040]
        .map(|reg| u16::from_le_bytes([device.read_ram(reg, 0), device.read_ram(reg + 0x10, 0)]))
}

#[test]
fn mbc7_rom_zero_independent_gates_and_armed_tilt() {
    let mut device = cart(MapperKind::Mbc7, 128, 256, true);
    assert_eq!(device.active_rom_banks(), [0, 1]);
    device.write_rom(0x2000, 0);
    assert_eq!(device.read_rom(0x4000), 0);
    device.write_rom(0x3fff, 0xff);
    assert_eq!(device.active_rom_banks(), [0, 127]);

    device.write_rom(0x5fff, 0x40);
    device.write_rom(0x1fff, 0x1a);
    assert_eq!(device.read_ram(0xa020, 0), 0xff);
    device.write_ram(0xa000, 0x55); // Gate closed.
    device.write_rom(0x1fff, 0x0a);
    device.write_rom(0x4000, 0x41);
    assert!(!device.ram_enabled());
    device.write_rom(0x4000, 0x40);
    assert!(device.ram_enabled());
    device.write_ram(0xa010, 0xaa);
    assert_eq!(mbc7_axes(&device), [0x8000; 2]);

    device.write_ram(0xaf0f, 0x55);
    device.write_ram(0xa11b, 0xaa);
    assert_eq!(mbc7_axes(&device), [0x81d0; 2]);
    device.set_tilt(8192, -8192);
    device.write_ram(0xa010, 0xaa);
    assert_eq!(mbc7_axes(&device), [0x81d0; 2]);
    device.write_ram(0xa000, 0x55);
    assert_eq!(mbc7_axes(&device), [0x8000; 2]);
    device.write_ram(0xa010, 0xaa);
    assert_eq!(mbc7_axes(&device), [0x8240, 0x8160]);
    assert_eq!(device.read_ram(0xb020, 0), 0xff);
    assert_eq!(device.read_ram(0xa060, 0xff), 0);
    assert_eq!(device.read_ram(0xa080, 0), 1);
    assert!(!device.battery_dirty());
    assert_eq!(device.cartridge_features().sram_bytes, 0);
    assert_eq!(device.cartridge_features().eeprom_bytes, 256);
}

fn microwire_bits(device: &mut GbCart, bits: u16, count: u8) {
    for shift in (0..count).rev() {
        let pins = 0x80 | if bits & (1 << shift) == 0 { 0 } else { 2 };
        device.write_ram(0xa080, pins);
        device.write_ram(0xa080, pins | 0x40);
    }
}

fn microwire_command(device: &mut GbCart, frame: u16) {
    device.write_ram(0xa080, 0);
    microwire_bits(device, 0x400 | frame, 11);
}

fn microwire_read(device: &mut GbCart, address: u8) -> u16 {
    microwire_command(device, 0x200 | u16::from(address));
    let mut word = 0;
    for _ in 0..16 {
        microwire_bits(device, 0, 1);
        word = (word << 1) | u16::from(device.read_ram(0xa080, 0) & 1);
    }
    word
}

fn assert_microwire_busy(device: &mut GbCart) {
    assert_eq!(device.read_ram(0xa080, 0) & 1, 0);
    assert_eq!(device.read_ram(0xa080, 0) & 1, 0);
    microwire_bits(device, 0, 1);
    assert_eq!(device.read_ram(0xa080, 0) & 1, 1);
}

#[test]
fn mbc7_microwire_commands_and_address_width() {
    for mapper in [MapperKind::Mbc7, MapperKind::Mbc7Wide] {
        let bytes = mapper.eeprom_bytes();
        let mut device = cart(mapper, 2, bytes, true);
        device.write_rom(0, 0x0a);
        device.write_rom(0x4000, 0x40);

        assert_eq!(microwire_read(&mut device, 0xff), 0xffff);
        microwire_command(&mut device, 0x1ff); // WRITE while disabled
        microwire_bits(&mut device, 0x1234, 16);
        assert_eq!(microwire_read(&mut device, 0xff), 0xffff);
        assert!(!device.battery_dirty());

        microwire_command(&mut device, 0x0ff); // EWEN, low six bits ignored
        microwire_command(&mut device, 0x1ff);
        microwire_bits(&mut device, 0x12, 8);
        device.write_ram(0xa080, 0); // Abort partial write.
        assert!(!device.battery_dirty());
        microwire_command(&mut device, 0x1ff);
        microwire_bits(&mut device, 0x1234, 16);
        assert_microwire_busy(&mut device);
        assert_eq!(microwire_read(&mut device, 0xff), 0x1234);
        assert_eq!(
            microwire_read(&mut device, 0x7f),
            if bytes == 256 { 0x1234 } else { 0xffff }
        );
        assert_eq!(&device.ram_bytes()[bytes - 2..], &[0x34, 0x12]);

        microwire_command(&mut device, 0x3ff); // ERASE
        assert_microwire_busy(&mut device);
        assert_eq!(microwire_read(&mut device, 0xff), 0xffff);
        microwire_command(&mut device, 0x040); // WRAL
        microwire_bits(&mut device, 0xa55a, 16);
        assert_microwire_busy(&mut device);
        assert!(
            device
                .ram_bytes()
                .chunks_exact(2)
                .all(|word| word == [0x5a, 0xa5])
        );

        microwire_command(&mut device, 0x03f); // EWDS
        microwire_command(&mut device, 0x3ff);
        microwire_command(&mut device, 0x040);
        microwire_bits(&mut device, 0, 16);
        microwire_command(&mut device, 0x080); // ERAL, disabled
        assert_eq!(microwire_read(&mut device, 0xff), 0xa55a);
        assert_eq!(microwire_read(&mut device, 0), 0xa55a);

        microwire_command(&mut device, 0x0c0);
        microwire_command(&mut device, 0x080); // ERAL, enabled
        assert_microwire_busy(&mut device);
        assert!(device.ram_bytes().iter().all(|&byte| byte == 0xff));
        assert!(device.durable_snapshot().is_some());
    }
}

#[test]
fn mbc7_state_restores_partial_program_and_pending_tilt() {
    let mut device = cart(MapperKind::Mbc7Wide, 2, 512, true);
    device.write_rom(0, 0x0a);
    device.write_rom(0x4000, 0x40);
    device.set_tilt(i16::MAX, i16::MIN);
    device.write_ram(0xa000, 0x55);
    microwire_command(&mut device, 0x0c0);
    microwire_command(&mut device, 0x1ff);
    microwire_bits(&mut device, 0x87, 8);
    let identity = MachineIdentity {
        fingerprint: [0; 16],
        behaviour_epoch: 2,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    let saved = device.scalars();
    let mut synced = Synced::new(device, NonZeroU64::MIN, &identity).unwrap();
    synced.set_cut(Time::gb(0));
    let mut slot = top_state::Slot::new(&synced, saved);
    top_state::save(&mut synced, &mut slot).unwrap();
    microwire_bits(&mut synced.sys, 0x65, 8);
    let stale = synced.sys.dirty_generation().unwrap();
    synced.sys.set_tilt(0, 0);
    synced.sys.write_ram(0xa010, 0xaa);

    top_state::load(&mut synced, &mut slot).unwrap();
    assert_eq!(synced.sys.scalars(), saved);
    assert!(!synced.sys.confirm_saved(stale));
    assert!(!synced.sys.battery_dirty());
    assert_eq!(&synced.sys.ram_bytes()[510..], &[0xff; 2]);
    microwire_bits(&mut synced.sys, 0x43, 8);
    assert_eq!(microwire_read(&mut synced.sys, 0xff), 0x8743);
    synced.sys.write_ram(0xa010, 0xaa);
    assert_eq!(mbc7_axes(&synced.sys), [0x8390, 0x8010]);
}

#[test]
fn only_a_set_date_or_a_changed_setting_makes_a_clock_dirty() {
    type Step = (fn(&mut GbCart), u32, bool);
    fn huc_write(device: &mut GbCart, index: u8, value: u8) {
        huc_seek(device, index);
        huc_command(device, 0x30 | value);
    }
    let mbc3: &[Step] = &[
        (|c| write_clock(c, 8, 0), 1, true),
        (|c| write_clock(c, 12, 0), 0, false),
        (|c| write_clock(c, 12, 0x40), 0, true),
        (|c| write_clock(c, 12, 0x40), 0, false),
        // It starts again after it stood still.
        (|c| write_clock(c, 12, 0), 1, true),
        (|c| write_clock(c, 12, 1), 1, true),
        (
            |c| {
                c.write_rom(0x6000, 0);
                c.write_rom(0x6000, 1);
            },
            0,
            false,
        ),
    ];
    let huc3: &[Step] = &[
        // The copy on its way in or out, then the counters.
        (|c| huc_write(c, 0, 3), 0, false),
        (|c| _ = huc_command(c, 0x60), 0, false),
        (|c| _ = huc_command(c, 0x61), 1, true),
        (|c| huc_write(c, 0x10, 0), 1, true),
        (|c| huc_write(c, 0x26, 2), 0, true),
        (|c| huc_write(c, 0x26, 2), 0, false),
    ];
    let tama5: &[Step] = &[
        (|c| tama_command(c, 2, 4, 0x30), 1, true),
        (|c| tama_command(c, 4, 0, 0x08), 1, true),
        (|c| tama_command(c, 2, 0, 0), 0, false),
        // The 12 or 24 hours at midnight read the same.
        (|c| tama_command(c, 4, 2, 0x0a), 0, true),
        (|c| tama_command(c, 4, 4, 0x52), 0, true),
        (|c| tama_command(c, 2, 1, 0), 1, true),
    ];
    for (mapper, rom, ram, steps) in [
        (MapperKind::Mbc3Rtc, 2, 0, mbc3),
        (MapperKind::Huc3, 128, 32768, huc3),
        (MapperKind::Tama5, 32, 32, tama5),
    ] {
        let mut device = cart(mapper, rom, ram, true);
        device.write_rom(0, 0x0a);
        for (index, &(step, dates, dirty)) in steps.iter().enumerate() {
            let before = device.date_writes();
            step(&mut device);
            assert_eq!(device.date_writes() - before, dates, "{mapper:?} {index}");
            assert_eq!(device.battery_dirty(), dirty, "{mapper:?} {index}");
            device.confirm_battery();
            device.tick_rtc(90 * SECOND);
            device.advance_rtc_offline(86400);
            assert!(!device.battery_dirty(), "{mapper:?} {index} ticked");
            // A restore of a state sees a set date, and no ticks.
            let now = device.scalars();
            device.restore(&now).unwrap();
            assert!(!device.battery_dirty(), "{mapper:?} {index} restored");
        }
        let now = device.scalars();
        steps[0].0(&mut device);
        device.confirm_battery();
        device.restore(&now).unwrap();
        assert_eq!(device.battery_dirty(), steps[0].1 != 0, "{mapper:?}");
    }
}

#[test]
fn only_tama5_takes_a_date() {
    // 2023-11-14 22:13:20, a Tuesday.
    let date = CivilTime::new(1_700_000_000).unwrap();
    let mut device = cart(MapperKind::Tama5, 32, 32, true);
    device.set_rtc_date(date);
    let pages = device.scalars.tama5.clock.pages;
    assert_eq!(pages[..13], [0, 2, 3, 1, 2, 2, 2, 4, 1, 1, 1, 3, 2]);
    assert_eq!(pages[0x1b], 3);
    assert_eq!((device.date_writes(), device.battery_dirty()), (1, true));
    let mut device = cart(MapperKind::Mbc3Rtc, 2, 0, true);
    let before = device.scalars();
    device.set_rtc_date(date);
    assert_eq!(device.scalars(), before);
}

#[test]
fn the_count_of_date_writes_wraps_inside_a_valid_state() {
    let last = u32::try_from(SECOND - 1).unwrap();
    let mut device = cart(MapperKind::Tama5, 32, 32, true);
    device.set_rtc_date(CivilTime::Y2000);
    device.scalars.rtc_start.as_mut().unwrap().phase = last;
    assert_eq!(device.date_writes(), last);
    let config = device.config();
    GbCart::validate(&device.scalars(), &config).unwrap();
    device.set_rtc_date(CivilTime::Y2000);
    assert_eq!(device.date_writes(), 0);
    GbCart::validate(&device.scalars(), &config).unwrap();

    // Only a cartridge with a clock has the record.
    let plain = cart(MapperKind::Mbc3, 2, 0, true);
    let mut state = plain.scalars();
    state.rtc_start = Some(RtcSnapshot::ZERO);
    assert!(GbCart::validate(&state, &plain.config()).is_err());
}
