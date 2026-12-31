// SPDX-License-Identifier: MPL-2.0
//! Wire-level transfers against a made-up store.

extern crate std;

use super::*;
use std::vec::Vec;
use top_state::{Pod, Put, file};

#[derive(Default)]
struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

const ID: MemId = MemId {
    path: [6, 0, 0, 1],
    key: 1,
};
const CYCLE: u64 = 1000;
const RESPONSE: [u8; 4] = [0x96, 0x01, 0x5c, 0xe3];
const WRITE: [u8; 8] = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
const READ: [u8; 8] = [0xa1, 0xb2, 0xc3, 0xd4, 0xe5, 0xf6, 0x07, 0x18];
const WRONG: [u8; 8] = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x89];

fn image() -> [u8; IMAGE_LEN] {
    let mut image = [0; IMAGE_LEN];
    image[..4].copy_from_slice(&RESPONSE);
    image[4..12].copy_from_slice(&WRITE);
    image[12..20].copy_from_slice(&READ);
    for (byte, value) in image[20..].iter_mut().zip(0x40..) {
        *byte = value;
    }
    image
}

struct Host {
    chip: X76F100,
    now: u64,
    pins: u8,
}

impl Host {
    /// A selected part with both lines released and the clock low.
    fn new() -> Self {
        let store = X76F100::store_from_image(&image());
        let mut host = Self {
            chip: X76F100::new(ID, CYCLE, &store),
            now: 100,
            pins: CS,
        };
        host.set(SDA);
        host
    }

    fn set(&mut self, pins: u8) {
        self.now += 1;
        self.pins = pins;
        self.chip.drive(self.now, pins);
    }

    fn start(&mut self) {
        self.set(self.pins | SDA);
        self.set(SDA | SCL);
        self.set(SCL);
        self.set(0);
    }

    fn stop(&mut self) {
        self.set(0);
        self.set(SCL);
        self.set(SCL | SDA);
        self.set(SDA);
    }

    /// One clock. Returns the level of the wired line while it is high.
    fn clock(&mut self, level: bool) -> bool {
        let data = if level { SDA } else { 0 };
        self.set(data);
        self.set(data | SCL);
        let line = level && self.chip.data_out();
        self.set(data);
        line
    }

    /// Send a byte and return whether the part acknowledged it.
    fn send(&mut self, byte: u8) -> bool {
        for bit in (0..8).rev() {
            self.clock(byte & (1 << bit) != 0);
        }
        !self.clock(true)
    }

    fn receive(&mut self, more: bool) -> u8 {
        let mut byte = 0;
        for _ in 0..8 {
            byte = (byte << 1) | u8::from(self.clock(true));
        }
        self.clock(!more);
        byte
    }

    fn command(&mut self, byte: u8) -> bool {
        self.start();
        self.send(byte)
    }

    fn login(&mut self, command: u8, password: [u8; 8]) {
        assert!(self.command(command));
        for byte in password {
            assert!(self.send(byte));
        }
    }

    fn wait(&mut self) {
        self.now += CYCLE;
        self.chip.advance(self.now);
        assert_eq!(self.chip.busy_until(), None);
    }

    /// Log in, wait for the cycle and poll the password once.
    fn open(&mut self, command: u8, password: [u8; 8]) -> bool {
        self.login(command, password);
        self.wait();
        self.command(POLL_PASSWORD)
    }

    fn write(&mut self, command: u8, bytes: &[u8]) {
        assert!(self.open(command, WRITE));
        for &byte in bytes {
            assert!(self.send(byte));
        }
        self.stop();
    }

    fn array(&self) -> &[u8] {
        &self.chip.bytes()[ARRAY..RETRIES]
    }

    fn retries(&self) -> u8 {
        self.chip.bytes()[RETRIES]
    }

    /// Replace the part with one restored from its encoded state.
    fn restore(&mut self) {
        let mut saved = State::reset();
        self.chip.save_scalars(&mut saved);
        let mut bytes = Bytes::default();
        saved.put_file(&mut bytes);
        let mut loaded = State::reset();
        loaded.get_file(&mut bytes.0.as_slice()).unwrap();
        X76F100::validate(&loaded, &()).unwrap();
        let mut new = X76F100::new(ID, CYCLE, &[0; STORE_LEN]);
        new.load_scalars(&loaded);
        self.chip.blocks(|block| {
            assert_eq!(block.class(), MemClass::Durable);
            new.blocks_mut(|other| assert!(other.write(0, block.bytes())));
        });
        assert_eq!(new.state, saved);
        self.chip = new;
    }
}

