// SPDX-License-Identifier: MPL-2.0
extern crate std;

use super::{CODE_BITS, CODES, Cipher, Fill, KEY_MASK, LINE, Sega315_5881, Stage, State};
use std::vec::Vec;
use top_state::{Pod, Put, Stateful};

const KEY: u32 = 0x0123_4567;

struct Image(Vec<u8>);

impl Put for Image {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

/// Write a stream the way the format describes it.
#[derive(Default)]
struct Writer(Vec<bool>);

impl Writer {
    fn bits(&mut self, value: u32, count: u32) -> &mut Self {
        self.0
            .extend((0..count).rev().map(|n| (value >> n) & 1 != 0));
        self
    }

    fn header(&mut self, compressed: bool, width: u32, lines: u32) -> &mut Self {
        while self.0.len() % 16 != 0 {
            self.0.push(true);
        }
        self.bits(u32::from(compressed), 1)
            .bits(width - 1, 9)
            .bits(lines - 1, 8)
    }

    /// The code of a run in a tree, from the depths of the leaves before it.
    fn run(&mut self, tree: usize, fill: Fill, count: u8) -> &mut Self {
        let mut code = 0;
        for &(length, leaf, run) in CODES[tree] {
            if (leaf, run) == (fill, count) {
                return self.bits(code >> (CODE_BITS - length), u32::from(length));
            }
            code += 1 << (CODE_BITS - length);
        }
        panic!("tree {tree} has no {fill:?} of {count}");
    }

