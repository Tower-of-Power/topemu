// SPDX-License-Identifier: MPL-2.0
//! Reads of whole images through the controller.
use alloc::vec;
use alloc::vec::Vec;

use top_floppy::FloppyImage;

use super::*;

pub(super) const SEEK_ERROR: u8 = 0x10;
pub(super) const FORMAT_2HD: u8 = INTERRUPT_ENABLE | DOUBLE_DENSITY;
pub(super) const FORMAT_2DD: u8 = FORMAT_2HD | SLOW_CLOCK;

/// A dump whose sectors all differ.
pub(super) fn dump(size: usize) -> Vec<u8> {
    let byte = |at: usize| (at ^ at >> 9 ^ at >> 14) as u8;
    (0..size).map(byte).collect()
}

pub(super) fn open(bytes: &[u8]) -> FloppyDisk {
    FloppyDisk::new(
        DISK,
        FloppyImage::open(bytes).ok().map(|mut all| all.remove(0)),
    )
}

pub(super) fn kind(disk: &FloppyDisk) -> Kind {
    disk.image().expect("a disk").kind()
}

/// The disk turns and the drive is ready.
pub(super) fn insert(disk: &mut FloppyDisk, control: u8) -> Floppy {
    let mut floppy = drive(kind(disk).into(), control);
    floppy.advance(1000 * MS, disk);
    floppy
}

/// Run a read command, taking each byte at once. Returns the bytes.
pub(super) fn read(floppy: &mut Floppy, disk: &mut FloppyDisk, value: u8) -> Vec<u8> {
    let mut bytes = Vec::new();
    run(floppy, disk, value, |floppy| {
        bytes.push(floppy.dma_read() as u8);
    });
    bytes
}

/// Run a command to its end and answer each request at once.
pub(super) fn run(
    floppy: &mut Floppy,
    disk: &mut FloppyDisk,
    value: u8,
    mut answer: impl FnMut(&mut Floppy),
) {
    let start = floppy.now;
    floppy.write(0x0200, value);
    loop {
        // A format has its first request with the command.
        if floppy.dma_request() {
            answer(floppy);
        }
        if floppy.interrupt() {
            break;
        }
        let time = floppy.next_event().expect("the command never ends");
        floppy.advance(time, disk);
        assert!(floppy.validate(time).is_ok());
        assert!(floppy.now - start < 3000 * MS);
    }
}

pub(super) fn seek_with(floppy: &mut Floppy, disk: &mut FloppyDisk, track: u8) -> u8 {
    floppy.write(0x0206, track);
    // With a check of the track number on the disk.
    read(floppy, disk, 0x1c);
    floppy.read(0x0200)
}

#[test]
fn marty_dbg5_floppy_data_inspection_preserves_the_dma_request() {
    let bytes = dump(655_360);
    let mut disk = open(&bytes);
    let mut floppy = insert(&mut disk, FORMAT_2DD);
    floppy.write(0x0204, 2);
    floppy.write(0x0200, 0x80);
    while !floppy.dma_request() {
        let at = floppy.next_event().unwrap();
        assert!(at < 2000 * MS);
        floppy.advance(at, &mut disk);
    }
    let before = floppy;
    let drive = floppy.drive();
    assert_eq!(drive.rpm, Some(300));
    assert!(drive.head_at.is_some_and(|at| at <= floppy.now));
    assert_eq!(drive.chip.command(), 0x80);
    assert!(drive.chip.drq());
    assert_eq!(floppy.peek(0x0206), bytes[512]);
    assert_eq!(floppy, before);
    assert_eq!(floppy.dma_read(), u16::from(bytes[512]));
    assert!(!floppy.dma_request());
}

