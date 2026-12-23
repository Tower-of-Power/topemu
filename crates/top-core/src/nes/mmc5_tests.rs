// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_bus::av::{AudioSink, PcmBatch, audio_digest};
use top_cart::nes::{
    container::HardwareFields,
    loader::{self, GeometryError, Load, LoadError},
};
use top_cheats::{Kind, Patches, System as CheatSystem, decode};
use top_state::{Pod, Put, StateError, StateHash, file, xxh64};
use top_time::NesTimebase;

use super::prelude::*;
use super::{
    AudioStrobe, CpuBusOp, CpuReadResult, ExpansionAudioRouting, Mirroring, Mmc5Board, Mmc5Config,
    Mmc5Revision, Nes, NesBoardTrait, NesCartState, NesConfig, NesConsoleProfile,
    state::NesScalars,
};
use crate::{Play, RunOutcome, System, Time};

const M2: u64 = NesTimebase::NTSC_CPU_TICKS;
const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const HEADER: usize = 16;
const PRG_BANK: usize = 0x2000;
const CHR_1K: usize = 0x0400;
const CIRAM: [u8; 2048] = [0; 2048];

fn nes2_mmc5(prg_banks_8k: usize, chr_banks_1k: usize, prg_mem_byte: u8, battery: bool) -> Vec<u8> {
    assert!(prg_banks_8k.is_multiple_of(2));
    assert!(chr_banks_1k.is_multiple_of(8));
    let prg_len = prg_banks_8k * PRG_BANK;
    let chr_len = chr_banks_1k * CHR_1K;
    let chr_start = HEADER + prg_len;
    let mut rom = vec![0; chr_start + chr_len];
    rom[..4].copy_from_slice(b"NES\x1a");
    let prg_16k = prg_banks_8k / 2;
    let chr_8k = chr_banks_1k / 8;
    rom[4] = u8::try_from(prg_16k & 0xff).unwrap();
    rom[5] = u8::try_from(chr_8k & 0xff).unwrap();
    rom[6] = (5 << 4) | (u8::from(battery) << 1);
    rom[7] = 0x08;
    rom[9] = u8::try_from(((chr_8k >> 8) << 4) | (prg_16k >> 8)).unwrap();
    rom[10] = prg_mem_byte;
    rom[11] = if chr_banks_1k == 0 { 7 } else { 0 };
    for (bank, slice) in rom[HEADER..chr_start]
        .chunks_exact_mut(PRG_BANK)
        .enumerate()
    {
        slice.fill(u8::try_from(bank & 0xff).unwrap());
    }
    for (bank, slice) in rom[chr_start..].chunks_exact_mut(CHR_1K).enumerate() {
        let low = u8::try_from(bank & 0xff).unwrap();
        let high = u8::try_from((bank >> 8) & 0x03).unwrap();
        for (off, byte) in slice.iter_mut().enumerate() {
            *byte = if off == 0 {
                low
            } else if off == 1 {
                high
            } else {
                u8::try_from(off & 7).unwrap()
            };
        }
    }
    rom
}

fn mount(rom: &[u8]) -> Mmc5Board {
    let Load::Cartridge(cart) = loader::load(rom, &HardwareFields::default()).unwrap() else {
        panic!("fixture must resolve as a cartridge");
    };
    cart.to_mmc5().unwrap()
}

fn direct_board(
    revision: Mmc5Revision,
    prg_ram_len: usize,
    prg_nvram_len: usize,
    split_sl_wiring: bool,
) -> Mmc5Board {
    let mut prg = vec![0u8; 8 * PRG_BANK];
    for (bank, slice) in prg.chunks_exact_mut(PRG_BANK).enumerate() {
        slice.fill(u8::try_from(bank).unwrap());
    }
    let mut chr = vec![0u8; 64 * CHR_1K];
    for (bank, slice) in chr.chunks_exact_mut(CHR_1K).enumerate() {
        for (off, byte) in slice.iter_mut().enumerate() {
            // Tag each byte with (4 KiB bank << 4) | (row & 7) for split/ExAttr verification.
            let bank4k = u8::try_from((bank / 4) & 0x0f).unwrap();
            *byte = (bank4k << 4) | u8::try_from(off & 7).unwrap();
        }
    }
    Mmc5Board::new(
        prg.into_boxed_slice(),
        chr.into_boxed_slice(),
        Mmc5Config {
            revision,
            mirroring: Mirroring::Vertical,
            prg_ram_len,
            prg_nvram_len,
            chr_ram_len: 0,
            split_sl_wiring,
            expansion_audio: true,
            payload_sha256: [0x55; 32],
        },
        None,
    )
    .unwrap()
}

fn trigger_scanline(cart: &mut Mmc5Board, nt_addr: u16, ciram: &[u8; 2048]) {
    let _ = cart.read_ppu(nt_addr, ciram, 0);
    let _ = cart.read_ppu(nt_addr, ciram, 0);
    let _ = cart.read_ppu(nt_addr, ciram, 0);
    let _ = cart.read_ppu(0x23c0, ciram, 0);
}

#[derive(Default)]
struct Pcm {
    first: u64,
    frames: Vec<[i16; 2]>,
}

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        if self.frames.is_empty() {
            self.first = batch.first;
        }
        assert_eq!(batch.rate, 48_000);
        assert_eq!(
            batch.first,
            self.first + u64::try_from(self.frames.len()).unwrap()
        );
        self.frames.extend_from_slice(batch.frames);
    }
}

fn run_audio(sys: &mut System<Nes>, at: u64, output: &mut Pcm) {
    let cut = Time::nes(at);
    assert_eq!(
        sys.nes_run_until_audio(&mut Play, cut, output),
        RunOutcome::Reached(cut)
    );
}

fn run_video(sys: &mut System<Nes>, at: u64) {
    let cut = Time::nes(at);
    assert_eq!(
        sys.nes_run_until_video(&mut Play, cut, &mut ()),
        RunOutcome::Reached(cut)
    );
}

fn state_digest(sys: &mut System<Nes>) -> StateHash {
    let (mut scratch, mut cache) = sys.hash_tools();
    sys.state_hash(&mut scratch, &mut cache).unwrap()
}

