// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use top_state::MemId;

use super::*;

mod reads;
mod writes;

const US: u64 = MICROSECOND;
const MS: u64 = 1000 * US;
/// Bits of the controller's status after a head movement.
const NOT_READY: u8 = 0x80;
const PROTECTED: u8 = 0x40;
const HEAD: u8 = 0x20;
const TRACK_ZERO: u8 = 0x04;
const INDEX: u8 = 0x02;
const BUSY: u8 = 0x01;

const DISK: MemId = MemId {
    path: [8, 1, 0, 0],
    key: 1,
};

fn no_disk() -> FloppyDisk {
    FloppyDisk::new(DISK, None)
}

/// The drive is selected and its motor runs.
fn drive(medium: Medium, control: u8) -> Floppy {
    let mut floppy = Floppy::POWER_ON;
    floppy.change_disk(medium, false);
    floppy.write(0x020c, 0x01);
    floppy.write(0x0208, control | MOTOR);
    floppy
}

/// Run to `until` event by event. Every state on the way is valid.
fn advance(floppy: &mut Floppy, until: u64) {
    let mut disk = no_disk();
    while floppy.now < until {
        let time = floppy.next_event().unwrap_or(until).min(until);
        floppy.advance(time, &mut disk);
        assert!(floppy.validate(time).is_ok(), "{time}");
    }
}

/// Send a command and return the time until its request.
fn command(floppy: &mut Floppy, value: u8) -> u64 {
    let start = floppy.now;
    floppy.write(0x0200, value);
    while !floppy.interrupt() {
        let time = floppy.next_event().expect("the command never ends");
        advance(floppy, time);
        assert!(floppy.now - start < 3000 * MS);
    }
    floppy.now - start
}

fn seek(floppy: &mut Floppy, track: u8, rate: u8) -> u64 {
    floppy.write(0x0206, track);
    command(floppy, 0x10 | rate)
}

#[test]
fn steps_follow_the_clock_of_the_controller() {
    // Times of a console for ten tracks. Its restore takes 490 or 990 µs more.
    // The controller model starts a command up to 50 µs sooner.
    for (control, times, more) in [
        (0, [30_027, 60_027, 100_025, 150_022], 490),
        (SLOW_CLOCK, [60_073, 120_071, 200_068, 300_064], 990),
    ] {
        let mut floppy = drive(Medium::DoubleDensity, control | INTERRUPT_ENABLE);
        for (rate, time) in (0..).zip(times) {
            let sought = seek(&mut floppy, 10, rate);
            assert!((0..=50 * US).contains(&(time * US - sought)), "{sought}");
            assert_eq!(floppy.cylinder(), 10);
            assert_eq!(floppy.read(0x0202), 10);
            assert_eq!(floppy.read(0x0200) & TRACK_ZERO, 0);
            let restored = command(&mut floppy, rate);
            assert!((restored - sought).abs_diff(more * US) <= 20 * US);
            assert_eq!(floppy.cylinder(), 0);
            assert_eq!(floppy.read(0x0200) & (TRACK_ZERO | BUSY), TRACK_ZERO);
        }
    }
}

#[test]
fn a_seek_goes_on_at_another_clock() {
    // The clock changes between two edges. The seek is 24 clocks and ten steps
    // of 6000, and each clock has its edges at whole or half microseconds.
    for (first, second, change, end) in [
        // 30001 clocks of 0.5 µs, then 30023 of 1 µs from 15000 µs.
        (0, SLOW_CLOCK, 15_000 * US + US * 3 / 4, 45_023 * US),
        // 15000 clocks of 1 µs, then the edge at 15000.5 µs is past.
        (
            SLOW_CLOCK,
            0,
            15_000 * US + US * 3 / 4,
            15_000 * US + (45_024 + 1) * US / 2,
        ),
    ] {
        for slice in [u64::MAX / 2, 1237 * US + 5] {
            let mut floppy = drive(Medium::None, first | INTERRUPT_ENABLE);
            floppy.write(0x0206, 10);
            floppy.write(0x0200, 0x10);
            for (stop, control) in [(change, second), (end - 1, second), (end, second)] {
                assert!(!floppy.interrupt());
                while floppy.now < stop {
                    let time = floppy.now.saturating_add(slice).min(stop);
                    advance(&mut floppy, time);
                }
                floppy.write(0x0208, control | INTERRUPT_ENABLE);
            }
            assert!(floppy.interrupt());
            assert_eq!(floppy.cylinder(), 10);
        }
    }
}

