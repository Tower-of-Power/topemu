// SPDX-License-Identifier: MPL-2.0
//! Synthetic unit tests for the four Green Book Chapter VI pointing-device
//! classes, 7N2 serial framing, `RTS`/`CTS` identification, and SLAVE packet
//! ingestion.

use crate::pointing::{
    ABSOLUTE_MAX, ABSOLUTE_PACKET_BYTES, ABSOLUTE_PACKETS_PER_SECOND, ABSOLUTE_RESERVED, Absolute,
    BAUD_FAST, BAUD_STANDARD, BITS_PER_BYTE, BUTTON_1, BUTTON_2, BYTES_PER_SECOND_STANDARD,
    DeviceClass, MANEUVERING_PACKETS_PER_SECOND, Motion, PEN_DOWN, Packet, PortInput,
    RELATIVE_PACKET_BYTES, SYNC, SerialEvent, SerialLink, decode_frame, encode_frame,
};
use crate::slave::{
    Channel, POINTER_ACTIVE, POINTER_BUTTON_1, POINTER_BUTTON_2, POINTER_MAX_X, POINTER_MAX_Y,
    Slave,
};

#[test]
fn frame_7n2_round_trips_and_rejects_framing_errors() {
    for byte in 0..=0x7f_u8 {
        let frame = encode_frame(byte).expect("valid 7-bit byte");
        assert_eq!(frame & 1, 0, "start bit must be 0");
        assert_eq!(frame & 0b11_0000_0000, 0b11_0000_0000, "two stop bits");
        assert_eq!(decode_frame(frame), Some(byte));
    }
    assert_eq!(encode_frame(0x80), None);
    assert_eq!(encode_frame(0xff), None);
    let good = encode_frame(b'M').expect("M");
    // Bad start bit, missing stop bit 1, missing stop bit 2, stray bit 10.
    assert_eq!(decode_frame(good | 1), None);
    assert_eq!(decode_frame(good & !(1 << 8)), None);
    assert_eq!(decode_frame(good & !(1 << 9)), None);
    assert_eq!(decode_frame(good | (1 << 10)), None);
}

#[test]
fn absolute_4_byte_packets_round_trip_and_clamp() {
    for x in [0, 1, 63, 64, 511, 512, 767, 1022, 1023] {
        for y in [0, 1, 63, 64, 280, 559, 1023] {
            for flags in 0..8_u8 {
                let report = Absolute {
                    button_1: flags & 1 != 0,
                    button_2: flags & 2 != 0,
                    pen_down: flags & 4 != 0,
                    x,
                    y,
                };
                let bytes = report.encode();
                assert!(bytes.iter().all(|b| b & 0x80 == 0));
                assert_ne!(bytes[0] & SYNC, 0);
                assert_eq!(bytes[1] & (SYNC | ABSOLUTE_RESERVED), 0);
                assert_eq!(bytes[2] & SYNC, 0);
                assert_eq!(bytes[3] & SYNC, 0);
                assert_eq!(Absolute::decode(bytes), Some(report));
            }
        }
    }

    // Known bit layout: b1=1, b2=0, pd=1, X=0x2A5 (1010_100101), Y=0x35B (1101_011011).
    let sample = Absolute {
        button_1: true,
        button_2: false,
        pen_down: true,
        x: 0x2a5,
        y: 0x35b,
    };
    assert_eq!(
        sample.encode(),
        [
            SYNC | BUTTON_1 | 0b1010,
            PEN_DOWN | 0b1101,
            0b10_0101,
            0b01_1011,
        ]
    );
    let b2_only = Absolute {
        button_1: false,
        button_2: true,
        pen_down: false,
        x: 0,
        y: 0,
    };
    assert_eq!(b2_only.encode(), [SYNC | BUTTON_2, 0, 0, 0]);

    // Coordinates above 1023 clamp to 1023 instead of wrapping to 0.
    let overflow = Absolute {
        button_1: false,
        button_2: true,
        pen_down: true,
        x: 1024,
        y: u16::MAX,
    };
    assert_eq!(overflow.clamped().x, ABSOLUTE_MAX);
    assert_eq!(overflow.clamped().y, ABSOLUTE_MAX);
    assert_eq!(
        Absolute::decode(overflow.encode()),
        Some(Absolute {
            x: ABSOLUTE_MAX,
            y: ABSOLUTE_MAX,
            ..overflow
        })
    );

    // Reject bad sync bits, bit 7 set, and reserved bit 4 in byte 1.
    let valid = sample.encode();
    assert_eq!(
        Absolute::decode([valid[0] & !SYNC, valid[1], valid[2], valid[3]]),
        None
    );
    assert_eq!(
        Absolute::decode([valid[0], valid[1] | SYNC, valid[2], valid[3]]),
        None
    );
    assert_eq!(
        Absolute::decode([valid[0], valid[1], valid[2] | SYNC, valid[3]]),
        None
    );
    assert_eq!(
        Absolute::decode([valid[0], valid[1], valid[2], valid[3] | SYNC]),
        None
    );
    assert_eq!(
        Absolute::decode([valid[0], valid[1] | ABSOLUTE_RESERVED, valid[2], valid[3]]),
        None
    );
    assert_eq!(
        Absolute::decode([valid[0] | 0x80, valid[1], valid[2], valid[3]]),
        None
    );
    assert_eq!(Motion::decode([SYNC | 0x80, 0, 0]), None);
}

