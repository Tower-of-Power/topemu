// SPDX-License-Identifier: MPL-2.0
//! JSON-RPC driving the real process adapter and media-free MS01 peers.

use std::path::Path;

use serde_json::{Value, json};

use super::{CompareOpener, call, native};
use crate::Server;

fn launch(mode: &str) -> Value {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../top-mame-seat/tests");
    let mono = json!({"tag":":mono","channel":0});
    json!({
        "name":"ref","system":"mame","path":dir.join("peer.py"),"rompath":dir,
        "driver":mode,"timeout_ms":5000,"speakers":[mono,mono],
        "bindings":[
            {"port":0,"button":2,"tag":":SYSTEM","mask":1,"token":"COIN1"},
            {"port":1,"button":8,"tag":":P2","mask":128,"token":"P2_BUTTON1"}
        ]
    })
}

fn server() -> Server {
    Server::new(Box::new(CompareOpener)).with_native_ports()
}

fn open(mode: &str) -> Server {
    let mut s = server();
    let result = call(&mut s, "session.open", launch(mode)).unwrap();
    assert_eq!(result["system"], "mame");
    assert_eq!(result["canonical"], false);
    assert_eq!(result["origin"]["frame"], 42);
    assert_eq!(result["debugger"], false);
    assert_eq!(result["screen"], ":screen");
    s
}

#[test]
fn explicit_trust_and_strict_schema_before_replacing_a_session() {
    let mut s = Server::new(Box::new(CompareOpener));
    assert!(call(&mut s, "session.open", launch("slow")).is_err());
    let mut s = s.with_native_ports();
    call(&mut s, "session.load_rom", json!({"path":"ng"})).unwrap();
    let implicit = json!({"path":"ng","system":"mame"});
    assert!(call(&mut s, "session.load_rom", implicit).is_err());
    for (key, bad) in [
        ("driver", json!("-help")),
        ("rompath", json!(".")),
        ("driver", Value::Null),
        ("rompath", Value::Null),
        ("path", json!("mame")),
        ("timeout_ms", json!(0)),
        ("timeout_ms", json!(600_001)),
        ("speakers", json!([])),
        ("bindings", json!([{}])),
        ("args", json!([])),
        ("env", json!({})),
        ("options", json!({})),
        ("cwd", json!("/")),
        ("bios", json!("other")),
        ("base_dir", json!("other")),
        ("core", json!("other")),
        ("claim", json!("Hardcore")),
        ("system", json!("native")),
        ("system", json!("md")),
        ("media", json!({"video": "opengl"})),
        ("media", json!({"-cart": "frogger"})),
        ("media", json!({"cart": "-console"})),
        ("media", json!({"cart": "../escape.bin"})),
        ("media", json!({"cart": "bad\0name"})),
        ("rotate", json!(45)),
        ("rotate", json!(360)),
    ] {
        let mut args = launch("slow");
        args["keep_open"] = false.into();
        args[key] = bad;
        assert!(call(&mut s, "session.open", args).is_err(), "{key}");
    }
    let mut both = launch("slow");
    both["rotate"] = json!(90);
    both["upright"] = json!(true);
    assert!(call(&mut s, "session.open", both).is_err());
    for key in ["media", "rotate", "upright"] {
        let mut non_mame = json!({"path":"ng", "keep_open":true});
        non_mame[key] = match key {
            "media" => json!({"cart": "frogger"}),
            "rotate" => json!(90),
            _ => json!(true),
        };
        assert!(call(&mut s, "session.open", non_mame).is_err(), "{key}");
    }
    let mut extra_binding = launch("slow");
    extra_binding["bindings"][0]["extra"] = json!(1);
    assert!(call(&mut s, "session.open", extra_binding).is_err());
    let mut dup_key = launch("slow");
    dup_key["bindings"] = json!([
        {"port":0,"button":0,"tag":":A","mask":1,"token":"KEYBOARD","key":"1"},
        {"port":0,"button":1,"tag":":A","mask":2,"token":"KEYBOARD","key":"1"}
    ]);
    assert!(call(&mut s, "session.open", dup_key).is_err());
    let mut args = launch("slow");
    args["bindings"][1]["button"] = json!(256);
    assert!(call(&mut s, "session.open", args).is_err());
    assert!(call(&mut s, "session.open", launch("old")).is_err());
    assert_eq!(
        call(&mut s, "session.list", json!({})).unwrap()["active"],
        "session-1"
    );
}

