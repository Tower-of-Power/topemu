// SPDX-License-Identifier: MPL-2.0
//! Synthetic socket data only. Timing, bit permutations and sprite
//! offsets are single-source expectations as qualified in the board spec.

use super::*;
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_bus::CycleKind;
use top_state::{
    Form, MachineIdentity, Scratch, StateError, Stateful, Synced, decode, encode, size_bound,
};
use top_time::Time;

fn sockets() -> Regions {
    let mut rom = Regions {
        main: vec![0; 16384].into_boxed_slice(),
        sound: vec![0; 8192].into_boxed_slice(),
        graphics: vec![0; 4096].into_boxed_slice(),
        prom: vec![0; 32].into_boxed_slice(),
    };
    rom.main[0] = 0x76;
    rom.sound[0] = 0x75; // HALT on the crossed socket
    rom
}

fn write(program: &mut Vec<u8>, addr: u16, value: u8) {
    let [lo, hi] = addr.to_le_bytes();
    program.extend([0x3e, value, 0x32, lo, hi]);
}

fn boot(mut rom: Regions, mut program: Vec<u8>) -> Board {
    program.extend([0x76, 0x18, 0xfd]);
    rom.main[..program.len()].copy_from_slice(&program);
    Board::new(rom, 0x15).unwrap()
}

fn run(board: &mut Board, ticks: u64) {
    board.advance(ticks, |_, _| {});
}

#[test]
fn boot_cabinet_contacts_raw_dip_and_held_nmi() {
    let mut rom = sockets();
    // INC (HL), RETN
    rom.main[0x66..0x6c].copy_from_slice(&[0x21, 3, 0x80, 0x34, 0xed, 0x45]);
    let mut code = vec![0x31, 0xff, 0x87];
    write(&mut code, 0xe006, 0x9b);
    for reg in 0..3 {
        code.extend([0x3a, reg * 2, 0xe0, 0x32, reg, 0x80]);
    }
    write(&mut code, 0xb808, 1);
    let mut board = boot(rom, code);
    board.set_inputs(Inputs {
        directions: [4, 2],
        coin: [true, false],
        start: [false, true],
        service: true,
    });
    run(&mut board, 240 * LINE_TICKS - 1);
    assert_eq!(&board.work.bytes()[..4], &[0x5b, 0xbd, 0xfa, 0]);
    run(&mut board, FRAME_TICKS + 500);
    assert_eq!(board.main_read(0x8003), 1);
    board.main_write(0xb808, 0);
    board.main_write(0xb808, 1);
    run(&mut board, FRAME_TICKS);
    assert_eq!(board.main_read(0x8003), 2);
}

#[test]
fn mode_zero_split_c_bsr_and_overlapping_selects() {
    let mut board = boot(sockets(), vec![]);
    board.main_write(0xd006, 0x88);
    board.main_write(0xd004, 0xa0);
    board.main_write(0xd006, 5);
    assert_eq!(board.main_read(0xd005), 0xf4);
    board.main_write(0xd006, 4);
    assert_eq!(board.main_read(0xd004), 0xf0);
    board.main_write(0xd000, 0x50);
    board.set_inputs(Inputs {
        coin: [false, true],
        ..Inputs::default()
    });
    assert_eq!(board.main_read(0xf000), 0x10);
    board.main_write(0xf006, 0x80);
    assert_eq!(board.main_read(0xd000), 0);
    board.main_write(0xf000, 0x55);
    assert_eq!(board.main_read(0xe000), 0x55);
    assert_eq!(board.main_read(0xd000), 0x55);
    assert_eq!(board.main_read(0xc000), 0xff);
}

#[test]
fn watchdog_read_restarts_count_and_reset_preserves_meters_and_clock() {
    let mut board = boot(sockets(), vec![]);
    for value in [1, 1, 0, 1] {
        board.main_write(0xb818, value);
    }
    board.main_write(0xb810, 1);
    run(&mut board, 7 * FRAME_TICKS);
    assert_eq!(board.main_read(0x8fff), 0xff);
    run(&mut board, 7 * FRAME_TICKS);
    assert!(board.regs.flip_x);
    run(&mut board, FRAME_TICKS);
    assert!(!board.regs.flip_x);
    assert_eq!(board.meters(), [2, 0]);
    assert_eq!(board.regs.clocks, [760_320, 442_968]);
    Board::validate(&board.scalars(), board.config()).unwrap();
}

fn pixel(board: &Board, x: usize, y: usize) -> &[u8] {
    let at = (y * WIDTH + x) * 3;
    &board.frame_rgb()[at..at + 3]
}

