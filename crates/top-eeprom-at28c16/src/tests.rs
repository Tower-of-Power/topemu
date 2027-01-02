// SPDX-License-Identifier: MPL-2.0
//! Byte writes, polling and a snapshot in the middle of a write.

extern crate std;

use super::*;
use top_state::{Put, ScalarState, file};

#[derive(Default)]
struct Bytes(std::vec::Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

const ID: MemId = MemId {
    path: [7, 0, 0, 0],
    key: 1,
};
const WRITE: u64 = 1000;

fn blank() -> Eeprom {
    Eeprom::new(ID, WRITE, &[0xff; SIZE])
}

/// The same chip after a trip through a state file.
fn restored(chip: &Eeprom) -> Eeprom {
    let mut saved = State::IDLE;
    chip.save_scalars(&mut saved);
    let mut bytes = Bytes::default();
    saved.write_file_scalars(&mut bytes);
    let mut loaded = State::IDLE;
    loaded.read_file_scalars(&mut bytes.0.as_slice()).unwrap();
    Eeprom::validate(&loaded, &()).unwrap();
    let mut new = Eeprom::new(ID, WRITE, &[0; SIZE]);
    new.load_scalars(&loaded);
    chip.blocks(|block| {
        assert_eq!(block.class(), MemClass::Durable);
        new.blocks_mut(|other| assert!(other.write(0, block.bytes())));
    });
    new
}

#[test]
fn a_write_polls_at_every_address_until_its_end() {
    let mut chip = blank();
    chip.write(50, 0x123, 0xa5);
    assert_eq!(chip.busy_until(), Some(1050));
    for address in [0x123, 0, 0x7ff] {
        assert_eq!(chip.read(1049, address), 0x25);
    }
    assert_eq!(chip.bytes(), &[0xff; SIZE]);
    assert_eq!(chip.read(1050, 0x123), 0xa5);
    assert_eq!(chip.read(1050, 0x122), 0xff);
    assert_eq!(chip.busy_until(), None);
    assert_eq!(chip.bytes()[0x123], 0xa5);
}

#[test]
fn bits_go_both_ways_without_an_erase() {
    let mut chip = blank();
    for (at, data) in [(0, 0x00), (1000, 0xff), (2000, 0x5a)] {
        chip.write(at, 9, data);
        assert_eq!(chip.read(at + 1, 9), data ^ 0x80);
    }
    assert_eq!(chip.read(3000, 9), 0x5a);
}

#[test]
fn a_write_during_a_write_is_lost() {
    let mut chip = blank();
    chip.write(0, 1, 0x11);
    chip.write(999, 2, 0x22);
    assert_eq!(chip.busy_until(), Some(1000));
    // At the deadline the chip is free again.
    chip.write(1000, 3, 0x33);
    assert_eq!(chip.busy_until(), Some(2000));
    chip.advance(2000);
    assert_eq!(chip.bytes()[..4], [0xff, 0x11, 0xff, 0x33]);
}

#[test]
fn an_equal_value_takes_the_full_time() {
    let mut chip = blank();
    chip.write(0, 0, 0xff);
    assert_eq!(chip.read(999, 0), 0x7f);
    assert_eq!(chip.read(1000, 0), 0xff);
}

#[test]
fn only_eleven_address_lines_count() {
    let mut chip = blank();
    chip.write(0, 0xf801, 0x44);
    assert_eq!(chip.read(1000, 0x0801), 0x44);
    assert_eq!(chip.bytes()[1], 0x44);
}

#[test]
fn a_board_without_a_write_time_sees_the_byte_at_once() {
    let mut chip = Eeprom::new(ID, 0, &[0xff; SIZE]);
    chip.write(7, 5, 0x12);
    assert_eq!(chip.busy_until(), None);
    assert_eq!(chip.peek(5), 0x12);
}

#[test]
fn a_snapshot_keeps_the_write_that_runs() {
    let mut chip = blank();
    chip.write(0, 0x7ff, 0x80);
    let mut chip = restored(&chip);
    assert_eq!(chip.read(999, 0), 0x00);
    assert_eq!(chip.read(1000, 0x7ff), 0x80);
    assert_eq!(restored(&chip).bytes(), chip.bytes());
}

#[test]
fn e28c_layout_and_validation() {
    file::assert_locked_layout(Eeprom::CHUNK, Eeprom::VERSION, file::layout::<State>());
    let mut state = State {
        address: 1,
        ..State::IDLE
    };
    assert!(Eeprom::validate(&state, &()).is_err());
    state.deadline = Some(10);
    assert!(Eeprom::validate(&state, &()).is_ok());
}
