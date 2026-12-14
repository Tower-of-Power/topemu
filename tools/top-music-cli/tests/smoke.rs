// SPDX-License-Identifier: MPL-2.0
use std::{fs, path::PathBuf, process::Command, time::SystemTime};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let nonce = SystemTime::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let path =
            std::env::temp_dir().join(format!("top-music-cli-{}-{nonce}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn export_rom_region_and_atomic_replacement() {
    let scratch = Scratch::new();
    let input = scratch.0.join("song.topsong");
    let output = scratch.0.join("song.bin");
    let fixture = include_str!("../../../crates/top-music/tests/fixtures/groove.topsong");
    fs::write(
        &input,
        format!("{fixture}\n[ext.metadata]\ntitle = \"A Groove-2\"\n"),
    )
    .unwrap();
    let run = |flags: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_top-music"))
            .arg("export")
            .arg(&input)
            .arg("--rom")
            .arg(&output)
            .args(flags)
            .output()
            .unwrap()
    };

    fs::write(&output, "old output").unwrap();
    let result = run(&["--subsong", "0", "--region", "pal"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let pal = fs::read(&output).unwrap();
    assert_eq!(&pal[0x100..0x110], b"SEGA MEGA DRIVE ");
    assert!(pal[0x120..0x150].starts_with(b"A GROOVE-2"));
    assert_eq!(&pal[0x120..0x150], &pal[0x150..0x180]);
    assert_eq!(&pal[0x1f0..0x1f2], b"E ");
    let end = u32::from_be_bytes(pal[0x1a4..0x1a8].try_into().unwrap());
    assert_eq!(end as usize + 1, pal.len());
    assert_eq!(pal.len() % 2, 0);
    let sum = pal[0x200..].chunks_exact(2).fold(0_u16, |sum, word| {
        sum.wrapping_add(u16::from_be_bytes([word[0], word[1]]))
    });
    assert_eq!(sum.to_be_bytes(), pal[0x18e..0x190]);
    assert!(pal[0x4000..].starts_with(b"SPDX-License-Identifier: 0BSD"));
    assert!(run(&["--region", "pal"]).status.success());
    assert_eq!(fs::read(&output).unwrap(), pal);
    assert!(!run(&["--subsong", "1"]).status.success());
    assert!(!run(&["--region", "wrong"]).status.success());
    assert_eq!(fs::read(&output).unwrap(), pal);
    assert!(run(&[]).status.success());
    let ntsc = fs::read(output).unwrap();
    assert_eq!(&ntsc[0x1f0..0x1f2], b"JU");
    assert_ne!(&pal[0x8000..], &ntsc[0x8000..]);
    assert_eq!(fs::read_dir(scratch.0.as_path()).unwrap().count(), 2);
}

#[test]
fn check_and_render_a_fixture_with_stems() {
    let scratch = Scratch::new();
    let work = &scratch.0;
    let input = work.join("input song.topsong");
    fs::write(
        &input,
        include_str!("../../../crates/top-music/tests/fixtures/groove.topsong"),
    )
    .unwrap();
    let cli = env!("CARGO_BIN_EXE_top-music");

    let check = Command::new(cli).arg("check").arg(&input).output().unwrap();
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    let diagnostics = String::from_utf8(check.stdout).unwrap();
    assert!(diagnostics.contains("budget:"));
    assert!(diagnostics.contains("conflicts: none"));
    assert!(diagnostics.contains("loop point: field 8"));

    let wav = work.join("mix.wav");
    let stems = work.join("stems");
    let render = Command::new(cli)
        .arg("render")
        .arg(&input)
        .arg("-o")
        .arg(&wav)
        .args([
            "--subsong",
            "0",
            "--rate",
            "44100",
            "--loops",
            "2",
            "--fade-ms",
            "5",
        ])
        .arg("--stems")
        .arg(&stems)
        .output()
        .unwrap();
    assert!(
        render.status.success(),
        "{}",
        String::from_utf8_lossy(&render.stderr)
    );
    let mix = fs::read(&wav).unwrap();
    assert_eq!(&mix[..4], b"RIFF");
    assert_eq!(&mix[24..28], &44_100_u32.to_le_bytes());
    assert_eq!(fs::read_dir(&stems).unwrap().count(), 11);
    for stem in ["fm1", "fm6", "dac", "psg1", "psg3", "noise"] {
        let stem = fs::read(stems.join(format!("{stem}.wav"))).unwrap();
        assert_eq!(&stem[..4], b"RIFF");
        assert_eq!(mix.len(), stem.len());
    }

    let invalid = Command::new(cli)
        .arg("render")
        .arg(&input)
        .arg("-o")
        .arg(&wav)
        .args(["--loops", "0"])
        .output()
        .unwrap();
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("--loops"));
    assert_eq!(fs::read(wav).unwrap(), mix);
}

#[test]
fn export_formats_and_cli_validation() {
    let scratch = Scratch::new();
    let input = scratch.0.join("fixture.topsong");
    fs::write(
        &input,
        include_str!("../../../crates/top-music/tests/fixtures/dac.topsong"),
    )
    .unwrap();
    let cli = env!("CARGO_BIN_EXE_top-music");
    let help = Command::new(cli)
        .args(["render", "--help"])
        .output()
        .unwrap();
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("top-music render"));

    for (flag, filename, magic) in [
        ("--vgm", "out.vgm", b"Vgm ".as_slice()),
        ("--vgz", "out.vgz", &[0x1f, 0x8b]),
    ] {
        let path = scratch.0.join(filename);
        fs::write(&path, "old output").unwrap();
        let exported = Command::new(cli)
            .arg("export")
            .arg(&input)
            .arg(flag)
            .arg(&path)
            .args(["--subsong", "0"])
            .output()
            .unwrap();
        assert!(
            exported.status.success(),
            "{}",
            String::from_utf8_lossy(&exported.stderr)
        );
        let bytes = fs::read(&path).unwrap();
        assert!(bytes.starts_with(magic));

        let failed = Command::new(cli)
            .arg("export")
            .arg(&input)
            .arg(flag)
            .arg(&path)
            .args(["--subsong", "999"])
            .output()
            .unwrap();
        assert!(!failed.status.success());
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
    for (command, args, expected) in [
        ("export", vec!["--vgm", "a", "--vgz", "b"], "exactly one"),
        (
            "export",
            vec!["--vgm", "a", "--vgm", "b"],
            "duplicate option --vgm",
        ),
        ("render", vec!["--unknown"], "unknown option --unknown"),
        (
            "render",
            vec!["--rate", "48000", "--rate"],
            "duplicate option --rate",
        ),
    ] {
        let failed = Command::new(cli)
            .current_dir(&scratch.0)
            .arg(command)
            .arg(&input)
            .args(args)
            .output()
            .unwrap();
        assert!(!failed.status.success());
        assert!(String::from_utf8_lossy(&failed.stderr).contains(expected));
    }
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 3);
}