    fn encipher(&self, source: u32, sequence: u16) -> Vec<u16> {
        let cipher = Cipher::new(KEY, sequence);
        (source..)
            .zip(self.0.chunks(16))
            .map(|(address, bits)| {
                let word = bits
                    .iter()
                    .enumerate()
                    .fold(0, |word, (n, &bit)| word | u16::from(bit) << (15 - n));
                cipher.encipher(counter(address), word.rotate_left(2))
            })
            // The host offers the word after the last one, which stays there.
            .chain([0])
            .collect()
    }
}

fn counter(address: u32) -> u16 {
    u16::try_from(address & 0xffff).unwrap()
}

fn read(chip: &mut Sega315_5881, rom: impl Fn(u32) -> u16) -> u16 {
    loop {
        if let Some(word) = chip.clock(rom(chip.state().source())) {
            return word;
        }
    }
}

fn read_bytes(chip: &mut Sega315_5881, rom: impl Fn(u32) -> u16, count: usize) -> Vec<u8> {
    let words = (0..count / 2).map(|_| read(chip, &rom));
    words.flat_map(u16::to_be_bytes).collect()
}

/// Source contents for the recorded vectors.
fn pattern(address: u32) -> u16 {
    counter(address.wrapping_mul(0x9e37).wrapping_add(0x79b9) ^ (address >> 3))
}

fn digest(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[test]
fn words_decipher_as_recorded_from_the_reference() {
    for (game, sequence, counter, cipher, plain) in [
        (0, 0, 0, 0, 0x5faf),
        (0, 0, 0x1234, 0xabcd, 0x786c),
        (KEY_MASK, 0xffff, 0xffff, 0xffff, 0xbeda),
        (0x1555_5555, 0x5a5a, 0x8001, 0x0f0f, 0xaa45),
        (0x2aaa_aaaa, 0xa5a5, 0x7ffe, 0xf0f0, 0x54d5),
    ] {
        let keys = Cipher::new(game, sequence);
        assert_eq!(keys.decipher(counter, cipher), plain);
        assert_eq!(keys.encipher(counter, plain), cipher);
    }
}

#[test]
fn blocks_read_as_recorded_from_the_reference() {
    // Sequence key, bytes in the block, digest and the next source word.
    for (sequence, bytes, expected, end) in [
        (0x0449, 120 * 4, 0x7715_4e78_eb93_8c51, 0x80f2),
        (0x077d, 40 * 11, 0xae5b_b2db_2879_a959, 0x8031),
        // This one goes through all nine code trees.
        (0x184f, 32 * 213, 0xfbd2_8333_ff2b_c18c, 0x82fd),
    ] {
        let mut chip = Sega315_5881::new(KEY);
        chip.begin(0x8000, sequence);
        assert_eq!(
            digest(&read_bytes(&mut chip, pattern, bytes)),
            expected,
            "sequence {sequence:#x}"
        );
        assert_eq!(chip.state().source(), end);
    }
}

/// The other tests write streams with [`CODES`], so an error in a code would
/// not show there. This digest comes from the trees of the reference.
#[test]
fn every_code_is_as_recorded_from_the_reference() {
    let mut bytes = Vec::new();
    for (tree, codes) in (0..).zip(CODES) {
        for &(length, fill, run) in codes {
            bytes.extend([tree, length, fill as u8, run]);
        }
    }
    assert_eq!(bytes.len(), 161 * 4);
    assert_eq!(digest(&bytes), 0x886b_4960_265e_dfd6);
}

#[test]
fn every_tree_is_complete_and_no_run_passes_the_end_of_its_line() {
    for (tree, codes) in CODES.iter().enumerate() {
        let leaves: u32 = codes
            .iter()
            .map(|(length, ..)| 1 << (CODE_BITS - length))
            .sum();
        assert_eq!(leaves, 1 << CODE_BITS, "tree {tree}");
        let longest = codes.iter().map(|&(.., run)| usize::from(run)).max();
        assert_eq!(longest, Some(if tree < 2 { 8 } else { 9 - tree }));
    }
}

#[test]
fn a_plain_block_gives_its_bytes_and_the_next_one_starts_at_a_word() {
    let mut stream = Writer::default();
    stream.header(false, 3, 2);
    for byte in 1..=6 {
        stream.bits(byte, 8);
    }
    stream.header(false, 2, 1).bits(0xa1b2, 16);
    let rom = stream.encipher(0xffff, 0x1234);
    let mut chip = Sega315_5881::new(KEY);
    // The counter wraps, the address does not.
    chip.begin(0xffff, 0x1234);
    let bytes = read_bytes(&mut chip, |at| rom[at as usize - 0xffff], 8);
    assert_eq!(bytes, [1, 2, 3, 4, 5, 6, 0xa1, 0xb2]);
    // The word after the stream was offered and not taken.
    assert_eq!(chip.state().source() as usize - 0xffff, rom.len() - 1);
}

#[test]
fn the_first_byte_of_a_block_is_the_high_half_of_its_word() {
    let mut stream = Writer::default();
    stream.header(false, 4, 1).bits(0x1122_3344, 32);
    stream.header(true, 8, 1);
    for (tree, byte) in [(0, 0x55), (2, 0x66), (3, 0x77)] {
        stream.run(tree, Fill::Literal, 1).bits(byte, 8);
    }
    stream.run(4, Fill::Literal, 5).bits(0x88, 8);
    let rom = stream.encipher(0, 5);
    let mut chip = Sega315_5881::new(KEY);
    chip.begin(0, 5);
    for word in [0x1122, 0x3344, 0x5566, 0x7788, 0x8888, 0x8888] {
        assert_eq!(read(&mut chip, |at| rom[at as usize]), word);
    }
}

#[test]
fn runs_repeat_a_byte_or_copy_the_line_above_with_its_neighbours() {
    let mut stream = Writer::default();
    // Three lines of eight: 0..3 then 9 repeated, shifted left, shifted right.
    stream.header(true, 8, 3);
    for (tree, byte) in [(0, 0), (2, 1), (3, 2)] {
        stream.run(tree, Fill::Literal, 1).bits(byte, 8);
    }
    stream.run(4, Fill::Literal, 5).bits(9, 8);
    stream.run(0, Fill::Right, 8);
    stream.run(0, Fill::Literal, 1).bits(7, 8);
    stream.run(2, Fill::Left, 7);
    // The line above is still there after a plain block.
    stream.header(false, 2, 1).bits(0x5566, 16);
    stream.header(true, 8, 1).run(0, Fill::Above, 8);
    let rom = stream.encipher(0, 9);
    let mut chip = Sega315_5881::new(KEY);
    chip.begin(0, 9);
    let fetch = |at: u32| rom[at as usize];
    assert_eq!(read_bytes(&mut chip, fetch, 8), [0, 1, 2, 9, 9, 9, 9, 9]);
    assert_eq!(read_bytes(&mut chip, fetch, 8), [1, 2, 9, 9, 9, 9, 9, 0]);
    let last = [7, 1, 2, 9, 9, 9, 9, 9];
    assert_eq!(read_bytes(&mut chip, fetch, 8), last);
    assert_eq!(read_bytes(&mut chip, fetch, 2), [0x55, 0x66]);
    assert_eq!(read_bytes(&mut chip, fetch, 8), last);
    assert_eq!(chip.state().source() as usize, rom.len() - 1);
}

/// A second chip with the state of `chip`, through its savestate image.
fn restored(chip: &Sega315_5881) -> Sega315_5881 {
    let mut image = Image(Vec::new());
    chip.state().put(&mut image);
    let mut state = State::reset();
    state.get(&mut image.0.as_slice()).unwrap();
    Sega315_5881::validate(&state, &()).unwrap();
    let mut other = Sega315_5881::new(KEY);
    other.load_scalars(&state);
    other
}

#[test]
fn a_state_in_the_middle_of_a_run_continues() {
    let mut stream = Writer::default();
    stream.header(true, 8, 2);
    stream.run(0, Fill::Literal, 8).bits(3, 8);
    stream.run(0, Fill::Above, 8);
    let rom = stream.encipher(0, 1);
    let fetch = |at: u32| rom[at as usize];
    let mut chip = Sega315_5881::new(KEY);
    chip.begin(0, 1);
    for (before, left) in [(2, 6), (8, 6)] {
        assert_eq!(read_bytes(&mut chip, fetch, before), [3; 8][..before]);
        assert_eq!((chip.state().stage, chip.state().run), (Stage::Run, left));
        assert_eq!(read_bytes(&mut restored(&chip), fetch, 6), [3; 6]);
    }
}

#[test]
fn a_saved_position_continues_and_an_impossible_one_is_refused() {
    let mut chip = Sega315_5881::new(KEY);
    chip.begin(0x8000, 0x077d);
    for _ in 0..50 {
        let mut other = restored(&chip);
        for _ in 0..7 {
            let word = pattern(chip.state().source());
            assert_eq!(chip.clock(word), other.clock(word));
        }
        assert_eq!(chip.state(), other.state());
    }

    let good = *chip.state();
    let bad = [
        State {
            remaining: 0,
            ..good
        },
        State {
            column: good.width,
            ..good
        },
        State {
            stage: Stage::Header,
            ..good
        },
        State {
            count: 0,
            bits: 1,
            ..good
        },
    ];
    for state in bad {
        assert!(Sega315_5881::validate(&state, &()).is_err());
    }
}

#[test]
fn power_on_clears_the_line_above_and_a_new_stream_does_not() {
    let mut stream = Writer::default();
    stream
        .header(true, 8, 1)
        .run(0, Fill::Literal, 8)
        .bits(3, 8);
    let second = u32::try_from(stream.0.len().div_ceil(16)).unwrap();
    stream.header(true, 8, 1).run(0, Fill::Above, 8);
    let rom = stream.encipher(0, 1);
    let fetch = |at: u32| rom.get(at as usize).copied().unwrap_or_default();
    let mut chip = Sega315_5881::new(KEY);
    chip.begin(0, 1);
    assert_eq!(read_bytes(&mut chip, fetch, 8), [3; 8]);
    chip.begin(second, 1);
    assert_eq!(read_bytes(&mut chip, fetch, 8), [3; 8]);
    chip.power_on();
    assert_eq!(chip.state().lines, [[0; LINE]; 2]);
    chip.begin(second, 1);
    assert_eq!(read_bytes(&mut chip, fetch, 8), [0; 8]);
}
