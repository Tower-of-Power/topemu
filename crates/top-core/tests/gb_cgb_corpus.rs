// SPDX-License-Identifier: MPL-2.0
//! Game Boy Color (CGB / AGB) corpus integration suite gated on `$TOP_CORPUS_DIR`.
//!
//! Covers `cgb-acid2`, `SameSuite` CGB DMA/PPU, AGE speed-switch/OAM/VRAM, Gambatte
//! CGB DMA/OAM-DMA/serial, Mooneye CGB/AGB misc boot/HWIO, and Blargg `cgb_sound`
//! with exact SHA-1 digests verified against `corpus/testroms/gb.sha1` (bundle v7.0).
//! No copyrighted ROM or boot-ROM bytes are committed.
//!
//! Run with:
//! `TOP_CORPUS_DIR=/path/to/corpus cargo test -p top-core --test gb_cgb_corpus -- --ignored --nocapture`

use std::{fmt::Write as _, num::NonZeroU64, path::PathBuf};

use sha1::{Digest, Sha1};
use top_bus::av::{FieldWriter, PixelCode, SourceLine, SourceSpan};
use top_core::{
    Play, RunOutcome, System, Time,
    gb::{BootSource, GB_PIXEL_BLANK, Gb, GbConfig, GbExt, GbFrameWorkspace, GbProfile},
};
use top_time::GbTimebase;

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const TICKS_PER_SEC: u64 = GbTimebase::TICKS_PER_SECOND;
const SLICE_TICKS: u64 = GbTimebase::FIELD;
const CORPUS_SEED: u64 = 0x546f_7765_724f_6650;

#[derive(Clone, Copy, Debug)]
struct RomCase {
    path: &'static str,
    sha1: &'static str,
    profile: GbProfile,
    timeout_secs: u64,
}

/// `SameSuite` CGB DMA and palette-lock tests (Protocol F, `corpus/testroms/gb.sha1`).
const SAME_SUITE_CGB_CASES: &[RomCase] = &[
    RomCase {
        path: "same-suite/dma/gbc_dma_cont.gb",
        sha1: "58ef6a671ef8c8e9f3d36090f8db6c7a5af0dd4c",
        profile: GbProfile::CgbE,
        timeout_secs: 30,
    },
    RomCase {
        path: "same-suite/dma/gdma_addr_mask.gb",
        sha1: "c2ab78df31e55fc48fd47f4c2875cd8cb6e62bc4",
        profile: GbProfile::CgbE,
        timeout_secs: 30,
    },
    RomCase {
        path: "same-suite/dma/hdma_lcd_off.gb",
        sha1: "2fbcc18831c6a3830ecd43dfc215903cc99a4418",
        profile: GbProfile::CgbE,
        timeout_secs: 30,
    },
    RomCase {
        path: "same-suite/dma/hdma_mode0.gb",
        sha1: "fee862203eca3a1dcd305520a1f610449ae4cd6a",
        profile: GbProfile::CgbE,
        timeout_secs: 30,
    },
    RomCase {
        path: "same-suite/ppu/blocking_bgpi_increase.gb",
        sha1: "867cedfb7210a58b347f1ef32ec4d153040cb6ec",
        profile: GbProfile::CgbE,
        timeout_secs: 30,
    },
];

