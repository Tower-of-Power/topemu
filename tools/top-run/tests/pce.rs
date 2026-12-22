// SPDX-License-Identifier: MPL-2.0

use std::{fs, process::Command};

#[test]
fn hucard_boot_writes_raster_and_stereo_pcm() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("fixture.pce");
    let frame = dir.path().join("raster.ppm");
    let audio = dir.path().join("sound.wav");
    let mut rom = vec![0; 8192];
    rom[..3].copy_from_slice(&[0x4c, 0x00, 0xe0]);
    rom[0x1ffe..].copy_from_slice(&0xe000u16.to_le_bytes());
    fs::write(&image, rom).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_top-run"))
        .arg("--pce")
        .arg(image)
        .args(["1", "--full-raster", "--frame-out"])
        .arg(&frame)
        .arg("--audio-out")
        .arg(&audio)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let summary = String::from_utf8(result.stdout).unwrap();
    assert!(summary.contains("pce fields=1 cut=440600160 state="));
    assert!(summary.contains(" vid2="));
    assert!(summary.contains(" aud1="));
    let frame = fs::read(frame).unwrap();
    let header = b"P6\n1365 262\n255\n";
    assert!(frame.starts_with(header));
    assert_eq!(frame.len(), header.len() + 1365 * 262 * 3);
    let audio = fs::read(audio).unwrap();
    assert_eq!(&audio[..4], b"RIFF");
    assert_eq!(&audio[8..16], b"WAVEfmt ");
    assert_eq!(&audio[22..28], &[2, 0, 0x80, 0xbb, 0, 0]);
    assert_eq!(&audio[36..40], b"data");
    assert_eq!(audio.len(), 44 + 799 * 4);
}
