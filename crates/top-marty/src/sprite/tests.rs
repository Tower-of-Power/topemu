// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use top_state::{MemClass, MemId};

use super::*;
use crate::clock::{GRID_HZ, MICROSECOND};
use crate::video::layer::VRAM_SIZE;

const BUSY: u8 = 2;

fn memory() -> MemBlock {
    let id = MemId {
        path: [0; 4],
        key: 1,
    };
    MemBlock::new(id, MemClass::Volatile, VRAM_SIZE)
}

fn set(sprites: &mut Sprites, register: u8, value: u8) {
    sprites.write(0x0450, register);
    sprites.write(0x0452, value);
}

fn get(sprites: &mut Sprites, register: u8) -> u8 {
    sprites.write(0x0450, register);
    sprites.read(0x0452)
}

/// An engine that is on and transfers the last `count` entries.
fn engine(count: u16) -> Sprites {
    let mut sprites = Sprites::new();
    let [low, high] = (ENTRIES - count).to_le_bytes();
    set(&mut sprites, 0, low);
    set(&mut sprites, 1, 0x80 | high);
    sprites
}

/// Time from `from`, where the engine is busy, until it is not.
fn busy_time(sprites: &Sprites, from: u64, vram: &mut MemBlock) -> u64 {
    // The first time at which a copy of the engine has finished.
    let (mut low, mut high) = (from, from + GRID_HZ);
    while low < high {
        let middle = low.midpoint(high);
        let mut copy = *sprites;
        copy.enabled = false;
        copy.advance(middle, vram);
        if copy.status() & BUSY == 0 {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    low - from
}

#[test]
fn registers_read_back_their_own_bits() {
    let mut sprites = Sprites::new();
    for (register, bits) in (0..).zip([0xff, 0x83, 0xff, 0x01, 0xff, 0x01, 0x11, 0x00]) {
        assert_eq!(get(&mut sprites, register), 0);
        set(&mut sprites, register, 0xff);
        assert_eq!(sprites.read(0x0452), bits, "{register}");
        assert_eq!(sprites.read(0x0450), register);
    }
    for (register, value) in (0..6).zip([0x12, 0x82, 0x34, 0x01, 0x56, 0x00]) {
        set(&mut sprites, register, value);
    }
    assert_eq!((sprites.first, sprites.enabled), (0x212, true));
    assert_eq!(sprites.offsets, [0x134, 0x056]);
    // The half has its bit in bit 7 of a write, and only there.
    for (value, read, second) in [
        (0x77, 0x00, false),
        (0x08, 0x01, false),
        (0x80, 0x10, true),
        (0x88, 0x11, true),
    ] {
        set(&mut sprites, 6, value);
        assert_eq!(sprites.read(0x0452), read);
        let off = Sprites {
            enabled: false,
            ..sprites
        };
        assert_eq!(off.shown_half(), second);
    }
    // Bits above the index are ignored.
    sprites.write(0x0450, 0xfb);
    assert_eq!((sprites.read(0x0450), sprites.read(0x0452)), (3, 0x01));
    assert_eq!(sprites.read(0x0451), 0xff);
}

#[test]
fn a_transfer_starts_with_the_field() {
    let mut vram = memory();
    let mut sprites = engine(16);
    sprites.advance(FIELD - 1, &mut vram);
    assert_eq!(sprites.status(), 0);
    let mut shown = sprites.shown_half();
    for field in 1..6 {
        let start = field * FIELD;
        sprites.advance(start - 1, &mut vram);
        let before = sprites.status();
        assert_eq!((before & BUSY, sprites.shown_half()), (0, shown));
        sprites.advance(start, &mut vram);
        // The busy flag rises and both halves change places.
        assert_eq!(sprites.status(), before ^ 1 | BUSY);
        assert_eq!(sprites.shown_half(), !shown);
        assert_eq!(sprites.shown_half(), sprites.status() & 1 == 0);
        shown = !shown;
        // A console takes 1100 to 1200 µs for 16 entries.
        let time = busy_time(&sprites, start, &mut vram);
        assert!((1100 * MICROSECOND..1200 * MICROSECOND).contains(&time));
    }
    // An engine that is off shows the half of register 6.
    sprites.advance(6 * FIELD - 1, &mut vram);
    let work = sprites.status();
    set(&mut sprites, 1, 0);
    sprites.advance(8 * FIELD, &mut vram);
    assert_eq!((sprites.status(), sprites.shown_half()), (work, false));
    set(&mut sprites, 6, 0x80);
    assert!(sprites.shown_half());
}

#[test]
fn the_time_follows_the_measured_rate() {
    let mut vram = memory();
    let mut time = |count| {
        let mut sprites = engine(count);
        sprites.advance(FIELD, &mut vram);
        busy_time(&sprites, FIELD, &mut vram)
    };
    let nanoseconds = |ticks: u64| ticks * 1000 / MICROSECOND;
    let [one, two, full] = [1, 2, 1024].map(&mut time);
    let entry = nanoseconds(two - one);
    assert!((68_400..=68_900).contains(&entry), "{entry}");
    let clear = nanoseconds(one - (two - one));
    assert!((55_000..=65_000).contains(&clear), "{clear}");
    assert_eq!(full, one + 1023 * (two - one));
    // Two transfers that the tests time by themselves.
    let microseconds = |ticks: u64| ticks / MICROSECOND;
    assert!((8_800..=8_930).contains(&microseconds(time(128))));
    assert!((17_580..=17_730).contains(&microseconds(time(256))));
    // What fits in a field.
    assert!(time(242) < FIELD && time(243) > FIELD);
}

#[test]
fn a_busy_engine_starts_nothing_at_vertical_sync() {
    let mut vram = memory();
    let mut sprites = engine(256);
    sprites.advance(FIELD, &mut vram);
    let (status, shown) = (sprites.status(), sprites.shown_half());
    assert_eq!(status & BUSY, BUSY);
    // It is still busy at the next sync, ends its transfer, and rests.
    let end = FIELD + busy_time(&sprites, FIELD, &mut vram);
    assert!(end > 2 * FIELD);
    for (time, busy) in [
        (2 * FIELD - 1, BUSY),
        (2 * FIELD, BUSY),
        (end - 1, BUSY),
        (end, 0),
        (3 * FIELD - 1, 0),
    ] {
        sprites.advance(time, &mut vram);
        assert_eq!(sprites.status(), status & 1 | busy);
        assert_eq!(sprites.shown_half(), shown);
    }
    sprites.advance(3 * FIELD, &mut vram);
    assert_eq!(sprites.status(), status ^ 1);
    assert_eq!(sprites.shown_half(), !shown);
}

#[test]
fn registers_count_from_the_next_transfer() {
    let mut vram = memory();
    let mut sprites = engine(16);
    sprites.advance(FIELD, &mut vram);
    let time = busy_time(&sprites, FIELD, &mut vram);
    sprites.advance(FIELD + time / 2, &mut vram);
    set(&mut sprites, 6, 0x80);
    assert!(!sprites.shown_half());
    set(&mut sprites, 0, 0);
    set(&mut sprites, 1, 0);
    // The engine goes on, and layer 1 shows the half of register 6 at once.
    assert!(sprites.shown_half());
    sprites.advance(FIELD + time - 1, &mut vram);
    assert_eq!(sprites.status() & BUSY, BUSY);
    sprites.advance(FIELD + time, &mut vram);
    assert_eq!(sprites.status() & BUSY, 0);
    // The enable has to be set at the sync.
    sprites.advance(2 * FIELD, &mut vram);
    set(&mut sprites, 1, 0x83);
    sprites.advance(3 * FIELD - 1, &mut vram);
    assert_eq!(sprites.status() & BUSY, 0);
    sprites.advance(3 * FIELD, &mut vram);
    assert_eq!(sprites.status() & BUSY, BUSY);
    let next = busy_time(&sprites, 3 * FIELD, &mut vram);
    assert_eq!(next - time, 240 * ENTRY);
}

#[test]
fn the_first_two_lines_clear_the_half() {
    let mut vram = memory();
    let mut sprites = engine(1);
    let pattern: [u8; PATTERN] = core::array::from_fn(|at| (at * 7 + at / 512) as u8);
    for field in 1..4 {
        assert!(vram.fill(0, VRAM_SIZE, 0xee));
        // The first transfer draws the second half.
        let base = HALVES + (field as usize % 2) * HALF;
        assert!(vram.write(base, &pattern));
        sprites.advance(field * FIELD + CLEAR / 2, &mut vram);
        let done = vram.bytes()[base..base + HALF]
            .chunks_exact(PATTERN)
            .take_while(|&lines| lines == pattern)
            .count();
        // The pattern itself and 64 copies.
        assert_eq!(done, 65);
        assert_eq!(vram.bytes()[base + 65 * PATTERN], 0xee);
        sprites.advance(field * FIELD + CLEAR, &mut vram);
        assert!(
            vram.bytes()[base..base + HALF]
                .chunks_exact(PATTERN)
                .all(|lines| lines == pattern)
        );
        // Nothing else changes, then or later.
        sprites.advance((field + 1) * FIELD - 1, &mut vram);
        let other =
            |range: core::ops::Range<usize>| vram.bytes()[range].iter().all(|&byte| byte == 0xee);
        assert!(other(0..base) && other(base + HALF..VRAM_SIZE));
    }
}

#[test]
fn a_change_of_the_pattern_shows_in_the_later_copies() {
    let mut vram = memory();
    let mut sprites = engine(1);
    let base = HALVES + HALF;
    assert!(vram.fill(base, PATTERN, 1));
    // The time of the tenth copy, and the moment before.
    let tenth = FIELD + (10 * CLEAR).div_ceil(PIECES);
    sprites.advance(tenth - 1, &mut vram);
    assert_eq!(vram.bytes()[base + 9 * PATTERN], 1);
    assert_eq!(vram.bytes()[base + 10 * PATTERN], 0);
    assert!(vram.fill(base, PATTERN, 2));
    sprites.advance(tenth, &mut vram);
    assert_eq!(vram.bytes()[base + 10 * PATTERN], 2);
    assert_eq!(vram.bytes()[base + 11 * PATTERN], 0);
    sprites.advance(FIELD + CLEAR, &mut vram);
    for piece in 1..HALF / PATTERN {
        let value = if piece < 10 { 1 } else { 2 };
        let at = base + piece * PATTERN;
        assert!(
            vram.bytes()[at..at + PATTERN]
                .iter()
                .all(|&byte| byte == value)
        );
    }
}

#[test]
fn a_cut_of_the_time_changes_nothing() {
    let run = |step: u64| {
        let mut vram = memory();
        let mut sprites = engine(250);
        let mut time = 0;
        let mut seen = Vec::new();
        for field in 1..6 {
            // Each piece of the memory differs from the others and from field
            // to field, and the pattern changes in the clear.
            for piece in 0..VRAM_SIZE / PATTERN {
                let value = (piece * 5 + piece / 256 + field as usize) as u8;
                assert!(vram.fill(piece * PATTERN, PATTERN, value));
            }
            let start = field * FIELD;
            for end in [start + CLEAR / 3, start + CLEAR, start + FIELD - 1] {
                while time < end {
                    time = time.saturating_add(step).min(end);
                    sprites.advance(time, &mut vram);
                }
                seen.push((sprites, vram.bytes().to_vec()));
                assert!(vram.fill(HALVES, 1, !field as u8));
                assert!(vram.fill(HALVES + HALF, 1, !field as u8));
            }
        }
        seen
    };
    let whole = run(u64::MAX / 2);
    for step in [FIELD, FIELD / 3 + 1, CLEAR / 50 + 7, ENTRY] {
        assert!(run(step) == whole, "{step}");
    }
}

#[test]
fn a_reset_stops_the_engine() {
    let mut vram = memory();
    let mut sprites = engine(16);
    sprites.advance(FIELD + CLEAR, &mut vram);
    sprites.reset();
    assert_eq!((sprites.status(), sprites.shown_half()), (0, false));
    assert_eq!(sprites.validate(FIELD + CLEAR), Ok(()));
    sprites.advance(2 * FIELD, &mut vram);
    assert_eq!(sprites.status(), 0);
}

#[test]
fn states_outside_a_run_are_not_valid() {
    let mut vram = memory();
    let mut sprites = engine(256);
    for time in (0..200).map(|step| step * FIELD / 40) {
        sprites.advance(time, &mut vram);
        assert_eq!(sprites.validate(time), Ok(()));
        assert!(sprites.validate(time + 1).is_err());
    }
    let mut good = engine(16);
    good.advance(FIELD + CLEAR, &mut vram);
    let now = good.now;
    let bad = [
        Sprites { index: 8, ..good },
        Sprites {
            first: 1024,
            ..good
        },
        Sprites {
            start: 1024,
            ..good
        },
        Sprites {
            offsets: [0, 0x200],
            ..good
        },
        Sprites { display: 1, ..good },
        // The second half before the first transfer.
        Sprites {
            work: true,
            now: FIELD - 1,
            ..Sprites::new()
        },
        Sprites {
            busy: false,
            ..good
        },
        Sprites {
            elapsed: CLEAR - 1,
            ..good
        },
        // A transfer that began at power-on.
        Sprites {
            elapsed: now,
            start: 0,
            ..good
        },
        Sprites {
            start: 1023,
            elapsed: 2 * ENTRY,
            now: FIELD + 2 * ENTRY,
            ..good
        },
    ];
    for state in bad {
        assert!(state.validate(state.now).is_err(), "{state:?}");
    }
}
