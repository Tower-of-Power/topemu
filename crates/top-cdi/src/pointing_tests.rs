// SPDX-License-Identifier: MPL-2.0
//! Synthetic unit tests for the four Green Book Appendix VII.2 §2.5.1.1
//! pointing-device classes, 7N2 serial framing, `RTS`/`CTS` identification,
//! scalar validation, and SLAVE packet ingestion.

use top_state::{Pod, Put};

use crate::pointing::{
    ABSOLUTE_MAX, ABSOLUTE_PACKET_BYTES, ABSOLUTE_PACKETS_PER_SECOND, ABSOLUTE_RESERVED, Absolute,
    BAUD_FAST, BAUD_STANDARD, BITS_PER_BYTE, BUTTON_1, BUTTON_2, BYTES_PER_SECOND_STANDARD,
    DeviceClass, FRAME_STOP_BITS, MANEUVERING_PACKETS_PER_SECOND, Motion, PEN_DOWN, Packet,
    PortInput, RELATIVE_PACKET_BYTES, SYNC, SerialEvent, SerialLink, decode_frame, encode_frame,
};
use crate::slave::{
    Channel, POINTER_ACTIVE, POINTER_BUTTON_1, POINTER_BUTTON_2, POINTER_MAX_X, POINTER_MAX_Y,
    Slave,
};

struct RawBuf {
    bytes: [u8; SerialLink::WIRE_LEN],
    len: usize,
}

impl Put for RawBuf {
    fn put(&mut self, data: &[u8]) {
        self.bytes[self.len..self.len + data.len()].copy_from_slice(data);
        self.len += data.len();
    }
}

fn decode_raw_link(raw: [u8; SerialLink::WIRE_LEN]) -> SerialLink {
    let mut link = SerialLink::IDLE;
    let mut slice: &[u8] = &raw;
    link.get(&mut slice).expect("valid raw Pod encoding");
    assert!(slice.is_empty());
    link
}

fn encode_raw_link(link: &SerialLink) -> [u8; SerialLink::WIRE_LEN] {
    let mut buf = RawBuf {
        bytes: [0u8; SerialLink::WIRE_LEN],
        len: 0,
    };
    link.put(&mut buf);
    assert_eq!(buf.len, SerialLink::WIRE_LEN);
    buf.bytes
}