#[test]
fn packet_rates_and_class_metadata() {
    assert_eq!(BYTES_PER_SECOND_STANDARD, 120);
    assert_eq!(MANEUVERING_PACKETS_PER_SECOND, 40);
    assert_eq!(ABSOLUTE_PACKETS_PER_SECOND, 30);
    assert_eq!(
        DeviceClass::Relative.max_packets_per_second(BAUD_STANDARD),
        40
    );
    assert_eq!(
        DeviceClass::Maneuvering.max_packets_per_second(BAUD_STANDARD),
        40
    );
    assert_eq!(
        DeviceClass::Absolute.max_packets_per_second(BAUD_STANDARD),
        30
    );
    assert_eq!(
        DeviceClass::AbsoluteScreen.max_packets_per_second(BAUD_STANDARD),
        30
    );
    assert_eq!(
        DeviceClass::AbsoluteScreen.max_packets_per_second(BAUD_FAST),
        BAUD_FAST / (BITS_PER_BYTE * 4)
    );
    assert_eq!(DeviceClass::Relative.packet_bytes(), RELATIVE_PACKET_BYTES);
    assert_eq!(DeviceClass::Absolute.packet_bytes(), ABSOLUTE_PACKET_BYTES);
    assert!(!DeviceClass::Relative.is_absolute());
    assert!(!DeviceClass::Maneuvering.is_absolute());
    assert!(DeviceClass::Absolute.is_absolute());
    assert!(DeviceClass::AbsoluteScreen.is_absolute());
}

#[test]
fn rts_cts_identification_handshake_works_for_all_four_classes() {
    for (class, expected_id) in [
        (DeviceClass::Relative, b'M'),
        (DeviceClass::Maneuvering, b'J'),
        (DeviceClass::Absolute, b'T'),
        (DeviceClass::AbsoluteScreen, b'S'),
    ] {
        let mut link = SerialLink::IDLE;
        let mut input = PortInput {
            class,
            dx: 10,
            x: 200,
            ..PortInput::default()
        };
        assert!(!link.rts() && !link.cts() && !link.identified());
        assert_eq!(link.next_tx_byte(&mut input), None);
        assert!(link.is_valid());

        // Assert RTS -> CTS rises, awaiting_id arms, 1-byte ID queued.
        link.set_rts(class, true);
        assert!(link.rts() && link.cts() && link.awaiting_id() && !link.identified());
        assert!(link.is_valid());

        let id_byte = link.next_tx_byte(&mut input).expect("ID byte");
        assert_eq!(id_byte, expected_id);
        assert!(link.identified());
        let event = link.receive_byte(id_byte);
        assert_eq!(event, Some(SerialEvent::Identified(class)));
        assert_eq!(link.detected_class(), Some(class));
        assert!(!link.awaiting_id());
        assert!(link.is_valid());

        // Negating RTS aborts transmission and drops CTS and detected class.
        link.set_rts(class, false);
        assert!(!link.rts() && !link.cts() && !link.identified());
        assert_eq!(link.detected_class(), None);
        assert_eq!(link.next_tx_byte(&mut input), None);
        assert!(link.is_valid());
    }
}

