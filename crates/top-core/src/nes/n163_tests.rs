// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_bus::av::{AudioSink, PcmBatch, audio_digest};
use top_cart::nes::{
    container::{Console, HardwareFields},
    loader::{self, Diagnostic, GeometryError, Load, LoadError},
};
use top_state::{Pod, Put, StateError, StateHash, file, xxh64};
use top_time::NesTimebase;

use super::prelude::*;
use super::{
    AudioStrobe, CpuReadResult, ExpansionAudioRouting, Mirroring, N163AudioLevel, N163Board, Nes,
    NesBoardTrait, NesBootMedia, NesCartState, NesConfig, NesConsoleProfile, state::NesScalars,
};
use crate::{Play, RunOutcome, System, Time};

const M2: u64 = NesTimebase::NTSC_CPU_TICKS;
const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const HEADER: usize = 16;
const PRG_BANK: usize = 0x2000;
const CHR_BANK: usize = 0x0400;
const CIRAM: [u8; 2048] = [0; 2048];

fn image(
    submapper: u8,
    prg_banks_8k: usize,
    chr_banks_1k: usize,
    prg_mem_byte: u8,
    battery: bool,
) -> Vec<u8> {
    assert!(prg_banks_8k.is_multiple_of(2));
    assert!(chr_banks_1k.is_multiple_of(8));
    let prg_len = prg_banks_8k * PRG_BANK;
    let chr_len = chr_banks_1k * CHR_BANK;
    let chr_start = HEADER + prg_len;
    let mut rom = vec![0; chr_start + chr_len];
    rom[..4].copy_from_slice(b"NES\x1a");
    rom[4] = u8::try_from(prg_banks_8k / 2).unwrap();
    rom[5] = u8::try_from(chr_banks_1k / 8).unwrap();
    rom[6] = ((0x13 & 0x0f) << 4) | (u8::from(battery) << 1);
    rom[7] = (0x13 & 0xf0) | 0x08;
    rom[8] = submapper << 4;
    rom[10] = prg_mem_byte;
    rom[11] = if chr_banks_1k == 0 { 7 } else { 0 };
    for (bank, slice) in (0u8..=255).zip(rom[HEADER..chr_start].chunks_exact_mut(PRG_BANK)) {
        slice.fill(bank);
    }
    for (bank, slice) in (0u8..=255).zip(rom[chr_start..].chunks_exact_mut(CHR_BANK)) {
        slice.fill(bank);
    }
    rom
}

fn board(rom: &[u8]) -> N163Board {
    let Load::Cartridge(cart) = loader::load(rom, &HardwareFields::default()).unwrap() else {
        panic!("fixture must resolve as a cartridge");
    };
    cart.to_n163().unwrap()
}

fn write_sound_ram(cart: &mut impl NesBoardTrait, start: u8, bytes: &[u8]) {
    let _ = cart.write_cpu(0xf800, 0x80 | (start & 0x7f), 0);
    for &byte in bytes {
        let _ = cart.write_cpu(0x4800, byte, 0);
    }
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

#[test]
fn prg_banking_and_rom_offset_inspection_cover_all_windows() {
    let rom = image(3, 16, 8, 0, false);
    let mut cart = board(&rom);
    assert_eq!(cart.prg_rom_len(), 16 * PRG_BANK);
    assert_eq!(cart.prg_rom_offset(0x7fff), None);
    assert_eq!(cart.prg_rom_byte(16 * PRG_BANK), None);

    // Fixed last 8 KiB bank at $E000-$FFFF.
    assert_eq!(cart.peek_cpu(0xe000, 0), CpuReadResult::Driven(15));
    assert_eq!(cart.peek_cpu(0xffff, 0), CpuReadResult::Driven(15));
    assert_eq!(cart.prg_rom_offset(0xe123), Some(15 * PRG_BANK + 0x0123));
    assert_eq!(cart.prg_rom_byte(15 * PRG_BANK + 0x0123), Some(15));

    // Switch $8000, $A000, $C000 via $E000, $E800, $F000 (upper bits masked to 6 bits, wrapped mod 16).
    let _ = cart.write_cpu(0xe000, 0x83, 0);
    let _ = cart.write_cpu(0xe800, 0x17, 0); // 23 % 16 = 7
    let _ = cart.write_cpu(0xf000, 0xcc, 0); // 12
    assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(3));
    assert_eq!(cart.peek_cpu(0xa000, 0), CpuReadResult::Driven(7));
    assert_eq!(cart.peek_cpu(0xc000, 0), CpuReadResult::Driven(12));
    assert_eq!(cart.peek_cpu(0xe000, 0), CpuReadResult::Driven(15));
    assert_eq!(cart.prg_rom_offset(0x8042), Some(3 * PRG_BANK + 0x42));
    assert_eq!(cart.prg_rom_offset(0xa105), Some(7 * PRG_BANK + 0x105));
    assert_eq!(cart.prg_rom_offset(0xcfff), Some(12 * PRG_BANK + 0x0fff));
    assert_eq!(cart.prg_rom_byte(7 * PRG_BANK + 0x105), Some(7));
}

