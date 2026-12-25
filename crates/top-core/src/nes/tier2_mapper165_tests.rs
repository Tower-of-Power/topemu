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

fn mapper165_image() -> Vec<u8> {
    let prg_16k = 16usize; // 256 KiB (32 x 8 KiB)
    let chr_8k = 16usize; // 128 KiB (32 x 4 KiB)
    let prg = prg_16k * 2 * PRG_8K;
    let chr = chr_8k * 8 * CHR_1K;
    let mut rom = vec![0; 16 + prg + chr];
    rom[..4].copy_from_slice(b"NES\x1a");
    rom[4] = 16;
    rom[5] = 16;
    let [low, high] = 165u16.to_le_bytes();
    rom[6] = (low << 4) | 2; // battery-backed PRG-NVRAM
    rom[7] = (low & 0xf0) | 8; // NES 2.0
    rom[8] = high;
    rom[10] = 0x70; // 8 KiB PRG-NVRAM
    rom[11] = 0x06; // 4 KiB CHR-RAM
    for (bank_idx, bank) in rom[16..16 + prg].chunks_exact_mut(PRG_8K).enumerate() {
        bank.fill(u8::try_from(bank_idx).unwrap());
    }
    for (bank_idx, bank) in rom[16 + prg..].chunks_exact_mut(4 * CHR_1K).enumerate() {
        bank.fill(u8::try_from(0x80 + bank_idx).unwrap());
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
fn mapper_165_prg_mirroring_ram_and_mmc2_chr_latch() {
    let rom = mapper165_image();
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        let mut ciram = CIRAM;

        // Standard MMC3 PRG banking and swap bit.
        write_mmc3_reg(cart, 6, 3);
        write_mmc3_reg(cart, 7, 5);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(3));
        assert_eq!(cart.peek_cpu(0xa000, 0), CpuReadResult::Driven(5));
        assert_eq!(cart.peek_cpu(0xc000, 0), CpuReadResult::Driven(30));
        assert_eq!(cart.peek_cpu(0xe000, 0), CpuReadResult::Driven(31));

        // Mirroring and WRAM enable.
        assert_eq!(cart.write_cpu(0xa000, 1, 0), None);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        assert_eq!(cart.write_cpu(0xa001, 0x80, 0), None);
        assert_eq!(cart.write_cpu(0x6000, 0x5a, 0), None);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0x5a));

        // CHR registers: R0=0 (CHR-RAM), R1=8 (ROM bank 2), R2=12 (ROM bank 3), R4=0 (CHR-RAM).
        write_mmc3_reg(cart, 0, 0);
        write_mmc3_reg(cart, 1, 8);
        write_mmc3_reg(cart, 2, 12);
        write_mmc3_reg(cart, 4, 0);

        // Initial latches are 0 ($FD): left = CHR-RAM, right = ROM bank 3 (0x83).
        cart.write_ppu(0x0010, 0x33, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x0010, &ciram), 0x33);
        assert_eq!(cart.peek_ppu(0x1000, &ciram), 0x83);

        // Fetch $0FE8 sets left latch pending to $FE (R1 -> ROM bank 2 = 0x82);
        // swap takes effect on the NEXT VRAM address change.
        cart.observe_ppu_addr(0x0fe8, 0);
        assert_eq!(cart.peek_ppu(0x0010, &ciram), 0x33);
        cart.observe_ppu_addr(0x0000, 0);
        assert_eq!(cart.peek_ppu(0x0010, &ciram), 0x82);

        // Fetch $1FE8 sets right latch pending to $FE (R4 -> CHR-RAM).
        cart.observe_ppu_addr(0x1fe8, 0);
        assert_eq!(cart.peek_ppu(0x1000, &ciram), 0x83);
        cart.observe_ppu_addr(0x1000, 0);
        assert_eq!(cart.peek_ppu(0x1010, &ciram), 0x33);

        // Fetch $0FD0 restores left latch to $FD (CHR-RAM) on the next fetch.
        cart.observe_ppu_addr(0x0fd0, 0);
        cart.observe_ppu_addr(0x0000, 0);
        assert_eq!(cart.peek_ppu(0x0010, &ciram), 0x33);
    });
}

#[test]
fn mapper_165_mmc3_irq_and_savestate_round_trip() {
    let rom = mapper165_image();
    let mut source = boot(&rom);
    tamper(&mut source, |m| {
        let cart = &mut m.cart;
        write_mmc3_reg(cart, 0, 0);
        write_mmc3_reg(cart, 1, 16); // ROM bank 4 (0x84)
        cart.observe_ppu_addr(0x0fe8, 0);
        cart.observe_ppu_addr(0x0000, 0);
        assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 0x84);

        // MMC3 scanline IRQ.
        assert_eq!(cart.write_cpu(0xc000, 1, 0), None);
        assert_eq!(cart.write_cpu(0xc001, 0, 0), None);
        assert_eq!(cart.write_cpu(0xe001, 0, 0), None);
        for _ in 0..2 {
            cart.observe_ppu_addr(0x0000, 0);
            for cycle in 0..4 {
                cart.tick_m2(cycle);
            }
            cart.observe_ppu_addr(0x1000, 0);
        }
        assert!(cart.irq_asserted());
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
    assert_eq!(restored.machine().cart.peek_ppu(0x0000, &CIRAM), 0x84);
    assert!(restored.machine().cart.irq_asserted());
}
