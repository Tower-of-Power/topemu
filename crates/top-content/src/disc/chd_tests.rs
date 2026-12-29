// SPDX-License-Identifier: MPL-2.0
use super::*;
use ::chd::map::{CompressionTypeV5, MapEntry};
use std::fs;
use std::io::Write as _;
use std::process::Command;

// libtest captures `eprintln!`; a direct stderr write stays visible so a
// missing external encoder is never a silent pass.
fn skip_note(test: &str) {
    let _ = writeln!(
        std::io::stderr().lock(),
        "SKIP {test}: chdman not on PATH; external-encoder coverage not run"
    );
}

fn assert_frame(a: &Frame, b: &Frame) {
    assert_eq!(a.raw, b.raw);
    assert_eq!(a.subcode, b.subcode);
    assert_eq!(a.kind, b.kind);
}
fn open(path: &Path) -> Result<ResidentDisc, DiscError> {
    super::super::stream_disc(
        path,
        &ImportOptions::new(),
        &StreamOptions {
            read_ahead: false,
            ..StreamOptions::default()
        },
    )
}
use crate::disc::chd_fixture::{synthetic, synthetic_with_data};

const AUDIO: &str =
    "TRACK:1 TYPE:AUDIO SUBTYPE:NONE FRAMES:4 PREGAP:0 PGTYPE:AUDIO PGSUB:NONE POSTGAP:0";

#[test]
fn generated_header_metadata_refusals() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("negative.chd");
    for (text, units, reason) in [
        (AUDIO.replace("TRACK:1", "TRACK:2"), 4, "out-of-order"),
        (AUDIO.replace("FRAMES:4", "FRAMES:-1"), 4, "negative"),
        (AUDIO.replace("TYPE:AUDIO", "TYPE:MODE2_FORM1"), 4, "Mode 2"),
        (AUDIO.replace("FRAMES:4", "FRAMES:5"), 4, "padded"),
        (AUDIO.replace("FRAMES:4", "FRAMES:0"), 4, "empty program"),
        (
            AUDIO
                .replace("PREGAP:0", "PREGAP:4")
                .replace("PGTYPE:AUDIO", "PGTYPE:VAUDIO"),
            4,
            "track 01",
        ),
        (AUDIO.replace("SUBTYPE:NONE", "SUBTYPE:BOGUS"), 4, "subcode"),
    ] {
        synthetic(&path, &[&text], units);
        let error = open(&path).err().expect("refusal");
        assert!(error.detail().contains(reason), "{error}");
    }
    for (offset, value, reason) in [
        (60, 2352u32.to_be_bytes().to_vec(), "unit"),
        (60, 0u32.to_be_bytes().to_vec(), "unit"),
        (56, 0u32.to_be_bytes().to_vec(), "hunk"),
        (56, 1u32.to_be_bytes().to_vec(), "hunk"),
        (56, (UNIT * 429).to_be_bytes().to_vec(), "1 MiB"),
        (104, vec![1], "parent"),
        (16, b"huff".to_vec(), "codec"),
        (16, b"zstd".to_vec(), "codec"),
        (8, 120u32.to_be_bytes().to_vec(), "header"),
    ] {
        synthetic(&path, &[AUDIO], 4);
        let mut bytes = fs::read(&path).unwrap();
        bytes[offset..offset + value.len()].copy_from_slice(&value);
        fs::write(&path, bytes).unwrap();
        let error = open(&path).err().expect("refusal");
        assert!(error.detail().contains(reason), "{error}");
    }
    synthetic(&path, &[AUDIO, AUDIO], 8);
    assert!(open(&path).err().unwrap().detail().contains("out-of-order"));
    synthetic(&path, &[AUDIO], 4);
    let mut bytes = fs::read(&path).unwrap();
    bytes[136..144].copy_from_slice(&128u64.to_be_bytes());
    fs::write(&path, bytes).unwrap();
    assert!(open(&path).err().unwrap().detail().contains("cycle"));
}

#[test]
fn generated_uncompressed_audio_and_subcode_are_normalized() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audio.chd");
    for sub in [Sub::None, Sub::Channels, Sub::Packed] {
        let name = match sub {
            Sub::None => "NONE",
            Sub::Channels => "RW",
            Sub::Packed => "RW_RAW",
        };
        synthetic(
            &path,
            &[&AUDIO.replace("SUBTYPE:NONE", &format!("SUBTYPE:{name}"))],
            4,
        );
        let mut bytes = fs::read(&path).unwrap();
        bytes[4 * UNIT as usize..4 * UNIT as usize + 4].copy_from_slice(&[0x12, 0x34, 0xab, 0xcd]);
        let expected = coding::subcode(
            &[BuiltTrack {
                number: 1,
                control: 0b1011,
                data: false,
                mode2: false,
                start: 0,
                index_one: 150,
                indices: vec![
                    IndexPoint {
                        number: 0,
                        absolute: 0,
                    },
                    IndexPoint {
                        number: 1,
                        absolute: 150,
                    },
                ],
                pregap: 150,
                declared_pregap: None,
                virtual_status: top_core::CdRawStatus::Synthesized,
                stored_gap: 0,
                program: 4,
                postgap: 0,
                file_index: 0,
                stored_frame: 0,
            }],
            150,
        )
        .unwrap();
        let at = 4 * UNIT as usize + SECTOR;
        if sub == Sub::Packed {
            bytes[at..at + 96].copy_from_slice(&expected);
        }
        if sub == Sub::Channels {
            for channel in 0..8 {
                for (symbol, byte) in expected.iter().enumerate() {
                    bytes[at + channel * 12 + symbol / 8] |=
                        ((byte >> (7 - channel)) & 1) << (7 - symbol % 8);
                }
            }
        }
        fs::write(&path, bytes).unwrap();
        let disc = open(&path).unwrap();
        let mut out = Frame::default();
        FrameSource::read(disc.toc(), 150, &mut out).unwrap();
        assert_eq!(out.raw[..4], [0x34, 0x12, 0xcd, 0xab]);
        let control = disc.manifest().tracks[0].control;
        assert_eq!(disc.toc().control(0), Some(control));
        if sub == Sub::None {
            assert_eq!(disc.manifest().tracks[0].control, 0);
        } else {
            assert_eq!(disc.manifest().tracks[0].control, 0b1011);
            assert_eq!(out.subcode, expected);
        }
    }
}

fn chdman(cue: &Path, output: &Path, codec: &str) -> bool {
    let result = Command::new("chdman")
        .args(["createcd", "-i"])
        .arg(cue)
        .arg("-o")
        .arg(output)
        .args(["-c", codec, "-np", "1"])
        .output();
    let result = match result {
        Ok(result) => result,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            skip_note(std::thread::current().name().unwrap_or("chdman test"));
            return false;
        }
        Err(e) => panic!("chdman: {e}"),
    };
    assert!(
        result.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    true
}

