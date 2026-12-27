// SPDX-License-Identifier: MPL-2.0
//! Synthetic bus tests for the `single-source` board specs in `tier2/wired_boards.rs`.

use alloc::vec::Vec;
use top_time::NesTimingProfile;

use super::{
    CIRAM, CpuReadResult, Image, Mirroring, NesBoard, NesBoardTrait, assert_prg, assert_prg_pages,
    boot, digest, mmc3_banks, prg_ram_range, round_trip_and_refuse_corruption, tamper, write,
};
use crate::nes::{
    NesBoardSnapshot, NesChrBankMap, NesMemory, NesNametableSlot, NesPrgBacking, prelude::*,
};

fn image(mapper: u16) -> Vec<u8> {
    let (prg_16k, chr_8k, prg_memory, chr_ram) = match mapper {
        158 | 298 => (8, 16, 0, 0),
        516 => (32, 64, 0, 0),
        523 => (32, 64, 0x70, 0),
        542 => (16, 64, 0, 0),
        544 => (16, 64, 0x70, 5),
        _ => unreachable!(),
    };
    let mut rom = Image {
        mapper,
        submapper: 0,
        prg_16k,
        chr_8k,
        prg_memory,
        chr_ram,
    }
    .bytes();
    // Offset zero identifies the low eight bank bits, offset one the ninth.
    let start = 16 + usize::from(prg_16k) * 16384;
    for (index, bank) in rom[start..].chunks_exact_mut(1024).enumerate() {
        bank[1] = u8::from(index >= 256);
    }
    rom
}

fn patterns(cart: &NesBoard, pages: [u16; 8]) {
    for (slot, page) in (0..8).zip(pages) {
        let addr = slot * 1024;
        let bytes = [addr, addr + 1].map(|a| cart.peek_ppu(a, &CIRAM));
        assert_eq!(u16::from_le_bytes(bytes), page, "slot {slot}");
    }
}

fn exercise(mapper: u16, run: impl FnOnce(&mut NesBoard)) -> NesBoardSnapshot {
    let rom = image(mapper);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        if !matches!(mapper, 542 | 544) {
            assert_eq!(cart.peek_cpu(0x6000, 0xff), CpuReadResult::OpenBus);
            assert_eq!(cart.peek_cpu(0x7fff, 0xff), CpuReadResult::OpenBus);
        }
        let cold = cart.save_state();
        run(cart);
        let active = cart.save_state();
        cart.reset_m2_only();
        assert_eq!(cart.save_state(), active);
        cart.load_state(&cold).unwrap();
        cart.load_state(&active).unwrap();
        assert_eq!(cart.save_state(), active);
    });
    let hash = digest(&mut sys);
    let view = sys.nes_debug_view().board_snapshot();
    assert_eq!(view.mapper, mapper);
    assert_ne!(view.kind.name(), "Tier-2");
    assert_eq!(view.battery, matches!(mapper, 523 | 544));
    assert_eq!(digest(&mut sys), hash);
    round_trip_and_refuse_corruption(&mut sys, &rom);
    view
}

fn indexed(cart: &mut NesBoard, index: u8, data: u8) {
    write(cart, 0x8000, index);
    write(cart, 0x8001, data);
}

