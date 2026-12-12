// SPDX-License-Identifier: MPL-2.0
use super::*;

fn output(wire: &mpsc::Receiver<Output>) -> Vec<u8> {
    match wire.recv_timeout(Duration::from_secs(2)).unwrap() {
        Output::Bytes(bytes) => bytes,
        Output::Connected => panic!("unexpected connect notification"),
        Output::Ended(reason) => panic!("link ended: {reason}"),
    }
}

fn client_frame(seq: u8, data: &[u8]) -> Vec<u8> {
    let mut frame = server_frame(seq, data);
    let len = frame.len();
    frame.swap(len - 3, len - 2);
    frame
}

#[test]
fn checksum_byte_order_and_control_bytes_inside_frames() {
    // MN1 §4.1: seq 0 + length 4 + FA + 06 + 15 + 02 = 0x011b.
    let payload = [0xfa, ACK, NAK, STX];
    assert_eq!(
        server_frame(0, &payload),
        [STX, 4, 0, 0xfa, ACK, NAK, STX, 0x01, 0x1b, ETX]
    );
    let (to_reader, input) = mpsc::channel();
    let (wire, to_guest) = mpsc::channel();
    let link = Link::start(Input::new(input), wire).unwrap();
    to_reader
        .send(vec![STX, 4, 0, 0xfa, ACK, NAK, STX, 0x1b, 0x01, ETX])
        .unwrap();
    assert_eq!(output(&to_guest), [ACK]);
    assert_eq!(link.receive().unwrap(), payload);
    assert!(matches!(
        link.acks.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
}

#[test]
fn corrupt_frames_nak_and_tenth_bad_frame_ends_call() {
    let (to_reader, input) = mpsc::channel();
    let (wire, to_guest) = mpsc::channel();
    let link = Link::start(Input::new(input), wire).unwrap();
    let mut corrupt = client_frame(0, b"wrong");
    corrupt[3] ^= 1;
    for _ in 0..MAX_TRIES {
        to_reader.send(corrupt.clone()).unwrap();
        assert_eq!(output(&to_guest), [NAK]);
    }
    assert!(matches!(
        to_guest.recv_timeout(Duration::from_secs(2)).unwrap(),
        Output::Ended(reason) if reason == "too many bad frames"
    ));
    assert!(link.receive().is_err());
}

#[test]
fn duplicate_is_acknowledged_and_delivered_only_once() {
    let (to_reader, input) = mpsc::channel();
    let (wire, to_guest) = mpsc::channel();
    let link = Link::start(Input::new(input), wire).unwrap();
    to_reader.send(client_frame(0, b"first")).unwrap();
    assert_eq!(output(&to_guest), [ACK]);
    assert_eq!(link.receive().unwrap(), b"first");
    to_reader.send(client_frame(0, b"first")).unwrap();
    assert_eq!(output(&to_guest), [ACK]);
    to_reader.send(client_frame(1, b"next")).unwrap();
    assert_eq!(output(&to_guest), [ACK]);
    assert_eq!(link.receive().unwrap(), b"next");
}

#[test]
fn lost_ack_and_nak_retransmit_the_same_sequence() {
    let (to_reader, input) = mpsc::channel();
    let (wire, to_guest) = mpsc::channel();
    let mut link =
        Link::with_ack_timeout(Input::new(input), wire, Duration::from_millis(100)).unwrap();
    let fake_cart = thread::spawn(move || {
        let first = output(&to_guest);
        assert_eq!(first, server_frame(0, &[b'x'; MAX_PAYLOAD]));
        assert_eq!(output(&to_guest), first, "timeout must retransmit");
        to_reader.send(vec![NAK]).unwrap();
        assert_eq!(output(&to_guest), first, "NAK must retransmit");
        to_reader.send(vec![ACK]).unwrap();
        assert_eq!(output(&to_guest), server_frame(1, b"x"));
        to_reader.send(vec![ACK]).unwrap();
    });
    link.transmit(&[]).unwrap();
    link.transmit(&[b'x'; MAX_PAYLOAD + 1]).unwrap();
    fake_cart.join().unwrap();
}
