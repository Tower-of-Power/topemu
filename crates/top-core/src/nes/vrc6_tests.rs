// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_bus::av::{AudioSink, PcmBatch, audio_digest};
use top_cart::nes::{
    board::AudioStrobe,
    container::{Console, HardwareFields, Nametables},
    loader::{self, GeometryError, Load, LoadError},
};
use top_state::{Pod, Put, StateError, StateHash, file, xxh64};
use top_time::NesTimebase;

use super::prelude::*;
use super::{
    CpuReadResult, ExpansionAudioRouting, Mirroring, Nes, NesBoardTrait, NesCartState, NesConfig,
    NesConsoleProfile, VRC6_STEP_Q15, Vrc6Board, state::NesScalars,
};
use crate::{Play, RunOutcome, System, Time};

const M2: u64 = NesTimebase::NTSC_CPU_TICKS;
const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const HEADER: usize = 16;
const PRG_16K: usize = 0x4000;
const PRG_8K: usize = 0x2000;
const CHR_1K: usize = 0x0400;
const CIRAM: [u8; 2048] = [0; 2048];

fn image(mapper: u8, prg_16k_units: u8, chr_8k_units: u8) -> Vec<u8> {
    let prg_len = usize::from(prg_16k_units) * PRG_16K;
    let chr_start = HEADER + prg_len;
    let mut rom = vec![0; chr_start + usize::from(chr_8k_units) * 8 * CHR_1K];
    rom[..4].copy_from_slice(b"NES\x1a");
    rom[4] = prg_16k_units;
    rom[5] = chr_8k_units;
    rom[6] = mapper << 4;
    rom[7] = (mapper & 0xf0) | 8;
    rom[11] = if chr_8k_units == 0 { 7 } else { 0 };
    for (bank, bytes) in rom[HEADER..chr_start].chunks_exact_mut(PRG_8K).enumerate() {
        bytes.fill(u8::try_from(bank).unwrap());
    }
    for (bank, bytes) in rom[chr_start..].chunks_exact_mut(CHR_1K).enumerate() {
        bytes.fill(u8::try_from(bank).unwrap());
    }
    rom
}

fn board(rom: &[u8]) -> Vrc6Board {
    let Load::Cartridge(cart) = loader::load(rom, &HardwareFields::default()).unwrap() else {
        panic!("fixture must resolve as a cartridge");
    };
    cart.to_vrc6().unwrap()
}

