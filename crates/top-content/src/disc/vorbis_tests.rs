// SPDX-License-Identifier: MPL-2.0
//! Authored Ogg Vorbis fixtures. A small bitstream writer builds them here from
//! the Vorbis I specification and RFC 3533; there is no encoder and no recording.
use std::fs;

use sha2::{Digest, Sha256};
use tempfile::TempDir;

use super::audio_tests::{failure, hex, load, raw, sheet};
use super::budget::{self, SCRATCH_CAP, SECTOR_BYTES};
use super::import::{ImportOptions, ResidentDisc, import_cue, import_cue_capped};
use super::{AudioCounts, ErrorKind, TrimRecord};

const FIRST: u8 = 2;
const LAST: u8 = 4;

/// Bits are packed from the least significant end of each byte.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    used: u32,
}

impl Bits {
    fn put(&mut self, value: u32, width: u32) -> &mut Self {
        for bit in 0..width {
            if self.used.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if value >> bit & 1 != 0 {
                *self.bytes.last_mut().unwrap() |= 1 << (self.used % 8);
            }
            self.used += 1;
        }
        self
    }

    /// A Huffman codeword goes out from its most significant bit.
    fn code(&mut self, word: u32, width: u32) {
        for bit in (0..width).rev() {
            self.put(word >> bit & 1, 1);
        }
    }
}

fn header(kind: u8) -> Vec<u8> {
    let mut out = vec![kind];
    out.extend(b"vorbis");
    out
}

/// Block sizes 64 and 256.
fn ident(rate: u32, channels: u8) -> Vec<u8> {
    let mut out = header(1);
    out.extend([0; 4]);
    out.push(channels);
    out.extend(rate.to_le_bytes());
    out.extend([0; 12]);
    out.extend([0x86, 1]);
    out
}

fn comment(vendor: usize) -> Vec<u8> {
    let mut out = header(3);
    out.extend(u32::try_from(vendor).unwrap().to_le_bytes());
    out.extend(vec![b'v'; vendor]);
    out.extend([0, 0, 0, 0, 1]);
    out
}

/// A two-entry classification book, a 16-entry pair book over {-3, -1, 1, 3},
/// one straight-line floor, one residue, one mapping, a short and a long mode.
fn setup(channels: u8, floor_type: u32) -> Vec<u8> {
    let mut bits = Bits::default();
    bits.put(1, 8);
    bits.put(0x56_4342, 24).put(1, 16).put(2, 24);
    bits.put(0, 2).put(0, 5).put(0, 5).put(0, 4);
    bits.put(0x56_4342, 24).put(2, 16).put(16, 24).put(0, 2);
    for _ in 0..16 {
        bits.put(3, 5);
    }
    bits.put(1, 4);
    bits.put(1 << 31 | 788 << 21 | 3, 32);
    bits.put(788 << 21 | 2, 32);
    bits.put(1, 4).put(0, 1);
    for value in 0..4 {
        bits.put(value, 2);
    }
    bits.put(0, 6).put(0, 16);
    bits.put(0, 6).put(floor_type, 16);
    bits.put(0, 5).put(1, 2).put(7, 4);
    bits.put(0, 6).put(1, 16);
    bits.put(0, 24).put(128, 24).put(15, 24).put(1, 6).put(0, 8);
    bits.put(0, 4).put(1, 4).put(1, 8);
    bits.put(0, 6).put(0, 16).put(0, 1);
    if channels == 2 {
        bits.put(1, 1).put(0, 8).put(0, 1).put(1, 1);
    } else {
        bits.put(0, 1);
    }
    bits.put(0, 2).put(0, 24);
    bits.put(1, 6);
    bits.put(0, 1).put(0, 40);
    bits.put(1, 1).put(0, 40);
    bits.put(1, 1);
    let mut out = header(5);
    out.extend(bits.bytes);
    out
}

/// Block `index` of the authored signal. Every line of the spectrum is coded.
fn block(index: usize, blocks: &[bool], channels: u8) -> Vec<u8> {
    let long = blocks[index];
    let near = |other: Option<&bool>| u32::from(other.copied().unwrap_or(long));
    let mut bits = Bits::default();
    bits.put(0, 1).put(u32::from(long), 1);
    if long {
        bits.put(near(index.checked_sub(1).map(|at| &blocks[at])), 1);
        bits.put(near(blocks.get(index + 1)), 1);
    }
    let seed = u32::try_from(index).unwrap();
    for channel in 0..u32::from(channels) {
        bits.put(1, 1).put(100 - 9 * channel, 7);
        bits.put(40 + seed % 7, 7);
    }
    let mut state = seed * 7919 + 1;
    for _ in 0..if long { 8 } else { 2 } {
        for _ in 0..channels {
            bits.code(1, 1);
        }
        for _ in 0..u32::from(channels) * 8 {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            bits.code(state >> 16 & 15, 4);
        }
    }
    bits.bytes
}

