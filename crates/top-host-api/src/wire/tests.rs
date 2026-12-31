// SPDX-License-Identifier: MPL-2.0
use alloc::{boxed::Box, format, string::ToString, vec, vec::Vec};

use super::*;
use crate::{GB_CAMERA_PIXELS, neogeo::CARD_BYTES};

fn bytes(hex: &str) -> Vec<u8> {
    let digits: Vec<_> = hex.chars().filter(|digit| !digit.is_whitespace()).collect();
    digits
        .chunks(2)
        .map(|pair| {
            u8::from_str_radix(&pair.iter().collect::<alloc::string::String>(), 16).unwrap()
        })
        .collect()
}

fn encode(event: &HostEvent) -> Vec<u8> {
    let mut out = Vec::new();
    encode_event(event, &mut out);
    out
}

fn cut(kind: HostEventKind) -> HostEvent {
    HostEvent { at: None, kind }
}

/// Kind bytes, written by hand from the table in the module.
#[expect(clippy::too_many_lines, reason = "one row per tag")]
fn golden() -> Vec<(HostEventKind, &'static str)> {
    use HostEventKind as K;
    let contact = |code| a8::MatrixContact::from_scan_code(code).unwrap();
    vec![
        (
            K::Pad {
                port: 0x0102_0304,
                buttons: 0x0506,
            },
            "0001 01020304 0506",
        ),
        (
            K::Ps2Byte {
                port: 1,
                byte: 0xf0,
            },
            "0002 00000001 f0",
        ),
        (
            K::TenKey {
                port: 1,
                rows: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
            },
            "0003 00000001 00010203040506070809",
        ),
        (
            K::TapPad {
                ea: true,
                port: 2,
                socket: 3,
                buttons: 0x0405,
            },
            "0004 01 00000002 03 0405",
        ),
        (
            K::Gun {
                port: 1,
                secondary: true,
                input: GunInput {
                    x: 0x0102,
                    y: 0x0304,
                    offscreen: false,
                    buttons: 5,
                },
            },
            "0005 00000001 01 0102 0304 00 05",
        ),
        (
            K::Mouse {
                port: 1,
                dx: -2,
                dy: 3,
                buttons: 4,
            },
            "0006 00000001 fffffffe 00000003 04",
        ),
        (
            K::SaturnKey {
                port: 1,
                code: 0x23,
                down: true,
            },
            "0007 00000001 23 01",
        ),
        (
            K::XbandKey {
                port: 1,
                scan: [0xe0, 0xf0, 1, 2, 3, 4, 5, 6],
            },
            "0008 00000001 e0f0010203040506",
        ),
        (K::SaturnLeds { port: 1, locks: 7 }, "0009 00000001 07"),
        (
            K::Paddle {
                port: 1,
                position: 0x80,
                fire: true,
            },
            "000a 00000001 80 01",
        ),
        (
            K::Trackball {
                port: 1,
                input: TrackballInput {
                    delta: [-1, 2],
                    buttons: 3,
                },
            },
            "000b 00000001 ffff 0002 03",
        ),
        (
            K::ScKeyboard {
                rows: [1, 2, 3, 4, 5, 6, 0x0fff],
                reset: true,
            },
            "000c 0001 0002 0003 0004 0005 0006 0fff 01",
        ),
        (
            K::AtariSwitches {
                reset: true,
                select: false,
                color: true,
                difficulty_a: [false, true],
            },
            "000d 01 00 01 00 01",
        ),
        (
            K::AtariPaddles {
                port: 1,
                resistance: [0x0102, 0x0304],
                fire: [true, false],
            },
            "000e 00000001 0102 0304 01 00",
        ),
        (
            K::AtariDriving {
                port: 1,
                steps: -3,
                fire: true,
            },
            "000f 00000001 fffd 01",
        ),
        (
            K::AtariKeypad {
                port: 1,
                rows: [1, 2, 4, 7],
            },
            "0010 00000001 01020407",
        ),
        (
            K::AtariJoypadExtra {
                port: 1,
                directions: 9,
                fire: false,
                extra: [true, false],
            },
            "0011 00000001 09 00 01 00",
        ),
        (
            K::AtariCompuMateKey {
                column: 9,
                row: 3,
                down: true,
            },
            "0012 09 03 01",
        ),
        (
            K::AtariCompuMateModifiers {
                function: true,
                shift: false,
            },
            "0013 01 00",
        ),
        (
            K::AtariAttach {
                port: 1,
                device: 13,
            },
            "0014 00000001 0d",
        ),
        (K::NeoGeoMahjong { rows: [1, 2, 4] }, "0015 010204"),
        (
            K::AtariMindLink {
                port: 1,
                word: 0x1234,
            },
            "0016 00000001 1234",
        ),
        (K::AtariTape(TapeKey::Cue(5)), "0017 0004 00000005"),
        (
            K::GbRtcStart {
                seat: 1,
                epoch_seconds: 0x0102_0304_0506_0708,
            },
            "0018 01 0102030405060708",
        ),
        (
            K::GbRtcAdvance {
                seat: 1,
                elapsed_seconds: 2,
                anchor_seconds: 3,
            },
            "0019 01 0000000000000002 0000000000000003",
        ),
        (
            K::GbTilt {
                seat: 1,
                x: -2,
                y: 3,
            },
            "001a 01 fffe 0003",
        ),
        (
            K::GbaSensors {
                seat: 1,
                solar: 2,
                gyro_z: 0x0304,
                tilt_x: 0x0506,
                tilt_y: 0x0708,
            },
            "001b 01 02 0304 0506 0708",
        ),
        // Tag 28 carries a picture; see the camera test.
        (K::Reset(ResetKind::PowerOn), "001d 0002"),
        (K::DiscEjected(true), "001e 01"),
        (K::DiscIndex(0x0102_0304), "001f 01020304"),
        (
            K::Option {
                key: "ab".to_string(),
                value: "é".to_string(),
            },
            "0020 0000000000000002 6162 0000000000000002 c3a9",
        ),
        (
            K::Atari5200(a5200::ControllerInput {
                port: 3,
                axes: [1, 2],
                keys: 0x4001,
                lower_fire: true,
                upper_fire: false,
            }),
            "0021 03 0102 4001 01 00",
        ),
        (
            K::Atari8Bit(a8::Input::Key {
                key: a8::Key::Matrix(contact(0x3f)),
                pressed: true,
            }),
            "0022 0001 0001 3f 01",
        ),
        (K::AtariPause { pressed: true }, "0023 01"),
        (K::JagAttach { port: 1, device: 7 }, "0024 00000001 07"),
        (
            K::JagTapSocket {
                port: 1,
                socket: 3,
                connected: true,
            },
            "0025 00000001 03 01",
        ),
        (
            K::JagTapKeypad {
                port: 1,
                socket: 2,
                rows: [4, 3, 2, 1],
            },
            "0026 00000001 02 04030201",
        ),
        (
            K::Activator {
                port: 1,
                sensors: 0x8001,
            },
            "0027 00000001 8001",
        ),
        (
            K::PortDevice {
                port: 1,
                device: 0x0201,
            },
            "0028 00000001 00000201",
        ),
        (
            K::Cheats {
                codes: vec!["a".into(), "bc".into()],
            },
            "0029 0000000000000002 0000000000000001 61 0000000000000002 6263",
        ),
        (
            K::Device {
                path: DevicePath {
                    port: 0x0102_0304,
                    sockets: [5, 6, 0],
                },
                input: DeviceInput {
                    actions: 0x8000_0001,
                    axes: [-1, 65_535, i32::MIN, i32::MAX, 0, 7, 8, 9],
                },
            },
            "002a 01020304 050600 80000001 \
             ffffffff 0000ffff 80000000 7fffffff 00000000 00000007 00000008 00000009",
        ),
        (
            // An empty card slot.
            K::Attach {
                path: DevicePath::port(2),
                device: 0,
            },
            "002b 00000002 000000 00000000",
        ),
        (
            K::Keys {
                path: DevicePath {
                    port: 0x0102_0304,
                    sockets: [5, 6, 0],
                },
                down: KeySet::EMPTY.with(0).with(63).with(64).with(255),
            },
            "002c 01020304 050600 \
             8000000000000001 0000000000000001 0000000000000000 8000000000000000",
        ),
        (
            K::Clock {
                path: DevicePath::CONSOLE,
                act: ClockAct::Set(CivilTime::MAX),
            },
            "002d ffffffff 000000 0001 0000003afff4417f",
        ),
        (
            K::Insert {
                path: DevicePath {
                    port: 0x0102_0304,
                    sockets: [5, 6, 0],
                },
                device: 0x0708_090a,
                medium: bytes("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f")
                    .try_into()
                    .unwrap(),
                image: bytes("fffefdfcfbfaf9f8f7f6f5f4f3f2f1f0efeeedecebeae9e8e7e6e5e4e3e2e1e0")
                    .try_into()
                    .unwrap(),
                protected: true,
                away: 0x0b0c_0d0e_0f10_1112,
            },
            "002e 01020304 050600 0708090a \
             000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f \
             fffefdfcfbfaf9f8f7f6f5f4f3f2f1f0efeeedecebeae9e8e7e6e5e4e3e2e1e0 \
             01 0b0c0d0e0f101112",
        ),
        (
            K::GbBarcodeSwipe {
                seat: 1,
                digits: BarcodeDigits::new(b"0123456789012").unwrap(),
            },
            "002f 01 30313233343536373839303132",
        ),
        (
            K::GbSonarProfile {
                seat: 1,
                samples: SonarSamples::new(&[0x87, 0, 0xff]).unwrap(),
            },
            "0030 01 0000000000000003 8700ff",
        ),
        (
            K::GbMobileService {
                seat: 1,
                event: answer(ServiceAnswer::Data(ServiceData::new(b"ok").unwrap())),
            },
            "0031 01 0003 01020304 0006 0000000000000002 6f6b",
        ),
        (
            K::NeoGeoCabinet(CabinetAct::CardProtect(true)),
            "0032 0004 01",
        ),
        (
            K::GbaCardSwipe {
                seat: 1,
                len: 0x0c80,
                sha256: bytes("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f")
                    .try_into()
                    .unwrap(),
            },
            "0033 01 0000000000000c80 \
             000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
        ),
    ]
}

