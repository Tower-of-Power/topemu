// SPDX-License-Identifier: MPL-2.0
//! Host disc import. Oracles are the spec's worked examples, Python's
//! `binascii.crc_hqx`, and `testroms/mcd/disc.py` for Mode 1 EDC/ECC.

use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use sha2::{Digest, Sha256};
use tempfile::TempDir;
use top_content::{
    DiscClass, ErrorKind, FILE_META_BOUND, Foreign, INDEX_META_BOUND, ImportOptions, METADATA_CAP,
    RESIDENT_CAP, SCRATCH_CAP, SECTOR_BYTES, TRACK_META_BOUND, classify_disc, identify, import_cue,
};
use top_core::{CdSector, CdToc, FrameSource as _};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn scratch() -> TempDir {
    tempfile::tempdir().unwrap()
}

fn import(path: &Path) -> top_content::ResidentDisc {
    import_cue(path, &ImportOptions::new()).unwrap()
}

fn expect_err(
    result: Result<top_content::ResidentDisc, top_content::DiscError>,
) -> top_content::DiscError {
    match result {
        Ok(_) => panic!("expected an import error"),
        Err(error) => error,
    }
}

fn fail(path: &Path) -> top_content::DiscError {
    expect_err(import_cue(path, &ImportOptions::new()))
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

fn audio_file(sectors: usize, mark: u8) -> Vec<u8> {
    let mut bytes = vec![0u8; sectors * 2352];
    if !bytes.is_empty() {
        bytes[0] = mark;
    }
    bytes
}

fn q_of(sector: &CdSector) -> [u8; 12] {
    let mut q = [0u8; 12];
    for (index, symbol) in sector.subcode.iter().enumerate() {
        let bit = (symbol >> 6) & 1;
        q[index / 8] |= bit << (7 - (index % 8));
    }
    q
}

fn paused(sector: &CdSector) -> bool {
    sector.subcode.iter().all(|symbol| symbol & 0x80 != 0)
}

fn rw_clear(sector: &CdSector) -> bool {
    sector
        .subcode
        .iter()
        .all(|symbol| symbol.trailing_zeros() >= 6)
}

fn python_crc(header: &[u8]) -> u16 {
    let mut hex = String::new();
    for byte in header {
        write!(hex, "{byte:02x}").unwrap();
    }
    let output = Command::new("python3")
        .arg("-c")
        .arg(
            "import sys\nfrom binascii import crc_hqx\nprint(f'{crc_hqx(bytes.fromhex(sys.argv[1]), 0) ^ 0xffff:04x}')\n",
        )
        .arg(hex)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    u16::from_str_radix(std::str::from_utf8(&output.stdout).unwrap().trim(), 16).unwrap()
}

fn assert_q(sector: &CdSector, header: &[u8; 10]) {
    let q = q_of(sector);
    assert_eq!(&q[..10], header);
    let crc = python_crc(header);
    assert_eq!(q[10], u8::try_from(crc >> 8).unwrap());
    assert_eq!(q[11], u8::try_from(crc & 0xff).unwrap());
    assert!(rw_clear(sector));
}

fn msf(frames: u32) -> String {
    let minutes = frames / 4500;
    let seconds = (frames / 75) % 60;
    let excess = frames % 75;
    format!("{minutes:02}:{seconds:02}:{excess:02}")
}

fn wav(channels: u16, rate: u32, bits: u16, pcm: &[u8]) -> Vec<u8> {
    let block = channels * (bits / 8);
    let mut body = Vec::new();
    body.extend(b"fmt ");
    body.extend(16u32.to_le_bytes());
    body.extend(1u16.to_le_bytes());
    body.extend(channels.to_le_bytes());
    body.extend(rate.to_le_bytes());
    body.extend((rate * u32::from(block)).to_le_bytes());
    body.extend(block.to_le_bytes());
    body.extend(bits.to_le_bytes());
    body.extend(b"LIST");
    body.extend(4u32.to_le_bytes());
    body.extend(b"INFO");
    body.extend(b"data");
    body.extend(u32::try_from(pcm.len()).unwrap().to_le_bytes());
    body.extend(pcm);
    let mut out = Vec::new();
    out.extend(b"RIFF");
    out.extend(u32::try_from(4 + body.len()).unwrap().to_le_bytes());
    out.extend(b"WAVE");
    out.extend(body);
    out
}

#[test]
fn worked_example_1_matches_the_spec_timeline() {
    let dir = scratch();
    let mut data = vec![0u8; 1000 * 2048];
    data[0] = 0xa5;
    write(dir.path(), "data.bin", &data);
    let mut audio = audio_file(100, 0x11);
    audio[0] = 0x11;
    write(dir.path(), "audio.bin", &audio);
    let cue = write(
        dir.path(),
        "disc.cue",
        b"FILE \"data.bin\" BINARY\n  TRACK 01 MODE1/2048\n    INDEX 01 00:00:00\nFILE \"audio.bin\" BINARY\n  TRACK 02 AUDIO\n    PREGAP 00:02:00\n    INDEX 01 00:00:00\n    POSTGAP 00:00:10\n",
    );
    let disc = import(&cue);
    let manifest = disc.manifest();
    assert_eq!(manifest.lead_out, 1410);
    assert_eq!(disc.toc().lead_out(), 1410);
    assert_eq!(disc.toc().sectors().len(), 1410);
    let track1 = &manifest.tracks[0];
    let track2 = &manifest.tracks[1];
    assert_eq!(track1.start, 0);
    assert_eq!(track1.index_one, 150);
    assert_eq!(track1.pregap, 150);
    assert_eq!(track1.program, 1000);
    assert_eq!(track1.postgap, 0);
    assert!(track1.data);
    assert_eq!(track1.indices[0].absolute, 0);
    assert_eq!(track2.start, 1150);
    assert_eq!(track2.index_one, 1300);
    assert_ne!(track2.index_one, 1450);
    assert_eq!(track2.pregap, 150);
    assert_eq!(track2.program, 100);
    assert_eq!(track2.postgap, 10);
    assert_eq!(track2.indices[0].number, 0);
    assert_eq!(track2.indices[0].absolute, 1150);
    assert_eq!(track2.indices[1].absolute, 1300);
    let sectors = disc.toc().sectors();
    assert_eq!(sectors[150].raw[16], 0xa5);
    assert_eq!(sectors[149].raw[16], 0);
    assert_eq!(sectors[1300].raw[0], 0x11);
    assert_eq!(sectors[1299].raw, [0; 2352]);
    assert_eq!(sectors[1400].raw, [0; 2352]);
    assert!(paused(&sectors[0]));
    assert!(paused(&sectors[149]));
    assert!(!paused(&sectors[150]));
    assert!(paused(&sectors[1299]));
    assert!(!paused(&sectors[1300]));
    assert!(paused(&sectors[1400]));
    assert!(paused(&sectors[1409]));
    assert!(!paused(&sectors[1399]));
    assert_q(
        &sectors[0],
        &[0x41, 0x01, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00],
    );
    assert_q(
        &sectors[1300],
        &[0x01, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x17, 0x25],
    );
    let again = import(&cue);
    assert_eq!(disc.fingerprint(), again.fingerprint());
}

#[test]
fn explicit_track1_pregap_does_not_add_a_second_bias() {
    let dir = scratch();
    write(dir.path(), "data.bin", &vec![0x5a; 2048]);
    let plain = "FILE \"data.bin\" BINARY\nTRACK 01 MODE1/2048\nINDEX 01 00:00:00\n";
    let explicit =
        "FILE \"data.bin\" BINARY\nTRACK 01 MODE1/2048\nPREGAP 00:02:00\nINDEX 01 00:00:00\n";
    let left = import(&write(dir.path(), "a.cue", plain.as_bytes()));
    let right = import(&write(dir.path(), "b.cue", explicit.as_bytes()));
    assert_eq!(left.fingerprint(), right.fingerprint());
    assert_eq!(left.toc().lead_out(), 151);
    assert_eq!(left.manifest().tracks[0].index_one, 150);
    assert_ne!(left.manifest().tracks[0].index_one, 300);
}

#[test]
fn explicit_empty_index_00_stays_after_the_virtual_pregap() {
    let dir = scratch();
    write(dir.path(), "data.bin", &vec![1; 2048]);
    let cue = write(
        dir.path(),
        "disc.cue",
        b"FILE \"data.bin\" BINARY\nTRACK 01 MODE1/2048\nINDEX 00 00:00:00\nINDEX 01 00:00:00\n",
    );
    let disc = import(&cue);
    let index0 = disc.manifest().tracks[0].indices[0];
    assert_eq!(index0.number, 0);
    assert_eq!(index0.absolute, 150);
    assert_ne!(index0.absolute, 0);
}

#[test]
fn worked_example_2_shared_file_indices_and_pregap() {
    let dir = scratch();
    let mut bytes = vec![0u8; 900 * 2352];
    bytes[0] = 0x21;
    bytes[600 * 2352] = 0x22;
    bytes[750 * 2352] = 0x23;
    bytes[825 * 2352] = 0x24;
    write(dir.path(), "disc.bin", &bytes);
    let cue = write(
        dir.path(),
        "disc.cue",
        b"FILE \"disc.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nINDEX 00 00:08:00\nINDEX 01 00:10:00\nINDEX 02 00:11:00\n",
    );
    let disc = import(&cue);
    assert_eq!(disc.manifest().lead_out, 1050);
    let track2 = &disc.manifest().tracks[1];
    assert_eq!(disc.manifest().tracks[0].index_one, 150);
    assert_eq!(track2.start, 750);
    assert_eq!(track2.stored_gap, 150);
    assert_eq!(track2.index_one, 900);
    assert_eq!(track2.indices[2].absolute, 975);
    let sectors = disc.toc().sectors();
    assert_eq!(sectors[150].raw[0], 0x21);
    assert_eq!(sectors[750].raw[0], 0x22);
    assert_eq!(sectors[900].raw[0], 0x23);
    assert_eq!(sectors[975].raw[0], 0x24);
    assert!(paused(&sectors[899]));
    assert!(!paused(&sectors[900]));
    assert_eq!(q_of(&sectors[899])[1], 0x02);
    assert_eq!(q_of(&sectors[899])[2], 0x00);
    assert_eq!(&q_of(&sectors[899])[3..6], &[0x00, 0x00, 0x01]);
    assert_eq!(&q_of(&sectors[900])[3..6], &[0x00, 0x00, 0x00]);
    assert_eq!(q_of(&sectors[900])[2], 0x01);
    assert_eq!(q_of(&sectors[975])[2], 0x02);
    let q899 = q_of(&sectors[899]);
    assert_eq!(python_crc(&q899[..10]).to_be_bytes(), q899[10..12]);

    let with_gap = write(
        dir.path(),
        "gap.cue",
        b"FILE \"disc.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nPREGAP 00:01:00\nINDEX 00 00:08:00\nINDEX 01 00:10:00\nINDEX 02 00:11:00\n",
    );
    let gapped = import(&with_gap);
    let moved = &gapped.manifest().tracks[1];
    assert_eq!(gapped.manifest().lead_out, 1125);
    assert_eq!(moved.start, 750);
    assert_eq!(moved.pregap, 75);
    assert_eq!(moved.indices[0].absolute, 825);
    assert_eq!(moved.index_one, 975);
    assert_eq!(moved.indices[2].absolute, 1050);
    assert_eq!(gapped.toc().sectors()[750].raw, [0; 2352]);
    assert_eq!(gapped.toc().sectors()[825].raw[0], 0x22);
    assert_ne!(disc.fingerprint(), gapped.fingerprint());
}

#[test]
fn audio_endianness_padding_and_mono_duplication() {
    let dir = scratch();
    let mut sector = audio_file(1, 0);
    sector[..4].copy_from_slice(&[0x34, 0x12, 0xfe, 0xff]);
    write(dir.path(), "stereo.bin", &sector);
    let cue = write(
        dir.path(),
        "stereo.cue",
        b"FILE \"stereo.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    let raw = import(&cue).toc().sectors()[150].raw;
    assert_eq!(&raw[..4], &[0x34, 0x12, 0xfe, 0xff]);
    assert_ne!(&raw[..4], &[0xfe, 0xff, 0x34, 0x12]);
    assert_ne!(&raw[..4], &[0x12, 0x34, 0xff, 0xfe]);

    let mut pcm = Vec::new();
    for _ in 0..100 {
        pcm.extend_from_slice(&0x1111i16.to_le_bytes());
        pcm.extend_from_slice(&0x2222i16.to_le_bytes());
    }
    write(dir.path(), "part.wav", &wav(2, 44_100, 16, &pcm));
    let partial = write(
        dir.path(),
        "part.cue",
        b"FILE \"part.wav\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    let disc = import(&partial);
    assert_eq!(disc.toc().lead_out(), 151);
    let programmed = &disc.toc().sectors()[150];
    assert_eq!(&programmed.raw[..4], &pcm[..4]);
    assert_eq!(&programmed.raw[400..], &[0; 2352 - 400]);
    assert!(!paused(programmed));

    let mono = [0x34, 0x12, 0xfe, 0xff];
    write(dir.path(), "mono.wav", &wav(1, 44_100, 16, &mono));
    let mono_cue = write(
        dir.path(),
        "mono.cue",
        b"FILE \"mono.wav\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    let duplicated = import(&mono_cue).toc().sectors()[150].raw;
    assert_eq!(
        &duplicated[..8],
        &[0x34, 0x12, 0x34, 0x12, 0xfe, 0xff, 0xfe, 0xff]
    );
    assert_ne!(&duplicated[..4], &[0x34, 0x12, 0xfe, 0xff]);
}

#[test]
fn cooked_mode1_matches_the_python_edc_ecc_oracle() {
    let dir = scratch();
    let mut payload = vec![0u8; 2048];
    for (index, byte) in payload.iter_mut().enumerate() {
        *byte = u8::try_from(index & 0xff).unwrap();
    }
    payload[0] = 0xa5;
    write(dir.path(), "data.bin", &payload);
    let cue = write(
        dir.path(),
        "disc.cue",
        b"FILE \"data.bin\" BINARY\nTRACK 01 MODE1/2048\nINDEX 01 00:00:00\n",
    );
    let sector = import(&cue).toc().sectors()[150].raw;
    assert_eq!(sector[0], 0x00);
    assert_eq!(&sector[1..11], &[0xff; 10]);
    assert_eq!(sector[11], 0x00);
    assert_eq!(&sector[12..16], &[0x00, 0x02, 0x00, 0x01]);
    assert_eq!(sector[16], 0xa5);
    let sector_path = dir.path().join("sector.bin");
    fs::write(&sector_path, sector).unwrap();
    let script = dir.path().join("oracle.py");
    fs::write(
        &script,
        "import importlib.util, pathlib, sys\nspec = importlib.util.spec_from_file_location('oracle', sys.argv[1])\nmod = importlib.util.module_from_spec(spec)\nspec.loader.exec_module(mod)\ngot = bytearray(pathlib.Path(sys.argv[2]).read_bytes())\nexpect = bytearray(got)\nexpect[2064:] = bytes(2352 - 2064)\nexpect[2064:2068] = mod.edc(bytes(expect[:2064]))\nmod.ecc(expect)\nif expect != got:\n    for i, (a, b) in enumerate(zip(expect, got)):\n        if a != b:\n            raise SystemExit(f'mismatch at {i}: oracle {a:02x} rust {b:02x}')\n",
    )
    .unwrap();
    let output = Command::new("python3")
        .arg(&script)
        .arg(root().join("testroms/mcd/disc.py"))
        .arg(&sector_path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn fingerprint_is_stable_and_sensitive() {
    let dir = scratch();
    write(dir.path(), "a.bin", &audio_file(2, 0x40));
    let cue = write(
        dir.path(),
        "a.cue",
        b"FILE \"a.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    let first = import(&cue);
    let second = import(&cue);
    assert_eq!(first.fingerprint(), second.fingerprint());
    drop(first);

    let mut flipped = audio_file(2, 0x40);
    flipped[10] ^= 0x01;
    write(dir.path(), "b.bin", &flipped);
    let flipped_cue = write(
        dir.path(),
        "b.cue",
        b"FILE \"b.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    let changed = import(&flipped_cue);
    assert_ne!(second.fingerprint(), changed.fingerprint());

    write(dir.path(), "c.bin", &audio_file(3, 0x40));
    let longer = write(
        dir.path(),
        "c.cue",
        b"FILE \"c.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    let extended = import(&longer);
    assert_ne!(second.fingerprint(), extended.fingerprint());
    assert_eq!(extended.toc().sectors().len(), 153);
}

#[test]
fn with_sectors_digest_matches_the_imported_toc() {
    let dir = scratch();
    write(dir.path(), "a.bin", &audio_file(1, 0x07));
    let cue = write(
        dir.path(),
        "a.cue",
        b"file \"a.bin\" binary\r\n  track 01 audio\r\n    index 01 00:00:00\r\n",
    );
    let mut bom = vec![0xef, 0xbb, 0xbf];
    bom.extend(fs::read(&cue).unwrap());
    fs::write(&cue, bom).unwrap();
    let disc = import(&cue);
    let toc = disc.toc();
    let mut hash = Sha256::new();
    for sector in toc.sectors() {
        hash.update(sector.raw);
        hash.update(sector.subcode);
    }
    let digest: [u8; 32] = hash.finalize().into();
    assert_eq!(digest, toc.media_digest());
    let rebuilt = CdToc::new(toc.tracks().to_vec().into_boxed_slice(), toc.lead_out())
        .unwrap()
        .with_sectors(toc.sectors().to_vec().into_boxed_slice())
        .unwrap();
    assert_eq!(rebuilt.media_digest(), toc.media_digest());
    // M2a: resident import and host adapter expose identical canonical frames.
    let adapter = toc
        .clone()
        .with_frame_source(std::sync::Arc::new(toc.clone()))
        .unwrap();
    assert_eq!(adapter.fingerprint(), toc.fingerprint());
    assert_eq!(adapter.media_digest(), toc.media_digest());
    for (i, sector) in toc.sectors().iter().enumerate() {
        let mut frame = top_core::Frame::default();
        adapter
            .read(
                toc.tracks()[0].start + u32::try_from(i).unwrap(),
                &mut frame,
            )
            .unwrap();
        assert_eq!(frame.raw, sector.raw);
        assert_eq!(frame.subcode, sector.subcode);
        assert_eq!(frame.kind, top_core::SectorKind::Audio);
    }
    assert_eq!(std::mem::size_of::<CdSector>(), 2448);
}

#[test]
fn raw_mode1_keeps_anomalous_bytes() {
    let dir = scratch();
    write(dir.path(), "raw.bin", &[0x5a; 2352]);
    let cue = write(
        dir.path(),
        "raw.cue",
        b"FILE \"raw.bin\" BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n",
    );
    let disc = import(&cue);
    assert_eq!(disc.toc().sectors()[150].raw, [0x5a; 2352]);
    assert!(disc.manifest().provenance.anomaly_count >= 1);
    assert!(disc.manifest().provenance.anomalies[0].len() < 200);
    assert!(disc.manifest().provenance.anomalies[0].contains("sync"));
}

#[test]
fn named_syntax_timeline_and_member_errors() {
    let dir = scratch();
    let root = dir.path();
    let syntax = write(
        root,
        "bad-time.cue",
        b"FILE \"a.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:75\n",
    );
    let syntax_err = fail(&syntax);
    assert_eq!(syntax_err.kind(), ErrorKind::CueSyntax);
    assert!(syntax_err.detail().contains(":3:"));
    let short = write(
        root,
        "short.cue",
        b"FILE \"a.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 0:00:00\n",
    );
    assert_eq!(fail(&short).kind(), ErrorKind::CueSyntax);
    let duplicate = write(
        root,
        "dup.cue",
        b"FILE \"a.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\nTRACK 01 AUDIO\nINDEX 01 00:00:01\n",
    );
    let dup_err = fail(&duplicate);
    assert_eq!(dup_err.kind(), ErrorKind::CueSyntax);
    assert!(dup_err.detail().contains("duplicate"));
    let skipped = write(
        root,
        "skip.cue",
        b"FILE \"a.bin\" BINARY\nTRACK 02 AUDIO\nINDEX 01 00:00:00\n",
    );
    assert_eq!(fail(&skipped).kind(), ErrorKind::CueSyntax);
    let quote = write(root, "quote.cue", b"FILE \"unterminated BINARY\n");
    assert_eq!(fail(&quote).kind(), ErrorKind::CueSyntax);
    let unknown = write(root, "unknown.cue", b"FOO bar\n");
    assert_eq!(fail(&unknown).kind(), ErrorKind::UnsupportedLayout);
    let session = write(root, "session.cue", b"REM SESSION 1\n");
    assert_eq!(fail(&session).kind(), ErrorKind::UnsupportedLayout);
    let cdtext = write(root, "cdtext.cue", b"CDTEXTFILE \"x.cdt\"\n");
    assert_eq!(fail(&cdtext).kind(), ErrorKind::UnsupportedLayout);
    let flag = write(
        root,
        "flag.cue",
        b"FILE \"a.bin\" BINARY\nTRACK 01 AUDIO\nFLAGS 4CH\nINDEX 01 00:00:00\n",
    );
    assert_eq!(fail(&flag).kind(), ErrorKind::UnsupportedLayout);
    let pre = write(
        root,
        "pre.cue",
        b"FILE \"a.bin\" BINARY\nTRACK 01 MODE1/2048\nFLAGS PRE\nINDEX 01 00:00:00\n",
    );
    assert_eq!(fail(&pre).kind(), ErrorKind::UnsupportedLayout);
    let mode2 = write(
        root,
        "mode2.cue",
        b"FILE \"a.bin\" BINARY\nTRACK 01 MODE2/2336\nINDEX 01 00:00:00\n",
    );
    let mode2_err = fail(&mode2);
    assert_eq!(mode2_err.kind(), ErrorKind::UnsupportedFormat);
    assert!(mode2_err.detail().contains("unsupported in this build"));
    let aiff = write(root, "aiff.cue", b"FILE \"a.aiff\" AIFF\n");
    assert!(fail(&aiff).detail().contains("unsupported in this build"));

    let mut long = String::from("REM ");
    long.extend(std::iter::repeat_n('A', 4093));
    let bounded = write(root, "long.cue", long.as_bytes());
    assert_eq!(fail(&bounded).kind(), ErrorKind::BoundExceeded);
    let mut hundred = String::from("FILE \"a.bin\" BINARY\n");
    for _ in 0..100 {
        hundred.push_str("TRACK 01 AUDIO\nINDEX 01 00:00:00\n");
    }
    assert_eq!(
        fail(&write(root, "hundred.cue", hundred.as_bytes())).kind(),
        ErrorKind::BoundExceeded
    );
}

#[test]
fn named_member_and_timeline_errors() {
    let dir = scratch();
    let root = dir.path();
    let missing = write(
        root,
        "missing.cue",
        b"FILE \"nope.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    assert_eq!(fail(&missing).kind(), ErrorKind::MissingMember);
    assert_eq!(
        fail(&write(
            root,
            "abs.cue",
            b"FILE \"/tmp/x.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n"
        ))
        .kind(),
        ErrorKind::UnsafePath
    );
    assert_eq!(
        fail(&write(
            root,
            "up.cue",
            b"FILE \"../x.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n"
        ))
        .kind(),
        ErrorKind::UnsafePath
    );
    assert_eq!(
        fail(&write(
            root,
            "drive.cue",
            b"FILE \"C:/x.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n"
        ))
        .kind(),
        ErrorKind::UnsafePath
    );
    assert_eq!(
        fail(&write(
            root,
            "slash.cue",
            b"FILE \"a//b.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n"
        ))
        .kind(),
        ErrorKind::UnsafePath
    );

    write(root, "overlap.bin", &audio_file(4, 1));
    let overlap = write(
        root,
        "overlap.cue",
        b"FILE \"overlap.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nINDEX 00 00:00:00\nINDEX 01 00:00:01\n",
    );
    assert_eq!(fail(&overlap).kind(), ErrorKind::InvalidTimeline);
    let reopen = write(
        root,
        "reopen.cue",
        b"FILE \"overlap.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\nFILE \"overlap.bin\" BINARY\nTRACK 02 AUDIO\nINDEX 01 00:00:00\n",
    );
    assert_eq!(fail(&reopen).kind(), ErrorKind::InvalidTimeline);
    let unused = write(
        root,
        "unused.cue",
        b"FILE \"overlap.bin\" BINARY\nFILE \"other.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    assert_eq!(fail(&unused).kind(), ErrorKind::CueSyntax);
    write(root, "odd.bin", &[0u8; 100]);
    let odd = write(
        root,
        "odd.cue",
        b"FILE \"odd.bin\" BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n",
    );
    let odd_err = fail(&odd);
    assert_eq!(odd_err.kind(), ErrorKind::InvalidTimeline);
    assert!(odd_err.detail().contains("odd.bin"));
    assert!(odd_err.detail().contains("byte 100"));

    write(root, "A.bin", &audio_file(1, 1));
    if root.join("a.bin").try_exists().unwrap() {
        eprintln!("Skipping the CUE member ambiguity check on a case-insensitive scratch volume");
    } else {
        write(root, "a.bin", &audio_file(1, 2));
        let ambiguous = write(
            root,
            "amb.cue",
            b"FILE \"A.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
        );
        assert_eq!(fail(&ambiguous).kind(), ErrorKind::AmbiguousMember);
    }

    fs::create_dir(root.join("subdir")).unwrap();
    let directory = write(
        root,
        "dir.cue",
        b"FILE \"subdir\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    assert_eq!(fail(&directory).kind(), ErrorKind::Io);
}

#[test]
fn hidden_first_track_and_short_pregap_are_unsupported() {
    let dir = scratch();
    let root = dir.path();
    write(root, "layout.bin", &audio_file(2, 1));
    let hidden = write(
        root,
        "hidden.cue",
        b"FILE \"layout.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:01\n",
    );
    assert_eq!(fail(&hidden).kind(), ErrorKind::UnsupportedLayout);
    let other_pregap = write(
        root,
        "pregap.cue",
        b"FILE \"layout.bin\" BINARY\nTRACK 01 AUDIO\nPREGAP 00:00:01\nINDEX 01 00:00:00\n",
    );
    assert_eq!(fail(&other_pregap).kind(), ErrorKind::UnsupportedLayout);
}

#[test]
fn case_insensitive_member_and_relative_subdirectory() {
    let dir = scratch();
    write(dir.path(), "only.bin", &audio_file(2, 9));
    let folded = write(
        dir.path(),
        "fold.cue",
        b"FILE \"ONLY.BIN\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nINDEX 01 00:00:01\n",
    );
    let disc = import(&folded);
    assert_eq!(disc.toc().sectors().len(), 152);
    assert_eq!(disc.toc().sectors()[150].raw[0], 9);
    assert_eq!(disc.toc().sectors()[151].raw[0], 0);

    let nested = dir.path().join("sub");
    fs::create_dir(&nested).unwrap();
    write(&nested, "in.bin", &audio_file(1, 3));
    let cue = write(
        dir.path(),
        "sub.cue",
        b"FILE \"sub/in.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    assert_eq!(import(&cue).toc().sectors()[150].raw[0], 3);
    let parent = write(
        dir.path(),
        "parent.cue",
        b"FILE \"sub/../only.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    assert_eq!(import(&parent).manifest().lead_out, 152);
}

#[test]
fn symlink_that_leaves_the_cue_directory_is_rejected() {
    let dir = scratch();
    let outside = scratch();
    write(outside.path(), "out.bin", &audio_file(1, 1));
    std::os::unix::fs::symlink(outside.path().join("out.bin"), dir.path().join("link.bin"))
        .unwrap();
    let cue = write(
        dir.path(),
        "link.cue",
        b"FILE \"link.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    assert_eq!(fail(&cue).kind(), ErrorKind::UnsafePath);
}

#[test]
fn malformed_codecs_and_binary_container_mismatch() {
    let dir = scratch();
    write(dir.path(), "a.flac", b"fLaC");
    write(dir.path(), "a.mp3", b"ID3");
    let flac = write(
        dir.path(),
        "flac.cue",
        b"FILE \"a.flac\" FLAC\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    let flac_err = fail(&flac);
    assert!(matches!(
        flac_err.kind(),
        ErrorKind::DecodeCorrupt | ErrorKind::DecodeTruncated | ErrorKind::SourceChanged
    ));
    let mp3 = write(
        dir.path(),
        "mp3.cue",
        b"FILE \"a.mp3\" MP3\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    assert_eq!(fail(&mp3).kind(), ErrorKind::DecodeTruncated);

    write(dir.path(), "rate.wav", &wav(2, 48_000, 16, &[0, 0, 0, 0]));
    let rate = write(
        dir.path(),
        "rate.cue",
        b"FILE \"rate.wav\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    assert_eq!(import(&rate).toc().lead_out(), 151);
    write(
        dir.path(),
        "wide.wav",
        &wav(2, 44_100, 24, &[0, 0, 0, 0, 0, 0]),
    );
    let wide = write(
        dir.path(),
        "wide.cue",
        b"FILE \"wide.wav\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    assert_eq!(import(&wide).toc().lead_out(), 151);

    write(dir.path(), "empty.wav", &wav(1, 44_100, 16, &[]));
    let empty = write(
        dir.path(),
        "empty.cue",
        b"FILE \"empty.wav\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    assert_eq!(fail(&empty).kind(), ErrorKind::InvalidSamples);

    let mut fake = b"RIFF".to_vec();
    fake.extend_from_slice(&0u32.to_le_bytes());
    fake.extend_from_slice(b"WAVE");
    fake.resize(2352, 0);
    write(dir.path(), "wrapped.bin", &fake);
    let wrapped = write(
        dir.path(),
        "wrapped.cue",
        b"FILE \"wrapped.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    assert_eq!(import(&wrapped).toc().sectors()[150].raw.as_slice(), fake);
    write(dir.path(), "plain.bin", &audio_file(1, 0xff));
    let plain = write(
        dir.path(),
        "plain.cue",
        b"FILE \"plain.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    assert_eq!(import(&plain).toc().sectors()[150].raw[0], 0xff);
}

#[test]
fn shared_2048_and_2352_is_rejected_and_dcp_is_control() {
    let dir = scratch();
    write(dir.path(), "mix.bin", &vec![0u8; 4096]);
    let mixed = write(
        dir.path(),
        "mix.cue",
        b"FILE \"mix.bin\" BINARY\nTRACK 01 MODE1/2048\nINDEX 01 00:00:00\nTRACK 02 MODE1/2352\nINDEX 01 00:00:01\n",
    );
    assert_eq!(fail(&mixed).kind(), ErrorKind::UnsupportedLayout);

    write(dir.path(), "a.bin", &audio_file(1, 1));
    let flagged = write(
        dir.path(),
        "dcp.cue",
        b"FILE \"a.bin\" BINARY\nTRACK 01 AUDIO\nFLAGS DCP\nINDEX 01 00:00:00\nREM LOOPSTART 0\n",
    );
    let disc = import(&flagged);
    assert_eq!(disc.manifest().tracks[0].control, 2);
    assert_eq!(q_of(&disc.toc().sectors()[150])[0], 0x21);
    assert!(
        disc.manifest()
            .provenance
            .texts
            .iter()
            .any(|text| text.tag == "REM" && text.value.contains("LOOPSTART"))
    );
}

#[test]
fn ninety_nine_tracks_import_and_the_resident_cap_rejects() {
    let dir = scratch();
    write(dir.path(), "many.bin", &audio_file(99, 1));
    let mut cue = String::from("FILE \"many.bin\" BINARY\n");
    for number in 1..=99 {
        let frame = number - 1;
        write!(cue, "TRACK {number:02} AUDIO\nINDEX 01 {}\n", msf(frame)).unwrap();
    }
    let path = write(dir.path(), "many.cue", cue.as_bytes());
    let disc = import(&path);
    assert_eq!(disc.manifest().tracks.len(), 99);
    assert_eq!(disc.toc().lead_out(), 150 + 99);

    let frames = 102_653u64;
    let big = dir.path().join("big.bin");
    File::create(&big).unwrap().set_len(frames * 2352).unwrap();
    let huge = write(
        dir.path(),
        "huge.cue",
        b"FILE \"big.bin\" BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n",
    );
    let error = expect_err(import_cue(&huge, &ImportOptions::new()));
    assert_eq!(error.kind(), ErrorKind::ResidentLimit);
    let lead_out = frames + 150;
    let sectors = lead_out * SECTOR_BYTES;
    let metadata = TRACK_META_BOUND + 2 * INDEX_META_BOUND + FILE_META_BOUND;
    let requested = sectors + metadata + SCRATCH_CAP;
    assert!(requested > RESIDENT_CAP);
    assert!(metadata <= METADATA_CAP);
    assert!(
        error
            .detail()
            .contains(&format!("requested {requested} bytes"))
    );
    assert!(
        error
            .detail()
            .contains(&format!("limit {RESIDENT_CAP} bytes"))
    );
    assert!(
        error
            .detail()
            .contains(&format!("metadata ceiling {METADATA_CAP}"))
    );

    write(dir.path(), "tiny.bin", &audio_file(1, 1));
    let tiny = write(
        dir.path(),
        "tiny.cue",
        b"FILE \"tiny.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    assert_eq!(import(&tiny).toc().lead_out(), 151);
}

#[test]
fn cancellation_publishes_nothing() {
    let dir = scratch();
    write(dir.path(), "a.bin", &audio_file(1, 1));
    let cue = write(
        dir.path(),
        "a.cue",
        b"FILE \"a.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    let stop_now = || true;
    let immediate = ImportOptions::cancelling(&stop_now);
    assert_eq!(
        expect_err(import_cue(&cue, &immediate)).kind(),
        ErrorKind::Cancelled
    );
    let armed = AtomicBool::new(false);
    let stop_later = || armed.swap(true, Ordering::Relaxed);
    let later = ImportOptions::cancelling(&stop_later);
    assert_eq!(
        expect_err(import_cue(&cue, &later)).kind(),
        ErrorKind::Cancelled
    );
}

#[test]
fn classifier_uses_disc_signatures_only() {
    assert_eq!(
        classify_disc(Path::new("sheet.cue"), b"not a cartridge"),
        Some(DiscClass::Cue)
    );
    assert_eq!(
        classify_disc(Path::new("game.bin"), b"FILE \"a.bin\" BINARY\n"),
        Some(DiscClass::Cue)
    );
    assert_eq!(
        classify_disc(Path::new("disc.iso"), b"SEGADISCSYSTEM  "),
        Some(DiscClass::Image)
    );
    assert_eq!(
        classify_disc(Path::new("game.bin"), b"SEGA MEGA DRIVE "),
        None
    );
    assert_eq!(
        classify_disc(Path::new("a.flac"), b"fLaC...."),
        Some(DiscClass::Flac)
    );
    assert_eq!(
        classify_disc(Path::new("a.mp3"), b"ID3"),
        Some(DiscClass::Mp3)
    );
    assert_eq!(
        classify_disc(Path::new("a.ogg"), b"OggS\0\x02"),
        Some(DiscClass::Ogg)
    );
    let mut wave = b"RIFF".to_vec();
    wave.extend_from_slice(&[0; 4]);
    wave.extend_from_slice(b"WAVE");
    assert_eq!(
        classify_disc(Path::new("a.wav"), &wave),
        Some(DiscClass::Wave)
    );
    assert_eq!(
        classify_disc(Path::new("a.chd"), b"MComprHD"),
        Some(DiscClass::Chd)
    );
    let cue_text = b"FILE \"a.bin\" BINARY\n";
    assert!(matches!(
        identify(
            Path::new("lib.cue"),
            cue_text,
            u64::try_from(cue_text.len()).unwrap()
        ),
        Err(Foreign::DiscFile("cue"))
    ));
}

#[test]
fn nul_and_bad_encoding_are_text_errors() {
    let dir = scratch();
    let nul = write(dir.path(), "nul.cue", b"FILE \"a.bin\" BINARY\n\0");
    assert_eq!(fail(&nul).kind(), ErrorKind::TextEncoding);
    let bad = write(dir.path(), "bad.cue", &[0xff, 0xfe, 0x00]);
    assert_eq!(fail(&bad).kind(), ErrorKind::TextEncoding);
}

fn two_frame_cue(dir: &Path) -> PathBuf {
    write(dir, "a.bin", &audio_file(2, 0));
    write(
        dir,
        "two.cue",
        b"FILE \"a.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nINDEX 01 00:00:01\n",
    )
}

fn bcd_byte(value: u32) -> u8 {
    u8::try_from((value / 10) * 16 + (value % 10)).unwrap()
}

fn msf_bytes(frames: u32) -> [u8; 3] {
    [
        bcd_byte(frames / 4500),
        bcd_byte((frames / 75) % 60),
        bcd_byte(frames % 75),
    ]
}

/// CRC-16 from the spec: polynomial 0x1021, initial zero, MSB first, then complement.
fn crc16_q(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in data {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            if crc & 0x8000 == 0 {
                crc <<= 1;
            } else {
                crc = (crc << 1) ^ 0x1021;
            }
        }
    }
    !crc
}

fn q_header(track: u8, index: u8, relative: u32, absolute: u32) -> [u8; 10] {
    let mut header = [0u8; 10];
    header[0] = 0x01;
    header[1] = bcd_byte(u32::from(track));
    header[2] = bcd_byte(u32::from(index));
    header[3..6].copy_from_slice(&msf_bytes(relative));
    header[7..10].copy_from_slice(&msf_bytes(absolute));
    header
}

fn pack_symbols(pause: bool, header: &[u8; 10]) -> [u8; 96] {
    let mut q = [0u8; 12];
    q[..10].copy_from_slice(header);
    let crc = crc16_q(header);
    q[10] = u8::try_from(crc >> 8).unwrap();
    q[11] = u8::try_from(crc & 0xff).unwrap();
    let mut out = [0u8; 96];
    let p = u8::from(pause) << 7;
    for i in 0..96 {
        let qbit = (q[i / 8] >> (7 - (i % 8))) & 1;
        out[i] = p | (qbit << 6);
    }
    out
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend(value.to_le_bytes());
}

/// `disc-canon-v1` bytes for the two-frame gapless disc, written from the spec.
/// This does not call the crate's serializer.
fn hand_canon() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend(b"TOP-CD-CANON\0");
    push_u32(&mut out, 1);
    push_u32(&mut out, 0);
    push_u32(&mut out, 152);
    push_u32(&mut out, 2);
    out.push(1);
    out.push(0);
    push_u32(&mut out, 0);
    push_u32(&mut out, 150);
    push_u32(&mut out, 2);
    out.push(0);
    push_u32(&mut out, 0);
    out.push(1);
    push_u32(&mut out, 150);
    out.push(2);
    out.push(0);
    push_u32(&mut out, 151);
    push_u32(&mut out, 151);
    push_u32(&mut out, 1);
    out.push(1);
    push_u32(&mut out, 151);
    push_u32(&mut out, 152);
    for absolute in 0..152u32 {
        out.push(0);
        out.extend([0u8; 2352]);
        let (pause, track, index, relative) = match absolute {
            0..150 => (true, 1, 0, 150 - absolute),
            150 => (false, 1, 1, 0),
            _ => (false, 2, 1, 0),
        };
        let header = q_header(track, index, relative, absolute);
        out.extend(pack_symbols(pause, &header));
    }
    out
}

fn riff_chunk(id: [u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend(id);
    out.extend(u32::try_from(body.len()).unwrap().to_le_bytes());
    out.extend_from_slice(body);
    if !body.len().is_multiple_of(2) {
        out.push(0);
    }
    out
}

fn pcm_fmt() -> Vec<u8> {
    let mut body = [0u8; 16];
    body[0..2].copy_from_slice(&1u16.to_le_bytes());
    body[2..4].copy_from_slice(&2u16.to_le_bytes());
    body[4..8].copy_from_slice(&44_100u32.to_le_bytes());
    body[8..12].copy_from_slice(&(44_100u32 * 4).to_le_bytes());
    body[12..14].copy_from_slice(&4u16.to_le_bytes());
    body[14..16].copy_from_slice(&16u16.to_le_bytes());
    riff_chunk(*b"fmt ", &body)
}

fn wave_member(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend(b"RIFF");
    let size = u32::try_from(body.len() + 4).unwrap();
    out.extend(size.to_le_bytes());
    out.extend(b"WAVE");
    out.extend_from_slice(body);
    out
}

fn wave_sheet(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    write(dir, name, bytes);
    let mut text = String::new();
    writeln!(text, "FILE \"{name}\" WAVE").unwrap();
    writeln!(text, "TRACK 01 AUDIO").unwrap();
    writeln!(text, "INDEX 01 00:00:00").unwrap();
    write(dir, "sheet.cue", text.as_bytes())
}

struct RestoreDir(PathBuf);

impl Drop for RestoreDir {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.0);
    }
}

#[test]
fn gapless_later_track_omits_index_00() {
    let dir = scratch();
    let disc = import(&two_frame_cue(dir.path()));
    let tracks = &disc.manifest().tracks;
    assert_eq!(disc.toc().lead_out(), 152);
    assert_eq!(tracks[0].indices[0].number, 0);
    assert_eq!(tracks[0].indices[0].absolute, 0);
    assert_eq!(tracks[0].indices[1].absolute, 150);
    assert_eq!(tracks[1].start, 151);
    assert_eq!(tracks[1].index_one, 151);
    assert_eq!(tracks[1].indices.len(), 1);
    assert_eq!(tracks[1].indices[0].number, 1);
    assert_eq!(tracks[1].indices[0].absolute, 151);
}

#[test]
fn disc_canon_v1_matches_a_hand_built_byte_oracle() {
    let preamble = q_header(1, 0, 150, 0);
    assert_eq!(
        preamble,
        [0x01, 0x01, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00]
    );
    assert_eq!(crc16_q(&preamble), python_crc(&preamble));
    let expected = Sha256::digest(hand_canon());
    let dir = scratch();
    let disc = import(&two_frame_cue(dir.path()));
    assert_eq!(disc.fingerprint(), <[u8; 32]>::from(expected));
    assert!(
        disc.manifest().tracks[1]
            .indices
            .iter()
            .all(|point| point.number != 0)
    );
    let sectors = disc.toc().sectors();
    assert_eq!(sectors[150].raw, [0; 2352]);
    assert_eq!(sectors[151].raw, [0; 2352]);
    assert_q(&sectors[0], &q_header(1, 0, 150, 0));
    assert_q(&sectors[150], &q_header(1, 1, 0, 150));
    assert_q(&sectors[151], &q_header(2, 1, 0, 151));
}

#[test]
fn binary_audio_preserves_wave_header_and_pads_only_the_final_sector() {
    let dir = scratch();
    for len in [12, 2352, 2353, 2400] {
        let mut bytes = vec![0x5a; len];
        bytes[..4].copy_from_slice(b"RIFF");
        bytes[8..12].copy_from_slice(b"WAVE");
        write(dir.path(), "raw.bin", &bytes);
        let cue = write(
            dir.path(),
            "raw.cue",
            b"FILE raw.bin BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
        );
        let disc = import(&cue);
        let raw: Vec<_> = disc.toc().sectors()[150..]
            .iter()
            .flat_map(|sector| sector.raw)
            .collect();
        assert_eq!(&raw[..len], bytes);
        assert!(raw[len..].iter().all(|byte| *byte == 0));
        assert_eq!(raw.len(), len.div_ceil(2352) * 2352);
        let provenance = &disc.manifest().provenance;
        assert_eq!(
            provenance.files[0].sha256,
            <[u8; 32]>::from(Sha256::digest(&bytes))
        );
        assert_eq!(provenance.files[0].probed, "WAVE");
        assert_eq!(
            provenance.warnings,
            ["raw.bin: member declared BINARY looks like WAVE; imported raw as declared"]
        );
    }
}

#[test]
fn raw_read_distinguishes_complete_bin_sectors_from_pcm_and_padding() {
    use top_core::{CdRawStatus, Frame};

    let dir = scratch();
    let mut frame = Frame::default();
    let pcm = vec![0x26; 2352];
    let cue = wave_sheet(dir.path(), "authored.wav", &wav(2, 44_100, 16, &pcm));
    let disc = import(&cue);
    disc.toc().read_normalized(150, &mut frame).unwrap();
    assert_eq!(frame.raw.as_slice(), pcm.as_slice());
    assert_eq!(
        disc.toc().read_raw(150, &mut frame).unwrap(),
        CdRawStatus::Unavailable
    );
    assert_eq!(frame.raw, [0; 2352]);

    write(dir.path(), "raw.bin", &[0x52; 2353]);
    let cue = write(
        dir.path(),
        "raw.cue",
        b"FILE raw.bin BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    let disc = import(&cue);
    assert_eq!(
        disc.toc().read_raw(150, &mut frame).unwrap(),
        CdRawStatus::Stored
    );
    assert_eq!(frame.raw, [0x52; 2352]);
    assert_eq!(
        disc.toc().read_raw(151, &mut frame).unwrap(),
        CdRawStatus::Unavailable
    );
    disc.toc().read_normalized(151, &mut frame).unwrap();
    assert_eq!(frame.raw[0], 0x52);
    assert!(frame.raw[1..].iter().all(|byte| *byte == 0));
}

#[test]
fn binary_audio_odd_and_partial_sectors_are_raw_but_other_mismatches_fail() {
    let dir = scratch();
    for len in [1, 2353, 2400] {
        let bytes = vec![0x5a; len];
        write(dir.path(), "raw.bin", &bytes);
        let cue = write(
            dir.path(),
            "raw.cue",
            b"FILE raw.bin BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
        );
        let disc = import(&cue);
        let raw: Vec<_> = disc.toc().sectors()[150..]
            .iter()
            .flat_map(|sector| sector.raw)
            .collect();
        assert_eq!(&raw[..len], bytes);
        assert!(raw[len..].iter().all(|byte| *byte == 0));
        assert!(disc.manifest().provenance.warnings.is_empty());
    }
    for bytes in [
        b"fLaC".as_slice(),
        b"ID3\x04\0\0\0\0\0\0",
        b"RIFF\0\0\0\0WAVE",
    ] {
        write(dir.path(), "raw.bin", bytes);
        let cue = write(
            dir.path(),
            "raw.cue",
            b"FILE raw.bin BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n",
        );
        assert_eq!(fail(&cue).kind(), ErrorKind::DeclarationMismatch);
    }
    write(dir.path(), "raw.bin", b"fLaC");
    let cue = write(
        dir.path(),
        "raw.cue",
        b"FILE raw.bin BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    assert_eq!(fail(&cue).kind(), ErrorKind::DeclarationMismatch);
}

#[test]
fn native_flac_under_wave_is_decoded_and_rejects_a_truncated_header() {
    let dir = scratch();
    let cue = wave_sheet(dir.path(), "a.flac", b"fLaC");
    let error = fail(&cue);
    assert_eq!(error.kind(), ErrorKind::DecodeTruncated);
    assert!(error.detail().contains("STREAMINFO is truncated"));
}

#[test]
fn hostile_riff_rejects_truncation_and_bytes_outside_the_container() {
    let dir = scratch();
    let mut past = wave_member(&{
        let mut body = pcm_fmt();
        body.extend(riff_chunk(*b"data", &[0, 0, 0, 0]));
        body
    });
    let declared = u32::from_le_bytes(past[4..8].try_into().unwrap());
    past[4..8].copy_from_slice(&(declared + 8).to_le_bytes());
    let error = fail(&wave_sheet(dir.path(), "past.wav", &past));
    assert_eq!(error.kind(), ErrorKind::DecodeTruncated);
    assert!(error.detail().contains("RIFF size extends past the file"));

    let mut short_header = b"RIFF".to_vec();
    short_header.extend(11u32.to_le_bytes());
    short_header.extend(b"WAVE");
    short_header.extend([0u8; 7]);
    let error = fail(&wave_sheet(dir.path(), "short.wav", &short_header));
    assert_eq!(error.kind(), ErrorKind::DecodeTruncated);
    assert!(error.detail().contains("truncated chunk header"));

    let mut over = b"data".to_vec();
    over.extend(16u32.to_le_bytes());
    over.extend([0u8; 4]);
    let over = {
        let mut out = Vec::new();
        out.extend(b"RIFF");
        out.extend(16u32.to_le_bytes());
        out.extend(b"WAVE");
        out.extend(over);
        out
    };
    assert_eq!(over.len(), 24);
    let error = fail(&wave_sheet(dir.path(), "over.wav", &over));
    assert_eq!(error.kind(), ErrorKind::DecodeTruncated);
    assert!(
        error
            .detail()
            .contains("chunk extends past the RIFF container")
    );

    let mut outside = wave_member(&{
        let mut body = pcm_fmt();
        body.extend(riff_chunk(*b"data", &[0, 0, 0, 0]));
        body
    });
    outside.push(0x11);
    let error = fail(&wave_sheet(dir.path(), "out.wav", &outside));
    assert_eq!(error.kind(), ErrorKind::DecodeCorrupt);
    assert!(error.detail().contains("outside"));
}

#[test]
fn hostile_riff_rejects_duplicate_chunks_and_accepts_an_odd_pad() {
    let dir = scratch();
    let pcm = riff_chunk(*b"data", &[0x34, 0x12, 0xfe, 0xff]);
    let fmt = pcm_fmt();
    let mut two_fmt = fmt.clone();
    two_fmt.extend(fmt.iter().copied());
    two_fmt.extend(pcm.iter().copied());
    let error = fail(&wave_sheet(dir.path(), "fmt.wav", &wave_member(&two_fmt)));
    assert_eq!(error.kind(), ErrorKind::DecodeCorrupt);
    assert!(error.detail().contains("more than one fmt chunk"));

    let mut two_data = fmt.clone();
    two_data.extend(pcm.iter().copied());
    two_data.extend(pcm.iter().copied());
    let error = fail(&wave_sheet(dir.path(), "data.wav", &wave_member(&two_data)));
    assert_eq!(error.kind(), ErrorKind::DecodeCorrupt);
    assert!(error.detail().contains("more than one data chunk"));

    let mut fmt_after = fmt.clone();
    fmt_after.extend(pcm.iter().copied());
    fmt_after.extend(fmt.iter().copied());
    let error = fail(&wave_sheet(
        dir.path(),
        "late.wav",
        &wave_member(&fmt_after),
    ));
    assert_eq!(error.kind(), ErrorKind::DecodeCorrupt);
    assert!(error.detail().contains("fmt chunk follows data"));

    let mut odd = fmt;
    odd.extend(riff_chunk(*b"fact", &[0x01]));
    odd.extend(pcm);
    let disc = import(&wave_sheet(dir.path(), "odd.wav", &wave_member(&odd)));
    assert_eq!(disc.toc().lead_out(), 151);
    let raw = &disc.toc().sectors()[150].raw;
    assert_eq!(&raw[..4], &[0x34, 0x12, 0xfe, 0xff]);
    assert!(raw[4..].iter().all(|byte| *byte == 0));
}

#[test]
fn utf16_length_is_checked_before_conversion() {
    let dir = scratch();
    let odd = write(dir.path(), "odd.cue", &[0xff, 0xfe, 0x41]);
    let error = fail(&odd);
    assert_eq!(error.kind(), ErrorKind::TextEncoding);
    assert!(error.detail().contains("odd UTF-16"));

    let units = 349_526usize;
    let mut wide = vec![0xff, 0xfe];
    wide.resize(2 + units * 2, 0);
    let (pairs, _) = wide[2..].as_chunks_mut::<2>();
    for pair in pairs {
        *pair = [0x00, 0x08];
    }
    let converted = write(dir.path(), "wide.cue", &wide);
    let error = fail(&converted);
    assert_eq!(error.kind(), ErrorKind::BoundExceeded);
    assert!(error.detail().contains("converted cue bytes"));

    let huge = dir.path().join("huge.cue");
    File::create(&huge)
        .unwrap()
        .set_len(1024 * 1024 + 2)
        .unwrap();
    let error = fail(&huge);
    assert_eq!(error.kind(), ErrorKind::BoundExceeded);
    assert!(error.detail().contains("cue bytes"));
    assert!(!error.detail().contains("converted"));
}

#[test]
fn quoting_rules_reject_adjacent_and_bare_multiword_text() {
    let dir = scratch();
    let adjacent = write(dir.path(), "adjacent.cue", b"FILE \"a.bin\"BINARY\n");
    let error = fail(&adjacent);
    assert_eq!(error.kind(), ErrorKind::CueSyntax);
    assert!(error.detail().contains("not separated"));
    assert!(error.detail().contains(":1:"));

    let bare = write(
        dir.path(),
        "bare.cue",
        b"TITLE Two Words\nFILE \"a.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    let error = fail(&bare);
    assert_eq!(error.kind(), ErrorKind::CueSyntax);
    assert!(error.detail().contains("must be quoted"));

    let writer = write(
        dir.path(),
        "writer.cue",
        b"SONGWRITER Two Words\nFILE \"a.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    assert!(fail(&writer).detail().contains("must be quoted"));

    write(dir.path(), "a.bin", &audio_file(1, 1));
    let ok = write(
        dir.path(),
        "ok.cue",
        b"TITLE Hello\nTITLE \"Two Words\"\nPERFORMER \"A B\"\nFILE \"a.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    let disc = import(&ok);
    let texts = &disc.manifest().provenance.texts;
    assert!(
        texts
            .iter()
            .any(|text| text.tag == "TITLE" && text.value == "Hello")
    );
    assert!(
        texts
            .iter()
            .any(|text| text.tag == "TITLE" && text.value == "Two Words")
    );
    assert!(
        texts
            .iter()
            .any(|text| text.tag == "PERFORMER" && text.value == "A B")
    );
}

#[test]
fn raw_mode1_reports_edc_and_ecc_and_keeps_bytes() {
    let dir = scratch();
    let mut payload = vec![0u8; 2048];
    payload[0] = 0x5a;
    write(dir.path(), "cook.bin", &payload);
    let cooked = write(
        dir.path(),
        "cook.cue",
        b"FILE \"cook.bin\" BINARY\nTRACK 01 MODE1/2048\nINDEX 01 00:00:00\n",
    );
    let good = import(&cooked).toc().sectors()[150].raw;
    write(dir.path(), "raw.bin", &good);
    let raw_cue = write(
        dir.path(),
        "raw.cue",
        b"FILE \"raw.bin\" BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n",
    );
    let disc = import(&raw_cue);
    assert_eq!(disc.toc().sectors()[150].raw, good);
    assert!(
        disc.manifest()
            .provenance
            .anomalies
            .iter()
            .all(|note| !note.contains("edc") && !note.contains("ecc"))
    );

    let mut flipped_edc = good;
    flipped_edc[2064] ^= 0xff;
    write(dir.path(), "edc.bin", &flipped_edc);
    let edc_cue = write(
        dir.path(),
        "edc.cue",
        b"FILE \"edc.bin\" BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n",
    );
    let disc = import(&edc_cue);
    assert_eq!(disc.toc().sectors()[150].raw[2064], flipped_edc[2064]);
    assert!(
        disc.manifest()
            .provenance
            .anomalies
            .iter()
            .any(|note| note.contains("edc"))
    );

    let mut parity = good;
    parity[2076] ^= 0xff;
    write(dir.path(), "ecc.bin", &parity);
    let parity_cue = write(
        dir.path(),
        "ecc.cue",
        b"FILE \"ecc.bin\" BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n",
    );
    let disc = import(&parity_cue);
    assert_eq!(disc.toc().sectors()[150].raw[2076], parity[2076]);
    let note = disc
        .manifest()
        .provenance
        .anomalies
        .iter()
        .find(|item| item.contains("absolute 150"))
        .unwrap();
    assert!(note.contains("ecc"));
    assert!(!note.contains("edc"));
}

#[test]
fn bare_relative_cue_uses_the_current_directory() {
    let dir = scratch();
    write(dir.path(), "a.bin", &audio_file(1, 1));
    write(
        dir.path(),
        "sheet.cue",
        b"FILE \"a.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    let restore = RestoreDir(std::env::current_dir().unwrap());
    std::env::set_current_dir(dir.path()).unwrap();
    assert_eq!(import(Path::new("sheet.cue")).toc().lead_out(), 151);
    drop(restore);
}

#[test]
fn hashed_wave_pass_rejects_a_trailing_chunk_rewritten_as_data() {
    let dir = scratch();
    let mut body = pcm_fmt();
    body.extend(riff_chunk(*b"data", &[0, 0, 0, 0]));
    let junk_at = 12 + body.len();
    body.extend(riff_chunk(*b"JUNK", &[1, 2, 3, 4]));
    let bytes = wave_member(&body);
    assert_eq!(&bytes[junk_at..junk_at + 4], b"JUNK");
    let cue = wave_sheet(dir.path(), "a.wav", &bytes);
    assert_eq!(import(&cue).toc().lead_out(), 151);

    let wav = dir.path().join("a.wav");
    let hits = AtomicUsize::new(0);
    let flip = || {
        let seen = hits.fetch_add(1, Ordering::Relaxed);
        // import start, then prepare (survey), then fill. Rewrite only then.
        if seen == 2 {
            let mut file = OpenOptions::new().write(true).open(&wav).unwrap();
            file.seek(SeekFrom::Start(u64::try_from(junk_at).unwrap()))
                .unwrap();
            file.write_all(b"data").unwrap();
        }
        false
    };
    let error = expect_err(import_cue(&cue, &ImportOptions::cancelling(&flip)));
    assert_eq!(error.kind(), ErrorKind::DecodeCorrupt);
    assert!(error.detail().contains("more than one data chunk"));
    // fill_wave runs inside the data chunk, before the trailing chunk is checked.
    assert!(hits.load(Ordering::Relaxed) >= 4);
}