#[test]
fn compares_with_tpb1_and_a_console_and_restores_the_actual_best_cut() {
    let mut s = open("slow");
    call(&mut s, "session.open", native::launch("full")).unwrap();
    call(
        &mut s,
        "session.open",
        json!({"path":"ng","name":"console"}),
    )
    .unwrap();
    let step = call(
        &mut s,
        "compare.step",
        json!({
            "a":"pc","b":"ref","frames":2,
            "input_a":{"buttons":["coin"]},"input_b":{"buttons":["select"]}
        }),
    )
    .unwrap();
    assert_eq!(step["canonical"], false);
    assert_eq!(step["b"]["frame"], 2);
    let pair = json!({"a":"ref","b":"pc"});
    let pixel = call(
        &mut s,
        "compare.pixel",
        json!({"a":"ref","b":"pc","x":0,"y":0}),
    )
    .unwrap();
    assert_eq!(pixel["a"], json!([0, 0, 4]));
    for tool in ["compare.frames", "compare.audio", "compare.palette"] {
        let result = call(&mut s, tool, pair.clone()).unwrap();
        assert_eq!(result["canonical"], false);
    }
    let strip = call(
        &mut s,
        "compare.filmstrip",
        json!({
            "a":"ref","b":"pc","count":3,"every_ms":30,"inline":false
        }),
    )
    .unwrap();
    assert_eq!(strip["steps"][2]["frame_a"], 5);
    let search = call(
        &mut s,
        "compare.find_frame",
        json!({
            "a":"ref","b":"pc","max_frames":3
        }),
    )
    .unwrap();
    let info = call(&mut s, "session.info", json!({"session":"ref"})).unwrap();
    assert_eq!(search["restored_frame"], search["best"]["frame"]);
    assert_eq!(info["status"]["frame"], search["restored_frame"]);
    assert_eq!(info["status"]["masterClock"], search["restored_frame"]);
    assert_eq!(info["status"]["clock_domain"], "mame_frame");
    let pair = json!({"a":"console","b":"ref"});
    call(&mut s, "compare.step", pair.clone()).unwrap();
    call(&mut s, "compare.audio", pair).unwrap();
    assert_eq!(call(&mut s, "session.list", json!({})).unwrap()["count"], 3);
}