/// The tags inside a payload.
fn nested() -> Vec<(HostEventKind, &'static str)> {
    use HostEventKind as K;
    let a8 = K::Atari8Bit;
    let key = |key| {
        a8(a8::Input::Key {
            key,
            pressed: false,
        })
    };
    let console = |key| a8(a8::Input::Console { key, pressed: true });
    let attach = |device| a8(a8::Input::Attach { port: 0, device });
    let switch = |switch| K::NeoGeoCabinet(CabinetAct::Press(switch));
    vec![
        (K::AtariTape(TapeKey::Play), "0017 0001"),
        (switch(CabinetSwitch::Coin1), "0032 0001 0001"),
        (switch(CabinetSwitch::Coin2), "0032 0001 0002"),
        (switch(CabinetSwitch::Coin3), "0032 0001 0003"),
        (switch(CabinetSwitch::Coin4), "0032 0001 0004"),
        (switch(CabinetSwitch::Service), "0032 0001 0005"),
        (switch(CabinetSwitch::Test), "0032 0001 0006"),
        (switch(CabinetSwitch::NextGame), "0032 0001 0007"),
        (switch(CabinetSwitch::PreviousGame), "0032 0001 0008"),
        (K::NeoGeoCabinet(CabinetAct::CardOut), "0032 0003"),
        (K::AtariTape(TapeKey::Stop), "0017 0002"),
        (K::AtariTape(TapeKey::Rewind), "0017 0003"),
        (K::Reset(ResetKind::Soft), "001d 0001"),
        (key(a8::Key::Control), "0022 0001 0002 00"),
        (key(a8::Key::Shift), "0022 0001 0003 00"),
        (key(a8::Key::Break), "0022 0001 0004 00"),
        (console(a8::ConsoleKey::Start), "0022 0002 0001 01"),
        (console(a8::ConsoleKey::Select), "0022 0002 0002 01"),
        (console(a8::ConsoleKey::Option), "0022 0002 0003 01"),
        (a8(a8::Input::KeyboardConnected(true)), "0022 0003 01"),
        (
            a8(a8::Input::Paddles(a8::PaddleInput {
                port: 1,
                positions: [2, 3],
                buttons: [false, true],
            })),
            "0022 0004 01 0203 00 01",
        ),
        (
            a8(a8::Input::Joystick(a8::JoystickInput {
                port: 1,
                up: true,
                down: false,
                left: false,
                right: true,
                trigger: true,
            })),
            "0022 0005 01 01 00 00 01 01",
        ),
        (attach(a8::Controller::Empty), "0022 0006 00 0001"),
        (attach(a8::Controller::Joystick), "0022 0006 00 0002"),
        (attach(a8::Controller::Paddles), "0022 0006 00 0003"),
        (attach(a8::Controller::LightGun), "0022 0006 00 0004"),
        (
            a8(a8::Input::LightGun(a8::LightGunInput {
                port: 1,
                x: 128,
                y: 129,
                offscreen: false,
                trigger: true,
            })),
            "0022 0007 01 80 81 00 01",
        ),
        (
            K::Clock {
                path: DevicePath::port(1),
                act: ClockAct::Advance(0x0102_0304_0506_0708),
            },
            "002d 00000001 000000 0002 0102030405060708",
        ),
    ]
}

