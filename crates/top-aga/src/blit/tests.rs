// SPDX-License-Identifier: MPL-2.0
//! Blits compared with models that work on single bits.

use super::*;
use crate::blitter::USEA;

const WORDS: usize = 1024;
const COPY_A: u16 = 0xF0;
/// `AB + /AC`, the cookie cut of the manual.
const COOKIE: u16 = 0xCA;

#[derive(Clone, Eq, PartialEq, Debug)]
struct Ram([u16; WORDS]);

fn slot(address: u32) -> usize {
    assert_eq!(address & 1, 0);
    usize::try_from(address / 2).expect("test address") % WORDS
}

impl ChipRam for Ram {
    fn read(&mut self, address: u32) -> u16 {
        self.0[slot(address)]
    }
    fn write(&mut self, address: u32, value: u16) {
        self.0[slot(address)] = value;
    }
}

/// A fixed pseudo-random sequence (16-bit xorshift).
struct Sequence(u16);

impl Sequence {
    fn next(&mut self) -> u16 {
        self.0 ^= self.0 << 7;
        self.0 ^= self.0 >> 9;
        self.0 ^= self.0 << 8;
        self.0
    }
}

fn run(blitter: &mut Blitter, ram: &mut Ram) {
    let mut steps = 0;
    while blitter.step(ram) {
        steps += 1;
        assert!(steps < 100_000, "the blit does not end");
    }
}

fn plain() -> Blitter {
    Blitter {
        first_mask: 0xFFFF,
        last_mask: 0xFFFF,
        ..Blitter::default()
    }
}

/// The manual's example: three words by two rows, shifted by four.
#[test]
fn shifted_copy_carries_bits_across_words_and_rows() {
    let mut ram = Ram([0; WORDS]);
    ram.0[..6].copy_from_slice(&[0x1234, 0x5678, 0x9ABC, 0xDEF0, 0x1357, 0x2468]);
    let mut blitter = plain();
    blitter.control0 = 0x4000 | USEA | USED | COPY_A;
    blitter.pointer[D] = 0x100;
    blitter.write_size((2 << 6) | 3);
    run(&mut blitter, &mut ram);
    assert_eq!(
        ram.0[0x80..0x87],
        [0x0123, 0x4567, 0x89AB, 0xCDEF, 0x0135, 0x7246, 0]
    );
    assert_eq!(blitter.pointer[A], 12);
    assert_eq!(blitter.pointer[D], 0x10C);
}

/// Figure 6-4: a rectangle of 23 pixels placed at pixel 5, with A off and
/// used as a mask.
#[test]
fn cookie_cut_changes_only_the_masked_columns() {
    let mut ram = Ram([0; WORDS]);
    let source = 0x9E37_79B8_u32;
    let background = 0x5A5A_A5A5_u32;
    ram.0[..2].copy_from_slice(&[0x9E37, 0x79B8]);
    ram.0[0x80..0x82].copy_from_slice(&[0x5A5A, 0xA5A5]);
    let mut blitter = plain();
    blitter.control0 = USEB | USEC | USED | COOKIE;
    blitter.control1 = 0x5000;
    blitter.data_a = 0xFFFF;
    blitter.first_mask = 0x07FF;
    blitter.last_mask = 0xFFF0;
    blitter.pointer[C] = 0x100;
    blitter.pointer[D] = 0x100;
    blitter.write_size((1 << 6) | 2);
    run(&mut blitter, &mut ram);
    let mask = 0x07FF_FFF0;
    let expected = ((source >> 5) & mask) | (background & !mask);
    assert_eq!(
        (u32::from(ram.0[0x80]) << 16) | u32::from(ram.0[0x81]),
        expected
    );
}

