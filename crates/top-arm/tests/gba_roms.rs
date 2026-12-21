// SPDX-License-Identifier: MPL-2.0
//! Opt-in CPU ROM gates for a headless GBA board runner. The runner path
//! comes from `TOP_GBA_ROM_RUNNER`. It receives the ROM path and the maximum
//! number of GBA clocks, must stop at a pass/fail screen or that deadline,
//! and writes exactly PASS on success. A zero exit without PASS fails.
//! Media come from `TOP_CORPUS_DIR/testroms/gba` and must match the pinned hashes.

use std::path::PathBuf;
use std::process::Command;

const MAX_CLOCKS: &str = "167772160"; // Ten emulated seconds.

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
        if !matches!(name, "jsmolka/arm/arm.gba" | "jsmolka/thumb/thumb.gba")
            && !name.starts_with("armwrestler/")
            && !name.starts_with("fuzzarm/")
        {
            continue;
        }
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
            .arg(MAX_CLOCKS)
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