fn prg(cart: &Vrc6Board, addr: u16) -> u8 {
    cart.peek_cpu(addr, 0).resolve(0)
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

fn run_audio(sys: &mut System<Nes>, edge: u64, output: &mut Pcm) {
    let target = Time::nes(edge);
    assert_eq!(
        sys.nes_run_until_audio(&mut Play, target, output),
        RunOutcome::Reached(target)
    );
}

fn run_video(sys: &mut System<Nes>, edge: u64) {
    let target = Time::nes(edge);
    assert_eq!(
        sys.nes_run_until_video(&mut Play, target, &mut ()),
        RunOutcome::Reached(target)
    );
}

#[test]
fn vrc6a_and_vrc6b_swap_a0_a1_and_mirror_f003_across_all_registers() {
    for (mapper, swap) in [(24u8, false), (26u8, true)] {
        let addr_for = |canonical: u16, mirror_bits: u16| -> u16 {
            let low = if swap {
                ((canonical & 1) << 1) | ((canonical & 2) >> 1)
            } else {
                canonical & 3
            };
            (canonical & 0xf000) | (mirror_bits & 0x0ffc) | low
        };
        let mut cart = board(&image(mapper, 16, 32));
        // PRG registers ($8000 16 KiB, $C000 8 KiB) accept any low two bits.
        cart.write_cpu(addr_for(0x8003, 0x0350), 0xf5, 0);
        cart.write_cpu(addr_for(0xc002, 0x07c0), 0xed, 0);
        assert_eq!(prg(&cart, 0x8000), 10); // 16 KiB bank 5 -> 8 KiB banks 10 & 11
        assert_eq!(prg(&cart, 0xa000), 11);
        assert_eq!(prg(&cart, 0xc000), 13);
        assert_eq!(prg(&cart, 0xe000), 31); // Fixed last 8 KiB bank
        assert_eq!(cart.prg_rom_len(), 16 * PRG_16K);
        assert_eq!(cart.prg_rom_offset(0x6000), None);
        assert_eq!(cart.prg_rom_offset(0x8123), Some(5 * PRG_16K + 0x0123));
        assert_eq!(cart.prg_rom_offset(0xc456), Some(13 * PRG_8K + 0x0456));
        assert_eq!(cart.prg_rom_offset(0xe789), Some(31 * PRG_8K + 0x0789));
        assert_eq!(cart.prg_rom_byte(5 * PRG_16K + 0x0123), Some(10));

        // CHR registers R0..R7 ($D000..$D003, $E000..$E003).
        for idx in 0..8u16 {
            let canonical = if idx < 4 {
                0xd000 | idx
            } else {
                0xe000 | (idx - 4)
            };
            let bank = u8::try_from(20 + idx * 3).unwrap();
            cart.write_cpu(addr_for(canonical, 0x04a0), bank, 0);
        }
        for idx in 0..8u16 {
            let expected = u8::try_from(20 + idx * 3).unwrap();
            assert_eq!(cart.peek_ppu(idx * 0x400, &CIRAM), expected, "m{mapper}");
        }

        // Audio registers ($9001/$9002 swap on VRC6b) emit canonical strobe addresses.
        assert_eq!(
            cart.write_cpu(addr_for(0x9000, 0x0100), 0x8a, 0),
            Some(AudioStrobe::WriteReg {
                addr: 0x9000,
                value: 0x8a
            })
        );
        assert_eq!(
            cart.write_cpu(addr_for(0x9001, 0x0200), 0x34, 0),
            Some(AudioStrobe::WriteReg {
                addr: 0x9001,
                value: 0x34
            })
        );
        assert_eq!(
            cart.write_cpu(addr_for(0x9002, 0x0300), 0x82, 0),
            Some(AudioStrobe::WriteReg {
                addr: 0x9002,
                value: 0x82
            })
        );
        assert_eq!(cart.save_state().pulses[0].period, 0x0234);
        assert!(cart.save_state().pulses[0].enabled);
        assert_eq!(cart.audio_sample(), Some(10 * VRC6_STEP_Q15));

        // IRQ registers ($F001/$F002 swap on VRC6b).
        cart.write_cpu(addr_for(0xf000, 0x0500), 0xff, 0);
        cart.write_cpu(addr_for(0xf001, 0x0600), 0x06, 0); // cycle mode + enable
        cart.tick_m2(1);
        assert!(cart.irq_asserted());
        cart.write_cpu(addr_for(0xf002, 0x0700), 0x00, 1); // ack
        assert!(!cart.irq_asserted());
    }
}

#[test]
fn wram_enable_trainer_battery_and_m2_reset() {
    let mut rom = image(26, 4, 2);
    rom[6] |= 6; // Trainer + battery
    rom[10] = 0x70; // 8 KiB NVRAM
    drop(rom.splice(HEADER..HEADER, [0x5c; 512]));
    let mut cart = board(&rom);

    // Cold boot leaves $B003.7 clear -> WRAM reads open bus and ignores writes.
    assert_eq!(cart.peek_cpu(0x7000, 0xab), CpuReadResult::OpenBus);
    cart.write_cpu(0x7000, 0xee, 0);
    assert!(!cart.nvram_dirty());

    // Enable WRAM via $B003.7 while keeping vertical mirroring ($20 | $80 = $A0).
    cart.write_cpu(0xb003, 0xa0, 0);
    assert_eq!(prg(&cart, 0x7000), 0x5c);
    assert_eq!(prg(&cart, 0x71ff), 0x5c);
    assert_eq!(prg(&cart, 0x7200), 0x00);
    cart.write_cpu(0x7000, 0x91, 0);
    assert!(cart.nvram_dirty());
    assert_eq!(prg(&cart, 0x7000), 0x91);
    cart.clear_nvram_dirty();
    assert!(!cart.nvram_dirty());

    let before = cart.save_state();
    cart.reset_m2_only();
    assert_eq!(cart.save_state(), before);
    assert_eq!(prg(&cart, 0x7000), 0x91);
}

#[test]
fn chr_pattern_modes_and_pair_low_bit_policy() {
    let mut cart = board(&image(24, 4, 8));
    // Odd and even registers to verify pair duplication vs even/odd forcing.
    let banks = [3u8, 6, 9, 12, 15, 18, 21, 24];
    for (idx, &bank) in banks.iter().enumerate() {
        let reg = if idx < 4 {
            0xd000 | u16::try_from(idx).unwrap()
        } else {
            0xe000 | u16::try_from(idx - 4).unwrap()
        };
        cart.write_cpu(reg, bank, 0);
    }
    let slots = |c: &Vrc6Board| -> [u8; 8] {
        core::array::from_fn(|i| c.peek_ppu(u16::try_from(i).unwrap() * 0x400, &CIRAM))
    };

    // Mode 0: R0..R7 directly regardless of bit 5.
    cart.write_cpu(0xb003, 0x00, 0);
    assert_eq!(slots(&cart), banks);
    cart.write_cpu(0xb003, 0x20, 0);
    assert_eq!(slots(&cart), banks);

    // Mode 1, bit 5 clear: duplicate R0..R3.
    cart.write_cpu(0xb003, 0x01, 0);
    assert_eq!(slots(&cart), [3, 3, 6, 6, 9, 9, 12, 12]);
    // Mode 1, bit 5 set: force even/odd on R0..R3.
    cart.write_cpu(0xb003, 0x21, 0);
    assert_eq!(slots(&cart), [2, 3, 6, 7, 8, 9, 12, 13]);

    // Modes 2 & 3, bit 5 clear: R0..R3 + duplicate R4, R5.
    for mode in [0x02u8, 0x03] {
        cart.write_cpu(0xb003, mode, 0);
        assert_eq!(slots(&cart), [3, 6, 9, 12, 15, 15, 18, 18]);
    }
    // Modes 2 & 3, bit 5 set: R0..R3 + even/odd R4, R5.
    for mode in [0x22u8, 0x23] {
        cart.write_cpu(0xb003, mode, 0);
        assert_eq!(slots(&cart), [3, 6, 9, 12, 14, 15, 18, 19]);
    }
}

// Every row of S-NES-EXP §1.2 table (R4=11, R5=14, R6=17 -> even 16/odd 17, R7=20 -> even 20/odd 21).
type NametableCase = (u8, [u8; 4], [u8; 4], Option<Mirroring>);
const NAMETABLE_CASES: [NametableCase; 17] = [
    (
        0x20,
        [16, 17, 20, 21],
        [0xa0, 0xb1, 0xa0, 0xb1],
        Some(Mirroring::Vertical),
    ),
    (
        0x27,
        [16, 17, 20, 21],
        [0xa0, 0xb1, 0xa0, 0xb1],
        Some(Mirroring::Vertical),
    ),
    (
        0x23,
        [16, 20, 17, 21],
        [0xa0, 0xa0, 0xb1, 0xb1],
        Some(Mirroring::Horizontal),
    ),
    (
        0x24,
        [16, 20, 17, 21],
        [0xa0, 0xa0, 0xb1, 0xb1],
        Some(Mirroring::Horizontal),
    ),
    (
        0x28,
        [16, 16, 20, 20],
        [0xa0, 0xa0, 0xa0, 0xa0],
        Some(Mirroring::OneScreenLow),
    ),
    (
        0x2f,
        [16, 16, 20, 20],
        [0xa0, 0xa0, 0xa0, 0xa0],
        Some(Mirroring::OneScreenLow),
    ),
    (
        0x2b,
        [17, 21, 17, 21],
        [0xb1, 0xb1, 0xb1, 0xb1],
        Some(Mirroring::OneScreenHigh),
    ),
    (
        0x2c,
        [17, 21, 17, 21],
        [0xb1, 0xb1, 0xb1, 0xb1],
        Some(Mirroring::OneScreenHigh),
    ),
    // Fallback: & 7 in {0, 6, 7} -> [R6, R6, R7, R7] = [17, 17, 20, 20], bit 0 -> [B, B, A, A].
    (0x00, [17, 17, 20, 20], [0xb1, 0xb1, 0xa0, 0xa0], None),
    (0x06, [17, 17, 20, 20], [0xb1, 0xb1, 0xa0, 0xa0], None),
    (0x07, [17, 17, 20, 20], [0xb1, 0xb1, 0xa0, 0xa0], None),
    // Fallback: & 7 in {1, 5} -> [R4, R5, R6, R7] = [11, 14, 17, 20], bit 0 -> [B, A, B, A].
    (0x01, [11, 14, 17, 20], [0xb1, 0xa0, 0xb1, 0xa0], None),
    (0x25, [11, 14, 17, 20], [0xb1, 0xa0, 0xb1, 0xa0], None),
    // Fallback: & 7 in {2, 3, 4} -> [R6, R7, R6, R7] = [17, 20, 17, 20], bit 0 -> [B, A, B, A].
    (0x02, [17, 20, 17, 20], [0xb1, 0xa0, 0xb1, 0xa0], None),
    (0x03, [17, 20, 17, 20], [0xb1, 0xa0, 0xb1, 0xa0], None),
    (0x04, [17, 20, 17, 20], [0xb1, 0xa0, 0xb1, 0xa0], None),
    (0x22, [17, 20, 17, 20], [0xb1, 0xa0, 0xb1, 0xa0], None),
];

#[test]
fn nametable_modes_cover_all_b003_rows_for_ciram_and_chr() {
    let mut cart = board(&image(24, 4, 8));
    // Set R4=11 (odd), R5=14 (even), R6=17 (odd), R7=20 (even).
    for (reg, val) in [(0xe000, 11), (0xe001, 14), (0xe002, 17), (0xe003, 20)] {
        cart.write_cpu(reg, val, 0);
    }
    let mut ciram = CIRAM;
    ciram[0] = 0xa0;
    ciram[0x400] = 0xb1;
    let nt_reads = |c: &Vrc6Board, ram: &[u8; 2048]| -> [u8; 4] {
        [0x2000, 0x2400, 0x2800, 0x2c00].map(|a| c.peek_ppu(a, ram))
    };
    let nt_aliases = |c: &Vrc6Board, ram: &[u8; 2048]| -> [u8; 4] {
        [0x3000, 0x3400, 0x3800, 0x3c00].map(|a| c.peek_ppu(a, ram))
    };

    for (base_mode, expected_chr, expected_ciram, expected_mirror) in NAMETABLE_CASES {
        // Bit 4 clear -> CIRAM nametables.
        cart.write_cpu(0xb003, base_mode, 0);
        assert_eq!(
            nt_reads(&cart, &ciram),
            expected_ciram,
            "ciram {base_mode:#04x}"
        );
        assert_eq!(
            nt_aliases(&cart, &ciram),
            expected_ciram,
            "alias {base_mode:#04x}"
        );
        if let Some(mirror) = expected_mirror {
            assert_eq!(cart.mirroring(), mirror, "mirror {base_mode:#04x}");
        }

        // Bit 4 set -> CHR-ROM nametables; writes to CHR-ROM nametables never touch CIRAM.
        cart.write_cpu(0xb003, base_mode | 0x10, 0);
        assert_eq!(
            nt_reads(&cart, &ciram),
            expected_chr,
            "chr {base_mode:#04x}"
        );
        assert_eq!(
            nt_aliases(&cart, &ciram),
            expected_chr,
            "chr alias {base_mode:#04x}"
        );
        cart.write_ppu(0x2000, 0xff, &mut ciram, 0);
        assert_eq!(ciram[0], 0xa0);
        assert_eq!(ciram[0x400], 0xb1);
    }

    // CHR-RAM nametables accept PPU writes when $B003.4 is set.
    let mut ram_cart = board(&image(24, 4, 0));
    ram_cart.write_cpu(0xe002, 2, 0); // R6 = 2
    ram_cart.write_cpu(0xb003, 0x30, 0); // CHR nametables + vertical
    ram_cart.write_ppu(0x2005, 0x77, &mut ciram, 0);
    assert_eq!(ram_cart.peek_ppu(0x2005, &ciram), 0x77);
    assert_eq!(ciram[5], 0);
}

fn arm_irq(cart: &mut impl NesBoardTrait, reload: u8, control: u8) {
    cart.write_cpu(0xf000, reload, 0);
    cart.write_cpu(0xf001, control, 0);
}

#[test]
fn irq_scanline_cadence_cycle_mode_and_ack_witnesses() {
    let mut cart = board(&image(24, 4, 1));
    arm_irq(&mut cart, 0xff, 3); // scanline mode, E=1, A=1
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
        if let Some(remainder) = expected {
            assert_eq!(cart.save_state().irq_prescaler, remainder);
            assert_eq!(cart.save_state().irq_counter, 0xff);
            cart.write_cpu(0xf002, 0, m2);
            assert!(!cart.irq_asserted());
            assert_eq!(cart.save_state().irq_prescaler, remainder);
        }
    }

    // Cycle mode, control reload, and ack copying A -> E without reload.
    arm_irq(&mut cart, 0xfe, 7);
    cart.tick_m2(1);
    assert!(!cart.irq_asserted());
    assert_eq!(cart.save_state().irq_counter, 0xff);
    cart.tick_m2(2);
    assert!(cart.irq_asserted());
    assert_eq!(cart.save_state().irq_counter, 0xfe);
    cart.write_cpu(0xf001, 5, 2); // M=1, E=0, A=1
    assert!(!cart.irq_asserted());
    cart.tick_m2(3);
    assert_eq!(cart.save_state().irq_counter, 0xfe);
    cart.write_cpu(0xf000, 0xf0, 3);
    cart.write_cpu(0xf002, 0, 3); // ack copies A=1 -> E=1 without reloading $F0
    cart.tick_m2(4);
    assert_eq!(cart.save_state().irq_counter, 0xff);
    cart.tick_m2(5);
    assert!(cart.irq_asserted());
    assert_eq!(cart.save_state().irq_counter, 0xf0);

    // t-1 / t / t+1 ack witness across scanline and cycle modes.
    for (control, t) in [(2u8, 114u64), (6, 1)] {
        for (register, value) in [(0xf001, control & !2), (0xf002, 0)] {
            for ack_at in [t - 1, t, t + 1] {
                let mut witness = board(&image(24, 4, 1));
                arm_irq(&mut witness, 0xff, control);
                for m2 in 0..=t + 1 {
                    if m2 != 0 {
                        witness.tick_m2(m2);
                    }
                    if m2 == t {
                        assert_eq!(witness.irq_asserted(), ack_at >= t);
                    }
                    if m2 == ack_at {
                        witness.write_cpu(register, value, m2);
                        assert!(!witness.irq_asserted());
                    }
                    if m2 == t {
                        assert_eq!(witness.irq_asserted(), ack_at > t);
                    }
                }
            }
        }
    }
}

