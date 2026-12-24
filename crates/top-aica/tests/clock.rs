// SPDX-License-Identifier: MPL-2.0
//! The real-time clock after §4.2.3 of the system architecture document. The
//! dates come from the calendar.
use top_aica::clock::{COUNTER_HIGH, COUNTER_LOW, CRYSTAL_HZ, Clock, WRITE_ENABLE};
use top_time::civil::{Civil, CivilTime};

fn date(year: u16, month: u8, day: u8) -> CivilTime {
    CivilTime::from_civil(&Civil {
        year,
        month,
        day,
        weekday: 0,
        hour: 0,
        minute: 0,
        second: 0,
    })
    .unwrap()
}

/// The counter as a program reads it.
fn counter(clock: &Clock) -> u32 {
    let half = |offset| u32::from(clock.read(offset).unwrap());
    half(COUNTER_HIGH) << 16 | half(COUNTER_LOW)
}

#[test]
fn seconds_count_from_1950() {
    let mut clock = Clock::default();
    assert_eq!((counter(&clock), clock.date()), (0, None));
    // 20 years with 5 leap days.
    clock.set(CivilTime::MIN);
    assert_eq!(counter(&clock), 631_152_000);
    // 50 years with 12 leap days.
    clock.set(CivilTime::Y2000);
    assert_eq!(counter(&clock), (50 * 365 + 12) * 86_400);
    assert_eq!(clock.date(), Some(CivilTime::Y2000));
    assert_eq!(clock.date_writes(), 0);
}

#[test]
fn the_crystal_moves_the_counter() {
    let hertz = u64::from(CRYSTAL_HZ);
    let mut clock = Clock::default();
    clock.run(hertz - 1);
    assert_eq!(counter(&clock), 0);
    clock.run(1);
    assert_eq!(counter(&clock), 1);
    // In one step or in many.
    let (mut once, mut often) = (clock, clock);
    once.run(1000 * 12_345);
    for _ in 0..1000 {
        often.run(12_345);
    }
    assert_eq!(once, often);
    assert_eq!(u64::from(counter(&once)), 1 + 12_345_000 / hertz);
}

#[test]
fn whole_seconds_keep_the_fraction() {
    let mut clock = Clock::default();
    clock.run(u64::from(CRYSTAL_HZ) - 1);
    clock.advance(10 * 365 * 86_400);
    assert_eq!(counter(&clock), 315_360_000);
    clock.run(1);
    assert_eq!(counter(&clock), 315_360_001);
}

#[test]
fn the_counter_wraps_in_2086() {
    let mut clock = Clock::default();
    clock.set(date(2086, 2, 6));
    // 2^32 seconds are 49,710 days and 23,296 seconds.
    assert_eq!(counter(&clock), 49_710 * 86_400);
    clock.advance(23_296);
    assert_eq!(counter(&clock), 0);
    clock.set(date(2086, 2, 7));
    assert_eq!(counter(&clock), 86_400 - 23_296);
}

#[test]
fn a_program_sets_the_clock() {
    let mut clock = Clock::default();
    clock.run(20_000);
    // Without permission.
    clock.write(COUNTER_LOW, 0x5678);
    clock.write(COUNTER_HIGH, 0x1234);
    assert_eq!((counter(&clock), clock.date_writes()), (0, 0));

    clock.write(WRITE_ENABLE, 1);
    assert_eq!(clock.read(WRITE_ENABLE), Some(0));
    clock.write(COUNTER_LOW, 0x5678);
    // The low half has cleared the fraction.
    clock.run(u64::from(CRYSTAL_HZ) - 1);
    assert_eq!(counter(&clock), 0x5678);
    clock.write(COUNTER_HIGH, 0x1234);
    assert_eq!((counter(&clock), clock.date_writes()), (0x1234_5678, 2));
    // The high half has not.
    clock.run(1);
    assert_eq!(counter(&clock), 0x1234_5679);

    // The high half took the permission away.
    clock.write(COUNTER_LOW, 0);
    clock.write(COUNTER_HIGH, 0);
    assert_eq!((counter(&clock), clock.date_writes()), (0x1234_5679, 2));
    // A program can also give it back.
    clock.write(WRITE_ENABLE, 1);
    clock.write(WRITE_ENABLE, 0);
    clock.write(COUNTER_HIGH, 0);
    assert_eq!(counter(&clock), 0x1234_5679);
}

#[test]
fn there_are_three_registers() {
    let mut clock = Clock::default();
    clock.write(WRITE_ENABLE, 1);
    let before = clock;
    for offset in [1, 2, 6, 12, 0x100] {
        clock.write(offset, 0xFFFF);
        assert_eq!(clock.read(offset), None);
    }
    assert_eq!(clock, before);
}
