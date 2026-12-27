// SPDX-License-Identifier: MPL-2.0
//! Synthetic witnesses for the six register maps in `tier2/mmc3_variants.rs`.

use alloc::{vec, vec::Vec};
use top_time::NesTimingProfile;

use super::{
    CIRAM, CpuReadResult, Image, Mirroring, NesBoard, NesBoardTrait, assert_prg_pages, boot,
    digest, mmc3_banks, prg_ram_range, round_trip_and_refuse_corruption, tamper, write,
};
use crate::nes::{NesBoardSnapshot, NesMemory, NesNametableSlot, prelude::*};

fn image(mapper: u16) -> Vec<u8> {
    let (prg_16k, chr_8k, prg_memory, chr_ram) = match mapper {
        123 => (16, 32, 0, 0),
        263 => (8, 32, 0, 0),
        198 => (40, 0, 0x76, 7),
        219 => (32, 64, 0, 0),
        262 => (32, 64, 0, 7),
        512 => (16, 16, 0x70, 7),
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
    if mapper == 262 {
        rom[6] |= 8;
    }
    // Distinguish the two halves of a 512 KiB pattern ROM at offset 1.
    if chr_8k == 64 {
        for bank in rom[16 + 768 * 1024..].chunks_exact_mut(1024) {
            bank[1] = 0xfe;
        }
    }
    rom
}

fn exercise(mapper: u16, run: impl FnOnce(&mut NesBoard)) -> NesBoardSnapshot {
    let rom = image(mapper);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        assert_eq!(cart.prg_rom_offset(0x7fff), None);
        let cold = cart.save_state();
        run(cart);
        let active = cart.save_state();
        cart.reset_m2_only();
        assert_eq!(cart.save_state(), active);
        cart.load_state(&cold).unwrap();
        cart.load_state(&active).unwrap();
        assert_eq!(cart.save_state(), active);
    });
    let before = digest(&mut sys);
    let view = sys.nes_debug_view().board_snapshot();
    assert_eq!(digest(&mut sys), before);
    assert_eq!(view.mapper, mapper);
    assert_ne!(view.kind.name(), "Tier-2");
    assert_eq!(view.battery, matches!(mapper, 198 | 512));
    round_trip_and_refuse_corruption(&mut sys, &rom);
    view
}

#[test]
fn mapper_123_scrambles_indices_and_overrides_both_prg_halves() {
    let view = exercise(123, |cart| {
        for (index, bank) in (0..8).zip([2, 9, 6, 11, 13, 14, 8, 10]) {
            write(cart, 0x9ffe, index);
            write(cart, 0x9fff, bank);
        }
        for (slot, page) in (0..8).zip([2, 3, 6, 7, 8, 9, 10, 11]) {
            assert_eq!(cart.peek_ppu(slot * 1024, &CIRAM), page);
        }
        write(cart, 0x57ff, 0x77);
        assert_prg_pages(cart, [13, 14, 30, 31]);
        for (bits, low) in [(1, 2), (4, 8), (0x10, 4), (0x20, 16)] {
            write(cart, 0x5800, 0xc8 | bits);
            assert_prg_pages(cart, [low, low + 1, low, low + 1]);
        }
        write(cart, 0x5fff, 0x77);
        assert_prg_pages(cart, [28, 29, 30, 31]);
        write(cart, 0x8000, 0xc4);
        write(cart, 0x8001, 5);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 8);
        assert_prg_pages(cart, [28, 29, 30, 31]);
        write(cart, 0x5801, 0);
        assert_prg_pages(cart, [30, 14, 5, 31]);
        write(cart, 0x5801, 0x51);
        assert_prg_pages(cart, [6, 7, 6, 7]);
    });
    assert!(view.prg_windows[1..].iter().all(|w| !w.fixed));
}

