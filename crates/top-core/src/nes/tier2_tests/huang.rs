// SPDX-License-Identifier: MPL-2.0
//! Synthetic bus tests for the single-source specifications in `tier2/huang.rs`.

use alloc::vec::Vec;

use super::{
    CIRAM, CpuReadResult, Image, Mirroring, NesBoard, NesBoardTrait, assert_prg_pages, boot,
    chr_page, clock_a12, digest, event_serial as serial, mmc3_banks,
    round_trip_and_refuse_corruption, tamper, write,
};
use crate::nes::{NesBoardSnapshot, NesNametableSlot, NesPrgBacking, prelude::*};

fn image(mapper: u16, submapper: u8) -> Vec<u8> {
    let (prg_16k, chr_8k) = match (mapper, submapper) {
        (14, _) => (16, 64),
        (116, 1) => (16, 32),
        (116, 2) => (8, 16),
        _ => (8, 64),
    };
    let mut rom = Image {
        mapper,
        submapper,
        prg_16k,
        chr_8k,
        prg_memory: 0,
        chr_ram: 0,
    }
    .bytes();
    // Two bytes per 1 KiB page distinguish both halves of a 512 KiB ROM.
    let start = 16 + usize::from(prg_16k) * 16384;
    for (i, page) in rom[start..].chunks_exact_mut(1024).enumerate() {
        page[1] = u8::from(i >= 256);
    }
    rom
}

fn patterns(cart: &NesBoard, pages: [u16; 8]) {
    for (slot, page) in (0..8).zip(pages) {
        let addr = slot * 1024;
        assert_eq!(chr_page(cart, addr), Some(page));
        let pair = [addr, addr + 1].map(|a| cart.peek_ppu(a, &CIRAM));
        assert_eq!(u16::from_le_bytes(pair), page, "slot {slot}");
    }
}

fn exercise(mapper: u16, sub: u8, run: impl FnOnce(&mut NesBoard)) -> NesBoardSnapshot {
    let rom = image(mapper, sub);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        assert_eq!(cart.peek_cpu(0x7000, 0), CpuReadResult::OpenBus);
        assert_eq!(cart.prg_rom_offset(0x7fff), None);
        let cold = cart.save_state();
        run(cart);
        let active = cart.save_state();
        cart.load_state(&cold).unwrap();
        cart.load_state(&active).unwrap();
        assert_eq!(cart.save_state(), active);
    });
    let hash = digest(&mut sys);
    let view = sys.nes_debug_view().board_snapshot();
    assert_eq!(digest(&mut sys), hash);
    assert_eq!(view.mapper, mapper);
    assert_ne!(view.kind.name(), "Tier-2");
    assert_eq!((view.prg_ram_bytes, view.chr_ram_bytes), (0, 0));
    assert!(!view.battery);
    round_trip_and_refuse_corruption(&mut sys, &rom);
    view
}

#[test]
fn sl1632_exact_supervisor_and_three_pattern_regions_follow_inversion() {
    let view = exercise(14, 0, |cart| {
        patterns(cart, [255; 8]);
        write(cart, 0x8000, 0xe7);
        write(cart, 0xa000, 0xe9);
        write(cart, 0x9000, 0);
        write(cart, 0x8001, 0);
        write(cart, 0xa130, 2);
        write(cart, 0x9001, 1);
        assert_prg_pages(cart, [7, 9, 30, 31]);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        write(cart, 0xa131, 0x20);
        patterns(cart, [255, 255, 255, 255, 511, 511, 255, 255]);
        write(cart, 0xa131, 0x8a);
        mmc3_banks(cart, [2, 4, 6, 8, 10, 12, 3, 5]);
        patterns(cart, [258, 259, 260, 261, 6, 8, 266, 268]);
        write(cart, 0xa000, 1);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        write(cart, 0x8000, 0xc0);
        assert_prg_pages(cart, [30, 5, 3, 31]);
        patterns(cart, [262, 264, 266, 268, 2, 3, 260, 261]);
        write(cart, 0xa131, 0);
        assert_prg_pages(cart, [7, 9, 30, 31]);
        write(cart, 0x9000, 1);
        write(cart, 0xa131, 2);
        cart.reset_m2_only();
        assert_prg_pages(cart, [30, 5, 3, 31]);
        patterns(cart, [6, 8, 10, 12, 2, 3, 4, 5]);
    });
    assert_eq!(view.mirroring, Mirroring::Horizontal);
    assert_eq!(
        view.prg_windows.map(|w| w.fixed),
        [false, true, false, false, true]
    );
}

