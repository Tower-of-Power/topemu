// SPDX-License-Identifier: MPL-2.0
//! Registers and block arithmetic against the document the crate header
//! cites.

use top_mdec::{
    BLOCK_CLOCKS, Command, Depth, END_OF_BLOCK, Mdec, SCALE_STANDARD, STATUS_RESET, Snapshot,
    ZAGZIG, ZIGZAG, inverse_transform,
};
use top_state::{Pod, Put};

/// Remaining-words field with no parameter left.
const NONE_LEFT: u32 = 0xffff;

#[test]
fn command_words() {
    assert_eq!(
        Command::decode(0x3c00_1234),
        Command::Decode {
            depth: Depth::Colour15,
            signed: true,
            bit15: false,
            words: 0x1234
        }
    );
    let depths = [Depth::Mono4, Depth::Mono8, Depth::Colour24, Depth::Colour15];
    for (bits, depth) in (0u32..).zip(depths) {
        assert_eq!(Depth::from_bits(bits), depth);
        assert_eq!(depth.is_colour(), bits >= 2);
    }
    assert_eq!(
        Command::decode(0x4000_0001),
        Command::SetQuant { colour: true }
    );
    assert_eq!(Command::decode(0x6000_0000), Command::SetScale);
    for number in [0u32, 4, 5, 6, 7] {
        let word = (number << 29) | 0x55;
        assert_eq!(Command::decode(word), Command::None { low: 0x55 });
    }
}

#[test]
fn status_after_reset_and_commands() {
    let mut mdec = Mdec::new();
    assert_eq!(mdec.read_status(), STATUS_RESET);
    // Bits 28..25 are copied; the count is not reduced by one.
    mdec.write_data(0x1e00_0042);
    assert_eq!(mdec.read_status(), 0x8784_0042);
    // A decode command stores its count minus one and is busy until the
    // last word.
    mdec.write_data(0x3000_0002);
    assert_eq!(mdec.read_status(), 0xa404_0001);
    mdec.write_data(0);
    assert_eq!(mdec.read_status() & 0x2000_ffff, 0x2000_0000);
    mdec.write_data(0);
    assert_eq!(mdec.read_status() & 0x2000_ffff, NONE_LEFT);
    // A reset aborts an open command.
    mdec.write_data(0x3800_0010);
    mdec.write_control(0x8000_0000);
    assert_eq!(mdec.read_status(), STATUS_RESET);
    mdec.write_control(0x4000_0000);
    // The data-in request needs an open command.
    assert_eq!(mdec.read_status(), STATUS_RESET);
    mdec.write_data(0x3800_0010);
    assert_ne!(mdec.read_status() & (1 << 28), 0);
    assert!(mdec.input_request());
}

#[test]
fn table_loads() {
    let mut mdec = Mdec::new();
    let word = |first: u8| u32::from_le_bytes([first, first + 1, first + 2, first + 3]);
    mdec.write_data(0x4000_0001);
    for index in 0..32 {
        assert_ne!(mdec.read_status() & (1 << 29), 0);
        mdec.write_data(word(index * 4));
    }
    assert_eq!(mdec.read_status() & (1 << 29), 0);
    let expected: Vec<u8> = (0..128).collect();
    assert_eq!(mdec.luma_table()[..], expected[..64]);
    assert_eq!(mdec.chroma_table()[..], expected[64..]);
    // Luma alone leaves the chroma table.
    mdec.write_data(0x4000_0000);
    for _ in 0..16 {
        mdec.write_data(0x0101_0101);
    }
    assert_eq!(mdec.read_status() & (1 << 29), 0);
    assert_eq!(mdec.luma_table(), &[1; 64]);
    assert_eq!(mdec.chroma_table()[..], expected[64..]);

    mdec.write_data(0x6000_0000);
    for pair in SCALE_STANDARD.chunks(2) {
        let [a, b] = pair[0].to_le_bytes();
        let [c, d] = pair[1].to_le_bytes();
        mdec.write_data(u32::from_le_bytes([a, b, c, d]));
    }
    assert_eq!(mdec.read_status() & (1 << 29), 0);
    assert_eq!(mdec.scale_table(), &SCALE_STANDARD);
}

