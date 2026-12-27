// SPDX-License-Identifier: MPL-2.0
//! The public CLI must always go through retail firmware identification.

use std::{fs, process::Command};

#[test]
fn psx_cli_requires_verified_firmware_even_for_homebrew() {
    let dir = tempfile::tempdir().unwrap();
    let rom = dir.path().join("unidentified.bin");
    fs::write(&rom, vec![0; 524_288]).unwrap();
    let out = dir.path().join("out");
    let result = Command::new(env!("CARGO_BIN_EXE_top-run"))
        .args(["--psx", "--empty", "1", "--bios"])
        .arg(rom)
        .args(["--exe", "0", "test.exe", "--capture"])
        .arg(&out)
        .output()
        .unwrap();
    let error = String::from_utf8(result.stderr).unwrap();
    assert!(!result.status.success() && result.stdout.is_empty());
    assert!(error.contains("Unusable PlayStation firmware"), "{error}");
    assert!(error.contains("psx-bios-usa") && error.contains("SHA-1"));
    assert!(!out.exists());
}

#[test]
fn psx_cli_uses_the_disc_region_unless_overridden() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.iso");
    let mut iso = vec![0; 32 * 2048];
    let text = b"Licensed by Sony Computer Entertainment Inc.";
    iso[4 * 2048..][..text.len()].copy_from_slice(text);
    fs::write(&path, iso).unwrap();
    for (region, slot) in [
        (None, "psx-bios-japan"),
        (Some("europe"), "psx-bios-europe"),
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_top-run"));
        command
            .arg("--psx")
            .arg(&path)
            .args(["1", "--bios-dir"])
            .arg(dir.path());
        if let Some(region) = region {
            command.args(["--region", region]);
        }
        let result = command.output().unwrap();
        let error = String::from_utf8(result.stderr).unwrap();
        assert!(!result.status.success() && result.stdout.is_empty());
        assert!(error.contains("Missing PlayStation firmware"), "{error}");
        assert!(error.contains(slot), "{error}");
    }
}