#[test]
fn mapper_198_chip_select_wraps_locally_and_separates_the_two_ram_chips() {
    let view = exercise(198, |cart| {
        assert_prg_pages(cart, [0, 0, 78, 79]);
        mmc3_banks(cart, [8, 8, 8, 8, 8, 8, 63, 64]);
        assert_prg_pages(cart, [63, 64, 78, 79]);
        write(cart, 0x8000, 0x46);
        write(cart, 0x8001, 0xff);
        assert_prg_pages(cart, [78, 64, 79, 79]);
        write(cart, 0x8001, 0x54);
        write(cart, 0x8000, 0x47);
        write(cart, 0x8001, 0x82);
        assert_prg_pages(cart, [78, 2, 68, 79]);
        let mut ciram = CIRAM;
        cart.write_ppu(0, 0xb7, &mut ciram, 0);
        cart.write_ppu(0x1000, 0x7b, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0, &ciram), 0xb7);
        assert_eq!(cart.peek_ppu(0x1000, &ciram), 0x7b);
        assert_eq!(prg_ram_range(cart), None);
        assert_eq!(cart.peek_cpu(0x4fff, 0), CpuReadResult::OpenBus);
        write(cart, 0x5000, 0x32);
        write(cart, 0x5fff, 0x64);
        assert!(!cart.nvram_dirty());
        write(cart, 0x6000, 0x85);
        write(cart, 0x7fff, 0x41);
        assert!(cart.nvram_dirty());
        assert_eq!(cart.peek_cpu(0x5000, 0), CpuReadResult::Driven(0x32));
        assert_eq!(cart.peek_cpu(0x5fff, 0), CpuReadResult::Driven(0x64));
        let save = cart.prg_ram_block().unwrap().bytes();
        assert_eq!(save.len(), 8192);
        assert_eq!((save[0], save[8191]), (0x85, 0x41));
    });
    assert_eq!(view.prg_ram_bytes, 12288);
    assert_eq!(view.chr_map.bank_size_bytes, 8192);
    assert_eq!(
        view.prg_windows.map(|w| w.fixed),
        [false, true, false, false, true]
    );
}

#[test]
fn mapper_219_switches_outer_blocks_and_programs_all_extended_windows() {
    let view = exercise(219, |cart| {
        assert_prg_pages(cart, [48, 48, 62, 63]);
        mmc3_banks(cart, [2, 6, 8, 9, 10, 11, 0x31, 0x22]);
        assert_prg_pages(cart, [49, 50, 62, 63]);
        assert_eq!(cart.peek_ppu(1, &CIRAM), 0xfe);
        write(cart, 0x5003, 0);
        assert_prg_pages(cart, [17, 18, 30, 31]);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 130);
        write(cart, 0x7ffe, 0);
        assert_prg_pages(cart, [1, 2, 14, 15]);
        write(cart, 0x9ffe, 0xe6);
        for (index, data) in [(0x26, 4), (0x25, 8), (0x24, 16), (0x23, 32)] {
            write(cart, 0x8000, index);
            write(cart, 0x8003, data | 0xc3);
        }
        assert_prg_pages(cart, [8, 4, 2, 1]);
        write(cart, 0x8000, 8);
        write(cart, 0x8001, 0xfc);
        for index in [9, 11, 13, 15, 17, 23, 25, 31] {
            write(cart, 0x8000, index);
            write(cart, 0x8001, 0x25);
        }
        for (slot, page) in (0..8).zip([82, 83, 82, 83, 82, 82, 82, 82]) {
            assert_eq!(cart.peek_ppu(slot * 1024, &CIRAM), page);
        }
        write(cart, 0x8002, 0xc6);
        assert_prg_pages(cart, [14, 2, 1, 15]);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 8);
        write(cart, 0x5002, 1);
        write(cart, 0x5003, 0x20);
        write(cart, 0x8002, 0x26);
        assert_prg_pages(cart, [56, 52, 50, 49]);
    });
    assert!(view.prg_windows[1..].iter().all(|w| !w.fixed));
    assert_eq!(
        view.chr_map.mapped_1k_banks,
        [466, 467, 466, 467, 466, 466, 466, 466]
    );
}

#[test]
fn mapper_262_chr_high_bits_follow_ppu_regions_across_inversion() {
    let view = exercise(262, |cart| {
        mmc3_banks(cart, [8, 10, 12, 13, 14, 15, 3, 5]);
        assert_prg_pages(cart, [3, 5, 62, 63]);
        let jumper = CpuReadResult::Partial {
            value: 0,
            mask: 0x80,
        };
        for port in [0x4100, 0x7fff] {
            assert_eq!(cart.peek_cpu(port, 0xff), jumper);
            assert_eq!(cart.read_cpu(port, 0xff, 0).resolve(0xff), 0x7f);
        }
        assert_eq!(cart.peek_cpu(0x4200, 0), CpuReadResult::OpenBus);
        for inverse in [0, 0x80] {
            write(cart, 0x8000, inverse);
            for (region, mask) in (0..4).zip([8, 4, 1, 2]) {
                write(cart, 0x7fff, mask);
                write(cart, 0x4200, 0x40);
                for slot in 0..8 {
                    let page = 8 + (slot ^ u16::from(inverse >> 5));
                    let expected = if slot / 2 == region { 0xfe } else { page };
                    assert_eq!(u16::from(cart.peek_ppu(slot * 1024 + 1, &CIRAM)), expected);
                }
            }
        }
        let mut ciram = CIRAM;
        write(cart, 0x4100, 0xff);
        cart.write_ppu(0, 0xb3, &mut ciram, 0);
        write(cart, 0x4100, 0);
        cart.write_ppu(0, 0x17, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 12);
        write(cart, 0x4100, 0x40);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 0xb3);
        write(cart, 0xa000, 1);
        assert_eq!(cart.mirroring(), Mirroring::FourScreen);
    });
    assert_eq!(
        view.nametable_map,
        [0, 1, 2, 3].map(NesNametableSlot::CiramPage)
    );
    assert_eq!(
        view.chr_map.mapped_1k_banks,
        [516, 517, 518, 519, 512, 513, 514, 515]
    );
}