fn mmc5_audio_irq_rom(prg_mem_byte: u8, battery: bool) -> Vec<u8> {
    let mut rom = nes2_mmc5(4, 8, prg_mem_byte, battery);
    let bank3 = HEADER + 3 * PRG_BANK;
    // $E000: unlock PRG-RAM, write ExRAM $5C00 = $5A, multiply $12*$34 -> $20/$21,
    // start MMC5 pulse 1 (duty 50%, const vol 12, period $0020, len index 1),
    // write PCM DAC $40, write PRG-RAM $6005 = $A7, enable PCM IRQ and trigger
    // zero write on $5011, then spin at $E05B.
    let code: [u8; 94] = [
        0xa9, 0x02, 0x8d, 0x02, 0x51, // LDA #$02; STA $5102
        0xa9, 0x01, 0x8d, 0x03, 0x51, // LDA #$01; STA $5103
        0xa9, 0x00, 0x8d, 0x13, 0x51, // LDA #$00; STA $5113
        0xa9, 0x02, 0x8d, 0x04, 0x51, // LDA #$02; STA $5104
        0xa9, 0x5a, 0x8d, 0x00, 0x5c, // LDA #$5A; STA $5C00
        0xa9, 0x12, 0x8d, 0x05, 0x52, // LDA #$12; STA $5205
        0xa9, 0x34, 0x8d, 0x06, 0x52, // LDA #$34; STA $5206
        0xad, 0x05, 0x52, 0x85, 0x20, // LDA $5205; STA $20
        0xad, 0x06, 0x52, 0x85, 0x21, // LDA $5206; STA $21
        0xa9, 0x01, 0x8d, 0x15, 0x50, // LDA #$01; STA $5015
        0xa9, 0xbc, 0x8d, 0x00, 0x50, // LDA #$BC; STA $5000
        0xa9, 0x20, 0x8d, 0x02, 0x50, // LDA #$20; STA $5002
        0xa9, 0x08, 0x8d, 0x03, 0x50, // LDA #$08; STA $5003
        0xa9, 0x00, 0x8d, 0x10, 0x50, // LDA #$00; STA $5010
        0xa9, 0x40, 0x8d, 0x11, 0x50, // LDA #$40; STA $5011
        0xa9, 0xa7, 0x8d, 0x05, 0x60, // LDA #$A7; STA $6005
        0x58, // CLI
        0xa9, 0x80, 0x8d, 0x10, 0x50, // LDA #$80; STA $5010
        0xa9, 0x00, 0x8d, 0x11, 0x50, // LDA #$00; STA $5011
        0x4c, 0x5b, 0xe0, // JMP $E05B
    ];
    rom[bank3..bank3 + code.len()].copy_from_slice(&code);
    // $E100 IRQ handler: read/ack $5010 -> $11, INC $10, RTI.
    let irq: [u8; 8] = [0xad, 0x10, 0x50, 0x85, 0x11, 0xe6, 0x10, 0x40];
    rom[bank3 + 0x0100..bank3 + 0x0100 + irq.len()].copy_from_slice(&irq);
    // $E120 NMI handler: RTI.
    rom[bank3 + 0x0120] = 0x40;
    // Vectors: NMI=$E120, RESET=$E000, IRQ=$E100.
    rom[bank3 + 0x1ffa..bank3 + 0x2000].copy_from_slice(&[0x20, 0xe1, 0x00, 0xe0, 0x00, 0xe1]);
    rom
}

#[test]
fn prg_banking_modes_0_to_3_rom_ram_and_protect() {
    // 16 x 8 KiB PRG-ROM + 128 KiB PRG-RAM (shift 11 = 0x0b).
    let rom = nes2_mmc5(16, 8, 0x0b, false);
    let mut cart = mount(&rom);
    assert_eq!(cart.prg_rom_len(), 16 * PRG_BANK);
    assert_eq!(cart.prg_rom_offset(0x7fff), None);
    assert_eq!(cart.prg_rom_byte(16 * PRG_BANK), None);

    // Cold default: PRG mode 3, $5117 = $FF -> last 8 KiB ROM bank at $E000-$FFFF.
    assert_eq!(cart.peek_cpu(0xe000, 0), CpuReadResult::Driven(15));
    assert_eq!(cart.prg_rom_offset(0xe123), Some(15 * PRG_BANK + 0x0123));

    // Mode 0: 32 KiB ROM at $8000-$FFFF from $5117 (low two bits cleared).
    let _ = cart.write_cpu(0x5100, 0, 0);
    let _ = cart.write_cpu(0x5117, 0x06, 0); // clears low 2 bits -> bank 4..=7
    assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(4));
    assert_eq!(cart.peek_cpu(0xa000, 0), CpuReadResult::Driven(5));
    assert_eq!(cart.peek_cpu(0xc000, 0), CpuReadResult::Driven(6));
    assert_eq!(cart.peek_cpu(0xe000, 0), CpuReadResult::Driven(7));

    // Mode 1: 16 KiB $5115 (ROM/RAM) + 16 KiB $5117 (always ROM).
    let _ = cart.write_cpu(0x5100, 1, 0);
    let _ = cart.write_cpu(0x5115, 0x83, 0); // ROM bank 2..=3
    let _ = cart.write_cpu(0x5117, 0x0b, 0); // ROM bank 10..=11
    assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(2));
    assert_eq!(cart.peek_cpu(0xa000, 0), CpuReadResult::Driven(3));
    assert_eq!(cart.peek_cpu(0xc000, 0), CpuReadResult::Driven(10));
    assert_eq!(cart.peek_cpu(0xe000, 0), CpuReadResult::Driven(11));

    // Mode 2: 16 KiB $5115 + 8 KiB $5116 + 8 KiB $5117.
    let _ = cart.write_cpu(0x5100, 2, 0);
    let _ = cart.write_cpu(0x5116, 0x8d, 0); // ROM bank 13
    let _ = cart.write_cpu(0x5117, 0x0e, 0); // ROM bank 14
    assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(2));
    assert_eq!(cart.peek_cpu(0xc000, 0), CpuReadResult::Driven(13));
    assert_eq!(cart.peek_cpu(0xe000, 0), CpuReadResult::Driven(14));

    // Mode 3: four 8 KiB windows ($5114..$5117); RAM in $6000-$DFFF when bit 7 clear.
    let _ = cart.write_cpu(0x5100, 3, 0);
    let _ = cart.write_cpu(0x5113, 0x0f, 0); // RAM bank 15 at $6000
    let _ = cart.write_cpu(0x5114, 0x01, 0); // RAM bank 1 at $8000
    let _ = cart.write_cpu(0x5115, 0x0e, 0); // RAM bank 14 at $A000
    let _ = cart.write_cpu(0x5116, 0x85, 0); // ROM bank 5 at $C000
    assert_eq!(cart.prg_rom_offset(0x8000), None);
    assert_eq!(cart.prg_rom_offset(0xa000), None);
    assert_eq!(cart.prg_rom_offset(0xc000), Some(5 * PRG_BANK));

    // PRG-RAM writes blocked until $5102 = 2 AND $5103 = 1.
    let _ = cart.write_cpu(0x6010, 0xaa, 0);
    let _ = cart.write_cpu(0x5102, 2, 0);
    let _ = cart.write_cpu(0x6010, 0xbb, 0);
    assert_eq!(cart.peek_cpu(0x6010, 0), CpuReadResult::Driven(0));
    let _ = cart.write_cpu(0x5103, 1, 0);
    let _ = cart.write_cpu(0x6010, 0x1f, 0);
    let _ = cart.write_cpu(0x8010, 0x11, 0);
    let _ = cart.write_cpu(0xa010, 0x1e, 0);
    assert_eq!(cart.peek_cpu(0x6010, 0), CpuReadResult::Driven(0x1f));
    assert_eq!(cart.peek_cpu(0x8010, 0), CpuReadResult::Driven(0x11));
    assert_eq!(cart.peek_cpu(0xa010, 0), CpuReadResult::Driven(0x1e));

    // Re-lock protection; reads remain visible while writes are ignored.
    let _ = cart.write_cpu(0x5102, 0, 0);
    let _ = cart.write_cpu(0x6010, 0x99, 0);
    assert_eq!(cart.peek_cpu(0x6010, 0), CpuReadResult::Driven(0x1f));
}

