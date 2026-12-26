// SPDX-License-Identifier: MPL-2.0
//! Authored PCM/FLAC fixtures. No media is stored in the repository.
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use sha2::{Digest, Sha256};
use tempfile::TempDir;

use super::budget::{self, SCRATCH_CAP, SECTOR_BYTES};
use super::import::{ImportOptions, ResidentDisc, import_cue, import_cue_capped};
use super::{ErrorKind, TrimRecord};

pub(super) fn sheet(dir: &Path, name: &str, kind: &str, bytes: &[u8]) -> PathBuf {
    fs::write(dir.join(name), bytes).unwrap();
    let cue = dir.join("audio.cue");
    fs::write(
        &cue,
        format!("FILE \"{name}\" {kind}\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n"),
    )
    .unwrap();
    cue
}

pub(super) fn load(cue: &Path) -> ResidentDisc {
    import_cue(cue, &ImportOptions::new()).unwrap()
}
pub(super) fn raw(disc: &ResidentDisc) -> Vec<u8> {
    disc.toc().sectors()[150..]
        .iter()
        .flat_map(|s| s.raw)
        .collect()
}
pub(super) fn failure(cue: &Path) -> ErrorKind {
    import_cue(cue, &ImportOptions::new()).err().unwrap().kind()
}
fn pcm(samples: &[i32], bits: u16) -> Vec<u8> {
    samples
        .iter()
        .flat_map(|s| s.to_le_bytes()[..usize::from(bits / 8)].to_vec())
        .collect()
}
fn wave(channels: u16, rate: u32, bits: u16, tag: u16, data: &[u8]) -> Vec<u8> {
    let align = channels * (bits / 8);
    let mut out = b"RIFF".to_vec();
    out.extend(
        u32::try_from(36 + data.len() + (data.len() & 1))
            .unwrap()
            .to_le_bytes(),
    );
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(tag.to_le_bytes());
    out.extend(channels.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend((rate * u32::from(align)).to_le_bytes());
    out.extend(align.to_le_bytes());
    out.extend(bits.to_le_bytes());
    out.extend(b"data");
    out.extend(u32::try_from(data.len()).unwrap().to_le_bytes());
    out.extend(data);
    if data.len() & 1 != 0 {
        out.push(0);
    }
    out
}

fn crc(bytes: &[u8], width: u32, poly: u16) -> u16 {
    let mut value = 0u16;
    for &byte in bytes {
        value ^= u16::from(byte) << (width - 8);
        for _ in 0..8 {
            value = if value & (1 << (width - 1)) != 0 {
                (value << 1) ^ poly
            } else {
                value << 1
            };
        }
        if width == 8 {
            value &= 255;
        }
    }
    value
}

/// RFC 9639: fixed-block, independent-channel, verbatim subframes; no encoder.
fn flac(channels: u16, rate: u32, bits: u16, samples: &[i32]) -> Vec<u8> {
    let pairs = samples.len() / usize::from(channels);
    let mut out = b"fLaC\x80\0\0\x22".to_vec();
    out.extend(512u16.to_be_bytes());
    out.extend(512u16.to_be_bytes());
    out.extend([0; 6]);
    let packed = (u64::from(rate) << 44)
        | (u64::from(channels - 1) << 41)
        | (u64::from(bits - 1) << 36)
        | u64::try_from(pairs).unwrap();
    out.extend(packed.to_be_bytes());
    out.extend([0; 16]);
    for (number, chunk) in samples.chunks(512 * usize::from(channels)).enumerate() {
        let count = chunk.len() / usize::from(channels);
        let mut frame = vec![
            0xff,
            0xf8,
            0x70,
            u8::try_from((channels - 1) << 4).unwrap(),
            u8::try_from(number).unwrap(),
        ];
        frame.extend(u16::try_from(count - 1).unwrap().to_be_bytes());
        frame.push(u8::try_from(crc(&frame, 8, 7)).unwrap());
        for channel in 0..usize::from(channels) {
            frame.push(2); // verbatim, no wasted bits
            for sample in chunk.iter().skip(channel).step_by(usize::from(channels)) {
                frame.extend(&sample.to_be_bytes()[4 - usize::from(bits / 8)..]);
            }
        }
        frame.extend(crc(&frame, 16, 0x8005).to_be_bytes());
        out.extend(frame);
    }
    out
}

#[test]
fn flac_wave_and_flac_under_wave_have_identical_normalized_bytes() {
    let dir = TempDir::new().unwrap();
    for rate in [22_050, 44_100, 48_000, 96_000] {
        for channels in [1, 2] {
            for bits in [16, 24, 32] {
                let mut samples: Vec<i32> = (0..1153)
                    .flat_map(|i| {
                        let l = if i == 511 {
                            24_000
                        } else {
                            (i * 43) % 40_000 - 20_000
                        };
                        if channels == 1 {
                            vec![l]
                        } else {
                            vec![l, 16_000 - (i * 29) % 32_000]
                        }
                    })
                    .collect();
                for s in &mut samples {
                    *s <<= bits - 16;
                }
                let wav = wave(channels, rate, bits, 1, &pcm(&samples, bits));
                let lossless = flac(channels, rate, bits, &samples);
                let expected = load(&sheet(dir.path(), "source.wav", "WAVE", &wav));
                for kind in ["FLAC", "WAVE"] {
                    let cue = sheet(dir.path(), "source.flac", kind, &lossless);
                    let got = load(&cue);
                    assert_eq!(raw(&expected), raw(&got), "{rate}/{channels}/{bits}/{kind}");
                    assert_eq!(expected.fingerprint(), got.fingerprint());
                    assert_eq!(got.fingerprint(), load(&cue).fingerprint());
                    let record = &got.manifest().provenance.files[0];
                    assert_eq!(record.sha256, <[u8; 32]>::from(Sha256::digest(&lossless)));
                    let counts = record.audio.unwrap();
                    assert_eq!(counts.retained, 1153);
                    assert_eq!(
                        counts.resampled,
                        (1153u64 * 44_100).div_ceil(u64::from(rate))
                    );
                    assert_eq!(counts.trim, TrimRecord::NotApplicable);
                    assert!(
                        raw(&got)[usize::try_from(counts.resampled * 4).unwrap()..]
                            .iter()
                            .all(|b| *b == 0)
                    );
                }
            }
        }
    }
}

#[test]
fn compressed_cap_cancellation_truncation_and_mutation_fail_closed() {
    let dir = TempDir::new().unwrap();
    let samples = vec![1234; 8193];
    let bytes = flac(1, 48_000, 16, &samples);
    let cue = sheet(dir.path(), "a.flac", "FLAC", &bytes);
    let metadata =
        budget::TRACK_META_BOUND + 2 * budget::INDEX_META_BOUND + budget::FILE_META_BOUND;
    let cap = SCRATCH_CAP + 151 * SECTOR_BYTES + metadata;
    assert_eq!(
        import_cue_capped(&cue, &ImportOptions::new(), cap)
            .err()
            .unwrap()
            .kind(),
        ErrorKind::ResidentLimit
    );
    assert!(import_cue_capped(&cue, &ImportOptions::new(), cap + 20 * SECTOR_BYTES).is_ok());
    let calls = AtomicUsize::new(0);
    let cancel = || calls.fetch_add(1, Ordering::Relaxed) >= 6;
    assert_eq!(
        import_cue(&cue, &ImportOptions::cancelling(&cancel))
            .err()
            .unwrap()
            .kind(),
        ErrorKind::Cancelled
    );
    for cut in [1, 2, 20, 500, bytes.len() - 42] {
        fs::write(dir.path().join("a.flac"), &bytes[..bytes.len() - cut]).unwrap();
        assert!(matches!(
            failure(&cue),
            ErrorKind::DecodeTruncated | ErrorKind::DecodeCorrupt
        ));
    }
    fs::write(dir.path().join("a.flac"), &bytes).unwrap();
    let calls = AtomicUsize::new(0);
    let mutate = || {
        if calls.fetch_add(1, Ordering::Relaxed) == 6 {
            // Prefix has already entered the buffered decoder. Rewrite a byte
            // in a consumed frame; the second encoded hash must reject it.
            let mut changed = bytes.clone();
            changed[100] ^= 1;
            fs::write(dir.path().join("a.flac"), changed).unwrap();
        }
        false
    };
    assert_eq!(
        import_cue(&cue, &ImportOptions::cancelling(&mutate))
            .err()
            .unwrap()
            .kind(),
        ErrorKind::SourceChanged
    );
}

#[test]
fn compressed_sectors_move_in_place_across_virtual_and_pcm_extents() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("a.flac"),
        flac(1, 44_100, 16, &vec![111; 1200]),
    )
    .unwrap();
    fs::write(
        dir.path().join("b.flac"),
        flac(2, 44_100, 16, &vec![222; 2400]),
    )
    .unwrap();
    fs::write(
        dir.path().join("c.wav"),
        wave(1, 44_100, 16, 1, &pcm(&vec![333; 600], 16)),
    )
    .unwrap();
    let cue = dir.path().join("mixed.cue");
    fs::write(&cue,"FILE a.flac FLAC\nTRACK 01 AUDIO\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nINDEX 01 00:00:01\nFILE c.wav WAVE\nTRACK 03 AUDIO\nPREGAP 00:00:02\nINDEX 01 00:00:00\nFILE b.flac FLAC\nTRACK 04 AUDIO\nPREGAP 00:00:01\nINDEX 01 00:00:00\nPOSTGAP 00:00:02\n").unwrap();
    let disc = load(&cue);
    for (a, value) in [
        (150, 111i16),
        (151, 111),
        (152, 111),
        (153, 0),
        (154, 0),
        (155, 333),
        (156, 333),
        (157, 0),
        (158, 222),
        (159, 222),
        (160, 222),
        (161, 0),
        (162, 0),
    ] {
        assert_eq!(
            &disc.toc().sectors()[a].raw[..4],
            &[value.to_le_bytes(), value.to_le_bytes()].concat(),
            "sector {a}"
        );
    }
}