#[test]
fn s1_chdman_cue_equivalence_for_all_cd_codecs() {
    let dir = tempfile::tempdir().unwrap();
    let cue = dir.path().join("authored.cue");
    let mut raw = Vec::new();
    for absolute in 150..163 {
        raw.extend(coding::cook_mode1(&[0x42; 2048], absolute).unwrap());
    }
    for i in 0..17 * SECTOR {
        raw.push(u8::try_from((i * 13 + 19) % 256).unwrap());
    }
    fs::write(dir.path().join("authored.bin"), raw).unwrap();
    fs::write(&cue, "FILE \"authored.bin\" BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nINDEX 00 00:00:13\nINDEX 01 00:00:16\nTRACK 03 AUDIO\nPREGAP 00:00:02\nINDEX 01 00:00:23\nPOSTGAP 00:00:03\n").unwrap();
    let resident = super::super::super::import_cue(&cue, &ImportOptions::new()).unwrap();
    for codec in [
        "cdlz",
        "cdzl",
        "cdfl",
        "cdzs",
        "cdlz,cdzl,cdfl",
        "cdzs,cdzl,cdfl",
    ] {
        let chd = dir.path().join(format!("{codec}.chd"));
        if !chdman(&cue, &chd, codec) {
            return;
        }
        let disc = open(&chd).unwrap();
        assert_eq!(
            disc.manifest().tracks,
            resident.manifest().tracks,
            "{codec}"
        );
        for i in 0..disc.manifest().lead_out {
            let mut a = Frame::default();
            let mut b = Frame::default();
            FrameSource::read(disc.toc(), i, &mut a).unwrap();
            FrameSource::read(resident.toc(), i, &mut b).unwrap();
            assert_frame(&a, &b);
        }
        assert_eq!(disc.fingerprint(), resident.fingerprint(), "{codec}");
        assert_eq!(
            disc.ngcd_media().unwrap().identity(),
            resident.ngcd_media().unwrap().identity()
        );
        assert_eq!(disc.toc().media_digest(), resident.toc().media_digest());
        eprintln!(
            "chdman fixture {codec} SHA-256 {:x}",
            Sha256::digest(fs::read(chd).unwrap())
        );
    }
}

#[test]
fn chdman_cooked_mode1_equivalence() {
    let dir = tempfile::tempdir().unwrap();
    let cue = dir.path().join("cooked.cue");
    fs::write(dir.path().join("cooked.bin"), vec![0x42; 17 * 2048]).unwrap();
    fs::write(
        &cue,
        "FILE \"cooked.bin\" BINARY\nTRACK 01 MODE1/2048\nINDEX 01 00:00:00\n",
    )
    .unwrap();
    for frames in [17] {
        fs::write(dir.path().join("cooked.bin"), vec![0x42; frames * 2048]).unwrap();
        for codec in [
            "cdlz",
            "cdzl",
            "cdfl",
            "cdzs",
            "cdlz,cdzl,cdfl",
            "cdzs,cdzl,cdfl",
        ] {
            let chd = dir.path().join(format!("cooked-{frames}-{codec}.chd"));
            if !chdman(&cue, &chd, codec) {
                return;
            }
            let verify = Command::new("chdman")
                .arg("verify")
                .arg("-i")
                .arg(&chd)
                .output()
                .unwrap();
            assert!(
                verify.status.success(),
                "chdman generated an invalid fixture: {}",
                String::from_utf8_lossy(&verify.stderr)
            );
            assert_eq!(
                open(&chd).unwrap().fingerprint(),
                open(&cue).unwrap().fingerprint(),
                "{frames} {codec}"
            );
        }
    }
}

#[test]
fn s2_crc_fault_is_demanded_retriable_and_cache_does_not_hide_it() {
    let dir = tempfile::tempdir().unwrap();
    let cue = dir.path().join("noise.cue");
    // An incompressible, deterministic authored signal makes chdman put
    // raw hunks in a compressed map. Those hunks still have a CRC-16.
    let mut signal = 0x1234_5678u32;
    let mut raw = vec![0; 24 * SECTOR];
    for byte in &mut raw {
        signal ^= signal << 13;
        signal ^= signal >> 17;
        signal ^= signal << 5;
        *byte = signal.to_le_bytes()[0];
    }
    fs::write(dir.path().join("noise.bin"), raw).unwrap();
    fs::write(
        &cue,
        "FILE \"noise.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    )
    .unwrap();
    let path = dir.path().join("noise.chd");
    if !chdman(&cue, &path, "cdzl") {
        return;
    }
    let streaming = StreamOptions {
        read_ahead: false,
        cache_dir: Some(dir.path().join("cache")),
        ..StreamOptions::default()
    };
    let good = super::super::stream_disc(&path, &ImportOptions::new(), &streaming).unwrap();
    let chd = Chd::open(File::open(&path).unwrap(), None).unwrap();
    let (block, offset) = chd
        .map()
        .iter()
        .enumerate()
        .find_map(|(i, entry)| match entry {
            MapEntry::V5Compressed(e)
                if matches!(e.hunk_type().unwrap(), CompressionTypeV5::CompressionNone)
                    && i > 0 =>
            {
                Some((
                    u32::try_from(i).unwrap(),
                    usize::try_from(e.block_offset()).unwrap(),
                ))
            }
            _ => None,
        })
        .expect("incompressible raw hunk with CRC");
    let frame = 150 + block * (chd.header().hunk_size() / UNIT);
    let original = fs::read(&path).unwrap();
    let mut corrupt = original.clone();
    corrupt[offset] ^= 0x80;
    fs::write(&path, corrupt).unwrap();
    // The metadata identity hit permits mounting, but never suppresses a
    // demand CRC check. Admission on a miss must also refuse corrupt data.
    let cached = super::super::stream_disc(&path, &ImportOptions::new(), &streaming).unwrap();
    assert_eq!(cached.fingerprint(), good.fingerprint());
    let mut out = Frame::default();
    FrameSource::read(cached.toc(), 150, &mut out).unwrap();
    let before = out.clone();
    let fault = FrameSource::read(cached.toc(), frame, &mut out).unwrap_err();
    assert_frame(&out, &before);
    assert_eq!(fault.frame, frame);
    assert_eq!(fault.container, "CHD");
    assert!(fault.reason.contains("decompression error"), "{fault:?}");
    assert_eq!(open(&path).err().unwrap().kind(), ErrorKind::DecodeCorrupt);
    fs::write(&path, original).unwrap();
    FrameSource::read(cached.toc(), frame, &mut out).unwrap();
    let mut expected = Frame::default();
    FrameSource::read(good.toc(), frame, &mut expected).unwrap();
    assert_frame(&out, &expected);
    let stale = open(&path).unwrap();
    let mut changed = fs::read(&path).unwrap();
    changed[84] ^= 1;
    fs::write(&path, changed).unwrap();
    let fault = FrameSource::read(stale.toc(), 150, &mut out).unwrap_err();
    assert!(fault.reason.contains("identity changed"), "{fault:?}");
    let progress = std::sync::atomic::AtomicU32::new(0);
    let report = |done: u32, _: u32| {
        progress.store(done, std::sync::atomic::Ordering::Relaxed);
    };
    let refreshed = super::super::stream_disc(
        &path,
        &ImportOptions::new().with_progress(&report),
        &streaming,
    )
    .unwrap();
    assert_eq!(refreshed.fingerprint(), good.fingerprint());
    assert!(
        progress.load(std::sync::atomic::Ordering::Relaxed) > 0,
        "header SHA-1 change reused cache"
    );
    let cancel = || true;
    assert_eq!(
        super::super::stream_disc(&path, &ImportOptions::cancelling(&cancel), &streaming)
            .err()
            .unwrap()
            .kind(),
        ErrorKind::Cancelled
    );
}

#[test]
fn large_sparse_chd_stays_in_hunk_cache_bound_and_evicts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sparse.chd");
    let units = 300_000;
    synthetic(
        &path,
        &[&AUDIO.replace("FRAMES:4", &format!("FRAMES:{units}"))],
        units,
    );
    // The >700 MiB logical file is sparse; no corpus or large temporary Vec.
    let mut file = File::open(&path).unwrap();
    let h = header(&mut file, &path).unwrap();
    let (built, tracks) = layout(&mut file, &path, &h).unwrap();
    let source = Source {
        ram: None,
        path: path.clone(),
        size: file.metadata().unwrap().len(),
        header_sha1: h.sha1().unwrap(),
        shape: structure(&mut file, &path, &h).unwrap(),
        hunk_bytes: h.hunk_size(),
        built,
        tracks,
        cache: Mutex::new(Hunks::default()),
        fingerprint: [1; 32],
        digest: [1; 32],
        evidence_digest: [1; 32],
        data_track: DataTrackHashes::default(),
        sidecar: None,
    };
    for unit in (0..units).step_by(4) {
        let bytes = source.hunk(unit + 150, unit).unwrap();
        assert!(bytes.iter().all(|&byte| byte == 0));
        assert!(source.cache.lock().unwrap().bytes <= FRAME_CACHE_BYTES);
    }
    assert!(!source.cache.lock().unwrap().blocks.contains_key(&0));
    assert!(source.hunk(150, 0).unwrap().iter().all(|&byte| byte == 0));
    assert!(source.cache.lock().unwrap().blocks.contains_key(&0));
}

