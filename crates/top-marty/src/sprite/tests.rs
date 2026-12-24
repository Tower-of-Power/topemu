// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use top_state::{MemClass, MemId};

use super::*;
use crate::clock::{GRID_HZ, MICROSECOND};
use crate::map::SPRITE_RAM_SIZE;
use crate::video::access;
use crate::video::layer::VRAM_SIZE;

const BUSY: u8 = 2;

/// Sprite memory whose entries are all hidden.
static HIDDEN: [u8; SPRITE_RAM_SIZE as usize] = [0x20; SPRITE_RAM_SIZE as usize];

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
    let mut sprites = Sprites::POWER_ON;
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
        copy.advance(middle, &HIDDEN, vram);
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
    let mut sprites = Sprites::POWER_ON;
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
    sprites.advance(FIELD - 1, &HIDDEN, &mut vram);
    assert_eq!(sprites.status(), 0);
    let mut shown = sprites.shown_half();
    for field in 1..6 {
        let start = field * FIELD;
        sprites.advance(start - 1, &HIDDEN, &mut vram);
        let before = sprites.status();
        assert_eq!((before & BUSY, sprites.shown_half()), (0, shown));
        sprites.advance(start, &HIDDEN, &mut vram);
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
    sprites.advance(6 * FIELD - 1, &HIDDEN, &mut vram);
    let work = sprites.status();
    set(&mut sprites, 1, 0);
    sprites.advance(8 * FIELD, &HIDDEN, &mut vram);
    assert_eq!((sprites.status(), sprites.shown_half()), (work, false));
    set(&mut sprites, 6, 0x80);
    assert!(sprites.shown_half());
}

#[test]
fn the_time_follows_the_measured_rate() {
    let mut vram = memory();
    let mut time = |count| {
        let mut sprites = engine(count);
        sprites.advance(FIELD, &HIDDEN, &mut vram);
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
    sprites.advance(FIELD, &HIDDEN, &mut vram);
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
        sprites.advance(time, &HIDDEN, &mut vram);
        assert_eq!(sprites.status(), status & 1 | busy);
        assert_eq!(sprites.shown_half(), shown);
    }
    sprites.advance(3 * FIELD, &HIDDEN, &mut vram);
    assert_eq!(sprites.status(), status ^ 1);
    assert_eq!(sprites.shown_half(), !shown);
}

#[test]
fn registers_count_from_the_next_transfer() {
    let mut vram = memory();
    let mut sprites = engine(16);
    sprites.advance(FIELD, &HIDDEN, &mut vram);
    let time = busy_time(&sprites, FIELD, &mut vram);
    sprites.advance(FIELD + time / 2, &HIDDEN, &mut vram);
    set(&mut sprites, 6, 0x80);
    assert!(!sprites.shown_half());
    set(&mut sprites, 0, 0);
    set(&mut sprites, 1, 0);
    // The engine goes on, and layer 1 shows the half of register 6 at once.
    assert!(sprites.shown_half());
    sprites.advance(FIELD + time - 1, &HIDDEN, &mut vram);
    assert_eq!(sprites.status() & BUSY, BUSY);
    sprites.advance(FIELD + time, &HIDDEN, &mut vram);
    assert_eq!(sprites.status() & BUSY, 0);
    // The enable has to be set at the sync.
    sprites.advance(2 * FIELD, &HIDDEN, &mut vram);
    set(&mut sprites, 1, 0x83);
    sprites.advance(3 * FIELD - 1, &HIDDEN, &mut vram);
    assert_eq!(sprites.status() & BUSY, 0);
    sprites.advance(3 * FIELD, &HIDDEN, &mut vram);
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
        sprites.advance(field * FIELD + CLEAR / 2, &HIDDEN, &mut vram);
        let done = vram.bytes()[base..base + HALF]
            .chunks_exact(PATTERN)
            .take_while(|&lines| lines == pattern)
            .count();
        // The pattern itself and 64 copies.
        assert_eq!(done, 65);
        assert_eq!(vram.bytes()[base + 65 * PATTERN], 0xee);
        sprites.advance(field * FIELD + CLEAR, &HIDDEN, &mut vram);
        assert!(
            vram.bytes()[base..base + HALF]
                .chunks_exact(PATTERN)
                .all(|lines| lines == pattern)
        );
        // Nothing else changes, then or later.
        sprites.advance((field + 1) * FIELD - 1, &HIDDEN, &mut vram);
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
    sprites.advance(tenth - 1, &HIDDEN, &mut vram);
    assert_eq!(vram.bytes()[base + 9 * PATTERN], 1);
    assert_eq!(vram.bytes()[base + 10 * PATTERN], 0);
    assert!(vram.fill(base, PATTERN, 2));
    sprites.advance(tenth, &HIDDEN, &mut vram);
    assert_eq!(vram.bytes()[base + 10 * PATTERN], 2);
    assert_eq!(vram.bytes()[base + 11 * PATTERN], 0);
    sprites.advance(FIELD + CLEAR, &HIDDEN, &mut vram);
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
                    sprites.advance(time, &HIDDEN, &mut vram);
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
    sprites.advance(FIELD + CLEAR, &HIDDEN, &mut vram);
    sprites.reset();
    assert_eq!((sprites.status(), sprites.shown_half()), (0, false));
    assert_eq!(sprites.validate(FIELD + CLEAR), Ok(()));
    sprites.advance(2 * FIELD, &HIDDEN, &mut vram);
    assert_eq!(sprites.status(), 0);
}

