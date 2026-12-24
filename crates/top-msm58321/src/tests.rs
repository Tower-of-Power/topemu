// SPDX-License-Identifier: MPL-2.0
//! Tests against the register table and timing charts of the data sheet.

use top_state::{Pod, Put};
use top_time::civil::{Civil, CivilTime};

use crate::{
    BUS_RELEASED, CYCLES_PER_SECOND, Control, DIGITS, HOUR10_24H, HOUR10_PM, Kept, LeapSelect,
    Msm58321, Register, Time,
};

const SECOND: u64 = CYCLES_PER_SECOND as u64;

const IDLE: Control = Control {
    cs1: true,
    cs2: true,
    address_write: false,
    write: false,
    read: false,
    stop: false,
};
const LATCH: Control = Control {
    address_write: true,
    ..IDLE
};
const WRITE: Control = Control {
    write: true,
    ..IDLE
};
const READ: Control = Control { read: true, ..IDLE };
const STOP: Control = Control { stop: true, ..IDLE };

fn select(chip: &mut Msm58321, address: u8) {
    chip.set_data(address);
    chip.set_control(LATCH);
    chip.set_control(IDLE);
}

fn write(chip: &mut Msm58321, address: u8, value: u8) {
    select(chip, address);
    chip.set_data(value);
    chip.set_control(WRITE);
    chip.set_control(IDLE);
    chip.set_data(BUS_RELEASED);
}

fn read(chip: &mut Msm58321, address: u8) -> u8 {
    select(chip, address);
    chip.set_data(BUS_RELEASED);
    chip.set_control(READ);
    let value = chip.data();
    chip.set_control(IDLE);
    value
}

