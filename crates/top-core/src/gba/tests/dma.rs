// SPDX-License-Identifier: MPL-2.0
//! Direct entry and the Game Pak burst that both ends of a DMA share.

use super::{boot::direct, cut};
use crate::{
    System,
    gba::{Gba, GbaDebugExt, GbaExt},
};
use top_bus::Size;

fn run(words: &[u32]) -> System<Gba> {
    let mut machine = direct(words);
    machine.run_to(cut(1000), &mut ()).unwrap();
    machine
}

fn peek(machine: &System<Gba>, address: u32, size: Size) -> u32 {
    machine
        .debug_peek(machine.gba_cut(), address, size)
        .unwrap()
}

#[test]
fn a_cartridge_entry_finds_the_word_of_a_finished_boot_in_the_bios_latch() {
    let machine = run(&[
        0xe3a0_0000, // mov r0, #0
        0xe590_2000, // ldr r2, [r0]
        0xe3a0_1403, // mov r1, #0x03000000
        0xe581_2000, // str r2, [r1]
        0xeaff_fffe, // b .
    ]);
    assert_eq!(peek(&machine, 0x0300_0000, Size::Long), 0xe129_f000);
}

#[test]
fn a_read_after_a_dma_write_continues_the_game_pak_burst() {
    let machine = run(&[
        0xe3a0_0301, // mov r0, #0x04000000
        0xe280_00d4, // add r0, r0, #0xd4
        0xe28f_4008, // add r4, pc, #8
        0xe894_000e, // ldmia r4, {r1-r3}
        0xe880_000e, // stmia r0, {r1-r3}
        0xeaff_fffe, // b .
        0x07ff_fffe, // source, up from the last OAM halfword
        0x0800_0000, // destination, down from the start of the Game Pak
        0x8020_0003, // three halfwords
    ]);
    // The write took the first halfword of the burst, so the reads get the
    // second and the third.
    assert_eq!(peek(&machine, 0x0700_03fe, Size::Word), 0xe3a0);
    assert_eq!(peek(&machine, 0x0700_03fc, Size::Word), 0x00d4);
}
