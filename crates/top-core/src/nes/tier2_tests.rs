// SPDX-License-Identifier: MPL-2.0
mod bank_wiring;
mod datach;
mod event2;
mod huang;
mod jy_company;
mod karaoke;
mod mmc3_variants;
mod noraebang;
mod oeka;
mod qta;
mod simple_latches;
mod three_d_block;
mod unlicensed_tranche6;
mod wired_boards;

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_cart::nes::tier2::{Tier2NametableTarget, Tier2State};
use top_state::{Pod, StateError, StateHash, file, xxh64};

use super::{
    CpuReadResult, Mirroring, Nes, NesBoard, NesBoardTrait, NesCartState, NesConfig,
    cheats::prg_ram_range, ppu_view::chr_bank_map,
};
use super::{prelude::*, tests::tamper};
use crate::{System, Time};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const PRG_BANK: usize = 0x2000;
const CHR_BANK: usize = 0x0400;
const CIRAM: [u8; 2048] = [0; 2048];

struct Image {
    mapper: u16,
    submapper: u8,
    prg_16k: u8,
    chr_8k: u8,
    prg_memory: u8,
    chr_ram: u8,
}

impl Image {
    fn bytes(&self) -> Vec<u8> {
        let prg = usize::from(self.prg_16k) * 2 * PRG_BANK;
        let chr = usize::from(self.chr_8k) * 8 * CHR_BANK;
        let mut rom = vec![0; 16 + prg + chr];
        rom[..4].copy_from_slice(b"NES\x1a");
        rom[4] = self.prg_16k;
        rom[5] = self.chr_8k;
        let [low, high] = self.mapper.to_le_bytes();
        rom[6] = (low << 4) | if self.prg_memory & 0xf0 != 0 { 2 } else { 0 };
        rom[7] = (low & 0xf0) | 8;
        rom[8] = (self.submapper << 4) | high;
        rom[10] = self.prg_memory;
        rom[11] = self.chr_ram;
        for (index, bank) in rom[16..16 + prg].chunks_exact_mut(PRG_BANK).enumerate() {
            bank.fill(0xff);
            bank[1] = u8::try_from(index).unwrap();
        }
        for (index, bank) in rom[16 + prg..].chunks_exact_mut(CHR_BANK).enumerate() {
            bank.fill(u8::try_from(index % 256).unwrap());
        }
        rom
    }
}

fn boot(rom: &[u8]) -> System<Nes> {
    System::nes_power_on_ines(NesConfig::ntsc(), rom, INSTANCE).unwrap()
}

fn write(cart: &mut NesBoard, addr: u16, value: u8) {
    assert_eq!(cart.write_cpu(addr, value, 0), None);
}

fn assert_prg(cart: &NesBoard, addr: u16, page: u8) {
    assert_eq!(
        cart.prg_rom_offset(addr),
        Some(usize::from(page) * PRG_BANK + (usize::from(addr) & (PRG_BANK - 1)))
    );
    assert_eq!(
        cart.prg_rom_byte(usize::from(page) * PRG_BANK + 1),
        Some(page)
    );
    assert_eq!(cart.peek_cpu(addr, 0), CpuReadResult::Driven(page));
}

fn digest(sys: &mut System<Nes>) -> StateHash {
    let (mut scratch, mut cache) = sys.hash_tools();
    sys.state_hash(&mut scratch, &mut cache).unwrap()
}

fn round_trip_and_refuse_corruption(source: &mut System<Nes>, rom: &[u8]) {
    let cart = &source.machine().cart;
    assert_eq!(
        cart.validate_expansion_sample(1, &cart.save_state()),
        Err(StateError::InvalidScalar)
    );
    let mut tools = source.nes_file_tools().unwrap();
    let mut image = vec![0; tools.size_bound()];
    let len = source.nes_save_file(&mut image, &mut tools).unwrap();
    image.truncate(len);
    let mut restored = boot(rom);
    restored.nes_load_file(&image, &mut tools).unwrap();
    let expected = digest(source);
    assert_eq!(digest(&mut restored), expected);

    let frame = image
        .windows(9)
        .position(|bytes| bytes == b"NESC\x03\x00\x00\x00\x01")
        .unwrap();
    let end = frame + 23 + NesCartState::FILE_LEN;
    image[end - Tier2State::FILE_LEN + 7] = 0xff;
    let checksum = xxh64(0, &image[frame..end]);
    image[end..end + 8].copy_from_slice(&checksum.to_be_bytes());
    assert_eq!(
        restored.nes_load_file(&image, &mut tools),
        Err(file::Error::Scalar(StateError::InvalidScalar))
    );
    assert_eq!(digest(&mut restored), expected);

    let mut positional = vec![0; source.nes_positional_len()];
    let mut scratch = source.state_scratch();
    source.nes_encode(&mut positional, &mut scratch).unwrap();
    restored.nes_decode(&positional, &mut scratch).unwrap();
    assert_eq!(digest(&mut restored), expected);

    let header = 4 + 2 + 4 + 4 + 8 + 16 + 1 + 8;
    let offset = header + super::state::NesScalars::CART_OFFSET + NesCartState::WIRE_LEN
        - Tier2State::WIRE_LEN;
    positional[offset] = 0xff;
    assert_eq!(
        restored.nes_decode(&positional, &mut scratch),
        Err(StateError::InvalidScalar)
    );
    assert_eq!(restored.cut(), Time::nes(0));
    assert_eq!(digest(&mut restored), expected);
}

macro_rules! board_case {
    ($name:ident, ($mapper:literal, $sub:literal, $prg:literal, $chr:literal, $wram:literal, $cram:literal), |$cart:ident| $body:block) => {
        #[test]
        fn $name() {
            let rom = Image {
                mapper: $mapper,
                submapper: $sub,
                prg_16k: $prg,
                chr_8k: $chr,
                prg_memory: $wram,
                chr_ram: $cram,
            }
            .bytes();
            let mut sys = boot(&rom);
            tamper(&mut sys, |m| {
                let $cart = &mut m.cart;
                assert_eq!($cart.prg_rom_len(), usize::from(rom[4]) * 2 * PRG_BANK);
                assert_eq!($cart.prg_rom_offset(0x7fff), None);
                $body
            });
            round_trip_and_refuse_corruption(&mut sys, &rom);
        }
    };
}

board_case!(
    mapper_016_fcg_register_window,
    (16, 4, 16, 4, 0, 0),
    |cart| {
        write(cart, 0x8008, 3);
        assert_prg(cart, 0x8001, 0);
        write(cart, 0x6008, 3);
        assert_prg(cart, 0x8001, 6);
        write(cart, 0x600b, 1);
        write(cart, 0x600a, 1);
        cart.tick_m2(1);
        assert!(!cart.irq_asserted());
        cart.tick_m2(2);
        assert!(cart.irq_asserted());
    }
);

board_case!(
    mapper_159_bandai_chr_irq,
    (159, 0, 16, 4, 0x10, 0),
    |cart| {
        write(cart, 0x8000, 19);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 19);
        write(cart, 0x8009, 3);
        assert_eq!(cart.mirroring(), Mirroring::OneScreenHigh);
        write(cart, 0x800a, 1);
        cart.tick_m2(1);
        assert!(cart.irq_asserted());
    }
);

board_case!(
    mapper_153_outer_and_gated_ram,
    (153, 0, 32, 0, 0x70, 7),
    |cart| {
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
        assert_eq!(prg_ram_range(cart), None);
        write(cart, 0x800d, 0x20);
        write(cart, 0x6000, 0x39);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0x39));
        assert!(cart.nvram_dirty());
        write(cart, 0x8007, 1);
        write(cart, 0x8008, 1);
        assert_prg(cart, 0x8001, 34);
        assert_prg(cart, 0xc001, 62);
        write(cart, 0x800d, 0);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
    }
);

board_case!(
    mapper_118_txsrom_live_ciram_route,
    (118, 0, 8, 16, 7, 0),
    |cart| {
        let mut ciram = CIRAM;
        write(cart, 0x8001, 0x82);
        cart.write_ppu(0x2400, 0x37, &mut ciram, 0);
        assert_eq!(ciram[0x400], 0x37);
        assert_eq!(cart.peek_ppu(0, &ciram), 2);
        write(cart, 0x8000, 0x80);
        assert_eq!(cart.peek_ppu(0x2400, &ciram), 0);
        write(cart, 0xa001, 0x80);
        write(cart, 0x6000, 0x18);
        write(cart, 0xa001, 0xc0);
        write(cart, 0x6000, 0xff);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0x18));
    }
);

board_case!(mapper_119_tqrom_mixed_chr, (119, 0, 8, 8, 0, 7), |cart| {
    let mut ciram = CIRAM;
    write(cart, 0x8000, 2);
    write(cart, 0x8001, 0x47);
    cart.write_ppu(0x1000, 0xd7, &mut ciram, 0);
    assert_eq!(cart.peek_ppu(0x1000, &ciram), 0xd7);
    write(cart, 0x8001, 7);
    assert_eq!(cart.peek_ppu(0x1000, &ciram), 7);
    write(cart, 0x8001, 0x47);
});

board_case!(mapper_180_inverted_prg, (180, 2, 8, 0, 0, 7), |cart| {
    write(cart, 0x8001, 7); // Current ROM byte is zero.
    assert_prg(cart, 0xc001, 0);
    write(cart, 0x8000, 6);
    assert_prg(cart, 0x8001, 0);
    assert_prg(cart, 0xc001, 12);
});

board_case!(
    mapper_078_holy_diver_conflict,
    (78, 3, 8, 8, 0, 0),
    |cart| {
        write(cart, 0x8001, 0x2b);
        assert_prg(cart, 0x8001, 0);
        write(cart, 0x8000, 0x2b);
        assert_prg(cart, 0x8001, 6);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 16);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
    }
);

board_case!(
    mapper_028_action53_chr_writes,
    (28, 0, 16, 0, 0, 9),
    |cart| {
        assert_prg(cart, 0xc001, 30);
        let mut ciram = CIRAM;
        write(cart, 0x5000, 0);
        write(cart, 0x8000, 0x12);
        cart.write_ppu(0, 0x31, &mut ciram, 0);
        assert_eq!(cart.mirroring(), Mirroring::OneScreenHigh);
        write(cart, 0x8000, 0);
        assert_eq!(cart.peek_ppu(0, &ciram), 0);
        write(cart, 0x8000, 2);
        assert_eq!(cart.peek_ppu(0, &ciram), 0x31);
    }
);

board_case!(
    mapper_018_jaleco_nibbles_irq_width,
    (18, 0, 16, 8, 7, 0),
    |cart| {
        write(cart, 0x9000, 5);
        assert_prg(cart, 0xc001, 5);
        write(cart, 0xa000, 3);
        write(cart, 0xa001, 2);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 35);
        write(cart, 0xe000, 1);
        write(cart, 0xe001, 0x0f);
        write(cart, 0xf000, 0);
        write(cart, 0xf001, 9);
        cart.tick_m2(1);
        assert!(cart.irq_asserted());
    }
);

board_case!(mapper_032_irem_prg_swap, (32, 0, 8, 8, 7, 0), |cart| {
    write(cart, 0x8abc, 3);
    write(cart, 0x9000, 3);
    assert_prg(cart, 0x8001, 14);
    assert_prg(cart, 0xc001, 3);
    assert_eq!(cart.mirroring(), Mirroring::Horizontal);
});

board_case!(mapper_033_taito_2k_chr, (33, 0, 8, 8, 0, 0), |cart| {
    write(cart, 0xc002, 7);
    assert_eq!(cart.peek_ppu(0x0400, &CIRAM), 15);
    write(cart, 0x8000, 4);
    assert_prg(cart, 0x8001, 4);
    assert_eq!(cart.mirroring(), Mirroring::Vertical);
});

board_case!(mapper_048_tc0690_delayed_irq, (48, 1, 8, 8, 0, 0), |cart| {
    write(cart, 0xc000, 0);
    write(cart, 0xc001, 0);
    write(cart, 0xc002, 0);
    for cycle in 0..3 {
        cart.tick_m2(cycle);
    }
    cart.observe_ppu_addr(0x1000, 3);
    for cycle in 3..8 {
        cart.tick_m2(cycle);
        assert!(!cart.irq_asserted());
    }
    cart.tick_m2(8);
    assert!(cart.irq_asserted());
    write(cart, 0xc003, 0);
    assert!(!cart.irq_asserted());
});

board_case!(mapper_064_rambo_modes, (64, 0, 8, 8, 0, 0), |cart| {
    write(cart, 0x8000, 15);
    write(cart, 0x8001, 7);
    assert_prg(cart, 0xc001, 7);
    write(cart, 0x8000, 0x40);
    assert_prg(cart, 0x8001, 7);
    write(cart, 0xc000, 0);
    write(cart, 0xc001, 1);
    write(cart, 0xe001, 0);
    for cycle in 0..4 {
        cart.tick_m2(cycle);
        assert!(!cart.irq_asserted());
    }
    cart.tick_m2(4);
    assert!(cart.irq_asserted());
});

board_case!(mapper_065_irem_one_shot, (65, 0, 6, 8, 0, 0), |cart| {
    // The power-on bank latch contains $FE, which wraps to page 2.
    assert_prg(cart, 0xc001, 2);
    write(cart, 0xc000, 6);
    assert_prg(cart, 0xc001, 6);
    write(cart, 0x9006, 2);
    write(cart, 0x9004, 0);
    write(cart, 0x9003, 0x80);
    cart.tick_m2(1);
    assert!(!cart.irq_asserted());
    cart.tick_m2(2);
    assert!(cart.irq_asserted());
});

board_case!(
    mapper_068_sunsoft4_rom_nametables,
    (68, 1, 16, 32, 7, 0),
    |cart| {
        write(cart, 0xc000, 1);
        write(cart, 0xd000, 2);
        write(cart, 0xe000, 0x10);
        assert_eq!(cart.peek_ppu(0x2800, &CIRAM), 129);
        assert_eq!(cart.peek_ppu(0x2400, &CIRAM), 130);
        write(cart, 0xf000, 0x11);
        assert_eq!(cart.prg_rom_offset(0x8001), None);
        write(cart, 0x6000, 0x5c);
        assert_prg(cart, 0x8001, 18);
        assert_eq!(prg_ram_range(cart), None);
    }
);

board_case!(
    mapper_067_sunsoft3_bank_registers,
    (67, 0, 8, 16, 0, 0),
    |cart| {
        assert_prg(cart, 0x8001, 0);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
        // Data bits 7-6 have no CHR bank pin.
        for (addr, value) in [
            (0x8800, 0x03),
            (0x9fff, 0xc5),
            (0xa800, 0x3f),
            (0xbfff, 0x51),
        ] {
            write(cart, addr, value);
        }
        write(cart, 0xf800, 0xf5);
        write(cart, 0xe800, 0xfe);
        // Acknowledge addresses (A11 low) and one below $8000 change no bank.
        for addr in [0x8000, 0x97ff, 0xa000, 0xb7ff, 0xe000, 0xf7ff, 0x7800] {
            write(cart, addr, 0);
        }
        for (addr, page) in [
            (0x0000, 6),
            (0x0400, 7),
            (0x0800, 10),
            (0x0c00, 11),
            (0x1000, 126),
            (0x1400, 127),
            (0x1800, 34),
            (0x1c00, 35),
        ] {
            assert_eq!(cart.peek_ppu(addr, &CIRAM), page);
        }
        assert_prg(cart, 0x8001, 10);
        assert_prg(cart, 0xa001, 11);
        assert_prg(cart, 0xc001, 14);
        assert_prg(cart, 0xe001, 15);
        assert_eq!(cart.mirroring(), Mirroring::OneScreenLow);
        for (value, mirroring) in [
            (0, Mirroring::Vertical),
            (3, Mirroring::OneScreenHigh),
            (1, Mirroring::Horizontal),
        ] {
            write(cart, 0xefff, value);
            assert_eq!(cart.mirroring(), mirroring);
        }
    }
);

board_case!(
    mapper_067_sunsoft3_wraps_small_roms,
    (67, 0, 2, 2, 0, 0),
    |cart| {
        write(cart, 0xf800, 5);
        assert_prg(cart, 0x8001, 2);
        assert_prg(cart, 0xc001, 2);
        write(cart, 0x8800, 0x3f);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 14);
    }
);

board_case!(
    mapper_067_sunsoft3_prg_latch_has_four_bank_bits,
    (67, 0, 16, 16, 0, 0),
    |cart| {
        write(cart, 0xf800, 0x1e);
        assert_prg(cart, 0x8001, 28);
        assert_prg(cart, 0xc001, 30);
    }
);

fn sunsoft3_raise_irq(cart: &mut NesBoard) {
    write(cart, 0xd800, 0);
    write(cart, 0xc800, 0);
    write(cart, 0xc800, 0);
    write(cart, 0xd800, 0x10);
    cart.tick_m2(0);
    assert!(cart.irq_asserted());
}

board_case!(
    mapper_067_sunsoft3_irq_fires_once_on_wrap,
    (67, 0, 8, 16, 0, 0),
    |cart| {
        // High byte, then low byte: $0102.
        write(cart, 0xc800, 1);
        write(cart, 0xcfff, 2);
        // Only bit 4 enables the counter.
        write(cart, 0xd800, 0xef);
        for cycle in 0..0x200 {
            cart.tick_m2(cycle);
        }
        write(cart, 0xdfff, 0x10);
        for cycle in 0..0x100 {
            cart.tick_m2(cycle);
        }
        // A pause keeps the count.
        write(cart, 0xd800, 0);
        for cycle in 0..0x200 {
            cart.tick_m2(cycle);
        }
        write(cart, 0xd800, 0x10);
        cart.tick_m2(0);
        cart.tick_m2(1);
        assert!(!cart.irq_asserted());
        cart.tick_m2(2);
        assert!(cart.irq_asserted());
        write(cart, 0x8000, 0);
        // The wrap paused the counter, so a full period raises nothing.
        for cycle in 0..0x1_0001 {
            cart.tick_m2(cycle);
        }
        assert!(!cart.irq_asserted());
        // It stopped at $FFFF.
        write(cart, 0xd800, 0x10);
        for cycle in 0..0xffff {
            cart.tick_m2(cycle);
        }
        assert!(!cart.irq_asserted());
        cart.tick_m2(0);
        assert!(cart.irq_asserted());
    }
);

board_case!(
    mapper_067_sunsoft3_irq_acknowledge_decode,
    (67, 0, 8, 16, 0, 0),
    |cart| {
        for block in 8..=15_u16 {
            for offset in [0, 0x7ff] {
                sunsoft3_raise_irq(cart);
                write(cart, (block << 12) | offset, 0xff);
                assert!(!cart.irq_asserted());
            }
        }
        sunsoft3_raise_irq(cart);
        for block in 8..=15_u16 {
            write(cart, (block << 12) | 0x0800, 0);
        }
        write(cart, 0x7000, 0);
        assert!(cart.irq_asserted());
    }
);

board_case!(
    mapper_067_sunsoft3_irq_load_toggle,
    (67, 0, 8, 16, 0, 0),
    |cart| {
        // The control write makes the second load start at the high byte again.
        write(cart, 0xc800, 0x12);
        write(cart, 0xd800, 0x10);
        write(cart, 0xc800, 0);
        write(cart, 0xc800, 2);
        cart.tick_m2(0);
        cart.tick_m2(1);
        assert!(!cart.irq_asserted());
        // Each byte reaches the running counter: $0000 becomes $0100, one
        // cycle later $00FF becomes $0001.
        write(cart, 0xc800, 1);
        cart.tick_m2(2);
        write(cart, 0xc800, 1);
        cart.tick_m2(3);
        assert!(!cart.irq_asserted());
        cart.tick_m2(4);
        assert!(cart.irq_asserted());
        // Keep a half-loaded counter and a raised IRQ for the savestate check.
        write(cart, 0xc800, 0x34);
    }
);

#[test]
fn mapper_067_refuses_hardware_the_chip_cannot_address() {
    use top_cart::nes::{
        container::HardwareFields,
        loader::{GeometryError, LoadError, load},
    };

    let refusal = |submapper, prg_16k, chr_8k, prg_memory, chr_ram| {
        let rom = Image {
            mapper: 67,
            submapper,
            prg_16k,
            chr_8k,
            prg_memory,
            chr_ram,
        }
        .bytes();
        load(&rom, &HardwareFields::default()).err()
    };
    assert_eq!(refusal(0, 16, 16, 0, 0), None);
    assert_eq!(
        refusal(1, 8, 16, 0, 0),
        Some(LoadError::UnsupportedSubmapper {
            mapper: 67,
            submapper: 1
        })
    );
    assert_eq!(
        refusal(0, 17, 16, 0, 0),
        Some(LoadError::Geometry(GeometryError::PrgRom {
            bytes: 17 * 0x4000
        }))
    );
    assert_eq!(
        refusal(0, 8, 17, 0, 0),
        Some(LoadError::Geometry(GeometryError::ChrRom {
            bytes: 17 * 0x2000
        }))
    );
    assert_eq!(
        refusal(0, 8, 0, 0, 7),
        Some(LoadError::Geometry(GeometryError::ChrRom { bytes: 0 }))
    );
    assert_eq!(
        refusal(0, 8, 16, 7, 0),
        Some(LoadError::Geometry(GeometryError::PrgMemory {
            ram: 0x2000,
            nvram: 0
        }))
    );
}

board_case!(
    mapper_070_bandai_fixed_mirroring,
    (70, 0, 8, 16, 0, 0),
    |cart| {
        write(cart, 0x8000, 0xa3);
        assert_prg(cart, 0x8001, 4);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 24);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
    }
);

board_case!(
    mapper_152_bandai_one_screen,
    (152, 0, 8, 16, 0, 0),
    |cart| {
        write(cart, 0x8000, 0xb1);
        assert_prg(cart, 0x8001, 6);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 8);
        assert_eq!(cart.mirroring(), Mirroring::OneScreenHigh);
    }
);

board_case!(
    mapper_075_vrc1_chr_high_bits,
    (75, 0, 8, 16, 0, 0),
    |cart| {
        write(cart, 0x9000, 6);
        write(cart, 0xf000, 1);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 64);
        assert_eq!(cart.peek_ppu(0x1000, &CIRAM), 68);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
    }
);

fn vrc3_latch(cart: &mut NesBoard, value: u16) {
    for (addr, shift) in [(0x8000, 0), (0x9000, 4), (0xa000, 8), (0xb000, 12)] {
        // D7-D4 are not connected.
        write(
            cart,
            addr,
            0xf0 | u8::try_from((value >> shift) & 15).unwrap(),
        );
    }
}

fn vrc3_counter(cart: &NesBoard) -> u16 {
    let NesBoard::Tier2(board) = cart else {
        panic!("expected a tier-2 board");
    };
    board.debug_snapshot().irq.unwrap().counter
}

