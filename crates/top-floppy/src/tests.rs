// SPDX-License-Identifier: MPL-2.0
use alloc::vec;
use alloc::vec::Vec;

use top_state::MemId;

use super::*;

/// Bytes in a turn: 2HD and 2DD at double density, 2DD at single density.
const HIGH: usize = 10_416;
const LOW: usize = 6_250;
const SINGLE: usize = 3_125;

/// A sector of a container under construction.
#[derive(Clone)]
struct Part {
    id: [u8; 4],
    density: u8,
    deleted: u8,
    status: u8,
    data: Vec<u8>,
}

fn part(id: [u8; 4], fill: u8) -> Part {
    Part {
        id,
        density: 0,
        deleted: 0,
        status: 0,
        data: vec![fill; 128 << id[3]],
    }
}

/// A container with these tracks and a table of `entries`.
fn container(media: u8, entries: usize, tracks: &[(usize, Vec<Part>)]) -> Vec<u8> {
    let mut disk = vec![0; NAME_AND_FLAGS + entries * 4];
    disk[MEDIA] = media;
    for (track, parts) in tracks {
        let offset = (disk.len() as u32).to_le_bytes();
        disk[NAME_AND_FLAGS + track * 4..][..4].copy_from_slice(&offset);
        for part in parts {
            disk.extend(part.id);
            disk.extend((parts.len() as u16).to_le_bytes());
            disk.extend([part.density, part.deleted, part.status]);
            disk.extend([0; 5]);
            disk.extend((part.data.len() as u16).to_le_bytes());
            disk.extend(&part.data);
        }
    }
    let size = (disk.len() as u32).to_le_bytes();
    disk[DISK_SIZE..][..4].copy_from_slice(&size);
    disk
}

fn open_one(bytes: &[u8]) -> FloppyImage {
    let mut disks = FloppyImage::open(bytes).expect("a disk");
    assert_eq!(disks.len(), 1);
    disks.remove(0)
}

fn turn(disk: &FloppyImage, place: (u8, u8), double: bool, cells: usize) -> Vec<Cell> {
    (0..cells)
        .map(|cell| disk.cell(Some(place), double, cells, cell))
        .collect()
}

/// What a controller finds on a track: the place of each mark, the mark and
/// the bytes after it.
fn marks(track: &[Cell], double: bool) -> Vec<(usize, u8, Vec<u8>)> {
    let found = |at: usize| {
        if double {
            at >= 3 && !track[at].missing_clock && track[at - 3..at].iter().all(|c| c.missing_clock)
        } else {
            track[at].missing_clock
        }
    };
    let after = |at: usize| track[at + 1..].iter().map(|cell| cell.value).collect();
    (0..track.len())
        .filter(|at| found(*at))
        .map(|at| (at, track[at].value, after(at)))
        .collect()
}

/// Polynomial division by the bits, written apart from the crate's.
fn checksum(bytes: &[u8]) -> u16 {
    let mut rest = 0xffff_u32;
    for bit in bytes
        .iter()
        .flat_map(|b| (0..8).rev().map(move |n| b >> n & 1))
    {
        rest = rest << 1 ^ u32::from(bit) << 16;
        if rest & 0x1_0000 != 0 {
            rest ^= 0x1_1021;
        }
    }
    rest as u16
}

fn good(double: bool, mark: u8, field: &[u8]) -> bool {
    let mut all = if double { vec![0xa1; 3] } else { vec![] };
    all.push(mark);
    all.extend(field);
    checksum(&all) == 0
}

