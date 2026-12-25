// SPDX-License-Identifier: MPL-2.0
//! Typed fields of the state commands, texture memory addressing and the
//! load commands, against reference 2 of the crate header.

#![allow(
    clippy::cast_possible_truncation,
    reason = "expected values are written as fixed-width bit patterns"
)]

use top_rdp::command::{
    BlockLoad, Key, PrimitiveColor, PrimitiveDepth, block_load, convert, key_gb, key_r,
    primitive_color, primitive_depth,
};
use top_rdp::{Attributes, Opcode, TextureSource, Tile, Tmem};

const RGBA: u64 = 0;
const YUV: u64 = 1;

/// Every byte of main memory is a different function of its address.
struct Ram;

fn at(address: u32) -> u8 {
    (address ^ address >> 8).wrapping_mul(13) as u8
}

impl TextureSource for Ram {
    fn read(&mut self, address: u32) -> [u8; 8] {
        std::array::from_fn(|index| at(address + index as u32))
    }
}

/// Attributes with a texture image at `address`, and tile 2.
fn attributes(
    format: u64,
    size: u64,
    width: u64,
    address: u64,
    line: u64,
    word: u64,
) -> Attributes {
    let mut out = Attributes::default();
    let kind = format << 53 | size << 51;
    out.apply(Opcode::SetTextureImage, kind | (width - 1) << 32 | address);
    out.apply(Opcode::SetTile, kind | line << 41 | word << 32 | 2 << 24);
    out
}

/// Word of `LoadTile` or `LoadTlut` for tile 2, in whole texels.
fn area(s: u64, t: u64, last_s: u64, last_t: u64) -> u64 {
    s << 46 | t << 34 | 2 << 24 | last_s << 14 | last_t << 2
}

/// Word of `LoadBlock` for tile 2.
fn block(s: u64, t: u64, last_s: u64, dxt: u64) -> u64 {
    s << 44 | t << 32 | 2 << 24 | last_s << 12 | dxt
}

/// `bytes` bytes of main memory as a big-endian number.
fn source(address: u32, bytes: u32) -> u32 {
    (0..bytes).fold(0, |value, index| {
        value << 8 | u32::from(at(address + index))
    })
}

#[test]
fn state_command_fields() {
    let word = 0x2a12_3456_789a_bcde;
    let green = Key {
        width: 0x123,
        center: 0x78,
        scale: 0x9a,
    };
    let blue = Key {
        width: 0x456,
        center: 0xbc,
        scale: 0xde,
    };
    assert_eq!(key_gb(word), [green, blue]);
    let red = Key {
        width: 0x89a,
        center: 0xbc,
        scale: 0xde,
    };
    assert_eq!(key_r(word), red);
    let depth = PrimitiveDepth {
        z: 0x789a,
        dz: 0xbcde,
    };
    assert_eq!(primitive_depth(word), depth);
    let color = PrimitiveColor {
        min_level: 0x34,
        lod_fraction: 0x56,
        color: [0x78, 0x9a, 0xbc, 0xde],
    };
    assert_eq!(primitive_color(word), color);
    let fields = BlockLoad {
        s: 0x123,
        t: 0x456,
        last_s: 0xabc,
        dxt: 0xcde,
    };
    assert_eq!(block_load(0x3312_3456_02ab_ccde), fields);
    // K0 to K5 fill bits 53..0 without a gap.
    let constants = [0x101, 0x0fe, 0x1ff, 0x000, 0x155, 0x0aa];
    let packed = constants
        .iter()
        .fold(0x2c, |word, constant| word << 9 | constant);
    assert_eq!(convert(packed).map(u64::from), constants);
}

#[test]
fn load_tile_keeps_every_texel_for_each_size() {
    // Seven texels by three rows from (3, 2) of an image 20 texels wide.
    for (size, bytes) in [(1, 1), (2, 2), (3, 4)] {
        let attributes = attributes(RGBA, size, 20, 0x1000, 2, 0x10);
        let mut tmem = Tmem::default();
        attributes.load_tile(&mut tmem, &mut Ram, area(3, 2, 9, 4));
        let tile = attributes.tiles[2];
        for t in 0..3 {
            for s in 0..7 {
                let from = 0x1000 + ((t + 2) * 20 + s + 3) * bytes;
                let expected = source(from, bytes);
                assert_eq!(tmem.texel(&tile, s, t), expected, "size {size} ({s}, {t})");
            }
        }
    }
}

#[test]
fn odd_rows_exchange_the_halves_of_each_word() {
    let attributes = attributes(RGBA, 2, 4, 0, 1, 0);
    let mut tmem = Tmem::default();
    attributes.load_tile(&mut tmem, &mut Ram, area(0, 0, 3, 1));
    for index in 0..8 {
        assert_eq!(tmem.bytes[index], at(index as u32));
        assert_eq!(tmem.bytes[8 + index], at(8 + (index as u32 ^ 4)));
    }
    assert_eq!(tmem.bytes[16..], [0; 0xff0]);
}

#[test]
fn wide_texels_use_both_halves() {
    let color = attributes(RGBA, 3, 4, 0, 1, 0);
    let mut tmem = Tmem::default();
    color.load_tile(&mut tmem, &mut Ram, area(0, 0, 3, 0));
    let expected = |positions: [u32; 8]| positions.map(at);
    assert_eq!(tmem.bytes[..8], expected([0, 1, 4, 5, 8, 9, 12, 13]));
    assert_eq!(
        tmem.bytes[0x800..0x808],
        expected([2, 3, 6, 7, 10, 11, 14, 15])
    );
    let video = attributes(YUV, 2, 8, 0, 1, 0);
    let mut tmem = Tmem::default();
    video.load_tile(&mut tmem, &mut Ram, area(0, 0, 7, 0));
    assert_eq!(tmem.bytes[..8], expected([0, 2, 4, 6, 8, 10, 12, 14]));
    assert_eq!(
        tmem.bytes[0x800..0x808],
        expected([1, 3, 5, 7, 9, 11, 13, 15])
    );
}

