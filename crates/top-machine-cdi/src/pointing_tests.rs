// SPDX-License-Identifier: MPL-2.0
//! Integration tests for all four Green Book Appendix VII.2 §2.5.1.1
//! pointing-device classes, 1200-baud serial packet delivery, dual-port
//! operation, board reset, and savestate validation/restore.

extern crate alloc;

use alloc::sync::Arc;
use core::num::NonZeroU64;

use top_cdi::pointing::{ABSOLUTE_MAX, DeviceClass, SerialLink};
use top_cdi::slave::{
    POINTER_ACTIVE, POINTER_BUTTON_1, POINTER_BUTTON_2, POINTER_MAX_X, POINTER_MAX_Y,
};
use top_time::Time;

use crate::{
    Board, Cdi, CdiExt, Machine, Pointer, PointerPort,
    board::POLL_PERIOD,
    machine_tests::{hash, launch, load_file, run_to, save_file},
    tests::{HZ50, LINE, SLAVE, Seen, busy, read_byte, script, settled},
};

fn read_channel_a(board: &mut Board, from: u64) -> ([u8; 4], u64) {
    let aligned = board.align(from);
    let end = aligned + LINE;
    let ops = [
        read_byte(SLAVE + 1),
        read_byte(SLAVE + 1),
        read_byte(SLAVE + 1),
        read_byte(SLAVE + 1),
    ];
    let done = script(board, aligned, end, &ops, &mut Seen::default());
    (
        [
            u8::try_from(done[0].data).unwrap(),
            u8::try_from(done[1].data).unwrap(),
            u8::try_from(done[2].data).unwrap(),
            u8::try_from(done[3].data).unwrap(),
        ],
        end,
    )
}

#[test]
fn maneuvering_device_repeats_at_40_packets_per_second_and_clamps() {
    let mut board = settled(HZ50);
    board.connect_pointer_class(PointerPort::One, Some(DeviceClass::Maneuvering));
    board.set_maneuvering(PointerPort::One, 100, 50, [true, false]);

    // Byte 1 asserts RTS, byte 2 sends 'J', bytes 3..5 deliver packet 1.
    let t1 = 5 * POLL_PERIOD + LINE;
    script(&mut board, LINE, t1, &[], &mut Seen::default());
    assert_eq!(
        board.pointer(PointerPort::One).link.detected_class(),
        Some(DeviceClass::Maneuvering)
    );
    assert_eq!(board.slave.messages.pointer(), (100, 50));
    assert_eq!(board.wires.ipl.level, 2);
    let (first, t1_end) = read_channel_a(&mut board, t1);
    assert_eq!(first, [POINTER_ACTIVE | POINTER_BUTTON_1, 100, 0, 50]);

    // Three more byte periods (25 ms -> 40 pkt/s) deliver packet 2 without new input.
    let t2 = 8 * POLL_PERIOD + LINE;
    script(&mut board, t1_end, t2, &[], &mut Seen::default());
    assert_eq!(board.slave.messages.pointer(), (200, 100));
    assert!(board.slave.messages.interrupt());

    // Push past maximum X and Y to confirm saturating clamp without wraparound.
    board.set_maneuvering(PointerPort::One, 127, 127, [false, true]);
    let t3 = 30 * POLL_PERIOD + LINE;
    script(&mut board, t2, t3, &[], &mut Seen::default());
    assert_eq!(
        board.slave.messages.pointer(),
        (POINTER_MAX_X, POINTER_MAX_Y)
    );

    // Centering halts packet repeats once the in-flight packet drains.
    board.set_maneuvering(PointerPort::One, 0, 0, [false, true]);
    let t4 = 34 * POLL_PERIOD + LINE;
    script(&mut board, t3, t4, &[], &mut Seen::default());
    let (_, t4_end) = read_channel_a(&mut board, t4);
    assert!(!board.slave.messages.interrupt());
    script(
        &mut board,
        t4_end,
        42 * POLL_PERIOD + LINE,
        &[],
        &mut Seen::default(),
    );
    assert!(!board.slave.messages.interrupt());
}