fn page_crc(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0, |mut value, &byte| {
        value ^= u32::from(byte) << 24;
        for _ in 0..8 {
            value = (value << 1) ^ if value >> 31 != 0 { 0x04c1_1db7 } else { 0 };
        }
        value
    })
}

fn raw_page(flags: u8, granule: i64, sequence: u32, lacing: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = b"OggS\0".to_vec();
    out.push(flags);
    out.extend(granule.to_le_bytes());
    out.extend(0x544f_5045u32.to_le_bytes());
    out.extend(sequence.to_le_bytes());
    out.extend([0; 4]);
    out.push(u8::try_from(lacing.len()).unwrap());
    out.extend(lacing);
    out.extend(body);
    let crc = page_crc(&out);
    out[22..26].copy_from_slice(&crc.to_le_bytes());
    out
}

fn page(flags: u8, granule: i64, sequence: u32, packets: &[Vec<u8>]) -> Vec<u8> {
    let mut lacing = Vec::new();
    for packet in packets {
        lacing.extend(vec![255; packet.len() / 255]);
        lacing.push(u8::try_from(packet.len() % 255).unwrap());
    }
    raw_page(flags, granule, sequence, &lacing, &packets.concat())
}

/// Long and short blocks in every order.
const BLOCKS: [bool; 12] = [
    true, true, false, false, false, true, true, false, true, true, true, true,
];

/// Samples that the first `count` blocks yield: a quarter of each neighbour pair.
fn yielded(count: usize) -> i64 {
    let quarter = |long: bool| if long { 64 } else { 16 };
    BLOCKS[..count]
        .windows(2)
        .map(|pair| quarter(pair[0]) + quarter(pair[1]))
        .sum()
}

/// Headers, then one page per entry of `ends`: blocks up to `.0`, granule `.1`.
fn pages(rate: u32, channels: u8, ends: &[(usize, i64)]) -> Vec<Vec<u8>> {
    let mut out = vec![
        page(FIRST, 0, 0, &[ident(rate, channels)]),
        page(0, 0, 1, &[comment(4), setup(channels, 1)]),
    ];
    let mut start = 0;
    for (number, &(end, granule)) in ends.iter().enumerate() {
        let packets: Vec<_> = (start..end)
            .map(|index| block(index, &BLOCKS, channels))
            .collect();
        let flags = if number + 1 == ends.len() { LAST } else { 0 };
        out.push(page(
            flags,
            granule,
            u32::try_from(number + 2).unwrap(),
            &packets,
        ));
        start = end;
    }
    out
}

fn counts(disc: &ResidentDisc) -> AudioCounts {
    disc.manifest().provenance.files[0].audio.unwrap()
}

/// `(retained, leading, trailing)` and the normalized PCM.
fn import(dir: &TempDir, stream: &[Vec<u8>]) -> ((u64, u64, u64), Vec<u8>) {
    let disc = load(&sheet(dir.path(), "a.ogg", "OGG", &stream.concat()));
    let counts = counts(&disc);
    assert_eq!(counts.trim, TrimRecord::Granule);
    assert_eq!(
        counts.decoded,
        counts.leading_removed + counts.retained + counts.trailing_removed
    );
    let pcm = raw(&disc);
    (
        (
            counts.retained,
            counts.leading_removed,
            counts.trailing_removed,
        ),
        pcm,
    )
}

fn refused(dir: &TempDir, stream: &[u8]) -> ErrorKind {
    failure(&sheet(dir.path(), "a.ogg", "OGG", stream))
}