#[test]
fn commercial_and_extended_sram_geometries() {
    // Commercial SRAM wiring: ELROM (0K), EKROM (8K), ETROM (8K+8K), EWROM (32K).
    let elrom = direct_board(Mmc5Revision::Mmc5, 0, 0, true);
    assert_eq!(elrom.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);

    let mut ek_single_ram = direct_board(Mmc5Revision::Mmc5, 0, 0x2000, true);
    let _ = ek_single_ram.write_cpu(0x5102, 2, 0);
    let _ = ek_single_ram.write_cpu(0x5103, 1, 0);
    let _ = ek_single_ram.write_cpu(0x5113, 3, 0); // selectors 0..=3 alias single 8 KiB chip
    let _ = ek_single_ram.write_cpu(0x6000, 0x42, 0);
    let _ = ek_single_ram.write_cpu(0x5113, 0, 0);
    assert_eq!(
        ek_single_ram.peek_cpu(0x6000, 0),
        CpuReadResult::Driven(0x42)
    );
    let _ = ek_single_ram.write_cpu(0x5113, 4, 0); // selectors 4..=7 open bus on EKROM
    assert_eq!(ek_single_ram.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);

    let mut et_split_ram = direct_board(Mmc5Revision::Mmc5, 0x2000, 0x2000, true);
    let _ = et_split_ram.write_cpu(0x5102, 2, 0);
    let _ = et_split_ram.write_cpu(0x5103, 1, 0);
    let _ = et_split_ram.write_cpu(0x5113, 4, 0); // chip 1 (volatile)
    let _ = et_split_ram.write_cpu(0x6000, 0x77, 0);
    assert!(!et_split_ram.nvram_dirty());
    let _ = et_split_ram.write_cpu(0x5113, 0, 0); // chip 0 (battery)
    assert_eq!(et_split_ram.peek_cpu(0x6000, 0), CpuReadResult::Driven(0));
    let _ = et_split_ram.write_cpu(0x6000, 0x88, 0);
    assert!(et_split_ram.nvram_dirty());
    et_split_ram.clear_nvram_dirty();
    assert!(!et_split_ram.nvram_dirty());

    let mut ew_quad_ram = direct_board(Mmc5Revision::Mmc5, 0, 0x8000, true);
    let _ = ew_quad_ram.write_cpu(0x5102, 2, 0);
    let _ = ew_quad_ram.write_cpu(0x5103, 1, 0);
    for bank in 0u8..4 {
        let _ = ew_quad_ram.write_cpu(0x5113, bank, 0);
        let _ = ew_quad_ram.write_cpu(0x6000, 0xa0 + bank, 0);
    }
    for bank in 0u8..4 {
        let _ = ew_quad_ram.write_cpu(0x5113, bank, 0);
        assert_eq!(
            ew_quad_ram.peek_cpu(0x6000, 0),
            CpuReadResult::Driven(0xa0 + bank)
        );
    }
    let _ = ew_quad_ram.write_cpu(0x5113, 4, 0);
    assert_eq!(ew_quad_ram.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
}

#[test]
fn chr_modes_0_to_3_upper_bits_and_ab_sets() {
    // 1024 x 1 KiB CHR-ROM (full 1 MiB) to test 10-bit CHR selectors via $5130.
    let rom = nes2_mmc5(4, 1024, 0, false);
    let mut cart = mount(&rom);

    // Mode 3 (1 KiB) with $5130 upper bits: bank = (2 << 8) | 0x35 = 565.
    let _ = cart.write_cpu(0x5101, 3, 0);
    let _ = cart.write_cpu(0x5130, 2, 0);
    let _ = cart.write_cpu(0x5120, 0x35, 0);
    // Changing $5130 after the bank write leaves stored latches intact.
    let _ = cart.write_cpu(0x5130, 0, 0);
    assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 0x35);
    assert_eq!(cart.peek_ppu(0x0001, &CIRAM), 2);

    // Mode 1 (4 KiB): write $5123 = 5 -> shifted latch = (5 << 2) | (5 & 3) = 21.
    let _ = cart.write_cpu(0x5101, 1, 0);
    let _ = cart.write_cpu(0x5123, 5, 0);
    assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 20);
    assert_eq!(cart.peek_ppu(0x0400, &CIRAM), 21);
    assert_eq!(cart.peek_ppu(0x0800, &CIRAM), 22);
    assert_eq!(cart.peek_ppu(0x0c00, &CIRAM), 23);
    // Switching to mode 3 without rewriting $5123 retains displaced low bits (latch = 21).
    let _ = cart.write_cpu(0x5101, 3, 0);
    assert_eq!(cart.peek_ppu(0x0c00, &CIRAM), 21);

    // Mode 2 (2 KiB) and Mode 0 (8 KiB).
    let _ = cart.write_cpu(0x5101, 2, 0);
    let _ = cart.write_cpu(0x5121, 7, 0); // 1 KiB pages 14, 15
    assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 14);
    assert_eq!(cart.peek_ppu(0x0400, &CIRAM), 15);
    let _ = cart.write_cpu(0x5101, 0, 0);
    let _ = cart.write_cpu(0x5127, 3, 0); // 1 KiB pages 24..=31
    assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 24);
    assert_eq!(cart.peek_ppu(0x1c00, &CIRAM), 31);

    // 8x16 sprites: Set A ($5120-$5127) vs Set B ($5128-$512B).
    let _ = cart.write_cpu(0x5101, 3, 0);
    let _ = cart.write_cpu(0x5120, 0x11, 0); // A slot 0
    let _ = cart.write_cpu(0x5128, 0x22, 0); // B slot 0 (also mirrors slot 4)
    // In 8x8 mode, always Set A; clearing $2000.5 resets last-written set to A.
    cart.observe_cpu(0x2000, CpuBusOp::Write, 0x00, 0);
    assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 0x11);

    // Enable 8x16 sprites: outside frame uses last-written set (A until $5128..$512B written).
    cart.observe_cpu(0x2000, CpuBusOp::Write, 0x20, 0);
    assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 0x11);
    let _ = cart.write_cpu(0x5128, 0x22, 0);
    assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 0x22);
    assert_eq!(cart.peek_ppu(0x1000, &CIRAM), 0x22);
    // A sprite fetch uses Set A whichever set was written last.
    assert_eq!(cart.peek_sprite_pattern(0x0000, &CIRAM), 0x11);
    let _ = cart.write_cpu(0x5120, 0x11, 0);
    assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 0x11);

    // Inside frame with 8x16 sprites: BG fetches use Set B, sprite fetches (127..=158) use Set A.
    trigger_scanline(&mut cart, 0x2000, &CIRAM);
    // fetch_index = 1 (col 2 PT_lo): BG -> Set B ($22)
    assert_eq!(cart.read_ppu(0x0000, &CIRAM, 0), 0x22);
    // Advance to sprite fetch window (fetch_index = 127..=158): reads 2..=126 = 125 reads.
    for _ in 2..127 {
        let _ = cart.read_ppu(0x0000, &CIRAM, 0);
    }
    // fetch_index = 127 (sprite slot 0): Set A ($11)!
    assert_eq!(cart.read_ppu(0x0000, &CIRAM, 0), 0x11);
}