#[test]
fn zigzag_tables() {
    for raster in 0..64u8 {
        assert_eq!(ZAGZIG[usize::from(ZIGZAG[usize::from(raster)])], raster);
    }
    // The scan starts right, then down the diagonal.
    assert_eq!(ZAGZIG[..6], [0, 1, 8, 16, 9, 2]);
}

/// The document builds the scale table from cosines: row `u`, column `x`
/// is `cos((2x + 1) * u * pi / 16) * 0x8000`, and row 0 is that value for
/// 45 degrees.
#[test]
fn scale_table_follows_the_cosines() {
    for (index, &value) in SCALE_STANDARD.iter().enumerate() {
        let (row, column) = (index / 8, index % 8);
        let angle = f64::from(u8::try_from((2 * column + 1) * row).expect("small"));
        let mut factor = (angle * std::f64::consts::PI / 16.0).cos();
        if row == 0 {
            factor = std::f64::consts::FRAC_1_SQRT_2;
        }
        let expected = factor * 32_768.0;
        assert!((expected - f64::from(value)).abs() < 1.5, "{index}");
    }
}

/// A stream word: skip count or scale, and a signed value.
fn word(high: u16, value: i16) -> u16 {
    (high << 10) | (u16::from_ne_bytes(value.to_ne_bytes()) & 0x3ff)
}

#[test]
fn transform_of_simple_blocks() {
    let mut block = [0i16; 64];
    assert_eq!(inverse_transform(&block, &SCALE_STANDARD), [0; 64]);
    // A DC term is spread evenly, one eighth of its value.
    block[0] = 800 * 16;
    assert_eq!(inverse_transform(&block, &SCALE_STANDARD), [100; 64]);
    // Coefficient 1 varies along a row, odd around the middle.
    block[0] = 0;
    block[1] = 400 * 16;
    let out = inverse_transform(&block, &SCALE_STANDARD);
    for row in out.chunks(8) {
        assert_eq!(row, &out[..8], "equal rows");
        assert!(row.windows(2).all(|pair| pair[0] > pair[1]));
        assert!((0..4).all(|x| (row[x] + row[7 - x]).abs() <= 1));
    }
}

/// A decoder with the standard scale table and flat quantisation.
fn ready() -> Mdec {
    let mut mdec = Mdec::new();
    mdec.write_data(0x4000_0001);
    for _ in 0..32 {
        mdec.write_data(0x0202_0202);
    }
    mdec.write_data(0x6000_0000);
    for pair in SCALE_STANDARD.chunks(2) {
        let [a, b] = pair[0].to_le_bytes();
        let [c, d] = pair[1].to_le_bytes();
        mdec.write_data(u32::from_le_bytes([a, b, c, d]));
    }
    mdec
}

/// A block of one DC value and the end word, as one input word.
fn flat(value: i16) -> u32 {
    u32::from(word(1, value)) | (u32::from(END_OF_BLOCK) << 16)
}

const EMPTY: u32 = 1 << 31;
const BUSY: u32 = 1 << 29;

#[test]
fn monochrome_blocks_take_time() {
    let mut mdec = ready();
    // Two blocks at 8 bits, unsigned, and a word of padding.
    mdec.write_data(0x2800_0003);
    mdec.write_data(flat(100));
    assert_eq!(mdec.wait(), Some(BLOCK_CLOCKS));
    // Words wait in the input queue while the block is in work.
    mdec.write_data(flat(-100));
    mdec.write_data(u32::from(END_OF_BLOCK) * 0x1_0001);
    assert_eq!(mdec.read_status() & 0xffff, 1);
    mdec.step(BLOCK_CLOCKS - 1);
    assert_ne!(mdec.read_status() & EMPTY, 0);
    mdec.step(1);
    assert_eq!(mdec.read_status() & EMPTY, 0);
    // Monochrome shows block 4.
    assert_eq!((mdec.read_status() >> 16) & 7, 4);
    mdec.step(BLOCK_CLOCKS);
    assert_eq!(mdec.read_status() & (BUSY | 0xffff), NONE_LEFT);
    // 100 times 2, one eighth of it, is 25.
    let words: Vec<u32> = (0..32).map(|_| mdec.read_data()).collect();
    assert_eq!(words[..16], [0x9999_9999; 16]);
    assert_eq!(words[16..], [0x6767_6767; 16]);
    assert_ne!(mdec.read_status() & EMPTY, 0);
    assert_eq!(mdec.read_data(), 0);
}

