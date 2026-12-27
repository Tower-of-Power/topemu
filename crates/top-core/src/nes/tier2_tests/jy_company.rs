// SPDX-License-Identifier: MPL-2.0
//! Synthetic bus, IRQ, nametable, and savestate tests for the J.Y. Company ASIC
//! (mappers `90.0`, `209.0`, `211.0`; Tranche 7 for issue `#2131`).

use alloc::{vec, vec::Vec};
use top_cart::nes::tier2::{JyCompanyState, Tier2NametableTarget, Tier2WramStatus};
use top_state::{Pod, StateError, file, xxh64};

use super::{
    CIRAM, CpuReadResult, Image, Mirroring, NesBoard, NesBoardTrait, assert_prg, assert_prg_pages,
    boot, chr_page, digest, round_trip_and_refuse_corruption, tamper, write,
};
use crate::nes::{CpuBusOp, NesBoardSnapshot, prelude::*};

fn jy_rom(mapper: u16, prg_16k: u8, chr_8k: u8, prg_memory: u8, chr_ram: u8) -> Vec<u8> {
    Image {
        mapper,
        submapper: 0,
        prg_16k,
        chr_8k,
        prg_memory,
        chr_ram,
    }
    .bytes()
}

fn check_snapshot_and_round_trip(
    sys: &mut crate::System<super::Nes>,
    rom: &[u8],
    expect_battery: bool,
) -> NesBoardSnapshot {
    let hash = digest(sys);
    let view = sys.nes_debug_view().board_snapshot();
    assert_eq!(digest(sys), hash);
    assert!(view.kind.name().starts_with("J.Y. Company ASIC"));
    assert_eq!(view.battery, expect_battery);
    round_trip_and_refuse_corruption(sys, rom);
    view
}

fn corrupt_njyc_and_verify_refused(
    sys: &mut crate::System<super::Nes>,
    corrupt_byte_from_end: usize,
    value: u8,
) {
    let mut tools = sys.nes_file_tools().unwrap();
    let mut bytes = vec![0; tools.size_bound()];
    let len = sys.nes_save_file(&mut bytes, &mut tools).unwrap();
    bytes.truncate(len);

    let before = digest(sys);
    let frame = bytes
        .windows(9)
        .position(|w| w == b"NJYC\x09\0\0\0\x01")
        .expect("NJYC chunk present");
    let end = frame + 23 + JyCompanyState::FILE_LEN;
    bytes[end - corrupt_byte_from_end] = value;
    let checksum = xxh64(0, &bytes[frame..end]);
    bytes[end..end + 8].copy_from_slice(&checksum.to_be_bytes());
    assert_eq!(
        sys.nes_load_file(&bytes, &mut tools),
        Err(file::Error::Scalar(StateError::InvalidScalar))
    );
    assert_eq!(digest(sys), before);
}

