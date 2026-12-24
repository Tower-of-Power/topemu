// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::clock::MICROSECOND;
use crate::interrupt::Interrupts;

/// Tick at which a video clock of a field starts.
fn tick(field: u64, clock: u32) -> u64 {
    field * FIELD + u64::from(clock) * VIDEO
}

#[test]
fn three_fields_last_50_050_microseconds() {
    let mut at = 0;
    for _ in 0..3 {
        at = next_field(at).unwrap();
    }
    assert_eq!(at, 50_050 * MICROSECOND);
}

#[test]
fn next_field_is_strictly_later() {
    assert_eq!(next_field(0), Some(FIELD));
    assert_eq!(next_field(FIELD - 1), Some(FIELD));
    assert_eq!(next_field(FIELD), Some(2 * FIELD));
    assert_eq!(next_field(u64::MAX), None);
}

#[test]
fn vertical_sync_is_the_first_three_lines() {
    for field in 0..4 {
        let start = tick(field, 0);
        let end = tick(field, 3 * 1560);
        assert_eq!(Beam::at(start).sync_status() & 1, 1);
        assert_eq!(Beam::at(end - 1).sync_status() & 1, 1);
        assert_eq!(Beam::at(end).sync_status() & 1, 0);
        assert_eq!(Beam::at(tick(field + 1, 0) - 1).sync_status() & 1, 0);
        assert!((183..=199).contains(&((end - start) / MICROSECOND)));
    }
}

/// Bit 1 of the status over whole fields, one sample for each video clock.
fn horizontal(fields: u64) -> impl Iterator<Item = bool> {
    (0..fields * u64::from(FIELD_CLOCKS))
        .map(|clock| Beam::at(clock * VIDEO).sync_status() & 2 != 0)
}

#[test]
fn lines_run_on_from_field_to_field() {
    let mut last = true;
    let mut falls = 0;
    for (clock, high) in horizontal(4).enumerate() {
        if last && !high {
            assert_eq!(clock, falls * 1560);
            falls += 1;
        }
        last = high;
    }
    // Four fields of 262.5 lines.
    assert_eq!(falls, 1050);
}

#[test]
fn horizontal_sync_is_low_for_its_share_of_the_line() {
    let total = 2 * FIELD_CLOCKS as usize;
    let high = horizontal(2).filter(|high| *high).count();
    assert!((900..=950).contains(&(high * 1000 / total)));
}

/// A program that begins to count 10 µs after vertical sync rises, later than
/// the first pulse of the field ends, counts the same in every field.
#[test]
fn every_field_counts_262_syncs() {
    for field in 0..4 {
        let begin = field * FIELD + 10 * MICROSECOND;
        let mut last = Beam::at(begin).sync_status();
        let mut rises = 0;
        for at in (begin..=(field + 1) * FIELD).step_by(VIDEO as usize) {
            let now = Beam::at(at).sync_status();
            rises += u32::from(now & 2 & !last != 0);
            last = now;
        }
        assert_eq!(rises, 262);
    }
}

#[test]
fn the_interrupt_rises_with_the_sync_bit_and_holds() {
    let mut lines = Interrupts::new();
    for (port, value) in [
        (0x0000, 0x11),
        (0x0002, 0x40),
        (0x0002, 0x80),
        (0x0002, 0x01),
        (0x0002, 0x7f),
        (0x0010, 0x11),
        (0x0012, 0x48),
        (0x0012, 0x07),
        (0x0012, 0x01),
        (0x0012, 0xf7),
    ] {
        lines.write(port, value);
    }
    let start = next_field(5).unwrap();
    assert_eq!(Beam::at(start - 1).sync_status() & 1, 0);
    assert!(!lines.request());
    lines.raise_vertical();
    assert_eq!(Beam::at(start).sync_status() & 1, 1);
    assert_eq!(lines.acknowledge(), 0x4b);
    lines.write(0x0010, 0x20);
    lines.write(0x0000, 0x20);
    // The level still waits after the sync ended, but asks only once until it
    // falls. The write to the clear port lets the next field ask again.
    assert!(!lines.request());
    lines.write(0x05ca, 0);
    lines.raise_vertical();
    assert!(lines.request());
}
