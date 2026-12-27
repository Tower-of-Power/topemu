// SPDX-License-Identifier: MPL-2.0
//! Synthetic bus tests for `pegasus.rs`, `future_media.rs` and `education.rs`.

use alloc::vec::Vec;

use super::{
    CIRAM, CpuReadResult, Image, Mirroring, NesBoard, NesBoardTrait, assert_prg_pages, boot,
    chr_page, clock_a12, digest, round_trip_and_refuse_corruption, tamper, write,
};
use crate::nes::{NesBoardSnapshot, prelude::*};

fn image(mapper: u16, submapper: u8, prg_16k: u8, chr_8k: u8) -> Vec<u8> {
    let mut rom = Image {
        mapper,
        submapper,
        prg_16k,
        chr_8k,
        prg_memory: if matches!(mapper, 257 | 560) { 7 } else { 0 },
        chr_ram: if chr_8k == 0 { 7 } else { 0 },
    }
    .bytes();
    rom[6] |= u8::from(!matches!(mapper, 117 | 514));
    rom
}

fn exercise(rom: &[u8], run: impl FnOnce(&mut NesBoard)) -> NesBoardSnapshot {
    let mut sys = boot(rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        let cold = cart.save_state();
        assert_eq!(cart.prg_rom_offset(0x7fff), None);
        run(cart);
        let active = cart.save_state();
        cart.load_state(&cold).unwrap();
        cart.load_state(&active).unwrap();
        assert_eq!(cart.save_state(), active);
    });
    let hash = digest(&mut sys);
    let view = sys.nes_debug_view().board_snapshot();
    assert_eq!(digest(&mut sys), hash);
    assert_ne!(view.kind.name(), "Tier-2");
    assert!(!view.battery);
    round_trip_and_refuse_corruption(&mut sys, rom);
    view
}

fn work_ram(cart: &mut NesBoard) {
    for (addr, value) in [(0x6000, 0x7f), (0x7000, 0xaa), (0x7fff, 0x55)] {
        write(cart, addr, value);
        assert_eq!(cart.peek_cpu(addr, 0), CpuReadResult::Driven(value));
    }
}

#[test]
fn golden_five_holds_both_latches_then_locks_only_the_outer_bank() {
    exercise(&image(104, 0, 80, 0), |cart| {
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        for cycle in 0..101_077 {
            cart.tick_m2(cycle);
        }
        cart.reset_m2_only();
        write(cart, 0xbfff, 0x0c);
        write(cart, 0xc000, 6);
        assert_prg_pages(cart, [0, 1, 30, 31]);
        let held = cart.save_state();
        cart.tick_m2(101_077);
        write(cart, 0x8000, 3);
        assert_prg_pages(cart, [96, 97, 126, 127]);
        cart.load_state(&held).unwrap();
        write(cart, 0x8000, 4);
        assert_prg_pages(cart, [0, 1, 30, 31]);
        cart.tick_m2(101_077);
        write(cart, 0x8000, 7);
        assert_eq!(cart.peek_cpu(0xfffc, 0), CpuReadResult::OpenBus);
        write(cart, 0xbfff, 0xfc);
        write(cart, 0xffff, 0xf6);
        cart.reset_m2_only();
        write(cart, 0x8000, 0);
        assert_prg_pages(cart, [140, 141, 158, 159]);
        write(cart, 0xc000, 1);
        assert_prg_pages(cart, [130, 131, 158, 159]);
        let mut ciram = CIRAM;
        cart.write_ppu(0x1fff, 0x82, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x1fff, &ciram), 0x82);
        assert!(!cart.irq_asserted());
    });
}

#[test]
fn future_media_decodes_three_prg_and_eight_chr_slots_on_both_populations() {
    for size in [8u8, 16] {
        exercise(&image(117, 0, size, size * 2), |cart| {
            assert_eq!(cart.mirroring(), Mirroring::Vertical);
            for (addr, value) in [(0x8000, 1), (0x8001, 2), (0x8002, 0xfe), (0x8003, 5)] {
                write(cart, addr, value);
            }
            for slot in 0..8u8 {
                write(cart, 0xa000 + u16::from(slot), 0xff - slot);
                write(cart, 0xa008 + u16::from(slot), 1);
            }
            write(cart, 0xd000, 1);
            cart.reset_m2_only();
            let last = size * 2 - 1;
            assert_prg_pages(cart, [1, 2, last - 1, last]);
            for slot in 0..8u8 {
                let addr = u16::from(slot) << 10;
                let page = u16::from(size) * 16 - 1 - u16::from(slot);
                assert_eq!(chr_page(cart, addr), Some(page));
                assert_eq!(cart.peek_ppu(addr, &CIRAM), u8::try_from(page).unwrap());
            }
            assert_eq!(cart.mirroring(), Mirroring::Horizontal);
            write(cart, 0xd000, 0xfe);
            assert_eq!(cart.mirroring(), Mirroring::Vertical);
        });
    }
}

