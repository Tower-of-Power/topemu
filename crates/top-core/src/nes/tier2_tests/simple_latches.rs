// SPDX-License-Identifier: MPL-2.0
//! Synthetic cartridges for the single-source register maps in
//! `top-cart/src/nes/tier2/simple_latches.rs`. Reset assumptions are U-3908.

use alloc::vec::Vec;

use super::{
    CIRAM, CpuReadResult, Image, Mirroring, NesBoard, NesBoardTrait, assert_prg, boot, digest,
    round_trip_and_refuse_corruption, tamper, write,
};
use crate::nes::{NesBoardSnapshot, NesPrgBacking, prelude::*};
use crate::{Play, RunOutcome, Time};

fn image(mapper: u16, prg_16k: u8, chr_8k: u8) -> Vec<u8> {
    let mut rom = Image {
        mapper,
        submapper: u8::from(mapper == 285),
        prg_16k,
        chr_8k,
        prg_memory: if mapper == 497 { 7 } else { 0 },
        chr_ram: match (mapper, chr_8k) {
            (497, _) => 9,
            (_, 0) => 7,
            _ => 0,
        },
    }
    .bytes();
    if matches!(mapper, 244 | 481 | 497 | 533 | 553) {
        rom[6] |= 1;
    }
    rom
}

fn a65as(prg_16k: u8) -> Vec<u8> {
    let mut rom = image(285, prg_16k, 0);
    rom[8] &= 0x0f;
    rom
}

fn exercise(rom: &[u8], run: impl FnOnce(&mut NesBoard)) -> NesBoardSnapshot {
    let mut sys = boot(rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        assert_eq!(cart.prg_rom_offset(0x7fff), None);
        let cold = cart.save_state();
        write(cart, 0x5000, 0xff);
        write(cart, 0x7fff, 0xff);
        assert_eq!(cart.save_state(), cold);
        run(cart);
        let active = cart.save_state();
        cart.reset_m2_only();
        assert_eq!(cart.save_state(), active);
        assert!(!cart.irq_asserted());
        cart.load_state(&cold).unwrap();
        cart.load_state(&active).unwrap();
        assert_eq!(cart.save_state(), active);
    });
    let before = digest(&mut sys);
    let view = sys.nes_debug_view().board_snapshot();
    assert_eq!(digest(&mut sys), before);
    assert_ne!(view.kind.name(), "Tier-2");
    assert!(!view.battery);
    round_trip_and_refuse_corruption(&mut sys, rom);
    view
}

#[test]
fn mapper_027_couples_mirrored_patterns_to_one_screen() {
    let view = exercise(&image(27, 2, 1), |cart| {
        let mut ciram = CIRAM;
        assert_eq!(cart.mirroring(), Mirroring::OneScreenLow);
        cart.write_ppu(0x2000, 0x31, &mut ciram, 0);
        for (addr, value, high) in [
            (0x8000, 1, true),
            (0x8000, 0, false),
            (0x8001, 0, true),
            (0xfffe, 1, false),
            (0xffff, 0, true),
        ] {
            write(cart, addr, value);
            if high {
                cart.write_ppu(0x2800, 0xb7, &mut ciram, 0);
            }
            assert_eq!(
                cart.peek_ppu(0x2c00, &ciram),
                if high { 0xb7 } else { 0x31 }
            );
            for half in [0, 0x1000] {
                assert_eq!(cart.peek_ppu(half, &ciram), u8::from(high) * 4);
                assert_eq!(cart.peek_ppu(half + 0xfff, &ciram), u8::from(high) * 4 + 3);
            }
            assert_prg(cart, 0x8001, 0);
            assert_prg(cart, 0xe001, 3);
        }
    });
    assert_eq!(view.chr_map.mapped_1k_banks, [4, 5, 6, 7, 4, 5, 6, 7]);
    assert_eq!(view.mirroring, Mirroring::OneScreenHigh);
}

