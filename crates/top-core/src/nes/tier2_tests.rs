// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_cart::nes::tier2::Tier2State;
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

board_case!(mapper_113_hes_latch, (113, 0, 16, 16, 0, 0), |cart| {
    write(cart, 0x4100, 0xd3);
    assert_prg(cart, 0x8001, 8);
    assert_eq!(cart.peek_ppu(0, &CIRAM), 88);
    assert_eq!(cart.mirroring(), Mirroring::Vertical);
});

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
