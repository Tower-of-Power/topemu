// SPDX-License-Identifier: MPL-2.0
use super::{
    DST, LOOP, NTSC, TdoController as Host, TdoPbusState, TdoProfile, arm_dma, boot_synthetic,
    digest, dram_word, file_bytes, positional_bytes, run_to, tamper,
};
use crate::{
    System,
    tdo::{Tdo, prelude::*},
};
use top_state::StateError;

const STICK: Host = Host::Flightstick {
    buttons: (1 << 13) | (1 << 10) | (1 << 7) | (1 << 4) | (1 << 3),
    x: 0x155,
    y: 0x2AA,
    throttle: u16::MAX,
};

#[test]
fn live_swap_replaces_the_chain_at_the_next_dma_load() {
    let mut system = boot_synthetic(TdoProfile::Fz1Usa, LOOP);
    assert!(system.tdo_set_pad(7, Some(1 << 11)));
    arm_dma(&mut system, 8);
    let clock = u64::from(system.tdo_timebase().dspp());
    run_to(
        &mut system,
        (super::LOAD_CLOCKS + 6 * super::BIT_CLOCKS) * clock,
    );
    assert!(system.tdo_pbus().bits_shifted() > 0);
    assert!(system.tdo_set_controller(0, Some(STICK)));
    assert!(system.tdo_set_controller(7, None));
    assert!(!system.tdo_set_controller(8, Some(STICK)));
    run_to(&mut system, 60_000 * clock);
    assert_eq!(dram_word(&system, DST + 4), 0x8000_8008);

    arm_dma(&mut system, 12);
    run_to(&mut system, 132_000 * clock);
    assert_eq!(dram_word(&system, DST + 4), 0x017B_0855);
    assert_eq!(dram_word(&system, DST + 8), 0x6AAF_FE8A);
    assert_eq!(dram_word(&system, DST + 12), 0xA0FF_FFFF);
    assert_eq!(system.tdo_pbus().output_command(7), None);
}

const NTSC_GUN: Host = Host::LightGun {
    buttons: 0x11,
    aim: Some([160, 10]),
};
const PAL_GUN: Host = Host::LightGun {
    buttons: 0x11,
    aim: Some([194, 2]),
};
// SDK NTSC counter 26,057 maps to CLIO line 20, dot 390 on the 20 MHz grid.
const NTSC_BEAM: u64 = 15_990 * 21_560;
const PAL_BEAM: u64 = 45_784 * 1_058_400;

fn gun_dma(profile: TdoProfile, gun: Host) -> System<Tdo> {
    let mut system = boot_synthetic(profile, LOOP);
    assert!(system.tdo_set_controller(0, Some(gun)));
    arm_dma(&mut system, 12);
    system
}

#[test]
fn ntsc_optical_latch_changes_only_at_the_beam_edge() {
    let mut system = gun_dma(TdoProfile::Fz1Usa, NTSC_GUN);
    for (cut, column, hit) in [
        (NTSC_BEAM - 1, 389, None),
        (NTSC_BEAM, 389, None),
        (NTSC_BEAM + 1, 390, Some(26_057)),
    ] {
        run_to(&mut system, cut);
        assert_eq!(system.tdo_clio().peek_word(0x0030), column);
        assert_eq!(system.tdo_clio().peek_word(0x0034), 20);
        let gun = system.tdo_pbus().latched[0].gun;
        assert_eq!(gun.hit, hit);
        assert_eq!(gun.armed, hit.is_none().then_some(26_057));
    }
    let clock = u64::from(system.tdo_timebase().dspp());
    run_to(&mut system, 60_000 * clock);
    assert_eq!(dram_word(&system, DST + 4), 0x4D88_0000);
    assert_eq!(dram_word(&system, DST + 8), 0x00FF_FFFF);
    arm_dma(&mut system, 8);
    run_to(&mut system, 120_000 * clock);
    assert_eq!(dram_word(&system, DST + 4), 0x4D88_0CB9);
    assert_eq!(dram_word(&system, DST + 8), 0x3FFF_FFFF);
}

#[test]
fn off_screen_reload_clears_a_previous_capture_on_load() {
    let mut system = gun_dma(TdoProfile::Fz1Usa, NTSC_GUN);
    let clock = u64::from(system.tdo_timebase().dspp());
    run_to(&mut system, 60_000 * clock);
    assert_eq!(system.tdo_pbus().latched[0].gun.hit, Some(26_057));
    assert!(system.tdo_set_controller(
        0,
        Some(Host::LightGun {
            buttons: 1,
            aim: None
        }),
    ));
    arm_dma(&mut system, 8);
    run_to(&mut system, 120_000 * clock);
    assert_eq!(dram_word(&system, DST + 4), 0x4D80_0000);
    assert_eq!(dram_word(&system, DST + 8), 0x00FF_FFFF);
    assert!(!system.tdo_pbus().armed_guns());
}