#[test]
fn unset_header_sha1_cannot_reuse_an_identity_cache_entry() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unset.chd");
    synthetic(&path, &[AUDIO], 4);
    let mut bytes = fs::read(&path).unwrap();
    bytes[84..104].fill(0);
    fs::write(&path, &bytes).unwrap();
    let streaming = StreamOptions {
        cache_dir: Some(dir.path().join("cache")),
        ..StreamOptions::default()
    };
    let first = super::super::stream_disc(&path, &ImportOptions::new(), &streaming).unwrap();
    bytes[4 * UNIT as usize] = 1;
    fs::write(&path, bytes).unwrap();
    let second = super::super::stream_disc(&path, &ImportOptions::new(), &streaming).unwrap();
    assert_ne!(first.fingerprint(), second.fingerprint());
    assert!(!streaming.cache_dir.as_ref().unwrap().exists());
}

#[test]
fn map_validation_refuses_malformed_entries() {
    let hunk = 8 * UNIT;
    let cd = [u32::from_be_bytes(*b"cdlz"), 0, 0, 0];
    let size = 1 << 20;
    let good = Entry::Codec {
        slot: 0,
        offset: 4096,
        length: 1000,
    };
    assert!(validate_map(&[good, Entry::Copy { hunk: 0 }], hunk, cd, size).is_ok());
    // ecc (1) + complen (2) bytes leave no room for compressed data.
    for (entries, reason) in [
        (
            vec![Entry::Codec {
                slot: 0,
                offset: 4096,
                length: 3,
            }],
            "compressed length",
        ),
        (
            vec![Entry::Codec {
                slot: 0,
                offset: 4096,
                length: hunk + 4,
            }],
            "compressed length",
        ),
        (
            vec![Entry::Codec {
                slot: 1,
                offset: 4096,
                length: 1000,
            }],
            "codec slot",
        ),
        (
            vec![Entry::Codec {
                slot: 0,
                offset: size - 10,
                length: 1000,
            }],
            "outside CHD",
        ),
        (vec![Entry::Stored { offset: size - 10 }], "outside CHD"),
        // A self cycle would recurse in the dependency until the stack overflows.
        (
            vec![Entry::Copy { hunk: 1 }, Entry::Copy { hunk: 0 }],
            "self reference",
        ),
        (vec![Entry::Copy { hunk: 0 }], "self reference"),
        (
            vec![good, Entry::Copy { hunk: 0 }, Entry::Copy { hunk: 1 }],
            "self reference",
        ),
        (vec![good, Entry::Parent], "parent"),
        (vec![good, Entry::Copy { hunk: 1 }], "self reference"),
        (vec![Entry::Other(7)], "unsupported hunk type"),
    ] {
        let error = validate_map(&entries, hunk, cd, size).unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
}

#[test]
fn oversized_compressed_map_header_is_refused_before_allocation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("map.chd");
    synthetic(&path, &[AUDIO], 4);
    let mut bytes = fs::read(&path).unwrap();
    bytes[16..20].copy_from_slice(b"cdlz");
    bytes[124..128].copy_from_slice(&u32::MAX.to_be_bytes());
    fs::write(&path, bytes).unwrap();
    let error = open(&path).err().expect("refusal");
    assert!(error.detail().contains("compressed map length"), "{error}");
}

#[test]
fn truncated_uncompressed_chd_is_refused_or_faults() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("short.chd");
    let track = AUDIO.replace("FRAMES:4", "FRAMES:8");
    synthetic(&path, &[&track], 8);
    let full = fs::metadata(&path).unwrap().len();
    let hunk = u64::from(4 * UNIT);
    // At admission: the last hunk would extend past the end of the file.
    let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_len(full - hunk / 2).unwrap();
    let error = open(&path).err().expect("refusal");
    assert!(error.detail().contains("outside CHD"), "{error}");
    // During play: an open decoder that meets a short read faults instead of
    // returning zero-filled sectors.
    file.set_len(full).unwrap();
    let disc = open(&path).unwrap();
    let mut out = Frame::default();
    FrameSource::read(disc.toc(), 150, &mut out).unwrap();
    file.set_len(full - hunk / 2).unwrap();
    let fault = FrameSource::read(disc.toc(), 154, &mut out).unwrap_err();
    assert!(fault.reason.contains("short read"), "{fault:?}");
}

#[test]
fn metadata_edit_with_unchanged_header_sha1_changes_identity_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edit.chd");
    let data =
        "TRACK:1 TYPE:MODE1_RAW SUBTYPE:NONE FRAMES:4 PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:0";
    synthetic(&path, &[AUDIO], 4);
    let streaming = StreamOptions {
        read_ahead: false,
        cache_dir: Some(dir.path().join("cache")),
        ..StreamOptions::default()
    };
    let first = super::super::stream_disc(&path, &ImportOptions::new(), &streaming).unwrap();
    // The authored header SHA-1 stays 0x5a.. (the reader never verifies it)
    // and the padded file size is unchanged; only the track metadata differs.
    let before = fs::read(&path).unwrap();
    synthetic(&path, &[data], 4);
    let after = fs::read(&path).unwrap();
    assert_eq!(before.len(), after.len());
    assert_eq!(before[84..104], after[84..104]);
    let second = super::super::stream_disc(&path, &ImportOptions::new(), &streaming).unwrap();
    assert_ne!(first.fingerprint(), second.fingerprint());
    assert!(second.manifest().tracks[0].data);
}