fn time(year: u8, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> Time {
    Time {
        second,
        minute,
        hour,
        weekday: 0,
        day,
        month,
        year,
    }
}

/// The time one second after `start`.
fn after_a_second(chip: &mut Msm58321, start: Time) -> Time {
    chip.set_time(start);
    chip.clock(SECOND);
    chip.time()
}

/// Year, month and day after the last second of a date.
fn next_date(leap_bits: u8, year: u8, month: u8, day: u8) -> (u8, u8, u8) {
    let mut chip = Msm58321::new();
    write(&mut chip, 8, leap_bits << 2);
    let next = after_a_second(&mut chip, time(year, month, day, 23, 59, 59));
    assert_eq!((next.hour, next.minute, next.second), (0, 0, 0));
    assert_eq!(read(&mut chip, 8) >> 2, leap_bits, "selection survives");
    (next.year, next.month, next.day)
}

#[test]
fn each_register_keeps_the_bits_of_the_table() {
    let masks = [
        0xf, 0x7, 0xf, 0x7, 0xf, 0xb, 0x7, 0xf, 0xf, 0xf, 0x1, 0xf, 0xf, 0, 0,
    ];
    for (address, mask) in (0u8..).zip(masks) {
        if address == 0xd {
            continue;
        }
        let mut chip = Msm58321::new();
        // Address E with WRITE high is not a reference read.
        write(&mut chip, address, 0xf);
        if address < 0xd {
            assert_eq!(read(&mut chip, address), mask, "address {address:X}");
            write(&mut chip, address, 0);
            assert_eq!(read(&mut chip, address), 0, "address {address:X}");
        }
    }
}

#[test]
fn addresses_name_the_registers() {
    assert_eq!(Register::at(0), Register::Second1);
    assert_eq!(Register::at(5), Register::Hour10);
    assert_eq!(Register::at(6), Register::Weekday);
    assert_eq!(Register::at(0xc), Register::Year10);
    assert_eq!(Register::at(0xd), Register::DividerReset);
    assert_eq!(Register::at(0xe), Register::Reference);
    assert_eq!(Register::at(0xf), Register::Reference);
}

#[test]
fn digits_show_the_time_set() {
    let mut chip = Msm58321::new();
    chip.set_time(Time {
        weekday: 4,
        ..time(87, 12, 25, 21, 43, 56)
    });
    let expected = [6, 5, 3, 4, 1, 2 | HOUR10_24H, 4, 5, 2, 2, 1, 7, 8];
    for (address, value) in (0u8..).zip(expected) {
        assert_eq!(read(&mut chip, address), value, "address {address:X}");
    }
}

#[test]
fn reset_register_reads_zero() {
    let mut chip = Msm58321::new();
    assert_eq!(read(&mut chip, 0xd), 0);
}

#[test]
fn undriven_bus_reads_all_ones() {
    let mut chip = Msm58321::new();
    assert_eq!(chip.data(), BUS_RELEASED);
    for control in [
        Control { cs1: false, ..READ },
        Control { cs2: false, ..READ },
        IDLE,
    ] {
        chip.set_control(control);
        assert_eq!(chip.data(), BUS_RELEASED);
    }
}

#[test]
fn both_chip_selects_gate_the_strobes() {
    for control in [
        Control {
            cs1: false,
            ..LATCH
        },
        Control {
            cs2: false,
            ..LATCH
        },
    ] {
        let mut chip = Msm58321::new();
        chip.set_data(7);
        chip.set_control(control);
        assert_eq!(chip.latched(), Register::Second1);
        chip.set_control(Control {
            address_write: false,
            write: true,
            ..control
        });
        assert_eq!(chip.time().second, 0);
    }
}

#[test]
fn strobes_act_by_level() {
    let mut chip = Msm58321::new();
    chip.set_control(LATCH);
    chip.set_data(3);
    chip.set_data(2);
    chip.set_control(IDLE);
    assert_eq!(chip.latched(), Register::Minute1);
    chip.set_control(WRITE);
    chip.set_data(4);
    chip.set_data(7);
    chip.set_control(IDLE);
    chip.set_data(1);
    assert_eq!(chip.time().minute, 7);
}

#[test]
fn month_ends() {
    let lengths = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    for (month, length) in (1u8..).zip(lengths) {
        let next = if month == 12 {
            (94, 1, 1)
        } else {
            (93, month + 1, 1)
        };
        assert_eq!(next_date(0, 93, month, length), next, "month {month}");
        assert_eq!(next_date(0, 93, month, length - 1), (93, month, length));
    }
}

#[test]
fn february_under_each_leap_selection() {
    // D2 and D3 as a two-bit number with D2 low, and the leap remainder.
    for (bits, remainder) in [(0b00, 0), (0b01, 3), (0b10, 2), (0b11, 1)] {
        for year in [80, 81, 82, 83] {
            let leap = year % 4 == remainder;
            let after_28 = if leap { (year, 2, 29) } else { (year, 3, 1) };
            assert_eq!(next_date(bits, year, 2, 28), after_28, "{bits} {year}");
            assert_eq!(next_date(bits, year, 2, 29), (year, 3, 1));
        }
    }
}

#[test]
fn leap_examples_of_the_sheet() {
    for (bits, years) in [
        (0b00, [80, 84, 0, 4]),
        (0b01, [55, 59, 75, 99]),
        (0b10, [82, 86, 98, 6]),
        (0b11, [81, 85, 97, 5]),
    ] {
        for year in years {
            assert!(LeapSelect::from_day10(bits << 2).is_leap(year), "{year}");
        }
    }
}

#[test]
fn the_last_second_of_a_year() {
    let mut chip = Msm58321::new();
    let start = Time {
        weekday: 6,
        ..time(99, 12, 31, 23, 59, 59)
    };
    assert_eq!(after_a_second(&mut chip, start), time(0, 1, 1, 0, 0, 0));
    let next = after_a_second(&mut chip, time(87, 12, 31, 23, 59, 59));
    assert_eq!(
        next,
        Time {
            weekday: 1,
            ..time(88, 1, 1, 0, 0, 0)
        }
    );
}

#[test]
fn seconds_minutes_and_hours_carry() {
    let mut chip = Msm58321::new();
    let next = after_a_second(&mut chip, time(0, 1, 1, 9, 59, 59));
    assert_eq!(next, time(0, 1, 1, 10, 0, 0));
    let next = after_a_second(&mut chip, time(0, 1, 1, 19, 9, 59));
    assert_eq!(next, time(0, 1, 1, 19, 10, 0));
}

#[test]
fn twelve_hour_form_crosses_noon_and_midnight() {
    let mut chip = Msm58321::new();
    write(&mut chip, 5, 0);
    chip.set_time(time(0, 1, 1, 11, 59, 59));
    assert_eq!((read(&mut chip, 5), read(&mut chip, 4)), (1, 1));
    chip.clock(SECOND);
    assert_eq!((read(&mut chip, 5), read(&mut chip, 4)), (HOUR10_PM, 0));
    assert_eq!((chip.time().hour, chip.time().day), (12, 1));
    chip.set_time(time(0, 1, 1, 23, 59, 59));
    assert_eq!(read(&mut chip, 5), HOUR10_PM | 1);
    chip.clock(SECOND);
    assert_eq!((read(&mut chip, 5), read(&mut chip, 4)), (0, 0));
    assert_eq!((chip.time().hour, chip.time().day), (0, 2));
}

#[test]
fn writing_the_24_hour_bit_clears_pm() {
    let mut chip = Msm58321::new();
    write(&mut chip, 5, HOUR10_24H | HOUR10_PM | 2);
    assert_eq!(read(&mut chip, 5), HOUR10_24H | 2);
    write(&mut chip, 5, HOUR10_PM | 1);
    assert_eq!(read(&mut chip, 5), HOUR10_PM | 1);
}

#[test]
fn out_of_range_digits_wrap_or_carry_at_the_next_count() {
    let mut chip = Msm58321::new();
    write(&mut chip, 0, 0xf);
    assert_eq!(read(&mut chip, 0), 0xf);
    chip.clock(SECOND);
    assert_eq!(chip.time().second, 10);
    write(&mut chip, 1, 7);
    chip.clock(SECOND);
    assert_eq!((chip.time().minute, chip.time().second), (1, 0));
    chip.set_time(time(0, 0, 30, 23, 59, 59));
    write(&mut chip, 6, 7);
    chip.clock(SECOND);
    let next = chip.time();
    assert_eq!((next.weekday, next.month, next.day), (0, 0, 31));
}

/// `BUSY` falls, the digits count 244 us later, `BUSY` rises 427 us after it
/// fell, and the period is one second.
#[test]
fn busy_timing_table() {
    let mut chip = Msm58321::new();
    let table = [
        // cycles to advance, busy afterwards, seconds, cycles to next edge
        (3, false, 0, 1),
        (1, true, 0, 14),
        (7, true, 0, 7),
        (1, true, 1, 6),
        (5, true, 1, 1),
        (1, false, 1, SECOND - 14),
        (SECOND - 15, false, 1, 1),
        (1, true, 1, 14),
        (8, true, 2, 6),
    ];
    for (step, (cycles, busy, second, edge)) in table.into_iter().enumerate() {
        chip.clock(cycles);
        assert_eq!(chip.busy(), busy, "step {step}");
        assert_eq!(chip.time().second, second, "step {step}");
        assert_eq!(chip.next_busy_edge(), Some(edge), "step {step}");
    }
}

#[test]
fn busy_ignores_the_chip_selects_and_stop() {
    let mut chip = Msm58321::new();
    chip.clock(4);
    assert!(chip.busy());
    chip.set_control(STOP);
    assert!(chip.busy());
}

#[test]
fn writes_are_inhibited_after_244_microseconds_of_busy() {
    let mut chip = Msm58321::new();
    chip.clock(11);
    write(&mut chip, 2, 5);
    assert_eq!(chip.time().minute, 5, "still inside the margin");
    chip.clock(1);
    select(&mut chip, 2);
    chip.set_data(8);
    chip.set_control(WRITE);
    assert_eq!(chip.time().minute, 5);
    chip.clock(5);
    assert_eq!(chip.time().minute, 5);
    chip.clock(1);
    assert_eq!(chip.time().minute, 8, "a held write resumes");
}

#[test]
fn stop_lifts_the_write_inhibit() {
    let mut chip = Msm58321::new();
    chip.clock(12);
    select(&mut chip, 2);
    chip.set_data(8);
    chip.set_control(Control {
        stop: true,
        ..WRITE
    });
    assert_eq!(chip.time().minute, 8);
}

#[test]
fn stop_holds_the_digits_and_loses_the_seconds() {
    let mut chip = Msm58321::new();
    chip.set_control(STOP);
    chip.clock(10 * SECOND);
    assert_eq!(chip.time().second, 0);
    chip.set_control(IDLE);
    chip.clock(SECOND);
    assert_eq!(chip.time().second, 1);
    chip.set_control(Control { cs1: false, ..STOP });
    chip.clock(SECOND);
    assert_eq!(chip.time().second, 2, "a deselected chip ignores STOP");
}

fn hold_reset(chip: &mut Msm58321) {
    select(chip, 0xd);
    chip.set_control(WRITE);
}

#[test]
fn divider_reset_holds_busy_and_the_count() {
    let mut chip = Msm58321::new();
    chip.clock(5);
    assert!(chip.busy());
    hold_reset(&mut chip);
    assert!(!chip.busy());
    assert_eq!(chip.next_busy_edge(), None);
    chip.clock(100 * 1024 - 5);
    assert_eq!(chip.time().second, 0);
    // The first ten stages are now at zero: the nominal times of the sheet,
    // 1000.1221 ms to `BUSY` and 1000.3663 ms to the count.
    chip.set_control(IDLE);
    assert_eq!(chip.next_busy_edge(), Some(32772));
    chip.clock(32771);
    assert!(!chip.busy());
    chip.clock(1);
    assert!(chip.busy());
    chip.clock(7);
    assert_eq!(chip.time().second, 0);
    chip.clock(1);
    assert_eq!(chip.time().second, 1);
}

#[test]
fn divider_reset_leaves_the_first_ten_stages() {
    let mut chip = Msm58321::new();
    chip.clock(3 * 1024 + 1000);
    hold_reset(&mut chip);
    chip.set_control(IDLE);
    assert_eq!(chip.next_busy_edge(), Some(32772 - 1000));
}

#[test]
fn a_deselected_reset_address_resets_nothing() {
    let mut chip = Msm58321::new();
    select(&mut chip, 0xd);
    chip.set_control(Control {
        cs2: false,
        ..WRITE
    });
    chip.clock(4);
    assert!(chip.busy());
}

const REFERENCES: [u8; 2] = [0xe, 0xf];

fn reference(chip: &mut Msm58321, address: u8) -> u8 {
    select(chip, address);
    chip.set_data(BUS_RELEASED);
    chip.set_control(READ);
    chip.data()
}

#[test]
fn reference_1024_hz_is_a_square_wave() {
    for address in REFERENCES {
        let mut chip = Msm58321::new();
        reference(&mut chip, address);
        for cycle in 0..96u32 {
            let high = cycle % 32 >= 16;
            assert_eq!(chip.data() & 1, u8::from(high), "cycle {cycle}");
            chip.clock(1);
        }
    }
}

#[test]
fn reference_pulses_are_low_for_four_cycles() {
    for address in REFERENCES {
        let mut chip = Msm58321::new();
        reference(&mut chip, address);
        chip.clock(11);
        assert_eq!(chip.data(), 0b1110);
        chip.clock(1);
        assert_eq!(chip.data(), 0b1100, "1 Hz only");
        chip.clock(3);
        assert_eq!(chip.data(), 0b1100);
        chip.clock(1);
        assert_eq!(chip.data(), 0b1111, "ends as 1024 Hz rises");
    }
}

#[test]
fn reference_minute_and_hour_pulses_follow_their_carries() {
    for address in REFERENCES {
        for (start, levels) in [
            (time(0, 1, 1, 0, 0, 59), 0b1000),
            (time(0, 1, 1, 0, 59, 59), 0b0000),
        ] {
            let mut chip = Msm58321::new();
            chip.set_time(start);
            reference(&mut chip, address);
            chip.clock(12);
            assert_eq!(chip.data(), levels);
            chip.clock(4);
            assert_eq!(chip.data(), 0b1111);
        }
    }
}

#[test]
fn reference_needs_write_low_and_stop_blocks_the_pulse() {
    for address in REFERENCES {
        let mut chip = Msm58321::new();
        reference(&mut chip, address);
        chip.set_control(Control {
            write: true,
            ..READ
        });
        assert_eq!(chip.data(), 0);
        chip.set_control(Control { stop: true, ..READ });
        chip.clock(12);
        assert_eq!(chip.data(), 0b1110);
    }
}

#[test]
fn test_input_is_recorded_and_changes_nothing() {
    let mut chip = Msm58321::new();
    let before = chip;
    chip.set_test(true);
    assert!(chip.test());
    chip.set_test(false);
    assert_eq!(chip, before);
}

#[test]
fn one_long_advance_matches_single_cycles() {
    let mut long = Msm58321::new();
    long.set_time(time(99, 12, 31, 23, 59, 58));
    let mut short = long;
    let cycles = 3 * SECOND + 13;
    long.clock(cycles);
    for _ in 0..cycles {
        short.clock(1);
    }
    assert_eq!(long, short);
    assert_eq!(long.time().second, 2);
}

#[test]
fn stop_released_inside_the_pulse_counts() {
    // The internal 1 Hz is high from divider value 12 up to 16.
    for (released_at, second, minute, levels) in [
        (12, 0, 1, 0b1000),
        (15, 0, 1, 0b1000),
        (16, 59, 0, 0b1111),
        (20, 59, 0, 0b1111),
    ] {
        let mut chip = Msm58321::new();
        chip.set_time(time(0, 1, 1, 0, 0, 59));
        select(&mut chip, 0xe);
        chip.set_control(STOP);
        chip.clock(released_at);
        assert_eq!(chip.time().second, 59);
        chip.set_control(READ);
        let now = chip.time();
        assert_eq!((now.second, now.minute), (second, minute), "{released_at}");
        assert_eq!(chip.data() | 1, levels | 1, "{released_at}");
        assert!(chip.valid());
    }
}

#[test]
fn stop_released_before_the_pulse_counts_once() {
    let mut chip = Msm58321::new();
    chip.set_control(STOP);
    chip.clock(11);
    chip.set_control(IDLE);
    assert_eq!(chip.time().second, 0);
    chip.clock(1);
    assert_eq!(chip.time().second, 1);
}

#[test]
fn valid_refuses_states_that_cannot_happen() {
    let good = Msm58321::new();
    assert!(good.valid());
    let refused = |change: fn(&mut Msm58321)| {
        let mut chip = good;
        change(&mut chip);
        assert!(!chip.valid(), "{chip:?}");
    };
    refused(|c| c.digits[1] = 0x8);
    refused(|c| c.digits[3] = 0x8);
    refused(|c| c.digits[6] = 0x8);
    refused(|c| c.digits[10] = 0x2);
    refused(|c| c.digits[0] = 0x10);
    refused(|c| c.digits[5] = HOUR10_24H | HOUR10_PM);
    refused(|c| c.address = 16);
    refused(|c| c.bus = 16);
    refused(|c| c.divider = CYCLES_PER_SECOND);
    refused(|c| c.carries = 2);
    refused(|c| c.carries = 4);
    refused(|c| {
        c.armed = false;
        c.carries = 1;
    });
    refused(|c| {
        c.control = LATCH;
        c.address = 3;
    });

    let mut held = good;
    hold_reset(&mut held);
    assert!(held.valid());
    for change in [
        (|c| c.armed = true) as fn(&mut Msm58321),
        |c| c.divider = 1024,
        |c| c.carries = 1,
    ] {
        let mut chip = held;
        change(&mut chip);
        assert!(!chip.valid(), "{chip:?}");
    }
}

#[test]
fn digits_a_guest_can_write_stay_valid() {
    let mut chip = Msm58321::new();
    for address in 0..0xd {
        write(&mut chip, address, 0xf);
        assert!(chip.valid(), "address {address:X}");
    }
}

#[test]
fn a_corrupt_state_does_not_overflow() {
    for byte in [0x10, 0x7f, 0xff] {
        let mut chip = Msm58321::new();
        chip.digits = [byte; 13];
        chip.address = byte;
        chip.bus = byte;
        chip.carries = byte;
        chip.divider = u16::from_le_bytes([byte, byte]);
        chip.control = READ;
        let _ = (chip.time(), chip.data(), chip.busy(), chip.next_busy_edge());
        chip.clock(2 * SECOND);
        chip.set_control(WRITE);
        let _ = chip.time();
    }
}

struct Buffer {
    bytes: [u8; 128],
    len: usize,
}

impl Put for Buffer {
    fn put(&mut self, bytes: &[u8]) {
        self.bytes[self.len..self.len + bytes.len()].copy_from_slice(bytes);
        self.len += bytes.len();
    }
}

#[test]
fn a_state_saved_in_mid_second_resumes() {
    let mut chip = Msm58321::new();
    chip.set_time(time(99, 12, 31, 23, 59, 59));
    select(&mut chip, 0xe);
    chip.set_control(READ);
    chip.clock(13);
    let mut saved = Buffer {
        bytes: [0; 128],
        len: 0,
    };
    chip.put(&mut saved);
    let mut loaded = Msm58321::new();
    let mut source = &saved.bytes[..saved.len];
    loaded.get(&mut source).expect("a saved state");
    assert!(source.is_empty() && loaded.valid());
    assert_eq!(loaded, chip);
    loaded.clock(SECOND);
    chip.clock(SECOND);
    assert_eq!(loaded, chip);
}

#[test]
fn every_state_of_a_long_mixed_run_is_valid() {
    let mut chip = Msm58321::new();
    // A fixed linear congruential sequence.
    let mut seed = 1u32;
    for step in 0..200_000u32 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [_, a, b, c] = seed.to_le_bytes();
        let bit = |n: u8| b & (1 << n) != 0;
        match a % 8 {
            0..=2 => chip.set_control(Control {
                cs1: bit(0) || bit(6),
                cs2: bit(1) || bit(7),
                address_write: bit(2),
                write: bit(3),
                read: bit(4),
                stop: bit(5),
            }),
            3 | 4 => chip.set_data(c & 0xf),
            5 => chip.clock(u64::from(c % 24)),
            6 => chip.clock(SECOND * u64::from(b % 3) + u64::from(c) * 131 - u64::from(c % 7)),
            _ => chip.set_time(time(b, c % 13, c % 32, b % 24, c % 60, 59)),
        }
        assert!(chip.valid(), "step {step}: {chip:?}");
    }
}

