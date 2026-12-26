// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_state::StateError;

use super::{CpuReadResult, Mirroring, Nes, NesBoard, NesBoardTrait, NesConfig};
use super::{prelude::*, tests::tamper};
use crate::System;

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const PRG_8K: usize = 0x2000;
const CHR_1K: usize = 0x0400;
const CIRAM: [u8; 2048] = [0; 2048];

fn waixing_vrc4_image(mapper: u16, chr_8k: u8) -> Vec<u8> {
    let prg_16k = 16usize; // 256 KiB (32 x 8 KiB)
    let prg = prg_16k * 2 * PRG_8K;
    let chr = usize::from(chr_8k) * 8 * CHR_1K;
    let mut rom = vec![0; 16 + prg + chr];
    rom[..4].copy_from_slice(b"NES\x1a");
    rom[4] = 16;
    rom[5] = chr_8k;
    let [low, high] = mapper.to_le_bytes();
    rom[6] = (low << 4) | 2; // battery-backed PRG-NVRAM
    rom[7] = (low & 0xf0) | 8; // NES 2.0
    rom[8] = high;
    rom[10] = 0x70; // 8 KiB PRG-NVRAM
    rom[11] = 0x05; // 2 KiB CHR-RAM
    for (bank_idx, bank) in rom[16..16 + prg].chunks_exact_mut(PRG_8K).enumerate() {
        bank.fill(u8::try_from(bank_idx).unwrap());
    }
    for (bank_idx, bank) in rom[16 + prg..].chunks_exact_mut(CHR_1K).enumerate() {
        bank.fill(u8::try_from(bank_idx & 0xff).unwrap());
    }
    rom
}

fn boot(rom: &[u8]) -> System<Nes> {
    System::nes_power_on_ines(NesConfig::ntsc(), rom, INSTANCE).unwrap()
}

fn write_chr_reg(cart: &mut NesBoard, slot: u8, page: u16) {
    let bases = [
        0xb000u16, 0xb008, 0xc000, 0xc008, 0xd000, 0xd008, 0xe000, 0xe008,
    ];
    let base = bases[usize::from(slot)];
    let low = u8::try_from(page & 0x0f).unwrap();
    let high = u8::try_from((page >> 4) & 0xff).unwrap();
    assert_eq!(cart.write_cpu(base, low, 0), None);
    assert_eq!(cart.write_cpu(base + 4, high, 0), None);
}

#[test]
fn mapper_253_prg_mirroring_chr_ram_and_override() {
    let rom = waixing_vrc4_image(253, 64);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;

        // Fixed upper PRG banks (-2, -1) and switchable lower banks via $8010/$A010.
        assert_eq!(cart.peek_cpu(0xc000, 0), CpuReadResult::Driven(30));
        assert_eq!(cart.peek_cpu(0xe000, 0), CpuReadResult::Driven(31));
        assert_eq!(cart.write_cpu(0x8010, 5, 0), None);
        assert_eq!(cart.write_cpu(0xa010, 12, 0), None);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(5));
        assert_eq!(cart.peek_cpu(0xa000, 0), CpuReadResult::Driven(12));

        // 8 KiB PRG-RAM at $6000-$7FFF.
        assert_eq!(cart.write_cpu(0x6000, 0x42, 0), None);
        assert_eq!(cart.write_cpu(0x7fff, 0x99, 0), None);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0x42));
        assert_eq!(cart.peek_cpu(0x7fff, 0), CpuReadResult::Driven(0x99));

        // Mirroring at $9400: 0=V, 1=H, 2=1A, 3=1B.
        for (val, expected) in [
            (0, Mirroring::Vertical),
            (1, Mirroring::Horizontal),
            (2, Mirroring::OneScreenLow),
            (3, Mirroring::OneScreenHigh),
        ] {
            assert_eq!(cart.write_cpu(0x9400, val, 0), None);
            assert_eq!(cart.mirroring(), expected);
        }

        // Pages 4 and 5 map to 2 KiB CHR-RAM when force_chr_rom is clear.
        let mut ciram = CIRAM;
        write_chr_reg(cart, 1, 4);
        write_chr_reg(cart, 2, 5);
        cart.write_ppu(0x0400, 0xaa, &mut ciram, 0);
        cart.write_ppu(0x0800, 0xbb, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x0400, &ciram), 0xaa);
        assert_eq!(cart.peek_ppu(0x0800, &ciram), 0xbb);

        // Slot 0 low byte $88 enables force_chr_rom -> pages 4/5 read CHR-ROM.
        write_chr_reg(cart, 0, 0x88);
        assert_eq!(cart.peek_ppu(0x0400, &ciram), 4);
        assert_eq!(cart.peek_ppu(0x0800, &ciram), 5);

        // Slot 0 low byte $C8 clears force_chr_rom -> pages 4/5 read CHR-RAM again.
        write_chr_reg(cart, 0, 0xc8);
        assert_eq!(cart.peek_ppu(0x0400, &ciram), 0xaa);
        assert_eq!(cart.peek_ppu(0x0800, &ciram), 0xbb);

        // High CHR nibble (> 255) selects upper CHR-ROM banks.
        write_chr_reg(cart, 3, 0x123);
        assert_eq!(cart.peek_ppu(0x0c00, &ciram), 0x23);

        // Soft reset preserves bank latches and force_chr_rom.
        write_chr_reg(cart, 0, 0x88);
        cart.reset_m2_only();
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(5));
        assert_eq!(cart.peek_ppu(0x0400, &ciram), 4);
        assert_eq!(cart.peek_ppu(0x0c00, &ciram), 0x23);
    });
}

