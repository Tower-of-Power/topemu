// SPDX-License-Identifier: MPL-2.0
//! Tests against the streams and samples of `tools/mpeg1_audio_vectors.py`.

extern crate std;

use std::vec::Vec;

use top_state::{Pod, Put};

use crate::bits::Bits;
use crate::frame::{granule, table};
use crate::vectors::{VECTORS, Vector};
use crate::{
    Audio, CODED_BYTES, Emphasis, FrameInfo, Header, Layer, MAX_SAMPLES, Mode, Samples, Step,
};

/// What both decoders of the crate can do.
pub(crate) trait Decoder {
    type Info;
    fn push(&mut self, data: &[u8]) -> usize;
    fn step(&mut self, out: &mut Samples) -> Step<Self::Info>;
    fn is_valid(&self) -> bool;
    fn samples(info: &Self::Info) -> usize;
}

impl Decoder for Audio {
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

/// Everything a stream gives.
pub(crate) struct Decoded<Info> {
    pub(crate) frames: Vec<Info>,
    pub(crate) samples: Vec<[i16; 2]>,
    pub(crate) skipped: usize,
}

/// Decodes a stream that arrives in pieces of `piece` bytes.
pub(crate) fn decode<D: Decoder>(audio: &mut D, stream: &[u8], piece: usize) -> Decoded<D::Info> {
    let mut decoded = Decoded {
        frames: Vec::new(),
        samples: Vec::new(),
        skipped: 0,
    };
    let mut out = [[0; 2]; MAX_SAMPLES];
    for part in stream.chunks(piece) {
        let mut rest = part;
        loop {
            let taken = audio.push(rest);
            rest = &rest[taken..];
            match audio.step(&mut out) {
                Step::NeedInput if rest.is_empty() => break,
                Step::NeedInput => {}
                Step::Frame(info) => {
                    decoded.samples.extend_from_slice(&out[..D::samples(&info)]);
                    decoded.frames.push(info);
                }
                Step::Skipped { bytes, .. } => decoded.skipped += bytes,
            }
            assert!(audio.is_valid());
        }
    }
    decoded
}

pub(crate) fn hash(samples: &[[i16; 2]]) -> u64 {
    samples
        .iter()
        .flatten()
        .flat_map(|sample| sample.to_be_bytes())
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
        })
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
        let decoded = decode(&mut Audio::default(), vector.stream, usize::MAX);
        assert_eq!(decoded.samples.len(), vector.samples, "{}", vector.name);
        assert!(!decoded.frames.iter().any(|frame| frame.damaged));
        assert_eq!(hash(&decoded.samples), vector.hash, "{}", vector.name);
        assert_eq!(decoded.skipped, 0);
    }
}

#[test]
fn the_split_of_the_input_does_not_matter() {
    for vector in VECTORS {
        for piece in [1, 7, 100] {
            let decoded = decode(&mut Audio::default(), vector.stream, piece);
            assert_eq!(
                hash(&decoded.samples),
                vector.hash,
                "{} {piece}",
                vector.name
            );
        }
    }
}