const DAY: u64 = 86_400;

/// The slow way to let seconds pass with the console off.
fn count(mut chip: Msm58321, seconds: u64) -> Msm58321 {
    let (control, writes) = (chip.control, chip.date_writes);
    chip.set_control(Control::LOW);
    chip.clock(seconds * SECOND);
    chip.set_control(control);
    chip.date_writes = writes;
    chip
}

fn advanced(mut chip: Msm58321, seconds: u64) -> Msm58321 {
    chip.advance(seconds);
    chip
}

#[test]
fn seconds_away_are_the_same_as_counted_ones() {
    let mut seed = 7u32;
    let mut random = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        seed >> 8
    };
    let pins = [
        Control::LOW,
        IDLE,
        LATCH,
        WRITE,
        STOP,
        Control {
            stop: true,
            ..WRITE
        },
    ];
    for case in 0..300_usize {
        let mut chip = Msm58321::new();
        // Digits in range and out of it, both hour forms and all leap
        // selections; then a short run to any phase.
        chip.set_registers(core::array::from_fn(|_| random().to_le_bytes()[0]));
        if case % 2 == 0 {
            let [a, b, c, ..] = random().to_le_bytes();
            chip.set_time(time(a, 1 + b % 12, 28 + c % 3, 23, a % 60, b % 60));
        }
        chip.clock(u64::from(random()) % (2 * SECOND));
        chip.set_data(random().to_le_bytes()[0]);
        chip.set_control(LATCH);
        chip.set_control(pins[case % pins.len()]);
        chip.clock(u64::from(random()) % 40);
        for seconds in [0, 1, 2, 3, 61, u64::from(random()) % (DAY / 8)] {
            let found = advanced(chip, seconds);
            assert_eq!(found, count(chip, seconds), "case {case}, {seconds} s");
            assert!(found.valid(), "case {case}, {seconds} s");
        }
    }
    // Out of a divider reset, on both sides of the count.
    for cycles in [0, 11, 12, 13, 17, 18, 500] {
        let mut chip = Msm58321::new();
        select(&mut chip, 0xd);
        chip.set_control(WRITE);
        chip.set_control(IDLE);
        chip.divider = 0;
        chip.clock(cycles);
        for seconds in 0..4 {
            assert_eq!(advanced(chip, seconds), count(chip, seconds), "{cycles}");
        }
    }
    let mut chip = Msm58321::new();
    chip.set_registers([0xff; DIGITS]);
    assert_eq!(advanced(chip, 70 * DAY), count(chip, 70 * DAY));
}

