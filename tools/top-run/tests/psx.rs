// SPDX-License-Identifier: MPL-2.0
//! Console starts require retail firmware identification. Import is offline.

use std::{fs, process::Command};

#[test]
fn psx_cli_imports_a_card_by_contents_and_prints_its_unit_id() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("my card.mcr");
    let saves = dir.path().join("save folder");
    let mut file = vec![0; 64 + 131_072];
    file[..4].copy_from_slice(b"VgsM");
    file[64..66].copy_from_slice(b"MC");
    file[64 + 127] = 0x0e;
    file[64 + 131_071] = 0xaa;
    fs::write(&source, &file).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_top-run"))
        .args(["--psx", "--import-card"])
        .arg(&source)
        .arg("--saves")
        .arg(&saves)
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    let log = String::from_utf8(result.stdout).unwrap();
    let id = log.trim_end().strip_prefix("psx card=").unwrap();
    let choice = top_runtime::save_units::Choice::parse(Some(id)).unwrap();
    assert_eq!(choice.text().as_deref(), Some(id));
    let imported_card = saves.join(format!("psx-card-{id}.mcr"));
    assert_eq!(fs::read(imported_card).unwrap(), &file[64..]);
    assert_eq!(fs::read(source).unwrap(), file);
}

#[test]
fn psx_cli_refuses_incomplete_cards_and_mixed_commands_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("card.mcd");
    let saves = dir.path().join("saves");
    for (length, extra) in [(131_071, false), (131_072, true)] {
        fs::write(&source, vec![0; length]).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_top-run"));
        command
            .args(["--psx", "--import-card"])
            .arg(&source)
            .arg("--saves")
            .arg(&saves);
        if extra {
            command.args(["--empty", "1", "--bios", "unused"]);
        }
        let result = command.output().unwrap();
        assert!(!result.status.success() && result.stdout.is_empty());
        let error = String::from_utf8(result.stderr).unwrap();
        let expected = if extra {
            "--import-card"
        } else {
            "complete PlayStation memory card"
        };
        assert!(error.contains(expected), "{error}");
        assert!(!saves.exists());
    }
}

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
    assert!(
        error.contains("psx retail (north-america) firmware"),
        "{error}"
    );
    assert!(error.contains("wrong image for psx-bios-usa"), "{error}");
    assert!(error.contains("SHA-1"), "{error}");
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
        assert!(
            error.contains("psx retail") && error.contains("missing"),
            "{error}"
        );
        assert!(error.contains(slot), "{error}");
    }
}
