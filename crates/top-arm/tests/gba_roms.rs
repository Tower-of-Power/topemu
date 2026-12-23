// SPDX-License-Identifier: MPL-2.0
//! Opt-in CPU ROM gates for the headless GBA runner, the `gba-rom-runner`
//! example of `top-session`. Its path comes from `TOP_GBA_ROM_RUNNER`. It runs
//! each ROM until its pass screen, given by hash, or a clock limit, and writes
//! exactly PASS on success. `ARMWrestler` has a menu and stays a manual check.
//! Media come from `TOP_CORPUS_DIR/testroms/gba` and must match the pinned hashes.

use std::path::PathBuf;
use std::process::Command;

const MAX_CLOCKS: &str = "260000000"; // FuzzARM needs about 14 seconds.
/// "All tests passed" of jsmolka's suite, as RGB888.
const JSMOLKA: &str = "e33384104712250daf9c599ef59680eadf88c9e111f81a4d4de8d7a6b15be21b";
/// "End of testing" of `FuzzARM`, which stops at the first failure instead.
const FUZZARM: &str = "4de28e887c65cf4c8dd5662a3a0b4d26f335568db280ace412cc3fb8cb9cfa2e";

#[test]
fn pinned_gba_cpu_test_roms() {
    let Some(corpus) = std::env::var_os("TOP_CORPUS_DIR").map(PathBuf::from) else {
        eprintln!("skipping GBA test ROMs: TOP_CORPUS_DIR is unset");
        return;
    };
    let Some(runner) = std::env::var_os("TOP_GBA_ROM_RUNNER") else {
        eprintln!("skipping GBA test ROMs: TOP_GBA_ROM_RUNNER is unset");
        return;
    };
    let mut count = 0;
    for line in include_str!("../../../corpus/testroms/gba.sha256").lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let (hash, name) = line.split_once("  ").unwrap();
        let pass = match name {
            "jsmolka/arm/arm.gba" | "jsmolka/thumb/thumb.gba" => JSMOLKA,
            _ if name.starts_with("fuzzarm/") => FUZZARM,
            _ => continue,
        };
        let path = corpus.join("testroms/gba").join(name);
        if !path.is_file() {
            eprintln!("skipping absent {name}");
            continue;
        }
        let digest = Command::new("sha256sum").arg(&path).output().unwrap();
        assert!(digest.status.success(), "could not hash {name}");
        let digest = String::from_utf8(digest.stdout).unwrap();
        assert_eq!(digest.split_whitespace().next(), Some(hash), "{name}");
        let result = Command::new(&runner)
            .arg(&path)
            .args([MAX_CLOCKS, "--expect", pass])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{name} did not complete successfully"
        );
        assert_eq!(
            String::from_utf8(result.stdout).unwrap().trim(),
            "PASS",
            "{name}"
        );
        count += 1;
    }
    if count == 0 {
        eprintln!("skipping GBA test ROMs: no matching pinned files");
    }
}