#[test]
fn a_long_time_away_ends_at_the_date_of_the_calendar() {
    let start = CivilTime::from_civil(&Civil {
        year: 2026,
        month: 12,
        day: 24,
        weekday: 0,
        hour: 13,
        minute: 14,
        second: 15,
    });
    let start = start.expect("a date");
    for form in [HOUR10_24H, 0] {
        let mut chip = Msm58321::new();
        chip.digits[Register::Hour10 as usize] = form;
        chip.set_time(start.civil().into());
        // Until 2099, all leap years are those of the calendar.
        for days in [1, 5, 68, 433, 3653, 26_000] {
            let seconds = days * DAY + 50_000;
            let end = CivilTime::new(start.seconds() + seconds).expect("a date");
            let found = advanced(chip, seconds).time();
            assert_eq!(found, end.civil().into(), "{days} days");
        }
    }
}

#[test]
fn a_time_away_can_be_split_and_has_no_limit() {
    let mut good = Msm58321::new();
    good.set_time(time(26, 2, 28, 12, 0, 0));
    let mut bad = Msm58321::new();
    bad.set_registers([0xff; DIGITS]);
    for chip in [good, bad] {
        for (first, second) in [
            (400 * DAY, 3000 * DAY + 17),
            (255_675 * DAY - 1, 255_675 * DAY + 1),
            (u64::MAX / 3, u64::MAX / 2),
            (u64::MAX - 1, 1),
        ] {
            let parts = advanced(advanced(chip, first), second);
            assert_eq!(parts, advanced(chip, first + second), "{first} {second}");
        }
    }
}

