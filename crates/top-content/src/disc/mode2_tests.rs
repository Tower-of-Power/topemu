// SPDX-License-Identifier: MPL-2.0
//! Mode 2 tracks from CUE and CHD, with sectors built here.

use std::{fs, path::Path};

use top_core::{Frame, SectorKind};
use top_disc::mode2::{self, EdcCheck, Form, SectorFormat};

use super::chd_fixture;
use super::coding::{self, SECTOR};
use super::family::user_bytes;
use super::{ImportOptions, ResidentDisc, StreamOptions, import_cue, stream_disc};

const FIRST: u32 = 150;

/// A sector whose bytes from the subheader on are `fill`, sealed by `form`.
fn sector(absolute: u32, form: Option<Form>, fill: u8) -> [u8; SECTOR] {
    let mut raw = coding::virtual_data(absolute, true).unwrap();
    raw[16..].fill(fill);
    let submode = if form == Some(Form::Two) { 0x28 } else { 0x08 };
    // A formless sector: the two would-be subheaders differ.
    raw[16..24].copy_from_slice(&[1, 2, submode, 3, 1, 2, submode, 3]);
    match form {
        Some(Form::One) => mode2::seal_form1(&mut raw),
        Some(Form::Two) => mode2::seal_form2(&mut raw),
        None => raw[20] = 0xee,
    }
    raw
}

/// Form 1, Form 2, formless, and one of each form with a broken code.
fn program() -> Vec<[u8; SECTOR]> {
    let mut out = vec![
        sector(FIRST, Some(Form::One), 0x11),
        sector(FIRST + 1, Some(Form::Two), 0x22),
        sector(FIRST + 2, None, 0x33),
        sector(FIRST + 3, Some(Form::One), 0x44),
        sector(FIRST + 4, Some(Form::Two), 0x55),
        sector(FIRST + 5, Some(Form::Two), 0x66),
        sector(FIRST + 6, Some(Form::One), 0x77),
        sector(FIRST + 7, Some(Form::One), 0x88),
    ];
    out[3][100] ^= 1;
    out[4][100] ^= 1;
    // Form 2 may leave its code out.
    out[5][mode2::FORM2_EDC_OFFSET..].fill(0);
    out[6][2200] ^= 1;
    out
}

fn stream(path: &Path) -> ResidentDisc {
    stream_disc(
        path,
        &ImportOptions::new(),
        &StreamOptions {
            read_ahead: false,
            ..StreamOptions::default()
        },
    )
    .unwrap()
}

fn frame(disc: &ResidentDisc, absolute: u32) -> Frame {
    let mut frame = Frame::default();
    disc.toc().read_normalized(absolute, &mut frame).unwrap();
    frame
}

fn write_cue(dir: &Path) -> std::path::PathBuf {
    let cue = dir.join("disc.cue");
    fs::write(dir.join("disc.bin"), program().concat()).unwrap();
    fs::write(
        &cue,
        "FILE \"disc.bin\" BINARY\nTRACK 01 MODE2/2352\nINDEX 01 00:00:00\nPOSTGAP 00:00:02\n",
    )
    .unwrap();
    cue
}

#[test]
fn a_mode2_track_keeps_its_raw_sectors_and_reports_only_real_damage() {
    let dir = tempfile::tempdir().unwrap();
    let cue = write_cue(dir.path());
    let resident = import_cue(&cue, &ImportOptions::new()).unwrap();
    let streamed = stream(&cue);
    for disc in [&resident, &streamed] {
        assert!(disc.manifest().tracks[0].data);
        assert_eq!(
            disc.manifest().provenance.files[0].probed,
            "BINARY MODE2/2352"
        );
        for (absolute, raw) in (FIRST..).zip(program()) {
            let stored = frame(disc, absolute);
            assert_eq!(stored.raw, raw, "frame {absolute}");
            assert_eq!(stored.kind, SectorKind::Mode1, "frame {absolute}");
        }
        let provenance = &disc.manifest().provenance;
        let notes = [
            "153 kept anomalous edc+ecc",
            "154 kept anomalous edc",
            "156 kept anomalous ecc",
        ];
        assert_eq!(
            provenance.anomalies,
            notes.map(|note| format!("MODE2/2352 absolute {note}"))
        );
    }
    assert_eq!(resident.fingerprint(), streamed.fingerprint());
}

