// SPDX-License-Identifier: MPL-2.0
//! Four running CPUs with distinct, repeatable breakpoint and watch sites.
use super::fixture;
use std::num::NonZeroU64;
use top_session::{Format, MdSettings, NativeSession, S32xFirmware};

pub fn firmware() -> S32xFirmware {
    let mut bios = fixture::firmware();
    // Distinct MOV #imm,R0 instructions, then ADD #1,R0 and loop on the ADD.
    for (rom, value) in [(&mut bios.master[..], 0x11), (&mut bios.slave[..], 0x22)] {
        rom[8..16].copy_from_slice(&[0xe0, value, 0x70, 1, 0xaf, 0xfd, 0, 9]);
    }
    bios
}

pub fn cartridge() -> Vec<u8> {
    // LD A,$5a / LD ($1001),A / JR back to the store.
    cartridge_with_z80(&[0x3e, 0x5a, 0x32, 1, 0x10, 0x18, 0xfb])
}

pub fn cartridge_with_z80(program: &[u8]) -> Vec<u8> {
    let mut writer = vec![
        0x33fc, 0x5a67, 0xff, 0x0100, // MOVE.W #$5a67,$ff0100
        0x3239, 0xff, 0x0100, // MOVE.W $ff0100,D1
        0x33fc, 0x100, 0xa1, 0x1100, // Request the sound bus.
        0x33fc, 0x100, 0xa1, 0x1200, // Release reset and wait for ownership.
        0x3039, 0xa1, 0x1100, 0x0800, 8, 0x66f4,
    ];
    for (offset, &byte) in (0_u16..).zip(program) {
        writer.extend([0x13fc, u16::from(byte), 0xa0, offset]);
    }
    writer.extend([
        0x33fc, 0, 0xa1, 0x1100, // Release the sound bus.
        0x33fc, 1, 0xa1, 0x5100, // Enable MARS from work RAM.
        0x33fc, 3, 0xa1, 0x5100, // Release both SH-2s.
        0x5280, 0x60fc, // ADDQ.L #1,D0 / BRA back.
    ]);
    fixture::cartridge_with_writer(&writer)
}

pub fn serial(cart: &[u8], bios: S32xFirmware) -> NativeSession<top_core::S32x> {
    let mut settings = MdSettings::default();
    settings.select("md_strict_video", "on").unwrap();
    settings
        .load_s32x(
            cart,
            Format::Raw,
            Box::default(),
            bios,
            NonZeroU64::MIN,
            None,
        )
        .unwrap()
}

pub fn edge_cartridge() -> Vec<u8> {
    // LD HL,6 / JP (HL) / padding / HALT.
    let mut cart = cartridge_with_z80(&[0x21, 6, 0, 0xe9, 0, 0, 0x76]);
    cart.truncate(cart.len() - 6);
    // Replace the absolute jump with LEA $ff0000,A0 / JMP (A0).
    cart.extend([0x41, 0xf9, 0, 0xff, 0, 0, 0x4e, 0xd0]);
    cart
}

pub fn edge_firmware() -> S32xFirmware {
    let mut bios = fixture::firmware();
    for rom in [&mut bios.master[..], &mut bios.slave[..]] {
        for (addr, word) in [
            (8, 0xe120_u16),
            (10, 0x410b),
            (12, 9), // JSR @R1 -> $20
            (14, 0xe230),
            (16, 0x422b),
            (18, 9), // JMP @R2 -> $30
            (0x20, 0x000b),
            (0x22, 9), // RTS -> $0e
            (0x30, 0xe30a),
            (0x32, 0x0303),
            (0x34, 9), // BSRF R3 -> $40
            (0x36, 0xe40c),
            (0x38, 0x0423),
            (0x3a, 9), // BRAF R4 -> $48
            (0x40, 0x000b),
            (0x42, 9),      // RTS -> $36
            (0x48, 0x001b), // SLEEP
        ] {
            rom[addr..addr + 2].copy_from_slice(&word.to_be_bytes());
        }
    }
    bios
}
