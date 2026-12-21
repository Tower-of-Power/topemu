// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_bus::av::{AudioSink, PcmBatch, audio_digest};
use top_cart::nes::{
    container::{Console, HardwareFields, Nametables},
    loader::{self, GeometryError, Inference, Load, LoadError, Provenance},
    vrc7::{VRC7_AUDIO_ADDR_PORT, VRC7_AUDIO_CTRL_PORT, VRC7_AUDIO_DATA_PORT},
};
use top_state::{Pod, Put, StateError, StateHash, file, xxh64};
use top_time::{NesTimebase, NesTimingProfile};

use super::{
    AudioStrobe, CpuReadResult, ExpansionAudioRouting, Mirroring, Nes, NesBoardTrait, NesCartState,
    NesConfig, NesConsoleProfile, NesContinuation, Vrc7AudioState, Vrc7Board, Vrc7Variant,
    state::NesScalars,
    vrc7_audio::{Vrc7Audio, step_ratio},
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
    rom[6] = ((0x55 & 0x0f) << 4) | (u8::from(battery) << 1);
    rom[7] = (0x55 & 0xf0) | 0x08;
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

fn board(rom: &[u8]) -> Vrc7Board {
    let Load::Cartridge(cart) = loader::load(rom, &HardwareFields::default()).unwrap() else {
        panic!("fixture must resolve as a cartridge");
    };
    cart.to_vrc7().unwrap()
}

fn board_with_fields(rom: &[u8], fields: &HardwareFields) -> Vrc7Board {
    let Load::Cartridge(cart) = loader::load(rom, fields).unwrap() else {
        panic!("fixture must resolve as a cartridge");
    };
    cart.to_vrc7().unwrap()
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
fn vrc7a_vrc7b_and_legacy_pin_decode_and_audio_gating() {
    // Submapper 2 (VRC7a): A4 ($010) selects secondary registers, audible by default -> Famicom.
    let rom_a = image(2, 16, 16, 0, false);
    let Load::Cartridge(resolved_a) = loader::load(&rom_a, &HardwareFields::default()).unwrap()
    else {
        panic!("VRC7a must resolve");
    };
    assert!(resolved_a.board.expansion_audio.value);
    assert_eq!(resolved_a.console.value, Console::Famicom);
    let mut cart_a = resolved_a.to_vrc7().unwrap();
    assert_eq!(cart_a.variant(), Vrc7Variant::Vrc7a);
    assert!(cart_a.has_expansion_audio());
    // $8008 has A4=0 on VRC7a, so it selects PRG0 rather than PRG1; $8010 selects PRG1.
    let _ = cart_a.write_cpu(0x8008, 3, 0);
    let _ = cart_a.write_cpu(0x8010, 7, 1);
    let _ = cart_a.write_cpu(0x9000, 11, 2);
    assert_eq!(cart_a.peek_cpu(0x8000, 0), CpuReadResult::Driven(3));
    assert_eq!(cart_a.peek_cpu(0xa000, 0), CpuReadResult::Driven(7));
    assert_eq!(cart_a.peek_cpu(0xc000, 0), CpuReadResult::Driven(11));
    assert_eq!(cart_a.peek_cpu(0xe000, 0), CpuReadResult::Driven(15));
    // Audio ports on VRC7a: $9010 -> addr, $9030 -> data; $9008 has A4=0 -> PRG2.
    assert_eq!(
        cart_a.write_cpu(0x9010, 0x30, 3),
        Some(AudioStrobe::WriteReg {
            addr: VRC7_AUDIO_ADDR_PORT,
            value: 0x30,
        })
    );
    assert_eq!(
        cart_a.write_cpu(0x9030, 0x20, 4),
        Some(AudioStrobe::WriteReg {
            addr: VRC7_AUDIO_DATA_PORT,
            value: 0x20,
        })
    );
    assert_eq!(cart_a.write_cpu(0x9008, 5, 5), None);
    assert_eq!(cart_a.peek_cpu(0xc000, 0), CpuReadResult::Driven(5));

    // Submapper 1 (VRC7b): A3 ($008) selects secondary registers, silent by default (Tiny Toon 2).
    let rom_b = image(1, 16, 16, 0, false);
    let Load::Cartridge(resolved_b) = loader::load(&rom_b, &HardwareFields::default()).unwrap()
    else {
        panic!("VRC7b must resolve");
    };
    assert!(!resolved_b.board.expansion_audio.value);
    let mut cart_b = resolved_b.to_vrc7().unwrap();
    assert_eq!(cart_b.variant(), Vrc7Variant::Vrc7b);
    assert!(!cart_b.has_expansion_audio());
    // $8010 has A3=0 on VRC7b -> PRG0; $8008 has A3=1 -> PRG1.
    let _ = cart_b.write_cpu(0x8010, 4, 0);
    let _ = cart_b.write_cpu(0x8008, 9, 1);
    assert_eq!(cart_b.peek_cpu(0x8000, 0), CpuReadResult::Driven(4));
    assert_eq!(cart_b.peek_cpu(0xa000, 0), CpuReadResult::Driven(9));
    // Silent board emits no audio strobes on $9008/$9028/$E000.
    assert_eq!(cart_b.write_cpu(0x9008, 0x30, 2), None);
    assert_eq!(cart_b.write_cpu(0x9028, 0x20, 3), None);
    assert_eq!(cart_b.write_cpu(0xe000, 0x40, 4), None);

    // Explicit board override enables A3-wired audio strobes ($9008/$9028 -> canonical $9010/$9030).
    let mut audible_b = board_with_fields(
        &rom_b,
        &HardwareFields {
            expansion_audio: Some(true),
            ..HardwareFields::default()
        },
    );
    assert!(audible_b.has_expansion_audio());
    assert_eq!(
        audible_b.write_cpu(0x9008, 0x10, 0),
        Some(AudioStrobe::WriteReg {
            addr: VRC7_AUDIO_ADDR_PORT,
            value: 0x10,
        })
    );
    assert_eq!(
        audible_b.write_cpu(0x9028, 0x80, 1),
        Some(AudioStrobe::WriteReg {
            addr: VRC7_AUDIO_DATA_PORT,
            value: 0x80,
        })
    );

    // Submapper 0 (Legacy85): ORs A3 | A4, tagged Inferred(SubmapperZero), silent by default.
    let rom_0 = image(0, 16, 16, 0, false);
    let Load::Cartridge(resolved_0) = loader::load(&rom_0, &HardwareFields::default()).unwrap()
    else {
        panic!("Legacy85 must resolve");
    };
    assert_eq!(
        resolved_0.board.submapper.provenance,
        Provenance::Inferred(Inference::SubmapperZero)
    );
    assert!(!resolved_0.board.expansion_audio.value);
    let mut cart_0 = resolved_0.to_vrc7().unwrap();
    let _ = cart_0.write_cpu(0x8000, 2, 0);
    let _ = cart_0.write_cpu(0x8008, 6, 1);
    assert_eq!(cart_0.peek_cpu(0xa000, 0), CpuReadResult::Driven(6));
    let _ = cart_0.write_cpu(0x8010, 10, 2);
    assert_eq!(cart_0.peek_cpu(0xa000, 0), CpuReadResult::Driven(10));
    assert_eq!(cart_0.write_cpu(0x9010, 0x30, 3), None);
}

#[test]
fn prg_chr_mirroring_wram_trainer_and_rom_offset_inspection() {
    let mut rom = image(2, 16, 32, 0x70, true); // 128 KiB PRG, 32 KiB CHR, 8 KiB PRG-NVRAM.
    rom[6] |= 4; // 512-byte trainer at $7000-$71FF.
    drop(rom.splice(HEADER..HEADER, [0x6c; 512]));
    let mut cart = board(&rom);

    // PRG inspection API (#717).
    assert_eq!(cart.prg_rom_len(), 16 * PRG_BANK);
    assert_eq!(cart.prg_rom_offset(0x7fff), None);
    assert_eq!(cart.prg_rom_byte(16 * PRG_BANK), None);
    assert_eq!(cart.prg_rom_offset(0xe234), Some(15 * PRG_BANK + 0x0234));
    assert_eq!(cart.prg_rom_byte(15 * PRG_BANK + 0x0234), Some(15));

    // Switch PRG windows with 6-bit mask and wrap mod 16.
    let _ = cart.write_cpu(0x8000, 0xc3, 0); // 3
    let _ = cart.write_cpu(0x8010, 0x15, 1); // 21 % 16 = 5
    let _ = cart.write_cpu(0x9000, 0x2c, 2); // 44 % 16 = 12
    assert_eq!(cart.prg_rom_offset(0x8011), Some(3 * PRG_BANK + 0x11));
    assert_eq!(cart.prg_rom_offset(0xa022), Some(5 * PRG_BANK + 0x22));
    assert_eq!(cart.prg_rom_offset(0xc033), Some(12 * PRG_BANK + 0x33));
    assert_eq!(cart.prg_rom_byte(5 * PRG_BANK + 0x22), Some(5));

    // Eight 1 KiB CHR banks ($A000..$D010).
    let chr_addrs = [
        0xa000, 0xa010, 0xb000, 0xb010, 0xc000, 0xc010, 0xd000, 0xd010,
    ];
    for (slot, &addr) in chr_addrs.iter().enumerate() {
        let bank = u8::try_from(slot * 3 + 1).unwrap();
        let _ = cart.write_cpu(addr, bank, 0);
    }
    for slot in 0..8usize {
        let ppu_addr = u16::try_from(slot * CHR_BANK + 0x42).unwrap();
        assert_eq!(
            cart.peek_ppu(ppu_addr, &CIRAM),
            u8::try_from(slot * 3 + 1).unwrap()
        );
    }

    // Mirroring modes in $E000.1:0.
    let mut ciram = CIRAM;
    ciram[0] = 0x51;
    ciram[0x400] = 0xa2;
    for (bits, expected_mode, pages) in [
        (0, Mirroring::Vertical, [0x51, 0xa2, 0x51, 0xa2]),
        (1, Mirroring::Horizontal, [0x51, 0x51, 0xa2, 0xa2]),
        (2, Mirroring::OneScreenLow, [0x51; 4]),
        (3, Mirroring::OneScreenHigh, [0xa2; 4]),
    ] {
        let _ = cart.write_cpu(0xe000, bits, 0);
        assert_eq!(cart.mirroring(), expected_mode);
        assert_eq!(
            [0x2000, 0x2400, 0x2800, 0x2c00].map(|a| cart.peek_ppu(a, &ciram)),
            pages
        );
    }

    // WRAM gated by $E000.7: disabled returns open bus and ignores writes.
    assert_eq!(cart.peek_cpu(0x7000, 0x99), CpuReadResult::OpenBus);
    let _ = cart.write_cpu(0x6000, 0x42, 0);
    assert!(!cart.nvram_dirty());

    // Enable WRAM ($E000.7 = 1): trainer visible at $7000-$71FF and writes mark NVRAM dirty.
    let _ = cart.write_cpu(0xe000, 0x80, 0);
    assert_eq!(cart.peek_cpu(0x7000, 0), CpuReadResult::Driven(0x6c));
    assert_eq!(cart.peek_cpu(0x71ff, 0), CpuReadResult::Driven(0x6c));
    assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0));
    let _ = cart.write_cpu(0x6000, 0x42, 0);
    assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0x42));
    assert!(cart.nvram_dirty());
    cart.clear_nvram_dirty();
    assert!(!cart.nvram_dirty());

    // CHR-RAM board supports 1 KiB banked writes across 8 KiB CHR-RAM.
    let mut chr_ram_cart = board(&image(2, 8, 0, 0, false));
    let _ = chr_ram_cart.write_cpu(0xa000, 2, 0);
    chr_ram_cart.write_ppu(0x0015, 0x7e, &mut ciram, 0);
    let _ = chr_ram_cart.write_cpu(0xa010, 2, 0);
    assert_eq!(chr_ram_cart.peek_ppu(0x0415, &ciram), 0x7e);
}