/// The controller waits for an index that does not come.
#[test]
fn a_transfer_without_its_disk_stays_busy_until_a_forced_end() {
    for deselects in [false, true] {
        let mut floppy = drive(Medium::HighDensity, INTERRUPT_ENABLE | DOUBLE_DENSITY);
        floppy.advance(1000 * MS, &mut no_disk());
        floppy.write(0x0200, 0xe0);
        advance(&mut floppy, 1060 * MS);
        if deselects {
            floppy.write(0x020c, 0);
        } else {
            floppy.change_disk(Medium::None, false);
        }
        advance(&mut floppy, 5000 * MS);
        assert_eq!(floppy.read(0x0200), NOT_READY | BUSY);
        assert!(!floppy.interrupt());
        floppy.write(0x0200, 0xd0);
        assert_eq!(floppy.read(0x0200) & BUSY, 0);
    }
}

#[test]
fn the_interrupt_needs_its_enable() {
    let mut floppy = drive(Medium::None, 0);
    assert!(!floppy.interrupt());
    floppy.write(0x0200, 0x03);
    advance(&mut floppy, MS);
    assert_eq!(floppy.peek(0x0200) & BUSY, 0);
    assert!(!floppy.interrupt());
    // The request waits behind the enable.
    floppy.write(0x0208, INTERRUPT_ENABLE);
    assert!(floppy.interrupt());
    assert_eq!(floppy.peek(0x0200) & BUSY, 0);
    assert!(floppy.interrupt());
    floppy.read(0x0200);
    assert!(!floppy.interrupt());

    // A forced request stays until another forced end without conditions.
    floppy.write(0x0200, 0xd8);
    assert!(floppy.interrupt());
    floppy.read(0x0200);
    assert!(floppy.interrupt());
    floppy.write(0x0200, 0xd0);
    assert!(!floppy.interrupt());
}

#[test]
fn the_drive_is_ready_after_its_spin_up() {
    let mut floppy = drive(Medium::DoubleDensity, 0);
    floppy.advance(1000 * MS, &mut no_disk());
    assert_eq!(floppy.read(0x0208), READY | CHANGED);
    assert_eq!(floppy.read(0x0200) & NOT_READY, 0);
    floppy.write(0x0208, 0);
    assert_eq!(floppy.read(0x0208), CHANGED);
    assert_eq!(floppy.read(0x0200) & NOT_READY, NOT_READY);
    floppy.advance(1500 * MS, &mut no_disk());
    floppy.write(0x0208, MOTOR);
    floppy.advance(1500 * MS + SPIN_UP_TIME - 1, &mut no_disk());
    assert_eq!(floppy.read(0x0208), CHANGED);
    floppy.advance(1500 * MS + SPIN_UP_TIME, &mut no_disk());
    assert_eq!(floppy.read(0x0208), READY | CHANGED);

    // Another disk, with the motor on.
    floppy.change_disk(Medium::None, false);
    floppy.advance(4000 * MS, &mut no_disk());
    assert_eq!(floppy.read(0x0208), CHANGED);
    floppy.change_disk(Medium::HighDensity, false);
    floppy.advance(4000 * MS + INSERT_TIME - 1, &mut no_disk());
    assert_eq!(floppy.read(0x0208), CHANGED);
    floppy.advance(4000 * MS + INSERT_TIME, &mut no_disk());
    assert_eq!(floppy.read(0x0208), READY | CHANGED);
}