#[test]
fn every_tag_has_its_golden_bytes() {
    let mut tags = Vec::new();
    for (kind, hex) in golden() {
        let event = cut(kind);
        let expected = bytes(&format!("00 {hex}"));
        tags.push(u16::from_be_bytes([expected[1], expected[2]]));
        assert_eq!(encode(&event), expected, "{event:?}");
        assert_eq!(decode_event(&mut &expected[..]), Ok(event));
    }
    let all: Vec<u16> = (1..=51).filter(|tag| *tag != 28).collect();
    assert_eq!(tags, all);
    for (kind, hex) in nested() {
        let event = cut(kind);
        let expected = bytes(&format!("00 {hex}"));
        assert_eq!(encode(&event), expected, "{event:?}");
        assert_eq!(decode_event(&mut &expected[..]), Ok(event));
    }
}

#[test]
fn a_camera_frame_is_its_seat_and_its_pixels() {
    let mut pixels = Box::new([0_u8; GB_CAMERA_PIXELS]);
    pixels[0] = 1;
    pixels[GB_CAMERA_PIXELS - 1] = 2;
    let mut expected = bytes("00 001c 01");
    expected.extend(pixels.as_slice());
    let event = cut(HostEventKind::GbCameraFrame { seat: 1, pixels });
    assert_eq!(encode(&event), expected);
    assert_eq!(decode_event(&mut &expected[..]), Ok(event));
}

