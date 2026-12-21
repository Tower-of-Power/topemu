// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};

use super::*;

const START: usize = 3537;
const BIOS_HASH: [u8; 32] = [
    0x9f, 0x1d, 0xcb, 0xc3, 0x5c, 0x35, 0x0d, 0x60, 0x27, 0xf9, 0x8b, 0xe0, 0xf5, 0xc8, 0xb4, 0x3b,
    0x42, 0xca, 0x52, 0xb7, 0x60, 0x44, 0x59, 0xc0, 0xc4, 0x2b, 0xe3, 0xaa, 0x88, 0x91, 0x3d, 0x47,
];

fn side(qd: bool) -> Vec<u8> {
    let mut image = vec![0; if qd { 65_536 } else { 65_500 }];
    image[..15].copy_from_slice(b"\x01*NINTENDO-HVC*");
    if qd {
        image[58] = 2;
    } else {
        image[56] = 2;
    }
    image
}

fn board(image: &[u8]) -> FdsBoard {
    FdsBoard::mount_verified(Some(&[0; FDS_BIOS_LEN]), BIOS_HASH, image, None, false).unwrap()
}

fn write(board: &mut FdsBoard, addr: u16, value: u8) {
    board.write_cpu(addr, value, 0);
}

#[test]
fn rejects_missing_wrong_size_and_unverified_bios() {
    let image = side(false);
    assert_eq!(
        FdsBoard::mount(None, &image, None, false).err(),
        Some(FdsLoadError::MissingBios)
    );
    assert_eq!(
        FdsBoard::mount(Some(&[0; 8]), &image, None, false).err(),
        Some(FdsLoadError::BiosSize)
    );
    assert_eq!(
        FdsBoard::mount(Some(&[0; FDS_BIOS_LEN]), &image, None, false).err(),
        Some(FdsLoadError::UnverifiedBios)
    );
}

#[test]
fn headered_and_raw_fwnes_synthesize_the_same_gaps_and_crc() {
    let raw = side(false);
    let mut headered = vec![0; 16];
    headered[..5].copy_from_slice(b"FDS\x1a\x01");
    headered.extend(&raw);
    let disk = board(&raw);
    let timed = disk.disk_block().bytes();
    assert_eq!(timed, board(&headered).disk_block().bytes());
    assert!(timed[..START].iter().all(|&byte| byte == 0));
    assert_eq!(timed[START], 0x80);
    assert_eq!(&timed[START + 1..START + 57], &raw[..56]);
    assert_eq!(&timed[START + 57..START + 59], &[0xc3, 0x85]);
    assert!(timed[START + 59..START + 181].iter().all(|&byte| byte == 0));
    assert_eq!(&timed[START + 181..START + 184], &[0x80, 2, 0]);
}

#[test]
fn qd_preserves_bad_crc_and_missing_crc_refuses_truncated_block() {
    let mut image = side(true);
    image[56..58].copy_from_slice(&[0xde, 0xad]);
    let drive = board(&image);
    assert_eq!(
        &drive.disk_block().bytes()[START + 57..START + 59],
        &[0xde, 0xad]
    );
    image[59] = 1;
    image[62] = 3;
    image[75..77].copy_from_slice(&65_455u16.to_le_bytes());
    image[80] = 4;
    assert_eq!(
        FdsBoard::mount_verified(Some(&[0; FDS_BIOS_LEN]), BIOS_HASH, &image, None, false).err(),
        Some(FdsLoadError::InvalidDisk)
    );
}

fn drive_crc(board: &mut FdsBoard) -> u8 {
    // S-NES-FDS §3, single-source timing: the CRC-control edge is observed
    // when the second stored CRC byte arrives on the next transfer.
    write(board, 0x4023, 1);
    write(board, 0x4025, 0xc5);
    for m2 in 0..=50_000 + (START as u64 + 57) * 150 {
        board.tick_m2(m2);
    }
    write(board, 0x4025, 0xd5);
    for m2 in 0..150 {
        board.tick_m2(m2);
    }
    board.peek_cpu(0x4030, 0).resolve(0) & 0x10
}

#[test]
fn drive_crc_accepts_synthesized_trailer_and_flags_bad_qd() {
    assert_eq!(drive_crc(&mut board(&side(false))), 0);
    assert_eq!(drive_crc(&mut board(&side(true))), 0x10);
}

#[test]
fn ram_apertures_timer_and_irq_acknowledgement() {
    let mut board = board(&side(false));
    write(&mut board, 0x6000, 0x12);
    write(&mut board, 0xdfff, 0x34);
    write(&mut board, 0xe000, 0x56);
    assert_eq!(board.peek_cpu(0x6000, 0).resolve(0), 0x12);
    assert_eq!(board.peek_cpu(0xdfff, 0).resolve(0), 0x34);
    assert_eq!(board.prg_rom_offset(0xdfff), None);
    assert_eq!(board.prg_rom_offset(0xe000), Some(0));
    assert_eq!(board.peek_cpu(0xe000, 0).resolve(0), 0);
    let mut ciram = [0; 2048];
    board.write_ppu(0x1fff, 0xa5, &mut ciram, 0);
    assert_eq!(board.peek_ppu(0x1fff, &ciram), 0xa5);

    write(&mut board, 0x4023, 1);
    write(&mut board, 0x4020, 1);
    write(&mut board, 0x4022, 2);
    board.tick_m2(0);
    assert!(!board.irq_asserted());
    board.tick_m2(1);
    assert!(board.irq_asserted());
    assert_eq!(board.peek_cpu(0x4030, 0x24).resolve(0x24), 0x25);
    board.read_cpu(0x4031, 0, 1);
    assert!(board.irq_asserted());
    board.read_cpu(0x4030, 0, 1);
    assert!(!board.irq_asserted());
}