#[test]
fn virtual_gaps_of_a_mode2_track_are_empty_form2_sectors() {
    let dir = tempfile::tempdir().unwrap();
    let disc = stream(&write_cue(dir.path()));
    // Before the program at 00:01:74, and after it at 00:02:09.
    for (absolute, address) in [(149, [0, 1, 0x74]), (159, [0, 2, 9])] {
        let raw = frame(&disc, absolute).raw;
        assert_eq!(raw[12..15], address);
        assert_eq!(mode2::format(&raw), SectorFormat::Mode2Form2);
        assert_eq!(mode2::check_edc(&raw, Form::Two), EdcCheck::Match);
        assert!(mode2::data(&raw, Form::Two).iter().all(|&byte| byte == 0));
    }
}

#[test]
fn the_subheader_says_where_user_bytes_start() {
    let mark = |mut raw: [u8; SECTOR]| {
        raw[24] = 0xa1;
        raw[2071] = 0xa2;
        raw[2072] = 0xa3;
        user_bytes(&raw)
    };
    for form in [Form::One, Form::Two] {
        let user = mark(sector(FIRST, Some(form), 0x11));
        assert_eq!((user[0], user[1], user[2047]), (0xa1, 0x11, 0xa2));
    }
    let formless = mark(sector(FIRST, None, 0x11));
    assert_eq!((formless[0], formless[8], formless[2047]), (1, 0xa1, 0x11));
    let mode1 = coding::cook_mode1(&[0x42; 2048], FIRST).unwrap();
    assert_eq!(user_bytes(&mode1), [0x42; 2048]);

    let dir = tempfile::tempdir().unwrap();
    let disc = stream(&write_cue(dir.path()));
    assert_eq!(*disc.data_sector(0).unwrap().unwrap(), [0x11; 2048]);
    assert_eq!(*disc.data_sector(1).unwrap().unwrap(), [0x22; 2048]);
}

#[test]
fn a_chd_of_a_mode2_track_equals_its_cue() {
    let dir = tempfile::tempdir().unwrap();
    let cue = stream(&write_cue(dir.path()));
    let path = dir.path().join("disc.chd");
    let mut units = Vec::new();
    for raw in program() {
        units.extend(raw);
        units.extend([0; 96]);
    }
    chd_fixture::synthetic_with_data(
        &path,
        &[
            "TRACK:1 TYPE:MODE2_RAW SUBTYPE:NONE FRAMES:8 PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:2",
        ],
        &units,
    );
    let chd = stream(&path);
    assert_eq!(chd.manifest().tracks, cue.manifest().tracks);
    for absolute in 0..cue.manifest().lead_out {
        let (a, b) = (frame(&chd, absolute), frame(&cue, absolute));
        assert!(a.raw == b.raw && a.subcode == b.subcode && a.kind == b.kind);
    }
    assert_eq!(chd.fingerprint(), cue.fingerprint());
    assert_eq!(
        chd.manifest().provenance.anomalies,
        cue.manifest().provenance.anomalies
    );
}

/// The other name of the track type, and audio on the same disc.
#[test]
fn mode2_and_audio_tracks_share_a_disc() {
    let dir = tempfile::tempdir().unwrap();
    let cue = dir.path().join("disc.cue");
    let mut image = program().concat();
    image.extend([0x5a; 4 * SECTOR]);
    fs::write(dir.path().join("disc.bin"), image).unwrap();
    fs::write(
        &cue,
        "FILE \"disc.bin\" BINARY\nTRACK 01 CDI/2352\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nINDEX 01 00:00:08\n",
    )
    .unwrap();
    for disc in [
        import_cue(&cue, &ImportOptions::new()).unwrap(),
        stream(&cue),
    ] {
        let data: Vec<_> = disc.toc().tracks().iter().map(|t| t.data).collect();
        assert_eq!(data, [true, false]);
        for (absolute, raw) in (FIRST..).zip(program()) {
            assert_eq!(frame(&disc, absolute).raw, raw, "frame {absolute}");
        }
        for absolute in FIRST + 8..FIRST + 12 {
            let sector = frame(&disc, absolute);
            assert_eq!(sector.kind, SectorKind::Audio);
            assert_eq!(sector.raw, [0x5a; SECTOR]);
        }
        assert_eq!(disc.manifest().provenance.anomalies.len(), 3);
    }
}
