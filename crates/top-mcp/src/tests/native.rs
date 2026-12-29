// SPDX-License-Identifier: MPL-2.0
//! The test executable doubles as a synthetic port. No interpreter, assets,
//! extra Cargo target or test executable on PATH are needed.

use std::{
    env, fs,
    io::{self, BufRead, Write},
    path::PathBuf,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::{CompareFake, CompareOpener, call};
use crate::{
    Machine, Server,
    native::transport::{read_frame, write_frame},
};

const MODE: &str = "TOP_MCP_TPB1_TEST_CHILD";

/// In terse mode libtest prints a blank line and a test count before our
/// test gets control of stdout. Production always starts at byte zero.
pub(crate) fn skip_test_banner(input: &mut impl BufRead) {
    let mut banner = String::new();
    input.read_line(&mut banner).unwrap();
    input.read_line(&mut banner).unwrap();
    assert_eq!(banner.trim(), "running 1 test");
}

fn hello(mode: &str) -> Value {
    let mut hello = json!({
        "ok":true,"protocol":1,"name":"Fixture","width":32,"height":16,
        "fps_num":60000,"fps_den":1001,"audio_rate_hz":24000,"audio_channels":2,
        "pixel_format":"rgba32","buttons":["Right","a","b","c","d","coin"],
        "capabilities":["state","inspect","memory"]
    });
    match mode {
        "tier1" => hello["capabilities"] = json!([]),
        "rgb" => hello["pixel_format"] = "rgb24".into(),
        "rate" => hello["audio_rate_hz"] = 0.into(),
        "fps" => hello["fps_den"] = 0.into(),
        "aspect" | "zero" | "fraction" | "negative" => {
            hello["aspect_num"] = match mode {
                "zero" => json!(0),
                "fraction" => json!(2.5),
                "negative" => json!(-27),
                _ => json!(27),
            };
            hello["aspect_den"] = json!(20);
        }
        "partial" => hello["aspect_den"] = json!(20),
        "wrong" => hello["protocol"] = 2.into(),
        _ => {}
    }
    hello
}

fn picture(frame: u64, mode: &str, load: bool) -> (Value, Vec<u8>) {
    let mut fake = CompareFake::new("Native", 60_000, 1001, 4, 0, 0, 440.0, false);
    fake.fields = frame;
    if frame == 2 {
        fake.width = 16;
    }
    let mut pic = fake.picture().unwrap();
    if frame > 3 {
        pic.rgb.fill(250);
    }
    let bytes = if load && mode == "empty" {
        vec![]
    } else if mode == "rgb" {
        pic.rgb
    } else {
        pic.rgb
            .chunks_exact(3)
            .flat_map(|p| [p[0], p[1], p[2], 17])
            .collect()
    };
    (
        json!({"ok":true,"frame_count":frame,"width":pic.width,"height":pic.height,"video_bytes":bytes.len()}),
        bytes,
    )
}

struct Port {
    mode: String,
    frame: u64,
    buttons: Value,
    last_step: Value,
    memory: [u8; 8],
}

impl Port {
    fn request(&mut self, h: &Value, bin: &[u8]) -> (Value, Vec<u8>) {
        let ok = json!({"ok":true});
        match h["cmd"].as_str().unwrap() {
            "hello" => {
                assert_eq!(h["protocol"], 1);
                (hello(&self.mode), vec![])
            }
            "step" => {
                let count = h["frames"].as_u64().unwrap();
                assert!(count > 0);
                self.last_step = json!({"frames":count,"buttons":self.buttons});
                self.frame += count;
                let (mut h, mut data) = picture(self.frame, &self.mode, false);
                let samples = 400 * usize::try_from(count).unwrap();
                data.extend([0x34, 0x12, 0xff, 0xff].repeat(samples));
                h["audio_bytes"] = (4 * samples).into();
                match self.mode.as_str() {
                    "counter" => h["frame_count"] = 99.into(),
                    "length" => h["video_bytes"] = 3.into(),
                    "alignment" => {
                        data.push(0);
                        h["audio_bytes"] = (4 * samples + 1).into();
                    }
                    "geometry" => h["height"] = u64::MAX.into(),
                    _ => {}
                }
                (h, data)
            }
            "set_input" => {
                if h["player"] != 0 {
                    return (json!({"ok":false,"error":"unknown player"}), vec![]);
                }
                if self.mode == "reject_release" && h["buttons"] == json!([]) {
                    return (json!({"ok":false,"error":"release refused"}), vec![]);
                }
                self.buttons = h["buttons"].clone();
                (ok, vec![])
            }
            "inspect" => (
                json!({"ok":true,"data":{"query":h["query"],"frame":self.frame,
                "buttons":self.buttons,"last_step":self.last_step,"pid":std::process::id(),
                "cwd":env::current_dir().unwrap()}}),
                vec![],
            ),
            "save_state" => {
                let mut data = self.frame.to_le_bytes().to_vec();
                data.extend(self.memory);
                (ok, data)
            }
            "load_state" => {
                self.frame = u64::from_le_bytes(bin[..8].try_into().unwrap());
                self.memory.copy_from_slice(&bin[8..]);
                self.buttons = json!([]);
                picture(
                    self.frame + u64::from(self.mode == "bad_restore"),
                    &self.mode,
                    true,
                )
            }
            "list_regions" => (
                json!({"ok":true,"regions":[
                {"id":7,"name":"game_state","size":8,"writable":true},
                {"id":9,"name":"constant","size":8,"writable":false}]}),
                vec![],
            ),
            "read_mem" | "write_mem" => {
                assert_eq!(h["region"], 7);
                let i = usize::try_from(h["offset"].as_u64().unwrap()).unwrap();
                if let Some(len) = h["len"].as_u64() {
                    (
                        ok,
                        self.memory[i..i + usize::try_from(len).unwrap()].to_vec(),
                    )
                } else {
                    self.memory[i..i + bin.len()].copy_from_slice(bin);
                    (ok, vec![])
                }
            }
            "reset" => {
                self.frame = 0;
                self.memory.fill(0);
                self.buttons = json!([]);
                (json!({"ok":true,"frame_count":0}), vec![])
            }
            "shutdown" => {
                if let Ok(marker) = env::var("TOP_TPB_MARKER") {
                    fs::write(marker, "shutdown").unwrap();
                }
                if self.mode == "stubborn" {
                    std::thread::sleep(Duration::from_secs(30));
                }
                (ok, vec![])
            }
            other => panic!("unexpected command {other}"),
        }
    }
}

#[test]
fn bridge_child() {
    let Ok(mode) = env::var(MODE) else { return };
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut port = Port {
        mode,
        frame: 0,
        buttons: json!([]),
        last_step: Value::Null,
        memory: [0; 8],
    };
    while let Ok(request) = read_frame(&mut input) {
        let h = &request.header;
        if h["cmd"] == "hello" {
            match port.mode.as_str() {
                "magic" | "eof" => {
                    let mut log = io::stderr().lock();
                    log.write_all(&vec![b'x'; 200_000]).unwrap();
                    writeln!(log, "fixture crashed").unwrap();
                    if port.mode == "magic" {
                        output.write_all(b"wrong prefix").unwrap();
                        output.flush().unwrap();
                    }
                    std::process::exit(1);
                }
                "hang" => std::thread::sleep(Duration::from_secs(30)),
                _ => {}
            }
        }
        let (header, binary) = port.request(h, &request.binary);
        write_frame(&mut output, header.to_string().as_bytes(), &binary).unwrap();
        if h["cmd"] == "shutdown" {
            break;
        }
        if port.mode == "no_read" {
            std::thread::sleep(Duration::from_secs(30));
        }
    }
}

pub(super) fn launch(mode: &str) -> Value {
    json!({"system":"native","path":env::current_exe().unwrap(),"name":"pc",
        "args":["--exact","tests::native::bridge_child","--quiet","--test-threads=1"],
        "env":{(MODE):mode},"cwd":env::temp_dir(),"timeout_ms":3000})
}

fn server() -> Server {
    Server::new(Box::new(CompareOpener)).with_native_ports()
}

fn pair(mode: &str) -> Server {
    let mut s = server();
    call(
        &mut s,
        "session.load_rom",
        json!({"name":"ref","path":"ng"}),
    )
    .unwrap();
    let result = call(&mut s, "session.open", launch(mode)).unwrap();
    assert_eq!(result["av"]["fps_ratio"], json!([60000, 1001]));
    assert_eq!(result["system"], "native");
    assert_eq!(result["buttons"][0], "Right");
    s
}

pub(super) struct Scratch(pub(super) PathBuf);
impl Scratch {
    pub(super) fn new(name: &str) -> Self {
        let path = env::temp_dir().join(format!("top-mcp-native-{}-{name}", std::process::id()));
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
fn native_compares_frames_audio_and_restores_best() {
    let mut s = pair("full");
    let pair = json!({"a":"pc","b":"ref"});
    let out = call(
        &mut s,
        "compare.step",
        json!({"a":"pc","b":"ref","frames":1,
        "input_a":{"neogeo_buttons":["D","right"],"hold_frames":1}}),
    )
    .unwrap();
    assert_eq!(out["a"]["frame"], 1);
    let inspect = call(&mut s, "native.inspect", json!({"query":{"players":true}})).unwrap();
    assert_eq!(
        inspect["data"]["last_step"]["buttons"],
        json!(["Right", "d"])
    );
    assert_eq!(inspect["data"]["buttons"], json!([]));
    assert_eq!(inspect["data"]["query"], json!({"players":true}));
    assert_eq!(
        inspect["data"]["cwd"],
        json!(env::temp_dir().canonicalize().unwrap())
    );
    call(
        &mut s,
        "run.step_frames",
        json!({"session":"ref","frames":2}),
    )
    .unwrap();
    let found = call(
        &mut s,
        "compare.find_frame",
        json!({"a":"pc","b":"ref","max_frames":4,"restore_best":true}),
    )
    .unwrap();
    assert_eq!(found["best"]["frame"], 3);
    assert_eq!(found["restored_frame"], 3);
    assert_eq!(
        call(&mut s, "native.inspect", json!({})).unwrap()["data"]["frame"],
        3
    );
    assert_eq!(
        call(&mut s, "compare.frames", pair.clone()).unwrap()["metrics"]["mae_rgb"],
        0.0
    );
    assert_eq!(
        call(
            &mut s,
            "compare.pixel",
            json!({"a":"pc","b":"ref","x":4,"y":1})
        )
        .unwrap()["a"],
        json!([33, 15, 56])
    );
    let palette = call(&mut s, "compare.palette", pair).unwrap();
    assert_eq!(palette["only_a"], 0);
    assert_eq!(palette["shared_colors"], palette["a"]["unique_colors"]);
    let strip = call(
        &mut s,
        "compare.filmstrip",
        json!({"a":"pc","b":"ref","count":3,"every_frames":1}),
    )
    .unwrap();
    assert_eq!(strip["steps"][2]["frame_a"], 5);
    let out = call(
        &mut s,
        "compare.step",
        json!({"a":"pc","b":"ref","duration_ms":100,"clear_audio":true}),
    )
    .unwrap();
    assert_eq!(out["a"]["frames"], 5);
    assert_eq!(
        call(&mut s, "native.inspect", json!({})).unwrap()["data"]["last_step"]["frames"],
        5
    );
    let dir = Scratch::new("audio");
    let wav = dir.0.join("pc.wav");
    let mix = dir.0.join("mix.wav");
    let result = call(
        &mut s,
        "compare.audio",
        json!({"a":"pc","b":"ref","path_a":wav,"mix_path":mix}),
    )
    .unwrap();
    assert_eq!(result["comparison"]["a"]["native_sample_rate"], 24000.0);
    assert_eq!(result["comparison"]["a"]["frames"], 4000);
    assert_eq!(&fs::read(mix).unwrap()[..4], b"RIFF");
    let pcm = fs::read(&wav).unwrap();
    assert_eq!(&pcm[44..48], &[0x34, 0x12, 0xff, 0xff]);
    call(&mut s, "audio.export_wav", json!({"path":wav})).unwrap();
    assert_eq!(fs::read(&wav).unwrap(), pcm);
    let args = json!({"path":wav,"ac_coupled":true});
    let coupled = call(&mut s, "audio.export_wav", args).unwrap();
    assert_eq!(coupled["ac_coupled"], true);
    let bytes = fs::read(&wav).unwrap();
    assert_eq!(bytes.len(), pcm.len());
    assert_eq!(&bytes[..48], &[&pcm[..44], &[0; 4]].concat());
    // The retained capture is not changed by an export.
    let raw = call(&mut s, "audio.export_wav", json!({"path":wav})).unwrap();
    assert_eq!(raw["ac_coupled"], false);
    assert_eq!(fs::read(wav).unwrap(), pcm);
}

#[test]
fn native_state_input_memory_and_resolution() {
    let mut s = pair("rgb");
    let dir = Scratch::new("states");
    let path = dir.0.join("fixture.state");
    call(&mut s, "input.set", json!({"buttons":["RIGHT","Coin","a"]})).unwrap();
    call(&mut s, "run.step_frames", json!({"frames":2})).unwrap();
    assert_eq!(
        call(&mut s, "session.info", json!({})).unwrap()["av"]["width"],
        16
    );
    let regions = call(&mut s, "mem.spaces", json!({})).unwrap();
    let handle = &regions["memories"][0]["handle"];
    let result = call(
        &mut s,
        "mem.write",
        json!({"region":7,"offset":5,"bytes":"00feff"}),
    )
    .unwrap();
    assert_eq!(result["verified"], true);
    assert!(
        call(
            &mut s,
            "mem.write",
            json!({"region":9,"offset":0,"bytes":[3]})
        )
        .unwrap_err()
        .contains("read-only")
    );
    assert!(
        call(
            &mut s,
            "mem.read",
            json!({"region":7,"offset":u64::MAX,"len":2})
        )
        .is_err()
    );
    call(
        &mut s,
        "state.save",
        json!({"slot":"checkpoint","path":path}),
    )
    .unwrap();
    assert_eq!(call(&mut s, "state.list", json!({})).unwrap()["count"], 1);
    call(
        &mut s,
        "input.tap",
        json!({"buttons":["d"],"hold_frames":2}),
    )
    .unwrap();
    assert_eq!(
        call(&mut s, "video.analyze", json!({})).unwrap()["width"],
        32
    );
    call(&mut s, "session.reset", json!({})).unwrap();
    assert!(call(&mut s, "video.screenshot", json!({})).is_err());
    let restored = call(&mut s, "state.load", json!({"slot":"checkpoint"})).unwrap();
    assert_eq!(restored["frame"], 2);
    assert_eq!(
        call(&mut s, "video.screenshot", json!({"inline":false})).unwrap()["width"],
        16
    );
    assert_eq!(
        call(
            &mut s,
            "memory.read",
            json!({"memory":handle,"address":"0x5","length":3})
        )
        .unwrap()["hex"],
        "00feff"
    );
    let data = call(&mut s, "native.inspect", json!({"query":"players"})).unwrap();
    assert_eq!(data["data"]["buttons"], json!(["Right", "a", "coin"]));
    assert_eq!(data["data"]["query"], "players");
    call(&mut s, "run.step_frames", json!({"frames":1})).unwrap();
    assert_eq!(
        call(&mut s, "state.load", json!({"path":path})).unwrap()["frame"],
        2
    );
    assert_eq!(
        call(&mut s, "audio.status", json!({})).unwrap()["retained_frames"],
        0
    );
    call(&mut s, "input.console", json!({"action":"coin1"})).unwrap();
    assert_eq!(
        call(&mut s, "native.inspect", json!({})).unwrap()["data"]["last_step"]["buttons"],
        json!(["coin"])
    );
}

#[test]
fn native_empty_restore_uses_saved_picture_and_never_the_future() {
    let mut s = pair("empty");
    call(&mut s, "run.step_frames", json!({"frames":2})).unwrap();
    call(&mut s, "state.save", json!({})).unwrap();
    call(&mut s, "run.step_frames", json!({"frames":3})).unwrap();
    call(&mut s, "state.load", json!({})).unwrap();
    call(
        &mut s,
        "run.step_frames",
        json!({"session":"ref","frames":2}),
    )
    .unwrap();
    let cmp = call(
        &mut s,
        "compare.frames",
        json!({"a":"pc","b":"ref","trim_borders":true}),
    )
    .unwrap();
    assert_eq!(cmp["metrics"]["mae_rgb"], 0.0);
    assert_eq!(
        call(&mut s, "video.analyze", json!({})).unwrap()["width"],
        16
    );
    assert_eq!(
        call(
            &mut s,
            "run.step_until",
            json!({"mode":"change","max_frames":3})
        )
        .unwrap()["frames"],
        1
    );
}

#[test]
fn native_optional_features_and_refusals_do_not_advance() {
    let mut s = pair("tier1");
    call(&mut s, "compare.step", json!({"a":"pc","b":"ref"})).unwrap();
    for tool in [
        "state.save",
        "state.list",
        "state.load",
        "native.inspect",
        "mem.read",
        "mem.spaces",
    ] {
        assert!(
            call(&mut s, tool, json!({}))
                .unwrap_err()
                .contains("not supported")
        );
    }
    let mut args = json!({"a":"pc","b":"ref","max_frames":1,"restore_best":true});
    assert!(
        call(&mut s, "compare.find_frame", args.clone())
            .unwrap_err()
            .contains("not supported")
    );
    assert!(
        call(&mut s, "input.set", json!({"buttons":["a"],"port":2}))
            .unwrap_err()
            .contains("unknown player")
    );
    assert_eq!(call(&mut s, "run.status", json!({})).unwrap()["frame"], 1);
    args["restore_best"] = false.into();
    assert_eq!(
        call(&mut s, "compare.find_frame", args).unwrap()["frames_searched"],
        1
    );
}

#[test]
fn native_display_aspect_survives_geometry_changes_only_when_declared() {
    for (mode, initial, resized) in [("aspect", [27, 20], [27, 20]), ("rgb", [32, 16], [16, 16])] {
        let mut s = server();
        let opened = call(&mut s, "session.open", launch(mode)).unwrap();
        assert_eq!(opened["av"]["aspect_ratio"], json!(initial));
        call(&mut s, "run.step_frames", json!({"frames":2})).unwrap();
        let info = call(&mut s, "session.info", json!({})).unwrap();
        assert_eq!(info["av"]["width"], 16);
        assert_eq!(info["av"]["aspect_ratio"], json!(resized));
    }
}

#[test]
fn native_bad_hello_and_crashes_keep_other_sessions_alive() {
    let mut s = server();
    call(&mut s, "session.open", json!({"path":"ng"})).unwrap();
    for mode in [
        "magic", "eof", "fps", "rate", "wrong", "partial", "zero", "fraction", "negative",
    ] {
        let mut args = launch(mode);
        args["keep_open"] = false.into();
        let err = call(&mut s, "session.open", args).unwrap_err();
        assert!(err.contains("hello"), "{err}");
        if matches!(mode, "magic" | "eof") {
            assert!(err.contains("fixture crashed"), "{err}");
            assert!(err.len() < 9000);
        }
        assert_eq!(
            call(&mut s, "session.info", json!({})).unwrap()["system"],
            "Neo Geo"
        );
    }
}

#[test]
fn native_console_pulse_reports_the_step_and_release_errors() {
    let mut s = pair("counter");
    let err = call(&mut s, "input.console", json!({"action":"coin1"})).unwrap_err();
    assert!(
        err.contains("Invalid TPB1") && err.contains("disconnected"),
        "{err}"
    );
}

#[test]
fn native_bad_step_disconnects_without_publishing_a_frame() {
    for mode in ["length", "counter", "alignment", "geometry"] {
        let mut s = pair(mode);
        let err = call(&mut s, "run.step_frames", json!({})).unwrap_err();
        assert!(err.contains("Invalid TPB1"), "{err}");
        assert_eq!(call(&mut s, "run.status", json!({})).unwrap()["frame"], 0);
        assert!(
            call(&mut s, "run.step_frames", json!({}))
                .unwrap_err()
                .contains("disconnected")
        );
    }
}

#[test]
fn native_timeout_covers_both_read_and_blocked_write() {
    let mut s = server();
    for mode in ["hang", "no_read"] {
        let mut args = launch(mode);
        args["timeout_ms"] = 500.into();
        let start = Instant::now();
        let result = call(&mut s, "session.open", args);
        let err = if mode == "hang" {
            result.unwrap_err()
        } else {
            result.unwrap();
            call(&mut s, "native.inspect", json!({"query":"x".repeat(1<<20)})).unwrap_err()
        };
        assert!(err.contains("timed out"), "{err}");
        assert!(start.elapsed() < Duration::from_secs(10));
    }
}

#[test]
fn native_close_and_drop_request_shutdown_and_reap_the_port() {
    for (mode, close) in [("full", true), ("rgb", false), ("stubborn", true)] {
        let dir = Scratch::new(mode);
        let marker = dir.0.join("closed");
        let mut args = launch(mode);
        args["env"]["TOP_TPB_MARKER"] = json!(marker);
        let mut s = server();
        call(&mut s, "session.open", args).unwrap();
        let pid = call(&mut s, "native.inspect", json!({})).unwrap()["data"]["pid"]
            .as_u64()
            .unwrap();
        let start = Instant::now();
        if close {
            call(&mut s, "session.close", json!({"session":"pc"})).unwrap();
            assert_eq!(call(&mut s, "session.list", json!({})).unwrap()["count"], 0);
        } else {
            drop(s);
        }
        assert_eq!(fs::read_to_string(marker).unwrap(), "shutdown");
        assert!(start.elapsed() < Duration::from_secs(5));
        if cfg!(target_os = "linux") {
            assert!(!PathBuf::from(format!("/proc/{pid}")).exists());
        }
    }
}

#[test]
fn native_execution_requires_explicit_opt_in_and_checked_arguments() {
    let mut disabled = Server::new(Box::new(CompareOpener));
    assert!(call(&mut disabled, "session.open", launch("full")).is_err());
    let mut s = server();
    for invalid in [
        json!({"timeout_ms":0}),
        json!({"args":[3]}),
        json!({"env":{"KEY":1}}),
        json!({"env":{"A=B":"bad"}}),
        json!({"options":{}}),
        json!({"system":"md"}),
    ] {
        let mut args = launch("full");
        args.as_object_mut()
            .unwrap()
            .extend(invalid.as_object().unwrap().clone());
        assert!(call(&mut s, "session.open", args).is_err());
    }
    assert!(
        call(
            &mut s,
            "session.load_rom",
            json!({"system":"native","path":"ng"})
        )
        .is_err()
    );
}

#[test]
fn native_rejects_mismatched_checkpoint_frame() {
    let mut s = pair("bad_restore");
    call(&mut s, "run.step_frames", json!({})).unwrap();
    call(&mut s, "state.save", json!({})).unwrap();
    assert!(
        call(&mut s, "state.load", json!({}))
            .unwrap_err()
            .contains("checkpoint")
    );
}

#[test]
fn native_duration_carries_exact_fraction_through_checkpoint() {
    let mut s = pair("full");
    let step = json!({"a":"ref","b":"pc","duration_ms":100});
    call(&mut s, "compare.step", step.clone()).unwrap();
    call(&mut s, "state.save", json!({})).unwrap();
    for _ in 0..2 {
        let v = call(
            &mut s,
            "compare.step",
            json!({"a":"ref","b":"pc","duration_ms":901}),
        )
        .unwrap();
        assert_eq!(v["b"]["frame"], 60);
        call(&mut s, "state.load", json!({})).unwrap();
    }
    call(&mut s, "session.reset", json!({})).unwrap();
    assert_eq!(call(&mut s, "compare.step", step).unwrap()["b"]["frame"], 5);
}

#[test]
fn native_rollback_preserves_both_input_errors() {
    let mut s = pair("reject_release");
    let err = call(
        &mut s,
        "compare.step",
        json!({"a":"pc","b":"ref",
        "input_a":{"buttons":["a"]},"input_b":{"port":99,"buttons":["b"]}}),
    )
    .unwrap_err();
    assert!(
        err.contains("unsupported port") && err.contains("release refused"),
        "{err}"
    );
    assert_eq!(call(&mut s, "run.status", json!({})).unwrap()["frame"], 0);
}

#[test]
fn native_reference_allows_host_search_without_checkpoints() {
    let mut s = pair("full");
    call(&mut s, "run.step_frames", json!({})).unwrap();
    call(
        &mut s,
        "session.open",
        json!({"name":"host","path":"no-state"}),
    )
    .unwrap();
    let result = call(
        &mut s,
        "compare.find_frame",
        json!({"a":"host","b":"pc","max_frames":2}),
    )
    .unwrap();
    assert_eq!(result["frames_searched"], 2);
    assert!(result["restored_frame"].is_null());
}