board_case!(mapper_073_vrc3_banks_and_ram, (73, 0, 8, 0, 7, 7), |cart| {
    let mut ciram = CIRAM;
    assert_prg(cart, 0x8001, 0);
    assert_prg(cart, 0xa001, 1);
    assert_prg(cart, 0xc001, 14);
    assert_prg(cart, 0xe001, 15);
    // Only D2-D0 select the bank, over the whole 4 KiB register block.
    write(cart, 0xf000, 0xfb);
    assert_prg(cart, 0x8001, 6);
    assert_prg(cart, 0xa001, 7);
    assert_prg(cart, 0xc001, 14);
    write(cart, 0xffff, 5);
    assert_prg(cart, 0x8001, 10);
    // No other block reaches the bank latch.
    for addr in [
        0x7fff, 0x8000, 0x9000, 0xa000, 0xb000, 0xc000, 0xd000, 0xefff,
    ] {
        write(cart, addr, 0);
        assert_prg(cart, 0x8001, 10);
    }
    write(cart, 0x6000, 0x5a);
    write(cart, 0x7fff, 0xa5);
    assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0x5a));
    assert_eq!(cart.peek_cpu(0x7fff, 0), CpuReadResult::Driven(0xa5));
    assert_eq!(cart.peek_cpu(0x5fff, 0), CpuReadResult::OpenBus);
    cart.write_ppu(0x1fff, 0x3c, &mut ciram, 0);
    assert_eq!(cart.peek_ppu(0x1fff, &ciram), 0x3c);
    assert_eq!(cart.peek_ppu(0x0fff, &ciram), 0);
    assert_eq!(cart.mirroring(), Mirroring::Horizontal);
});

board_case!(mapper_073_vrc3_word_counter, (73, 0, 8, 0, 7, 7), |cart| {
    vrc3_latch(cart, 0xfffd);
    // Latch writes do not reach the counter, and it is still disabled.
    cart.tick_m2(0);
    assert_eq!(vrc3_counter(cart), 0);
    write(cart, 0xcfff, 0xfa);
    assert_eq!(vrc3_counter(cart), 0xfffd);
    cart.tick_m2(1);
    cart.tick_m2(2);
    assert_eq!(vrc3_counter(cart), 0xffff);
    assert!(!cart.irq_asserted());
    cart.tick_m2(3);
    assert!(cart.irq_asserted());
    assert_eq!(vrc3_counter(cart), 0xfffd);
    // The count goes on while the IRQ is pending.
    cart.tick_m2(4);
    assert!(cart.irq_asserted());
    assert_eq!(vrc3_counter(cart), 0xfffe);
    // An $E000 write has no effect.
    write(cart, 0xe000, 0x0f);
    assert!(cart.irq_asserted());
    assert_eq!(vrc3_counter(cart), 0xfffe);
    // A is clear, so the acknowledge also stops the counter.
    write(cart, 0xdfff, 0xff);
    assert!(!cart.irq_asserted());
    for cycle in 5..10 {
        cart.tick_m2(cycle);
    }
    assert!(!cart.irq_asserted());
    assert_eq!(vrc3_counter(cart), 0xfffe);
});

board_case!(
    mapper_073_vrc3_acknowledge_keeps_counting,
    (73, 0, 8, 0, 7, 7),
    |cart| {
        vrc3_latch(cart, 0xfffd);
        write(cart, 0xc000, 3);
        for round in 0..3 {
            for step in 0..3 {
                assert!(!cart.irq_asserted());
                cart.tick_m2(round * 3 + step);
            }
            assert!(cart.irq_asserted());
            write(cart, 0xd000, 0);
            assert_eq!(vrc3_counter(cart), 0xfffd);
        }
        // Without E, a control write acknowledges and leaves the counter alone.
        for cycle in 9..12 {
            cart.tick_m2(cycle);
        }
        cart.tick_m2(12);
        assert!(cart.irq_asserted());
        write(cart, 0xc000, 1);
        assert!(!cart.irq_asserted());
        cart.tick_m2(13);
        assert_eq!(vrc3_counter(cart), 0xfffe);
        // A was set, so the acknowledge enables the counter without a reload.
        write(cart, 0xd000, 0);
        cart.tick_m2(14);
        assert_eq!(vrc3_counter(cart), 0xffff);
    }
);

board_case!(mapper_073_vrc3_byte_counter, (73, 0, 8, 0, 7, 7), |cart| {
    vrc3_latch(cart, 0x12fe);
    write(cart, 0xc000, 6);
    assert_eq!(vrc3_counter(cart), 0x12fe);
    // The reload takes the latch value of its own cycle, low byte only.
    vrc3_latch(cart, 0x34fc);
    cart.tick_m2(0);
    assert_eq!(vrc3_counter(cart), 0x12ff);
    assert!(!cart.irq_asserted());
    cart.tick_m2(1);
    assert!(cart.irq_asserted());
    assert_eq!(vrc3_counter(cart), 0x12fc);
    // A control write with E set reloads all 16 bits in this mode too.
    write(cart, 0xc000, 6);
    assert!(!cart.irq_asserted());
    assert_eq!(vrc3_counter(cart), 0x34fc);
    // In 16-bit mode the same low-byte overflow carries and raises no IRQ.
    write(cart, 0xc000, 2);
    for cycle in 2..6 {
        cart.tick_m2(cycle);
    }
    assert!(!cart.irq_asserted());
    assert_eq!(vrc3_counter(cart), 0x3500);
});

board_case!(mapper_073_vrc3_console_reset, (73, 0, 8, 0, 7, 7), |cart| {
    write(cart, 0xf000, 3);
    write(cart, 0x6000, 0x5a);
    vrc3_latch(cart, 0xffff);
    write(cart, 0xc000, 3);
    cart.tick_m2(0);
    assert!(cart.irq_asserted());
    cart.reset_m2_only();
    assert!(!cart.irq_asserted());
    cart.tick_m2(1);
    assert_eq!(vrc3_counter(cart), 0);
    assert_prg(cart, 0x8001, 6);
    assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0x5a));
});

#[test]
fn mapper_073_wraps_small_roms_without_bus_conflicts_or_ram() {
    let mut rom = Image {
        mapper: 73,
        submapper: 0,
        prg_16k: 3,
        chr_8k: 0,
        prg_memory: 0,
        chr_ram: 7,
    }
    .bytes();
    rom[6] |= 1;
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        assert_prg(cart, 0xc001, 4);
        write(cart, 0xf000, 7);
        assert_prg(cart, 0x8001, 2);
        write(cart, 0xf000, 2);
        assert_prg(cart, 0x8001, 4);
        // PRG page 0 drives $00 at $8001: a bus conflict would clear the latch.
        write(cart, 0xf000, 0);
        assert_prg(cart, 0x8001, 0);
        write(cart, 0x8001, 0x0f);
        write(cart, 0xc000, 2);
        assert_eq!(vrc3_counter(cart), 0x000f);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        write(cart, 0x6000, 0x5a);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
    });
    round_trip_and_refuse_corruption(&mut sys, &rom);
}

#[test]
fn mapper_073_loader_memory_rules() {
    use top_cart::nes::{
        container::HardwareFields,
        loader::{GeometryError, Load, LoadError, load},
    };

    let image = |prg_16k, chr_8k, submapper, prg_memory, chr_ram| {
        Image {
            mapper: 73,
            submapper,
            prg_16k,
            chr_8k,
            prg_memory,
            chr_ram,
        }
        .bytes()
    };
    // An iNES 1.0 header cannot say that the board has RAM.
    for (flags, ram, nvram) in [(0, 8192, 0), (2, 0, 8192)] {
        let mut rom = image(8, 0, 0, 0, 0);
        rom[6] |= flags;
        rom[7] &= !8;
        let Load::Cartridge(cart) = load(&rom, &HardwareFields::default()).unwrap() else {
            panic!("expected iNES cartridge");
        };
        assert_eq!(cart.board.prg_ram_bytes.value, ram);
        assert_eq!(cart.board.prg_nvram_bytes.value, nvram);
        assert_eq!(cart.board.chr_ram_bytes.value, 8192);
        assert!(cart.to_tier2().is_ok());
    }
    assert!(matches!(
        load(&image(8, 0, 0, 6, 7), &HardwareFields::default()),
        Err(LoadError::Geometry(GeometryError::PrgMemory {
            ram: 4096,
            nvram: 0
        }))
    ));
    assert!(matches!(
        load(&image(16, 0, 0, 7, 7), &HardwareFields::default()),
        Err(LoadError::Geometry(GeometryError::PrgRom {
            bytes: 0x4_0000
        }))
    ));
    assert!(matches!(
        load(&image(8, 1, 0, 7, 0), &HardwareFields::default()),
        Err(LoadError::Geometry(GeometryError::ChrRom { bytes: 0x2000 }))
    ));
    assert!(matches!(
        load(&image(8, 0, 1, 7, 7), &HardwareFields::default()),
        Err(LoadError::UnsupportedSubmapper {
            mapper: 73,
            submapper: 1
        })
    ));
}

board_case!(mapper_079_ave_address_decode, (79, 0, 4, 8, 0, 0), |cart| {
    write(cart, 0x4000, 0x0b);
    assert_prg(cart, 0x8001, 0);
    write(cart, 0x5100, 0x0b);
    assert_prg(cart, 0x8001, 4);
    assert_eq!(cart.peek_ppu(0, &CIRAM), 24);
});

board_case!(
    mapper_148_rom_latch_and_bus_conflict,
    (148, 0, 4, 8, 0, 0),
    |cart| {
        // The latch is in ROM space, not at the Mapper 79 address.
        write(cart, 0x4100, 0x0f);
        assert_prg(cart, 0x8001, 0);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 0);
        // The high data bits are not connected.
        write(cart, 0x8000, 0xfd);
        assert_prg(cart, 0x8001, 4);
        assert_prg(cart, 0xe001, 7);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 40);
        assert_eq!(cart.peek_ppu(0x1c00, &CIRAM), 47);
        // PRG page 5 drives $05 at $A001: $0A AND $05 clears both fields.
        write(cart, 0xa001, 0x0a);
        assert_prg(cart, 0x8001, 0);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 0);
        // The whole ROM window decodes; page 3 drives $03 at $E001.
        write(cart, 0xe001, 0x0e);
        assert_prg(cart, 0x8001, 0);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 16);
        write(cart, 0xffff, 0x0f);
        assert_prg(cart, 0x8001, 4);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 56);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
    }
);

#[test]
fn mapper_148_conflict_samples_the_selected_bank_across_reset() {
    let mut rom = Image {
        mapper: 148,
        submapper: 0,
        prg_16k: 4,
        chr_8k: 8,
        prg_memory: 0,
        chr_ram: 0,
    }
    .bytes();
    // At the same CPU address, bank 0 lets D3 through and bank 1 pulls it low.
    rom[16 + 0x7fff] = 0x0b;
    rom[16 + 0xffff] = 0x06;
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        assert_eq!(&*cart.board_identity_bytes(), &[b'T', 148, 0, 0, 0, 1, 0]);
        assert_prg(cart, 0x8001, 0);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 0);
        // The last address below the ROM window must leave both banks alone.
        write(cart, 0x7fff, 0xff);
        assert_eq!(cart.peek_cpu(0xffff, 0), CpuReadResult::Driven(0x0b));
        assert_eq!(cart.peek_ppu(0, &CIRAM), 0);
        write(cart, 0xffff, 0xff);
        assert_prg(cart, 0x8001, 4);
        assert_eq!(cart.peek_ppu(0x1fff, &CIRAM), 31);
    });
    sys.nes_reset();
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        assert_prg(cart, 0x8001, 4);
        assert_eq!(cart.peek_ppu(0x1fff, &CIRAM), 31);
        write(cart, 0xffff, 0xfd);
        assert_prg(cart, 0x8001, 0);
        assert_eq!(cart.peek_ppu(0x1fff, &CIRAM), 39);
    });
}

#[test]
fn mapper_148_wraps_small_roms_and_keeps_the_mirroring_pads() {
    let mut rom = Image {
        mapper: 148,
        submapper: 0,
        prg_16k: 2,
        chr_8k: 2,
        prg_memory: 0,
        chr_ram: 0,
    }
    .bytes();
    rom[6] |= 1;
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        write(cart, 0x8000, 0x0f);
        assert_prg(cart, 0x8001, 0);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 8);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
    });
    round_trip_and_refuse_corruption(&mut sys, &rom);
}

fn assert_chip_read(cart: &NesBoard, addr: u16, value: u8, mask: u8) {
    assert_eq!(
        cart.peek_cpu(addr, 0),
        CpuReadResult::Partial { value, mask },
        "{addr:04x}"
    );
}

board_case!(
    mapper_083_banks_mirroring_and_ram,
    (83, 0, 16, 32, 0, 0),
    |cart| {
        // Mode 0: base bank, then the last bank of the 256 KiB block.
        assert_prg(cart, 0xe001, 31);
        write(cart, 0x8000, 5);
        assert_prg(cart, 0x8001, 10);
        assert_prg(cart, 0xa001, 11);
        assert_prg(cart, 0xc001, 30);
        write(cart, 0x8100, 0x08);
        assert_prg(cart, 0xc001, 10);
        assert_prg(cart, 0xe001, 11);
        for (addr, value) in [(0x8300, 3), (0x8301, 4), (0x8302, 0xe5), (0x8303, 7)] {
            write(cart, addr, value);
        }
        for mode in [0x10, 0x18] {
            write(cart, 0x8100, mode);
            for (addr, page) in [(0x8001, 3), (0xa001, 4), (0xc001, 5), (0xe001, 31)] {
                assert_prg(cart, addr, page);
            }
        }
        assert_eq!(cart.peek_cpu(0x6001, 0), CpuReadResult::OpenBus);
        write(cart, 0x8100, 0x20);
        assert_prg(cart, 0x6001, 7);
        for slot in 0..8u8 {
            write(cart, 0x8310 + u16::from(slot), 0xf0 + slot);
        }
        for slot in 0..8u8 {
            assert_eq!(cart.peek_ppu(u16::from(slot) << 10, &CIRAM), 0xf0 + slot);
        }
        for (mode, mirroring) in [
            (1, Mirroring::Horizontal),
            (2, Mirroring::OneScreenLow),
            (3, Mirroring::OneScreenHigh),
            (0, Mirroring::Vertical),
        ] {
            write(cart, 0x8100, mode);
            assert_eq!(cart.mirroring(), mirroring);
        }
        for index in 0..4u8 {
            write(cart, 0x5100 + u16::from(index), 0xa0 + index);
        }
        cart.reset_m2_only();
        for index in 0..4u8 {
            assert_eq!(
                cart.peek_cpu(0x5100 + u16::from(index), 0),
                CpuReadResult::Driven(0xa0 + index)
            );
        }
        assert_chip_read(cart, 0x5000, 0, 3);
        assert_eq!(cart.peek_cpu(0x4100, 0), CpuReadResult::OpenBus);
    }
);

board_case!(
    mapper_083_irq_counts_both_ways_and_from_a12,
    (83, 0, 16, 32, 0, 0),
    |cart| {
        // Without bit 7 of the mode register a load does not start the counter.
        write(cart, 0x8100, 0x40);
        write(cart, 0x8200, 1);
        write(cart, 0x8201, 0);
        cart.tick_m2(0);
        assert!(!cart.irq_asserted());
        write(cart, 0x8100, 0xc0);
        write(cart, 0x8200, 2);
        write(cart, 0x8201, 0);
        cart.tick_m2(0);
        assert!(!cart.irq_asserted());
        cart.tick_m2(0);
        assert!(cart.irq_asserted());
        // Only the low byte acknowledges, and counting has stopped.
        write(cart, 0x8201, 0);
        assert!(cart.irq_asserted());
        write(cart, 0x8200, 0xfe);
        assert!(!cart.irq_asserted());
        write(cart, 0x8100, 0x80);
        write(cart, 0x8201, 0xff);
        cart.tick_m2(0);
        assert!(!cart.irq_asserted());
        cart.tick_m2(0);
        assert!(cart.irq_asserted());
        // Rising edges of A12, not a level and not M2.
        write(cart, 0x8318, 0xff);
        write(cart, 0x8100, 0xc0);
        write(cart, 0x8200, 2);
        write(cart, 0x8201, 0);
        for addr in [0x0000, 0x1000, 0x1ff0, 0x0ff0] {
            cart.tick_m2(0);
            cart.observe_ppu_addr(addr, 0);
        }
        assert!(!cart.irq_asserted());
        cart.observe_ppu_addr(0x1000, 0);
        assert!(cart.irq_asserted());
    }
);

board_case!(
    mapper_083_1_two_kib_chr_banks,
    (83, 1, 16, 32, 0, 0),
    |cart| {
        for (addr, value) in [
            (0x8310, 1),
            (0x8311, 5),
            (0x8312, 0x40),
            (0x8316, 9),
            (0x8317, 0x0f),
        ] {
            write(cart, addr, value);
        }
        for (slot, page) in [2, 3, 10, 11, 18, 19, 30, 31].into_iter().enumerate() {
            let addr = u16::try_from(slot).unwrap() << 10;
            assert_eq!(cart.peek_ppu(addr, &CIRAM), page);
        }
    }
);

board_case!(
    mapper_083_2_multicart_and_banked_ram,
    (83, 2, 32, 32, 0x90, 0),
    |cart| {
        write(cart, 0x8000, 0x52);
        assert_prg(cart, 0x8001, 36);
        assert_prg(cart, 0xc001, 62);
        // The board forces RAM into the low window.
        write(cart, 0x8100, 0x20);
        write(cart, 0x6000, 0xaa);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0xaa));
        write(cart, 0x8000, 0x12);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0));
        write(cart, 0x8000, 0x52);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0xaa));
    }
);

board_case!(
    mapper_083_3_inner_block_is_128_kib,
    (83, 3, 16, 32, 0, 0),
    |cart| {
        write(cart, 0x8000, 1);
        assert_prg(cart, 0x8001, 2);
        assert_prg(cart, 0xe001, 15);
        write(cart, 0x8000, 9);
        assert_prg(cart, 0xc001, 30);
        write(cart, 0x8300, 0x15);
        write(cart, 0x8100, 0x10);
        assert_prg(cart, 0x8001, 21);
        assert_prg(cart, 0xe001, 31);
    }
);

board_case!(
    mapper_264_moved_address_lines,
    (264, 0, 32, 64, 0, 0),
    |cart| {
        write(cart, 0x8000, 0x19);
        assert_prg(cart, 0x8001, 50);
        assert_prg(cart, 0xe001, 63);
        // $8100 is the base register here, and $8400 is the mode register.
        write(cart, 0x8100, 0x12);
        assert_prg(cart, 0x8001, 36);
        assert_prg(cart, 0xc001, 46);
        write(cart, 0x8400, 0x11);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        write(cart, 0x8c00, 0x13);
        assert_prg(cart, 0x8001, 35);
        assert_prg(cart, 0xe001, 47);
        for (addr, value) in [(0x8c10, 1), (0x8c11, 5), (0x8c16, 0x89), (0x8c17, 0x0f)] {
            write(cart, addr, value);
        }
        for (slot, page) in [2, 3, 10, 11, 0x112, 0x113, 30, 31].into_iter().enumerate() {
            let addr = u16::try_from(slot).unwrap() << 10;
            assert_eq!(chr_page(cart, addr), Some(page));
        }
        write(cart, 0x5400, 0xa5);
        assert_eq!(cart.peek_cpu(0x5400, 0), CpuReadResult::Driven(0xa5));
        assert_chip_read(cart, 0x5100, 0, 3);
        write(cart, 0x8400, 0x80);
        write(cart, 0x8800, 0xff);
        write(cart, 0x8801, 0xff);
        cart.tick_m2(0);
        assert!(cart.irq_asserted());
        write(cart, 0x8800, 0);
        assert!(!cart.irq_asserted());
    }
);

board_case!(mapper_038_low_register, (38, 0, 8, 4, 0, 0), |cart| {
    write(cart, 0x7fff, 0xf6);
    assert_prg(cart, 0x8001, 8);
    assert_eq!(chr_page(cart, 0), Some(8));
    for addr in [0x6fff, 0x8000] {
        write(cart, addr, 0);
        assert_prg(cart, 0xe001, 11);
    }
});

board_case!(
    mapper_041_address_latch_and_gated_inner_bank,
    (41, 0, 16, 16, 0, 0),
    |cart| {
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        write(cart, 0x6029, 0);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        assert_prg(cart, 0x8001, 4);
        assert_eq!(chr_page(cart, 0), Some(32));
        // The inner register needs PRG bank 4 or above.
        write(cart, 0x8000, 3);
        assert_eq!(chr_page(cart, 0), Some(32));
        write(cart, 0x6004, 0);
        write(cart, 0x8000, 2);
        assert_prg(cart, 0x8001, 16);
        assert_eq!(chr_page(cart, 0x0400), Some(17));
        // The ROM byte is $10 here, so the bus conflict clears the bank.
        write(cart, 0x8001, 3);
        assert_eq!(chr_page(cart, 0), Some(0));
        write(cart, 0x8000, 2);
        write(cart, 0x67c9, 0);
        assert_prg(cart, 0x8001, 4);
        assert_eq!(chr_page(cart, 0), Some(48));
        write(cart, 0x6800, 0);
        assert_prg(cart, 0x8001, 4);
        cart.reset_m2_only();
        assert_prg(cart, 0x8001, 0);
        assert_eq!(chr_page(cart, 0), Some(0));
    }
);

board_case!(mapper_107_shared_register, (107, 0, 8, 16, 0, 0), |cart| {
    write(cart, 0x8001, 7);
    assert_prg(cart, 0x8001, 12);
    assert_eq!(chr_page(cart, 0), Some(56));
});

board_case!(mapper_133_sachen_latch, (133, 0, 4, 4, 0, 0), |cart| {
    write(cart, 0x5fff, 0xfe);
    assert_prg(cart, 0x8001, 4);
    assert_eq!(chr_page(cart, 0), Some(16));
    for addr in [0x4000, 0x6100, 0x8100] {
        write(cart, addr, 0);
        assert_prg(cart, 0x8001, 4);
    }
});

board_case!(mapper_143_protection_port, (143, 0, 1, 1, 0, 0), |cart| {
    assert_prg(cart, 0x8001, 0);
    assert_prg(cart, 0xe001, 1);
    assert_chip_read(cart, 0x4100, 0x3f, 0x3f);
    assert_chip_read(cart, 0x5fea, 0x15, 0x3f);
    assert_eq!(cart.peek_cpu(0x4000, 0), CpuReadResult::OpenBus);
    assert_eq!(cart.peek_cpu(0x6100, 0), CpuReadResult::OpenBus);
});

board_case!(
    mapper_144_rom_bit_0_wins_the_conflict,
    (144, 0, 8, 16, 0, 0),
    |cart| {
        // ROM bytes: $FF at $8000, the 8 KiB page number at $8001 and $A001.
        write(cart, 0x8000, 0x31);
        assert_prg(cart, 0x8001, 4);
        assert_eq!(chr_page(cart, 0), Some(24));
        write(cart, 0xa001, 0);
        assert_prg(cart, 0x8001, 4);
        assert_eq!(chr_page(cart, 0), Some(0));
        write(cart, 0x8001, 0xff);
        assert_prg(cart, 0x8001, 0);
    }
);

board_case!(mapper_145_chr_latch, (145, 0, 2, 2, 0, 0), |cart| {
    write(cart, 0x4100, 0x80);
    assert_eq!(chr_page(cart, 0), Some(8));
    write(cart, 0x8000, 0);
    assert_eq!(chr_page(cart, 0), Some(8));
    write(cart, 0x4100, 0x7f);
    assert_eq!(chr_page(cart, 0), Some(0));
});

board_case!(
    mapper_149_chr_latch_with_conflict,
    (149, 0, 2, 2, 0, 0),
    |cart| {
        write(cart, 0x8000, 0x80);
        assert_eq!(chr_page(cart, 0), Some(8));
        write(cart, 0x4100, 0);
        assert_eq!(chr_page(cart, 0), Some(8));
        write(cart, 0x8001, 0x80);
        assert_eq!(chr_page(cart, 0), Some(0));
    }
);