#[test]
fn a_memory_card_is_its_bytes_and_its_tab() {
    let mut image = Box::new([0_u8; CARD_BYTES]);
    image[0] = 1;
    image[CARD_BYTES - 1] = 2;
    let mut expected = bytes("00 0032 0002");
    expected.extend(image.as_slice());
    expected.push(1);
    let event = cut(HostEventKind::NeoGeoCabinet(CabinetAct::CardIn {
        image,
        write_protected: true,
    }));
    assert_eq!(encode(&event), expected);
    assert_eq!(decode_event(&mut &expected[..]), Ok(event));
}

const fn answer(answer: ServiceAnswer) -> ServiceEvent {
    let ticket = 0x0102_0304;
    ServiceEvent::Answer { ticket, answer }
}

#[test]
fn every_event_of_a_phone_service_has_its_bytes() {
    let logged_in = ServiceAnswer::LoggedIn {
        address: [10, 0, 0, 7],
        dns: [[10, 0, 0, 1], [10, 0, 0, 2]],
    };
    for (event, hex) in [
        (ServiceEvent::Ringing, "0001"),
        (ServiceEvent::LineLost, "0002"),
        (answer(ServiceAnswer::Connected), "0003 01020304 0001"),
        (answer(ServiceAnswer::Busy), "0003 01020304 0002"),
        (answer(ServiceAnswer::Failed), "0003 01020304 0003"),
        (
            answer(logged_in),
            "0003 01020304 0004 0a000007 0a000001 0a000002",
        ),
        (
            answer(ServiceAnswer::Address([192, 0, 2, 6])),
            "0003 01020304 0005 c0000206",
        ),
        (
            answer(ServiceAnswer::Data(ServiceData::new(&[]).unwrap())),
            "0003 01020304 0006 0000000000000000",
        ),
        (answer(ServiceAnswer::Closed), "0003 01020304 0007"),
    ] {
        let event = cut(HostEventKind::GbMobileService { seat: 0, event });
        let expected = bytes(&format!("00 0031 00 {hex}"));
        assert_eq!(encode(&event), expected, "{event:?}");
        assert_eq!(decode_event(&mut &expected[..]), Ok(event));
    }
    let full = ServiceData::new(&[0x5a; ServiceData::MAX]).unwrap();
    let event = answer(ServiceAnswer::Data(full));
    let event = cut(HostEventKind::GbMobileService { seat: 0, event });
    assert_eq!(decode_event(&mut &encode(&event)[..]), Ok(event));
    assert_eq!(ServiceData::new(&[0; ServiceData::MAX + 1]), None);
}

