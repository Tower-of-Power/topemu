// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_state::StateError;

use super::{CpuReadResult, Mirroring, Nes, NesBoardTrait, NesConfig};
use super::{prelude::*, tests::tamper};
use crate::System;

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const PRG_16K: usize = 0x4000;
const CIRAM: [u8; 2048] = [0; 2048];

fn mapper167_image() -> Vec<u8> {
    let prg_16k = 64usize; // 1 MiB (64 x 16 KiB)
    let prg = prg_16k * PRG_16K;
    let mut rom = vec![0; 16 + prg];
    rom[..4].copy_from_slice(b"NES\x1a");
    rom[4] = 64;
    rom[5] = 0;
    let [low, high] = 167u16.to_le_bytes();
    rom[6] = low << 4;
    rom[7] = (low & 0xf0) | 8; // NES 2.0
    rom[8] = high;
    rom[10] = 0x07; // 8 KiB volatile PRG-RAM
    rom[11] = 0x07; // 8 KiB CHR-RAM
    for (bank_idx, bank) in rom[16..].chunks_exact_mut(PRG_16K).enumerate() {
        bank.fill(u8::try_from(bank_idx).unwrap());
    }
    rom
}

fn boot(rom: &[u8]) -> System<Nes> {
    System::nes_power_on_ines(NesConfig::ntsc(), rom, INSTANCE).unwrap()
}

#[test]
fn mapper_167_modes_xor_mirroring_ram_and_state() {
    let rom = mapper167_image();
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        let mut ciram = CIRAM;

        // Cold state: mode 0, bank 0 at $8000, fixed bank $20 at $C000, Horizontal mirroring.
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(0));
        assert_eq!(cart.peek_cpu(0xc000, 0), CpuReadResult::Driven(0x20));

        // 8 KiB PRG-RAM and 8 KiB CHR-RAM.
        assert_eq!(cart.write_cpu(0x6000, 0x3c, 0), None);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0x3c));
        cart.write_ppu(0x0020, 0x91, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x0020, &ciram), 0x91);

        // Mode 0 with XOR: reg0=0x11 (F=1, N=1 Vertical), reg1=0x00 (f=0, MM=0),
        // reg2=0x0f, reg3=0x05 -> inner = 0x0a, outer = 0x20 -> bank 0x2a.
        assert_eq!(cart.write_cpu(0x8000, 0x11, 0), None);
        assert_eq!(cart.write_cpu(0xa000, 0x00, 0), None);
        assert_eq!(cart.write_cpu(0xc000, 0x0f, 0), None);
        assert_eq!(cart.write_cpu(0xe000, 0x05, 0), None);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(0x2a));
        assert_eq!(cart.peek_cpu(0xc000, 0), CpuReadResult::Driven(0x20));

        // Mode 1 (reverse UNROM) with f=1 cancelling F=1: bank = 0x0a, $8000 fixed to $1F.
        assert_eq!(cart.write_cpu(0xa000, 0x14, 0), None);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(0x1f));
        assert_eq!(cart.peek_cpu(0xc000, 0), CpuReadResult::Driven(0x0a));

        // Modes 2 and 3 (swapped NROM-256): $8000 = 0x0B, $C000 = 0x0A.
        assert_eq!(cart.write_cpu(0xa000, 0x18, 0), None);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(0x0b));
        assert_eq!(cart.peek_cpu(0xc000, 0), CpuReadResult::Driven(0x0a));
        assert_eq!(cart.write_cpu(0xa000, 0x1c, 0), None);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(0x0b));
        assert_eq!(cart.peek_cpu(0xc000, 0), CpuReadResult::Driven(0x0a));

        // Reset retains latches.
        cart.reset_m2_only();
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(0x0b));
        assert_eq!(cart.peek_cpu(0xc000, 0), CpuReadResult::Driven(0x0a));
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
    assert_eq!(restored.machine().cart.mirroring(), Mirroring::Vertical);
    assert_eq!(
        restored.machine().cart.peek_cpu(0x8000, 0),
        CpuReadResult::Driven(0x0b)
    );
    assert_eq!(
        restored.machine().cart.peek_cpu(0xc000, 0),
        CpuReadResult::Driven(0x0a)
    );
}