#[test]
fn a_partial_word_is_written_whole() {
    let attributes = attributes(RGBA, 2, 16, 0x101, 1, 0);
    let mut tmem = Tmem::default();
    attributes.load_tile(&mut tmem, &mut Ram, area(0, 0, 0, 0));
    for index in 0..8 {
        assert_eq!(tmem.bytes[index], at(0x101 + index as u32));
    }
    assert_eq!(tmem.bytes[8], 0);
    // An empty rectangle loads nothing.
    let mut tmem = Tmem::default();
    attributes.load_tile(&mut tmem, &mut Ram, area(5, 0, 4, 0));
    assert_eq!(tmem, Tmem::default());
}

#[test]
fn the_tile_size_places_the_texels_of_a_read() {
    // A 16-bit image, twelve texels in three reads of four texels each.
    let load = |tile_size: u64| {
        let mut attributes = attributes(RGBA, 2, 16, 0, 4, 0);
        attributes.apply(Opcode::SetTile, tile_size << 51 | 4 << 41 | 2 << 24);
        let mut tmem = Tmem::default();
        attributes.load_tile(&mut tmem, &mut Ram, area(0, 0, 11, 0));
        tmem.bytes
    };
    let read =
        |number: u32| -> [u8; 8] { std::array::from_fn(|byte| at(8 * number + byte as u32)) };
    // Eight texels of 8 bits are a word: the first two reads share one.
    let bytes = load(1);
    assert_eq!(bytes[..8], read(1));
    assert_eq!(bytes[8..16], read(2));
    assert_eq!(bytes[16..], [0; 0xff0]);
    // Four texels of 4 bits are one halfword. The first halfword of the
    // second read goes to its bank in the next word.
    let bytes = load(0);
    assert_eq!(bytes[..8], read(2));
    assert_eq!(bytes[8..10], read(1)[..2]);
    assert_eq!(bytes[10..], [0; 0xff6]);
}

#[test]
fn load_block_finds_the_rows_with_dxt() {
    // Rows of 8, 16 and 24 bytes: dxt is 2048 over the words of a row,
    // rounded up. Rows of 32-bit texels use half the words in each half.
    for (size, bytes, width, words) in [(1, 1, 8, 1), (2, 2, 12, 3), (3, 4, 4, 2)] {
        let line = if size == 3 { words / 2 } else { words };
        // The line of the loading tile would count twice.
        let load = attributes(RGBA, size, 64, 0x2000, 0, 0);
        let mut tmem = Tmem::default();
        let texels = u64::from(width) * 5;
        let dxt = 2048_u64.div_ceil(words);
        load.load_block(&mut tmem, &mut Ram, block(0, 0, texels - 1, dxt));
        let tile = attributes(RGBA, size, 64, 0x2000, line, 0).tiles[2];
        for t in 0..5 {
            for s in 0..width {
                let expected = source(0x2000 + (t * width + s) * bytes, bytes);
                assert_eq!(tmem.texel(&tile, s, t), expected, "size {size} ({s}, {t})");
            }
        }
    }
}

#[test]
fn load_block_limits_and_wrap() {
    let attributes = attributes(RGBA, 2, 64, 0, 0, 0x1ff);
    let mut tmem = Tmem::default();
    // 2049 texels: nothing.
    attributes.load_block(&mut tmem, &mut Ram, block(0, 0, 2048, 0));
    assert_eq!(tmem, Tmem::default());
    // Two words from the last word of texture memory on, from texel (2, 1).
    attributes.load_block(&mut tmem, &mut Ram, block(2, 1, 9, 0));
    for index in 0..8 {
        assert_eq!(tmem.bytes[0xff8 + index], at(132 + index as u32));
        assert_eq!(tmem.bytes[index], at(140 + index as u32));
    }
}

#[test]
fn load_tlut_repeats_each_entry() {
    let mut attributes = attributes(RGBA, 2, 1, 0x300, 0, 0x110);
    // The tile of a palette load has 4-bit texels.
    attributes.apply(Opcode::SetTile, 0x110 << 32 | 2 << 24);
    let mut tmem = Tmem::default();
    attributes.load_tlut(&mut tmem, &mut Ram, area(1, 0, 16, 0));
    for entry in 0..16 {
        for index in 0..8 {
            let from = 0x302 + 2 * entry as u32 + index as u32 % 2;
            assert_eq!(tmem.bytes[0x880 + 8 * entry + index], at(from));
        }
    }
    assert_eq!(tmem.bytes[0x900..], [0; 0x700]);
}

#[test]
fn small_texels_start_with_the_upper_half() {
    let mut tmem = Tmem::default();
    tmem.bytes[..16].copy_from_slice(&[
        0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0x89, 0xab, 0xcd, 0xef, 0x01, 0x23, 0x45,
        0x67,
    ]);
    let tile = Tile {
        descriptor: 1 << 41,
        size: 0,
    };
    for s in 0..16 {
        assert_eq!(tmem.texel(&tile, s, 0), s);
        assert_eq!(tmem.texel(&tile, s, 1), s);
    }
}