#[test]
fn scanline_and_cycle_irq_cadence_ack_and_m2_pause() {
    let mut cart = board(&image(2, 4, 8, 0, false));

    // Scanline mode (A=1, E=1, M=0) with reload $FF -> 114, 114, 113 M2 cadence.
    let _ = cart.write_cpu(0xe010, 0xff, 0);
    let _ = cart.write_cpu(0xf000, 0x03, 0);
    assert_eq!(cart.save_state().irq_prescaler, 341);
    for m2 in 1..=341 {
        cart.tick_m2(m2);
        let expected = match m2 {
            114 => Some(340),
            228 => Some(339),
            341 => Some(341),
            _ => None,
        };
        assert_eq!(cart.irq_asserted(), expected.is_some(), "M2 {m2}");
        if let Some(rem) = expected {
            assert_eq!(cart.save_state().irq_prescaler, rem);
            assert_eq!(cart.save_state().irq_counter, 0xff);
            let _ = cart.write_cpu(0xf010, 0, m2); // Ack copies A->E without reload.
            assert!(!cart.irq_asserted());
            assert_eq!(cart.save_state().irq_prescaler, rem);
        }
    }

    // Cycle mode (A=0, E=1, M=1) with reload $FE -> fires after 2 M2 clocks, ack disables.
    let _ = cart.write_cpu(0xe010, 0xfe, 400);
    let _ = cart.write_cpu(0xf000, 0x06, 400);
    cart.tick_m2(401);
    assert!(!cart.irq_asserted());
    assert_eq!(cart.save_state().irq_counter, 0xff);
    cart.tick_m2(402);
    assert!(cart.irq_asserted());
    assert_eq!(cart.save_state().irq_counter, 0xfe);

    // M2-only reset preserves all VRC7 registers and pending IRQ.
    let before = cart.save_state();
    cart.reset_m2_only();
    assert_eq!(cart.save_state(), before);

    // Ack clears IRQ and disables (since A=0).
    let _ = cart.write_cpu(0xf010, 0, 402);
    assert!(!cart.irq_asserted());
    cart.tick_m2(403);
    assert_eq!(cart.save_state().irq_counter, 0xfe);
}