#[test]
fn states_outside_a_run_are_not_valid() {
    let mut vram = memory();
    let mut sprites = engine(256);
    for time in (0..200).map(|step| step * FIELD / 40) {
        sprites.advance(time, &HIDDEN, &mut vram);
        assert_eq!(sprites.validate(time), Ok(()));
        assert!(sprites.validate(time + 1).is_err());
    }
    let mut good = engine(16);
    good.advance(FIELD + CLEAR, &HIDDEN, &mut vram);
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
            ..Sprites::POWER_ON
        },
        Sprites {
            busy: false,
            ..good
        },
        // Lost time without a transfer.
        Sprites {
            busy: false,
            elapsed: 0,
            held: 1,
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

/// Sprite memory whose last entries are `entries`, and all the others hidden.
/// Pattern 128 is direct colour, each pixel with its place in the pattern.
fn index(entries: &[[u16; 4]]) -> Vec<u8> {
    let mut ram = HIDDEN.to_vec();
    let mut put = |at: usize, word: u16| ram[at..at + 2].copy_from_slice(&word.to_le_bytes());
    let first = usize::from(ENTRIES) - entries.len();
    for (at, &word) in entries.as_flattened().iter().enumerate() {
        put(first * 8 + at * 2, word);
    }
    for pixel in 0..256 {
        put(128 * 128 + pixel * 2, pixel as u16);
    }
    ram
}

/// The pixel at a place of the second half, which the first transfer draws.
fn pixel(vram: &MemBlock, x: usize, y: usize) -> u16 {
    let at = HALVES + HALF + y * 512 + x * 2;
    u16::from_le_bytes([vram.bytes()[at], vram.bytes()[at + 1]])
}

/// Video memory with the clear pattern in both halves.
fn cleared() -> MemBlock {
    let mut vram = memory();
    for base in [HALVES, HALVES + HALF] {
        assert!(vram.fill(base, PATTERN, 0xee));
    }
    vram
}

/// Start of the time of an entry of the first transfer.
const fn start_of(entry: u64) -> u64 {
    FIELD + CLEAR + entry * ENTRY
}

#[test]
fn a_later_entry_covers_an_earlier_one() {
    let ram = index(&[[100, 50, 128, 0], [104, 50, 128, 0x4000]]);
    let mut vram = cleared();
    let mut sprites = engine(2);
    sprites.advance(start_of(1), &ram, &mut vram);
    assert_eq!([103, 104, 116].map(|x| pixel(&vram, x, 50)), [3, 4, 0xeeee]);
    sprites.advance(start_of(2), &ram, &mut vram);
    assert_eq!(
        [103, 104, 116].map(|x| pixel(&vram, x, 50)),
        [3, 0x8000, 0x800c]
    );
    assert_eq!(sprites.status() & BUSY, 0);
    // The other half is as it was.
    let other = &vram.bytes()[HALVES + PATTERN..HALVES + HALF];
    assert!(other.iter().all(|&byte| byte == 0));
}

#[test]
fn a_transfer_begins_at_the_first_entry() {
    let ram = index(&[[100, 50, 128, 0], [150, 50, 128, 0]]);
    let mut vram = cleared();
    engine(1).advance(2 * FIELD - 1, &ram, &mut vram);
    assert_eq!(pixel(&vram, 101, 50), 0xeeee);
    assert_eq!(pixel(&vram, 151, 50), 1);
}

#[test]
fn the_pixels_spread_over_the_time_of_the_entry() {
    let ram = index(&[[100, 50, 128, 0]]);
    let mut vram = cleared();
    let mut sprites = engine(1);
    let drawn = |vram: &MemBlock| {
        (0..256)
            .take_while(|&at| pixel(vram, 100 + at % 16, 50 + at / 16) != 0xeeee)
            .count()
    };
    sprites.advance(start_of(0) + LEAD, &ram, &mut vram);
    assert_eq!(drawn(&vram), 0);
    let each = (ENTRY - LEAD).div_ceil(256);
    sprites.advance(start_of(0) + LEAD + each - 1, &ram, &mut vram);
    assert_eq!(drawn(&vram), 0);
    sprites.advance(start_of(0) + LEAD + each, &ram, &mut vram);
    assert_eq!(drawn(&vram), 1);
    sprites.advance(start_of(0) + LEAD.midpoint(ENTRY), &ram, &mut vram);
    assert_eq!(drawn(&vram), 128);
    sprites.advance(start_of(1) - 1, &ram, &mut vram);
    assert_eq!((drawn(&vram), sprites.status() & BUSY), (255, BUSY));
    sprites.advance(start_of(1), &ram, &mut vram);
    assert_eq!((drawn(&vram), sprites.status() & BUSY), (256, 0));
}

#[test]
fn an_entry_is_read_when_its_time_starts() {
    let before = index(&[[100, 50, 128, 0]]);
    let after = index(&[[150, 50, 128, 0]]);
    for (cut, first, last) in [(0, 150, 150), (1, 100, 100)] {
        let mut vram = cleared();
        let mut sprites = engine(1);
        sprites.advance(start_of(0) + cut, &before, &mut vram);
        assert_eq!(sprites.validate(start_of(0) + cut), Ok(()));
        sprites.advance(start_of(1), &after, &mut vram);
        for (x, row) in [(first, 0), (last, 15)] {
            assert_eq!(pixel(&vram, x + 1, 50 + row), 16 * row as u16 + 1);
            assert_eq!(pixel(&vram, 250 - x + 1, 50 + row), 0xeeee);
        }
    }
}

#[test]
fn new_offsets_move_the_pixels_to_come() {
    // The first entry uses the offsets, the second does not.
    let ram = index(&[[100, 50, 0x8080, 0], [200, 150, 128, 0]]);
    let mut vram = cleared();
    let mut sprites = engine(2);
    set(&mut sprites, 2, 10);
    let middle = start_of(0) + LEAD.midpoint(ENTRY);
    sprites.advance(middle, &ram, &mut vram);
    set(&mut sprites, 2, 30);
    set(&mut sprites, 4, 40);
    assert_eq!(sprites.validate(middle), Ok(()));
    sprites.advance(start_of(1) + ENTRY / 2, &ram, &mut vram);
    set(&mut sprites, 4, 0);
    sprites.advance(start_of(2), &ram, &mut vram);
    // The upper half of the pattern has the old offsets.
    assert_eq!(pixel(&vram, 111, 57), 7 * 16 + 1);
    assert_eq!(pixel(&vram, 111, 58), 0xeeee);
    assert_eq!(pixel(&vram, 131, 97), 0xeeee);
    assert_eq!(pixel(&vram, 131, 98), 8 * 16 + 1);
    assert_eq!(pixel(&vram, 131, 105), 15 * 16 + 1);
    for row in 0..16 {
        assert_eq!(pixel(&vram, 201, 150 + row), 16 * row as u16 + 1);
    }
}

#[test]
fn a_cut_of_the_time_draws_the_same() {
    let entries: Vec<[u16; 4]> = (0..40)
        .map(|at| [at * 11, at * 23, at << 10 | 0x8080, at << 14 & 0x4000])
        .collect();
    let ram = index(&entries);
    let run = |step: u64| {
        let mut vram = cleared();
        let mut sprites = engine(40);
        set(&mut sprites, 2, 0x25);
        let mut time = 0;
        // Offsets change in the time of an entry. Then the processor holds the
        // engine for almost two entries, and changes them again meanwhile.
        for (end, offset, cycles) in [
            (start_of(7) + ENTRY / 3, 0x33, 3000),
            (start_of(8) + ENTRY / 3, 0x47, 10),
            (start_of(12), 0x21, 0),
            (start_of(50), 0, 0),
        ] {
            while time < end {
                time = time.saturating_add(step).min(end);
                sprites.advance(time, &ram, &mut vram);
                assert_eq!(sprites.validate(time), Ok(()));
            }
            assert_eq!(sprites.held > 0, end == start_of(8) + ENTRY / 3);
            set(&mut sprites, 4, offset);
            for _ in 0..cycles {
                sprites.processor_cycle(Region::VramOneLayer, true);
            }
        }
        (sprites, vram.bytes().to_vec())
    };
    let whole = run(u64::MAX / 2);
    for step in [ENTRY, ENTRY / 2, LEAD + 1, ENTRY * 5 / 3, ENTRY / 300 + 7] {
        assert!(run(step) == whole, "{step}");
    }
}

#[test]
fn a_state_has_an_entry_only_in_its_time() {
    let ram = index(&[[100, 50, 128, 0]]);
    let mut vram = cleared();
    let mut sprites = engine(1);
    for (time, runs) in [
        (FIELD + CLEAR / 2, false),
        (start_of(0), false),
        (start_of(0) + 1, true),
        (start_of(1) - 1, true),
        (start_of(1), false),
    ] {
        sprites.advance(time, &ram, &mut vram);
        assert_eq!(sprites.entry.is_some(), runs);
        assert_eq!(sprites.validate(time), Ok(()));
        let entry = if runs {
            None
        } else {
            Some(Entry::read(&ram, 1023, [0; 2]))
        };
        assert!(Sprites { entry, ..sprites }.validate(time).is_err());
    }
}

/// Time that a transfer of 384 entries loses to a loop of string instructions
/// on `region`, in microseconds: 32 double words, then a look at the busy flag.
fn lost_to_a_loop(region: Region, write: bool, waits: [u64; 2], look: u64) -> u64 {
    // Five clocks for each element, the count that the bus tests of \[2] use for
    // these instructions in memory without waits, and two for the second cycle
    // that a double word takes on a bus of 16 bits.
    const ELEMENT: u64 = (5 + 2) * CPU;
    let mut vram = memory();
    let mut sprites = engine(384);
    let mut time = FIELD;
    sprites.advance(time, &HIDDEN, &mut vram);
    while sprites.status() & BUSY != 0 {
        for _ in 0..32 {
            time += ELEMENT;
            for wait in waits {
                sprites.advance(time, &HIDDEN, &mut vram);
                sprites.processor_cycle(region, write);
                time += wait;
            }
        }
        time += look * CPU;
        sprites.advance(time, &HIDDEN, &mut vram);
        assert_eq!(sprites.validate(time), Ok(()));
    }
    (time - FIELD - duration(ENTRIES - 384)) / MICROSECOND
}

#[test]
fn a_measured_load_costs_the_measured_time() {
    let video = (
        [access::READ_WAIT, access::NEXT_READ_WAIT],
        [access::WRITE_WAIT; 2],
    );
    // The waits of sprite memory in 1/256 clocks, `single-source (Geartowns)`.
    let sprite = (
        [1296, 1296 - 455].map(|wait| wait * CPU / 256),
        [840 * CPU / 256; 2],
    );
    // A console loses this much, `single-source (FMT)`. The loop looks at the
    // flag about every 30 microseconds. Nobody measured the clocks of that look,
    // about seven instructions with a port read: any likely number has to do.
    for look in [20, 40, 80] {
        for (region, (read, write)) in [
            (Region::VramOneLayer, video),
            (Region::VramTwoLayers, video),
            (Region::SpriteRam, sprite),
        ] {
            let lost = lost_to_a_loop(region, false, read, look);
            assert!((600..=1100).contains(&lost), "{region:?} {look} {lost}");
            let lost = lost_to_a_loop(region, true, write, look);
            assert!((2300..=3000).contains(&lost), "{region:?} {look} {lost}");
        }
        let lost = lost_to_a_loop(Region::MainRam, true, video.1, look);
        assert!(lost <= 40, "{lost}");
    }
}

#[test]
fn a_cycle_holds_the_engine_back() {
    let ram = index(&[[100, 50, 128, 0]]);
    let middle = start_of(0) + LEAD.midpoint(ENTRY);
    for (region, read, write) in [
        (Region::VramOneLayer, READ_DELAY, WRITE_DELAY),
        (Region::VramTwoLayers, READ_DELAY, WRITE_DELAY),
        (Region::SpriteRam, READ_DELAY, WRITE_DELAY),
        (Region::VramPlanes, 0, 0),
        (Region::MainRam, 0, 0),
    ] {
        let mut vram = cleared();
        let mut sprites = engine(1);
        // An engine at rest loses nothing.
        sprites.advance(FIELD - 1, &ram, &mut vram);
        sprites.processor_cycle(region, true);
        assert_eq!(sprites.held, 0);
        sprites.advance(middle, &ram, &mut vram);
        for _ in 0..1000 {
            sprites.processor_cycle(region, false);
            sprites.processor_cycle(region, true);
        }
        let lost = 1000 * (read + write);
        // Nothing is drawn while the engine waits.
        sprites.advance(middle + lost, &ram, &mut vram);
        assert_eq!(pixel(&vram, 115, 57), 127);
        assert_eq!(pixel(&vram, 100, 58), 0xeeee);
        sprites.advance(start_of(1) + lost - 1, &ram, &mut vram);
        assert_eq!(sprites.status() & BUSY, BUSY);
        assert_eq!(sprites.validate(start_of(1) + lost - 1), Ok(()));
        sprites.advance(start_of(1) + lost, &ram, &mut vram);
        assert_eq!(sprites.status() & BUSY, 0);
        assert_eq!(pixel(&vram, 115, 65), 255);
    }
}

#[test]
fn a_held_transfer_can_miss_the_next_field() {
    let mut vram = memory();
    let mut sprites = engine(242);
    sprites.advance(FIELD, &HIDDEN, &mut vram);
    let work = sprites.status() & 1;
    while sprites.held < ENTRY {
        sprites.processor_cycle(Region::SpriteRam, true);
    }
    sprites.advance(2 * FIELD, &HIDDEN, &mut vram);
    assert_eq!(sprites.status(), work | BUSY);
    sprites.advance(3 * FIELD, &HIDDEN, &mut vram);
    assert_eq!(sprites.status(), work ^ 1 | BUSY);
}
