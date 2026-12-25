// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_state::StateError;

use super::{CpuReadResult, Mirroring, Nes, NesBoardTrait, NesConfig};
use super::{prelude::*, tests::tamper};
use crate::System;

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const PRG_8K: usize = 0x2000;
const CHR_1K: usize = 0x0400;
const CIRAM: [u8; 2048] = [0; 2048];

fn ing022_image(mapper: u16) -> Vec<u8> {
    let prg_16k = 32usize; // 512 KiB (64 x 8 KiB)
    let chr_8k = 128usize; // 1 MiB (1024 x 1 KiB)
    let prg = prg_16k * 2 * PRG_8K;
    let chr = chr_8k * 8 * CHR_1K;
    let mut rom = vec![0; 16 + prg + chr];
    rom[..4].copy_from_slice(b"NES\x1a");
    rom[4] = 32;
    rom[5] = 128;
    let [low, high] = mapper.to_le_bytes();
    rom[6] = low << 4;
    rom[7] = (low & 0xf0) | 8; // NES 2.0
    rom[8] = high;
    rom[10] = 0x07; // 8 KiB volatile PRG-RAM
    for (bank_idx, bank) in rom[16..16 + prg].chunks_exact_mut(PRG_8K).enumerate() {
        bank.fill(u8::try_from(bank_idx & 0xff).unwrap());
    }
    for (bank_idx, bank) in rom[16 + prg..].chunks_exact_mut(CHR_1K).enumerate() {
        // Encode (bank_idx >> 8) in low byte of slot offset 1 and (bank_idx & 0xff) at offset 0.
        bank[0] = u8::try_from(bank_idx & 0xff).unwrap();
        bank[1] = u8::try_from((bank_idx >> 8) & 0xff).unwrap();
    }
    rom
}

fn boot(rom: &[u8]) -> System<Nes> {
    System::nes_power_on_ines(NesConfig::ntsc(), rom, INSTANCE).unwrap()
}

fn write_mmc3_reg(cart: &mut super::NesBoard, index: u8, value: u8) {
    assert_eq!(cart.write_cpu(0x8000, index, 0), None);
    assert_eq!(cart.write_cpu(0x8001, value, 0), None);
}

#[test]
fn mapper_534_outer_modes_lock_ram_chr_swap_and_inverted_irq() {
    let rom = ing022_image(534);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;

        // Outer writes are ignored while $A001.7 is clear.
        assert_eq!(cart.write_cpu(0x6000, 0x02, 0), None);
        write_mmc3_reg(cart, 6, 3);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(3));

        // Enable $A001.7 -> outer writes take effect; WRAM remains accessible.
        assert_eq!(cart.write_cpu(0xa001, 0x80, 0), None);
        assert_eq!(cart.write_cpu(0x6000, 0x02, 0), None); // PRG A19..A18 = 1 -> outer bank 0x20
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(0x23));

        // Clearing $A001.7 does not disable WRAM.
        assert_eq!(cart.write_cpu(0xa001, 0x00, 0), None);
        assert_eq!(cart.write_cpu(0x6005, 0x77, 0), None);
        assert_eq!(cart.peek_cpu(0x6005, 0), CpuReadResult::Driven(0x77));

        // Re-enable $A001.7, test NROM-128 (mode 1) and NROM-256 (mode 3) + lockout.
        assert_eq!(cart.write_cpu(0xa001, 0x80, 0), None);
        write_mmc3_reg(cart, 6, 4);
        assert_eq!(cart.write_cpu(0x6003, 0x81, 0), None); // lock=1, mode=1 (NROM-128)
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(0x24));
        assert_eq!(cart.peek_cpu(0xa000, 0), CpuReadResult::Driven(0x25));
        assert_eq!(cart.peek_cpu(0xc000, 0), CpuReadResult::Driven(0x24));
        assert_eq!(cart.peek_cpu(0xe000, 0), CpuReadResult::Driven(0x25));

        // Lock blocks $6000 and $6003, but $6002 remains writable.
        assert_eq!(cart.write_cpu(0x6000, 0x00, 0), None);
        assert_eq!(cart.write_cpu(0x6003, 0x13, 0), None);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(0x24));

        // 534 / 422 map $6000 bit 4 -> CHR A18 (0x100) and bit 5 -> CHR A19 (0x200).
        // First reset to unlock $6000/$6003.
        cart.reset_m2_only();
        assert_eq!(cart.write_cpu(0xa001, 0x80, 0), None);
        assert_eq!(cart.write_cpu(0x6000, 0x10, 0), None); // bit 4 -> CHR A18 (high byte 1)
        assert_eq!(cart.write_cpu(0x6003, 0x10, 0), None); // 8 KiB CHR mode
        assert_eq!(cart.write_cpu(0x6002, 0x00, 0), None);
        assert_eq!(cart.peek_ppu(0x0001, &CIRAM), 1);

        // Mapper 534 inverts $C000: writing 0xFE loads latch 0x01 (triggers on 2nd A12 rise).
        assert_eq!(cart.write_cpu(0xc000, 0xfe, 0), None);
        assert_eq!(cart.write_cpu(0xc001, 0, 0), None);
        assert_eq!(cart.write_cpu(0xe001, 0, 0), None);
        cart.observe_ppu_addr(0x0000, 0);
        for cycle in 0..4 {
            cart.tick_m2(cycle);
        }
        cart.observe_ppu_addr(0x1000, 0);
        assert!(!cart.irq_asserted());
        cart.observe_ppu_addr(0x0000, 0);
        for cycle in 0..4 {
            cart.tick_m2(cycle);
        }
        cart.observe_ppu_addr(0x1000, 0);
        assert!(cart.irq_asserted());
    });
}