#[test]
fn pal_beam_capture_precedes_a_tied_load() {
    let mut system = boot_synthetic(TdoProfile::Fz10EuropeAnvil, LOOP);
    assert!(system.tdo_set_controller(0, Some(PAL_GUN)));
    arm_dma(&mut system, 0);
    let clock = u64::from(system.tdo_timebase().dspp());
    let load_start = PAL_BEAM - super::LOAD_CLOCKS * clock;
    run_to(&mut system, load_start);
    tamper(&mut system, |m| {
        let pbus = &mut m.bus.pbus;
        assert!(pbus.next_edge().is_none());
        pbus.exchange_word(load_start, clock, 0, true);
    });

    run_to(&mut system, PAL_BEAM - 1);
    assert_eq!(system.tdo_pbus().latched[0].gun.armed, Some(62_079));
    run_to(&mut system, PAL_BEAM);
    assert_eq!(
        system.tdo_pbus().latched[0].packet[..5],
        [0x4D, 0x88, 0, 0, 0]
    );
    run_to(&mut system, PAL_BEAM + 1);
    assert_eq!(system.tdo_clio().peek_word(0x0030), 472);
    assert_eq!(system.tdo_clio().peek_word(0x0034), 48);
    assert_eq!(
        system.tdo_pbus().latched[0].packet[..5],
        [0x4D, 0x88, 0x1E, 0x4F, 0xFF]
    );
    assert_eq!(system.tdo_pbus().latched[0].gun.armed, Some(62_079));
    assert_eq!(system.tdo_pbus().latched[0].gun.hit, None);
}

#[test]
fn partial_shift_and_armed_or_captured_gun_round_trip_in_all_formats() {
    let mut system = gun_dma(TdoProfile::Fz1Usa, NTSC_GUN);
    let clock = u64::from(system.tdo_timebase().dspp());
    let end = 60_000 * clock;
    for cut in [NTSC_BEAM - 1, NTSC_BEAM, NTSC_BEAM + 1] {
        let mut original = gun_dma(TdoProfile::Fz1Usa, NTSC_GUN);
        run_to(&mut original, cut);
        assert_ne!(original.tdo_pbus().bits_shifted(), 0);
        // Keep a pending topology change and relative input at the same cut.
        assert!(original.tdo_set_controller(
            6,
            Some(Host::Mouse {
                buttons: 1,
                dx: 13,
                dy: -31
            })
        ));
        let expected_state = *original.tdo_pbus();
        let pos = positional_bytes(&original);
        let file = file_bytes(&original);
        let mut slot = original.slot();
        original.save(&mut slot).unwrap();
        run_to(&mut original, end);
        let expected = digest(&original);

        original.load(&mut slot).unwrap();
        assert_eq!(*original.tdo_pbus(), expected_state);
        run_to(&mut original, end);
        assert_eq!(digest(&original), expected);

        let mut scratch = system.state_scratch();
        system.tdo_load_positional(&pos, &mut scratch).unwrap();
        assert_eq!(*system.tdo_pbus(), expected_state);
        run_to(&mut system, end);
        assert_eq!(digest(&system), expected);

        let mut tools = system.tdo_file_tools().unwrap();
        system.tdo_load_file(&file, &mut tools).unwrap();
        assert_eq!(*system.tdo_pbus(), expected_state);
        run_to(&mut system, end);
        assert_eq!(digest(&system), expected);
    }
}

#[test]
fn malformed_optical_and_packet_continuations_are_rejected() {
    let mut system = gun_dma(TdoProfile::Fz1Usa, NTSC_GUN);
    run_to(&mut system, NTSC_BEAM);
    let valid = *system.tdo_pbus();
    let corruptions: [fn(&mut TdoPbusState); 4] = [
        |s: &mut TdoPbusState| s.latched[0].gun.hit = Some(26_057),
        |s: &mut TdoPbusState| s.latched[0].gun.armed = Some(u32::MAX),
        |s: &mut TdoPbusState| s.latched[0].packet[1] |= 2,
        |s: &mut TdoPbusState| s.latched[0].command = 256,
    ];
    for corrupt in corruptions {
        let mut invalid = valid;
        corrupt(&mut invalid);
        assert_eq!(invalid.validate(NTSC), Err(StateError::InvalidScalar));
    }
    tamper(&mut system, |m| {
        m.bus.pbus.latched[0].gun.hit = Some(26_057);
    });
    let mut slot = system.slot();
    system.save(&mut slot).unwrap();
    let pos = positional_bytes(&system);
    let file = file_bytes(&system);

    let mut live = gun_dma(TdoProfile::Fz1Usa, NTSC_GUN);
    let before = digest(&live);
    assert_eq!(live.load(&mut slot), Err(StateError::InvalidScalar));
    let mut scratch = live.state_scratch();
    assert_eq!(
        live.tdo_load_positional(&pos, &mut scratch),
        Err(StateError::InvalidScalar)
    );
    let mut tools = live.tdo_file_tools().unwrap();
    assert!(live.tdo_load_file(&file, &mut tools).is_err());
    assert_eq!(digest(&live), before);
}
