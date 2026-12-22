// SPDX-License-Identifier: MPL-2.0
//! ATX parsing over synthetic images built here (`top_sio::media`, rules 10
//! to 20 and the typed errors).

use top_sio::media::{DiskImage, MediaError, SectorCopy, parse_disk};

const MFM: u32 = 0x02;
const LONG_STORED: u32 = 0x04;

struct Sector {
    number: u8,
    status: u8,
    angle: u16,
    data: Vec<u8>,
}

fn sector(number: u8, status: u8, len: usize) -> Sector {
    let len = if status & 0x10 == 0 { len } else { 0 };
    Sector {
        number,
        status,
        angle: 0,
        data: vec![number; len],
    }
}

struct Track {
    number: u8,
    side: u8,
    size_code: u8,
    flags: u32,
    sectors: Vec<Sector>,
    /// Weak and extended header chunks: type, sector index and value.
    extras: Vec<(u8, u8, u16)>,
}

fn track(number: u8, sectors: Vec<Sector>) -> Track {
    Track {
        number,
        side: 0,
        size_code: 0,
        flags: 0,
        sectors,
        extras: Vec::new(),
    }
}

fn chunk(out: &mut Vec<u8>, size: usize, kind: u8, index: u8, value: u16) {
    out.extend_from_slice(&u32::try_from(size).unwrap().to_le_bytes());
    out.extend_from_slice(&[kind, index]);
    out.extend_from_slice(&value.to_le_bytes());
}

fn record(track: &Track) -> Vec<u8> {
    let count = track.sectors.len();
    let list = 8 + 8 * count;
    let data: usize = track.sectors.iter().map(|s| s.data.len()).sum();
    let mut at = 32 + list + 8 * track.extras.len() + 8;
    let size = at + data + 8;
    let mut out = vec![0; 32];
    out[..4].copy_from_slice(&u32::try_from(size).unwrap().to_le_bytes());
    out[8] = track.number;
    out[9] = track.side;
    out[10..12].copy_from_slice(&u16::try_from(count).unwrap().to_le_bytes());
    out[14] = track.size_code;
    out[16..20].copy_from_slice(&track.flags.to_le_bytes());
    out[20] = 32;
    chunk(&mut out, list, 1, 0, 0);
    for sector in &track.sectors {
        out.extend_from_slice(&[sector.number, sector.status]);
        out.extend_from_slice(&sector.angle.to_le_bytes());
        out.extend_from_slice(&u32::try_from(at).unwrap().to_le_bytes());
        at += sector.data.len();
    }
    for &(kind, index, value) in &track.extras {
        chunk(&mut out, 8, kind, index, value);
    }
    chunk(&mut out, 8 + data, 0, 0, 0);
    for sector in &track.sectors {
        out.extend_from_slice(&sector.data);
    }
    chunk(&mut out, 0, 0, 0, 0);
    assert_eq!(out.len(), size);
    out
}

fn file(records: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0; 48];
    out[..4].copy_from_slice(b"AT8X");
    out[28] = 48;
    for record in records {
        out.extend_from_slice(record);
    }
    out
}

fn image(tracks: &[Track]) -> DiskImage {
    let records: Vec<Vec<u8>> = tracks.iter().map(record).collect();
    parse_disk(&file(&records), None).unwrap()
}

fn only(image: &DiskImage, sector: u16) -> SectorCopy<'_> {
    let mut copies = image.copies(sector);
    let copy = copies.next().unwrap();
    assert!(copies.next().is_none(), "sector {sector}");
    copy
}

#[test]
fn status_and_size_of_every_condition() {
    let cases: [(u8, u8, u16); 11] = [
        (0x00, 0xff, 128),
        (0x08, 0xf7, 128),
        (0x20, 0xdf, 128),
        (0x28, 0xd7, 128),
        (0x04, 0xf9, 256),
        (0x0c, 0xf1, 256),
        (0x24, 0xd9, 256),
        (0x18, 0xe7, 128),
        (0x1c, 0xe7, 256),
        (0x10, 0xef, 128),
        // Data request without a larger sector, and the undefined bits.
        (0xc2, 0xff, 128),
    ];
    let sectors = (1u8..)
        .zip(cases)
        .map(|(n, c)| sector(n, c.0, 128))
        .collect();
    let disk = image(&[track(0, sectors)]);
    for (number, (file_status, status, size)) in (1u16..).zip(cases) {
        let copy = only(&disk, number);
        assert_eq!(
            (copy.status, copy.size),
            (status, size),
            "{file_status:#04x}"
        );
        let stored = if file_status & 0x10 == 0 { 128 } else { 0 };
        assert_eq!(copy.data.len(), stored, "{file_status:#04x}");
        assert!(!copy.mfm);
    }
}