#[test]
fn chr_and_nametable_banking_gate_ciram_on_e0_ff_selectors() {
    let rom = image(3, 4, 256, 0, false);
    let mut cart = board(&rom);
    let mut ciram = CIRAM;
    ciram[0x0010] = 0xaa;
    ciram[0x0410] = 0xbb;

    // Assign CHR banks: low half mixes regular and $E0/$E1, high half mixes regular and $FE/$FF.
    for (slot, bank) in [
        (0u16, 0x12u8),
        (1, 0xe0),
        (2, 0xe1),
        (3, 0xdf),
        (4, 0x24),
        (5, 0xfe),
        (6, 0xff),
        (7, 0x33),
    ] {
        let _ = cart.write_cpu(0x8000 + slot * 0x0800, bank, 0);
    }

    // With $E800.6/.7 clear, $E0-$FF in both pattern halves use CIRAM (bank & 1).
    let _ = cart.write_cpu(0xe800, 0x00, 0);
    assert_eq!(cart.peek_ppu(0x0010, &ciram), 0x12);
    assert_eq!(cart.peek_ppu(0x0410, &ciram), 0xaa);
    assert_eq!(cart.peek_ppu(0x0810, &ciram), 0xbb);
    assert_eq!(cart.peek_ppu(0x0c10, &ciram), 0xdf);
    assert_eq!(cart.peek_ppu(0x1010, &ciram), 0x24);
    assert_eq!(cart.peek_ppu(0x1410, &ciram), 0xaa);
    assert_eq!(cart.peek_ppu(0x1810, &ciram), 0xbb);
    assert_eq!(cart.peek_ppu(0x1c10, &ciram), 0x33);

    // Writes to CIRAM-mapped pattern slots reach CIRAM.
    cart.write_ppu(0x0410, 0x5c, &mut ciram, 0);
    assert_eq!(ciram[0x0010], 0x5c);
    assert_eq!(cart.peek_ppu(0x1410, &ciram), 0x5c);

    // $E800.6 disables CIRAM for low CHR half only; $E800.7 disables CIRAM for high CHR half only.
    let _ = cart.write_cpu(0xe800, 0x40, 0);
    assert_eq!(cart.peek_ppu(0x0410, &ciram), 0xe0);
    assert_eq!(cart.peek_ppu(0x0810, &ciram), 0xe1);
    assert_eq!(cart.peek_ppu(0x1410, &ciram), 0x5c);
    assert_eq!(cart.peek_ppu(0x1810, &ciram), 0xbb);

    let _ = cart.write_cpu(0xe800, 0x80, 0);
    assert_eq!(cart.peek_ppu(0x0410, &ciram), 0x5c);
    assert_eq!(cart.peek_ppu(0x0810, &ciram), 0xbb);
    assert_eq!(cart.peek_ppu(0x1410, &ciram), 0xfe);
    assert_eq!(cart.peek_ppu(0x1810, &ciram), 0xff);

    // Nametables $C000-$DFFF: < $E0 select CHR-ROM; >= $E0 ALWAYS select CIRAM even if $E800.6/.7 = 1.
    let _ = cart.write_cpu(0xe800, 0xc0, 0);
    let _ = cart.write_cpu(0xc000, 0x2a, 0); // CHR bank $2A
    let _ = cart.write_cpu(0xc800, 0xe0, 0); // CIRAM A
    let _ = cart.write_cpu(0xd000, 0xe1, 0); // CIRAM B
    let _ = cart.write_cpu(0xd800, 0xdf, 0); // CHR bank $DF
    assert_eq!(cart.peek_ppu(0x2010, &ciram), 0x2a);
    assert_eq!(cart.peek_ppu(0x2410, &ciram), 0x5c);
    assert_eq!(cart.peek_ppu(0x2810, &ciram), 0xbb);
    assert_eq!(cart.peek_ppu(0x2c10, &ciram), 0xdf);
    // $3000-$3EFF mirrors $2000-$2EFF.
    assert_eq!(cart.peek_ppu(0x3010, &ciram), 0x2a);
    assert_eq!(cart.peek_ppu(0x3410, &ciram), 0x5c);
    // Writing to CHR-ROM nametable is ignored; writing to CIRAM nametable updates CIRAM.
    cart.write_ppu(0x2010, 0x99, &mut ciram, 0);
    assert_eq!(cart.peek_ppu(0x2010, &ciram), 0x2a);
    cart.write_ppu(0x2810, 0x77, &mut ciram, 0);
    assert_eq!(ciram[0x0410], 0x77);
}