#[test]
fn mapper_158_ciram_follows_rambo_pairs_independent_pages_and_inversion() {
    let view = exercise(158, |cart| {
        mmc3_banks(cart, [0x83, 5, 6, 0x87, 0x88, 9, 3, 5]);
        indexed(cart, 8, 10);
        indexed(cart, 9, 0x8c);
        indexed(cart, 15, 11);
        assert_prg_pages(cart, [3, 5, 11, 15]);
        patterns(cart, [2, 3, 4, 5, 6, 7, 8, 9]);
        let mut ciram = CIRAM;
        cart.write_ppu(0x2003, 0x41, &mut ciram, 0);
        cart.write_ppu(0x2803, 0x92, &mut ciram, 0);
        assert_eq!((ciram[3], ciram[1027]), (0x92, 0x41));
        write(cart, 0xa000, 0);
        assert_eq!(cart.peek_ppu(0x2403, &ciram), 0x41);
        assert_eq!(cart.peek_ppu(0x3003, &ciram), 0x92);
        assert_eq!(cart.peek_ppu(0x2c03, &ciram), 0x92);
        write(cart, 0x9ffe, 0x60);
        assert_prg_pages(cart, [11, 3, 5, 15]);
        patterns(cart, [3, 10, 5, 12, 6, 7, 8, 9]);
        assert_eq!(cart.peek_ppu(0x2403, &ciram), 0x92);
        assert_eq!(cart.peek_ppu(0x2c03, &ciram), 0x41);
        write(cart, 0x8000, 0xe0);
        patterns(cart, [6, 7, 8, 9, 3, 10, 5, 12]);
        assert_eq!(cart.peek_ppu(0x2003, &ciram), 0x92);
        assert_eq!(cart.peek_ppu(0x2803, &ciram), 0x41);
    });
    assert_eq!(
        view.nametable_map,
        [0, 1, 1, 0].map(NesNametableSlot::CiramPage)
    );
    assert_eq!(view.irq.tier2_cpu_mode(), Some(false));
}

#[test]
fn mapper_298_swaps_address_inputs_and_masks_disconnected_rom_lines() {
    let view = exercise(298, |cart| {
        write(cart, 0x8fff, 0xf3);
        write(cart, 0xafff, 0xe5);
        write(cart, 0x9002, 2);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        assert_prg_pages(cart, [3, 5, 14, 15]);
        write(cart, 0x9ffd, 3);
        write(cart, 0x9003, 1);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        assert_prg_pages(cart, [14, 5, 3, 15]);
        for (value, mirror) in [
            (0xff, Mirroring::OneScreenHigh),
            (2, Mirroring::OneScreenLow),
            (1, Mirroring::Horizontal),
            (0, Mirroring::Vertical),
        ] {
            write(cart, 0x9ffc, value);
            assert_eq!(cart.mirroring(), mirror);
        }
        for (slot, value) in (0..8u16).zip(0x08..=0x0f) {
            let addr = 0xb000 + (slot / 2) * 4096 + (slot & 1);
            write(cart, addr + 2, 0x1b);
            write(cart, addr, value);
        }
        patterns(cart, [56, 57, 58, 59, 60, 61, 62, 63]);
    });
    assert_eq!(
        view.prg_windows.map(|w| w.fixed),
        [false, true, false, false, true]
    );
}

#[test]
fn mapper_516_address_latch_overrides_both_outer_banks_and_bypasses_mmc3() {
    let view = exercise(516, |cart| {
        mmc3_banks(cart, [0x82, 0x84, 0x86, 7, 8, 9, 0x21, 0x32]);
        assert_prg_pages(cart, [1, 2, 14, 15]);
        for outer in 0..16u16 {
            write(cart, 0xbff0 | outer, 0xff);
            let block = outer.to_le_bytes()[0] & 3;
            assert_prg_pages(cart, [1, 2, 14, 15].map(|p| p + block * 16));
            patterns(
                cart,
                [2, 3, 4, 5, 6, 7, 8, 9].map(|c| c + (outer >> 2) * 128),
            );
            assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        }
        write(cart, 0xa000, 0);
        write(cart, 0x801e, 0);
        write(cart, 0x9fee, 0xc6);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        assert_prg_pages(cart, [46, 34, 33, 47]);
        patterns(cart, [390, 391, 392, 393, 386, 387, 388, 389]);
    });
    assert_eq!(
        view.chr_map.mapped_1k_banks,
        [390, 391, 392, 393, 386, 387, 388, 389]
    );
}