#[test]
fn duplicates_missing_sectors_and_numbers() {
    let mut first = sector(3, 0, 128);
    first.angle = 100;
    first.data = vec![0x11; 128];
    let mut second = sector(3, 0x08, 128);
    second.angle = 26_042 + 7;
    second.data = vec![0x22; 128];
    let outside = [sector(0, 0, 128), sector(19, 0, 128)];
    let disk = image(&[track(
        0,
        [first, second].into_iter().chain(outside).collect(),
    )]);
    let copies: Vec<SectorCopy<'_>> = disk.copies(3).collect();
    // The last file entry comes first.
    assert_eq!(copies.len(), 2);
    assert_eq!((copies[0].data[0], copies[0].angle), (0x22, Some(7)));
    assert_eq!((copies[1].data[0], copies[1].angle), (0x11, Some(100)));
    assert_eq!(disk.copies(5).count(), 0);
    let geometry = disk.geometry();
    assert_eq!(
        (geometry.sectors, geometry.sectors_per_track, geometry.sides),
        (720, 18, 1)
    );
    let stored: usize = (1..=720).map(|n| disk.copies(n).count()).sum();
    assert_eq!(stored, 2);
}

#[test]
fn weak_chunks_and_extended_headers() {
    let mut track = track(
        0,
        vec![
            sector(1, 0x08, 128),
            sector(2, 0x08, 128),
            sector(3, 0x04, 128),
            sector(4, 0x00, 128),
        ],
    );
    track.extras = vec![(0x10, 0, 64), (0x10, 1, 128), (0x11, 2, 3), (0x11, 3, 3)];
    let disk = image(&[track]);
    assert_eq!(only(&disk, 1).weak, Some(64));
    assert_eq!(only(&disk, 1).status, 0xf7);
    // At or past the sector's size.
    assert_eq!(only(&disk, 2).weak, None);
    assert_eq!(only(&disk, 3).size, 1024);
    // Only a long sector is raised.
    assert_eq!(only(&disk, 4).size, 128);
}

#[test]
fn long_sectors_stored_in_full() {
    let mut full = track(0, vec![sector(1, 0x04, 256)]);
    full.flags = LONG_STORED;
    let disk = image(&[full]);
    let copy = only(&disk, 1);
    assert_eq!((copy.size, copy.data.len(), copy.status), (256, 256, 0xf9));
}

#[test]
fn density_of_track_0() {
    let build = |flags: u32, code: u8, numbers: core::ops::RangeInclusive<u8>| {
        let size = 128 << code;
        let mut track = track(0, numbers.map(|n| sector(n, 0, size)).collect());
        track.flags = flags;
        track.size_code = code;
        track
    };
    let shape = |disk: &DiskImage| {
        let g = disk.geometry();
        (g.sector_size, g.sectors, g.sectors_per_track, g.mfm)
    };
    assert_eq!(shape(&image(&[build(0, 0, 1..=18)])), (128, 720, 18, false));
    assert_eq!(
        shape(&image(&[build(MFM, 0, 1..=26)])),
        (128, 1040, 26, true)
    );
    let double = image(&[build(MFM, 1, 1..=18)]);
    assert_eq!(shape(&double), (256, 720, 18, true));
    assert_eq!(double.geometry().sector_len(3), 128);
    assert_eq!(double.geometry().sector_len(4), 256);
    assert_eq!(only(&double, 4).status, 0xff);
    assert_eq!(shape(&image(&[build(MFM, 2, 1..=9)])), (512, 720, 18, true));
    // An FM disk stays at 128 bytes, and its larger sectors are long.
    let fm = image(&[build(0, 1, 1..=18)]);
    assert_eq!(shape(&fm), (128, 720, 18, false));
    assert_eq!(only(&fm, 4).status, 0xf9);
}

#[test]
fn sides_and_track_count() {
    let side = |number: u8, side: u8, fill: u8| {
        let mut sectors = vec![sector(1, 0, 128)];
        sectors[0].data = vec![fill; 128];
        let mut track = track(number, sectors);
        track.side = side;
        track
    };
    let disk = image(&[side(40, 0, 1)]);
    assert_eq!((disk.geometry().tracks, disk.geometry().sectors), (41, 738));
    assert_eq!(only(&disk, 721).data[0], 1);

    let disk = image(&[side(0, 0, 1), side(0, 1, 2)]);
    let g = disk.geometry();
    assert_eq!((g.sides, g.tracks, g.sectors), (2, 40, 1440));
    assert_eq!(only(&disk, 1).data[0], 1);
    // Side 1 counts down from the end of the disk.
    assert_eq!(only(&disk, 1440).data[0], 2);

    let disk = image(&[side(40, 0, 1), side(0, 1, 2)]);
    assert_eq!(
        (disk.geometry().tracks, disk.geometry().sectors),
        (80, 2880)
    );
}