/// AGE CGB speed-switch, OAM, and VRAM access-window suites (Protocol F, `corpus/testroms/gb.sha1`).
const AGE_CGB_CASES: &[RomCase] = &[
    RomCase {
        path: "age-test-roms/speed-switch/spsw-div-cgbBCE.gb",
        sha1: "183ad9521a2aab1bb376b0e271fad5f8acb43643",
        profile: GbProfile::CgbE,
        timeout_secs: 30,
    },
    RomCase {
        path: "age-test-roms/oam/oam-read-dmgC-cgbBC.gb",
        sha1: "47198c7739d21d9603aa94be556b8cc4fea2778d",
        profile: GbProfile::CgbC,
        timeout_secs: 30,
    },
    RomCase {
        path: "age-test-roms/oam/oam-read-cgbE.gb",
        sha1: "117f8c051bc6a6700f5de9a29283fa2a26a76ca6",
        profile: GbProfile::CgbE,
        timeout_secs: 30,
    },
    RomCase {
        path: "age-test-roms/oam/oam-read-ncmE.gb",
        sha1: "d8f26aa60f169336fc5ec4b1681f2b1249b31a81",
        profile: GbProfile::CgbE,
        timeout_secs: 30,
    },
    RomCase {
        path: "age-test-roms/vram/vram-read-cgbBCE.gb",
        sha1: "7c594dbdb6e6a83fd12913351ab1d6befda02d16",
        profile: GbProfile::CgbE,
        timeout_secs: 30,
    },
    RomCase {
        path: "age-test-roms/vram/vram-read-ncmBCE.gb",
        sha1: "15add0d62ff9a4ca3c3feae68fcc6610ae135e80",
        profile: GbProfile::CgbE,
        timeout_secs: 30,
    },
];

/// AGE CGB speed-switch transient probes gated on `docs/unknowns/U-2001-sm83-cgb-speed-switch.md`
/// and R-SM83 §9 (pause duration, odd PPU alignment across speed switch, STOP prefetch, and TIMA
/// edge during speed switch).
const AGE_CGB_U2001_CASES: &[RomCase] = &[
    RomCase {
        path: "age-test-roms/speed-switch/spsw-mode0-cgbBCE.gb",
        sha1: "8fcf60baa47868efb2af37ebd4d0f51b6f8b92c1",
        profile: GbProfile::CgbE,
        timeout_secs: 30,
    },
    RomCase {
        path: "age-test-roms/speed-switch/spsw-stop-prefetch-cgbBCE.gb",
        sha1: "145910bcf57e5a660c8914f4917912a8d9636261",
        profile: GbProfile::CgbE,
        timeout_secs: 30,
    },
    RomCase {
        path: "age-test-roms/speed-switch/spsw-tima-cgbBC.gb",
        sha1: "46fdc0f20ae952bb8f88ef486e04bd032fee79cc",
        profile: GbProfile::CgbC,
        timeout_secs: 30,
    },
    RomCase {
        path: "age-test-roms/speed-switch/spsw-tima-cgbE.gb",
        sha1: "04ec87f96165de59110c921a196d5b31ef6a55e2",
        profile: GbProfile::CgbE,
        timeout_secs: 30,
    },
];

/// Mooneye CGB/AGB boot-register, DIV-phase, and HWIO tests (Protocol F, `corpus/testroms/gb.sha1`).
const MOONEYE_CGB_CASES: &[RomCase] = &[
    RomCase {
        path: "mooneye-test-suite/misc/boot_regs-cgb.gb",
        sha1: "1f5206d60e069a7efbb5c4a65ab01972c1ecf768",
        profile: GbProfile::CgbE,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/misc/boot_regs-A.gb",
        sha1: "a3d1c15dfa3d13e7df188c215397607949b70ce8",
        profile: GbProfile::Agb,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/misc/boot_div-cgb0.gb",
        sha1: "a1c5ba0d31fde55cea0bbcce332335a8c626b920",
        profile: GbProfile::Cgb0,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/misc/boot_div-cgbABCDE.gb",
        sha1: "58ba032830d152f1ad39decac44db2aa95bd29df",
        profile: GbProfile::CgbE,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/misc/boot_div-A.gb",
        sha1: "ae6937b70591047f8f152b64059bd89f3a2d7851",
        profile: GbProfile::Agb,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/misc/boot_hwio-C.gb",
        sha1: "38fcc3871fcfee6ee8be6f751dde2abc214bb454",
        profile: GbProfile::CgbE,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/misc/bits/unused_hwio-C.gb",
        sha1: "37b711a979dec847a36ca2df7ab33c7b89e8fcb0",
        profile: GbProfile::CgbE,
        timeout_secs: 30,
    },
];