#[test]
fn each_format_reads_back() {
    for (size, cylinders, sectors, length, control) in [
        (655_360, 80_usize, 8_usize, 512_usize, FORMAT_2DD),
        (737_280, 80, 9, 512, FORMAT_2DD),
        (1_261_568, 77, 8, 1024, FORMAT_2HD),
        (1_310_720, 80, 8, 1024, FORMAT_2HD),
    ] {
        let bytes = dump(size);
        let mut disk = open(&bytes);
        let mut floppy = insert(&mut disk, control);
        for (cylinder, side) in [(0, 0), (0, 1), (37, 1), (cylinders - 1, 0)] {
            floppy.write(0x0208, control | MOTOR | (side as u8 * SIDE));
            assert_eq!(
                seek_with(&mut floppy, &mut disk, cylinder as u8) & !INDEX & !TRACK_ZERO,
                HEAD
            );
            for number in 1..=sectors {
                floppy.write(0x0204, number as u8);
                // Compares the side in the ID as well.
                let data = read(&mut floppy, &mut disk, 0x82 | (side as u8) << 3);
                assert_eq!(floppy.read(0x0200), 0);
                let start = ((cylinder * 2 + side) * sectors + number - 1) * length;
                assert_eq!(
                    data,
                    bytes[start..start + length],
                    "{cylinder} {side} {number}"
                );
            }
            // All sectors in one command. It ends when the next is missing.
            floppy.write(0x0204, 1);
            let data = read(&mut floppy, &mut disk, 0x90);
            assert_eq!(floppy.read(0x0200), SEEK_ERROR);
            let start = (cylinder * 2 + side) * sectors * length;
            assert_eq!(data, bytes[start..start + sectors * length]);
        }
    }
}

#[test]
fn a_disk_needs_its_clock_and_speed() {
    let finds = |size, control, high_speed: bool| {
        let mut disk = open(&dump(size));
        let mut floppy = drive(kind(&disk).into(), control);
        floppy.write(0x020c, 0);
        floppy.write(0x020c, if high_speed { 0x41 } else { 0x01 });
        floppy.advance(1000 * MS, &mut disk);
        floppy.write(0x0204, 1);
        let data = read(&mut floppy, &mut disk, 0x80);
        let status = floppy.read(0x0200);
        assert_eq!(data.is_empty(), status == SEEK_ERROR);
        status == 0
    };
    assert!(finds(655_360, FORMAT_2DD, false));
    assert!(!finds(655_360, FORMAT_2DD, true));
    assert!(!finds(655_360, FORMAT_2HD, false));
    assert!(!finds(655_360, FORMAT_2DD & !DOUBLE_DENSITY, false));
    assert!(finds(1_261_568, FORMAT_2HD, false));
    assert!(finds(1_261_568, FORMAT_2HD, true));
    assert!(!finds(1_261_568, FORMAT_2DD, true));
    // The drive turns a 1.44 MB disk too fast.
    assert!(!finds(1_474_560, FORMAT_2HD, false));
}

#[test]
fn a_turn_passes_the_whole_track() {
    for (size, control, cells) in [
        (1_261_568, FORMAT_2HD, 10_416),
        (655_360, FORMAT_2DD, 6_250),
    ] {
        let mut disk = open(&dump(size));
        let mut floppy = insert(&mut disk, control);
        // The index comes at another part of a clock in each of three turns.
        for _ in 0..3 {
            let track = read(&mut floppy, &mut disk, 0xe0);
            assert_eq!(floppy.read(0x0200), 0);
            // From the index on, each byte once.
            assert!(
                (cells..=cells + 1).contains(&track.len()),
                "{}",
                track.len()
            );
            let head = floppy.head(kind(&disk)).expect("a disk").0;
            assert_eq!(head.cells(), cells);
            let cell = |at| disk.cell(head, at).value;
            let expected: Vec<u8> = (0..cells).map(cell).collect();
            assert_eq!(track[..cells], expected);
        }
    }
}

#[test]
fn a_read_can_start_at_any_clock() {
    let mut bytes = container(0, &[([0, 0, 1, 1], 0, 0), ([0, 0, 2, 1], 0, 0)]);
    let mut double = open(&bytes);
    for sector in [0x2b0, 0x2b0 + 272] {
        bytes[sector + 6] = 0x40;
    }
    let mut single = open(&bytes);
    for (disk, control, clocks) in [
        (&mut double, FORMAT_2HD, 32),
        (&mut single, INTERRUPT_ENABLE, 64),
    ] {
        let mut floppy = insert(disk, control);
        // The head is on the disk from the first command on.
        read(&mut floppy, disk, 0xc0);
        let start = floppy;
        for clock in 0..clocks {
            let mut floppy = start;
            floppy.advance(start.now + clock * MICROSECOND / 2, disk);
            for number in [2, 1] {
                floppy.write(0x0204, number);
                let data = read(&mut floppy, disk, 0x80);
                assert_eq!((floppy.read(0x0200), data), (0, vec![number; 256]));
            }
        }
    }
}

