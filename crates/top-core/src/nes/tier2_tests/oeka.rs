// SPDX-License-Identifier: MPL-2.0
//! Synthetic Bandai Oeka Kids cartridges.

use alloc::vec::Vec;

use super::{
    CIRAM, CpuReadResult, Image, Mirroring, NesBoard, NesBoardTrait, assert_prg, boot, digest,
    round_trip_and_refuse_corruption, tamper, write,
};
use crate::nes::prelude::*;
use crate::{Play, RunOutcome, Time};

fn image() -> Vec<u8> {
    Image {
        mapper: 96,
        submapper: 0,
        prg_16k: 8,
        chr_8k: 0,
        prg_memory: 0,
        chr_ram: 9,
    }
    .bytes()
}

#[test]
fn oeka_conflicts_sample_the_old_rom_and_switch_the_whole_window() {
    let rom = image();
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        assert_eq!(cart.peek_cpu(0x7fff, 0), CpuReadResult::OpenBus);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        for bank in 0..4 {
            write(cart, 0xffff, 0xf8 | bank);
            assert_prg(cart, 0x8001, bank * 4);
            assert_prg(cart, 0xe001, bank * 4 + 3);
            assert_eq!(
                cart.prg_rom_offset(0xffff),
                Some(usize::from(bank) * 0x8000 + 0x7fff)
            );
        }
        // Single-source [1]. Bank 3 drives $0D at $A001, so only D2 and D0 survive.
        write(cart, 0xa001, 0xff);
        write(cart, 0x7fff, 0);
        cart.reset_m2_only();
        assert_prg(cart, 0x8001, 4);
        assert!(!cart.irq_asserted());
        let mut ciram = CIRAM;
        cart.write_ppu(0x2000, 0x51, &mut ciram, 0);
        cart.write_ppu(0x2400, 0x72, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x2800, &ciram), 0x51);
        assert_eq!(cart.peek_ppu(0x2c00, &ciram), 0x72);
    });
    let view = sys.nes_debug_view().board_snapshot();
    assert_eq!(view.kind.name(), "Bandai Oeka Kids");
    assert!(view.prg_windows[1..].iter().all(|w| !w.fixed));
    assert_eq!(view.chr_map.mapped_1k_banks[4], 16);
    round_trip_and_refuse_corruption(&mut sys, &rom);
}

#[test]
fn oeka_latches_only_on_entry_and_aliases_the_last_logical_page() {
    let rom = image();
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        let mut ciram = CIRAM;
        for half in [0, 4] {
            write(cart, 0x8000, half);
            for row in 0..4u8 {
                cart.observe_ppu_addr(0x1000, 0);
                cart.observe_ppu_addr(0x2800 + u16::from(row) * 256, 0);
                cart.observe_ppu_addr(0x2bc0, 0);
                cart.observe_ppu_addr(0x0fff, 0);
                cart.write_ppu(0x0fff, 0x40 + half + row, &mut ciram, 0);
            }
            assert_eq!(cart.peek_ppu(0x1fff, &ciram), 0x43 + half);
            cart.write_ppu(0x1fff, 0xa0 + half, &mut ciram, 0);
        }
        for row in 0..4u8 {
            cart.observe_ppu_addr(0x3000, 0);
            cart.observe_ppu_addr(0x2000 + u16::from(row) * 256, 0);
            for half in [0, 4] {
                write(cart, 0xffff, half);
                let value = if row == 3 { 0xa0 } else { 0x40 + row };
                assert_eq!(cart.peek_ppu(0x0fff, &ciram), value + half);
                assert_eq!(cart.peek_ppu(0x1fff, &ciram), 0xa0 + half);
            }
        }
        cart.observe_ppu_addr(0, 0);
        cart.observe_ppu_addr(0x2100, 0);
        let inside = cart.save_state();
        cart.observe_ppu_addr(0x3000, 0);
        cart.observe_ppu_addr(0x2200, 0);
        assert_eq!(cart.peek_ppu(0x0fff, &ciram), 0x46);
        cart.load_state(&inside).unwrap();
        cart.observe_ppu_addr(0x2200, 0);
        assert_eq!(cart.peek_ppu(0x0fff, &ciram), 0x45);
    });
    let before = digest(&mut sys);
    let map = sys.nes_debug_view().board_snapshot().chr_map;
    assert_eq!(map.bank_size_bytes, 4096);
    // Single-source [1]. Physical A13:A12 are inverted.
    assert_eq!(map.mapped_1k_banks, [24, 25, 26, 27, 16, 17, 18, 19]);
    assert_eq!(digest(&mut sys), before);
    round_trip_and_refuse_corruption(&mut sys, &rom);
}

#[test]
fn oeka_cpu_selects_rows_with_ppuaddr_without_reading_nametables() {
    let mut rom = image();
    let mut code = Vec::from([0x2c, 2, 0x20]); // Read status to align paired writes.
    for (high, byte) in [(0x21, 0xa6), (0x22, 0x5c)] {
        for value in [high, 0, 0, 0] {
            code.extend([0xa9, value, 0x8d, 6, 0x20]); // Load $2x00, then $0000.
        }
        code.extend([0xa9, byte, 0x8d, 7, 0x20]); // Write through PPUDATA.
    }
    code.extend([0x4c, 0, 0x80]); // Keep running through PPU warm-up.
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
    assert_eq!(board.physical_chr_byte(0x2000), Some(0xa6));
    assert_eq!(board.physical_chr_byte(0x1000), Some(0x5c));
}
