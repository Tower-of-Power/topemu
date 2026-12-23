// SPDX-License-Identifier: MPL-2.0
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use serde_json::{Value, json};

fn firmware(dir: &Path) {
    const ENTRY: u16 = 0xd800;
    let [lo, hi] = ENTRY.to_le_bytes();
    let code = [0x78, 0xa9, 0xa6, 0x8d, 0x1a, 0xd0, 0x4c, lo, hi];
    let mut image = vec![0xea; 0x4000];
    image[0x1800..][..code.len()].copy_from_slice(&code);
    image[0x3ffc..0x3ffe].copy_from_slice(&ENTRY.to_le_bytes());
    fs::write(dir.join("os.bin"), image).unwrap();
}

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_topemu"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn report(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn headless_script_launches_xegs_without_a_cartridge_and_steps_native_fields() {
    let dir = tempfile::tempdir().unwrap();
    firmware(dir.path());
    let script = json!({"commands":[
        {"op":"open_a8", "options":{"testboot":"os.bin", "video":"pal", "port2":"paddles",
            "frames":1, "ram_cheats":["80:BE"]}},
        {"op":"play", "fields":1},
        {"op":"quit"}
    ]});
    fs::write(dir.path().join("script.json"), script.to_string()).unwrap();
    let result = report(&run(dir.path(), &["--headless", "--script", "script.json"]));
    assert_ne!(result["a8_frames"][0]["vid2"], Value::Null);
    assert_ne!(result["a8_frames"][0]["aud1"], Value::Null);
    assert_ne!(result["frames"][0]["vid2"], Value::Null);
    assert_ne!(result["frames"][0]["aud1"], Value::Null);
    assert_eq!(result["window_attempts"], 0);
    assert_eq!(result["audio_device_attempts"], 0);
}

#[test]
fn mcp_load_uses_xegs_options_and_keeps_playing_after_a_refused_replacement() {
    let dir = tempfile::tempdir().unwrap();
    firmware(dir.path());
    fs::write(dir.path().join("cart.car"), vec![0x21; 0x2000]).unwrap();
    let script = json!({"steps":[
        {"tool":"session.load_rom", "arguments":{"path":"cart.car","system":"a8",
            "a8":{"testboot":"os.bin","cart_type":1,"video":"pal","seed":"4711",
                "port1":"joystick","port2":"paddles","rom_cheats":["100:12"],"frames":1}},
            "expect":{"system":"Atari XEGS","debugger":false}},
        {"tool":"session.load_rom", "arguments":{"path":"-","system":"a8",
            "a8":{"testboot":"os.bin","port2":"invalid"}}, "expect_error":"paddles"},
        {"tool":"run.step_frames", "arguments":{"frames":2},"expect":{"frames":2,"startFrame":1,"targetFrame":3}}
    ]});
    fs::write(dir.path().join("script.json"), script.to_string()).unwrap();
    let result = report(&run(dir.path(), &["--mcp-script", "script.json"]));
    assert_eq!(result["completed"], 3);
    for stream in ["vid2", "aud1"] {
        let digest = result["results"][2]["result"]["digests"][stream]
            .as_str()
            .unwrap();
        assert_eq!(digest.len(), 16);
        assert!(u64::from_str_radix(digest, 16).is_ok());
    }
}

#[test]
fn headless_cli_refusals_name_firmware_and_cartridge_inputs() {
    let dir = tempfile::tempdir().unwrap();
    firmware(dir.path());
    fs::write(dir.path().join("cart.car"), vec![0x11; 0x4000]).unwrap();
    let mut wrong_cart = vec![0; 16 + 0x2000];
    wrong_cart[..4].copy_from_slice(b"CART");
    wrong_cart[4..8].copy_from_slice(&19_u32.to_be_bytes());
    fs::write(dir.path().join("wrong.car"), wrong_cart).unwrap();
    for (args, reason) in [
        (&["-", "1", "--bios-dir", "."][..], "firmware"),
        (&["-", "1", "--bios", "os.bin"], "Unrecognized"),
        (&["cart.car", "1", "--testboot", "os.bin"], "cart_type"),
        (
            &["wrong.car", "1", "--testboot", "os.bin", "--cart-type", "1"],
            "another system",
        ),
    ] {
        let output = run(dir.path(), &[&["--headless", "--a8"][..], args].concat());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{stderr}");
        assert!(stderr.contains(reason), "{stderr}");
    }
}
