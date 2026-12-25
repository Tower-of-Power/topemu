// SPDX-License-Identifier: MPL-2.0
//! The clocks of the families, held against a session of each one.
use std::{io, num::NonZeroU64, path::Path};

use top_content::snes::{SnesLoadOptions, resolve_snes_bytes};
use top_core::snes::cart::Mapper;
use top_host_api::clock::{ClockOrigin, ClockReading, ClockSource, ClockValue, HostInstant};
use top_session::{
    NEOGEO_RTC_KEY, NGP_RTC_KEY, NgpBoot, NgpSession, neogeo_option_schema, ngp_option_schema,
};

use super::*;
use crate::{
    NgpDesktop, RuntimeSession,
    launch::{
        gb::{BootSource, GbDesktop, GbLaunchParams, GbPresentation, tests::synthetic_rom},
        gba::{
            GbaDesktop, GbaEntry, GbaFirmwareSource, GbaLaunchParams, GbaPresentation, overrides,
            resolve_firmware,
        },
    },
    neogeo_desktop,
    snes::{SnesLaunch, build_snes_session_with_rtc, start_rtc},
};

const HOST: ClockChoice = ClockChoice::Host(HostInstant {
    utc: 1_709_211_909,
    offset_seconds: 0,
});

/// A game with a clock of cartridge type `cart_type`.
fn game_boy(cart_type: u8, clock: ClockChoice) -> GbDesktop {
    let rom = synthetic_rom("CLOCKTEST", 0x80, false, cart_type, 0x02);
    let summary = gb::inspect_cartridge(&rom, Some("gbc"), true).unwrap();
    let params = GbLaunchParams {
        profile: gb::GbProfile::DEFAULT_CGB,
        seed: top_core::gb::GbConfig::cgb_handover().seed,
        boot: BootSource::DeterministicHandover,
        board: summary.board_profile(),
        presentation: GbPresentation::default(),
        custom_palette: gb::DEFAULT_CUSTOM_PALETTE,
        palette_auto: true,
        run_ahead: 0,
    };
    GbDesktop::open(params, rom, None, clock).unwrap()
}

/// A cartridge that jumps to itself.
pub(crate) fn advance(cartridge_clock: &str, clock: ClockChoice) -> GbaDesktop {
    let mut rom = vec![0; 0x400];
    rom[..4].copy_from_slice(&0xeaff_fffe_u32.to_le_bytes());
    let bios = resolve_firmware(
        GbaFirmwareSource::Open,
        GbaEntry::DirectCart,
        None,
        Path::new("/nonexistent"),
    )
    .unwrap();
    let params = GbaLaunchParams {
        bios,
        overrides: overrides(None, Some(cartridge_clock)),
        clock,
        presentation: GbaPresentation::default(),
        log_ports: false,
    };
    GbaDesktop::open(params, rom, None, None).unwrap()
}

