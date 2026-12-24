// SPDX-License-Identifier: MPL-2.0
// The access sequences are those of the hardware tests (FMT). The widths are
// those of the data sheet: `READY` low for 427 us, the seconds pulse 244 us
// after it falls and 122 us long.
use super::*;
use crate::clock::{GRID_HZ, MICROSECOND};

const SECOND: u64 = GRID_HZ;

fn at_power_on() -> Rtc {
    Rtc::new(Start::Date(CivilTime::Y2000))
}

fn read_digit(rtc: &mut Rtc, address: u8) -> u8 {
    rtc.write(0x80, 0x80);
    rtc.write(0x70, address);
    rtc.write(0x80, 0x81);
    rtc.write(0x80, 0x80);
    rtc.write(0x80, 0x84);
    let value = rtc.read(0x70) & 0x7f;
    rtc.write(0x80, 0x80);
    value
}

fn write_digit(rtc: &mut Rtc, address: u8, value: u8) {
    rtc.write(0x80, 0x80);
    rtc.write(0x70, address);
    rtc.write(0x80, 0x81);
    rtc.write(0x80, 0x80);
    rtc.write(0x70, value);
    rtc.write(0x80, 0x82);
    rtc.write(0x80, 0x80);
}

/// A clock past the count of its first second, with `READY` high.
fn running() -> Rtc {
    let mut rtc = at_power_on();
    rtc.advance(SECOND / 2);
    rtc
}

/// First time after `from` at which port `0070h` bit `mask` has `level`, in
/// steps of a quarter of a crystal cycle.
fn wait(rtc: &mut Rtc, from: u64, mask: u8, level: bool) -> u64 {
    let step = GRID_HZ / u64::from(RTC_HZ) / 4;
    let time = (1..=4 * 2 * u64::from(RTC_HZ))
        .map(|count| from + count * step)
        .find(|&time| {
            rtc.advance(time);
            (rtc.read(0x70) & mask != 0) == level
        });
    time.expect("no edge in two seconds")
}

fn microseconds(ticks: u64) -> u64 {
    (ticks + MICROSECOND / 2) / MICROSECOND
}

#[test]
fn a_date_goes_in_and_comes_back() {
    let mut rtc = running();
    let digits = [6, 5, 4, 3, 1, 10, 4, 8, 2, 1, 1, 5, 9];
    for (address, digit) in (0..).zip(digits) {
        write_digit(&mut rtc, address, digit);
    }
    for (address, digit) in (0..).zip(digits) {
        assert_eq!(read_digit(&mut rtc, address), digit, "digit {address}");
    }
    let time = Time {
        second: 56,
        minute: 34,
        hour: 21,
        weekday: 4,
        day: 28,
        month: 11,
        year: 95,
    };
    assert_eq!(rtc.time(), time);
    // Software loaded each digit once.
    assert_eq!(rtc.date_writes(), 13);
}

#[test]
fn the_clock_starts_at_a_date_or_goes_on() {
    let date = CivilTime::new(CivilTime::Y2000.seconds() + 26 * 366 * 86_400 + 12_345).unwrap();
    let mut rtc = Rtc::new(Start::Date(date));
    let chip = rtc.kept();
    for start in [Start::Date(date), Start::Kept { chip, away: 0 }] {
        let mut rtc = Rtc::new(start);
        rtc.advance(SECOND - 1);
        assert_eq!(rtc.time(), date.civil().into());
        rtc.advance(SECOND);
        let next = CivilTime::new(date.seconds() + 1).unwrap();
        assert_eq!(rtc.time(), next.civil().into());
    }
    rtc.advance(SECOND * 7 / 2);
    let chip = rtc.kept();
    let away = 40 * 86_400 + 3;
    let mut kept = Rtc::new(Start::Kept { chip, away });
    let expected = CivilTime::new(date.seconds() + 3 + away).unwrap();
    assert_eq!(kept.time(), expected.civil().into());
    assert_eq!(kept.validate(0), Ok(()));
    assert_eq!((rtc.date_writes(), kept.date_writes()), (0, 0));
    // The second that was running when the power went is not lost.
    kept.advance(SECOND * 2 / 5);
    assert_eq!(kept.time(), expected.civil().into());
    kept.advance(SECOND * 3 / 5);
    let next = CivilTime::new(expected.seconds() + 1).unwrap();
    assert_eq!(kept.time(), next.civil().into());
}

#[test]
fn seconds_count_at_the_rate_of_the_crystal() {
    let mut rtc = running();
    let start = rtc.time().second;
    rtc.advance(SECOND / 2 + 10 * SECOND);
    assert_eq!(rtc.time().second, start + 10);
}

#[test]
fn any_split_of_the_time_gives_the_same_clock() {
    let end = 3 * SECOND + 12_345;
    let mut once = at_power_on();
    once.advance(end);
    let mut split = at_power_on();
    let mut time = 0;
    while time < end {
        time = (time + 7_654_321).min(end);
        split.advance(time);
    }
    assert_eq!(once, split);
}

#[test]
fn ready_and_the_seconds_pulse_have_the_widths_of_the_data_sheet() {
    let mut rtc = running();
    rtc.write(0x80, 0x80);
    rtc.write(0x70, 0x0e);
    rtc.write(0x80, 0x81);
    rtc.write(0x80, 0x80);
    rtc.write(0x80, 0x84);
    let busy = wait(&mut rtc, SECOND / 2, 0x80, false);
    let pulse = wait(&mut rtc, busy, 0x02, false);
    let pulse_end = wait(&mut rtc, pulse, 0x02, true);
    let ready = wait(&mut rtc, pulse_end, 0x80, true);
    // The search step adds up to a quarter of a cycle, 8 us.
    assert!(microseconds(pulse - busy).abs_diff(244) <= 8);
    assert!(microseconds(pulse_end - pulse).abs_diff(122) <= 8);
    assert!(microseconds(ready - busy).abs_diff(427) <= 8);
    let next = wait(&mut rtc, ready, 0x80, false);
    assert!(microseconds(next - busy).abs_diff(1_000_000) <= 8);
}

