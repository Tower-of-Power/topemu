// SPDX-License-Identifier: MPL-2.0
//! DMG sound corpus and board-level PCM checks (R-APU §13 and ADR-0025 §2.1).
//! `SameSuite` APU fixtures require `PCM12`/`PCM34` and are gated by the CGB profile.

use core::num::NonZeroU64;
use std::{fmt::Write as _, path::PathBuf};

use sha1::{Digest, Sha1};
use top_core::{
    Play, RunOutcome, System,
    av::{FrameSink, PcmBatch, PixelCode, Span},
    gb::{GB_AUDIO_SOURCE, Gb, GbConfig, GbExt, GbStateExt},
};
use top_time::{GbTimebase, Time};

const DMG_SOUND: &[(&str, &str)] = &[
    (
        "blargg/dmg_sound/dmg_sound.gb",
        "8d77bf6181566ac0027297b859047bc2bd8e37d5",
    ),
    (
        "blargg/dmg_sound/rom_singles/01-registers.gb",
        "6ed3a46bbd3c49fa47b16fd760c290c15aafb427",
    ),
    (
        "blargg/dmg_sound/rom_singles/02-len ctr.gb",
        "5c878e14bc2248481b543907a6a2fd4027c5aa48",
    ),
    (
        "blargg/dmg_sound/rom_singles/03-trigger.gb",
        "5da01e50f1a9183bb5159aa536a9cf652b0f04db",
    ),
    (
        "blargg/dmg_sound/rom_singles/04-sweep.gb",
        "56aea136101380d0ff01751f17b023fe94d2274c",
    ),
    (
        "blargg/dmg_sound/rom_singles/05-sweep details.gb",
        "8b888fc12782589892e65ec1f90ead7a2109ef7b",
    ),
    (
        "blargg/dmg_sound/rom_singles/06-overflow on trigger.gb",
        "88e6e30ae13bd5fd60b32d3400b3f93b29d62523",
    ),
    (
        "blargg/dmg_sound/rom_singles/07-len sweep period sync.gb",
        "4e6c188a31b5b54a01e0318797ef8f405d6a86a1",
    ),
    (
        "blargg/dmg_sound/rom_singles/08-len ctr during power.gb",
        "d627255a93155cf71941a9925d657471a5105b94",
    ),
    (
        "blargg/dmg_sound/rom_singles/09-wave read while on.gb",
        "49933e2331ae4411ca58d7fbd8898d9463cbb1f9",
    ),
    (
        "blargg/dmg_sound/rom_singles/10-wave trigger while on.gb",
        "76f231c68d2a8faa642cc8ef2d02e61b3e6e74c8",
    ),
    (
        "blargg/dmg_sound/rom_singles/11-regs after power.gb",
        "eaf8b054d6164c9ad92b3ea43cd2b24b93cdfc70",
    ),
    (
        "blargg/dmg_sound/rom_singles/12-wave write while on.gb",
        "5a977450b465fe996fa987364d37ac7712c2a399",
    ),
];
const MOONEYE_APU: &[(&str, &str)] = &[
    (
        "mooneye-test-suite/acceptance/bits/unused_hwio-GS.gb",
        "3d07a2740ad94f3f43eb63eeb277d0473f017cdf",
    ),
    (
        "mooneye-test-suite/acceptance/boot_hwio-dmgABCmgb.gb",
        "b06fd724af6e6e367799f2bbb3f373b333e8ee24",
    ),
    (
        "mooneye-test-suite/acceptance/div_timing.gb",
        "98b3bbc4a8832ab6bdf1f43662200b041a351808",
    ),
    (
        "mooneye-test-suite/acceptance/timer/div_write.gb",
        "127ee3b2a3b4edaa4b46a8ef6b5ebbeccf8847d3",
    ),
];

fn load_rom(path: &str, digest: &str) -> Box<[u8]> {
    let root =
        PathBuf::from(std::env::var_os("TOP_CORPUS_DIR").expect("TOP_CORPUS_DIR is required"));
    let file = root.join("testroms/gb/game-boy-test-roms-v7.0").join(path);
    let bytes = std::fs::read(&file).unwrap_or_else(|error| panic!("{path}: {error}"));
    let actual = format!("{:x}", Sha1::digest(&bytes));
    assert_eq!(actual, digest, "{path}");
    bytes.into_boxed_slice()
}

fn power_on(rom: Box<[u8]>) -> System<Gb> {
    System::gb_power_on(GbConfig::dmg_handover(), rom, None, NonZeroU64::MIN).unwrap()
}