#[test]
fn nametable_mapping_fill_mode_and_exram_modes() {
    let mut cart = direct_board(Mmc5Revision::Mmc5, 0, 0, true);
    let mut ciram = CIRAM;
    ciram[0x0005] = 0x1a;
    ciram[0x0405] = 0x2b;

    // Mode 2: CPU read/write ExRAM directly; PPU ExRAM nametable reads 0.
    let _ = cart.write_cpu(0x5104, 2, 0);
    let _ = cart.write_cpu(0x5c05, 0x3c, 0);
    assert_eq!(cart.peek_cpu(0x5c05, 0), CpuReadResult::Driven(0x3c));
    // $5105: Q0=CIRAM A (0), Q1=CIRAM B (1), Q2=ExRAM (2), Q3=Fill (3).
    let _ = cart.write_cpu(0x5105, 0b11_10_01_00, 0);
    let _ = cart.write_cpu(0x5106, 0x7e, 0); // fill tile
    let _ = cart.write_cpu(0x5107, 0x02, 0); // fill palette 2 -> $AA
    assert_eq!(cart.peek_ppu(0x2005, &ciram), 0x1a);
    assert_eq!(cart.peek_ppu(0x2405, &ciram), 0x2b);
    assert_eq!(cart.peek_ppu(0x2805, &ciram), 0x00); // ExRAM hidden from PPU in mode 2
    assert_eq!(cart.peek_ppu(0x2c05, &ciram), 0x7e); // Fill tile
    assert_eq!(cart.peek_ppu(0x2fc0, &ciram), 0xaa); // Fill attr = 2 * $55
    // PPU writes to Fill nametable are ignored.
    cart.write_ppu(0x2c05, 0x11, &mut ciram, 0);
    assert_eq!(cart.peek_ppu(0x2c05, &ciram), 0x7e);

    // Mode 3: CPU read works, CPU writes ignored (read-only).
    let _ = cart.write_cpu(0x5104, 3, 0);
    let _ = cart.write_cpu(0x5c05, 0x99, 0);
    assert_eq!(cart.peek_cpu(0x5c05, 0), CpuReadResult::Driven(0x3c));

    // Mode 0: PPU sees ExRAM; CPU reads return open bus; CPU writes store 0 outside frame
    // and actual data inside frame.
    let _ = cart.write_cpu(0x5104, 0, 0);
    assert_eq!(cart.peek_ppu(0x2805, &ciram), 0x3c);
    assert_eq!(cart.peek_cpu(0x5c05, 0xee), CpuReadResult::OpenBus);
    let _ = cart.write_cpu(0x5c05, 0x77, 0); // outside frame -> stores 0
    assert_eq!(cart.peek_ppu(0x2805, &ciram), 0x00);
    trigger_scanline(&mut cart, 0x2000, &ciram);
    let _ = cart.write_cpu(0x5c05, 0x77, 0); // inside frame -> stores $77
    assert_eq!(cart.peek_ppu(0x2805, &ciram), 0x77);
}

#[test]
fn extended_attributes_mode_1_per_tile_palette_and_4k_bank() {
    // 512 x 1 KiB CHR-ROM (128 x 4 KiB banks) so live $5130 bit 0 selects bank 64 + 9 = 73.
    let rom = nes2_mmc5(4, 512, 0, false);
    let mut cart = mount(&rom);
    let mut ciram = CIRAM;
    ciram[0x0003] = 0x55; // ordinary NT tile at offset 3

    // Populate ExRAM[3] = palette 3 (0b11 << 6) | 4 KiB bank 9 = 0xC9.
    let _ = cart.write_cpu(0x5104, 2, 0);
    let _ = cart.write_cpu(0x5c03, 0xc9, 0);
    let _ = cart.write_cpu(0x5104, 1, 0); // Extended attributes mode 1
    let _ = cart.write_cpu(0x5105, 0x00, 0); // All CIRAM A
    let _ = cart.write_cpu(0x5130, 0x00, 0);

    // Enter frame (fetch_index 0 = col 2 AT, 1 = col 2 Lo, 2 = col 2 Hi).
    trigger_scanline(&mut cart, 0x2000, &ciram);
    let _ = cart.read_ppu(0x0000, &ciram, 0); // idx 1
    let _ = cart.read_ppu(0x0008, &ciram, 0); // idx 2

    // Col 3 (idx 3=NT, 4=AT, 5=Lo, 6=Hi):
    assert_eq!(cart.read_ppu(0x2003, &ciram, 0), 0x55); // ordinary NT byte
    assert_eq!(cart.read_ppu(0x23c0, &ciram, 0), 0xff); // palette 3 * $55
    // With $5130 = 0: 4 KiB bank 9 -> 1 KiB bank 36 (low byte 36 = 0x24, high byte 0).
    assert_eq!(cart.read_ppu(0x0000, &ciram, 0), 36);
    // Live $5130 = 1 selects 4 KiB bank 64 + 9 = 73 -> 1 KiB bank 292 (high byte 1 at off 1).
    let _ = cart.write_cpu(0x5130, 0x01, 0);
    assert_eq!(cart.read_ppu(0x0001, &ciram, 0), 1);

    // Advance to sprite window (idx 127) and confirm Set A CHR is used instead of ExAttr.
    let _ = cart.write_cpu(0x5101, 1, 0); // 4 KiB mode
    let _ = cart.write_cpu(0x5130, 0x00, 0);
    let _ = cart.write_cpu(0x5123, 2, 0); // Set A 4 KiB bank 2 -> 1 KiB bank 8
    for _ in 7..127 {
        let _ = cart.read_ppu(0x0000, &ciram, 0);
    }
    assert_eq!(cart.read_ppu(0x0000, &ciram, 0), 8);
}