#[test]
fn vrc7_audio_rational_clocks_cooldown_and_sound_reset() {
    // Verify exact rational step ratios on NTSC (48/1) and PAL/Dendy (7_803_169/131_250).
    assert_eq!(step_ratio(NesTimingProfile::Ntsc), (48, 1));
    assert_eq!(step_ratio(NesTimingProfile::Pal), (7_803_169, 131_250));
    assert_eq!(step_ratio(NesTimingProfile::Dendy), (7_803_169, 131_250));

    for timing in [
        NesTimingProfile::Ntsc,
        NesTimingProfile::Pal,
        NesTimingProfile::Dendy,
    ] {
        let (p, q) = step_ratio(timing);
        let mut unit = Vrc7Audio::cold();
        assert_eq!(unit.due_tick(), 0);
        for k in 0..100u64 {
            let due = unit.due_tick();
            assert!(unit.save_state().validate_at_cut(timing, due).is_ok());
            unit.step(timing);
            let s = unit.save_state();
            assert_eq!(s.resonator_step, k + 1);
            assert_eq!(
                u128::from(s.floor_tick) * u128::from(q) + u128::from(s.phase_rem),
                u128::from(k + 1) * u128::from(p)
            );
            assert!(s.validate_at_cut(timing, due + 1).is_ok());
        }
    }

    // Verify 12/84 master-clock (3/21 operator step) write cooldown discards premature strobes.
    let mut unit = Vrc7Audio::cold();
    unit.write_strobe(AudioStrobe::WriteReg {
        addr: VRC7_AUDIO_ADDR_PORT,
        value: 0x00,
    });
    assert_eq!(unit.save_state().write_busy_clocks, 12);
    assert_eq!(unit.save_state().addr_latch, 0x00);
    // Two steps (8 master clocks) -> still busy (4 left), premature data write discarded.
    for _ in 0..2 {
        unit.step(NesTimingProfile::Ntsc);
    }
    assert_eq!(unit.save_state().write_busy_clocks, 4);
    unit.write_strobe(AudioStrobe::WriteReg {
        addr: VRC7_AUDIO_DATA_PORT,
        value: 0xaa,
    });
    assert_eq!(unit.save_state().write_busy_clocks, 4);
    // Third step (12 master clocks) -> cooldown expires, data write accepted and starts 84-clock wait.
    unit.step(NesTimingProfile::Ntsc);
    assert_eq!(unit.save_state().write_busy_clocks, 0);
    unit.write_strobe(AudioStrobe::WriteReg {
        addr: VRC7_AUDIO_DATA_PORT,
        value: 0x55,
    });
    assert_eq!(unit.save_state().write_busy_clocks, 84);
    // 20 steps (80 master clocks) -> still busy (4 left), premature address write discarded.
    for _ in 0..20 {
        unit.step(NesTimingProfile::Ntsc);
    }
    assert_eq!(unit.save_state().write_busy_clocks, 4);
    unit.write_strobe(AudioStrobe::WriteReg {
        addr: VRC7_AUDIO_ADDR_PORT,
        value: 0x0f,
    });
    assert_eq!(unit.save_state().addr_latch, 0x00);
    // 21st step (84 master clocks) -> cooldown expires, user patch byte $00 committed as 0x55.
    unit.step(NesTimingProfile::Ntsc);
    assert_eq!(unit.save_state().write_busy_clocks, 0);
    assert_eq!(unit.save_state().opll.user_patch()[0], 0x55);

    // Enable fast LFO test bit ($0F = 0x08) to advance tremolo and vibrato, then assert $E000.6.
    unit.write_strobe(AudioStrobe::WriteReg {
        addr: VRC7_AUDIO_ADDR_PORT,
        value: 0x0f,
    });
    for _ in 0..3 {
        unit.step(NesTimingProfile::Ntsc);
    }
    unit.write_strobe(AudioStrobe::WriteReg {
        addr: VRC7_AUDIO_DATA_PORT,
        value: 0x08,
    });
    for _ in 0..400 {
        unit.step(NesTimingProfile::Ntsc);
    }
    let vib_before = unit.save_state().opll.vibrato_phase();
    assert_ne!(unit.save_state().opll.tremolo_phase(), (0, false, 0));
    assert_ne!(vib_before, (0, 0));

    // $E000.6 sound reset silences output, clears registers and tremolo, preserves vibrato,
    // and ignores subsequent port writes while asserted.
    unit.write_strobe(AudioStrobe::WriteReg {
        addr: VRC7_AUDIO_CTRL_PORT,
        value: 0x40,
    });
    assert!(unit.save_state().sound_disable);
    assert_eq!(unit.held_sample(), 0);
    assert_eq!(unit.save_state().opll.user_patch(), [0; 8]);
    assert_eq!(unit.save_state().opll.test_reg(), 0);
    assert_eq!(unit.save_state().opll.tremolo_phase(), (0, false, 0));
    assert_eq!(unit.save_state().opll.vibrato_phase(), vib_before);

    // Port writes while $E000.6 asserted are ignored; tremolo stays 0 while stepping.
    unit.write_strobe(AudioStrobe::WriteReg {
        addr: VRC7_AUDIO_ADDR_PORT,
        value: 0x00,
    });
    assert_eq!(unit.save_state().write_busy_clocks, 0);
    for _ in 0..36 {
        unit.step(NesTimingProfile::Ntsc);
    }
    assert_eq!(unit.save_state().opll.tremolo_phase(), (0, false, 0));
    assert_eq!(unit.held_sample(), 0);
}