#[test]
fn mapped_input_and_parked_reads_preserve_the_clock_and_real_sound_gaps() {
    let mut s = open("fast");
    assert!(call(&mut s, "video.screenshot", json!({})).is_err());
    call(&mut s, "input.set", json!({"port":1,"buttons":["a"]})).unwrap();
    call(&mut s, "input.console", json!({"action":"coin1"})).unwrap();
    assert_eq!(
        call(&mut s, "audio.status", json!({})).unwrap()["retained_frames"],
        0
    );
    let regs = call(
        &mut s,
        "cpu.registers",
        json!({"device":":cpu","register":"PC"}),
    )
    .unwrap();
    assert_eq!(regs["registers"][0]["value"], 0x1235);
    let ram = json!({"cpu":":cpu","memory":"program","address":"0x64","length":3});
    for tool in ["mem.read", "memory.read", "cpu.read_memory"] {
        assert_eq!(call(&mut s, tool, ram.clone()).unwrap()["hex"], "00ff01");
    }
    for (tool, args) in [
        ("input.set", json!({"buttons":["b"]})),
        ("input.console", json!({"action":"unknown"})),
        ("cpu.registers", json!({"cpu":":cpu","register":"missing"})),
        (
            "mem.read",
            json!({"cpu":":cpu","memory":"program","address":100,"length":4097}),
        ),
        (
            "cpu.write_registers",
            json!({"cpu":":cpu","values":{"PC":0}}),
        ),
        (
            "mem.write",
            json!({"cpu":":cpu","memory":"program","address":100,"bytes":[0]}),
        ),
        ("run.step", json!({})),
        ("session.reset", json!({"kind":"power"})),
        ("state.load", json!({"path":"not-a-file"})),
        ("state.save", json!({"path":"unavailable"})),
    ] {
        assert!(call(&mut s, tool, args).is_err(), "{tool}");
    }
    let pads = call(&mut s, "input.get", json!({})).unwrap();
    assert_eq!(pads["pads"][0]["mask"], 0);
    assert_eq!(pads["pads"][1]["mask"], 256);
    assert_eq!(call(&mut s, "run.stop", json!({})).unwrap()["frame"], 1);
    call(&mut s, "state.save", json!({})).unwrap();
    call(&mut s, "session.reset", json!({"kind":"soft"})).unwrap();
    call(&mut s, "run.step", json!({"mode":"field"})).unwrap();
    assert_eq!(
        call(&mut s, "audio.status", json!({})).unwrap()["retained_frames"],
        960
    );
    for tool in [
        "audio.analyze",
        "video.screenshot",
        "video.analyze",
        "video.export_frame",
    ] {
        assert_eq!(call(&mut s, tool, json!({})).unwrap()["canonical"], false);
    }
    let restored = call(&mut s, "state.load", json!({})).unwrap();
    assert_eq!(restored["stamp"]["frame"], 43);
    assert_eq!(
        call(&mut s, "audio.status", json!({})).unwrap()["retained_frames"],
        0
    );
    call(
        &mut s,
        "input.tap",
        json!({"buttons":["select"],"hold_frames":1}),
    )
    .unwrap();
    assert_eq!(
        call(&mut s, "run.step_until", json!({"mode":"change"})).unwrap()["frames"],
        1
    );
}

#[test]
fn bad_child_is_retired_at_its_last_cut_and_neighbors_survive() {
    let mut s = server();
    call(&mut s, "session.open", json!({"path":"ng","name":"ok"})).unwrap();
    for mode in ["crash", "stale", "partial", "drift", "hang"] {
        let mut args = launch(mode);
        args["timeout_ms"] = 2000.into();
        call(&mut s, "session.open", args).unwrap();
        for _ in 0..2 {
            assert!(call(&mut s, "run.step_frames", json!({})).is_err());
        }
        let status = call(&mut s, "run.status", json!({})).unwrap();
        assert_eq!(status["stopped_at"]["retired"], true);
        assert_eq!(status["frame"], 0);
        assert!(call(&mut s, "video.screenshot", json!({})).is_err());
        assert_eq!(
            call(&mut s, "audio.status", json!({})).unwrap()["retained_frames"],
            0
        );
        call(&mut s, "session.close", json!({})).unwrap();
        call(&mut s, "run.step_frames", json!({"session":"ok"})).unwrap();
    }
}

