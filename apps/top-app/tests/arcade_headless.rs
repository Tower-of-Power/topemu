// SPDX-License-Identifier: MPL-2.0
//! Exercise Arcade through the same headless executable a script uses.
use std::{fs, path::Path, process::Command};

use serde_json::{Value, json};

fn run(root: &Path, command: &mut Command, script: &Value) -> Value {
    fs::write(root.join("board.arc"), top_content::arcade::MARKER).unwrap();
    fs::write(root.join("script.json"), script.to_string()).unwrap();
    let output = command
        .current_dir(root)
        .args(["--mcp-script", "script.json"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn load() -> Value {
    json!({
        "tool": "session.load_rom",
        "arguments": {"path": "board.arc", "system": "arcade"},
        "expect": {"system": "Arcade"}
    })
}

#[test]
fn arcade_mcp_coin_frame_screenshot_and_audio() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let script = json!([
        load(),
        {"tool": "input.console", "arguments": {"action": "coin1"}, "expect": {"accepted": true}},
        {"tool": "run.step_frames", "arguments": {"frames": 4}, "expect": {"frames": 4}},
        {"tool": "video.screenshot", "arguments": {"path": "picture.png"},
         "expect": {"width": 320, "height": 224}},
        {"tool": "audio.analyze", "expect": {"sample_rate": 48000}}
    ]);
    let mut command = Command::new(env!("CARGO_BIN_EXE_topemu"));
    command.env("TOP_DATA_DIR", root.join("data"));
    let report = run(root, &mut command, &script);
    assert_eq!(report["completed"], 5);
    assert!(report["results"][4]["result"]["peak_l"].as_u64().unwrap() > 0);
    assert!(root.join("picture.png").is_file());
}

#[cfg(target_os = "linux")]
#[test]
fn arcade_mcp_starts_without_an_xdg_documents_directory() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // Exercise the default BIOS path in an empty home, independently of the
    // runner's desktop configuration.
    let mut command = Command::new(env!("CARGO_BIN_EXE_topemu"));
    command
        .env_remove("TOP_DATA_DIR")
        .env("HOME", root)
        .env("XDG_CONFIG_HOME", root);
    let report = run(root, &mut command, &json!([load()]));
    assert_eq!(report["completed"], 1);
}
