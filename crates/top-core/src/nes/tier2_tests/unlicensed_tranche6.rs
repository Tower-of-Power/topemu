// SPDX-License-Identifier: MPL-2.0
//! Synthetic bus tests for unlicensed Tranche 6 boards:
//! `4.5` and `249` (T9552), `164.0` (PEC-9588/cy2000-3), `558.0` (YC-03-09),
//! `168.0` (`RacerMate` Challenge II), `178.1` (Waixing IR sensor), `178.2` (LPC speech),
//! `328` (RT-01), `208.0/1` (Gouder SF IV / JJ-01), and `513.0` (Sachen SA-9602B).

use alloc::vec::Vec;

use super::{
    CIRAM, CpuReadResult, Image, Mirroring, NesBoard, NesBoardTrait, assert_prg_pages, boot,
    chr_page, clock_a12, digest, round_trip_and_refuse_corruption, tamper, write,
};
use crate::nes::{NesBoardSnapshot, prelude::*};

fn nes2(
    mapper: u16,
    submapper: u8,
    prg_16k: u8,
    chr_8k: u8,
    prg_memory: u8,
    chr_ram: u8,
    vertical: bool,
) -> Vec<u8> {
    let mut rom = Image {
        mapper,
        submapper,
        prg_16k,
        chr_8k,
        prg_memory,
        chr_ram,
    }
    .bytes();
    if vertical {
        rom[6] |= 1;
    }
    if chr_ram & 0xf0 != 0 {
        rom[6] |= 2;
    }
    rom
}

fn exercise(
    rom: &[u8],
    expect_prg_battery: bool,
    run: impl FnOnce(&mut NesBoard),
) -> NesBoardSnapshot {
    let mut sys = boot(rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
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
    assert_ne!(view.kind.name(), "Tier-2");
    assert_eq!(view.battery, expect_prg_battery);
    round_trip_and_refuse_corruption(&mut sys, rom);
    view
}

/// Drive a single 93C66 clock pulse on mapper 164 (`$5200`: `S=0x10, C=0x04, D=0x01`)
/// or mapper 558 (`$5200` with `$5300.0=1`: `S=0x04, C=0x02, D=0x01`).
fn pulse_93c66(cart: &mut NesBoard, mapper: u16, cs: bool, di: bool) {
    let (low, high) = if mapper == 164 {
        let base = if cs { 0x10 } else { 0 } | u8::from(di);
        (base, base | 0x04)
    } else {
        let base = if cs { 0x04 } else { 0 } | u8::from(di);
        (base, base | 0x02)
    };
    write(cart, 0x5200, low);
    write(cart, 0x5200, high);
    write(cart, 0x5200, low);
}

fn read_93c66_do(cart: &NesBoard, mapper: u16) -> bool {
    let CpuReadResult::Partial { value, mask } = cart.peek_cpu(0x5500, 0) else {
        panic!("expected partial $5500 readback on mapper {mapper}");
    };
    assert_eq!(mask, 4);
    let bit = value & 4 != 0;
    if mapper == 164 { !bit } else { bit }
}

fn send_93c66_cmd(cart: &mut NesBoard, mapper: u16, op: u8, addr: u16) {
    // Deselect first, then select and shift SB=1, OP1, OP0, A8..A0.
    write(cart, 0x5200, 0);
    pulse_93c66(cart, mapper, true, true);
    pulse_93c66(cart, mapper, true, op & 2 != 0);
    pulse_93c66(cart, mapper, true, op & 1 != 0);
    for shift in (0..9).rev() {
        pulse_93c66(cart, mapper, true, (addr >> shift) & 1 != 0);
    }
}

fn write_93c66_byte(cart: &mut NesBoard, mapper: u16, addr: u16, data: u8) {
    send_93c66_cmd(cart, mapper, 0b01, addr);
    for shift in (0..8).rev() {
        pulse_93c66(cart, mapper, true, (data >> shift) & 1 != 0);
    }
    write(cart, 0x5200, 0);
}

fn read_93c66_bytes(cart: &mut NesBoard, mapper: u16, addr: u16, count: usize) -> Vec<u8> {
    send_93c66_cmd(cart, mapper, 0b10, addr);
    // Dummy zero bit immediately follows A0 rising edge.
    assert!(!read_93c66_do(cart, mapper));
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let mut byte = 0u8;
        for _ in 0..8 {
            pulse_93c66(cart, mapper, true, false);
            byte = (byte << 1) | u8::from(read_93c66_do(cart, mapper));
        }
        out.push(byte);
    }
    write(cart, 0x5200, 0);
    out
}