#[test]
fn a_step_with_a_disk_clears_the_change() {
    let mut floppy = drive(Medium::None, INTERRUPT_ENABLE);
    seek(&mut floppy, 2, 0);
    assert_eq!(floppy.read(0x0208), CHANGED);
    floppy.change_disk(Medium::HighDensity, false);
    advance(&mut floppy, 1000 * MS);
    assert_eq!(floppy.read(0x0208), READY | CHANGED);
    command(&mut floppy, 0x00);
    assert_eq!(floppy.read(0x0208), READY);
    // The next one finds the head at cylinder 0 and makes no step.
    floppy.change_disk(Medium::HighDensity, false);
    command(&mut floppy, 0x00);
    assert_eq!(floppy.read(0x0208), CHANGED);
    seek(&mut floppy, 1, 0);
    assert_eq!(floppy.read(0x0208) & CHANGED, 0);
}

#[test]
fn the_index_comes_once_in_a_turn() {
    for (medium, select, turn) in [
        (Medium::DoubleDensity, 0x01, 200 * MS),
        (Medium::DoubleDensity, 0x41, 500 * MS / 3),
        (Medium::HighDensity, 0x01, 500 * MS / 3),
    ] {
        let mut floppy = drive(medium, 0);
        // The speed counts only when a drive gets selected.
        floppy.write(0x020c, select ^ 0x40);
        floppy.write(0x020c, 0);
        floppy.write(0x020c, select);
        floppy.write(0x020c, select ^ 0x40);
        let mut edges = Vec::new();
        let mut level = false;
        while floppy.now < 2000 * MS {
            let time = floppy.next_event().expect("a turning disk has an index");
            advance(&mut floppy, time);
            let next = floppy.peek(0x0200) & INDEX != 0;
            if next != level {
                level = next;
                edges.push(time);
            }
        }
        assert!(edges[0] >= INSERT_TIME);
        assert!(edges.len() > 12);
        let rises: Vec<_> = edges.iter().skip(2).step_by(2).collect();
        assert!(rises.windows(2).all(|pair| pair[1] - pair[0] == turn));
        assert_eq!(edges[3] - edges[2], turn * 29 / 1000);
    }
}

#[test]
fn only_the_selected_drive_gives_its_levels() {
    let mut floppy = drive(Medium::DoubleDensity, INTERRUPT_ENABLE);
    floppy.change_disk(Medium::DoubleDensity, true);
    advance(&mut floppy, 1000 * MS);
    let read = |floppy: &mut Floppy| {
        let levels = PROTECTED | TRACK_ZERO | NOT_READY;
        (floppy.read(0x0208), floppy.read(0x0200) & levels)
    };
    let here = (READY | CHANGED, PROTECTED | TRACK_ZERO);
    let absent = (0, NOT_READY);
    // The lowest select bit counts, and the exchange gives the drive to bit 2.
    for (select, exchange, expected) in [
        (0x01, 0, here),
        (0x0f, 0, here),
        (0x00, 0, absent),
        (0x02, 0, absent),
        (0x04, 0, absent),
        (0x01, 1, absent),
        (0x04, 1, here),
        (0x06, 1, absent),
    ] {
        floppy.write(0x020c, select);
        floppy.write(0x020e, 0xfe | exchange);
        assert_eq!(floppy.read(0x020e), exchange);
        assert_eq!(read(&mut floppy), expected, "{select} {exchange}");
    }
    // The head of a drive that is not selected stays.
    seek(&mut floppy, 3, 0);
    assert_eq!(floppy.cylinder(), 0);
    // An empty drive reports a protected disk.
    let mut empty = drive(Medium::None, 0);
    assert_eq!(
        read(&mut empty),
        (CHANGED, PROTECTED | TRACK_ZERO | NOT_READY)
    );
}