#[test]
fn mapper_244_switches_independent_banks_through_the_old_rom() {
    let view = exercise(&image(244, 8, 8), |cart| {
        assert_prg(cart, 0x8001, 0);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 0);
        // Follow each input line separately through the permutation network.
        for (control, output) in [
            (0x00, [1, 2, 4]),
            (0x10, [2, 1, 4]),
            (0x20, [1, 4, 2]),
            (0x30, [4, 1, 2]),
            (0x40, [4, 2, 1]),
            (0x50, [2, 4, 1]),
            (0x60, [1, 2, 4]),
            (0x70, [6, 5, 3]),
        ] {
            for (input, bank) in [1, 2, 4].into_iter().zip(output) {
                write(cart, 0xffff, 0x88 | control | input);
                assert_eq!(cart.peek_ppu(0, &CIRAM), bank * 8);
                assert_eq!(cart.peek_ppu(0x1fff, &CIRAM), bank * 8 + 7);
                assert_prg(cart, 0x8001, 0);
            }
        }
        for (data, bank) in [(0x01, 1), (0x11, 2), (0x21, 2), (0x31, 1), (0x43, 3)] {
            write(cart, 0x8000, data);
            assert_prg(cart, 0x8001, bank * 4);
            assert_prg(cart, 0xe001, bank * 4 + 3);
            assert_eq!(cart.peek_ppu(0, &CIRAM), 24);
        }
        // ROM page 14 drives $0E, selecting CHR 6 even though the CPU drives $FF.
        write(cart, 0xc001, 0xff);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 48);
        assert_prg(cart, 0x8001, 12);
        write(cart, 0xa001, 7);
        assert_prg(cart, 0x8001, 4);
    });
    assert_eq!(view.mirroring, Mirroring::Vertical);
}

fn mark_patterns(cart: &mut NesBoard) {
    let mut ciram = CIRAM;
    cart.write_ppu(0, 0x39, &mut ciram, 0);
    cart.write_ppu(0x1fff, 0xa7, &mut ciram, 0);
}

fn check_patterns(cart: &NesBoard) {
    assert_eq!(cart.peek_ppu(0, &CIRAM), 0x39);
    assert_eq!(cart.peek_ppu(0x1fff, &CIRAM), 0xa7);
}

#[test]
fn mapper_285_jy066_decodes_outer_pair_and_ciram_lines() {
    for size in [8, 32] {
        let view = exercise(&image(285, size, 0), |cart| {
            assert_eq!(cart.mirroring(), Mirroring::Vertical);
            assert_prg(cart, 0x8001, 0);
            assert_prg(cart, 0xc001, 14);
            mark_patterns(cart);
            for (value, low, high, mirror) in [
                (0x3d, 29, 31, Mirroring::Horizontal),
                (0x53, 10, 11, Mirroring::Vertical),
                (0x8a, 2, 7, Mirroring::OneScreenLow),
                (0xe5, 20, 21, Mirroring::OneScreenHigh),
                (0x39, 25, 31, Mirroring::Horizontal),
            ] {
                write(cart, 0x8001, value);
                assert_prg(cart, 0x8001, low % size * 2);
                assert_prg(cart, 0xe001, high % size * 2 + 1);
                assert_eq!(cart.mirroring(), mirror);
                check_patterns(cart);
            }
        });
        assert_eq!(view.prg_windows[4].fixed, size == 8);
    }
}

#[test]
fn mapper_285_a65as_decodes_its_own_outer_pair_and_mirroring_line() {
    for size in [8, 32] {
        let view = exercise(&a65as(size), |cart| {
            assert_eq!(cart.mirroring(), Mirroring::Vertical);
            assert_prg(cart, 0x8001, 0);
            assert_prg(cart, 0xc001, 14);
            mark_patterns(cart);
            for (value, low, high, mirror) in [
                (0x1d, 29, 31, Mirroring::Vertical),
                (0x2a, 10, 15, Mirroring::Horizontal),
                (0x53, 18, 19, Mirroring::Vertical),
                (0x92, 18, 23, Mirroring::OneScreenLow),
                (0xed, 12, 13, Mirroring::OneScreenHigh),
            ] {
                write(cart, 0xffff, value);
                assert_prg(cart, 0x8001, low % size * 2);
                assert_prg(cart, 0xe001, high % size * 2 + 1);
                assert_eq!(cart.mirroring(), mirror);
                check_patterns(cart);
            }
        });
        assert_eq!(view.kind.name(), "A65AS");
    }
}