#[test]
fn relative_device_sends_on_change_clamps_deltas_and_goes_silent() {
    let mut link = SerialLink::IDLE;
    let mut input = PortInput {
        class: DeviceClass::Relative,
        dx: 500,
        dy: -500,
        button_1: true,
        button_2: false,
        ..PortInput::default()
    };
    link.set_rts(DeviceClass::Relative, true);
    assert_eq!(
        link.transfer_byte(&mut input),
        Some(SerialEvent::Identified(DeviceClass::Relative))
    );

    // Three byte periods deliver one clamped 3-byte Motion packet and clear dx/dy.
    assert_eq!(link.transfer_byte(&mut input), None);
    assert_eq!((input.dx, input.dy), (0, 0));
    assert!(link.is_valid());
    assert_eq!(link.transfer_byte(&mut input), None);
    assert!(link.is_valid());
    assert_eq!(
        link.transfer_byte(&mut input),
        Some(SerialEvent::Packet(
            DeviceClass::Relative,
            Packet::Motion(Motion {
                button_1: true,
                button_2: false,
                x: 127,
                y: -128,
            })
        ))
    );
    assert!(link.is_valid());

    // Silent while idle and buttons unchanged.
    for _ in 0..6 {
        assert_eq!(link.transfer_byte(&mut input), None);
    }

    // Releasing button 1 with zero motion sends one button-change packet.
    input.button_1 = false;
    input.button_2 = true;
    assert_eq!(link.transfer_byte(&mut input), None);
    assert_eq!(link.transfer_byte(&mut input), None);
    assert_eq!(
        link.transfer_byte(&mut input),
        Some(SerialEvent::Packet(
            DeviceClass::Relative,
            Packet::Motion(Motion {
                button_1: false,
                button_2: true,
                x: 0,
                y: 0,
            })
        ))
    );
    assert_eq!(link.transfer_byte(&mut input), None);
}

#[test]
fn maneuvering_device_repeats_while_deflected_and_stops_when_centered() {
    let mut link = SerialLink::IDLE;
    let mut input = PortInput {
        class: DeviceClass::Maneuvering,
        dx: -200,
        dy: 40,
        button_1: false,
        button_2: true,
        ..PortInput::default()
    };
    link.set_rts(DeviceClass::Maneuvering, true);
    assert_eq!(
        link.transfer_byte(&mut input),
        Some(SerialEvent::Identified(DeviceClass::Maneuvering))
    );

    // Two consecutive packets arrive every 3 byte periods without clearing deflection.
    for _ in 0..2 {
        assert_eq!(link.transfer_byte(&mut input), None);
        assert_eq!(link.transfer_byte(&mut input), None);
        assert_eq!(
            link.transfer_byte(&mut input),
            Some(SerialEvent::Packet(
                DeviceClass::Maneuvering,
                Packet::Motion(Motion {
                    button_1: false,
                    button_2: true,
                    x: -128,
                    y: 40,
                })
            ))
        );
        assert_eq!((input.dx, input.dy), (-200, 40));
    }

    // Centering stops transmission when buttons stay unchanged.
    input.dx = 0;
    input.dy = 0;
    for _ in 0..6 {
        assert_eq!(link.transfer_byte(&mut input), None);
    }

    // Button press while centered sends a single packet.
    input.button_1 = true;
    assert_eq!(link.transfer_byte(&mut input), None);
    assert_eq!(link.transfer_byte(&mut input), None);
    assert_eq!(
        link.transfer_byte(&mut input),
        Some(SerialEvent::Packet(
            DeviceClass::Maneuvering,
            Packet::Motion(Motion {
                button_1: true,
                button_2: true,
                x: 0,
                y: 0,
            })
        ))
    );
    assert_eq!(link.transfer_byte(&mut input), None);
}