#[test]
fn prom_weights_column_scroll_socket_swap_and_river_flip() {
    assert_eq!(video::rgb(0xff), [255, 255, 222]);
    assert_eq!(video::rgb(0x51), [33, 71, 71]);
    let mut rom = sockets();
    rom.graphics[2048 + 8] = 1; // second plane, bit 1 after crossing
    rom.prom[17] = 7;
    let mut code = vec![];
    for col in [2, 3] {
        write(&mut code, 0xa800 + 3 * 32 + col, 1);
        write(&mut code, 0xb001 + 2 * col, 1);
    }
    write(&mut code, 0xb004, 0x80);
    let mut board = boot(rom, code);
    run(&mut board, FRAME_TICKS);
    assert_eq!(board.main_read(0xb704), 0x80);
    assert_eq!(board.main_read(0xac62), 1);
    assert_eq!(pixel(&board, 22, 0), [255, 0, 0]);
    assert_eq!(pixel(&board, 23, 0), [0, 0, 71]);
    assert_eq!(pixel(&board, 30, 0), [0, 0, 71]);
    assert_eq!(pixel(&board, 30, 8), [255, 0, 0]);
    assert_eq!(pixel(&board, 127, 0), [0, 0, 71]);
    assert_eq!(pixel(&board, 128, 0), [0; 3]);
    board.main_write(0xb810, 1);
    board.main_write(0xb80c, 1);
    run(&mut board, FRAME_TICKS);
    assert_eq!(pixel(&board, 127, 0), [0; 3]);
    assert_eq!(pixel(&board, 128, 0), [0, 0, 71]);
    assert_eq!(pixel(&board, 233, 223), [255, 0, 0]);
}

#[test]
fn sprite_quadrants_flip_transparency_priority_and_clip() {
    let mut rom = sockets();
    rom.graphics[32] = 0x80;
    rom.graphics[63] = 2;
    rom.graphics[64..96].fill(0xff);
    rom.prom[6] = 0x38;
    rom.prom[10] = 7;
    let mut code = vec![];
    // 240 + 1 - 209 = 32, slot 3 uses 240 - 208 instead.
    for (slot, bytes) in [
        (0, [0x1d, 1, 2, 31]),
        (1, [0x1d, 2, 4, 31]),
        (3, [0x0d, 2, 4, 15]),
    ] {
        for (i, v) in (0..4).zip(bytes) {
            write(&mut code, 0xb040 + slot * 4 + i, v);
        }
    }
    let mut board = boot(rom, code);
    run(&mut board, FRAME_TICKS);
    assert_eq!(pixel(&board, 16, 16), [0, 0, 71]);
    assert_eq!(pixel(&board, 17, 16), [255, 0, 0]);
    assert_eq!(pixel(&board, 32, 16), [0, 255, 0]);
    assert_eq!(pixel(&board, 33, 16), [255, 0, 0]);
    assert_eq!(pixel(&board, 46, 31), [0, 255, 0]);
    for (flags, x, y) in [(0x41, 47, 16), (0x81, 32, 31), (0xc1, 33, 16)] {
        board.main_write(0xb041, flags);
        run(&mut board, FRAME_TICKS);
        assert_eq!(pixel(&board, x, y), [0, 255, 0]);
        assert_eq!(pixel(&board, x, 32), [0, 0, 71]);
    }
}

fn sound_board() -> Board {
    let mut rom = sockets();
    let mut main = vec![];
    for (addr, v) in [(0xd006, 0x80), (0xd000, 23), (0xd002, 8), (0xd002, 0)] {
        write(&mut main, addr, v);
    }
    // LD SP,43ff / IM 1 / EI / HALT. IRQ handler reads command and
    // counter, programs a tone with the command as period, then samples
    // the timer continuously.
    let mut sound = vec![0x31, 0xff, 0x43, 0xed, 0x56, 0xfb, 0x76];
    sound.resize(0x38, 0);
    sound.extend([0x3e, 14, 0xd3, 0x80, 0xdb, 0x40, 0x32, 0, 0x40, 0x47]);
    sound.extend([0xaf, 0xd3, 0x80, 0x78, 0xd3, 0x40]);
    for (reg, value) in [(7, 0x3e), (8, 15)] {
        sound.extend([0x3e, reg, 0xd3, 0x80, 0x3e, value, 0xd3, 0x40]);
    }
    sound.extend([0x3e, 15, 0xd3, 0x80, 0xdb, 0x40, 0x32, 1, 0x40, 0x18, 0xf9]);
    for (dst, byte) in rom.sound.iter_mut().zip(sound) {
        *dst = (byte & 0xfc) | [0, 2, 1, 3][usize::from(byte & 3)];
    }
    boot(rom, main)
}

