// SPDX-License-Identifier: MPL-2.0
//! Cartridge clock tests against reference 1 of the crate header and ADR-0069.

use top_joybus::{CLOCK_BLOCK_BYTES, Clock, Reply, clock_status};
use top_time::civil::{Civil, CivilTime};

const EMPTY: Reply = [0; 63];

fn civil(year: u16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> CivilTime {
    CivilTime::from_civil(&Civil {
        year,
        month,
        day,
        weekday: 0,
        hour,
        minute,
        second,
    })
    .unwrap()
}

fn info(clock: &mut Clock) -> [u8; 3] {
    let mut reply = EMPTY;
    assert_eq!(clock.answer(&[0x06], &mut reply), Some(3));
    [reply[0], reply[1], reply[2]]
}

fn read(clock: &mut Clock, block: u8) -> ([u8; CLOCK_BLOCK_BYTES], u8) {
    let mut reply = EMPTY;
    assert_eq!(clock.answer(&[0x07, block], &mut reply), Some(9));
    let mut data = [0; CLOCK_BLOCK_BYTES];
    data.copy_from_slice(&reply[..CLOCK_BLOCK_BYTES]);
    (data, reply[CLOCK_BLOCK_BYTES])
}

fn write(clock: &mut Clock, block: u8, data: [u8; CLOCK_BLOCK_BYTES]) -> u8 {
    let mut sent = [0; 10];
    sent[0] = 0x08;
    sent[1] = block;
    sent[2..].copy_from_slice(&data);
    let mut reply = EMPTY;
    assert_eq!(clock.answer(&sent, &mut reply), Some(1));
    reply[0]
}

#[test]
fn clock_info_and_stop_bits() {
    let mut clock = Clock::default();
    assert_eq!(info(&mut clock), [0x00, 0x10, 0]);
    assert!(!clock.stopped());
    assert_eq!(clock.date(), Some(CivilTime::Y2000));

    // Either bit 1 (0x02) or bit 2 (0x04) of control byte 1 stops the clock.
    for stop in [0x02, 0x04, 0x06] {
        assert_eq!(
            write(
                &mut clock,
                0,
                [0x00, stop, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]
            ),
            clock_status::STOPPED
        );
        assert!(clock.stopped());
        assert_eq!(info(&mut clock), [0x00, 0x10, clock_status::STOPPED]);
        assert_eq!(
            read(&mut clock, 0),
            ([0x00, stop, 0, 0, 0, 0, 0, 0], clock_status::STOPPED)
        );
    }

    // Undocumented bit 7 of byte 1 is preserved without stopping the clock.
    assert_eq!(
        write(&mut clock, 0, [0xfc, 0xf9, 0xaa, 0x55, 1, 2, 3, 4]),
        0
    );
    assert!(!clock.stopped());
    assert_eq!(read(&mut clock, 0), ([0x00, 0x80, 0, 0, 0, 0, 0, 0], 0));
}

#[test]
fn block_index_ignores_upper_six_bits() {
    let mut clock = Clock::default();
    let payload = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
    assert_eq!(write(&mut clock, 0xfd, payload), 0);
    for block in (1..=0xffu8).step_by(4) {
        assert_eq!(read(&mut clock, block), (payload, 0));
    }
    // Block 3 is unused: reads zeroes and ignores writes.
    assert_eq!(write(&mut clock, 0xff, [0xaa; 8]), 0);
    assert_eq!(read(&mut clock, 3), ([0; 8], 0));
}

#[test]
fn write_protection_and_date_write_counter() {
    let mut clock = Clock::default();
    let sram = [1, 2, 3, 4, 5, 6, 7, 8];
    assert_eq!(write(&mut clock, 1, sram), 0);
    assert_eq!(clock.date_writes(), 0);

    // Protect block 1 only.
    write(&mut clock, 0, [0x01, 0, 0, 0, 0, 0, 0, 0]);
    write(&mut clock, 1, [0xee; 8]);
    assert_eq!(read(&mut clock, 1).0, sram);
    let new_time = [0x59, 0x58, 0x80 | 0x23, 0x31, 0x05, 0x12, 0x24, 0x01];
    write(&mut clock, 2, new_time);
    assert_eq!(read(&mut clock, 2).0, new_time);
    assert_eq!(clock.date_writes(), 1);

    // Protect block 2 only.
    write(&mut clock, 0, [0x02, 0, 0, 0, 0, 0, 0, 0]);
    let before = read(&mut clock, 2).0;
    write(&mut clock, 2, [0; 8]);
    assert_eq!(read(&mut clock, 2).0, before);
    assert_eq!(clock.date_writes(), 1);
    let sram2 = [9, 8, 7, 6, 5, 4, 3, 2];
    write(&mut clock, 1, sram2);
    assert_eq!(read(&mut clock, 1).0, sram2);

    // Clearing write protection allows block 2 writes again.
    write(&mut clock, 0, [0x00, 0x04, 0, 0, 0, 0, 0, 0]);
    let set_time = [0x00, 0x00, 0x80, 0x01, 0x03, 0x01, 0x25, 0x01];
    assert_eq!(write(&mut clock, 2, set_time), clock_status::STOPPED);
    assert_eq!(read(&mut clock, 2).0, set_time);
    assert_eq!(clock.date_writes(), 2);
}

#[test]
fn set_date_formats_bcd_and_clamps_to_2099() {
    let mut clock = Clock::default();
    clock.set_date(civil(2024, 2, 29, 13, 5, 9));
    // 2024-02-29 was a Thursday (weekday 4).
    assert_eq!(
        read(&mut clock, 2).0,
        [0x09, 0x05, 0x93, 0x29, 0x04, 0x02, 0x24, 0x01]
    );
    assert_eq!(clock.date(), Some(civil(2024, 2, 29, 13, 5, 9)));
    assert_eq!(clock.date_writes(), 0);

    // 1999-12-31 23:59:59 (Friday = 5, century = 0).
    clock.set_date(civil(1999, 12, 31, 23, 59, 59));
    assert_eq!(
        read(&mut clock, 2).0,
        [0x59, 0x59, 0xa3, 0x31, 0x05, 0x12, 0x99, 0x00]
    );
    assert_eq!(clock.date(), Some(civil(1999, 12, 31, 23, 59, 59)));

    // Years above 2099 clamp to 2099-12-31 23:59:59 (Thursday = 4).
    clock.set_date(civil(2150, 6, 15, 12, 0, 0));
    assert_eq!(
        read(&mut clock, 2).0,
        [0x59, 0x59, 0xa3, 0x31, 0x04, 0x12, 0x99, 0x01]
    );
    assert_eq!(clock.date(), Some(civil(2099, 12, 31, 23, 59, 59)));
}

#[test]
fn advance_matches_tick_second_and_respects_stop() {
    for start in [
        civil(1999, 12, 31, 23, 59, 58),
        civil(2000, 2, 28, 23, 59, 58),
        civil(2023, 2, 28, 23, 59, 58),
        civil(2024, 2, 28, 23, 59, 58),
        civil(2099, 12, 31, 23, 59, 58),
    ] {
        let mut stepped = Clock::default();
        stepped.set_date(start);
        let mut jumped = stepped;
        for _ in 0..5 {
            stepped.tick_second();
        }
        jumped.advance(5);
        assert_eq!(stepped, jumped);
        assert_eq!(stepped.date_writes(), 0);
    }

    // Ten-year jump in constant time.
    let mut clock = Clock::default();
    let ten_years = 10 * 365 * 86_400 + 3 * 86_400; // 2000, 2004, 2008 are leap years
    clock.advance(ten_years);
    assert_eq!(clock.date(), Some(civil(2010, 1, 1, 0, 0, 0)));

    // Stopped clock stands still.
    write(&mut clock, 0, [0, 0x04, 0, 0, 0, 0, 0, 0]);
    let frozen = clock.time;
    clock.advance(86_400);
    clock.tick_second();
    assert_eq!(clock.time, frozen);
}

#[test]
fn invalid_bcd_and_unknown_commands() {
    let mut clock = Clock::default();
    let mut reply = EMPTY;
    for sent in [
        &[0x00][..],
        &[0x04, 0],
        &[0x06, 0],
        &[0x07],
        &[0x08, 0],
        &[],
    ] {
        assert_eq!(clock.answer(sent, &mut reply), None);
    }

    // Invalid BCD is preserved without panicking, and advance leaves it alone.
    let bad = [0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff, 0x1a, 0x02];
    write(&mut clock, 2, bad);
    assert_eq!(clock.date(), None);
    clock.advance(10);
    assert_eq!(read(&mut clock, 2).0, bad);
}