#[test]
fn absolute_and_screen_devices_stream_while_down_and_report_lift() {
    for class in [DeviceClass::Absolute, DeviceClass::AbsoluteScreen] {
        let mut link = SerialLink::IDLE;
        link.set_pen_down(true);
        let mut input = PortInput {
            class,
            button_1: true,
            button_2: false,
            x: 512,
            y: 1200,
            ..PortInput::default()
        };
        link.set_rts(class, true);
        assert_eq!(
            link.transfer_byte(&mut input),
            Some(SerialEvent::Identified(class))
        );

        // Streams 4-byte packets every 4 byte periods while pen_down is true.
        for _ in 0..2 {
            assert_eq!(link.transfer_byte(&mut input), None);
            assert_eq!(link.transfer_byte(&mut input), None);
            assert_eq!(link.transfer_byte(&mut input), None);
            assert_eq!(
                link.transfer_byte(&mut input),
                Some(SerialEvent::Packet(
                    class,
                    Packet::Absolute(Absolute {
                        button_1: true,
                        button_2: false,
                        pen_down: true,
                        x: 512,
                        y: ABSOLUTE_MAX,
                    })
                ))
            );
        }

        // Lifting pen sends one pen-up packet, then falls silent.
        link.set_pen_down(false);
        assert_eq!(link.transfer_byte(&mut input), None);
        assert_eq!(link.transfer_byte(&mut input), None);
        assert_eq!(link.transfer_byte(&mut input), None);
        assert_eq!(
            link.transfer_byte(&mut input),
            Some(SerialEvent::Packet(
                class,
                Packet::Absolute(Absolute {
                    button_1: true,
                    button_2: false,
                    pen_down: false,
                    x: 512,
                    y: ABSOLUTE_MAX,
                })
            ))
        );
        for _ in 0..8 {
            assert_eq!(link.transfer_byte(&mut input), None);
        }
    }
}

#[test]
fn receiver_resynchronizes_after_dropped_or_stray_bytes() {
    let mut link = SerialLink::IDLE;
    link.set_rts(DeviceClass::AbsoluteScreen, true);
    assert_eq!(
        link.receive_byte(b'S'),
        Some(SerialEvent::Identified(DeviceClass::AbsoluteScreen))
    );

    // Stray continuation bytes before sync are ignored.
    assert_eq!(link.receive_byte(0x05), None);
    assert_eq!(link.receive_byte(0x1f), None);

    // Truncated packet followed immediately by a fresh SYNC byte resynchronizes.
    let truncated = Absolute {
        button_1: false,
        button_2: false,
        pen_down: true,
        x: 100,
        y: 200,
    }
    .encode();
    assert_eq!(link.receive_byte(truncated[0]), None);
    assert_eq!(link.receive_byte(truncated[1]), None);

    let fresh = Absolute {
        button_1: true,
        button_2: true,
        pen_down: true,
        x: 768,
        y: 512,
    };
    let encoded = fresh.encode();
    assert_eq!(link.receive_byte(encoded[0]), None);
    assert_eq!(link.receive_byte(encoded[1]), None);
    assert_eq!(link.receive_byte(encoded[2]), None);
    assert_eq!(
        link.receive_byte(encoded[3]),
        Some(SerialEvent::Packet(
            DeviceClass::AbsoluteScreen,
            Packet::Absolute(fresh)
        ))
    );
}

#[test]
fn slave_applies_absolute_scaling_and_pen_down_active_bit() {
    let mut slave = Slave::RESET;
    slave.apply_packet(Packet::Absolute(Absolute {
        button_1: true,
        button_2: true,
        pen_down: true,
        x: ABSOLUTE_MAX,
        y: ABSOLUTE_MAX,
    }));
    assert_eq!(slave.pointer(), (POINTER_MAX_X, POINTER_MAX_Y));
    assert!(slave.interrupt());
    // 767 = 5 * 128 + 127, 559 = 4 * 128 + 47.
    let bytes = [
        slave.read(Channel::A),
        slave.read(Channel::A),
        slave.read(Channel::A),
        slave.read(Channel::A),
    ];
    assert_eq!(
        bytes,
        [
            POINTER_BUTTON_1 | POINTER_BUTTON_2 | POINTER_ACTIVE | 5,
            127,
            4,
            47,
        ]
    );

    // Pen-up clears POINTER_ACTIVE while reporting origin and button release.
    slave.apply_packet(Packet::Absolute(Absolute {
        button_1: false,
        button_2: false,
        pen_down: false,
        x: 0,
        y: 0,
    }));
    assert_eq!(slave.pointer(), (0, 0));
    assert!(slave.interrupt());
    assert_eq!(slave.read(Channel::A), 0);
}
