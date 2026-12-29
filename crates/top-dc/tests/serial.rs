// SPDX-License-Identifier: MPL-2.0
//! Integration tests for the Dreamcast `SCIF` serial connection point (`BRD-09`).

use top_dc::board::Board;
use top_dc::expansion::EmptyExpansion;
use top_dc::serial::{
    BufferSerial, DEFAULT_LOOPBACK_CAPACITY, EmptySerial, LoopbackSerial, SerialByte,
    SerialEndpoint, SerialErrors, SerialLines,
};
use top_gdrom::{GdRom, Identity};

#[test]
fn empty_serial_preserves_idle_power_on_lines() {
    let mut empty = EmptySerial;
    Board::serial_tx(&mut empty, b"hello");
    assert_eq!(Board::serial_peek(&empty), None);
    let mut rx = [0u8; 8];
    assert_eq!(Board::serial_rx(&mut empty, &mut rx), 0);
    let (frame, lines) = Board::serial_exchange(&mut empty, false, true, Some(0x55));
    assert_eq!(frame, None);
    assert_eq!(lines, SerialLines::IDLE);
    assert!(!lines.rts());
    assert!(!lines.cts());
    assert!(lines.txd());
    assert!(lines.rxd());
    assert!(!empty.poll_break());
    assert!(!empty.peek_break());
}

#[test]
fn loopback_transfers_bytes_mirrors_lines_and_bounds_queue() {
    let mut loopback = LoopbackSerial::new();
    assert!(loopback.is_empty());
    assert_eq!(loopback.pending_len(), 0);

    // Side-effect-free peek before any pop.
    Board::serial_tx(&mut loopback, &[0x92, 0xA5, 0xFF]);
    assert_eq!(loopback.pending_len(), 3);
    assert_eq!(Board::serial_peek(&loopback), Some(SerialByte::ok(0x92)));
    assert_eq!(Board::serial_peek(&loopback), Some(SerialByte::ok(0x92)));
    assert_eq!(loopback.pending_len(), 3);

    // Host RTS high mirrors to CTS high and pauses polled receive.
    let (paused, lines) = Board::serial_exchange(&mut loopback, true, true, None);
    assert_eq!(paused, None);
    assert!(lines.rts());
    assert!(lines.cts());
    assert_eq!(loopback.pending_len(), 3);

    // Lower RTS to drain in FIFO order while transmitting another byte.
    let (first, lines) = Board::serial_exchange(&mut loopback, false, false, Some(0x42));
    assert_eq!(first, Some(SerialByte::ok(0x92)));
    assert!(!lines.rts());
    assert!(!lines.cts());
    assert!(!lines.txd());
    assert!(!lines.rxd());

    let mut rest = [0u8; 4];
    assert_eq!(Board::serial_rx(&mut loopback, &mut rest), 3);
    assert_eq!(rest, [0xA5, 0xFF, 0x42, 0x00]);
    assert!(loopback.is_empty());

    // Break peek does not clear pending break.
    loopback.receive_break();
    assert!(loopback.peek_break());
    assert!(loopback.peek_break());
    assert!(loopback.poll_break());
    assert!(!loopback.poll_break());

    // Overflow drops excess bytes deterministically.
    for i in 0..DEFAULT_LOOPBACK_CAPACITY {
        assert!(loopback.inject(u8::try_from(i).expect("capacity fits in u8")));
    }
    assert!(!loopback.inject(0xEE));
    assert_eq!(loopback.dropped(), 1);
}

#[test]
fn loopback_custom_capacity_and_reset() {
    let mut loopback = LoopbackSerial::with_capacity(2);
    Board::serial_tx(&mut loopback, &[1, 2, 3, 4]);
    assert_eq!(loopback.pending_len(), 2);
    assert_eq!(loopback.dropped(), 2);
    assert_eq!(loopback.peek_receive(), Some(SerialByte::ok(1)));

    loopback.reset();
    assert!(loopback.is_empty());
    assert_eq!(loopback.dropped(), 0);
    assert_eq!(loopback.lines(), SerialLines::IDLE);
}

#[test]
fn buffer_serial_scripts_rx_errors_breaks_and_captures_tx() {
    let mut peer = BufferSerial::from_rx(&[0xFF, 0x00, 0x31]);
    peer.push_rx_with_errors(
        0x5A,
        SerialErrors {
            framing: true,
            parity: false,
        },
    );
    peer.push_break();
    peer.set_cts(true);
    peer.set_rxd(false);

    let lines = Board::serial_step(&mut peer, 52_083, false, true);
    assert!(lines.cts());
    assert!(!lines.rxd());
    assert!(!lines.rts());
    assert!(lines.txd());

    Board::serial_tx(&mut peer, b"DC-OK");
    assert_eq!(peer.tx_bytes(), b"DC-OK");
    assert_eq!(peer.take_tx(), b"DC-OK".to_vec());
    assert!(peer.tx_bytes().is_empty());

    // Side-effect-free peek leaves queue intact (4 bytes + 1 trailing break).
    assert_eq!(Board::serial_peek(&peer), Some(SerialByte::ok(0xFF)));
    assert_eq!(peer.rx_len(), 5);

    let mut frames = [SerialByte::default(); 4];
    assert_eq!(Board::serial_rx_with_errors(&mut peer, &mut frames), 4);
    assert_eq!(peer.rx_len(), 1);
    assert!(!frames[0].errors.any());
    assert_eq!(frames[3].byte, 0x5A);
    assert!(frames[3].errors.framing);
    assert!(!frames[3].errors.parity);

    assert!(peer.peek_break());
    assert!(peer.poll_break());
    assert!(!peer.poll_break());
    assert!(peer.rx_is_empty());

    peer.receive_break();
    assert_eq!(peer.tx_breaks(), 1);
}

#[test]
fn buffer_serial_preserves_break_order_and_repeated_breaks() {
    let mut peer = BufferSerial::new();
    peer.push_rx(b'A');
    peer.push_break();
    peer.push_break();
    peer.push_rx(b'B');
    assert_eq!(peer.rx_len(), 4);

    // Byte at head blocks poll_break until consumed.
    assert!(!peer.peek_break());
    assert!(!peer.poll_break());
    assert_eq!(peer.poll_receive(), Some(SerialByte::ok(b'A')));

    // Break at head blocks poll_receive until each break is consumed in turn.
    assert!(peer.peek_break());
    assert_eq!(peer.peek_receive(), None);
    assert_eq!(peer.poll_receive(), None);
    assert!(peer.poll_break());

    assert!(peer.peek_break());
    assert_eq!(peer.poll_receive(), None);
    assert!(peer.poll_break());

    // Final byte becomes visible only after both breaks are drained.
    assert!(!peer.peek_break());
    assert_eq!(peer.peek_receive(), Some(SerialByte::ok(b'B')));
    assert_eq!(peer.poll_receive(), Some(SerialByte::ok(b'B')));
    assert!(peer.rx_is_empty());
}

#[test]
fn board_reset_with_attachments_resets_serial_endpoint() {
    let mut board = Board::power_on(GdRom::new(Identity::BLANK, None));
    let mut peer = BufferSerial::from_rx(&[0x11, 0x22]);
    let mut expansion = EmptyExpansion;
    Board::serial_tx(&mut peer, &[0x99]);
    peer.set_cts(true);
    peer.set_rxd(false);

    board.reset_with_attachments(GdRom::new(Identity::BLANK, None), &mut peer, &mut expansion);
    assert!(peer.tx_bytes().is_empty());
    assert!(peer.rx_is_empty());
    assert_eq!(peer.lines(), SerialLines::IDLE);
}