board_case!(mapper_193_tc112_banks, (193, 0, 8, 32, 0, 0), |cart| {
    assert_prg_pages(cart, [0, 13, 14, 15]);
    for (addr, value) in [
        (0x6000, 0x2b),
        (0x7ff9, 0x33),
        (0x6002, 0x81),
        (0x6003, 0xf5),
    ] {
        write(cart, addr, value);
    }
    assert_prg_pages(cart, [5, 13, 14, 15]);
    for (addr, page) in [
        (0, 40),
        (0xc00, 43),
        (0x1000, 50),
        (0x1400, 51),
        (0x1c00, 129),
    ] {
        assert_eq!(chr_page(cart, addr), Some(page));
    }
    write(cart, 0x6004, 1);
    assert_eq!(cart.mirroring(), Mirroring::Horizontal);
    write(cart, 0x6004, 0);
    assert_eq!(cart.mirroring(), Mirroring::Vertical);
});

board_case!(mapper_081_address_latch, (81, 0, 4, 4, 0, 0), |cart| {
    write(cart, 0x8009, 0xff);
    assert_prg_pages(cart, [4, 5, 6, 7]);
    assert_eq!(chr_page(cart, 0), Some(8));
    write(cart, 0x6000, 0);
    assert_prg(cart, 0x8001, 4);
    write(cart, 0xfff6, 0);
    assert_prg_pages(cart, [2, 3, 6, 7]);
    assert_eq!(chr_page(cart, 0), Some(16));
});

board_case!(
    mapper_190_two_prg_ranges_and_ram,
    (190, 0, 16, 16, 7, 0),
    |cart| {
        write(cart, 0x9fff, 0xfd);
        assert_prg_pages(cart, [10, 11, 0, 1]);
        write(cart, 0xdfff, 5);
        assert_prg_pages(cart, [26, 27, 0, 1]);
        write(cart, 0xe000, 0);
        assert_prg(cart, 0x8001, 26);
        write(cart, 0xbffe, 9);
        assert_eq!(chr_page(cart, 0x1000), Some(18));
        assert_eq!(chr_page(cart, 0x1400), Some(19));
        assert_eq!(chr_page(cart, 0x0800), Some(0));
        write(cart, 0x7fff, 0x5a);
        assert_eq!(cart.peek_cpu(0x7fff, 0), CpuReadResult::Driven(0x5a));
    }
);

board_case!(mapper_228_three_prg_chips, (228, 0, 96, 64, 0, 0), |cart| {
    // Chip 1, bank 5 twice, CHR bank 14.
    write(cart, 0xa963, 2);
    assert_eq!(cart.mirroring(), Mirroring::Horizontal);
    assert_prg_pages(cart, [74, 75, 74, 75]);
    assert_eq!(chr_page(cart, 0), Some(112));
    // Chip 3 is the third one in the image. Banks 4 and 5.
    write(cart, 0x9940, 0);
    assert_eq!(cart.mirroring(), Mirroring::Vertical);
    assert_prg_pages(cart, [136, 137, 138, 139]);
    // Chip 2 does not exist.
    write(cart, 0x9000, 0);
    assert_eq!(cart.prg_rom_offset(0x8000), None);
    assert_eq!(cart.peek_cpu(0xfffc, 0), CpuReadResult::OpenBus);
    cart.reset_m2_only();
    assert_prg_pages(cart, [0, 1, 2, 3]);
});

board_case!(
    mapper_246_registers_ram_and_forced_line,
    (246, 0, 32, 64, 0x50, 0),
    |cart| {
        assert_prg_pages(cart, [0, 0, 0, 63]);
        for (addr, value) in [(0x6000, 5), (0x6009, 6), (0x6012, 0x47), (0x601b, 9)] {
            write(cart, addr, value);
        }
        write(cart, 0x6020, 1);
        assert_prg_pages(cart, [5, 6, 7, 9]);
        for (addr, page) in [(0xffe3, 9), (0xffe4, 25), (0xffe8, 9), (0xfffc, 25)] {
            assert_eq!(
                cart.prg_rom_offset(addr),
                Some(page * PRG_BANK + usize::from(addr & 0x1fff))
            );
        }
        write(cart, 0x6006, 0x81);
        assert_eq!(chr_page(cart, 0x1400), Some(0x103));
        write(cart, 0x6800, 0xa5);
        assert_eq!(cart.peek_cpu(0x6800, 0), CpuReadResult::Driven(0xa5));
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
        assert_eq!(cart.peek_cpu(0x7000, 0), CpuReadResult::OpenBus);
    }
);

board_case!(
    mapper_250_registers_read_the_address_bus,
    (250, 0, 16, 16, 0, 0),
    |cart| {
        for (index, bank) in (0u16..).zip([2u16, 4, 6, 7, 8, 9, 5, 6]) {
            write(cart, 0x8000 | index, 0xff);
            write(cart, 0x8400 | bank, 0xff);
        }
        assert_prg_pages(cart, [5, 6, 30, 31]);
        assert_eq!(chr_page(cart, 0x0c00), Some(5));
        assert_eq!(chr_page(cart, 0x1c00), Some(9));
        write(cart, 0xa001, 0);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        write(cart, 0xa000, 0xff);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        // Latch 1, reload, enable: the second line asks.
        write(cart, 0xc001, 0);
        write(cart, 0xc400, 0);
        write(cart, 0xe400, 0);
        clock_a12(cart);
        assert!(!cart.irq_asserted());
        clock_a12(cart);
        assert!(cart.irq_asserted());
        write(cart, 0xe0ff, 0);
        assert!(!cart.irq_asserted());
    }
);

board_case!(
    mapper_132_txc_adder_and_banks,
    (132, 0, 4, 4, 0, 0),
    |cart| {
        assert_chip_read(cart, 0x4100, 0, 0x0f);
        // S reads back at once, P only after a load.
        write(cart, 0x4102, 0xfe);
        assert_chip_read(cart, 0x4100, 0x08, 0x0f);
        write(cart, 0x4100, 0xff);
        assert_chip_read(cart, 0x4103, 0x0e, 0x0f);
        assert_prg(cart, 0x8001, 0);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 0);
        write(cart, 0x8000, 0xff);
        assert_prg(cart, 0x8001, 4);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 16);
        // The three-bit adder wraps without a carry into S.
        write(cart, 0x4103, 1);
        write(cart, 0x4100, 0);
        assert_chip_read(cart, 0x4100, 0x0f, 0x0f);
        write(cart, 0x4100, 0);
        assert_chip_read(cart, 0x4100, 0x08, 0x0f);
        // The inverter acts on S at once and on P at the next load.
        write(cart, 0x4101, 0xff);
        assert_chip_read(cart, 0x4100, 0x00, 0x0f);
        write(cart, 0x4103, 0xfe);
        write(cart, 0x4100, 0);
        assert_chip_read(cart, 0x4100, 0x01, 0x0f);
        // Only A15-A13, A8, A1 and A0 are decoded.
        write(cart, 0x5f02, 0x05);
        assert_chip_read(cart, 0x5ffc, 0x09, 0x0f);
        write(cart, 0x4202, 0x0f);
        write(cart, 0x6102, 0x0f);
        assert_chip_read(cart, 0x4100, 0x09, 0x0f);
        assert_eq!(cart.peek_cpu(0x4200, 0), CpuReadResult::OpenBus);
        assert_eq!(cart.peek_cpu(0x6100, 0), CpuReadResult::OpenBus);
    }
);

board_case!(
    mapper_036_chip_prg_and_separate_chr_latch,
    (36, 0, 8, 16, 0, 0),
    |cart| {
        write(cart, 0x4200, 0xfb);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 88);
        write(cart, 0x4102, 0xef);
        write(cart, 0x4100, 0);
        assert_chip_read(cart, 0x4100, 0x20, 0x30);
        write(cart, 0xffff, 0);
        assert_prg(cart, 0x8001, 8);
        // V and C are on CPU D4.
        write(cart, 0x4101, 0xef);
        write(cart, 0x4100, 0);
        assert_chip_read(cart, 0x4100, 0x20, 0x30);
        write(cart, 0x4101, 0x10);
        write(cart, 0x4100, 0);
        assert_chip_read(cart, 0x4100, 0x10, 0x30);
        write(cart, 0x4103, 0x10);
        for value in [0x20, 0x30, 0x00] {
            write(cart, 0x4100, 0);
            assert_chip_read(cart, 0x4100, value, 0x30);
        }
        write(cart, 0x8000, 0xff);
        assert_prg(cart, 0x8001, 0);
        // $4300 reaches the chip and the CHR latch.
        write(cart, 0x4300, 0x05);
        assert_chip_read(cart, 0x4100, 0x10, 0x30);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 40);
        assert_eq!(cart.peek_cpu(0x4200, 0), CpuReadResult::OpenBus);
    }
);

board_case!(
    mapper_136_jv001_six_bit_chip,
    (136, 0, 4, 8, 0, 0),
    |cart| {
        // On this chip the high bits also wait for the load.
        write(cart, 0x4102, 0xff);
        assert_chip_read(cart, 0x4100, 0, 0x3f);
        write(cart, 0x4100, 0);
        assert_chip_read(cart, 0x4100, 0x3f, 0x3f);
        write(cart, 0x8000, 0);
        assert_prg(cart, 0x8001, 4);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 56);
        // The adder has four bits.
        write(cart, 0x4103, 1);
        write(cart, 0x4100, 0);
        assert_chip_read(cart, 0x4100, 0x30, 0x3f);
        write(cart, 0x4101, 1);
        assert_chip_read(cart, 0x4100, 0x00, 0x3f);
        // A load inverts the low four bits, a read the high two.
        write(cart, 0x4103, 0);
        write(cart, 0x4102, 0x15);
        write(cart, 0x4100, 0);
        assert_chip_read(cart, 0x4100, 0x2a, 0x3f);
        write(cart, 0x8000, 0);
        assert_prg(cart, 0x8001, 4);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 16);
    }
);

board_case!(
    mapper_147_jv001_on_the_high_data_lines,
    (147, 0, 8, 16, 0, 0),
    |cart| {
        // PRG bank 2 is bit 7, CHR bank 9 is bits 6 and 3.
        write(cart, 0x4102, 0xcb);
        assert_chip_read(cart, 0x4100, 0, 0xfc);
        write(cart, 0x4100, 0);
        assert_chip_read(cart, 0x4100, 0xc8, 0xfc);
        write(cart, 0x8000, 0);
        assert_prg(cart, 0x8001, 8);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 72);
        // V and C are on CPU D2.
        write(cart, 0x4103, 0xfb);
        write(cart, 0x4101, 0xfb);
        write(cart, 0x4100, 0);
        assert_chip_read(cart, 0x4100, 0xc8, 0xfc);
        write(cart, 0x4103, 4);
        write(cart, 0x4100, 0);
        assert_chip_read(cart, 0x4100, 0xcc, 0xfc);
        write(cart, 0x4101, 4);
        assert_chip_read(cart, 0x4100, 0x0c, 0xfc);
        write(cart, 0x8000, 0);
        assert_prg(cart, 0x8001, 12);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 72);
    }
);

board_case!(
    mapper_172_reversed_data_lines_and_mirroring,
    (172, 0, 2, 4, 0, 0),
    |cart| {
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        write(cart, 0x4102, 0x20);
        write(cart, 0x4100, 0);
        assert_chip_read(cart, 0x4100, 0x20, 0x3f);
        write(cart, 0x8000, 0);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 8);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        // V and C are on CPU D5.
        write(cart, 0x4101, 0x1f);
        assert_chip_read(cart, 0x4100, 0x20, 0x3f);
        write(cart, 0x4101, 0x20);
        assert_chip_read(cart, 0x4100, 0x23, 0x3f);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        write(cart, 0x4103, 0x20);
        write(cart, 0x4100, 0);
        assert_chip_read(cart, 0x4100, 0x13, 0x3f);
        write(cart, 0x8000, 0);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 16);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        assert_prg(cart, 0x8001, 0);
    }
);

board_case!(
    mapper_173_invert_pin_selects_chr,
    (173, 0, 2, 4, 0, 0),
    |cart| {
        // CHR A14 is the inverse of V and does not wait for the output latch.
        assert_eq!(cart.peek_ppu(0, &CIRAM), 16);
        write(cart, 0x4101, 1);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 0);
        // Q1 has no effect on a 32 KiB chip: P = 1 loads as 6, then counts to 7.
        write(cart, 0x4102, 1);
        write(cart, 0x4100, 0);
        write(cart, 0x8000, 0);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 0);
        write(cart, 0x4103, 1);
        write(cart, 0x4100, 0);
        write(cart, 0x8000, 0);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 8);
        write(cart, 0x4101, 0);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 24);
        assert_prg(cart, 0x8001, 0);
    }
);

board_case!(
    mapper_173_small_chr_chip_turns_off,
    (173, 0, 1, 1, 0, 0),
    |cart| {
        assert_eq!(cart.peek_ppu(0x0445, &CIRAM), 1);
        write(cart, 0x4101, 1);
        assert_eq!(cart.peek_ppu(0x0445, &CIRAM), 0x45);
        write(cart, 0x4101, 0);
        assert_eq!(cart.peek_ppu(0x0445, &CIRAM), 1);
        // One 16 KiB PRG chip fills both halves.
        assert_prg(cart, 0x8001, 0);
        assert_eq!(cart.peek_cpu(0xc001, 0), CpuReadResult::Driven(0));
    }
);

board_case!(
    mapper_185_disables_chr_rom_and_reads_an_open_bus,
    (185, 5, 2, 1, 0, 0),
    |cart| {
        // The cold latch is 0 and submapper 5 enables the ROM for 1. An open
        // read returns the low address byte with bit 0 pulled high.
        assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 0x01);
        assert_eq!(cart.peek_ppu(0x1c00, &CIRAM), 0x01);
        assert_eq!(cart.peek_ppu(0x1ff0, &CIRAM), 0xf1);
        assert_eq!(cart.peek_ppu(0x0707, &CIRAM), 0x07);
        // The latch is outside $6000-$7FFF.
        write(cart, 0x7fff, 1);
        assert_eq!(cart.peek_ppu(0x1c00, &CIRAM), 0x01);
        // Bits 7-2 do not change the chip select value.
        write(cart, 0x8000, 0xfd);
        assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 0);
        assert_eq!(cart.peek_ppu(0x1c00, &CIRAM), 7);
        write(cart, 0xffff, 3);
        assert_eq!(cart.peek_ppu(0x1c00, &CIRAM), 0x01);
        // PRG page 1 drives $01 at $A001: $03 AND $01 enables the ROM.
        write(cart, 0xa001, 3);
        assert_eq!(cart.peek_ppu(0x1c00, &CIRAM), 7);
        // Page 2 drives $02 at $C001: $03 AND $02 disables it.
        write(cart, 0xc001, 3);
        assert_eq!(cart.peek_ppu(0x1c00, &CIRAM), 0x01);
        assert_prg(cart, 0x8001, 0);
        assert_prg(cart, 0xe001, 3);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
    }
);

#[test]
fn mapper_185_submapper_selects_the_only_enabling_value() {
    for submapper in 4..=7 {
        // 16 KiB of PRG-ROM is mirrored.
        let rom = Image {
            mapper: 185,
            submapper,
            prg_16k: 1,
            chr_8k: 1,
            prg_memory: 0,
            chr_ram: 0,
        }
        .bytes();
        let mut sys = boot(&rom);
        tamper(&mut sys, |m| {
            let cart = &mut m.cart;
            assert_prg(cart, 0xc001, 0);
            for value in 0..4 {
                write(cart, 0x8000, value);
                let expected = if value == submapper - 4 { 7 } else { 1 };
                assert_eq!(cart.peek_ppu(0x1c00, &CIRAM), expected);
            }
        });
        round_trip_and_refuse_corruption(&mut sys, &rom);
    }
}

#[test]
fn mapper_185_and_013_refuse_unknown_wiring_and_memory() {
    for (mapper, submapper, chr_8k, chr_ram) in [
        (185, 0, 1, 0),
        (185, 3, 1, 0),
        (185, 8, 1, 0),
        (185, 4, 2, 0),
        (185, 4, 0, 7),
        (13, 0, 0, 7),
        (13, 0, 0, 9),
        (13, 0, 1, 0),
        (13, 1, 0, 8),
    ] {
        let rom = Image {
            mapper,
            submapper,
            prg_16k: 2,
            chr_8k,
            prg_memory: 0,
            chr_ram,
        }
        .bytes();
        assert!(
            System::nes_power_on_ines(NesConfig::ntsc(), &rom, INSTANCE).is_err(),
            "{mapper}.{submapper} with CHR {chr_8k} and CHR-RAM {chr_ram}"
        );
    }
}

board_case!(
    mapper_013_switches_only_the_upper_chr_ram_page,
    (13, 0, 2, 0, 0, 8),
    |cart| {
        let mut ciram = CIRAM;
        // Page 0 is visible in both halves with a latch of 0.
        cart.write_ppu(0x0123, 0x11, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x1123, &ciram), 0x11);
        write(cart, 0x7fff, 2);
        assert_eq!(cart.peek_ppu(0x1123, &ciram), 0x11);
        // Bits 7-2 are not connected: $FE selects page 2.
        write(cart, 0x8000, 0xfe);
        cart.write_ppu(0x1123, 0x5a, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x0123, &ciram), 0x11);
        // PRG page 1 drives $01 at $A001: $03 AND $01 selects page 1.
        write(cart, 0xa001, 3);
        assert_eq!(cart.peek_ppu(0x1123, &ciram), 0);
        write(cart, 0xffff, 3);
        cart.write_ppu(0x1fff, 0x77, &mut ciram, 0);
        write(cart, 0x8000, 2);
        assert_eq!(cart.peek_ppu(0x1123, &ciram), 0x5a);
        let ram = cart.chr_ram_block().unwrap().bytes();
        assert_eq!(ram.len(), 0x4000);
        assert_eq!((ram[0x0123], ram[0x2123], ram[0x3fff]), (0x11, 0x5a, 0x77));
        assert_prg(cart, 0x8001, 0);
        assert_prg(cart, 0xe001, 3);
    }
);

#[test]
fn mapper_013_infers_its_chr_ram_from_an_old_header() {
    let mut rom = Image {
        mapper: 13,
        submapper: 0,
        prg_16k: 2,
        chr_8k: 0,
        prg_memory: 0,
        chr_ram: 0,
    }
    .bytes();
    rom[6] |= 1;
    rom[7] &= 0xf0;
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        assert_eq!(cart.chr_ram_block().unwrap().len(), 0x4000);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        write(cart, 0x8000, 3);
    });
    round_trip_and_refuse_corruption(&mut sys, &rom);
}

board_case!(
    mapper_089_sunsoft2_split_chr_field,
    (89, 0, 8, 16, 0, 0),
    |cart| {
        assert_eq!(cart.mirroring(), Mirroring::OneScreenLow);
        write(cart, 0x7fff, 0xff);
        assert_prg(cart, 0x8001, 0);
        // $A3: CHR bank 8 + 3, PRG bank 2, low nametable page.
        write(cart, 0x8000, 0xa3);
        assert_prg(cart, 0x8001, 4);
        assert_prg(cart, 0xa001, 5);
        assert_prg(cart, 0xc001, 14);
        assert_prg(cart, 0xe001, 15);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 88);
        assert_eq!(cart.peek_ppu(0x1c00, &CIRAM), 95);
        assert_eq!(cart.mirroring(), Mirroring::OneScreenLow);
        // Bit 3 is the nametable page and not a CHR bit.
        write(cart, 0x8000, 0x0c);
        assert_prg(cart, 0x8001, 0);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 32);
        assert_eq!(cart.mirroring(), Mirroring::OneScreenHigh);
        // PRG page 1 drives $01 at $A001: only CHR bit 0 stays.
        write(cart, 0xa001, 0xff);
        assert_prg(cart, 0x8001, 0);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 8);
        assert_eq!(cart.mirroring(), Mirroring::OneScreenLow);
        write(cart, 0xffff, 0x7f);
        assert_prg(cart, 0x8001, 14);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 56);
        assert_eq!(cart.mirroring(), Mirroring::OneScreenHigh);
    }
);

board_case!(mapper_089_wraps_small_roms, (89, 0, 2, 2, 0, 0), |cart| {
    write(cart, 0x8000, 0xff);
    assert_prg(cart, 0x8001, 2);
    assert_prg(cart, 0xc001, 2);
    assert_eq!(cart.peek_ppu(0, &CIRAM), 8);
});

board_case!(
    mapper_097_irem_tam_s1_switches_the_upper_bank,
    (97, 0, 16, 0, 0, 7),
    |cart| {
        assert_prg(cart, 0x8001, 30);
        assert_prg(cart, 0xa001, 31);
        assert_prg(cart, 0xc001, 0);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        write(cart, 0x8000, 0x85);
        assert_prg(cart, 0x8001, 30);
        assert_prg(cart, 0xc001, 10);
        assert_prg(cart, 0xe001, 11);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        // Only $8000-$BFFF decodes.
        write(cart, 0x7fff, 3);
        write(cart, 0xc000, 3);
        write(cart, 0xffff, 3);
        assert_prg(cart, 0xc001, 10);
        // Bits 6-4 have no effect.
        write(cart, 0xbfff, 0x72);
        assert_prg(cart, 0xc001, 4);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        // No bus conflict: the ROM byte at $8001 is $1E.
        write(cart, 0x8001, 5);
        assert_prg(cart, 0xc001, 10);
        let mut ciram = CIRAM;
        cart.write_ppu(0x1fff, 0x5a, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x1fff, &ciram), 0x5a);
    }
);

board_case!(mapper_097_wraps_small_roms, (97, 0, 2, 0, 0, 7), |cart| {
    write(cart, 0x8000, 4);
    assert_prg(cart, 0xc001, 0);
    write(cart, 0x8000, 5);
    assert_prg(cart, 0xc001, 2);
    assert_prg(cart, 0x8001, 2);
});

board_case!(mapper_113_hes_latch, (113, 0, 16, 16, 0, 0), |cart| {
    write(cart, 0x4100, 0xd3);
    assert_prg(cart, 0x8001, 8);
    assert_eq!(cart.peek_ppu(0, &CIRAM), 88);
    assert_eq!(cart.mirroring(), Mirroring::Vertical);
});

board_case!(
    mapper_077_latches_and_split_nametables,
    (77, 0, 8, 4, 0, 7),
    |cart| {
        // A write outside ROM space does not reach the latches.
        write(cart, 0x7fff, 0xf3);
        assert_prg(cart, 0x8001, 0);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 0);
        write(cart, 0x8000, 0x93);
        assert_prg(cart, 0x8001, 12);
        assert_prg(cart, 0xe001, 15);
        assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 18);
        assert_eq!(cart.peek_ppu(0x07ff, &CIRAM), 19);
        // PRG page 13 drives $0D at $A001: $FA AND $0D leaves $08, which wraps
        // to bank 0 of 4.
        write(cart, 0xa001, 0xfa);
        assert_prg(cart, 0x8001, 0);
        assert_eq!(cart.peek_ppu(0x0400, &CIRAM), 1);

        let mut ciram = CIRAM;
        // Each 2 KiB region of the PPU space has its own memory.
        for (addr, value) in [
            (0x0000, 0xee),
            (0x0800, 0x11),
            (0x1000, 0x22),
            (0x1fff, 0x33),
            (0x2000, 0x44),
            (0x2400, 0x55),
            (0x2800, 0x66),
            (0x2fff, 0x77),
            (0x3000, 0x88),
            (0x3800, 0x99),
        ] {
            cart.write_ppu(addr, value, &mut ciram, 0);
        }
        for (addr, value) in [
            (0x0000, 0),
            (0x0800, 0x11),
            (0x1000, 0x22),
            (0x1fff, 0x33),
            (0x2000, 0x44),
            (0x2400, 0x55),
            (0x2800, 0x66),
            (0x2fff, 0x77),
        ] {
            assert_eq!(cart.peek_ppu(addr, &ciram), value, "{addr:04x}");
        }
        assert_eq!(ciram[0x000], 0x66);
        assert_eq!(ciram[0x7ff], 0x77);
        let ram = cart.chr_ram_block().unwrap();
        assert_eq!(ram.get(0x0000), Some(0x44));
        assert_eq!(ram.get(0x0400), Some(0x55));
        assert_eq!(ram.get(0x0800), Some(0x11));
        // Nothing answers above the nametables.
        assert_eq!(cart.peek_ppu(0x3000, &ciram), 0x00);
        assert_eq!(cart.peek_ppu(0x3845, &ciram), 0x45);
        // A CHR bank change does not move the RAM.
        write(cart, 0x8000, 0xf0);
        assert_eq!(cart.peek_ppu(0x0000, &ciram), 30);
        assert_eq!(cart.peek_ppu(0x0800, &ciram), 0x11);
    }
);