#[test]
fn rejected_pair_input_rolls_back_and_a_bad_load_keeps_the_last_good_cut() {
    let mut s = open("badload");
    call(&mut s, "session.open", json!({"path":"ng","name":"ours"})).unwrap();
    let args = json!({
        "a":"ours","b":"ref","duration_ms":50,
        "input_a":{"buttons":["a"]},"input_b":{"buttons":["b"]}
    });
    assert!(call(&mut s, "compare.step", args).is_err());
    assert_eq!(
        call(&mut s, "input.get", json!({})).unwrap()["pads"],
        json!([])
    );
    assert_eq!(call(&mut s, "run.status", json!({})).unwrap()["frame"], 0);
    call(&mut s, "session.select", json!({"target":"ref"})).unwrap();
    call(&mut s, "audio.capture", json!({"enabled":false})).unwrap();
    call(&mut s, "run.step_device", json!({"mode":"field"})).unwrap();
    assert_eq!(
        call(&mut s, "audio.status", json!({})).unwrap()["retained_frames"],
        0
    );
    call(&mut s, "state.save", json!({})).unwrap();
    call(&mut s, "audio.capture", json!({})).unwrap();
    call(&mut s, "run.step_frames", json!({})).unwrap();
    let scratch = native::Scratch::new("mame");
    let file = scratch.0.join("capture.wav");
    let exported = call(&mut s, "audio.export_wav", json!({"path":file})).unwrap();
    let wav = std::fs::read(file).unwrap();
    assert_eq!(exported["canonical"], false);
    assert_eq!(&wav[..4], b"RIFF");
    assert_eq!(wav.len(), 44 + 960 * 4);
    call(&mut s, "audio.clear", json!({})).unwrap();
    assert!(call(&mut s, "state.load", json!({})).is_err());
    let status = call(&mut s, "run.status", json!({})).unwrap();
    assert_eq!(status["frame"], 2);
    assert_eq!(status["stamp"]["frame"], 44);
    assert_eq!(status["stopped_at"]["retired"], true);
    assert!(call(&mut s, "run.step_frames", json!({})).is_err());
}

#[test]
fn mame_duration_carries_time_across_rates_and_rejects_extreme_rates_atomically() {
    let mut s = open("retime");
    let mut other = launch("slow");
    other["name"] = "other".into();
    call(&mut s, "session.open", other).unwrap();
    let pair = |ms| json!({"a":"other","b":"ref","duration_ms":ms});
    // At 62.5 Hz this leaves 15 ms. The next 5 ms buy two 100 Hz fields.
    let first = call(&mut s, "compare.step", pair(31)).unwrap();
    assert_eq!(first["b"]["frames"], 1);
    assert_eq!(first["b"]["virtual_time_ms"], 16.0);
    let next = call(&mut s, "compare.step", pair(5)).unwrap();
    assert_eq!(next["b"]["frames"], 2);
    assert_eq!(next["b"]["elapsed_ms"], 20.0);
    assert_eq!(next["b"]["virtual_time_ms"], 36.0);

    // A one-attosecond nominal period cannot be used for duration requests.
    // Neither side may spend its budget or advance before the refusal.
    let err = call(&mut s, "compare.step", pair(19)).unwrap_err();
    assert!(err.contains("frame rate"));
    call(&mut s, "run.step_frames", json!({"session":"ref"})).unwrap();
    let resumed = call(&mut s, "compare.step", pair(4)).unwrap();
    assert_eq!(resumed["a"]["start_frame"], 1);
    assert_eq!(resumed["a"]["frames"], 1);
    assert_eq!(resumed["b"]["start_frame"], 4);
    assert_eq!(resumed["b"]["frames"], 0);
}

