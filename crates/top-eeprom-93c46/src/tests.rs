// SPDX-License-Identifier: MPL-2.0
//! Wire-level commands with independent byte and word expectations.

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
const TIMING: Timing = Timing {
    write: 7,
    erase: 5,
    write_all: 13,
    erase_all: 11,
};

/// What a test needs to build either part.
trait Part: Copy {
    type Saved: ScalarState;
    fn blank(self, fill: u8) -> Serial<Self>;
    fn cold(self) -> Self::Saved;
}

impl Part for Organization {
    type Saved = State;
    fn blank(self, fill: u8) -> Eeprom93c46 {
        Eeprom93c46::new(ID, self, TIMING, &[fill; 128])
    }
    fn cold(self) -> State {
        State::reset(self)
    }
}

impl Part for Bytes256 {
    type Saved = State56;
    fn blank(self, fill: u8) -> Eeprom93c56 {
        Eeprom93c56::new(ID, TIMING, &[fill; 256])
    }
    fn cold(self) -> State56 {
        State56::reset()
    }
}

struct Pins<C> {
    chip: Serial<C>,
    now: u64,
    address: u8,
    width: u8,
}

impl Pins<Organization> {
    fn new(org: Organization) -> Self {
        let (address, width) = match org {
            Organization::X8 => (7, 8),
            Organization::X16 => (6, 16),
        };
        Self {
            chip: org.blank(0xff),
            now: 100,
            address,
            width,
        }
    }
}

impl Pins<Bytes256> {
    fn large() -> Self {
        Self {
            chip: Bytes256.blank(0xff),
            now: 100,
            address: 9,
            width: 8,
        }
    }
}

impl<C: Part> Pins<C>
where
    Serial<C>: Stateful<Config = C, Scalars = C::Saved>,
{
    fn clock(&mut self, bit: bool) -> bool {
        self.chip.drive(self.now, true, false, bit);
        self.chip.drive(self.now, true, true, bit);
        self.chip.drive(self.now, true, true, !bit);
        self.chip.data_out()
    }

    fn send(&mut self, value: u16, count: u8) {
        for i in (0..count).rev() {
            self.clock(value & (1 << i) != 0);
        }
    }

    fn command(&mut self, opcode: u16, address: u16) {
        self.chip.drive(self.now, false, false, false);
        self.clock(false);
        self.clock(true);
        self.send(opcode, 2);
        self.send(address, self.address);
    }

    fn special(&mut self, sub: u16) {
        self.command(0, (sub << (self.address - 2)) | 3);
    }

    fn read(&mut self) -> u16 {
        let mut word = 0;
        for _ in 0..self.width {
            word = (word << 1) | u16::from(self.clock(false));
            assert_eq!(self.chip.data_out(), word & 1 != 0);
        }
        word
    }

    fn restore(&mut self) {
        let config = *self.chip.config();
        let mut new = config.blank(0);
        let mut saved = config.cold();
        self.chip.save_scalars(&mut saved);
        let mut bytes = Bytes::default();
        saved.write_file_scalars(&mut bytes);
        let mut loaded = config.cold();
        loaded.read_file_scalars(&mut bytes.0.as_slice()).unwrap();
        Serial::<C>::validate(&loaded, &config).unwrap();
        new.load_scalars(&loaded);
        self.chip.blocks(|block| {
            assert_eq!(block.class(), MemClass::Durable);
            new.blocks_mut(|other| assert!(other.write(0, block.bytes())));
        });
        assert_eq!(new.state, self.chip.state);
        self.chip = new;
    }

    fn poll(&mut self, ticks: u64) {
        assert_eq!(self.chip.busy_until(), Some(self.now + ticks));
        self.chip.drive(self.now, false, false, false);
        assert!(self.chip.data_out());
        self.now += ticks - 1;
        assert!(!self.clock(true));
        self.restore();
        assert!(!self.chip.data_out());
        self.now += 1;
        self.chip.advance(self.now);
        assert!(self.chip.data_out());
        assert_eq!(self.chip.busy_until(), None);
    }
}

fn exercise(org: Organization, last: u16, pattern: u16, erased: u16, expected: &[u8]) {
    let mut pins = Pins::new(org);
    pins.command(1, last);
    pins.send(pattern, pins.width);
    assert_eq!(pins.chip.busy_until(), None);
    pins.special(3);
    pins.command(1, last);
    pins.send(pattern >> 4, pins.width - 4);
    pins.restore();
    pins.send(pattern, 4);
    assert_eq!(pins.chip.bytes(), &[0xff; 128]);
    pins.poll(7);
    assert_eq!(&pins.chip.bytes()[128 - expected.len()..], expected);
    pins.special(0);
    pins.command(3, last);
    assert_eq!(pins.chip.busy_until(), None);
    pins.command(2, last);
    assert!(!pins.chip.data_out());
    pins.restore();
    assert_eq!(pins.read(), pattern);
    assert_eq!(pins.read(), erased);
    pins.special(3);
    pins.command(3, last);
    pins.poll(5);
    assert_eq!(pins.chip.bytes(), &[0xff; 128]);
}