#[test]
fn wave_float_extremes_valid_bits_and_rejections() {
    let dir = TempDir::new().unwrap();
    let floats = [
        f64::MIN_POSITIVE,
        -0.0,
        0.5,
        -0.5,
        1.0,
        -1.0,
        f64::MAX,
        -f64::MAX,
    ];
    let bytes: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
    let disc = load(&sheet(
        dir.path(),
        "float.wav",
        "WAVE",
        &wave(1, 44_100, 64, 3, &bytes),
    ));
    let expected = [0i16, 0, 16_384, -16_384, 32_767, -32_768, 32_767, -32_768];
    assert_eq!(
        &raw(&disc)[..expected.len() * 4],
        expected
            .iter()
            .flat_map(|s| [s.to_le_bytes(), s.to_le_bytes()].concat())
            .collect::<Vec<_>>()
    );
    for value in [f64::INFINITY, f64::NAN] {
        let cue = sheet(
            dir.path(),
            "float.wav",
            "WAVE",
            &wave(1, 44_100, 64, 3, &value.to_le_bytes()),
        );
        assert_eq!(failure(&cue), ErrorKind::InvalidSamples);
    }
    let mut extensible = wave(1, 44_100, 32, 1, &0x4000_0000i32.to_le_bytes());
    extensible[20..22].copy_from_slice(&0xfffeu16.to_le_bytes());
    extensible[16..20].copy_from_slice(&40u32.to_le_bytes());
    let mut extra = vec![22, 0, 24, 0, 4, 0, 0, 0];
    extra.extend([
        1, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71,
    ]);
    extensible.splice(36..36, extra);
    extensible[4..8].copy_from_slice(&64u32.to_le_bytes());
    let cue = sheet(dir.path(), "valid.wav", "WAVE", &extensible);
    assert_eq!(&raw(&load(&cue))[..4], &[0, 0x40, 0, 0x40]);
    *extensible.last_mut().unwrap() = 0x40;
    extensible[68] = 1; // unused low bit in 24-in-32 sample
    assert_eq!(
        failure(&sheet(dir.path(), "valid.wav", "WAVE", &extensible)),
        ErrorKind::InvalidSamples
    );
    assert_eq!(
        failure(&sheet(
            dir.path(),
            "multi.wav",
            "WAVE",
            &wave(3, 44_100, 16, 1, &[0; 6])
        )),
        ErrorKind::UnsupportedFormat
    );
}