#[test]
fn mapper_263_uses_a12_for_the_port_and_permuted_data_for_every_register() {
    let view = exercise(263, |cart| {
        write(cart, 0x8fff, 0x20); // R2, despite A0 being high.
        for (input, pin) in (0..8).zip([2, 0, 5, 3, 4, 1, 6, 7]) {
            write(cart, 0x9000, 1 << input);
            assert_eq!(cart.peek_ppu(0x1000, &CIRAM), 1 << pin);
        }
        write(cart, 0x8001, 0x21);
        write(cart, 0x9fff, 0x03);
        write(cart, 0x8000, 0x63);
        write(cart, 0x9000, 0x24);
        assert_prg_pages(cart, [14, 2, 5, 15]);
        write(cart, 0xafff, 1);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        write(cart, 0xa001, 2);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
    });
    assert_eq!(
        view.prg_windows.map(|w| w.fixed),
        [false, true, false, false, true]
    );
}

#[test]
fn mapper_512_keeps_work_ram_and_six_nametables_independent_of_patterns() {
    let view = exercise(512, |cart| {
        let mut ciram = CIRAM;
        mmc3_banks(cart, [4, 6, 1, 2, 3, 0, 12, 9]);
        assert_prg_pages(cart, [12, 9, 30, 31]);
        for (addr, value) in [(0x2000, 0x11), (0x2800, 0x22)] {
            cart.write_ppu(addr, value, &mut ciram, 0);
        }
        write(cart, 0x4100, 1);
        write(cart, 0x4200, 0);
        assert_eq!(cart.mirroring(), Mirroring::FourScreen);
        for (addr, value) in (0x2000..0x3000).step_by(1024).zip(0x31..) {
            cart.write_ppu(addr, value, &mut ciram, 0);
        }
        write(cart, 0xa000, 0);
        assert_eq!(cart.mirroring(), Mirroring::FourScreen);
        assert_eq!(cart.peek_ppu(0, &ciram), 4);
        for mode in [2, 3] {
            write(cart, 0x7fff, mode);
            assert_eq!(cart.mirroring(), Mirroring::Vertical);
            assert_eq!(cart.peek_ppu(0x2800, &ciram), 0x11);
            assert_eq!(cart.peek_ppu(0x2c00, &ciram), 0x22);
            cart.write_ppu(0, 0xb2, &mut ciram, 0);
            assert_eq!(cart.peek_ppu(0, &ciram), 0xb2);
        }
        assert_eq!(cart.peek_cpu(0x7fff, 0), CpuReadResult::Driven(3));
        write(cart, 0x4100, 1);
        for (addr, value) in (0x3000..0x3f00).step_by(1024).zip(0x31..) {
            assert_eq!(cart.peek_ppu(addr, &ciram), value);
        }
        write(cart, 0xa001, 0x40);
        write(cart, 0x6000, 0xcc);
        write(cart, 0x7eff, 0x57);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0xcc));
        assert_eq!(cart.peek_cpu(0x7eff, 0), CpuReadResult::Driven(0x57));
        assert!(cart.nvram_dirty());
    });
    assert_eq!(
        view.nametable_map,
        [0, 1, 2, 3].map(NesNametableSlot::CiramPage)
    );
}