#[test]
fn jy90_prg_modes_outer_blocks_wram_and_multiplier() {
    // 1024 KiB PRG (64 x 16 KiB = 128 x 8 KiB), 256 KiB CHR, 8 KiB battery WRAM.
    let rom = jy_rom(90, 64, 32, 0x70, 0);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;

        // $5000 DIP switches drive bits 7..6 low and preserve open bus on bits 5..0.
        assert_eq!(
            cart.peek_cpu(0x5000, 0),
            CpuReadResult::Partial {
                value: 0,
                mask: 0xc0
            }
        );
        assert_eq!(cart.peek_cpu(0x5000, 0xff).resolve(0xff), 0x3f);
        assert_eq!(cart.peek_cpu(0x5802, 0), CpuReadResult::OpenBus);

        // Hardware 8x8 unsigned multiplier ($5800/$5801) and single-byte RAM ($5803).
        write(cart, 0x5800, 0x13);
        write(cart, 0x5801, 0x25);
        assert_eq!(cart.peek_cpu(0x5800, 0), CpuReadResult::Driven(0xbf));
        assert_eq!(cart.peek_cpu(0x5801, 0), CpuReadResult::Driven(0x02));
        write(cart, 0x5803, 0xa7);
        assert_eq!(cart.peek_cpu(0x5803, 0), CpuReadResult::Driven(0xa7));

        // $D000.7 = 0 exposes 8 KiB battery WRAM at $6000-$7FFF.
        write(cart, 0x6005, 0x42);
        assert_eq!(cart.peek_cpu(0x6005, 0), CpuReadResult::Driven(0x42));
        assert!(cart.nvram_dirty());

        // PRG Mode 0 (32 KiB): fixed last 32 KiB of 512 KiB outer block 0 (banks 60..63).
        write(cart, 0x8003, 0x05);
        write(cart, 0xd000, 0x00);
        assert_prg_pages(cart, [60, 61, 62, 63]);

        // Mode 0 with last-bank switchable ($D000.2 = 1) + ROM at $6000 ($D000.7 = 1).
        write(cart, 0xd000, 0x84);
        assert_prg_pages(cart, [20, 21, 22, 23]);
        assert_prg(cart, 0x6001, 23);
        // Writing to $6000-$7FFF while ROM is mapped must not clobber WRAM.
        write(cart, 0x6005, 0x99);
        write(cart, 0xd000, 0x04);
        assert_eq!(cart.peek_cpu(0x6005, 0), CpuReadResult::Driven(0x42));

        // PRG Mode 1 (16 KiB): $8000 uses prg[1], $C000 fixed 0x3E..0x3F or prg[3].
        write(cart, 0x8001, 0x07);
        write(cart, 0x8003, 0x09);
        write(cart, 0xd000, 0x81);
        assert_prg_pages(cart, [14, 15, 62, 63]);
        assert_prg(cart, 0x6001, 19);
        write(cart, 0xd000, 0x85);
        assert_prg_pages(cart, [14, 15, 18, 19]);

        // PRG Mode 2 (8 KiB): independent banks 0..2, fixed 0x3F or prg[3] at $E000.
        write(cart, 0x8000, 0x03);
        write(cart, 0x8001, 0x08);
        write(cart, 0x8002, 0x15);
        write(cart, 0x8003, 0x22);
        write(cart, 0xd000, 0x82);
        assert_prg_pages(cart, [3, 8, 21, 63]);
        assert_prg(cart, 0x6001, 34);
        write(cart, 0xd000, 0x86);
        assert_prg_pages(cart, [3, 8, 21, 34]);

        // PRG Mode 3 (8 KiB bit-reversed over bits 6..0, preserving bit 3).
        // 0b010_1001 (0x29) -> reverse7 = 0b100_1010 (0x4A) & 0x3F = 0x0A (10).
        // 0b100_1000 (0x48) -> reverse7 = 0b000_1001 (0x09) & 0x3F = 0x09 (9).
        // 0b000_0100 (0x04) -> reverse7 = 0b001_0000 (0x10) & 0x3F = 0x10 (16).
        // 0b001_0001 (0x11) -> reverse7 = 0b100_0100 (0x44) & 0x3F = 0x04 (4).
        write(cart, 0x8000, 0x29);
        write(cart, 0x8001, 0x48);
        write(cart, 0x8002, 0x04);
        write(cart, 0x8003, 0x11);
        write(cart, 0xd000, 0x83);
        assert_prg_pages(cart, [10, 9, 16, 63]);
        assert_prg(cart, 0x6001, 4);
        write(cart, 0xd000, 0x87);
        assert_prg_pages(cart, [10, 9, 16, 4]);

        // $D003 bits 2..1 select the 512 KiB outer PRG block (block 1 = +64 8K banks).
        write(cart, 0xd003, 0x02);
        assert_prg_pages(cart, [74, 73, 80, 68]);
        assert_prg(cart, 0x6001, 68);

        let NesBoard::Tier2(board) = &*cart else {
            panic!("expected Tier2Board");
        };
        assert_eq!(board.debug_snapshot().wram, Tier2WramStatus::FixedRom);
    });
    check_snapshot_and_round_trip(&mut sys, &rom, true);
}