#[test]
fn vertical_split_screen_left_right_scroll_wrap_and_sl_cl_wiring() {
    // Test SL wiring (MMC5 drives split fine-Y) and CL wiring (PPU drives fine-Y).
    for split_sl in [true, false] {
        let mut cart = direct_board(Mmc5Revision::Mmc5, 0, 0, split_sl);
        let ciram = CIRAM;
        // Fill ExRAM via mode 2:
        // - Row 30 (split_y = 240..247) reads attribute bytes $3C0..$3DF as tiles!
        // - Row 0 (split_y = 0..7) reads tiles $000..$01F.
        let _ = cart.write_cpu(0x5104, 2, 0);
        let _ = cart.write_cpu(0x5c00 + 3, 0x44, 0); // row 0, col 3 tile
        // Attr cell (0,0): top-right quadrant (cols 2..3, rows 0..1) = palette 2 (bits 3:2 = 0b10).
        let _ = cart.write_cpu(0x5c00 + 0x03c0, 0x08, 0);
        let _ = cart.write_cpu(0x5c00 + 0x03c3, 0x99, 0); // attr byte at $3C3 (also row 30 col 3 tile!)
        let _ = cart.write_cpu(0x5104, 1, 0); // ExAttr mode 1 (split must win in split columns!)
        let _ = cart.write_cpu(0x5200, 0x80 | 4, 0); // Left split: cols 0..4 split, cols 4.. normal
        let _ = cart.write_cpu(0x5201, 5, 0); // split_y = 5 (tile_y = 0, fine_y = 5)
        let _ = cart.write_cpu(0x5202, 7, 0); // split 4 KiB bank 7 -> tag 0x70 | fine_y

        trigger_scanline(&mut cart, 0x2000, &ciram);
        let _ = cart.read_ppu(0x0000, &ciram, 0); // idx 1
        let _ = cart.read_ppu(0x0008, &ciram, 0); // idx 2

        // Col 3 (< 4) is inside left split:
        assert_eq!(cart.read_ppu(0x2099, &ciram, 0), 0x44); // idx 3: split tile at (row 0, col 3)
        assert_eq!(cart.read_ppu(0x23c0, &ciram, 0), 0xaa); // idx 4: split attr quadrant (2,0) = pal 2 -> $AA
        // idx 5: split CHR bank 7; PPU passes fine_y = 1, split_y fine_y = 5.
        let expected_chr = if split_sl { 0x75 } else { 0x71 };
        assert_eq!(cart.read_ppu(0x0001, &ciram, 0), expected_chr);
        let _ = cart.read_ppu(0x0009, &ciram, 0); // idx 6

        // Col 4 (>= 4) is OUTSIDE left split -> uses ExRAM mode 1 (ExRAM[4] = 0 -> pal 0, bank 0).
        assert_eq!(cart.read_ppu(0x2004, &ciram, 0), 0x00); // idx 7: normal CIRAM
        assert_eq!(cart.read_ppu(0x23c0, &ciram, 0), 0x00); // idx 8: ExAttr pal 0
        assert_eq!(cart.read_ppu(0x0002, &ciram, 0), 0x02); // idx 9: ExAttr bank 0, row 2
    }

    // Verify split_y initial 240..=255 reads attribute bytes as tiles and wraps 255 -> 0,
    // and 239 wraps directly to 0.
    let mut cart = direct_board(Mmc5Revision::Mmc5, 0, 0, true);
    let _ = cart.write_cpu(0x5104, 2, 0);
    let _ = cart.write_cpu(0x5c00 + 0x03e0, 0xbc, 0); // row 31 col 0 (split_y = 255 -> tile_y = 31)
    let _ = cart.write_cpu(0x5c00, 0xde, 0); // row 0 col 0 (after 255 -> 0 wrap)
    let _ = cart.write_cpu(0x5104, 0, 0);
    let _ = cart.write_cpu(0x5200, 0x80 | 4, 0); // left split cols 0..4
    let _ = cart.write_cpu(0x5201, 255, 0);
    trigger_scanline(&mut cart, 0x2000, &CIRAM);
    assert_eq!(cart.save_state().split_y, 255);
    // Advance to fetch_index = 159 (next-line prefetch col 0 NT -> wraps 255 -> 0!).
    for _ in 1..159 {
        let _ = cart.read_ppu(0x0000, &CIRAM, 0);
    }
    assert_eq!(cart.read_ppu(0x2000, &CIRAM, 0), 0xde);
    assert_eq!(cart.save_state().split_y, 0);

    // Right split ($5200.6 = 1, threshold = 20) + 239 -> 0 wrap.
    let _ = cart.write_cpu(0x5200, 0xc0 | 0x14, 0);
    let _ = cart.write_cpu(0x5201, 239, 0);
    cart.observe_cpu(0x2001, CpuBusOp::Write, 0x00, 0); // exit frame
    trigger_scanline(&mut cart, 0x2000, &CIRAM);
    assert_eq!(cart.save_state().split_y, 239);
    for _ in 1..159 {
        let _ = cart.read_ppu(0x0000, &CIRAM, 0);
    }
    let _ = cart.read_ppu(0x2000, &CIRAM, 0);
    assert_eq!(cart.save_state().split_y, 0);
}

