// SPDX-License-Identifier: MPL-2.0
//! Synthetic square tones only. Vendor contract: MD+ spec §3 (official).
use std::fs::{self, File};
use std::path::Path;

use sha2::{Digest, Sha256};
use tempfile::TempDir;
use top_content::{
    ErrorKind, ImportOptions, MdPlusLoop, MdPlusPack, import_cue, import_mdplus_cue,
};

fn tone(pairs: usize) -> Vec<u8> {
    (0..pairs)
        .flat_map(|i| {
            let left: i16 = if i % 100 < 50 { 12000 } else { -12000 };
            let right = -left / 2;
            [left.to_le_bytes(), right.to_le_bytes()].concat()
        })
        .collect()
}

fn wav(pcm: &[u8], rate: u32, channels: u16) -> Vec<u8> {
    let mut bytes = b"RIFF".to_vec();
    bytes.extend((36 + u32::try_from(pcm.len()).unwrap()).to_le_bytes());
    bytes.extend(b"WAVEfmt \x10\0\0\0\x01\0");
    bytes.extend(channels.to_le_bytes());
    bytes.extend(rate.to_le_bytes());
    bytes.extend((rate * u32::from(channels) * 2).to_le_bytes());
    bytes.extend((channels * 2).to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(u32::try_from(pcm.len()).unwrap().to_le_bytes());
    bytes.extend(pcm);
    bytes
}

fn cue(dir: &Path, text: &str) -> std::path::PathBuf {
    let path = dir.join("pack.cue");
    fs::write(&path, text).unwrap();
    path
}

fn load(path: &Path) -> MdPlusPack {
    import_mdplus_cue(path, &ImportOptions::new()).unwrap()
}

fn fail(path: &Path) -> top_content::DiscError {
    import_mdplus_cue(path, &ImportOptions::new())
        .err()
        .expect("must refuse")
}

#[test]
fn wav_bin_pcm_hashes_and_determinism() {
    let dir = TempDir::new().unwrap();
    let pcm = tone(3 * 588);
    fs::write(dir.path().join("tone.wav"), wav(&pcm, 44100, 2)).unwrap();
    fs::write(dir.path().join("tone.bin"), &pcm).unwrap();
    let path = cue(
        dir.path(),
        "FILE tone.wav WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    let wave = load(&path);
    assert_eq!(wave.fingerprint(), load(&path).fingerprint());
    let track = &wave.tracks()[0];
    assert_eq!(track.number, 1);
    assert_eq!(track.start_sector, 150);
    assert_eq!(track.start_sample, 150 * 588);
    assert_eq!(track.length_sectors, 3);
    assert_eq!(track.length_samples, 3 * 588);
    assert_eq!(track.loop_mode, MdPlusLoop::Inherit);
    assert!(!track.loop_from_cue);
    assert_eq!(track.pcm_sha256, <[u8; 32]>::from(Sha256::digest(&pcm)));
    assert_eq!(&wave.toc().sectors()[150].raw, &pcm[..2352]);
    let binary = load(&cue(
        dir.path(),
        "FILE tone.bin BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    ));
    assert_eq!(binary.fingerprint(), wave.fingerprint());
    assert_eq!(binary.tracks(), wave.tracks());
    let (toc, tracks, fingerprint) = binary.into_parts();
    assert_eq!(toc.lead_out(), 153);
    assert_eq!(tracks, wave.tracks().into());
    assert_eq!(fingerprint, wave.fingerprint());
}

#[test]
fn all_directives_override_commands_and_bind_identity() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("tone.bin"), tone(4 * 588)).unwrap();
    let base = "FILE tone.bin BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n";
    let inherited = load(&cue(dir.path(), base));
    assert_eq!(
        inherited.tracks()[0].loop_mode.resolve_sectors(true, 2),
        (true, 2)
    );
    assert_eq!(
        inherited.tracks()[0].loop_mode.resolve_sectors(false, 0),
        (false, 0)
    );
    for (comment, setting, resolved) in [
        (
            "REM LOOP",
            MdPlusLoop::Loop { offset_sectors: 0 },
            (true, 0),
        ),
        (
            "REM LOOP 2",
            MdPlusLoop::Loop { offset_sectors: 2 },
            (true, 2),
        ),
        ("REM NOLOOP", MdPlusLoop::NoLoop, (false, 0)),
    ] {
        let pack = load(&cue(dir.path(), &format!("{base}{comment}\n")));
        assert_eq!(pack.tracks()[0].loop_mode, setting);
        assert!(pack.tracks()[0].loop_from_cue);
        assert_eq!(setting.resolve_sectors(false, 3), resolved);
        assert_eq!(setting.resolve_sectors(true, 3), resolved);
        assert_ne!(pack.fingerprint(), inherited.fingerprint());
        assert_eq!(
            pack.tracks()[0].pcm_sha256,
            inherited.tracks()[0].pcm_sha256
        );
    }
}

#[test]
fn monolithic_bin_track_numbers_and_wav_members() {
    let dir = TempDir::new().unwrap();
    let pcm = tone(588);
    fs::write(
        dir.path().join("disc.bin"),
        [pcm.clone(), pcm.clone()].concat(),
    )
    .unwrap();
    let bin = load(&cue(
        dir.path(),
        "FILE disc.bin BINARY\nTRACK 01 AUDIO\nREM NOLOOP\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nREM LOOP\nINDEX 01 00:00:01\n",
    ));
    fs::write(dir.path().join("a.wav"), wav(&pcm, 44100, 2)).unwrap();
    fs::write(dir.path().join("b.wav"), wav(&pcm, 44100, 2)).unwrap();
    let wave = load(&cue(
        dir.path(),
        "FILE a.wav WAVE\nTRACK 01 AUDIO\nREM NOLOOP\nINDEX 01 00:00:00\nFILE b.wav WAVE\nTRACK 02 AUDIO\nREM LOOP\nINDEX 01 00:00:00\n",
    ));
    assert_eq!(wave.fingerprint(), bin.fingerprint());
    assert_eq!(wave.tracks(), bin.tracks());
    assert_eq!(wave.tracks()[1].start_sector, 151);
}

#[test]
fn undefined_loop_and_layout_cases_fail_closed() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("tone.bin"), tone(4 * 588)).unwrap();
    let base = "FILE tone.bin BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n";
    for suffix in [
        "REM LOOP\nREM NOLOOP",
        "REM LOOP\nREM LOOP",
        "REM LOOP -1",
        "REM LOOP 4",
        "REM LOOP 9999999999999999",
        "REM LOOP 1.5",
        "REM LOOP  1",
        "REM loop",
        "rem LOOP",
        "REM NOLOOP 1",
        "REM \"LOOP\"",
        "REM LOOP\t1",
        "INDEX 02 00:00:01",
        "POSTGAP 00:00:01",
    ] {
        let error = fail(&cue(dir.path(), &format!("{base}{suffix}\n")));
        assert!(error.detail().contains("U-0532"), "{suffix}: {error}");
    }
    for text in [
        "REM LOOP\nFILE tone.bin BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
        "FILE tone.bin BINARY\nTRACK 01 AUDIO\nINDEX 00 00:00:00\nINDEX 01 00:00:01\n",
        "FILE tone.bin BINARY\nTRACK 01 AUDIO\nPREGAP 00:02:00\nINDEX 01 00:00:00\n",
        "FILE tone.bin BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n",
    ] {
        assert!(fail(&cue(dir.path(), text)).detail().contains("U-0532"));
    }
    let set = "FILE tone.bin BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\nFILE other.bin BINARY\nTRACK 02 AUDIO\nINDEX 01 00:00:00\n";
    assert!(fail(&cue(dir.path(), set)).detail().contains("U-0533"));
}

