// SPDX-License-Identifier: MPL-2.0
//! Community Game Boy test-ROM integration suite gated on `$TOP_CORPUS_DIR`.
//!
//! References pinned SHA-1 digests from `corpus/testroms/gb.sha1` (bundle v7.0).
//! No copyrighted ROM or official boot ROM bytes are committed in this repo.
//! Run with:
//! `TOP_CORPUS_DIR=/path/to/corpus cargo test -p top-core --test gb_corpus -- --ignored --nocapture`

use std::{num::NonZeroU64, path::PathBuf};

use sha1::{Digest, Sha1};
use top_core::{
    Apply, Event, Flow, Inspect, Observer, Play, ProbeEvent, Rewind, RunOutcome, System, TableKind,
    Time,
    gb::{BootSource, Gb, GbConfig, GbExt, GbProfile},
};
use top_time::GbTimebase;

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const TICKS_PER_SEC: u64 = GbTimebase::TICKS_PER_SECOND;
const SLICE_TICKS: u64 = GbTimebase::FIELD;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Expected {
    Pass,
    Fail,
}

#[derive(Clone, Copy, Debug)]
struct MooneyeCase {
    path: &'static str,
    sha1: &'static str,
    profile: GbProfile,
    expected: Expected,
    timeout_secs: u64,
}

#[derive(Clone, Copy, Debug)]
struct BlarggCase {
    path: &'static str,
    sha1: &'static str,
    profile: GbProfile,
    timeout_secs: u64,
}

/// Mooneye acceptance tests compatible with the provisional DMG/MGB raster shell
/// (SHA-1 digests pinned in `corpus/testroms/gb.sha1` and R-SYS §8).
const MOONEYE_CASES: &[MooneyeCase] = &[
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/boot_regs-dmg0.gb",
        sha1: "b012003e889b1481550921f971dc37f29a41a6cc",
        profile: GbProfile::Dmg0,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/boot_regs-dmgABC.gb",
        sha1: "7f28c0c999387ed2dedf64ea6ee9adaf8207829f",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/boot_regs-dmgABC.gb",
        sha1: "7f28c0c999387ed2dedf64ea6ee9adaf8207829f",
        profile: GbProfile::Mgb,
        expected: Expected::Fail,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/boot_regs-mgb.gb",
        sha1: "dd3556edcbcdaec89f82262e884a484a96db8b4c",
        profile: GbProfile::Mgb,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/boot_regs-mgb.gb",
        sha1: "dd3556edcbcdaec89f82262e884a484a96db8b4c",
        profile: GbProfile::DmgB,
        expected: Expected::Fail,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/boot_hwio-dmgABCmgb.gb",
        sha1: "b06fd724af6e6e367799f2bbb3f373b333e8ee24",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/boot_hwio-dmgABCmgb.gb",
        sha1: "b06fd724af6e6e367799f2bbb3f373b333e8ee24",
        profile: GbProfile::Mgb,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/boot_div-dmg0.gb",
        sha1: "55bd242ddcbc0696e87046de8a272c65d414dc36",
        profile: GbProfile::Dmg0,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/boot_div-dmgABCmgb.gb",
        sha1: "feefc4c3f09c6319bc5449d402df78492e210530",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/boot_div-dmgABCmgb.gb",
        sha1: "feefc4c3f09c6319bc5449d402df78492e210530",
        profile: GbProfile::Mgb,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/bits/unused_hwio-GS.gb",
        sha1: "3d07a2740ad94f3f43eb63eeb277d0473f017cdf",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/bits/mem_oam.gb",
        sha1: "6ea6b125b0a814fec5f0df0a63364abfe4cd7852",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/if_ie_registers.gb",
        sha1: "9ac7208dd403d75e4555730ee3f357dac52a2524",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/interrupts/ie_push.gb",
        sha1: "323f71f7899cc97fc8630820c5e157bdab58ec4d",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/oam_dma/basic.gb",
        sha1: "2af2087fc7c8848fa2b477d0f6420759378aa8b5",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/oam_dma/reg_read.gb",
        sha1: "4a46992bf52344698556d6a13973399277094c70",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/oam_dma/sources-GS.gb",
        sha1: "1b9b75a9ad184a691ad9a5cac162f746d3320406",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/oam_dma_start.gb",
        sha1: "096e9405975efe21b36a9c30ae04bea452ec225f",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/oam_dma_restart.gb",
        sha1: "f6cb48ee0477cf9c16a5d78fdf62530d89ecb86f",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/oam_dma_timing.gb",
        sha1: "729c6739f22c40340eaab7a9957b248bde61c2b0",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/serial/boot_sclk_align-dmgABCmgb.gb",
        sha1: "f2a210757691743bbe38882063aefa3c4f95a639",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/timer/div_write.gb",
        sha1: "127ee3b2a3b4edaa4b46a8ef6b5ebbeccf8847d3",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/timer/rapid_toggle.gb",
        sha1: "ad900ea1c99bca556db5a90d6469365541fa2bdc",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/timer/tim00.gb",
        sha1: "37b7a82eb7b4f4413734af9a9142bf9019e2dd62",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/timer/tim00_div_trigger.gb",
        sha1: "3600345b830dcf3ded7f6bb43a0bdac0455d3ea4",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/timer/tim01.gb",
        sha1: "e86283737884fccc52335a6dae57a2e2ce425f42",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/timer/tim01_div_trigger.gb",
        sha1: "318594ef4cac61d5bc02a18bb98ccd27eabc1cc9",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/timer/tim10.gb",
        sha1: "865d70843cefeed1af3c25dea0bc7e55fe451862",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/timer/tim10_div_trigger.gb",
        sha1: "29d603fc2974782b17d96f092a8e0e5b395320d8",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/timer/tim11.gb",
        sha1: "2bc57881fcb4fdbbeafb5b9d2281fd4bbd78161d",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/timer/tim11_div_trigger.gb",
        sha1: "047b755707a3a4ed3fad690c75ea8165817b1e6c",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/timer/tima_reload.gb",
        sha1: "e9a7bc9bac13ca2bf394798f32786fa2063679b6",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/timer/tima_write_reloading.gb",
        sha1: "41fc4039f7567a41e255c6173efa45b977cf1941",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
    MooneyeCase {
        path: "mooneye-test-suite/acceptance/timer/tma_write_reloading.gb",
        sha1: "aaf56a661a0b2357478d0f6bd5f562c2ff6a7d97",
        profile: GbProfile::DmgB,
        expected: Expected::Pass,
        timeout_secs: 30,
    },
];