#[test]
fn vrc6_pulse_duty_ignore_duty_and_disable_timer_retention() {
    let mut cart = board(&image(24, 4, 1));
    for duty in 0..=7u8 {
        cart.write_cpu(0x9000, (duty << 4) | 0x09, 0);
        cart.write_cpu(0x9001, 0x00, 0); // period 0 -> divider 1 M2
        cart.write_cpu(0x9002, 0x80, 0); // enable, phase starts at 0
        let mut high = 0u8;
        for step in 0..16u64 {
            let out = cart.save_state().pulses[0].output();
            if step <= u64::from(duty) {
                assert_eq!(out, 9, "duty {duty} step {step}");
                high += 1;
            } else {
                assert_eq!(out, 0, "duty {duty} step {step}");
            }
            cart.tick_m2(step + 1);
        }
        assert_eq!(high, duty + 1);
        assert_eq!(cart.save_state().pulses[0].phase, 0);
    }

    // Ignore-duty bit (D7) holds volume across all 16 phases.
    cart.write_cpu(0xa000, 0x8d, 0); // pulse 2 ignore duty, volume 13
    cart.write_cpu(0xa001, 0x00, 0);
    cart.write_cpu(0xa002, 0x80, 0);
    for m2 in 1..=16u64 {
        assert_eq!(cart.save_state().pulses[1].output(), 13);
        cart.tick_m2(m2);
    }

    // Disabling resets phase to 0 while retaining the pending divider timer.
    let mut retain = board(&image(24, 4, 1));
    retain.write_cpu(0x9000, 0x0f, 0); // duty 0, volume 15
    retain.write_cpu(0x9001, 0x05, 0); // period 5 -> reload 6
    retain.write_cpu(0x9002, 0x80, 0);
    retain.tick_m2(1); // timer 1 -> reloads 6, phase 0 -> 1
    assert_eq!(retain.save_state().pulses[0].timer, 6);
    assert_eq!(retain.save_state().pulses[0].phase, 1);
    retain.tick_m2(2); // timer 6 -> 5
    retain.tick_m2(3); // timer 5 -> 4
    assert_eq!(retain.save_state().pulses[0].timer, 4);
    retain.write_cpu(0x9002, 0x00, 3); // disable
    assert_eq!(retain.save_state().pulses[0].phase, 0);
    assert_eq!(retain.save_state().pulses[0].timer, 4);
    retain.tick_m2(4); // disabled channel does not tick timer
    assert_eq!(retain.save_state().pulses[0].timer, 4);
    assert_eq!(retain.save_state().pulses[0].output(), 0);
}