fn run_slice(system: &mut System<Gb>, at: u64, sink: &mut impl FrameSink) {
    let target = Time::gb(at);
    assert_eq!(
        system.gb_run_until_video(&mut Play, target, sink),
        RunOutcome::Reached(target)
    );
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/gb/game-boy-test-roms-v7.0"]
fn blargg_dmg_sound() {
    for &(path, digest) in DMG_SOUND {
        let mut system = power_on(load_rom(path, digest));
        let result = (1..=240).find_map(|quarter| {
            run_slice(
                &mut system,
                quarter * (GbTimebase::TICKS_PER_SECOND / 4),
                &mut (),
            );
            let signature = [0xa001, 0xa002, 0xa003].map(|addr| system.gb_peek(addr));
            let status = system.gb_peek(0xa000);
            (signature == [0xde, 0xb0, 0x61] && status < 0x80).then_some(status)
        });
        assert_eq!(result, Some(0), "{path}");
    }
}

fn read_vram_text(sys: &System<Gb>) -> String {
    let mut out = String::new();
    for row in 0u16..18 {
        let mut line = String::new();
        for col in 0u16..20 {
            let tile = sys.gb_peek(0x9800 + row * 32 + col);
            let ch = if (0x20..=0x7e).contains(&tile) {
                char::from(tile)
            } else {
                ' '
            };
            line.push(ch);
        }
        let trimmed = line.trim_end();
        if !trimmed.is_empty() {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(trimmed);
        }
    }
    if out.is_empty() {
        let mut shown = 0usize;
        for row in 0u16..18 {
            let bytes: Vec<u8> = (0u16..20)
                .map(|col| sys.gb_peek(0x9800 + row * 32 + col))
                .collect();
            if bytes.iter().any(|&b| b != 0) {
                if !out.is_empty() {
                    out.push('\n');
                }
                let hex = bytes
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<Vec<_>>()
                    .join(" ");
                write!(&mut out, "row{row:02}: {hex}").expect("writing to a String is infallible");
                shown += 1;
                if shown >= 3 {
                    break;
                }
            }
        }
    }
    out
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/gb/game-boy-test-roms-v7.0"]
fn mooneye_dmg_apu_readback_and_divider() {
    let mut failures = Vec::new();
    for &(path, digest) in MOONEYE_APU {
        let mut system = power_on(load_rom(path, digest));
        let result = (1..=80).find_map(|step| {
            run_slice(
                &mut system,
                step * (GbTimebase::TICKS_PER_SECOND / 16),
                &mut (),
            );
            let regs = system.gb_registers();
            let signature = [regs.b, regs.c, regs.d, regs.e, regs.h, regs.l];
            ([3, 5, 8, 13, 21, 34] == signature || [0x42; 6] == signature).then_some(signature)
        });
        if result == Some([3, 5, 8, 13, 21, 34]) {
            println!("PASS {path}");
        } else {
            let vram = read_vram_text(&system);
            let line = format!("{path}: got {result:?} vram={vram:?}");
            println!("FAIL {line}");
            failures.push(line);
        }
    }
    assert!(
        failures.is_empty(),
        "failing APU Mooneye cases:\n{}",
        failures.join("\n")
    );
}

#[derive(Default)]
struct Pcm {
    next: u64,
    frames: Vec<[i16; 2]>,
}

impl FrameSink for Pcm {
    fn span(&mut self, _: Span, _: &[PixelCode]) {}

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.first, self.next);
        assert_eq!(batch.rate, 48_000);
        self.next += u64::try_from(batch.frames.len()).unwrap();
        self.frames.extend_from_slice(batch.frames);
    }
}

fn synthetic_tone() -> System<Gb> {
    let mut rom = vec![0; 0x8000];
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    let program = [
        0x3e, 0x77, 0xe0, 0x24, // NR50 both volumes maximum
        0x3e, 0x02, 0xe0, 0x25, // NR51 CH2 right
        0x3e, 0x80, 0xe0, 0x16, // NR21 half duty
        0x3e, 0xf0, 0xe0, 0x17, // NR22 DAC on, constant envelope
        0x3e, 0xe0, 0xe0, 0x18, // NR23 period low
        0x3e, 0x87, 0xe0, 0x19, // NR24 period high and trigger
        0x18, 0xfe, // JR to self
    ];
    rom[0x150..0x150 + program.len()].copy_from_slice(&program);
    power_on(rom.into_boxed_slice())
}

#[test]
fn gb_pcm_floor_grid_is_exact_and_tied_cut_leaves_close_pending() {
    assert_eq!(GB_AUDIO_SOURCE, top_core::av::SourceId::GbApu);
    let mut system = synthetic_tone();
    let mut pcm = Pcm::default();
    run_slice(&mut system, 349, &mut pcm);
    assert_eq!(pcm.next, 0);
    run_slice(&mut system, 350, &mut pcm);
    assert_eq!(pcm.next, 1);
    let mut previous = 0;
    let mut short = false;
    let mut long = false;
    for frame in 1..=4 {
        run_slice(&mut system, frame * GbTimebase::FIELD, &mut pcm);
        let count = pcm.next - previous;
        assert!(matches!(count, 803 | 804));
        short |= count == 803;
        long |= count == 804;
        previous = pcm.next;
    }
    assert!(short && long);
    run_slice(&mut system, GbTimebase::TICKS_PER_SECOND + 1, &mut pcm);
    assert_eq!(pcm.next, 48_000);
}

#[test]
fn gb_pcm_partial_sample_restore_matches_uninterrupted_run() {
    let end = 2400;
    let mut linear = Pcm::default();
    run_slice(&mut synthetic_tone(), end, &mut linear);

    let mut system = synthetic_tone();
    let mut split = Pcm::default();
    run_slice(&mut system, 1047, &mut split);
    let mut bytes = vec![0; system.gb_positional_len()];
    system
        .gb_encode(&mut bytes, &mut system.state_scratch())
        .unwrap();

    let mut restored = synthetic_tone();
    restored
        .gb_decode(&bytes, &mut restored.state_scratch())
        .unwrap();
    run_slice(&mut restored, end, &mut split);
    assert_eq!(split.frames, linear.frames);
    assert!(split.frames[1..].iter().any(|frame| frame[1] != 0));
}
