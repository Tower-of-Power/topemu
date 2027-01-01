// SPDX-License-Identifier: MPL-2.0
//! Original sound programs. No data of a game.

use alloc::{vec, vec::Vec};

use crate::sound::{Layout, ROM_SIZE, SoundBoard};

const LAYOUTS: [Layout; 2] = [Layout::Small, Layout::Large];
/// CPU cycles in 50 ms, and the VCK periods at 4 kHz in it.
const SLICE: u32 = 44_744;
const PERIODS: i16 = 200;

/// Load A with a register number, B with its value, and call the writer.
fn set(code: &mut Vec<u8>, register: u8, value: u8) {
    code.extend([0x86, register, 0xc6, value, 0xbd, 0xa2, 0]);
}

/// The program plays a tone and feeds code 7 to each voice. It counts NMIs at
/// 0080 and commands at 0082, and keeps the last command at 0081.
pub(crate) fn program(port_b: u8) -> Vec<u8> {
    let mut rom = vec![0xff; ROM_SIZE];
    // SEI, LDS #00FF, P1 and P2 as outputs except P21.
    let mut main = vec![
        0x0f, 0x8e, 0, 0xff, 0x86, 0x1d, 0x97, 1, 0x86, 0xff, 0x97, 0,
    ];
    set(&mut main, 7, 0xbe);
    set(&mut main, 15, port_b);
    set(&mut main, 0, 0x40);
    set(&mut main, 8, 15);
    main.extend([0x0e, 0x20, 0xfe]);
    // NMI: INC 0080, LDAA #7, STAA 0801, STAA 0802, RTI.
    let nmi = [
        0x7c, 0, 0x80, 0x86, 7, 0xb7, 0x08, 0x01, 0xb7, 0x08, 0x02, 0x3b,
    ];
    // Select a register: P1 = A, P2 = 0D then 0C.
    let select = [0x97, 2, 0x86, 0x0d, 0x97, 3, 0x86, 0x0c, 0x97, 3];
    // Write it: P1 = B, P2 = 09 then 08, RTS.
    let write = [0xd7, 2, 0x86, 9, 0x97, 3, 0x86, 8, 0x97, 3, 0x39];
    // IRQ: read register 14 through P1, acknowledge on both maps, RTI.
    let mut irq = vec![0x86, 14];
    irq.extend(select);
    irq.extend([
        0x86, 8, 0x97, 3, 0x7f, 0, 0, 0xd6, 2, 0x86, 0xff, 0x97, 0, 0xd7, 0x81, 0x7c, 0, 0x82,
        0xb7, 0x10, 0, 0xb7, 0x20, 0, 0x3b,
    ]);
    let writer = [select.as_slice(), &write].concat();
    let parts: [(usize, &[u8]); 7] = [
        (0x2000, &main),
        (0x2100, &nmi),
        (0x2200, &writer),
        (0x2300, &irq),
        (0x7ff8, &[0xa3, 0]),
        (0x7ffc, &[0xa1, 0]),
        (0x7ffe, &[0xa0, 0]),
    ];
    for (offset, bytes) in parts {
        rom[offset..offset + bytes.len()].copy_from_slice(bytes);
    }
    rom
}

fn run(board: &mut SoundBoard, rom: &[u8], cycles: u32) -> Vec<i16> {
    let mut out = Vec::new();
    board.run(rom, cycles, |_, sample| out.push(sample));
    out
}

#[test]
fn a_second_has_48000_samples() {
    let rom = program(0x10);
    let mut board = SoundBoard::new(Layout::Small);
    // 894 886.25 cycles make a second, so the last sample is not complete.
    assert_eq!(run(&mut board, &rom, 894_886).len(), 47_999);
    assert_eq!(run(&mut board, &rom, 1).len(), 1);
    assert_eq!(board.cycles(), 894_887);
}

#[test]
fn a_command_repeats_its_interrupt_until_bit_seven_is_set() {
    for layout in LAYOUTS {
        let rom = program(0x10);
        let mut board = SoundBoard::new(layout);
        run(&mut board, &rom, 2_000);
        let seen = board.cpu().ram()[2];
        assert!(seen > 1, "reset asserts the interrupt");
        board.command(0x12);
        run(&mut board, &rom, 1_000);
        assert_eq!(board.cpu().ram()[1], 0x12);
        board.command(0x92);
        run(&mut board, &rom, 1_000);
        let last = board.cpu().ram()[1];
        assert_eq!(last & 0x7f, 0x12);
        let seen = board.cpu().ram()[2];
        run(&mut board, &rom, 1_000);
        assert_eq!(board.cpu().ram()[2], seen);
        // Bit 7 alone does not interrupt.
        board.command(0x85);
        run(&mut board, &rom, 1_000);
        assert_eq!(board.cpu().ram()[1..3], [last, seen]);
    }
}

#[test]
fn vck_paces_the_program_and_both_voices() {
    for layout in LAYOUTS {
        let rom = program(0x10);
        let mut board = SoundBoard::new(layout);
        board.command(0x80);
        run(&mut board, &rom, 2_000);
        let before = board.cpu().ram()[0];
        let sound = run(&mut board, &rom, SLICE);
        let count = i16::from(board.cpu().ram()[0].wrapping_sub(before));
        assert!((count - PERIODS).abs() <= 1, "{count}");
        // Code 7 climbs to the limit. The converter drops two bits.
        let second = if layout == Layout::Large { 2044 } else { 0 };
        assert_eq!(board.voices(), [2044, second]);
        assert!(sound.iter().any(|&v| v > 1_000));
        assert!(sound.iter().any(|&v| v < -1_000));
    }
}

#[test]
fn an_open_port_b_stops_the_voices() {
    // 4-bit codes at 4 kHz, with both resets high.
    let mut rom = program(0x13);
    let mut board = SoundBoard::new(Layout::Large);
    run(&mut board, &rom, SLICE);
    assert_eq!(board.voices(), [0, 0]);
    assert_ne!(board.cpu().ram()[0], 0);
    let before = board.cpu().ram()[0];
    board.reset();
    // BRA to itself, so nothing sets the port.
    rom[0x2000..0x2002].copy_from_slice(&[0x20, 0xfe]);
    run(&mut board, &rom, SLICE);
    assert_eq!(board.cpu().ram()[0], before);
}

#[test]
fn a_saved_board_continues_with_the_same_samples() {
    for layout in LAYOUTS {
        let rom = program(0x10);
        let mut live = SoundBoard::new(layout);
        live.command(0x80);
        run(&mut live, &rom, 2_000);
        for cycles in 1..40 {
            run(&mut live, &rom, cycles * 7);
            let saved = live.snapshot();
            let mut copy = SoundBoard::from_snapshot(layout, &saved).unwrap();
            assert_eq!(copy.snapshot(), saved);
            assert_eq!(run(&mut copy, &rom, 997), run(&mut live, &rom, 997));
            assert_eq!(copy.snapshot(), live.snapshot());
        }
    }
}

#[test]
fn a_reset_keeps_the_sample_clock() {
    let rom = program(0x10);
    let mut board = SoundBoard::new(Layout::Small);
    let mut count = run(&mut board, &rom, 10_003).len();
    board.reset();
    assert!(SoundBoard::from_snapshot(Layout::Small, &board.snapshot()).is_ok());
    count += run(&mut board, &rom, 884_883).len();
    assert_eq!(count, 47_999);
}
