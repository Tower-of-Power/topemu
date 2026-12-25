// SPDX-License-Identifier: MPL-2.0
//! Expected values are worked out by hand from the procedure of \[1] §6.2 (crate header),
//! apart from the worked example that \[1] prints.

use super::{BlockError, Decoder, MAX_INDEX, STEPS, decode_block, samples_per_channel};

fn decoder(sample: i16, index: u8) -> Decoder {
    Decoder::new(sample, index).expect("valid index")
}

// [1] page 32: code 3 from sample 0x8700 and step 73 gives 0x873F and step 66.
#[test]
fn the_worked_example_of_the_specification() {
    let mut d = decoder(0x8700_u16.cast_signed(), 24);
    assert_eq!(STEPS[24], 73);
    assert_eq!(d.decode(3), 0x873F_u16.cast_signed());
    assert_eq!(d.index(), 23);
    assert_eq!(STEPS[23], 66);
}

// Step 7 shifts to 7, 3, 1 and 0, so each bit's own truncation shows.
#[test]
fn every_code_from_the_initial_state() {
    let magnitudes = [0, 1, 3, 4, 7, 8, 10, 11];
    let indices = [0, 0, 0, 0, 2, 4, 6, 8];
    for code in 0..8_u8 {
        let n = usize::from(code);
        let mut up = Decoder::default();
        assert_eq!(up.decode(code), magnitudes[n]);
        assert_eq!(up.index(), indices[n]);
        let mut down = Decoder::default();
        assert_eq!(down.decode(code | 8), -magnitudes[n]);
        assert_eq!(down.index(), indices[n]);
    }
}

#[test]
fn sample_and_index_saturate() {
    let mut d = decoder(32_000, MAX_INDEX);
    assert_eq!(d.decode(7), i16::MAX);
    assert_eq!(d.index(), MAX_INDEX);
    // Two full steps down: 32767 - (32767 + 16383 + 8191 + 4095) = -28669, then the limit.
    assert_eq!(d.decode(15), -28_669);
    assert_eq!(d.decode(15), i16::MIN);
    assert_eq!(Decoder::new(0, MAX_INDEX + 1), None);
}

#[test]
fn block_sizes() {
    assert_eq!(samples_per_channel(4, 1), Some(1));
    assert_eq!(samples_per_channel(256, 1), Some(505));
    assert_eq!(samples_per_channel(512, 2), Some(505));
    for (bytes, channels) in [(0, 1), (6, 1), (12, 2), (4, 2), (8, 0), (4, usize::MAX)] {
        assert_eq!(samples_per_channel(bytes, channels), None);
    }
}

// Low nibble first: codes 7 then 0 give 11, then 11 + (16 >> 3).
#[test]
fn a_mono_block_starts_with_its_header_sample() {
    let mut out = [99; 10];
    let block = [0, 0, 0, 0xFF, 0x07, 0, 0, 0];
    assert_eq!(decode_block(&block, 1, &mut out), Ok(9));
    assert_eq!(out[..3], [0, 11, 13]);
    // Past the block the output is left alone.
    assert_eq!(out[9], 99);
}

#[test]
fn stereo_words_take_turns_and_blocks_restart_the_decoder() {
    let left = [0x10, 0x27, 24, 0];
    let right = [0xF0, 0xD8, 40, 0];
    let (l, r) = ([0x31, 0x75, 0xA8, 0xFF], [0x9C, 0x02, 0x44, 0xE1]);
    let (l2, r2) = ([1, 2, 3, 4], [5, 6, 7, 8]);
    let stereo = [left, right, l, r, l2, r2];
    let mut both = [0; 34];
    assert_eq!(decode_block(stereo.as_flattened(), 2, &mut both), Ok(17));
    for (channel, words) in [[left, l, l2], [right, r, r2]].into_iter().enumerate() {
        let mut one = [0; 17];
        assert_eq!(decode_block(words.as_flattened(), 1, &mut one), Ok(17));
        for (i, sample) in one.into_iter().enumerate() {
            assert_eq!(
                both[i * 2 + channel],
                sample,
                "channel {channel}, sample {i}"
            );
        }
    }
    assert_eq!(both[..2], [10_000, -10_000]);
}

#[test]
fn bad_blocks_are_refused() {
    let mut out = [0; 9];
    assert_eq!(decode_block(&[0; 6], 1, &mut out), Err(BlockError::Size));
    assert_eq!(decode_block(&[0; 8], 0, &mut out), Err(BlockError::Size));
    assert_eq!(
        decode_block(&[0, 0, MAX_INDEX + 1, 0], 1, &mut out),
        Err(BlockError::Index)
    );
    assert_eq!(
        decode_block(&[0; 8], 1, &mut out[..8]),
        Err(BlockError::Output)
    );
}
