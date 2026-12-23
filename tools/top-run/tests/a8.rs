// SPDX-License-Identifier: MPL-2.0
use std::{fs, path::Path, process::Command};

fn fixtures(dir: &Path) {
    const ENTRY: u16 = 0xd800;
    let [lo, hi] = ENTRY.to_le_bytes();
    let code = [
        0x78, // SEI.
        0xa9, 3, 0x8d, 0x0f, 0xd2, // POKEY SKCTL.
        0xa9, 0x1f, 0x8d, 0x01, 0xd2, // Volume-only channel 1.
        0xad, 0x10, 0xd0, // Read TRIG0.
        0x0a, // ASL: GTIA ignores bit 0 of a colour register.
        0x8d, 0x1a, 0xd0, // Draw the sampled level as the background.
        0x4c, lo, hi,
    ];
    let mut image = vec![0xea; 0x4000];
    image[0x1800..][..code.len()].copy_from_slice(&code);
    image[0x3ffc..0x3ffe].copy_from_slice(&ENTRY.to_le_bytes());
    fs::write(dir.join("os.bin"), image).unwrap();
    fs::write(dir.join("cart.car"), vec![0x11; 0x4000]).unwrap();
    for (name, frame) in [("whole.json", 1), ("tail.json", 0)] {
        fs::write(
            dir.join(name),
            format!(r#"[{{"frame":{frame},"tick":100,"op":"joystick","port":0,"trigger":true}}]"#),
        )
        .unwrap();
    }
}

fn run(dir: &Path, args: &[&str]) -> String {
    // Boot keys belong to the cold boot, so a restored run does not take them.
    let boot_keys: &[&str] = if args.contains(&"--state-in") {
        &[]
    } else {
        &["--boot-key", "start"]
    };
    let output = Command::new(env!("CARGO_BIN_EXE_top-run"))
        .current_dir(dir)
        .arg("--a8")
        .args(args)
        .args([
            "--testboot",
            "os.bin",
            "--cart-type",
            "2",
            "--video",
            "pal",
            "--port1",
            "joystick",
            "--port2",
            "paddles",
            "--seed",
            "1234",
        ])
        .args(boot_keys)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn digests(output: &str) -> Vec<&str> {
    output
        .lines()
        .filter_map(|line| {
            line.strip_prefix("a8 frame=")?
                .split_once(" cut=")
                .map(|(_, line)| line)
        })
        .collect()
}

#[test]
fn pal_cli_matches_video_audio_and_state_after_file_restore() {
    let dir = tempfile::tempdir().unwrap();
    fixtures(dir.path());
    let whole = run(
        dir.path(),
        &["cart.car", "3", "--input-script", "whole.json"],
    );
    let head = run(dir.path(), &["cart.car", "1", "--state-out", "cut.state"]);
    let tail = run(
        dir.path(),
        &[
            "cart.car",
            "2",
            "--state-in",
            "cut.state",
            "--input-script",
            "tail.json",
        ],
    );
    let no_input = run(dir.path(), &["cart.car", "3"]);
    let completed = digests(&whole);
    assert_eq!(completed.len(), 3);
    for line in completed {
        for key in ["state=", "vid2=", "aud1="] {
            let digest = line
                .split_whitespace()
                .find_map(|part| part.strip_prefix(key))
                .unwrap();
            assert_eq!(digest.len(), 16);
            assert!(u64::from_str_radix(digest, 16).is_ok());
        }
    }
    assert_eq!([digests(&head), digests(&tail)].concat(), digests(&whole));
    let video = |line: &str| {
        line.split_whitespace()
            .find_map(|part| part.strip_prefix("vid2="))
            .unwrap()
            .to_owned()
    };
    assert_ne!(video(digests(&whole)[1]), video(digests(&no_input)[1]));
}