#[test]
fn ids_come_in_the_order_of_the_track() {
    let mut disk = open(&dump(1_261_568));
    let mut floppy = insert(&mut disk, FORMAT_2HD);
    let first = read(&mut floppy, &mut disk, 0xc0);
    let start = floppy.now;
    let mut number = first[2];
    for _ in 0..8 {
        number = number % 8 + 1;
        let id = read(&mut floppy, &mut disk, 0xc0);
        assert_eq!(id[..4], [0, 0, number, 3]);
    }
    // The same ID is back after one turn, to the byte.
    let turn = 166_667 * US;
    assert!((floppy.now - start).abs_diff(turn) <= 16 * US);
}

/// A container with one track of 2HD.
pub(super) fn container(track: usize, sectors: &[([u8; 4], u8, u8)]) -> Vec<u8> {
    let mut disk = vec![0; 0x2b0];
    disk[0x1b] = 0x20;
    disk[0x20 + track * 4..][..2].copy_from_slice(&[0xb0, 0x02]);
    for (id, mark, status) in sectors {
        disk.extend(id);
        disk.extend([
            sectors.len() as u8,
            0,
            0,
            *mark,
            *status,
            0,
            0,
            0,
            0,
            0,
            0,
            1,
        ]);
        disk.extend([id[2]; 256]);
    }
    let size = (disk.len() as u32).to_le_bytes();
    disk[0x1c..0x20].copy_from_slice(&size);
    disk
}

#[test]
fn faults_of_a_container_reach_the_status() {
    let mut disk = open(&container(
        0,
        &[
            ([0, 0, 1, 1], 0, 0),
            ([0, 0, 2, 1], 0x10, 0),
            ([0, 0, 3, 1], 0, 0xb0),
            ([0, 0, 4, 1], 0, 0xa0),
            ([0, 0, 5, 1], 0, 0xf0),
            ([0, 0, 0xf7, 1], 0, 0),
        ],
    ));
    let mut floppy = insert(&mut disk, FORMAT_2HD);
    for (number, status, length) in [
        (1, 0, 256),
        (2, 0x20, 256),
        (3, 0x08, 256),
        (4, 0x18, 0),
        (5, 0x10, 0),
        (6, 0x10, 0),
        (0xf7, 0, 256),
    ] {
        floppy.write(0x0204, number);
        let data = read(&mut floppy, &mut disk, 0x80);
        assert_eq!((floppy.read(0x0200), data), (status, vec![number; length]));
    }
    // A cylinder without a format.
    assert_eq!(
        seek_with(&mut floppy, &mut disk, 3) & SEEK_ERROR,
        SEEK_ERROR
    );
}

#[test]
fn the_length_of_a_step_changes_no_read() {
    let mut disk = open(&dump(655_360));
    let mut run = |slice: u64| {
        let mut floppy = insert(&mut disk, FORMAT_2DD);
        floppy.write(0x0204, 3);
        floppy.write(0x0200, 0x80);
        while floppy.now < 2000 * MS {
            floppy.advance((floppy.now + slice).min(2000 * MS), &mut disk);
        }
        floppy
    };
    let whole = run(2000 * MS);
    // No one took the bytes.
    assert_eq!(whole.peek(0x0200) & 0x04, 0x04);
    assert_eq!(whole, run(77 * US + 13));
    assert_eq!(whole, run(9 * MS + 1));
}

#[test]
fn a_disk_that_is_not_the_inserted_one_gives_nothing() {
    let mut disk = open(&dump(655_360));
    let mut floppy = drive(Medium::HighDensity, FORMAT_2HD);
    floppy.advance(1000 * MS, &mut disk);
    floppy.write(0x0204, 1);
    assert!(read(&mut floppy, &mut disk, 0x80).is_empty());
}
