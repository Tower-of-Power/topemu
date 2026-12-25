// SPDX-License-Identifier: MPL-2.0
//! Sector writes and formats through the controller.
use alloc::vec;
use alloc::vec::Vec;

use super::reads::{
    FORMAT_2DD, FORMAT_2HD, SEEK_ERROR, container, dump, insert, open, read, run, seek_with,
};
use super::*;

const LOST_DATA: u8 = 0x04;

/// Run a write command with these bytes, then `fill`. Returns the status.
fn write(floppy: &mut Floppy, disk: &mut FloppyDisk, command: u8, bytes: &[u8], fill: u8) -> u8 {
    let mut bytes = bytes.iter();
    run(floppy, disk, command, |floppy| {
        floppy.dma_write(bytes.next().copied().unwrap_or(fill).into());
    });
    let status = floppy.read(0x0200);
    assert_eq!(bytes.len(), 0, "status {status:x}");
    status
}

fn read_sector(floppy: &mut Floppy, disk: &mut FloppyDisk, number: u8) -> (u8, Vec<u8>) {
    floppy.write(0x0204, number);
    let data = read(floppy, disk, 0x80);
    (floppy.read(0x0200), data)
}

#[test]
fn a_written_sector_reads_back() {
    for (size, sectors, length, control) in [
        (737_280, 9_u8, 512_usize, FORMAT_2DD),
        (1_261_568, 8, 1024, FORMAT_2HD),
    ] {
        let bytes = dump(size);
        let mut disk = open(&bytes);
        let image = disk.image().cloned();
        let mut floppy = insert(&mut disk, control);
        seek_with(&mut floppy, &mut disk, 5);
        assert!(!disk.changed());
        // At any phase of the controller's clock against the track.
        for (number, late) in [(3, 0), (sectors, 7), (1, 19), (3, 31)] {
            let time = floppy.now + late * US + late;
            floppy.advance(time, &mut disk);
            floppy.write(0x0204, number);
            let new = vec![number + late as u8; length];
            assert_eq!(write(&mut floppy, &mut disk, 0xa0, &new, 0), 0);
        }
        for number in 1..=sectors {
            let start = (5 * 2 * usize::from(sectors) + usize::from(number) - 1) * length;
            let expected = match number {
                1 => vec![1 + 19; length],
                3 => vec![3 + 31; length],
                n if n == sectors => vec![n + 7; length],
                _ => bytes[start..start + length].to_vec(),
            };
            assert_eq!(read_sector(&mut floppy, &mut disk, number), (0, expected));
        }
        assert_eq!(disk.image(), image.as_ref());
    }
}

#[test]
fn more_sectors_in_one_command() {
    let mut disk = open(&dump(1_261_568));
    let mut floppy = insert(&mut disk, FORMAT_2HD);
    floppy.write(0x0204, 7);
    let new: Vec<u8> = (0..2048_usize).map(|at| (at / 5) as u8).collect();
    // Sector 9 is missing.
    assert_eq!(write(&mut floppy, &mut disk, 0xb0, &new, 0), SEEK_ERROR);
    floppy.write(0x0204, 7);
    assert_eq!(read(&mut floppy, &mut disk, 0x90), new);
}

#[test]
fn a_write_sets_the_mark_and_the_checksum() {
    let sectors = [([0, 0, 1, 1], 0, 0xb0), ([0, 0, 2, 1], 0, 0xf0)];
    let mut disk = open(&container(0, &sectors));
    let mut floppy = insert(&mut disk, FORMAT_2HD);
    for number in [1, 2] {
        assert_ne!(read_sector(&mut floppy, &mut disk, number).0, 0);
        for (command, status) in [(0xa1, 0x20), (0xa0, 0)] {
            floppy.write(0x0204, number);
            assert_eq!(write(&mut floppy, &mut disk, command, &[9; 256], 0), 0);
            let expected = (status, vec![9; 256]);
            assert_eq!(read_sector(&mut floppy, &mut disk, number), expected);
        }
    }
}