#[test]
fn mapper_126_swapped_chr_a18_a19_and_savestate_round_trip() {
    let rom = ing022_image(126);
    let mut source = boot(&rom);
    tamper(&mut source, |m| {
        let cart = &mut m.cart;
        assert_eq!(cart.write_cpu(0xa001, 0x80, 0), None);
        assert_eq!(cart.write_cpu(0x6000, 0x10, 0), None); // bit 4 -> CHR A19 (high byte 2)
        assert_eq!(cart.write_cpu(0x6003, 0x10, 0), None); // 8 KiB CHR mode
        assert_eq!(cart.write_cpu(0x6002, 0x01, 0), None);
        assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 8);
        assert_eq!(cart.peek_ppu(0x0001, &CIRAM), 2);
        assert_eq!(cart.write_cpu(0xa000, 1, 0), None);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
    });

    let cart = &source.machine().cart;
    assert_eq!(
        cart.validate_expansion_sample(1, &cart.save_state()),
        Err(StateError::InvalidScalar)
    );
    let mut tools = source.nes_file_tools().unwrap();
    let mut image = vec![0; tools.size_bound()];
    let len = source.nes_save_file(&mut image, &mut tools).unwrap();
    image.truncate(len);
    let mut restored = boot(&rom);
    restored.nes_load_file(&image, &mut tools).unwrap();
    assert_eq!(restored.machine().cart.peek_ppu(0x0000, &CIRAM), 8);
    assert_eq!(restored.machine().cart.peek_ppu(0x0001, &CIRAM), 2);
    assert_eq!(restored.machine().cart.mirroring(), Mirroring::Horizontal);
}

#[test]
fn ing022_chr_a17_ignores_stale_ex2_and_422_irq_not_inverted() {
    let rom = ing022_image(422);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        assert_eq!(cart.write_cpu(0xa001, 0x80, 0), None);
        // MMC3 CHR mode ($6003.4 = 0) with X = 0 ($6000.7 = 0) and stale $6002 = 0x80.
        assert_eq!(cart.write_cpu(0x6000, 0x00, 0), None);
        assert_eq!(cart.write_cpu(0x6002, 0x80, 0), None);
        assert_eq!(cart.write_cpu(0x6003, 0x00, 0), None);
        assert_eq!(cart.write_cpu(0x8000, 2, 0), None);
        assert_eq!(cart.write_cpu(0x8001, 0x05, 0), None);
        assert_eq!(cart.peek_ppu(0x1000, &CIRAM), 0x05);
        assert_eq!(cart.peek_ppu(0x1001, &CIRAM), 0x00);

        // NROM-256 mode ($6003.1..0 = 3) maps four sequential 8 KiB banks.
        assert_eq!(cart.write_cpu(0x8000, 6, 0), None);
        assert_eq!(cart.write_cpu(0x8001, 4, 0), None);
        assert_eq!(cart.write_cpu(0x6003, 0x03, 0), None);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(4));
        assert_eq!(cart.peek_cpu(0xe000, 0), CpuReadResult::Driven(7));

        // Mapper 422 does not invert $C000: writing 0x01 triggers on 2nd A12 rise.
        assert_eq!(cart.write_cpu(0xc000, 0x01, 0), None);
        assert_eq!(cart.write_cpu(0xc001, 0, 0), None);
        assert_eq!(cart.write_cpu(0xe001, 0, 0), None);
        cart.observe_ppu_addr(0x0000, 0);
        for cycle in 0..4 {
            cart.tick_m2(cycle);
        }
        cart.observe_ppu_addr(0x1000, 0);
        assert!(!cart.irq_asserted());
        cart.observe_ppu_addr(0x0000, 0);
        for cycle in 0..4 {
            cart.tick_m2(cycle);
        }
        cart.observe_ppu_addr(0x1000, 0);
        assert!(cart.irq_asserted());
    });
}