#[test]
fn mapper_481_switches_both_halves_of_the_outer_block() {
    let view = exercise(&image(481, 16, 0), |cart| {
        assert_prg(cart, 0x8001, 0);
        assert_prg(cart, 0xe001, 15);
        mark_patterns(cart);
        for outer in [0, 1] {
            for bank in 0..8 {
                write(cart, 0x8001, (outer << 7) | 0x78 | bank);
                assert_prg(cart, 0x8001, outer * 16 + bank * 2);
                assert_prg(cart, 0xc001, outer * 16 + 14);
                check_patterns(cart);
            }
        }
    });
    assert_eq!(view.mirroring, Mirroring::Vertical);
    assert!(view.prg_windows[1..].iter().all(|w| !w.fixed));
}

#[test]
fn mapper_497_captures_rows_on_a13_rise_and_retains_the_edge_in_state() {
    let view = exercise(&image(497, 2, 0), |cart| {
        let mut ciram = CIRAM;
        write(cart, 0x6000, 0x34);
        write(cart, 0x7fff, 0x99);
        assert_prg(cart, 0x8001, 0);
        assert_prg(cart, 0xe001, 3);
        cart.write_ppu(0, 0x67, &mut ciram, 0);
        cart.write_ppu(0x1000, 1, &mut ciram, 0);
        for row in 0..4u8 {
            cart.observe_ppu_addr(0, 0);
            cart.observe_ppu_addr(0x2400 + u16::from(row) * 256, 0);
            cart.observe_ppu_addr(0x27c0, 0);
            write(cart, 0x8001, 0xfe);
            cart.write_ppu(0x1000, row + 2, &mut ciram, 0);
            write(cart, 0xffff, 0);
        }
        for (mode, expected) in [
            (0, [1; 4]),
            (1, [1; 4]),
            (2, [2, 3, 4, 5]),
            (3, [2, 3, 4, 1]),
        ] {
            write(cart, 0xffff, mode);
            for (row, page) in (0..4u16).zip(expected) {
                cart.observe_ppu_addr(0x1000, 0);
                cart.observe_ppu_addr(0x2000 + row * 256, 0);
                let on_high = cart.save_state();
                cart.observe_ppu_addr(0x1000, 0);
                cart.load_state(&on_high).unwrap();
                cart.observe_ppu_addr(0x2200, 0);
                assert_eq!(cart.peek_ppu(0x1000, &ciram), page);
                assert_eq!(cart.peek_ppu(0, &ciram), 0x67);
            }
        }
        // An isolated attribute fetch has row bits 3. It must leave row 2 selected.
        cart.observe_ppu_addr(0, 0);
        cart.observe_ppu_addr(0x2200, 0);
        assert_eq!(cart.peek_ppu(0x1000, &ciram), 4);
        cart.observe_ppu_addr(0, 0);
        cart.observe_ppu_addr(0x2bc0, 0);
        assert_eq!(cart.peek_ppu(0x1000, &ciram), 4);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0x34));
        assert_eq!(cart.peek_cpu(0x7fff, 0), CpuReadResult::Driven(0x99));
    });
    assert_eq!(view.mirroring, Mirroring::Vertical);
    assert_eq!(view.chr_map.bank_size_bytes, 4096);
    assert_eq!(view.chr_map.mapped_1k_banks, [0, 1, 2, 3, 16, 17, 18, 19]);
}

#[test]
fn mapper_497_cpu_selects_pattern_ram_via_ppuaddr_and_mode() {
    let mut rom = image(497, 2, 0);
    let mut code = Vec::from([0x2c, 2, 0x20]); // Align PPUADDR writes with BIT $2002.
    for (mode, row, byte) in [(2, 1, 0xa6), (2, 3, 0x5c), (3, 3, 0x79)] {
        code.extend([0xa9, mode, 0x8d, 0, 0x80]); // STA $8000
        for value in [0x20 | row, 0, 0x10, 0] {
            code.extend([0xa9, value, 0x8d, 6, 0x20]); // Select tile row, then $1000.
        }
        code.extend([0xa9, byte, 0x8d, 7, 0x20]); // Write PPUDATA.
    }
    code.extend([0x4c, 0, 0x80]); // Repeat through the PPU warm-up interval.
    rom[16..16 + code.len()].copy_from_slice(&code);
    rom[16 + 0x7ffc..16 + 0x7ffe].copy_from_slice(&[0, 0x80]);
    let mut sys = boot(&rom);
    let cut = Time::nes(1_000_000);
    assert_eq!(
        sys.nes_run_until_video(&mut Play, cut, &mut ()),
        RunOutcome::Reached(cut)
    );
    let NesBoard::Tier2(board) = &sys.machine().cart else {
        unreachable!()
    };
    assert_eq!(board.physical_chr_byte(0x3000), Some(0xa6));
    assert_eq!(board.physical_chr_byte(0x5000), Some(0x5c));
    assert_eq!(board.physical_chr_byte(0x1000), Some(0x79));
}