#[test]
fn t9552_scrambles_prg_chr_preserves_fixed_banks_and_runs_mmc3_irq_and_wram() {
    // 128 KiB PRG (16x8K), 256 KiB CHR (256x1K), 8 KiB battery WRAM.
    let rom = nes2(4, 5, 8, 32, 0x70, 0, false);
    exercise(&rom, true, |cart| {
        // Select R6 = 8 (PRG A16), R7 = 2 (PRG A14).
        write(cart, 0x8000, 6);
        write(cart, 0x8001, 8);
        write(cart, 0x8000, 7);
        write(cart, 0x8001, 2);
        // Pattern 0 (power-on): MMC3 bank 8 (A16) -> ROM bank 2 (A14);
        // MMC3 bank 2 (A14) -> ROM bank 16 % 16 = 0; fixed banks stay 14 & 15.
        assert_prg_pages(cart, [2, 0, 14, 15]);

        // Switch to pattern 2 (unscrambled ROM order).
        write(cart, 0x5000, 2);
        assert_prg_pages(cart, [8, 2, 14, 15]);

        // Pattern 3 swaps A14/A15 (bits 1/2) and A16/A17 (bits 3/4):
        // bank 2 -> 4, bank 8 -> 16 % 16 = 0.
        write(cart, 0x5000, 3);
        assert_prg_pages(cart, [0, 4, 14, 15]);

        // CHR scrambling: R2 = 0x20 (CHR A15).
        // In pattern 2 (identity) -> page 0x20. In pattern 0 -> A15 maps to A12 (page 0x04).
        write(cart, 0x8000, 2);
        write(cart, 0x8001, 0x20);
        write(cart, 0x5000, 2);
        assert_eq!(chr_page(cart, 0x1000), Some(0x20));
        write(cart, 0x5000, 0);
        assert_eq!(chr_page(cart, 0x1000), Some(0x04));

        // Mirroring and MMC3 $A001 WRAM protection + battery dirty tracking.
        write(cart, 0xa000, 0);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        write(cart, 0xa000, 1);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        assert!(!cart.nvram_dirty());
        write(cart, 0xa001, 0xc0); // enabled, write-protected
        write(cart, 0x6000, 0x42);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0));
        write(cart, 0xa001, 0x80); // writable
        write(cart, 0x6000, 0x42);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0x42));
        assert!(cart.nvram_dirty());

        // Standard MMC3 A12 IRQ.
        write(cart, 0xc000, 1);
        write(cart, 0xc001, 0);
        write(cart, 0xe001, 0);
        clock_a12(cart);
        assert!(!cart.irq_asserted());
        clock_a12(cart);
        assert!(cart.irq_asserted());
        cart.reset_m2_only();
        assert!(!cart.irq_asserted());
    });
}

#[test]
fn mapper_249_keeps_the_scrambled_file_order_and_runs_mmc3_irq_and_wram() {
    // 256 KiB PRG (32x8K), 256 KiB CHR (256x1K), 8 KiB battery WRAM.
    let rom = nes2(249, 0, 16, 32, 0x70, 0, false);
    let view = exercise(&rom, true, |cart| {
        for (select, value) in [(6, 2), (7, 9), (2, 0x20)] {
            write(cart, 0x8000, select);
            write(cart, 0x8001, value);
        }
        // Pattern 0 reads the file in its own order.
        assert_prg_pages(cart, [2, 9, 30, 31]);
        assert_eq!(chr_page(cart, 0x1000), Some(0x20));

        // Pattern 2: MMC3 A14 goes to file A16, so bank 2 is file bank 8.
        write(cart, 0x5fff, 2);
        let CpuReadResult::Driven(page) = cart.peek_cpu(0x8001, 0) else {
            panic!("PRG-ROM drives the bus");
        };
        assert_eq!(page, 8);
        assert_eq!(cart.peek_cpu(0xc001, 0), CpuReadResult::Driven(30));
        assert_eq!(cart.peek_cpu(0xe001, 0), CpuReadResult::Driven(31));
        assert_ne!(chr_page(cart, 0x1000), Some(0x20));

        // PRG mode swap keeps the fixed bank at $8000.
        write(cart, 0x8000, 0x46);
        assert_eq!(cart.peek_cpu(0x8001, 0), CpuReadResult::Driven(30));
        assert_eq!(cart.peek_cpu(0xc001, 0), CpuReadResult::Driven(8));

        write(cart, 0xa000, 0);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        write(cart, 0xa000, 1);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);

        write(cart, 0xa001, 0xc0); // enabled, write-protected
        write(cart, 0x6000, 0x42);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0));
        assert!(!cart.nvram_dirty());
        write(cart, 0xa001, 0x80);
        write(cart, 0x6000, 0x42);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0x42));
        assert!(cart.nvram_dirty());

        write(cart, 0xc000, 1);
        write(cart, 0xc001, 0);
        write(cart, 0xe001, 0);
        clock_a12(cart);
        assert!(!cart.irq_asserted());
        clock_a12(cart);
        assert!(cart.irq_asserted());
        write(cart, 0xe000, 0);
        assert!(!cart.irq_asserted());
    });
    assert_eq!(view.kind.name(), "MMC3 + T9552 (249)");
}