#[test]
fn a_protected_disk_does_not_change() {
    let bytes = dump(1_261_568);
    let mut disk = open(&bytes);
    let mut floppy = insert(&mut disk, FORMAT_2HD);
    floppy.change_disk(Medium::HighDensity, true);
    floppy.advance(floppy.now + 1000 * MS, &mut disk);
    floppy.write(0x0204, 1);
    for command in [0xa0, 0xb0, 0xf0] {
        assert_eq!(write(&mut floppy, &mut disk, command, &[], 0), PROTECTED);
    }
    assert!(!disk.changed());

    // A protected disk comes in the middle of a write.
    floppy.change_disk(Medium::HighDensity, false);
    floppy.advance(floppy.now + 1000 * MS, &mut disk);
    let mut count = 0;
    run(&mut floppy, &mut disk, 0xa0, |floppy| {
        count += 1;
        if count == 1 {
            floppy.change_disk(Medium::HighDensity, true);
            floppy.ready_at = floppy.now;
            floppy.apply_inputs();
        }
        floppy.dma_write(0);
    });
    assert_eq!(count, 1024);
    assert!(!disk.changed());
}

#[test]
fn the_image_or_the_player_protects_a_disk() {
    let mut bytes = container(0, &[([0, 0, 1, 1], 0, 0)]);
    for (flag, player, protected) in [
        (0, false, false),
        (0, true, true),
        (0x10, false, true),
        (0x10, true, true),
    ] {
        bytes[0x1a] = flag;
        let mut disk = open(&bytes);
        let mut floppy = drive(Medium::None, FORMAT_2HD);
        floppy.insert(&disk, player);
        floppy.advance(1000 * MS, &mut disk);
        floppy.write(0x0204, 1);
        let status = write(&mut floppy, &mut disk, 0xa0, &[], 0x11);
        assert_eq!(status, if protected { PROTECTED } else { 0 });
        assert_eq!(disk.changed(), !protected);
        floppy.insert(&no_disk(), true);
        assert_eq!((floppy.medium, floppy.protected), (Medium::None, false));
    }
}

#[test]
fn a_disk_that_leaves_takes_no_more() {
    let mut disk = open(&dump(1_261_568));
    let mut floppy = insert(&mut disk, FORMAT_2HD);
    floppy.write(0x0204, 1);
    floppy.write(0x0200, 0xa0);
    let mut count = 0;
    while count < 100 {
        let time = floppy.next_event().expect("an event");
        floppy.advance(time, &mut disk);
        if floppy.dma_request() {
            floppy.dma_write(0x99);
            count += 1;
        }
    }
    let before = disk.export();
    assert!(disk.changed());
    floppy.change_disk(Medium::None, false);
    floppy.advance(floppy.now + 100 * MS, &mut disk);
    assert_eq!(disk.export(), before);
}

/// The bytes that a program sends to format a track at double density.
fn format(cylinder: u8, sectors: u8, code: u8, gap: usize, data: u8) -> Vec<u8> {
    let mut track = vec![0x4e; 80];
    track.extend([0; 12]);
    track.extend([0xf6, 0xf6, 0xf6, 0xfc]);
    track.extend([0x4e; 50]);
    for number in 1..=sectors {
        track.extend([0; 12]);
        track.extend([0xf5, 0xf5, 0xf5, 0xfe, cylinder, 0, number, code, 0xf7]);
        track.extend([0x4e; 22]);
        track.extend([0; 12]);
        track.extend([0xf5, 0xf5, 0xf5, 0xfb]);
        track.extend(vec![data; 128 << code]);
        track.push(0xf7);
        track.extend(vec![0x4e; gap]);
    }
    track
}

