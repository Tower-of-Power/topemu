// SPDX-License-Identifier: MPL-2.0
use alloc::vec;
use alloc::vec::Vec;

use top_state::{MemClass, MemId};

use super::*;
use crate::map::SPRITE_RAM_SIZE;

const NOTHING: u16 = 0xeeee;

fn put(ram: &mut [u8], at: usize, words: impl IntoIterator<Item = u16>) {
    for (place, word) in ram[at..].chunks_exact_mut(2).zip(words) {
        place.copy_from_slice(&word.to_le_bytes());
    }
}

/// The half after entry 5 with `words` was drawn, as (x, y, colour) of each
/// pixel that changed.
fn drawn(ram: &mut [u8], words: [u16; 4], offsets: [u16; 2]) -> Vec<(usize, usize, u16)> {
    let id = MemId {
        path: [0; 4],
        key: 1,
    };
    let mut half = MemBlock::new(id, MemClass::Volatile, HALF);
    assert!(half.fill(0, HALF, NOTHING as u8));
    put(ram, 5 * 8, words);
    Entry::read(ram, 5, offsets).draw(0..PIXELS, ram, 0, &mut half);
    let mut pixels = Vec::new();
    for place in 0..HALF / 2 {
        let colour = word(half.bytes(), place * 2);
        if colour != NOTHING {
            pixels.push((place % 256, place / 256, colour));
        }
    }
    pixels
}

/// Sprite memory where pattern 128 has its own direct colour in each pixel: the
/// place in the pattern, and 1000h.
fn numbered() -> Vec<u8> {
    let mut ram = vec![0; SPRITE_RAM_SIZE as usize];
    put(&mut ram, 128 * 128, 0x1000..0x1100);
    ram
}

/// The colour that `numbered` has at a column and a row.
const fn at(column: usize, row: usize) -> u16 {
    0x1000 + (row * 16 + column) as u16
}

#[test]
fn eight_transforms_place_the_pattern() {
    let mut ram = numbered();
    // Where two pixels of the pattern go: column 1 of row 3, column 14 of row 0.
    let expected = [
        ((1, 3), (14, 0)),
        ((1, 12), (14, 15)),
        ((14, 3), (1, 0)),
        ((14, 12), (1, 15)),
        ((3, 1), (0, 14)),
        ((3, 14), (0, 1)),
        ((12, 1), (15, 14)),
        ((12, 14), (15, 1)),
    ];
    for (code, places) in (0..).zip(expected) {
        let pixels = drawn(&mut ram, [100, 50, code << 12 | 128, 0], [0; 2]);
        let find = |colour| {
            let mut found = pixels.iter().filter(|pixel| pixel.2 == colour);
            let &(x, y, _) = found.next().unwrap();
            assert!(found.next().is_none());
            (x - 100, y - 50)
        };
        assert_eq!((find(at(1, 3)), find(at(14, 0))), places, "{code}");
        // Every pixel of the pattern has its own place in the square.
        assert_eq!(pixels.len(), 256);
        assert!((0x1000..0x1100).all(|colour| {
            let (x, y) = find(colour);
            x < 16 && y < 16
        }));
    }
}

#[test]
fn a_half_size_sprite_keeps_the_later_pixel() {
    let mut ram = numbered();
    let size = |pixels: &[(usize, usize, u16)]| {
        let &(x, y, _) = pixels.last().unwrap();
        assert_eq!(pixels.len(), (x + 1 - 100) * (y + 1 - 50));
        (x + 1 - 100, y + 1 - 50)
    };
    // Attributes, size, and the pixels of the pattern at the top left place and
    // at the next one to the right.
    for (attributes, expected, first, second) in [
        (HALF_X, (8, 16), at(1, 0), at(3, 0)),
        (HALF_Y, (16, 8), at(0, 1), at(1, 1)),
        (HALF_X | HALF_Y, (8, 8), at(1, 1), at(3, 1)),
        // The other way around, the later pixel is the one at the edge.
        (HALF_X | FLIP_X, (8, 16), at(15, 0), at(13, 0)),
        (HALF_Y | FLIP_Y, (16, 8), at(0, 15), at(1, 15)),
        // The half size is one of the picture, not of the pattern.
        (HALF_X | SWAP, (8, 16), at(0, 1), at(0, 3)),
        (HALF_Y | SWAP, (16, 8), at(1, 0), at(1, 1)),
    ] {
        let pixels = drawn(&mut ram, [100, 50, attributes | 128, 0], [0; 2]);
        assert_eq!(size(&pixels), expected, "{attributes:x}");
        assert_eq!(pixels[0], (100, 50, first), "{attributes:x}");
        assert_eq!(pixels[1], (101, 50, second), "{attributes:x}");
    }
}

#[test]
fn an_edge_cuts_the_sprite() {
    let mut ram = numbered();
    // Place, first and last visible column and row of the pattern.
    for (x, y, columns, rows) in [
        (0x1f8, 100, 8..16, 0..16),
        (248, 100, 0..8, 0..16),
        (100, 0x1f8, 0..16, 10..16),
        (100, 248, 0..16, 0..8),
        (0x1f8, 0x1f8, 8..16, 10..16),
        (255, 255, 0..1, 0..1),
        // The top two lines have the clear pattern.
        (100, 0, 0..16, 2..16),
        (100, 2, 0..16, 0..16),
        (100, 0x1f3, 0..16, 15..16),
        (100, 0x1f2, 0..0, 0..0),
        (0x1f1, 100, 15..16, 0..16),
        (0x1f0, 100, 0..0, 0..0),
        (256, 100, 0..0, 0..0),
        (100, 256, 0..0, 0..0),
    ] {
        let pixels = drawn(&mut ram, [x, y, 128, 0], [0; 2]);
        let mut expected = Vec::new();
        for row in rows {
            for column in columns.clone() {
                let place = |start, step| (usize::from(start) + step) % 512;
                expected.push((place(x, column), place(y, row), at(column, row)));
            }
        }
        assert_eq!(pixels, expected, "{x:x} {y:x}");
    }
}