#[test]
fn granule_positions_alone_decide_the_length() {
    let dir = TempDir::new().unwrap();
    let total = yielded(12);
    let whole = u64::try_from(total).unwrap();
    let bytes = |samples: u64| usize::try_from(samples * 4).unwrap();
    let plain = [(3, yielded(3)), (8, yielded(8)), (12, total)];

    let (full, reference) = import(&dir, &pages(44_100, 2, &plain));
    assert_eq!(full, (whole, 0, 0));
    assert!(reference[..bytes(whole)].iter().any(|&byte| byte != 0));

    // Trailing surplus: the end position cuts it, inside or before the last block.
    for cut in [1, 37, 200] {
        let mut ends = plain;
        ends[2].1 -= cut;
        let cut = u64::try_from(cut).unwrap();
        let (found, pcm) = import(&dir, &pages(44_100, 2, &ends));
        assert_eq!(found, (whole - cut, 0, cut));
        let kept = bytes(whole - cut);
        assert_eq!(pcm[..kept], reference[..kept]);
        assert!(pcm[kept..].iter().all(|&byte| byte == 0));
    }

    // Leading surplus: every position is 21 samples early.
    let early = plain.map(|(end, granule)| (end, granule - 21));
    let (found, pcm) = import(&dir, &pages(44_100, 2, &early));
    assert_eq!(found, (whole - 21, 21, 0));
    assert_eq!(pcm[..bytes(whole - 21)], reference[84..bytes(whole)]);

    // A stream cut out of a longer one keeps all of its samples.
    let late = plain.map(|(end, granule)| (end, granule + 90_000));
    let (found, pcm) = import(&dir, &pages(44_100, 2, &late));
    assert_eq!((found, pcm), (full, reference.clone()));

    // One audio page: its surplus is at the end.
    let (found, pcm) = import(&dir, &pages(44_100, 2, &[(12, total - 5)]));
    assert_eq!(found, (whole - 5, 0, 5));
    assert_eq!(pcm[..bytes(whole - 5)], reference[..bytes(whole - 5)]);
}

#[test]
fn page_layout_and_comment_do_not_change_the_audio() {
    let dir = TempDir::new().unwrap();
    let total = yielded(12);
    let expected = import(&dir, &pages(22_050, 1, &[(12, total)]));

    // A comment that spans pages, a block that spans three, an empty packet and
    // an end marker on a page of its own.
    let text = comment(600);
    let codes = setup(1, 1);
    let mut lacing = vec![u8::try_from(text.len() - 510).unwrap()];
    lacing.push(u8::try_from(codes.len()).unwrap());
    let mut long = block(0, &BLOCKS, 1);
    long.resize(600, 0);
    let mut rest = vec![long[510..].to_vec(), Vec::new()];
    rest.extend((1..12).map(|index| block(index, &BLOCKS, 1)));
    let stream = [
        page(FIRST, 0, 0, &[ident(22_050, 1)]),
        raw_page(0, -1, 1, &[255, 255], &text[..510]),
        raw_page(1, 0, 2, &lacing, &[&text[510..], &codes].concat()),
        raw_page(0, -1, 3, &[255], &long[..255]),
        raw_page(1, -1, 4, &[255], &long[255..510]),
        page(1, total, 5, &rest),
        raw_page(LAST, total, 6, &[], &[]),
    ];
    assert_eq!(import(&dir, &stream), expected);
}

#[test]
fn every_host_decodes_the_same_samples() {
    let dir = TempDir::new().unwrap();
    for (rate, channels, expected) in [(44_100, 2, "PIN-A"), (22_050, 1, "PIN-B")] {
        let (_, pcm) = import(&dir, &pages(rate, channels, &[(12, yielded(12))]));
        assert_eq!(hex(Sha256::digest(&pcm).into()), expected, "{rate} Hz");
    }
}