#[test]
fn vrc6_sawtooth_14_step_wrapping_accumulator_and_peak_dac() {
    let mut cart = board(&image(24, 4, 1));
    // Rate 48: adds on steps 2, 4, 6, 8, 10, 12 -> 48, 96, 144, 192, 240, 32 (wraps 288 % 256).
    cart.write_cpu(0xb000, 0x30, 0);
    cart.write_cpu(0xb001, 0x00, 0); // period 0 -> divider 1 M2
    cart.write_cpu(0xb002, 0x80, 0); // enable
    let expected_acc: [u8; 15] = [
        0, 0, 48, 48, 96, 96, 144, 144, 192, 192, 240, 240, 32, 32, 0,
    ];
    for (step, &acc) in expected_acc.iter().enumerate() {
        assert_eq!(cart.save_state().saw.accumulator, acc, "step {step}");
        assert_eq!(cart.save_state().saw.output(), acc >> 3, "step {step}");
        cart.tick_m2(u64::try_from(step + 1).unwrap());
    }

    // Disabling clears step and accumulator while keeping the pending timer.
    cart.write_cpu(0xb001, 0x07, 15);
    cart.tick_m2(16); // reloads timer = 8, step = 2
    cart.tick_m2(17); // timer = 7
    cart.write_cpu(0xb002, 0x00, 17);
    assert_eq!(cart.save_state().saw.step, 0);
    assert_eq!(cart.save_state().saw.accumulator, 0);
    assert_eq!(cart.save_state().saw.timer, 7);

    // Peak linear code: pulse 1 (15) + pulse 2 (15) + saw (31) = 61 -> 61 * VRC6_STEP_Q15.
    let mut peak = board(&image(24, 4, 1));
    peak.write_cpu(0x9000, 0x8f, 0);
    peak.write_cpu(0x9002, 0x80, 0);
    peak.write_cpu(0xa000, 0x8f, 0);
    peak.write_cpu(0xa002, 0x80, 0);
    peak.write_cpu(0xb000, 0x2a, 0); // 6 * 42 = 252 -> 252 >> 3 = 31
    peak.write_cpu(0xb001, 0x00, 0);
    peak.write_cpu(0xb002, 0x80, 0);
    for m2 in 1..=12u64 {
        peak.tick_m2(m2);
    }
    assert_eq!(peak.save_state().audio_code(), 61);
    assert_eq!(peak.audio_sample(), Some(61 * VRC6_STEP_Q15));
    assert_eq!(
        peak.audio_strobe(),
        Some(AudioStrobe::TickM2 { m2_cycle: 12 })
    );
}