#[test]
fn future_media_filters_short_pulses_and_keeps_latch_load_and_ack_separate() {
    let view = exercise(&image(117, 0, 8, 16), |cart| {
        write(cart, 0xc001, 2);
        write(cart, 0xc003, 9);
        write(cart, 0xc001, 1);
        clock_a12(cart);
        write(cart, 0xe000, 7);
        cart.observe_ppu_addr(0, 0);
        cart.tick_m2(0);
        cart.tick_m2(1);
        cart.observe_ppu_addr(0x1000, 2);
        clock_a12(cart);
        assert!(!cart.irq_asserted());
        let halfway = cart.save_state();
        clock_a12(cart);
        assert!(cart.irq_asserted());
        write(cart, 0xc002, 0xff);
        clock_a12(cart);
        assert!(!cart.irq_asserted());
        write(cart, 0xc003, 0);
        clock_a12(cart);
        assert!(cart.irq_asserted());
        write(cart, 0xe000, 6);
        assert!(!cart.irq_asserted());
        cart.load_state(&halfway).unwrap();
        clock_a12(cart);
        assert!(cart.irq_asserted());
        cart.reset_m2_only();
        assert!(!cart.irq_asserted());
        cart.load_state(&halfway).unwrap();
    });
    assert_eq!(view.irq.mmc3_a12_high(), Some(true));
    assert_eq!(view.irq.mmc3_a12_low_edges(), Some(0));
}

#[test]
fn pec586_scattered_mixed_and_linear_modes_use_different_bank_lines() {
    exercise(&image(257, 2, 32, 0), |cart| {
        work_ram(cart);
        for slot in 0..32u16 {
            let addr = 0x8000 + slot * 1024;
            let base = 0x41c00 + usize::from(slot) * 8192;
            assert_eq!(cart.prg_rom_offset(addr), Some(base));
            assert_eq!(cart.prg_rom_offset(addr + 1023), Some(base + 1023));
        }
        assert_eq!(cart.prg_rom_offset(0x9abc), Some(0x4debc));
        write(cart, 0x58ff, 0x6a);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        assert_eq!(cart.prg_rom_offset(0x8000), Some(0x74000));
        assert_eq!(cart.prg_rom_offset(0x9fff), Some(0x75fff));
        assert_eq!(cart.prg_rom_offset(0xa000), Some(0x51c00));
        write(cart, 0x5000, 0x77);
        write(cart, 0x59ff, 2);
        cart.reset_m2_only();
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        assert_prg_pages(cart, [28, 29, 30, 31]);
        assert_eq!(cart.peek_cpu(0x5bff, 0xff).resolve(0xff), 0xfd);
        assert_eq!(cart.peek_cpu(0x5400, 0), CpuReadResult::OpenBus);
        assert!(!cart.irq_asserted());
    });
}

#[test]
fn pec586_one_bit_mode_replaces_two_pattern_lines_only_on_a13_rise() {
    exercise(&image(257, 2, 32, 0), |cart| {
        let mut ciram = CIRAM;
        for (addr, byte) in [(0, 1), (8, 2), (0x1000, 3), (0x1008, 4)] {
            cart.write_ppu(addr, byte, &mut ciram, 0);
        }
        write(cart, 0x5000, 0x80);
        for (tile, expected) in [(0x2000, 1), (0x2001, 2), (0x2200, 3), (0x2201, 4)] {
            cart.observe_ppu_addr(0, 0);
            cart.observe_ppu_addr(tile, 0);
            cart.observe_ppu_addr(0x2000, 0);
            assert_eq!(cart.peek_ppu(0, &ciram), expected);
            assert_eq!(cart.peek_ppu(0x1008, &ciram), expected);
        }
        cart.write_ppu(0, 5, &mut ciram, 0);
        write(cart, 0x5000, 0);
        assert_eq!(cart.peek_ppu(0, &ciram), 1);
        assert_eq!(cart.peek_ppu(0x1008, &ciram), 5);
        write(cart, 0x5000, 0x80);
    });
}