#[test]
fn mapper_164_modes_one_bpp_work_ram_and_93c66_round_trip() {
    // 1024 KiB PRG (64x16K), 2 KiB volatile WRAM + 512 B 93C66 EEPROM, 8 KiB CHR-RAM.
    let rom = nes2(164, 0, 64, 0, 0x35, 7, false);
    exercise(&rom, true, |cart| {
        // Power-on: UxROM mode (M=0, S=0), bank 0 at $8000, bank 31 (8K 62,63) at $C000, Vertical.
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        assert_prg_pages(cart, [0, 1, 62, 63]);

        // UxROM with S=1 and p=0 -> fixed bank 0x1C (8K 56,57); p=1 -> 0x1E (8K 60,61).
        write(cart, 0x5000, 0x62); // S=1, Q=1, M=0, PPPp=2 -> lower=0x12 (8K 36,37), upper=0x1C
        assert_prg_pages(cart, [36, 37, 56, 57]);
        write(cart, 0x5000, 0x43); // S=1, p=1 -> lower=3 (8K 6,7), upper=0x1E (8K 60,61)
        assert_prg_pages(cart, [6, 7, 60, 61]);

        // BxROM 32 KiB mode (M=1) + outer bank $5100=1 + $5300 mirroring.
        write(cart, 0x5100, 1); // outer +512 KiB (+64 in 8 KiB units)
        write(cart, 0x5300, 0x00); // Horizontal when M=1
        write(cart, 0x5000, 0x15); // M=1, 32 KiB inner bank 5 -> 8K 84..87
        assert_prg_pages(cart, [84, 85, 86, 87]);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        write(cart, 0x5300, 0x80);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);

        // 2 KiB volatile work RAM mirrored across $6000-$7FFF.
        write(cart, 0x6005, 0xab);
        assert_eq!(cart.peek_cpu(0x6805, 0), CpuReadResult::Driven(0xab));
        assert_eq!(cart.peek_cpu(0x7805, 0), CpuReadResult::Driven(0xab));
        assert!(!cart.nvram_dirty());

        // 1 bpp pattern-table mode ($5000.7 = 1): A13 rise latches PPU A9 -> CHR A12 and A0 -> CHR A3.
        let mut ciram = CIRAM;
        write(cart, 0x5000, 0x00);
        cart.write_ppu(0x1008, 0x5c, &mut ciram, 0);
        write(cart, 0x5000, 0x80);
        cart.observe_ppu_addr(0x0000, 0);
        cart.observe_ppu_addr(0x2201, 1); // A13 rise with A9=1, A0=1
        assert_eq!(cart.peek_ppu(0x0000, &ciram), 0x5c);

        // 93C66 EEPROM (erased = 0xFF): write is ignored before EWEN, succeeds after EWEN.
        assert_eq!(read_93c66_bytes(cart, 164, 0x15, 2), [0xff, 0xff]);
        write_93c66_byte(cart, 164, 0x15, 0x33);
        assert_eq!(read_93c66_bytes(cart, 164, 0x15, 1), [0xff]);
        assert!(!cart.nvram_dirty());

        // EWEN (op=00, A8:A7=11 -> addr 0x180), write two adjacent bytes, sequential read.
        send_93c66_cmd(cart, 164, 0b00, 0x180);
        write(cart, 0x5200, 0);
        write_93c66_byte(cart, 164, 0x15, 0x5a);
        write_93c66_byte(cart, 164, 0x16, 0xc3);
        assert!(cart.nvram_dirty());
        assert_eq!(read_93c66_bytes(cart, 164, 0x15, 2), [0x5a, 0xc3]);

        // ERASE byte 0x15 back to 0xFF, then EWDS locks writes again.
        send_93c66_cmd(cart, 164, 0b11, 0x15);
        write(cart, 0x5200, 0);
        assert_eq!(read_93c66_bytes(cart, 164, 0x15, 2), [0xff, 0xc3]);
        send_93c66_cmd(cart, 164, 0b00, 0x000); // EWDS
        write(cart, 0x5200, 0);
        write_93c66_byte(cart, 164, 0x15, 0x11);
        assert_eq!(read_93c66_bytes(cart, 164, 0x15, 1), [0xff]);

        // Reset restores UxROM bank 31 and vertical mirroring while preserving EEPROM data.
        cart.reset_m2_only();
        assert_prg_pages(cart, [0, 1, 62, 63]);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        assert_eq!(read_93c66_bytes(cart, 164, 0x16, 1), [0xc3]);
    });
}