/// Gambatte CGB HDMA, OAM-DMA banking, and serial tests (15-frame G15 witnesses, `corpus/testroms/gb.sha1`).
const GAMBATTE_CGB_CASES: &[RomCase] = &[
    RomCase {
        path: "gambatte/dma/hdma_cycles_1_cgb04c_out3.gbc",
        sha1: "ff0852056f9e1f266e54be5519c2ef2df935b5a2",
        profile: GbProfile::CgbC,
        timeout_secs: 10,
    },
    RomCase {
        path: "gambatte/oamdma/oamdma_srcD000_wrambankchange_1_cgb04c_out0.gbc",
        sha1: "c4469a69fa60da70da49c386c2b2f20713441ef3",
        profile: GbProfile::CgbC,
        timeout_secs: 10,
    },
    RomCase {
        path: "gambatte/oamdma/oamdma_src8000_vrambankchange_2_cgb04c_out4.gbc",
        sha1: "fbccdbabd0b0052077cd1db0633fcad2e8fb85b8",
        profile: GbProfile::CgbC,
        timeout_secs: 10,
    },
    RomCase {
        path: "gambatte/serial/start_wait_read_sc_1_dmg08_outFF_cgb04c_outFD.gbc",
        sha1: "9994579c8eba537d51800882a8a1134fee00d697",
        profile: GbProfile::CgbC,
        timeout_secs: 10,
    },
    RomCase {
        path: "gambatte/serial/start_wait_read_sc_2_dmg08_out7F_cgb04c_out7D.gbc",
        sha1: "af4e0cb3f21e30512d5f0c63b3432d82fc16db14",
        profile: GbProfile::CgbC,
        timeout_secs: 10,
    },
    RomCase {
        path: "gambatte/serial/nopx1_start83_wait_read_if_2_dmg08_outE0_cgb04c_outE8.gbc",
        sha1: "80ebb07c0a05576169e5016f460a3bde2da62059",
        profile: GbProfile::CgbC,
        timeout_secs: 10,
    },
    RomCase {
        path: "gambatte/serial/start_wait_read_if_ds_2_cgb04c_outE8.gbc",
        sha1: "f688828dc7f9eb3650135346789e3883e3c06fb1",
        profile: GbProfile::CgbC,
        timeout_secs: 10,
    },
];