#[test]
fn read_starts_at_the_sector_and_wraps_after_the_last() {
    let mut host = Host::new();
    assert!(host.open(0x81 | (12 << 1), READ));
    host.restore();
    for expected in (0xa0..=0xaf).chain(0x40..0x4f) {
        assert_eq!(host.receive(true), expected);
    }
    assert_eq!(host.receive(false), 0x4f);
    host.stop();
    assert_eq!(host.chip.bytes()[..IMAGE_LEN], image());
}

#[test]
fn a_save_in_the_middle_of_any_byte_resumes_the_transfer() {
    let mut host = Host::new();
    host.start();
    for bit in [true, false, false, false, false] {
        host.clock(bit);
    }
    host.restore();
    for bit in [false, true, true] {
        host.clock(bit);
    }
    host.restore();
    assert!(!host.clock(true));
    for byte in &READ[..5] {
        assert!(host.send(*byte));
    }
    host.restore();
    for byte in &READ[5..] {
        assert!(host.send(*byte));
    }
    host.restore();
    host.wait();
    assert!(host.command(POLL_PASSWORD));
    assert!(!host.clock(true));
    assert!(host.clock(true));
    host.restore();
    // 0x48 continues after its first two bits.
    for expected in [false, false, true, false, false, false] {
        assert_eq!(host.clock(true), expected);
    }
}

#[test]
fn password_poll_fails_until_the_cycle_ends() {
    let mut host = Host::new();
    host.login(0x81, READ);
    let end = host.chip.busy_until().unwrap();
    assert!(end > host.now);
    assert!(!host.command(POLL_PASSWORD));
    assert!(!host.command(0x81));
    host.stop();
    host.now = end - 1;
    host.chip.advance(host.now);
    assert_eq!(host.chip.busy_until(), Some(end));
    host.wait();
    assert!(host.command(POLL_PASSWORD));
    assert_eq!(host.receive(false), 0x40);
}

#[test]
fn each_command_takes_its_own_password() {
    let mut host = Host::new();
    assert!(!host.open(0x81, WRITE));
    assert!(!host.open(0x80, READ));
    assert!(!host.open(CHANGE_READ_PASSWORD, READ));
    assert_eq!(host.retries(), 3);
    assert!(host.open(0x80, WRITE));
    assert_eq!(host.retries(), 0);
}

#[test]
fn the_eighth_wrong_password_clears_passwords_and_array() {
    let mut host = Host::new();
    for tries in 1..8 {
        assert!(!host.open(0x80, WRONG));
        assert_eq!(host.retries(), tries);
    }
    assert_eq!(host.chip.bytes()[..IMAGE_LEN], image());
    host.login(0x80, WRONG);
    host.restore();
    assert_eq!(host.chip.bytes()[..IMAGE_LEN], image());
    host.wait();
    assert_eq!(host.chip.bytes()[..4], RESPONSE);
    assert!(host.chip.bytes()[4..].iter().all(|&byte| byte == 0));
    assert!(!host.command(POLL_PASSWORD));
    assert!(host.open(0x81, [0; 8]));
}

#[test]
fn a_correct_password_restarts_the_count() {
    let mut host = Host::new();
    for _ in 0..3 {
        for _ in 0..7 {
            assert!(!host.open(0x81, WRONG));
        }
        assert!(host.open(0x81, READ));
        host.receive(false);
        host.stop();
    }
    assert_eq!(host.chip.bytes()[..IMAGE_LEN], image());
}

#[test]
fn a_sector_write_commits_when_its_cycle_ends() {
    let mut host = Host::new();
    let new = [0xf0, 0xe1, 0xd2, 0xc3, 0xb4, 0xa5, 0x96, 0x87];
    host.write(0x80 | (3 << 1), &new);
    assert_eq!(host.array(), &image()[ARRAY..]);
    assert!(!host.command(0x81));
    host.restore();
    host.wait();
    assert_eq!(host.array()[24..32], new);
    assert_eq!(host.array()[..24], image()[ARRAY..ARRAY + 24]);
    assert_eq!(host.array()[32..], image()[ARRAY + 32..]);
    assert!(!host.command(POLL_PASSWORD));
    assert!(host.command(0x81));
}