#[test]
fn wram_write_protect_requires_high_nibble_4_and_matching_window_bit_clear() {
    let mut rom = image(3, 4, 8, 0x70, true); // 8 KiB PRG-NVRAM.
    rom[6] |= 4; // 512-byte trainer at $7000-$71FF.
    drop(rom.splice(HEADER..HEADER, [0x6b; 512]));
    let mut cart = board(&rom);

    // Reads work at cold boot while WRAM is write-protected.
    assert_eq!(cart.peek_cpu(0x7000, 0), CpuReadResult::Driven(0x6b));
    assert_eq!(cart.peek_cpu(0x71ff, 0), CpuReadResult::Driven(0x6b));
    assert!(!cart.nvram_dirty());

    // Wrong high nibbles (including bit-6-set $50/$60/$C0) block writes (U-1155).
    for key in [0x00u8, 0x50, 0x60, 0x70, 0xc0, 0xf0] {
        let _ = cart.write_cpu(0xf800, key, 0);
        let _ = cart.write_cpu(0x6000, 0x11, 0);
        let _ = cart.write_cpu(0x6800, 0x22, 0);
        let _ = cart.write_cpu(0x7000, 0x33, 0);
        let _ = cart.write_cpu(0x7800, 0x44, 0);
    }
    assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0));
    assert_eq!(cart.peek_cpu(0x7000, 0), CpuReadResult::Driven(0x6b));
    assert!(!cart.nvram_dirty());

    // Key $45 protects windows 0 ($6000) and 2 ($7000), permits windows 1 ($6800) and 3 ($7800).
    let _ = cart.write_cpu(0xf800, 0x45, 0);
    let _ = cart.write_cpu(0x6000, 0x11, 0);
    let _ = cart.write_cpu(0x6800, 0x22, 0);
    let _ = cart.write_cpu(0x7000, 0x33, 0);
    let _ = cart.write_cpu(0x7800, 0x44, 0);
    assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0));
    assert_eq!(cart.peek_cpu(0x6800, 0), CpuReadResult::Driven(0x22));
    assert_eq!(cart.peek_cpu(0x7000, 0), CpuReadResult::Driven(0x6b));
    assert_eq!(cart.peek_cpu(0x7800, 0), CpuReadResult::Driven(0x44));
    assert!(cart.nvram_dirty());

    // Key $40 unlocks all four 2 KiB windows.
    let _ = cart.write_cpu(0xf800, 0x40, 0);
    let _ = cart.write_cpu(0x6000, 0x91, 0);
    let _ = cart.write_cpu(0x7000, 0x93, 0);
    assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0x91));
    assert_eq!(cart.peek_cpu(0x7000, 0), CpuReadResult::Driven(0x93));

    // Absent external WRAM returns open bus.
    let no_wram = board(&image(3, 4, 8, 0, false));
    assert_eq!(no_wram.peek_cpu(0x6000, 0x5a), CpuReadResult::OpenBus);
}