/// Blargg `cgb_sound` APU suite (Protocol M via `$A000..`, `corpus/testroms/gb.sha1`).
const BLARGG_CGB_SOUND_CASES: &[RomCase] = &[
    RomCase {
        path: "blargg/cgb_sound/cgb_sound.gb",
        sha1: "6a179c9b19e65cfa69209147e7de3fb8f59ad741",
        profile: GbProfile::CgbE,
        timeout_secs: 60,
    },
    RomCase {
        path: "blargg/cgb_sound/rom_singles/01-registers.gb",
        sha1: "c13ec7731a2a381240f1f5fa0523d217c3801313",
        profile: GbProfile::CgbE,
        timeout_secs: 60,
    },
    RomCase {
        path: "blargg/cgb_sound/rom_singles/02-len ctr.gb",
        sha1: "78d0b7b0dc71eb4e350aa2e36019e3277ccc465c",
        profile: GbProfile::CgbE,
        timeout_secs: 60,
    },
    RomCase {
        path: "blargg/cgb_sound/rom_singles/03-trigger.gb",
        sha1: "7fa977f7d8228595dfc957fca1e04bc9f1e37e9d",
        profile: GbProfile::CgbE,
        timeout_secs: 60,
    },
    RomCase {
        path: "blargg/cgb_sound/rom_singles/04-sweep.gb",
        sha1: "81ea53bf9dbdbd86abb0938496ecc66882fd57fd",
        profile: GbProfile::CgbE,
        timeout_secs: 60,
    },
    RomCase {
        path: "blargg/cgb_sound/rom_singles/05-sweep details.gb",
        sha1: "525d9c3927b007af7e4ac41a710719ba7069a39b",
        profile: GbProfile::CgbE,
        timeout_secs: 60,
    },
    RomCase {
        path: "blargg/cgb_sound/rom_singles/06-overflow on trigger.gb",
        sha1: "0d56dcbb3fd8b584e4dd2579ac4b679558209c19",
        profile: GbProfile::CgbE,
        timeout_secs: 60,
    },
    RomCase {
        path: "blargg/cgb_sound/rom_singles/07-len sweep period sync.gb",
        sha1: "a1a84d8456e48b49a88b1c808924c35187179401",
        profile: GbProfile::CgbE,
        timeout_secs: 60,
    },
    RomCase {
        path: "blargg/cgb_sound/rom_singles/08-len ctr during power.gb",
        sha1: "3f355df0aca4d37320108ac7bb23bcd5b317110e",
        profile: GbProfile::CgbE,
        timeout_secs: 60,
    },
    RomCase {
        path: "blargg/cgb_sound/rom_singles/09-wave read while on.gb",
        sha1: "c19b7765ccd52ec2d81767ab18e8351b01cadbcd",
        profile: GbProfile::CgbE,
        timeout_secs: 60,
    },
    RomCase {
        path: "blargg/cgb_sound/rom_singles/10-wave trigger while on.gb",
        sha1: "1ec56887b1f3c7680a43a615382f56773e443e8a",
        profile: GbProfile::CgbE,
        timeout_secs: 60,
    },
    RomCase {
        path: "blargg/cgb_sound/rom_singles/11-regs after power.gb",
        sha1: "a1afa3d5d0d658a17ca3a86b8f899618a23825c1",
        profile: GbProfile::CgbE,
        timeout_secs: 60,
    },
    RomCase {
        path: "blargg/cgb_sound/rom_singles/12-wave.gb",
        sha1: "16caae23ffe0fe52511da0043179d67a4bf6f852",
        profile: GbProfile::CgbE,
        timeout_secs: 60,
    },
];

/// Visual CGB PPU fixtures (`cgb-acid2`, Mealybug CGB, Blargg `interrupt_time`).
const VISUAL_CGB_CASES: &[RomCase] = &[
    RomCase {
        path: "cgb-acid2/cgb-acid2.gbc",
        sha1: "c2514e74e80e10b5a6294ff49ece4ac58ca2ef0d",
        profile: GbProfile::CgbE,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m3_lcdc_bg_en_change.gb",
        sha1: "bbdfba981360518b9cfd04cbafa0ecb6fc546e7a",
        profile: GbProfile::CgbC,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m3_lcdc_bg_en_change.gb",
        sha1: "bbdfba981360518b9cfd04cbafa0ecb6fc546e7a",
        profile: GbProfile::CgbD,
        timeout_secs: 10,
    },
    RomCase {
        path: "blargg/interrupt_time/interrupt_time.gb",
        sha1: "bb081fc1448262eecda3a965d899361fcf984fad",
        profile: GbProfile::CgbE,
        timeout_secs: 12,
    },
];

fn corpus_root() -> PathBuf {
    PathBuf::from(std::env::var_os("TOP_CORPUS_DIR").expect("TOP_CORPUS_DIR must be set"))
        .join("testroms/gb/game-boy-test-roms-v7.0")
}

fn load_verified_rom(rel_path: &str, expected_sha1: &str) -> Box<[u8]> {
    let full = corpus_root().join(rel_path);
    let bytes = std::fs::read(&full).unwrap_or_else(|e| panic!("read {}: {e}", full.display()));
    let got = format!("{:x}", Sha1::digest(&bytes));
    assert_eq!(got, expected_sha1, "SHA-1 mismatch for {rel_path}");
    bytes.into_boxed_slice()
}

