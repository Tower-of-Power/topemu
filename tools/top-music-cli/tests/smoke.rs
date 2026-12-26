// SPDX-License-Identifier: MPL-2.0
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        // Tests share one process and may start within one clock tick.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("top-music-cli-{}-{serial}", std::process::id()));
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
fn export_ngcd_homebrew_package() {
    let scratch = Scratch::new();
    let input = scratch.0.join("ngcd.topsong");
    fs::write(
        &input,
        include_str!("../../../crates/top-music/tests/fixtures/ngcd.topsong"),
    )
    .unwrap();
    let cli = env!("CARGO_BIN_EXE_top-music");
    let package = scratch.0.join("ngcd-package");

    // NGCD has only the ngcd-v1 profile, so --region is rejected.
    let refused = Command::new(cli)
        .arg("export")
        .arg(&input)
        .arg("--package")
        .arg(&package)
        .args(["--region", "pal"])
        .output()
        .unwrap();
    assert!(!refused.status.success());
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("ngcd-v1"),
        "{}",
        String::from_utf8_lossy(&refused.stderr)
    );
    assert!(!package.exists());

    // Standalone disc export remains gated on U-0922.
    let rom = scratch.0.join("ngcd.bin");
    let refused = Command::new(cli)
        .arg("export")
        .arg(&input)
        .arg("--rom")
        .arg(&rom)
        .output()
        .unwrap();
    assert!(!refused.status.success());
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("U-0922"),
        "{}",
        String::from_utf8_lossy(&refused.stderr)
    );
    assert!(!rom.exists());

    let exported = Command::new(cli)
        .arg("export")
        .arg(&input)
        .arg("--package")
        .arg(&package)
        .args(["--subsong", "0"])
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let mut names: Vec<String> = fs::read_dir(&package)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "LICENSE",
            "README.md",
            "loader.bin",
            "loader.s",
            "pcm.bin",
            "player.s",
            "topsound_ngcd.h",
            "topsound_ngcd.inc",
            "z80.bin",
        ]
    );
    for name in ["z80.bin", "loader.bin", "pcm.bin", "player.s", "loader.s"] {
        assert!(!fs::read(package.join(name)).unwrap().is_empty(), "{name}");
    }
    assert_eq!(
        &fs::read(package.join("z80.bin")).unwrap()[0x100..0x102],
        &0x0200_u16.to_le_bytes()
    );
    let readme = fs::read_to_string(package.join("README.md")).unwrap();
    assert!(readme.contains("U-0922"), "{readme}");
    assert!(readme.contains("SPDX-License-Identifier: 0BSD"), "{readme}");
    let license = fs::read_to_string(package.join("LICENSE")).unwrap();
    assert!(license.contains("SPDX-License-Identifier: 0BSD"));
    assert!(license.contains("Permission to use"));
    assert!(
        fs::read_to_string(package.join("topsound_ngcd.h"))
            .unwrap()
            .contains("topsound_ngcd_load_pcm")
    );
    assert!(
        fs::read_to_string(package.join("topsound_ngcd.inc"))
            .unwrap()
            .contains("TOPSOUND_NGCD_LOAD_PCM")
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

fn assert_fm_fields_match(
    extension: &str,
    got: &top_music::FmInstrument,
    src: &top_music::FmInstrument,
) {
    assert_eq!(got.algorithm, src.algorithm, "{extension}");
    assert_eq!(got.feedback, src.feedback, "{extension}");
    for (op_idx, (got_op, src_op)) in got.operators.iter().zip(&src.operators).enumerate() {
        assert_eq!(got_op.tl, src_op.tl, "{extension} op {op_idx}");
        assert_eq!(
            got_op.multiplier, src_op.multiplier,
            "{extension} op {op_idx}"
        );
        assert_eq!(got_op.attack, src_op.attack, "{extension} op {op_idx}");
        assert_eq!(got_op.decay, src_op.decay, "{extension} op {op_idx}");
        assert_eq!(
            got_op.sustain_rate, src_op.sustain_rate,
            "{extension} op {op_idx}"
        );
        assert_eq!(
            got_op.sustain_level, src_op.sustain_level,
            "{extension} op {op_idx}"
        );
        assert_eq!(got_op.release, src_op.release, "{extension} op {op_idx}");
        assert_eq!(
            got_op.rate_scale, src_op.rate_scale,
            "{extension} op {op_idx}"
        );
        assert_eq!(got_op.ssg_eg, src_op.ssg_eg, "{extension} op {op_idx}");
    }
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
    let source_song = top_music::format::load_song(&input).unwrap();
    let top_music::Instrument::Fm(source_fm) = &source_song.instruments[&top_music::Id(1)] else {
        panic!("expected FM instrument at Id(1)");
    };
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
        let loaded = top_music::format::load_song(&imported).unwrap();
        let top_music::Instrument::Fm(got_fm) = &loaded.instruments[&top_music::Id(0)] else {
            panic!("expected imported FM instrument at Id(0) for {extension}");
        };
        assert_fm_fields_match(extension, got_fm, source_fm);
    }

    // Explicit unoccupied hex ID succeeds cleanly.
    let explicit_out = scratch.0.join("explicit.topsong");
    let explicit = Command::new(cli)
        .arg("patch")
        .arg("import")
        .arg(scratch.0.join("patch.vgi"))
        .arg(&input)
        .arg("--instrument")
        .arg("0x05")
        .arg("-o")
        .arg(&explicit_out)
        .output()
        .unwrap();
    assert!(
        explicit.status.success(),
        "{}",
        String::from_utf8_lossy(&explicit.stderr)
    );
    assert!(String::from_utf8_lossy(&explicit.stdout).contains("imported instrument 0x05"));
    assert!(
        top_music::format::load_song(&explicit_out)
            .unwrap()
            .instruments
            .contains_key(&top_music::Id(5))
    );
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

#[test]
fn patch_import_refuses_occupied_id_and_non_md_song() {
    let scratch = Scratch::new();
    let input = scratch.0.join("groove.topsong");
    fs::write(
        &input,
        include_str!("../../../crates/top-music/tests/fixtures/groove.topsong"),
    )
    .unwrap();
    let cli = env!("CARGO_BIN_EXE_top-music");

    let tfi = scratch.0.join("patch.tfi");
    assert!(
        Command::new(cli)
            .args([
                "patch",
                "export",
                input.to_str().unwrap(),
                "--instrument",
                "1",
                "-o",
                tfi.to_str().unwrap(),
            ])
            .status()
            .unwrap()
            .success()
    );

    // Explicit occupied FM (Id(1)) and PSG (Id(2)) slots must refuse to clobber.
    for (id_arg, expected_hex) in [("1", "0x01"), ("0x02", "0x02")] {
        let out = scratch.0.join(format!("clobber_{id_arg}.topsong"));
        let res = Command::new(cli)
            .args([
                "patch",
                "import",
                tfi.to_str().unwrap(),
                input.to_str().unwrap(),
                "--instrument",
                id_arg,
                "-o",
                out.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(!res.status.success(), "{id_arg}");
        let err = String::from_utf8_lossy(&res.stderr);
        assert!(err.contains("already exists"), "{err}");
        assert!(err.contains(expected_hex), "{err}");
        assert!(!out.exists());
    }

    let mid = scratch.0.join("song.mid");
    assert!(
        Command::new(cli)
            .args([
                "export",
                input.to_str().unwrap(),
                "--midi",
                mid.to_str().unwrap(),
            ])
            .status()
            .unwrap()
            .success()
    );
    let sms_song = scratch.0.join("sms.topsong");
    assert!(
        Command::new(cli)
            .args([
                "import-midi",
                mid.to_str().unwrap(),
                "-o",
                sms_song.to_str().unwrap(),
                "--target",
                "sms",
            ])
            .status()
            .unwrap()
            .success()
    );
    let bad_sms_patch = scratch.0.join("bad_sms.topsong");
    let non_md = Command::new(cli)
        .args([
            "patch",
            "import",
            tfi.to_str().unwrap(),
            sms_song.to_str().unwrap(),
            "-o",
            bad_sms_patch.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!non_md.status.success());
    assert!(String::from_utf8_lossy(&non_md.stderr).contains("not MD"));
}

#[test]
fn import_midi_and_flag_validation_edges() {
    let scratch = Scratch::new();
    let input = scratch.0.join("groove.topsong");
    fs::write(
        &input,
        include_str!("../../../crates/top-music/tests/fixtures/groove.topsong"),
    )
    .unwrap();
    let cli = env!("CARGO_BIN_EXE_top-music");
    let mid = scratch.0.join("song.mid");
    assert!(
        Command::new(cli)
            .args([
                "export",
                input.to_str().unwrap(),
                "--midi",
                mid.to_str().unwrap(),
            ])
            .status()
            .unwrap()
            .success()
    );
    let bad_out = scratch.0.join("bad_out.topsong");

    // Target/profile mismatch and invalid --target / --profile / instrument ID edges.
    for args in [
        vec![
            "import-midi",
            mid.to_str().unwrap(),
            "-o",
            bad_out.to_str().unwrap(),
            "--target",
            "sms",
            "--profile",
            "ntsc",
        ],
        vec![
            "import-midi",
            mid.to_str().unwrap(),
            "-o",
            bad_out.to_str().unwrap(),
            "--target",
            "bogus",
        ],
        vec![
            "import-midi",
            mid.to_str().unwrap(),
            "-o",
            bad_out.to_str().unwrap(),
            "--profile",
            "sms-fm-pal",
        ],
        vec![
            "export",
            input.to_str().unwrap(),
            "--xgm",
            scratch.0.join("r.xgm").to_str().unwrap(),
            "--region",
            "pal",
        ],
        vec![
            "export",
            input.to_str().unwrap(),
            "--echo",
            scratch.0.join("r_echo").to_str().unwrap(),
            "--region",
            "pal",
        ],
    ] {
        let fail = Command::new(cli).args(&args).output().unwrap();
        assert!(!fail.status.success(), "{args:?}");
    }

    for bad_id in ["0x", "0x100", "256", "-1"] {
        let fail = Command::new(cli)
            .args([
                "patch",
                "export",
                input.to_str().unwrap(),
                "--instrument",
                bad_id,
                "-o",
                scratch.0.join("bad.tfi").to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(!fail.status.success(), "{bad_id}");
        assert!(
            String::from_utf8_lossy(&fail.stderr).contains("invalid --instrument"),
            "{bad_id}"
        );
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn neo_geo_cd_check_render_stems_vgm_midi_and_patch_import() {
    let scratch = Scratch::new();
    let work = &scratch.0;
    let input = work.join("ngcd.topsong");
    fs::write(
        &input,
        include_str!("../../../crates/top-music/tests/fixtures/ngcd.topsong"),
    )
    .unwrap();
    let cli = env!("CARGO_BIN_EXE_top-music");
    let run = |args: &[&str]| Command::new(cli).args(args).output().unwrap();

    // check
    let check = run(&["check", input.to_str().unwrap()]);
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    let diagnostics = String::from_utf8(check.stdout).unwrap();
    assert!(diagnostics.contains("budget:"), "{diagnostics}");
    assert!(diagnostics.contains("conflicts: none"), "{diagnostics}");

    // render with 13 NGCD stems plus the mix
    let wav = work.join("mix.wav");
    let stems = work.join("stems");
    let render = run(&[
        "render",
        input.to_str().unwrap(),
        "-o",
        wav.to_str().unwrap(),
        "--stems",
        stems.to_str().unwrap(),
    ]);
    assert!(
        render.status.success(),
        "{}",
        String::from_utf8_lossy(&render.stderr)
    );
    assert_eq!(&fs::read(&wav).unwrap()[..4], b"RIFF");
    assert_eq!(fs::read_dir(&stems).unwrap().count(), 13);
    for stem in [
        "fm1", "fm2", "fm3", "fm4", "ssg1", "ssg2", "ssg3", "adpcm-a1", "adpcm-a2", "adpcm-a3",
        "adpcm-a4", "adpcm-a5", "adpcm-a6",
    ] {
        let bytes = fs::read(stems.join(format!("{stem}.wav"))).unwrap();
        assert_eq!(&bytes[..4], b"RIFF", "{stem}");
    }

    // VGM + VGZ: YM2610 clock at 0x4C and the 67 66 82 ADPCM-A data block.
    for (flag, name) in [("--vgm", "out.vgm"), ("--vgz", "out.vgz")] {
        let out = work.join(name);
        let export = run(&[
            "export",
            input.to_str().unwrap(),
            flag,
            out.to_str().unwrap(),
        ]);
        assert!(
            export.status.success(),
            "{flag}: {}",
            String::from_utf8_lossy(&export.stderr)
        );
        let bytes = if flag == "--vgz" {
            // VGZ is gzip; the VGM checks below read the plain export.
            fs::read(work.join("out.vgm")).unwrap()
        } else {
            fs::read(&out).unwrap()
        };
        assert_eq!(&bytes[0x50..0x53], &[0x67, 0x66, 0x82], "{flag}");
        assert_eq!(
            u32::from_le_bytes(bytes[0x4c..0x50].try_into().unwrap()),
            8_056_000,
            "{flag}"
        );
        assert_eq!(
            u32::from_le_bytes(bytes[0x34..0x38].try_into().unwrap()),
            0x1c
        );
        assert!(bytes.windows(3).any(|w| w == [0x58, 0x28, 0xf1]), "{flag}");
        assert!(bytes.windows(2).any(|w| w == [0x59, 0x00]), "{flag}");
    }

    // MIDI export, then import back as NGCD.
    let midi = work.join("ngcd.mid");
    let exported = run(&[
        "export",
        input.to_str().unwrap(),
        "--midi",
        midi.to_str().unwrap(),
    ]);
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let imported = work.join("imported-ngcd.topsong");
    let result = run(&[
        "import-midi",
        midi.to_str().unwrap(),
        "-o",
        imported.to_str().unwrap(),
        "--target",
        "ngcd",
    ]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let imported_text = fs::read_to_string(&imported).unwrap();
    assert!(
        imported_text.contains("target = \"ngcd\""),
        "{imported_text}"
    );
    assert!(
        imported_text.contains("render_profile = \"ngcd-v1\""),
        "{imported_text}"
    );
    assert!(run(&["check", imported.to_str().unwrap()]).status.success());

    // FM patch import into an NGCD song (YM2610 shares the 4-op FM patch).
    let groove = work.join("groove.topsong");
    fs::write(
        &groove,
        include_str!("../../../crates/top-music/tests/fixtures/groove.topsong"),
    )
    .unwrap();
    let tfi = work.join("patch.tfi");
    assert!(
        run(&[
            "patch",
            "export",
            groove.to_str().unwrap(),
            "--instrument",
            "1",
            "-o",
            tfi.to_str().unwrap(),
        ])
        .status
        .success()
    );
    let patched = work.join("patched-ngcd.topsong");
    let result = run(&[
        "patch",
        "import",
        tfi.to_str().unwrap(),
        input.to_str().unwrap(),
        "-o",
        patched.to_str().unwrap(),
    ]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(run(&["check", patched.to_str().unwrap()]).status.success());
}

#[test]
fn atari_2600_renders_stems_exports_a_cartridge_and_refuses_vgm() {
    let scratch = Scratch::new();
    let input = scratch.0.join("a2600.topsong");
    fs::write(
        &input,
        include_str!("../../../crates/top-music/tests/fixtures/a2600.topsong"),
    )
    .unwrap();
    let cli = env!("CARGO_BIN_EXE_top-music");
    let run = |args: &[&std::ffi::OsStr]| Command::new(cli).args(args).output().unwrap();
    let rom = scratch.0.join("song.a26");
    let result = Command::new(cli)
        .arg("export")
        .arg(&input)
        .arg("--rom")
        .arg(&rom)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = fs::read(&rom).unwrap();
    assert_eq!(bytes.len(), 4096);
    assert_eq!(bytes[0xffc..], [0x00, 0xf0, 0x00, 0xf0]);
    // The PAL region lengthens the driver's field to 312 lines.
    let result = Command::new(cli)
        .arg("export")
        .arg(&input)
        .arg("--rom")
        .arg(&rom)
        .args(["--region", "pal"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(fs::read(&rom).unwrap()[0xf3], 151);

    // The TIA has no VGM chip.
    let vgm = scratch.0.join("song.vgm");
    let refused = Command::new(cli)
        .arg("export")
        .arg(&input)
        .arg("--vgm")
        .arg(&vgm)
        .output()
        .unwrap();
    assert!(!refused.status.success());
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("no VGM chip"),
        "{}",
        String::from_utf8_lossy(&refused.stderr)
    );
    assert!(!vgm.exists());

    // A mix and one stem for each channel.
    let wav = scratch.0.join("mix.wav");
    let stems = scratch.0.join("stems");
    let rendered = run(&[
        "render".as_ref(),
        input.as_os_str(),
        "-o".as_ref(),
        wav.as_os_str(),
        "--stems".as_ref(),
        stems.as_os_str(),
    ]);
    assert!(
        rendered.status.success(),
        "{}",
        String::from_utf8_lossy(&rendered.stderr)
    );
    assert!(fs::metadata(&wav).unwrap().len() > 44);
    for name in ["aud0.wav", "aud1.wav"] {
        assert!(fs::metadata(stems.join(name)).unwrap().len() > 44, "{name}");
    }
}

#[test]
fn neo_geo_pocket_checks_renders_exports_image_and_refuses_vgm_and_stems() {
    let scratch = Scratch::new();
    let input = scratch.0.join("ngp.topsong");
    fs::write(
        &input,
        include_str!("../../../crates/top-music/tests/fixtures/ngp.topsong"),
    )
    .unwrap();
    let cli = env!("CARGO_BIN_EXE_top-music");

    let checked = Command::new(cli).arg("check").arg(&input).output().unwrap();
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    assert!(String::from_utf8_lossy(&checked.stdout).contains("peak sound strobes per field"));

    let image = scratch.0.join("song.ngpm");
    let exported = Command::new(cli)
        .arg("export")
        .arg(&input)
        .arg("--rom")
        .arg(&image)
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let bytes = fs::read(&image).unwrap();
    assert!(bytes.starts_with(b"NGPM"));
    let decoded = top_music::rom::ngp::read_fields(&bytes).unwrap();
    assert!(!decoded.is_empty());

    // --region is unsupported because NGP has one profile.
    let bad_region = Command::new(cli)
        .arg("export")
        .arg(&input)
        .arg("--rom")
        .arg(&image)
        .args(["--region", "pal"])
        .output()
        .unwrap();
    assert!(!bad_region.status.success());

    // VGM export is unsupported.
    let vgm = scratch.0.join("song.vgm");
    let refused = Command::new(cli)
        .arg("export")
        .arg(&input)
        .arg("--vgm")
        .arg(&vgm)
        .output()
        .unwrap();
    assert!(!refused.status.success());
    assert!(!vgm.exists());

    // Rendering mix WAV succeeds; --stems is refused.
    let wav = scratch.0.join("mix.wav");
    let rendered = Command::new(cli)
        .arg("render")
        .arg(&input)
        .arg("-o")
        .arg(&wav)
        .output()
        .unwrap();
    assert!(
        rendered.status.success(),
        "{}",
        String::from_utf8_lossy(&rendered.stderr)
    );
    assert!(fs::metadata(&wav).unwrap().len() > 44);

    let stems = scratch.0.join("stems");
    let refused_stems = Command::new(cli)
        .arg("render")
        .arg(&input)
        .arg("-o")
        .arg(&wav)
        .arg("--stems")
        .arg(&stems)
        .output()
        .unwrap();
    assert!(!refused_stems.status.success());
}

#[test]
fn atari_7800_exports_a_linkable_pokey_and_tia_package() {
    let scratch = Scratch::new();
    let input = scratch.0.join("a7800.topsong");
    let output = scratch.0.join("package");
    fs::write(
        &input,
        include_str!("../../../crates/top-music/tests/fixtures/a7800.topsong"),
    )
    .unwrap();
    let cli = env!("CARGO_BIN_EXE_top-music");
    let export = || {
        Command::new(cli)
            .arg("export")
            .arg(&input)
            .arg("--package")
            .arg(&output)
            .args(["--region", "pal"])
            .output()
            .unwrap()
    };
    let result = export();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    for (name, expected) in [
        ("replay.s", ".export ts_init, ts_frame"),
        ("song.s", ".export ts_song"),
        ("README.md", "PAL"),
    ] {
        let text = fs::read_to_string(output.join(name)).unwrap();
        assert!(text.contains(expected));
    }
    assert!(!export().status.success());
}

#[test]
fn atari_2600_check_applies_the_cartridge_capacity_even_when_the_7800_stream_fits() {
    use top_music::{Id, Note, Row, format};

    let scratch = Scratch::new();
    let input = scratch.0.join("large.topsong");
    let mut song = format::read_song(include_str!(
        "../../../crates/top-music/tests/fixtures/a2600.topsong"
    ))
    .unwrap();
    let sub = &mut song.subsongs[0];
    sub.speed = 1;
    // 7,168 fields with two volume changes each take at least 35,840 bytes.
    sub.orders = vec![vec![Id(0); 2]; 28];
    for patterns in &mut sub.patterns {
        let rows = (0..256)
            .map(|index| Row {
                note: Note::Pitch(57),
                instrument: Some(Id(0)),
                volume: Some(if index % 2 == 0 { 8 } else { 6 }),
                ..Row::default()
            })
            .collect();
        patterns.insert(Id(0), rows);
    }
    format::save_song(&input, &song).unwrap();
    let cli = env!("CARGO_BIN_EXE_top-music");
    let check = Command::new(cli).arg("check").arg(&input).output().unwrap();
    assert!(!check.status.success());
    assert!(String::from_utf8_lossy(&check.stderr).contains("32 KiB"));
    let package = Command::new(cli)
        .arg("export")
        .arg(&input)
        .arg("--package")
        .arg(scratch.0.join("tia"))
        .output()
        .unwrap();
    assert!(package.status.success());
}