#[test]
fn each_dump_has_all_its_sectors() {
    for (cylinders, sectors, code, kind, rpm, cells) in [
        (80, 8, 2, Kind::DoubleDensity, 300, LOW),
        (80, 9, 2, Kind::DoubleDensity, 300, LOW),
        (77, 8, 3, Kind::HighDensity, 360, HIGH),
        (80, 8, 3, Kind::HighDensity, 360, HIGH),
        (80, 18, 2, Kind::HighDensity, 300, 12_500),
    ] {
        let size = 128_usize << code;
        // Each sector starts with its place in the file.
        let mut bytes = vec![0xe5; cylinders * 2 * sectors * size];
        for (number, sector) in bytes.chunks_mut(size).enumerate() {
            sector[..2].copy_from_slice(&(number as u16).to_be_bytes());
        }
        let disk = open_one(&bytes);
        assert_eq!((disk.kind(), disk.rpm()), (kind, rpm));
        assert!(!disk.protected());
        for (cylinder, side) in [(0, 0), (0, 1), (41, 0), (cylinders - 1, 1)] {
            let track = turn(&disk, (cylinder as u8, side), true, cells);
            let marks = marks(&track, true);
            assert_eq!(marks.len(), 1 + 2 * sectors);
            assert_eq!(marks[0].1, 0xfc);
            for number in 1..=sectors {
                let (_, mark, id) = &marks[2 * number - 1];
                assert_eq!(*mark, 0xfe);
                assert_eq!(id[..4], [cylinder as u8, side, number as u8, code]);
                assert!(good(true, 0xfe, &id[..6]));
                let (_, mark, data) = &marks[2 * number];
                assert_eq!(*mark, 0xfb);
                let place = (cylinder * 2 + usize::from(side)) * sectors + number - 1;
                assert_eq!(data[..2], (place as u16).to_be_bytes());
                assert!(data[2..size].iter().all(|byte| *byte == 0xe5));
                assert!(good(true, 0xfb, &data[..size + 2]));
            }
        }
        let past = turn(&disk, (cylinders as u8, 0), true, cells);
        assert_eq!(marks(&past, true).len(), 1);
    }
}

#[test]
fn double_density_track() {
    let disk = open_one(&vec![0; 1_261_568]);
    let track = turn(&disk, (0, 0), true, HIGH);
    let mut start = 0;
    // An ID or a checksum has no expected value here.
    for (expected, length) in [
        (Some((0x4e, false)), 80),
        (Some((0, false)), 12),
        (Some((0xc2, true)), 3),
        (Some((0xfc, false)), 1),
        (Some((0x4e, false)), 50),
        (Some((0, false)), 12),
        (Some((0xa1, true)), 3),
        (Some((0xfe, false)), 1),
        (None, 6),
        (Some((0x4e, false)), 22),
        (Some((0, false)), 12),
        (Some((0xa1, true)), 3),
        (Some((0xfb, false)), 1),
        (Some((0, false)), 1024),
        (None, 2),
        (Some((0x4e, false)), 116),
        (Some((0, false)), 12),
    ] {
        if let Some((value, missing_clock)) = expected {
            let cell = Cell {
                value,
                missing_clock,
            };
            assert_eq!(track[start..start + length], vec![cell; length], "{start}");
        }
        start += length;
    }
    // The usual checksum of the first ID of a disk with 512 bytes.
    let disk = open_one(&vec![0; 655_360]);
    let track = turn(&disk, (0, 0), true, LOW);
    let id: Vec<u8> = track[162..168].iter().map(|cell| cell.value).collect();
    assert_eq!(id, [0, 0, 1, 2, 0xca, 0x6f]);
}

#[test]
fn single_density_track() {
    let mut parts = [part([0, 0, 1, 0], 0x11), part([0, 0, 2, 0], 0x22)];
    parts[0].density = 0x40;
    let disk = open_one(&container(MEDIA_2DD, 164, &[(0, parts.to_vec())]));
    let track = turn(&disk, (0, 0), false, SINGLE);
    let found = marks(&track, false);
    let places: Vec<_> = found.iter().map(|(at, mark, _)| (*at, *mark)).collect();
    assert_eq!(places, [(46, 0xfc), (79, 0xfe), (103, 0xfb)]);
    assert!(good(false, 0xfe, &found[1].2[..6]));
    assert_eq!(found[2].2[..128], [0x11; 128]);
    assert!(good(false, 0xfb, &found[2].2[..130]));
    assert_eq!(track[0].value, 0xff);
    // The other sector is there at the other density only.
    let track = turn(&disk, (0, 0), true, LOW);
    let found = marks(&track, true);
    assert_eq!(found.len(), 3);
    assert_eq!(found[1].2[..4], [0, 0, 2, 0]);
}