fn audio_irq_rom(submapper: u8) -> Vec<u8> {
    let mut rom = image(submapper, 4, 8, 0x70, true); // 32 KiB PRG, 8 KiB CHR, 8 KiB PRG-NVRAM.
    let fixed = HEADER + 3 * PRG_BANK;
    let sel = if submapper == 1 { 0x08u8 } else { 0x10u8 };
    let data_sel = sel | 0x20;

    // $E000: enable WRAM, program VRC7 channel 0 (patch 2 Guitar, full vol, key on), arm cycle IRQ.
    let main_code: &[u8] = &[
        0x78, // SEI
        0xa9, 0x80, 0x8d, 0x00, 0xe0, // LDA #$80; STA $E000 (WRAM enable, sound on, V mirror)
        0xa9, 0x5a, 0x8d, 0x23, 0x61, // LDA #$5A; STA $6123
        0xa2, 0x30, 0xa9, 0x20, 0x20, 0x80, 0xe0, // reg $30 = $20 (patch 2 Guitar, vol 0)
        0xa2, 0x10, 0xa9, 0x80, 0x20, 0x80, 0xe0, // reg $10 = $80 (F-num low)
        0xa2, 0x20, 0xa9, 0x19, 0x20, 0x80, 0xe0, // reg $20 = $19 (key on, block 4, F-num8=1)
        0xa9, 0x80, 0x8d, sel, 0xe0, // IRQ reload = $80 (128 cycles)
        0xa9, 0x06, 0x8d, 0x00, 0xf0, // IRQ control = cycle mode + enable
        0x58, // CLI
        0x4c, 0x2b, 0xe0, // JMP $E02B
    ];
    rom[fixed..fixed + main_code.len()].copy_from_slice(main_code);

    // $E080: write_vrc7(X=reg, A=data) honoring >= 12 / >= 84 VRC7 master-clock waits.
    let write_sub: &[u8] = &[
        0x8e, sel, 0x90, // STX $9000+sel
        0xea, 0xea, 0xea, // 3 x NOP (>= 6 CPU cycles before data write)
        0x8d, data_sel, 0x90, // STA $9020+sel
        0xa0, 0x0c, // LDY #$0C (59 cycles loop + RTS > 42 NTSC / 39 PAL CPU cycles)
        0x88, // DEY
        0xd0, 0xfd, // BNE -3
        0x60, // RTS
    ];
    rom[fixed + 0x0080..fixed + 0x0080 + write_sub.len()].copy_from_slice(write_sub);

    // $E100: IRQ handler increments $0010 and acknowledges VRC7 IRQ.
    let irq_handler: &[u8] = &[
        0xe6, 0x10, // INC $10
        0x8d, sel, 0xf0, // STA $F000+sel (ack & disable)
        0x40, // RTI
    ];
    rom[fixed + 0x0100..fixed + 0x0100 + irq_handler.len()].copy_from_slice(irq_handler);

    let vectors = HEADER + 4 * PRG_BANK - 6;
    rom[vectors..vectors + 6].copy_from_slice(&[0x2b, 0xe0, 0x00, 0xe0, 0x00, 0xe1]);
    rom
}

