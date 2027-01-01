// SPDX-License-Identifier: MPL-2.0
//! The program side of the SCSI controller, with a disc made here.

use super::*;
use alloc::sync::Arc;
use top_disc::{CdSector, CdTrack, Frame, FrameSource, cdrom, mode2};
use top_wd33c93::{auxiliary, register};

const SCSI: u32 = 0x0514_0000;
const TEST_UNIT_READY: [u8; 6] = [0; 6];
/// READ of sector 3.
const READ: [u8; 10] = [0x28, 0, 0, 0, 0, 3, 0, 0, 1, 0];
const SECTOR: u32 = 2048;
/// Ticks that a command without data takes on the bus and in the drive.
const COMMAND: u64 = 60_000;

/// Ten sectors, each filled with its number.
fn media() -> CdMedia {
    let sector = |frame: u32| {
        let mut raw = [0; 2352];
        raw[..12].copy_from_slice(&mode2::SYNC);
        raw[15] = 1;
        raw[16..2064].fill(u8::try_from(frame.saturating_sub(150)).unwrap());
        let edc = cdrom::edc(&raw[..2064]).to_le_bytes();
        raw[2064..2068].copy_from_slice(&edc);
        CdSector {
            raw,
            subcode: [0; 96],
        }
    };
    timeline()
        .with_sectors((0..160).map(sector).collect())
        .unwrap()
}

fn timeline() -> CdMedia {
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: true,
    };
    CdMedia::new(Box::new([track]), 160).unwrap()
}

/// A disc image that the host cannot read.
struct Lost;

impl FrameSource for Lost {
    fn identity(&self) -> [u8; 32] {
        [1; 32]
    }
    fn media_digest(&self) -> [u8; 32] {
        [1; 32]
    }
    fn read(&self, frame: u32, _: &mut Frame) -> Result<(), MediaFault> {
        Err(MediaFault {
            frame,
            container: "test".into(),
            path: "disc".into(),
            code: 5,
            reason: "gone".into(),
        })
    }
}

fn board(media: CdMedia) -> Board {
    Program::new().board(vec![]).with_disc(media)
}

fn status(b: &mut Board) -> u8 {
    b.read(SCSI + 1, AccessClass::Operand)
}

fn read(b: &mut Board, number: u8) -> u8 {
    b.write(SCSI + 1, number, &mut |_, _| {});
    b.read(SCSI + 3, AccessClass::Operand)
}

fn write(b: &mut Board, number: u8, values: &[u8]) {
    b.write(SCSI + 1, number, &mut |_, _| {});
    for &value in values {
        b.write(SCSI + 3, value, &mut |_, _| {});
    }
}

/// What the boot ROM does before its first command.
fn start(b: &mut Board) {
    assert_eq!(read(b, register::STATUS), 0);
    write(b, register::OWN_ID, &[0x4f]);
    write(b, register::COMMAND, &[0]);
    assert_eq!(read(b, register::STATUS), 1);
    write(b, register::CONTROL, &[2, 4]);
}

/// Gives select and transfer for a command that sends `count` bytes.
fn command(b: &mut Board, block: &[u8], count: u32) {
    write(b, register::COMMAND_BLOCK, block);
    write(b, register::OWN_ID, &[u8::try_from(block.len()).unwrap()]);
    write(b, register::TARGET_STATUS, &[0, 0]);
    write(b, register::COUNT, &count.to_be_bytes()[1..]);
    write(b, register::DESTINATION, &[0x41]);
    write(b, register::COMMAND, &[9]);
}

/// Takes the data until the interrupt, then the status of the drive.
#[track_caller]
fn finish(b: &mut Board) -> (Vec<u8>, u8) {
    let mut bytes = Vec::new();
    for _ in 0..4000 {
        let now = status(b);
        if now & auxiliary::INTERRUPT != 0 {
            assert_eq!(read(b, register::STATUS), 0x16);
            silent(b, 1000);
            assert_eq!(read(b, register::STATUS), 0x85);
            return (bytes, read(b, register::TARGET_STATUS));
        }
        if now & auxiliary::DATA_READY == 0 {
            silent(b, 1000);
        } else {
            bytes.push(read(b, register::DATA));
        }
    }
    panic!("no end after {} bytes", bytes.len());
}

/// A board whose drive has reported its reset.
fn ready(media: CdMedia) -> Board {
    let mut b = board(media);
    start(&mut b);
    command(&mut b, &TEST_UNIT_READY, 0);
    assert_eq!(finish(&mut b), (vec![], 2));
    b
}

