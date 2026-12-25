// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_state::StateError;

use super::{CpuReadResult, Mirroring, Nes, NesBoardTrait, NesConfig};
use super::{prelude::*, tests::tamper};
use crate::System;

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const PRG_16K: usize = 0x4000;
const CHR_8K: usize = 0x2000;
const CIRAM: [u8; 2048] = [0; 2048];

fn mapper519_image() -> Vec<u8> {
    let prg_16k = 16usize; // 256 KiB (tests 4-bit bank > 7)
    let chr_8k = 16usize; // 128 KiB
    let prg = prg_16k * PRG_16K;
    let chr = chr_8k * CHR_8K;
    let mut rom = vec![0; 16 + prg + chr];
    rom[..4].copy_from_slice(b"NES\x1a");
    rom[4] = 16;
    rom[5] = 16;
    let [low, high] = 519u16.to_le_bytes();
    rom[6] = (low << 4) | 1; // H in header overridden to V at power-on
    rom[7] = (low & 0xf0) | 8; // NES 2.0
    rom[8] = high;
    for (bank_idx, bank) in rom[16..16 + prg].chunks_exact_mut(PRG_16K).enumerate() {
        bank.fill(u8::try_from(bank_idx).unwrap());
    }
    // Distinguish low address bytes 0..16 in bank 10 for DIP-switch read test.
    let bank10 = &mut rom[16 + 10 * PRG_16K..16 + 11 * PRG_16K];
    for (offset, byte) in bank10[..16].iter_mut().enumerate() {
        *byte = u8::try_from(0xa0 + offset).unwrap();
    }
    for (bank_idx, bank) in rom[16 + prg..].chunks_exact_mut(CHR_8K).enumerate() {
        bank.fill(u8::try_from(bank_idx).unwrap());
    }
    rom
}

fn boot(rom: &[u8]) -> System<Nes> {
    System::nes_power_on_ines(NesConfig::ntsc(), rom, INSTANCE).unwrap()
}

#[test]
fn mapper_519_banking_lock_dip_mirroring_reset_and_state() {
    let rom = mapper519_image();
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;

        // Cold state: NROM-256 bank 0/1, CHR 0, Vertical mirroring.
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(0));
        assert_eq!(cart.peek_cpu(0xc000, 0), CpuReadResult::Driven(1));
        assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 0);

        // NROM-256 with bank 11 (bit 0 ignored -> 10/11), Horizontal mirroring, CHR = 12 (0x0C).
        assert_eq!(cart.write_cpu(0x800b, 0x8c, 0), None);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(0xa0));
        assert_eq!(cart.peek_cpu(0x8010, 0), CpuReadResult::Driven(10));
        assert_eq!(cart.peek_cpu(0xc000, 0), CpuReadResult::Driven(11));
        assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 12);

        // Normal read sees offset 5 (0xA5).
        assert_eq!(cart.peek_cpu(0x8005, 0), CpuReadResult::Driven(0xa5));

        // Lock bit (addr bit 8 = 1) + NROM-128 + DIP mode + different PRG/outer CHR:
        // only inner CHR bits 1..0 change (12 | 3 = 15); PRG and mirroring stay locked.
        assert_eq!(cart.write_cpu(0x81c3, 0x03, 0), None);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(0xa0));
        assert_eq!(cart.peek_cpu(0x8010, 0), CpuReadResult::Driven(10));
        assert_eq!(cart.peek_cpu(0xc000, 0), CpuReadResult::Driven(11));
        assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 15);

        // Reset clears lock, mirroring, PRG, and CHR.
        cart.reset_m2_only();
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(0));
        assert_eq!(cart.peek_cpu(0xc000, 0), CpuReadResult::Driven(1));
        assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 0);

        // Unlocked NROM-128 + DIP read mode: bank 10 mirrored at $8000/$C000,
        // read from $8005 returns byte at $8000 (0xA0) because DIP switches are 0.
        assert_eq!(cart.write_cpu(0x80ca, 0x89, 0), None);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        assert_eq!(cart.peek_cpu(0x8005, 0), CpuReadResult::Driven(0xa0));
        assert_eq!(cart.peek_cpu(0xc005, 0), CpuReadResult::Driven(0xa0));
        assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 9);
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
    assert_eq!(restored.machine().cart.mirroring(), Mirroring::Horizontal);
    assert_eq!(
        restored.machine().cart.peek_cpu(0x8005, 0),
        CpuReadResult::Driven(0xa0)
    );
    assert_eq!(restored.machine().cart.peek_ppu(0x0000, &CIRAM), 9);
}