#[test]
fn subor_karaoke_switches_reads_by_ciram_page_but_writes_linearly() {
    exercise(&image(514, 0, 64, 0), |cart| {
        work_ram(cart);
        let mut ciram = CIRAM;
        cart.write_ppu(0, 3, &mut ciram, 0);
        cart.write_ppu(0x1000, 7, &mut ciram, 0);
        write(cart, 0x8001, 0xff);
        assert_prg_pages(cart, [0, 1, 2, 3]);
        write(cart, 0x8000, 0xbf);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        assert_prg_pages(cart, [124, 125, 126, 127]);
        cart.observe_ppu_addr(0x2400, 0);
        assert_eq!(cart.peek_ppu(0, &ciram), 3);
        cart.observe_ppu_addr(0, 0);
        cart.observe_ppu_addr(0x2800, 0);
        cart.write_ppu(0, 9, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0, &ciram), 7);
        write(cart, 0x8000, 0x40);
        assert_eq!(cart.peek_ppu(0, &ciram), 9);
        write(cart, 0x8000, 0xc5);
        cart.observe_ppu_addr(0, 0);
        cart.observe_ppu_addr(0x2400, 0);
        cart.reset_m2_only();
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        assert_eq!(cart.peek_ppu(0, &ciram), 7);
        assert_eq!(cart.peek_ppu(0x1000, &ciram), 7);
        assert_prg_pages(cart, [20, 21, 22, 23]);
        assert!(!cart.irq_asserted());
    });
}

fn basic(sub: u8, test: impl FnOnce(&mut NesBoard, &mut [u8; 2048])) {
    let mut rom = image(560, sub, 4, 16);
    let chr = &mut rom[16 + 65536..];
    // Tile $12, row 3. Distinct plane and tile-extension data.
    for (offset, value) in [
        (0x0123, 1),
        (0x012b, 2),
        (0x0093, 3),
        (0x10093, 4),
        (0x10893, 5),
        (0x112b, 6),
        (0x1123, 7),
    ] {
        chr[offset] = value;
    }
    exercise(&rom, |cart| {
        work_ram(cart);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        assert_prg_pages(cart, [4, 5, 6, 7]);
        let mut ciram = CIRAM;
        cart.write_ppu(0x2002, 0x12, &mut ciram, 0);
        cart.write_ppu(0x2c02, 0xe1, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x2402, &ciram), 0xe1);
        assert_eq!(cart.read_background(0x2802, &ciram, 0), 0x12);
        let latched = cart.save_state();
        let _ = cart.peek_ppu(0x2000, &ciram);
        let _ = cart.read_ppu(0x23c0, &ciram, 0);
        assert_eq!(cart.save_state(), latched);
        write(cart, 0xffff, 0x55);
        assert_prg_pages(cart, [0, 1, 2, 3]);
        test(cart, &mut ciram);
        assert!(!cart.irq_asserted());
    });
}

fn planes(cart: &mut NesBoard, ciram: &[u8; 2048], addr: u16) -> [u8; 2] {
    [addr, addr + 8].map(|a| cart.read_background(a, ciram, 0))
}

#[test]
fn hongda_basic_moves_the_plane_line_then_combines_fourteen_tile_bits() {
    basic(0, |cart, ciram| {
        assert_eq!(planes(cart, ciram, 0x123), [3, 4]);
        cart.reset_m2_only();
        assert_prg_pages(cart, [4, 5, 6, 7]);
        assert_eq!(planes(cart, ciram, 0x1123), [5, 5]);
        cart.write_ppu(0x2402, 0x21, ciram, 0);
        let _ = cart.read_ppu(0x2002, ciram, 0);
        assert_eq!(planes(cart, ciram, 0x123), [5, 5]);
    });
}

#[test]
fn subor_basic_selects_planes_and_falls_back_to_ordinary_patterns() {
    basic(1, |cart, ciram| {
        assert_eq!(planes(cart, ciram, 0x123), [1, 2]);
        write(cart, 0x8000, 0);
        assert_eq!(planes(cart, ciram, 0x123), [6, 6]);
        for (extension, expected) in [
            (0x21, [1, 2]),
            (0xa1, [6, 0]),
            (0x61, [0, 6]),
            (0xc1, [7, 7]),
        ] {
            cart.write_ppu(0x2402, extension, ciram, 0);
            let _ = cart.read_background(0x2002, ciram, 0);
            assert_eq!(planes(cart, ciram, 0x123), expected);
        }
        write(cart, 0x9234, 0xff);
        cart.reset_m2_only();
        assert_prg_pages(cart, [4, 5, 6, 7]);
        assert_eq!(planes(cart, ciram, 0x1123), [7, 7]);
    });
}