/// Blargg CPU & instruction-timing ROMs reporting via serial ASCII (Protocol A).
const BLARGG_CASES: &[BlarggCase] = &[
    BlarggCase {
        path: "blargg/cpu_instrs/individual/01-special.gb",
        sha1: "30def8804393401f7ea68a6a34d783966c69a6cf",
        profile: GbProfile::DmgB,
        timeout_secs: 15,
    },
    BlarggCase {
        path: "blargg/cpu_instrs/individual/02-interrupts.gb",
        sha1: "328c8bcae8ebc3ef5e4acac3d09f8a681ba75c6e",
        profile: GbProfile::DmgB,
        timeout_secs: 15,
    },
    BlarggCase {
        path: "blargg/cpu_instrs/cpu_instrs.gb",
        sha1: "a979a7321b63b8e744d75d6aa7866b1e00d43da8",
        profile: GbProfile::DmgB,
        timeout_secs: 60,
    },
    BlarggCase {
        path: "blargg/instr_timing/instr_timing.gb",
        sha1: "f740e20f3b916448395c795c8fdc0cc1848e7436",
        profile: GbProfile::DmgB,
        timeout_secs: 30,
    },
    BlarggCase {
        path: "blargg/halt_bug.gb",
        sha1: "00943776711ba2bb7f11683cf2446b026709b115",
        profile: GbProfile::DmgB,
        timeout_secs: 15,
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

/// Captures outgoing serial bytes (`SB` latched when `SC` is written with `$81`).
#[derive(Clone, Default)]
struct SerialSniffer {
    last_sb: u8,
    bytes: Vec<u8>,
}

impl Rewind for SerialSniffer {
    type Mark = (u8, usize);

    fn mark(&mut self) -> Self::Mark {
        (self.last_sb, self.bytes.len())
    }

    fn rewind(&mut self, &(sb, len): &Self::Mark) {
        self.last_sb = sb;
        self.bytes.truncate(len);
    }
}

impl Observer for SerialSniffer {
    type Reason = ();
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, event: &Event) {
        if let Event::Cycle {
            kind, addr, data, ..
        } = *event
        {
            if kind.is_write() {
                if addr == 0xff01 {
                    self.last_sb = data.to_le_bytes()[0];
                } else if addr == 0xff02 && (data & 0x81) == 0x81 {
                    self.bytes.push(self.last_sb);
                }
            }
        }
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
        Flow::Continue
    }
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/gb/game-boy-test-roms-v7.0"]
fn mooneye_dmg_mgb_core1_acceptance_suite() {
    let mut failures = Vec::new();
    for case in MOONEYE_CASES {
        let path = case.path;
        let profile = case.profile;
        let expected = case.expected;
        let rom = load_verified_rom(path, case.sha1);
        let mut sys = System::<Gb>::gb_power_on(
            GbConfig {
                profile,
                seed: 0x546f_7765_724f_6650,
                boot: BootSource::DeterministicHandover,
            },
            rom,
            None,
            INSTANCE,
        )
        .unwrap_or_else(|e| panic!("{path}: power_on failed: {e}"));

        let mut slot = sys.slot();
        let deadline = case.timeout_secs * TICKS_PER_SEC;
        let mut now = 0u64;
        let mut outcome: Option<Expected> = None;

        while now < deadline {
            now = now.saturating_add(SLICE_TICKS).min(deadline);
            assert_eq!(
                sys.run_until(&mut Play, Time::gb(now), &mut slot),
                RunOutcome::Reached(Time::gb(now))
            );
            // Mooneye protocol F executes `LD B, B` ($40) and then loops forever;
            // pass signature is B/C/D/E/H/L = 03/05/08/0D/15/22, fail is 42*6.
            let r = sys.gb_registers();
            let sig = [r.b, r.c, r.d, r.e, r.h, r.l];
            if sig == [3, 5, 8, 13, 21, 34] {
                outcome = Some(Expected::Pass);
                break;
            }
            if sig == [0x42; 6] {
                outcome = Some(Expected::Fail);
                break;
            }
        }

        if outcome == Some(expected) {
            println!("PASS {path} on {profile:?} ({expected:?})");
        } else {
            let r = sys.gb_registers();
            let vram = read_vram_text(&sys);
            let line = format!(
                "{path} on {profile:?}: expected {expected:?}, got {outcome:?} pc=${:04x} sig=[{:02x},{:02x},{:02x},{:02x},{:02x},{:02x}] div=${:04x} vram={vram:?}",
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
        "failing Mooneye cases:\n{}",
        failures.join("\n")
    );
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
    out
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/gb/game-boy-test-roms-v7.0"]
fn blargg_cpu_and_timing_serial_suite() {
    let mut failures = Vec::new();
    for case in BLARGG_CASES {
        let path = case.path;
        let timeout_secs = case.timeout_secs;
        let rom = load_verified_rom(path, case.sha1);
        let mut sys = System::<Gb>::gb_power_on(
            GbConfig {
                profile: case.profile,
                seed: 0x546f_7765_724f_6650,
                boot: BootSource::DeterministicHandover,
            },
            rom,
            None,
            INSTANCE,
        )
        .unwrap_or_else(|e| panic!("{path}: power_on failed: {e}"));

        let mut exec = Inspect::trace(SerialSniffer::default(), TableKind::Fast);
        let mut slot = sys.slot();
        let deadline = timeout_secs * TICKS_PER_SEC;
        let mut now = 0u64;
        let mut passed = false;
        let mut failed_early = false;

        while now < deadline {
            now = now.saturating_add(SLICE_TICKS * 4).min(deadline);
            assert_eq!(
                sys.run_until(&mut exec, Time::gb(now), &mut slot),
                RunOutcome::Reached(Time::gb(now))
            );
            let text = String::from_utf8_lossy(&exec.obs.bytes);
            if text.contains("Passed") {
                passed = true;
                break;
            }
            if text.contains("Failed") {
                failed_early = true;
                break;
            }
            if exec.obs.bytes.is_empty() {
                let vram = read_vram_text(&sys);
                if vram.contains("Passed") {
                    passed = true;
                    break;
                }
                if vram.contains("Failed") {
                    failed_early = true;
                    break;
                }
            }
        }

        let text = String::from_utf8_lossy(&exec.obs.bytes).into_owned();
        if passed {
            println!("PASS {path}");
        } else {
            let vram = read_vram_text(&sys);
            let line = format!(
                "{path} (failed_early={failed_early}, timeout={timeout_secs}s): serial={text:?} vram={vram:?}",
            );
            println!("FAIL {line}");
            failures.push(line);
        }
    }
    assert!(
        failures.is_empty(),
        "failing Blargg cases:\n{}",
        failures.join("\n")
    );
}