#[test]
fn jy_njyc_validation_rejects_out_of_range_fields() {
    let rom = jy_rom(90, 16, 32, 0, 0);
    let mut sys = boot(&rom);
    // Reject invalid NJYC fields: pending without enabled, stray irq_mode bits,
    // out-of-range mode[1] (including bit 3 on mapper 90), non-default chr_latch
    // on mapper 90, and prg > 0x7f.
    corrupt_njyc_and_verify_refused(&mut sys, 1, 0x02);
    corrupt_njyc_and_verify_refused(&mut sys, 1 + 5 * 8, 0x10);
    let mode1_offset = 1 + 7 * 8 + (7 + 2) + 2;
    corrupt_njyc_and_verify_refused(&mut sys, mode1_offset, 0x08);
    corrupt_njyc_and_verify_refused(&mut sys, mode1_offset + 2 + 7 + 1, 0x02);
    corrupt_njyc_and_verify_refused(&mut sys, JyCompanyState::FILE_LEN - 7, 0x80);
}

#[test]
fn jy90_chr_modes_outer_blocks_mirroring_and_chr_ram() {
    // 256 KiB PRG, 512 KiB CHR-ROM (512 x 1 KiB).
    let rom = jy_rom(90, 16, 64, 0, 0);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);

        for i in 0..8u8 {
            write(cart, 0x9000 + u16::from(i), i * 3 + 1);
            write(cart, 0xa000 + u16::from(i), 1);
        }

        // CHR Mode 0 (8 KiB) with 256 KiB block mode ON ($D003.5 = 0), block 1 ($D003.0 = 1).
        write(cart, 0xd003, 0x01);
        write(cart, 0xd000, 0x00);
        // chr_low[0] = 1 -> ((1 & 0x1f) | (1 << 5)) << 3 = 33 * 8 = 264.
        assert_eq!(chr_page(cart, 0x0000), Some(264));
        assert_eq!(chr_page(cart, 0x1c00), Some(271));

        // CHR Mode 1 (4 KiB): mapper 90 keeps latches fixed at [0, 4] even on $0FE8/$1FE8 reads.
        write(cart, 0xd000, 0x08);
        let _ = cart.read_ppu(0x0fe8, &CIRAM, 0);
        let _ = cart.read_ppu(0x1fe8, &CIRAM, 0);
        // chr_low[0] = 1 -> (1 | 64) * 4 = 260; chr_low[4] = 13 -> (13 | 64) * 4 = 308.
        assert_eq!(chr_page(cart, 0x0000), Some(260));
        assert_eq!(chr_page(cart, 0x1000), Some(308));

        // CHR Mode 2 (2 KiB) and Mode 3 (1 KiB) with 256 KiB block mode ON ($D003 = 0x01, block 1).
        write(cart, 0xd000, 0x10);
        // chr_low[0] = 1 -> ((1 & 0x7f) | (1 << 7)) << 1 = 129 * 2 = 258.
        assert_eq!(chr_page(cart, 0x0000), Some(258));
        write(cart, 0xd000, 0x18);
        // chr_low[0] = 1 -> (1 | 256) = 257; chr_low[5] = 16 -> (16 | 256) = 272.
        assert_eq!(chr_page(cart, 0x0000), Some(257));
        assert_eq!(chr_page(cart, 0x1400), Some(272));

        // CHR Mode 2 (2 KiB) with block mode OFF ($D003.5 = 1): uses full 16-bit reg.
        write(cart, 0xd003, 0x20);
        write(cart, 0xd000, 0x10);
        // chr_low[0]=1, chr_high[0]=1 -> 0x101 << 1 = 514 % 512 = 2.
        // chr_low[2]=7, chr_high[2]=1 -> 0x107 << 1 = 526 % 512 = 14.
        assert_eq!(chr_page(cart, 0x0000), Some(2));
        assert_eq!(chr_page(cart, 0x0800), Some(14));

        // $D003.7 = 1 mirrors CHR regs 2 and 3 to 0 and 1 in 2 KiB and 1 KiB modes.
        write(cart, 0xd003, 0xa0);
        assert_eq!(chr_page(cart, 0x0800), Some(2));
        write(cart, 0xd000, 0x18); // 1 KiB mode
        // chr[0] = 0x101 (257), chr[1] = 0x104 (260), mirrored at slots 2 and 3.
        assert_eq!(chr_page(cart, 0x0000), Some(257));
        assert_eq!(chr_page(cart, 0x0400), Some(260));
        assert_eq!(chr_page(cart, 0x0800), Some(257));
        assert_eq!(chr_page(cart, 0x0c00), Some(260));
        assert_eq!(chr_page(cart, 0x1000), Some(269));

        // Mapper 90 ignores $D000.5/$D000.6/$B000..7 and always uses $D001 mirroring.
        write(cart, 0xb000, 0x85);
        write(cart, 0xb004, 0x00);
        write(cart, 0xd000, 0x78); // N=1, ROM-only=1, 1 KiB CHR
        let mut ciram = CIRAM;
        ciram[0x000] = 0xaa;
        ciram[0x400] = 0xbb;
        for (code, mode, expected) in [
            (0, Mirroring::Vertical, [0xaa, 0xbb, 0xaa, 0xbb]),
            (1, Mirroring::Horizontal, [0xaa, 0xaa, 0xbb, 0xbb]),
            (2, Mirroring::OneScreenLow, [0xaa, 0xaa, 0xaa, 0xaa]),
            (3, Mirroring::OneScreenHigh, [0xbb, 0xbb, 0xbb, 0xbb]),
        ] {
            write(cart, 0xd001, code);
            assert_eq!(cart.mirroring(), mode);
            for (q, byte) in (0..4u16).zip(expected) {
                assert_eq!(cart.peek_ppu(0x2000 + q * 0x400, &ciram), byte);
            }
        }
    });
    check_snapshot_and_round_trip(&mut sys, &rom, false);

    // Mapper 90 with 8 KiB CHR-RAM (no CHR-ROM).
    let chr_ram_rom = jy_rom(90, 8, 0, 0, 7);
    let mut ram_sys = boot(&chr_ram_rom);
    tamper(&mut ram_sys, |m| {
        let mut ciram = CIRAM;
        m.cart.write_ppu(0x0123, 0x5c, &mut ciram, 0);
        assert_eq!(m.cart.peek_ppu(0x0123, &ciram), 0x5c);
    });
    check_snapshot_and_round_trip(&mut ram_sys, &chr_ram_rom, false);
}