#[test]
fn mixer_routing_and_board_gate_govern_vrc7_pcm_output() {
    let rom_a = audio_irq_rom(2); // VRC7a (audible)
    let rom_b = audio_irq_rom(1); // VRC7b (silent PCB)
    let end = 48_000;

    // Stock NES-001 (StockNesNone) mutes expansion audio while VRC7 banking, WRAM, and IRQ run.
    let mut stock = System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), &rom_a, INSTANCE).unwrap();
    let mut pcm_stock = Pcm::default();
    run_audio(&mut stock, end, &mut pcm_stock);
    assert!(!pcm_stock.frames.is_empty());
    assert!(pcm_stock.frames.iter().all(|&frame| frame == [0, 0]));
    assert_eq!(stock.peek_cpu(0x0010), 1);
    assert_eq!(stock.peek_cpu(0x6123), 0x5a);

    // FamicomRf, Nes001ExpAudioMod, and AdapterPassthrough emit identical nonzero VRC7 PCM.
    let mut famicom = System::<Nes>::nes_power_on_ines(
        NesConfig::new(NesConsoleProfile::FamicomRf),
        &rom_a,
        INSTANCE,
    )
    .unwrap();
    let mut modded = System::<Nes>::nes_power_on_ines(
        NesConfig::ntsc().with_expansion_routing(ExpansionAudioRouting::Nes001ExpAudioMod),
        &rom_a,
        INSTANCE,
    )
    .unwrap();
    let mut adapter = System::<Nes>::nes_power_on_ines(
        NesConfig::ntsc().with_expansion_routing(ExpansionAudioRouting::AdapterPassthrough),
        &rom_a,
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
    assert_eq!(famicom.peek_cpu(0x0010), 1);
    assert_eq!(famicom.peek_cpu(0x6123), 0x5a);

    // Silent VRC7b board on FamicomRf instantiates no sibling OPLL and stays silent while IRQ runs.
    let mut silent_b = System::<Nes>::nes_power_on_ines(
        NesConfig::new(NesConsoleProfile::FamicomRf),
        &rom_b,
        INSTANCE,
    )
    .unwrap();
    assert!(silent_b.machine.sys.vrc7_audio.is_none());
    let mut pcm_b = Pcm::default();
    run_audio(&mut silent_b, end, &mut pcm_b);
    assert!(pcm_b.frames.iter().all(|&frame| frame == [0, 0]));
    assert_eq!(silent_b.peek_cpu(0x0010), 1);
    assert_eq!(silent_b.peek_cpu(0x6123), 0x5a);
}

