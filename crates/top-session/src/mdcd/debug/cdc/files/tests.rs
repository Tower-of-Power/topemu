// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::mcd_cdc_fixture::{self as fixture, directory, record};
use alloc::{boxed::Box, format, sync::Arc};
use top_core::{
    CdIndex, CdLayout, CdRawStatus, CdSession, CdTrack, CdTrackExtent, FrameSource, MediaFault,
};

const FOLDER: u8 = 2;
const ASSOCIATED: u8 = 4;
const CONTINUES: u8 = 0x80;

/// The fixture's disc with other contents in some sectors.
fn with(sectors: &[(i32, &[u8])]) -> CdMedia {
    fixture::disc_of(true, |lba| {
        let patch = sectors.iter().find(|(at, _)| *at == lba);
        patch.map_or_else(
            || fixture::raw(lba),
            |(_, user)| fixture::sector(lba, Some(user)),
        )
    })
}

fn patched(at: i32, user: &[u8]) -> CdMedia {
    with(&[(at, user)])
}

/// The fixture's disc with these records in the root directory.
fn root(entries: &[Vec<u8>]) -> MdDiscFiles {
    index(&patched(18, &directory(18, 18, entries)), BLOCKS)
}

/// The fixture's primary descriptor with other bytes from `at` on.
fn primary(at: usize, bytes: &[u8]) -> Vec<u8> {
    let mut volume = fixture::volume(16).unwrap();
    volume[at..at + bytes.len()].copy_from_slice(bytes);
    volume
}