#[test]
fn absolute_and_screen_devices_deliver_4_byte_packets_and_pen_lift() {
    for class in [DeviceClass::Absolute, DeviceClass::AbsoluteScreen] {
        let mut board = settled(HZ50);
        board.connect_pointer_class(PointerPort::Two, Some(class));
        // Coordinates above 1023 clamp to ABSOLUTE_MAX rather than wrapping.
        board.set_absolute_pointer(PointerPort::Two, 2000, 1023, true, [true, true]);
        assert_eq!(
            (
                board.pointer(PointerPort::Two).x,
                board.pointer(PointerPort::Two).y,
                board.pointer(PointerPort::Two).pen_down()
            ),
            (ABSOLUTE_MAX, ABSOLUTE_MAX, true)
        );

        // Byte 1: RTS, byte 2: 'T'/'S', bytes 3..6: 4-byte absolute packet (30 pkt/s).
        script(&mut board, LINE, 6 * POLL_PERIOD, &[], &mut Seen::default());
        assert_eq!(
            board.pointer(PointerPort::Two).link.detected_class(),
            Some(class)
        );
        assert!(!board.slave.messages.interrupt());

        let after_down = 6 * POLL_PERIOD + LINE;
        script(
            &mut board,
            6 * POLL_PERIOD,
            after_down,
            &[],
            &mut Seen::default(),
        );
        assert_eq!(
            board.slave.messages.pointer(),
            (POINTER_MAX_X, POINTER_MAX_Y)
        );
        let (down_msg, after_down_read) = read_channel_a(&mut board, after_down);
        assert_eq!(
            down_msg,
            [
                POINTER_ACTIVE | POINTER_BUTTON_1 | POINTER_BUTTON_2 | 5,
                127,
                4,
                47,
            ]
        );

        // Lift pen at origin: sends one 4-byte packet with POINTER_ACTIVE cleared.
        board.set_absolute_pointer(PointerPort::Two, 0, 0, false, [false, false]);
        let after_lift = 10 * POLL_PERIOD + LINE;
        script(
            &mut board,
            after_down_read,
            after_lift,
            &[],
            &mut Seen::default(),
        );
        assert_eq!(board.slave.messages.pointer(), (0, 0));
        let (lift_msg, after_lift_read) = read_channel_a(&mut board, after_lift);
        assert_eq!(lift_msg, [0, 0, 0, 0]);

        // Remains silent while lifted with unchanged buttons.
        script(
            &mut board,
            after_lift_read,
            20 * POLL_PERIOD + LINE,
            &[],
            &mut Seen::default(),
        );
        assert!(!board.slave.messages.interrupt());
    }
}

#[test]
fn dual_ports_operate_independently_with_mixed_classes() {
    let mut board = settled(HZ50);
    board.connect_pointer_class(PointerPort::One, Some(DeviceClass::Relative));
    board.connect_pointer_class(PointerPort::Two, Some(DeviceClass::AbsoluteScreen));

    // Port 1 relative mouse moves right/down; Port 2 light pen stays lifted/silent.
    board.move_pointer(PointerPort::One, 40, 20, [true, false]);
    let t1 = 5 * POLL_PERIOD + LINE;
    script(&mut board, LINE, t1, &[], &mut Seen::default());
    assert_eq!(
        board.pointer(PointerPort::One).link.detected_class(),
        Some(DeviceClass::Relative)
    );
    assert_eq!(
        board.pointer(PointerPort::Two).link.detected_class(),
        Some(DeviceClass::AbsoluteScreen)
    );
    assert_eq!(board.slave.messages.pointer(), (40, 20));
    let (_, t1_end) = read_channel_a(&mut board, t1);

    // Port 2 light pen touches center; Port 1 relative mouse is silent.
    board.set_absolute_pointer(PointerPort::Two, 512, 512, true, [false, true]);
    let t2 = 9 * POLL_PERIOD + LINE;
    script(&mut board, t1_end, t2, &[], &mut Seen::default());
    assert_eq!(board.slave.messages.pointer(), (384, 280));
    let (pen_msg, t2_end) = read_channel_a(&mut board, t2);
    // 384 = 3 * 128 + 0, 280 = 2 * 128 + 24.
    assert_eq!(pen_msg, [POINTER_ACTIVE | POINTER_BUTTON_2 | 3, 0, 2, 24]);

    // Unplugging Port 2 leaves Port 1 intact.
    board.connect_pointer_class(PointerPort::Two, None);
    assert_eq!(*board.pointer(PointerPort::Two), Pointer::UNPLUGGED);
    board.move_pointer(PointerPort::One, -10, 5, [false, false]);
    script(
        &mut board,
        t2_end,
        12 * POLL_PERIOD + LINE,
        &[],
        &mut Seen::default(),
    );
    assert_eq!(board.slave.messages.pointer(), (374, 285));
}

#[test]
fn dual_ports_delivering_on_same_tick_apply_port_one_then_port_two() {
    let mut board = settled(HZ50);
    board.connect_pointer_class(PointerPort::One, Some(DeviceClass::Relative));
    board.connect_pointer_class(PointerPort::Two, Some(DeviceClass::Maneuvering));
    // Both 3-byte devices complete identification on byte 2 and packet 1 on byte 5.
    board.move_pointer(PointerPort::One, 30, 0, [true, false]);
    board.set_maneuvering(PointerPort::Two, 0, 25, [false, true]);
    let at = 5 * POLL_PERIOD + LINE;
    script(&mut board, LINE, at, &[], &mut Seen::default());
    // Port 1 applies (+30, 0, b1=1) first, then Port 2 applies (0, +25, b2=1)
    // so both displacements combine and Port 2's button state wins Channel A.
    assert_eq!(board.slave.messages.pointer(), (30, 25));
    let (msg, _) = read_channel_a(&mut board, at);
    assert_eq!(msg, [POINTER_ACTIVE | POINTER_BUTTON_2, 30, 0, 25]);
}