#[test]
fn somari_switches_independent_banks_mirroring_and_microwire() {
    let view = exercise(116, 0, |cart| {
        mmc3_banks(cart, [2, 4, 6, 7, 8, 9, 3, 5]);
        write(cart, 0xa000, 1);
        write(cart, 0x5eff, 0);
        assert_prg_pages(cart, [3, 5, 14, 15]);
        write(cart, 0x5fff, 4);
        patterns(cart, [511; 8]);
        write(cart, 0x8fff, 0xf1);
        write(cart, 0xafff, 0xf2);
        write(cart, 0x9fff, 0);
        for slot in 0..8u16 {
            let addr = 0xbffc + (slot / 2) * 4096 + (slot % 2) * 2;
            write(cart, addr + 1, 0xf2);
            write(cart, addr, 0xf0 | slot.to_le_bytes()[0]);
        }
        patterns(cart, [288, 289, 290, 291, 292, 293, 294, 295]);
        write(cart, 0x6fff, 0x87);
        assert_eq!(cart.peek_cpu(0x6000, 0).resolve(0x5a), 0x5b);
        assert_eq!(cart.peek_cpu(0x7000, 0), CpuReadResult::OpenBus);
        write(cart, 0x4100, 5);
        assert_eq!(cart.peek_cpu(0x6fff, 0), CpuReadResult::OpenBus);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        assert_prg_pages(cart, [3, 5, 14, 15]);
        patterns(cart, [258, 259, 260, 261, 262, 263, 264, 265]);
        write(cart, 0x4100, 0);
        cart.reset_m2_only();
        assert_prg_pages(cart, [1, 2, 14, 15]);
        patterns(cart, [32, 33, 34, 35, 36, 37, 38, 39]);
    });
    assert_eq!(view.mirroring, Mirroring::Vertical);
    assert_eq!(
        view.prg_windows[0].backing,
        NesPrgBacking::Microwire { latch: 1 }
    );
    assert!(!view.irq.is_present());
}

#[test]
fn somari_serial_modes_select_prg_pairs_chr_halves_and_ciram() {
    let view = exercise(116, 0, |cart| {
        write(cart, 0x4100, 7);
        serial(cart, 0xe000, 5);
        assert_prg_pages(cart, [10, 11, 14, 15]);
        serial(cart, 0xa000, 7);
        serial(cart, 0xc000, 0x1f);
        patterns(cart, [280, 281, 282, 283, 284, 285, 286, 287]);
        for (bits, mirror) in [
            (0, Mirroring::OneScreenLow),
            (1, Mirroring::OneScreenHigh),
            (2, Mirroring::Vertical),
            (3, Mirroring::Horizontal),
        ] {
            serial(cart, 0x8000, 0x10 | bits);
            assert_eq!(cart.mirroring(), mirror);
            assert_prg_pages(cart, [8, 9, 10, 11]);
        }
        patterns(cart, [284, 285, 286, 287, 380, 381, 382, 383]);
        serial(cart, 0x8000, 0x19);
        assert_prg_pages(cart, [0, 1, 10, 11]);
        write(cart, 0x4100, 1);
        write(cart, 0x4100, 2);
        assert_prg_pages(cart, [10, 11, 14, 15]);
        patterns(cart, [28, 29, 30, 31, 124, 125, 126, 127]);
    });
    assert_eq!(view.nametable_map, [NesNametableSlot::CiramPage(1); 4]);
    assert_eq!(
        view.prg_windows.map(|w| w.fixed),
        [false, false, false, true, true]
    );
}