#[test]
fn audio_scaling_9003_halt_shift4_and_shift8_priority() {
    let mut cart = board(&image(24, 4, 1));
    // Period $0320 (800): >>0 + 1 = 801, >>4 + 1 = 51, >>8 + 1 = 4.
    cart.write_cpu(0x9000, 0x0b, 0); // duty 0, vol 11
    cart.write_cpu(0x9001, 0x20, 0);
    cart.write_cpu(0x9002, 0x83, 0);

    // Shift 4 ($9003 = $02): reloads (0x0320 >> 4) + 1 = 51.
    cart.write_cpu(0x9003, 0x02, 0);
    cart.tick_m2(1);
    assert_eq!(cart.save_state().pulses[0].timer, 51);
    assert_eq!(cart.save_state().pulses[0].phase, 1);

    // Shift 8 wins over shift 4 ($9003 = $06): reloads (0x0320 >> 8) + 1 = 4.
    cart.write_cpu(0x9003, 0x06, 1);
    for m2 in 2..=52u64 {
        cart.tick_m2(m2);
    }
    assert_eq!(cart.save_state().pulses[0].timer, 4);
    assert_eq!(cart.save_state().pulses[0].phase, 2);

    // Halt ($9003.0 = 1) freezes timer/phase while DAC stays driven and writes update DAC.
    cart.write_cpu(0x9000, 0x8c, 52); // ignore duty, volume 12
    assert_eq!(cart.audio_sample(), Some(12 * VRC6_STEP_Q15));
    cart.write_cpu(0x9003, 0x01, 52);
    let frozen = cart.save_state();
    for m2 in 53..=70u64 {
        cart.tick_m2(m2);
    }
    assert_eq!(cart.save_state(), frozen);
    assert_eq!(cart.audio_sample(), Some(12 * VRC6_STEP_Q15));
    // Register write while halted still updates held DAC immediately.
    cart.write_cpu(0x9000, 0x85, 70);
    assert_eq!(cart.audio_sample(), Some(5 * VRC6_STEP_Q15));
}