#[test]
fn mapper_523_grounds_a10_and_uses_four_extended_prg_registers() {
    let view = exercise(523, |cart| {
        assert_prg_pages(cart, [0, 1, 62, 63]);
        mmc3_banks(cart, [3, 5, 0x87, 0xff, 9, 0xff, 5, 11]);
        patterns(cart, [4, 5, 8, 9, 270, 271, 18, 19]);
        write(cart, 0x5003, 2);
        write(cart, 0x8002, 0x80);
        patterns(cart, [4, 5, 8, 9, 270, 271, 18, 19]);
        write(cart, 0x5ff3, 2);
        indexed(cart, 8, 13);
        indexed(cart, 9, 17);
        indexed(cart, 10, 19);
        indexed(cart, 11, 21);
        patterns(cart, [6, 7, 10, 11, 270, 271, 18, 19]);
        assert_prg_pages(cart, [5, 11, 13, 17]);
        indexed(cart, 0x46, 27);
        assert_prg_pages(cart, [13, 27, 5, 17]);
        write(cart, 0x8000, 0xc0);
        patterns(cart, [270, 271, 18, 19, 6, 7, 10, 11]);
        write(cart, 0xa000, 0);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        write(cart, 0x5010, 0x10);
        write(cart, 0x5012, 0x10);
        patterns(cart, [270, 271, 274, 275, 262, 263, 266, 267]);
    });
    assert_eq!(view.chr_map.bank_size_bytes, 2048);
    assert!(view.prg_windows[1..].iter().all(|w| !w.fixed));
}

#[test]
fn mapper_523_ram_enable_protection_and_outer_register_alias() {
    exercise(523, |cart| {
        assert_eq!(prg_ram_range(cart), None);
        write(cart, 0x7fff, 0x11);
        write(cart, 0xa001, 0x80);
        assert_eq!(cart.peek_cpu(0x7fff, 0), CpuReadResult::Driven(0));
        write(cart, 0x7fff, 0x52);
        write(cart, 0xa001, 0xc0);
        write(cart, 0x7fff, 0x99);
        assert_eq!(cart.peek_cpu(0x7fff, 0), CpuReadResult::Driven(0x52));
        write(cart, 0xa001, 0xa3);
        assert_eq!(cart.peek_cpu(0x5fff, 0), CpuReadResult::Driven(0x52));
        write(cart, 0x5010, 3);
        assert_eq!(cart.peek_cpu(0x7010, 0), CpuReadResult::Driven(3));
        assert_prg_pages(cart, [0, 1, 62, 63]);
        write(cart, 0xa001, 0xe0);
        assert_eq!(cart.peek_cpu(0x5010, 0), CpuReadResult::OpenBus);
        write(cart, 0x5010, 3);
        write(cart, 0x5011, 5);
        assert_prg_pages(cart, [10, 11, 10, 11]);
        assert_eq!(cart.peek_cpu(0x7010, 0), CpuReadResult::Driven(3));
        assert!(cart.nvram_dirty());
    });
}

