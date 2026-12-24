// SPDX-License-Identifier: MPL-2.0
//! Tests against the streams and samples of `tools/mpeg_layer3_vectors.py`.

extern crate std;

use std::vec::Vec;

use top_state::{Pod, Put};

use super::codes::{FACTOR_BITS, LONG, LOW_COUNTS, PAIR_TABLES, PAIRS, QUADS, SHORT};
use super::vectors::VECTORS;
use super::{FrameInfo, Header, Layer3, MAX_FRAME_BYTES, RESERVOIR, Step};
use crate::Samples;
use crate::tests::{Bytes, Decoder, decode, hash};
use crate::vectors::Vector;

impl Decoder for Layer3 {
    type Info = FrameInfo;
    fn push(&mut self, data: &[u8]) -> usize {
        self.push(data)
    }
    fn step(&mut self, out: &mut Samples) -> Step {
        self.step(out)
    }
    fn is_valid(&self) -> bool {
        self.is_valid()
    }
    fn samples(info: &FrameInfo) -> usize {
        info.samples
    }
}

fn vector(name: &str) -> &'static Vector {
    VECTORS
        .iter()
        .find(|vector| vector.name == name)
        .expect("a vector of this name")
}

#[test]
fn vectors_decode_exactly() {
    for vector in VECTORS {
        let decoded = decode(&mut Layer3::default(), vector.stream, usize::MAX);
        assert_eq!(decoded.samples.len(), vector.samples, "{}", vector.name);
        assert!(!decoded.frames.iter().any(|frame| frame.damaged));
        assert_eq!(hash(&decoded.samples), vector.hash, "{}", vector.name);
        assert_eq!(decoded.skipped, 0);
    }
}

#[test]
fn the_split_of_the_input_does_not_matter() {
    for name in ["long", "low_both_joint"] {
        let vector = vector(name);
        for piece in [1, 7, 100] {
            let decoded = decode(&mut Layer3::default(), vector.stream, piece);
            assert_eq!(hash(&decoded.samples), vector.hash, "{name} {piece}");
        }
    }
}

#[test]
fn a_saved_state_continues() {
    let vector = vector("mixed");
    let (head, tail) = vector.stream.split_at(700);
    let mut first = Layer3::COLD;
    let mut samples = decode(&mut first, head, 64).samples;
    let mut saved = Bytes(Vec::new());
    first.put(&mut saved);
    let mut second = Layer3::COLD;
    second.get(&mut &saved.0[..]).expect("a whole state");
    samples.extend(decode(&mut second, tail, 64).samples);
    assert_eq!(hash(&samples), vector.hash);
}

#[test]
fn header_fields() {
    let header = Header::parse(0xfffb_9264).expect("an MPEG-1 header");
    assert!(!header.protected && header.padding);
    assert_eq!((header.kbit, header.sample_hz), (128, 44_100));
    assert_eq!((header.channels, header.samples()), (2, 1152));
    assert!(header.mid_side && !header.intensity);
    // 144 * 128 000 / 44 100 = 417.9, and the padding byte.
    assert_eq!(header.frame_bytes(), 418);

    let low = Header::parse(0xfff2_88d0).expect("an MPEG-2 header");
    assert!(low.protected && !low.padding);
    assert_eq!((low.kbit, low.sample_hz), (64, 16_000));
    assert_eq!((low.channels, low.samples()), (1, 576));
    // The extension counts for joint stereo only.
    assert!(!low.mid_side && !low.intensity);
    assert_eq!(low.frame_bytes(), 288);
}

#[test]
fn refused_headers() {
    for (word, what) in [
        (0xfffb_0000, "free format"),
        (0xfffb_f000, "forbidden bit rate"),
        (0xfffb_9c00, "reserved sampling rate"),
        (0xfffd_9000, "layer II"),
        (0xfff9_9000, "reserved layer"),
        (0xffe3_9000, "rates below 16 kHz"),
        (0xffdb_9000, "broken sync"),
    ] {
        assert_eq!(Header::parse(word), None, "{what}");
    }
}

#[test]
fn no_frame_exceeds_the_buffer() {
    let longest = (0..=0xffff_u32)
        .flat_map(|low| [0xfffb_0000 | low, 0xfff3_0000 | low])
        .filter_map(Header::parse)
        .map(Header::frame_bytes)
        .max();
    assert_eq!(longest, Some(MAX_FRAME_BYTES));
}

#[test]
fn junk_is_passed_over() {
    let vector = vector("low_stereo");
    // The junk holds a lone header, which nothing confirms.
    let mut stream = Vec::from([0x00, 0xff, 0xff, 0x12, 0xff, 0xfb, 0x90, 0x00, 0x55]);
    let junk = stream.len();
    stream.extend_from_slice(vector.stream);
    for piece in [1, 5000] {
        let decoded = decode(&mut Layer3::default(), &stream, piece);
        assert_eq!(decoded.skipped, junk);
        assert_eq!(hash(&decoded.samples), vector.hash);
        assert_eq!(decoded.frames[0].stream_offset, junk as u64);
    }
}