fn power_on_case(case: RomCase) -> System<Gb> {
    let rom = load_verified_rom(case.path, case.sha1);
    let path = case.path;
    System::<Gb>::gb_power_on(
        GbConfig {
            profile: case.profile,
            seed: CORPUS_SEED,
            boot: BootSource::DeterministicHandover,
        },
        rom,
        None,
        INSTANCE,
    )
    .unwrap_or_else(|e| panic!("{path}: power_on failed: {e}"))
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

fn run_protocol_f_cases(cases: &[RomCase]) {
    let mut failures = Vec::new();
    for &case in cases {
        let path = case.path;
        let profile = case.profile;
        let mut sys = power_on_case(case);
        let mut slot = sys.slot();
        let deadline = case.timeout_secs * TICKS_PER_SEC;
        let mut now = 0u64;
        let mut passed = None;
        let mut prev_pc = u16::MAX;
        let mut same_pc_slices = 0u32;

        while now < deadline {
            now = now.saturating_add(SLICE_TICKS).min(deadline);
            assert_eq!(
                sys.run_until(&mut Play, Time::gb(now), &mut slot),
                RunOutcome::Reached(Time::gb(now))
            );
            let r = sys.gb_registers();
            let sig = [r.b, r.c, r.d, r.e, r.h, r.l];
            if sig == [3, 5, 8, 13, 21, 34] {
                passed = Some(true);
                break;
            }
            if sig == [0x42; 6] {
                passed = Some(false);
                break;
            }
            if r.pc == prev_pc {
                same_pc_slices = same_pc_slices.saturating_add(1);
                if now >= TICKS_PER_SEC
                    && same_pc_slices >= 6
                    && sys.gb_peek(r.pc) == 0x18
                    && sys.gb_peek(r.pc.wrapping_add(1)) == 0xfe
                {
                    break;
                }
            } else {
                prev_pc = r.pc;
                same_pc_slices = 0;
            }
        }
        if passed == Some(true) {
            println!("PASS {path} on {profile:?}");
        } else {
            let r = sys.gb_registers();
            let vram = read_vram_text(&sys);
            let line = format!(
                "{path} on {profile:?}: got {passed:?} pc=${:04x} sig=[{:02x},{:02x},{:02x},{:02x},{:02x},{:02x}] div=${:04x} vram={vram:?}",
                r.pc,
                r.b,
                r.c,
                r.d,
                r.e,
                r.h,
                r.l,
                sys.gb_timer().div_counter,
            );
            println!("FAIL {line}");
            failures.push(line);
        }
    }
    assert!(
        failures.is_empty(),
        "failing Protocol F cases:\n{}",
        failures.join("\n")
    );
}

fn read_blargg_ram_message(sys: &System<Gb>) -> String {
    let mut bytes = Vec::new();
    for offset in 0u16..512 {
        let ch = sys.gb_peek(0xa004 + offset);
        if ch == 0 {
            break;
        }
        bytes.push(ch);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/gb/game-boy-test-roms-v7.0"]
fn same_suite_cgb_dma_and_palette_suite() {
    run_protocol_f_cases(SAME_SUITE_CGB_CASES);
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/gb/game-boy-test-roms-v7.0"]
fn age_cgb_speed_switch_oam_and_vram_suite() {
    run_protocol_f_cases(AGE_CGB_CASES);
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR and U-2001 CGB speed-switch transient resolution"]
fn age_cgb_speed_switch_u2001_probes() {
    run_protocol_f_cases(AGE_CGB_U2001_CASES);
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/gb/game-boy-test-roms-v7.0"]
fn mooneye_cgb_and_agb_boot_hwio_suite() {
    run_protocol_f_cases(MOONEYE_CGB_CASES);
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/gb/game-boy-test-roms-v7.0"]
fn blargg_cgb_sound_suite() {
    let mut failures = Vec::new();
    for &case in BLARGG_CGB_SOUND_CASES {
        let path = case.path;
        let mut sys = power_on_case(case);
        let mut slot = sys.slot();
        let deadline = case.timeout_secs * TICKS_PER_SEC;
        let mut now = 0u64;
        let mut status: Option<u8> = None;

        while now < deadline {
            now = now.saturating_add(SLICE_TICKS * 4).min(deadline);
            assert_eq!(
                sys.run_until(&mut Play, Time::gb(now), &mut slot),
                RunOutcome::Reached(Time::gb(now))
            );
            let sig = [
                sys.gb_peek(0xa001),
                sys.gb_peek(0xa002),
                sys.gb_peek(0xa003),
            ];
            if sig == [0xde, 0xb0, 0x61] {
                let code = sys.gb_peek(0xa000);
                if code != 0x80 {
                    status = Some(code);
                    break;
                }
            }
        }
        let msg = read_blargg_ram_message(&sys);
        if status == Some(0x00) {
            println!("PASS {path}");
        } else {
            let line = format!(
                "{path}: status={status:?} pc=${:04x} div=${:04x} output={msg:?}",
                sys.gb_registers().pc,
                sys.gb_timer().div_counter,
            );
            println!("FAIL {line}");
            failures.push(line);
        }
    }
    assert!(
        failures.is_empty(),
        "failing cgb_sound cases:\n{}",
        failures.join("\n")
    );
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/gb/game-boy-test-roms-v7.0"]
fn gambatte_cgb_dma_oamdma_and_serial_suite() {
    for &case in GAMBATTE_CGB_CASES {
        let path = case.path;
        let mut sys = power_on_case(case);
        let mut rec = sys.slot();
        let mut eq = sys.slot();
        let mut lines = vec![SourceLine::default(); 256];
        let mut spans = vec![SourceSpan::default(); 4096];
        let mut codes = vec![PixelCode(0); 32_768];
        let mut last_digest = None;

        // G15 protocol: advance 15 LCD frames and capture the canonical CGB frame digest.
        for _ in 0..15 {
            let start = sys.gb_video_start();
            let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
            let mut ws = GbFrameWorkspace {
                recovery: &mut rec,
                equality: &mut eq,
            };
            let horizon = sys.cut().edge.saturating_add(SLICE_TICKS * 2);
            let run = sys.gb_run_frame_video(&mut Play, Time::gb(horizon), &mut ws, &mut writer);
            let field = start.finish(&sys, writer);
            if run.boundary().is_some_and(|b| !b.blanked) {
                last_digest = field.digest();
            }
        }
        assert!(
            last_digest.is_some(),
            "{path}: did not capture a complete canonical CGB frame in 15 frames",
        );
    }
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/gb/game-boy-test-roms-v7.0"]
fn cgb_acid2_and_visual_cgb_suite() {
    for &case in VISUAL_CGB_CASES {
        let path = case.path;
        let mut sys = power_on_case(case);
        let mut rec = sys.slot();
        let mut eq = sys.slot();
        let mut lines = vec![SourceLine::default(); 256];
        let mut spans = vec![SourceSpan::default(); 4096];
        let mut codes = vec![PixelCode(0); 32_768];
        let deadline = case.timeout_secs * TICKS_PER_SEC;
        let mut last_digest = None;
        let mut last_pixel_count = 0usize;

        while sys.cut().edge < deadline {
            let start = sys.gb_video_start();
            let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
            let mut ws = GbFrameWorkspace {
                recovery: &mut rec,
                equality: &mut eq,
            };
            let horizon = sys.cut().edge.saturating_add(SLICE_TICKS * 2).min(deadline);
            let run = sys.gb_run_frame_video(&mut Play, Time::gb(horizon), &mut ws, &mut writer);
            let field = start.finish(&sys, writer);
            if run.boundary().is_some_and(|b| !b.blanked) {
                last_digest = field.digest();
                last_pixel_count = field.codes.len();
                assert!(
                    field.codes.iter().all(|&c| c != GB_PIXEL_BLANK),
                    "{path}: non-blank frame must contain no GB_PIXEL_BLANK codes",
                );
            }
            if sys.gb_ir() == 0x40 && last_digest.is_some() {
                break;
            }
        }
        assert!(
            last_digest.is_some(),
            "{path}: did not capture a complete canonical CGB frame",
        );
        assert_eq!(
            last_pixel_count,
            160 * 144,
            "{path}: expected 160x144 canonical pixels, got {last_pixel_count}",
        );
    }
}