#[test]
fn command_irq_ack_ay_tone_timer_filter_and_mute() {
    let mut board = sound_board();
    let mut samples = Vec::new();
    let mut frames = Vec::new();
    board.advance(FRAME_TICKS, |at, e| match e {
        Event::Mono(v) => samples.push(v),
        Event::Frame(_) => frames.push(at),
    });
    assert_eq!(frames, [240 * LINE_TICKS]);
    assert_eq!(samples.len(), 792);
    assert_eq!(board.sound_ram.bytes()[0], 23);
    assert_eq!(board.ay.effective_tone_period(0), Some(23));
    assert!(!board.regs.irq);
    assert!(samples.iter().any(|&v| v > 5000) && samples.iter().any(|&v| v < -1000));
    assert_eq!(board.regs.clocks, [50688, 29531]);
    assert_eq!(board.sound_ram.bytes()[1], audio::timer(29500));
    board.sound_access(CycleKind::Write, 0xe040, 0);
    let mut filtered = Vec::new();
    board.advance(4096, |_, e| {
        if let Event::Mono(v) = e {
            filtered.push(v);
        }
    });
    assert!(filtered.windows(2).all(|p| p[0].abs_diff(p[1]) < 2000));
    board.main_write(0xd002, 16);
    board.advance(4096, |_, e| assert_eq!(e, Event::Mono(0)));
}

#[test]
fn timer_divide_by_five_carry_and_half_period() {
    for (clock, expected) in [
        (0, 0x26),
        (255, 0x26),
        (256, 0x36),
        (1024, 0x2e),
        (2048, 0x66),
        (2559, 0x76),
        (2560, 0xa6),
        (5119, 0xf6),
        (5120, 0x26),
    ] {
        assert_eq!(audio::timer(clock), expected);
    }
}

fn machine() -> Synced<Board> {
    Synced::new(
        sound_board(),
        NonZeroU64::MIN,
        &MachineIdentity {
            fingerprint: [3; 16],
            behaviour_epoch: 1,
            tables: 0,
            continuations: &[],
            host_event_capacity: 0,
        },
    )
    .unwrap()
}

fn save(board: &mut Synced<Board>) -> Vec<u8> {
    board.set_cut(Time::arcade(board.sys.tick()));
    let mut data = vec![0; size_bound(board)];
    let mut scratch = Scratch::new(board.sys.scalars());
    encode(board, Form::Positional, &mut data, &mut scratch).unwrap();
    data
}

#[test]
fn replay_pending_bus_mid_scanline_and_vblank_cuts() {
    let mut live = machine();
    live.sys.sound_access(CycleKind::Write, 0x6040, 0);
    for cut in [
        3,
        154,
        410,
        16 * LINE_TICKS + 29,
        240 * LINE_TICKS - 1,
        FRAME_TICKS + 1,
    ] {
        let delta = cut - live.sys.tick();
        run(&mut live.sys, delta);
        let mut copy = machine();
        let mut scratch = Scratch::new(copy.sys.scalars());
        decode(&mut copy, Form::Positional, &save(&mut live), &mut scratch).unwrap();
        let replay = |board: &mut Board| {
            let mut events = Vec::new();
            board.advance(130, |at, e| {
                if let Event::Mono(v) = e {
                    events.push((at, v));
                }
            });
            events
        };
        assert_eq!(replay(&mut live.sys), replay(&mut copy.sys));
        assert_eq!(save(&mut live), save(&mut copy));
    }
}

#[test]
fn validation_rejects_bad_sockets_clock_receipt_line_ay_and_identity() {
    let mut short = sockets();
    short.prom = vec![0; 31].into_boxed_slice();
    assert!(matches!(Board::new(short, 0), Err(RegionError::Prom)));
    let mut board = sound_board();
    for _ in 0..1400 {
        run(&mut board, 1);
        Board::validate(&board.scalars(), board.config()).unwrap();
    }
    run(&mut board, 2);
    assert!(board.regs.bus[0].pending_effect().is_some());
    let invalid = |s: Scalars| {
        assert_eq!(
            Board::validate(&s, board.config()),
            Err(StateError::InvalidScalar)
        );
    };
    let mut state = board.scalars();
    state.regs.phase ^= 1;
    invalid(state);
    state = board.scalars();
    state.regs.line[0] = 32;
    invalid(state);
    state = board.scalars();
    state.ay.lfsr = 0;
    invalid(state);
    state = board.scalars();
    state.regs.bus.swap(0, 1);
    invalid(state);
    let first = Board::new(sockets(), 0).unwrap();
    let other = Board::new(sockets(), 0x15).unwrap();
    assert_eq!(
        Board::validate(&first.scalars(), other.config()),
        Err(StateError::Identity)
    );
    assert_eq!(
        Board::validate(&board.scalars(), other.config()),
        Err(StateError::Identity)
    );
}