#[test]
fn jy209_extended_rom_nametables_ciram_writes_and_chr_latches() {
    // 128 KiB PRG, 256 KiB CHR-ROM (256 x 1 KiB; each 1K bank is filled with its bank index).
    let rom209 = jy_rom(209, 8, 32, 0, 0);
    let mut sys209 = boot(&rom209);
    tamper(&mut sys209, |m| {
        let cart = &mut m.cart;
        let mut ciram = CIRAM;
        ciram[0x010] = 0xe1;
        ciram[0x410] = 0xe2;

        // Configure 4 KiB CHR banks 0, 2, 4, 6 to distinct 4 KiB pages (1, 5, 9, 13).
        write(cart, 0x9000, 1);
        write(cart, 0x9002, 5);
        write(cart, 0x9004, 9);
        write(cart, 0x9006, 13);
        write(cart, 0xd000, 0x08); // 4 KiB CHR, N=0 (standard mirroring)
        write(cart, 0xd001, 1); // Horizontal
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        assert_eq!(cart.peek_ppu(0x2410, &ciram), 0xe1);
        assert_eq!(cart.peek_ppu(0x2810, &ciram), 0xe2);

        // $D001.3 = 1 with $D000.5 = 0 enables per-quadrant CIRAM-only mirroring (no ROM NT).
        write(cart, 0xb000, 0x81); // Q0 -> CIRAM page 1 (bit 7 ignored without $D000.5)
        write(cart, 0xb001, 0x80); // Q1 -> CIRAM page 0
        write(cart, 0xb002, 0x01); // Q2 -> CIRAM page 1
        write(cart, 0xb003, 0x00); // Q3 -> CIRAM page 0
        write(cart, 0xd001, 0x08);
        assert_eq!(cart.peek_ppu(0x2010, &ciram), 0xe2);
        assert_eq!(cart.peek_ppu(0x2410, &ciram), 0xe1);
        assert_eq!(cart.peek_ppu(0x2810, &ciram), 0xe2);
        assert_eq!(cart.peek_ppu(0x2c10, &ciram), 0xe1);
        write(cart, 0xd001, 1);

        // MMC2-style latch switching on Mapper 209 takes effect AFTER reading $0FE8 / $1FE8.
        assert_eq!(chr_page(cart, 0x0000), Some(4));
        assert_eq!(cart.read_ppu(0x0fe8, &ciram, 0), 7); // 4K bank 1, slot 3 -> page 7
        assert_eq!(chr_page(cart, 0x0000), Some(20)); // switched to reg 2 = 5 -> 5*4 = 20
        assert_eq!(cart.read_ppu(0x0fd8, &ciram, 0), 23); // reads old latch before switching back
        assert_eq!(chr_page(cart, 0x0000), Some(4));

        assert_eq!(chr_page(cart, 0x1000), Some(36));
        assert_eq!(cart.read_ppu(0x1fe8, &ciram, 0), 39);
        assert_eq!(chr_page(cart, 0x1000), Some(52)); // reg 6 = 13 -> 13*4 = 52
        assert_eq!(cart.read_ppu(0x1fd8, &ciram, 0), 55);
        assert_eq!(chr_page(cart, 0x1000), Some(36));
        // Leave latch 0 at reg 2 for savestate round-trip verification.
        let _ = cart.read_ppu(0x0fe8, &ciram, 0);

        // Enable extended nametable control ($D000.5 = 1) with $D002.7 = 0:
        // bit 7 == 0 -> CIRAM (bit 0 selects page); bit 7 == 1 -> CHR-ROM 1K page.
        write(cart, 0xb000, 0x01); // Q0: CIRAM page 1
        write(cart, 0xb001, 0x83); // Q1: CHR-ROM bank 0x83 (131)
        write(cart, 0xb002, 0x00); // Q2: CIRAM page 0
        write(cart, 0xb003, 0x90); // Q3: CHR-ROM bank 0x90 (144)
        write(cart, 0xd002, 0x00);
        write(cart, 0xd000, 0x28); // N=1, ROM-only=0, 4 KiB CHR
        assert_eq!(cart.peek_ppu(0x2010, &ciram), 0xe2);
        assert_eq!(cart.peek_ppu(0x2410, &ciram), 0x83);
        assert_eq!(cart.peek_ppu(0x2810, &ciram), 0xe1);
        assert_eq!(cart.peek_ppu(0x2c10, &ciram), 0x90);

        // Crucial J.Y. hardware quirk: writing to a ROM-mapped nametable quadrant still
        // writes through to underlying CIRAM (page nt_low[q] & 1).
        cart.write_ppu(0x2410, 0x6d, &mut ciram, 0); // Q1 has nt_low = 0x83 -> CIRAM page 1
        assert_eq!(ciram[0x410], 0x6d);
        assert_eq!(cart.peek_ppu(0x2410, &ciram), 0x83); // read still sees CHR-ROM

        // Flip $D002.7 = 0x80: now bit 7 == 1 selects CIRAM and bit 7 == 0 selects CHR-ROM.
        write(cart, 0xd002, 0x80);
        assert_eq!(cart.peek_ppu(0x2410, &ciram), 0x6d); // sees the CIRAM write above!
        assert_eq!(cart.peek_ppu(0x2010, &ciram), 0x01); // Q0 now reads CHR bank 1

        // $D000.6 = 1 forces all four quadrants to read from CHR-ROM regardless of $D002.7.
        write(cart, 0xd000, 0x68);
        assert_eq!(cart.peek_ppu(0x2010, &ciram), 0x01);
        assert_eq!(cart.peek_ppu(0x2410, &ciram), 0x83);
        assert_eq!(cart.peek_ppu(0x2810, &ciram), 0x00);
        assert_eq!(cart.peek_ppu(0x2c10, &ciram), 0x90);

        let NesBoard::Tier2(board) = &*cart else {
            panic!("expected Tier2Board");
        };
        assert_eq!(
            board.debug_snapshot().nametable_targets,
            [
                Tier2NametableTarget::ChrBank1k(0x01),
                Tier2NametableTarget::ChrBank1k(0x83),
                Tier2NametableTarget::ChrBank1k(0x00),
                Tier2NametableTarget::ChrBank1k(0x90),
            ]
        );
    });
    check_snapshot_and_round_trip(&mut sys209, &rom209, false);
}