#[test]
fn mapper_542_fixed_low_rom_and_ciram_overlay_preserve_underlying_banks() {
    let view = exercise(542, |cart| {
        assert_eq!(cart.peek_cpu(0x5fff, 0), CpuReadResult::OpenBus);
        assert_prg(cart, 0x6001, 15);
        assert_eq!(cart.prg_rom_offset(0x7fff), Some(0x1ffff));
        write(cart, 0x8000, 0x26);
        write(cart, 0xa000, 0xff);
        write(cart, 0x9000, 3);
        write(cart, 0x9001, 0);
        assert_eq!(cart.mirroring(), Mirroring::OneScreenHigh);
        write(cart, 0x9002, 2);
        write(cart, 0x9003, 0);
        assert_eq!(cart.mirroring(), Mirroring::OneScreenHigh);
        assert_prg_pages(cart, [30, 31, 6, 31]);
        assert_prg(cart, 0x6001, 15);
        let mut ciram = CIRAM;
        write(cart, 0xc002, 9);
        write(cart, 0xc003, 0x1a);
        write(cart, 0xd7ff, 1);
        assert_eq!(cart.peek_ppu(0xc00, &ciram), 0xa9);
        write(cart, 0xd800, 4);
        cart.write_ppu(0xfff, 0x4d, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x23ff, &ciram), 0x4d);
        assert_eq!(cart.peek_ppu(0x1000, &ciram), 4);
        write(cart, 0xc002, 3);
        write(cart, 0x9002, 0);
        write(cart, 0xe7ff, 0);
        assert_eq!(cart.peek_ppu(0xfff, &ciram), 0x4d);
        write(cart, 0xefff, 0);
        assert_eq!(cart.peek_ppu(0xc00, &ciram), 0xa3);
        assert_eq!(cart.peek_ppu(0xc01, &ciram), 1);
        cart.write_ppu(0xfff, 0x22, &mut ciram, 0);
        write(cart, 0xdfff, 0);
        assert_eq!(cart.peek_ppu(0xfff, &ciram), 0x4d);
        assert_prg_pages(cart, [6, 31, 30, 31]);
    });
    assert!(matches!(
        view.prg_windows[0].backing,
        NesPrgBacking::PrgRom { bank_8k: 15, .. }
    ));
    assert!(view.prg_windows[0].fixed);
    assert_eq!(
        view.chr_map.mapped_1k_banks[3],
        NesChrBankMap::CIRAM_SLOT_BASE | 1
    );
}

#[test]
fn mapper_542_ppudata_writes_reach_the_same_ciram_as_the_nametables() {
    let rom = image(542);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        m.ppu.state.flags = 0;
        write(&mut m.cart, 0xd800, 0);
        m.cpu_bus().1.write(0x2006, 0x0d);
        m.cpu_bus().1.write(0x2006, 0x23);
        for _ in 0..3 {
            let _ = m
                .ppu
                .tick_dot_on_bus(NesTimingProfile::Ntsc, &mut m.cart, m.board.m2_cycle);
        }
        m.cpu_bus().1.write(0x2007, 0xc6);
    });
    let view = sys.nes_debug_view();
    for addr in [0x0d23, 0x2523, 0x2d23] {
        assert_eq!(view.ppu_storage(addr), Some((NesMemory::Ciram, 0x523)));
        assert_eq!(view.peek(NesMemory::PpuBus, usize::from(addr)), Some(0xc6));
    }
    round_trip_and_refuse_corruption(&mut sys, &rom);
}

fn fs306_bank(cart: &mut NesBoard, page: u16) {
    write(cart, 0xb400, u8::try_from(page >> 4).unwrap());
    write(cart, 0xb000, page.to_le_bytes()[0]);
}

#[test]
fn mapper_544_external_select_separates_prg_and_four_nametable_bits() {
    let view = exercise(544, |cart| {
        write(cart, 0x8000, 0x27);
        write(cart, 0xa000, 12);
        write(cart, 0x9ffb, 0xf1);
        write(cart, 0x9800, 2);
        assert_prg_pages(cart, [7, 12, 17, 31]);
        assert_eq!(cart.mirroring(), Mirroring::OneScreenLow);
        let mut ciram = CIRAM;
        ciram[0x3ff] = 0x11;
        ciram[0x7ff] = 0xaa;
        for mask in 0u8..16 {
            for quad in 0..4 {
                write(cart, 0x9c0c + quad, mask >> quad);
            }
            for quad in 0..4 {
                let value = if mask & (1 << quad) == 0 { 0x11 } else { 0xaa };
                assert_eq!(cart.peek_ppu(0x23ff + quad * 1024, &ciram), value);
            }
        }
        write(cart, 0x9c04, 0);
        write(cart, 0x9fff, 0);
        write(cart, 0x9000, 0);
        assert_prg_pages(cart, [7, 12, 17, 31]);
        for addr in [0x6000, 0x7fff] {
            write(cart, addr, 0x5a);
            assert_eq!(cart.peek_cpu(addr, 0), CpuReadResult::Driven(0x5a));
        }
        assert!(cart.nvram_dirty());
    });
    assert_eq!(
        view.nametable_map,
        [0, 1, 1, 0].map(NesNametableSlot::CiramPage)
    );
    assert_eq!(view.prg_ram_bytes, 8192);
}