#[test]
fn mapper_077_debugger_maps_and_header_defaults() {
    use top_cart::nes::{
        container::HardwareFields,
        loader::{GeometryError, Load, LoadError, load},
    };

    let mut rom = Image {
        mapper: 77,
        submapper: 0,
        prg_16k: 8,
        chr_8k: 4,
        prg_memory: 0,
        chr_ram: 7,
    }
    .bytes();
    // The four-screen bit is accepted and changes nothing.
    rom[6] |= 8;
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| write(&mut m.cart, 0x8000, 0x20));
    let machine = sys.machine();
    let map = chr_bank_map(machine);
    // 32 ROM pages come before the 8 RAM pages.
    assert_eq!(map.mapped_1k_banks, [4, 5, 34, 35, 36, 37, 38, 39]);
    assert_eq!(map.total_1k_banks, 40);
    let NesBoard::Tier2(board) = &machine.cart else {
        panic!("expected a tier-2 board");
    };
    assert_eq!(
        board.debug_snapshot().nametable_targets,
        [
            Tier2NametableTarget::ChrBank1k(32),
            Tier2NametableTarget::ChrBank1k(33),
            Tier2NametableTarget::CiramPage(0),
            Tier2NametableTarget::CiramPage(1),
        ]
    );

    // An iNES 1.0 header cannot state RAM next to the CHR-ROM.
    let mut legacy = rom.clone();
    legacy[7] &= !8;
    legacy[8..16].fill(0);
    let Load::Cartridge(cart) = load(&legacy, &HardwareFields::default()).unwrap() else {
        panic!("expected iNES cartridge");
    };
    assert_eq!(cart.board.chr_ram_bytes.value, 8192);
    assert!(cart.board.bus_conflicts.value);
    assert!(cart.to_tier2().is_ok());

    rom[11] = 0;
    assert!(matches!(
        load(&rom, &HardwareFields::default()),
        Err(LoadError::Geometry(GeometryError::ChrMemory {
            ram: 0,
            nvram: 0
        }))
    ));
}

board_case!(
    mapper_080_taito_protected_ram,
    (80, 0, 8, 32, 0x10, 0),
    |cart| {
        write(cart, 0x7ef1, 0x19);
        assert_eq!(cart.peek_ppu(0x0800, &CIRAM), 24);
        write(cart, 0x7ef9, 0xa3);
        write(cart, 0x7f80, 0x55);
        assert_eq!(cart.peek_cpu(0x7f00, 0), CpuReadResult::Driven(0x55));
        write(cart, 0x7ef8, 0);
        assert_eq!(cart.peek_cpu(0x7f80, 0), CpuReadResult::OpenBus);
        assert_eq!(prg_ram_range(cart), None);
    }
);

board_case!(
    mapper_207_taito_nametable_split,
    (207, 0, 8, 32, 1, 0),
    |cart| {
        let mut ciram = CIRAM;
        write(cart, 0x7ef1, 0x83);
        assert_eq!(cart.peek_ppu(0x0800, &ciram), 0x82);
        cart.write_ppu(0x2c00, 0x32, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x2800, &ciram), 0x32);
        assert_eq!(cart.peek_ppu(0x2400, &ciram), 0);
    }
);

board_case!(
    mapper_552_x1_017_prg_bank_bits_are_reversed,
    (552, 0, 32, 32, 0x70, 0),
    |cart| {
        // D5..D0 drive PRG A13..A18, so one set bit selects one power of two.
        for (value, page) in [
            (0x20, 1),
            (0x10, 2),
            (0x08, 4),
            (0x04, 8),
            (0x02, 16),
            (0x01, 32),
            (0x28, 5),
            (0x3f, 63),
            // D7 and D6 are not connected.
            (0xe0, 1),
        ] {
            write(cart, 0x7efa, value);
            assert_prg(cart, 0x8001, page);
        }
        write(cart, 0x7efb, 0x10);
        write(cart, 0x7efc, 0x04);
        assert_prg(cart, 0xa001, 2);
        assert_prg(cart, 0xc001, 8);
        assert_prg(cart, 0xe001, 63);
        // Neighbours of the register block and ROM writes change nothing.
        for addr in [0x6efa, 0x7dfa, 0x7ffa, 0x8000, 0xfefa] {
            write(cart, addr, 0);
        }
        assert_prg(cart, 0x8001, 1);
        assert_prg(cart, 0xa001, 2);
    }
);

board_case!(
    mapper_552_x1_017_small_roms_wrap,
    (552, 0, 8, 16, 0x07, 0),
    |cart| {
        write(cart, 0x7efa, 0x3f);
        write(cart, 0x7efb, 0x01);
        assert_prg(cart, 0x8001, 15);
        assert_prg(cart, 0xa001, 0);
        assert_prg(cart, 0xe001, 15);
        write(cart, 0x7ef2, 0x83);
        assert_eq!(cart.peek_ppu(0x1000, &CIRAM), 3);
    }
);

board_case!(
    mapper_552_x1_017_chr_layout_and_mirroring,
    (552, 0, 8, 32, 0x70, 0),
    |cart| {
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        for (addr, value) in (0x7ef0..).zip([0x11, 0xff, 3, 4, 5, 0xfe]) {
            write(cart, addr, value);
        }
        write(cart, 0x7eef, 0x55);
        let pages = |cart: &NesBoard| {
            [0, 0x400, 0x800, 0xc00, 0x1000, 0x1400, 0x1800, 0x1c00]
                .map(|addr| cart.peek_ppu(addr, &CIRAM))
        };
        assert_eq!(pages(cart), [0x10, 0x11, 0xfe, 0xff, 3, 4, 5, 0xfe]);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        write(cart, 0x7ef6, 0xfd);
        assert_eq!(pages(cart), [0x10, 0x11, 0xfe, 0xff, 3, 4, 5, 0xfe]);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        write(cart, 0x7ef6, 2);
        assert_eq!(pages(cart), [3, 4, 5, 0xfe, 0x10, 0x11, 0xfe, 0xff]);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
    }
);

board_case!(
    mapper_552_x1_017_ram_regions_unlock_separately,
    (552, 0, 8, 32, 0x70, 0),
    |cart| {
        assert_eq!(cart.prg_ram_len(), 5 * 1024);
        assert_eq!(prg_ram_range(cart), None);
        let regions = [
            (0x7ef7, 0xca, 0x6000, 0x67ff),
            (0x7ef8, 0x69, 0x6800, 0x6fff),
            (0x7ef9, 0x84, 0x7000, 0x73ff),
        ];
        for (reg, key, first, last) in regions {
            write(cart, first, 0x55);
            assert_eq!(cart.peek_cpu(first, 0xff), CpuReadResult::Driven(0));
            write(cart, reg, key);
            // The refused write left the cell alone.
            assert_eq!(cart.peek_cpu(first, 0xff), CpuReadResult::Driven(0));
            write(cart, first, key);
            write(cart, last, reg.to_le_bytes()[0]);
            // Only this region is open.
            for (_, _, start, _) in regions {
                let NesBoard::Tier2(board) = &*cart else {
                    panic!("mapper 552 is a tier-2 board");
                };
                assert_eq!(board.prg_ram_write_blocked(start), start != first);
                assert!(!board.prg_ram_write_blocked(0x7400));
                assert!(!board.prg_ram_write_blocked(reg));
            }
            write(cart, reg, key ^ 1);
            assert_eq!(cart.peek_cpu(first, 0xff), CpuReadResult::Driven(0));
        }
        for (reg, key, first, last) in regions {
            write(cart, reg, key);
            assert_eq!(cart.peek_cpu(first, 0), CpuReadResult::Driven(key));
            assert_eq!(
                cart.peek_cpu(last, 0),
                CpuReadResult::Driven(reg.to_le_bytes()[0])
            );
        }
        // Registers and unmapped addresses read as zero, not as open bus.
        for addr in [0x4020, 0x5fff, 0x7400, 0x7ef7, 0x7eff, 0x7fff] {
            assert_eq!(cart.peek_cpu(addr, 0xff), CpuReadResult::Driven(0));
        }
    }
);

fn x1_017_cycles_to_irq(cart: &mut NesBoard, limit: u64) -> Option<u64> {
    (1..=limit).find(|&cycle| {
        cart.tick_m2(cycle);
        cart.irq_asserted()
    })
}

board_case!(
    mapper_552_x1_017_irq_reload_values,
    (552, 0, 8, 32, 0x70, 0),
    |cart| {
        for (latch, stopped, acknowledged) in
            [(0, 17, 1), (1, 48, 32), (2, 64, 48), (255, 4112, 4096)]
        {
            write(cart, 0x7efd, latch);
            write(cart, 0x7eff, 0xff);
            write(cart, 0x7efe, 0);
            write(cart, 0x7efe, 3);
            assert_eq!(x1_017_cycles_to_irq(cart, 5000), Some(stopped));
            write(cart, 0x7eff, 0);
            assert!(!cart.irq_asserted());
            assert_eq!(x1_017_cycles_to_irq(cart, 5000), Some(acknowledged));
        }
        // A new latch value does not touch a running counter.
        write(cart, 0x7efd, 1);
        write(cart, 0x7eff, 0);
        write(cart, 0x7efd, 200);
        assert_eq!(x1_017_cycles_to_irq(cart, 5000), Some(32));
    }
);

board_case!(
    mapper_552_x1_017_irq_gate_and_stop,
    (552, 0, 8, 32, 0x70, 0),
    |cart| {
        write(cart, 0x7efd, 2);
        write(cart, 0x7efe, 0);
        write(cart, 0x7eff, 0);
        // The flag sets while /IRQ is disconnected; the gate then drives it.
        write(cart, 0x7efe, 1);
        assert_eq!(x1_017_cycles_to_irq(cart, 64), None);
        write(cart, 0x7efe, 2);
        assert!(cart.irq_asserted());
        write(cart, 0x7efe, 0);
        assert!(!cart.irq_asserted());
        write(cart, 0x7efe, 2);
        assert!(cart.irq_asserted());
        write(cart, 0x7eff, 0);
        assert!(!cart.irq_asserted());
        // D0 = 0 and D2 = 1 both hold the counter.
        assert_eq!(x1_017_cycles_to_irq(cart, 5000), None);
        write(cart, 0x7efe, 7);
        assert_eq!(x1_017_cycles_to_irq(cart, 5000), None);
        write(cart, 0x7efe, 3);
        assert_eq!(x1_017_cycles_to_irq(cart, 5000), Some(48));
        // A console reset clears the interrupt unit and keeps the banks.
        write(cart, 0x7efa, 0x20);
        cart.reset_m2_only();
        assert!(!cart.irq_asserted());
        assert_eq!(x1_017_cycles_to_irq(cart, 5000), None);
        assert_prg(cart, 0x8001, 1);
        // Leave a running counter for the savestate checks.
        write(cart, 0x7efd, 2);
        write(cart, 0x7eff, 0);
        write(cart, 0x7efe, 3);
        cart.tick_m2(1);
    }
);

#[test]
fn mapper_552_x1_017_header_memory_sizes() {
    let load = |submapper, prg_memory, chr_ram, battery: bool| {
        let mut rom = Image {
            mapper: 552,
            submapper,
            prg_16k: 8,
            chr_8k: 32,
            prg_memory,
            chr_ram,
        }
        .bytes();
        rom[6] |= if battery { 2 } else { 0 };
        System::nes_power_on_ines(NesConfig::ntsc(), &rom, INSTANCE)
            .ok()
            .map(|sys| {
                let cart = &sys.machine().cart;
                (cart.prg_ram_len(), cart.battery())
            })
    };
    // 8 KiB stands for the chip; no size at all leaves the battery flag to decide.
    assert_eq!(load(0, 0x70, 0, true), Some((5120, true)));
    assert_eq!(load(0, 0x07, 0, false), Some((5120, false)));
    assert_eq!(load(0, 0x00, 0, true), Some((5120, true)));
    assert_eq!(load(0, 0x00, 0, false), Some((5120, false)));
    for prg_memory in [0x60, 0x06, 0x08, 0x77] {
        assert_eq!(load(0, prg_memory, 0, prg_memory & 0xf0 != 0), None);
    }
    assert_eq!(load(1, 0x70, 0, true), None);
    assert_eq!(load(0, 0x70, 7, true), None);
}

fn sachen(cart: &mut NesBoard, index: u8, value: u8) {
    write(cart, 0x4100, index);
    write(cart, 0x4101, value);
}

fn sachen_chr(cart: &NesBoard) -> [u16; 8] {
    let NesBoard::Tier2(board) = cart else {
        panic!("Sachen boards are tier-2 boards");
    };
    [0, 0x400, 0x800, 0xc00, 0x1000, 0x1400, 0x1800, 0x1c00]
        .map(|addr| board.mapped_chr_page(addr).unwrap())
}

fn sachen_nametables(cart: &NesBoard) -> [u8; 4] {
    let mut ciram = CIRAM;
    ciram[0x400..].fill(1);
    [0x2000, 0x2400, 0x2800, 0x2c00].map(|addr| cart.peek_ppu(addr, &ciram))
}

fn sachen_8259_banks(cart: &mut NesBoard, pages: [u16; 8], simple: [u16; 8]) {
    for (index, value) in (0..).zip([1, 2, 3, 7, 5]) {
        sachen(cart, index, value);
    }
    assert_eq!(sachen_chr(cart), pages);
    assert_eq!(sachen_nametables(cart), [0, 1, 0, 1]);
    for (value, layout) in [(2, [0, 0, 1, 1]), (4, [0, 1, 1, 1]), (6, [0; 4])] {
        sachen(cart, 7, value);
        assert_eq!(sachen_nametables(cart), layout);
        assert_eq!(sachen_chr(cart), pages);
    }
    // Simple mode uses register 0 everywhere and overrides the nametables.
    sachen(cart, 7, 3);
    assert_eq!(sachen_chr(cart), simple);
    assert_eq!(sachen_nametables(cart), [0, 1, 0, 1]);
    assert_eq!(cart.mirroring(), Mirroring::Vertical);
}

board_case!(mapper_141_sachen_8259a_chr, (141, 0, 8, 32, 0, 0), |cart| {
    sachen_8259_banks(
        cart,
        [164, 165, 170, 171, 172, 173, 190, 191],
        [164, 165, 166, 167, 164, 165, 166, 167],
    );
});

board_case!(mapper_138_sachen_8259b_chr, (138, 0, 8, 16, 0, 0), |cart| {
    sachen_8259_banks(
        cart,
        [82, 83, 84, 85, 86, 87, 94, 95],
        [82, 83, 82, 83, 82, 83, 82, 83],
    );
});

board_case!(mapper_139_sachen_8259c_chr, (139, 0, 8, 64, 0, 0), |cart| {
    sachen_8259_banks(
        cart,
        [328, 329, 338, 339, 348, 349, 382, 383],
        [328, 329, 330, 331, 332, 333, 334, 335],
    );
});

board_case!(mapper_141_sachen_chr_ram, (141, 0, 2, 0, 0, 7), |cart| {
    sachen(cart, 0, 7);
    sachen(cart, 4, 7);
    assert_eq!(sachen_chr(cart), [0, 1, 2, 3, 4, 5, 6, 7]);
});

board_case!(mapper_137_sachen_8259d, (137, 0, 8, 4, 0, 0), |cart| {
    for (index, value) in (0..).zip([1, 2, 3, 7, 5]) {
        sachen(cart, index, value);
    }
    sachen(cart, 6, 1);
    assert_eq!(sachen_chr(cart), [1, 18, 3, 31, 28, 29, 30, 31]);
    assert_eq!(sachen_nametables(cart), [0, 0, 1, 1]);
    sachen(cart, 7, 1);
    assert_eq!(sachen_chr(cart), [1, 17, 1, 25, 28, 29, 30, 31]);
    assert_eq!(sachen_nametables(cart), [0, 0, 1, 1]);
    sachen(cart, 4, 2);
    sachen(cart, 6, 0);
    for (value, layout) in [(2, [0, 1, 0, 1]), (4, [0, 1, 1, 1]), (6, [0; 4])] {
        sachen(cart, 7, value);
        assert_eq!(sachen_chr(cart), [1, 2, 19, 7, 28, 29, 30, 31]);
        assert_eq!(sachen_nametables(cart), layout);
    }
});

board_case!(
    mapper_137_sachen_ports_and_prg,
    (137, 0, 8, 4, 0, 0),
    |cart| {
        assert_prg(cart, 0x8001, 0);
        // A15, A14, A8 and A0 are decoded, and only D2-D0 are stored.
        write(cart, 0x7ffe, 0xfd);
        write(cart, 0x41ff, 0xfb);
        assert_prg(cart, 0x8001, 12);
        assert_prg(cart, 0xe001, 15);
        for addr in [0x4001, 0x6001, 0x8101, 0xc101] {
            write(cart, addr, 0);
        }
        assert_prg(cart, 0x8001, 12);
        // Bank 4 wraps at the 128 KiB ROM.
        write(cart, 0x4101, 4);
        assert_prg(cart, 0x8001, 0);
        assert_eq!(cart.peek_cpu(0x4101, 0xff), CpuReadResult::OpenBus);
    }
);

fn sachen_74ls374n(cart: &mut NesBoard, first_page: u16) {
    for (index, value) in [(2, 1), (4, 1), (5, 2), (6, 2)] {
        sachen(cart, index, value);
    }
    assert_eq!(sachen_chr(cart)[0], first_page);
    assert_eq!(sachen_chr(cart)[7], first_page + 7);
    assert_prg(cart, 0x8001, 8);
    for (value, layout) in [
        (0, [0, 0, 0, 1]),
        (2, [0, 0, 1, 1]),
        (4, [0, 1, 0, 1]),
        (7, [1; 4]),
    ] {
        sachen(cart, 7, value);
        assert_eq!(sachen_nametables(cart), layout);
        assert_eq!(
            cart.peek_cpu(0x4101, 0),
            CpuReadResult::Partial { value, mask: 7 }
        );
    }
    assert_eq!(cart.mirroring(), Mirroring::OneScreenHigh);
    assert_eq!(cart.peek_cpu(0x4100, 0), CpuReadResult::OpenBus);
}

board_case!(mapper_243_sachen_sa020a, (243, 0, 8, 16, 0, 0), |cart| {
    sachen_74ls374n(cart, 88);
});

board_case!(mapper_150_sachen_sa015, (150, 0, 8, 8, 0, 0), |cart| {
    sachen_74ls374n(cart, 48);
});

#[test]
fn only_mapper_137_ignores_the_four_screen_bit() {
    for (mapper, accepted) in [(137, true), (138, false), (150, false)] {
        let mut rom = Image {
            mapper,
            submapper: 0,
            prg_16k: 8,
            chr_8k: 4,
            prg_memory: 0,
            chr_ram: 0,
        }
        .bytes();
        rom[6] |= 8;
        let loaded = System::nes_power_on_ines(NesConfig::ntsc(), &rom, INSTANCE);
        assert_eq!(loaded.is_ok(), accepted, "mapper {mapper}");
        if let Ok(sys) = loaded {
            assert_eq!(sachen_nametables(&sys.machine().cart), [0, 0, 1, 1]);
        }
    }
}

fn assert_prg_pages(cart: &NesBoard, pages: [u8; 4]) {
    for (addr, page) in [0x8001, 0xa001, 0xc001, 0xe001].into_iter().zip(pages) {
        assert_prg(cart, addr, page);
    }
}

fn mixed_chr_ram(cart: &mut NesBoard, first_rom: u8) {
    let mut ciram = CIRAM;
    let slots = [0x1000, 0x1400, 0x1800, 0x1c00];
    mmc3_banks(cart, [12, 14, 8, 9, 10, 11, 1, 2]);
    for (value, addr) in (0xd0..).zip(slots) {
        cart.write_ppu(addr, value, &mut ciram, 0);
    }
    for ((value, bank), addr) in (0xd0..).zip(8..).zip(slots) {
        let expected = if bank < first_rom { value } else { bank };
        assert_eq!(cart.peek_ppu(addr, &ciram), expected);
    }
    assert_eq!(cart.peek_ppu(0, &ciram), 12);
    // The 2 KiB registers reach the same RAM.
    mmc3_banks(cart, [8, 7, 0, 1, 2, 3, 1, 2]);
    assert_eq!(cart.peek_ppu(0, &ciram), 0xd0);
    assert_eq!(cart.peek_ppu(0x400, &ciram), 0xd1);
    assert_eq!(cart.peek_ppu(0x800, &ciram), 6);
    // PRG-RAM follows the MMC3 protection register.
    write(cart, 0x6000, 0x5a);
    assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
    write(cart, 0xa001, 0x80);
    write(cart, 0x6000, 0x5a);
    assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0x5a));
    assert_prg_pages(cart, [1, 2, 14, 15]);
}

board_case!(
    mapper_074_waixing_chr_ram_banks,
    (74, 0, 8, 16, 0x70, 5),
    |cart| {
        mixed_chr_ram(cart, 10);
    }
);

board_case!(
    mapper_192_waixing_chr_ram_banks,
    (192, 0, 8, 16, 0x70, 6),
    |cart| {
        mixed_chr_ram(cart, 12);
    }
);

board_case!(mapper_189_txc_prg_latch, (189, 0, 8, 16, 0, 0), |cart| {
    mmc3_banks(cart, [2, 4, 6, 7, 8, 9, 5, 6]);
    assert_prg_pages(cart, [0, 1, 2, 3]);
    write(cart, 0x4132, 0x20);
    assert_prg_pages(cart, [8, 9, 10, 11]);
    write(cart, 0x7fff, 0x12);
    assert_prg_pages(cart, [12, 13, 14, 15]);
    write(cart, 0x401f, 0);
    assert_prg_pages(cart, [12, 13, 14, 15]);
    assert_eq!(cart.peek_ppu(0x1000, &CIRAM), 6);
});

fn first_chr_page(cart: &NesBoard) -> Option<u16> {
    let NesBoard::Tier2(board) = cart else {
        panic!("MMC3 clones are tier-2 boards");
    };
    board.mapped_chr_page(0)
}