#[test]
fn a_block_ends_by_count_and_skips_padding() {
    let mut mdec = ready();
    mdec.write_data(0x2800_0011);
    mdec.write_data(u32::from(END_OF_BLOCK) | (u32::from(word(1, 0)) << 16));
    for _ in 0..15 {
        mdec.write_data(u32::from(word(1, 0)) * 0x1_0001);
    }
    // 1 + 30 * 2 positions: one value short.
    assert_eq!(mdec.wait(), None);
    mdec.write_data(u32::from(word(1, 0)) * 0x1_0001);
    assert_eq!(mdec.wait(), Some(BLOCK_CLOCKS));
}

#[test]
fn colour_macroblock_through_both_requests() {
    let mut mdec = ready();
    mdec.write_control(0x6000_0000);
    // 15 bits with the top bit set.
    mdec.write_data(0x3a00_0006);
    assert!(mdec.input_request());
    for value in [0, 0, 0, 100, -100, 0] {
        mdec.write_data(flat(value));
    }
    assert_eq!((mdec.read_status() >> 16) & 7, 5);
    assert!(!mdec.output_request());
    mdec.step(3 * BLOCK_CLOCKS);
    assert!(mdec.output_request());
    assert_eq!((mdec.read_status() >> 27) & 1, 1);
    // The second luma block waits for room.
    mdec.step(10 * BLOCK_CLOCKS);
    let mut picture = [0u32; 128];
    for block in 0..4 {
        assert!(mdec.output_request(), "block {block}");
        for word in 0..32 {
            let (value, offset) = mdec.dma_read();
            let place = block * 32 + word + offset;
            picture[usize::try_from(place).unwrap()] = value;
        }
        mdec.step(BLOCK_CLOCKS);
    }
    assert_eq!(mdec.read_status() & BUSY, 0);
    // Rows of 16 pixels: grey, then 25 above it; below, 25 less and grey.
    let grey = 0xc210_c210;
    let [bright, dark] = [19u32, 13].map(|level| (0x8000 | (level * 0x421)) * 0x1_0001);
    for (index, row) in picture.chunks(8).enumerate() {
        let (left, right) = if index < 8 {
            (grey, bright)
        } else {
            (dark, grey)
        };
        assert_eq!(row[..4], [left; 4], "row {index}");
        assert_eq!(row[4..], [right; 4], "row {index}");
    }
}

#[test]
fn a_new_command_and_a_reset_drop_the_output() {
    let mut mdec = ready();
    mdec.write_data(0x2800_0001);
    mdec.write_data(flat(100));
    mdec.step(BLOCK_CLOCKS);
    assert_eq!(mdec.read_status() & EMPTY, 0);
    mdec.write_data(0x2800_0001);
    assert_ne!(mdec.read_status() & EMPTY, 0);
    mdec.write_data(flat(100));
    mdec.write_control(1 << 31);
    assert_eq!(mdec.read_status(), STATUS_RESET);
    assert_eq!(mdec.wait(), None);
    assert_eq!(mdec.scale_table(), &SCALE_STANDARD);
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn state_round_trip() {
    let mut mdec = ready();
    mdec.write_data(0x2800_0002);
    mdec.write_data(flat(100));
    mdec.write_data(flat(50));
    mdec.step(BLOCK_CLOCKS + 5);
    let mut bytes = Bytes(Vec::new());
    mdec.snapshot().put(&mut bytes);
    let mut snapshot = Snapshot::default();
    let mut reader = bytes.0.as_slice();
    snapshot.get(&mut reader).expect("same layout");
    assert!(reader.is_empty());
    let mut copy = Mdec::new();
    copy.restore(snapshot).expect("valid state");
    assert_eq!(copy, mdec);
    bytes.0[0] ^= 0x80;
    snapshot.get(&mut bytes.0.as_slice()).expect("same layout");
    assert!(copy.restore(snapshot).is_err());
}