#[test]
fn kept_registers_come_back() {
    let mut chip = Msm58321::new();
    chip.set_time(time(26, 12, 24, 23, 59, 58));
    write(&mut chip, 8, 0b1110);
    let mut other = Msm58321::new();
    other.set_registers(chip.registers());
    assert_eq!(other.registers(), chip.registers());
    assert_eq!(other.date_writes(), 0);
    // A file can hold anything.
    other.set_registers([0xff; DIGITS]);
    assert!(other.valid());
}

/// What the battery keeps goes on as the same chip with its pins released,
/// wherever in the second the power goes.
#[test]
fn a_kept_chip_goes_on_like_one_that_stayed_on() {
    let released = |mut chip: Msm58321| {
        chip.set_control(Control::LOW);
        chip
    };
    let mut resetting = Msm58321::new();
    resetting.set_time(time(26, 12, 31, 23, 59, 58));
    write(&mut resetting, 0xd, 0);
    let mut running = resetting;
    running.clock(SECOND);
    // A divider reset that the power cut ends.
    select(&mut resetting, 0xd);
    resetting.set_control(WRITE);
    for (name, start) in [("running", running), ("resetting", resetting)] {
        for at in [0, 3, 11, 12, 17, 18, 500, 29_491, 32_767] {
            let mut on = start;
            on.clock(at);
            let kept = on.kept();
            assert!(kept.valid(), "{name} {at}");
            let mut next = Msm58321::new();
            next.put_back(kept);
            assert!(next.valid(), "{name} {at}");
            let mut on = released(on);
            for step in [0, 1, 6, 3277, SECOND, 3 * SECOND] {
                on.clock(step);
                next.clock(step);
                let seen = |chip: &Msm58321| (chip.registers(), chip.busy(), chip.kept());
                assert_eq!(seen(&next), seen(&on), "{name} {at} {step}");
            }
        }
    }
}