#[test]
fn irq_counter_counts_saturates_acknowledges_and_reads_live() {
    let mut cart = board(&image(3, 4, 8, 0, false));
    assert!(!cart.irq_asserted());
    assert_eq!(cart.peek_cpu(0x5000, 0), CpuReadResult::Driven(0));
    assert_eq!(cart.peek_cpu(0x5800, 0), CpuReadResult::Driven(0));

    // Load $7FFD disabled: does not increment.
    let _ = cart.write_cpu(0x5000, 0xfd, 0);
    let _ = cart.write_cpu(0x5800, 0x7f, 0);
    cart.tick_m2(1);
    assert_eq!(cart.peek_cpu(0x5000, 0), CpuReadResult::Driven(0xfd));
    assert_eq!(cart.peek_cpu(0x5800, 0), CpuReadResult::Driven(0x7f));
    assert!(!cart.irq_asserted());

    // Enable at $7FFD: reaches $7FFE on tick 2, $7FFF and asserts IRQ on tick 3.
    let _ = cart.write_cpu(0x5800, 0xff, 1);
    cart.tick_m2(2);
    assert_eq!(cart.peek_cpu(0x5000, 0), CpuReadResult::Driven(0xfe));
    assert_eq!(cart.peek_cpu(0x5800, 0), CpuReadResult::Driven(0xff));
    assert!(!cart.irq_asserted());
    cart.tick_m2(3);
    assert_eq!(cart.peek_cpu(0x5000, 0), CpuReadResult::Driven(0xff));
    assert_eq!(cart.peek_cpu(0x5800, 0), CpuReadResult::Driven(0xff));
    assert!(cart.irq_asserted());

    // Stays saturated at $7FFF on additional ticks.
    cart.tick_m2(4);
    assert_eq!(cart.peek_cpu(0x5000, 0), CpuReadResult::Driven(0xff));
    assert!(cart.irq_asserted());

    // Low-byte write acknowledges without changing enable; writing $FF keeps $7FFF saturated without re-triggering.
    let _ = cart.write_cpu(0x5000, 0xff, 4);
    assert!(!cart.irq_asserted());
    cart.tick_m2(5);
    assert!(!cart.irq_asserted());

    // Re-arm at $7FFE -> asserts on tick 6, then high-byte write acknowledges and disables.
    let _ = cart.write_cpu(0x5000, 0xfe, 5);
    cart.tick_m2(6);
    assert!(cart.irq_asserted());
    let _ = cart.write_cpu(0x5800, 0x00, 6);
    assert!(!cart.irq_asserted());
    assert_eq!(cart.peek_cpu(0x5800, 0), CpuReadResult::Driven(0x00));
}

#[test]
fn internal_sound_ram_auto_increment_and_peek_preserve_cursor() {
    let rom = image(3, 4, 8, 0x00, true);
    let mut cart = board(&rom);
    let mut seed = [0u8; 128];
    seed[0x7e] = 0x31;
    seed[0x7f] = 0x42;
    seed[0x00] = 0x53;
    cart.load_sound_ram(&seed);
    assert!(!cart.nvram_dirty());

    // Auto-increment reads wrap 0x7F -> 0x00; peek preserves cursor.
    let _ = cart.write_cpu(0xf800, 0x80 | 0x7e, 0);
    assert_eq!(cart.peek_cpu(0x4800, 0), CpuReadResult::Driven(0x31));
    assert_eq!(cart.peek_cpu(0x4800, 0), CpuReadResult::Driven(0x31));
    assert_eq!(cart.read_cpu(0x4800, 0, 0), CpuReadResult::Driven(0x31));
    assert_eq!(cart.read_cpu(0x4800, 0, 0), CpuReadResult::Driven(0x42));
    assert_eq!(cart.read_cpu(0x4800, 0, 0), CpuReadResult::Driven(0x53));

    // Without auto-increment, writes stay at the same address and mark NVRAM dirty.
    let _ = cart.write_cpu(0xf800, 0x10, 0);
    assert_eq!(
        cart.write_cpu(0x4800, 0x99, 0),
        Some(AudioStrobe::WriteReg {
            addr: 0x4800,
            value: 0x99
        })
    );
    assert_eq!(cart.read_cpu(0x4800, 0, 0), CpuReadResult::Driven(0x99));
    assert_eq!(cart.read_cpu(0x4800, 0, 0), CpuReadResult::Driven(0x99));
    assert!(cart.nvram_dirty());
    cart.clear_nvram_dirty();
    assert!(!cart.nvram_dirty());
}