/// One blit on a model that keeps each channel as a stream of bits in the
/// order the shifter sees them.
fn model(blitter: &Blitter, source: &Ram, width: usize, rows: usize) -> (Ram, bool) {
    let descending = blitter.control1 & DESC != 0;
    let mut out = source.clone();
    let address = |channel: usize, row: usize, word: usize| {
        let modulo = i64::from(i16::from_ne_bytes(blitter.modulo[channel].to_ne_bytes()));
        let row = i64::try_from(row).expect("row");
        let row_bytes = i64::try_from(2 * width).expect("width") + modulo;
        let offset = row * row_bytes + i64::try_from(2 * word).expect("word");
        let start = i64::from(blitter.pointer[channel]);
        let at = if descending {
            start - offset
        } else {
            start + offset
        };
        usize::try_from(at / 2).expect("address")
    };
    // Bit `index` of a word in shift order.
    let bit = |word: u16, index: usize| {
        let place = if descending { index } else { 15 - index };
        (word >> place) & 1 != 0
    };
    let masked = |row: usize, word: usize| {
        let mut value = source.0[address(A, row, word)];
        if word == 0 {
            value &= blitter.first_mask;
        }
        if word == width - 1 {
            value &= blitter.last_mask;
        }
        value
    };
    let stream = |channel: usize, position: usize, count: usize| {
        position.checked_sub(count).is_some_and(|from| {
            let (row, word) = (from / 16 / width, from / 16 % width);
            let value = if channel == A {
                masked(row, word)
            } else {
                source.0[address(channel, row, word)]
            };
            bit(value, from % 16)
        })
    };
    let count = |control: u16| usize::from(control >> 12);
    let mut zero = true;
    for row in 0..rows {
        for word in 0..width {
            let mut value = 0;
            for index in 0..16 {
                let position = (row * width + word) * 16 + index;
                let a = stream(A, position, count(blitter.control0));
                let b = stream(B, position, count(blitter.control1));
                let c = bit(source.0[address(C, row, word)], index);
                let minterm = u16::from(a) * 4 + u16::from(b) * 2 + u16::from(c);
                if (blitter.control0 >> minterm) & 1 != 0 {
                    value |= if descending {
                        1 << index
                    } else {
                        0x8000 >> index
                    };
                }
            }
            zero &= value == 0;
            out.0[address(D, row, word)] = value;
        }
    }
    (out, zero)
}

#[test]
fn area_blits_match_a_bit_model() {
    let mut random = Sequence(0xACE1);
    for _ in 0..400 {
        let mut ram = Ram([0; WORDS]);
        for word in &mut ram.0[..768] {
            *word = random.next();
        }
        let width = random.next() % 6 + 1;
        let rows = random.next() % 5 + 1;
        let descending = random.next() & 1 != 0;
        let mut blitter = Blitter {
            control0: random.next() | USEA | USEB | USEC | USED,
            control1: (random.next() & 0xF000) | if descending { DESC } else { 0 },
            first_mask: random.next(),
            last_mask: random.next(),
            ..Blitter::default()
        };
        // Each channel has its own quarter of the memory.
        for (channel, base) in [0_u32, 0x200, 0x400, 0x600].into_iter().enumerate() {
            blitter.modulo[channel] = random.next() & 0x0E;
            blitter.pointer[channel] = base + if descending { 0x1FE } else { 0 };
        }
        let (expected, zero) = model(&blitter, &ram, width.into(), rows.into());
        blitter.write_size((rows << 6) | width);
        run(&mut blitter, &mut ram);
        assert_eq!(ram, expected);
        assert_eq!(blitter.zero, zero);
    }
}

/// The second source word is read before the first result is written.
#[test]
fn results_lag_one_word_behind_the_sources() {
    let mut ram = Ram([0; WORDS]);
    ram.0[..4].copy_from_slice(&[1, 2, 3, 4]);
    let mut blitter = plain();
    blitter.control0 = USEA | USED | COPY_A;
    blitter.pointer[D] = 2;
    blitter.write_size((1 << 6) | 3);
    run(&mut blitter, &mut ram);
    // Word 1 was fetched in time; word 2 was fetched after word 1 changed
    // but before it changed itself.
    assert_eq!(ram.0[..4], [1, 1, 2, 3]);
}

#[test]
fn fill_starts_each_row_with_the_carry_input() {
    let mut ram = Ram([0; WORDS]);
    ram.0[..4].copy_from_slice(&[0x0010, 0x0100, 0x0000, 0x0001]);
    let mut blitter = plain();
    blitter.control0 = USEA | USED | COPY_A;
    blitter.control1 = DESC | IFE;
    blitter.pointer = [6, 0, 0, 0x106];
    blitter.write_size((2 << 6) | 2);
    run(&mut blitter, &mut ram);
    assert_eq!(ram.0[0x80..0x84], [0x001F, 0xFF00, 0xFFFF, 0xFFFF]);
}

#[test]
fn zero_flag_works_without_a_destination() {
    let mut ram = Ram([0; WORDS]);
    ram.0[0] = 0x00F0;
    ram.0[0x80] = 0x0F00;
    let mut blitter = plain();
    blitter.control0 = USEA | USEC | 0xA0;
    blitter.pointer[C] = 0x100;
    let before = ram.clone();
    blitter.write_size((1 << 6) | 1);
    run(&mut blitter, &mut ram);
    assert!(blitter.zero);
    ram.0[0x80] = 0x0F10;
    blitter.pointer = [0, 0, 0x100, 0];
    blitter.write_size((1 << 6) | 1);
    run(&mut blitter, &mut ram);
    assert!(!blitter.zero);
    assert_eq!(ram.0[..0x80], before.0[..0x80]);
}