board_case!(
    mapper_115_kasheng_prg_and_chr_registers,
    (115, 0, 32, 64, 0, 0),
    |cart| {
        mmc3_banks(cart, [2, 4, 6, 7, 8, 9, 5, 6]);
        assert_prg_pages(cart, [5, 6, 30, 31]);
        write(cart, 0x6000, 0x40);
        assert_prg_pages(cart, [37, 38, 62, 63]);
        write(cart, 0x6000, 0x83);
        assert_prg_pages(cart, [6, 7, 6, 7]);
        write(cart, 0x7ffc, 0xe3);
        assert_prg_pages(cart, [36, 37, 38, 39]);
        assert_eq!(first_chr_page(cart), Some(2));
        write(cart, 0x6001, 0xff);
        assert_eq!(first_chr_page(cart), Some(258));
        // $6002 is not a write register, and only D2-D0 answer a read.
        write(cart, 0x6002, 0);
        assert_prg_pages(cart, [36, 37, 38, 39]);
        assert_eq!(
            cart.peek_cpu(0x6002, 0),
            CpuReadResult::Partial { value: 0, mask: 7 }
        );
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
    }
);

/// One accepted rising edge of PPU A12.
fn clock_a12(cart: &mut NesBoard) {
    cart.observe_ppu_addr(0, 0);
    for cycle in 0..8 {
        cart.tick_m2(cycle);
    }
    cart.observe_ppu_addr(0x1000, 0);
}

/// Interrupts of three edges after a reload with latch 0.
fn irqs_with_latch_zero(cart: &mut NesBoard, latch: u16, reload: u16) -> [bool; 3] {
    write(cart, latch, 0);
    write(cart, reload, 0);
    [(); 3].map(|()| {
        write(cart, 0xe000, 0);
        write(cart, 0xe001, 0);
        clock_a12(cart);
        cart.irq_asserted()
    })
}

board_case!(
    mapper_115_latch_zero_interrupts_every_line,
    (115, 0, 8, 16, 0, 0),
    |cart| {
        assert_eq!(irqs_with_latch_zero(cart, 0xc000, 0xc001), [true; 3]);
    }
);

board_case!(
    mapper_114_scramble_submapper_0,
    (114, 0, 16, 64, 0, 0),
    |cart| {
        // Written index -> MMC3 register: 0>0, 1>3, 2>1, 3>5, 4>6, 5>7, 6>2, 7>4.
        for (index, value) in (0..).zip([2, 23, 4, 25, 5, 6, 22, 24]) {
            write(cart, 0xa000, index);
            write(cart, 0xc000, value);
        }
        assert_prg_pages(cart, [5, 6, 30, 31]);
        let page = |cart: &NesBoard, addr| cart.peek_ppu(addr, &CIRAM);
        assert_eq!(page(cart, 0), 2);
        assert_eq!(page(cart, 0x800), 4);
        assert_eq!(page(cart, 0x1000), 22);
        assert_eq!(page(cart, 0x1400), 23);
        assert_eq!(page(cart, 0x1800), 24);
        assert_eq!(page(cart, 0x1c00), 25);
        write(cart, 0x8001, 1);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        write(cart, 0x8001, 0);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        write(cart, 0x6000, 0xa3);
        assert_prg_pages(cart, [4, 5, 6, 7]);
        write(cart, 0x6001, 1);
        assert_eq!(first_chr_page(cart), Some(258));
        assert_eq!(
            irqs_with_latch_zero(cart, 0xa001, 0xc001),
            [true, false, false]
        );
    }
);

board_case!(
    mapper_114_scramble_submapper_1,
    (114, 1, 16, 32, 0, 0),
    |cart| {
        // Written index -> MMC3 register: 0>0, 1>2, 2>5, 3>3, 4>6, 5>1, 6>7, 7>4.
        for (index, value) in (0..).zip([2, 22, 25, 23, 5, 4, 6, 24]) {
            write(cart, 0xa000, index);
            write(cart, 0x8001, value);
        }
        assert_prg_pages(cart, [5, 6, 30, 31]);
        let chr = [0, 0x800, 0x1000, 0x1400, 0x1800, 0x1c00];
        assert_eq!(
            chr.map(|addr| cart.peek_ppu(addr, &CIRAM)),
            [2, 4, 22, 23, 24, 25]
        );
        write(cart, 0xc000, 1);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        assert_eq!(
            irqs_with_latch_zero(cart, 0xc001, 0xa001),
            [true, false, false]
        );
    }
);

#[test]
fn waixing_boards_default_their_chr_ram() {
    for (mapper, bytes) in [(74, 0x800), (192, 0x1000)] {
        let mut rom = Image {
            mapper,
            submapper: 0,
            prg_16k: 8,
            chr_8k: 16,
            prg_memory: 0x70,
            chr_ram: 0,
        }
        .bytes();
        // An iNES 1.0 header states no CHR-RAM.
        rom[7] &= !8;
        rom[8] = 0;
        rom[10] = 0;
        let sys = boot(&rom);
        let NesBoard::Tier2(board) = &sys.machine().cart else {
            panic!("mapper {mapper} is a tier-2 board");
        };
        assert_eq!(board.chr_ram_block().unwrap().len(), bytes);
        assert_eq!(board.prg_ram_len(), 0x2000);
        assert!(board.battery());
    }
}

board_case!(
    mapper_112_scrambled_registers,
    (112, 0, 8, 16, 0, 0),
    |cart| {
        for (index, value) in (0..).zip([5, 6, 11, 20, 30, 31, 32, 33]) {
            write(cart, 0x8000, index);
            write(cart, 0xa000, value);
        }
        // Odd addresses have no register.
        for addr in [0x8001, 0xa001, 0xc001, 0xe001] {
            write(cart, addr, 1);
        }
        assert_prg_pages(cart, [5, 6, 14, 15]);
        let chr = [0, 0x400, 0x800, 0xc00, 0x1000, 0x1400, 0x1800, 0x1c00];
        assert_eq!(
            chr.map(|addr| cart.peek_ppu(addr, &CIRAM)),
            [10, 11, 20, 21, 30, 31, 32, 33]
        );
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        write(cart, 0xe000, 1);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
    }
);

board_case!(
    mapper_112_chr_bank_extension,
    (112, 0, 8, 64, 0, 0),
    |cart| {
        let low = [10, 20, 30, 31, 32, 33];
        for (index, value) in (2..).zip(low) {
            write(cart, 0x8000, index);
            write(cart, 0xa000, value);
        }
        let chr = [0, 0x800, 0x1000, 0x1400, 0x1800, 0x1c00];
        // Each upper bit reaches one 1 KiB window. The lower bits do nothing.
        for (value, window) in [(0x1f, 2), (0x20, 3), (0x40, 4), (0x80, 5)] {
            write(cart, 0xdffe, value);
            let NesBoard::Tier2(board) = &*cart else {
                panic!("mapper 112 is a tier-2 board");
            };
            let mut pages = low.map(u16::from);
            pages[window] += 256;
            assert_eq!(chr.map(|addr| board.mapped_chr_page(addr)), pages.map(Some));
        }
    }
);

fn ga23c(cart: &mut NesBoard, registers: [u8; 4]) {
    write(cart, 0x6001, 0);
    for value in registers {
        write(cart, 0x6000, value);
    }
}

board_case!(
    mapper_045_ga23c_outer_registers,
    (45, 0, 64, 128, 0, 0),
    |cart| {
        mmc3_banks(cart, [2, 4, 0x86, 7, 8, 9, 5, 6]);
        assert_prg_pages(cart, [5, 6, 62, 63]);
        // All MMC3 CHR bank bits count at power-on and after a write to $6001.
        assert_eq!(first_chr_page(cart), Some(2));
        ga23c(cart, [0, 0, 0, 0]);
        assert_eq!(first_chr_page(cart), Some(0));
        write(cart, 0x6001, 0);
        assert_eq!(first_chr_page(cart), Some(2));
        // 128 KiB PRG-ROM at 640 KiB, and 128 KiB CHR-ROM at 384 KiB.
        ga23c(cart, [0x80, 0x50, 0x1e, 0x30]);
        assert_prg_pages(cart, [85, 86, 94, 95]);
        assert_eq!(first_chr_page(cart), Some(0x182));
        let NesBoard::Tier2(board) = &*cart else {
            panic!("mapper 45 is a tier-2 board");
        };
        assert_eq!(board.mapped_chr_page(0x1000), Some(0x186));
        // Values 7 to 0 use no MMC3 bit, and 8 uses one.
        ga23c(cart, [0x40, 0, 0x07, 0]);
        assert_eq!(first_chr_page(cart), Some(0x40));
        // The fifth write reaches the first register again.
        write(cart, 0x6ffe, 0x20);
        assert_eq!(first_chr_page(cart), Some(0x20));
        // $7000 is outside the mask. Bit 7 of the last register does not lock.
        ga23c(cart, [0, 0, 0x0f, 0x80]);
        write(cart, 0x7000, 0x10);
        assert_eq!(first_chr_page(cart), Some(2));
        write(cart, 0x6000, 0x10);
        assert_eq!(first_chr_page(cart), Some(0x12));
        ga23c(cart, [0, 0x10, 0x0f, 0x70]);
        for value in [1, 2, 3, 4] {
            write(cart, 0x6000, value);
        }
        assert_prg_pages(cart, [21, 22, 30, 31]);
        cart.reset_m2_only();
        assert_prg_pages(cart, [5, 6, 62, 63]);
        assert_eq!(first_chr_page(cart), Some(2));
        write(cart, 0x6000, 0);
        write(cart, 0x6000, 0x40);
        assert_prg_pages(cart, [69, 70, 126, 127]);
    }
);

board_case!(
    mapper_215_outer_banks_and_override,
    (215, 0, 64, 128, 0, 0),
    |cart| {
        mmc3_banks(cart, [0x82, 4, 6, 7, 8, 9, 5, 22]);
        // $5001 starts at $0F: the last 256 KiB of both 1 MiB ROMs.
        assert_prg_pages(cart, [101, 118, 126, 127]);
        assert_eq!(first_chr_page(cart), Some(0x382));
        write(cart, 0x5ff1, 0x26);
        assert_prg_pages(cart, [69, 86, 94, 95]);
        assert_eq!(first_chr_page(cart), Some(0x182));
        write(cart, 0x5000, 0x40);
        assert_prg_pages(cart, [69, 70, 78, 79]);
        assert_eq!(first_chr_page(cart), Some(0x182));
        write(cart, 0x5001, 0x16);
        assert_prg_pages(cart, [85, 86, 94, 95]);
        assert_eq!(first_chr_page(cart), Some(0x102));
        write(cart, 0x5000, 0x83);
        assert_prg_pages(cart, [70, 71, 70, 71]);
        write(cart, 0x5000, 0xa3);
        assert_prg_pages(cart, [68, 69, 70, 71]);
        cart.reset_m2_only();
        assert_prg_pages(cart, [100, 101, 102, 103]);
    }
);

board_case!(
    mapper_215_submapper_1_shared_bank_bits,
    (215, 1, 64, 128, 0, 0),
    |cart| {
        // D1 and D0 are PRG A19-A18; D2 and D1 are CHR A19-A18.
        for (value, prg, chr) in [(1, 32, 0), (2, 64, 0x100), (4, 0, 0x200), (6, 64, 0x300)] {
            write(cart, 0x5001, value);
            assert_prg(cart, 0x8001, prg);
            assert_eq!(first_chr_page(cart), Some(chr));
        }
    }
);

board_case!(
    mapper_215_scrambling_modes,
    (215, 0, 16, 32, 0, 0),
    |cart| {
        // Mode, index port, data port, and the written index of PRG register 6.
        for (mode, select, data, index) in [
            (0, 0x8000, 0x8001, 6),
            (1, 0xa000, 0xc000, 2),
            (2, 0x8000, 0x8001, 6),
            (3, 0x8001, 0xa000, 1),
            (4, 0xa000, 0x8001, 4),
            (7, 0x8000, 0x8001, 6),
        ] {
            write(cart, 0x5007, mode);
            write(cart, select, index);
            write(cart, data, mode + 10);
            assert_prg(cart, 0x8001, mode + 10);
        }
    }
);

board_case!(
    mapper_215_mode_4_interrupt_registers,
    (215, 0, 16, 32, 0, 0),
    |cart| {
        write(cart, 0x5007, 4);
        // $C001 is the latch and $A001 the reload.
        write(cart, 0xc001, 2);
        write(cart, 0xa001, 0);
        write(cart, 0xe001, 0);
        let requests = [(); 3].map(|()| {
            clock_a12(cart);
            cart.irq_asserted()
        });
        assert_eq!(requests, [false, false, true]);
    }
);

board_case!(
    mapper_087_jaleco_swapped_chr_bits,
    (87, 0, 1, 4, 0, 0),
    |cart| {
        write(cart, 0x6000, 1);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 16);
        assert_prg(cart, 0xc001, 0);
    }
);

board_case!(
    mapper_140_jaleco_prg_chr_latch,
    (140, 0, 8, 16, 0, 0),
    |cart| {
        write(cart, 0x7fff, 0x29);
        assert_prg(cart, 0x8001, 8);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 72);
    }
);

board_case!(
    mapper_072_jaleco_strobed_latches,
    (72, 0, 8, 16, 0, 0),
    |cart| {
        // Power-on banks, then a write just below the latch.
        assert_prg(cart, 0x8001, 0);
        assert_prg(cart, 0xc001, 14);
        write(cart, 0x7fff, 0xc5);
        assert_prg(cart, 0x8001, 0);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 0);
        // P alone loads three PRG bits and leaves CHR alone.
        write(cart, 0x8000, 0x8d);
        assert_prg(cart, 0x8001, 10);
        assert_prg(cart, 0xa001, 11);
        assert_prg(cart, 0xe001, 15);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 0);
        // P stays high: no edge. C rises in the same write.
        write(cart, 0xffff, 0xc9);
        assert_prg(cart, 0x8001, 10);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 72);
        assert_eq!(cart.peek_ppu(0x1c00, &CIRAM), 79);
        // Both stay high: nothing loads.
        write(cart, 0x8000, 0xc2);
        assert_prg(cart, 0x8001, 10);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 72);
        // The falling edge and the speech bits load nothing.
        write(cart, 0x8000, 0x33);
        assert_prg(cart, 0x8001, 10);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 72);
        // Both strobes rise together.
        write(cart, 0x8000, 0xc6);
        assert_prg(cart, 0x8001, 12);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 48);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
    }
);

board_case!(
    mapper_072_jaleco_bus_conflict,
    (72, 0, 8, 16, 0, 0),
    |cart| {
        // PRG page 15 drives $0F at $E001: the strobes read as 0.
        write(cart, 0xe001, 0xc3);
        assert_prg(cart, 0x8001, 0);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 0);
        write(cart, 0x8000, 0xc3);
        assert_prg(cart, 0x8001, 6);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 24);
        // The conflict byte at $E001 also releases both strobes.
        write(cart, 0xe001, 0xc5);
        assert_prg(cart, 0x8001, 6);
        write(cart, 0x8000, 0xc5);
        assert_prg(cart, 0x8001, 10);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 40);
    }
);

board_case!(
    mapper_092_jaleco_switches_the_upper_window,
    (92, 0, 16, 16, 0, 0),
    |cart| {
        assert_prg(cart, 0xc001, 0);
        write(cart, 0x7fff, 0xcb);
        assert_prg(cart, 0xc001, 0);
        // All four data bits reach the PRG bank.
        write(cart, 0x8000, 0x8b);
        assert_prg(cart, 0x8001, 0);
        assert_prg(cart, 0xa001, 1);
        assert_prg(cart, 0xc001, 22);
        assert_prg(cart, 0xe001, 23);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 0);
        write(cart, 0xffff, 0xce);
        assert_prg(cart, 0xc001, 22);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 112);
        // Page 1 drives $01 at $A001 and releases the strobes.
        write(cart, 0xa001, 0xc4);
        assert_prg(cart, 0xc001, 22);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 112);
        write(cart, 0x8000, 0xc4);
        assert_prg(cart, 0xc001, 8);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 32);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
    }
);

board_case!(
    mapper_086_jaleco_low_register_and_copies,
    (86, 0, 8, 8, 0, 0),
    |cart| {
        write(cart, 0x5fff, 0x73);
        assert_prg(cart, 0x8001, 0);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 0);
        write(cart, 0x6000, 0x62);
        assert_prg(cart, 0x8001, 8);
        assert_prg(cart, 0xe001, 11);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 48);
        assert_eq!(cart.peek_ppu(0x1c00, &CIRAM), 55);
        // Bits 7, 3 and 2 are not connected.
        write(cart, 0x6fff, 0x8c);
        assert_prg(cart, 0x8001, 0);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 0);
        // The speech register, its copy and the rest of ROM space bank nothing.
        for addr in [0x7000, 0x7fff, 0x8000, 0xdfff, 0xf000, 0xffff] {
            write(cart, addr, 0x73);
            assert_prg(cart, 0x8001, 0);
            assert_eq!(cart.peek_ppu(0, &CIRAM), 0);
        }
        // The copy has no bus conflict: page 3 holds $03 at $E001.
        write(cart, 0xe001, 0x51);
        assert_prg(cart, 0x8001, 4);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 40);
        write(cart, 0xefff, 0x73);
        assert_prg(cart, 0x8001, 12);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 56);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
    }
);

#[test]
fn jaleco_speech_boards_wrap_small_roms_and_keep_the_mirroring_pads() {
    // (mapper, PRG 16 KiB units, bank write, switched window, page after wrap)
    for (mapper, prg_16k, addr, value, window, page) in [
        (72, 2, 0x8000, 0xc7, 0x8001, 2),
        (92, 2, 0x8000, 0xcf, 0xc001, 2),
        (86, 2, 0x6000, 0x73, 0x8001, 0),
    ] {
        let mut rom = Image {
            mapper,
            submapper: 0,
            prg_16k,
            chr_8k: 2,
            prg_memory: 0,
            chr_ram: 0,
        }
        .bytes();
        rom[6] |= 1;
        let mut sys = boot(&rom);
        tamper(&mut sys, |m| {
            let cart = &mut m.cart;
            write(cart, addr, value);
            assert_prg(cart, window, page);
            assert_eq!(cart.peek_ppu(0, &CIRAM), 8);
            assert_eq!(cart.mirroring(), Mirroring::Vertical);
        });
        round_trip_and_refuse_corruption(&mut sys, &rom);
    }
}

board_case!(mapper_088_namco_chr_a16, (88, 0, 8, 16, 0, 0), |cart| {
    write(cart, 0x8000, 2);
    write(cart, 0x8001, 5);
    assert_eq!(cart.peek_ppu(0x1000, &CIRAM), 69);
});

board_case!(
    mapper_154_namco_mirroring_latch,
    (154, 0, 8, 16, 0, 0),
    |cart| {
        write(cart, 0xf000, 0x40);
        assert_eq!(cart.mirroring(), Mirroring::OneScreenHigh);
        write(cart, 0x8000, 0x46);
        write(cart, 0x8001, 0x47);
        assert_prg(cart, 0x8001, 7);
    }
);

/// Set MMC3 bank registers `R0–R7` to `banks`, with both modes at 0.
fn mmc3_banks(cart: &mut NesBoard, banks: [u8; 8]) {
    for (index, bank) in (0u8..).zip(banks) {
        write(cart, 0x8000, index);
        write(cart, 0x8001, bank);
    }
}

board_case!(
    mapper_037_outer_latch_moves_prg_and_chr,
    (37, 0, 16, 32, 0, 0),
    |cart| {
        // The fixed banks stay in the first 64 KiB block at power-on.
        assert_prg(cart, 0xc001, 6);
        assert_prg(cart, 0xe001, 7);
        // R6 has PRG A16 set, R0 has CHR A17 set.
        mmc3_banks(cart, [0x92, 0, 5, 0, 0, 0, 0x3a, 0x01]);
        // [value, $8000, $A000, $C000, $E000, CHR $0000, CHR $1000]
        for [value, r6, r7, second_last, last, chr0, chr1] in [
            [0, 2, 1, 6, 7, 0x12, 5],
            [1, 2, 1, 6, 7, 0x12, 5],
            [2, 2, 1, 6, 7, 0x12, 5],
            [3, 10, 9, 14, 15, 0x12, 5],
            [4, 26, 17, 30, 31, 0x92, 0x85],
            [5, 26, 17, 30, 31, 0x92, 0x85],
            [6, 26, 17, 30, 31, 0x92, 0x85],
            [7, 26, 25, 30, 31, 0x92, 0x85],
        ] {
            write(cart, 0xa001, 0x80);
            // The high data bits are not connected.
            write(cart, 0x7fff, value | 0xf8);
            assert_prg(cart, 0x8001, r6);
            assert_prg(cart, 0xa001, r7);
            assert_prg(cart, 0xc001, second_last);
            assert_prg(cart, 0xe001, last);
            assert_eq!(cart.peek_ppu(0x0000, &CIRAM), chr0);
            assert_eq!(cart.peek_ppu(0x1000, &CIRAM), chr1);
        }
        // The PRG mode swaps $8000 and $C000 inside the block.
        write(cart, 0x8000, 0x40);
        assert_prg(cart, 0x8001, 30);
        assert_prg(cart, 0xc001, 26);
    }
);

board_case!(
    mapper_037_latch_follows_mmc3_ram_pins_and_reset,
    (37, 0, 16, 32, 0, 0),
    |cart| {
        // Disabled at power-on, then write-protected.
        write(cart, 0x6000, 4);
        assert_prg(cart, 0xe001, 7);
        write(cart, 0xa001, 0xc0);
        write(cart, 0x6000, 4);
        assert_prg(cart, 0xe001, 7);
        write(cart, 0xa001, 0x40);
        write(cart, 0x6000, 4);
        assert_prg(cart, 0xe001, 7);
        write(cart, 0xa001, 0x80);
        write(cart, 0x5fff, 4);
        assert_prg(cart, 0xe001, 7);
        write(cart, 0x6000, 4);
        assert_prg(cart, 0xe001, 31);
        // The latch does not drive the bus, and there is no RAM.
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
        assert_eq!(prg_ram_range(cart), None);
        cart.reset_m2_only();
        assert_prg(cart, 0xe001, 7);
        write(cart, 0x6000, 7);
        assert_prg(cart, 0xe001, 31);
    }
);

board_case!(
    mapper_047_outer_latch_selects_one_block,
    (47, 0, 16, 32, 0, 0),
    |cart| {
        assert_prg(cart, 0xe001, 15);
        mmc3_banks(cart, [0x92, 0, 5, 0, 0, 0, 0x3a, 0x01]);
        write(cart, 0x6000, 1);
        assert_prg(cart, 0xe001, 15);
        write(cart, 0xa001, 0xc0);
        write(cart, 0x6000, 1);
        assert_prg(cart, 0xe001, 15);
        write(cart, 0xa001, 0x80);
        // Only data bit 0 is connected.
        write(cart, 0x6000, 0xfe);
        assert_prg(cart, 0x8001, 10);
        assert_prg(cart, 0xa001, 1);
        assert_prg(cart, 0xc001, 14);
        assert_prg(cart, 0xe001, 15);
        assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 0x12);
        assert_eq!(cart.peek_ppu(0x1000, &CIRAM), 5);
        write(cart, 0x7fff, 0xff);
        assert_prg(cart, 0x8001, 26);
        assert_prg(cart, 0xa001, 17);
        assert_prg(cart, 0xc001, 30);
        assert_prg(cart, 0xe001, 31);
        assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 0x92);
        assert_eq!(cart.peek_ppu(0x1000, &CIRAM), 0x85);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
        cart.reset_m2_only();
        assert_prg(cart, 0xe001, 31);
    }
);