#[test]
fn faults_and_deleted_data() {
    let track = |change: fn(&mut Part)| {
        let mut parts = [part([0, 0, 1, 1], 0x33), part([0, 0, 2, 1], 0x44)];
        change(&mut parts[0]);
        let disk = open_one(&container(MEDIA_2HD, 164, &[(0, parts.to_vec())]));
        let track = turn(&disk, (0, 0), true, HIGH);
        let found = marks(&track, true);
        // The other sector does not move and stays good.
        let (at, mark, data) = found.last().expect("a mark");
        assert_eq!((*at, *mark), (577, 0xfb));
        assert!(good(true, 0xfb, &data[..258]));
        let first: Vec<_> = found[1..].iter().filter(|(at, ..)| *at < 500).collect();
        first
            .iter()
            .map(|(_, mark, field)| {
                let length = if *mark == 0xfe { 6 } else { 258 };
                (*mark, good(true, *mark, &field[..length]))
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(track(|_| {}), [(0xfe, true), (0xfb, true)]);
    assert_eq!(track(|p| p.deleted = 0x10), [(0xfe, true), (0xf8, true)]);
    assert_eq!(track(|p| p.status = 0xa0), [(0xfe, false), (0xfb, true)]);
    assert_eq!(track(|p| p.status = 0xb0), [(0xfe, true), (0xfb, false)]);
    assert_eq!(track(|p| p.status = 0xe0), [(0xfb, true)]);
    assert_eq!(track(|p| p.status = 0xf0), [(0xfe, true)]);
}

#[test]
fn a_missing_field_keeps_its_zeros() {
    let track = |status, density, double, cells| {
        let mut lone = part([0, 0, 1, 1], 0x33);
        (lone.status, lone.density) = (status, density);
        let disk = open_one(&container(MEDIA_2DD, 164, &[(0, vec![lone])]));
        turn(&disk, (0, 0), double, cells)
    };
    // Place of the sector, zeros, then the ID or the data without its zeros.
    for (density, double, cells, start, zeros, id, gap) in [
        (0, true, LOW, 146, 12, 10, 22),
        (0x40, false, SINGLE, 73, 6, 7, 11),
    ] {
        let whole = track(0, density, double, cells);
        let data = start + zeros + id + gap;
        for (status, from, length) in [
            (NO_ID, start + zeros, id),
            (NO_DATA, data + zeros, if double { 4 } else { 1 } + 256 + 2),
        ] {
            let mut expected = whole.clone();
            expected[from..from + length].fill(whole[0]);
            assert_eq!(track(status, density, double, cells), expected);
            assert_eq!(expected[from - zeros..from], vec![plain(0); zeros]);
        }
    }
}

#[test]
fn the_length_code_decides() {
    for stored in [511, 513] {
        let mut parts: Vec<_> = (1..=9).map(|n| part([0, 0, n, 2], n)).collect();
        for part in &mut parts {
            part.data.resize(stored, 0x77);
        }
        let disk = open_one(&container(MEDIA_2DD, 164, &[(0, parts)]));
        assert_eq!((disk.kind(), disk.rpm()), (Kind::DoubleDensity, 300));
        let track = turn(&disk, (0, 0), true, LOW);
        let found = marks(&track, true);
        assert_eq!(found.len(), 19);
        let data = &found[2].2;
        assert_eq!(data[..511], [1; 511]);
        assert_eq!(data[511], if stored == 511 { 0x4e } else { 1 });
        assert_eq!(data[stored], 0x4e);
        assert!(!good(true, 0xfb, &data[..514]));
        assert!(good(true, 0xfe, &found[3].2[..6]));
    }
}

#[test]
fn a_container_with_the_size_of_a_dump() {
    let mut file = container(MEDIA_2HD, 164, &[(0, vec![part([0, 0, 1, 1], 1)])]);
    file[PROTECTION] = 0x10;
    file.resize(655_360, 0);
    let disk = open_one(&file);
    assert_eq!((disk.kind(), disk.protected()), (Kind::HighDensity, true));
}

#[test]
fn tracks_do_not_share_bytes() {
    let mut disk = container(MEDIA_2HD, 164, &[(0, vec![part([0, 0, 1, 1], 1); 200])]);
    assert!(FloppyImage::open(&disk).is_ok());
    let first = NAME_AND_FLAGS..NAME_AND_FLAGS + 4;
    for track in 1..TRACKS {
        disk.copy_within(first.clone(), NAME_AND_FLAGS + track * 4);
    }
    assert_eq!(FloppyImage::open(&disk), Err(ImageError::Inconsistent));
}

#[test]
fn gaps_shrink_before_sectors_are_lost() {
    let ids = |count: u8, cells| {
        let parts = (1..=count).map(|n| part([0, 0, n, 3], n)).collect();
        let disk = open_one(&container(MEDIA_2HD, 164, &[(0, parts)]));
        let track = turn(&disk, (0, 0), true, cells);
        let found = marks(&track, true);
        found.iter().filter(|(_, mark, _)| *mark == 0xfe).count()
    };
    assert_eq!(ids(8, HIGH), 8);
    // 146 bytes and nine sectors of 1086 leave 496, 55 for each gap.
    assert_eq!(ids(9, HIGH), 9);
    assert_eq!(ids(9, 146 + 9 * 1086), 9);
    assert_eq!(ids(9, 146 + 9 * 1086 - 1), 8);
    assert_eq!(ids(12, HIGH), 9);
}

#[test]
fn a_disk_out_of_reach_passes_gaps() {
    let disk = open_one(&vec![0; 1_261_568]);
    let track: Vec<_> = (0..HIGH).map(|c| disk.cell(None, true, HIGH, c)).collect();
    assert_eq!(marks(&track, true).len(), 1);
    assert!(track[146..].iter().all(|cell| *cell == plain(0x4e)));
}

#[test]
fn kind_and_speed_of_a_container() {
    let sectors = |count: u8, code| (1..=count).map(|n| part([0, 0, n, code], 0)).collect();
    for (media, track, parts, expected) in [
        (MEDIA_2HD, 0, sectors(1, 0), (Kind::HighDensity, 360)),
        (MEDIA_2DD, 0, sectors(9, 2), (Kind::DoubleDensity, 300)),
        (MEDIA_2DD, 0, sectors(10, 2), (Kind::HighDensity, 360)),
        (MEDIA_2HD, 0, sectors(18, 2), (Kind::HighDensity, 300)),
        (MEDIA_2D, 83, sectors(8, 2), (Kind::DoubleDensity, 300)),
    ] {
        let disk = open_one(&container(media, 164, &[(track, parts)]));
        assert_eq!((disk.kind(), disk.rpm()), expected);
    }
}

#[test]
fn a_disk_of_40_cylinders_has_every_second_one() {
    let sectors = |place: (usize, u8)| {
        let track = vec![part([place.0 as u8, place.1, 1, 1], 0)];
        (place.0 * 2 + usize::from(place.1), track)
    };
    let count =
        |disk: &FloppyImage, cylinder| marks(&turn(disk, (cylinder, 1), true, LOW), true).len();
    let disk = open_one(&container(MEDIA_2D, 164, &[sectors((39, 1))]));
    assert_eq!((count(&disk, 78), count(&disk, 39)), (3, 1));
    assert_eq!((count(&disk, 79), count(&disk, 255)), (1, 1));
    // A track further in tells that the media byte is wrong.
    let disk = open_one(&container(
        MEDIA_2D,
        164,
        &[sectors((39, 1)), sectors((42, 0))],
    ));
    assert_eq!((count(&disk, 78), count(&disk, 39)), (1, 3));
}

#[test]
fn a_file_with_more_disks() {
    let mut first = container(MEDIA_2HD, 164, &[(0, vec![part([0, 0, 1, 1], 1)])]);
    first[PROTECTION] = 0x10;
    // An older file with 160 tracks.
    let second = container(MEDIA_2DD, 160, &[(159, vec![part([79, 1, 1, 1], 2)])]);
    let both = [&first[..], &second[..]].concat();
    let disks = FloppyImage::open(&both).expect("two disks");
    let kinds: Vec<_> = disks.iter().map(|d| (d.kind(), d.protected())).collect();
    assert_eq!(
        kinds,
        [(Kind::HighDensity, true), (Kind::DoubleDensity, false)]
    );
    assert_eq!(marks(&turn(&disks[1], (79, 1), true, LOW), true).len(), 3);

    assert_eq!(
        (disks[0].bytes(), disks[1].bytes()),
        (&first[..], &second[..])
    );

    let filled = [&both[..], &[0; 100]].concat();
    assert_eq!(FloppyImage::open(&filled).as_ref(), Ok(&disks));
    let odd = [&both[..], &[0, 1, 0]].concat();
    assert_eq!(FloppyImage::open(&odd), Err(ImageError::Inconsistent));
    assert_eq!(
        FloppyImage::open(&both[..both.len() - 1]),
        Err(ImageError::Inconsistent)
    );
}

#[test]
fn a_cut_file_is_refused() {
    let whole = container(
        MEDIA_2HD,
        164,
        &[
            (0, vec![part([0, 0, 1, 1], 1), part([0, 0, 2, 1], 2)]),
            (163, vec![part([81, 1, 1, 0], 3)]),
        ],
    );
    assert!(FloppyImage::open(&whole).is_ok());
    for length in 0..whole.len() {
        let mut cut = whole[..length].to_vec();
        assert!(FloppyImage::open(&cut).is_err(), "{length}");
        // The header agrees with the length, the tracks do not.
        if length > NAME_AND_FLAGS {
            cut[DISK_SIZE..][..4].copy_from_slice(&(length as u32).to_le_bytes());
            let blank = length <= NAME_AND_FLAGS + 4;
            assert!(blank || FloppyImage::open(&cut).is_err(), "{length}");
        }
    }
    for size in [0, 1, 655_359, 655_361, 1_261_568 + 1024, 1_474_559] {
        assert_eq!(
            FloppyImage::open(&vec![0xe5; size]),
            Err(ImageError::Unknown)
        );
    }
}

#[test]
fn a_wrong_offset_or_count_is_refused() {
    let whole = container(MEDIA_2HD, 164, &[(5, vec![part([2, 1, 1, 1], 1)])]);
    let open = |at: usize, bytes: &[u8]| {
        let mut disk = whole.clone();
        disk[at..at + bytes.len()].copy_from_slice(bytes);
        FloppyImage::open(&disk).map(|disks| disks.len())
    };
    let bad = Err(ImageError::Inconsistent);
    let entry = NAME_AND_FLAGS + 5 * 4;
    let size = whole.len() as u32;
    for offset in [
        1,
        0x1f,
        0x20,
        0x34,
        0x37,
        size - 15,
        size,
        u32::MAX,
        0x8000_0000,
    ] {
        assert_eq!(open(entry, &offset.to_le_bytes()), bad, "{offset:x}");
    }
    let sector = NAME_AND_FLAGS + TRACKS * 4;
    assert_eq!(open(sector + 4, &[0, 0]), Ok(1));
    for count in [2_u16, 256, u16::MAX] {
        assert_eq!(open(sector + 4, &count.to_le_bytes()), bad);
    }
    assert_eq!(open(sector + 14, &[0xff, 0xff]), bad);
    assert_eq!(open(sector + 14, &[0, 0]), Ok(1));
    assert_eq!(open(MEDIA, &[0x55]), Err(ImageError::Unknown));
    assert_eq!(open(PROTECTION, &[1]), Err(ImageError::Unknown));
    assert_eq!(open(DISK_SIZE, &[0x1f, 0]), Err(ImageError::Unknown));
}

const HEAD_2HD: Head = Head {
    cylinder: 3,
    side: 1,
    double_density: true,
    high_rate: true,
    rpm: 360,
};

const ID: MemId = MemId {
    path: [1, 2, 3, 4],
    key: 1,
};

fn drive(image: FloppyImage) -> FloppyDisk {
    FloppyDisk::new(ID, Some(image))
}

fn read(disk: &FloppyDisk, head: Head) -> Vec<Cell> {
    (0..head.cells() + 2)
        .map(|at| disk.cell(head, at))
        .collect()
}

#[test]
fn bytes_in_a_turn() {
    for (double_density, high_rate, rpm, cells) in [
        (true, true, 360, HIGH),
        (true, true, 300, 12_500),
        (true, false, 300, LOW),
        (true, false, 360, 5_208),
        (false, true, 360, 5_208),
        (false, false, 300, SINGLE),
    ] {
        let head = Head {
            double_density,
            high_rate,
            rpm,
            ..HEAD_2HD
        };
        assert_eq!(head.cells(), cells);
    }
}

#[test]
fn a_write_replaces_its_bytes_only() {
    let image = open_one(&vec![7; 1_261_568]);
    let mut disk = drive(image.clone());
    let others = [
        Head {
            side: 0,
            ..HEAD_2HD
        },
        Head {
            cylinder: 4,
            ..HEAD_2HD
        },
    ];
    let neighbours = others.map(|head| read(&disk, head));
    let mut expected = read(&disk, HEAD_2HD);
    let mark = Cell {
        value: 0xa1,
        missing_clock: true,
    };
    for at in [0, 500, HIGH - 1] {
        disk.write(HEAD_2HD, at, mark);
        expected[at] = mark;
    }
    disk.write(HEAD_2HD, HIGH, mark);
    assert_eq!(read(&disk, HEAD_2HD), expected);
    assert_eq!(others.map(|head| read(&disk, head)), neighbours);
    assert!(disk.changed());
    assert_eq!(disk.image(), Some(&image));
}

#[test]
fn a_written_track_has_the_settings_of_its_write() {
    let image = open_one(&vec![7; 1_261_568]);
    let blank = |head: Head| vec![plain(gap(head.double_density)); head.cells() + 2];
    let mut disk = drive(image);
    disk.write(HEAD_2HD, 0, plain(1));
    let single = Head {
        double_density: false,
        ..HEAD_2HD
    };
    let slow = Head {
        high_rate: false,
        ..HEAD_2HD
    };
    let calm = Head {
        rpm: 300,
        ..HEAD_2HD
    };
    for head in [single, slow, calm] {
        assert_eq!(read(&disk, head), blank(head));
    }
    // The next write at another density starts from nothing.
    disk.write(single, 5, plain(1));
    let mut expected = blank(single);
    expected[5] = plain(1);
    assert_eq!(read(&disk, single), expected);
    assert_eq!(read(&disk, HEAD_2HD), blank(HEAD_2HD));
    // The coating does not take this bit rate.
    disk.write(slow, 5, plain(1));
    for head in [single, slow, HEAD_2HD] {
        assert_eq!(read(&disk, head), blank(head));
    }
}

#[test]
fn a_2dd_disk_takes_its_own_speed_only() {
    let mut disk = drive(open_one(&vec![7; 655_360]));
    let head = Head {
        high_rate: false,
        rpm: 300,
        ..HEAD_2HD
    };
    let fast = Head { rpm: 360, ..head };
    disk.write(head, 9, plain(1));
    assert_eq!(disk.cell(head, 9), plain(1));
    assert_eq!(marks(&read(&disk, head), true).len(), 17);
    disk.write(fast, 9, plain(1));
    assert_eq!(disk.cell(fast, 9), plain(0x4e));
    assert_eq!(disk.cell(head, 9), plain(0x4e));
}

/// A disk with a track of each density and one without a format.
fn written() -> FloppyDisk {
    let mut disk = drive(open_one(&vec![7; 1_261_568]));
    let single = Head {
        side: 0,
        double_density: false,
        ..HEAD_2HD
    };
    let blank = Head {
        cylinder: 80,
        high_rate: false,
        ..HEAD_2HD
    };
    for head in [blank, HEAD_2HD, single] {
        disk.write(head, 5, plain(1));
    }
    disk
}

#[test]
fn exported_writes_come_back() {
    let disk = written();
    let bytes = disk.export();
    let track = |cells: usize| 5 + cells + cells.div_ceil(8);
    assert_eq!(bytes.len(), 1 + track(5_208) + track(HIGH) + track(0));
    assert_eq!(bytes[..6], [1, 3, 0, 2, 0x68, 1]);
    let second = &bytes[1 + track(5_208)..];
    assert_eq!(second[..5], [3, 1, 3, 0x68, 1]);
    // The index mark: its sync bytes are 92, 93 and 94.
    assert_eq!(second[5 + 92..][..4], [0xc2, 0xc2, 0xc2, 0xfc]);
    assert_eq!(second[5 + HIGH + 11], 0x70);

    let mut copy = drive(disk.image().expect("a disk").clone());
    assert_eq!(copy.export(), [1]);
    assert_eq!(copy.import(&bytes), Ok(()));
    assert_eq!(copy.tracks(), disk.tracks());
    assert_eq!(copy.block().bytes(), disk.block().bytes());
    assert_eq!(copy.import(&[1]), Ok(()));
    assert!(!copy.changed());
    assert!(copy.block().bytes().iter().all(|byte| *byte == 0));
}

#[test]
fn floppy_overlay_keeps_only_data_and_clock_differences_in_track_order() {
    let mut disk = written();
    let old = disk.cell(HEAD_2HD, 92);
    assert!(old.missing_clock);
    let before = disk.revision();
    disk.write(HEAD_2HD, 92, plain(old.value));
    assert_ne!(before, disk.revision());
    let mut bytes = Vec::new();
    disk.append_patch(&mut bytes);
    assert_eq!(bytes.len(), disk.export().len());
    let second = 1 + 5 + 5_208 + 651;
    assert_eq!(bytes[second..][..5], [3, 1, 3, 0x68, 1]);
    let patch = &bytes[second + 5..];
    assert_eq!(patch[5], 0x4e ^ 1);
    assert_eq!(patch[HIGH + 11], 1 << 4);
    assert_eq!(patch[..HIGH + 1_302].iter().filter(|&&b| b != 0).count(), 2);
    // The final track was erased at the wrong rate. Its header must survive.
    assert_eq!(&patch[HIGH + 1_302..], &[80, 1, 1, 0x68, 1]);

    let mut copy = drive(disk.image().unwrap().clone());
    copy.import_patch(&bytes).unwrap();
    assert_eq!(copy.tracks(), disk.tracks());
    assert_eq!(copy.block().bytes(), disk.block().bytes());
    assert_eq!(copy.export(), disk.export());
    let mut again = Vec::new();
    copy.append_patch(&mut again);
    assert_eq!(again, bytes);
    copy.import_patch(&[1]).unwrap();
    assert!(!copy.changed());
    assert!(copy.block().bytes().iter().all(|&b| b == 0));
}

#[test]
fn floppy_overlay_bounds_all_tracks_and_rejects_bad_patches_atomically() {
    let mut disk = drive(open_one(&vec![0x37; 1_474_560]));
    for cylinder in 0..83 {
        for side in 0..2 {
            let head = Head {
                cylinder,
                side,
                rpm: 300,
                ..HEAD_2HD
            };
            disk.write(head, 12_499, plain(0x71));
        }
    }
    let mut bytes = Vec::new();
    disk.append_patch(&mut bytes);
    assert_eq!(bytes.len(), FloppyDisk::MAX_PATCH);
    let mut copy = drive(disk.image().unwrap().clone());
    copy.import_patch(&bytes).unwrap();
    assert_eq!(copy.block().bytes(), disk.block().bytes());
    let revision = copy.revision();
    let end = bytes.len() - 1;
    assert!(copy.import_patch(&bytes[..end]).is_err());
    // Bits above the last four cells in a 12,500-cell turn are padding.
    bytes[end] |= 0x10;
    assert!(copy.import_patch(&bytes).is_err());
    bytes[end] &= 0x0f;
    bytes[1] = 83;
    assert!(copy.import_patch(&bytes).is_err());
    bytes[1] = 1;
    assert!(copy.import_patch(&bytes).is_err());
    assert_eq!(copy.revision(), revision);
    assert_eq!(copy.tracks(), disk.tracks());
    assert_eq!(copy.block().bytes(), disk.block().bytes());
}

#[test]
fn a_state_has_the_writes_and_nothing_of_the_image() {
    let mut disk = written();
    // Bytes that are written as they were change nothing.
    let other = Head {
        cylinder: 9,
        ..HEAD_2HD
    };
    let turn = read(&disk, other);
    for (at, cell) in turn.iter().enumerate() {
        disk.write(other, at, *cell);
    }
    let place = 9 * 2 + 1;
    let stride = disk.block().len() / (83 * 2);
    let bytes = &disk.block().bytes()[place * stride..][..stride];
    assert!(bytes.iter().all(|byte| *byte == 0));

    let mut copy = drive(disk.image().expect("a disk").clone());
    copy.restore(*disk.tracks());
    assert!(copy.block_mut().write(0, disk.block().bytes()));
    assert_eq!(copy.export(), disk.export());
    assert_eq!(read(&copy, other), turn);
    assert_eq!(copy.tracks().validate(), Ok(()));
}

#[test]
fn a_damaged_block_does_not_reach_an_untouched_track() {
    let mut disk = drive(open_one(&vec![7; 1_261_568]));
    let turn = read(&disk, HEAD_2HD);
    let len = disk.block().len();
    assert!(disk.block_mut().fill(0, len, 0x5a));
    assert_eq!(read(&disk, HEAD_2HD), turn);
    disk.write(HEAD_2HD, 0, plain(1));
    assert_eq!(disk.cell(HEAD_2HD, 0), plain(1));
    assert_eq!(read(&disk, HEAD_2HD)[1..], turn[1..]);
}

#[test]
fn an_empty_drive_and_a_place_without_a_track_take_nothing() {
    let mut empty = FloppyDisk::new(ID, None);
    empty.write(HEAD_2HD, 0, plain(1));
    assert_eq!(empty.cell(HEAD_2HD, 0), plain(0x4e));
    assert!(!empty.changed());
    assert_eq!(empty.export(), [1]);
    assert_eq!(empty.import(&[1]), Err(ImageError::Inconsistent));

    let mut disk = drive(open_one(&vec![7; 1_261_568]));
    let head = |cylinder, rpm| Head {
        cylinder,
        rpm,
        ..HEAD_2HD
    };
    disk.write(head(83, 360), 0, plain(1));
    assert!(!disk.changed());
    // The last byte of the longest turn in the last place.
    disk.write(head(82, 300), 12_499, plain(1));
    assert_eq!(disk.cell(head(82, 300), 12_499), plain(1));
    let bytes = disk.export();
    assert_eq!(disk.import(&bytes), Ok(()));
    assert_eq!(disk.export(), bytes);
    let mut outside = bytes;
    outside[1] = 83;
    assert_eq!(disk.import(&outside), Err(ImageError::Inconsistent));
}

#[test]
fn wrong_writes_are_refused() {
    let mut disk = written();
    let before = disk.export();
    let whole = disk.export();
    let second = 1 + 5 + 5_208 + 651;
    let third = second + 5 + HIGH + 1_302;
    let bad = Err(ImageError::Inconsistent);
    for length in 0..whole.len() {
        let expected = match length {
            0 => Err(ImageError::Unknown),
            _ if [1, second, third].contains(&length) => continue,
            _ => bad,
        };
        assert_eq!(disk.import(&whole[..length]), expected, "{length}");
    }
    let mut change = |at: usize, value| {
        let mut bytes = whole.clone();
        bytes[at] = value;
        disk.import(&bytes)
    };
    assert_eq!(change(0, 2), Err(ImageError::Unknown));
    // Twice the same place, a wrong order, a third side, an unknown setting.
    assert_eq!(change(second + 1, 0), bad);
    assert_eq!(change(third, 2), bad);
    assert_eq!(change(third + 1, 2), bad);
    assert_eq!(change(third + 2, 5), bad);
    assert_eq!(disk.export(), before);
    let mut stopped = whole.clone();
    stopped[third + 3..].fill(0);
    assert_eq!(disk.import(&stopped), bad);
    assert_eq!(disk.export(), before);

    // A 2DD disk has no bytes at this rate, and a turn that ends in the
    // middle of a byte of clocks has no bits after it.
    let mut other = drive(open_one(&vec![7; 655_360]));
    assert_eq!(other.import(&whole), bad);
    let head = Head {
        high_rate: false,
        rpm: 300,
        ..HEAD_2HD
    };
    other.write(head, 0, plain(1));
    let mut bytes = other.export();
    assert_eq!(other.import(&bytes), Ok(()));
    *bytes.last_mut().expect("the clocks") |= 0x04;
    assert_eq!(other.import(&bytes), bad);
}
