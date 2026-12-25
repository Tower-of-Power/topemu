// SPDX-License-Identifier: MPL-2.0
use std::{fs, num::NonZeroU64, process::Command};

use top_core::{Board, Inspect, RunOutcome, S32x, Silent, System, TableKind, Time};

#[test]
fn disabled_save_does_not_overwrite_an_existing_file() {
    let dir = std::env::temp_dir().join(format!("top-run-disabled-save-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let rom_path = dir.join("synthetic.bin");
    let save_path = dir.join("existing.sram");
    let mut rom = vec![0; 0x200];
    rom[0x1b0..0x1b2].copy_from_slice(b"FL");
    fs::write(&rom_path, rom).unwrap();
    fs::write(&save_path, [0x42; 128]).unwrap();

    let result = Command::new(env!("CARGO_BIN_EXE_top-run"))
        .arg(&rom_path)
        .arg("0")
        .arg("--sram-in")
        .arg(&save_path)
        .arg("--sram-out")
        .arg(&save_path)
        .output();
    let save = fs::read(&save_path);
    fs::remove_dir_all(&dir).unwrap();

    let result = result.unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{stderr}");
    assert!(stderr.contains("Saves disabled."), "{stderr}");
    assert_eq!(save.unwrap(), [0x42; 128]);
}

#[test]
fn cli_play_matches_exact_at_seeded_cuts() {
    // MD reset vectors followed by a branch to itself. No firmware is needed.
    let mut rom = vec![0; 512];
    rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xfc, 0, 0, 1, 0]);
    rom[0x100..0x102].copy_from_slice(&[0x60, 0xfe]);
    let dir = std::env::temp_dir().join(format!("top-run-serial-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("loop.32x");
    fs::write(&path, &rom).unwrap();
    for pal in [false, true] {
        let board = Board {
            pal,
            ..Board::EARLY_NTSC
        };
        let mut exact = System::<S32x>::power_on_serial(
            board,
            rom.clone().into_boxed_slice(),
            Box::new([]),
            NonZeroU64::MIN,
        )
        .unwrap();
        let mut recovery = exact.slot();
        let mut inspect = Inspect::trace(Silent, TableKind::Exact);
        let (mut scratch, mut cache) = exact.hash_tools();
        let mut seed = 0x4e01_u32;
        let mut ticks = 0;
        for _ in 0..4 {
            let at = Time::md(ticks);
            assert_eq!(
                exact.run_until(&mut inspect, at, &mut recovery),
                RunOutcome::Reached(at)
            );
            let expected = exact.state_hash(&mut scratch, &mut cache).unwrap();
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_top-run"));
            cmd.arg("--32x").arg(&path).arg(ticks.to_string());
            if pal {
                cmd.arg("--pal");
            }
            let result = cmd.output().unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            assert_eq!(
                String::from_utf8(result.stdout).unwrap(),
                format!("32x cut={ticks} state={expected:016x}\n")
            );
            #[cfg(feature = "serial-measurement")]
            {
                let counted = cmd.arg("--measure-json").output().unwrap();
                assert!(
                    counted.status.success(),
                    "{}",
                    String::from_utf8_lossy(&counted.stderr)
                );
                let report: serde_json::Value = serde_json::from_slice(&counted.stdout).unwrap();
                assert_eq!(report["state_hash"], format!("{expected:016x}"));
                assert_eq!(report["records"], "full");
                // The summary is the same report without the raw records.
                let mut brief = Command::new(env!("CARGO_BIN_EXE_top-run"));
                brief.arg("--32x").arg(&path).arg(ticks.to_string());
                if pal {
                    brief.arg("--pal");
                }
                let brief = brief.arg("--measure-summary").output().unwrap();
                assert!(brief.status.success());
                let brief: serde_json::Value = serde_json::from_slice(&brief.stdout).unwrap();
                assert_eq!(brief["records"], "summary");
                assert_eq!(brief["histograms"], report["histograms"]);
                assert_eq!(brief["open_work"], report["open_work"]);
                for (short, full) in brief["frames"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .zip(report["frames"].as_array().unwrap())
                {
                    assert!(short.get("windows").is_none() && short.get("groups").is_none());
                    for (key, value) in short.as_object().unwrap() {
                        assert_eq!(value, &full[key], "{key}");
                    }
                }
                for frame in report["frames"].as_array().unwrap() {
                    for window in frame["windows"].as_array().unwrap() {
                        // With the SH pair held, only cartridge arbitration and
                        // the 32X VDP / receiver raster calendar publish a
                        // finite X floor.
                        let allowed = u64::from(
                            top_core::measurement::Bound::CART
                                | top_core::measurement::Bound::DEVICE,
                        );
                        let causes = window["x_causes"].as_u64().unwrap();
                        if window["x"].is_null() {
                            assert_eq!(causes, 0);
                        } else {
                            assert_ne!(causes, 0);
                            assert_eq!(causes & !allowed, 0, "x_causes={causes:#x}");
                        }
                    }
                }
            }
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ticks += 1 + u64::from(seed >> 22);
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cli_strict_reports_the_reset_pin() {
    let dir = std::env::temp_dir().join(format!("top-run-strict-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("reset.32x");
    let mut rom = vec![0; 512];
    rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xfc, 0, 0, 1, 0]);
    // A RESET instruction's pin has its own unresolved adapter response.
    rom[0x100..0x104].copy_from_slice(&[0x4e, 0x70, 0x60, 0xfe]);
    fs::write(&path, &rom).unwrap();
    let strict = Command::new(env!("CARGO_BIN_EXE_top-run"))
        .arg("--32x")
        .arg(path)
        .args(["20000", "--strict"])
        .output()
        .unwrap();
    assert!(!strict.status.success());
    assert!(
        String::from_utf8(strict.stderr)
            .unwrap()
            .contains("U-0322 ResetPin(true)")
    );
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(feature = "serial-measurement")]
#[test]
#[ignore = "requires testroms/x32/build.sh fixtures"]
fn boot_comm_measurements_match_unobserved_play() {
    let dir = std::path::PathBuf::from(std::env::var_os("TOP_X32_FIXTURE_DIR").unwrap());
    let run = |measured| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_top-run"));
        cmd.arg("--32x")
            .arg(dir.join("md-cart.bin"))
            .arg("18000")
            .arg("--synthetic-boot")
            .arg(&dir);
        if measured {
            cmd.arg("--measure-json");
        }
        let output = cmd.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    let report: serde_json::Value = serde_json::from_str(&run(true)).unwrap();
    let frame = &report["frames"][0];
    assert_eq!(
        run(false),
        format!(
            "32x cut=18000 state={}\n",
            frame["state_hash"].as_str().unwrap()
        )
    );
    assert!(
        frame["groups"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| !g["replies"].as_array().unwrap().is_empty())
    );
    let work = frame["windows"]
        .as_array()
        .unwrap()
        .iter()
        .chain(frame["groups"].as_array().unwrap())
        .map(|r| &r["work"])
        .collect::<Vec<_>>();
    for master in [0, 3, 4] {
        assert!(
            work.iter()
                .any(|w| w["steps"][master].as_u64().unwrap() > 0)
        );
        assert!(
            work.iter()
                .any(|w| w["external_cycles"][master].as_u64().unwrap() > 0)
        );
    }
    assert_eq!(
        work.iter()
            .map(|w| w["vdp_dots"].as_u64().unwrap())
            .sum::<u64>(),
        600
    );
    assert_eq!(
        work.iter()
            .map(|w| w["fm_samples"].as_u64().unwrap())
            .sum::<u64>(),
        18000 / 126
    );
}
