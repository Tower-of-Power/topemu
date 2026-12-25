// SPDX-License-Identifier: MPL-2.0
//! The host registers against the document the crate header cites.

use top_psx_cdc::{Cdc, Command, Interrupt, SectorMemory, Snapshot, error, mode, stat};
use top_state::{MemId, Pod, Put};

const IDLE: u8 = 0x18;

/// Selects a bank and writes one register of it.
fn write(cdc: &mut Cdc, bank: u8, port: u8, value: u8) {
    cdc.write(0, bank);
    cdc.write(port, value);
}

/// Reads one address with an empty sector memory.
fn port(cdc: &mut Cdc, port: u8) -> u8 {
    let id = MemId {
        path: [4, 0, 0, 0],
        key: 1,
    };
    cdc.read(port, &SectorMemory::new(id))
}

fn read(cdc: &mut Cdc, bank: u8, address: u8) -> u8 {
    cdc.write(0, bank);
    port(cdc, address)
}

#[test]
fn status_bits() {
    let mut cdc = Cdc::new();
    assert_eq!(cdc.status(), IDLE);
    for bank in 0..4 {
        cdc.write(0, 0xfc | bank);
        assert_eq!(cdc.status(), IDLE | bank);
    }
    cdc.set_adpcm_busy(true);
    assert_eq!(read(&mut cdc, 0, 0), IDLE | 0x04);
}

#[test]
fn parameter_queue_holds_sixteen_bytes() {
    let mut cdc = Cdc::new();
    for value in 0..15 {
        write(&mut cdc, 0, 2, value);
    }
    assert_eq!(cdc.status() & 0x18, 0x10);
    write(&mut cdc, 0, 2, 15);
    assert_eq!(cdc.status() & 0x18, 0);
    write(&mut cdc, 0, 2, 99);
    write(&mut cdc, 0, 1, 0x19);
    let request = cdc.take_command().expect("a command waits");
    assert_eq!(request.number, 0x19);
    assert_eq!(request.parameters(), (0..16).collect::<Vec<u8>>());
    assert_eq!(cdc.status() & 0x18, 0x18);
}

#[test]
fn parameter_queue_clear() {
    let mut cdc = Cdc::new();
    write(&mut cdc, 0, 2, 1);
    write(&mut cdc, 1, 3, 0x40);
    assert_eq!(cdc.status() & 0x08, 0x08);
}

#[test]
fn a_command_and_its_two_responses() {
    let mut cdc = Cdc::new();
    write(&mut cdc, 1, 2, 0x1f);
    write(&mut cdc, 0, 1, 0x0a);
    assert_eq!(cdc.status() & 0x80, 0x80);
    assert!(cdc.take_command().is_some());
    assert!(cdc.take_command().is_none(), "taken once");
    assert_eq!(cdc.status() & 0x80, 0x80, "busy until the response");

    cdc.respond(Interrupt::Acknowledge, &[stat::MOTOR_ON]);
    assert_eq!(cdc.status() & 0xa0, 0x20);
    assert!(cdc.interrupt() && cdc.pending());
    assert_eq!(read(&mut cdc, 1, 3), 0xe3);
    assert_eq!(port(&mut cdc, 1), 0x02);
    assert_eq!(cdc.status() & 0x20, 0);
    write(&mut cdc, 1, 3, 0x07);
    assert!(!cdc.interrupt() && !cdc.pending());
    assert_eq!(read(&mut cdc, 3, 3), 0xe0);

    cdc.respond(Interrupt::Complete, &[stat::MOTOR_ON]);
    assert_eq!(read(&mut cdc, 1, 3), 0xe2);
}

#[test]
fn a_command_waits_for_the_pending_response() {
    let mut cdc = Cdc::new();
    cdc.respond(Interrupt::Acknowledge, &[0]);
    write(&mut cdc, 0, 1, 0x01);
    assert!(cdc.take_command().is_none());
    assert_eq!(cdc.status() & 0x80, 0x80);
    // A later command replaces the one that waits.
    write(&mut cdc, 0, 1, 0x02);
    write(&mut cdc, 1, 3, 0x1f);
    assert_eq!(cdc.take_command().map(|request| request.number), Some(2));
}

#[test]
fn result_queue_padding_and_wrap() {
    let mut cdc = Cdc::new();
    cdc.respond(Interrupt::Acknowledge, &[1, 2, 3]);
    let first: Vec<u8> = (0..16).map(|_| port(&mut cdc, 1)).collect();
    assert_eq!(first[..4], [1, 2, 3, 0]);
    assert!(first[3..].iter().all(|&byte| byte == 0));
    assert_eq!([port(&mut cdc, 1), port(&mut cdc, 1)], [1, 2]);
    assert_eq!(cdc.status() & 0x20, 0, "the flag does not come back");
}

#[test]
fn an_acknowledge_drains_the_result_queue() {
    let mut cdc = Cdc::new();
    cdc.respond(Interrupt::Acknowledge, &[1, 2]);
    // One flag alone changes the type and keeps the response.
    write(&mut cdc, 1, 3, 0x01);
    assert_eq!(port(&mut cdc, 3), 0xe2);
    assert_eq!(cdc.status() & 0x20, 0x20);
    write(&mut cdc, 1, 3, 0x07);
    assert_eq!(cdc.status() & 0x20, 0);
}