#[test]
fn c1_member_and_timeline_errors_remain_enforced() {
    let dir = TempDir::new().unwrap();
    for (member, expected) in [
        ("missing.bin", ErrorKind::MissingMember),
        ("../escape.bin", ErrorKind::UnsafePath),
    ] {
        let text = format!("FILE {member} BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n");
        assert_eq!(fail(&cue(dir.path(), &text)).kind(), expected);
    }
    fs::write(dir.path().join("tone.bin"), tone(588)).unwrap();
    for text in [
        "FILE tone.bin BINARY\nTRACK 02 AUDIO\nINDEX 01 00:00:00\n",
        "FILE tone.bin BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:01\n",
        "FILE tone.bin BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nINDEX 01 00:00:00\n",
    ] {
        fail(&cue(dir.path(), text));
    }
}

#[test]
fn compressed_and_non_cdda_wav_are_refused() {
    let dir = TempDir::new().unwrap();
    for kind in ["MP3", "FLAC", "OGG"] {
        let error = fail(&cue(
            dir.path(),
            &format!("FILE audio {kind}\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n"),
        ));
        assert_eq!(error.kind(), ErrorKind::UnsupportedFormat);
        assert!(error.detail().contains("refused"));
    }
    for (rate, channels) in [(22050, 2), (44100, 1)] {
        fs::write(dir.path().join("tone.wav"), wav(&tone(588), rate, channels)).unwrap();
        assert_eq!(
            fail(&cue(
                dir.path(),
                "FILE tone.wav WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n"
            ))
            .kind(),
            ErrorKind::UnsupportedFormat
        );
    }
    fs::write(dir.path().join("tone.wav"), b"fLaC").unwrap();
    assert_eq!(
        fail(&cue(
            dir.path(),
            "FILE tone.wav WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n"
        ))
        .kind(),
        ErrorKind::UnsupportedFormat
    );
}