#[test]
fn a_chip_cannot_have_kept_missing_bits() {
    let kept = Msm58321::new().kept();
    assert!(kept.valid());
    let mut digits = kept.digits;
    digits[Register::Month10 as usize] = 2;
    let late = CYCLES_PER_SECOND;
    for bad in [
        Kept { digits, ..kept },
        Kept {
            divider: late,
            ..kept
        },
    ] {
        assert!(!bad.valid());
        let mut chip = Msm58321::new();
        chip.put_back(bad);
        assert!(chip.valid() && chip.kept().valid());
    }
}

#[test]
fn a_held_write_loads_again_after_the_session_set_the_date() {
    let mut chip = Msm58321::new();
    select(&mut chip, 0);
    chip.set_data(7);
    chip.set_control(WRITE);
    for again in [
        |chip: &mut Msm58321| chip.set_control(WRITE),
        |chip: &mut Msm58321| chip.set_data(7),
    ] {
        let before = chip.date_writes();
        chip.set_time(time(26, 12, 24, 0, 0, 2));
        again(&mut chip);
        assert_eq!((chip.time().second, chip.date_writes()), (7, before + 1));
    }
}

#[test]
fn date_writes_of_the_guest_are_counted() {
    let mut chip = Msm58321::new();
    let expect = |chip: &Msm58321, count, what| assert_eq!(chip.date_writes(), count, "{what}");
    chip.set_time(time(26, 12, 24, 23, 59, 59));
    chip.clock(5 * SECOND / 2);
    chip.advance(DAY);
    expect(&chip, 0, "time, and the session");
    select(&mut chip, 3);
    chip.set_control(READ);
    expect(&chip, 0, "a read");
    for address in 0..=0xc {
        write(&mut chip, address, 1);
        expect(&chip, u64::from(address) + 1, "a digit");
    }
    for address in 0xd..=0xf {
        write(&mut chip, address, 1);
        expect(&chip, 13, "no digit");
    }
    select(&mut chip, 0);
    chip.set_control(WRITE);
    chip.set_control(WRITE);
    chip.set_data(0);
    expect(&chip, 14, "the same levels again");
    chip.set_data(2);
    expect(&chip, 15, "another digit in the same strobe");
    chip.advance(5);
    expect(&chip, 15, "seconds away in a strobe");
    // A write in the busy time takes effect at its end.
    chip.set_control(IDLE);
    let edge = chip.next_busy_edge().expect("an edge");
    chip.clock(edge + 10);
    chip.set_control(WRITE);
    expect(&chip, 15, "a write that waits");
    chip.clock(10);
    expect(&chip, 16, "the end of the busy time");
}