#[test]
fn mmc3_multicarts_keep_the_irq_and_the_mirroring_register() {
    for mapper in [37, 47] {
        let rom = Image {
            mapper,
            submapper: 0,
            prg_16k: 16,
            chr_8k: 32,
            prg_memory: 0,
            chr_ram: 0,
        }
        .bytes();
        let mut sys = boot(&rom);
        tamper(&mut sys, |m| {
            let cart = &mut m.cart;
            write(cart, 0xa000, 0);
            assert_eq!(cart.mirroring(), Mirroring::Vertical);
            write(cart, 0xa000, 1);
            assert_eq!(cart.mirroring(), Mirroring::Horizontal);
            write(cart, 0xc000, 1);
            write(cart, 0xc001, 0);
            write(cart, 0xe001, 0);
            // The first filtered A12 edge reloads 1, the second counts to 0.
            for fires in [false, true] {
                cart.observe_ppu_addr(0, 0);
                for cycle in 0..3 {
                    cart.tick_m2(cycle);
                }
                cart.observe_ppu_addr(0x1000, 3);
                assert_eq!(cart.irq_asserted(), fires);
            }
            write(cart, 0xe000, 0);
            assert!(!cart.irq_asserted());
        });
        round_trip_and_refuse_corruption(&mut sys, &rom);
    }
}

#[test]
fn mmc3_multicarts_refuse_other_rom_sizes() {
    use top_cart::nes::{
        container::HardwareFields,
        loader::{GeometryError, LoadError, load},
    };

    for mapper in [37, 47] {
        let image = |prg_16k, chr_8k| {
            Image {
                mapper,
                submapper: 0,
                prg_16k,
                chr_8k,
                prg_memory: 0,
                chr_ram: 0,
            }
            .bytes()
        };
        assert!(matches!(
            load(&image(8, 32), &HardwareFields::default()),
            Err(LoadError::Geometry(GeometryError::PrgRom {
                bytes: 0x2_0000
            }))
        ));
        assert!(matches!(
            load(&image(16, 16), &HardwareFields::default()),
            Err(LoadError::Geometry(GeometryError::ChrRom {
                bytes: 0x2_0000
            }))
        ));
    }
}

board_case!(
    mapper_076_namco_2k_chr_banks,
    (76, 0, 8, 16, 0, 0),
    |cart| {
        // R0 and R1 are not visible. The two high data bits are not connected.
        mmc3_banks(cart, [0x3e, 0x3e, 0xc5, 0x3f, 0x20, 0x01, 0xf3, 0xf4]);
        for (addr, page) in [
            (0x0000, 10),
            (0x0400, 11),
            (0x0800, 126),
            (0x0c00, 127),
            (0x1000, 64),
            (0x1400, 65),
            (0x1800, 2),
            (0x1c00, 3),
        ] {
            assert_eq!(cart.peek_ppu(addr, &CIRAM), page);
        }
        assert_prg(cart, 0x8001, 3);
        assert_prg(cart, 0xa001, 4);
        assert_prg(cart, 0xc001, 14);
        assert_prg(cart, 0xe001, 15);
        // $9FFE and $9FFF decode; $A000 and above do not.
        write(cart, 0x9ffe, 0xfe);
        write(cart, 0x9fff, 9);
        assert_prg(cart, 0x8001, 9);
        write(cart, 0xa000, 7);
        write(cart, 0xa001, 1);
        write(cart, 0xe001, 1);
        assert_prg(cart, 0x8001, 9);
        assert_prg(cart, 0xa001, 4);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        assert!(!cart.irq_asserted());
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
    }
);

#[test]
fn mapper_076_wraps_small_roms_and_keeps_the_mirroring_pads() {
    let mut rom = Image {
        mapper: 76,
        submapper: 0,
        prg_16k: 2,
        chr_8k: 4,
        prg_memory: 0,
        chr_ram: 0,
    }
    .bytes();
    rom[6] |= 1;
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        mmc3_banks(cart, [0, 0, 0x11, 0, 0, 0, 5, 0]);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 2);
        assert_prg(cart, 0x8001, 1);
        assert_prg(cart, 0xc001, 2);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
    });
    round_trip_and_refuse_corruption(&mut sys, &rom);
}

board_case!(
    mapper_095_chr_bit_5_selects_ciram_page,
    (95, 0, 8, 4, 0, 0),
    |cart| {
        let mut ciram = CIRAM;
        ciram[0x400..].fill(0xb0);
        assert_eq!(cart.mirroring(), Mirroring::OneScreenLow);
        // R1 has bit 5 set. 32 KiB CHR-ROM ignores that bit for patterns.
        mmc3_banks(cart, [0x05, 0xe6, 0x27, 8, 9, 10, 0xf3, 0xf4]);
        for (addr, page) in [
            (0x0000, 4),
            (0x0400, 5),
            (0x0800, 6),
            (0x0c00, 7),
            (0x1000, 7),
            (0x1400, 8),
            (0x1800, 9),
            (0x1c00, 10),
        ] {
            assert_eq!(cart.peek_ppu(addr, &ciram), page);
        }
        assert_prg(cart, 0x8001, 3);
        assert_prg(cart, 0xa001, 4);
        assert_prg(cart, 0xc001, 14);
        assert_prg(cart, 0xe001, 15);
        // PPU A12 is high at $3000, so R2 to R5 choose the page there.
        for (addr, value) in [
            (0x2000, 0),
            (0x2400, 0),
            (0x2800, 0xb0),
            (0x2c00, 0xb0),
            (0x3000, 0xb0),
            (0x3400, 0),
        ] {
            assert_eq!(cart.peek_ppu(addr, &ciram), value);
        }
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        cart.write_ppu(0x2801, 0x37, &mut ciram, 0);
        assert_eq!(ciram[0x401], 0x37);
        write(cart, 0x8000, 0);
        write(cart, 0x8001, 0x20);
        assert_eq!(cart.mirroring(), Mirroring::OneScreenHigh);
        // There is no mirroring register at $A000.
        write(cart, 0xa000, 0);
        assert_eq!(cart.mirroring(), Mirroring::OneScreenHigh);
    }
);

board_case!(
    mapper_095_uses_bit_5_for_64k_chr,
    (95, 0, 2, 8, 0, 0),
    |cart| {
        mmc3_banks(cart, [0x3e, 0, 0x21, 0, 0, 0, 0, 0]);
        assert_eq!(cart.peek_ppu(0x0400, &CIRAM), 63);
        assert_eq!(cart.peek_ppu(0x1000, &CIRAM), 33);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
    }
);

board_case!(mapper_093_sunsoft2_chr_gate, (93, 0, 8, 0, 0, 7), |cart| {
    let mut ciram = CIRAM;
    write(cart, 0x8000, 0x31);
    cart.write_ppu(0, 0x5a, &mut ciram, 0);
    assert_prg(cart, 0x8001, 6);
    write(cart, 0x8000, 0x30);
    cart.write_ppu(0, 0xff, &mut ciram, 0);
    assert_eq!(cart.peek_ppu(0, &ciram), 0);
    write(cart, 0x8000, 0x31);
    assert_eq!(cart.peek_ppu(0, &ciram), 0x5a);
});

board_case!(mapper_094_un1rom_shifted_prg, (94, 1, 8, 0, 0, 7), |cart| {
    write(cart, 0x8001, 0x13);
    assert_prg(cart, 0x8001, 8);
    assert_prg(cart, 0xc001, 14);
});

board_case!(
    mapper_184_sunsoft1_high_chr_page,
    (184, 0, 2, 4, 0, 0),
    |cart| {
        write(cart, 0x6000, 0x12);
        assert_eq!(cart.peek_ppu(0, &CIRAM), 8);
        assert_eq!(cart.peek_ppu(0x1000, &CIRAM), 20);
    }
);

board_case!(
    mapper_210_namco175_mirrored_ram,
    (210, 1, 8, 8, 5, 0),
    |cart| {
        write(cart, 0xc000, 1);
        write(cart, 0x6000, 0x32);
        write(cart, 0xc000, 0);
        write(cart, 0x6800, 0x5a);
        assert_eq!(cart.peek_cpu(0x7000, 0), CpuReadResult::Driven(0x32));
        assert_eq!(prg_ram_range(cart), None);
    }
);

board_case!(
    mapper_232_camerica_swapped_outer,
    (232, 1, 16, 0, 0, 7),
    |cart| {
        write(cart, 0x8000, 8);
        write(cart, 0xc000, 2);
        assert_prg(cart, 0x8001, 20);
        assert_prg(cart, 0xc001, 22);
    }
);

fn serial_byte(cart: &mut NesBoard, value: u8) {
    for shift in (0..8).rev() {
        let data = ((value >> shift) & 1) << 6;
        write(cart, 0xfffd, data);
        write(cart, 0x800d, data | 0x20);
    }
    write(cart, 0x800d, 0x80);
    write(cart, 0x800d, 0xa0);
    assert_eq!(
        cart.peek_cpu(0x7000, 0xff),
        CpuReadResult::Partial {
            value: 0,
            mask: 0x10
        }
    );
    write(cart, 0x800d, 0x80);
}

fn serial_start(cart: &mut NesBoard) {
    write(cart, 0x800d, 0x60);
    write(cart, 0x800d, 0x20);
}

fn serial_stop(cart: &mut NesBoard) {
    write(cart, 0x800d, 0);
    write(cart, 0x800d, 0x20);
    write(cart, 0x800d, 0xa0);
}

fn serial_read(cart: &mut NesBoard) -> u8 {
    let mut value = 0;
    for _ in 0..8 {
        write(cart, 0x800d, 0xa0);
        value = (value << 1) | ((cart.peek_cpu(0x7fff, 0).resolve(0) >> 4) & 1);
        write(cart, 0x800d, 0x80);
    }
    write(cart, 0x800d, 0xa0);
    write(cart, 0x800d, 0x80);
    serial_stop(cart);
    value
}

fn bandai_eeprom(mapper: u16, submapper: u8, prg_memory: u8) {
    let rom = Image {
        mapper,
        submapper,
        prg_16k: 16,
        chr_8k: 8,
        prg_memory,
        chr_ram: 0,
    }
    .bytes();
    let mut sys = boot(&rom);
    let address = 0x35;
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        assert_eq!(cart.peek_cpu(0x6000, 0xa5).resolve(0xa5), 0xb5);
        assert_eq!(prg_ram_range(cart), None);
        serial_start(cart);
        if mapper == 16 {
            serial_byte(cart, 0xa0);
            serial_byte(cart, address);
        } else {
            serial_byte(cart, address << 1);
        }
        serial_byte(cart, 0x92);
        serial_stop(cart);
        assert!(!cart.nvram_dirty());
    });
    round_trip_and_refuse_corruption(&mut sys, &rom);

    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        cart.tick_m2(10_000);
        assert!(cart.nvram_dirty());
        assert_eq!(
            cart.prg_ram_block().unwrap().get(usize::from(address)),
            Some(0x92)
        );
        serial_start(cart);
        if mapper == 16 {
            serial_byte(cart, 0xa0);
            serial_byte(cart, address);
            write(cart, 0x800d, 0xa0);
            write(cart, 0x800d, 0x20);
            serial_byte(cart, 0xa1);
        } else {
            serial_byte(cart, (address << 1) | 1);
        }
        assert_eq!(serial_read(cart), 0x92);
        cart.clear_nvram_dirty();
        assert!(!cart.nvram_dirty());
    });
}

#[test]
fn bandai_016_x24c02_serial_pin_wiring_and_programming() {
    bandai_eeprom(16, 5, 0x20);
}

#[test]
fn bandai_159_x24c01_serial_pin_wiring_and_programming() {
    bandai_eeprom(159, 0, 0x10);
}

#[test]
fn namco340_mirroring_codes_and_no_wram() {
    let rom = Image {
        mapper: 210,
        submapper: 2,
        prg_16k: 8,
        chr_8k: 8,
        prg_memory: 0,
        chr_ram: 0,
    }
    .bytes();
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
        for (value, mirror) in [
            (0x03, Mirroring::OneScreenLow),
            (0x43, Mirroring::Vertical),
            (0x83, Mirroring::OneScreenHigh),
            (0xc3, Mirroring::Horizontal),
        ] {
            write(cart, 0xe000, value);
            assert_eq!(cart.mirroring(), mirror);
            assert_prg(cart, 0x8001, 3);
        }
    });
}

#[test]
fn tqrom_peek_map_combines_rom_and_ram_without_advancing_irq() {
    let rom = Image {
        mapper: 119,
        submapper: 0,
        prg_16k: 8,
        chr_8k: 8,
        prg_memory: 0,
        chr_ram: 7,
    }
    .bytes();
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        write(cart, 0x8000, 2);
        write(cart, 0x8001, 0x47);
        write(cart, 0xe001, 0);
        for cycle in 0..3 {
            cart.tick_m2(cycle);
        }
    });
    let before = digest(&mut sys);
    let map = chr_bank_map(sys.machine());
    assert_eq!(map.total_1k_banks, 72);
    assert_eq!(map.mapped_1k_banks[4], 71);
    assert!(map.all_physical_banks_readable);
    assert_eq!(digest(&mut sys), before);
    tamper(&mut sys, |m| m.cart.observe_ppu_addr(0x1000, 3));
    assert!(sys.machine().cart.irq_asserted());
}

#[test]
fn rambo_a12_filter_counts_actual_ppu_dots() {
    let rom = Image {
        mapper: 64,
        submapper: 0,
        prg_16k: 8,
        chr_8k: 8,
        prg_memory: 0,
        chr_ram: 0,
    }
    .bytes();
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        write(cart, 0xc001, 0);
        write(cart, 0xe001, 0);
        for dots in [30, 31] {
            cart.observe_ppu_addr(0, 0);
            for _ in 0..dots {
                cart.tick_ppu_dot();
            }
            cart.observe_ppu_addr(0x1000, 0);
            cart.tick_m2(0);
            assert!(!cart.irq_asserted());
            cart.tick_m2(1);
            assert_eq!(cart.irq_asserted(), dots == 31);
        }
    });
}

/// Load one `MMC1` register of the event board through `addr`. The two M2 ticks
/// after each write keep the consecutive-write filter open.
fn event_serial(cart: &mut NesBoard, addr: u16, value: u8) {
    for bit in 0..5 {
        write(cart, addr, (value >> bit) & 1);
        cart.tick_m2(0);
        cart.tick_m2(0);
    }
}

/// Set the elapsed M2 count shared by the two event boards in the register layout.
fn event_timer(cart: &mut NesBoard, count: u32) -> Result<(), StateError> {
    struct Bytes(Vec<u8>);
    impl top_state::Put for Bytes {
        fn put(&mut self, data: &[u8]) {
            self.0.extend_from_slice(data);
        }
    }
    let mut state = cart.save_state();
    let mut bytes = Bytes(Vec::new());
    state.tier2.put(&mut bytes);
    // Mapper, submapper and 18 register bytes come first.
    bytes.0[21..25].copy_from_slice(&count.to_be_bytes());
    state.tier2.get(&mut bytes.0.as_slice())?;
    cart.load_state(&state)
}

board_case!(
    mapper_105_event_prg_lock_and_chips,
    (105, 0, 16, 0, 7, 7),
    |cart| {
        // Bank 5 of the second chip is ready, but the lock hides it.
        event_serial(cart, 0xe000, 0x05);
        event_serial(cart, 0xa000, 0x1a);
        assert_prg(cart, 0x8001, 0);
        assert_prg(cart, 0xe001, 3);
        event_serial(cart, 0xa000, 0x0a);
        assert_prg(cart, 0x8001, 0);
        event_serial(cart, 0xa000, 0x1a);
        assert_prg(cart, 0x8001, 26);
        assert_prg(cart, 0xc001, 30);
        // The second chip has eight banks: bank bit 3 is not connected.
        event_serial(cart, 0xffff, 0x0d);
        assert_prg(cart, 0xa001, 27);
        // Mode 2 fixes its first bank, modes 0 and 1 switch 32 KiB.
        event_serial(cart, 0x9fff, 0x08);
        assert_prg(cart, 0x8001, 16);
        assert_prg(cart, 0xc001, 26);
        for mode in [0x00, 0x04] {
            event_serial(cart, 0x8000, mode);
            assert_prg(cart, 0x8001, 24);
            assert_prg(cart, 0xe001, 27);
        }
        // The first chip ignores the PRG mode and the bank at $E000.
        for mode in [0x00, 0x08, 0x0c] {
            event_serial(cart, 0x8000, mode);
            for bank in 0..4 {
                event_serial(cart, 0xbfff, 0x11 | (bank << 1));
                assert_prg(cart, 0x8001, bank * 4);
                assert_prg(cart, 0xe001, bank * 4 + 3);
            }
        }
        // The register at $C000 changes nothing, and neither does the CHR mode.
        event_serial(cart, 0x8000, 0x1c);
        event_serial(cart, 0xc000, 0x0f);
        assert_prg(cart, 0x8001, 12);
        // A console reset returns the lock and keeps the registers.
        cart.reset_m2_only();
        assert_prg(cart, 0x8001, 0);
        event_serial(cart, 0xa000, 0x08);
        assert_prg(cart, 0x8001, 0);
        event_serial(cart, 0xa000, 0x18);
        assert_prg(cart, 0x8001, 26);
        assert_prg(cart, 0xc001, 30);
    }
);

board_case!(
    mapper_105_event_serial_port_ram_and_mirroring,
    (105, 0, 16, 0, 7, 7),
    |cart| {
        let mut ciram = CIRAM;
        assert_eq!(cart.mirroring(), Mirroring::OneScreenLow);
        for (control, mirroring) in [
            (0x0d, Mirroring::OneScreenHigh),
            (0x0e, Mirroring::Vertical),
            (0x0f, Mirroring::Horizontal),
            (0x0c, Mirroring::OneScreenLow),
        ] {
            event_serial(cart, 0x8000, control);
            assert_eq!(cart.mirroring(), mirroring);
        }
        // Work RAM starts disconnected and follows bit 4 of $E000.
        write(cart, 0x6000, 0x11);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
        event_serial(cart, 0xe000, 0);
        write(cart, 0x7fff, 0x22);
        assert_eq!(cart.peek_cpu(0x7fff, 0), CpuReadResult::Driven(0x22));
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0));
        assert_eq!(cart.peek_cpu(0x5fff, 0), CpuReadResult::OpenBus);
        event_serial(cart, 0xe000, 0x10);
        assert_eq!(cart.peek_cpu(0x7fff, 0), CpuReadResult::OpenBus);
        assert_eq!(prg_ram_range(cart), None);

        // Only the address of the fifth write selects the register, and a write
        // below $8000 is not a serial write.
        for bit in [1, 0, 1, 1] {
            write(cart, 0xe000, bit);
            cart.tick_m2(0);
            cart.tick_m2(0);
        }
        write(cart, 0x7fff, 1);
        assert_eq!(cart.mirroring(), Mirroring::OneScreenLow);
        write(cart, 0x8000, 0);
        cart.tick_m2(0);
        assert_eq!(cart.mirroring(), Mirroring::OneScreenHigh);
        cart.tick_m2(0);

        // A data bit in the next cycle is ignored, one cycle later it is not.
        for bit in [0, 1, 1, 1, 0] {
            write(cart, 0x8000, bit);
            cart.tick_m2(0);
            write(cart, 0x8000, bit ^ 1);
            cart.tick_m2(0);
            cart.tick_m2(0);
        }
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        // Bit 7 empties the shift register even in the next cycle.
        write(cart, 0x8000, 1);
        cart.tick_m2(0);
        write(cart, 0x8000, 0x80);
        cart.tick_m2(0);
        cart.tick_m2(0);
        event_serial(cart, 0x8000, 0x0f);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);

        // CHR-RAM has no banks, whatever the CHR registers hold.
        cart.write_ppu(0x1234, 0x5a, &mut ciram, 0);
        event_serial(cart, 0x8000, 0x1f);
        event_serial(cart, 0xa000, 0x11);
        event_serial(cart, 0xc000, 0x00);
        assert_eq!(cart.peek_ppu(0x1234, &ciram), 0x5a);
        assert_eq!(cart.peek_ppu(0x0234, &ciram), 0);
    }
);

board_case!(mapper_105_event_timer, (105, 0, 16, 0, 7, 7), |cart| {
    // The counter does not run at power-on.
    cart.tick_m2(0);
    assert_eq!(event_timer(cart, 1), Err(StateError::InvalidScalar));
    event_serial(cart, 0xa000, 0);
    // Bits 29 and 27 must both be 1. The other switches are open.
    event_timer(cart, 0x0fff_ffff).unwrap();
    cart.tick_m2(0);
    assert!(!cart.irq_asserted());
    event_timer(cart, 0x1fff_ffff).unwrap();
    cart.tick_m2(0);
    assert!(!cart.irq_asserted());
    event_timer(cart, 0x27ff_fffe).unwrap();
    cart.tick_m2(0);
    assert!(!cart.irq_asserted());
    cart.tick_m2(0);
    assert!(cart.irq_asserted());
    // The request stays after the counter leaves its final value.
    event_timer(cart, 0x2fff_ffff).unwrap();
    cart.tick_m2(0);
    assert!(cart.irq_asserted());
    // Bit 4 of $A000 acknowledges and holds the counter at zero.
    event_serial(cart, 0xa000, 0x10);
    assert!(!cart.irq_asserted());
    assert_eq!(event_timer(cart, 1), Err(StateError::InvalidScalar));
    event_serial(cart, 0xa000, 0);
    // The final value without a request, and a 31-bit count, are refused.
    assert_eq!(
        event_timer(cart, 0x2800_0000),
        Err(StateError::InvalidScalar)
    );
    assert_eq!(
        event_timer(cart, 0x4000_0000),
        Err(StateError::InvalidScalar)
    );
    // The counter wraps after 30 bits.
    event_timer(cart, 0x27ff_ffff).unwrap();
    cart.tick_m2(0);
    event_timer(cart, 0x3fff_ffff).unwrap();
    cart.tick_m2(0);
    assert!(cart.irq_asserted());
    let wrapped = cart.save_state();
    assert_eq!(cart.validate_state(&wrapped), Ok(()));
    // A console reset ends the request.
    cart.reset_m2_only();
    assert!(!cart.irq_asserted());
    event_timer(cart, 0x27ff_ffff).unwrap();
    cart.tick_m2(0);
    assert!(cart.irq_asserted());
});

#[test]
fn mapper_105_header_defaults_and_refusals() {
    use top_cart::nes::{
        container::HardwareFields,
        loader::{GeometryError, Load, LoadError, load},
    };

    let image = |prg_16k, submapper| {
        Image {
            mapper: 105,
            submapper,
            prg_16k,
            chr_8k: 0,
            prg_memory: 7,
            chr_ram: 7,
        }
        .bytes()
    };
    // An iNES 1.0 header cannot state the two RAM chips of the board.
    let mut legacy = image(16, 0);
    legacy[7] &= !8;
    legacy[8..16].fill(0);
    let Load::Cartridge(cart) = load(&legacy, &HardwareFields::default()).unwrap() else {
        panic!("expected iNES cartridge");
    };
    assert_eq!(cart.board.prg_ram_bytes.value, 8192);
    assert_eq!(cart.board.prg_nvram_bytes.value, 0);
    assert_eq!(cart.board.chr_ram_bytes.value, 8192);
    assert!(cart.to_tier2().is_ok());

    assert!(matches!(
        load(&image(8, 0), &HardwareFields::default()),
        Err(LoadError::Geometry(GeometryError::PrgRom {
            bytes: 131_072
        }))
    ));
    assert!(matches!(
        load(&image(16, 1), &HardwareFields::default()),
        Err(LoadError::UnsupportedSubmapper {
            mapper: 105,
            submapper: 1
        })
    ));
}