#[test]
fn multiplier_scanline_irq_nmi_reset_idle_exit_and_mmc5a_timer() {
    let mut cart = direct_board(Mmc5Revision::Mmc5, 0, 0, true);
    // Multiplier cold default: $FF * $FF = $FE01.
    assert_eq!(cart.peek_cpu(0x5205, 0), CpuReadResult::Driven(0x01));
    assert_eq!(cart.peek_cpu(0x5206, 0), CpuReadResult::Driven(0xfe));
    let _ = cart.write_cpu(0x5205, 0x12, 0);
    let _ = cart.write_cpu(0x5206, 0x34, 0);
    assert_eq!(cart.peek_cpu(0x5205, 0), CpuReadResult::Driven(0xa8));
    assert_eq!(cart.peek_cpu(0x5206, 0), CpuReadResult::Driven(0x03));
    let _ = cart.write_cpu(0x5205, 0x00, 0);
    assert_eq!(cart.peek_cpu(0x5205, 0), CpuReadResult::Driven(0x00));
    assert_eq!(cart.peek_cpu(0x5206, 0), CpuReadResult::Driven(0x00));

    // Scanline IRQ: target 0 never matches; target 2 matches on 3rd scanline event.
    let _ = cart.write_cpu(0x5203, 0, 0);
    let _ = cart.write_cpu(0x5204, 0x80, 0);
    trigger_scanline(&mut cart, 0x2000, &CIRAM); // enters frame, count = 0
    assert_eq!(
        cart.peek_cpu(0x5204, 0x15),
        CpuReadResult::Partial {
            value: 0x40,
            mask: 0xc0
        }
    );
    assert!(!cart.irq_asserted());

    let _ = cart.write_cpu(0x5203, 2, 0);
    let _ = cart.write_cpu(0x5204, 0x00, 0); // disabled, still latches pending on match
    trigger_scanline(&mut cart, 0x2020, &CIRAM); // count = 1
    assert!(!cart.save_state().scanline_irq_pending());
    trigger_scanline(&mut cart, 0x2040, &CIRAM); // count = 2 -> match!
    assert!(cart.save_state().scanline_irq_pending());
    assert!(!cart.irq_asserted()); // disabled
    let _ = cart.write_cpu(0x5204, 0x80, 0); // enable -> asserts /IRQ
    assert!(cart.irq_asserted());
    // Peek does NOT acknowledge; real read returns pre-ack flags and clears pending while staying in-frame.
    assert_eq!(
        cart.peek_cpu(0x5204, 0),
        CpuReadResult::Partial {
            value: 0xc0,
            mask: 0xc0
        }
    );
    assert!(cart.irq_asserted());
    assert_eq!(
        cart.read_cpu(0x5204, 0x15, 0),
        CpuReadResult::Partial {
            value: 0xc0,
            mask: 0xc0
        }
    );
    assert!(!cart.irq_asserted());
    assert!(cart.save_state().in_frame());

    // 3 M2 ticks without a PPU read exit the frame.
    cart.tick_m2(1);
    cart.tick_m2(2);
    assert!(cart.save_state().in_frame());
    cart.tick_m2(3);
    assert!(!cart.save_state().in_frame());

    // Real read of $FFFA exits frame, resets counter, and clears pending; peek does not.
    let _ = cart.write_cpu(0x5203, 1, 0);
    trigger_scanline(&mut cart, 0x2000, &CIRAM); // count = 0
    trigger_scanline(&mut cart, 0x2020, &CIRAM); // count = 1 -> pending + IRQ
    assert!(cart.irq_asserted());
    let _ = cart.peek_cpu(0xfffa, 0);
    assert!(cart.irq_asserted());
    assert!(cart.save_state().in_frame());
    let _ = cart.read_cpu(0xfffa, 0, 0);
    assert!(!cart.irq_asserted());
    assert!(!cart.save_state().in_frame());

    // MMC5A revision bit ($5010.0 = 1) and independent 16-bit M2 timer ($5209/$520A).
    let mut mmc5a = direct_board(Mmc5Revision::Mmc5A, 0, 0, true);
    assert_eq!(
        mmc5a.peek_cpu(0x5010, 0),
        CpuReadResult::Partial {
            value: 0x01,
            mask: 0x81
        }
    );
    let _ = mmc5a.write_cpu(0x5209, 3, 0);
    let _ = mmc5a.write_cpu(0x520a, 0, 0);
    mmc5a.tick_m2(1);
    mmc5a.tick_m2(2);
    assert!(!mmc5a.irq_asserted());
    mmc5a.tick_m2(3);
    assert!(mmc5a.irq_asserted());
    assert_eq!(
        mmc5a.read_cpu(0x5209, 0, 3),
        CpuReadResult::Partial {
            value: 0x80,
            mask: 0x80
        }
    );
    assert!(!mmc5a.irq_asserted());
}

#[test]
fn pulse_audio_and_pcm_write_read_modes_with_independent_irqs() {
    let mut cart = direct_board(Mmc5Revision::Mmc5, 0, 0, true);
    assert_eq!(cart.audio_sample(), Some(0));

    // Pulse 1 with period 0 (< 8: must NOT mute!) and 50% duty, const vol 15, len index 3 (len=2).
    let _ = cart.write_cpu(0x5015, 0x01, 0);
    let _ = cart.write_cpu(0x5000, 0x9f, 0);
    let _ = cart.write_cpu(0x5002, 0x00, 0);
    let _ = cart.write_cpu(0x5003, 0x18, 0); // length index 3 -> 2
    assert_eq!(cart.peek_cpu(0x5015, 0), CpuReadResult::Driven(0x01));
    // Tick 1 advances duty_pos 0 -> 7 (high on 50% duty): inverted -PULSE_LUT[15] = -4895.
    cart.tick_m2(1);
    assert_eq!(cart.audio_sample(), Some(-4895));
    // Independent 240 Hz length divider (7458 M2 cycles): after 2*7458 ticks, length reaches 0.
    for cycle in 2..=(2 * 7_458) {
        cart.tick_m2(cycle);
    }
    assert_eq!(cart.peek_cpu(0x5015, 0), CpuReadResult::Driven(0x00));
    assert_eq!(cart.audio_sample(), Some(0));

    // PCM write mode: nonzero updates DAC and clears trip; zero holds DAC and trips IRQ.
    let _ = cart.write_cpu(0x5010, 0x80, 0); // write mode, PCM IRQ enabled
    let _ = cart.write_cpu(0x5011, 0x40, 0); // 64 * -95 = -6080
    assert_eq!(cart.audio_sample(), Some(-6080));
    assert!(!cart.irq_asserted());
    let _ = cart.write_cpu(0x5011, 0x00, 0); // zero holds DAC and asserts PCM IRQ
    assert_eq!(cart.audio_sample(), Some(-6080));
    assert!(cart.irq_asserted());

    // Simultaneous scanline + PCM IRQ: clearing one leaves the other active.
    let _ = cart.write_cpu(0x5203, 1, 0);
    let _ = cart.write_cpu(0x5204, 0x80, 0);
    trigger_scanline(&mut cart, 0x2000, &CIRAM);
    trigger_scanline(&mut cart, 0x2020, &CIRAM);
    assert!(cart.save_state().scanline_irq_pending());
    let _ = cart.read_cpu(0x5204, 0, 0); // clears scanline IRQ only
    assert!(cart.irq_asserted()); // PCM IRQ still active!
    assert_eq!(
        cart.read_cpu(0x5010, 0, 0),
        CpuReadResult::Partial {
            value: 0x80,
            mask: 0x81
        }
    );
    assert!(!cart.irq_asserted());

    // PCM read mode ($5010 = $81): ignores $5011 writes, consumes real $8000-$BFFF reads.
    let _ = cart.write_cpu(0x5010, 0x81, 0);
    let _ = cart.write_cpu(0x5011, 0x20, 0); // ignored in read mode
    assert_eq!(cart.audio_sample(), Some(-6080));
    let _ = cart.write_cpu(0x5100, 3, 0);
    let _ = cart.write_cpu(0x5114, 0x82, 0); // ROM bank 2 (filled with 0x02) at $8000
    let _ = cart.write_cpu(0x5115, 0x80, 0); // ROM bank 0 (filled with 0x00) at $A000
    // Peek does NOT feed PCM.
    let _ = cart.peek_cpu(0x8000, 0);
    assert_eq!(cart.audio_sample(), Some(-6080));
    // Real read of nonzero byte 0x02 updates DAC to -190 and emits Mmc5PcmRead strobe.
    assert_eq!(cart.read_cpu(0x8000, 0, 0), CpuReadResult::Driven(0x02));
    assert_eq!(
        cart.audio_strobe(),
        Some(AudioStrobe::Mmc5PcmRead { byte: 0x02 })
    );
    assert_eq!(cart.audio_sample(), Some(-190));
    assert!(!cart.irq_asserted());
    // Real read of zero byte 0x00 holds DAC (-190) and asserts PCM IRQ.
    assert_eq!(cart.read_cpu(0xa000, 0, 0), CpuReadResult::Driven(0x00));
    assert_eq!(
        cart.audio_strobe(),
        Some(AudioStrobe::Mmc5PcmRead { byte: 0x00 })
    );
    assert_eq!(cart.audio_sample(), Some(-190));
    assert!(cart.irq_asserted());

    // M2-loss reset returns PCM control to write mode with IRQ disabled and holds DAC.
    cart.reset_m2_only();
    assert!(!cart.irq_asserted());
    assert!(!cart.save_state().audio.pcm_read_mode());
    assert_eq!(cart.audio_sample(), Some(-190));
}

