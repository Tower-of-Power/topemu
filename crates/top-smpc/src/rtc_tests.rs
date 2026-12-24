// SPDX-License-Identifier: MPL-2.0
//! The clock against the calendar of `top_time::civil` and the SMPC User's
//! Manual, p. 46.

use top_state::{Pod, Stateful, Xxh64};
use top_time::civil::{Civil, CivilTime};

use super::rtc::{Battery, COLD, HZ, Start};
use super::tests::{advance, smpc, write};
use super::*;

/// 1999-12-31 23:59:58, a Friday.
const EVE: [u8; 7] = [0x19, 0x99, 0x5C, 0x31, 0x23, 0x59, 0x58];

fn at(year: u16, month: u8, day: u8) -> CivilTime {
    let date = Civil {
        year,
        month,
        day,
        weekday: 0,
        hour: 23,
        minute: 59,
        second: 59,
    };
    CivilTime::from_civil(&date).unwrap()
}

fn fresh(now: CivilTime) -> Smpc {
    let mut chip = smpc();
    chip.start(Start {
        now,
        away: None,
        kept: None,
    });
    chip
}

fn kept(clock: [u8; 7], away: u64) -> Smpc {
    let mut chip = smpc();
    chip.start(Start {
        now: CivilTime::Y2000,
        away: Some(away),
        kept: Some(Battery {
            clock_set: true,
            clock,
            memory: [1, 2, 3, 4],
        }),
    });
    chip
}

fn set_time(chip: &mut Smpc, clock: [u8; 7]) {
    for (offset, value) in (reg::IREG0..).step_by(2).zip(clock) {
        write(chip, offset, value);
    }
    write(chip, reg::COMREG, Command::Settime as u8);
    advance(chip, 100, Inputs::default());
}

#[test]
fn a_cold_chip_has_the_date_of_the_manual() {
    let mut chip = smpc();
    assert_eq!(chip.battery().clock, COLD);
    assert!(!chip.battery().clock_set);
    chip.advance_clock(HZ.into());
    assert_eq!(chip.battery().clock, [0x19, 0x94, 0x61, 0x01, 0, 0, 0]);
}

#[test]
fn a_second_has_32768_periods() {
    let mut chip = kept(EVE, 0);
    chip.advance_clock(u32::from(HZ) - 1);
    assert_eq!(chip.battery().clock, EVE);
    chip.advance_clock(1);
    assert_eq!(chip.battery().clock[6], 0x59);
    chip.advance_clock(u32::from(HZ));
    assert_eq!(chip.battery().clock, [0x20, 0x00, 0x61, 0x01, 0, 0, 0]);
}

#[test]
fn the_calendar_is_the_civil_one_until_2099() {
    // The end of each month over a leap year and its neighbours, and far away.
    let starts = [(1999, 12, 31), (2000, 2, 28), (2023, 12, 31), (2096, 2, 28)];
    for (year, month, day) in starts {
        let from = at(year, month, day);
        for days in 0..1_200 {
            let away = days * 86_400 + 1;
            let Some(to) = CivilTime::new(from.seconds() + away) else {
                continue;
            };
            if to.civil().year > 2099 {
                break;
            }
            let start = fresh(from).battery().clock;
            let clock = fresh(to).battery().clock;
            assert_eq!(kept(start, away).battery().clock, clock);
        }
    }
}

#[test]
fn a_long_absence_is_the_sum_of_its_parts() {
    let parts = [1, 86_399, 40 * 86_400, 1_461 * 86_400, 9_999 * 31_557_600];
    let mut chip = kept(EVE, 0);
    for part in parts {
        chip = kept(chip.battery().clock, part);
    }
    let whole = kept(EVE, parts.iter().sum());
    assert_eq!(chip.battery(), whole.battery());
    // The clock has no end, only a last year.
    let last = kept([0x99, 0x99, 0x5C, 0x31, 0x23, 0x59, 0x59], 1);
    assert_eq!(last.battery().clock, [0, 0, 0x61, 0x01, 0, 0, 0]);
    let _ = kept(EVE, u64::MAX);
}

#[test]
fn a_start_without_seconds_away_takes_the_present_date() {
    let now = at(2026, 12, 24);
    let new = fresh(now).battery();
    assert_eq!(new.clock, [0x20, 0x26, 0x4C, 0x24, 0x23, 0x59, 0x59]);
    assert!(new.clock_set);
    assert_eq!(new.memory, [0; 4]);
    // The settings stay when only the clock is put right.
    let mut chip = smpc();
    chip.start(Start {
        now,
        away: None,
        kept: Some(kept(EVE, 0).battery()),
    });
    assert_eq!(chip.battery().clock, new.clock);
    assert_eq!(chip.battery().memory, [1, 2, 3, 4]);
}

#[test]
fn settime_starts_a_second_and_counts_as_a_write_of_the_date() {
    let mut chip = smpc();
    chip.advance_clock(20_000);
    set_time(&mut chip, EVE);
    assert_eq!(chip.battery().clock, EVE);
    assert!(chip.battery().clock_set);
    assert_eq!(chip.date_writes(), 1);
    chip.advance_clock(u32::from(HZ) - 1);
    assert_eq!(chip.battery().clock, EVE);
    // Neither the passing time nor a start nor SETSMEM is a write.
    chip.advance_clock(1_000_000);
    write(&mut chip, reg::COMREG, Command::Setsmem as u8);
    advance(&mut chip, 100, Inputs::default());
    assert_eq!(chip.date_writes(), 1);
    assert_eq!(kept(EVE, 5).date_writes(), 0);
    chip.power_cycle();
    assert_eq!(chip.date_writes(), 1);
}

#[test]
fn a_date_that_does_not_exist_is_not_kept() {
    for (byte, value) in [
        (0, 0x1A),
        (2, 0x71),
        (2, 0x5D),
        (2, 0x50),
        (3, 0x00),
        (3, 0x32),
        (4, 0x24),
        (5, 0x60),
        (6, 0x5A),
    ] {
        let mut clock = EVE;
        clock[byte] = value;
        let mut chip = smpc();
        set_time(&mut chip, clock);
        assert_eq!(chip.battery().clock, COLD, "{clock:02X?}");
        let mut state = *chip.state();
        assert!(Smpc::validate(&state, chip.config()).is_ok());
        state.clock = clock;
        assert!(Smpc::validate(&state, chip.config()).is_err());
    }
    // 2100 is a leap year for this clock.
    let mut chip = smpc();
    let day = [0x21, 0x00, 0x12, 0x29, 0, 0, 0];
    set_time(&mut chip, day);
    assert_eq!(chip.battery().clock, day);
}

#[test]
fn the_registered_layout_is_the_one_of_the_chip() {
    extern crate alloc;
    let mut hash = Xxh64::new(0);
    SmpcState::describe(&mut hash);
    let tag = u32::from_be_bytes(Smpc::CHUNK);
    let row = alloc::format!("{tag:08x} {} {:016x}", Smpc::VERSION, hash.finish());
    let lock = include_str!("../../../schemas/saturn.lock");
    let newest = lock.lines().rfind(|line| line.starts_with(&row[..8]));
    assert_eq!(newest, Some(row.as_str()));
}