#[test]
fn internal_sound_ram_battery_persists_with_and_without_external_wram() {
    let mut initial_sound = [0u8; 128];
    initial_sound[0x7e] = 0x31;
    initial_sound[0x7f] = 0x42;
    initial_sound[0x00] = 0x53;

    // 1. NES 2.0 battery-backed internal 128B sound RAM WITHOUT external PRG-NVRAM.
    let rom_internal_only = image(3, 4, 8, 0x00, true);
    let Load::Cartridge(resolved) =
        loader::load(&rom_internal_only, &HardwareFields::default()).unwrap()
    else {
        panic!("must resolve");
    };
    assert_eq!(resolved.console.value, Console::Famicom);
    assert!(resolved.board.expansion_audio.value);
    assert!(resolved.battery_ram().is_none());
    assert!(
        !resolved
            .diagnostics
            .contains(&Diagnostic::UnconfirmedPrgBattery)
    );
    let internal_key = resolved.internal_battery_ram().unwrap().key();
    assert_eq!(internal_key.bytes, 128);
    assert_eq!(internal_key.aperture_start, 0x4800);
    assert_eq!(internal_key.aperture_bytes, 0x0800);

    let sys = System::<Nes>::nes_power_on_resolved(
        NesConfig::new(NesConsoleProfile::FamicomRf),
        &resolved,
        NesBootMedia {
            patch_digests: &[],
            battery_ram: Some(&initial_sound),
            tape: None,
        },
        INSTANCE,
    )
    .unwrap();
    assert!(sys.nes_battery_ram().is_none());
    assert_eq!(
        sys.nes_internal_battery_ram(),
        Some(initial_sound.as_slice())
    );
    assert!(!sys.machine().cart.nvram_dirty());

    // 2. NES 2.0 WITH 8 KiB external PRG-NVRAM + battery-backed internal 128B sound RAM.
    let rom_both = image(4, 4, 8, 0x70, true);
    let Load::Cartridge(resolved_both) =
        loader::load(&rom_both, &HardwareFields::default()).unwrap()
    else {
        panic!("must resolve");
    };
    assert_eq!(resolved_both.battery_ram().unwrap().key().bytes, 8192);
    assert_eq!(
        resolved_both.internal_battery_ram().unwrap().key().bytes,
        128
    );
    let mut combined = vec![0x22; 8192];
    combined.extend_from_slice(&initial_sound);
    let sys_both = System::<Nes>::nes_power_on_resolved(
        NesConfig::new(NesConsoleProfile::FamicomRf),
        &resolved_both,
        NesBootMedia {
            patch_digests: &[],
            battery_ram: Some(&combined),
            tape: None,
        },
        INSTANCE,
    )
    .unwrap();
    assert_eq!(sys_both.nes_battery_ram().unwrap().len(), 8192);
    assert_eq!(sys_both.nes_battery_ram().unwrap()[0], 0x22);
    assert_eq!(
        sys_both.nes_internal_battery_ram(),
        Some(initial_sound.as_slice())
    );
}

#[test]
fn wavetable_single_channel_phase_writeback_and_sound_disable() {
    let mut cart = board(&image(3, 4, 8, 0, false));
    // Waveform nibbles at $00..$01: 0 -> 0, 1 -> 15, 2 -> 4, 3 -> 8.
    write_sound_ram(&mut cart, 0x00, &[0xf0, 0x84]);
    // Channel 7 ($78..$7F): freq=$010000 (1 nibble/slot), phase=0, len=4 (reg4=$FC), offset=0, vol=10, 1 channel ($7F.6:4=0).
    write_sound_ram(
        &mut cart,
        0x78,
        &[0x00, 0x00, 0x00, 0x00, 0xfd, 0x00, 0x00, 0x0a],
    );
    assert_eq!(cart.audio_sample(), Some(0));

    // Ticks 1..=14 hold previous output.
    for tick in 1..=14 {
        cart.tick_m2(tick);
        assert_eq!(cart.audio_sample(), Some(0));
    }
    // Tick 15: phase -> 0x010000, nibble 1 = 15 -> (15 - 8) * 10 * 87 = +6090.
    cart.tick_m2(15);
    assert_eq!(cart.audio_sample(), Some(7 * 10 * 87));
    assert_eq!(cart.sound_ram()[0x79], 0x00);
    assert_eq!(cart.sound_ram()[0x7b], 0x00);
    assert_eq!(cart.sound_ram()[0x7d], 0x01);

    // $E000.6 disables audio: output immediately becomes 0 and timer/phase freeze.
    let _ = cart.write_cpu(0xe000, 0x40, 15);
    assert_eq!(cart.audio_sample(), Some(0));
    let frozen = cart.save_state();
    for tick in 16..=60 {
        cart.tick_m2(tick);
    }
    assert_eq!(cart.save_state(), frozen);
    assert_eq!(cart.audio_sample(), Some(0));

    // Re-enabling restores held output and resumes stepping on subsequent 15-M2 slots.
    let _ = cart.write_cpu(0xe000, 0x00, 60);
    assert_eq!(cart.audio_sample(), Some(7 * 10 * 87));
    for (slot_end, expected_dac, expected_phase_hi) in [
        (75u64, -4 * 10 * 87, 2u8), // nibble 2 = 4 -> -4
        (90, 0, 3),                 // nibble 3 = 8 -> 0
        (105, -8 * 10 * 87, 0),     // wraps mod 4*65536 -> nibble 0 = 0 -> -8
    ] {
        for tick in (slot_end - 14)..=slot_end {
            cart.tick_m2(tick);
        }
        assert_eq!(cart.audio_sample(), Some(expected_dac));
        assert_eq!(cart.sound_ram()[0x7d], expected_phase_hi);
    }
}

