// SPDX-License-Identifier: MPL-2.0
//! Blocks worked out by hand from the formulas of the module header.

use super::{Format, decode_block};

/// A colour block from its two colour words and its indices.
fn color_block(first: u16, second: u16, indices: u32) -> [u8; 8] {
    let word = u64::from(indices) << 32 | u64::from(second) << 16 | u64::from(first);
    word.to_le_bytes()
}

/// Indices 0, 1, 2, 3 in the first row, then 3 everywhere.
const ROW: u32 = 0xFFFF_FFE4;

#[test]
fn interpolated_colours() {
    // First colour (8, 16, 31) in 5:5:5 widens to (66, 132, 255); the second, (31, 0, 5) in
    // 5:6:5, to (255, 0, 41).
    let block = color_block(8 << 10 | 16 << 5 | 31, 31 << 11 | 5, ROW);
    let texels = decode_block(Format::Rgb, &block).unwrap();
    assert_eq!(texels[0], [66, 132, 255, 255]);
    // (330 + 765) / 8, 660 / 8, (1275 + 123) / 8.
    assert_eq!(texels[1], [136, 82, 174, 255]);
    // (198 + 1275) / 8, 396 / 8, (765 + 205) / 8.
    assert_eq!(texels[2], [184, 49, 121, 255]);
    assert_eq!(texels[3..], [[255, 0, 41, 255]; 13]);
}

#[test]
fn subtracted_colours_stop_at_zero() {
    // The same colours with the mode bit: 66 - 63, 132 - 0, 255 - 10.
    let block = color_block(0x8000 | 8 << 10 | 16 << 5 | 31, 31 << 11 | 5, ROW);
    let texels = decode_block(Format::Rgb, &block).unwrap();
    assert_eq!(texels[0], [0, 0, 0, 255]);
    assert_eq!(texels[1], [3, 132, 245, 255]);
    assert_eq!(texels[2], [66, 132, 255, 255]);
    assert_eq!(texels[3], [255, 0, 41, 255]);
    // Black minus white.
    let block = color_block(0x8000, 0xFFFF, 0x5555_5555);
    assert_eq!(
        decode_block(Format::Rgb, &block).unwrap(),
        [[0, 0, 0, 255]; 16]
    );
}

#[test]
fn indices_run_along_rows() {
    let block = color_block(0, 0xFFFF, 3 << (2 * 6));
    let texels = decode_block(Format::Rgb, &block).unwrap();
    for (i, texel) in texels.into_iter().enumerate() {
        let level = if i == 6 { 255 } else { 0 };
        assert_eq!(texel, [level, level, level, 255], "texel {i}");
    }
}

fn alphas(format: Format, alpha: u64) -> [u8; 16] {
    let block = [alpha.to_le_bytes(), color_block(0, 0, 0)];
    decode_block(format, block.as_flattened())
        .unwrap()
        .map(|texel| texel[3])
}

#[test]
fn explicit_alpha() {
    let expected = core::array::from_fn(|i| u8::try_from(i * 17).unwrap());
    assert_eq!(
        alphas(Format::ExplicitAlpha, 0xFEDC_BA98_7654_3210),
        expected
    );
}

#[test]
fn interpolated_alpha() {
    // Indices 0 to 7, twice.
    let indices = (0..16).fold(0, |bits, i: u64| bits | (i & 7) << (3 * i));
    let expect = |ramp: [u8; 8], alpha| {
        let got = alphas(Format::InterpolatedAlpha, indices << 16 | alpha);
        assert_eq!(got[..8], ramp);
        assert_eq!(got[8..], ramp);
    };
    // First point above the second: sevenths of 200 and 60, rounded with + 3.
    expect([200, 60, 180, 160, 140, 120, 100, 80], 0x3CC8);
    // The other way round: fifths, then 0 and 255.
    expect([60, 200, 88, 116, 144, 172, 0, 255], 0xC83C);
    // Equal points use the second form.
    expect([9, 9, 9, 9, 9, 9, 0, 255], 9 << 8 | 9);
}

#[test]
fn sizes_and_names() {
    for format in [
        Format::Rgb,
        Format::ExplicitAlpha,
        Format::InterpolatedAlpha,
    ] {
        assert_eq!(Format::from_enumerant(format as u32), Some(format));
        assert_eq!(decode_block(format, &[0; 7]), None);
    }
    assert_eq!(decode_block(Format::Rgb, &[0; 16]), None);
    assert_eq!(Format::from_enumerant(0x1908), None);
    assert_eq!(Format::Rgb.image_bytes(5, 4), Some(16));
    assert_eq!(Format::ExplicitAlpha.image_bytes(1, 1), Some(16));
    assert_eq!(
        Format::InterpolatedAlpha.image_bytes(1024, 1024),
        Some(1 << 20)
    );
    assert_eq!(Format::Rgb.image_bytes(usize::MAX, usize::MAX), None);
}
