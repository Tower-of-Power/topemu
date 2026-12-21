// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use super::{
    DST, LOOP, NTSC, TdoController as Host, TdoPbusState, TdoProfile, arm_dma, boot_synthetic,
    digest, dram_word, file_bytes, positional_bytes, run_to,
};
use crate::{System, tdo::Tdo};
use top_state::StateError;

fn transfer(link: &mut TdoPbusState, wire: &mut u64, send: &[u32]) -> Vec<u32> {
    send.iter()
        .enumerate()
        .map(|(index, &word)| {
            let result = link.exchange_word(*wire, 1, word, index + 1 == send.len());
            while let Some(edge) = link.next_edge() {
                link.advance(edge, 1);
                *wire = edge;
            }
            result
        })
        .collect()
}

#[test]
fn mouse_accumulates_clips_and_consumes_signed_deltas_at_load() {
    let mut link = TdoPbusState::power_on();
    let mut wire = 0;
    for (dx, dy) in [(400, -300), (400, -300)] {
        assert!(link.set_controller(
            0,
            Some(Host::Mouse {
                buttons: 0b0101,
                dx,
                dy
            }),
            NTSC
        ));
    }
    assert_eq!(
        transfer(&mut link, &mut wire, &[0; 2]),
        [u32::MAX, 0x49A8_01FF]
    );
    assert_eq!(
        transfer(&mut link, &mut wire, &[0; 2]),
        [u32::MAX, 0x49A0_0000]
    );
    assert!(link.set_controller(
        0,
        Some(Host::Mouse {
            buttons: 0b0010,
            dx: -2,
            dy: 3
        }),
        NTSC
    ));
    assert_eq!(
        transfer(&mut link, &mut wire, &[0; 2]),
        [u32::MAX, 0x4940_0FFE]
    );
    assert!(link.validate(NTSC).is_ok());
}

const STICK: Host = Host::Flightstick {
    buttons: (1 << 13) | (1 << 10) | (1 << 7) | (1 << 4) | (1 << 3),
    x: 0x155,
    y: 0x2AA,
    throttle: u16::MAX,
};

#[test]
fn flightstick_header_axes_and_button_order() {
    let mut link = TdoPbusState::power_on();
    assert!(link.set_controller(0, Some(STICK), NTSC));
    assert_eq!(
        transfer(&mut link, &mut 0, &[0; 4]),
        [u32::MAX, 0x017B_0855, 0x6AAF_FE8A, 0xA0FF_FFFF]
    );
    assert!(link.validate(NTSC).is_ok());
}

#[test]
fn retail_fighting_stick_and_arcade_pod_have_distinct_framing() {
    let mut link = TdoPbusState::power_on();
    let buttons = (1 << 11) | (1 << 10) | (1 << 8) | (1 << 1) | 1;
    assert!(link.set_controller(0, Some(Host::ArcadeStick { buttons }), NTSC));
    assert!(link.set_controller(
        3,
        Some(Host::ArcadePod {
            buttons,
            cabinet: 0b1_1001
        }),
        NTSC
    ));
    assert_eq!(
        transfer(&mut link, &mut 0, &[0; 3]),
        [u32::MAX, 0x81CC_C1CC, 0x23FF_FFFF]
    );
    assert!(link.validate(NTSC).is_ok());
}

#[test]
fn pad_headphone_route_and_gun_leds_latch_from_the_final_word() {
    let mut link = TdoPbusState::power_on();
    assert!(link.set_controller(2, Some(NTSC_GUN), NTSC));
    let mut wire = 0;
    transfer(&mut link, &mut wire, &[0; 2]);
    for route in 0..4 {
        let command = 0xC0; // Both gun LEDs, immediately upstream of the pad bits.
        transfer(&mut link, &mut wire, &[u32::MAX, (command << 2) | route]);
        let previous = link.output_command(0);
        let _ = link.exchange_word(wire, 1, 0, true);
        let load = wire + super::LOAD_CLOCKS;
        link.advance(load - 1, 1);
        assert_eq!(link.output_command(0), previous);
        link.advance(load, 1);
        assert_eq!(link.output_command(0), Some(route));
        assert_eq!(link.output_command(2), Some(command));
        while let Some(edge) = link.next_edge() {
            link.advance(edge, 1);
            wire = edge;
        }
    }
}

#[test]
fn eight_mixed_slots_shift_without_padding_between_devices() {
    let mut link = TdoPbusState::power_on();
    for (slot, host) in (0..).zip([
        Host::Pad { buttons: 0 },
        Host::Mouse {
            buttons: 1,
            dx: 1,
            dy: -1,
        },
        Host::LightGun {
            buttons: 0x1F,
            aim: None,
        },
        STICK,
        Host::ArcadePod {
            buttons: 0,
            cabinet: 7,
        },
        STICK,
        Host::ArcadeStick { buttons: 1 },
        STICK,
    ]) {
        assert!(link.set_controller(slot, Some(host), NTSC));
    }
    let mut send = [0; 12];
    send[9..].copy_from_slice(&[0x7654_3210, 0xFEDC_BA98, 0x89AB_CDEF]);
    let mut wire = 0;
    assert_eq!(
        transfer(&mut link, &mut wire, &send),
        [
            u32::MAX,
            0x8000_498F,
            0xFC01_4DF8,
            0x0000_0001,
            0x7B08_556A,
            0xAFFE_8AA0,
            0xC000_3401,
            0x7B08_556A,
            0xAFFE_8AA0,
            0x8080_017B,
            0x0855_6AAF,
            0xFE8A_A0FF,
        ]
    );
    transfer(&mut link, &mut wire, &[0]);
    let commands = core::array::from_fn::<_, 8, _>(|slot| {
        link.output_command(u8::try_from(slot).unwrap()).unwrap()
    });
    assert_eq!(
        commands,
        [3, 3, 0xDE, 0x88_9ABC, 0xA9, 0x0F_EDCB, 1, 0xD9_50C8]
    );
    assert!(link.validate(NTSC).is_ok());
}

#[test]
fn eight_flightsticks_fill_the_wire_and_latch_all_192_output_bits() {
    let mut link = TdoPbusState::power_on();
    for slot in 0..8 {
        assert!(link.set_controller(slot, Some(STICK), NTSC));
    }
    let mut wire = 0;
    let words = transfer(&mut link, &mut wire, &[0x1234_5678; 20]);
    let bytes: Vec<_> = words
        .into_iter()
        .skip(1)
        .flat_map(u32::to_be_bytes)
        .collect();
    let (packets, pullup) = bytes.split_at(72);
    assert_eq!(pullup, [0xFF; 4]);
    assert!(
        packets
            .chunks_exact(9)
            .all(|p| p == [1, 0x7B, 8, 0x55, 0x6A, 0xAF, 0xFE, 0x8A, 0xA0])
    );
    transfer(&mut link, &mut wire, &[0]);
    for (slot, command) in (0..).zip([0x34_5678, 0x56_7812, 0x78_1234, 0x12_3456].repeat(2)) {
        assert_eq!(link.output_command(slot), Some(command));
    }
}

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
    let pbus = &mut system.machine.sys.bus.pbus;
    assert!(pbus.next_edge().is_none());
    pbus.exchange_word(load_start, clock, 0, true);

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
    system.machine.sys.bus.pbus.latched[0].gun.hit = Some(26_057);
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