#[test]
fn interrupt_mask() {
    let mut cdc = Cdc::new();
    cdc.respond(Interrupt::Acknowledge, &[]);
    assert!(!cdc.interrupt());
    write(&mut cdc, 1, 2, 0xff);
    assert!(cdc.interrupt());
    // The mask reads back in banks 0 and 2, upper bits set.
    assert_eq!(read(&mut cdc, 0, 3), 0xff);
    write(&mut cdc, 1, 2, 0x04);
    assert_eq!(read(&mut cdc, 2, 3), 0xe4);
    assert!(!cdc.interrupt());
}

#[test]
fn volumes_apply_on_request() {
    let mut cdc = Cdc::new();
    let normal = cdc.volume();
    assert_eq!(normal, [0x80, 0, 0x80, 0]);
    write(&mut cdc, 2, 2, 0x11);
    write(&mut cdc, 2, 3, 0x22);
    write(&mut cdc, 3, 1, 0x33);
    write(&mut cdc, 3, 2, 0x44);
    assert_eq!(cdc.volume(), normal);
    write(&mut cdc, 3, 3, 0x01);
    assert!(cdc.adpcm_muted());
    assert_eq!(cdc.volume(), normal);
    write(&mut cdc, 3, 3, 0x20);
    assert!(!cdc.adpcm_muted());
    assert_eq!(cdc.volume(), [0x11, 0x22, 0x33, 0x44]);
}

#[test]
fn request_register() {
    let mut cdc = Cdc::new();
    write(&mut cdc, 0, 3, 0xff);
    assert_eq!(cdc.request(), 0xe0);
    // No sector has come.
    assert!(!cdc.transferring());
    assert_eq!(port(&mut cdc, 2), 0);
}

#[test]
fn command_table() {
    let defined = |number: u8| Command::from_number(number).is_some();
    for number in 0..=0xffu8 {
        let expected = matches!(number, 0x01..=0x16 | 0x19..=0x1f | 0x50..=0x57);
        assert_eq!(defined(number), expected, "{number:#x}");
    }
    let second = [0x07, 0x08, 0x09, 0x0a, 0x12, 0x15, 0x16, 0x1a, 0x1d, 0x1e];
    for number in 0..=0xffu8 {
        let has = Command::from_number(number).is_some_and(Command::has_second_response);
        assert_eq!(has, second.contains(&number), "{number:#x}");
    }
    let counts = |number| Command::from_number(number).map(Command::parameter_counts);
    assert_eq!(counts(0x02), Some((3, 3)));
    assert_eq!(counts(0x03), Some((0, 1)));
    assert_eq!(counts(0x0d), Some((2, 2)));
    assert_eq!(counts(0x0e), Some((1, 1)));
    assert_eq!(counts(0x12), Some((1, 1)));
    assert_eq!(counts(0x14), Some((1, 1)));
    assert_eq!(counts(0x15), Some((0, 0)));
}

#[test]
fn documented_bit_values() {
    let status = [
        (stat::ERROR, 0x01),
        (stat::MOTOR_ON, 0x02),
        (stat::SEEK_ERROR, 0x04),
        (stat::ID_ERROR, 0x08),
        (stat::SHELL_OPEN, 0x10),
        (stat::READ, 0x20),
        (stat::SEEK, 0x40),
        (stat::PLAY, 0x80),
    ];
    let modes = [
        (mode::CDDA, 0x01),
        (mode::AUTO_PAUSE, 0x02),
        (mode::REPORT, 0x04),
        (mode::XA_FILTER, 0x08),
        (mode::IGNORE, 0x10),
        (mode::WHOLE_SECTOR, 0x20),
        (mode::XA_ADPCM, 0x40),
        (mode::DOUBLE_SPEED, 0x80),
    ];
    let errors = [
        (error::SEEK_FAILED, 0x04),
        (error::LID_OPENED, 0x08),
        (error::BAD_PARAMETER, 0x10),
        (error::WRONG_COUNT, 0x20),
        (error::BAD_COMMAND, 0x40),
        (error::NOT_READY, 0x80),
    ];
    for (constant, value) in status.into_iter().chain(modes).chain(errors) {
        assert_eq!(constant, value);
    }
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn state_round_trip() {
    let mut cdc = Cdc::new();
    write(&mut cdc, 0, 2, 5);
    write(&mut cdc, 0, 1, 0x0e);
    cdc.respond(Interrupt::Error, &[stat::ERROR, error::WRONG_COUNT]);
    port(&mut cdc, 1);
    let mut bytes = Bytes(Vec::new());
    cdc.snapshot().put(&mut bytes);
    let mut snapshot = Snapshot::default();
    let mut reader = bytes.0.as_slice();
    snapshot.get(&mut reader).expect("same layout");
    assert!(reader.is_empty());
    let mut copy = Cdc::new();
    copy.restore(snapshot).expect("valid state");
    assert_eq!(copy, cdc);
    bytes.0[0] ^= 0x80;
    snapshot.get(&mut bytes.0.as_slice()).expect("same layout");
    assert!(copy.restore(snapshot).is_err());
}
