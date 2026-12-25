// SPDX-License-Identifier: MPL-2.0
//! The front sockets, the pad and the memory card against the byte tables
//! their module headers cite.

use top_psx::card::{CardMemory, FRAME_LEN};
use top_psx::pad::button;
use top_psx::{DigitalPad, FrontSockets, MemoryCard};
use top_state::{MemId, Pod, Put};

/// Sockets with both card contents.
struct Front {
    sockets: FrontSockets,
    memory: [CardMemory; 2],
}

impl Front {
    fn new() -> Self {
        let blank = |slot| {
            CardMemory::new(MemId {
                path: [5, slot, 2, 0],
                key: 1,
            })
        };
        Self {
            sockets: FrontSockets::new(),
            memory: [blank(1), blank(2)],
        }
    }

    /// One byte: the answer, and the clocks to its acknowledge.
    fn byte(&mut self, sent: u8) -> (u8, Option<u32>) {
        let data = self.sockets.exchange(sent, &mut self.memory);
        let due = self.sockets.wait();
        if let Some(clocks) = due {
            assert_eq!(self.sockets.step(clocks), Some(true));
            assert_eq!(self.sockets.wait(), Some(100));
            assert_eq!(self.sockets.step(99), None);
            assert_eq!(self.sockets.step(1), Some(false));
            assert_eq!(self.sockets.wait(), None);
        }
        (data, due)
    }

    /// Selects a port, sends every byte and returns the answers. All but the
    /// last must be acknowledged.
    fn command(&mut self, port: u8, sent: &[u8]) -> Vec<u8> {
        self.sockets.select(None);
        assert!(self.sockets.select(Some(port)));
        let (answers, due): (Vec<_>, Vec<_>) = sent.iter().map(|&byte| self.byte(byte)).unzip();
        let (last, rest) = due.split_last().unwrap();
        assert_eq!(*last, None, "the last byte is not acknowledged");
        assert!(rest.iter().all(Option::is_some));
        answers
    }

    fn write_frame(&mut self, frame: u16, data: &[u8; FRAME_LEN], error: u8) -> Vec<u8> {
        let [high, low] = frame.to_be_bytes();
        let checksum = data.iter().fold(high ^ low, |sum, byte| sum ^ byte) ^ error;
        let mut sent = vec![0x81, 0x57, 0, 0, high, low];
        sent.extend(data);
        sent.extend([checksum, 0, 0, 0]);
        self.command(0, &sent)
    }

    fn read_frame(&mut self, frame: u16) -> Vec<u8> {
        let [high, low] = frame.to_be_bytes();
        let mut sent = vec![0x81, 0x52, 0, 0, high, low];
        sent.resize(140, 0);
        self.command(0, &sent)
    }
}

fn pattern() -> [u8; FRAME_LEN] {
    core::array::from_fn(|index| u8::try_from(index).unwrap().wrapping_mul(37) ^ 0x5a)
}

#[test]
fn a_pad_sends_its_name_and_its_buttons() {
    let mut front = Front::new();
    front.sockets.set_pad(1, Some(DigitalPad::new()));
    let read = [0x01, 0x42, 0, 0, 0];
    assert_eq!(front.command(1, &read), [0xff, 0x41, 0x5a, 0xff, 0xff]);

    let pad = front.sockets.pad_mut(1).unwrap();
    pad.set_buttons(button::START | button::LEFT | button::CROSS);
    assert_eq!(front.command(1, &read), [0xff, 0x41, 0x5a, 0x77, 0xbf]);

    // The two stick buttons do not exist.
    front.sockets.pad_mut(1).unwrap().set_buttons(u16::MAX);
    assert_eq!(front.command(1, &read), [0xff, 0x41, 0x5a, 0x06, 0x00]);
}

#[test]
fn a_pad_stays_silent_for_others() {
    let mut front = Front::new();
    front.sockets.set_pad(0, Some(DigitalPad::new()));
    // A card's address, then bytes that would be a pad command.
    front.sockets.select(Some(0));
    for sent in [0x81, 0x01, 0x42] {
        assert_eq!(front.byte(sent), (0xff, None));
    }
    // An unknown command.
    assert_eq!(front.command(0, &[0x01, 0x43]), [0xff, 0x41]);
    assert_eq!(front.byte(0), (0xff, None));
    // The other port is empty.
    assert_eq!(front.command(1, &[0x01]), [0xff]);
}

