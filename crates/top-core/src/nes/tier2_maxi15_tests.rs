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

/// Synthetic NES 2.0 mapper 234 image: 512 KiB PRG-ROM (16 x 32 KiB) and
/// 512 KiB CHR-ROM (64 x 8 KiB). Every 32 KiB PRG bank carries its bank byte at
/// offset 0 and defaults to `0xff` elsewhere so bus-conflict writes can be
/// targeted explicitly by writing `0xff` or a masked byte at known offsets.
fn maxi15_image(header_horizontal: bool) -> Vec<u8> {
    let prg_16k = 32usize;
    let chr_8k = 64usize;
    let prg = prg_16k * 2 * PRG_8K;
    let chr = chr_8k * 8 * CHR_1K;
    let mut rom = vec![0; 16 + prg + chr];
    rom[..4].copy_from_slice(b"NES\x1a");
    rom[4] = 32;
    rom[5] = 64;
    let [low, high] = 234u16.to_le_bytes();
    rom[6] = (low << 4) | u8::from(!header_horizontal);
    rom[7] = (low & 0xf0) | 8;
    rom[8] = high;
    for (bank_idx, bank) in rom[16..16 + prg].chunks_exact_mut(4 * PRG_8K).enumerate() {
        bank.fill(0xff);
        bank[0] = u8::try_from(bank_idx).unwrap();
    }
    // Seed specific ROM values in 32 KiB bank 0 for read-triggered latch checks:
    // $FF80 -> 0x45 (O=1 NINA-03, block 5, V mirroring)
    rom[16 + 0x7f80] = 0x45;
    // $FF81 -> 0x83 (M=1 H mirroring, O=0 CNROM, block 3)
    rom[16 + 0x7f81] = 0x83;
    // $FF9F -> 0xC2 (M=1 H, O=1 NINA-03, block 2)
    rom[16 + 0x7f9f] = 0xc2;
    // $FFE8 -> 0x71 (cCC=7, P=1)
    rom[16 + 0x7fe8] = 0x71;
    // $FFF8 -> 0x20 (cCC=2, P=0) — verifies Mesen2's inclusive upper bound.
    rom[16 + 0x7ff8] = 0x20;
    // Every 8 KiB CHR bank carries its bank index.
    for (bank_idx, bank) in rom[16 + prg..].chunks_exact_mut(8 * CHR_1K).enumerate() {
        bank.fill(u8::try_from(bank_idx).unwrap());
    }
    rom
}

fn boot(rom: &[u8]) -> System<Nes> {
    System::nes_power_on_ines(NesConfig::ntsc(), rom, INSTANCE).unwrap()
}

fn chr_bank_8k(cart: &NesBoard) -> u8 {
    cart.peek_ppu(0x0000, &CIRAM)
}

#[test]
fn mapper_234_cold_state_overrides_header_mirroring() {
    let rom = maxi15_image(true);
    let sys = boot(&rom);
    let cart = &sys.machine().cart;
    assert_eq!(cart.mirroring(), Mirroring::Vertical);
    assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(0));
    assert_eq!(chr_bank_8k(cart), 0);
}

#[test]
fn mapper_234_cnrom_mode_read_latch_lockout_and_reset() {
    let rom = maxi15_image(false);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;

        // Reading $FF81 latches 0x83 from ROM: M=1 (H), O=0 (CNROM), block=3.
        // The read itself observes the previous bank's byte before switching.
        assert_eq!(cart.read_cpu(0xff81, 0, 0), CpuReadResult::Driven(0x83));
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(3));
        assert_eq!(chr_bank_8k(cart), 3 << 2);

        // Outer register is locked because outer & $3F != 0; another write/read is ignored.
        assert_eq!(cart.write_cpu(0xff80, 0x00, 0), None);
        assert_eq!(cart.read_cpu(0xff80, 0, 0), CpuReadResult::Driven(0xff));
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(3));

        // Inner register remains modifiable even after outer lock.
        // Write 0x31 at $FFE8 (ROM holds 0xff here in bank 3, no masking change).
        assert_eq!(cart.write_cpu(0xffe8, 0x31, 0), None);
        // In CNROM mode PRG stays at block 3; CHR selects (3 << 2) | (3 & 3) = 15.
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(3));
        assert_eq!(chr_bank_8k(cart), (3 << 2) | 3);

        // Console reset clears both registers and restores Vertical mirroring.
        cart.reset_m2_only();
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(0));
        assert_eq!(chr_bank_8k(cart), 0);
    });
}

#[test]
fn mapper_234_nina03_mode_bus_conflicts_and_upper_bound() {
    let rom = maxi15_image(false);
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;

        // Write 0xFF to $FF80 while bank 0 ROM holds 0x45: bus conflict yields 0x45.
        // M=0 (V), O=1 (NINA-03), block=5 (BBB=0b010, b=1 ignored in PRG).
        assert_eq!(cart.write_cpu(0xff80, 0xff, 0), None);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(4));
        assert_eq!(chr_bank_8k(cart), (5 << 2) & 0x38);

        // Reset and test NINA-03 inner bank switching via read of $FF9F and writes.
        cart.reset_m2_only();
        assert_eq!(cart.read_cpu(0xff9f, 0, 0), CpuReadResult::Driven(0xc2));
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        // outer=0xC2 -> NINA-03, (outer & 0x0E)=2, ((outer << 2) & 0x38)=8.
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(2));
        assert_eq!(chr_bank_8k(cart), 8);

        // Write inner 0x71 (cCC=7, P=1) -> PRG = 2|1 = 3, CHR = 8|7 = 15.
        assert_eq!(cart.write_cpu(0xffe8, 0x71, 0), None);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(3));
        assert_eq!(chr_bank_8k(cart), 15);

        // Inclusive upper bound $FFF8 updates inner register (single-source Mesen2).
        assert_eq!(cart.write_cpu(0xfff8, 0x20, 0), None);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(2));
        assert_eq!(chr_bank_8k(cart), 8 | 2);

        // Peek must not trigger latching.
        cart.reset_m2_only();
        assert_eq!(cart.peek_cpu(0xff81, 0), CpuReadResult::Driven(0x83));
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(0));
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
    });
}

#[test]
fn mapper_234_savestate_round_trip() {
    let rom = maxi15_image(true);
    let mut source = boot(&rom);
    tamper(&mut source, |m| {
        let cart = &mut m.cart;
        assert_eq!(cart.read_cpu(0xff9f, 0, 0), CpuReadResult::Driven(0xc2));
        assert_eq!(cart.write_cpu(0xffe8, 0x71, 0), None);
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
        CpuReadResult::Driven(3)
    );
    assert_eq!(chr_bank_8k(&restored.machine().cart), 15);
}