#[test]
fn mapper_558_handles_bit_swap_sram_and_93c66_populations() {
    // Population 1: 512 KiB PRG, 512 B 93C66 EEPROM (no parallel WRAM).
    let rom_eep = nes2(558, 0, 32, 0, 0x30, 7, true);
    exercise(&rom_eep, true, |cart| {
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
        // Reset/power-on: $5300 = 0 forces 32 KiB bank 3 (8K 12..15).
        assert_prg_pages(cart, [12, 13, 14, 15]);

        // $5300 = 4 (A=1, B=0: swap D0/D1). Writing 0x05 to $5000 swaps to 0x06 (8K 24..27).
        write(cart, 0x5300, 4);
        write(cart, 0x5000, 0x05);
        assert_prg_pages(cart, [24, 25, 26, 27]);

        // $5300 = 5 (A=1, B=1: no swap). Latch stays at 6 until rewritten.
        write(cart, 0x5300, 5);
        assert_prg_pages(cart, [24, 25, 26, 27]);
        write(cart, 0x5000, 0x05);
        assert_prg_pages(cart, [20, 21, 22, 23]);

        // 93C66 non-inverted readback and WRAL/ERAL commands.
        send_93c66_cmd(cart, 558, 0b00, 0x180); // EWEN
        write(cart, 0x5200, 0);
        // WRAL (op=00, A8:A7=01 -> 0x080) fills all 512 bytes with 0xA5.
        send_93c66_cmd(cart, 558, 0b00, 0x080);
        for shift in (0..8).rev() {
            pulse_93c66(cart, 558, true, (0xa5 >> shift) & 1 != 0);
        }
        write(cart, 0x5200, 0);
        assert!(cart.nvram_dirty());
        assert_eq!(read_93c66_bytes(cart, 558, 0x1ff, 2), [0xa5, 0xa5]); // wraps 511 -> 0

        // Reset restores bank 3 and preserves EEPROM.
        cart.reset_m2_only();
        assert_prg_pages(cart, [12, 13, 14, 15]);
        write(cart, 0x5300, 1); // unswapped $5200 for helper
        assert_eq!(read_93c66_bytes(cart, 558, 0, 1), [0xa5]);
    });

    // Population 2: 1024 KiB PRG, 8 KiB battery SRAM (no EEPROM).
    let rom_sram = nes2(558, 0, 64, 0, 0x70, 7, false);
    exercise(&rom_sram, true, |cart| {
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        assert_eq!(cart.peek_cpu(0x5500, 0), CpuReadResult::OpenBus);
        // $5100 has mask $FB00, so $5500 write also sets outer PRG A20..A19.
        write(cart, 0x5300, 5);
        write(cart, 0x5500, 1); // +512 KiB (+64 in 8K)
        write(cart, 0x5000, 2); // +8 in 8K -> 72..75
        assert_prg_pages(cart, [72, 73, 74, 75]);
        assert!(!cart.nvram_dirty());
        write(cart, 0x7fff, 0x99);
        assert_eq!(cart.peek_cpu(0x7fff, 0), CpuReadResult::Driven(0x99));
        assert!(cart.nvram_dirty());
    });
}