#[test]
fn mapper_544_pattern_writes_relocate_and_mirror_the_two_ram_pages() {
    let view = exercise(544, |cart| {
        let mut ciram = CIRAM;
        for (page, value) in [(0x28, 0xfe), (0x129, 0xfd)] {
            fs306_bank(cart, page);
            cart.write_ppu(0, value, &mut ciram, 0);
        }
        for (command, first, len) in [
            (0x80, 0x28, 4),
            (0x82, 0x00, 4),
            (0x88, 0x4c, 4),
            (0x8a, 0x64, 4),
            (0xc0, 0x46, 2),
            (0xc2, 0x7c, 2),
            (0xc8, 0x04, 2),
        ] {
            fs306_bank(cart, 0x100 | command);
            cart.write_ppu(0x3ff, 0x91, &mut ciram, 0);
            for bank in first..first + len {
                let value = if bank & 1 == 0 { 0xfe } else { 0xfd };
                for page in [bank, bank + 256] {
                    fs306_bank(cart, page);
                    assert_eq!(cart.peek_ppu(0, &ciram), value);
                }
            }
            fs306_bank(cart, first + len);
            assert_eq!(cart.peek_ppu(0, &ciram), (first + len).to_le_bytes()[0]);
            for disable in [0xca, command | 0x10] {
                fs306_bank(cart, disable);
                cart.write_ppu(0, 0, &mut ciram, 0);
                fs306_bank(cart, first);
                assert_eq!(cart.peek_ppu(0, &ciram), first.to_le_bytes()[0]);
            }
        }
        fs306_bank(cart, 0xc8);
        cart.write_ppu(0, 0, &mut ciram, 0);
        fs306_bank(cart, 0x105);
        assert_eq!(cart.peek_ppu(0, &ciram), 0xfd);
        assert!(!cart.nvram_dirty());
    });
    assert_eq!(view.chr_map.mapped_1k_banks[0], 513);
}

#[test]
fn mapper_158_filters_a12_and_resumes_a_delayed_cpu_mode_irq() {
    let rom = image(158);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        write(cart, 0xc001, 0);
        write(cart, 0xe001, 0);
        for dots in [30, 31] {
            cart.observe_ppu_addr(0, 0);
            for _ in 0..dots {
                cart.tick_ppu_dot();
            }
            cart.observe_ppu_addr(0x1000, 0);
            cart.tick_m2(0);
            assert!(!cart.irq_asserted());
            cart.tick_m2(1);
            assert_eq!(cart.irq_asserted(), dots == 31);
        }
        write(cart, 0xe000, 0);
        write(cart, 0xc001, 1);
        write(cart, 0xe001, 0);
        for cycle in 0..4 {
            cart.tick_m2(cycle);
            assert!(!cart.irq_asserted());
        }
    });
    let irq = sys.nes_debug_view().board_snapshot().irq;
    assert_eq!(irq.tier2_cpu_mode(), Some(true));
    assert_eq!(irq.mmc3_a12_high(), Some(true));
    round_trip_and_refuse_corruption(&mut sys, &rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        let pending = cart.save_state();
        cart.reset_m2_only();
        cart.tick_m2(4);
        assert!(!cart.irq_asserted());
        cart.load_state(&pending).unwrap();
        cart.tick_m2(4);
        assert!(cart.irq_asserted());
        write(cart, 0xe000, 0);
        assert!(!cart.irq_asserted());
    });
}