#[test]
fn jy211_forced_extended_nametables_and_no_chr_latch() {
    // Mapper 211: extended nametables are ALWAYS active even when $D000.5 == 0,
    // and MMC2-style CHR latches are disabled.
    let rom211 = jy_rom(211, 16, 32, 0, 0);
    let mut sys211 = boot(&rom211);
    tamper(&mut sys211, |m| {
        let cart = &mut m.cart;
        let mut ciram = CIRAM;
        ciram[0x000] = 0x51;
        ciram[0x400] = 0x52;

        write(cart, 0x9000, 2);
        write(cart, 0x9002, 7);
        write(cart, 0xd000, 0x08); // N=0 on 211 still uses extended nametables!
        write(cart, 0xb000, 0x01); // Q0 -> CIRAM 1
        write(cart, 0xb001, 0x84); // Q1 -> CHR bank 0x84
        assert_eq!(cart.peek_ppu(0x2000, &ciram), 0x52);
        assert_eq!(cart.peek_ppu(0x2400, &ciram), 0x84);

        // No MMC2 latch on 211.
        let _ = cart.read_ppu(0x0fe8, &ciram, 0);
        assert_eq!(chr_page(cart, 0x0000), Some(8));
    });
    check_snapshot_and_round_trip(&mut sys211, &rom211, false);
}