fn spin_up(b: &mut Board) {
    b.disc.as_mut().unwrap().spin_up();
}

/// All of the state, with the controller and the drive.
fn whole(b: &Board) -> (u64, u64) {
    let disc = b.disc_scalars().unwrap();
    (digest(b), scalar_hash([6, 0, 0, 0], *b"TEST", &disc))
}

fn copy(from: &Board, to: &mut Board) {
    to.load_scalars(&from.scalars());
    let mut blocks = Vec::new();
    from.blocks(|block| blocks.push(block.bytes().to_vec()));
    let mut blocks = blocks.iter();
    to.blocks_mut(|block| {
        assert!(block.write(0, blocks.next().unwrap()));
    });
    to.load_disc(&from.disc_scalars().unwrap()).unwrap();
}

#[test]
fn only_the_odd_bytes_reach_the_controller_and_only_with_a_drive() {
    let program = || {
        let mut p = Program::new();
        p.read(SCSI + THROUGH, 1, 0);
        // The own ID, which stays 7 when the even byte is written.
        p.word(SCSI + THROUGH, 0);
        p.word(SCSI + THROUGH + 2, 0x5507);
        p.word(SCSI + THROUGH, 0);
        p.byte(SCSI + THROUGH + 2, 0x66);
        p.read(SCSI + THROUGH + 2, 1, 4);
        p.board(vec![])
    };
    let mut b = program().with_disc(media());
    silent(&mut b, 20_000);
    // The interrupt of the reset waits.
    assert_eq!([0, 4].map(|at| result(&b, at)), [0xffff_ff80, 0xffff_ff07]);
    let mut b = program();
    silent(&mut b, 20_000);
    assert_eq!([0, 4].map(|at| result(&b, at)), [0xffff_ffff; 2]);
    assert!(b.disc_scalars().is_none() && b.media_fault().is_none());
}

#[test]
fn a_sector_comes_from_the_disc() {
    let mut b = ready(media());
    command(&mut b, &READ, SECTOR);
    silent(&mut b, COMMAND);
    assert_eq!(status(&mut b), auxiliary::BUSY);
    spin_up(&mut b);
    assert_eq!(finish(&mut b), (vec![3; SECTOR as usize], 0));
    assert!(b.media_fault().is_none());
}

#[test]
fn the_end_of_an_interval_changes_nothing() {
    let mut one = ready(media());
    let mut two = board(media());
    copy(&one, &mut two);
    assert_eq!(whole(&one), whole(&two));
    for b in [&mut one, &mut two] {
        command(b, &TEST_UNIT_READY, 0);
    }
    silent(&mut one, COMMAND);
    let mut left = COMMAND;
    while left > 0 {
        let ticks = (1 + left * 5 % 83).min(left);
        silent(&mut two, ticks);
        left -= ticks;
    }
    assert_eq!(status(&mut one), auxiliary::INTERRUPT);
    assert_eq!(whole(&one), whole(&two));
}

#[test]
fn a_read_goes_on_from_a_saved_state() {
    let mut b = ready(media());
    command(&mut b, &READ, SECTOR);
    silent(&mut b, COMMAND);
    spin_up(&mut b);
    for _ in 0..30 {
        silent(&mut b, 1000);
        assert_eq!(read(&mut b, register::DATA), 3);
    }
    let mut other = board(media());
    copy(&b, &mut other);
    assert_eq!(whole(&other), whole(&b));
    let rest = finish(&mut b);
    assert_eq!(rest, (vec![3; SECTOR as usize - 30], 0));
    assert_eq!(finish(&mut other), rest);
    assert_eq!(whole(&other), whole(&b));
    let state = b.disc_scalars().unwrap();
    assert!(Program::new().board(vec![]).load_disc(&state).is_err());
}

#[test]
fn a_disc_that_the_host_cannot_read_is_reported_until_a_state_is_loaded() {
    let lost = timeline().with_frame_source(Arc::new(Lost)).unwrap();
    let mut b = ready(lost);
    let state = b.disc_scalars().unwrap();
    command(&mut b, &READ, SECTOR);
    // The disc needs a second to turn. Only the drive runs in it.
    let end = b.tick() + 2 * u64::from(GRID_HZ);
    b.disc.as_mut().unwrap().run_to(end);
    assert_eq!(b.media_fault().unwrap().reason, "gone");
    b.load_disc(&state).unwrap();
    assert!(b.media_fault().is_none());
}