#[test]
fn damaged_or_unsupported_streams_are_refused() {
    let dir = TempDir::new().unwrap();
    let total = yielded(12);
    let ends = [(3, yielded(3)), (8, yielded(8)), (12, total)];
    let good = pages(44_100, 2, &ends);
    let bytes = good.concat();

    // Any lost page, any truncation and any flipped bit after the first header.
    for lost in 0..good.len() {
        let mut stream = good.clone();
        stream.remove(lost);
        let expected = if lost + 1 == good.len() {
            ErrorKind::DecodeTruncated
        } else {
            ErrorKind::DecodeCorrupt
        };
        let found = refused(&dir, &stream.concat());
        if lost == 0 {
            assert_eq!(found, ErrorKind::DeclarationMismatch);
        } else {
            assert_eq!(found, expected, "page {lost}");
        }
    }
    for cut in [1, 30, good[4].len(), bytes.len() / 2] {
        assert_eq!(
            refused(&dir, &bytes[..bytes.len() - cut]),
            ErrorKind::DecodeTruncated
        );
    }
    for at in (good[0].len()..bytes.len()).step_by(41) {
        let mut stream = bytes.clone();
        stream[at] ^= 0x10;
        assert!(matches!(
            refused(&dir, &stream),
            ErrorKind::DecodeCorrupt | ErrorKind::DecodeTruncated
        ));
    }

    // Positions that contradict the audio.
    for (index, change, expected) in [
        (1, 1, ErrorKind::InvalidTrim),
        (1, -1, ErrorKind::InvalidTrim),
        (2, 1, ErrorKind::DecodeTruncated),
        (2, yielded(8) - total - 1, ErrorKind::InvalidTrim),
        (2, -total - 1, ErrorKind::DecodeCorrupt),
    ] {
        let mut ends = ends;
        ends[index].1 += change;
        assert_eq!(
            refused(&dir, &pages(44_100, 2, &ends).concat()),
            expected,
            "page {index} by {change}"
        );
    }

    // Outside the subset: chained streams, floor 0, three channels, Opus.
    assert_eq!(
        refused(&dir, &[bytes.clone(), bytes.clone()].concat()),
        ErrorKind::UnsupportedFormat
    );
    let mut stream = good.clone();
    stream[1] = page(0, 0, 1, &[comment(4), setup(2, 0)]);
    assert_eq!(
        refused(&dir, &stream.concat()),
        ErrorKind::UnsupportedFormat
    );
    stream = good.clone();
    stream[0] = page(FIRST, 0, 0, &[ident(44_100, 3)]);
    assert_eq!(
        refused(&dir, &stream.concat()),
        ErrorKind::UnsupportedFormat
    );
    stream[0] = page(FIRST, 0, 0, &[b"OpusHead\x01\x02".to_vec()]);
    assert_eq!(
        refused(&dir, &stream.concat()),
        ErrorKind::DeclarationMismatch
    );
}

#[test]
fn declaration_cap_and_cancellation_fail_closed() {
    let dir = TempDir::new().unwrap();
    let bytes = pages(44_100, 2, &[(12, yielded(12))]).concat();
    for kind in ["FLAC", "MP3", "BINARY"] {
        assert_eq!(
            failure(&sheet(dir.path(), "a.ogg", kind, &bytes)),
            ErrorKind::DeclarationMismatch
        );
    }
    assert_eq!(refused(&dir, b"fLaC"), ErrorKind::DeclarationMismatch);
    fs::write(
        dir.path().join("audio.cue"),
        "FILE a.ogg OGG\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n",
    )
    .unwrap();
    assert_eq!(
        failure(&dir.path().join("audio.cue")),
        ErrorKind::DeclarationMismatch
    );

    // 1024 samples need two sectors after the pregap.
    let cue = sheet(dir.path(), "a.ogg", "OGG", &bytes);
    let cap = SCRATCH_CAP
        + 151 * SECTOR_BYTES
        + budget::TRACK_META_BOUND
        + 2 * budget::INDEX_META_BOUND
        + budget::FILE_META_BOUND;
    assert_eq!(
        import_cue_capped(&cue, &ImportOptions::new(), cap)
            .err()
            .unwrap()
            .kind(),
        ErrorKind::ResidentLimit
    );
    assert!(import_cue_capped(&cue, &ImportOptions::new(), cap + 2 * SECTOR_BYTES).is_ok());
    assert_eq!(
        import_cue(&cue, &ImportOptions::cancelling(&|| true))
            .err()
            .unwrap()
            .kind(),
        ErrorKind::Cancelled
    );
}

/// LOCAL ONLY
#[test]
fn zz_local_encoders() {
    let dir = TempDir::new().unwrap();
    let mut files: Vec<_> = fs::read_dir(std::env::var_os("VQ").unwrap())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "ogg"))
        .collect();
    files.sort();
    for f in files {
        let cue = sheet(dir.path(), "a.ogg", "OGG", &fs::read(&f).unwrap());
        match import_cue(&cue, &ImportOptions::new()) {
            Ok(d) => {
                println!("{} {:?}", f.display(), counts(&d));
                fs::write(f.with_extension("pcm"), raw(&d)).unwrap();
            }
            Err(e) => println!("{} {e}", f.display()),
        }
    }
    fs::write(
        std::path::PathBuf::from(std::env::var_os("VQ").unwrap()).join("authored.bin"),
        pages(44_100, 2, &[(3, yielded(3)), (12, yielded(12))]).concat(),
    )
    .unwrap();
}