fn bit(cart: &mut NesBoard, addr: u16, value: u8) {
    write(cart, addr, value);
    cart.tick_m2(0);
    cart.tick_m2(1);
}

#[test]
fn somari_w_clears_and_p_retains_an_incomplete_serial_load() {
    for sub in [0, 1] {
        exercise(116, sub, |cart| {
            write(cart, 0x4100, 2);
            bit(cart, 0x8000, 1);
            bit(cart, 0xa000, 0);
            write(cart, 0x4100, 0);
            write(cart, 0x4100, 3);
            bit(cart, 0xc000, 1);
            bit(cart, 0xc000, 0);
            bit(cart, 0xe000, 0);
            if sub == 0 {
                assert_prg_pages(cart, [0, 1, 14, 15]);
                bit(cart, 0xe000, 0);
                bit(cart, 0xe000, 0);
                assert_prg_pages(cart, [2, 3, 14, 15]);
            } else {
                assert_prg_pages(cart, [10, 11, 30, 31]);
            }
        });
    }
}

#[test]
fn huang2_counts_eight_kib_units_and_filters_adjacent_data_but_not_reset() {
    exercise(116, 2, |cart| {
        write(cart, 0x4100, 2);
        serial(cart, 0xe000, 6);
        assert_prg_pages(cart, [6, 7, 14, 15]);
        serial(cart, 0x8000, 8);
        assert_prg_pages(cart, [0, 1, 6, 7]);
        write(cart, 0x8000, 1);
        cart.tick_m2(0);
        bit(cart, 0x8000, 0x80);
        assert_prg_pages(cart, [6, 7, 14, 15]);
        write(cart, 0xe000, 0);
        cart.tick_m2(0);
        bit(cart, 0xe000, 1);
        for value in [0, 1, 0, 0] {
            bit(cart, 0xe000, value);
        }
        assert_prg_pages(cart, [4, 5, 14, 15]);
        serial(cart, 0xe000, 0x1f);
        assert_prg_pages(cart, [14, 15, 14, 15]);
        write(cart, 0x4100, 0);
        patterns(cart, [127; 8]);
        write(cart, 0x4100, 3);
        assert_prg_pages(cart, [14, 15, 14, 15]);
    });
}

#[test]
fn somari_serial_holdoff_and_partial_shift_survive_both_state_formats() {
    let rom = image(116, 1);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        write(&mut m.cart, 0x4100, 2);
        bit(&mut m.cart, 0x8000, 1);
        write(&mut m.cart, 0x8000, 1);
        m.cart.tick_m2(0);
    });
    round_trip_and_refuse_corruption(&mut sys, &rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        let saved = cart.save_state();
        cart.reset_m2_only();
        cart.load_state(&saved).unwrap();
        bit(cart, 0xe000, 1);
        for value in [0, 1, 0] {
            bit(cart, 0xe000, value);
        }
        assert_prg_pages(cart, [22, 23, 30, 31]);
    });
}

#[test]
fn huang_disconnects_and_freezes_the_mmc3_request_until_reselected() {
    for (mapper, sub, port, on) in [
        (14, 0, 0xa131, 2),
        (116, 0, 0x4100, 1),
        (116, 1, 0x4100, 1),
        (116, 2, 0x4100, 1),
    ] {
        let view = exercise(mapper, sub, |cart| {
            write(cart, port, on);
            write(cart, 0xc000, 1);
            write(cart, 0xc001, 0);
            write(cart, 0xe001, 0);
            clock_a12(cart);
            assert!(!cart.irq_asserted());
            write(cart, port, 0);
            clock_a12(cart);
            write(cart, port, on);
            assert!(!cart.irq_asserted());
            clock_a12(cart);
            assert!(cart.irq_asserted());
            write(cart, port, 0);
            assert!(!cart.irq_asserted());
            let suspended = cart.save_state();
            write(cart, port, on);
            assert!(cart.irq_asserted());
            write(cart, 0xe000, 0);
            assert!(!cart.irq_asserted());
            cart.load_state(&suspended).unwrap();
            cart.reset_m2_only();
            write(cart, port, on);
            assert!(!cart.irq_asserted());
            cart.load_state(&suspended).unwrap();
        });
        assert!(!view.irq.is_present());
    }
}