#[test]
fn jy_irq_all_four_sources_prescaler_xor_and_reset() {
    let rom = jy_rom(90, 16, 32, 0, 0);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;

        // 1) CPU cycle (M2, source 0), 3-bit prescaler, count UP, XOR reload.
        // Upper prescaler bits (0xA0) must remain intact across 3-bit wraps.
        write(cart, 0xc006, 0x55); // irq_xor = 0x55
        write(cart, 0xc004, 0xa6 ^ 0x55); // prescaler = 0xA6 (upper 0xA0, low 3 bits = 6)
        write(cart, 0xc005, 0xfe ^ 0x55); // counter = 0xFE
        write(cart, 0xc001, 0x44); // dir=up (01), small 3-bit prescaler (bit 2), source=M2 (0)
        write(cart, 0xc003, 0); // enable IRQ
        // Ticks 1..2: prescaler 6->7->0 (carry: counter FE->FF); ticks 3..10: 1..7->0 (counter FF->00 -> IRQ!).
        for cycle in 1..=9 {
            cart.tick_m2(cycle);
            assert!(!cart.irq_asserted(), "premature M2 IRQ at cycle {cycle}");
        }
        cart.tick_m2(10);
        assert!(cart.irq_asserted());
        let NesBoard::Tier2(board) = &*cart else {
            panic!("expected Tier2Board");
        };
        assert_eq!(board.debug_snapshot().irq.unwrap().divider, 0xa0);
        // Acknowledge and disable via $C002.
        write(cart, 0xc002, 0);
        assert!(!cart.irq_asserted());

        // 2) Unfiltered PPU A12 rise (source 1), 3-bit prescaler, count DOWN.
        write(cart, 0xc006, 0x00);
        write(cart, 0xc004, 0x02); // prescaler = 2
        write(cart, 0xc005, 0x00); // counter = 0 -> first borrow fires IRQ (0x00 -> 0xFF)
        write(cart, 0xc001, 0x85); // dir=down (10), 3-bit prescaler, source=PPU A12 rise (1)
        write(cart, 0xc000, 0x01); // enable via $C000.0
        cart.observe_ppu_addr(0x0000, 0);
        // 3 rising edges: 2->1, 1->0, 0->7 (borrow -> counter 0->FF -> IRQ!).
        for edge in 0..2 {
            cart.observe_ppu_addr(0x1000, edge);
            assert!(!cart.irq_asserted());
            cart.observe_ppu_addr(0x0000, edge);
        }
        cart.observe_ppu_addr(0x1000, 2);
        assert!(cart.irq_asserted());
        write(cart, 0xc000, 0x00); // disable & ack via $C000.0 = 0
        assert!(!cart.irq_asserted());

        // 3) PPU read (source 2), 8-bit prescaler, count DOWN.
        write(cart, 0xc004, 0x01); // prescaler = 1 -> 2 reads to underflow (1->0, 0->FF)
        write(cart, 0xc005, 0x00); // counter = 0 -> first borrow fires IRQ
        write(cart, 0xc001, 0x82); // dir=down (10), 8-bit prescaler, source=PPU read (2)
        write(cart, 0xc003, 0);
        let _ = cart.read_ppu(0x0000, &CIRAM, 0);
        assert!(!cart.irq_asserted());
        let _ = cart.read_ppu(0x0001, &CIRAM, 0);
        assert!(cart.irq_asserted());
        write(cart, 0xc002, 0);
        assert!(!cart.irq_asserted());

        // 4) CPU write (source 3, including internal WRAM writes), 3-bit prescaler, count UP.
        write(cart, 0xc004, 0x07); // next tick wraps 7->0
        write(cart, 0xc005, 0xff); // next carry wraps FF->00 -> IRQ
        write(cart, 0xc001, 0x47); // dir=up (01), 3-bit prescaler, source=CPU write (3)
        write(cart, 0xc003, 0);
        // Read must not clock source 3.
        cart.observe_cpu(0x0010, CpuBusOp::Read, 0, 1);
        assert!(!cart.irq_asserted());
        // Write to $0010 clocks source 3 and asserts IRQ.
        cart.observe_cpu(0x0010, CpuBusOp::Write, 0x33, 2);
        assert!(cart.irq_asserted());

        // Stopped directions (0 and 3) never clock; M2-only reset clears IRQ but keeps latches.
        write(cart, 0x5803, 0xbe);
        write(cart, 0xc007, 0xff);
        cart.reset_m2_only();
        assert!(!cart.irq_asserted());
        assert_eq!(cart.peek_cpu(0x5803, 0), CpuReadResult::Driven(0xbe));
        write(cart, 0xc001, 0xc0); // direction = 3 (stopped), source = M2
        write(cart, 0xc004, 0xff);
        write(cart, 0xc005, 0xff);
        write(cart, 0xc003, 0);
        for cycle in 1..=20 {
            cart.tick_m2(cycle);
            assert!(!cart.irq_asserted());
        }
    });
    check_snapshot_and_round_trip(&mut sys, &rom, false);
}
