// SPDX-License-Identifier: MPL-2.0
//! Tests against the register map and the clock operations of the datasheet.

use top_state::Stateful;
use top_time::civil::{Civil, CivilTime};

use crate::{
    CONTROL, CONTROL_CALIBRATION, CONTROL_READ, CONTROL_SIGN, CONTROL_WRITE, DATE, DAY,
    DAY_FREQUENCY_TEST, HOURS, M48t08, MINUTES, MONTH, SECONDS, SECONDS_STOP, SIZE, State, Time,
    YEAR, last_date,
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
    let saved = chip.image();
    let mut other = M48t08::new();
    other.restore(&saved);
    assert_eq!(other.counters(), NEW_YEARS_EVE);
    assert_eq!(other.read(0), 0x77);
}

#[test]
fn validation_rejects_bits_the_counters_do_not_have() {
    let state = |counters| State {
        counters,
        date_writes: 1,
    };
    assert!(M48t08::validate(&state(NEW_YEARS_EVE), &()).is_ok());
    let bad = Time {
        seconds: SECONDS_STOP,
        ..Time::MIDNIGHT
    };
    assert!(M48t08::validate(&state(bad), &()).is_err());
}

fn civil(year: u16, month: u8, day: u8, time: (u8, u8, u8)) -> CivilTime {
    let (hour, minute, second) = time;
    let date = Civil {
        year,
        month,
        day,
        weekday: 0,
        hour,
        minute,
        second,
    };
    CivilTime::from_civil(&date).expect("a date that exists")
}

#[test]
fn a_date_replaces_the_time_and_leaves_the_flags() {
    let mut chip = M48t08::new();
    // A Thursday.
    chip.set_date(civil(2024, 2, 29, (13, 5, 9)));
    let expected = Time {
        seconds: 0x09,
        minutes: 0x05,
        hours: 0x13,
        day: 5,
        date: 0x29,
        month: 0x02,
        year: 0x24,
    };
    assert_eq!(chip.counters(), expected);
    assert_eq!(read(&chip, DATE), 0x29);
    assert!(chip.stopped());
    chip.start();
    assert!(!chip.stopped());
    assert_eq!((read(&chip, SECONDS), chip.counters()), (0x09, expected));
    // The host's date is not a write of the guest.
    assert_eq!(chip.date_writes(), 0);
}

/// Counts every second over the ends of a day, a month, a leap February and a
/// century, from values in and out of range.
#[test]
fn an_advance_equals_counting() {
    let out_of_range = Time {
        seconds: 0x7f,
        minutes: 0x6a,
        hours: 0x3f,
        day: 0,
        date: 0x3e,
        month: 0x1f,
        year: 0xfa,
    };
    let starts = [
        Time::at(civil(1992, 2, 27, (22, 58, 57))),
        Time::at(civil(1993, 2, 27, (0, 0, 0))),
        Time::at(civil(1999, 12, 30, (23, 0, 1))),
        Time::at(civil(1994, 4, 29, (5, 0, 0))),
        NEW_YEARS_EVE,
        out_of_range,
    ];
    for start in starts {
        let mut counted = start;
        for seconds in 0..=3 * 86_400_u64 {
            // Every length near a boundary, and some of the others.
            if seconds % 3_600 < 2 || seconds % 3_600 > 3_597 || seconds % 997 == 0 {
                let mut advanced = start;
                advanced.advance_by(seconds);
                assert_eq!(advanced, counted, "{start:?} and {seconds} seconds");
            }
            counted.advance();
        }
    }
}

/// The two-digit calendar agrees with the real one from 1970 to 2069.
#[test]
fn an_advance_over_years_gives_the_date_of_the_calendar() {
    let start = civil(1970, 1, 1, (6, 7, 8));
    let end = civil(2070, 1, 1, (0, 0, 0)).seconds();
    // Steps of 11 days and some seconds pass every month end.
    let step = 11 * 86_400 + 12_345;
    let mut at = start.seconds();
    let mut time = Time::at(start);
    while at < end {
        assert_eq!(time, Time::at(CivilTime::new(at).expect("in range")));
        time.advance_by(step);
        at += step;
    }
    let mut whole = Time::at(start);
    whole.advance_by(at - start.seconds());
    assert_eq!(whole, time);
}