#[test]
fn bmw8544_cpu_reads_capture_zero_page_writes_and_peeks_leave_them_pending() {
    let rom = image(292, 0);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        mmc3_banks(&mut m.cart, [6, 10, 4, 9, 12, 17, 7, 9]);
        let (_, mut bus) = m.cpu_bus();
        bus.write(0xa001, 0x80);
        bus.write(0x6000, 0xc0);
        bus.write(0x0003, 0x81);
        // A subsequent read changes the open bus but leaves the sample intact.
        assert_eq!(bus.read(0x8001, false), 7);
        assert_eq!(m.peek_cpu(0x6000), 7);
        patterns(&m.cart, [6, 7, 10, 11, 0, 1, 2, 3]);
    });
    round_trip_and_refuse_corruption(&mut sys, &rom);
    tamper(&mut sys, |m| {
        let (_, mut bus) = m.cpu_bus();
        assert_eq!(bus.read(0x7fff, false), 7);
        bus.write(0x7fff, 0xe0);
        bus.write(0x1fff, 0xc5);
        assert_eq!(bus.read(0x6000, false), 0xc5);
        patterns(&m.cart, [260, 261, 266, 267, 20, 21, 22, 23]);
        write(&mut m.cart, 0x8000, 0xc0);
        assert_prg_pages(&m.cart, [14, 9, 7, 15]);
        patterns(&m.cart, [262, 267, 268, 273, 20, 21, 22, 23]);
        write(&mut m.cart, 0xa000, 0);
        m.cart.reset_m2_only();
        assert_eq!(m.cart.mirroring(), Mirroring::Vertical);
        patterns(&m.cart, [262, 267, 268, 273, 20, 21, 22, 23]);
    });
    round_trip_and_refuse_corruption(&mut sys, &rom);
}

#[test]
fn bmw8544_ram_enable_qualifies_transfers_and_protect_locks_only_the_index() {
    let view = exercise(292, 0, |cart| {
        write(cart, 0x6000, 0xe0);
        write(cart, 0x5000, 0xff);
        assert_eq!(cart.read_cpu(0x6000, 0, 0), CpuReadResult::OpenBus);
        patterns(cart, [0, 1, 0, 1, 0, 1, 2, 3]);
        write(cart, 0xa001, 0xc0);
        write(cart, 0x7000, 0xe0);
        write(cart, 0x5000, 0xff);
        assert_eq!(cart.read_cpu(0x5fff, 0, 0), CpuReadResult::OpenBus);
        patterns(cart, [0, 1, 0, 1, 0, 1, 2, 3]);
        assert_eq!(cart.read_cpu(0x7000, 0, 0), CpuReadResult::OpenBus);
        patterns(cart, [510, 511, 0, 1, 0, 1, 2, 3]);
        write(cart, 0xa001, 0x80);
        write(cart, 0x6000, 0xe0);
        write(cart, 0x8001, 0xff);
        assert_eq!(cart.read_cpu(0x7fff, 0, 0), CpuReadResult::OpenBus);
        patterns(cart, [256, 257, 256, 257, 252, 253, 254, 255]);
        write(cart, 0xa001, 0);
        assert_eq!(cart.read_cpu(0x6000, 0, 0), CpuReadResult::OpenBus);
        patterns(cart, [256, 257, 256, 257, 252, 253, 254, 255]);
    });
    assert_eq!(view.prg_windows[0].backing, NesPrgBacking::OpenBus);
}