#[test]
fn size_registers_use_zero_for_the_largest_value() {
    let mut blitter = plain();
    blitter.write_size(0);
    assert_eq!((blitter.width, blitter.rows), (64, 1024));
    blitter.write_large_size(0, 0);
    assert_eq!((blitter.width, blitter.rows), (2048, 32768));
    blitter.write_large_size(300, 70);
    assert_eq!((blitter.width, blitter.rows), (70, 300));
}

fn unsigned(value: i16) -> u16 {
    u16::from_ne_bytes(value.to_ne_bytes())
}

/// Row length of the picture the line tests draw in, in bytes.
const PITCH: u16 = 16;

/// Sets the registers by the manual's "Register Summary for Line Mode".
fn line(from: (i16, i16), to: (i16, i16), extra: u16) -> Blitter {
    let (x, y) = (to.0 - from.0, to.1 - from.1);
    let long = x.abs().max(y.abs());
    let short = x.abs().min(y.abs());
    // Table 6-3, indexed by the octant's axis and directions.
    let code = match (x.abs() > y.abs(), x < 0, y < 0) {
        (true, false, true) => 0b110,
        (false, false, true) => 0b001,
        (false, true, true) => 0b011,
        (true, true, true) => 0b111,
        (true, true, false) => 0b101,
        (false, true, false) => 0b010,
        (false, false, false) => 0b000,
        (true, false, false) => 0b100,
    };
    let error = 4 * short - 2 * long;
    let start = u32::from(from.1.unsigned_abs()) * u32::from(PITCH)
        + u32::from(from.0.unsigned_abs() / 16 * 2);
    let mut blitter = plain();
    blitter.control0 = (from.0.unsigned_abs() % 16) << 12 | USEA | USEC | USED | COOKIE;
    blitter.control1 = (code << 2) | LINE | extra | if error < 0 { SIGN } else { 0 };
    blitter.data_a = 0x8000;
    blitter.data_b = 0xFFFF;
    blitter.modulo = [
        unsigned(4 * (short - long)),
        unsigned(4 * short),
        PITCH,
        PITCH,
    ];
    blitter.pointer = [u32::from(unsigned(error)), 0, start, start];
    blitter.write_size(((long + 1).unsigned_abs() << 6) | 2);
    blitter
}

fn plot(ram: &mut Ram, x: i16, y: i16) {
    let word = usize::from(y.unsigned_abs() * PITCH / 2 + x.unsigned_abs() / 16);
    ram.0[word] |= 0x8000 >> (x.unsigned_abs() % 16);
}

#[test]
fn lines_match_rounded_division_in_every_octant() {
    let mut random = Sequence(0x1D0D);
    let mut coordinate = |limit: u16| i16::try_from(random.next() % limit).expect("coordinate");
    for _ in 0..500 {
        let from = (coordinate(128), coordinate(100));
        let to = (coordinate(128), coordinate(100));
        let mut ram = Ram([0; WORDS]);
        run(&mut line(from, to, 0), &mut ram);

        let mut expected = Ram([0; WORDS]);
        let (x, y) = (to.0 - from.0, to.1 - from.1);
        let long = i32::from(x.abs().max(y.abs()));
        for index in 0..=long {
            // The minor axis is rounded to nearest, halves away from the start.
            let along = |delta: i16| {
                let distance = i32::from(delta.abs());
                let moved = if long == 0 {
                    0
                } else {
                    (2 * distance * index + long) / (2 * long)
                };
                i16::try_from(moved).expect("distance") * delta.signum()
            };
            plot(&mut expected, from.0 + along(x), from.1 + along(y));
        }
        assert_eq!(ram, expected, "{from:?} to {to:?}");
    }
}

#[test]
fn single_dot_lines_set_one_pixel_in_each_row() {
    let mut ram = Ram([0; WORDS]);
    run(&mut line((3, 2), (100, 20), SING), &mut ram);
    for (y, row) in ram.0.chunks(usize::from(PITCH / 2)).enumerate() {
        let pixels: u32 = row.iter().map(|word| word.count_ones()).sum();
        assert_eq!(pixels, u32::from((2..=20).contains(&y)), "row {y}");
    }
}