pub(crate) struct Bytes(pub(crate) Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn a_saved_state_continues() {
    let stream = vector("two_table_30_joint").stream;
    let whole = decode(&mut Audio::default(), stream, 64).samples;
    let mut first = Audio::COLD;
    let (head, tail) = stream.split_at(1000);
    let mut samples = decode(&mut first, head, 64).samples;
    let mut saved = Bytes(Vec::new());
    first.put(&mut saved);
    let mut second = Audio::COLD;
    second.get(&mut &saved.0[..]).expect("a whole state");
    samples.extend(decode(&mut second, tail, 64).samples);
    assert_eq!(samples, whole);
}

#[test]
fn header_fields() {
    let header = Header::parse(0xfffd_9244).expect("a layer II header");
    assert_eq!((header.layer, header.protected), (Layer::Two, false));
    assert_eq!((header.kbit, header.sample_hz), (160, 44_100));
    assert_eq!(header.mode, Mode::Joint { bound: 4 });
    assert!(header.padding && header.original);
    assert!(!header.private && !header.copyright);
    assert_eq!(header.emphasis, Emphasis::None);
    // 144 * 160 000 / 44 100 = 522.4, and the padding slot.
    assert_eq!(header.frame_bytes(), 523);
    // Layer I counts slots of four bytes: 12 * 384 000 / 44 100 = 104.4.
    let one = Header::parse(0xffff_c000).expect("a layer I header");
    assert_eq!((one.kbit, one.frame_bytes()), (384, 416));
}

#[test]
fn refused_headers() {
    for (word, what) in [
        (0xfffd_0000, "free format"),
        (0xfffd_f000, "forbidden bit rate"),
        (0xfffd_9c00, "reserved sampling rate"),
        (0xfffb_9000, "layer III"),
        (0xfff9_9000, "reserved layer"),
        (0xfff5_9000, "lower sampling rates"),
        (0xffdd_9000, "broken sync"),
    ] {
        assert_eq!(Header::parse(word), None, "{what}");
    }
}

#[test]
fn no_frame_exceeds_the_buffer() {
    let longest = (0..=0xffff_u32)
        .flat_map(|low| [0xffff_0000 | low, 0xfffd_0000 | low])
        .filter_map(Header::parse)
        .map(Header::frame_bytes)
        .max();
    assert_eq!(longest, Some(crate::header::MAX_FRAME_BYTES));
}

#[test]
fn junk_is_passed_over() {
    let vector = vector("two_table_27_at_44100");
    // The junk holds a lone header, which nothing confirms.
    let mut stream = Vec::from([0x00, 0xff, 0xff, 0x12, 0xff, 0xfd, 0x90, 0x00, 0x55]);
    let junk = stream.len();
    stream.extend_from_slice(vector.stream);
    for piece in [1, 5000] {
        let decoded = decode(&mut Audio::default(), &stream, piece);
        assert_eq!(decoded.skipped, junk);
        assert_eq!(hash(&decoded.samples), vector.hash);
        assert_eq!(decoded.frames[0].stream_offset, junk as u64);
    }
}

#[test]
fn a_wrong_check_code_gives_silence_and_keeps_the_time() {
    let vector = vector("two_table_8_joint");
    let mut stream = Vec::from(vector.stream);
    stream[6] ^= 0x10;
    let decoded = decode(&mut Audio::default(), &stream, 512);
    let damaged: Vec<bool> = decoded.frames.iter().map(|frame| frame.damaged).collect();
    assert_eq!(damaged, [true, false]);
    assert_eq!(decoded.samples.len(), vector.samples);
    assert!(decoded.samples[..1152].iter().all(|pair| *pair == [0; 2]));
    assert!(decoded.samples[1152..].iter().any(|pair| *pair != [0; 2]));
}

/// Any bytes after a header must decode or be reported, never panic.
#[test]
fn noise_never_panics() {
    let mut x = 1_u32;
    for header in [0xfffd_e000_u32, 0xffff_e800, 0xfffd_1ac0, 0xfffd_a440] {
        let length = Header::parse(header).expect("valid").frame_bytes();
        let mut stream = Vec::new();
        for _ in 0..12 {
            stream.extend(header.to_be_bytes());
            for _ in 4..length {
                x = x.wrapping_mul(0x41c6_4e6d).wrapping_add(0x3039);
                stream.push(x.to_be_bytes()[1]);
            }
        }
        let decoded = decode(&mut Audio::default(), &stream, CODED_BYTES + 1);
        assert_eq!(decoded.frames.len(), 12);
    }
}

#[test]
fn restored_values_are_checked() {
    assert!(Audio::default().is_valid());
    let mut audio = Audio::COLD;
    audio.input.fill = 4097;
    assert!(!audio.is_valid());
    audio = Audio::COLD;
    audio.input.key = 0xfffb_0000;
    assert!(!audio.is_valid());
    audio = Audio::COLD;
    audio.synthesis.newest = 1;
    assert!(!audio.is_valid());
}

/// Sub-bands by bit rate per channel, on both sides of every step.
#[test]
fn the_rate_chooses_the_table() {
    // Single channel headers of layer II, bit rate index 1 to 14.
    let per_channel = [
        32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
    ];
    for (index, kbit) in (1_u32..).zip(per_channel) {
        for (rate, low, high) in [(0, 8, 30), (1, 8, 27), (2, 12, 30)] {
            let header = Header::parse(0xfffd_00c0 | index << 12 | rate << 10).expect("valid");
            assert_eq!(header.kbit, kbit);
            let bands = match kbit {
                ..56 => low,
                56..96 => 27,
                _ => high,
            };
            assert_eq!(table(header).last().map(|row| row.0), Some(bands));
        }
    }
    // Stereo halves the rate; 32 kbit/s for two channels is the low table.
    let stereo = |index: u32| Header::parse(0xfffd_0000 | index << 12).expect("valid");
    let bands = [1, 6, 7, 9, 10].map(|index| table(stereo(index)).last().map(|row| row.0));
    assert_eq!(bands, [8, 8, 27, 27, 30].map(Some));
}

#[test]
fn a_shared_code_out_of_range_is_damage() {
    for (levels, width) in [(3_u32, 5_u32), (5, 7), (9, 10)] {
        let all = levels.pow(3);
        for code in [0, 1, all - 1, all, (1 << width) - 1] {
            let bytes = (code << (32 - width)).to_be_bytes();
            let digits = [
                code % levels,
                code / levels % levels,
                code / levels / levels,
            ];
            let expected = (code < all).then_some(digits);
            assert_eq!(granule(&mut Bits::new(&bytes), levels), expected);
        }
    }
}