#[test]
fn multichannel_multiplexing_order_and_submapper_gain_levels() {
    // Verify invalid submappers (1, 6) are refused with UnsupportedSubmapper.
    for bad_sub in [1u8, 6] {
        let rom = image(bad_sub, 4, 8, 0, false);
        assert_eq!(
            loader::load(&rom, &HardwareFields::default()),
            Err(LoadError::UnsupportedSubmapper {
                mapper: 19,
                submapper: bad_sub,
            })
        );
    }

    // Verify submapper 0, 3, 4, 5 levels and descending 8-channel multiplexing (7 down to 0, 15 M2/slot).
    let mut submapper_samples = Vec::new();
    let mut identities = Vec::new();
    for (sub, expected_level, gain) in [
        (0u8, N163AudioLevel::Unspecified, 87i16),
        (3, N163AudioLevel::Low, 87),
        (4, N163AudioLevel::Medium, 146),
        (5, N163AudioLevel::High, 189),
    ] {
        let mut cart = board(&image(sub, 4, 8, 0, false));
        assert_eq!(cart.audio_level(), expected_level);
        identities.push(cart.board_identity_bytes());

        // Store nibble 15 (+7) at nibble 0 ($00 low nibble = 0x0F).
        write_sound_ram(&mut cart, 0x00, &[0x0f]);
        // Configure all 8 channels (c = 0..8) with distinct volume = c + 1, freq = 0, len = 4, offset = 0.
        for ch in 0u8..8 {
            let vol = ch + 1;
            let reg7 = if ch == 7 { 0x70 | vol } else { vol };
            write_sound_ram(
                &mut cart,
                0x40 + ch * 8,
                &[0x00, 0x00, 0x00, 0x00, 0xfc, 0x00, 0x00, reg7],
            );
        }

        // Expect descending order: channels 7, 6, 5, 4, 3, 2, 1, 0, then wrapping back to 7.
        let mut cycle = 0u64;
        for expected_ch in [7i16, 6, 5, 4, 3, 2, 1, 0, 7] {
            for _ in 0..15 {
                cycle += 1;
                cart.tick_m2(cycle);
            }
            let expected = 7 * (expected_ch + 1) * gain;
            assert_eq!(cart.audio_sample(), Some(expected));
        }
        submapper_samples.push(cart.audio_sample().unwrap());
    }

    assert_eq!(submapper_samples[0], submapper_samples[1]);
    assert!(submapper_samples[1] < submapper_samples[2]);
    assert!(submapper_samples[2] < submapper_samples[3]);
    for (i, lhs) in identities.iter().enumerate() {
        for rhs in &identities[i + 1..] {
            assert_ne!(lhs, rhs);
        }
    }
}

#[test]
fn submapper_2_keeps_the_chip_and_has_no_expansion_sound() {
    let rom = image(2, 4, 8, 0, true);
    let Load::Cartridge(resolved) = loader::load(&rom, &HardwareFields::default()).unwrap() else {
        panic!("fixture must resolve as a cartridge");
    };
    assert!(!resolved.board.expansion_audio.value);
    assert!(resolved.battery_ram().is_none());
    assert!(resolved.internal_battery_ram().is_some());
    let mut cart = resolved.to_n163().unwrap();
    assert_eq!(cart.audio_level(), N163AudioLevel::Silent);
    assert_eq!(cart.audio_level().gain(), 0);
    for audible in [0, 3, 4, 5] {
        assert_ne!(
            cart.board_identity_bytes(),
            board(&image(audible, 4, 8, 0, true)).board_identity_bytes()
        );
    }

    // A channel that would sound on the other boards: one channel, full volume.
    write_sound_ram(&mut cart, 0x00, &[0x0f]);
    let channel = [0x00, 0x00, 0x80, 0x00, 0xfc, 0x00, 0x00, 0x0f];
    write_sound_ram(&mut cart, 0x78, &channel);
    assert_eq!(cart.write_cpu(0xe000, 0x02, 0), None);
    let before = cart.save_state();
    for cycle in 1..=600 {
        cart.tick_m2(cycle);
        assert_eq!(cart.audio_strobe(), None);
        assert_eq!(cart.audio_sample(), Some(0));
    }
    assert_eq!(cart.save_state(), before);
    assert_eq!(cart.sound_ram()[0x78..], channel);

    // Data port, banking and IRQ work as on the other submappers.
    let _ = cart.write_cpu(0xf800, 0x80, 0);
    assert_eq!(cart.read_cpu(0x4800, 0, 0), CpuReadResult::Driven(0x0f));
    assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(2));
    let _ = cart.write_cpu(0x5000, 0xfe, 0);
    let _ = cart.write_cpu(0x5800, 0xff, 0);
    assert!(!cart.irq_asserted());
    cart.tick_m2(601);
    assert!(cart.irq_asserted());

    // The synthesizer never runs, so a state with a moved slot is not valid.
    let state = cart.save_state();
    assert_eq!(cart.load_state(&state), Ok(()));
    let mut moved = state;
    moved.audio_timer = 1;
    assert_eq!(cart.load_state(&moved), Err(StateError::InvalidScalar));
}

