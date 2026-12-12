// SPDX-License-Identifier: MPL-2.0
extern crate alloc;
use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;
use top_core::{Board, Md, System};
pub fn emit(rom: &mut Vec<u8>, words: &[u16]) {
    rom.extend(words.iter().flat_map(|word| word.to_be_bytes()));
}

pub fn write(rom: &mut Vec<u8>, address: u32, value: u16, word: bool) {
    let [a, b, c, d] = address.to_be_bytes();
    emit(
        rom,
        &[
            if word { 0x33fc } else { 0x13fc },
            value,
            u16::from_be_bytes([a, b]),
            u16::from_be_bytes([c, d]),
        ],
    );
}

pub fn header() -> Vec<u8> {
    let mut rom = vec![0; 0x100];
    rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 1, 0]);
    rom
}

pub fn sound_boot(rom: &mut Vec<u8>, z80: &[u8]) {
    write(rom, 0x00a1_1100, 0x100, true);
    write(rom, 0x00a1_1200, 0x100, true);
    // MOVE.W $A11100,D0 / BTST #8,D0 / BNE.S poll
    emit(rom, &[0x3039, 0x00a1, 0x1100, 0x0800, 8, 0x66f4]);
    for (offset, byte) in (0_u32..).zip(z80.iter().copied()) {
        write(rom, 0x00a0_0000 + offset, u16::from(byte), false);
    }
    write(rom, 0x00a1_1100, 0, true);
}

pub fn machine(board: Board, rom: &[u8], id: u64) -> System<Md> {
    System::power_on(
        board,
        rom.into(),
        Box::new([]),
        NonZeroU64::new(id).unwrap(),
    )
    .unwrap()
}
