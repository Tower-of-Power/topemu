// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::mcd_cdc_fixture::{self as fixture, directory, record};
use alloc::{format, sync::Arc};
use top_core::{FrameSource, MediaFault};

const FOLDER: u8 = 2;
const ASSOCIATED: u8 = 4;
const CONTINUES: u8 = 0x80;

/// The fixture's disc with other contents in one sector.
fn patched(at: i32, user: &[u8]) -> CdMedia {
    fixture::disc_of(true, |lba| {
        if lba == at {
            fixture::sector(lba, Some(user))
        } else {
            fixture::raw(lba)
        }
    })
}

/// The fixture's disc with these records in the root directory.
fn root(entries: &[Vec<u8>]) -> MdDiscFiles {
    index(&patched(18, &directory(18, 18, entries)), BLOCKS)
}

fn status(disc: &CdMedia) -> Status {
    let files = index(disc, BLOCKS);
    assert_eq!(files, MdDiscFiles::unavailable(files.status));
    files.status
}

fn rows(files: &MdDiscFiles) -> Vec<(&str, u32, u64, u32, u64)> {
    files
        .extents
        .iter()
        .map(|row| {
            let path = row.path.as_str();
            (path, row.lba, row.file_offset, row.bytes, row.size)
        })
        .collect()
}

#[test]
fn nested_files_are_listed_by_sector() {
    let files = index(&fixture::disc(), BLOCKS);
    assert_eq!(files.status, Status::Indexed);
    assert_eq!((files.files, files.omitted), (2, 0));
    assert_eq!(
        rows(&files),
        [
            (fixture::STAGE, 20, 0, 4136, 4136),
            (fixture::MAIN, 23, 0, 2048, 2048),
        ]
    );
}

#[test]
fn a_disc_without_a_readable_volume_names_the_reason() {
    let audio = fixture::disc_of(false, |_| [0; 2352]);
    assert_eq!(status(&audio), Status::NoDataTrack);
    assert_eq!(status(&patched(16, b"SEGADISCSYSTEM")), Status::NoVolume);

    // A length whose two byte orders differ, and a missing terminator.
    let mut volume = fixture::volume(16).unwrap();
    volume[166] ^= 1;
    assert_eq!(status(&patched(16, &volume)), Status::Malformed);
    assert_eq!(status(&patched(17, &[])), Status::Malformed);

    let mode2 = fixture::disc_of(true, |lba| {
        let mut raw = fixture::raw(lba);
        raw[15] = if lba == 19 { 2 } else { 1 };
        raw
    });
    assert_eq!(status(&mode2), Status::Malformed);
}

#[test]
fn cyclic_and_truncated_directories_give_no_files() {
    // DATA contains the root, then itself.
    for target in [18, 19] {
        let cycle = directory(19, 18, &[record(b"LOOP", FOLDER, (target, 2048))]);
        assert_eq!(status(&patched(19, &cycle)), Status::Malformed);
    }
    // The track has 50 sectors.
    for extent in [(60, 2048), (49, 4096), (u32::MAX, 2048)] {
        let entries = [
            record(fixture::MAIN.as_bytes(), 0, fixture::MAIN_EXTENT),
            record(b"FAR", FOLDER, extent),
        ];
        assert_eq!(root(&entries).status, Status::Malformed);
    }
    // A record longer than the rest of its directory.
    let mut cut = directory(18, 18, &[]);
    cut.resize(2040, 0);
    let mut at = 68;
    while at < 2000 {
        cut[at..at + 46].copy_from_slice(&record(b"FILLER.BIN;1", 0, (30, 1)));
        at += 46;
    }
    cut[at..].fill(0xff);
    assert_eq!(status(&patched(18, &cut)), Status::Malformed);
}

#[test]
fn the_sector_budget_stops_the_reader() {
    // Two descriptors and two directories.
    let disc = fixture::disc();
    assert_eq!(index(&disc, 3), MdDiscFiles::unavailable(Status::TooLarge));
    // The first descriptor is read twice.
    assert_eq!(index(&disc, 5).status, Status::Indexed);
}

#[test]
fn sections_of_one_file_follow_each_other() {
    let files = root(&[
        record(b"LONG.BIN;1", CONTINUES, (30, 4096)),
        record(b"LONG.BIN;1", CONTINUES, (40, 2048)),
        record(b"LONG.BIN;1", 0, (35, 100)),
        record(b"LOST.BIN;1", CONTINUES, (25, 2048)),
        record(b"NEXT.BIN;1", 0, (24, 1)),
    ]);
    assert_eq!((files.files, files.omitted), (2, 1));
    assert_eq!(
        rows(&files),
        [
            ("NEXT.BIN;1", 24, 0, 1, 1),
            ("LONG.BIN;1", 30, 0, 4096, 6244),
            ("LONG.BIN;1", 35, 6144, 100, 6244),
            ("LONG.BIN;1", 40, 4096, 2048, 6244),
        ]
    );
}

#[test]
fn files_that_cannot_be_placed_are_counted() {
    let mut interleaved = record(b"MIX.STR;1", 0, (30, 4096));
    interleaved[26] = 1;
    interleaved[27] = 1;
    let mut extended = record(b"XAR.BIN;1", 0, (30, 2048));
    extended[1] = 2;
    let files = root(&[
        record(b"AUDIO.DA;1", 0, (60, 2048)),
        record(b"CUT.BIN;1", 0, (49, 2049)),
        record(b"EMPTY.BIN;1", 0, (60, 0)),
        record(b"FORK;1", ASSOCIATED, (30, 10)),
        record(b"FORK;1", 0, (31, 10)),
        interleaved,
        record(b"\\\x8a;1", 0, (49, 2048)),
        extended,
    ]);
    assert_eq!((files.files, files.omitted), (4, 4));
    assert_eq!(
        rows(&files),
        [
            ("FORK;1", 31, 0, 10, 10),
            ("XAR.BIN;1", 32, 0, 2048, 2048),
            ("\\x5c\\x8a;1", 49, 0, 2048, 2048),
        ]
    );
}

struct Broken;

impl FrameSource for Broken {
    fn identity(&self) -> [u8; 32] {
        [0x19; 32]
    }
    fn media_digest(&self) -> [u8; 32] {
        [0x20; 32]
    }
    fn read(&self, frame: u32, _: &mut Frame) -> Result<(), MediaFault> {
        Err(MediaFault {
            frame,
            container: "test".into(),
            path: String::new(),
            code: 0,
            reason: format!("frame {frame}"),
        })
    }
}

#[test]
fn a_host_failure_is_not_a_property_of_the_disc() {
    let disc = fixture::disc().with_frame_source(Arc::new(Broken)).unwrap();
    assert_eq!(status(&disc), Status::Unreadable);

    // It is asked again, while the answer of a good disc stays.
    let recorder = super::super::Recorder::default();
    let broken = [Arc::new(disc)];
    let good = [Arc::new(fixture::disc())];
    let status = |discs: &[Arc<CdMedia>]| recorder.files(0, || discs).unwrap().status;
    assert_eq!(status(&broken), Status::Unreadable);
    assert_eq!(status(&good), Status::Indexed);
    assert_eq!(status(&broken), Status::Indexed);
}
