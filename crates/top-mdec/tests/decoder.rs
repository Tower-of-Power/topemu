// SPDX-License-Identifier: MPL-2.0
//! Registers and block arithmetic against the document the crate header
//! cites.

use top_mdec::{
    Command, Depth, END_OF_BLOCK, Mdec, SCALE_STANDARD, STATUS_RESET, Snapshot, ZAGZIG, ZIGZAG,
    colour_block, decode_block, inverse_transform, mono_block, pack_colour15, pack_colour24,
    pack_mono4, pack_mono8,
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
    assert_eq!(mdec.read_status(), STATUS_RESET | (1 << 28));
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
fn run_length_blocks() {
    let mut table = [2u8; 64];
    table[3] = 16;
    let input = [
        END_OF_BLOCK,
        word(4, 100),
        // Scan position 1: (-3 * 2 * 4 + 4) / 8 = -2.
        word(0, -3),
        // Two later, position 3: (5 * 16 * 4 + 4) / 8 = 40.
        word(1, 5),
        END_OF_BLOCK,
        word(1, 1),
    ];
    let (block, used) = decode_block(&input, &table).expect("a whole block");
    assert_eq!(used, 5, "the next block is not touched");
    let mut expected = [0i16; 64];
    expected[0] = 200;
    expected[1] = -2;
    expected[16] = 40;
    assert_eq!(block, expected);
    // An unfinished block waits for more data.
    assert_eq!(decode_block(&input[..4], &table), None);
    assert_eq!(decode_block(&[END_OF_BLOCK; 3], &table), None);
}

#[test]
fn run_length_limits_and_scale_zero() {
    let table = [255u8; 64];
    let input = [word(63, 511), word(0, -512), END_OF_BLOCK];
    let (block, _) = decode_block(&input, &table).expect("a whole block");
    assert_eq!(block[..2], [1023, -1024]);
    // Scale zero: doubled values in arrival order.
    let input = [word(0, 100), word(1, -7), END_OF_BLOCK];
    let (block, _) = decode_block(&input, &table).expect("a whole block");
    assert_eq!(block[..4], [200, 0, -14, 0]);
    // A block that fills every position ends without the end word.
    let input: Vec<u16> = core::iter::repeat_n(word(1, 1), 40).collect();
    let (_, used) = decode_block(&input, &table).expect("a whole block");
    assert_eq!(used, 33);
}

#[test]
fn transform_of_simple_blocks() {
    let mut block = [0i16; 64];
    assert_eq!(inverse_transform(&block, &SCALE_STANDARD), [0; 64]);
    // A DC term is spread evenly, one eighth of its value.
    block[0] = 800;
    assert_eq!(inverse_transform(&block, &SCALE_STANDARD), [100; 64]);
    // Coefficient 1 varies along a row, odd around the middle.
    block[0] = 0;
    block[1] = 400;
    let out = inverse_transform(&block, &SCALE_STANDARD);
    for row in out.chunks(8) {
        assert_eq!(row, &out[..8], "equal rows");
        assert!(row.windows(2).all(|pair| pair[0] > pair[1]));
        assert!((0..4).all(|x| (row[x] + row[7 - x]).abs() <= 1));
    }
}

#[test]
fn colours() {
    let zero = [0i16; 64];
    let grey = colour_block(&zero, &zero, &[16; 64], 0, false);
    assert_eq!(grey, [[0x90; 3]; 64]);
    // Red difference 50: +70.1 red, -35.7 green.
    let red = colour_block(&[50; 64], &zero, &zero, 0, true);
    assert_eq!(red[0].map(|c| i8::from_ne_bytes([c])), [70, -35, 0]);
    let blue = colour_block(&zero, &[50; 64], &zero, 0, true);
    assert_eq!(blue[0].map(|c| i8::from_ne_bytes([c])), [0, -17, 88]);
    let bright = colour_block(&zero, &zero, &[900; 64], 0, false);
    assert_eq!(bright[0], [0xff; 3]);
}

#[test]
fn chroma_is_doubled_and_split_in_quadrants() {
    let zero = [0i16; 64];
    let mut blue = [0i16; 64];
    // Chroma column 4, row 0 covers the top left of the second luma block.
    blue[4] = 50;
    let pixels = colour_block(&zero, &blue, &zero, 1, true);
    let lit: Vec<usize> = (0..64).filter(|&i| pixels[i][2] != 0).collect();
    assert_eq!(lit, [0, 1, 8, 9]);
    blue = zero;
    blue[4 * 8 + 3] = 50;
    let pixels = colour_block(&zero, &blue, &zero, 2, true);
    let lit: Vec<usize> = (0..64).filter(|&i| pixels[i][2] != 0).collect();
    assert_eq!(lit, [6, 7, 14, 15]);
}

#[test]
fn monochrome_limits() {
    let mut luma = [0i16; 64];
    luma[..6].copy_from_slice(&[0, 200, -200, 256, 511, -1]);
    // 256 and 511 wrap in the nine-bit field.
    let signed = mono_block(&luma, true);
    assert_eq!(signed[..6], [0, 0x7f, 0x80, 0x80, 0xff, 0xff]);
    let unsigned = mono_block(&luma, false);
    assert_eq!(unsigned[..6], [0x80, 0xff, 0, 0, 0x7f, 0x7f]);
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn state_round_trip() {
    let mut mdec = Mdec::new();
    mdec.write_data(0x4000_0001);
    mdec.write_data(0x0403_0201);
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

#[test]
fn packed_monochrome() {
    let mut pixels = [0u8; 64];
    pixels[..8].copy_from_slice(&[0x1f, 0x2f, 0x3f, 0x4f, 0x5f, 0x6f, 0x7f, 0x8f]);
    pixels[63] = 0xa5;
    let four = pack_mono4(&pixels);
    assert_eq!((four[0], four[7]), (0x8765_4321, 0xa000_0000));
    let eight = pack_mono8(&pixels);
    assert_eq!(eight[..2], [0x4f3f_2f1f, 0x8f7f_6f5f]);
    assert_eq!(eight[15], 0xa500_0000);
}

#[test]
fn packed_colour() {
    let mut pixels = [[0u8; 3]; 64];
    pixels[0] = [0x11, 0x22, 0x33];
    pixels[1] = [0xff, 0x08, 0x07];
    pixels[63] = [0x01, 0x02, 0xf8];
    let deep = pack_colour24(&pixels);
    assert_eq!(deep[..2], [0xff33_2211, 0x0000_0708]);
    assert_eq!(deep[47], 0xf802_0100);
    // 0x11 >> 3 = 2, 0x22 >> 3 = 4, 0x33 >> 3 = 6; the low bits drop.
    let clear = pack_colour15(&pixels, false);
    assert_eq!(clear[0], 0x003f_1882);
    assert_eq!(clear[31], 0x7c00_0000);
    let set = pack_colour15(&pixels, true);
    assert_eq!((set[0], set[1]), (0x803f_9882, 0x8000_8000));
}