#[test]
#[ignore = "qualification: generate-audio.py and TOP_CONTENT_AUDIO_FIXTURES required"]
fn mp3_pinned_qualification() {
    let root = PathBuf::from(
        std::env::var_os("TOP_CONTENT_AUDIO_FIXTURES").expect("run generate-audio.py first"),
    );
    let dir = TempDir::new().unwrap();
    let expectations = include_str!("../../tests/fixtures/audio-expectations.tsv");
    for name in [
        "cbr-stereo-44100",
        "vbr-stereo-44100",
        "vbr-mono-22050",
        "cbr-stereo-48000",
        "untagged-cbr-44100",
        "untagged-vbr-22050",
    ] {
        let source = fs::read(root.join(format!("{name}.mp3"))).unwrap();
        let cue = sheet(dir.path(), "audio.mp3", "MP3", &source);
        let started = std::time::Instant::now();
        let disc = load(&cue);
        println!("import {name}: {:?}", started.elapsed());
        let counts = disc.manifest().provenance.files[0].audio.unwrap();
        let row = format!(
            "{name} {:x} {:x} {} {} {} {} {} {} {}",
            Sha256::digest(&source),
            Sha256::digest(raw(&disc)),
            hex(disc.fingerprint()),
            counts.decoded,
            counts.leading_removed,
            counts.trailing_removed,
            counts.retained,
            counts.resampled,
            counts.padded
        );
        println!("{row}");
        let expected = expectations
            .lines()
            .find(|line| line.starts_with(&format!("{name} ")))
            .expect("missing pinned expectation");
        assert_eq!(row, expected);
        assert_eq!(disc.fingerprint(), load(&cue).fingerprint());
        if name.starts_with("untagged") {
            assert_eq!(counts.trim, TrimRecord::Untrimmed);
            assert_eq!(counts.leading_removed + counts.trailing_removed, 0);
        } else {
            let rate = disc.manifest().provenance.files[0].rate;
            assert_eq!(counts.retained, u64::from(rate) + 137);
            assert_eq!(counts.trim, TrimRecord::Applied);
        }
        // Both whole-frame and partial-frame truncation must fail.
        for cut in [1, 8, source.len() / 4] {
            fs::write(dir.path().join("audio.mp3"), &source[..source.len() - cut]).unwrap();
            assert!(matches!(
                failure(&cue),
                ErrorKind::DecodeTruncated | ErrorKind::DecodeCorrupt | ErrorKind::InvalidTrim
            ));
        }
        fs::write(dir.path().join("audio.mp3"), &source).unwrap();
        if !name.starts_with("untagged") {
            let lame = source.windows(4).position(|w| w == b"LAME").unwrap();
            let mut bad = source.clone();
            bad[lame + 21..lame + 24].copy_from_slice(&[0xff, 0xff, 0xff]);
            assert_eq!(
                failure(&sheet(dir.path(), "audio.mp3", "MP3", &bad)),
                ErrorKind::InvalidTrim
            );
        }
    }
}