#[test]
fn racermate_168_banks_chr_protects_battery_ram_and_cycles_1024_m2_irq() {
    // 64 KiB PRG, 32 KiB volatile + 32 KiB battery CHR-RAM, vertical mirroring.
    let rom = nes2(168, 0, 4, 0, 0, 0x99, true);
    exercise(&rom, false, |cart| {
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        assert_prg_pages(cart, [0, 1, 6, 7]);
        let mut ciram = CIRAM;

        // Volatile U1 (banks 0..7) is accessible even while battery U2 (8..15) is protected.
        write(cart, 0x8000, 0x85); // PRG bank 2 (8K 4,5), CHR bank 5 (U1)
        assert_prg_pages(cart, [4, 5, 6, 7]);
        cart.write_ppu(0x1012, 0x77, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x1012, &ciram), 0x77);
        assert!(!cart.nvram_dirty());

        // Battery U2 (bank 8) is blocked on cold boot: reads return low address byte, writes ignored.
        write(cart, 0x8000, 0x08);
        cart.write_ppu(0x1034, 0xaa, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x1034, &ciram), 0x34);
        assert!(!cart.nvram_dirty());

        // IRQ counts from power-on: asserts at tick 1024, self-clears at tick 2048.
        for cycle in 0..1023 {
            cart.tick_m2(cycle);
            assert!(!cart.irq_asserted());
        }
        cart.tick_m2(1023);
        assert!(cart.irq_asserted());
        for cycle in 1024..2047 {
            cart.tick_m2(cycle);
            assert!(cart.irq_asserted());
        }
        cart.tick_m2(2047);
        assert!(!cart.irq_asserted());

        // Z=1 ($F080 = $FF) freezes/acknowledges IRQ; Z=0 ($F000 = $00) clears RAM protection.
        write(cart, 0xf080, 0xff);
        for cycle in 0..1500 {
            cart.tick_m2(cycle);
        }
        assert!(!cart.irq_asserted());
        write(cart, 0xf000, 0x00);

        // Battery U2 is now writable and marks NVRAM dirty.
        cart.write_ppu(0x1034, 0xaa, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x1034, &ciram), 0xaa);
        assert!(cart.nvram_dirty());

        // Fixed $0000-$0FFF remains at bank 0.
        cart.write_ppu(0x0001, 0x22, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x0001, &ciram), 0x22);

        // Reset preserves unlocked protection and banks while restarting IRQ counter.
        cart.reset_m2_only();
        assert!(!cart.irq_asserted());
        assert_eq!(cart.peek_ppu(0x1034, &ciram), 0xaa);
    });
}

#[test]
fn mapper_178_submapper_1_exposes_ir_sensor_port_and_enable_latch() {
    let rom = nes2(178, 1, 32, 0, 0, 7, false);
    let view = exercise(&rom, false, |cart| {
        assert_eq!(
            cart.peek_cpu(0x5000, 0xff),
            CpuReadResult::Partial { value: 0, mask: 1 }
        );
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
        // UNROM mode (SS=1) + Horizontal mirroring (M=1).
        write(cart, 0x4800, 3);
        write(cart, 0x4801, 2);
        write(cart, 0x4802, 1); // outer 128 KiB (+16 in 8K)
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        assert_prg_pages(cart, [20, 21, 30, 31]);

        // Disable then re-enable IR IRQ latch at $6000-$7FFF bit 7.
        write(cart, 0x6000, 0x00);
        write(cart, 0x7fff, 0x80);
        assert!(!cart.irq_asserted());
    });
    assert_eq!(view.kind.name(), "Waixing FS305 (IR sensor)");
}

#[test]
fn mapper_178_submapper_2_banks_save_ram_and_reports_speech_ready() {
    let rom = nes2(178, 2, 32, 0, 0x90, 7, false);
    let view = exercise(&rom, true, |cart| {
        write(cart, 0x4800, 3);
        write(cart, 0x4801, 2);
        write(cart, 0x4802, 1);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        assert_prg_pages(cart, [20, 21, 30, 31]);
        write(cart, 0x4800, 0);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);

        // Four 8 KiB RAM banks.
        for bank in 0..4 {
            write(cart, 0x4803, bank);
            write(cart, 0x6123, 0x50 | bank);
        }
        for bank in 0..4 {
            write(cart, 0x4803, bank);
            assert_eq!(cart.peek_cpu(0x6123, 0), CpuReadResult::Driven(0x50 | bank));
        }
        assert!(cart.nvram_dirty());

        // The chip always takes data, and its writes change nothing.
        let before = cart.save_state();
        for value in [0, 0x5f, 0xff] {
            write(cart, 0x5000, value);
            for addr in [0x5000, 0x5fff] {
                let read = cart.peek_cpu(addr, 0);
                assert!(
                    matches!(
                        read,
                        CpuReadResult::Partial {
                            value: 0x40,
                            mask: 0x40
                        }
                    ),
                    "{read:?}"
                );
            }
        }
        assert_eq!(cart.save_state(), before);
        assert!(!cart.irq_asserted());
    });
    assert_eq!(view.kind.name(), "Waixing FS305 (LPC speech)");
}