#[test]
fn bmw8544_filtered_a12_and_reload_resume_with_two_low_edges() {
    let view = exercise(292, 0, |cart| {
        write(cart, 0xc000, 1);
        write(cart, 0xc001, 0);
        write(cart, 0xe001, 0);
        clock_a12(cart);
        cart.observe_ppu_addr(0, 0);
        cart.tick_m2(1);
        cart.tick_m2(2);
        let short = cart.save_state();
        cart.observe_ppu_addr(0x1000, 2);
        assert!(!cart.irq_asserted());
        cart.load_state(&short).unwrap();
        cart.tick_m2(3);
        cart.observe_ppu_addr(0x1000, 3);
        assert!(cart.irq_asserted());
        write(cart, 0xe000, 0);
        assert!(!cart.irq_asserted());
        cart.load_state(&short).unwrap();
    });
    assert_eq!(view.irq.mmc3_a12_low_edges(), Some(2));
    assert_eq!(view.irq.counter(), Some(1));
}

#[test]
fn ej006_uses_three_decode_bits_and_has_no_jy_outer_bank() {
    let view = exercise(91, 1, |cart| {
        for (reg, bank) in (0x6ff8..=0x6ffb).zip([255, 2, 128, 9]) {
            write(cart, reg, bank);
        }
        write(cart, 0x7ff8, 0xf3);
        write(cart, 0x7ff9, 0xf5);
        write(cart, 0x7004, 0);
        write(cart, 0x7005, 0);
        write(cart, 0x6005, 0);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        write(cart, 0x6ffc, 1);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        write(cart, 0x9fff, 7);
        write(cart, 0x6006, 0);
        write(cart, 0x6007, 0);
        cart.reset_m2_only();
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
        patterns(cart, [510, 511, 4, 5, 256, 257, 18, 19]);
        assert_prg_pages(cart, [3, 5, 14, 15]);
    });
    assert_eq!(view.kind.name(), "EJ-006-1");
    assert_eq!(
        view.nametable_map,
        [0, 0, 1, 1].map(NesNametableSlot::CiramPage)
    );
}

#[test]
fn ej006_countdown_uses_five_per_four_m2_and_ignores_a12() {
    let view = exercise(91, 1, |cart| {
        write(cart, 0x6ffe, 1);
        write(cart, 0x6fff, 1);
        write(cart, 0x7003, 0);
        for i in 0..208 {
            cart.tick_m2(i);
        }
        assert!(!cart.irq_asserted());
        write(cart, 0x7fff, 0);
        for _ in 0..64 {
            cart.observe_ppu_addr(0, 0);
            cart.observe_ppu_addr(0x1000, 0);
        }
        assert!(!cart.irq_asserted());
        for i in 1..208 {
            cart.tick_m2(i);
            assert!(!cart.irq_asserted());
        }
        let phase = cart.save_state();
        cart.tick_m2(208);
        assert!(cart.irq_asserted());
        write(cart, 0x7002, 0);
        assert!(cart.irq_asserted());
        write(cart, 0x7ffe, 0);
        assert!(!cart.irq_asserted());
        cart.load_state(&phase).unwrap();
        cart.tick_m2(208);
        assert!(cart.irq_asserted());
        cart.reset_m2_only();
        assert!(!cart.irq_asserted());
        cart.load_state(&phase).unwrap();
    });
    assert_eq!(view.irq.counter(), Some(2));
    assert_eq!(view.irq.reload_value(), Some(257));
    assert!(view.irq.irq_enabled());
}

#[test]
fn ej006_restart_resets_phase_and_new_latch_waits_for_start() {
    exercise(91, 1, |cart| {
        write(cart, 0x6006, 10);
        write(cart, 0x7007, 0);
        for i in 0..3 {
            cart.tick_m2(i);
        }
        write(cart, 0x7007, 0);
        write(cart, 0x6006, 0);
        for i in 1..8 {
            cart.tick_m2(i);
            assert!(!cart.irq_asserted());
        }
        cart.tick_m2(8);
        assert!(cart.irq_asserted());
        write(cart, 0x7007, 0);
        for i in 1..4 {
            cart.tick_m2(i);
            assert!(!cart.irq_asserted());
        }
        cart.tick_m2(4);
        assert!(cart.irq_asserted());
    });
}
