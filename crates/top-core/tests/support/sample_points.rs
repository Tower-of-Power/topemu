// SPDX-License-Identifier: MPL-2.0
use super::{emit, header, sound_boot, write};
use alloc::vec::Vec;

/// The 68000 requests, probes and releases the sound bus, and pulses the
/// Z80 reset, at a delay that walks through every alignment of the two
/// clocks, while the Z80 runs local, internal and bridged M-cycles and then
/// halts in its private RAM until the next reset (ADR-0002 §11, tests 1, 3
/// and 7).
pub fn sample_point_rom() -> Vec<u8> {
    let mut rom = header();
    let sound = [
        0x31, 0xf0, 0x1f, // LD SP,$1FF0
        0x21, 0x00, 0x10, // LD HL,$1000
        0x34, // INC (HL)
        0x29, // ADD HL,HL
        0xe3, // EX (SP),HL
        0x3a, 0x00, 0x80, // LD A,($8000): cartridge through the bank window
        0x32, 0x80, 0x10, // LD ($1080),A
        0x3a, 0x04, 0x7f, // LD A,($7F04): VDP status through the bridge
        0x76, // HALT at $000F
    ];
    sound_boot(&mut rom, &sound);
    for i in 0..126_u16 {
        let shift = (i % 8) << 9;
        emit(&mut rom, &[0xe148 | shift]); // LSL.W #k,D0: 6 + 2k clocks
        for _ in 0..(i / 8) % 4 {
            emit(&mut rom, &[0x4e71]);
        }
        write(&mut rom, 0x00a1_1100, 0x100, true);
        if i % 16 == 7 {
            write(&mut rom, 0x00a1_1200, 0, true);
        }
        for _ in 0..i % 3 {
            emit(&mut rom, &[0x4e71]);
        }
        emit(&mut rom, &[0x3039, 0x00a1, 0x1100]); // MOVE.W $A11100,D0
        write(&mut rom, 0x00a0_0040 + u32::from(i & 0x3f), i, false);
        emit(&mut rom, &[0x1239, 0x00a0, 0x0040 + (i & 0x3f)]); // MOVE.B $A000xx,D1
        emit(&mut rom, &[0x33c0, 0x00ff, 4 * i]); // MOVE.W D0,$FFxxxx
        emit(&mut rom, &[0x13c1, 0x00ff, 4 * i + 2]); // MOVE.B D1,$FFxxxx
        if i % 16 == 7 {
            write(&mut rom, 0x00a1_1200, 0x100, true);
        }
        write(&mut rom, 0x00a1_1100, 0, true);
        if i % 16 == 15 {
            write(&mut rom, 0x00a1_1200, 0, true);
            for _ in 0..i % 5 {
                emit(&mut rom, &[0x4e71]);
            }
            write(&mut rom, 0x00a1_1200, 0x100, true);
        }
    }
    emit(&mut rom, &[0x4e72, 0x2700, 0x4e71]);
    rom
}