#[test]
fn coordinates_have_nine_bits_and_take_the_offsets() {
    let mut ram = numbered();
    let mut first = |x, y, attributes, offsets| {
        let pixels = drawn(&mut ram, [x, y, attributes | 128, 0], offsets);
        (pixels.len(), pixels[0].0, pixels[0].1)
    };
    assert_eq!(first(0xfe64, 0xfe32, 0, [7, 9]), (256, 100, 50));
    assert_eq!(first(100, 50, ADD_OFFSETS, [7, 9]), (256, 107, 59));
    // The sum wraps.
    assert_eq!(first(100, 50, ADD_OFFSETS, [0x1ff, 0x1f0]), (256, 99, 34));
    assert_eq!(first(0x1ff, 0x1fe, ADD_OFFSETS, [11, 22]), (256, 10, 20));
}

#[test]
fn a_colour_table_gives_the_colours() {
    let mut ram = vec![0; SPRITE_RAM_SIZE as usize];
    // The low four bits are the left pixel. Colour 0 is transparent, whatever
    // the table has for it.
    ram[131 * 128] = 0x21;
    ram[131 * 128 + 1] = 0x0f;
    ram[131 * 128 + 127] = 0x30;
    // Bit 15 of the table has no effect.
    put(&mut ram, 0xabc * 32, (0..16).map(|index| 0x9230 + index));
    let expected = |high: u16| {
        [
            (100, 50, high | 0x1231),
            (101, 50, high | 0x1232),
            (102, 50, high | 0x123f),
            (115, 65, high | 0x1233),
        ]
    };
    let pixels = drawn(&mut ram, [100, 50, 131, 0x8abc], [0; 2]);
    assert_eq!(pixels, expected(0));
    let pixels = drawn(&mut ram, [100, 50, 131, 0xcabc], [0; 2]);
    assert_eq!(pixels, expected(0x8000));
}

#[test]
fn direct_colour_has_its_own_transparent_bit() {
    let mut ram = numbered();
    // Black is a colour, and bit 15 makes a pixel transparent.
    put(&mut ram, 128 * 128, [0x0000, 0x8000, 0xffff, 0x7fff]);
    let pixels = drawn(&mut ram, [100, 50, 128, 0], [0; 2]);
    assert_eq!(pixels.len(), 254);
    assert_eq!(pixels[..2], [(100, 50, 0), (103, 50, 0x7fff)]);
    let pixels = drawn(&mut ram, [100, 50, 128, 0x4000], [0; 2]);
    assert_eq!(pixels.len(), 254);
    assert_eq!(pixels[..2], [(100, 50, 0x8000), (103, 50, 0xffff)]);
    // The number of the pattern counts in steps of four, U-4748.
    let whole = drawn(&mut ram, [100, 50, 128, 0], [0; 2]);
    for number in 129..132 {
        assert_eq!(drawn(&mut ram, [100, 50, number, 0], [0; 2]), whole);
    }
    assert_ne!(drawn(&mut ram, [100, 50, 132, 0], [0; 2]), whole);
}

#[test]
fn a_hidden_entry_draws_nothing() {
    let mut ram = numbered();
    for colour in [0x2000, 0x6000, 0xa000, 0xe000] {
        assert!(drawn(&mut ram, [100, 50, 128, colour], [0; 2]).is_empty());
    }
}

#[test]
fn a_transparent_pixel_leaves_the_earlier_one_of_a_half_size_sprite() {
    let mut ram = numbered();
    let half = |number| HALF_X | number;
    // An opaque pixel and a transparent one behind it, then the reverse.
    put(&mut ram, 128 * 128, [0x1234, 0x8000, 0x8000, 0x0567]);
    let pixels = drawn(&mut ram, [100, 50, half(128), 0], [0; 2]);
    assert_eq!(pixels[..2], [(100, 50, 0x1234), (101, 50, 0x0567)]);
    // The same with a colour table.
    ram[132 * 128..133 * 128].fill(0);
    ram[132 * 128] = 0x05;
    ram[132 * 128 + 1] = 0x60;
    put(&mut ram, 0x200 * 32, 0x700..0x710);
    let pixels = drawn(&mut ram, [100, 50, half(132), 0x8200], [0; 2]);
    assert_eq!(pixels, [(100, 50, 0x705), (101, 50, 0x706)]);
}

#[test]
fn the_last_numbers_reach_the_end_of_sprite_memory() {
    let mut ram = vec![0; SPRITE_RAM_SIZE as usize];
    let end = ram.len();
    // The last pixel of the last pattern, in direct colour.
    put(&mut ram, end - 2, [0x1234]);
    let pixels = drawn(&mut ram, [100, 50, 0x3ff, 0], [0; 2]);
    assert_eq!(pixels.last(), Some(&(115, 65, 0x1234)));
    // The last colour of the last table, for the last pixel of a pattern: the
    // word gives that pixel the colour 15.
    put(&mut ram, end - 2, [0xf654]);
    let pixels = drawn(&mut ram, [100, 50, 0x3ff, 0x8fff], [0; 2]);
    assert_eq!(pixels.last(), Some(&(115, 65, 0x7654)));
}