#[test]
fn the_head_stops_at_both_ends() {
    let mut floppy = drive(Medium::None, INTERRUPT_ENABLE);
    seek(&mut floppy, 90, 0);
    assert_eq!(floppy.cylinder(), LAST_CYLINDER);
    assert_eq!(floppy.read(0x0202), 90);
    command(&mut floppy, 0x00);
    assert_eq!((floppy.cylinder(), floppy.read(0x0202)), (0, 0));
}

#[test]
fn the_head_reads_55_ms_after_its_load() {
    let mut floppy = drive(Medium::DoubleDensity, INTERRUPT_ENABLE);
    floppy.advance(1000 * MS, &mut no_disk());
    // A seek that goes nowhere loads the head.
    floppy.write(0x0200, 0x18);
    advance(&mut floppy, 1055 * MS - 1);
    assert_eq!(floppy.read(0x0200) & HEAD, 0);
    advance(&mut floppy, 1055 * MS);
    assert_eq!(floppy.read(0x0200) & HEAD, HEAD);
    command(&mut floppy, 0x18);
    assert_eq!(floppy.read(0x0200) & HEAD, HEAD);
    command(&mut floppy, 0x10);
    assert_eq!(floppy.read(0x0200) & HEAD, 0);
}

#[test]
fn a_transfer_needs_a_ready_drive() {
    let mut floppy = drive(Medium::None, INTERRUPT_ENABLE | DOUBLE_DENSITY);
    assert_eq!(command(&mut floppy, 0x80), 0);
    assert_eq!(floppy.read(0x0200), NOT_READY);

    // No byte comes from the disk: the search ends after some turns.
    let mut floppy = drive(Medium::HighDensity, INTERRUPT_ENABLE | DOUBLE_DENSITY);
    floppy.advance(1000 * MS, &mut no_disk());
    let time = command(&mut floppy, 0x80);
    assert!((500 * MS..1000 * MS).contains(&time));
    assert_eq!(floppy.read(0x0200), 0x10);
}

#[test]
fn a_track_write_asks_for_dma() {
    let mut floppy = drive(Medium::HighDensity, INTERRUPT_ENABLE | DOUBLE_DENSITY);
    floppy.advance(1000 * MS, &mut no_disk());
    floppy.write(0x0200, 0xf0);
    let mut asked = 0;
    while !floppy.interrupt() {
        if floppy.dma_request() {
            asked += 1;
            floppy.dma_write(0x124e);
            assert!(!floppy.dma_request());
        }
        let time = floppy.next_event().expect("the track ends");
        advance(&mut floppy, time);
    }
    // A turn of 166.7 ms has a byte each 16 µs.
    assert!((10_416..=10_418).contains(&asked), "{asked}");
    // Without a request a DMA cycle moves nothing.
    assert_eq!(floppy.dma_read(), 0xffff);
    floppy.dma_write(0x55);
    assert_eq!(floppy.read(0x0206), 0x4e);
}

#[test]
fn ports_of_the_board() {
    let mut floppy = Floppy::POWER_ON;
    for (port, value) in [(0x0202, 0x12), (0x0204, 0x34), (0x0206, 0x56)] {
        floppy.write(port, value);
        assert_eq!((floppy.peek(port), floppy.read(port)), (value, value));
    }
    for port in [0x0201, 0x0203, 0x0207, 0x0209, 0x020a, 0x020c, 0x020d] {
        floppy.write(port, 0);
        assert_eq!((floppy.peek(port), floppy.read(port)), (0xff, 0xff));
    }
    assert_eq!(floppy.side(), 0);
    floppy.write(0x0208, SIDE);
    assert_eq!(floppy.side(), 1);
}