#[test]
fn an_advance_of_any_length_ends() {
    let century = 36_525 * 86_400;
    let start = Time::at(civil(1991, 12, 3, (4, 5, 6)));
    let mut whole = start;
    whole.advance_by(7 * century * 1_000);
    assert_eq!(whole, start);
    // One round more or less makes no difference, from any values.
    let mut odd = Time {
        month: 0x1f,
        year: 0xfb,
        ..start
    };
    let mut same = odd;
    odd.advance_by(7 * century * 2 - 1);
    same.advance_by(7 * century * 3 - 1);
    assert_eq!(odd, same);
    whole.advance_by(u64::MAX);
}

#[test]
fn a_stopped_clock_stands() {
    let mut chip = M48t08::new();
    chip.set_date(CivilTime::Y2000);
    let before = chip.counters();
    chip.advance(1_000_000);
    assert_eq!(chip.counters(), before);
    chip.start();
    chip.advance(61);
    assert_eq!((read(&chip, MINUTES), read(&chip, SECONDS)), (1, 1));
}

#[test]
fn only_a_write_that_loads_the_counters_is_a_date_write() {
    let mut chip = running();
    write(&mut chip, SECONDS, 0x30);
    write(&mut chip, CONTROL, CONTROL_READ);
    write(&mut chip, CONTROL, 0);
    chip.advance(100);
    chip.restore(&[0; SIZE]);
    assert_eq!(chip.date_writes(), 0);
    write(&mut chip, CONTROL, CONTROL_WRITE);
    write(&mut chip, YEAR, 0x93);
    assert_eq!(chip.date_writes(), 0);
    write(&mut chip, CONTROL, 0);
    assert_eq!(chip.date_writes(), 1);
    let mut state = State::NEW;
    chip.save_scalars(&mut state);
    let mut other = M48t08::new();
    other.load_scalars(&state);
    assert_eq!(
        (other.date_writes(), other.counters()),
        (1, chip.counters())
    );
}

#[test]
fn a_halt_loses_no_time_in_the_battery_image() {
    for halt in [CONTROL_READ, CONTROL_WRITE] {
        let mut chip = running();
        write(&mut chip, CONTROL, halt);
        chip.advance(3_661);
        assert_eq!((read(&chip, HOURS), read(&chip, SECONDS)), (0, 0));
        let mut other = M48t08::new();
        other.restore(&chip.image());
        assert!(other.halted());
        assert_eq!(other.counters(), chip.counters());
        // Taking the image leaves the halted cells alone.
        assert_eq!((read(&chip, HOURS), read(&chip, SECONDS)), (0, 0));
        other.advance(1);
        write(&mut other, CONTROL, 0);
        if halt == CONTROL_READ {
            other.advance(1);
            assert_eq!((read(&other, HOURS), read(&other, SECONDS)), (1, 3));
        }
    }
}

#[test]
fn time_alone_is_no_change_of_the_battery_file() {
    let mut chip = running();
    let earlier = chip.image();
    chip.advance(400 * 24 * 3600 + 3_725);
    assert_ne!(chip.image(), earlier);
    assert!(!chip.changed_since(&earlier));
    // Software looks at the time.
    write(&mut chip, CONTROL, CONTROL_READ);
    assert!(!chip.changed_since(&earlier));
    write(&mut chip, CONTROL, 0);

    for (cell, value) in [
        (0, 1),
        (CONTROL - 1, 1),
        (CONTROL, CONTROL_CALIBRATION),
        (CONTROL, CONTROL_SIGN),
        (SECONDS, SECONDS_STOP),
        (DAY, DAY_FREQUENCY_TEST),
    ] {
        let mut other = running();
        write(&mut other, cell, value);
        assert!(other.changed_since(&earlier), "{cell:#x}");
    }
    assert!(chip.changed_since(&earlier[1..]));
    assert!(chip.changed_since(&[]));
}

#[test]
fn a_power_cycle_keeps_the_battery_and_the_count() {
    let mut chip = running();
    write(&mut chip, 5, 0x5a);
    write(&mut chip, CONTROL, CONTROL_WRITE);
    write(&mut chip, MINUTES, 0x34);
    write(&mut chip, CONTROL, 0);
    let again = chip.power_cycled();
    assert_eq!(again.image(), chip.image());
    assert_eq!(again.counters(), chip.counters());
    assert_eq!(again.date_writes(), 1);
}