#[test]
fn split_and_restored_vrc7_runs_match_audio_and_state_digests_ntsc_and_pal() {
    let rom = audio_irq_rom(2);
    let cases = [
        (
            NesConfig::new(NesConsoleProfile::FamicomRf),
            9_123u64,
            48_000u64,
        ),
        (
            NesConfig::pal().with_expansion_routing(ExpansionAudioRouting::AdapterPassthrough),
            12_345,
            60_000,
        ),
    ];

    for (config, split, end) in cases {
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
        let saved_cart = source.machine.sys.cart.save_state();
        let saved_vrc7 = source.machine.sys.vrc7_audio.as_ref().unwrap().save_state();

        let mut tools = source.nes_file_tools().unwrap();
        let mut portable = vec![0; tools.size_bound()];
        let len = source.nes_save_file(&mut portable, &mut tools).unwrap();

        let mut scratch = source.state_scratch();
        let mut positional = vec![0; source.nes_positional_len()];
        source.nes_encode(&mut positional, &mut scratch).unwrap();

        let mut slot = source.slot();
        source.save(&mut slot).unwrap();

        // 1. Portable File restore (including NVRC v1 + NESC v8).
        let mut from_file = System::<Nes>::nes_power_on_ines(config, &rom, INSTANCE).unwrap();
        from_file
            .nes_load_file(&portable[..len], &mut tools)
            .unwrap();
        assert_eq!(from_file.machine.sys.cart.save_state(), saved_cart);
        assert_eq!(
            from_file
                .machine
                .sys
                .vrc7_audio
                .as_ref()
                .unwrap()
                .save_state(),
            saved_vrc7
        );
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
        assert_eq!(from_pos.machine.sys.cart.save_state(), saved_cart);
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
        assert_eq!(source.machine.sys.cart.save_state(), saved_cart);
        let mut slot_pcm = prefix_pcm;
        run_audio(&mut source, end, &mut slot_pcm);
        assert_eq!(
            audio_digest(slot_pcm.first, &slot_pcm.frames),
            expected_audio
        );
        assert_eq!(state_digest(&mut source), expected_state);
    }
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

fn invalid_vrc7_cart_cases(
    valid_cart: &NesCartState,
    valid_sound_disable: bool,
) -> [NesCartState; 6] {
    let mut wrong_board = NesCartState::cold_nrom();
    wrong_board.kind = 1;
    let mut bad_prg = *valid_cart;
    bad_prg.vrc7.prg_banks[0] = 0x40;
    let mut bad_irq_ctrl = *valid_cart;
    bad_irq_ctrl.vrc7.irq_control = 8;
    let mut bad_prescaler = *valid_cart;
    bad_prescaler.vrc7.irq_prescaler = 342;
    let mut bad_pending = *valid_cart;
    bad_pending.vrc7.irq_control = 0;
    bad_pending.vrc7.irq_pending = true;
    let mut mismatched_mute = *valid_cart;
    mismatched_mute.vrc7.sound_disable = !valid_sound_disable;
    [
        wrong_board,
        bad_prg,
        bad_irq_ctrl,
        bad_prescaler,
        bad_pending,
        mismatched_mute,
    ]
}

fn invalid_vrc7_nvrc_cases(valid_nvrc: &Vrc7AudioState) -> [Vrc7AudioState; 6] {
    let mut bad_rem = *valid_nvrc;
    bad_rem.phase_rem = 1; // >= Q_step (1) on NTSC
    let mut bad_ratio = *valid_nvrc;
    bad_ratio.floor_tick += 1;
    let mut bad_busy_max = *valid_nvrc;
    bad_busy_max.write_busy_clocks = 88;
    let mut bad_busy_align = *valid_nvrc;
    bad_busy_align.write_busy_clocks = 5;
    let mut bad_stem = *valid_nvrc;
    bad_stem.held_stem = 24_577;
    let mut bad_muted_stem = *valid_nvrc;
    bad_muted_stem.sound_disable = true;
    bad_muted_stem.held_stem = 16;
    [
        bad_rem,
        bad_ratio,
        bad_busy_max,
        bad_busy_align,
        bad_stem,
        bad_muted_stem,
    ]
}

#[test]
fn invalid_vrc7_nesc_and_nvrc_scalars_are_rejected_atomically() {
    let rom = audio_irq_rom(2);
    let config = NesConfig::new(NesConsoleProfile::FamicomRf);
    let mut source = System::<Nes>::nes_power_on_ines(config, &rom, INSTANCE).unwrap();
    run_video(&mut source, 12_345);

    let mut tools = source.nes_file_tools().unwrap();
    let mut portable = vec![0; tools.size_bound()];
    let len = source.nes_save_file(&mut portable, &mut tools).unwrap();
    portable.truncate(len);

    let cart_frame = portable
        .windows(9)
        .position(|w| w == b"NESC\x03\x00\x00\x00\x01")
        .unwrap();
    let cart_start = cart_frame + 23;
    let cart_end = cart_start + NesCartState::FILE_LEN;

    let nvrc_frame = portable
        .windows(9)
        .position(|w| w == b"NVRC\x06\x00\x00\x00\x01")
        .unwrap();
    let nvrc_start = nvrc_frame + 23;
    let nvrc_end = nvrc_start + Vrc7AudioState::FILE_LEN;

    let mut positional = vec![0; source.nes_positional_len()];
    let mut scratch = source.state_scratch();
    source.nes_encode(&mut positional, &mut scratch).unwrap();
    let header = 4 + 2 + 4 + 4 + 8 + 16 + 1 + 8;
    let cart_pos_offset = header + NesScalars::CART_OFFSET;
    let nvrc_pos_offset =
        header + NesContinuation::WIRE_LEN - <Option<Vrc7AudioState> as Pod>::WIRE_LEN;

    let valid_cart = source.machine.sys.cart.save_state();
    let valid_nvrc = source.machine.sys.vrc7_audio.as_ref().unwrap().save_state();
    assert_eq!(valid_cart.kind, 10);

    let mut target = System::<Nes>::nes_power_on_ines(config, &rom, INSTANCE).unwrap();
    let before = state_digest(&mut target);

    // 1. Tamper NESC (Vrc7State) in both File and Positional.
    for bad in invalid_vrc7_cart_cases(&valid_cart, valid_nvrc.sound_disable) {
        let mut bad_file = portable.clone();
        let mut raw = Bytes(Vec::new());
        bad.put_file(&mut raw);
        bad_file[cart_start..cart_end].copy_from_slice(&raw.0);
        let checksum = xxh64(0, &bad_file[cart_frame..cart_end]);
        bad_file[cart_end..cart_end + 8].copy_from_slice(&checksum.to_be_bytes());
        assert_eq!(
            target.nes_load_file(&bad_file, &mut tools),
            Err(file::Error::Scalar(StateError::InvalidScalar))
        );

        let mut bad_pos = positional.clone();
        raw.0.clear();
        bad.put(&mut raw);
        bad_pos[cart_pos_offset..cart_pos_offset + NesCartState::WIRE_LEN].copy_from_slice(&raw.0);
        assert_eq!(
            target.nes_decode(&bad_pos, &mut scratch),
            Err(StateError::InvalidScalar)
        );
        assert_eq!(target.cut(), Time::nes(0));
        assert_eq!(state_digest(&mut target), before);
    }

    // 2. Tamper NVRC (Vrc7AudioState) in both File and Positional.
    for bad in invalid_vrc7_nvrc_cases(&valid_nvrc) {
        let mut bad_file = portable.clone();
        let mut raw = Bytes(Vec::new());
        bad.put_file(&mut raw);
        bad_file[nvrc_start..nvrc_end].copy_from_slice(&raw.0);
        let checksum = xxh64(0, &bad_file[nvrc_frame..nvrc_end]);
        bad_file[nvrc_end..nvrc_end + 8].copy_from_slice(&checksum.to_be_bytes());
        assert_eq!(
            target.nes_load_file(&bad_file, &mut tools),
            Err(file::Error::Scalar(StateError::InvalidScalar))
        );

        let mut bad_pos = positional.clone();
        raw.0.clear();
        Some(bad).put(&mut raw);
        bad_pos[nvrc_pos_offset..nvrc_pos_offset + <Option<Vrc7AudioState> as Pod>::WIRE_LEN]
            .copy_from_slice(&raw.0);
        assert_eq!(
            target.nes_decode(&bad_pos, &mut scratch),
            Err(StateError::InvalidScalar)
        );
        assert_eq!(target.cut(), Time::nes(0));
        assert_eq!(state_digest(&mut target), before);
    }

    // 3. Positional snapshot clearing Option<Vrc7AudioState> to None on an audible VRC7 board fails atomically.
    let mut bad_none = positional.clone();
    let mut raw = Bytes(Vec::new());
    None::<Vrc7AudioState>.put(&mut raw);
    bad_none[nvrc_pos_offset..nvrc_pos_offset + <Option<Vrc7AudioState> as Pod>::WIRE_LEN]
        .copy_from_slice(&raw.0);
    assert_eq!(
        target.nes_decode(&bad_none, &mut scratch),
        Err(StateError::InvalidScalar)
    );
    assert_eq!(target.cut(), Time::nes(0));
    assert_eq!(state_digest(&mut target), before);
}

#[test]
fn rejects_incompatible_vrc7_geometry_and_submappers() {
    // Unknown submapper 3 is explicitly refused.
    let bad_sub = image(3, 4, 8, 0, false);
    assert_eq!(
        loader::load(&bad_sub, &HardwareFields::default()),
        Err(LoadError::UnsupportedSubmapper {
            mapper: 85,
            submapper: 3,
        })
    );

    let rom = image(2, 4, 8, 0, false);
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
                mirroring: Some(Nametables::Fixed(Mirroring::FourScreen)),
                ..HardwareFields::default()
            },
            GeometryError::Mirroring(Nametables::Fixed(Mirroring::FourScreen)),
        ),
    ] {
        assert_eq!(loader::load(&rom, &fields), Err(LoadError::Geometry(error)));
    }
}
