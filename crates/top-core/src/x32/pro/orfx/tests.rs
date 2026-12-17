// SPDX-License-Identifier: MPL-2.0
//! Single-source test vectors and arithmetic predictions from the kit 14 module header.

use super::{Board, ENABLE};
use crate::x32::pro::IDENTITY_MAP;

const SYNC: u32 = 0x3d_3c00;
const STATUS: u32 = 0x3d_3004;
const GO_RLE: [u32; 5] = [SYNC, 0x3b_fc6e, 0x38_78dc, 0x3b_b54a, 0x38_91be];

fn read(board: &mut Board, address: u32, at: u64) -> Option<u16> {
    board.read(address, &[], at, IDENTITY_MAP, 0)
}

fn send(board: &mut Board, addresses: &[u32], at: u64) {
    for &address in addresses {
        assert_eq!(read(board, address, at), Some(0));
    }
}

fn unlocked() -> Board {
    let mut device = Board::default();
    assert_eq!(read(&mut device, ENABLE[0], 0), None);
    assert_eq!(read(&mut device, 0x100, 0), None);
    assert_eq!(read(&mut device, ENABLE[1], 0), None);
    assert_eq!(read(&mut device, ENABLE[2], 0), Some(0));
    device
}

#[test]
fn drawing_does_not_change_visibility_and_busy_uses_emulated_time() {
    let mut board = unlocked();
    send(&mut board, &GO_RLE, 13);
    assert_eq!(read(&mut board, STATUS, 13 + 2866), Some(0xed));
    assert_eq!(read(&mut board, STATUS, 13 + 2867), Some(0xec));
    assert_eq!(board.peek(0x3c_0000), Some(0));
    send(&mut board, &[SYNC, 0x3b_bc6c], 2880);
    assert_eq!(board.peek(STATUS), Some(0xfc));
    assert_eq!(board.peek(0x3d_300a), Some(1));
    assert_eq!(board.peek(0x3d_2002), Some(0x400));
    for row in 0..224 {
        assert_eq!(board.peek(0x3c_0000 + row * 4), Some(0xff01));
        assert_eq!(board.peek(0x3c_0002 + row * 4), Some(0x3f01));
    }
    assert_eq!(board.peek(0x3d_2400 + 446), Some(446));
    assert_eq!(board.peek(0x3d_25c0), Some(0x1c0));
    assert_eq!(board.peek(0x3d_25c2), Some(5));
    assert_eq!(board.peek(0x3d_25c4), Some(0x2117));
    assert_eq!(board.peek(0x3d_25c6), Some(0x20e0));
}

#[test]
fn checked_writes_commit_together_and_sum_reads_big_endian_pairs() {
    let mut board = unlocked();
    let mut addresses = [
        SYNC, 0x3b_1c6e, 0x38_78dc, 0x3b_f54e, 0x38_d5d0, 0x3b_79bc, 0x39_aa94, 0x3b_7b06,
        0x39_e37a, 0x3b_ffde,
    ];
    send(&mut board, &addresses, 0);
    assert_eq!(board.peek(STATUS), Some(0x2ec));
    assert_eq!(board.peek(0x3d_3018), Some(1));
    assert_eq!(&board.scene.memory[0][..2], &[0, 0]);
    assert_eq!(board.peek(0x3d_3024), Some(0));
    addresses[7] = 0x3b_7b04;
    send(&mut board, &addresses, 5);
    assert_eq!(board.peek(0x3d_3020), Some(0x1234));
    assert_eq!(board.peek(0x3d_3022), Some(0xabcd));
    assert_eq!(board.peek(0x3d_3024), Some(1));
    assert_eq!(read(&mut board, STATUS, 304), Some(0xed));
    assert_eq!(read(&mut board, STATUS, 305), Some(0xec));
}

#[test]
fn duplicate_reads_do_not_advance_the_key_and_gaps_require_sync() {
    let mut board = unlocked();
    send(&mut board, &[SYNC, 0x3b_9c6e, 0x3b_9c6e], 0);
    assert_eq!(board.peek(0x3d_3016), Some(1));
    assert_eq!(board.peek(0x3d_301a), Some(1));
    assert_eq!(read(&mut board, STATUS, 19_999), Some(0xed));
    send(&mut board, &[0x3b_9c70], 20_000);
    assert_eq!(board.peek(STATUS), Some(0x6ec));
    assert_eq!(board.peek(0x3d_3018), Some(1));
    send(&mut board, &[SYNC], 20_001);
    assert_eq!(board.peek(STATUS), Some(0xec));
    board.reset();
    assert_eq!(board.peek(STATUS), None);
}

