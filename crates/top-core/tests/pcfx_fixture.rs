// SPDX-License-Identifier: MPL-2.0
//! Structural vectors for the PC-FX fixture generator. These tests run no CPU.

#[path = "../../../testroms/pcfx/v810.rs"]
mod v810;

use v810::{Asm, BOOT_BASE, BOOT_SIZE, RESET_PC, mailbox_image};

#[test]
fn branch_displacements_use_bytes_and_split_across_halfwords() {
    let mut asm = Asm::new();
    asm.branch(5, -2);
    asm.branch(2, 254);
    asm.jump_relative(-0x0200_0000, false);
    asm.jump_relative(0x01ff_fffe, true);
    assert_eq!(asm.offset(), 12);
    assert_eq!(
        asm.finish(),
        [
            0xfe, 0x8b, 0xfe, 0x84, 0x00, 0xaa, 0x00, 0x00, 0xff, 0xad, 0xfe, 0xff
        ],
    );
}

#[test]
#[should_panic(expected = "displacement % 2 == 0")]
fn branch_rejects_an_odd_displacement() {
    Asm::new().branch(5, 1);
}

#[test]
fn mailbox_image_has_boot_code_and_reset_vector_at_their_mapped_addresses() {
    let words = [
        0xa020_u16, 0x1000, 0xdc01, 0x0004, 0xbc40, 0x5846, 0xb042, 0x4350, 0xdc41, 0x0000, 0xa040,
        19, 0xa442, 23, 0xdc41, 8, 0xa060, 42, 0x0c43, 0x4061, 0x8404, 0x4062, 0xdc61, 4, 0x8a00,
    ];
    let program: Vec<u8> = words.into_iter().flat_map(u16::to_le_bytes).collect();
    let reset_offset = usize::try_from(RESET_PC - BOOT_BASE).unwrap();
    let image = mailbox_image();

    assert_eq!(image.len(), BOOT_SIZE);
    assert_eq!(&image[..program.len()], program);
    assert!(image[program.len()..reset_offset].iter().all(|&b| b == 0));
    assert_eq!(
        &image[reset_offset..],
        [
            0x20, 0xbc, 0xf0, 0xff, 0x21, 0xa0, 0x00, 0x00, 0x01, 0x18, 0, 0, 0, 0, 0, 0
        ],
    );
}
