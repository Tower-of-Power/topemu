// SPDX-License-Identifier: MPL-2.0
//! Only an authored command script and generated stereo PCM.
use std::{fs, process::Command};

#[test]
fn explicit_megasd_cli_and_folder_pack_open_without_a_window_or_bios() {
    check_pack(false);
}

#[test]
fn explicit_megasd_cli_and_wave_folder_pack_open_without_a_window_or_bios() {
    check_pack(true);
}

fn check_pack(wave: bool) {
    let dir = tempfile::tempdir().unwrap();
    let rom = dir.path().join("cart.md");
    let cue = rom.with_extension("cue");
    let mut bytes = vec![0; 0x40000];
    bytes[..8].copy_from_slice(&[0x00, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    bytes[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    let code: [u16; 10] = [
        0x33fc, 0xcd54, 0x0003, 0xf7fa, // word unlock
        0x33fc, 0x1101, 0x0003, 0xf7fe, // play track 1 once
        0x4e72, 0x2700,
    ];
    for (dst, word) in bytes[0x200..].as_chunks_mut::<2>().0.iter_mut().zip(code) {
        dst.copy_from_slice(&word.to_be_bytes());
    }
    fs::write(&rom, bytes).unwrap();
    // Our own asymmetric constant stereo tone; no source media.
    let pcm = [0, 0x20, 0, 0xf0].repeat(588);
    if wave {
        let len = u32::try_from(pcm.len()).unwrap();
        let mut bytes = b"RIFF".to_vec();
        bytes.extend((36 + len).to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(2u16.to_le_bytes());
        bytes.extend(44_100_u32.to_le_bytes());
        bytes.extend(176_400_u32.to_le_bytes());
        bytes.extend(4u16.to_le_bytes());
        bytes.extend(16u16.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend(len.to_le_bytes());
        bytes.extend(pcm);
        fs::write(dir.path().join("audio.wav"), bytes).unwrap();
        fs::write(
            &cue,
            "FILE audio.wav WAVE\n TRACK 01 AUDIO\n INDEX 01 00:00:00\n",
        )
        .unwrap();
    } else {
        fs::write(dir.path().join("audio.bin"), pcm).unwrap();
        fs::write(
            &cue,
            "FILE audio.bin BINARY\n TRACK 01 AUDIO\n INDEX 01 00:00:00\n",
        )
        .unwrap();
    }
    for explicit in [false, true] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_topemu"));
        command
            .env("TOP_DATA_DIR", dir.path().join("app-data"))
            .arg("--headless")
            .arg(&rom)
            .args(["--device", "megasd"]);
        if explicit {
            command.arg("--cue").arg(&cue).args(["--firmware", "1.03"]);
        }
        let output = command.output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        assert!(stderr.contains("HACK-0020"));
        assert!(stderr.contains(if explicit {
            "MegaSD 1.03"
        } else {
            "MegaSD 1.04"
        }));
        let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["frames"].as_array().unwrap().len(), 3);
        for key in ["window_attempts", "audio_device_attempts", "sdl_windows"] {
            assert_eq!(result[key], 0);
        }
    }
}