#[test]
fn a_reset_keeps_the_head_and_the_disk() {
    let mut floppy = drive(Medium::DoubleDensity, INTERRUPT_ENABLE);
    seek(&mut floppy, 5, 0);
    floppy.write(0x020e, 1);
    floppy.write(0x0200, 0x08);
    let now = floppy.now;
    floppy.reset();
    assert!(floppy.validate(now).is_ok());
    assert_eq!((floppy.cylinder(), floppy.next_event()), (5, None));
    assert_eq!((floppy.read(0x0208), floppy.read(0x020e)), (0, 0));
    floppy.write(0x020c, 0x01);
    assert_eq!(floppy.read(0x0208), 0);
    floppy.change_disk(Medium::None, true);
    floppy.reset();
    floppy.write(0x020c, 0x01);
    assert_eq!(floppy.read(0x0208), CHANGED);
}

#[test]
fn one_long_step_equals_many_short_ones() {
    let run = |slice: u64| {
        let mut floppy = drive(Medium::HighDensity, INTERRUPT_ENABLE | SLOW_CLOCK);
        floppy.write(0x0206, 40);
        floppy.write(0x0200, 0x1d);
        while floppy.now < 2000 * MS {
            floppy.advance((floppy.now + slice).min(2000 * MS), &mut no_disk());
        }
        floppy
    };
    let whole = run(u64::MAX / 2);
    assert_eq!(whole.cylinder(), 40);
    assert_eq!(whole, run(77 * US + 13));
    assert_eq!(whole, run(9 * MS + 1));
}

#[test]
fn the_end_of_the_clock() {
    let mut floppy = Floppy::POWER_ON;
    // The motor starts late: a disk that turns has an event in each turn.
    floppy.advance(u64::MAX - 10 * MS, &mut no_disk());
    floppy.write(0x020c, 0x01);
    floppy.write(0x0208, INTERRUPT_ENABLE | MOTOR);
    floppy.write(0x0206, 40);
    floppy.write(0x0200, 0x18);
    floppy.change_disk(Medium::HighDensity, false);
    advance(&mut floppy, u64::MAX);
    assert_eq!(floppy.cylinder(), 4);
    assert_eq!(floppy.next_event(), None);
}

#[test]
fn state_validation() {
    let mut floppy = drive(Medium::DoubleDensity, INTERRUPT_ENABLE);
    floppy.advance(1000 * MS, &mut no_disk());
    floppy.write(0x0206, 5);
    floppy.write(0x0200, 0x18);
    floppy.advance(1001 * MS, &mut no_disk());
    let ok = |change: fn(&mut Floppy)| {
        let mut floppy = floppy;
        change(&mut floppy);
        floppy.validate(1001 * MS).is_ok()
    };
    assert!(ok(|_| {}));
    assert!(floppy.validate(1001 * MS + 1).is_err());
    for change in [
        |floppy| floppy.control = 0,
        |floppy| floppy.select = 0,
        |floppy| floppy.exchange = 1,
        |floppy| floppy.exchange = 2,
        |floppy| floppy.cylinder = 0,
        |floppy| floppy.cylinder = LAST_CYLINDER + 1,
        |floppy| floppy.medium = Medium::None,
        |floppy| floppy.protected = true,
        |floppy| floppy.ready_at = floppy.now + 1,
        |floppy| floppy.head_loaded = false,
        |floppy| floppy.head_at = 0,
        |floppy| floppy.head_at = floppy.now + HEAD_TIME + 1,
    ] as [fn(&mut Floppy); 12]
    {
        assert!(!ok(change));
    }
    let mut empty = Floppy::POWER_ON;
    assert!(empty.validate(0).is_ok());
    empty.changed = false;
    assert!(empty.validate(0).is_err());
    empty = Floppy::POWER_ON;
    empty.protected = true;
    assert!(empty.validate(0).is_err());
    empty = Floppy::POWER_ON;
    empty.ready_at = INSERT_TIME + 1;
    assert!(empty.validate(0).is_err());
}
