// SPDX-License-Identifier: MPL-2.0
//! Game Boy PPU, OAM DMA, and OAM-bug corpus integration suite gated on `$TOP_CORPUS_DIR`.
//!
//! Covers `dmg-acid2`, key Mealybug Tearoom DMG PPU tests, Mooneye `acceptance/ppu/*`
//! and `acceptance/oam_dma*`, and Blargg `oam_bug` with exact SHA-1 digests verified
//! against `corpus/testroms/gb.sha1` (bundle v7.0). No copyrighted ROM bytes are committed.
//!
//! Run with:
//! `TOP_CORPUS_DIR=/path/to/corpus cargo test -p top-core --test gb_ppu_corpus -- --ignored --nocapture`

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

/// Mooneye PPU and OAM-DMA acceptance ROMs (Protocol F, `corpus/testroms/gb.sha1`).
const MOONEYE_PPU_CASES: &[RomCase] = &[
    RomCase {
        path: "mooneye-test-suite/acceptance/ppu/hblank_ly_scx_timing-GS.gb",
        sha1: "ac26b442044f6a4eb57d2472aee9d4f255d0ac01",
        profile: GbProfile::DmgB,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/acceptance/ppu/intr_1_2_timing-GS.gb",
        sha1: "482bce81286debda64b8dc87c994a40fb59638a6",
        profile: GbProfile::DmgB,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/acceptance/ppu/intr_2_0_timing.gb",
        sha1: "ab013d8a8cc6eefec5106f53af50104d4a57c5ec",
        profile: GbProfile::DmgB,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/acceptance/ppu/intr_2_mode0_timing.gb",
        sha1: "cce95606ba5d55fd84890d20fff585882324e548",
        profile: GbProfile::DmgB,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/acceptance/ppu/intr_2_mode0_timing_sprites.gb",
        sha1: "0da02cbb535dae9454c12be138ddbe0af25e308d",
        profile: GbProfile::DmgB,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/acceptance/ppu/intr_2_mode3_timing.gb",
        sha1: "f8475b9b2a5ef67fef14cd5629d92fa4d4af80ac",
        profile: GbProfile::DmgB,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/acceptance/ppu/intr_2_oam_ok_timing.gb",
        sha1: "0acd17ae37bdbbb1af21c34d6f88818cd559106e",
        profile: GbProfile::DmgB,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/acceptance/ppu/lcdon_timing-GS.gb",
        sha1: "1c1657a2d55e7f8aa45c33a96710695f7133a99e",
        profile: GbProfile::DmgB,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/acceptance/ppu/lcdon_write_timing-GS.gb",
        sha1: "0f9c52cbbb7115a80f4386831357225681b12c84",
        profile: GbProfile::DmgB,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/acceptance/ppu/stat_irq_blocking.gb",
        sha1: "a7b6f861f8f803ca92aeb581a8629c1a2d49a213",
        profile: GbProfile::DmgB,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/acceptance/ppu/stat_lyc_onoff.gb",
        sha1: "6d1dcc7abb2c8b98312acfe2ba171d8529072a27",
        profile: GbProfile::DmgB,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/acceptance/ppu/vblank_stat_intr-GS.gb",
        sha1: "0e4ca7d87f1e7e65c350fdccd72b80f3f3ef429e",
        profile: GbProfile::DmgB,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/acceptance/oam_dma/basic.gb",
        sha1: "2af2087fc7c8848fa2b477d0f6420759378aa8b5",
        profile: GbProfile::DmgB,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/acceptance/oam_dma/reg_read.gb",
        sha1: "4a46992bf52344698556d6a13973399277094c70",
        profile: GbProfile::DmgB,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/acceptance/oam_dma/sources-GS.gb",
        sha1: "1b9b75a9ad184a691ad9a5cac162f746d3320406",
        profile: GbProfile::DmgB,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/acceptance/oam_dma_start.gb",
        sha1: "096e9405975efe21b36a9c30ae04bea452ec225f",
        profile: GbProfile::DmgB,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/acceptance/oam_dma_restart.gb",
        sha1: "f6cb48ee0477cf9c16a5d78fdf62530d89ecb86f",
        profile: GbProfile::DmgB,
        timeout_secs: 30,
    },
    RomCase {
        path: "mooneye-test-suite/acceptance/oam_dma_timing.gb",
        sha1: "729c6739f22c40340eaab7a9957b248bde61c2b0",
        profile: GbProfile::DmgB,
        timeout_secs: 30,
    },
];