#[test]
fn sunsoft4_licensing_expiry_stops_driving_prg() {
    let rom = Image {
        mapper: 68,
        submapper: 1,
        prg_16k: 16,
        chr_8k: 8,
        prg_memory: 0,
        chr_ram: 0,
    }
    .bytes();
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        write(cart, 0xf000, 3);
        write(cart, 0x6000, 0);
        for cycle in 0..107_519 {
            cart.tick_m2(cycle);
        }
        assert_prg(cart, 0x8001, 22);
        cart.tick_m2(107_519);
        assert_eq!(cart.prg_rom_offset(0x8001), None);
        assert_eq!(cart.peek_cpu(0x8001, 0), CpuReadResult::OpenBus);
        assert_prg(cart, 0xc001, 14);
    });
}

#[test]
fn legacy_ines_infers_bandai_and_holy_diver_wiring() {
    use top_cart::nes::{
        container::HardwareFields,
        loader::{Load, Provenance, load},
    };

    for (mapper, flags, submapper, nvram) in [(16, 0, 0, 256), (78, 8, 3, 0)] {
        let mut rom = Image {
            mapper,
            submapper: 0,
            prg_16k: 8,
            chr_8k: 4,
            prg_memory: 0,
            chr_ram: 0,
        }
        .bytes();
        rom[6] |= flags;
        rom[7] &= !8;
        let Load::Cartridge(cart) = load(&rom, &HardwareFields::default()).unwrap() else {
            panic!("expected iNES cartridge");
        };
        assert_eq!(cart.board.submapper.value, submapper);
        assert!(matches!(
            cart.board.submapper.provenance,
            Provenance::Inferred(_)
        ));
        assert_eq!(cart.board.prg_nvram_bytes.value, nvram);
        assert!(cart.to_tier2().is_ok());
    }
}

#[test]
fn rejects_tier2_memory_and_submapper_mismatches() {
    use top_cart::nes::{
        container::HardwareFields,
        loader::{GeometryError, LoadError, load},
    };

    let mut rom = Image {
        mapper: 119,
        submapper: 0,
        prg_16k: 8,
        chr_8k: 8,
        prg_memory: 0,
        chr_ram: 0,
    }
    .bytes();
    assert!(matches!(
        load(&rom, &HardwareFields::default()),
        Err(LoadError::Geometry(GeometryError::ChrMemory {
            ram: 0,
            nvram: 0
        }))
    ));
    rom[8] = 0x10;
    rom[11] = 7;
    assert!(matches!(
        load(&rom, &HardwareFields::default()),
        Err(LoadError::UnsupportedSubmapper {
            mapper: 119,
            submapper: 1
        })
    ));
}

board_case!(
    mapper_177_bank_mirroring_and_ram,
    (177, 0, 64, 0, 0x90, 7),
    |cart| {
        assert_prg(cart, 0x8001, 0);
        assert_prg(cart, 0xe001, 3);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        // Four RAM banks, each with its own contents.
        for bank in 0..4u8 {
            write(cart, 0x8000, bank << 6);
            write(cart, 0x6123, 0x50 + bank);
        }
        for bank in 0..4u8 {
            write(cart, 0xffff, bank << 6);
            assert_eq!(cart.peek_cpu(0x6123, 0), CpuReadResult::Driven(0x50 + bank));
        }
        write(cart, 0x8000, 0xbf);
        assert_prg(cart, 0x8001, 124);
        assert_prg(cart, 0xe001, 127);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        assert_eq!(cart.peek_cpu(0x5000, 0), CpuReadResult::OpenBus);
        // The latch survives a console reset.
        cart.reset_m2_only();
        assert_prg(cart, 0x8001, 124);
        assert_eq!(cart.peek_cpu(0x6123, 0), CpuReadResult::Driven(0x52));
    }
);

board_case!(
    mapper_240_latch_decodes_and_ram,
    (240, 0, 32, 16, 0x70, 0),
    |cart| {
        for (addr, value) in [(0x4800, 0x5a), (0x5fff, 0xf3), (0x4100, 0x2c)] {
            write(cart, addr, value);
            assert_prg(cart, 0x8001, (value >> 4) * 4);
            assert_eq!(cart.peek_ppu(0, &CIRAM), (value & 15) * 8);
            assert_eq!(cart.peek_ppu(0x1c00, &CIRAM), (value & 15) * 8 + 7);
        }
        // Neither decode matches, and ROM space has no register.
        for addr in [0x4020, 0x4200, 0x5600, 0x6000, 0x8000] {
            write(cart, addr, 0x11);
            assert_prg(cart, 0x8001, 8);
        }
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0x11));
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
    }
);

board_case!(mapper_241_bank_and_ram, (241, 0, 64, 0, 7, 7), |cart| {
    // ROM bytes do not change the value: there is no bus conflict.
    write(cart, 0x8001, 0x1f);
    assert_prg(cart, 0x8001, 124);
    write(cart, 0x8001, 0x22);
    assert_prg(cart, 0xe001, 11);
    write(cart, 0x7fff, 0x77);
    assert_eq!(cart.peek_cpu(0x7fff, 0), CpuReadResult::Driven(0x77));
    assert_prg(cart, 0xe001, 11);
    assert_eq!(cart.mirroring(), Mirroring::Horizontal);
    let mut ciram = CIRAM;
    cart.write_ppu(0x1fff, 0x3c, &mut ciram, 0);
    assert_eq!(cart.peek_ppu(0x1fff, &CIRAM), 0x3c);
});

/// Write the address latch: the data byte must not matter.
fn address_latch(cart: &mut NesBoard, bits: u16) {
    write(cart, 0x8000 | bits, 0xa5);
}

board_case!(mapper_227_modes, (227, 0, 64, 0, 0, 7), |cart| {
    let mut ciram = CIRAM;
    assert_prg(cart, 0x8001, 0);
    assert_prg(cart, 0xc001, 0);
    assert_eq!(cart.mirroring(), Mirroring::Vertical);
    // Outer bank 5 (address bits 8 and 5), inner bank 3.
    let banks = 0x0100 | 0x0020 | (3 << 2);
    let first = 5 * 16;
    // Upper window at inner bank 0, then 7.
    address_latch(cart, banks);
    assert_prg(cart, 0x8001, first + 6);
    assert_prg(cart, 0xc001, first);
    address_latch(cart, banks | 0x0200);
    assert_prg(cart, 0x8001, first + 6);
    assert_prg(cart, 0xe001, first + 15);
    // CHR-RAM accepts writes only in these two modes.
    cart.write_ppu(0x0010, 0x42, &mut ciram, 0);
    // One 16 KiB bank twice, then 32 KiB.
    address_latch(cart, banks | 0x0080);
    assert_prg(cart, 0x8001, first + 6);
    assert_prg(cart, 0xc001, first + 6);
    address_latch(cart, banks | 0x0083);
    assert_prg(cart, 0x8001, first + 4);
    assert_prg(cart, 0xc001, first + 6);
    assert_eq!(cart.mirroring(), Mirroring::Horizontal);
    cart.write_ppu(0x0010, 0x99, &mut ciram, 0);
    assert_eq!(cart.peek_ppu(0x0010, &CIRAM), 0x42);
    // Submapper 0 has no solder pad bit.
    address_latch(cart, banks | 0x0480);
    assert_prg(cart, 0x8001, first + 6);
    cart.reset_m2_only();
    assert_prg(cart, 0x8001, 0);
    assert_prg(cart, 0xc001, 0);
    assert_eq!(cart.mirroring(), Mirroring::Vertical);
});

board_case!(mapper_227_with_work_ram, (227, 0, 64, 0, 0x70, 7), |cart| {
    let mut ciram = CIRAM;
    // Mode bit 7 is clear, but this board has no UNROM-like mode.
    address_latch(cart, 0x0040 | (6 << 2) | 1);
    assert_prg(cart, 0x8001, 2 * 16 + 12);
    assert_prg(cart, 0xc001, 2 * 16 + 14);
    address_latch(cart, 0x0080);
    cart.write_ppu(0x0010, 0x99, &mut ciram, 0);
    assert_eq!(cart.peek_ppu(0x0010, &CIRAM), 0x99);
    write(cart, 0x6000, 0x31);
    assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0x31));
});

board_case!(
    mapper_242_two_chips_and_pads,
    (242, 0, 40, 0, 0, 7),
    |cart| {
        // The second chip answers after power-on and ignores the outer bank.
        assert_prg(cart, 0x8001, 64);
        address_latch(cart, 0x0060 | 0x0080 | (3 << 2));
        assert_prg(cart, 0x8001, 64 + 6);
        address_latch(cart, 0x0400 | 0x0060 | 0x0080 | (3 << 2));
        assert_prg(cart, 0x8001, 48 + 6);
        address_latch(cart, 0x0400 | 0x0200);
        assert_prg(cart, 0x8001, 0);
        assert_prg(cart, 0xe001, 15);
        // The solder pads replace the low five address lines.
        address_latch(cart, 0x0400 | 0x0100 | 0x0080);
        assert_eq!(cart.prg_rom_offset(0x803f), Some(0x20));
        cart.reset_m2_only();
        assert_prg(cart, 0xc001, 64);
    }
);

#[test]
fn latch_boards_legacy_memory_and_refusals() {
    use top_cart::nes::{
        container::HardwareFields,
        loader::{GeometryError, Load, LoadError, load},
    };

    let image = |mapper, prg_16k, chr_8k| {
        Image {
            mapper,
            submapper: 0,
            prg_16k,
            chr_8k,
            prg_memory: 0,
            chr_ram: 0,
        }
        .bytes()
    };
    // iNES 1.0: (mapper, CHR units, battery, volatile RAM, durable RAM)
    for (mapper, chr_8k, battery, ram, nvram) in [
        (177, 0, true, 0, 8192),
        (240, 1, false, 8192, 0),
        (241, 0, true, 0, 8192),
        (227, 0, false, 0, 0),
        (227, 0, true, 0, 8192),
        (242, 0, false, 0, 0),
    ] {
        let mut rom = image(mapper, 32, chr_8k);
        rom[6] |= u8::from(battery) * 2;
        rom[7] &= !8;
        rom[8..16].fill(0);
        let Load::Cartridge(cart) = load(&rom, &HardwareFields::default()).unwrap() else {
            panic!("expected iNES cartridge");
        };
        assert_eq!(cart.board.prg_ram_bytes.value, ram);
        assert_eq!(cart.board.prg_nvram_bytes.value, nvram);
        assert!(cart.to_tier2().is_ok());
    }

    let mut rom = image(227, 64, 0);
    rom[8] = 0x10;
    assert!(matches!(
        load(&rom, &HardwareFields::default()),
        Err(LoadError::UnsupportedSubmapper {
            mapper: 227,
            submapper: 1
        })
    ));
    let mut rom = image(242, 64, 0);
    rom[11] = 7;
    assert!(matches!(
        load(&rom, &HardwareFields::default()),
        Err(LoadError::Geometry(GeometryError::PrgRom { .. }))
    ));
}

board_case!(
    mapper_162_modes_and_pattern_switch,
    (162, 0, 128, 0, 0x70, 7),
    |cart| {
        // 32 KiB bank 2 after power-on.
        assert_prg(cart, 0x8001, 8);
        write(cart, 0x5000, 0x0d);
        write(cart, 0x52ff, 0x01);
        // (mode, $5100, 32 KiB bank): $5000 gives A18-A15 = 1101.
        for (mode, alternative, bank) in [
            (0, 0, 0x1e),
            (0, 2, 0x1f),
            (1, 0, 0x1f),
            (4, 0, 0x1c),
            (4, 2, 0x1d),
            (5, 0, 0x1d),
            (7, 0, 0x1d),
        ] {
            write(cart, 0x5300, mode);
            write(cart, 0x5100, alternative);
            assert_prg(cart, 0x8001, bank * 4);
            assert_prg(cart, 0xe001, bank * 4 + 3);
        }
        assert_eq!(cart.peek_cpu(0x5100, 0), CpuReadResult::OpenBus);

        let mut ciram = CIRAM;
        write(cart, 0x5000, 0);
        cart.write_ppu(0x0010, 0x11, &mut ciram, 0);
        cart.write_ppu(0x1010, 0x22, &mut ciram, 0);
        // PPU A9 is taken when A13 rises, and later addresses do not matter.
        cart.observe_ppu_addr(0x0000, 0);
        cart.observe_ppu_addr(0x2200, 0);
        cart.observe_ppu_addr(0x2000, 0);
        assert_eq!(cart.peek_ppu(0x0010, &CIRAM), 0x11);
        write(cart, 0x5000, 0x80);
        assert_eq!(cart.peek_ppu(0x0010, &CIRAM), 0x22);
        assert_eq!(cart.peek_ppu(0x1010, &CIRAM), 0x22);
        cart.observe_ppu_addr(0x0010, 0);
        assert_eq!(cart.peek_ppu(0x0010, &CIRAM), 0x22);
        cart.observe_ppu_addr(0x2de0, 0);
        assert_eq!(cart.peek_ppu(0x1010, &CIRAM), 0x11);
        write(cart, 0x7000, 0x5a);
        cart.reset_m2_only();
        assert_prg(cart, 0x8001, 8);
        assert_eq!(cart.peek_ppu(0x1010, &CIRAM), 0x22);
        assert_eq!(cart.peek_cpu(0x7000, 0), CpuReadResult::Driven(0x5a));
    }
);

board_case!(
    mapper_163_mode_swap_and_feedback,
    (163, 0, 128, 0, 0x70, 7),
    |cart| {
        let feedback = |cart: &NesBoard, addr| cart.peek_cpu(addr, 0);
        let bit = |value| CpuReadResult::Partial { value, mask: 4 };
        assert_prg(cart, 0x8001, 12);
        write(cart, 0x5000, 0x09);
        assert_prg(cart, 0x8001, 11 * 4);
        write(cart, 0x5300, 4);
        assert_prg(cart, 0x8001, 9 * 4);
        write(cart, 0x5200, 1);
        assert_prg(cart, 0x8001, 25 * 4);
        // Bit 0 of the mode swaps later writes, not the stored values.
        write(cart, 0x5300, 5);
        assert_prg(cart, 0x8001, 25 * 4);
        write(cart, 0x5000, 0x09);
        assert_prg(cart, 0x8001, 26 * 4);

        assert_eq!(feedback(cart, 0x5500), bit(4));
        write(cart, 0x5100, 4);
        assert_eq!(feedback(cart, 0x5500), bit(0));
        assert_eq!(feedback(cart, 0x5101), bit(0));
        assert_eq!(feedback(cart, 0x5000), CpuReadResult::OpenBus);
        // The enable bit of a flip is swapped too.
        write(cart, 0x5101, 1);
        assert_eq!(feedback(cart, 0x5500), bit(0));
        write(cart, 0x5101, 2);
        assert_eq!(feedback(cart, 0x5500), bit(4));
        write(cart, 0x5300, 4);
        write(cart, 0x5101, 1);
        assert_eq!(feedback(cart, 0x5500), bit(0));
        cart.reset_m2_only();
        assert_eq!(feedback(cart, 0x5500), bit(4));
        assert_prg(cart, 0x8001, 12);
    }
);

board_case!(
    mapper_163_joined_high_address_lines,
    (163, 0, 64, 0, 0x70, 7),
    |cart| {
        write(cart, 0x5300, 4);
        for high in [1, 2, 3] {
            write(cart, 0x5200, high);
            assert_prg(cart, 0x8001, 64);
        }
        write(cart, 0x5200, 0);
        assert_prg(cart, 0x8001, 0);
    }
);

board_case!(
    mapper_178_prg_modes_and_ram_banks,
    (178, 0, 64, 0, 0x90, 7),
    |cart| {
        // Outer bank 5, inner bank 3: 16 KiB bank 43.
        write(cart, 0x4802, 5);
        write(cart, 0x4801, 3);
        for (mode, low, high) in [(0, 42, 43), (2, 43, 47), (4, 43, 43), (6, 43, 47)] {
            write(cart, 0x4800, mode);
            assert_prg(cart, 0x8001, low * 2);
            assert_prg(cart, 0xe001, high * 2 + 1);
        }
        write(cart, 0x4801, 2);
        assert_prg(cart, 0xc001, 46 * 2);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        write(cart, 0x4800, 1);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        for bank in 0..4u8 {
            write(cart, 0x4803, bank);
            write(cart, 0x6001, 0x40 + bank);
        }
        write(cart, 0x4803, 6);
        assert_eq!(cart.peek_cpu(0x6001, 0), CpuReadResult::Driven(0x42));
        write(cart, 0x4804, 0xff);
        assert_prg(cart, 0x8001, 42 * 2);
    }
);

board_case!(
    mapper_551_chr_rom_and_fixed_mirroring,
    (551, 0, 32, 16, 7, 0),
    |cart| {
        write(cart, 0x4803, 0x1b);
        assert_eq!(cart.peek_ppu(0x0400, &CIRAM), 11 * 8 + 1);
        write(cart, 0x4800, 3);
        write(cart, 0x4801, 4);
        write(cart, 0x4802, 1);
        assert_prg(cart, 0x8001, 12 * 2);
        assert_prg(cart, 0xc001, 15 * 2);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        write(cart, 0x4800, 2);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        write(cart, 0x7fff, 0x5a);
        assert_eq!(cart.peek_cpu(0x7fff, 0), CpuReadResult::Driven(0x5a));
    }
);

#[test]
fn waixing_boards_legacy_memory() {
    use top_cart::nes::{
        container::HardwareFields,
        loader::{Load, load},
    };

    for (mapper, bytes) in [(162, 8192), (163, 8192), (178, 32768)] {
        for battery in [false, true] {
            let mut rom = Image {
                mapper,
                submapper: 0,
                prg_16k: 32,
                chr_8k: 0,
                prg_memory: 0,
                chr_ram: 0,
            }
            .bytes();
            rom[6] |= u8::from(battery) * 2;
            rom[7] &= !8;
            rom[8..16].fill(0);
            let Load::Cartridge(cart) = load(&rom, &HardwareFields::default()).unwrap() else {
                panic!("expected iNES cartridge");
            };
            let expected = if battery { (0, bytes) } else { (bytes, 0) };
            assert_eq!(cart.board.prg_ram_bytes.value, expected.0);
            assert_eq!(cart.board.prg_nvram_bytes.value, expected.1);
            assert!(cart.to_tier2().is_ok());
        }
    }
}

fn chr_page(cart: &NesBoard, addr: u16) -> Option<u16> {
    let NesBoard::Tier2(board) = cart else {
        panic!("MMC3 boards are tier-2 boards");
    };
    board.mapped_chr_page(addr)
}

board_case!(
    mapper_121_kasheng_a9713_protection_and_outer_bank,
    (121, 0, 32, 64, 0, 0),
    |cart| {
        mmc3_banks(cart, [2, 4, 6, 7, 8, 9, 5, 6]);
        assert_prg_pages(cart, [5, 6, 30, 31]);
        for (index, value) in (0..).zip([0x83, 0x83, 0x42, 0x00]) {
            write(cart, 0x5000, index);
            assert_eq!(cart.peek_cpu(0x5fff, 0), CpuReadResult::Driven(value));
        }
        // Data bits 0-5 arrive in reverse order: $28 is bank 5.
        write(cart, 0x8003, 0x26);
        write(cart, 0x8001, 0x28);
        assert_prg(cart, 0xe001, 5);
        write(cart, 0x8003, 0x28);
        write(cart, 0x8001, 0x30);
        assert_prg(cart, 0xc001, 3);
        write(cart, 0x8003, 0x2a);
        write(cart, 0x8001, 0x04);
        assert_prg(cart, 0xa001, 8);
        assert_prg(cart, 0xe001, 5);
        write(cart, 0x8003, 0x2f);
        assert_prg(cart, 0xa001, 8);
        write(cart, 0x8003, 0x3c);
        assert_prg(cart, 0xe001, 8);
        // A value of zero changes nothing at index $2C.
        write(cart, 0x8001, 0);
        write(cart, 0x8003, 0x2c);
        assert_prg(cart, 0xe001, 8);
        write(cart, 0x8003, 0);
        mmc3_banks(cart, [2, 4, 6, 7, 8, 9, 5, 6]);
        assert_prg_pages(cart, [5, 6, 30, 31]);
        write(cart, 0x5180, 0x80);
        assert_prg_pages(cart, [37, 38, 62, 63]);
        assert_eq!(chr_page(cart, 0), Some(258));
        assert_eq!(chr_page(cart, 0x1000), Some(262));
        write(cart, 0x5200, 0);
        assert_prg_pages(cart, [37, 38, 62, 63]);
    }
);

board_case!(
    mapper_121_kasheng_a9711_chr_a18_is_ppu_a12,
    (121, 0, 16, 64, 0, 0),
    |cart| {
        mmc3_banks(cart, [2, 4, 6, 7, 8, 9, 5, 6]);
        write(cart, 0x5180, 0x80);
        assert_prg_pages(cart, [5, 6, 30, 31]);
        assert_eq!(chr_page(cart, 0), Some(2));
        assert_eq!(chr_page(cart, 0x1000), Some(262));
        write(cart, 0x8000, 0x80);
        assert_eq!(chr_page(cart, 0), Some(6));
        assert_eq!(chr_page(cart, 0x1000), Some(258));
    }
);

board_case!(
    mapper_195_chr_rom_write_moves_the_ram_window,
    (195, 0, 32, 32, 0x70, 7),
    |cart| {
        let mut ciram = CIRAM;
        // Power-on: banks $28-$2B are RAM.
        mmc3_banks(cart, [0, 0x82, 0x28, 0x29, 0x4c, 0xca, 1, 2]);
        cart.write_ppu(0x1000, 0xd0, &mut ciram, 0);
        cart.write_ppu(0x1400, 0xd1, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x1000, &ciram), 0xd0);
        assert_eq!(cart.peek_ppu(0x1400, &ciram), 0xd1);
        assert_eq!(cart.peek_ppu(0, &ciram), 0);
        // A write to bank $82 moves the window to $00-$03, the same RAM pages.
        cart.write_ppu(0x0800, 0xee, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x0800, &ciram), 0x82);
        assert_eq!(cart.peek_ppu(0x1000, &ciram), 0x28);
        assert_eq!(cart.peek_ppu(0, &ciram), 0xd0);
        assert_eq!(cart.peek_ppu(0x400, &ciram), 0xd1);
        // A write to bank $CA disconnects the RAM.
        cart.write_ppu(0x1c00, 0xee, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0, &ciram), 0);
        assert_eq!(cart.peek_ppu(0x1800, &ciram), 0x4c);
        // Bank $88 selects $4C-$4F, the upper 4 KiB of the RAM.
        mmc3_banks(cart, [0, 0x82, 0x28, 0x88, 0x4c, 0xca, 1, 2]);
        cart.write_ppu(0x1400, 0xee, &mut ciram, 0);
        cart.write_ppu(0x1800, 0xd4, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x1800, &ciram), 0xd4);
        assert_eq!(cart.peek_ppu(0x1000, &ciram), 0x28);
    }
);