#[test]
fn mapper_521_wraps_only_the_switchable_chip_and_ignores_5030() {
    let view = exercise(&image(521, 9, 0), |cart| {
        assert_prg(cart, 0x8001, 0);
        mark_patterns(cart);
        for bank in 0..16 {
            write(cart, 0x5fef, 0xf0 | bank);
            for addr in [0x4020, 0x501f, 0x5030, 0x5fff, 0x6020, 0x8000] {
                write(cart, addr, !bank);
            }
            assert_prg(cart, 0x8001, bank % 8 * 2);
            assert_prg(cart, 0xc001, 16);
            assert_prg(cart, 0xe001, 17);
            check_patterns(cart);
        }
        write(cart, 0x5020, 4);
        assert_prg(cart, 0x8001, 8);
        assert_eq!(cart.peek_cpu(0x5020, 0), CpuReadResult::OpenBus);
    });
    assert_eq!(view.mirroring, Mirroring::Horizontal);
    assert_eq!(
        view.prg_windows.map(|w| w.fixed),
        [false, false, false, true, true]
    );
}

#[test]
fn mapper_533_reads_the_conflicted_latch_only_in_the_e_page() {
    let mut rom = image(533, 2, 2);
    rom[16 + 0x6000] = 0xa0;
    rom[16 + 0x6fff] = 0x59;
    let view = exercise(&rom, |cart| {
        assert_eq!(cart.peek_cpu(0xe000, 0), CpuReadResult::Driven(0xa0));
        assert_eq!(cart.peek_ppu(0, &CIRAM), 0);
        for latch in 0..16 {
            write(cart, 0x8000, (latch << 4) | 15);
            assert_eq!(
                cart.peek_cpu(0xe000, 0),
                CpuReadResult::Driven(0xa0 | latch)
            );
            assert_eq!(
                cart.read_cpu(0xefff, 0xff, 0),
                CpuReadResult::Driven(0x50 | latch)
            );
            assert_eq!(cart.peek_cpu(0xdfff, 0), CpuReadResult::Driven(0xff));
            assert_eq!(cart.peek_cpu(0xf000, 0), CpuReadResult::Driven(0xff));
            assert_eq!(cart.peek_ppu(0x1fff, &CIRAM), (latch & 1) * 8 + 7);
            assert_prg(cart, 0x8001, 0);
        }
        write(cart, 0xe000, 0xff);
        assert_eq!(cart.peek_cpu(0xefff, 0), CpuReadResult::Driven(0x5a));
        assert_eq!(cart.peek_ppu(0, &CIRAM), 0);
        assert_eq!(cart.prg_rom_byte(0x6fff), Some(0x59));
    });
    assert_eq!(view.mirroring, Mirroring::Vertical);
}

#[test]
fn mapper_553_drives_a_constant_instead_of_mirroring_rom() {
    let view = exercise(&image(553, 1, 1), |cart| {
        for addr in [0x8000, 0x8001, 0xa000, 0xbfff] {
            write(cart, addr, 0xff);
            assert_eq!(cart.prg_rom_offset(addr), None);
            assert_eq!(cart.peek_cpu(addr, 0xff), CpuReadResult::Driven(0x3a));
            assert_eq!(cart.read_cpu(addr, 0, 0), CpuReadResult::Driven(0x3a));
        }
        assert_eq!(cart.peek_cpu(0x7fff, 0), CpuReadResult::OpenBus);
        assert_prg(cart, 0xc001, 0);
        assert_prg(cart, 0xe001, 1);
        write(cart, 0xffff, 0xff);
        let mut ciram = CIRAM;
        cart.write_ppu(0, 0xff, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 0);
        assert_eq!(cart.peek_ppu(0x1fff, &CIRAM), 7);
    });
    assert_eq!(view.mirroring, Mirroring::Vertical);
    for window in &view.prg_windows[1..3] {
        assert_eq!(window.backing, NesPrgBacking::Constant(0x3a));
        assert!(window.fixed);
    }
}