#[test]
fn search_reports_the_current_cut_if_a_later_checkpoint_is_refused() {
    let mut s = open("firstsave");
    let mut target = launch("slow");
    target["name"] = "target".into();
    call(&mut s, "session.open", target).unwrap();
    call(&mut s, "compare.step", json!({"a":"ref","b":"target"})).unwrap();
    call(&mut s, "run.step_frames", json!({"session":"target"})).unwrap();
    // Frame two is an exact match, but only frame one could be saved.
    let pair = json!({"a":"ref","b":"target","max_frames":2});
    let error = call(&mut s, "compare.find_frame", pair).unwrap_err();
    assert!(error.contains("checkpoint failed at frame 2"));
    let status = call(&mut s, "run.status", json!({"session":"ref"})).unwrap();
    assert_eq!(status["frame"], 2);
    assert!(status["stopped_at"].is_null());
    call(&mut s, "run.step_frames", json!({"session":"ref"})).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn lua_bootstrap_inspection_and_unsupported_checkpoints_fail_closed() {
    let mut s = server();
    let mut args = launch("synthetic");
    args["path"] = json!(Path::new(args["rompath"].as_str().unwrap()).join("machine.lua"));
    call(&mut s, "session.open", args).unwrap();
    let regs = call(
        &mut s,
        "cpu.registers",
        json!({"cpu":":cpu","register":"WIDE"}),
    )
    .unwrap();
    assert_eq!(regs["registers"][0]["display"], "0xffffffffffffffff");
    let mut ram = json!({"cpu":":cpu","memory":"ambiguous","address":101,"length":2});
    assert!(call(&mut s, "mem.read", ram.clone()).is_err());
    ram["memory"] = "program".into();
    assert_eq!(
        call(&mut s, "mem.read", ram).unwrap()["bytes"],
        json!([241, 242])
    );
    call(&mut s, "session.open", json!({"path":"ng","name":"ours"})).unwrap();
    let mut pair = json!({"a":"ref","b":"ours","max_frames":2});
    call(&mut s, "compare.step", json!({"a":"ref","b":"ours"})).unwrap();
    assert!(call(&mut s, "compare.find_frame", pair.clone()).is_err());
    pair["restore_best"] = false.into();
    let found = call(&mut s, "compare.find_frame", pair).unwrap();
    assert_eq!(found["start_frame"], 1);
    assert_eq!(found["frames_searched"], 2);
    assert_eq!(found["restored_frame"], Value::Null);
}

#[test]
fn device_slots_reach_the_peer_in_order_and_only_appear_when_selected() {
    let mut s = server();
    let default = call(&mut s, "session.open", launch("defaults")).unwrap();
    assert!(default.get("slots").is_none());

    let mut args = launch("slots");
    args["keep_open"] = false.into();
    args["media"] = json!({"cart":"example"});
    let slots = json!({"joy2":"paddles","joy1":"joy"});
    args["slots"].clone_from(&slots);
    let opened = call(&mut s, "session.open", args).unwrap();
    assert_eq!(opened["slots"], slots);
    assert_eq!(
        call(&mut s, "session.info", json!({})).unwrap()["slots"],
        slots
    );
}

#[test]
fn invalid_device_slots_cannot_replace_the_active_session() {
    let mut s = open("slow");
    for slots in [
        json!([]),
        json!({"joy1":1}),
        json!({"joy1":null}),
        json!({"joy1":"joy","video":"none"}),
        json!({"rompath":"here"}),
        json!({"autoboot_script":"script"}),
        json!({"cart":"joy"}),
        json!({"-joy1":"joy"}),
        json!({"joy 1":"joy"}),
        json!({"joy1":"-video"}),
        json!({"joy1":"joy "}),
        json!({"joy1":"a/b"}),
        json!({"joy1":""}),
    ] {
        let mut args = launch("slow");
        args["keep_open"] = false.into();
        args["media"] = json!({"cart":"example"});
        args["slots"] = slots;
        let err = call(&mut s, "session.open", args).unwrap_err();
        assert!(err.contains("slots"), "{err}");
    }
    let console = json!({"path":"ng","slots":{"joy1":"joy"}});
    assert!(call(&mut s, "session.open", console).is_err());
    let sessions = call(&mut s, "session.list", json!({})).unwrap();
    assert_eq!(sessions["active"], "session-1");
    assert_eq!(sessions["count"], 1);
}

#[test]
fn media_slots_and_keyboard_input_key_work_over_mcp() {
    let mut s = server();

    // 1. Validated media slots pass cleanly and appear in session metadata.
    let mut media_args = launch("media");
    media_args["name"] = "home".into();
    media_args["media"] = json!({"cart": "frogger", "flop1": "/roms/frogger.d64"});
    let opened = call(&mut s, "session.open", media_args).unwrap();
    assert_eq!(
        opened["media"],
        json!({"cart": "frogger", "flop1": "/roms/frogger.d64"})
    );

    // 2. input.key presses, releases, and taps MAME keyboard bindings without disturbing other keys.
    let mut kbd_args = launch("keyboard");
    kbd_args["name"] = "kbd".into();
    kbd_args["bindings"] = json!([
        {"port":0,"button":0,"tag":":ROW0","mask":1,"token":"KEYBOARD","key":"1"},
        {"port":0,"button":1,"tag":":ROW0","mask":2,"token":"KEYBOARD","key":"ENTER"},
        {"port":1,"button":4,"tag":":ROW1","mask":16,"token":"KEYBOARD","key":"SPACE"}
    ]);
    let kbd_opened = call(&mut s, "session.open", kbd_args).unwrap();
    assert_eq!(kbd_opened["bindings"][0]["key"], "1");
    call(&mut s, "input.key", json!({"key": "1", "pressed": true})).unwrap();
    call(
        &mut s,
        "input.key",
        json!({"key": "enter", "pressed": true}),
    )
    .unwrap();
    let pads = call(&mut s, "input.get", json!({})).unwrap();
    assert_eq!(pads["pads"][0]["mask"], 3);
    call(&mut s, "input.key", json!({"key": "1", "pressed": false})).unwrap();
    let pads = call(&mut s, "input.get", json!({})).unwrap();
    assert_eq!(pads["pads"][0]["mask"], 2);
    let tapped = call(
        &mut s,
        "input.key",
        json!({"key": "space", "hold_frames": 2, "wait_frames": 1}),
    )
    .unwrap();
    assert_eq!(tapped["port"], 1);
    assert_eq!(tapped["frames"], 3);
    assert_eq!(tapped["pressed"], false);
    assert_eq!(tapped["canonical"], false);
    let pads = call(&mut s, "input.get", json!({})).unwrap();
    assert_eq!(pads["pads"][0]["mask"], 2);
    assert_eq!(pads["pads"][1]["mask"], 0);
    // Ambiguous token, unknown key, and invalid hold/wait combinations fail cleanly.
    assert!(call(&mut s, "input.key", json!({"key": "KEYBOARD"})).is_err());
    assert!(call(&mut s, "input.key", json!({"key": "UNKNOWN"})).is_err());
    assert!(
        call(
            &mut s,
            "input.key",
            json!({"key": "1", "pressed": false, "hold_frames": 1})
        )
        .is_err()
    );
    assert!(call(&mut s, "input.key", json!({"key": "1", "wait_frames": 1})).is_err());
}

#[test]
fn upright_and_explicit_rotation_work_over_mcp() {
    let mut s = server();

    let mut raw_cfg = launch("rot90");
    raw_cfg["name"] = "raw".into();
    let raw = call(&mut s, "session.open", raw_cfg).unwrap();
    assert_eq!(raw["av"]["width"], 3);
    assert_eq!(raw["av"]["height"], 2);
    assert_eq!(raw["orientation"]["rotation"], 90);
    assert_eq!(raw["applied_orientation"]["rotation"], 0);
    call(&mut s, "run.step_frames", json!({"session": "raw"})).unwrap();

    let mut upright_cfg = launch("rot90");
    upright_cfg["name"] = "up".into();
    upright_cfg["upright"] = true.into();
    let upright = call(&mut s, "session.open", upright_cfg).unwrap();
    assert_eq!(upright["av"]["width"], 2);
    assert_eq!(upright["av"]["height"], 3);
    assert_eq!(upright["orientation"]["rotation"], 90);
    assert_eq!(upright["applied_orientation"]["rotation"], 90);
    call(&mut s, "run.step_frames", json!({"session": "up"})).unwrap();

    let mut ccw_cfg = launch("rot90");
    ccw_cfg["name"] = "ccw".into();
    ccw_cfg["rotate"] = 270.into();
    let ccw = call(&mut s, "session.open", ccw_cfg).unwrap();
    assert_eq!(ccw["av"]["width"], 2);
    assert_eq!(ccw["av"]["height"], 3);
    assert_eq!(ccw["applied_orientation"]["rotation"], 270);
    call(&mut s, "run.step_frames", json!({"session": "ccw"})).unwrap();

    // Pixel (0,0) in XRGB8888 [b, g, r, 0] -> RGB [r, g, b]:
    // raw(0,0) = pixel 1 -> [21, 11, 1]
    // up(0,0)  = pixel 4 -> [24, 14, 4]
    // ccw(0,0) = pixel 3 -> [23, 13, 3]
    let first_pair = call(
        &mut s,
        "compare.pixel",
        json!({"a": "raw", "b": "up", "x": 0, "y": 0}),
    )
    .unwrap();
    assert_eq!(first_pair["a"], json!([21, 11, 1]));
    assert_eq!(first_pair["b"], json!([24, 14, 4]));
    let second_pair = call(
        &mut s,
        "compare.pixel",
        json!({"a": "up", "b": "ccw", "x": 0, "y": 0}),
    )
    .unwrap();
    assert_eq!(second_pair["a"], json!([24, 14, 4]));
    assert_eq!(second_pair["b"], json!([23, 13, 3]));
}

#[cfg(target_os = "linux")]
#[test]
fn mame_post_steps_singly_and_in_a_batch_across_screen_counter_reset() {
    for batch in [1, 300] {
        let mut s = server();
        let mut args = launch("post");
        args["path"] = json!(Path::new(args["rompath"].as_str().unwrap()).join("machine.lua"));
        call(&mut s, "session.open", args).unwrap();
        for i in 1..=300 / batch {
            let step = call(
                &mut s,
                "run.step_frames",
                json!({"session":"ref","frames":batch}),
            )
            .unwrap();
            assert_eq!(step["frames"], batch);
            let status = &step["status"];
            assert_eq!(status["frame"], i * batch);
            assert_eq!(status["masterClock"], i * batch);
            if i * batch == 201 {
                assert_eq!(status["stamp"]["frame"], 0);
            }
        }
        let status = call(&mut s, "run.status", json!({})).unwrap();
        assert_eq!(status["stamp"]["frame"], 99);
        assert!(status["stopped_at"].is_null());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn lua_bootstrap_mirrored_ram_keyboard_and_svg_work_over_mcp() {
    let mut s = server();
    let mut args = launch("synthetic");
    args["path"] = json!(Path::new(args["rompath"].as_str().unwrap()).join("machine.lua"));
    args["bindings"] = json!([
        {"port":0,"button":0,"tag":":KBD1","mask":4,"token":"KEYBOARD","key":"1"},
        {"port":1,"button":1,"tag":":KBD2","mask":8,"token":"KEYBOARD","key":"ENTER"}
    ]);
    call(&mut s, "session.open", args).unwrap();
    let mirrored = call(
        &mut s,
        "mem.read",
        json!({"cpu":":cpu","memory":"mirrored","address":"0x8008","length":4}),
    )
    .unwrap();
    assert_eq!(mirrored["bytes"], json!([240, 241, 242, 243]));
    let wrapped = call(
        &mut s,
        "mem.read",
        json!({"cpu":":cpu","memory":"mirrored","address":"0x4002","length":4}),
    )
    .unwrap();
    assert_eq!(wrapped["bytes"], json!([30, 40, 10, 20]));
    assert!(
        call(
            &mut s,
            "mem.read",
            json!({"cpu":":cpu","memory":"mirrored","address":"0xd100","length":2})
        )
        .is_err()
    );
    call(&mut s, "input.key", json!({"key":"1","pressed":true})).unwrap();
    call(&mut s, "input.key", json!({"key":"ENTER","hold_frames":1})).unwrap();
    // Exhaust the 3 synthetic unsupported-save attempts, then save at frame 1,
    // advance 5 frames to frame 6, and verify state.load restores frame 1 cleanly.
    for _ in 0..3 {
        assert!(call(&mut s, "state.save", json!({"slot":"home"})).is_err());
    }
    let saved = call(&mut s, "state.save", json!({"slot":"home"})).unwrap();
    assert_eq!(saved["frame"], 1);
    call(&mut s, "run.step_frames", json!({"frames":5})).unwrap();
    assert_eq!(call(&mut s, "run.status", json!({})).unwrap()["frame"], 6);
    let loaded = call(&mut s, "state.load", json!({"slot":"home"})).unwrap();
    assert_eq!(loaded["frame"], 1);
    call(&mut s, "run.step_frames", json!({"frames":1})).unwrap();
    assert_eq!(call(&mut s, "run.status", json!({})).unwrap()["frame"], 2);

    let mut svg = launch("svg");
    svg["name"] = "vfd".into();
    svg["path"] = json!(Path::new(svg["rompath"].as_str().unwrap()).join("machine.lua"));
    let opened = call(&mut s, "session.open", svg).unwrap();
    assert_eq!(opened["av"]["width"], 4);
    assert_eq!(opened["av"]["height"], 2);
    call(&mut s, "run.step_frames", json!({"session":"vfd"})).unwrap();
    let shot = call(
        &mut s,
        "video.screenshot",
        json!({"session":"vfd","inline":false}),
    )
    .unwrap();
    assert_eq!(shot["width"], 4);
    assert_eq!(shot["height"], 2);
}

#[cfg(target_os = "linux")]
#[test]
fn mame_zx81_cassette_and_anonymous_ram_at_a_parked_cut() {
    let mut s = server();
    let mut args = launch("zx81");
    args["path"] = json!(Path::new(args["rompath"].as_str().unwrap()).join("machine.lua"));
    args["media"] = json!({"cass":"synthetic"});
    call(&mut s, "session.open", args).unwrap();
    let status = call(&mut s, "run.status", json!({})).unwrap();
    assert_eq!(
        status["tape"],
        json!({"tag":":cassette","position":0.0,"length":30.0,"playing":false,"stopped":true,"motor_state":true})
    );
    for args in [
        json!({"action":"cue","load":0}),
        json!({"action":"play","load":1}),
        json!({"action":"stop","tag":":other"}),
    ] {
        assert!(call(&mut s, "media.tape", args).is_err());
    }
    for action in ["play", "status", "stop", "rewind"] {
        let result = call(
            &mut s,
            "media.tape",
            json!({"action":action,"tag":":cassette"}),
        )
        .unwrap();
        assert_eq!(
            result["status"]["tape"]["playing"],
            matches!(action, "play" | "status")
        );
        assert_eq!(result["status"]["stamp"], status["stamp"]);
    }
    let mut ram =
        json!({"session":"ref","cpu":":maincpu","memory":"program","address":16384,"length":10});
    assert_eq!(
        call(&mut s, "memory.read", ram.clone()).unwrap()["hex"],
        "00010203040506070809"
    );
    ram["address"] = json!(0x667d);
    ram["length"] = json!(793);
    let data = call(&mut s, "memory.read", ram.clone()).unwrap();
    assert_eq!(data["bytes"].as_array().unwrap().len(), 793);
    assert_eq!(data["bytes"][0], 0x7d);
    ram["address"] = json!(0x8000);
    assert!(call(&mut s, "memory.read", ram).is_err());
    assert!(call(&mut s, "state.save", json!({})).is_err());
    assert_eq!(call(&mut s, "run.status", json!({})).unwrap(), status);
}