fn audio_program_rom(mapper: u8) -> Vec<u8> {
    let mut rom = image(mapper, 4, 1);
    rom[6] |= 2;
    rom[10] = 0x70; // 8 KiB battery RAM
    let swap = mapper == 26;
    let reg = |canonical: u16| -> [u8; 2] {
        let addr = if swap {
            (canonical & 0xf000) | ((canonical & 1) << 1) | ((canonical & 2) >> 1)
        } else {
            canonical
        };
        addr.to_le_bytes()
    };
    let [p1_0_lo, p1_0_hi] = reg(0x9000);
    let [p1_1_lo, p1_1_hi] = reg(0x9001);
    let [p1_2_lo, p1_2_hi] = reg(0x9002);
    let [sw_0_lo, sw_0_hi] = reg(0xb000);
    let [sw_1_lo, sw_1_hi] = reg(0xb001);
    let [sw_2_lo, sw_2_hi] = reg(0xb002);
    let [mode_lo, mode_hi] = reg(0xb003);
    let [irq_0_lo, irq_0_hi] = reg(0xf000);
    let [irq_1_lo, irq_1_hi] = reg(0xf001);
    let [irq_2_lo, irq_2_hi] = reg(0xf002);

    // Enable WRAM, configure Pulse 1 (50% duty, vol 12, period 40) + Saw (rate 20, period 30),
    // arm scanline IRQ, then spin.
    let code = [
        0x58, // CLI
        0xa9, 0xa0, 0x8d, mode_lo, mode_hi, // $B003 = $A0 (WRAM on, vertical)
        0xa9, 0x7c, 0x8d, p1_0_lo, p1_0_hi, // Pulse 1 duty 7, vol 12
        0xa9, 0x28, 0x8d, p1_1_lo, p1_1_hi, // Pulse 1 period low = 40
        0xa9, 0x80, 0x8d, p1_2_lo, p1_2_hi, // Pulse 1 enable
        0xa9, 0x14, 0x8d, sw_0_lo, sw_0_hi, // Saw rate = 20
        0xa9, 0x1e, 0x8d, sw_1_lo, sw_1_hi, // Saw period low = 30
        0xa9, 0x80, 0x8d, sw_2_lo, sw_2_hi, // Saw enable
        0xa9, 0xfe, 0x8d, irq_0_lo, irq_0_hi, // IRQ reload = $FE
        0xa9, 0x03, 0x8d, irq_1_lo, irq_1_hi, // IRQ scanline enable + after-ack
        0x4c, 0x2e, 0xe0, // JMP $E02E (spin)
    ];
    let irq_handler = [
        0xe6, 0x10, // INC $10
        0x8d, irq_2_lo, irq_2_hi, // Ack IRQ
        0x40,     // RTI
    ];
    let fixed = HEADER + 7 * PRG_8K;
    rom[fixed..fixed + code.len()].copy_from_slice(&code);
    rom[fixed + 0x50..fixed + 0x50 + irq_handler.len()].copy_from_slice(&irq_handler);
    let vectors = HEADER + 8 * PRG_8K - 6;
    rom[vectors..vectors + 6].copy_from_slice(&[0x2e, 0xe0, 0x00, 0xe0, 0x50, 0xe0]);
    rom
}

#[test]
fn vrc6_expansion_routing_gates_mixed_pcm_and_irq_fires_on_both_variants() {
    for mapper in [24u8, 26] {
        let rom = audio_program_rom(mapper);
        let stock_cfg = NesConfig::ntsc(); // StockNesNone
        let famicom_cfg = NesConfig::new(NesConsoleProfile::FamicomRf); // StockFamicomLoop
        let mod_cfg = stock_cfg.with_expansion_routing(ExpansionAudioRouting::Nes001ExpAudioMod);
        let adapter_cfg =
            stock_cfg.with_expansion_routing(ExpansionAudioRouting::AdapterPassthrough);

        let mut stock = System::<Nes>::nes_power_on_ines(stock_cfg, &rom, INSTANCE).unwrap();
        let mut famicom = System::<Nes>::nes_power_on_ines(famicom_cfg, &rom, INSTANCE).unwrap();
        let mut modded = System::<Nes>::nes_power_on_ines(mod_cfg, &rom, INSTANCE).unwrap();
        let mut adapter = System::<Nes>::nes_power_on_ines(adapter_cfg, &rom, INSTANCE).unwrap();

        let end = 600 * M2;
        let mut pcm_stock = Pcm::default();
        let mut pcm_famicom = Pcm::default();
        let mut pcm_mod = Pcm::default();
        let mut pcm_adapter = Pcm::default();
        run_audio(&mut stock, end, &mut pcm_stock);
        run_audio(&mut famicom, end, &mut pcm_famicom);
        run_audio(&mut modded, end, &mut pcm_mod);
        run_audio(&mut adapter, end, &mut pcm_adapter);

        // IRQ ran independently of audio routing on every profile.
        assert!(stock.peek_cpu(0x10) >= 2, "m{mapper} stock irq");
        assert_eq!(famicom.peek_cpu(0x10), stock.peek_cpu(0x10));

        // Stock NES mutes VRC6 expansion audio; Famicom, mod, and adapter mix it identically.
        assert!(!pcm_stock.frames.is_empty());
        assert!(pcm_stock.frames.iter().all(|&frame| frame == [0, 0]));
        assert!(pcm_famicom.frames.iter().any(|&frame| frame[0] != 0));
        assert_eq!(pcm_mod.frames, pcm_famicom.frames);
        assert_eq!(pcm_adapter.frames, pcm_famicom.frames);
        assert_ne!(
            audio_digest(pcm_famicom.first, &pcm_famicom.frames),
            audio_digest(pcm_stock.first, &pcm_stock.frames),
        );
    }
}