#[test]
fn a_sonar_profile_holds_none_to_256_samples() {
    for count in [0, SonarSamples::MAX] {
        let samples = SonarSamples::new(&vec![0x5a; count]).unwrap();
        let event = cut(HostEventKind::GbSonarProfile { seat: 0, samples });
        assert_eq!(decode_event(&mut &encode(&event)[..]), Ok(event));
    }
    assert_eq!(SonarSamples::new(&[0; SonarSamples::MAX + 1]), None);
    for card in [&b"123456789012"[..], b"12345678901234", b"490789205202X"] {
        assert_eq!(BarcodeDigits::new(card), None);
    }
}

#[test]
fn a_time_is_its_domain_tag_and_its_edge() {
    let edge = 0x0102_0304_0506_0708;
    for (at, hex) in [
        (Time::a7800(edge), "01 0011 0102030405060708 001e 00"),
        (Time::arcade(edge), "01 001c 0102030405060708 001e 00"),
    ] {
        let event = HostEvent {
            at: Some(at),
            kind: HostEventKind::DiscEjected(false),
        };
        let expected = bytes(hex);
        assert_eq!(encode(&event), expected);
        assert_eq!(decode_event(&mut &expected[..]), Ok(event));
    }

    // The table repeats the enum's own wire tags.
    for tag in 0..=u16::MAX {
        match DomainId::get(&mut &tag.to_be_bytes()[..]) {
            Ok(domain) => assert_eq!(u16::from(domain as u8), tag),
            Err(error) => assert_eq!(error, WireError::UnknownTag(tag)),
        }
    }
}

#[test]
fn events_follow_each_other_without_padding() {
    let events: Vec<_> = golden().into_iter().map(|(kind, _)| cut(kind)).collect();
    let mut all = Vec::new();
    for event in &events {
        encode_event(event, &mut all);
    }
    let mut rest = &all[..];
    for event in events {
        assert_eq!(decode_event(&mut rest), Ok(event));
    }
    assert!(rest.is_empty());
}

#[test]
fn unknown_and_damaged_events_are_refused() {
    let refused = |hex: &str| decode_event(&mut &bytes(hex)[..]).unwrap_err();
    // Tag 0 is never assigned. Extend this when a tag is added.
    assert_eq!(refused("00 0000"), WireError::UnknownTag(0));
    assert_eq!(
        refused("00 002d 00000000 000000 0003"),
        WireError::UnknownTag(3)
    );
    // The second after the last date.
    assert_eq!(
        refused("00 002d 00000000 000000 0001 0000003afff44180"),
        WireError::Malformed
    );
    assert_eq!(refused("00 0034"), WireError::UnknownTag(52));
    assert_eq!(refused("00 0032 0005"), WireError::UnknownTag(5));
    assert_eq!(refused("00 0032 0001 0009"), WireError::UnknownTag(9));
    // The lists of the service are closed, and its data has 254 bytes at most.
    for bytes in [
        "00 0031 00 0000",
        "00 0031 00 0004",
        "00 0031 00 0003 00000001 0000",
        "00 0031 00 0003 00000001 0008",
        "00 0031 00 0003 00000001 0006 00000000000000ff",
        "00 0031 00 0003 00000001 0006 ffffffffffffffff",
    ] {
        assert_eq!(refused(bytes), WireError::Malformed, "{bytes}");
    }
    assert_eq!(
        refused("00 0031 00 0003 00000001 0006 0000000000000002 6f"),
        WireError::Truncated
    );
    // A letter among the digits of a card, and one sample too many.
    assert_eq!(
        refused("00 002f 00 30313233343536373839303158"),
        WireError::Malformed
    );
    assert_eq!(refused("00 0030 00 0000000000000101"), WireError::Malformed);
    assert_eq!(refused("00 ffff 00"), WireError::UnknownTag(0xffff));
    assert_eq!(refused("00 0017 0005"), WireError::UnknownTag(5));
    assert_eq!(refused("02 001e 00"), WireError::Malformed);
    assert_eq!(refused("00 001e 02"), WireError::Malformed);
    // Matrix codes have six bits.
    assert_eq!(refused("00 0022 0001 0001 40 01"), WireError::Malformed);
    assert_eq!(
        refused("00 0020 0000000000000001 ff 0000000000000000"),
        WireError::Malformed
    );
    assert_eq!(refused("00 0020 ffffffffffffffff"), WireError::Truncated);
    for (kind, _) in golden() {
        let whole = encode(&cut(kind));
        for end in 0..whole.len() {
            assert_eq!(decode_event(&mut &whole[..end]), Err(WireError::Truncated));
        }
    }
}