#[test]
fn x8_ewen_write_busy_ewds_read_wrap_and_erase() {
    exercise(Organization::X8, 127, 0xa2, 0xff, &[0xa2]);
}

#[test]
fn x16_ewen_write_busy_ewds_read_wrap_and_erase() {
    exercise(Organization::X16, 63, 0xa251, 0xffff, &[0xa2, 0x51]);
}

#[test]
fn abort_write_all_and_erase_all_both_widths() {
    for org in [Organization::X8, Organization::X16] {
        let mut pins = Pins::new(org);
        pins.special(3);
        pins.command(1, 0);
        pins.send(0, pins.width - 1);
        pins.special(1);
        pins.send(0x125a, pins.width);
        pins.poll(13);
        let expected: &[u8] = if pins.width == 8 {
            &[0x5a]
        } else {
            &[0x12, 0x5a]
        };
        assert!(
            pins.chip
                .bytes()
                .chunks(expected.len())
                .all(|v| v == expected)
        );
        pins.special(2);
        pins.poll(11);
        assert_eq!(pins.chip.bytes(), &[0xff; 128]);
    }
}

#[test]
fn e93c_layout_and_configuration_validation() {
    file::assert_locked_layout(
        Eeprom93c46::CHUNK,
        Eeprom93c46::VERSION,
        file::layout::<State>(),
    );
    let mut state = State::reset(Organization::X8);
    assert!(Eeprom93c46::validate(&state, &Organization::X16).is_err());
    state.deadline = Some(10);
    assert!(Eeprom93c46::validate(&state, &Organization::X8).is_err());
}

#[test]
fn e956_layout_and_validation() {
    file::assert_locked_layout(
        Eeprom93c56::CHUNK,
        Eeprom93c56::VERSION,
        file::layout::<State56>(),
    );
    let mut state = State56::reset();
    state.address = 255;
    assert!(Eeprom93c56::validate(&state, &Bytes256).is_ok());
    state.deadline = Some(10);
    assert!(Eeprom93c56::validate(&state, &Bytes256).is_err());
}

#[test]
fn a_93c56_shifts_nine_address_bits_and_ignores_the_first() {
    let mut pins = Pins::large();
    pins.special(3);
    // Both values of the ignored bit name the same cell.
    for (address, cell, value) in [
        (0x000, 0x00, 0x12),
        (0x1ff, 0xff, 0x34),
        (0x100, 0x00, 0x56),
        (0x0ff, 0xff, 0x78),
        (0x180, 0x80, 0x9a),
    ] {
        pins.command(1, address);
        pins.send(value, 8);
        pins.restore();
        pins.poll(7);
        assert_eq!(u16::from(pins.chip.bytes()[cell]), value);
    }
    let changed = pins.chip.bytes().iter().filter(|&&b| b != 0xff).count();
    assert_eq!(changed, 3);
    for top in [0, 0x100] {
        pins.command(2, top | 0xff);
        assert!(!pins.chip.data_out());
        assert_eq!(pins.read(), 0x78);
        pins.restore();
        assert_eq!(pins.read(), 0x56);
        assert_eq!(pins.read(), 0xff);
    }
    // One clock less leaves the command open.
    pins.command(2, 0xff);
    pins.chip.drive(pins.now, false, false, false);
    pins.clock(true);
    pins.send(2, 2);
    pins.send(0xff, 8);
    assert!(pins.chip.data_out());
    pins.restore();
    pins.clock(true);
    assert!(!pins.chip.data_out());
    assert_eq!(pins.read(), 0x78);
}

#[test]
fn a_93c56_protects_aborts_and_programs_every_cell() {
    let mut pins = Pins::large();
    for (opcode, address) in [(1, 7), (3, 7), (0, 0x080), (0, 0x100)] {
        pins.command(opcode, address);
        pins.send(0, 8);
        assert_eq!(pins.chip.busy_until(), None);
    }
    assert_eq!(pins.chip.bytes(), &[0xff; 256]);
    pins.special(3);
    pins.command(1, 7);
    pins.send(0, 7);
    pins.special(1);
    pins.send(0x5a, 8);
    pins.poll(13);
    assert_eq!(pins.chip.bytes(), &[0x5a; 256]);
    pins.command(3, 0x1fe);
    pins.poll(5);
    assert_eq!(pins.chip.bytes()[0xfd..], [0x5a, 0xff, 0x5a]);
    pins.special(2);
    pins.poll(11);
    assert_eq!(pins.chip.bytes(), &[0xff; 256]);
    pins.special(0);
    pins.command(1, 0);
    pins.send(0, 8);
    assert_eq!(pins.chip.busy_until(), None);
}
