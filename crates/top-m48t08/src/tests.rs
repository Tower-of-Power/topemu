// SPDX-License-Identifier: MPL-2.0
//! Tests against the register map and the clock operations of the datasheet.

use top_state::Stateful;

use crate::{
    CONTROL, CONTROL_READ, CONTROL_WRITE, DATE, DAY, HOURS, M48t08, MINUTES, MONTH, SECONDS,
    SECONDS_STOP, SIZE, Time, YEAR, last_date,
};

const NEW_YEARS_EVE: Time = Time {
    seconds: 0x59,
    minutes: 0x59,
    hours: 0x23,
    day: 7,
    date: 0x31,
    month: 0x12,
    year: 0x99,
};

fn write(chip: &mut M48t08, cell: usize, value: u8) {
    chip.write(u16::try_from(cell).expect("a cell address"), value);
}

fn read(chip: &M48t08, cell: usize) -> u8 {
    chip.read(u16::try_from(cell).expect("a cell address"))
}

fn running() -> M48t08 {
    let mut chip = M48t08::new();
    write(&mut chip, SECONDS, 0);
    chip
}

#[test]
fn clock_cells_are_the_last_eight_bytes() {
    let cells = [CONTROL, SECONDS, MINUTES, HOURS, DAY, DATE, MONTH, YEAR];
    for (cell, address) in cells.into_iter().zip(SIZE - 8..SIZE) {
        assert_eq!(cell, address);
    }
}

#[test]
fn ships_stopped() {
    let mut chip = M48t08::new();
    assert!(chip.stopped());
    chip.tick_second();
    assert_eq!(chip.counters(), Time::MIDNIGHT);
}

#[test]
fn a_second_carries_through_every_field() {
    let mut chip = running();
    chip.set_counters(NEW_YEARS_EVE);
    assert_eq!(read(&chip, HOURS), 0x23);
    chip.tick_second();
    assert_eq!(chip.counters(), Time::MIDNIGHT);
    assert_eq!((read(&chip, DAY), read(&chip, YEAR)), (1, 0));
}

#[test]
fn bcd_digits_carry() {
    let mut time = Time {
        seconds: 0x09,
        ..Time::MIDNIGHT
    };
    time.advance();
    assert_eq!(time.seconds, 0x10);
    time.seconds = 0x59;
    time.minutes = 0x29;
    time.advance();
    assert_eq!((time.minutes, time.seconds), (0x30, 0));
}

#[test]
fn month_lengths() {
    let lengths = [
        0x31, 0x28, 0x31, 0x30, 0x31, 0x30, 0x31, 0x31, 0x30, 0x31, 0x30, 0x31,
    ];
    let months = [1, 2, 3, 4, 5, 6, 7, 8, 9, 0x10, 0x11, 0x12];
    for (month, length) in months.into_iter().zip(lengths) {
        assert_eq!(last_date(month, 0x93), length, "{month:X}");
    }
    assert_eq!((last_date(2, 0x92), last_date(2, 0)), (0x29, 0x29));
}

#[test]
fn read_bit_freezes_the_cells_and_not_the_clock() {
    let mut chip = running();
    write(&mut chip, CONTROL, CONTROL_READ);
    chip.tick_second();
    chip.tick_second();
    assert_eq!(read(&chip, SECONDS), 0);
    write(&mut chip, CONTROL, 0);
    chip.tick_second();
    assert_eq!(read(&chip, SECONDS), 3);
}

#[test]
fn write_bit_loads_the_counters_when_it_clears() {
    let mut chip = running();
    write(&mut chip, CONTROL, CONTROL_WRITE);
    write(&mut chip, HOURS, 0x12);
    write(&mut chip, MINUTES, 0x34);
    assert_eq!(chip.counters().hours, 0);
    write(&mut chip, CONTROL, 0);
    assert_eq!(
        (chip.counters().hours, chip.counters().minutes),
        (0x12, 0x34)
    );
}

#[test]
fn stop_bit_survives_an_update() {
    let mut chip = running();
    write(&mut chip, SECONDS, SECONDS_STOP | 0x20);
    chip.set_counters(Time::MIDNIGHT);
    assert_eq!(read(&chip, SECONDS), SECONDS_STOP);
}

#[test]
fn ordinary_memory_wraps_at_8_kilobytes() {
    let mut chip = M48t08::new();
    chip.write(0x2123, 0xa5);
    assert_eq!(chip.read(0x0123), 0xa5);
}

#[test]
fn contents_round_trip_with_the_time() {
    let mut chip = running();
    chip.set_counters(NEW_YEARS_EVE);
    chip.write(0, 0x77);
    let saved: [u8; SIZE] = chip.contents().try_into().expect("the array size");
    let mut other = M48t08::new();
    other.restore(&saved);
    assert_eq!(other.counters(), NEW_YEARS_EVE);
    assert_eq!(other.read(0), 0x77);
}

#[test]
fn validation_rejects_bits_the_counters_do_not_have() {
    assert!(M48t08::validate(&NEW_YEARS_EVE, &()).is_ok());
    let bad = Time {
        seconds: SECONDS_STOP,
        ..Time::MIDNIGHT
    };
    assert!(M48t08::validate(&bad, &()).is_err());
}