#[test]
fn frame_7n2_round_trips_and_rejects_framing_errors() {
    for byte in 0..=0x7f_u8 {
        let frame = encode_frame(byte).expect("valid 7-bit byte");
        assert_eq!(frame & 1, 0, "start bit must be 0");
        assert_eq!(frame & FRAME_STOP_BITS, FRAME_STOP_BITS, "two stop bits");
        assert_eq!(decode_frame(frame), Some(byte));
    }
    assert_eq!(encode_frame(0x80), None);
    assert_eq!(encode_frame(0xff), None);
    let good = encode_frame(b'M').expect("M");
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
fn packet_encode_decode_round_trips_all_classes_and_rejects_bad_lengths() {
    let motion = Packet::Motion(Motion {
        button_1: true,
        button_2: false,
        x: -42,
        y: 99,
    });
    let (mbuf, mlen) = motion.encode();
    assert_eq!(mlen, RELATIVE_PACKET_BYTES);
    assert_eq!(mbuf[3], 0);
    for class in [DeviceClass::Relative, DeviceClass::Maneuvering] {
        assert_eq!(Packet::decode(class, &mbuf[..mlen]), Some(motion));
        assert_eq!(Packet::decode(class, &mbuf[..2]), None);
        assert_eq!(Packet::decode(class, &mbuf), None);
    }

    let abs = Packet::Absolute(Absolute {
        button_1: false,
        button_2: true,
        pen_down: true,
        x: 900,
        y: 123,
    });
    let (abuf, alen) = abs.encode();
    assert_eq!(alen, ABSOLUTE_PACKET_BYTES);
    for class in [DeviceClass::Absolute, DeviceClass::AbsoluteScreen] {
        assert_eq!(Packet::decode(class, &abuf[..alen]), Some(abs));
        assert_eq!(Packet::decode(class, &abuf[..3]), None);
    }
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
        assert!(link.is_valid_loopback(class));

        link.set_rts(class, true);
        assert!(link.rts() && link.cts() && link.awaiting_id() && !link.identified());
        assert!(link.is_valid_loopback(class));

        let id_byte = link.next_tx_byte(&mut input).expect("ID byte");
        assert_eq!(id_byte, expected_id);
        assert!(link.identified());
        let event = link.receive_byte(id_byte);
        assert_eq!(event, Some(SerialEvent::Identified(class)));
        assert_eq!(link.detected_class(), Some(class));
        assert!(!link.awaiting_id());
        assert!(link.is_valid_loopback(class));

        link.set_rts(class, false);
        assert!(!link.rts() && !link.cts() && !link.identified());
        assert_eq!(link.detected_class(), None);
        assert_eq!(link.next_tx_byte(&mut input), None);
        assert!(link.is_valid_loopback(class));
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

    assert_eq!(link.transfer_byte(&mut input), None);
    assert_eq!((input.dx, input.dy), (0, 0));
    assert!(link.is_valid_loopback(DeviceClass::Relative));
    assert_eq!(link.transfer_byte(&mut input), None);
    assert!(link.is_valid_loopback(DeviceClass::Relative));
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
    assert!(link.is_valid_loopback(DeviceClass::Relative));

    for _ in 0..6 {
        assert_eq!(link.transfer_byte(&mut input), None);
    }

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

    input.dx = 0;
    input.dy = 0;
    for _ in 0..6 {
        assert_eq!(link.transfer_byte(&mut input), None);
    }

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
fn absolute_and_screen_devices_stream_while_down_and_report_lift_and_lifted_button() {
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

        // Button change while pen is lifted sends one packet with pd=0, then falls silent.
        input.button_2 = true;
        assert_eq!(link.transfer_byte(&mut input), None);
        assert_eq!(link.transfer_byte(&mut input), None);
        assert_eq!(link.transfer_byte(&mut input), None);
        assert_eq!(
            link.transfer_byte(&mut input),
            Some(SerialEvent::Packet(
                class,
                Packet::Absolute(Absolute {
                    button_1: true,
                    button_2: true,
                    pen_down: false,
                    x: 512,
                    y: ABSOLUTE_MAX,
                })
            ))
        );
        assert_eq!(link.transfer_byte(&mut input), None);
    }
}

#[test]
fn rts_drop_mid_packet_aborts_and_reidentify_resumes_held_state() {
    let mut link = SerialLink::IDLE;
    link.set_pen_down(true);
    let mut input = PortInput {
        class: DeviceClass::Absolute,
        button_1: true,
        button_2: false,
        x: 300,
        y: 400,
        ..PortInput::default()
    };
    link.set_rts(DeviceClass::Absolute, true);
    assert_eq!(
        link.transfer_byte(&mut input),
        Some(SerialEvent::Identified(DeviceClass::Absolute))
    );
    // Start a 4-byte packet and send 2 bytes, then drop RTS mid-packet.
    assert_eq!(link.transfer_byte(&mut input), None);
    assert_eq!(link.transfer_byte(&mut input), None);
    link.set_rts(DeviceClass::Absolute, false);
    assert!(!link.rts() && !link.cts() && link.detected_class().is_none());
    assert!(link.is_valid_loopback(DeviceClass::Absolute));
    assert_eq!(link.transfer_byte(&mut input), None);

    // Re-assert RTS -> fresh 'T' ID, then full 4-byte packet with held pen_down & button_1.
    link.set_rts(DeviceClass::Absolute, true);
    assert_eq!(
        link.transfer_byte(&mut input),
        Some(SerialEvent::Identified(DeviceClass::Absolute))
    );
    for _ in 0..3 {
        assert_eq!(link.transfer_byte(&mut input), None);
    }
    assert_eq!(
        link.transfer_byte(&mut input),
        Some(SerialEvent::Packet(
            DeviceClass::Absolute,
            Packet::Absolute(Absolute {
                button_1: true,
                button_2: false,
                pen_down: true,
                x: 300,
                y: 400,
            })
        ))
    );

    // reset_handshake clears last-sent flags so a held button re-reports even when lifted.
    link.set_pen_down(false);
    for _ in 0..4 {
        let _ = link.transfer_byte(&mut input);
    }
    assert_eq!(link.transfer_byte(&mut input), None);
    link.reset_handshake();
    link.set_rts(DeviceClass::Absolute, true);
    assert_eq!(
        link.transfer_byte(&mut input),
        Some(SerialEvent::Identified(DeviceClass::Absolute))
    );
    for _ in 0..3 {
        assert_eq!(link.transfer_byte(&mut input), None);
    }
    assert_eq!(
        link.transfer_byte(&mut input),
        Some(SerialEvent::Packet(
            DeviceClass::Absolute,
            Packet::Absolute(Absolute {
                button_1: true,
                button_2: false,
                pen_down: false,
                x: 300,
                y: 400,
            })
        ))
    );
}

#[test]
fn receiver_resynchronizes_after_dropped_or_stray_bytes() {
    let mut link = SerialLink::IDLE;
    link.set_rts(DeviceClass::AbsoluteScreen, true);
    assert_eq!(
        link.receive_byte(b'S'),
        Some(SerialEvent::Identified(DeviceClass::AbsoluteScreen))
    );

    assert_eq!(link.receive_byte(0x05), None);
    assert_eq!(link.receive_byte(0x1f), None);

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
fn serial_link_validation_rejects_unreachable_states() {
    // Raw layout: [lines, state_bits, det_some, det_val, tx0..tx3, tx_pos, tx_len, rx0..rx3, rx_len]
    let mut identified = SerialLink::IDLE;
    let mut input = PortInput {
        class: DeviceClass::Relative,
        ..PortInput::default()
    };
    identified.set_rts(DeviceClass::Relative, true);
    assert_eq!(
        identified.transfer_byte(&mut input),
        Some(SerialEvent::Identified(DeviceClass::Relative))
    );
    let base = encode_raw_link(&identified);
    assert!(decode_raw_link(base).is_valid_loopback(DeviceClass::Relative));

    // Mismatched detected class.
    let mut bad = base;
    bad[3] = DeviceClass::Maneuvering as u8;
    assert!(!decode_raw_link(bad).is_valid_for(DeviceClass::Relative));

    // Identified without detected class.
    let mut bad = base;
    bad[2] = 0;
    bad[3] = 0;
    assert!(!decode_raw_link(bad).is_valid_for(DeviceClass::Relative));

    // Pen-down bits set on non-absolute class.
    let mut bad = base;
    bad[1] = 0x01;
    assert!(!decode_raw_link(bad).is_valid_for(DeviceClass::Relative));
    bad[1] = 0x08;
    bad[3] = DeviceClass::Maneuvering as u8;
    assert!(!decode_raw_link(bad).is_valid_for(DeviceClass::Maneuvering));

    // rts && !identified && !awaiting_id.
    let mut bad = base;
    bad[0] = 0x03; // RTS | CTS only
    bad[2] = 0;
    bad[3] = 0;
    assert!(!decode_raw_link(bad).is_valid_for(DeviceClass::Relative));

    // awaiting_id with !identified and tx_len == 0 (stuck handshake).
    let mut bad = base;
    bad[0] = 0x0b; // RTS | CTS | AWAITING_ID
    bad[2] = 0;
    bad[3] = 0;
    assert!(!decode_raw_link(bad).is_valid_for(DeviceClass::Relative));

    // awaiting_id with detected.is_some().
    let mut bad = base;
    bad[0] = 0x0b;
    bad[4] = b'M';
    bad[9] = 1;
    assert!(!decode_raw_link(bad).is_valid_for(DeviceClass::Relative));

    // Pre-identification wrong ID byte in tx_buf[0].
    let mut bad = base;
    bad[0] = 0x0b;
    bad[2] = 0;
    bad[3] = 0;
    bad[4] = b'J';
    bad[9] = 1;
    assert!(!decode_raw_link(bad).is_valid_for(DeviceClass::Relative));

    // Post-identification wrong tx_len (2 bytes instead of 3 for Relative).
    let mut bad = base;
    bad[4] = SYNC;
    bad[5] = 0x01;
    bad[8] = 1;
    bad[9] = 2;
    assert!(!decode_raw_link(bad).is_valid_for(DeviceClass::Relative));

    // Loopback mismatch: tx_pos != rx_len.
    let mut bad = base;
    bad[4] = SYNC;
    bad[5] = 0x01;
    bad[6] = 0x02;
    bad[8] = 1;
    bad[9] = 3;
    assert!(decode_raw_link(bad).is_valid_for(DeviceClass::Relative));
    assert!(!decode_raw_link(bad).is_valid_loopback(DeviceClass::Relative));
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
