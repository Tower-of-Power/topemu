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

#[test]
fn frogger_mcp_stdio_load_input_portrait_and_audio() {
    use std::{io::Write, process::Stdio};
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("frogger_diag");
    fs::create_dir(&folder).unwrap();
    let [main, sound] = top_core::arcade::frogger::diagnostic_programs();
    fs::write(folder.join("main"), main).unwrap();
    fs::write(folder.join("sound"), sound).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_topemu"))
        .current_dir(root.path())
        .env("TOP_DATA_DIR", root.path().join("data"))
        .arg("--mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for (id, (name, args)) in [
        ("session.load_rom", json!({"system":"arcade","path":folder})),
        ("input.console", json!({"action":"coin1"})),
        ("run.step_frames", json!({"frames":3})),
        ("video.screenshot", json!({"path":"picture.png"})),
        ("audio.analyze", json!({})),
    ]
    .into_iter()
    .enumerate()
    {
        let request = json!({
            "jsonrpc": "2.0", "id": id + 1, "method": "tools/call",
            "params": {"name": name, "arguments": args}
        });
        writeln!(input, "{request}").unwrap();
    }
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let replies: Vec<Value> = std::str::from_utf8(&output.stdout)
        .unwrap()
        .lines()
        .map(|line| {
            let reply: Value = serde_json::from_str(line).unwrap();
            assert_eq!(reply["result"]["isError"], false, "{reply}");
            serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
        })
        .collect();
    assert_eq!(replies.len(), 5);
    assert_eq!(replies[0]["system"], "Arcade");
    assert_eq!(replies[1]["accepted"], true);
    assert_eq!(replies[2]["frames"], 3);
    assert_eq!(replies[3]["width"], 224);
    assert_eq!(replies[3]["height"], 256);
    assert_eq!(replies[4]["sample_rate"], 48000);
    assert!(replies[4]["peak_l"].as_u64().unwrap() > 0);
}

#[test]
fn irem_m52_script_loads_a_folder_with_picture_and_sound() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let folder = root.join("m52_diag");
    fs::create_dir(&folder).unwrap();
    let programs = top_core::arcade::irem_m52::diagnostic_programs();
    for (name, program) in ["main", "sound", "vector", "colour"].iter().zip(programs) {
        fs::write(folder.join(name), program).unwrap();
    }
    let script = json!([
        {"tool": "session.load_rom", "arguments": {"path": "m52_diag", "system": "arcade"},
         "expect": {"system": "Arcade"}},
        {"tool": "input.console", "arguments": {"action": "coin1"}, "expect": {"accepted": true}},
        {"tool": "run.step_frames", "arguments": {"frames": 3}, "expect": {"frames": 3}},
        {"tool": "video.screenshot", "arguments": {"path": "picture.png"},
         "expect": {"width": 240, "height": 252}},
        {"tool": "audio.analyze", "expect": {"sample_rate": 48000}}
    ]);
    let mut command = Command::new(env!("CARGO_BIN_EXE_topemu"));
    command.env("TOP_DATA_DIR", root.join("data"));
    let report = run(root, &mut command, &script);
    assert_eq!(report["completed"], 5);
    assert!(report["results"][4]["result"]["peak_l"].as_u64().unwrap() > 0);
}

#[test]
fn atari_system_2_script_loads_a_folder_with_picture_and_sound() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let folder = root.join("atarisy2_diag");
    fs::create_dir(&folder).unwrap();
    let programs = top_core::arcade::atarisy2::diagnostic_programs();
    for (name, program) in ["boot", "main", "sound", "vectors"].iter().zip(programs) {
        fs::write(folder.join(name), program).unwrap();
    }
    let script = json!([
        {"tool": "session.load_rom", "arguments": {"path": "atarisy2_diag", "system": "arcade"},
         "expect": {"system": "Arcade"}},
        {"tool": "input.console", "arguments": {"action": "coin1"}, "expect": {"accepted": true}},
        {"tool": "run.step_frames", "arguments": {"frames": 3}, "expect": {"frames": 3}},
        {"tool": "video.screenshot", "arguments": {"path": "picture.png"},
         "expect": {"width": 512, "height": 384}},
        {"tool": "audio.analyze", "expect": {"sample_rate": 48000}}
    ]);
    let mut command = Command::new(env!("CARGO_BIN_EXE_topemu"));
    command.env("TOP_DATA_DIR", root.join("data"));
    let report = run(root, &mut command, &script);
    assert_eq!(report["completed"], 5);
    assert!(report["results"][4]["result"]["peak_l"].as_u64().unwrap() > 0);
}