board_case!(
    mapper_199_large_prg_and_work_ram_below_6000,
    (199, 0, 64, 0, 0x90, 7),
    |cart| {
        mmc3_banks(cart, [9, 9, 9, 9, 9, 9, 0x45, 0x7a]);
        assert_prg_pages(cart, [0x45, 0x7a, 0x7e, 0x7f]);
        write(cart, 0x8000, 0x46);
        assert_prg_pages(cart, [0x7e, 0x7a, 0x45, 0x7f]);
        write(cart, 0x8001, 5);
        assert_prg_pages(cart, [0x7e, 0x7a, 5, 0x7f]);
        // The CHR registers do not bank the RAM.
        let mut ciram = CIRAM;
        for (slot, value) in (0u16..8).zip(0xc0..) {
            cart.write_ppu(slot * 0x400, value, &mut ciram, 0);
        }
        for (slot, value) in (0u16..8).zip(0xc0..) {
            assert_eq!(cart.peek_ppu(slot * 0x400, &ciram), value);
        }
        for (addr, value) in [(0x5000, 1), (0x6000, 2), (0x7000, 3)] {
            write(cart, addr, value);
        }
        for (addr, value) in [(0x5000, 1), (0x6000, 2), (0x7000, 3)] {
            assert_eq!(cart.peek_cpu(addr, 0), CpuReadResult::Driven(value));
        }
        assert_eq!(cart.peek_cpu(0x4fff, 0), CpuReadResult::OpenBus);
    }
);

#[test]
fn waixing_mmc3_boards_legacy_memory() {
    for (mapper, chr_8k, bytes) in [(195, 32, 0x2000), (199, 0, 0x8000)] {
        let mut rom = Image {
            mapper,
            submapper: 0,
            prg_16k: 32,
            chr_8k,
            prg_memory: 0x70,
            chr_ram: 0,
        }
        .bytes();
        // An iNES 1.0 header states neither RAM size.
        rom[7] &= !8;
        rom[8..16].fill(0);
        let sys = boot(&rom);
        let NesBoard::Tier2(board) = &sys.machine().cart else {
            panic!("mapper {mapper} is a tier-2 board");
        };
        assert_eq!(board.chr_ram_block().unwrap().len(), 0x2000);
        assert_eq!(board.prg_ram_len(), bytes);
        assert!(board.battery());
    }
}

board_case!(
    mapper_268_0_outer_banks_and_lockout,
    (268, 0, 128, 0, 0x07, 0x0c),
    |cart| {
        // Power-on: the MMC3 drives PRG A18 to A13, and CHR A17 to A10.
        assert_prg(cart, 0xe001, 63);
        mmc3_banks(cart, [2, 0x84, 6, 7, 8, 9, 0x85, 0x46]);
        assert_prg_pages(cart, [5, 6, 62, 63]);
        assert_eq!(chr_page(cart, 0x0800), Some(0x84));
        assert_eq!(chr_page(cart, 0x1c00), Some(9));
        // The MMC3 also drives A19 and A20, with eight-bit bank numbers.
        write(cart, 0x6ff9, 0x60);
        assert_prg_pages(cart, [0x85, 0x46, 0xfe, 0xff]);
        // A20 to A17 from the outer registers: a 128 KiB window.
        write(cart, 0x6000, 0x45);
        write(cart, 0x6001, 0x90);
        assert_prg_pages(cart, [0xd5, 0xd6, 0xde, 0xdf]);
        // CHR A17 from bit 3 of the first register.
        write(cart, 0x6000, 0xc8);
        assert_eq!(chr_page(cart, 0), Some(0x82));
        assert_eq!(chr_page(cart, 0x0800), Some(0x84));
        write(cart, 0x6000, 0xc0);
        assert_eq!(chr_page(cart, 0x0800), Some(4));
        assert_prg_pages(cart, [0x85, 0x86, 0x8e, 0x8f]);
        // Other addresses do not reach the registers.
        write(cart, 0x7000, 0x47);
        write(cart, 0x5000, 0x47);
        assert_prg_pages(cart, [0x85, 0x86, 0x8e, 0x8f]);
        write(cart, 0x6003, 0x80);
        for register in [0x6000, 0x6001, 0x6003] {
            write(cart, register, 0x17);
        }
        assert_prg_pages(cart, [0x85, 0x86, 0x8e, 0x8f]);
        // PRG-RAM ignores the write-protect bit.
        write(cart, 0xa001, 0xc0);
        write(cart, 0x6000, 0x5a);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0x5a));
        write(cart, 0xa001, 0);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
        // A console reset ends the lockout and returns to the first window.
        cart.reset_m2_only();
        assert_prg_pages(cart, [5, 6, 62, 63]);
    }
);

board_case!(mapper_268_1_nrom_mode, (268, 1, 128, 0, 0, 0x0c), |cart| {
    write(cart, 0x5000, 0x41);
    write(cart, 0x5001, 0x80);
    // 16 KiB bank 5 of the 128 KiB block.
    write(cart, 0x5003, 0x1a);
    assert_prg_pages(cart, [26, 27, 26, 27]);
    write(cart, 0x5001, 0x82);
    assert_prg_pages(cart, [24, 25, 26, 27]);
    write(cart, 0x5002, 0x0f);
    assert_eq!(chr_page(cart, 0x1c00), Some(0x7f));
    // The three line enables are active low, and the lock keeps them.
    write(cart, 0x5002, 0xaf);
    assert_eq!(chr_page(cart, 0), Some(0x58));
    write(cart, 0x5002, 0x04);
    assert_eq!(chr_page(cart, 0), Some(0x00));
    write(cart, 0x5002, 0x02);
    assert_eq!(chr_page(cart, 0), Some(0x10));
    // No interrupt leaves the chip in this mode.
    write(cart, 0xc000, 1);
    write(cart, 0xc001, 0);
    write(cart, 0xe001, 0);
    clock_a12(cart);
    clock_a12(cart);
    assert!(!cart.irq_asserted());
    write(cart, 0x5003, 0);
    assert!(cart.irq_asserted());
});

board_case!(mapper_268_weird_mode, (268, 1, 128, 0, 0, 0x0c), |cart| {
    mmc3_banks(cart, [3, 0x85, 6, 7, 8, 9, 5, 6]);
    assert_eq!(chr_page(cart, 0), Some(2));
    write(cart, 0x5003, 0x40);
    assert_prg_pages(cart, [5, 6, 0, 0]);
    for (addr, page) in [(0, 3), (0x400, 0), (0x800, 0x85), (0xc00, 0), (0x1000, 6)] {
        assert_eq!(chr_page(cart, addr), Some(page));
    }
    write(cart, 0x8000, 0x40);
    assert_prg_pages(cart, [62, 6, 5, 63]);
});

board_case!(
    mapper_268_2_revision_b_layout,
    (268, 2, 128, 0, 0, 0x0c),
    |cart| {
        write(cart, 0x7000, 0x40);
        // PRG A20 is bit 3, and a clear bit 4 selects a 32 KiB bank.
        write(cart, 0x7001, 0x88);
        write(cart, 0x7003, 0x12);
        assert_prg_pages(cart, [0x80, 0x81, 0x82, 0x83]);
        write(cart, 0x7001, 0x98);
        assert_prg_pages(cart, [0x82, 0x83, 0x82, 0x83]);
        write(cart, 0x6001, 0);
        assert_prg_pages(cart, [0x82, 0x83, 0x82, 0x83]);
    }
);

board_case!(
    mapper_268_3_chr_rom_offset,
    (268, 3, 8, 128, 0, 0),
    |cart| {
        write(cart, 0x5000, 0xb8);
        mmc3_banks(cart, [2, 4, 6, 7, 8, 9, 5, 6]);
        assert_eq!(chr_page(cart, 0), Some(0x382));
        write(cart, 0x5000, 0x90);
        assert_eq!(chr_page(cart, 0x1000), Some(0x106));
    }
);

board_case!(
    mapper_224_registers_and_latch_zero,
    (224, 0, 128, 0, 0x70, 0x0c),
    |cart| {
        write(cart, 0x6001, 0x60);
        assert_prg(cart, 0xe001, 63);
        write(cart, 0x5001, 0x60);
        assert_prg(cart, 0xe001, 255);
        assert_eq!(
            irqs_with_latch_zero(cart, 0xc000, 0xc001),
            [true, false, false]
        );
    }
);

board_case!(
    mapper_176_outer_bank_modes,
    (176, 0, 64, 64, 0, 7),
    |cart| {
        mmc3_banks(cart, [2, 4, 6, 7, 8, 9, 5, 6]);
        assert_prg_pages(cart, [5, 6, 62, 63]);
        // Address bit 4 must be set, and the MMC3 ignores addresses with A1 set.
        write(cart, 0x5021, 0x25);
        write(cart, 0x9fff, 0x0b);
        assert_prg_pages(cart, [5, 6, 62, 63]);
        write(cart, 0x5011, 0x25);
        for (mode, pages) in (0..).zip([
            [69, 70, 126, 127],
            [69, 70, 94, 95],
            [69, 70, 78, 79],
            [74, 75, 74, 75],
            [72, 73, 74, 75],
            [70, 71, 78, 79],
        ]) {
            write(cart, 0x5ff0, mode);
            assert_prg_pages(cart, pages);
        }
        write(cart, 0x5012, 0x3d);
        for (mode, page) in [(0, 258), (0x10, 386), (0x40, 488), (0x60, 512)] {
            write(cart, 0x5010, mode);
            assert_eq!(chr_page(cart, 0), Some(page));
        }
        assert_eq!(chr_page(cart, 0x0400), Some(513));
    }
);

board_case!(
    mapper_176_extended_mode_and_cnrom_latch,
    (176, 1, 128, 64, 0, 0),
    |cart| {
        mmc3_banks(cart, [2, 4, 6, 7, 8, 9, 0x85, 0x86]);
        assert_prg_pages(cart, [0x85, 0x86, 0xfe, 0xff]);
        write(cart, 0x5013, 2);
        for (index, value) in [
            (8, 0x11),
            (9, 0x12),
            (10, 0x21),
            (11, 0x22),
            (12, 0x77),
            (0, 3),
            (1, 5),
        ] {
            write(cart, 0x8000, index);
            write(cart, 0x8001, value);
        }
        assert_prg_pages(cart, [0x85, 0x86, 0x11, 0x12]);
        for (addr, page) in [
            (0, 3),
            (0x400, 0x21),
            (0x800, 5),
            (0xc00, 0x22),
            (0x1000, 6),
        ] {
            assert_eq!(chr_page(cart, addr), Some(page));
        }
        write(cart, 0x8000, 0xc6);
        assert_prg_pages(cart, [0x11, 0x86, 0x85, 0x12]);
        assert_eq!(chr_page(cart, 0), Some(6));
        assert_eq!(chr_page(cart, 0x1400), Some(0x21));
        write(cart, 0x5013, 0x44);
        assert_prg_pages(cart, [0xfe, 0x86, 0x85, 0xff]);
        assert_eq!(chr_page(cart, 0x1000), Some(2));
        assert_eq!(chr_page(cart, 0x1400), Some(3));
        write(cart, 0x5012, 0x0d);
        write(cart, 0x8002, 0x42);
        for (mode, page) in [(0x40, 0x0e * 8), (0x50, 0x0c * 8), (0x60, 0x0d * 8)] {
            write(cart, 0x5010, mode);
            assert_eq!(chr_page(cart, 0), Some(page));
        }
    }
);

board_case!(
    mapper_176_waixing_ram_register,
    (176, 2, 128, 32, 0x90, 7),
    |cart| {
        // $46 and $47 select each other's register.
        write(cart, 0x8000, 0x46);
        write(cart, 0x8001, 9);
        assert_prg_pages(cart, [62, 9, 0, 63]);
        write(cart, 0xa000, 2);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        write(cart, 0xa001, 0xa1);
        assert_eq!(cart.mirroring(), Mirroring::OneScreenLow);
        write(cart, 0xa000, 3);
        assert_eq!(cart.mirroring(), Mirroring::OneScreenHigh);
        // The outer registers are RAM now: the second half of bank 2.
        write(cart, 0x6000, 0x11);
        write(cart, 0x5011, 0x55);
        assert_eq!(cart.peek_cpu(0x5011, 0), CpuReadResult::Driven(0x55));
        assert_prg_pages(cart, [62, 9, 0, 63]);
        write(cart, 0xa001, 0xe2);
        assert_eq!(cart.peek_cpu(0x7011, 0), CpuReadResult::Driven(0x55));
        assert_eq!(cart.peek_cpu(0x5011, 0), CpuReadResult::OpenBus);
        write(cart, 0x5011, 0x20);
        assert_prg_pages(cart, [126, 73, 64, 127]);
        write(cart, 0xa001, 0xa1);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0x11));
        write(cart, 0xa001, 0x21);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
        // The first 8 KiB of CHR space become RAM.
        mmc3_banks(cart, [0, 8, 1, 9, 2, 10, 0, 0]);
        let mut ciram = CIRAM;
        write(cart, 0xa001, 0xa4);
        cart.write_ppu(0x1000, 0xd1, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x0400, &ciram), 0xd1);
        assert_eq!(cart.peek_ppu(0x0800, &ciram), 8);
        write(cart, 0xa001, 0x84);
        assert_eq!(cart.peek_ppu(0x0400, &ciram), 1);
    }
);

board_case!(
    mapper_176_submapper_3_decodes_three_address_bits,
    (176, 3, 128, 64, 0, 0),
    |cart| {
        mmc3_banks(cart, [2, 4, 6, 7, 8, 9, 5, 6]);
        assert_prg_pages(cart, [5, 6, 0xfe, 0xff]);
        write(cart, 0x5010, 1);
        write(cart, 0x5011, 0x40);
        write(cart, 0x5015, 0xff);
        write(cart, 0x5016, 0xff);
        assert_prg_pages(cart, [133, 134, 158, 159]);
        assert_eq!(chr_page(cart, 0), Some(2));
    }
);

board_case!(
    mapper_176_submapper_5_upper_prg_register,
    (176, 5, 128, 64, 0, 0),
    |cart| {
        mmc3_banks(cart, [2, 4, 6, 7, 8, 9, 5, 6]);
        write(cart, 0x5011, 0x65);
        write(cart, 0x4fff, 2);
        assert_prg_pages(cart, [133, 134, 190, 191]);
        write(cart, 0x5010, 3);
        assert_prg_pages(cart, [138, 139, 138, 139]);
    }
);

board_case!(
    mapper_091_banks_and_a12_counter,
    (91, 0, 32, 128, 0, 0),
    |cart| {
        for (addr, value) in [
            (0x6ffc, 0x81),
            (0x6001, 2),
            (0x6002, 3),
            (0x6003, 4),
            (0x7000, 0xf5),
            (0x7ffd, 6),
        ] {
            write(cart, addr, value);
        }
        assert_prg_pages(cart, [5, 6, 14, 15]);
        assert_eq!(chr_page(cart, 0x0400), Some(0x103));
        assert_eq!(chr_page(cart, 0x1c00), Some(9));
        // The outer banks come from the address, not from the data.
        write(cart, 0x9ff5, 0);
        assert_prg_pages(cart, [37, 38, 46, 47]);
        assert_eq!(chr_page(cart, 0x0400), Some(0x303));
        write(cart, 0xa000, 0);
        assert_prg_pages(cart, [37, 38, 46, 47]);

        let edges = |cart: &mut NesBoard, count| {
            for _ in 0..count {
                cart.observe_ppu_addr(0, 0);
                cart.observe_ppu_addr(0x1000, 0);
                cart.observe_ppu_addr(0x1fff, 0);
            }
            cart.irq_asserted()
        };
        assert!(!edges(cart, 100));
        write(cart, 0x7007, 0);
        assert!(!edges(cart, 63));
        assert!(edges(cart, 1));
        assert!(edges(cart, 1));
        write(cart, 0x7006, 0);
        assert!(!edges(cart, 100));
        write(cart, 0x7003, 0);
        assert!(!edges(cart, 5));
    }
);

board_case!(
    mapper_156_ten_bit_chr_banks,
    (156, 0, 64, 128, 7, 0),
    |cart| {
        assert_eq!(cart.mirroring(), Mirroring::OneScreenLow);
        for slot in 0u8..8 {
            let reg = 0xc000 | u16::from(slot & 3) | (u16::from(slot & 4) << 1);
            write(cart, reg, 0x10 + slot);
            write(cart, reg | 4, 0xfc | (slot & 3));
        }
        for slot in 0u16..8 {
            let page = ((slot & 3) << 8) | (0x10 + slot);
            assert_eq!(chr_page(cart, slot * 0x400), Some(page));
        }
        write(cart, 0xffd0, 0x85);
        assert_prg_pages(cart, [10, 11, 126, 127]);
        write(cart, 0xc014, 1);
        assert_eq!(cart.mirroring(), Mirroring::Horizontal);
        write(cart, 0xc014, 0);
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        write(cart, 0x7fff, 0x5a);
        assert_eq!(cart.peek_cpu(0x7fff, 0), CpuReadResult::Driven(0x5a));
    }
);

board_case!(
    mapper_518_prg_sizes_and_chr_ram_switch,
    (518, 0, 128, 0, 7, 7),
    |cart| {
        write(cart, 0x5000, 0x83);
        assert_prg_pages(cart, [6, 7, 0, 1]);
        write(cart, 0x5000, 0x43);
        assert_prg_pages(cart, [134, 135, 0, 1]);
        write(cart, 0x5000, 3);
        write(cart, 0x5200, 6);
        assert_prg_pages(cart, [12, 13, 14, 15]);
        assert_eq!(
            cart.peek_cpu(0x5300, 0),
            CpuReadResult::Partial {
                value: 0x8f,
                mask: 0x8f
            }
        );
        let mut ciram = CIRAM;
        // A write to the first half is not switched.
        cart.observe_ppu_addr(0x2400, 0);
        cart.write_ppu(0x0123, 0xa1, &mut ciram, 0);
        cart.write_ppu(0x1123, 0xa2, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x0123, &ciram), 0xa2);
        // The latch keeps its value until the next rising edge of A13.
        cart.observe_ppu_addr(0x2000, 0);
        assert_eq!(cart.peek_ppu(0x0123, &ciram), 0xa2);
        cart.observe_ppu_addr(0x0000, 0);
        assert_eq!(cart.peek_ppu(0x0123, &ciram), 0xa2);
        cart.observe_ppu_addr(0x2000, 0);
        assert_eq!(cart.peek_ppu(0x0123, &ciram), 0xa1);
        assert_eq!(cart.peek_ppu(0x1123, &ciram), 0xa2);
        // With horizontal nametables, $2800 is the second page.
        write(cart, 0x5200, 3);
        cart.observe_ppu_addr(0x0000, 0);
        cart.observe_ppu_addr(0x2800, 0);
        assert_eq!(cart.peek_ppu(0x0123, &ciram), 0xa2);
        write(cart, 0x5200, 1);
        assert_eq!(cart.peek_ppu(0x0123, &ciram), 0xa1);
    }
);

board_case!(
    mapper_012_chr_a18_for_each_pattern_table,
    (12, 0, 16, 64, 0, 0),
    |cart| {
        mmc3_banks(cart, [2, 4, 6, 7, 8, 9, 5, 6]);
        assert_prg_pages(cart, [5, 6, 30, 31]);
        write(cart, 0x4132, 0xef);
        assert_eq!(chr_page(cart, 0), Some(258));
        assert_eq!(chr_page(cart, 0x1000), Some(6));
        write(cart, 0x4032, 0);
        write(cart, 0x5fff, 0x10);
        assert_eq!(chr_page(cart, 0), Some(2));
        assert_eq!(chr_page(cart, 0x1000), Some(262));
        // The inversion bit does not move the latch.
        write(cart, 0x8000, 0x80);
        assert_eq!(chr_page(cart, 0), Some(6));
        assert_eq!(chr_page(cart, 0x1000), Some(258));
        assert_eq!(
            cart.peek_cpu(0x4132, 0),
            CpuReadResult::Partial { value: 0, mask: 1 }
        );
        assert_eq!(cart.peek_cpu(0x4032, 0), CpuReadResult::OpenBus);
    }
);

board_case!(
    mapper_187_nrom_override_and_split_chr,
    (187, 0, 16, 64, 0, 0),
    |cart| {
        mmc3_banks(cart, [2, 4, 6, 7, 8, 9, 5, 6]);
        assert_eq!(chr_page(cart, 0), Some(2));
        assert_eq!(chr_page(cart, 0x1000), Some(262));
        write(cart, 0x5000, 0x16);
        assert_prg_pages(cart, [5, 6, 30, 31]);
        write(cart, 0x5ffe, 0x96);
        assert_prg_pages(cart, [22, 23, 22, 23]);
        write(cart, 0x5000, 0xb6);
        assert_prg_pages(cart, [20, 21, 22, 23]);
        write(cart, 0x5001, 0);
        assert_prg_pages(cart, [20, 21, 22, 23]);
        assert_eq!(
            cart.peek_cpu(0x5abc, 0),
            CpuReadResult::Partial {
                value: 0x80,
                mask: 0x80
            }
        );
    }
);

board_case!(
    mapper_191_outer_latch_and_chr_ram,
    (191, 1, 16, 32, 0, 5),
    |cart| {
        mmc3_banks(cart, [2, 4, 0x86, 7, 8, 9, 5, 6]);
        for (value, pages) in (0..).zip([[24, 25], [26, 27], [28, 29], [30, 31]]) {
            write(cart, 0x9faa, value);
            assert_prg_pages(cart, [5, 6, pages[0], pages[1]]);
            let ram = value == 3;
            assert_eq!(chr_page(cart, 0), Some(if ram { 2 } else { 130 }));
            assert_eq!(chr_page(cart, 0x1000), Some(if ram { 256 } else { 134 }));
        }
        write(cart, 0x90ab, 0);
        assert_prg_pages(cart, [5, 6, 30, 31]);
    }
);

board_case!(
    mapper_191_submapper_0_has_no_latch,
    (191, 0, 16, 16, 0, 5),
    |cart| {
        mmc3_banks(cart, [2, 4, 0x87, 7, 8, 9, 5, 6]);
        write(cart, 0x90aa, 1);
        assert_prg_pages(cart, [5, 6, 30, 31]);
        assert_eq!(chr_page(cart, 0), Some(2));
        assert_eq!(chr_page(cart, 0x1000), Some(129));
    }
);

board_case!(
    mapper_194_two_chr_ram_banks,
    (194, 0, 16, 32, 7, 5),
    |cart| {
        let mut ciram = CIRAM;
        mmc3_banks(cart, [0, 2, 1, 0, 3, 4, 5, 6]);
        cart.write_ppu(0x0000, 0xd0, &mut ciram, 0);
        cart.write_ppu(0x0400, 0xd1, &mut ciram, 0);
        cart.write_ppu(0x0800, 0xd2, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x1000, &ciram), 0xd1);
        assert_eq!(cart.peek_ppu(0x1400, &ciram), 0xd0);
        assert_eq!(cart.peek_ppu(0x0800, &ciram), 2);
        assert_eq!(cart.peek_ppu(0x1800, &ciram), 3);
    }
);

board_case!(
    mapper_245_chr_register_selects_the_prg_half,
    (245, 0, 64, 0, 0x70, 7),
    |cart| {
        mmc3_banks(cart, [2, 2, 0, 0, 0, 0, 5, 6]);
        assert_prg_pages(cart, [69, 70, 126, 127]);
        // With the inversion bit, registers 2 to 5 drive the line.
        write(cart, 0x8000, 0x80);
        assert_prg_pages(cart, [5, 6, 62, 63]);
        assert_eq!(chr_page(cart, 0x0c00), Some(3));
        assert_eq!(chr_page(cart, 0x1c00), Some(7));
        // The IRQ counter gets no clock.
        write(cart, 0xc000, 0);
        write(cart, 0xc001, 0);
        write(cart, 0xe001, 0);
        for _ in 0..4 {
            cart.observe_ppu_addr(0, 0);
            for cycle in 0..8 {
                cart.tick_m2(cycle);
            }
            cart.observe_ppu_addr(0x1000, 0);
        }
        assert!(!cart.irq_asserted());
    }
);
