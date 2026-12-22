// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use super::{NTSC, TdoController as Host, TdoPbusState};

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

const NTSC_GUN: Host = Host::LightGun {
    buttons: 0x11,
    aim: Some([160, 10]),
};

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