#[test]
fn a_wrong_check_code_gives_silence_and_keeps_the_time() {
    let vector = vector("sum_and_difference");
    let mut stream = Vec::from(vector.stream);
    // A bit of the side information that has no meaning.
    stream[7] ^= 0x20;
    let decoded = decode(&mut Layer3::default(), &stream, 512);
    let damaged: Vec<bool> = decoded.frames.iter().map(|frame| frame.damaged).collect();
    assert_eq!(damaged, [true, false, false]);
    assert_eq!(decoded.samples.len(), vector.samples);
    assert!(decoded.samples[..1152].iter().all(|pair| *pair == [0; 2]));
    // The main data of the first frame are still there for the second.
    let whole = decode(&mut Layer3::default(), vector.stream, 512).samples;
    // What the filters keep is gone one granule and one window later.
    let settled = 1152 + 576 + 512;
    assert_eq!(decoded.samples[settled..], whole[settled..]);
}

/// A decoder that starts in the middle does not have the main data of the first frame.
#[test]
fn a_late_start_gives_silence_first() {
    let vector = vector("long");
    let first = Header::parse(0xfffb_9200).expect("valid").frame_bytes();
    let decoded = decode(&mut Layer3::default(), &vector.stream[first..], 512);
    assert!(decoded.frames[0].damaged);
    assert!(decoded.samples[..1152].iter().all(|pair| *pair == [0; 2]));
}

/// Any bytes after a header must decode or be reported, never panic.
#[test]
fn noise_never_panics() {
    let mut x = 1_u32;
    for header in [
        0xfffb_9000_u32,
        0xfffb_e870,
        0xfffb_54c0,
        0xfff3_8070,
        0xfff3_48c0,
    ] {
        let length = Header::parse(header).expect("valid").frame_bytes();
        let mut stream = Vec::new();
        for frame in 0..24 {
            stream.extend(header.to_be_bytes());
            for at in 4..length {
                x = x.wrapping_mul(0x41c6_4e6d).wrapping_add(0x3039);
                let noise = x.to_be_bytes()[1];
                // Half of the frames have short parts, so that more of them get decoded.
                let small = frame % 2 == 0 && at < 36 && at % 7 == 0;
                stream.push(if small { noise & 1 } else { noise });
            }
        }
        let decoded = decode(&mut Layer3::default(), &stream, 5000);
        assert_eq!(decoded.frames.len(), 24);
    }
}

/// All zeros are a legal frame with nothing in it.
#[test]
fn an_empty_frame_is_silent_and_whole() {
    let mut stream = Vec::new();
    for _ in 0..3 {
        stream.extend(0xfffb_9000_u32.to_be_bytes());
        stream.extend([0; 413]);
    }
    let decoded = decode(&mut Layer3::default(), &stream, 5000);
    assert_eq!(decoded.samples.len(), 3 * 1152);
    assert!(!decoded.frames.iter().any(|frame| frame.damaged));
    assert!(decoded.samples.iter().all(|pair| *pair == [0; 2]));
}

#[test]
fn restored_values_are_checked() {
    assert!(Layer3::default().is_valid());
    let mut audio = Layer3::COLD;
    audio.input.fill = 4097;
    assert!(!audio.is_valid());
    audio = Layer3::COLD;
    audio.input.key = 0xfffc_0000;
    assert!(!audio.is_valid());
    audio = Layer3::COLD;
    audio.reservoir.held = u32::try_from(RESERVOIR).expect("small") + 1;
    assert!(!audio.is_valid());
    audio = Layer3::COLD;
    audio.overlap[1][575] = i32::MIN;
    assert!(!audio.is_valid());
    audio = Layer3::COLD;
    audio.synthesis.newest = 1;
    assert!(!audio.is_valid());
}

/// The words of each table fill all sequences of bits without a gap, so that the last word not
/// above the coming bits is the one that they start with.
#[test]
fn code_tables_are_complete() {
    for table in PAIRS.iter().chain(&QUADS) {
        let mut next = 0;
        let mut symbols = Vec::new();
        for entry in *table {
            assert_eq!(entry >> 13, next);
            next += 1 << (19 - (entry >> 8 & 31));
            symbols.push(entry & 0xff);
        }
        assert_eq!(next, 1 << 19);
        // Every pair, or group, up to the largest value once.
        symbols.sort_unstable();
        symbols.dedup();
        assert_eq!(symbols.len(), table.len());
        let side = symbols.iter().map(|symbol| symbol & 15).max().unwrap_or(0) + 1;
        let size = u32::try_from(symbols.len()).expect("small");
        assert!(size == 16 || size == side * side);
    }
    assert!(PAIR_TABLES.iter().all(|&(table, _)| table <= PAIRS.len()));
}

#[test]
fn band_tables_cover_the_spectrum() {
    let sum = |widths: &[u8]| {
        widths
            .iter()
            .map(|&width| usize::from(width))
            .sum::<usize>()
    };
    for (rate, (long, short)) in LONG.iter().zip(&SHORT).enumerate() {
        assert_eq!((sum(long), 3 * sum(short)), (576, 576));
        // The long part of a mixed block.
        let part = if rate < 3 { 8 } else { 6 };
        assert_eq!((sum(&long[..part]), 3 * sum(&short[..3])), (36, 36));
    }
    for row in LOW_COUNTS {
        assert_eq!(row.map(|counts| sum(&counts)), [21, 36, 33]);
    }
    assert!(FACTOR_BITS.iter().flatten().all(|&width| width <= 4));
}