#[test]
fn export_homebrew_package() {
    let scratch = Scratch::new();
    let input = scratch.0.join("fixture.topsong");
    fs::write(
        &input,
        include_str!("../../../crates/top-music/tests/fixtures/groove.topsong"),
    )
    .unwrap();
    let package = scratch.0.join("package");
    let export = |reserve| {
        Command::new(env!("CARGO_BIN_EXE_top-music"))
            .arg("export")
            .arg(&input)
            .arg("--package")
            .arg(&package)
            .args(["--region", "pal", "--host-reserve", reserve])
            .output()
            .unwrap()
    };
    assert!(!export("588").status.success());
    assert!(!package.exists());
    let output = export("4");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read_dir(&package).unwrap().count(), 9);
    assert!(
        fs::read(package.join("song.bin"))
            .unwrap()
            .starts_with(b"TS\x01\x00")
    );
    assert!(
        fs::read_to_string(package.join("README.md"))
            .unwrap()
            .contains("PAL with a host reserve of 4 slots")
    );
    assert!(
        fs::read_to_string(package.join("topsound.h"))
            .unwrap()
            .contains("topsound_load_song")
    );
    assert!(
        fs::read_to_string(package.join("LICENSE"))
            .unwrap()
            .contains("Permission to use")
    );
}