#[test]
fn expansion_audio_routing_gates_stock_nes_and_mixes_famicom_and_mods() {
    let rom = mmc5_audio_irq_rom(0x70, true); // 8 KiB battery PRG-RAM (EKROM)
    let end = 48_000;

    // Stock NES-001 (StockNesNone) mutes MMC5 audio while mapper/IRQ/multiplier stay active.
    let mut stock = System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    let mut stock_pcm = Pcm::default();
    run_audio(&mut stock, end, &mut stock_pcm);
    assert!(!stock_pcm.frames.is_empty());
    assert!(stock_pcm.frames.iter().all(|&frame| frame == [0, 0]));
    assert_eq!(stock.peek_cpu(0x0010), 1);
    assert_eq!(stock.peek_cpu(0x0011) & 0x80, 0x80);
    assert_eq!(stock.peek_cpu(0x0020), 0xa8);
    assert_eq!(stock.peek_cpu(0x0021), 0x03);
    assert_eq!(stock.peek_cpu(0x5c00), 0x5a);
    assert_eq!(stock.peek_cpu(0x6005), 0xa7);

    // FamicomRf, Nes001ExpAudioMod, and AdapterPassthrough emit identical nonzero audio.
    let mut famicom = System::<Nes>::nes_power_on_ines(
        NesConfig::new(NesConsoleProfile::FamicomRf),
        &rom,
        INSTANCE,
    )
    .unwrap();
    let mut modded = System::<Nes>::nes_power_on_ines(
        NesConfig::ntsc().with_expansion_routing(ExpansionAudioRouting::Nes001ExpAudioMod),
        &rom,
        INSTANCE,
    )
    .unwrap();
    let mut adapter = System::<Nes>::nes_power_on_ines(
        NesConfig::ntsc().with_expansion_routing(ExpansionAudioRouting::AdapterPassthrough),
        &rom,
        INSTANCE,
    )
    .unwrap();

    let mut pcm_fc = Pcm::default();
    let mut pcm_mod = Pcm::default();
    let mut pcm_adp = Pcm::default();
    run_audio(&mut famicom, end, &mut pcm_fc);
    run_audio(&mut modded, end, &mut pcm_mod);
    run_audio(&mut adapter, end, &mut pcm_adp);

    assert!(pcm_fc.frames.iter().any(|&frame| frame[0] != 0));
    assert_eq!(pcm_fc.frames, pcm_mod.frames);
    assert_eq!(pcm_fc.frames, pcm_adp.frames);
}