#[test]
fn ready_shows_without_the_chip_select() {
    let mut rtc = running();
    assert_eq!(rtc.read(0x70), 0x80);
    wait(&mut rtc, SECOND / 2, 0x80, false);
    assert_eq!(rtc.read(0x70), 0);
}

#[test]
fn data_bits_are_zero_while_the_chip_drives_nothing() {
    let mut rtc = running();
    write_digit(&mut rtc, 0, 9);
    for command in [0x00, 0x04, 0x80] {
        // Straight from a read, so that a level kept from it would show.
        rtc.write(0x80, 0x84);
        assert_eq!(rtc.read(0x70), 0x89);
        rtc.write(0x80, command);
        assert_eq!(rtc.read(0x70), 0x80, "command {command:02x}");
    }
}

#[test]
fn strobes_do_nothing_without_the_chip_select() {
    let mut rtc = running();
    write_digit(&mut rtc, 2, 5);
    rtc.write(0x70, 7);
    rtc.write(0x80, 0x02);
    rtc.write(0x80, 0x01);
    rtc.write(0x80, 0x00);
    rtc.write(0x80, 0x84);
    assert_eq!(rtc.read(0x70), 0x85);
}

#[test]
fn strobes_are_levels() {
    let mut rtc = running();
    write_digit(&mut rtc, 2, 5);
    rtc.write(0x80, 0x82);
    rtc.write(0x70, 7);
    assert_eq!(rtc.time().minute, 7);
    // Bits 7-4 of the data port and 6-3 of the command port go nowhere.
    rtc.write(0x70, 0xf3);
    assert_eq!(rtc.time().minute, 3);
    rtc.write(0x80, 0xf8);
    rtc.write(0x70, 8);
    assert_eq!(rtc.time().minute, 3);
    rtc.write(0x80, 0xfa);
    assert_eq!(rtc.time().minute, 8);
}

#[test]
fn a_board_reset_releases_the_pins_and_keeps_the_time() {
    let mut rtc = running();
    write_digit(&mut rtc, 2, 5);
    rtc.write(0x80, 0x82);
    let before = rtc.time();
    rtc.reset();
    assert_eq!(rtc.time(), before);
    rtc.write(0x70, 9);
    assert_eq!(rtc.time(), before);
    rtc.advance(SECOND / 2 + SECOND);
    assert_eq!(rtc.time().second, before.second + 1);
}

#[test]
fn the_command_port_reads_open() {
    let mut rtc = running();
    rtc.write(0x80, 0x84);
    assert_eq!(rtc.read(0x80), 0xff);
}

#[test]
fn a_loaded_state_must_have_pins_that_the_board_can_drive() {
    let selected = control(0x80);
    let levels = [
        Control {
            stop: true,
            ..selected
        },
        Control {
            cs2: false,
            ..selected
        },
    ];
    for level in levels {
        let mut rtc = at_power_on();
        rtc.chip.set_control(level);
        assert!(rtc.validate(0).is_err(), "{level:?}");
    }
    let mut rtc = at_power_on();
    rtc.chip.set_test(true);
    assert!(rtc.validate(0).is_err());
}

#[test]
fn a_loaded_state_must_have_the_time_of_the_machine() {
    let mut rtc = running();
    assert_eq!(rtc.validate(SECOND / 2), Ok(()));
    assert!(rtc.validate(SECOND / 2 + 1).is_err());
    rtc.write(0x80, 0x81);
    assert_eq!(rtc.validate(SECOND / 2), Ok(()));
}

#[test]
fn the_kept_part_goes_there_and_back() {
    // 24 December 2026, 23:59:58, a Thursday.
    let digits = [8, 5, 9, 5, 3, 0b1010, 4, 4, 2, 2, 1, 6, 2];
    let mut kept = KeptClock {
        chip: Kept {
            digits,
            divider: 0x1234,
            armed: true,
        },
        stamp: 0x0102_0304_0506_0708,
    };
    let mut expected = [
        1, 8, 5, 9, 5, 3, 10, 4, 4, 2, 2, 1, 6, 2, 0x12, 0x34, 1, 2, 3, 4, 5, 6, 7, 8,
    ];
    assert_eq!(kept.encode(), expected);
    assert_eq!(KeptClock::decode(&expected), Some(kept));
    let start = Rtc::new(Start::Kept {
        chip: kept.chip,
        away: 0,
    });
    assert_eq!((start.registers(), start.kept()), (digits, kept.chip));

    let changed = |at: usize, value| {
        let mut bytes = expected;
        bytes[at] = value;
        KeptClock::decode(&bytes)
    };
    assert_eq!(changed(0, 2), None, "another version");
    assert_eq!(changed(1, 16), None, "not a digit");
    assert_eq!(
        changed(11, 2),
        None,
        "a bit that the register does not have"
    );
    assert_eq!(KeptClock::decode(&[]), None);
    assert_eq!(KeptClock::decode(&expected[..23]), None);
    assert_eq!(KeptClock::decode(&[&expected[..], &[0]].concat()), None);

    kept.chip.armed = false;
    expected[14] = 0x92;
    assert_eq!(kept.encode(), expected);
    assert_eq!(KeptClock::decode(&expected), Some(kept));
}