pub(super) fn hex(bytes: [u8; 32]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut s, b| {
        write!(s, "{b:02x}").unwrap();
        s
    })
}

#[test]
fn flac_unknown_length_metadata_and_corruption() {
    let dir = TempDir::new().unwrap();
    let bytes = flac(1, 44_100, 16, &vec![555; 1153]);
    let reference = load(&sheet(dir.path(), "plain.flac", "FLAC", &bytes));
    let mut unknown = bytes.clone();
    unknown[21] &= 0xf0;
    unknown[22..26].fill(0); // STREAMINFO total samples unknown
    let cue = sheet(dir.path(), "unknown.flac", "FLAC", &unknown);
    assert_eq!(load(&cue).fingerprint(), reference.fingerprint());
    for cut in [1, 20, 100] {
        let cue = sheet(
            dir.path(),
            "cut.flac",
            "FLAC",
            &unknown[..unknown.len() - cut],
        );
        assert!(
            import_cue(&cue, &ImportOptions::new()).is_err(),
            "unknown-length truncation {cut}"
        );
    }
    let mut corrupt = bytes.clone();
    corrupt[100] ^= 1;
    assert!(
        import_cue(
            &sheet(dir.path(), "bad.flac", "FLAC", &corrupt),
            &ImportOptions::new()
        )
        .is_err()
    );
    let mut tagged = bytes.clone();
    tagged[4] = 0;
    // Large opaque application and picture blocks. These must be skipped even
    // when their payloads are not a decodable picture or vendor attachment.
    let mut extra = vec![2, 0x10, 0, 0];
    extra.extend(vec![0xa5; 1 << 20]);
    extra.extend([0x86, 0x10, 0, 0]);
    extra.extend(vec![0x5a; 1 << 20]);
    tagged.splice(42..42, extra);
    let got = load(&sheet(dir.path(), "tagged.flac", "FLAC", &tagged));
    assert_eq!(got.fingerprint(), reference.fingerprint());
    assert_eq!(
        got.manifest().provenance.files[0].sha256,
        <[u8; 32]>::from(Sha256::digest(tagged))
    );
}

