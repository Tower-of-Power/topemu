// SPDX-License-Identifier: MPL-2.0
//! The Mobile Adapter GB on one seat of a Game Boy pair, driven by a program
//! that runs on the console. All data is synthetic.
use std::num::NonZeroU64;

use top_core::{
    Play, RunOutcome as CoreOutcome, System,
    gb::{
        Gb, GbConfig, GbExt, GbPairExt,
        pair::{Adapter, Fitting, GbPair, GbPairOptions, GbSeat, Phone, SerialTopology},
    },
};
use top_host_api::Time;

const BLUE: Fitting = Fitting {
    adapter: Adapter::Blue,
    phone: Phone::NoService,
};
const BEGIN_REPLY: &[u8] = b"\x99\x66\x90\x00\x00\x08NINTENDO\x02\xf7";
/// Where the program stores the byte that each transfer returned.
const RECEIVED: u16 = 0xc000;
/// Long enough for every script here.
const END: u64 = 280_000;

/// A Game Boy Color that sends `script` at the fast rate and then stops.
fn console(script: &[u8]) -> System<Gb> {
    let mut rom = vec![0; 0x8000];
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    rom[0x143] = 0x80;
    let code = [
        0x21,
        0x00,
        0xc0, // LD HL,$C000
        0x11,
        0x00,
        0x02, // LD DE,$0200
        0x06,
        u8::try_from(script.len()).unwrap(), // LD B,length
        0x1a,
        0x13, // LD A,(DE) / INC DE
        0xe0,
        0x01,
        0x3e,
        0x83,
        0xe0,
        0x02, // send A with SC = $83
        0xf0,
        0x02,
        0xcb,
        0x7f,
        0x20,
        0xfa, // wait for the end
        0xf0,
        0x01,
        0x22, // LDH A,(SB) / LD (HL+),A
        0x05,
        0x20,
        0xec, // DEC B / JR NZ to LD A,(DE)
        0x18,
        0xfe,
    ];
    rom[0x150..0x150 + code.len()].copy_from_slice(&code);
    rom[0x200..0x200 + script.len()].copy_from_slice(script);
    rom[0x14d] = rom[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
    System::gb_power_on(
        GbConfig::cgb_handover(),
        rom.into_boxed_slice(),
        None,
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn packet(command: u8, data: &[u8]) -> Vec<u8> {
    let mut bytes = vec![command, 0, 0, u8::try_from(data.len()).unwrap()];
    bytes.extend_from_slice(data);
    let sum = bytes.iter().map(|&b| u16::from(b)).sum::<u16>();
    [&[0x99, 0x66], &bytes[..], &sum.to_be_bytes(), &[0x80, 0]].concat()
}

fn begin_script() -> Vec<u8> {
    let mut script = packet(0x10, b"NINTENDO");
    script.extend_from_slice(&[0x4b; 80]);
    script
}

fn pair(script: &[u8], serial: SerialTopology, mobile: Fitting) -> System<GbPair> {
    System::gb_pair_from_seats(
        [console(script), console(script)],
        GbPairOptions {
            serial,
            mobile,
            ..GbPairOptions::default()
        },
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn advance(pair: &mut System<GbPair>, to: u64) {
    assert!(matches!(
        pair.gb_pair_run(&mut Play, Time::gb(to), &mut ()),
        CoreOutcome::Reached(cut) if cut == Time::gb(to)
    ));
}

fn state(pair: &System<GbPair>) -> Vec<u8> {
    let mut bytes = vec![0; pair.gb_pair_state_len()];
    pair.gb_pair_encode(&mut bytes, &mut pair.state_scratch())
        .unwrap();
    bytes
}

fn received(pair: &System<GbPair>, seat: GbSeat, count: usize) -> Vec<u8> {
    (RECEIVED..)
        .take(count)
        .map(|addr| pair.gb_pair_peek(seat, addr))
        .collect()
}

#[test]
fn a_console_opens_a_session_and_its_peer_has_no_adapter() {
    let script = begin_script();
    for seat in GbSeat::ALL {
        let mut pair = pair(&script, SerialTopology::MobileAdapter(seat), BLUE);
        advance(&mut pair, END);
        let bytes = received(&pair, seat, script.len());
        assert_eq!(bytes[..16], [0xd2; 16]);
        assert_eq!(bytes[16..18], [0x88, 0x90]);
        let start = bytes.iter().position(|&byte| byte == 0x99).unwrap();
        assert!(bytes[18..start].iter().all(|&byte| byte == 0xd2));
        assert!(start > 19);
        assert_eq!(&bytes[start..start + 16], BEGIN_REPLY);
        assert_eq!(bytes[start + 16..start + 19], [0x88, 0, 0xd2]);
        assert_eq!(received(&pair, seat.peer(), 18), [0xff; 18]);
    }
}

#[test]
fn cuts_and_reloads_in_the_middle_of_a_byte_change_nothing() {
    let script = begin_script();
    let topology = SerialTopology::MobileAdapter(GbSeat::A);
    let mut whole = pair(&script, topology, BLUE);
    advance(&mut whole, END);
    let mut split = pair(&script, topology, BLUE);
    let mut scratch = split.state_scratch();
    for cut in (0..END).step_by(1_237).skip(1) {
        advance(&mut split, cut);
        let saved = state(&split);
        let mut loaded = pair(&script, topology, BLUE);
        loaded.gb_pair_decode(&saved, &mut scratch).unwrap();
        assert_eq!(state(&loaded), saved);
        split = loaded;
    }
    advance(&mut split, END);
    assert_eq!(state(&split), state(&whole));
}

#[test]
fn a_console_reset_keeps_the_session_of_the_adapter() {
    let script = begin_script();
    let mut pair = pair(&script, SerialTopology::MobileAdapter(GbSeat::A), BLUE);
    advance(&mut pair, END);
    pair.gb_pair_reset(Time::gb(END)).unwrap();
    // The run stops at each delivery cut.
    for _ in 0..2 {
        let cut = pair.gb_pair_next_cut().edge;
        advance(&mut pair, cut);
    }
    let bytes = received(&pair, GbSeat::A, script.len());
    // The session is still open, so the second $10 fails with error 1.
    let failure = b"\x99\x66\xee\x00\x00\x02\x10\x01\x01\x01";
    assert!(bytes.windows(failure.len()).any(|bytes| bytes == failure));
}

#[test]
fn identity_names_the_seat_and_the_fitting_only_while_attached() {
    let script = [0];
    let fingerprint = |serial, mobile| pair(&script, serial, mobile).gb_pair_identity().fingerprint;
    let a = SerialTopology::MobileAdapter(GbSeat::A);
    let b = SerialTopology::MobileAdapter(GbSeat::B);
    let red = Fitting {
        adapter: Adapter::Red,
        ..BLUE
    };
    let bare = Fitting {
        phone: Phone::None,
        ..BLUE
    };
    let all = [(a, BLUE), (b, BLUE), (a, red), (a, bare)].map(|(s, m)| fingerprint(s, m));
    for (i, first) in all.iter().enumerate() {
        assert!(all[i + 1..].iter().all(|second| first != second));
    }
    for serial in [
        SerialTopology::Disconnected,
        SerialTopology::PeerConsole,
        SerialTopology::Printer(GbSeat::A),
    ] {
        assert_eq!(fingerprint(serial, BLUE), fingerprint(serial, red));
    }
}