fn assert_restored_audio_and_state(
    machine: &mut System<Nes>,
    prefix: &mut Pcm,
    end: u64,
    expected_pcm: &Pcm,
    expected_hash: StateHash,
) {
    run_audio(machine, end, prefix);
    assert_eq!(prefix.frames, expected_pcm.frames);
    assert_eq!(
        audio_digest(prefix.first, &prefix.frames),
        audio_digest(expected_pcm.first, &expected_pcm.frames),
    );
    let (mut scratch, mut cache) = machine.hash_tools();
    assert_eq!(
        machine.state_hash(&mut scratch, &mut cache).unwrap(),
        expected_hash
    );
}

#[test]
fn split_and_restored_vrc6_runs_produce_equal_audio_and_machine_digests() {
    let rom = audio_program_rom(26);
    let cfg = NesConfig::new(NesConsoleProfile::FamicomRf);
    let end = 700 * M2;

    let mut uninterrupted = System::<Nes>::nes_power_on_ines(cfg, &rom, INSTANCE).unwrap();
    let mut whole_pcm = Pcm::default();
    run_audio(&mut uninterrupted, end, &mut whole_pcm);
    assert!(whole_pcm.frames.iter().any(|&frame| frame[0] != 0));
    let (mut hash_scratch, mut cache) = uninterrupted.hash_tools();
    let expected_hash = uninterrupted
        .state_hash(&mut hash_scratch, &mut cache)
        .unwrap();

    for edge in [120 * M2 + 9, 250 * M2 + 13, 381 * M2 + 1] {
        let mut source = System::<Nes>::nes_power_on_ines(cfg, &rom, INSTANCE).unwrap();
        let mut prefix = Pcm::default();
        run_audio(&mut source, edge, &mut prefix);
        let saved_cart = source.machine().cart.save_state();

        // Portable File round-trip.
        let mut tools = source.nes_file_tools().unwrap();
        let mut portable = vec![0; tools.size_bound()];
        let len = source.nes_save_file(&mut portable, &mut tools).unwrap();
        let mut from_file = System::<Nes>::nes_power_on_ines(cfg, &rom, INSTANCE).unwrap();
        from_file
            .nes_load_file(&portable[..len], &mut tools)
            .unwrap();
        assert_eq!(from_file.machine().cart.save_state(), saved_cart);
        assert_restored_audio_and_state(
            &mut from_file,
            &mut Pcm {
                first: prefix.first,
                frames: prefix.frames.clone(),
            },
            end,
            &whole_pcm,
            expected_hash,
        );

        // Positional round-trip.
        let mut scratch = source.state_scratch();
        let mut positional = vec![0; source.nes_positional_len()];
        source.nes_encode(&mut positional, &mut scratch).unwrap();
        let mut from_pos = System::<Nes>::nes_power_on_ines(cfg, &rom, INSTANCE).unwrap();
        from_pos.nes_decode(&positional, &mut scratch).unwrap();
        assert_eq!(from_pos.machine().cart.save_state(), saved_cart);
        assert_restored_audio_and_state(
            &mut from_pos,
            &mut Pcm {
                first: prefix.first,
                frames: prefix.frames.clone(),
            },
            end,
            &whole_pcm,
            expected_hash,
        );

        // Slot round-trip.
        let mut slot = source.slot();
        source.save(&mut slot).unwrap();
        run_video(&mut source, edge + 80 * M2);
        source.load(&mut slot).unwrap();
        assert_eq!(source.machine().cart.save_state(), saved_cart);
        assert_restored_audio_and_state(&mut source, &mut prefix, end, &whole_pcm, expected_hash);
    }
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

fn invalid_vrc6_states(valid: &NesCartState) -> [NesCartState; 8] {
    let mut wrong_board = NesCartState::cold_nrom();
    wrong_board.kind = 7;
    let mut bad_ppu_mode = *valid;
    bad_ppu_mode.vrc6.ppu_mode |= 0x40;
    let mut bad_prescaler = *valid;
    bad_prescaler.vrc6.irq_prescaler = 342;
    let mut bad_scaling = *valid;
    bad_scaling.vrc6.audio_scaling = 8;
    let mut zero_pulse_timer = *valid;
    zero_pulse_timer.vrc6.pulses[0].timer = 0;
    let mut disabled_pulse_phase = *valid;
    disabled_pulse_phase.vrc6.pulses[1].enabled = false;
    disabled_pulse_phase.vrc6.pulses[1].phase = 3;
    let mut bad_saw_step = *valid;
    bad_saw_step.vrc6.saw.step = 14;
    let mut disabled_saw_acc = *valid;
    disabled_saw_acc.vrc6.saw.enabled = false;
    disabled_saw_acc.vrc6.saw.step = 0;
    disabled_saw_acc.vrc6.saw.accumulator = 8;
    [
        wrong_board,
        bad_ppu_mode,
        bad_prescaler,
        bad_scaling,
        zero_pulse_timer,
        disabled_pulse_phase,
        bad_saw_step,
        disabled_saw_acc,
    ]
}

#[test]
fn invalid_vrc6_file_and_positional_snapshots_are_refused_atomically() {
    let rom = audio_program_rom(24);
    let cfg = NesConfig::new(NesConsoleProfile::FamicomRf);
    let mut source = System::<Nes>::nes_power_on_ines(cfg, &rom, INSTANCE).unwrap();
    run_video(&mut source, 180 * M2 + 9);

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

    let mut target = System::<Nes>::nes_power_on_ines(cfg, &rom, INSTANCE).unwrap();
    let (mut hash_scratch, mut cache) = target.hash_tools();
    let before = target.state_hash(&mut hash_scratch, &mut cache).unwrap();

    for bad in invalid_vrc6_states(&source.machine().cart.save_state()) {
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
        assert_eq!(
            target.state_hash(&mut hash_scratch, &mut cache).unwrap(),
            before
        );
    }

    // Mismatched expansion_sample vs Vrc6State is also rejected atomically.
    let mut mismatched = vec![0; source.nes_positional_len()];
    source.nes_encode(&mut mismatched, &mut scratch).unwrap();
    let sample_offset = offset - 2;
    let wrong_sample = source.nes_expansion_sample().wrapping_add(1).to_be_bytes();
    mismatched[sample_offset..sample_offset + 2].copy_from_slice(&wrong_sample);
    assert_eq!(
        target.nes_decode(&mismatched, &mut scratch),
        Err(StateError::InvalidScalar)
    );
    assert_eq!(target.cut(), Time::nes(0));
    assert_eq!(
        target.state_hash(&mut hash_scratch, &mut cache).unwrap(),
        before
    );
}

#[test]
fn loader_resolves_vrc6_defaults_and_rejects_unsupported_geometry() {
    for mapper in [24u8, 26] {
        let rom = image(mapper, 4, 2);
        let Load::Cartridge(cart) = loader::load(&rom, &HardwareFields::default()).unwrap() else {
            panic!("expected cartridge");
        };
        assert!(cart.board.expansion_audio.value);
        assert_eq!(cart.console.value, Console::Famicom);

        // Unsupported submapper.
        let mut bad_sub = rom.clone();
        bad_sub[8] = 0x10;
        assert_eq!(
            loader::load(&bad_sub, &HardwareFields::default()),
            Err(LoadError::UnsupportedSubmapper {
                mapper: u16::from(mapper),
                submapper: 1
            })
        );

        // Unsupported PRG, dual PRG RAM/NVRAM, CHR NVRAM, 4-screen mirroring, bus conflicts.
        let small_prg = image(mapper, 1, 1);
        assert_eq!(
            loader::load(&small_prg, &HardwareFields::default()),
            Err(LoadError::Geometry(GeometryError::PrgRom {
                bytes: PRG_16K
            }))
        );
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
                    chr_nvram_bytes: Some(8192),
                    ..HardwareFields::default()
                },
                GeometryError::ChrMemory {
                    ram: 0,
                    nvram: 8192,
                },
            ),
            (
                HardwareFields {
                    mirroring: Some(Nametables::Fixed(Mirroring::FourScreen)),
                    ..HardwareFields::default()
                },
                GeometryError::Mirroring(Nametables::Fixed(Mirroring::FourScreen)),
            ),
            (
                HardwareFields {
                    bus_conflicts: Some(true),
                    ..HardwareFields::default()
                },
                GeometryError::BusConflicts,
            ),
        ] {
            assert_eq!(loader::load(&rom, &fields), Err(LoadError::Geometry(error)));
        }

        // Legacy iNES 1.0 battery hint infers 8 KiB PRG-NVRAM.
        let mut ines1 = image(mapper, 4, 2);
        ines1[6] |= 2;
        ines1[7] &= 0xf0;
        let Load::Cartridge(legacy) = loader::load(&ines1, &HardwareFields::default()).unwrap()
        else {
            panic!("expected cartridge");
        };
        assert_eq!(legacy.board.prg_ram_bytes.value, 0);
        assert_eq!(legacy.board.prg_nvram_bytes.value, PRG_8K);
        assert!(legacy.battery_ram().is_some());
    }
}
