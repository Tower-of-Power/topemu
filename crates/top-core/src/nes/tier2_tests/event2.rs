// SPDX-License-Identifier: MPL-2.0
//! Synthetic NES-EVENT2 reproduction cartridges.

use alloc::{vec, vec::Vec};

use super::{
    CIRAM, CpuReadResult, Image, Mirroring, NesBoardTrait, PRG_BANK, StateError, assert_prg, boot,
    clock_a12, digest, event_timer, mmc3_banks, prg_ram_range, round_trip_and_refuse_corruption,
    tamper, write,
};
use crate::nes::prelude::*;
use crate::{Play, RunOutcome, Time};

fn image() -> Vec<u8> {
    Image {
        mapper: 555,
        submapper: 0,
        prg_16k: 32,
        chr_8k: 32,
        prg_memory: 8,
        chr_ram: 7,
    }
    .bytes()
}

#[test]
fn event2_gates_each_prg_line_including_the_fixed_windows() {
    let rom = image();
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        assert_prg(cart, 0xe001, 7);
        mmc3_banks(cart, [0, 0, 0, 0, 0, 0, 0x3b, 0x14]);
        for (outer, pages) in [
            (0, [3, 4, 6, 7]),
            (1, [11, 4, 14, 15]),
            (2, [19, 20, 22, 23]),
            (3, [27, 20, 30, 31]),
            (4, [35, 36, 38, 39]),
            (5, [43, 36, 46, 47]),
            (6, [51, 52, 54, 55]),
            (7, [59, 52, 62, 63]),
        ] {
            write(cart, 0x5bff, 0xf0 | outer);
            write(cart, 0x5c00, !outer);
            write(cart, 0x8000, 6);
            for (addr, page) in [0x8001, 0xa001, 0xc001, 0xe001].into_iter().zip(pages) {
                assert_prg(cart, addr, page);
            }
            write(cart, 0x9ffe, 0x46);
            assert_prg(cart, 0x8001, pages[2]);
            assert_prg(cart, 0xc001, pages[0]);
        }
    });
    let view = sys.nes_debug_view().board_snapshot();
    assert_eq!(view.kind.name(), "NES-EVENT2");
    assert_eq!(
        view.prg_windows.map(|w| w.fixed),
        [false, true, false, false, true]
    );
    round_trip_and_refuse_corruption(&mut sys, &rom);
}

#[test]
fn event2_switches_chr_sources_without_overwriting_rom_or_losing_ram() {
    let rom = image();
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        let mut ciram = CIRAM;
        mmc3_banks(cart, [0x47, 0x82, 0xc7, 0x81, 0, 0, 0, 0]);
        assert_eq!(cart.peek_ppu(0, &ciram), 0x46);
        cart.write_ppu(0, 0x99, &mut ciram, 0);
        write(cart, 0x5800, 2);
        assert_eq!(cart.peek_ppu(0, &ciram), 0);
        cart.write_ppu(0, 0xab, &mut ciram, 0);
        cart.write_ppu(0x0400, 0xcd, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x1000, &ciram), 0xcd);
        // U-3907. In mixed mode bit 7 still reaches ROM A17.
        assert_eq!(cart.peek_ppu(0x0800, &ciram), 0x82);
        assert_eq!(cart.peek_ppu(0x1400, &ciram), 0x81);
        write(cart, 0x5800, 6);
        assert_eq!(cart.peek_ppu(0, &ciram), 0xc6);
        write(cart, 0x5800, 1);
        assert_eq!(cart.peek_ppu(0, &ciram), 0x46);
        assert_eq!(cart.peek_ppu(0x1400, &ciram), 1);
        write(cart, 0x5800, 3);
        write(cart, 0x8000, 0x80);
        assert_eq!(cart.peek_ppu(0x1000, &ciram), 0xab);
        assert_eq!(cart.peek_ppu(0x1400, &ciram), 0xcd);
    });
    let map = sys.nes_debug_view().board_snapshot().chr_map;
    assert_eq!(map.bank_size_bytes, 1024);
    assert_eq!(map.total_1k_banks, 264);
    assert_eq!(map.mapped_1k_banks, [263, 129, 0, 0, 262, 263, 130, 131]);
    round_trip_and_refuse_corruption(&mut sys, &rom);
}