#[test]
fn a_frame_reads_back_and_clears_the_new_flag() {
    let mut front = Front::new();
    front.sockets.set_card(0, Some(MemoryCard::new()));
    let data = pattern();

    let answers = front.write_frame(0x0123, &data, 0);
    assert_eq!(answers[..6], [0xff, 0x08, 0x5a, 0x5d, 0x00, 0x01]);
    // Every byte comes back with the next one.
    assert_eq!(answers[6], 0x23);
    assert_eq!(answers[7..135], data);
    assert_eq!(answers[135..], [0x5c, 0x5d, 0x47]);
    let start = 0x0123 * FRAME_LEN;
    assert_eq!(front.memory[0].bytes()[start..start + FRAME_LEN], data);
    assert!(front.memory[1].bytes().iter().all(|&byte| byte == 0));

    let answers = front.read_frame(0x0123);
    let head = [0xff, 0x00, 0x5a, 0x5d, 0x00, 0x01, 0x5c, 0x5d, 0x01, 0x23];
    assert_eq!(answers[..10], head);
    assert_eq!(answers[10..138], data);
    let checksum = data.iter().fold(0x01 ^ 0x23, |sum, byte| sum ^ byte);
    assert_eq!(answers[138..], [checksum, 0x47]);
}

#[test]
fn a_bad_write_changes_nothing() {
    let mut front = Front::new();
    front.sockets.set_card(0, Some(MemoryCard::new()));
    assert_eq!(front.write_frame(5, &pattern(), 1).last(), Some(&0x4e));
    assert_eq!(front.write_frame(0x400, &pattern(), 0).last(), Some(&0xff));
    assert!(front.memory[0].bytes().iter().all(|&byte| byte == 0));
    // The card still counts as new.
    assert_eq!(front.read_frame(5)[1], 0x08);
}

#[test]
fn a_read_past_the_end_stops_after_the_frame_number() {
    let mut front = Front::new();
    front.sockets.set_card(0, Some(MemoryCard::new()));
    let answers = front.command(0, &[0x81, 0x52, 0, 0, 0x04, 0x00, 0, 0, 0, 0]);
    assert_eq!(answers[6..], [0x5c, 0x5d, 0xff, 0xff]);
    assert_eq!(front.byte(0), (0xff, None));
}

#[test]
fn a_card_names_its_size() {
    let mut front = Front::new();
    front.sockets.set_card(1, Some(MemoryCard::new()));
    let answers = front.command(1, &[0x81, 0x53, 0, 0, 0, 0, 0, 0, 0, 0]);
    let expected = [0xff, 0x08, 0x5a, 0x5d, 0x5c, 0x5d, 0x04, 0x00, 0x00, 0x80];
    assert_eq!(answers, expected);
    assert_eq!(front.command(1, &[0x81, 0x99]), [0xff, 0x08]);
}

#[test]
fn a_read_waits_for_the_card() {
    let mut front = Front::new();
    front.sockets.set_card(0, Some(MemoryCard::new()));
    front.sockets.select(Some(0));
    let due: Vec<_> = [0x81, 0x52, 0, 0, 0, 0, 0, 0]
        .into_iter()
        .map(|sent| front.byte(sent).1.unwrap())
        .collect();
    // 1,500 clocks from the first bit, at 136 clocks for each of eight bits.
    let usual = 1_500 - 8 * 136;
    let late = usual + 31_000;
    assert_eq!(due, [usual, usual, usual, usual, usual, usual, late, usual]);
}

#[test]
fn a_pad_and_a_card_share_a_port() {
    let mut front = Front::new();
    front.sockets.set_pad(0, Some(DigitalPad::new()));
    front.sockets.set_card(0, Some(MemoryCard::new()));
    let pad = front.command(0, &[0x01, 0x42, 0, 0, 0]);
    assert_eq!(pad, [0xff, 0x41, 0x5a, 0xff, 0xff]);
    assert_eq!(front.read_frame(0)[1..4], [0x08, 0x5a, 0x5d]);
}

#[test]
fn a_new_selection_drops_the_acknowledge() {
    let mut front = Front::new();
    front.sockets.set_pad(0, Some(DigitalPad::new()));
    front.sockets.select(Some(0));
    assert!(!front.sockets.select(Some(0)));
    front.sockets.exchange(0x01, &mut front.memory);
    assert!(front.sockets.wait().is_some());
    assert!(front.sockets.select(None));
    assert_eq!(front.sockets.wait(), None);
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn a_copy_goes_on_with_the_exchange() {
    let mut front = Front::new();
    front.sockets.set_pad(0, Some(DigitalPad::new()));
    front.sockets.set_card(0, Some(MemoryCard::new()));
    front.sockets.select(Some(0));
    for sent in [0x81, 0x52, 0, 0, 0] {
        front.byte(sent);
    }
    let mut bytes = Bytes(Vec::new());
    front.sockets.put(&mut bytes);
    let mut copy = FrontSockets::new();
    copy.get(&mut bytes.0.as_slice()).unwrap();
    assert_eq!(copy, front.sockets);
}