#[test]
fn midi_export_and_import_round_trip() {
    let scratch = Scratch::new();
    let input = scratch.0.join("groove.topsong");
    fs::write(
        &input,
        include_str!("../../../crates/top-music/tests/fixtures/groove.topsong"),
    )
    .unwrap();
    let cli = env!("CARGO_BIN_EXE_top-music");
    let midi = scratch.0.join("out.mid");
    let exported = Command::new(cli)
        .arg("export")
        .arg(&input)
        .arg("--midi")
        .arg(&midi)
        .args(["--subsong", "0", "--loops", "2"])
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    assert!(fs::read(&midi).unwrap().starts_with(b"MThd"));

    let imported = scratch.0.join("imported.topsong");
    let result = Command::new(cli)
        .arg("import-midi")
        .arg(&midi)
        .arg("-o")
        .arg(&imported)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(String::from_utf8_lossy(&result.stdout).contains("notes_imported="));
    let check = Command::new(cli)
        .arg("check")
        .arg(&imported)
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );

    let sms = scratch.0.join("sms.topsong");
    let result = Command::new(cli)
        .arg("import-midi")
        .arg(&midi)
        .arg("-o")
        .arg(&sms)
        .args([
            "--target",
            "sms",
            "--profile",
            "sms-pal",
            "--speed",
            "3",
            "--rows",
            "32",
        ])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(
        Command::new(cli)
            .arg("check")
            .arg(&sms)
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[test]
fn xgm_export_formats() {
    let scratch = Scratch::new();
    let input = scratch.0.join("groove.topsong");
    fs::write(
        &input,
        include_str!("../../../crates/top-music/tests/fixtures/groove.topsong"),
    )
    .unwrap();
    let cli = env!("CARGO_BIN_EXE_top-music");
    for (flag, filename, magic) in [
        ("--xgm", "out.xgm", b"XGM ".as_slice()),
        ("--xgz", "out.xgz", &[0x1f, 0x8b]),
        ("--xgm2", "out.xgm2", b"XGM2".as_slice()),
    ] {
        let path = scratch.0.join(filename);
        let exported = Command::new(cli)
            .arg("export")
            .arg(&input)
            .arg(flag)
            .arg(&path)
            .args(["--subsong", "0"])
            .output()
            .unwrap();
        assert!(
            exported.status.success(),
            "{} {}",
            flag,
            String::from_utf8_lossy(&exported.stderr)
        );
        assert!(fs::read(&path).unwrap().starts_with(magic), "{flag}");
    }
}

#[test]
fn echo_export_bundle_and_pcm_rate() {
    let scratch = Scratch::new();
    let cli = env!("CARGO_BIN_EXE_top-music");
    // The groove fixture's PSG arpeggio macro has no `.eef` equivalent,
    // so the Echo variant drops that one macro block.
    let groove = include_str!("../../../crates/top-music/tests/fixtures/groove.topsong")
        .replace("[instruments.02.macros.arp]\nvalues = [0, 7, 0]\n", "");
    assert!(!groove.contains("macros.arp"));
    let input = scratch.0.join("groove.topsong");
    fs::write(&input, &groove).unwrap();
    let dir = scratch.0.join("echo-groove");
    let exported = Command::new(cli)
        .arg("export")
        .arg(&input)
        .arg("--echo")
        .arg(&dir)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    assert!(dir.join("song.esf").is_file());
    assert!(dir.join("00.eif").is_file());
    assert!(dir.join("01.eef").is_file());
    let again = Command::new(cli)
        .arg("export")
        .arg(&input)
        .arg("--echo")
        .arg(&dir)
        .output()
        .unwrap();
    assert!(!again.status.success());
    assert!(String::from_utf8_lossy(&again.stderr).contains("already exists"));

    // One-shot (non-looping) DAC variant without the PSG arpeggio macro:
    // without an explicit PCM rate Echo must refuse (U-0923).
    let dac = include_str!("../../../crates/top-music/tests/fixtures/dac.topsong")
        .replace("loop = { start = 1, end = 7 }\n", "")
        .replace("[instruments.02.macros.arp]\nvalues = [0, 7, 0]\n", "");
    assert!(!dac.contains("loop =") && !dac.contains("macros.arp"));
    let dac_input = scratch.0.join("dac.topsong");
    fs::write(&dac_input, &dac).unwrap();
    let dac_dir = scratch.0.join("echo-dac");
    let refused = Command::new(cli)
        .arg("export")
        .arg(&dac_input)
        .arg("--echo")
        .arg(&dac_dir)
        .output()
        .unwrap();
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("U-0923"));
    assert!(!dac_dir.exists());
    let exported = Command::new(cli)
        .arg("export")
        .arg(&dac_input)
        .arg("--echo")
        .arg(&dac_dir)
        .args(["--echo-pcm-rate", "10250"])
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    assert!(dac_dir.join("song.esf").is_file());
    assert!(dac_dir.join("00.ewf").is_file());
}