#[test]
fn board_reset_and_reidentify_restart_rts_handshake() {
    let mut board = settled(HZ50);
    board.connect_pointer_class(PointerPort::One, Some(DeviceClass::Maneuvering));
    board.set_maneuvering(PointerPort::One, 12, 0, [true, false]);
    // Run just past a line boundary mid-packet (byte 0 sent, bytes 1..2 still pending)
    // so `at.video` advances to the line edge before `board.reset` switches back to 28 MHz.
    let reset_at = (3 * POLL_PERIOD).next_multiple_of(LINE) + 1;
    script(&mut board, LINE, reset_at, &[], &mut Seen::default());
    assert!(board.pointer(PointerPort::One).link.rts());
    assert!(board.pointer(PointerPort::One).link.cts());
    assert_eq!(
        board.pointer(PointerPort::One).link.detected_class(),
        Some(DeviceClass::Maneuvering)
    );

    // Board reset drops RTS/CTS and clears detected class while keeping device plugged.
    board.reset(reset_at);
    let port = board.pointer(PointerPort::One);
    assert!(port.connected && port.class == DeviceClass::Maneuvering);
    assert!(!port.link.rts() && !port.link.cts() && port.link.detected_class().is_none());
    Board::validate_cut(HZ50, &board.scalars(), Time::cdi(reset_at)).unwrap();

    // Subsequent byte ticks re-assert RTS, receive 'J', and deliver a fresh packet.
    let after_reset = 8 * POLL_PERIOD + LINE;
    script(&mut board, reset_at, after_reset, &[], &mut Seen::default());
    assert_eq!(
        board.pointer(PointerPort::One).link.detected_class(),
        Some(DeviceClass::Maneuvering)
    );
    assert_eq!(board.slave.messages.pointer(), (12, 0));

    // Explicit re-identification on a live port also drops RTS and re-identifies cleanly.
    board.reidentify_pointer(PointerPort::One);
    assert!(!board.pointer(PointerPort::One).link.rts());
    script(
        &mut board,
        after_reset,
        10 * POLL_PERIOD + LINE,
        &[],
        &mut Seen::default(),
    );
    assert_eq!(
        board.pointer(PointerPort::One).link.detected_class(),
        Some(DeviceClass::Maneuvering)
    );
}

#[test]
fn mid_packet_savestate_round_trip_and_scalar_validation() {
    let rom: Arc<[u8]> = busy().into();
    let boot = |instance| {
        let machine = Machine::new(launch(HZ50, &rom)).unwrap();
        let mut player = Cdi::power_on(machine, NonZeroU64::new(instance).unwrap()).unwrap();
        player
            .cdi_connect_pointer(PointerPort::One, Some(DeviceClass::Maneuvering))
            .unwrap();
        player
            .cdi_connect_pointer(PointerPort::Two, Some(DeviceClass::Absolute))
            .unwrap();
        player
            .cdi_set_maneuvering(PointerPort::One, [15, -10], [true, false])
            .unwrap();
        player
            .cdi_set_absolute_pointer(PointerPort::Two, [700, 300], true, [false, true])
            .unwrap();
        player
    };

    // Cut mid-packet (after 4 byte ticks: Port 1 mid-3-byte, Port 2 mid-4-byte).
    let cut = 4 * POLL_PERIOD + LINE;
    let end = 10 * POLL_PERIOD + LINE;
    let mut whole = boot(1);
    run_to(&mut whole, end);
    let expected = hash(&mut whole);

    let mut cut_run = boot(2);
    run_to(&mut cut_run, cut);
    let file = save_file(&cut_run);
    let mut restored = boot(3);
    assert!(load_file(&mut restored, &file));
    assert_eq!(restored.cut(), Time::cdi(cut));
    run_to(&mut restored, end);
    assert_eq!(hash(&mut restored), expected);

    // Power-cycle preserves both connected device classes and resets serial links.
    let cycled = restored.machine().power_cycled().unwrap();
    assert_eq!(
        cycled.board().pointer(PointerPort::One).class,
        DeviceClass::Maneuvering
    );
    assert_eq!(
        cycled.board().pointer(PointerPort::Two).class,
        DeviceClass::Absolute
    );
    assert!(!cycled.board().pointer(PointerPort::One).link.rts());
    assert!(!cycled.board().pointer(PointerPort::Two).link.rts());

    // Scalar validation rejects out-of-range coordinates and broken unplugged state.
    let mut bad = restored.machine().board().scalars();
    bad.pointer_two.x = ABSOLUTE_MAX + 1;
    assert!(Board::validate(&bad).is_err());

    let mut bad_unplugged = restored.machine().board().scalars();
    bad_unplugged.pointer_one = Pointer {
        connected: false,
        class: DeviceClass::Maneuvering,
        ..Pointer::UNPLUGGED
    };
    assert!(Board::validate(&bad_unplugged).is_err());

    let mut bad_y = restored.machine().board().scalars();
    bad_y.pointer_one.link = SerialLink::IDLE;
    bad_y.pointer_one.y = ABSOLUTE_MAX + 1;
    assert!(Board::validate(&bad_y).is_err());
}