/// `record` with these volume numbers, in each byte order.
fn on_volume(mut record: Vec<u8>, [little, big]: [u8; 2]) -> Vec<u8> {
    record[28..32].copy_from_slice(&[little, 0, 0, big]);
    record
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
    assert_eq!(status(&patched(16, &primary(166, &[1]))), Status::Malformed);
    assert_eq!(status(&patched(17, &[])), Status::Malformed);

    let mode2 = fixture::disc_of(true, |lba| {
        let mut raw = fixture::raw(lba);
        if lba == 19 {
            raw[15] = 2;
            raw[16..24].fill(0);
        }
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
    assert_eq!(index(&disc, 4).status, Status::Indexed);

    // Two descriptors and a root directory of empty sectors.
    let long = |sectors: u32| {
        let folder = record(&[0], FOLDER, (18, sectors * 2048));
        let mut volume = primary(156, &folder);
        volume[80..88].copy_from_slice(&fixture::both(550));
        fixture::disc_to(700, true, |lba| match lba {
            16 => fixture::sector(lba, Some(&volume)),
            17 => fixture::raw(lba),
            _ => fixture::sector(lba, Some(&[])),
        })
    };
    assert_eq!(index(&long(510), BLOCKS).status, Status::Indexed);
    assert_eq!(status(&long(511)), Status::TooLarge);
}

#[test]
fn a_hierarchy_has_eight_levels_at_most() {
    // Directories of one sector each from LBA 24 on, one in the other.
    let nested = |folders: u32| {
        let mut sectors = Vec::new();
        for level in 0..=folders {
            let at = if level == 0 { 18 } else { 23 + level };
            let entry = if level == folders {
                record(b"DEEP.BIN;1", 0, (40, 10))
            } else {
                record(b"D", FOLDER, (24 + level, 2048))
            };
            sectors.push((i32::try_from(at).unwrap(), directory(at, 18, &[entry])));
        }
        let sectors: Vec<_> = sectors.iter().map(|(at, user)| (*at, &user[..])).collect();
        with(&sectors)
    };
    // The root is the first level.
    let files = index(&nested(7), BLOCKS);
    assert_eq!(files.status, Status::Indexed);
    assert_eq!(rows(&files), [("D/D/D/D/D/D/D/DEEP.BIN;1", 40, 0, 10, 10)]);
    assert_eq!(status(&nested(8)), Status::Malformed);
}

#[test]
fn a_supplementary_descriptor_does_not_replace_the_primary_tree() {
    let folder = |lba| record(&[0], FOLDER, (lba, 2048));
    let volume = primary(156, &folder(30));
    let mut second = primary(156, &folder(31));
    second[0] = 2;
    let end = fixture::volume(17).unwrap();
    let main = |name: &[u8]| record(name, 0, fixture::MAIN_EXTENT);
    let disc = with(&[
        (16, &volume),
        (17, &second),
        (18, &end),
        (30, &directory(30, 30, &[main(b"MAIN.BIN;1")])),
        (31, &directory(31, 31, &[main(b"Main program.bin")])),
    ]);
    assert_eq!(
        rows(&index(&disc, BLOCKS)),
        [(fixture::MAIN, 23, 0, 2048, 2048)]
    );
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

/// The sectors of `disc` in sessions of one data track each, given by the
/// frames of its start, INDEX 01 and end.
fn sessions(disc: &CdMedia, tracks: &[[u32; 3]]) -> CdMedia {
    let extent = |&[start, index_one, end]: &[u32; 3]| CdTrackExtent {
        start,
        stored_start: start,
        index_one,
        program_end: end,
        raw_program_end: end,
        end,
        indices: Box::new([CdIndex {
            number: 1,
            absolute: index_one,
        }]),
        stored_pregap: CdRawStatus::Stored,
        virtual_pregap: CdRawStatus::Synthesized,
    };
    let descriptor = |&[start, index_one, _]: &[u32; 3]| CdTrack {
        start,
        index_one,
        data: true,
    };
    let session = |(track, &[start, _, lead_out]): (u8, &[u32; 3])| CdSession {
        first_track: track,
        last_track: track,
        start,
        lead_out,
    };
    let layout = CdLayout::new(
        (1..).zip(tracks).map(session).collect(),
        tracks.iter().map(extent).collect(),
    )
    .unwrap();
    CdMedia::with_layout(tracks.iter().map(descriptor).collect(), Arc::new(layout))
        .unwrap()
        .with_sectors(disc.sectors().into())
        .unwrap()
}

#[test]
fn the_gap_after_track_1_holds_no_files() {
    // The volume claims the whole disc.
    let volume = primary(80, &fixture::both(160));
    let root = directory(
        18,
        18,
        &[
            record(b"GAP.BIN;1", 0, (75, 2048)),
            record(b"LAST.BIN;1", 0, (49, 2048)),
            record(b"NEXT.BIN;1", 0, (150, 2048)),
            record(b"PAST.BIN;1", 0, (49, 2049)),
        ],
    );
    let disc = fixture::disc_to(310, true, |lba| match lba {
        16 => fixture::sector(lba, Some(&volume)),
        18 => fixture::sector(lba, Some(&root)),
        _ => fixture::raw(lba),
    });
    let two = sessions(&disc, &[[0, 150, 200], [300, 300, 310]]);
    let files = index(&two, BLOCKS);
    assert_eq!((files.files, files.omitted), (1, 3));
    assert_eq!(rows(&files), [("LAST.BIN;1", 49, 0, 2048, 2048)]);
    // One track over the same sectors holds all of them.
    let files = index(&disc, BLOCKS);
    assert_eq!((files.files, files.omitted), (4, 0));
}

#[test]
fn extents_count_from_the_origin_of_the_rows() {
    // The fixture's volume with INDEX 01 at another frame.
    let moved = |index_one: u32| {
        let by = i32::try_from(index_one).unwrap() - 150;
        let disc = fixture::disc_to(index_one + 50, true, |lba| {
            fixture::sector(lba, fixture::volume(lba - by).as_deref())
        });
        index(&sessions(&disc, &[[0, index_one, index_one + 50]]), BLOCKS)
    };
    let files = moved(160);
    assert_eq!((files.files, files.omitted), (2, 0));
    assert_eq!(
        rows(&files),
        [
            (fixture::STAGE, 30, 0, 4136, 4136),
            (fixture::MAIN, 33, 0, 2048, 2048),
        ]
    );
    let spans = |lba| {
        let spans = files.spans(lba, 16, 16, 8);
        spans
            .map(|span| (span.extent.lba, span.file_offset))
            .collect::<Vec<_>>()
    };
    assert!(spans(29).is_empty());
    assert_eq!(spans(30), [(30, 0)]);
    assert_eq!(spans(31), [(30, 2048)]);
    assert_eq!(spans(33), [(33, 0)]);

    // STAGE.BIN starts at frame 148, before LBA 0.
    let files = moved(128);
    assert_eq!((files.files, files.omitted), (1, 1));
    assert_eq!(rows(&files), [(fixture::MAIN, 1, 0, 2048, 2048)]);
}

#[test]
fn the_volume_keeps_its_own_sectors() {
    let mut descriptor = primary(80, &fixture::both(40));
    // Two path tables of one sector.
    descriptor[132..140].copy_from_slice(&fixture::both(10));
    descriptor[140..144].copy_from_slice(&25_u32.to_le_bytes());
    descriptor[148..152].copy_from_slice(&27_u32.to_be_bytes());
    let file = |name: &[u8], lba, bytes| record(name, 0, (lba, bytes));
    let entries = [
        record(b"DATA", FOLDER, (19, 2048)),
        file(b"BOOT.BIN;1", 0, 2048),
        file(b"LABEL.BIN;1", 17, 1),
        file(b"ROOT.BIN;1", 18, 2048),
        file(b"FOLDER.BIN;1", 19, 2048),
        file(b"SPAN.BIN;1", 15, 10 * 2048),
        file(b"PATH.BIN;1", 24, 2049),
        file(b"PATHS.BIN;1", 27, 1),
        file(b"BETWEEN.BIN;1", 26, 2048),
        file(b"LAST.BIN;1", 39, 2048),
        file(b"PAST.BIN;1", 39, 2049),
        file(b"OUT.BIN;1", 40, 1),
    ];
    let root = directory(18, 18, &entries);
    let files = index(&with(&[(16, &descriptor), (18, &root)]), BLOCKS);
    assert_eq!(files.status, Status::Indexed);
    assert_eq!((files.files, files.omitted), (3, 9));
    assert_eq!(
        rows(&files),
        [
            (fixture::STAGE, 20, 0, 4136, 4136),
            ("BETWEEN.BIN;1", 26, 0, 2048, 2048),
            ("LAST.BIN;1", 39, 0, 2048, 2048),
        ]
    );
}

#[test]
fn files_on_another_volume_of_the_set_are_counted() {
    let files = root(&[
        record(b"HERE.BIN;1", 0, (30, 1)),
        on_volume(record(b"OTHER.BIN;1", 0, (31, 1)), [2, 2]),
        on_volume(record(b"TORN.BIN;1", 0, (32, 1)), [1, 2]),
        record(b"SPLIT.BIN;1", CONTINUES, (33, 2048)),
        on_volume(record(b"SPLIT.BIN;1", 0, (34, 1)), [2, 2]),
    ]);
    assert_eq!((files.files, files.omitted), (1, 3));
    assert_eq!(rows(&files), [("HERE.BIN;1", 30, 0, 1, 1)]);
}

#[test]
fn volume_numbers_that_do_not_fit_give_no_files() {
    for numbers in [[2, 2], [1, 2]] {
        let folder = on_volume(record(b"DATA", FOLDER, (19, 2048)), numbers);
        assert_eq!(root(&[folder]).status, Status::Malformed);
    }
    for numbers in [
        // Size of the set, then the number: byte orders that differ, a
        // number over the size, and a root directory on another volume.
        [1, 0, 0, 2, 1, 0, 0, 1],
        [2, 0, 0, 2, 1, 0, 0, 2],
        [0, 0, 0, 0, 1, 0, 0, 1],
        [2, 0, 0, 2, 2, 0, 0, 2],
    ] {
        let volume = primary(120, &numbers);
        assert_eq!(status(&patched(16, &volume)), Status::Malformed);
    }
    // The second volume of a set of two, with all of it at hand.
    let folder = on_volume(record(&[0], FOLDER, (18, 2048)), [2, 2]);
    let mut volume = primary(120, &[2, 0, 0, 2, 2, 0, 0, 2]);
    volume[156..190].copy_from_slice(&folder);
    let main = on_volume(record(b"MAIN.BIN;1", 0, fixture::MAIN_EXTENT), [2, 2]);
    let root = directory(18, 18, &[main]);
    let files = index(&with(&[(16, &volume), (18, &root)]), BLOCKS);
    assert_eq!(rows(&files), [(fixture::MAIN, 23, 0, 2048, 2048)]);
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
    let known = super::super::DiscFiles::default();
    let broken = [Arc::new(disc)];
    let good = [Arc::new(fixture::disc())];
    let status = |discs: &[Arc<CdMedia>]| known.of(0, || discs).unwrap().status;
    assert_eq!(status(&broken), Status::Unreadable);
    assert_eq!(status(&good), Status::Indexed);
    assert_eq!(status(&broken), Status::Indexed);
}