#[test]
fn cap_refuses_sparse_large_pack_and_cancellation_publishes_nothing() {
    let dir = TempDir::new().unwrap();
    File::create(dir.path().join("large.bin"))
        .unwrap()
        .set_len(110_000 * 2352)
        .unwrap();
    let path = cue(
        dir.path(),
        "FILE large.bin BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    let error = fail(&path);
    assert_eq!(error.kind(), ErrorKind::ResidentLimit);
    assert!(error.detail().contains("MSU-MD resident memory cap"));
    assert_eq!(
        import_mdplus_cue(&path, &ImportOptions::cancelling(&|| true))
            .err()
            .unwrap()
            .kind(),
        ErrorKind::Cancelled
    );
}

#[test]
fn binary_declared_wave_stays_raw_and_partial_sectors_are_padded() {
    let dir = TempDir::new().unwrap();
    let encoded = wav(&tone(588), 44100, 2);
    fs::write(dir.path().join("raw.bin"), &encoded).unwrap();
    let path = cue(
        dir.path(),
        "FILE raw.bin BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    let pack = load(&path);
    let c1 = import_cue(&path, &ImportOptions::new()).unwrap();
    assert_eq!(pack.toc().sectors().len(), c1.toc().sectors().len());
    for (actual, expected) in pack.toc().sectors().iter().zip(c1.toc().sectors()) {
        assert_eq!(actual.raw, expected.raw);
        assert_eq!(actual.subcode, expected.subcode);
    }
    assert_eq!(&pack.toc().sectors()[150].raw[..44], &encoded[..44]);
    assert_eq!(pack.manifest().provenance.warnings.len(), 1);
    fs::write(dir.path().join("tone.wav"), wav(&tone(589), 44100, 2)).unwrap();
    let pack = load(&cue(
        dir.path(),
        "FILE tone.wav WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    ));
    assert_eq!(pack.tracks()[0].length_samples, 1176);
    assert_eq!(pack.manifest().provenance.files[0].sample_pairs, 589);
    assert!(
        pack.toc().sectors()[151].raw[4..]
            .iter()
            .all(|byte| *byte == 0)
    );
}

#[test]
fn imported_pack_attaches_to_native_md_pcm_without_a_cd_machine() {
    use std::num::NonZeroU64;
    use top_core::cartridge::{
        self,
        megasd::{Config, Track},
    };
    use top_core::{Board, Md, MdOptions, System};
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("tone.bin"), tone(3 * 588)).unwrap();
    let pack = load(&cue(
        dir.path(),
        "FILE tone.bin BINARY\nTRACK 01 AUDIO\nREM LOOP 1\nINDEX 01 00:00:00\n",
    ));
    let metadata: Vec<Track> = pack
        .tracks()
        .iter()
        .map(|t| {
            let (cue_loop, cue_offset_sectors) = match t.loop_mode {
                MdPlusLoop::Inherit => (0, 0),
                MdPlusLoop::Loop { offset_sectors } => (1, offset_sectors),
                MdPlusLoop::NoLoop => (2, 0),
            };
            Track {
                start_sector: t.start_sector,
                length_sectors: t.length_sectors,
                cue_loop,
                cue_offset_sectors,
            }
        })
        .collect();
    let config = Config {
        pack_fingerprint: pack.fingerprint(),
        ..Config::default()
    }
    .with_tracks(&metadata);
    let options = MdOptions {
        cartridge_board: Some(cartridge::Board {
            megasd: Some(config),
            ..cartridge::Board::linear(top_core::cartridge_ticks_per_ms(false))
        }),
        ..MdOptions::default()
    };
    let mut md = System::<Md>::load_image(
        Board::EARLY_NTSC,
        &[0; 1024],
        cartridge::Format::Raw,
        Box::new([]),
        &[],
        options,
        NonZeroU64::MIN,
    )
    .unwrap();
    md.install_megasd_audio(pack.toc().clone(), &metadata)
        .unwrap();
    assert_eq!(md.megasd_state().unwrap().cursor.hz, 161_079_525);
    let mismatched = pack.toc().clone().with_fingerprint([0; 32]);
    assert!(md.install_megasd_audio(mismatched, &metadata).is_err());
}