#[test]
fn a_write_of_any_other_length_changes_nothing() {
    for length in [0, 7, 9, 16, 17] {
        let mut host = Host::new();
        host.write(0x80, &[0; 17][..length]);
        assert_eq!(host.chip.busy_until(), None, "{length} bytes");
        assert_eq!(host.chip.bytes()[..IMAGE_LEN], image());
    }
    // Eight bytes and part of a ninth, then eight bytes and no stop.
    let mut host = Host::new();
    assert!(host.open(0x80, WRITE));
    for _ in 0..8 {
        assert!(host.send(0));
    }
    host.clock(false);
    host.stop();
    assert_eq!(host.chip.busy_until(), None);
    assert!(host.open(0x80, WRITE));
    for _ in 0..8 {
        assert!(host.send(0));
    }
    host.start();
    host.stop();
    assert_eq!(host.chip.busy_until(), None);
    assert_eq!(host.chip.bytes()[..IMAGE_LEN], image());
}

#[test]
fn passwords_change_with_the_write_password_and_confirm_by_poll() {
    let mut host = Host::new();
    host.write(CHANGE_READ_PASSWORD, &WRONG);
    assert!(!host.command(POLL_PASSWORD));
    host.wait();
    assert!(host.command(POLL_PASSWORD));
    assert!(!host.command(POLL_PASSWORD));
    assert!(host.open(0x81, WRONG));
    host.receive(false);
    host.write(CHANGE_WRITE_PASSWORD, &READ);
    host.wait();
    assert!(!host.open(0x80, WRITE));
    assert!(host.open(0x80, READ));
    assert_eq!(host.array(), &image()[ARRAY..]);
}

#[test]
fn unsupported_commands_get_no_acknowledge() {
    let mut host = Host::new();
    for command in 0..=0xff {
        let expected = matches!(command, 0x80..=0x9b | 0xfc | 0xfe);
        assert_eq!(host.command(command), expected, "{command:02x}");
        host.stop();
    }
    assert_eq!(host.retries(), 0);
}

#[test]
fn a_stop_in_standby_keeps_an_accepted_password() {
    let mut host = Host::new();
    host.login(0x81, READ);
    // The cycle ends between the refused poll and its stop.
    assert!(!host.command(POLL_PASSWORD));
    host.wait();
    host.stop();
    assert!(host.command(POLL_PASSWORD));
    assert_eq!(host.receive(false), image()[ARRAY]);
    // This stop ends the transfer, and the access with it.
    host.stop();
    assert!(!host.command(POLL_PASSWORD));
}

#[test]
fn deselecting_or_stopping_a_transfer_drops_an_accepted_password() {
    let mut host = Host::new();
    host.login(0x81, READ);
    host.wait();
    host.start();
    host.stop();
    assert!(!host.command(POLL_PASSWORD));
    host.login(0x81, READ);
    host.set(CS | SDA);
    assert!(host.chip.data_out());
    host.wait();
    host.set(SDA);
    assert!(!host.command(POLL_PASSWORD));
    assert_eq!(host.retries(), 0);
}

/// Datasheet figure 7: one clock inside the pulse, then a bit per clock.
fn pulse_reset(host: &mut Host) {
    for pins in [RST, RST | SCL, RST, 0] {
        host.set(pins | SDA);
    }
}

#[test]
fn response_to_reset_is_sent_low_bit_first_and_repeats() {
    let mut host = Host::new();
    pulse_reset(&mut host);
    for round in 0..2 {
        for expected in RESPONSE {
            let mut byte = 0;
            for bit in 0..8 {
                byte |= u8::from(host.clock(true)) << bit;
            }
            assert_eq!(byte, expected, "round {round}");
            host.restore();
        }
    }
    host.set(CS | SDA);
    assert!(host.chip.data_out());
    host.set(SDA);
    assert!((0..32).all(|_| host.clock(true)));
}

fn response(host: &mut Host) -> [u8; 4] {
    [(); 4].map(|()| (0..8).fold(0, |byte, bit| byte | (u8::from(host.clock(true)) << bit)))
}