#[test]
fn mapper_208_submappers_zero_and_one_bank_prg_protect_ram_and_run_mmc3_irq() {
    // Submapper 0: Gouder Street Fighter IV (128 KiB PRG, 256 KiB CHR).
    let rom0 = nes2(208, 0, 8, 32, 0, 0, false);
    exercise(&rom0, false, |cart| {
        // Power-on: $4800 = $11 -> 32 KiB bank 3 (8K 12..15), Vertical mirroring.
        assert_prg_pages(cart, [12, 13, 14, 15]);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);

        // $4800/$6800 select PRG and mirroring; MMC3 $A000 is ignored.
        write(cart, 0x6800, 0x21); // M=1 (H), bank = 0b01 = 1 (8K 4..7)
        assert_prg_pages(cart, [4, 5, 6, 7]);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        write(cart, 0xa000, 0);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);

        // 4-byte protection RAM XORed with index table.
        write(cart, 0x5000, 0x00); // mask 0x59
        write(cart, 0x5800, 0x15); // 0x15 ^ 0x59 = 0x4C (JMP abs!)
        write(cart, 0x5000, 0x43); // mask 0x50
        write(cart, 0x5801, 0xaa); // 0xAA ^ 0x50 = 0xFA
        write(cart, 0x5000, 0x9b); // mask 0x00
        write(cart, 0x5802, 0x80);
        write(cart, 0x5000, 0xd3); // mask 0x59
        write(cart, 0x5803, 0x59); // 0x00
        assert_eq!(cart.peek_cpu(0x5800, 0), CpuReadResult::Driven(0x4c));
        assert_eq!(cart.peek_cpu(0x5801, 0), CpuReadResult::Driven(0xfa));
        assert_eq!(cart.peek_cpu(0x5802, 0), CpuReadResult::Driven(0x80));
        assert_eq!(cart.peek_cpu(0x5803, 0), CpuReadResult::Driven(0x00));

        // MMC3 CHR banking and A12 IRQ still work.
        write(cart, 0x8000, 2);
        write(cart, 0x8001, 0x77);
        assert_eq!(chr_page(cart, 0x1000), Some(0x77));
        write(cart, 0xc000, 1);
        write(cart, 0xc001, 0);
        write(cart, 0xe001, 0);
        clock_a12(cart);
        assert!(!cart.irq_asserted());
        clock_a12(cart);
        assert!(cart.irq_asserted());
        cart.reset_m2_only();
        assert!(!cart.irq_asserted());
        assert_eq!(cart.peek_cpu(0x5800, 0), CpuReadResult::Driven(0x4c));
    });

    // Submapper 1: JJ-01 MMC3 with 32 KiB PRG selected by R6 >> 2.
    let rom1 = nes2(208, 1, 8, 32, 0, 0, false);
    exercise(&rom1, false, |cart| {
        assert_eq!(cart.peek_cpu(0x5800, 0), CpuReadResult::OpenBus);
        write(cart, 0x8000, 6);
        write(cart, 0x8001, 8); // 8 >> 2 = 32 KiB bank 2 (8K 8..11)
        assert_prg_pages(cart, [8, 9, 10, 11]);
        write(cart, 0xa000, 0);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        write(cart, 0xa000, 1);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
    });
}