#[test]
#[ignore = "qualification: generate-audio.py and TOP_CONTENT_AUDIO_FIXTURES required"]
fn mp3_metadata_and_packet_spanning_trim() {
    let root = PathBuf::from(
        std::env::var_os("TOP_CONTENT_AUDIO_FIXTURES").expect("run generate-audio.py first"),
    );
    let dir = TempDir::new().unwrap();
    let bytes = fs::read(root.join("cbr-stereo-44100.mp3")).unwrap();
    let original = load(&sheet(dir.path(), "audio.mp3", "MP3", &bytes));
    let base = original.manifest().provenance.files[0].audio.unwrap();
    let lame = bytes.windows(4).position(|w| w == b"LAME").unwrap();
    let mut extended = bytes.clone();
    extended[lame + 21..lame + 24].copy_from_slice(&[0xff, 0xff, 0xff]);
    extended[lame + 34..lame + 36].fill(0); // CRC=0 is explicitly recognized by the pinned backend.
    let disc = load(&sheet(dir.path(), "audio.mp3", "MP3", &extended));
    let counts = disc.manifest().provenance.files[0].audio.unwrap();
    assert!(counts.leading_removed > 3 * 1152);
    assert!(counts.trailing_removed > 3 * 1152);
    let start = usize::try_from((counts.leading_removed - base.leading_removed) * 4).unwrap();
    let len = usize::try_from(counts.retained * 4).unwrap();
    assert_eq!(&raw(&disc)[..len], &raw(&original)[start..start + len]);

    let mut unsupported_encoder = bytes.clone();
    unsupported_encoder[lame..lame + 4].copy_from_slice(b"TEST");
    let untrimmed = load(&sheet(dir.path(), "audio.mp3", "MP3", &unsupported_encoder));
    let counts = untrimmed.manifest().provenance.files[0].audio.unwrap();
    assert_eq!(counts.trim, TrimRecord::Untrimmed);
    assert_eq!(counts.retained, base.decoded);

    let mut tags = b"ID3\x04\0\0\0\x40\0\0".to_vec(); // 1 MiB opaque ID3v2 body.
    tags.extend(vec![0; 1 << 20]);
    tags.extend(&bytes);
    tags.extend(b"TAG");
    tags.extend([0; 125]);
    let tagged = load(&sheet(dir.path(), "audio.mp3", "MP3", &tags));
    assert_eq!(tagged.fingerprint(), original.fingerprint());
    assert_eq!(
        tagged.manifest().provenance.files[0].sha256,
        <[u8; 32]>::from(Sha256::digest(tags))
    );
    assert_eq!(
        failure(&sheet(dir.path(), "wrong.flac", "FLAC", &bytes)),
        ErrorKind::DeclarationMismatch
    );
    assert_eq!(
        failure(&sheet(dir.path(), "wrong.wav", "WAVE", &bytes)),
        ErrorKind::DeclarationMismatch
    );

    let cue = sheet(dir.path(), "audio.mp3", "MP3", &bytes);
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
    let calls = AtomicUsize::new(0);
    let cancel = || calls.fetch_add(1, Ordering::Relaxed) >= 8;
    assert_eq!(
        import_cue(&cue, &ImportOptions::cancelling(&cancel))
            .err()
            .unwrap()
            .kind(),
        ErrorKind::Cancelled
    );
}

