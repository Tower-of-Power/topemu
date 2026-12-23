// SPDX-License-Identifier: MPL-2.0
//! Tier-1 cartridge integration against the pinned Game Boy corpus.

use std::{num::NonZeroU64, path::PathBuf};

use sha1::{Digest, Sha1};
use top_cart::gb::{Image, Options, Provenance, resolve};
use top_core::{
    Play, RunOutcome, System, Time,
    gb::{CartInspect, Gb, GbCart, GbConfig, GbExt, MapperKind, RtcSnapshot},
};
use top_state::MemId;
use top_time::GbTimebase;

const MANIFEST: &str = include_str!("../../../corpus/testroms/gb.sha1");
const RTC3: &str = "rtc3test/rtc3test.gb";
const MBC3: &str = "mbc3-tester/mbc3-tester.gb";

fn verified(path: &str, digest: &str) -> Box<[u8]> {
    let path_on_disk = PathBuf::from(std::env::var_os("TOP_CORPUS_DIR").expect("TOP_CORPUS_DIR"))
        .join("testroms/gb/game-boy-test-roms-v7.0")
        .join(path);
    let bytes = std::fs::read(path_on_disk).unwrap_or_else(|error| panic!("{path}: {error}"));
    let actual = format!("{:x}", Sha1::digest(&bytes));
    assert_eq!(actual, digest, "{path}");
    bytes.into_boxed_slice()
}

fn cart_for(path: &str, expected_mapper: MapperKind) -> GbCart {
    let digest = MANIFEST
        .lines()
        .filter_map(|row| row.split_once("  "))
        .find_map(|(digest, candidate)| (candidate == path).then_some(digest))
        .unwrap();
    let rom = verified(path, digest);
    let found = resolve(Image::Full(&rom), Options::default()).unwrap();
    assert!(matches!(found.profile.provenance, Provenance::FactTable(_)));
    assert_eq!(found.profile.mapper, expected_mapper);
    let forced = resolve(
        Image::Full(&rom),
        Options {
            board_override: Some(top_cart::gb::BoardOverride {
                mapper: MapperKind::RomOnly,
                ram_bytes: 0,
                battery: false,
            }),
            ..Options::default()
        },
    )
    .unwrap();
    assert_eq!(forced.profile.provenance, Provenance::ExplicitOverride);
    assert_eq!(forced.profile.mapper, MapperKind::RomOnly);
    assert_eq!(forced.label, found.label);
    GbCart::with_config(
        found.profile.into(),
        rom,
        None,
        MemId {
            path: [7, 0, 0, 0],
            key: 1,
        },
    )
    .unwrap()
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/gb/game-boy-test-roms-v7.0"]
fn mooneye_mapper_programs_pass() {
    let mut cases = 0;
    for (digest, path) in MANIFEST.lines().filter_map(|row| row.split_once("  ")) {
        if std::path::Path::new(path).extension() != Some("gb".as_ref())
            || !(path.starts_with("mooneye-test-suite/emulator-only/mbc")
                || path.starts_with("mooneye-test-suite-wilbertpol/emulator-only/mbc"))
        {
            continue;
        }
        run_mooneye(verified(path, digest), path);
        cases += 1;
    }
    assert_eq!(cases, 29);
}

fn run_mooneye(rom: Box<[u8]>, path: &str) {
    let mut sys = System::<Gb>::gb_power_on(GbConfig::dmg_handover(), rom, None, NonZeroU64::MIN)
        .unwrap_or_else(|error| panic!("{path}: {error}"));
    let mut slot = sys.slot();
    let seconds = 30 * GbTimebase::TICKS_PER_SECOND;
    let mut tick = 0;
    while tick < seconds {
        tick = (tick + GbTimebase::FIELD).min(seconds);
        assert_eq!(
            sys.run_until(&mut Play, Time::gb(tick), &mut slot),
            RunOutcome::Reached(Time::gb(tick))
        );
        let r = sys.gb_registers();
        let registers = [r.b, r.c, r.d, r.e, r.h, r.l];
        if registers == [3, 5, 8, 13, 21, 34] {
            return;
        }
        assert_ne!(registers, [0x42; 6], "{path}: Mooneye failure signature");
    }
    panic!("{path}: timed out awaiting Mooneye pass signature");
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/gb/game-boy-test-roms-v7.0"]
fn rtc3test_image_exposes_latched_clock_and_carries_days() {
    let mut cart = cart_for(RTC3, MapperKind::Mbc3Rtc);
    cart.set_rtc_start(RtcSnapshot {
        live: [59, 59, 23, 255, 1],
        ..RtcSnapshot::default()
    })
    .unwrap();
    cart.write_rom(0, 0x0a);
    cart.write_rom(0x4000, 0x0c);
    cart.tick_rtc(GbTimebase::TICKS_PER_SECOND);
    assert_eq!(cart.read_ram(0xa000, 0x67), 0);
    cart.write_rom(0x6000, 0);
    cart.write_rom(0x6000, 1);
    assert_eq!(cart.read_ram(0xa000, 0x67), 0x80);
    assert_eq!(cart.rtc_snapshot().unwrap().live, [0, 0, 0, 0, 0x80]);
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/gb/game-boy-test-roms-v7.0"]
fn mbc3_tester_image_maps_all_256_banks_without_rtc() {
    let mut cart = cart_for(MBC3, MapperKind::Mbc30);
    assert!(cart.rtc_snapshot().is_none());
    for register in 0u8..=255 {
        cart.write_rom(0x2000, register);
        let bank = register.max(1);
        assert_eq!(cart.active_rom_banks(), [0, u16::from(bank)]);
        assert_eq!(
            cart.read_rom(0x4000),
            cart.peek_rom_raw(usize::from(bank) * 0x4000)
        );
    }
}