#[test]
fn mapper_513_sa9602b_outer_prg_fixed_block_zero_and_battery_chr_ram() {
    // 1536 KiB PRG (96x16K = 192x8K), 32 KiB battery CHR-RAM.
    let rom = nes2(513, 0, 96, 0, 0, 0x90, false);
    exercise(&rom, false, |cart| {
        let mut ciram = CIRAM;
        // Fixed slots $C000 and $E000 stay in outer bank 0 (8K 62 and 63).
        write(cart, 0x8000, 6);
        write(cart, 0x8001, 5);
        write(cart, 0x8000, 7);
        write(cart, 0x8001, 9);
        assert_prg_pages(cart, [5, 9, 62, 63]);

        // Writing CHR R2 with bits 7:6 = 0b01 selects outer PRG block 1 (+64 in 8K)
        // and CHR-RAM bank 0x13 (bits 4:0).
        write(cart, 0x8000, 2);
        write(cart, 0x8001, 0x53);
        assert_prg_pages(cart, [69, 73, 62, 63]);
        assert_eq!(chr_page(cart, 0x1000), Some(0x13));

        // On 1536 KiB ROM, outer bank 3 aliases block 2 (+128 in 8K).
        write(cart, 0x8000, 2);
        write(cart, 0x8001, 0xc7);
        assert_prg_pages(cart, [133, 137, 62, 63]);
        assert_eq!(chr_page(cart, 0x1000), Some(0x07));

        // PRG swap ($8000.6) moves fixed bank 62 to $8000 while keeping R6 in outer block 2.
        write(cart, 0x8000, 0x46);
        assert_prg_pages(cart, [62, 137, 133, 63]);

        // 32 KiB battery CHR-RAM tracks dirty state.
        assert!(!cart.nvram_dirty());
        cart.write_ppu(0x1000, 0xbe, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x1000, &ciram), 0xbe);
        assert!(cart.nvram_dirty());

        // MMC3 mirroring and A12 IRQ.
        write(cart, 0xa000, 1);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        write(cart, 0xc000, 1);
        write(cart, 0xc001, 0);
        write(cart, 0xe001, 0);
        clock_a12(cart);
        clock_a12(cart);
        assert!(cart.irq_asserted());
        cart.reset_m2_only();
        assert!(!cart.irq_asserted());
    });
}

#[test]
fn mapper_328_weak_areas_change_between_passes_and_replay_from_a_state() {
    // 16 KiB PRG and 2 KiB CHR, the latter in the exponent form (2^11).
    let mut rom = nes2(328, 0, 1, 0, 0, 0, true);
    rom[5] = 11 << 2;
    rom[9] = 0xf0;
    rom.extend((0..2048u16).map(|at| at.to_le_bytes()[1]));
    let view = exercise(&rom, false, |cart| {
        let ciram = CIRAM;
        let pass = |cart: &mut NesBoard, base: u16| -> u32 {
            (base..base + 0x80)
                .map(|addr| {
                    let CpuReadResult::Driven(value) = cart.read_cpu(addr, 0, 0) else {
                        panic!("the ROM drives the bus");
                    };
                    assert_eq!(value & 0xf2, 0xf2);
                    u32::from(value)
                })
                .sum()
        };
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        // Both chips repeat. Outside the weak areas the ROM is constant.
        assert_prg_pages(cart, [0, 1, 0, 1]);
        for addr in [0x0400, 0x0c00, 0x1400, 0x1c00] {
            assert_eq!(cart.peek_ppu(addr, &ciram), 4);
        }
        let cold = cart.save_state();
        for (addr, offset) in [(0xce7f, 0x0e7f), (0xcf00, 0x0f00), (0xff00, 0x3f00)] {
            let byte = cart.prg_rom_byte(offset).unwrap();
            assert_eq!(cart.read_cpu(addr, 0, 0), CpuReadResult::Driven(byte));
        }
        // A debugger peek and a write change nothing.
        assert_eq!(cart.peek_cpu(0xce80, 0), cart.peek_cpu(0xce80, 0));
        write(cart, 0xce80, 0);
        write(cart, 0x6000, 0xff);
        assert_eq!(cart.save_state(), cold);

        // The program repeats a pass until its sum changes.
        let first = [pass(cart, 0xce80), pass(cart, 0xce80), pass(cart, 0xfe80)];
        assert_ne!(first[0], first[1]);
        let later = cart.save_state();
        let next = pass(cart, 0xfe80);
        assert_ne!(first[2], next);

        cart.load_state(&later).unwrap();
        assert_eq!(pass(cart, 0xfe80), next);
        cart.reset_m2_only();
        assert_eq!(cart.save_state(), cold);
        assert_eq!(pass(cart, 0xce80), first[0]);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
        assert!(!cart.irq_asserted());
    });
    assert_eq!(view.kind.name(), "RT-01 test cartridge");
}
