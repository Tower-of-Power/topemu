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

fn mapper216_image(chr_8k: u8, header_horizontal: bool) -> Vec<u8> {
    let prg = 4 * 2 * PRG_8K; // 64 KiB (2 x 32 KiB)
    let chr = usize::from(chr_8k) * 8 * CHR_1K;
    let mut rom = vec![0; 16 + prg + chr];
    rom[..4].copy_from_slice(b"NES\x1a");
    rom[4] = 4;
    rom[5] = chr_8k;
    let [low, high] = 216u16.to_le_bytes();
    rom[6] = (low << 4) | u8::from(!header_horizontal);
    rom[7] = (low & 0xf0) | 8;
    rom[8] = high;
    if chr_8k == 0 {
        rom[11] = 0x07; // 8 KiB CHR-RAM
    }
    for (bank_idx, bank) in rom[16..16 + prg].chunks_exact_mut(4 * PRG_8K).enumerate() {
        bank.fill(u8::try_from(bank_idx).unwrap());
    }
    for (bank_idx, bank) in rom[16 + prg..].chunks_exact_mut(8 * CHR_1K).enumerate() {
        bank.fill(u8::try_from(bank_idx).unwrap());
    }
    rom
}

fn boot(rom: &[u8]) -> System<Nes> {
    System::nes_power_on_ines(NesConfig::ntsc(), rom, INSTANCE).unwrap()
}

#[test]
fn mapper_216_address_latch_5000_read_and_savestate() {
    let rom = mapper216_image(8, true);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(0));
        assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 0);
        assert_eq!(cart.peek_cpu(0x5000, 0xaa), CpuReadResult::Driven(0));
        assert_eq!(cart.peek_cpu(0x5001, 0xaa), CpuReadResult::OpenBus);

        // Write ignores data byte and latches addr bits 3..0 (PRG=1, CHR=5).
        assert_eq!(cart.write_cpu(0x800b, 0x00, 0), None);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(1));
        assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 5);

        // Reset preserves latches.
        cart.reset_m2_only();
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(1));
        assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 5);
    });

    let cart = &sys.machine().cart;
    assert_eq!(
        cart.validate_expansion_sample(1, &cart.save_state()),
        Err(StateError::InvalidScalar)
    );
    let mut tools = sys.nes_file_tools().unwrap();
    let mut image = vec![0; tools.size_bound()];
    let len = sys.nes_save_file(&mut image, &mut tools).unwrap();
    image.truncate(len);
    let mut restored = boot(&rom);
    restored.nes_load_file(&image, &mut tools).unwrap();
    assert_eq!(
        restored.machine().cart.peek_cpu(0x8000, 0),
        CpuReadResult::Driven(1)
    );
    assert_eq!(restored.machine().cart.peek_ppu(0x0000, &CIRAM), 5);
}

#[test]
fn mapper_216_chr_ram_variant() {
    let rom = mapper216_image(0, false);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        let mut ciram = CIRAM;
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        assert_eq!(cart.write_cpu(0x8007, 0, 0), None); // PRG=1, CHR=3 (wraps in 8K RAM)
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(1));
        cart.write_ppu(0x0100, 0x7a, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x0100, &ciram), 0x7a);
    });
}