#[test]
fn a_formatted_track_reads_back() {
    for (size, control, sectors, code, gap) in [
        (655_360, FORMAT_2DD, 9, 2, 54),
        (1_261_568, FORMAT_2HD, 26, 1, 54),
        // The drive now reads this track of a 1.44 MB disk.
        (1_474_560, FORMAT_2HD, 8, 3, 116),
    ] {
        let mut disk = open(&dump(size));
        let mut floppy = insert(&mut disk, control);
        // Beyond the last cylinder of the second image too.
        for cylinder in [0, 79] {
            floppy.write(0x0206, cylinder);
            read(&mut floppy, &mut disk, 0x18);
            let track = format(cylinder, sectors, code, gap, 0xe5);
            assert_eq!(write(&mut floppy, &mut disk, 0xf0, &track, 0x4e), 0);
            let blank = vec![0xe5; 128 << code];
            for number in 1..=sectors {
                let found = read_sector(&mut floppy, &mut disk, number);
                assert_eq!(found, (0, blank.clone()));
            }
            assert_eq!(
                read_sector(&mut floppy, &mut disk, sectors + 1).0,
                SEEK_ERROR
            );
            floppy.write(0x0204, 2);
            let new = vec![0xf5; 128 << code];
            assert_eq!(write(&mut floppy, &mut disk, 0xa0, &new, 0), 0);
            assert_eq!(read_sector(&mut floppy, &mut disk, 2), (0, new));
            assert_eq!(read_sector(&mut floppy, &mut disk, 3), (0, blank));
        }
        assert_eq!(disk.image(), open(&dump(size)).image());
    }
}

#[test]
fn single_density_writes() {
    let mut disk = open(&dump(1_261_568));
    let mut floppy = insert(&mut disk, INTERRUPT_ENABLE);
    let mut track = vec![0xff; 40];
    track.extend([0, 0, 0, 0, 0, 0, 0xfc]);
    track.extend([0xff; 26]);
    for number in 1..=26 {
        track.extend([0, 0, 0, 0, 0, 0, 0xfe, 0, 0, number, 0, 0xf7]);
        track.extend([0xff; 11]);
        track.extend([0, 0, 0, 0, 0, 0, 0xfb]);
        track.extend([0xe5; 128]);
        track.push(0xf7);
        track.extend([0xff; 27]);
    }
    assert_eq!(write(&mut floppy, &mut disk, 0xf0, &track, 0xff), 0);
    floppy.write(0x0204, 26);
    assert_eq!(write(&mut floppy, &mut disk, 0xa0, &[0x5a; 128], 0), 0);
    assert_eq!(
        read_sector(&mut floppy, &mut disk, 25),
        (0, vec![0xe5; 128])
    );
    assert_eq!(
        read_sector(&mut floppy, &mut disk, 26),
        (0, vec![0x5a; 128])
    );
    // Nothing is left at double density.
    floppy.write(0x0208, FORMAT_2HD | MOTOR);
    assert_eq!(read_sector(&mut floppy, &mut disk, 1).0, SEEK_ERROR);
}

#[test]
fn a_format_at_the_wrong_clock_leaves_nothing() {
    for (size, right, wrong) in [
        (655_360, FORMAT_2DD, FORMAT_2HD),
        (1_261_568, FORMAT_2HD, FORMAT_2DD),
    ] {
        let mut disk = open(&dump(size));
        let mut floppy = insert(&mut disk, wrong);
        let track = format(0, 1, 2, 54, 0xe5);
        assert_eq!(write(&mut floppy, &mut disk, 0xf0, &track, 0x4e), 0);
        for control in [wrong, right] {
            floppy.write(0x0208, control | MOTOR);
            assert_eq!(read_sector(&mut floppy, &mut disk, 1).0, SEEK_ERROR);
        }
    }
}

#[test]
fn the_length_of_a_step_changes_no_write() {
    let run = |slice: u64| {
        let mut disk = open(&dump(655_360));
        let mut floppy = insert(&mut disk, FORMAT_2DD);
        floppy.write(0x0204, 3);
        floppy.write(0x0200, 0xa0);
        // Only the first byte comes in time.
        while !floppy.dma_request() {
            floppy.advance(floppy.now + 32 * US, &mut disk);
        }
        floppy.dma_write(0x77);
        let end = 2000 * MS;
        while floppy.now < end {
            floppy.advance((floppy.now + slice).min(end), &mut disk);
        }
        assert_eq!(floppy.read(0x0200) & LOST_DATA, LOST_DATA);
        (floppy, disk.export(), disk)
    };
    let (mut floppy, writes, mut disk) = run(2000 * MS);
    for slice in [77 * US + 13, 9 * MS + 1] {
        let other = run(slice);
        assert_eq!((other.0, &other.1), (floppy, &writes));
    }
    let (status, data) = read_sector(&mut floppy, &mut disk, 3);
    assert_eq!((status, data[0], &data[1..]), (0, 0x77, &[0; 511][..]));
}