#[test]
fn stored_subcode_keeps_synthesized_pq_unless_q_crc_validates() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("q.chd");
    synthetic(
        &path,
        &[&AUDIO.replace("SUBTYPE:NONE", "SUBTYPE:RW_RAW")],
        4,
    );
    let synthesized = {
        let disc = open(&path).unwrap();
        let mut out = Frame::default();
        // All-zero stored subcode: Q CRC fails, so P/Q stay synthesized.
        FrameSource::read(disc.toc(), 150, &mut out).unwrap();
        out.subcode
    };
    let mut bytes = fs::read(&path).unwrap();
    let at = 4 * UNIT as usize + SECTOR;
    // A Q channel claiming pre-emphasis (CONTROL 1) with a broken CRC, plus
    // R–W content.
    let mut stored = synthesized;
    stored[0] |= 0x40; // flip the first Q bit, invalidating the CRC
    for (i, byte) in stored.iter_mut().enumerate() {
        *byte = (*byte & 0xc0) | (u8::try_from(i).unwrap() & 0x3f);
    }
    assert!(!q_valid(&stored));
    bytes[at..at + 96].copy_from_slice(&stored);
    fs::write(&path, &bytes).unwrap();
    let disc = open(&path).unwrap();
    let mut out = Frame::default();
    FrameSource::read(disc.toc(), 150, &mut out).unwrap();
    assert_eq!(disc.manifest().tracks[0].control, 0);
    for (i, (got, synth)) in out.subcode.iter().zip(&synthesized).enumerate() {
        assert_eq!(got & 0xc0, synth & 0xc0, "P/Q symbol {i}");
        assert_eq!(
            got & 0x3f,
            u8::try_from(i).unwrap() & 0x3f,
            "R-W symbol {i}"
        );
    }
    // With a valid stored Q, the file's P/Q are used.
    let mut valid = synthesized;
    for (i, byte) in valid.iter_mut().enumerate() {
        *byte = (*byte & 0xc0) | (u8::try_from(i).unwrap() & 0x3f) | 0x80;
    }
    assert!(q_valid(&valid));
    bytes[at..at + 96].copy_from_slice(&valid);
    fs::write(&path, &bytes).unwrap();
    let disc = open(&path).unwrap();
    FrameSource::read(disc.toc(), 150, &mut out).unwrap();
    assert_eq!(out.subcode, valid);
}