fn entry(id: &str, kind: EntryKind, class: EnhancementClass) -> Entry {
    Entry {
        id: id.into(),
        kind,
        class,
        value: "v".into(),
        default: false,
        digests: Vec::new(),
    }
}

fn encode_list(entries: &[Entry]) -> Vec<u8> {
    let mut out = Vec::new();
    encode_entries(entries, &mut out);
    out
}

#[test]
fn an_entry_list_has_golden_bytes() {
    let entries = vec![
        Entry {
            value: "ab".into(),
            digests: vec![[0x11; 32], [0x22; 32]],
            ..entry(
                "patch:0",
                EntryKind::ContentPatch,
                EnhancementClass::Content,
            )
        },
        Entry {
            value: "on".into(),
            default: true,
            ..entry(
                "HACK-0001",
                EntryKind::Hack,
                EnhancementClass::Configuration,
            )
        },
    ];
    let expected = bytes(&format!(
        "0000000000000002
         0000000000000007 70617463683a30 04 01 0000000000000002 6162 00
         0000000000000002 {} {}
         0000000000000009 4841434b2d30303031 02 02 0000000000000002 6f6e 01
         0000000000000000",
        "11".repeat(32),
        "22".repeat(32),
    ));
    assert_eq!(encode_list(&entries), expected);
    let mut rest = &expected[..];
    assert_eq!(decode_entries(&mut rest), Ok(entries));
    assert!(rest.is_empty());
    assert_eq!(encode_list(&[]), [0; 8]);
    for end in 0..expected.len() {
        assert_eq!(
            decode_entries(&mut &expected[..end]),
            Err(WireError::Truncated)
        );
    }
}

#[test]
fn entries_are_written_by_class_then_kind_then_id() {
    use EnhancementClass as C;
    use EntryKind as K;
    let sorted = [
        entry("z", K::ContentPatch, C::Content),
        entry("b", K::Option, C::Configuration),
        entry("a", K::Hack, C::Configuration),
        entry("c", K::Hack, C::Configuration),
        entry("a", K::Cheat, C::MachineAltering),
        entry("a", K::FirmwareAlternative, C::MachineAltering),
        entry("a", K::Option, C::FinalPresentation),
        entry("a", K::Pack, C::InformedPresentation),
    ];
    let mut reversed = sorted.to_vec();
    reversed.reverse();
    let encoded = encode_list(&reversed);
    assert_eq!(encoded, encode_list(&sorted));
    assert_eq!(decode_entries(&mut &encoded[..]), Ok(sorted.to_vec()));
}

#[test]
fn unknown_kinds_and_classes_are_refused() {
    let row = |kind: u8, class: u8, default: u8| {
        let mut list = bytes("0000000000000001 0000000000000001 61");
        list.extend([kind, class]);
        list.extend([0; 8]);
        list.push(default);
        list.extend([0; 8]);
        decode_entries(&mut &list[..])
    };
    for tag in 0..=u8::MAX {
        let refused = Err(WireError::UnknownTag(tag.into()));
        match row(tag, 1, 0) {
            Ok(entries) => assert_eq!(entries[0].kind as u8, tag),
            error => assert_eq!(error, refused),
        }
        assert_eq!(row(tag, 1, 0).is_ok(), (1..=6).contains(&tag));
        match row(1, tag, 0) {
            Ok(entries) => assert_eq!(class_byte(entries[0].class), tag),
            error => assert_eq!(error, refused),
        }
        assert_eq!(row(1, tag, 0).is_ok(), (1..=5).contains(&tag));
    }
    assert_eq!(row(1, 1, 2), Err(WireError::Malformed));
    assert_eq!(
        decode_entries(&mut &[0xff; 8][..]),
        Err(WireError::Truncated)
    );
}

/// Appending a domain moves no earlier tag.
#[test]
fn domain_tags_are_the_enum_values() {
    for tag in 0..=31u16 {
        let mut wire = Vec::new();
        tag.put(&mut wire);
        let domain = DomainId::get(&mut wire.as_slice()).unwrap();
        assert_eq!(domain as u16, tag);
        let mut again = Vec::new();
        domain.put(&mut again);
        assert_eq!(again, wire);
    }
    for tag in [32u16, u16::MAX] {
        let mut wire = Vec::new();
        tag.put(&mut wire);
        let refused = DomainId::get(&mut wire.as_slice());
        assert!(matches!(refused, Err(WireError::UnknownTag(found)) if found == tag));
    }
}