#[test]
fn other_records_and_the_terminator_region() {
    let good = record(&track(0, vec![sector(1, 0, 128)]));
    let mut other = good.clone();
    other[4] = 1;
    let mut third_side = good.clone();
    third_side[9] = 2;
    let disk = parse_disk(&file(&[other, third_side, good.clone()]), None).unwrap();
    assert_eq!(only(&disk, 1).data, [1; 128]);

    // No sector data chunk: the data follows the terminator.
    let mut bare = good[..48].to_vec();
    bare.extend_from_slice(&[0; 8]);
    bare.extend_from_slice(&[0x77; 128]);
    bare[44..48].copy_from_slice(&56u32.to_le_bytes());
    let size = u32::try_from(bare.len()).unwrap();
    bare[..4].copy_from_slice(&size.to_le_bytes());
    let disk = parse_disk(&file(&[bare]), None).unwrap();
    assert_eq!(only(&disk, 1).data, [0x77; 128]);
}

#[test]
fn accepted_tails() {
    let good = file(&[record(&track(0, vec![sector(1, 0, 128)]))]);
    for tail in [&[][..], &[0; 4], &[0, 0, 0, 0, 9, 9]] {
        let mut bytes = good.clone();
        bytes.extend_from_slice(tail);
        assert!(parse_disk(&bytes, None).is_ok(), "{tail:?}");
    }
    let empty = parse_disk(&file(&[]), None).unwrap();
    assert_eq!(empty.geometry().sectors, 720);
    assert_eq!(empty.copies(1).count(), 0);
}

#[test]
fn every_invalid_file_has_its_error() {
    use MediaError::{
        BadRecordSize, BadSectorIndex, DataOutOfRange, DuplicateTrack, MissingSectorList,
        ShortSectorList, Truncated, UnterminatedChunks,
    };
    // One record: header at 0, list chunk at 32 (one entry at 40), data chunk
    // at 48, its 128 bytes at 56, terminator at 184.
    let good = record(&track(0, vec![sector(1, 0, 128)]));
    let edited = |at: usize, bytes: &[u8]| {
        let mut record = good.clone();
        record[at..at + bytes.len()].copy_from_slice(bytes);
        file(&[record])
    };
    let word = |value: u32| value.to_le_bytes();
    let with_extra = |kind: u8| {
        let mut track = track(0, vec![sector(1, 0, 128)]);
        track.extras = vec![(kind, 1, 0)];
        file(&[record(&track)])
    };
    let whole = file(std::slice::from_ref(&good));
    let mut short_tail = whole.clone();
    short_tail.extend_from_slice(&[1, 0, 0, 0]);
    let mut stub_tail = whole.clone();
    stub_tail.extend_from_slice(&[0; 3]);
    let mut far = whole.clone();
    far[28..32].copy_from_slice(&word(10_000));

    let cases = [
        (whole[..47].to_vec(), Truncated),
        (far, Truncated),
        (whole[..whole.len() - 1].to_vec(), Truncated),
        (short_tail, Truncated),
        (stub_tail, Truncated),
        (edited(0, &word(31)), BadRecordSize),
        (edited(0, &word(0)), BadRecordSize),
        (edited(32, &word(7)), BadRecordSize),
        (file(&[good.clone(), good.clone()]), DuplicateTrack),
        (edited(184, &word(8)), UnterminatedChunks),
        (edited(48, &word(1000)), UnterminatedChunks),
        (edited(20, &word(1000)), UnterminatedChunks),
        (edited(36, &[2]), MissingSectorList),
        (edited(10, &[2]), ShortSectorList),
        (edited(44, &word(55)), DataOutOfRange),
        (edited(44, &word(57)), DataOutOfRange),
        (edited(44, &word(u32::MAX)), DataOutOfRange),
        (with_extra(0x10), BadSectorIndex),
        (with_extra(0x11), BadSectorIndex),
    ];
    for (i, (bytes, error)) in cases.into_iter().enumerate() {
        assert_eq!(parse_disk(&bytes, None), Err(error), "case {i}");
    }
}

#[test]
fn too_many_copies() {
    // 512 tracks of 129 sectors without data.
    let records: Vec<Vec<u8>> = (0..=1)
        .flat_map(|side| (0..=255).map(move |number| (side, number)))
        .map(|(side, number)| {
            let mut track = track(number, (0..129).map(|_| sector(1, 0x10, 0)).collect());
            track.side = side;
            record(&track)
        })
        .collect();
    assert_eq!(parse_disk(&file(&records), None), Err(MediaError::TooLarge));
}