#[test]
fn a_reset_pulse_answers_unless_it_interrupts_a_response_or_a_cycle() {
    const SILENT: [u8; 4] = [0xff; 4];
    let mut host = Host::new();
    // In a command, in a password and in data of both directions.
    host.start();
    host.clock(true);
    pulse_reset(&mut host);
    assert_eq!(response(&mut host), RESPONSE);
    host.set(CS | SDA);
    host.set(SDA);
    assert!(host.command(0x81));
    assert!(host.send(READ[0]));
    pulse_reset(&mut host);
    assert_eq!(response(&mut host), RESPONSE);
    // One whole response has ended, so the next pulse gives another.
    pulse_reset(&mut host);
    assert_eq!(response(&mut host), RESPONSE);
    for (command, password) in [(0x81, READ), (0x80, WRITE)] {
        host.set(CS | SDA);
        host.set(SDA);
        assert!(host.open(command, password));
        pulse_reset(&mut host);
        assert_eq!(response(&mut host), RESPONSE);
    }

    // The pulse in the middle stops the response, and the next one answers.
    host.clock(true);
    pulse_reset(&mut host);
    assert_eq!(response(&mut host), SILENT);
    pulse_reset(&mut host);
    assert_eq!(response(&mut host), RESPONSE);

    // In a cycle the pulse does nothing at all.
    host.set(CS | SDA);
    host.set(SDA);
    host.login(0x81, READ);
    pulse_reset(&mut host);
    assert_eq!(response(&mut host), SILENT);
    host.wait();
    assert!(host.command(POLL_PASSWORD));
    assert_eq!(host.receive(false), 0x40);
    assert_eq!(host.array(), &image()[ARRAY..]);
}

#[test]
fn a_reset_pulse_answers_in_standby_with_an_accepted_password() {
    let mut host = Host::new();
    host.login(0x81, READ);
    assert!(!host.command(POLL_PASSWORD));
    host.wait();
    host.stop();
    pulse_reset(&mut host);
    assert_eq!(response(&mut host), RESPONSE);
    // The pulse resets the part, so the password is gone.
    host.set(CS | SDA);
    host.set(SDA);
    assert!(!host.command(POLL_PASSWORD));
}

#[test]
fn starts_and_stops_are_not_seen_while_the_part_drives() {
    let mut host = Host::new();
    assert!(host.open(0x81, READ));
    host.set(SDA | SCL);
    host.set(SCL);
    host.set(SDA | SCL);
    host.set(SDA);
    // That clock carried the first bit of 0x40.
    for expected in [true, false, false, false, false, false, false] {
        assert_eq!(host.clock(true), expected);
    }
}

#[test]
fn only_deselecting_the_part_makes_it_take_a_command_after_a_response() {
    let mut host = Host::new();
    pulse_reset(&mut host);
    assert_eq!(response(&mut host), RESPONSE);
    // The second round has begun. The start and the stop take one clock each.
    host.start();
    host.stop();
    let bits = u32::from_le_bytes(RESPONSE);
    for bit in 2..32 {
        assert_eq!(host.clock(true), bits & (1 << bit) != 0, "bit {bit}");
    }
    host.set(CS | SDA);
    host.set(SDA);
    assert!(host.open(0x81, READ));
    assert_eq!(host.receive(false), 0x40);
}

#[test]
fn data_changing_with_the_clock_is_not_a_start() {
    let mut host = Host::new();
    host.set(SCL);
    host.set(SDA);
    for bit in (0..8).rev() {
        host.clock(0x81 & (1 << bit) != 0);
    }
    assert!(host.clock(true));
}

#[test]
fn layout_is_locked_and_states_are_validated() {
    file::assert_locked_layout(X76F100::CHUNK, X76F100::VERSION, file::layout::<State>());
    let reset = State::reset();
    assert!(reset.valid());
    let broken = [
        State {
            deadline: Some(1),
            ..reset
        },
        State {
            cycle: Cycle::Accept,
            ..reset
        },
        State {
            command: 0x9c,
            ..reset
        },
        State { ack: true, ..reset },
        State {
            phase: Phase::Command,
            ..reset
        },
        State {
            phase: Phase::DataOut,
            pins: 0,
            ..reset
        },
        State {
            phase: Phase::Response,
            pins: 0,
            index: 32,
            ..reset
        },
    ];
    for state in broken {
        assert!(!state.valid(), "{state:?}");
    }
}
