// SPDX-License-Identifier: MPL-2.0
//! Authored register vectors from crates/top-core/src/mld/bridge.rs (single-source, ares).
use super::Bridge;
use top_bus::{CycleKind, CycleReq, Size};

fn transfer(pac: &mut Bridge, addr: u32, kind: CycleKind, size: Size, data: u32) -> u16 {
    pac.access(
        &CycleReq {
            addr,
            kind,
            size,
            data,
            ..CycleReq::default()
        },
        0x5aa5,
    )
}

fn read(pac: &mut Bridge, addr: u32) -> u16 {
    transfer(pac, addr, CycleKind::Read, Size::Byte, 0)
}

fn write(pac: &mut Bridge, addr: u32, data: u32) {
    transfer(pac, addr, CycleKind::Write, Size::Byte, data);
}

const I00: u32 = 0xfd_fe41;
const O00: u32 = 0xfd_fe81;
const O06: u32 = O00 + 12;

#[test]
fn lanes_aliases_and_first_live_status() {
    let mut pac = Bridge::default();
    assert_eq!(read(&mut pac, O00), 0x80);
    assert_eq!(read(&mut pac, O00 + 2), 0x80);
    assert_eq!(read(&mut pac, O00 + 4), 0x10);
    transfer(&mut pac, 0xfd_0008, CycleKind::Write, Size::Word, 0xfedc);
    assert_eq!(
        transfer(&mut pac, I00 + 7, CycleKind::Read, Size::Word, 0),
        0x00dc
    );
    write(&mut pac, I00 + 7, 0x77);
    assert_eq!(read(&mut pac, I00 + 8), 0xdc);
    assert_eq!(read(&mut pac, O06 - 1), 0x5aa5);
    for _ in 0..10 {
        assert_eq!(read(&mut pac, O06), 0x80);
    }
    assert_eq!(read(&mut pac, O06), 2);
}

#[test]
fn empty_tray_reports_track_control_and_pause() {
    let mut pac = Bridge::default();
    assert_eq!(read(&mut pac, O00 + 0x22), 0xf1);
    for _ in 0..10 {
        read(&mut pac, O06);
    }
    assert_eq!(read(&mut pac, O06), 0x02);
    for (input, status) in [(0x10, 0x12), (0x00, 0x02)] {
        write(&mut pac, I00 + 4, input);
        assert_eq!(read(&mut pac, O06), status);
        assert_eq!(read(&mut pac, O00 + 0x12), 0);
    }
}

#[test]
fn commit_orders_snapshot_mechanism_mode_and_trigger() {
    let mut pac = Bridge::default();
    write(&mut pac, I00, 1);
    write(&mut pac, I00 + 4, 5);
    write(&mut pac, I00 + 6, 0x40); // Invalid playback mode.
    write(&mut pac, I00 + 12, 0x12);
    write(&mut pac, I00 + 0x34, 0x39);
    assert_eq!(read(&mut pac, I00 + 0x34), 0x39);
    assert_eq!(read(&mut pac, I00 + 12), 0x12);
    assert_eq!(read(&mut pac, O00 + 0x14), 0);
    write(&mut pac, I00, 0xc1);
    assert_eq!(read(&mut pac, O00), 0x80);
    assert_eq!(read(&mut pac, O00 + 0x14), 0);
    write(&mut pac, I00, 0x81);
    assert_eq!(read(&mut pac, O00), 0x81);
    assert_eq!(read(&mut pac, O00 + 0x14), 0x12);
    // The I00.0 edge in commit step 4 clears the earlier mode error.
    assert_eq!(read(&mut pac, O00 + 0x12), 0);
    write(&mut pac, I00, 0);
    write(&mut pac, I00 + 4, 4);
    write(&mut pac, I00, 1); // The staged trigger returns to its live value.
    write(&mut pac, I00, 0x81);
    assert_eq!(read(&mut pac, O00 + 0x12), 0x12);
    write(&mut pac, I00, 0x80);
    assert_eq!(read(&mut pac, O00 + 0x12), 0);
}

#[test]
fn snapshot_evaluates_o06_once_and_echo_takes_priority() {
    let mut pac = Bridge::default();
    write(&mut pac, O06, 0x55);
    write(&mut pac, I00, 0x40);
    for _ in 0..5 {
        assert_eq!(read(&mut pac, O06), 0x55);
    }
    for _ in 0..30 {
        write(&mut pac, I00, 0x40);
        assert_eq!(read(&mut pac, O06), 0x80);
    }
    write(&mut pac, O00, 0x43);
    assert_eq!(read(&mut pac, O00), 0xc3);
    write(&mut pac, I00, 0x80);
    assert_eq!(read(&mut pac, O00), 0x82);
    for _ in 0..9 {
        assert_eq!(read(&mut pac, O06), 0x80);
    }
    assert_eq!(read(&mut pac, O06), 2);
}

#[test]
fn gate_reset_discards_in_flight_transactions_and_preserves_picture_controls() {
    let mut pac = Bridge::default();
    write(&mut pac, I00 + 0x18, 0x20);
    write(&mut pac, I00 + 0x34, 0x0f);
    write(&mut pac, I00 + 0x36, 0x19);
    write(&mut pac, O06, 0x55);
    write(&mut pac, I00, 0x40);
    assert_eq!(read(&mut pac, O06), 0x55);
    write(&mut pac, I00 + 0x18, 0); // Pending, therefore discarded.
    write(&mut pac, I00 + 8, 0x78);
    pac.gate_reset();
    for (index, expected) in [(0, 0), (4, 0), (12, 0x20), (26, 0x0f), (27, 0x19)] {
        assert_eq!(read(&mut pac, I00 + index * 2), expected);
    }
    assert_eq!(read(&mut pac, O06), 0x80);
    let mut cold = Bridge::default();
    for index in 26..=29 {
        assert_eq!(read(&mut cold, I00 + index * 2), 0xff);
    }
    assert_eq!(read(&mut cold, I00 + 0x18), 0);
}