#[test]
fn cocoma_and_jncota_resume_filtered_mmc3_interrupts() {
    for mapper in [516, 523] {
        let rom = image(mapper);
        let mut sys = boot(&rom);
        tamper(&mut sys, |m| {
            let cart = &mut m.cart;
            write(cart, 0xc000, 1);
            write(cart, 0xc001, 0);
            write(cart, 0xe001, 0);
            // Writes that would disable IRQ on a plain MMC3 miss this chip.
            write(cart, if mapper == 516 { 0xe010 } else { 0xe002 }, 0);
            for low in [2, 3] {
                cart.observe_ppu_addr(0, 0);
                for i in 0..low {
                    cart.tick_m2(i);
                }
                cart.observe_ppu_addr(0x1000, low);
                assert!(!cart.irq_asserted());
            }
            cart.observe_ppu_addr(0, 4);
            cart.tick_m2(4);
            cart.tick_m2(5);
        });
        let irq = sys.nes_debug_view().board_snapshot().irq;
        assert!(irq.irq_enabled());
        assert_eq!(irq.mmc3_a12_low_edges(), Some(2));
        assert_eq!(irq.counter(), Some(1));
        round_trip_and_refuse_corruption(&mut sys, &rom);
        tamper(&mut sys, |m| {
            let cart = &mut m.cart;
            let filtered = cart.save_state();
            cart.reset_m2_only();
            cart.tick_m2(6);
            cart.observe_ppu_addr(0x1000, 7);
            assert!(!cart.irq_asserted());
            cart.load_state(&filtered).unwrap();
            cart.tick_m2(6);
            cart.observe_ppu_addr(0x1000, 7);
            assert!(cart.irq_asserted());
            write(cart, 0xe000, 0);
            assert!(!cart.irq_asserted());
        });
    }
}

#[test]
fn vrc_variants_distinguish_acknowledge_delay_and_prescaler_phase() {
    for (mapper, high, control, ack) in [
        (298, 0xf002, 0xf001, 0xf003),
        (542, 0xf001, 0xf002, 0xf003),
        (544, 0xf400, 0xf800, 0xfc00),
    ] {
        let rom = image(mapper);
        let mut sys = boot(&rom);
        tamper(&mut sys, |m| {
            let cart = &mut m.cart;
            write(cart, 0xf000, 0xfd);
            write(cart, high, 0xff);
            write(cart, control, 2);
            for cycle in 0..340 {
                cart.tick_m2(cycle);
                assert!(!cart.irq_asserted());
            }
            cart.tick_m2(340);
            assert_eq!(cart.irq_asserted(), mapper != 544);
            cart.tick_m2(341);
            assert!(cart.irq_asserted());
            write(cart, ack, 0);
            assert!(!cart.irq_asserted());
            for cycle in 342..682 {
                cart.tick_m2(cycle);
            }
            assert_eq!(cart.irq_asserted(), mapper == 298);
            write(cart, control, 6);
            cart.tick_m2(0);
            cart.tick_m2(1);
            assert!(!cart.irq_asserted());
            if mapper == 544 {
                cart.tick_m2(2);
                assert!(!cart.irq_asserted());
            }
        });
        let irq = sys.nes_debug_view().board_snapshot().irq;
        assert_eq!(irq.vrc4_cycle_mode(), Some(true));
        assert_eq!(
            irq.vrc4_enable_after_ack(),
            (mapper != 298).then_some(false)
        );
        round_trip_and_refuse_corruption(&mut sys, &rom);
        tamper(&mut sys, |m| {
            let cart = &mut m.cart;
            let saved = cart.save_state();
            cart.reset_m2_only();
            cart.tick_m2(3);
            assert!(!cart.irq_asserted());
            if mapper == 544 {
                // The overflow is latched, but the line is still one M2 away.
                for port in [ack, control] {
                    cart.load_state(&saved).unwrap();
                    write(cart, port, 0);
                    cart.tick_m2(3);
                    assert!(!cart.irq_asserted());
                }
            }
            cart.load_state(&saved).unwrap();
            cart.tick_m2(3);
            assert!(cart.irq_asserted());
            write(cart, control, 7);
            write(cart, ack, 0);
            for cycle in 0..4 {
                cart.tick_m2(cycle);
            }
            assert!(cart.irq_asserted());
            write(cart, control, 0);
            assert!(!cart.irq_asserted());
        });
    }
}