#[test]
fn patch_export_and_import_round_trip() {
    let scratch = Scratch::new();
    let input = scratch.0.join("groove.topsong");
    fs::write(
        &input,
        include_str!("../../../crates/top-music/tests/fixtures/groove.topsong"),
    )
    .unwrap();
    let cli = env!("CARGO_BIN_EXE_top-music");
    for (extension, expected_len) in [("tfi", 42_usize), ("vgi", 43), ("eif", 29), ("y12", 128)] {
        let patch = scratch.0.join(format!("patch.{extension}"));
        let mut command = Command::new(cli);
        command
            .arg("patch")
            .arg("export")
            .arg(&input)
            .arg("--instrument")
            .arg(if extension == "y12" { "0x01" } else { "1" })
            .arg("-o")
            .arg(&patch);
        if extension == "y12" {
            command.args(["--name", "TestPatch", "--dumper", "Me", "--game", "Game"]);
        }
        let exported = command.output().unwrap();
        assert!(
            exported.status.success(),
            "{extension}: {}",
            String::from_utf8_lossy(&exported.stderr)
        );
        assert_eq!(fs::read(&patch).unwrap().len(), expected_len, "{extension}");

        let imported = scratch.0.join(format!("imported.{extension}.topsong"));
        let result = Command::new(cli)
            .arg("patch")
            .arg("import")
            .arg(&patch)
            .arg(&input)
            .arg("-o")
            .arg(&imported)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{extension}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(String::from_utf8_lossy(&result.stdout).contains("imported instrument 0x00"));
        let text = fs::read_to_string(&imported).unwrap();
        assert!(text.contains("[instruments.00]"), "{extension}");
        assert!(
            Command::new(cli)
                .arg("check")
                .arg(&imported)
                .output()
                .unwrap()
                .status
                .success(),
            "{extension}"
        );
    }
}

#[test]
#[allow(clippy::too_many_lines)] // The validation table stays in one place.
fn new_flag_validation() {
    let scratch = Scratch::new();
    let input = scratch.0.join("groove.topsong");
    fs::write(
        &input,
        include_str!("../../../crates/top-music/tests/fixtures/groove.topsong"),
    )
    .unwrap();
    let cli = env!("CARGO_BIN_EXE_top-music");
    let cases: Vec<(Vec<String>, &str)> = vec![
        (
            vec![
                "export".into(),
                input.to_string_lossy().into_owned(),
                "--midi".into(),
                "a.mid".into(),
                "--xgm".into(),
                "b.xgm".into(),
            ],
            "exactly one",
        ),
        (
            vec![
                "export".into(),
                input.to_string_lossy().into_owned(),
                "--vgm".into(),
                "a.vgm".into(),
                "--loops".into(),
                "2".into(),
            ],
            "--loops requires --midi",
        ),
        (
            vec![
                "export".into(),
                input.to_string_lossy().into_owned(),
                "--vgm".into(),
                "a.vgm".into(),
                "--echo-pcm-rate".into(),
                "8000".into(),
            ],
            "--echo-pcm-rate requires --echo",
        ),
        (
            vec![
                "export".into(),
                input.to_string_lossy().into_owned(),
                "--midi".into(),
                "a.mid".into(),
                "--region".into(),
                "pal".into(),
            ],
            "--region",
        ),
        (
            vec![
                "export".into(),
                input.to_string_lossy().into_owned(),
                "--midi".into(),
                "a.mid".into(),
                "--host-reserve".into(),
                "4".into(),
            ],
            "--host-reserve requires --package",
        ),
        (
            vec![
                "export".into(),
                input.to_string_lossy().into_owned(),
                "--midi".into(),
                "a.mid".into(),
                "--loops".into(),
                "256".into(),
            ],
            "--loops",
        ),
        (
            vec![
                "patch".into(),
                "export".into(),
                input.to_string_lossy().into_owned(),
                "--instrument".into(),
                "1".into(),
                "-o".into(),
                "p.tfi".into(),
                "--name".into(),
                "Nope".into(),
            ],
            "--name",
        ),
        (
            vec![
                "patch".into(),
                "export".into(),
                input.to_string_lossy().into_owned(),
                "--instrument".into(),
                "1".into(),
                "-o".into(),
                "p.xyz".into(),
            ],
            "unknown patch format",
        ),
        (
            vec![
                "patch".into(),
                "export".into(),
                input.to_string_lossy().into_owned(),
                "--instrument".into(),
                "2".into(),
                "-o".into(),
                "p.tfi".into(),
            ],
            "not an FM instrument",
        ),
        (
            vec![
                "patch".into(),
                "import".into(),
                "p.xyz".into(),
                input.to_string_lossy().into_owned(),
                "-o".into(),
                "out.topsong".into(),
            ],
            "unknown patch format",
        ),
    ];
    for (args, expected) in cases {
        let failed = Command::new(cli)
            .current_dir(&scratch.0)
            .args(&args)
            .output()
            .unwrap();
        assert!(!failed.status.success(), "{args:?}");
        assert!(
            String::from_utf8_lossy(&failed.stderr).contains(expected),
            "{args:?}: {}",
            String::from_utf8_lossy(&failed.stderr)
        );
    }
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
}