#[test]
fn streaming_mixed_binary_and_decoded_flac_match_resident() {
    use super::{StreamOptions, stream_disc};
    let dir = TempDir::new().unwrap();
    let bytes = flac(1, 44100, 16, &[1000; 1024]);
    fs::write(dir.path().join("tone.flac"), bytes).unwrap();
    fs::write(dir.path().join("data.bin"), [0; 4096]).unwrap();
    let cue = dir.path().join("mixed.cue");
    fs::write(&cue, "FILE data.bin BINARY\nTRACK 01 MODE1/2048\nINDEX 01 00:00:00\nFILE tone.flac FLAC\nTRACK 02 AUDIO\nINDEX 01 00:00:00\n").unwrap();
    let resident = load(&cue);
    let streamed = stream_disc(
        &cue,
        &ImportOptions::new(),
        &StreamOptions {
            read_ahead: true,
            cache_dir: None,
            bypass_cache: false,
            preload: None,
        },
    )
    .unwrap();
    assert_eq!(resident.fingerprint(), streamed.fingerprint());
    assert_eq!(resident.toc().media_digest(), streamed.toc().media_digest());
    for (absolute, sector) in resident.toc().sectors().iter().enumerate() {
        let mut frame = top_core::Frame::default();
        top_core::FrameSource::read(streamed.toc(), u32::try_from(absolute).unwrap(), &mut frame)
            .unwrap();
        assert_eq!(frame.raw, sector.raw);
        assert_eq!(frame.subcode, sector.subcode);
    }
}

#[test]
fn streaming_wave_native_and_resampled_are_identical_to_resident() {
    use super::{StreamOptions, stream_disc};
    let dir = TempDir::new().unwrap();
    for (channels, rate) in [(2, 44100), (1, 22050)] {
        let samples = vec![1234; usize::from(channels) * 1024];
        let cue = sheet(
            dir.path(),
            "tone.wav",
            "WAVE",
            &wave(channels, rate, 16, 1, &pcm(&samples, 16)),
        );
        let resident = load(&cue);
        let streamed = stream_disc(
            &cue,
            &ImportOptions::new(),
            &StreamOptions {
                read_ahead: false,
                cache_dir: None,
                bypass_cache: false,
                preload: None,
            },
        )
        .unwrap();
        assert_eq!(streamed.fingerprint(), resident.fingerprint());
        assert_eq!(streamed.toc().media_digest(), resident.toc().media_digest());
    }
}