#[test]
fn decoder_panic_on_malformed_compressed_hunk_is_a_media_fault() {
    let dir = tempfile::tempdir().unwrap();
    let cue = dir.path().join("flat.cue");
    fs::write(dir.path().join("flat.bin"), vec![0x11; 24 * SECTOR]).unwrap();
    fs::write(
        &cue,
        "FILE \"flat.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    )
    .unwrap();
    let path = dir.path().join("flat.chd");
    if !chdman(&cue, &path, "cdzl") {
        return;
    }
    let streaming = StreamOptions {
        read_ahead: false,
        cache_dir: Some(dir.path().join("cache")),
        ..StreamOptions::default()
    };
    let good = super::super::stream_disc(&path, &ImportOptions::new(), &streaming).unwrap();
    let chd = Chd::open(File::open(&path).unwrap(), None).unwrap();
    let hunk = chd.header().hunk_size();
    let header = (hunk / UNIT).div_ceil(8) as usize;
    let offset = chd
        .map()
        .iter()
        .find_map(|entry| match entry {
            MapEntry::V5Compressed(e)
                if matches!(e.hunk_type().unwrap(), CompressionTypeV5::CompressionType0) =>
            {
                Some(usize::try_from(e.block_offset()).unwrap())
            }
            _ => None,
        })
        .expect("codec hunk");
    let original = fs::read(&path).unwrap();
    let mut corrupt = original.clone();
    // An in-hunk sector length beyond the compressed block makes the
    // dependency slice out of bounds. The hunk CRC is checked only afterwards.
    corrupt[offset + header..offset + header + 2].copy_from_slice(&[0xff, 0xff]);
    fs::write(&path, &corrupt).unwrap();
    let cached = super::super::stream_disc(&path, &ImportOptions::new(), &streaming).unwrap();
    assert_eq!(cached.fingerprint(), good.fingerprint());
    let mut out = Frame::default();
    let panicked = (0..cached.manifest().lead_out).find_map(|frame| {
        FrameSource::read(cached.toc(), frame, &mut out)
            .err()
            .filter(|f| f.reason.contains("panicked"))
    });
    assert!(panicked.is_some(), "no decoder panic was caught");
    fs::write(&path, original).unwrap();
    for frame in 0..cached.manifest().lead_out {
        FrameSource::read(cached.toc(), frame, &mut out).unwrap();
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn ngcd_evidence_view_distinguishes_raw_cooked_subcode_and_preserves_user_hash() {
    use top_core::{IndexEvidence, MainChannelEvidence, SubcodeEvidence};

    let dir = tempfile::tempdir().unwrap();
    let sectors = 16u32;

    // Build 4 deterministic Mode 1 payloads and their corresponding 2352-byte raw sectors.
    let mut cooked = Vec::with_capacity(sectors as usize * 2048);
    let mut raw = Vec::with_capacity(sectors as usize * 2352);
    for lba in 0..sectors {
        let mut user = [0u8; 2048];
        user[0..4].copy_from_slice(&lba.to_be_bytes());
        user[4] = 0x5a;
        cooked.extend_from_slice(&user);

        let abs = 150 + lba;
        let sec = coding::cook_mode1(&user, abs).unwrap();
        raw.extend_from_slice(&sec);
    }

    let raw_bin = dir.path().join("raw.bin");
    let raw_cue = dir.path().join("raw.cue");
    let raw_idx_cue = dir.path().join("raw_idx.cue");
    let cooked_bin = dir.path().join("cooked.bin");
    let cooked_cue = dir.path().join("cooked.cue");
    fs::write(&raw_bin, &raw).unwrap();
    fs::write(&cooked_bin, &cooked).unwrap();
    fs::write(
        &raw_cue,
        "FILE \"raw.bin\" BINARY\n  TRACK 01 MODE1/2352\n    INDEX 01 00:00:00\n",
    )
    .unwrap();
    fs::write(
        &raw_idx_cue,
        "FILE \"raw.bin\" BINARY\n  TRACK 01 MODE1/2352\n    INDEX 01 00:00:00\n    INDEX 02 00:00:02\n",
    )
    .unwrap();
    fs::write(
        &cooked_cue,
        "FILE \"cooked.bin\" BINARY\n  TRACK 01 MODE1/2048\n    INDEX 01 00:00:00\n",
    )
    .unwrap();

    let opts = ImportOptions::new();
    let stream_opts = StreamOptions {
        cache_dir: Some(dir.path().join("identity-cache")),
        ..StreamOptions::default()
    };

    let raw_disc = super::super::stream_disc(&raw_cue, &opts, &stream_opts)
        .unwrap()
        .ngcd_media()
        .unwrap();
    let raw_res = crate::import_cue(&raw_cue, &opts)
        .unwrap()
        .ngcd_media()
        .unwrap();
    let raw_idx_disc = super::super::stream_disc(&raw_idx_cue, &opts, &stream_opts)
        .unwrap()
        .ngcd_media()
        .unwrap();
    let cooked_disc = super::super::stream_disc(&cooked_cue, &opts, &stream_opts)
        .unwrap()
        .ngcd_media()
        .unwrap();

    // Streaming and resident raw CUE agree on all digests.
    assert_eq!(raw_disc.identity(), raw_res.identity());
    assert_eq!(raw_disc.evidence_digest(), raw_res.evidence_digest());
    assert_eq!(
        raw_disc.data_track_user_sha256(),
        raw_res.data_track_user_sha256()
    );
    let expected_raw = Some(sha1::Sha1::digest(&raw).into());
    assert_eq!(raw_disc.data_track_raw_sha1(), expected_raw);
    assert_eq!(raw_res.data_track_raw_sha1(), expected_raw);
    let reopened_raw = super::super::stream_disc(&raw_cue, &opts, &stream_opts).unwrap();
    assert_eq!(reopened_raw.data_track_raw_sha1(), expected_raw);

    // Raw vs cooked: identical data-track user-byte SHA-256, distinct evidence and Disc identity.
    assert_eq!(
        raw_disc.data_track_user_sha256(),
        cooked_disc.data_track_user_sha256()
    );
    assert_eq!(cooked_disc.data_track_raw_sha1(), None);
    assert_ne!(raw_disc.evidence_digest(), cooked_disc.evidence_digest());
    assert_ne!(raw_disc.identity(), cooked_disc.identity());
    assert_eq!(
        raw_disc.sector_evidence(150).unwrap().main,
        MainChannelEvidence::SuppliedRaw
    );
    assert_eq!(
        cooked_disc.sector_evidence(150).unwrap().main,
        MainChannelEvidence::ReconstructedCooked
    );

    // Explicit CUE INDEX 02 captured as AuthoredLayout(2) and changes evidence digest.
    assert_eq!(
        raw_idx_disc.sector_evidence(152).unwrap().index,
        IndexEvidence::AuthoredLayout(2)
    );
    assert_ne!(raw_disc.evidence_digest(), raw_idx_disc.evidence_digest());
    assert_eq!(
        raw_disc.data_track_user_sha256(),
        raw_idx_disc.data_track_user_sha256()
    );

    // Equivalent raw CHD shares user hash, evidence digest, and NGCD identity with raw CUE/BIN.
    let chd_path = dir.path().join("raw.chd");
    if chdman(&raw_cue, &chd_path, "cdlz") {
        let chd_disc = super::super::stream_disc(&chd_path, &opts, &stream_opts)
            .unwrap()
            .ngcd_media()
            .unwrap();
        assert_eq!(
            chd_disc.data_track_user_sha256(),
            raw_disc.data_track_user_sha256()
        );
        assert_eq!(chd_disc.data_track_raw_sha1(), expected_raw);
        let reopened_chd = super::super::stream_disc(&chd_path, &opts, &stream_opts).unwrap();
        assert_eq!(reopened_chd.data_track_raw_sha1(), expected_raw);
        assert_eq!(chd_disc.evidence_digest(), raw_disc.evidence_digest());
        assert_eq!(chd_disc.identity(), raw_disc.identity());
        assert_eq!(
            chd_disc.sector_evidence(150).unwrap().subcode,
            SubcodeEvidence::Synthesized
        );
    }

    // Synthetic CHD with invalid Q vs valid Q vs no subcode have distinct evidence digests.
    let mut unit_no_sub = vec![0u8; sectors as usize * UNIT as usize];
    for lba in 0..sectors as usize {
        unit_no_sub[lba * UNIT as usize..lba * UNIT as usize + 2352]
            .copy_from_slice(&raw[lba * 2352..(lba + 1) * 2352]);
    }
    let chd_none = dir.path().join("none.chd");
    let chd_badq = dir.path().join("badq.chd");
    let chd_goodq = dir.path().join("goodq.chd");
    let track_meta_none = "TRACK:1 TYPE:MODE1_RAW SUBTYPE:NONE FRAMES:16 PAD:0 PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:0";
    let track_meta_rw = "TRACK:1 TYPE:MODE1_RAW SUBTYPE:RW_RAW FRAMES:16 PAD:0 PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:0";
    synthetic_with_data(&chd_none, &[track_meta_none], &unit_no_sub);

    let mut unit_badq = unit_no_sub.clone();
    // Corrupt Q bits (bit 6 = 0x40 in subchannel bytes) so Q CRC fails.
    unit_badq[2352..2352 + 8].fill(0x40);
    synthetic_with_data(&chd_badq, &[track_meta_rw], &unit_badq);

    let mut unit_goodq = unit_no_sub;
    for lba in 0..sectors {
        let abs = 150 + lba;
        let bcd = |n: u32| u8::try_from(((n / 10) << 4) + n % 10).unwrap();
        let mut q = [
            0x41,
            0x01,
            0x01,
            bcd(lba / 4500),
            bcd((lba / 75) % 60),
            bcd(lba % 75),
            0x00,
            bcd(abs / 4500),
            bcd((abs / 75) % 60),
            bcd(abs % 75),
            0,
            0,
        ];
        let mut crc = 0u16;
        for &b in &q[..10] {
            crc ^= u16::from(b) << 8;
            for _ in 0..8 {
                crc = if crc & 0x8000 != 0 {
                    (crc << 1) ^ 0x1021
                } else {
                    crc << 1
                };
            }
        }
        let inv = !crc;
        let [hi, lo] = inv.to_be_bytes();
        q[10] = hi;
        q[11] = lo;
        let base = lba as usize * UNIT as usize + 2352;
        for (bi, &byte) in q.iter().enumerate() {
            for bit in 0..8 {
                if (byte >> (7 - bit)) & 1 != 0 {
                    unit_goodq[base + bi * 8 + bit] |= 0x40;
                }
            }
        }
    }
    synthetic_with_data(&chd_goodq, &[track_meta_rw], &unit_goodq);

    // The synthetic CHDs share a placeholder header hash.
    let uncached = StreamOptions::default();
    let d_none = super::super::stream_disc(&chd_none, &opts, &uncached)
        .unwrap()
        .ngcd_media()
        .unwrap();
    let d_badq = super::super::stream_disc(&chd_badq, &opts, &uncached)
        .unwrap()
        .ngcd_media()
        .unwrap();
    let d_goodq = super::super::stream_disc(&chd_goodq, &opts, &uncached)
        .unwrap()
        .ngcd_media()
        .unwrap();

    assert_eq!(
        d_none.sector_evidence(150).unwrap().subcode,
        SubcodeEvidence::Synthesized
    );
    assert!(matches!(
        d_badq.sector_evidence(150).unwrap().subcode,
        SubcodeEvidence::SuppliedInvalidQ(_)
    ));
    assert!(matches!(
        d_goodq.sector_evidence(150).unwrap().subcode,
        SubcodeEvidence::SuppliedValidQ(_)
    ));
    assert_ne!(d_none.evidence_digest(), d_badq.evidence_digest());
    assert_ne!(d_badq.evidence_digest(), d_goodq.evidence_digest());
    assert_ne!(d_none.evidence_digest(), d_goodq.evidence_digest());
    assert_eq!(
        d_none.data_track_user_sha256(),
        d_goodq.data_track_user_sha256()
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn cooked_iso_desktop_and_libretro_share_identity_and_diagnose_protection_on() {
    use std::num::NonZeroU64;
    use top_core::ngcd::prelude::*;
    use top_core::{
        MainChannelEvidence, Play, RunOutcome, System, Time,
        ngcd::{
            Board, CdSpeed, Firmware, NgcdOptions, Profile, ProtectionMode, ProtectionRules,
            Region, SYSTEM_ROM_LEN, ZOOM_ROM_LEN,
        },
    };

    let dir = tempfile::tempdir().unwrap();
    let sectors = 16u32;
    let mut iso_bytes = Vec::with_capacity(sectors as usize * 2048);
    for lba in 0..sectors {
        let mut user = [0u8; 2048];
        user[0..4].copy_from_slice(&lba.to_be_bytes());
        user[4] = 0x3c;
        iso_bytes.extend_from_slice(&user);
    }
    let iso_path = dir.path().join("sample.iso");
    fs::write(&iso_path, &iso_bytes).unwrap();

    // Desktop streaming path vs libretro resident cooked-ISO path.
    let desktop =
        super::super::stream_disc(&iso_path, &ImportOptions::new(), &StreamOptions::default())
            .unwrap();
    let libretro = crate::import_cooked_iso(&iso_bytes).unwrap();

    assert_eq!(
        desktop.ngcd_evidence_digest(),
        libretro.ngcd_evidence_digest()
    );
    assert_eq!(
        desktop.data_track_user_sha256(),
        libretro.data_track_user_sha256()
    );
    let desktop_disc = desktop.ngcd_media().unwrap();
    let libretro_disc = libretro.ngcd_media().unwrap();
    assert_eq!(
        desktop_disc.evidence_digest(),
        libretro_disc.evidence_digest()
    );
    assert_eq!(
        desktop_disc.data_track_user_sha256(),
        libretro_disc.data_track_user_sha256()
    );
    assert_eq!(desktop_disc.identity(), libretro_disc.identity());
    assert_eq!(
        libretro_disc.sector_evidence(150).unwrap().main,
        MainChannelEvidence::ReconstructedCooked
    );

    // Boot libretro's cooked ISO under Protection On and run a correction-bypassed read.
    // Guest 68000 stub: write DEC AR=10, CTRL0=$84 (DECEN|WRRQ, ECOR=0), send Play MSF 00:02:00, STOP.
    let mut rom = vec![0u8; SYSTEM_ROM_LEN];
    rom[..8].copy_from_slice(&[0x00, 0x10, 0xd0, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    let mut code: Vec<u16> = vec![
        0x13fc, 0x000a, 0x00ff, 0x0101, // move.b #10, $ff0101 (AR = CTRL0)
        0x13fc, 0x0084, 0x00ff, 0x0103, // move.b #$84, $ff0103 (DECEN|WRRQ, ECOR=0)
    ];
    let mut cmd = [3u8, 0, 0, 0, 0, 2, 0, 0, 0, 0];
    cmd[9] = !(cmd[..9].iter().sum::<u8>() + 5) & 15;
    for nib in cmd {
        code.extend_from_slice(&[
            0x13fc,
            u16::from(nib),
            0x00ff,
            0x0163, // move.b #nib, $ff0163
            0x13fc,
            0x0001,
            0x00ff,
            0x0165, // move.b #1, $ff0165 (strobe)
        ]);
    }
    code.extend_from_slice(&[0x4e72, 0x2700]); // stop #$2700
    for (slot, word) in rom[0x100..].as_chunks_mut::<2>().0.iter_mut().zip(code) {
        *slot = word.to_be_bytes();
    }
    let firmware = Firmware::from_normalized(
        rom.into_boxed_slice(),
        vec![0u8; ZOOM_ROM_LEN].into_boxed_slice(),
    )
    .unwrap();
    let mut system = System::ngcd_boot_with_options(
        Profile {
            board: Board::Cdz,
            region: Region::Japan,
        },
        firmware,
        None,
        NonZeroU64::MIN,
        Box::new([libretro_disc]),
        Some(0),
        NgcdOptions {
            speed: CdSpeed::Native,
            protection: ProtectionMode::On,
            rules: ProtectionRules::builtin(),
        },
    )
    .unwrap();
    let mut slot = system.slot();
    let target = Time::ngcd(CdSpeed::Native.data_period(Board::Cdz) * 2);
    assert!(matches!(
        system.run_until(&mut Play, target, &mut slot),
        RunOutcome::Reached(cut) if cut == target
    ));
    let status = system.ngcd_protection_status();
    assert!(status.any_evidence_unavailable());
    let diag = status
        .last_evidence_unavailable
        .expect("expected RawMainChannelParity unavailable diagnostic");
    // Layer 2 = NgcdProtectionLayer::RawMainChannelParity (bit 1 = 0x02).
    assert_eq!(diag.layer, 2);
    assert_ne!(status.unavailable_layers & 0x02, 0);
}

#[test]
fn library_probe_does_not_decode_an_unrelated_chd_hunk() {
    use crate::{DiscFamily, DiscIdentification, identify_disc, probe_disc_file};

    let dir = tempfile::tempdir().unwrap();
    let cue = dir.path().join("listed.cue");
    let path = dir.path().join("listed.chd");
    let mut random = 0x5d7e_91af_u32;
    let mut sectors = vec![0; 40 * 2048];
    for byte in &mut sectors {
        random ^= random << 13;
        random ^= random >> 17;
        random ^= random << 5;
        *byte = random.to_le_bytes()[0];
    }
    sectors[..14].copy_from_slice(b"SEGADISCSYSTEM");
    sectors[16 * 2048..17 * 2048].fill(0);
    fs::write(dir.path().join("listed.bin"), sectors).unwrap();
    fs::write(
        &cue,
        "FILE \"listed.bin\" BINARY\nTRACK 01 MODE1/2048\nINDEX 01 00:00:00\n",
    )
    .unwrap();
    if !chdman(&cue, &path, "cdzl") {
        return;
    }
    let full = open(&path).unwrap();
    let options = ImportOptions::new();
    let evidence = probe_disc_file(&path, &options).unwrap().evidence;
    assert_eq!(evidence, identify_disc(Some(&full)).unwrap());
    assert_eq!(
        evidence.identification,
        DiscIdentification::Identified(DiscFamily::Sega)
    );

    let chd = Chd::open(File::open(&path).unwrap(), None).unwrap();
    let MapEntry::V5Compressed(last) = chd.map().iter().last().unwrap() else {
        panic!("expected a compressed CHD map");
    };
    let mut corrupt = fs::read(&path).unwrap();
    let offset = usize::try_from(last.block_offset()).unwrap();
    corrupt[offset] ^= 0x80;
    fs::write(&path, corrupt).unwrap();

    assert!(open(&path).is_err());
    assert_eq!(probe_disc_file(&path, &options).unwrap().evidence, evidence);
}

#[test]
fn library_probe_identifies_3do_chd_with_open_parity() {
    use crate::{DiscFamily, DiscIdentification, identify_disc, operafs, probe_disc_file};

    let dir = tempfile::tempdir().unwrap();
    let cue = dir.path().join("opera.cue");
    let path = dir.path().join("opera.chd");
    let mut sectors = vec![0u8; 40 * 2048];
    sectors[0x00] = operafs::LABEL_RECORD_TYPE;
    sectors[0x01..0x06].copy_from_slice(&operafs::LABEL_SYNC);
    sectors[0x06] = operafs::LABEL_VERSION;
    sectors[0x28..0x2E].copy_from_slice(b"CHD3DO");
    sectors[0x48..0x4C].copy_from_slice(&0x003D_0002_u32.to_be_bytes());
    sectors[0x4C..0x50].copy_from_slice(&operafs::VOLUME_BLOCK_BYTES.to_be_bytes());
    sectors[0x50..0x54].copy_from_slice(&40_u32.to_be_bytes());
    sectors[0x54..0x58].copy_from_slice(&1_u32.to_be_bytes());
    sectors[0x58..0x5C].copy_from_slice(&1_u32.to_be_bytes());
    sectors[0x5C..0x60].copy_from_slice(&operafs::VOLUME_BLOCK_BYTES.to_be_bytes());
    sectors[0x60..0x64].copy_from_slice(&0_u32.to_be_bytes());
    sectors[0x64..0x68].copy_from_slice(&1_u32.to_be_bytes());
    // Empty single-block root directory at sector 1.
    let root = &mut sectors[2048..4096];
    root[0x00..0x04].copy_from_slice(&(-1_i32).to_be_bytes());
    root[0x04..0x08].copy_from_slice(&(-1_i32).to_be_bytes());
    let header_len = u32::try_from(operafs::DIR_HEADER_BYTES).unwrap();
    root[0x0C..0x10].copy_from_slice(&header_len.to_be_bytes());
    root[0x10..0x14].copy_from_slice(&header_len.to_be_bytes());
    fs::write(dir.path().join("opera.bin"), sectors).unwrap();
    fs::write(
        &cue,
        "FILE \"opera.bin\" BINARY\nTRACK 01 MODE1/2048\nINDEX 01 00:00:00\n",
    )
    .unwrap();
    if !chdman(&cue, &path, "cdzl") {
        return;
    }
    let full = open(&path).unwrap();
    let evidence = probe_disc_file(&path, &ImportOptions::new())
        .unwrap()
        .evidence;
    assert_eq!(evidence, identify_disc(Some(&full)).unwrap());
    assert_eq!(
        evidence.identification,
        DiscIdentification::Identified(DiscFamily::Tdo)
    );
    assert!(evidence.opera.is_valid());
}

#[test]
fn preloaded_chd_opens_uncached_hunks_after_source_removal() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("preload.chd");
    let track = AUDIO.replace("FRAMES:4", "FRAMES:8");
    let mut data = vec![0; 8 * UNIT as usize];
    data[7 * UNIT as usize] = 0x42;
    synthetic_with_data(&path, &[&track], &data);
    let options = ImportOptions::new();
    let mut policy = StreamOptions {
        cache_dir: Some(dir.path().join("identities")),
        ..StreamOptions::default()
    };
    let streamed = crate::stream_disc(&path, &options, &policy).unwrap();
    let mut expected = Frame::default();
    streamed.toc().read_frame(157, &mut expected).unwrap();
    policy.preload = Some(crate::GamePreload::default());
    let ram = crate::stream_disc(&path, &options, &policy).unwrap();
    assert_eq!(ram.fingerprint(), streamed.fingerprint());
    assert_eq!(ram.toc().media_digest(), streamed.toc().media_digest());
    drop(streamed);
    fs::remove_file(path).unwrap();
    let mut actual = Frame::default();
    ram.toc().read_frame(157, &mut actual).unwrap();
    assert_frame(&expected, &actual);
}

fn chd_crc16(bytes: &[u8]) -> u16 {
    let mut crc = 0xffffu16;
    for &byte in bytes {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            let polynomial = if crc & 0x8000 != 0 { 0x1021 } else { 0 };
            crc = (crc << 1) ^ polynomial;
        }
    }
    crc
}

// Build a standards-compliant RFC 8878 Zstandard frame using RLE blocks for
// repeated byte runs and raw blocks for literal spans (no external encoder).
pub(super) fn zstd_frame(input: &[u8]) -> Vec<u8> {
    const MAX_BLOCK: usize = 128 * 1024;
    let mut out = Vec::new();
    out.extend_from_slice(&0xFD2F_B528_u32.to_le_bytes());
    // FCS_Flag = 2 (4-byte exact size), Single_Segment_Flag = 1.
    out.push(0b1010_0000);
    out.extend_from_slice(&u32::try_from(input.len()).unwrap().to_le_bytes());

    let mut pos = 0;
    while pos < input.len() {
        let rest = &input[pos..];
        let byte = rest[0];
        let run = rest
            .iter()
            .take(MAX_BLOCK)
            .take_while(|&&b| b == byte)
            .count();
        if run >= 8 {
            let last = u32::from(pos + run == input.len());
            let header = last | (1 << 1) | (u32::try_from(run).unwrap() << 3);
            out.extend_from_slice(&header.to_le_bytes()[..3]);
            out.push(byte);
            pos += run;
        } else {
            let mut end = pos + run;
            while end < input.len() && end - pos < MAX_BLOCK {
                let b = input[end];
                let next_run = input[end..].iter().take(8).take_while(|&&x| x == b).count();
                if next_run >= 8 {
                    break;
                }
                end += next_run;
            }
            let len = end - pos;
            let last = u32::from(end == input.len());
            let header = last | (u32::try_from(len).unwrap() << 3);
            out.extend_from_slice(&header.to_le_bytes()[..3]);
            out.extend_from_slice(&input[pos..end]);
            pos = end;
        }
    }
    if input.is_empty() {
        out.extend_from_slice(&1u32.to_le_bytes()[..3]);
    }
    out
}

fn cdzs_hunk<const FRAMES: usize>(raw: &[u8], strip_ecc_mask: u8) -> Vec<u8> {
    assert_eq!(raw.len(), FRAMES * UNIT as usize);
    assert!(FRAMES <= 8);
    let mut main = Vec::with_capacity(FRAMES * SECTOR);
    let mut sub = Vec::with_capacity(FRAMES * 96);
    for (frame, unit) in raw.as_chunks::<{ UNIT as usize }>().0.iter().enumerate() {
        let mut sector = [0u8; SECTOR];
        sector.copy_from_slice(&unit[..SECTOR]);
        if (strip_ecc_mask >> frame) & 1 != 0 {
            // Strip sync header and Mode 1 P/Q ECC parity so CdZstdCodec must regenerate them.
            sector[..12].fill(0);
            sector[2076..SECTOR].fill(0);
        }
        main.extend_from_slice(&sector);
        sub.extend_from_slice(&unit[SECTOR..]);
    }
    let main_zstd = zstd_frame(&main);
    let sub_zstd = zstd_frame(&sub);
    let mut out = vec![strip_ecc_mask];
    out.extend_from_slice(&u16::try_from(main_zstd.len()).unwrap().to_be_bytes());
    out.extend(main_zstd);
    out.extend(sub_zstd);
    out
}

fn pack_cdzs_chd<const FRAMES: usize>(
    codecs: [[u8; 4]; 4],
    tracks: &[&str],
    hunks: &[(&[u8], u8)],
) -> Vec<u8> {
    let hunk_bytes = FRAMES * UNIT as usize;
    assert_eq!(hunks.len() % 2, 0);
    let mut file = vec![0u8; 124];
    file[..8].copy_from_slice(b"MComprHD");
    file[8..12].copy_from_slice(&124u32.to_be_bytes());
    file[12..16].copy_from_slice(&5u32.to_be_bytes());
    for (slot, tag) in codecs.iter().enumerate() {
        file[16 + slot * 4..20 + slot * 4].copy_from_slice(tag);
    }
    file[32..40].copy_from_slice(&((hunks.len() * hunk_bytes) as u64).to_be_bytes());
    file[56..60].copy_from_slice(&u32::try_from(hunk_bytes).unwrap().to_be_bytes());
    file[60..64].copy_from_slice(&UNIT.to_be_bytes());
    file[84..104].fill(0x5a);

    // Flat 4-bit Huffman table for the 16 CHD v5 map entry types.
    let mut map = vec![0x44u8; 8 + hunks.len() / 2];
    let mut entries = Vec::new();
    let mut values = Vec::new();
    for (index, &(raw, ecc_mask)) in hunks.iter().enumerate() {
        let compressed = cdzs_hunk::<FRAMES>(raw, ecc_mask);
        assert!(
            compressed.len() < hunk_bytes,
            "synthetic cdzs hunk must compress smaller than raw hunk"
        );
        let offset = file.len() as u64;
        let length = u16::try_from(compressed.len()).unwrap();
        let crc = chd_crc16(raw);
        file.extend(compressed);
        values.extend_from_slice(&length.to_be_bytes());
        values.extend_from_slice(&crc.to_be_bytes());

        // Codec slot 0 (`cdzs`).
        let kind = 0u8;
        if index.is_multiple_of(2) {
            map[8 + index / 2] = kind << 4;
        } else {
            map[8 + index / 2] |= kind;
        }
        entries.extend_from_slice(&[kind, 0]);
        entries.extend_from_slice(&length.to_be_bytes());
        entries.extend_from_slice(&offset.to_be_bytes()[2..]);
        entries.extend_from_slice(&crc.to_be_bytes());
    }
    map.extend(values);

    let meta_offset = file.len() as u64;
    file[48..56].copy_from_slice(&meta_offset.to_be_bytes());
    for (index, row) in tracks.iter().enumerate() {
        let length = u32::try_from(row.len() + 1).unwrap();
        let next = if index + 1 == tracks.len() {
            0
        } else {
            file.len() as u64 + 16 + u64::from(length)
        };
        file.extend_from_slice(b"CHT2");
        file.extend_from_slice(&(0x0100_0000 | length).to_be_bytes());
        file.extend_from_slice(&next.to_be_bytes());
        file.extend_from_slice(row.as_bytes());
        file.push(0);
    }

    let map_offset = file.len() as u64;
    file[40..48].copy_from_slice(&map_offset.to_be_bytes());
    file.extend_from_slice(&u32::try_from(map.len()).unwrap().to_be_bytes());
    file.extend_from_slice(&124u64.to_be_bytes()[2..]);
    file.extend_from_slice(&chd_crc16(&entries).to_be_bytes());
    file.extend_from_slice(&[16, 16, 0, 0]);
    file.extend(map);
    file
}

fn cdzs_two_track_layout() -> Vec<BuiltTrack> {
    vec![
        BuiltTrack {
            number: 1,
            control: 4,
            data: true,
            mode2: false,
            start: 0,
            index_one: 150,
            indices: vec![
                IndexPoint {
                    number: 0,
                    absolute: 0,
                },
                IndexPoint {
                    number: 1,
                    absolute: 150,
                },
            ],
            pregap: 150,
            declared_pregap: None,
            virtual_status: top_core::CdRawStatus::Synthesized,
            stored_gap: 0,
            program: 4,
            postgap: 0,
            file_index: 0,
            stored_frame: 0,
        },
        BuiltTrack {
            number: 2,
            control: 0,
            data: false,
            mode2: false,
            start: 154,
            index_one: 154,
            indices: vec![IndexPoint {
                number: 1,
                absolute: 154,
            }],
            pregap: 0,
            declared_pregap: None,
            virtual_status: top_core::CdRawStatus::Synthesized,
            stored_gap: 0,
            program: 4,
            postgap: 0,
            file_index: 0,
            stored_frame: 4,
        },
    ]
}

#[test]
fn generated_cdzs_hunks_decode_raw_data_audio_and_subcode() {
    const FRAMES: usize = 4;
    let dir = tempfile::tempdir().unwrap();
    let cdzs_path = dir.path().join("disc_cdzs.chd");
    let raw_path = dir.path().join("disc_raw.chd");

    let track1_meta =
        "TRACK:1 TYPE:MODE1_RAW SUBTYPE:RW_RAW FRAMES:4 PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:0";
    let track2_meta =
        "TRACK:2 TYPE:AUDIO SUBTYPE:NONE FRAMES:4 PREGAP:0 PGTYPE:AUDIO PGSUB:NONE POSTGAP:0";
    let built_tracks = cdzs_two_track_layout();

    // Hunk 0: 4 raw Mode 1 sectors (with valid sync+ECC) + packed RW_RAW subcode
    // (valid Q CRC + deterministic R-W payload).
    let mut hunk0 = vec![0u8; FRAMES * UNIT as usize];
    let mut expected_mode1 = Vec::with_capacity(FRAMES);
    let mut expected_subcode = Vec::with_capacity(FRAMES);
    for lba in 0..FRAMES {
        let abs = 150 + u32::try_from(lba).unwrap();
        let mut user = [0u8; 2048];
        if lba == 0 {
            user[..14].copy_from_slice(b"SEGADISCSYSTEM");
        }
        user[16..20].copy_from_slice(&abs.to_be_bytes());
        user[20..36].fill(0xa5 ^ u8::try_from(lba).unwrap());
        let sector = coding::cook_mode1(&user, abs).unwrap();

        let mut sub = coding::subcode(&built_tracks, abs).unwrap();
        for (i, byte) in sub.iter_mut().enumerate() {
            let rw = (u8::try_from(i + lba * 7).unwrap()) & 0x3f;
            *byte = (*byte & 0xc0) | rw;
        }
        assert!(q_valid(&sub));

        let base = lba * UNIT as usize;
        hunk0[base..base + SECTOR].copy_from_slice(&sector);
        hunk0[base + SECTOR..base + UNIT as usize].copy_from_slice(&sub);
        expected_mode1.push(sector);
        expected_subcode.push(sub);
    }

    // Hunk 1: 4 raw Audio frames stored big-endian in CHD (normalized to little-endian).
    let mut hunk1 = vec![0u8; FRAMES * UNIT as usize];
    for frame in 0..FRAMES {
        let base = frame * UNIT as usize;
        let tag = u8::try_from(frame + 1).unwrap();
        hunk1[base..base + 8].copy_from_slice(&[0x12, tag, 0xab, 0xcd, 0x55, 0xaa, 0x01, 0xfe]);
    }

    let cdzs_bytes = pack_cdzs_chd::<FRAMES>(
        [*b"cdzs", *b"cdzl", *b"cdfl", [0; 4]],
        &[track1_meta, track2_meta],
        &[(&hunk0, 0x0f), (&hunk1, 0x00)],
    );
    fs::write(&cdzs_path, cdzs_bytes).unwrap();

    // Equivalent uncompressed CHD for exact fingerprint & frame parity.
    let mut all_units = Vec::with_capacity(hunk0.len() + hunk1.len());
    all_units.extend_from_slice(&hunk0);
    all_units.extend_from_slice(&hunk1);
    synthetic_with_data(&raw_path, &[track1_meta, track2_meta], &all_units);

    let cdzs_disc = open(&cdzs_path).unwrap();
    let raw_disc = open(&raw_path).unwrap();
    assert_eq!(cdzs_disc.fingerprint(), raw_disc.fingerprint());
    assert_eq!(
        cdzs_disc.toc().media_digest(),
        raw_disc.toc().media_digest()
    );

    // Verify Mode 1 raw sectors (including regenerated sync & ECC) and RW_RAW subcode.
    for lba in 0..FRAMES {
        let abs = 150 + u32::try_from(lba).unwrap();
        let mut out = Frame::default();
        FrameSource::read(cdzs_disc.toc(), abs, &mut out).unwrap();
        assert_eq!(out.kind, SectorKind::Mode1);
        assert_eq!(out.raw, expected_mode1[lba]);
        assert_eq!(out.subcode, expected_subcode[lba]);
        assert!(matches!(
            cdzs_disc
                .ngcd_media()
                .unwrap()
                .sector_evidence(abs)
                .unwrap()
                .subcode,
            SubcodeEvidence::SuppliedValidQ(_)
        ));
    }

    // Verify Audio track decompression and big-endian -> little-endian PCM swap.
    for frame in 0..FRAMES {
        let abs = 154 + u32::try_from(frame).unwrap();
        let tag = u8::try_from(frame + 1).unwrap();
        let mut out = Frame::default();
        FrameSource::read(cdzs_disc.toc(), abs, &mut out).unwrap();
        assert_eq!(out.kind, SectorKind::Audio);
        assert_eq!(
            out.raw[..8],
            [tag, 0x12, 0xcd, 0xab, 0xaa, 0x55, 0xfe, 0x01]
        );
    }

    // Verify fast library probe also accepts and decodes cdzs.
    let probe = crate::probe_disc_file(&cdzs_path, &ImportOptions::new()).unwrap();
    assert_eq!(
        probe.evidence.identification,
        crate::DiscIdentification::Identified(crate::DiscFamily::Sega)
    );
}