fn audio_irq_rom(submapper: u8) -> Vec<u8> {
    let mut rom = image(submapper, 4, 0, 0x70, true);
    let fixed = HEADER + 3 * PRG_BANK;
    // Program at $E000:
    //   1. Unlock WRAM ($F800 = $40), write $5A to $6123.
    //   2. Load 2-channel N163 wavetable into internal sound RAM ($F800 = $80, then $4800 stream).
    //   3. Arm 15-bit IRQ at $7D00 enabled ($5000 = $00, $5800 = $FD), CLI, spin at $E071.
    // IRQ handler at $E100:
    //   INC $0010; LDA #$00; STA $5800 (ack & disable); RTI.
    #[rustfmt::skip]
    let main_code: &[u8] = &[
        0xa9, 0x40, 0x8d, 0x00, 0xf8, // LDA #$40; STA $F800 (unlock WRAM)
        0xa9, 0x5a, 0x8d, 0x23, 0x61, // LDA #$5A; STA $6123
        0xa9, 0x80, 0x8d, 0x00, 0xf8, // LDA #$80; STA $F800 (sound addr $00, auto-inc)
        0xa9, 0xf0, 0x8d, 0x00, 0x48, // wave nibbles 0, 15
        0xa9, 0x2d, 0x8d, 0x00, 0x48, // wave nibbles 13, 2
        0xa9, 0xf0, 0x8d, 0x00, 0xf8, // LDA #$F0; STA $F800 (channel 6 at $70, auto-inc)
        // Channel 6 ($70..$77): freq=$008000, phase=0, len=4 ($FC), offset=0, vol=12
        0xa9, 0x00, 0x8d, 0x00, 0x48, 0x8d, 0x00, 0x48,
        0xa9, 0x80, 0x8d, 0x00, 0x48, 0xa9, 0x00, 0x8d, 0x00, 0x48,
        0xa9, 0xfc, 0x8d, 0x00, 0x48, 0xa9, 0x00, 0x8d, 0x00, 0x48,
        0x8d, 0x00, 0x48, 0xa9, 0x0c, 0x8d, 0x00, 0x48,
        // Channel 7 ($78..$7F): freq=$00C000, phase=0, len=4 ($FC), offset=0, vol=15, 2 channels ($1F)
        0xa9, 0x00, 0x8d, 0x00, 0x48, 0x8d, 0x00, 0x48,
        0xa9, 0xc0, 0x8d, 0x00, 0x48, 0xa9, 0x00, 0x8d, 0x00, 0x48,
        0xa9, 0xfc, 0x8d, 0x00, 0x48, 0xa9, 0x00, 0x8d, 0x00, 0x48,
        0x8d, 0x00, 0x48, 0xa9, 0x1f, 0x8d, 0x00, 0x48,
        // Arm IRQ at $7D00 enabled (~767 M2 cycles -> fires after split=17_333, before end=40_000).
        0xa9, 0x00, 0x8d, 0x00, 0x50,
        0xa9, 0xfd, 0x8d, 0x00, 0x58,
        0x58, // CLI
    ];
    rom[fixed..fixed + main_code.len()].copy_from_slice(main_code);
    let loop_pc = u16::try_from(0xe000 + main_code.len()).unwrap();
    let [loop_low, loop_high] = loop_pc.to_le_bytes();
    rom[fixed + main_code.len()..fixed + main_code.len() + 3]
        .copy_from_slice(&[0x4c, loop_low, loop_high]);

    let irq_handler: &[u8] = &[
        0xe6, 0x10, // INC $10
        0xa9, 0x00, 0x8d, 0x00, 0x58, // LDA #$00; STA $5800 (ack & disable)
        0x40, // RTI
    ];
    rom[fixed + 0x0100..fixed + 0x0100 + irq_handler.len()].copy_from_slice(irq_handler);
    let vectors = rom.len() - 6;
    rom[vectors..].copy_from_slice(&[0x00, 0xe0, 0x00, 0xe0, 0x00, 0xe1]);
    rom
}