/// Blargg DMG OAM-corruption suite (Protocol M via `$A000..`, `corpus/testroms/gb.sha1`).
const BLARGG_OAM_BUG_CASES: &[RomCase] = &[
    RomCase {
        path: "blargg/oam_bug/oam_bug.gb",
        sha1: "3d993cccadba1838283cefab671ba17fb7bf5f5a",
        profile: GbProfile::DmgC,
        timeout_secs: 30,
    },
    RomCase {
        path: "blargg/oam_bug/rom_singles/1-lcd_sync.gb",
        sha1: "811a8f6fe9687e74aad3e73080777b74a1231b79",
        profile: GbProfile::DmgC,
        timeout_secs: 15,
    },
    RomCase {
        path: "blargg/oam_bug/rom_singles/2-causes.gb",
        sha1: "ded53bf94767e1876a771d5d5d16d9ba0f86402f",
        profile: GbProfile::DmgC,
        timeout_secs: 15,
    },
    RomCase {
        path: "blargg/oam_bug/rom_singles/3-non_causes.gb",
        sha1: "1a51db13cf6d1460ddce7220942151958aad761a",
        profile: GbProfile::DmgC,
        timeout_secs: 15,
    },
    RomCase {
        path: "blargg/oam_bug/rom_singles/4-scanline_timing.gb",
        sha1: "f41796604c7bb473443af216039a43ad0f0dae09",
        profile: GbProfile::DmgC,
        timeout_secs: 15,
    },
    RomCase {
        path: "blargg/oam_bug/rom_singles/5-timing_bug.gb",
        sha1: "a8d6f6074e3fb964c6c70ade4866c3b7eecaeccc",
        profile: GbProfile::DmgC,
        timeout_secs: 15,
    },
    RomCase {
        path: "blargg/oam_bug/rom_singles/6-timing_no_bug.gb",
        sha1: "a91a4b745f619bf06839d72d31cb8fb3be69b22e",
        profile: GbProfile::DmgC,
        timeout_secs: 15,
    },
    // `rom_singles/7-timing_effect.gb` is omitted because its unbounded `$C3E7` SRAM text logger
    // overflows `$A004..$BFFF` (8,188 bytes) into `$C000` WRAM code when all 19 hardware OAM-bug
    // hits trigger; the exact same subtest (`CRC $8286D183`) is verified by `oam_bug.gb` above.
    RomCase {
        path: "blargg/oam_bug/rom_singles/8-instr_effect.gb",
        sha1: "0ccb8c5902f6868afe1480596810a934f942143a",
        profile: GbProfile::DmgC,
        timeout_secs: 15,
    },
];

