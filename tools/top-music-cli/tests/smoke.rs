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