#[test]
fn mixer_routing_and_submapper_levels_govern_n163_pcm_output() {
    let rom3 = audio_irq_rom(3);
    let rom5 = audio_irq_rom(5);
    let end = 40_000;

    // Stock NES-001 (StockNesNone) mutes expansion audio while mapper + IRQ keep running.
    let mut stock = System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), &rom3, INSTANCE).unwrap();
    let mut pcm_stock = Pcm::default();
    run_audio(&mut stock, end, &mut pcm_stock);
    assert!(!pcm_stock.frames.is_empty());
    assert!(pcm_stock.frames.iter().all(|&frame| frame == [0, 0]));
    assert_eq!(stock.peek_cpu(0x0010), 1);
    assert_eq!(stock.peek_cpu(0x6123), 0x5a);

    // FamicomRf (StockFamicomLoop), Nes001ExpAudioMod, and AdapterPassthrough emit identical nonzero PCM.
    let mut famicom = System::<Nes>::nes_power_on_ines(
        NesConfig::new(NesConsoleProfile::FamicomRf),
        &rom3,
        INSTANCE,
    )
    .unwrap();
    let mut modded = System::<Nes>::nes_power_on_ines(
        NesConfig::ntsc().with_expansion_routing(ExpansionAudioRouting::Nes001ExpAudioMod),
        &rom3,
        INSTANCE,
    )
    .unwrap();
    let mut adapter = System::<Nes>::nes_power_on_ines(
        NesConfig::ntsc().with_expansion_routing(ExpansionAudioRouting::AdapterPassthrough),
        &rom3,
        INSTANCE,
    )
    .unwrap();
    let mut loud = System::<Nes>::nes_power_on_ines(
        NesConfig::new(NesConsoleProfile::FamicomRf),
        &rom5,
        INSTANCE,
    )
    .unwrap();

    let mut pcm_fc = Pcm::default();
    let mut pcm_mod = Pcm::default();
    let mut pcm_adp = Pcm::default();
    let mut pcm_loud = Pcm::default();
    run_audio(&mut famicom, end, &mut pcm_fc);
    run_audio(&mut modded, end, &mut pcm_mod);
    run_audio(&mut adapter, end, &mut pcm_adp);
    run_audio(&mut loud, end, &mut pcm_loud);

    assert!(pcm_fc.frames.iter().any(|&frame| frame[0] != 0));
    assert_eq!(pcm_fc.frames, pcm_mod.frames);
    assert_eq!(pcm_fc.frames, pcm_adp.frames);
    assert_ne!(pcm_loud.frames, pcm_fc.frames);

    let peak = |frames: &[[i16; 2]]| {
        frames
            .iter()
            .map(|f| i32::from(f[0]).abs())
            .max()
            .unwrap_or(0)
    };
    assert!(peak(&pcm_loud.frames) > peak(&pcm_fc.frames));
}

#[test]
fn split_and_restored_n163_runs_match_audio_and_state_digests() {
    let rom = audio_irq_rom(4);
    let config = NesConfig::new(NesConsoleProfile::FamicomRf);
    let split = 17_333; // Mid-slot, mid-IRQ, mid-PCM-sample cut.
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
fn invalid_n163_nesc_scalars_are_rejected_atomically() {
    let rom = audio_irq_rom(3);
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
    assert_eq!(valid.kind, 7);

    let mut wrong_board = NesCartState::cold_nrom();
    wrong_board.kind = 1;
    let mut bad_irq_counter = valid;
    bad_irq_counter.n163.irq_counter = 0x8000;
    let mut bad_irq_pending = valid;
    bad_irq_pending.n163.irq_enabled = false;
    bad_irq_pending.n163.irq_pending = true;
    let mut bad_audio_timer = valid;
    bad_audio_timer.n163.audio_timer = 15;
    let mut bad_audio_channel = valid;
    bad_audio_channel.n163.audio_channel = 8;
    let mut bad_dac = valid;
    bad_dac.n163.held_dac = 106;
    let mut bad_sound_addr = valid;
    bad_sound_addr.n163.sound_addr = 0x80;
    let mut bad_ciram = valid;
    bad_ciram.n163.ciram_disable = 4;

    let mut target = System::<Nes>::nes_power_on_ines(config, &rom, INSTANCE).unwrap();
    let before = state_digest(&mut target);

    for bad in [
        wrong_board,
        bad_irq_counter,
        bad_irq_pending,
        bad_audio_timer,
        bad_audio_channel,
        bad_dac,
        bad_sound_addr,
        bad_ciram,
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
fn rejects_incompatible_n163_geometry_and_wiring() {
    let rom = image(3, 4, 8, 0, false);
    for (fields, error) in [
        (
            HardwareFields {
                prg_ram_bytes: Some(4096),
                prg_nvram_bytes: Some(4096),
                ..HardwareFields::default()
            },
            GeometryError::PrgMemory {
                ram: 4096,
                nvram: 4096,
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