fn pocket(clock: ClockChoice) -> NgpDesktop {
    let mut cart = vec![0xff; 0x8_0000];
    cart[..64].fill(0);
    cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
    cart[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
    cart[35] = 16;
    cart[36..48].copy_from_slice(b"TOPEMU GAME1");
    cart[64..66].copy_from_slice(&[0x68, 0xfe]);
    let session = NgpSession::boot(NgpBoot {
        model: top_content::firmware::ngp::Role::Ngpc,
        bios: None,
        cartridge: Some(ngp_desktop::cartridge(cart)),
        clock,
        loaded: None,
        factory: false,
        instance: NonZeroU64::MIN,
    })
    .unwrap();
    NgpDesktop::new(session, None)
}

fn super_nintendo(clock: ClockChoice) -> io::Result<top_session::SnesSession> {
    let mut half = vec![0u8; 0x8000];
    half[..2].copy_from_slice(&[0x80, 0xfe]); // BRA to itself
    half[0x7fc0..0x7fd5].copy_from_slice(b"TOPEMU CLOCK TEST    ");
    half[0x7fd5..0x7fd8].copy_from_slice(&[0x20, 0, 5]); // LoROM, 32 KiB
    half[0x7fdc..0x7fe0].copy_from_slice(&[0x55, 0xaa, 0xaa, 0x55]);
    half[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
    let mut content = resolve_snes_bytes(&half, &SnesLoadOptions::default()).unwrap();
    content.board.mapper = Mapper::SharpRtc;
    content.rom = half.iter().copied().cycle().take(5 << 20).collect();
    let chip = snes::cartridge_rtc(content.board.mapper).unwrap();
    let start = start_rtc(chip, None, clock)?;
    Ok(build_snes_session_with_rtc(&content, &SnesLaunch::default(), start).unwrap())
}

fn readings(family: Family, clock: ClockChoice) -> Vec<ClockReading> {
    match family {
        // TAMA5, the one with a date.
        Family::GameBoy | Family::GameBoyColor => game_boy(0xfd, clock).clock_readings(),
        Family::GameBoyAdvance => advance("on", clock).clock_readings(),
        Family::NeoGeo => neogeo_desktop::tests::cabinet(clock).clock_readings(),
        Family::NeoGeoPocket | Family::NeoGeoPocketColor => pocket(clock).clock_readings(),
        Family::Snes => super_nintendo(clock).unwrap().clock_readings(),
        other => panic!("{other:?} has a clock and no session here"),
    }
}

#[test]
fn each_declared_clock_is_in_its_session_and_starts_at_the_fixed_date() {
    for (family, declared) in CLOCKS_WITHOUT_A_ROW {
        let [decl] = declared else {
            panic!("{family:?} has {} clocks", declared.len())
        };
        let ClockKind::Date { fixed } = decl.kind else {
            panic!("{family:?} has no date")
        };
        let [reading] = readings(*family, ClockChoice::Fixed(fixed))[..] else {
            panic!("{family:?} is declared with a clock that its session does not have")
        };
        assert_eq!(reading.path, decl.path, "{family:?}");
        assert_eq!(reading.value, ClockValue::Date(Some(fixed)), "{family:?}");
        let origin = reading.origin.unwrap();
        assert_eq!(origin.source, ClockSource::Fixed, "{family:?}");
    }
}

#[test]
fn a_family_with_a_row_declares_its_clocks_in_its_file() {
    for (place, (family, declared)) in CLOCKS_WITHOUT_A_ROW.iter().enumerate() {
        assert!(runtime(*family).is_none(), "{family:?} has a row now");
        assert_eq!(clocks(*family), *declared, "{family:?} is listed twice");
        assert!(
            CLOCKS_WITHOUT_A_ROW[..place]
                .iter()
                .all(|(other, _)| other != family)
        );
    }
    for (family, runtime) in FAMILIES {
        assert_eq!(clocks(*family), runtime.clocks());
    }
    assert_eq!(clocks(Family::MegaDrive), []);
}

#[test]
fn a_new_clock_with_the_hosts_time_was_never_away() {
    for (family, _) in CLOCKS_WITHOUT_A_ROW {
        let reading = readings(*family, HOST)[0];
        let origin = Some(ClockOrigin {
            source: ClockSource::Host,
            away: None,
            notice: None,
        });
        assert_eq!(reading.origin, origin, "{family:?}");
        // These games set their clock themselves.
        if matches!(
            family,
            Family::GameBoy | Family::GameBoyColor | Family::Snes
        ) {
            continue;
        }
        let ClockValue::Date(Some(date)) = reading.value else {
            panic!("{family:?} shows {:?}", reading.value)
        };
        assert_eq!(date.seconds(), 1_709_211_909, "{family:?}");
    }
}

#[test]
fn a_counter_has_no_date_and_a_game_without_a_clock_has_no_reading() {
    // MBC3 and HuC3.
    for cart_type in [0x10, 0xfe] {
        let [reading] = game_boy(cart_type, HOST).clock_readings()[..] else {
            panic!("{cart_type:#x} has a clock")
        };
        assert_eq!(reading.value, ClockValue::Counter(0), "{cart_type:#x}");
    }
    assert_eq!(game_boy(0x03, HOST).clock_readings(), []);
    assert_eq!(advance("off", HOST).clock_readings(), []);
}

#[test]
fn the_option_for_the_clock_acts_at_the_next_start_and_names_the_fixed_date() {
    for (family, _) in CLOCKS_WITHOUT_A_ROW {
        let option = clock_start_option("test.rtc", *family);
        assert!(option.takes_effect_on_load, "{family:?}");
        assert_eq!(option.default, "host");
        let year = fixed_clock(*family).unwrap().civil().year;
        let [host, fixed] = &option.values[..] else {
            panic!("{family:?} has {} choices", option.values.len())
        };
        assert_eq!((&*host.key, &*fixed.key), ("host", "fixed"));
        assert_eq!(fixed.label, format!("Fixed ({year}-01-01)"));
    }
    for (key, rows) in [
        (gb::GB_RTC_KEY, gb::gb_option_schema().1),
        (gba::GBA_RTC_KEY, gba::gba_option_schema().1),
        (snes::SNES_RTC_KEY, snes::option_schema().1),
        (NEOGEO_RTC_KEY, neogeo_option_schema().1),
        (NGP_RTC_KEY, ngp_option_schema().1),
    ] {
        assert!(top_host_api::clock::is_start_key(key));
        let family = match key {
            NEOGEO_RTC_KEY => Family::NeoGeo,
            NGP_RTC_KEY => Family::NeoGeoPocket,
            _ => Family::Snes,
        };
        let built = clock_start_option(key, family);
        let row: Vec<_> = rows.iter().filter(|row| row.key == key).collect();
        assert_eq!(row.len(), 1);
        // The label carries the date to the page.
        assert_eq!(row[0].values[1].label, built.values[1].label, "{key}");
    }
}