#[test]
fn sachen_nametable_writes_through_ppudata_reach_all_four_pages() {
    for mapper in [262, 512] {
        let mut sys = boot(&image(mapper));
        tamper(&mut sys, |m| {
            m.ppu.state.flags = 0;
            if mapper == 512 {
                write(&mut m.cart, 0x4100, 1);
            }
            for (addr, value) in (0x2000u16..0x3000).step_by(1024).zip(0x91..) {
                for byte in addr.to_be_bytes() {
                    m.cpu_bus().1.write(0x2006, byte);
                }
                for _ in 0..3 {
                    let _ = m.ppu.tick_dot_on_bus(
                        NesTimingProfile::Ntsc,
                        &mut m.cart,
                        m.board.m2_cycle,
                    );
                }
                m.cpu_bus().1.write(0x2007, value);
            }
        });
        let view = sys.nes_debug_view();
        for (addr, value) in (0x2000u16..0x3000).step_by(1024).zip(0x91..) {
            assert_eq!(
                view.peek(NesMemory::PpuBus, usize::from(addr + 0x1000)),
                Some(value)
            );
            let (space, offset) = view.ppu_storage(addr).unwrap();
            assert_eq!(view.peek(space, offset), Some(value));
            if mapper == 512 {
                assert_eq!(
                    (space, offset),
                    (NesMemory::BoardRam, usize::from(addr & 0xfff))
                );
            }
        }
        if mapper == 512 {
            assert_eq!(view.memory_len(NesMemory::BoardRam), 4096);
            assert!(view.storage(NesMemory::Ciram).iter().all(|&b| b == 0));
            tamper(&mut sys, |m| {
                crate::nes::debug::edit_byte(m, NesMemory::BoardRam, 0xbff, 0x49);
                assert_eq!(m.peek_ppu(0x2bff), 0x49);
                write(&mut m.cart, 0x4100, 0);
                assert_eq!(m.peek_ppu(0x2bff), 0);
            });
        }
    }
}

fn a12_rise(cart: &mut NesBoard, low_edges: u64) {
    cart.observe_ppu_addr(0, 0);
    for edge in 0..low_edges {
        cart.tick_m2(edge);
    }
    cart.observe_ppu_addr(0x1000, low_edges);
}

#[test]
fn mmc3_variants_resume_filtered_irq_and_extra_ram_in_both_state_formats() {
    for mapper in [123, 198, 219, 262, 263, 512] {
        let rom = image(mapper);
        let mut sys = boot(&rom);
        let (one, reload, enable) = if mapper == 263 {
            (2, 0xd000, 0xf000)
        } else {
            (1, 0xc001, 0xe001)
        };
        tamper(&mut sys, |m| {
            let cart = &mut m.cart;
            if mapper == 512 {
                write(cart, 0x4100, 1);
                let mut ciram = CIRAM;
                cart.write_ppu(0x2fff, 0xb9, &mut ciram, 0);
                write(cart, 0x4100, 0);
            } else if mapper == 198 {
                write(cart, 0x5fff, 0x7c);
            }
            if mapper != 262 {
                write(cart, 0xa000, 0);
                assert_eq!(cart.mirroring(), Mirroring::Vertical);
                write(cart, 0xa000, one);
                assert_eq!(cart.mirroring(), Mirroring::Horizontal);
            }
            write(cart, 0xc000, one);
            write(cart, reload, 0);
            write(cart, enable, 0);
            a12_rise(cart, 2);
            a12_rise(cart, 3);
            assert!(!cart.irq_asserted());
            cart.observe_ppu_addr(0, 4);
            cart.tick_m2(4);
            cart.tick_m2(5);
        });
        let irq = sys.nes_debug_view().board_snapshot().irq;
        assert_eq!(irq.counter(), Some(1));
        assert_eq!(irq.mmc3_a12_low_edges(), Some(2));
        assert!(irq.irq_enabled());
        let expected = digest(&mut sys);
        let mut tools = sys.nes_file_tools().unwrap();
        let mut file = vec![0; tools.size_bound()];
        let len = sys.nes_save_file(&mut file, &mut tools).unwrap();
        let mut positional = vec![0; sys.nes_positional_len()];
        let mut scratch = sys.state_scratch();
        sys.nes_encode(&mut positional, &mut scratch).unwrap();
        for portable in [true, false] {
            let mut restored = boot(&rom);
            if portable {
                restored.nes_load_file(&file[..len], &mut tools).unwrap();
            } else {
                restored.nes_decode(&positional, &mut scratch).unwrap();
            }
            assert_eq!(digest(&mut restored), expected);
            tamper(&mut restored, |m| {
                let cart = &mut m.cart;
                cart.tick_m2(6);
                cart.observe_ppu_addr(0x1000, 7);
                assert!(cart.irq_asserted());
                write(cart, 0xe000, 0);
                assert!(!cart.irq_asserted());
                if mapper == 512 {
                    write(cart, 0x4100, 1);
                    assert_eq!(cart.peek_ppu(0x2fff, &CIRAM), 0xb9);
                } else if mapper == 198 {
                    assert_eq!(cart.peek_cpu(0x5fff, 0), CpuReadResult::Driven(0x7c));
                }
            });
        }
    }
}
