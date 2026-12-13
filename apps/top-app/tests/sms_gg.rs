// SPDX-License-Identifier: MPL-2.0
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, process::Command};

#[test]
fn headless_sms_gg_and_pbc_save_load_and_quit() {
    for (system, region) in [("sms", 0x4c), ("gg", 0x6c), ("pbc", 0x4c)] {
        let temp = tempfile::tempdir().unwrap();
        // The GG payload conflicts with the filename and uses the same
        // sharded preferences that the desktop writes.
        let name = "fixture.sms";
        let mut rom = vec![0; 0x8000];
        // Unmute PSG tone 0, select left on GG, then halt.
        let program = [0x3e, 0x90, 0xd3, 0x7f, 0x3e, 0x10, 0xd3, 0x06, 0x76];
        rom[..program.len()].copy_from_slice(&program);
        rom[0x7ff0..0x7ff8].copy_from_slice(b"TMR SEGA");
        rom[0x7fff] = region;
        if system != "sms" {
            let key = Sha256::digest(&rom);
            fs::create_dir(temp.path().join("Games")).unwrap();
            fs::write(temp.path().join("config.toml"), "version = 1\n").unwrap();
            fs::write(
                temp.path().join("Games/fixture.toml"),
                format!("sha256 = \"{key:x}\"\n[options]\ncartridge_system = \"{system}\"\n"),
            )
            .unwrap();
        }
        fs::write(temp.path().join(name), rom).unwrap();
        let mut content = json!({"commands": [
            {"op":"open", "rom":name},
            {"op":"play", "fields":1, "input":[{"field":0, "port":0, "buttons":8}]},
            {"op":"screenshot", "path":"frame.ppm"},
            {"op":"capture", "path":"native.png"},
            {"op":"save", "path":"slot.state"},
            {"op":"play", "fields":1},
            {"op":"load", "path":"slot.state"},
            {"op":"frame_step"},
            {"op":"quit"}
        ]});
        if system != "sms" {
            content["config"] = json!("config.toml");
        }
        let script = temp.path().join("script.json");
        fs::write(&script, serde_json::to_vec(&content).unwrap()).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_topemu"))
            .args(["--headless", "--script"])
            .arg(script)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{system}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let diagnostics = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            diagnostics.contains("Picture timing is approximate in this build (U-0002/U-0503)"),
            system == "pbc"
        );
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        let frames = report["frames"].as_array().unwrap();
        assert_eq!(frames.len(), 3);
        assert!(frames[0]["edge"].as_u64() < frames[1]["edge"].as_u64());
        if system == "pbc" {
            // Frame step in PBC uses an MD debugger field rule. SMS and GG
            // use a bounded field run for both steps.
            for key in ["edge", "vid2", "aud1", "field_finalized"] {
                assert_eq!(
                    frames[1][key], frames[2][key],
                    "{system} {key} after slot load"
                );
            }
            assert!(frames[1]["stop_rules"].as_array().unwrap().is_empty());
            assert!(!frames[2]["stop_rules"].as_array().unwrap().is_empty());
        } else {
            assert_eq!(frames[1], frames[2], "{system} frame after slot load");
            assert!(frames[2]["stop_rules"].as_array().unwrap().is_empty());
        }
        assert!(frames[1]["vid2"].is_string());
        assert!(frames[1]["aud1"].is_string());
        assert_eq!(report["frame_pumps"], 3);
        for counter in ["window_attempts", "sdl_windows", "audio_device_attempts"] {
            assert_eq!(report[counter], 0);
        }
        let capture = fs::read(temp.path().join("native.png")).unwrap();
        let reader = png::Decoder::new(std::io::Cursor::new(capture))
            .read_info()
            .unwrap();
        let info = reader.info();
        assert_eq!(
            (info.width, info.height),
            if system == "gg" {
                (160, 144)
            } else {
                (256, 192)
            }
        );
        let bytes = fs::read(temp.path().join("slot.state")).unwrap();
        let mut directory = top_session::Directory::new(128);
        let slot = top_session::inspect_slot(&bytes, &mut directory).unwrap();
        assert_eq!(slot.label, "Script save");
        assert_eq!(slot.field, 0);
    }
}
