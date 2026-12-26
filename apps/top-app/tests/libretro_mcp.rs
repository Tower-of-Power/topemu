// SPDX-License-Identifier: MPL-2.0
//! Exercise the real CLI and stdio server with a local software core.
#![cfg(target_os = "linux")]

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use serde_json::{Value, json};

fn fixture(root: &Path, folder: &str) -> (PathBuf, PathBuf) {
    let dir = root.join(folder);
    fs::create_dir_all(&dir).unwrap();
    let core = dir.join("counter_libretro.so");
    let source = root.join("counter.c");
    fs::write(&source, include_str!("support/libretro_core.c")).unwrap();
    let compiler = Command::new("cc")
        .args(["-std=c11", "-shared", "-fPIC", "-o"])
        .arg(&core)
        .arg(source)
        .output()
        .unwrap();
    assert!(
        compiler.status.success(),
        "{}",
        String::from_utf8_lossy(&compiler.stderr)
    );

    // A halted Z80 and an SMS header. The hosted core records the first byte.
    let rom = root.join("counter.sms");
    let mut bytes = vec![0; 0x8000];
    bytes[0] = 0x76;
    bytes[0x7ff0..0x7ff8].copy_from_slice(b"TMR SEGA");
    bytes[0x7fff] = 0x4c;
    fs::write(&rom, bytes).unwrap();
    (core, rom)
}

fn topemu(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_topemu"));
    command.env("TOP_DATA_DIR", root).current_dir(root);
    command
}

#[test]
fn headless_libretro_resolves_configured_core_and_reports_unknown_ids() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let (core, rom) = fixture(root, "extra");
    fs::create_dir(root.join("Config")).unwrap();
    fs::write(
        root.join("Config/config.toml"),
        "[libretro]\ncores_dirs = ['extra']\n[libretro.core_options.counter_libretro]\ncounter_mode = 'on'\n",
    )
    .unwrap();
    for selection in [Path::new("counter_libretro"), &core] {
        let output = topemu(root)
            .arg("--headless-libretro")
            .arg(selection)
            .arg(&rom)
            .args(["--fields", "2"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["frames"].as_array().unwrap().len(), 2);
        assert_eq!(report["window_attempts"], 0);
    }
    let output = topemu(root)
        .args(["--headless-libretro", "missing"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("missing") && error.contains("counter_libretro"),
        "{error}"
    );
}

#[test]
fn mcp_libretro_runs_beside_native_with_input_video_audio_and_read_only_ram() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let (core, rom) = fixture(root, "Libretro");
    let diff = root.join("diff.png");
    let mut child = topemu(root)
        .arg("--mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut replies = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut call = |name: &str, args: Value| -> Result<Value, String> {
        let request = json!({
            "jsonrpc":"2.0", "id":1, "method":"tools/call",
            "params":{"name":name,"arguments":args}
        });
        writeln!(input, "{request}").unwrap();
        let reply: Value = serde_json::from_str(&replies.next().unwrap().unwrap()).unwrap();
        let result = &reply["result"];
        let text = result["content"][0]["text"].as_str().unwrap();
        if result["isError"] == true {
            Err(format!("{name}: {text}"))
        } else {
            Ok(serde_json::from_str(text).unwrap())
        }
    };
    let cores = call("libretro.cores", json!({})).unwrap();
    assert_eq!(cores["cores"][0]["id"], "counter_libretro");
    call(
        "session.open",
        json!({"name":"ours","system":"sms","path":rom}),
    )
    .unwrap();
    let hosted = call(
        "session.open",
        json!({
            "name":"ref","system":"libretro","core":"counter","rom":rom,
            "options":{"counter_mode":"on"}
        }),
    )
    .unwrap();
    assert_eq!(hosted["system"], "libretro");
    assert_eq!(hosted["debugger"], false);
    assert_eq!(call("session.list", json!({})).unwrap()["count"], 2);
    call("audio.capture", json!({"session":"ref","enabled":true})).unwrap();
    call("input.set", json!({"session":"ref","buttons":["a"]})).unwrap();
    let step = call("compare.step", json!({"a":"ours","b":"ref","frames":2})).unwrap();
    assert_eq!(step["a"]["frame"], 2);
    assert_eq!(step["b"]["frame"], 2);

    let spaces = call("mem.spaces", json!({"session":"ref"})).unwrap();
    let ram = &spaces["memories"][0];
    assert_eq!(ram["name"], "system_ram");
    assert_eq!(ram["writable"], false);
    let read = call(
        "mem.read",
        json!({"session":"ref","region":ram["handle"],"len":3}),
    )
    .unwrap();
    assert_eq!(read["bytes"], json!([2, 1, 0x76]));
    let mapped = call(
        "memory.read",
        json!({"session":"ref","memory":"map_0","length":2}),
    )
    .unwrap();
    assert_eq!(mapped["bytes"], json!([1, 0x76]));
    let past_end = json!({"session":"ref","region":"system_ram","offset":3,"len":2});
    assert!(call("mem.read", past_end).unwrap_err().contains("exceeds"));
    let write = json!({"session":"ref","region":"map_0","address":0,"bytes":[0]});
    assert!(call("mem.write", write).unwrap_err().contains("read-only"));

    let shot = call("video.screenshot", json!({"session":"ref"})).unwrap();
    let frames = call(
        "compare.frames",
        json!({"a":"ours","b":"ref","diff_path":diff}),
    )
    .unwrap();
    assert_eq!(shot["sha256"].as_str().unwrap().len(), 64);
    assert_eq!(frames["session_b"]["sha256"], shot["sha256"]);
    assert_ne!(frames["session_a"]["sha256"], shot["sha256"]);
    assert!(fs::read(diff).unwrap().starts_with(b"\x89PNG"));
    let audio = call("audio.status", json!({"session":"ref"})).unwrap();
    assert_eq!(audio["retained_frames"], 1600);

    call("session.close", json!({"session":"ref"})).unwrap();
    call(
        "session.open",
        json!({
            "name":"again","system":"libretro","core":core,"path":rom,
            "options":{"counter_mode":"on"}
        }),
    )
    .unwrap();
    call("session.close", json!({"session":"again"})).unwrap();
    let step = call("run.step_frames", json!({"session":"ours","frames":1})).unwrap();
    assert_eq!(step["status"]["frame"], 3);
    call("session.close", json!({"all":true})).unwrap();
    assert_eq!(call("session.list", json!({})).unwrap()["count"], 0);
    drop(input);
    assert!(child.wait().unwrap().success());
    assert!(!root.join("Saves").exists());
}