#[test]
fn mapper_253_irq_114_cycle_divider_and_ack() {
    let rom = waixing_vrc4_image(253, 64);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        assert_eq!(cart.write_cpu(0xf000, 0x0f, 0), None);
        assert_eq!(cart.write_cpu(0xf004, 0x0f, 0), None);
        assert_eq!(cart.write_cpu(0xf008, 0x02, 0), None);
        for cycle in 0..113 {
            cart.tick_m2(cycle);
            assert!(!cart.irq_asserted());
        }
        cart.tick_m2(113);
        assert!(cart.irq_asserted());
        assert_eq!(cart.write_cpu(0xf00c, 0, 0), None);
        assert!(!cart.irq_asserted());
    });
}

#[test]
fn mapper_252_chr_ram_pages_6_7_and_vrc4_irq() {
    let rom = waixing_vrc4_image(252, 16);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        let mut ciram = CIRAM;

        // Pages 6 and 7 map to 2 KiB CHR-RAM; page 4 stays CHR-ROM.
        write_chr_reg(cart, 0, 4);
        write_chr_reg(cart, 1, 6);
        write_chr_reg(cart, 2, 7);
        assert_eq!(cart.peek_ppu(0x0000, &ciram), 4);
        cart.write_ppu(0x0400, 0x55, &mut ciram, 0);
        cart.write_ppu(0x0800, 0x66, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x0400, &ciram), 0x55);
        assert_eq!(cart.peek_ppu(0x0800, &ciram), 0x66);

        // Cycle-mode VRC4 IRQ with enable_after_ack = 1.
        assert_eq!(cart.write_cpu(0xf000, 0x0e, 0), None);
        assert_eq!(cart.write_cpu(0xf004, 0x0f, 0), None);
        assert_eq!(cart.write_cpu(0xf008, 0x07, 0), None); // cycle=1, enable=1, after_ack=1
        cart.tick_m2(0); // 0xFE -> 0xFF
        assert!(!cart.irq_asserted());
        cart.tick_m2(1); // 0xFF -> 0xFE, IRQ asserted
        assert!(cart.irq_asserted());
        // Acknowledge copies bit 0 (1) back to enable, so counting continues.
        assert_eq!(cart.write_cpu(0xf00c, 0, 0), None);
        assert!(!cart.irq_asserted());
        cart.tick_m2(2); // 0xFE -> 0xFF
        cart.tick_m2(3); // 0xFF -> 0xFE, IRQ asserted again
        assert!(cart.irq_asserted());

        // Scanline-mode VRC4 IRQ: prescaler starts at 341, first clock on cycle 114.
        assert_eq!(cart.write_cpu(0xf000, 0x0f, 0), None);
        assert_eq!(cart.write_cpu(0xf004, 0x0f, 0), None);
        assert_eq!(cart.write_cpu(0xf008, 0x02, 0), None);
        for cycle in 0..113 {
            cart.tick_m2(cycle);
            assert!(!cart.irq_asserted());
        }
        cart.tick_m2(113);
        assert!(cart.irq_asserted());
    });
}

#[test]
fn mapper_253_savestate_round_trip() {
    let rom = waixing_vrc4_image(253, 64);
    let mut source = boot(&rom);
    tamper(&mut source, |m| {
        let cart = &mut m.cart;
        assert_eq!(cart.write_cpu(0x8010, 7, 0), None);
        assert_eq!(cart.write_cpu(0x9400, 1, 0), None);
        write_chr_reg(cart, 0, 0x88);
        write_chr_reg(cart, 3, 0x123);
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
    assert_eq!(restored.machine().cart.mirroring(), Mirroring::Horizontal);
    assert_eq!(
        restored.machine().cart.peek_cpu(0x8000, 0),
        CpuReadResult::Driven(7)
    );
    assert_eq!(restored.machine().cart.peek_ppu(0x0c00, &CIRAM), 0x23);
}