#[test]
fn event2_control_ram_is_independent_of_mmc3_protection_and_reset() {
    let rom = image();
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        assert_eq!(prg_ram_range(cart), None);
        assert_eq!(cart.peek_cpu(0x4fff, 0), CpuReadResult::OpenBus);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        write(cart, 0x5000, 0x42);
        write(cart, 0x57ff, 0x81);
        // Single-source [5]. Only the game RAM follows $A001.
        write(cart, 0x6000, 0xcc);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
        write(cart, 0xa001, 0x80);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0));
        write(cart, 0x6000, 0x73);
        write(cart, 0x7fff, 0x95);
        write(cart, 0xa001, 0xc0);
        write(cart, 0x7fff, 0x17);
        write(cart, 0x57ff, 0x34);
        assert_eq!(cart.peek_cpu(0x7fff, 0), CpuReadResult::Driven(0x95));
        write(cart, 0xa000, 0);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        write(cart, 0x5800, 0x0f);
        cart.tick_m2(1);
        cart.reset_m2_only();
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        assert_prg(cart, 0xe001, 7);
        assert_eq!(event_timer(cart, 1), Err(StateError::InvalidScalar));
        write(cart, 0xa001, 0x80);
        for (addr, byte) in [
            (0x5000, 0x42),
            (0x57ff, 0x34),
            (0x6000, 0x73),
            (0x7fff, 0x95),
        ] {
            assert_eq!(cart.read_cpu(addr, 0, 0), CpuReadResult::Driven(byte));
        }
        assert!(!cart.nvram_dirty());
    });
    round_trip_and_refuse_corruption(&mut sys, &rom);
}

#[test]
fn event2_polling_timer_and_scanline_irq_are_independent_across_restore() {
    let rom = image();
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        assert_eq!(event_timer(cart, 1), Err(StateError::InvalidScalar));
        write(cart, 0x5800, 8);
        assert_eq!(
            event_timer(cart, 0x2800_0001),
            Err(StateError::InvalidScalar)
        );
        event_timer(cart, 0x27ff_fffe).unwrap();
        cart.tick_m2(1);
        write(cart, 0x5bff, 0x0b);
        write(cart, 0x5fff, 0);
        assert_eq!(cart.peek_cpu(0x5800, 0xff), CpuReadResult::Driven(0x5c));
    });
    let mut tools = sys.nes_file_tools().unwrap();
    let mut file = vec![0; tools.size_bound()];
    let len = sys.nes_save_file(&mut file, &mut tools).unwrap();
    let mut restored = boot(&rom);
    restored.nes_load_file(&file[..len], &mut tools).unwrap();
    for machine in [&mut sys, &mut restored] {
        tamper(machine, |m| {
            let cart = &mut m.cart;
            cart.tick_m2(2);
            assert!(!cart.irq_asserted());
            for addr in [0x5800, 0x5bff, 0x5c00, 0x5fff] {
                assert_eq!(cart.read_cpu(addr, 0, 0), CpuReadResult::Driven(0xdc));
            }
            write(cart, 0xc000, 1);
            write(cart, 0xc001, 0);
            write(cart, 0xe001, 0);
            clock_a12(cart);
            assert!(!cart.irq_asserted());
            clock_a12(cart);
            assert!(cart.irq_asserted());
            assert_eq!(cart.peek_cpu(0x5800, 0), CpuReadResult::Driven(0xdc));
            write(cart, 0x5800, 7);
            assert!(cart.irq_asserted());
            assert_eq!(cart.peek_cpu(0x5fff, 0), CpuReadResult::Driven(0x5c));
            write(cart, 0xe000, 0);
            assert!(!cart.irq_asserted());
        });
    }
    assert_eq!(digest(&mut sys), digest(&mut restored));
    round_trip_and_refuse_corruption(&mut sys, &rom);
}

#[test]
fn event2_cpu_executes_across_the_outer_bank_change() {
    let mut rom = image();
    let start = 16 + 7 * PRG_BANK;
    rom[start + 0x1ffc..start + 0x1ffe].copy_from_slice(&[0, 0xe0]);
    rom[start..start + 5].copy_from_slice(&[0xa9, 7, 0x8d, 0, 0x58]); // Select upper half.
    let next = 16 + 63 * PRG_BANK + 5;
    let code = [
        0xad, 1, 0xe0, 0x8d, 0, 0x50, // Copy the bank tag to competition RAM.
        0xad, 0, 0x58, 0x85, 0, // Copy timer status to console RAM.
        0x4c, 5, 0xe0,
    ];
    rom[next..next + code.len()].copy_from_slice(&code);
    let mut sys = boot(&rom);
    let cut = Time::nes(2400);
    assert_eq!(
        sys.nes_run_until_video(&mut Play, cut, &mut ()),
        RunOutcome::Reached(cut)
    );
    assert_eq!(sys.peek_cpu(0x5000), 63);
    assert_eq!(sys.peek_cpu(0), 0x5c);
}