#[test]
fn recorder_keys_posts_trail_and_frozen_time_are_independent() {
    let mut board = Board::default();
    board.reset();
    let mut banks = IDENTITY_MAP;
    banks[1] = 19;
    board.write(0x8_0024, 0xabcd, 2, banks);
    for address in [0x3e_9246, 0x3e_98ac, 0x3e_9f12, 0x3e_a024, 0x3e_a268] {
        read(&mut board, address, 3);
    }
    assert_eq!(board.peek(0x3e_0400), Some(0x1234));
    assert_eq!(board.peek(0x3e_0800), Some(0x8198));
    assert_eq!(board.peek(0x3e_0802), Some(0x24));
    assert_eq!(board.peek(0x3e_0806), Some(100));
    assert_eq!(board.peek(STATUS), None);
    assert_eq!(read(&mut board, 0x3e_a400, 40), Some(0xa009));
    assert_eq!(read(&mut board, 0x3e_0006, 2_000_040), Some(0xa00d));
    assert_eq!(read(&mut board, 0x3e_a400, 2_010_040), Some(0xa009));
    assert_eq!(board.peek(0x3e_0044), Some(10));
    assert_eq!(board.peek(0x3e_0024), Some(256));
    board.reset();
    assert_eq!(board.peek(0x3e_0006), None);
}

fn commands(board: &mut Board, words: &[u16]) {
    send(board, &[SYNC], 0);
    for (index, word) in words.iter().enumerate() {
        let n = u16::try_from(index + 1).unwrap();
        let data = word ^ n.wrapping_mul(0x9e37);
        let offset = 0x38_0000 | (u32::from(n & 1) << 17) | (u32::from(data) << 1);
        assert_eq!(read(board, offset, 0), Some(0));
    }
}

#[test]
fn sync_keeps_completed_selection_and_only_one_draw_per_check() {
    let mut board = unlocked();
    commands(&mut board, &[0x1005, 7]);
    commands(
        &mut board,
        &[0x2002, 1, 2, 0x6000, 0x2005, 3, 0x3000, 0x3001],
    );
    assert_eq!(board.scene.memory[5][7], 1);
    assert_eq!(board.scene.memory[5][0], 2);
    assert_eq!(board.peek(0x3d_3006), Some(1));
    assert_eq!(board.peek(0x3d_3018), Some(1));
    commands(&mut board, &[0x1000]);
    commands(&mut board, &[0x2001, 3, 0x6000, 0x2004, 2]);
    assert_eq!(board.scene.memory[5][1], 0);
    assert_eq!(board.scene.memory[0][0], 0);
}

#[test]
fn oversized_unit_discards_payload_until_sync() {
    let mut board = unlocked();
    let mut words = alloc::vec![0x1000, 0, 0x2101];
    words.extend([1; 257]);
    words.extend([0x6000, 0x3202, 260]);
    commands(&mut board, &words);
    assert_eq!(board.peek(STATUS), Some(0x2ec));
    assert_eq!(board.peek(0x3d_300e), Some(0));
    assert!(board.scene.memory[0].iter().all(|&x| x == 0));
    commands(&mut board, &[0x6000, 0, 0]);
    assert_eq!(board.peek(STATUS), Some(0xec));
    assert_eq!(board.peek(0x3d_300e), Some(1));
}

#[test]
fn graphics_snapshot_is_physical_and_survives_reactivation() {
    let mut board = unlocked();
    let mut ram = alloc::vec![0; 0x95_0000];
    ram[0x80_0000] = 1;
    ram[0x90_0001] = 2;
    ram[0x94_fffe] = 3;
    ram[0x94_ffff] = 4;
    send(&mut board, &[SYNC], 0);
    board.read(0x3b_9c6e, &ram, 0, [31; 8], 0);
    drop(ram);
    send(&mut board, &ENABLE, 20_001);
    commands(&mut board, &[0x6000, 0, 0, 0x7010]);
    assert_eq!(board.peek(0x3d_3020), Some(0x0102));
    assert_eq!(board.peek(0x3d_3022), Some(0x0304));
    assert_eq!(board.peek(0x3d_3024), Some(0x8001));
    assert_eq!(read(&mut board, STATUS, 137_599), Some(0xed));
    assert_eq!(read(&mut board, STATUS, 137_600), Some(0xec));
}