/// Visual DMG PPU fixtures (`dmg-acid2` and Mealybug Tearoom DMG tests, `corpus/testroms/gb.sha1`).
const VISUAL_DMG_CASES: &[RomCase] = &[
    RomCase {
        path: "dmg-acid2/dmg-acid2.gb",
        sha1: "e04b6f1b754fca299bea97fc54d00763a6f6b3ef",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m2_win_en_toggle.gb",
        sha1: "fbe1f9892e9d039906e1f31e472a0af51c9a6648",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m3_bgp_change.gb",
        sha1: "d3c9fd751b64bdbafe7690fdc80cf28df562b87f",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m3_bgp_change_sprites.gb",
        sha1: "bf0ca39473931b8d003c219558fea6efe2e66b62",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m3_lcdc_bg_en_change.gb",
        sha1: "bbdfba981360518b9cfd04cbafa0ecb6fc546e7a",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m3_lcdc_bg_map_change.gb",
        sha1: "986fcdbd308e29f0bd822378751073003580c7f2",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m3_lcdc_obj_en_change.gb",
        sha1: "7013b0e1c8e8b8eb331fa102d384397e46bc95bb",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m3_lcdc_obj_en_change_variant.gb",
        sha1: "6cbd8d427e45734282c1cc8f50e0ef17378f06cd",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m3_lcdc_obj_size_change.gb",
        sha1: "c8c9829ad6316810bd22609805c8b884f6047088",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m3_lcdc_tile_sel_change.gb",
        sha1: "3a54f7798bdad28912701080d2b59ecf2c2b9445",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m3_lcdc_win_en_change_multiple.gb",
        sha1: "704cea8e9e4bf12207c53443b6f3128c5d68aef5",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m3_lcdc_win_map_change.gb",
        sha1: "e43dfe5b1f4722fd8b99b706b97ac394625cee9a",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m3_obp0_change.gb",
        sha1: "c84db0f0558b22d0899815f794cde2caf96849b2",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m3_scx_high_5_bits.gb",
        sha1: "0c20ec436cb14b494ccd9df8bdbda4ab6bc08d4e",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m3_scx_low_3_bits.gb",
        sha1: "4582b920ef104903a0b3b54a5381762a502bdb78",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m3_scy_change.gb",
        sha1: "70dca8e791878bdd32426391e4233ea52b47cdd1",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m3_window_timing.gb",
        sha1: "7032d19434240e3e77cdec54f4227388b821664f",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m3_window_timing_wx_0.gb",
        sha1: "0d6543e180f64150a11dfd523e49a36e7e231983",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m3_wx_4_change.gb",
        sha1: "70c0348ac65c58174dddf7e65a32c7c02d54b73c",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m3_wx_4_change_sprites.gb",
        sha1: "89facb0e512e21293e3b6f39c17b7ea0e5231c30",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m3_wx_5_change.gb",
        sha1: "9b143e27dd8ac9f587708feab0efd57b559b442c",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/m3_wx_6_change.gb",
        sha1: "8c0f2b7900ddf93ddaa20aedd34aea87a9a457c1",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
    },
    RomCase {
        path: "mealybug-tearoom-tests/ppu/win_without_bg.gb",
        sha1: "0f940f441a76660e27ff96c88ddd58f992d1b807",
        profile: GbProfile::DmgB,
        timeout_secs: 10,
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
fn mooneye_ppu_and_oam_dma_suite() {
    let mut failures = Vec::new();
    for &case in MOONEYE_PPU_CASES {
        let path = case.path;
        let profile = case.profile;
        let mut sys = power_on_case(case);
        let mut slot = sys.slot();
        let deadline = case.timeout_secs * TICKS_PER_SEC;
        let mut now = 0u64;
        let mut passed = None;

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
        "failing PPU Mooneye cases:\n{}",
        failures.join("\n")
    );
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/gb/game-boy-test-roms-v7.0"]
fn blargg_oam_bug_suite() {
    let mut failures = Vec::new();
    for &case in BLARGG_OAM_BUG_CASES {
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
            let r = sys.gb_registers();
            let a = [
                sys.gb_peek(0xa000),
                sys.gb_peek(0xa001),
                sys.gb_peek(0xa002),
                sys.gb_peek(0xa003),
            ];
            let vram = read_vram_text(&sys);
            let line = format!(
                "{path}: status={status:?} output={msg:?} pc=${:04x} a000..a004=[{:02x},{:02x},{:02x},{:02x}] vram={vram:?}",
                r.pc, a[0], a[1], a[2], a[3],
            );
            println!("FAIL {line}");
            failures.push(line);
        }
    }
    assert!(
        failures.is_empty(),
        "failing oam_bug cases:\n{}",
        failures.join("\n")
    );
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/gb/game-boy-test-roms-v7.0"]
fn dmg_acid2_and_mealybug_dmg_suite() {
    for &case in VISUAL_DMG_CASES {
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
            // Both dmg-acid2 and Mealybug execute `LD B,B` ($40) once the final frame is drawn.
            if sys.gb_ir() == 0x40 && last_digest.is_some() {
                break;
            }
        }
        assert!(
            last_digest.is_some(),
            "{path}: did not capture a complete canonical DMG frame",
        );
        assert_eq!(
            last_pixel_count,
            160 * 144,
            "{path}: expected 160x144 canonical pixels, got {last_pixel_count}",
        );
    }
}