#[test]
fn split_and_restored_mmc5_runs_match_audio_and_state_digests() {
    let rom = mmc5_audio_irq_rom(0x77, true); // ETROM: 8 KiB battery + 8 KiB volatile
    let config = NesConfig::new(NesConsoleProfile::FamicomRf);
    let split = 17_333;
    let end = 52_000;

    let mut uninterrupted = System::<Nes>::nes_power_on_ines(config, &rom, INSTANCE).unwrap();
    let mut whole_pcm = Pcm::default();
    run_audio(&mut uninterrupted, end, &mut whole_pcm);
    assert!(whole_pcm.frames.iter().any(|&frame| frame[0] != 0));
    assert_eq!(uninterrupted.peek_cpu(0x0010), 1);
    let expected_audio = audio_digest(whole_pcm.first, &whole_pcm.frames);
    let expected_state = state_digest(&mut uninterrupted);

    let mut source = System::<Nes>::nes_power_on_ines(config, &rom, INSTANCE).unwrap();
    let mut prefix_pcm = Pcm::default();
    run_audio(&mut source, split, &mut prefix_pcm);
    let saved_cart = source.machine().cart.save_state();

    let mut tools = source.nes_file_tools().unwrap();
    let mut portable = vec![0; tools.size_bound()];
    let len = source.nes_save_file(&mut portable, &mut tools).unwrap();

    let mut scratch = source.state_scratch();
    let mut positional = vec![0; source.nes_positional_len()];
    source.nes_encode(&mut positional, &mut scratch).unwrap();

    let mut slot = source.slot();
    source.save(&mut slot).unwrap();

    // 1. Portable File restore.
    let mut from_file = System::<Nes>::nes_power_on_ines(config, &rom, INSTANCE).unwrap();
    from_file
        .nes_load_file(&portable[..len], &mut tools)
        .unwrap();
    assert_eq!(from_file.machine().cart.save_state(), saved_cart);
    let mut file_pcm = Pcm {
        first: prefix_pcm.first,
        frames: prefix_pcm.frames.clone(),
    };
    run_audio(&mut from_file, end, &mut file_pcm);
    assert_eq!(
        audio_digest(file_pcm.first, &file_pcm.frames),
        expected_audio
    );
    assert_eq!(state_digest(&mut from_file), expected_state);

    // 2. Positional restore.
    let mut from_pos = System::<Nes>::nes_power_on_ines(config, &rom, INSTANCE).unwrap();
    from_pos.nes_decode(&positional, &mut scratch).unwrap();
    assert_eq!(from_pos.machine().cart.save_state(), saved_cart);
    let mut pos_pcm = Pcm {
        first: prefix_pcm.first,
        frames: prefix_pcm.frames.clone(),
    };
    run_audio(&mut from_pos, end, &mut pos_pcm);
    assert_eq!(audio_digest(pos_pcm.first, &pos_pcm.frames), expected_audio);
    assert_eq!(state_digest(&mut from_pos), expected_state);

    // 3. Slot restore after mutating forward.
    run_video(&mut source, split + 40 * M2);
    source.load(&mut slot).unwrap();
    assert_eq!(source.machine().cart.save_state(), saved_cart);
    let mut slot_pcm = prefix_pcm;
    run_audio(&mut source, end, &mut slot_pcm);
    assert_eq!(
        audio_digest(slot_pcm.first, &slot_pcm.frames),
        expected_audio
    );
    assert_eq!(state_digest(&mut source), expected_state);
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

#[test]
fn invalid_mmc5_nesc_scalars_are_rejected_atomically() {
    let rom = mmc5_audio_irq_rom(0x70, true);
    let config = NesConfig::new(NesConsoleProfile::FamicomRf);
    let mut source = System::<Nes>::nes_power_on_ines(config, &rom, INSTANCE).unwrap();
    run_video(&mut source, 12_345);

    let mut tools = source.nes_file_tools().unwrap();
    let mut portable = vec![0; tools.size_bound()];
    let len = source.nes_save_file(&mut portable, &mut tools).unwrap();
    portable.truncate(len);
    let frame = portable
        .windows(9)
        .position(|w| w == b"NESC\x03\x00\x00\x00\x01")
        .unwrap();
    let start = frame + 23;
    let end = start + NesCartState::FILE_LEN;

    let mut positional = vec![0; source.nes_positional_len()];
    let mut scratch = source.state_scratch();
    source.nes_encode(&mut positional, &mut scratch).unwrap();
    let header = 4 + 2 + 4 + 4 + 8 + 16 + 1 + 8;
    let offset = header + NesScalars::CART_OFFSET;

    let valid = source.machine().cart.save_state();
    assert_eq!(valid.kind, 11);

    let mut wrong_board = NesCartState::cold_nrom();
    wrong_board.kind = 1;
    let mut bad_prg_mode = valid;
    bad_prg_mode.mmc5.prg_mode = 4;
    let mut bad_5117 = valid;
    bad_5117.mmc5.prg_banks[4] = 0x7f;
    let mut bad_chr = valid;
    bad_chr.mmc5.chr_banks[0] = 0x0400;
    let mut bad_split = valid;
    bad_split.mmc5.split_mode = 0x20;
    let mut bad_armed = valid;
    bad_armed.mmc5.flags |= 1 << 5;
    bad_armed.mmc5.nt_match_count = 0;
    let mut bad_unarmed = valid;
    bad_unarmed.mmc5.flags &= !(1 << 5);
    bad_unarmed.mmc5.nt_match_count = 3;
    let mut bad_period = valid;
    bad_period.mmc5.audio.pulses[0].period = 0x0800;
    let mut bad_frame_div = valid;
    bad_frame_div.mmc5.audio.frame_counter = 7_458;
    let mut bad_len = valid;
    bad_len.mmc5.audio.pulse_enable = 0;
    bad_len.mmc5.audio.pulses[0].length = 10;
    let mut bad_mmc5a_timer = valid;
    bad_mmc5a_timer.mmc5.timer_counter = 1;

    let mut target = System::<Nes>::nes_power_on_ines(config, &rom, INSTANCE).unwrap();
    let before = state_digest(&mut target);

    for bad in [
        wrong_board,
        bad_prg_mode,
        bad_5117,
        bad_chr,
        bad_split,
        bad_armed,
        bad_unarmed,
        bad_period,
        bad_frame_div,
        bad_len,
        bad_mmc5a_timer,
    ] {
        let mut raw = Bytes(Vec::new());
        bad.put_file(&mut raw);
        portable[start..end].copy_from_slice(&raw.0);
        let checksum = xxh64(0, &portable[frame..end]);
        portable[end..end + 8].copy_from_slice(&checksum.to_be_bytes());
        assert_eq!(
            target.nes_load_file(&portable, &mut tools),
            Err(file::Error::Scalar(StateError::InvalidScalar))
        );

        raw.0.clear();
        bad.put(&mut raw);
        positional[offset..offset + NesCartState::WIRE_LEN].copy_from_slice(&raw.0);
        assert_eq!(
            target.nes_decode(&positional, &mut scratch),
            Err(StateError::InvalidScalar)
        );
        assert_eq!(target.cut(), Time::nes(0));
        assert_eq!(state_digest(&mut target), before);
    }
}

#[test]
fn mmc5_cheats_fail_closed_on_banked_prg_ram_and_preserve_wram_and_game_genie() {
    for ram_byte in [0x70u8, 0x77, 0x90] {
        let rom = mmc5_audio_irq_rom(ram_byte, true);
        let mut sys = System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
        assert!(sys.nes_has_banked_prg_ram());
        assert_eq!(sys.nes_prg_ram_range(), None);

        let par_prg = decode(CheatSystem::Nes, Kind::Par, "006005CC").unwrap();
        let par_wram = decode(CheatSystem::Nes, Kind::Par, "000030AA").unwrap();
        assert!(!sys.apply_cheat_ram(&Patches::from_patches([par_prg])));
        assert!(sys.nes_battery_ram().unwrap().iter().all(|&b| b == 0));
        assert!(sys.apply_cheat_ram(&Patches::from_patches([par_wram])));
        assert_eq!(sys.peek_cpu(0x0030), 0xaa);
    }
}

#[test]
fn rejects_incompatible_mmc5_geometry_and_wiring() {
    let rom = nes2_mmc5(4, 8, 0, false);
    for (fields, error) in [
        (
            HardwareFields {
                prg_ram_bytes: Some(4096),
                ..HardwareFields::default()
            },
            GeometryError::PrgMemory {
                ram: 4096,
                nvram: 0,
            },
        ),
        (
            HardwareFields {
                bus_conflicts: Some(true),
                ..HardwareFields::default()
            },
            GeometryError::BusConflicts,
        ),
        (
            HardwareFields {
                mirroring: Some(top_cart::nes::container::Nametables::Fixed(
                    Mirroring::FourScreen,
                )),
                ..HardwareFields::default()
            },
            GeometryError::Mirroring(top_cart::nes::container::Nametables::Fixed(
                Mirroring::FourScreen,
            )),
        ),
    ] {
        assert_eq!(loader::load(&rom, &fields), Err(LoadError::Geometry(error)));
    }
}
