// SPDX-License-Identifier: MPL-2.0
//! The same sound driver runs from M1, SM1 and uploaded CD RAM.

use super::{
    NgcdSession, Server, assert_same_state, call, logs_server, ngcd_with_program, saved_state,
};
use serde_json::{Value, json};
use top_host_api::CoreSession;

const TOOL: &str = "ym2610.provenance";

pub(super) const MAIN: [u16; 14] = [
    0x701f, 0x51c8, 0xfffe, // wait for the NMI gate
    0x13fc, 0x005a, 0x0032, 0x0000, // post $5a
    0x707f, 0x51c8, 0xfffe, // wait for the handler
    0x1239, 0x0032, 0x0000, // read the reply
    0x60fe,
];

/// Port, register and value. Port 0 waits 832 us in a `DJNZ` loop, enough for
/// about seven ADPCM-A bytes.
const WAIT: (u8, u8, u8) = (0, 0, 0);

// Both voices ask for $100-$2FF and stop long before the end.
const CART_FETCH: &[(u8, u8, u8)] = &[
    (6, 1, 0x3f),
    (6, 8, 0xdf),
    (6, 0x10, 1),
    (6, 0x20, 2),
    (6, 0, 1), // key A0
    WAIT,
    (6, 0, 0x81), // dump A0
    (4, 0x11, 0xc0),
    (4, 0x1b, 0xff),
    (4, 0x12, 1),
    (4, 0x14, 2),
    (4, 0x1a, 0x80),
    (4, 0x10, 0x80), // start B
    WAIT,
    (4, 0x10, 1), // reset B
];

// Play the first block of the upper PCM half twice.
const CD_FETCH: &[(u8, u8, u8)] = &[
    (6, 1, 0x3f),
    (6, 8, 0xdf),
    (6, 0x18, 8),
    (6, 0x28, 8),
    (6, 0, 1),
    WAIT,
    (6, 0, 0x81),
    WAIT,
    (6, 0, 1),
    WAIT,
    (6, 0, 0x81),
];

pub(super) fn driver(system: &str) -> Vec<u8> {
    let mut code = vec![0; 0x1_0000];
    code[..7].copy_from_slice(&[0x31, 0xfe, 0xff, 0xd3, 8, 0x18, 0xfe]); // SP, enable, spin
    if system.ends_with("-fetch") {
        let steps = if system == "cd-fetch" {
            CD_FETCH
        } else {
            CART_FETCH
        };
        let mut handler = vec![0xdb, 0]; // consume the command
        for &(port, reg, value) in steps {
            if port == 0 {
                handler.extend([6, 0, 0x10, 0xfe]); // LD B,0 and DJNZ
            } else {
                handler.extend([0x3e, reg, 0xd3, port, 0x3e, value, 0xd3, port + 1]);
            }
        }
        handler.extend([0xed, 0x45]); // RETN
        code[0x66..0x66 + handler.len()].copy_from_slice(&handler);
        return code;
    }
    if system.ends_with("-adpcm") {
        code[0x66..0x68].copy_from_slice(&[0xdb, 0]); // consume the command
        let mut pc = 0x68;
        for (port, reg, value) in [
            (6, 0x18, 8),
            (6, 0x28, 8), // A0 block $0800
            (6, 0, 0x21),
            (6, 0, 0xa1), // key and dump A0 + A5
            (4, 0x19, 0x34),
            (4, 0x1a, 0x12),
            (4, 0x10, 0x90),
            (4, 0x10, 0),
            (4, 0x10, 0x81),
        ] {
            code[pc..pc + 8].copy_from_slice(&[0x3e, reg, 0xd3, port, 0x3e, value, 0xd3, port + 1]);
            pc += 8;
        }
        code[pc..pc + 2].copy_from_slice(&[0xed, 0x45]); // RETN
        return code;
    }
    code[0x66..0x7e].copy_from_slice(&[
        0xdb, 0, // command
        0x3e, 8, 0xd3, 4, 0x3e, 11, 0xd3, 5, // A:8 = 11
        0x3e, 1, 0xd3, 6, 0x3e, 42, 0xd3, 7, // B:1 = 42
        0x3e, 0xa5, 0xd3, 12, 0xed, 0x45, // reply, RETN
    ]);
    code
}

pub(super) fn cd() -> NgcdSession {
    let mut code = vec![0x13fc, 1, 0xff, 0x0183]; // release sound CPU
    code.extend(MAIN);
    let mut session = ngcd_with_program(&code);
    session
        .probe()
        .unwrap()
        .edit_memory(
            top_host_api::AddressSpace(8),
            0,
            &driver("cd-chain")[..0x7e],
        )
        .unwrap();
    session
}

pub(super) fn cd_adpcm() -> NgcdSession {
    let mut code = vec![
        0x13fc, 1, 0xff, 0x0105, // select PCM
        0x13fc, 1, 0xff, 0x0123, // request the upload bus
        0x13fc, 1, 0xff, 0x01a3, // select upper half
        0x13fc, 0x55, 0xe0, 1, // install at PCM $80000
        0x13fc, 1, 0xff, 0x0183, // release Z80
    ];
    code.extend_from_slice(&MAIN[..MAIN.len() - 1]);
    code.extend([0x13fc, 0xaa, 0xe0, 1, 0x60fe]); // replace after key-on
    let mut session = ngcd_with_program(&code);
    session
        .probe()
        .unwrap()
        .edit_memory(
            top_host_api::AddressSpace(8),
            0,
            &driver("cd-adpcm")[..0xb2],
        )
        .unwrap();
    session
}

pub(super) fn cd_fetch() -> NgcdSession {
    let mut code = vec![
        0x13fc, 1, 0xff, 0x0105, // select PCM
        0x13fc, 1, 0xff, 0x0123, // request the upload bus
        0x13fc, 1, 0xff, 0x01a3, // select upper half
        0x13fc, 0x55, 0xe0, 1, // install at PCM $80000
        0x13fc, 1, 0xff, 0x0183, // release Z80
    ];
    code.extend_from_slice(&MAIN[..7]);
    code.extend([
        0x303c, 0x02ff, 0x51c8, 0xfffe, // 640 us, inside the first wait
        0x13fc, 0xaa, 0xe0, 1, 0x60fe, // replace the byte already played
    ]);
    let mut session = ngcd_with_program(&code);
    session
        .probe()
        .unwrap()
        .edit_memory(
            top_host_api::AddressSpace(8),
            0,
            &driver("cd-fetch")[..0x100],
        )
        .unwrap();
    session
}

fn control(server: &mut Server, action: &str) -> Value {
    call(server, TOOL, json!({"action":action})).unwrap()
}

fn check_chain(server: &mut Server, start: u32, store: u32, sound: u32) {
    let page = call(server, TOOL, json!({"action":"events","command":90})).unwrap();
    let rows = page["events"].as_array().unwrap();
    let kinds: Vec<_> = rows
        .iter()
        .map(|row| row["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        [
            "command_post",
            "nmi_raised",
            "nmi_accepted",
            "command_read",
            "ym_select",
            "ym_write",
            "ym_select",
            "ym_write",
            "reply_post",
            "reply_read",
        ]
    );
    assert!(
        rows.windows(2)
            .all(|pair| pair[0]["tick"].as_u64() <= pair[1]["tick"].as_u64())
    );
    assert_eq!(rows[0]["nmi_enabled"], true);
    assert_eq!(rows[0]["nmi"], true);
    assert_eq!(rows[1]["edge"], rows[2]["edge"]);
    let sample = rows[2]["sample_tick"].as_u64().unwrap();
    assert!(rows[1]["tick"].as_u64().unwrap() < sample);
    assert!(sample <= rows[2]["tick"].as_u64().unwrap());
    assert_eq!(rows[3]["value"], 90);
    assert_eq!(rows[8]["value"], 0xa5);
    assert_eq!(rows[9]["value"], 0xa5);
    assert_eq!(rows[9]["reply_sequence"], rows[8]["sequence"]);
    assert!(rows.iter().all(|r| r["epoch"] == rows[0]["sequence"]));
    for (i, offset) in [(0, 6), (9, 20)] {
        assert_eq!(rows[i]["producer_pc"], start + offset);
        assert_eq!(rows[i]["physical_pc"], (start & 0xffff) + offset);
        assert_eq!(rows[i]["producer_context"]["store"], store);
    }
    for (i, pc) in [
        (3, 0x66),
        (4, 0x6a),
        (5, 0x6e),
        (6, 0x72),
        (7, 0x76),
        (8, 0x7a),
    ] {
        assert_eq!(rows[i]["producer_pc"], pc);
        assert_eq!(rows[i]["physical_pc"], pc);
        let context = &rows[i]["producer_context"];
        assert_eq!(context["store"], sound);
        if sound == 8 {
            let history = call(server, "ngcd.overlays", json!({"store":8,"limit":64})).unwrap();
            let images = super::overlays_at(&history, pc);
            assert_eq!(images[0]["generation"], context["ordinal"]);
            assert_eq!(images[0]["segment"], context["segment"]);
            assert_ne!(context["ordinal"], "0");
        }
    }
    let first = call(server, TOOL, json!({"action":"writes","limit":1})).unwrap();
    assert_eq!(first["writes"][0], rows[5]);
    assert_eq!(first["next_offset"], 1);
    assert_eq!(rows[5]["bank"], 0);
    assert_eq!(rows[5]["reg"], 8);
    assert_eq!(rows[5]["value"], 11);
    let second = call(
        server,
        TOOL,
        json!({"action":"writes","bank":1,"reg":1,
        "epoch":rows[0]["sequence"],"after":first["last_sequence"]}),
    )
    .unwrap();
    assert_eq!(second["writes"], json!([rows[7]]));
    assert_eq!(second["more"], false);
    assert_eq!(rows[7]["value"], 42);
}

#[test]
fn sound_command_producers_match_across_a_replayed_cut() {
    for (board, start, store, sound) in [
        ("aes-chain", 0x120, 0x100, 0x101),
        ("mvs-chain", 0x120, 0x100, 3),
        ("cd-chain", 0xc0_0108, 3, 8),
    ] {
        let mut direct = logs_server(board);
        let mut split = logs_server(board);
        let mut plain = logs_server(board);
        for server in [&mut direct, &mut split] {
            assert_eq!(control(server, "start")["recording"], true);
        }
        let step = call(
            &mut split,
            "run.step",
            json!({"cpu":"z80","mode":"run_to",
            "address":0x6e,"max_frames":1}),
        )
        .unwrap();
        assert_eq!(step["completed"], true);
        assert_eq!(control(&mut split, "writes")["writes"], json!([]));
        for server in [&mut direct, &mut split, &mut plain] {
            call(server, "run.step_frames", json!({})).unwrap();
        }
        assert_eq!(
            control(&mut direct, "events"),
            control(&mut split, "events")
        );
        check_chain(&mut direct, start, store, sound);
        assert_same_state(
            &saved_state(&mut direct, "logs"),
            &saved_state(&mut plain, "logs"),
        );
        assert_same_state(
            &saved_state(&mut split, "logs"),
            &saved_state(&mut plain, "logs"),
        );
        let frozen = control(&mut direct, "stop");
        assert_eq!(frozen["recording"], false);
        assert_eq!(
            control(&mut direct, "writes")["writes"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(control(&mut direct, "clear")["available"], false);
    }
}

#[test]
fn cd_sound_producers_survive_cdl_and_transfer_restarts() {
    let mut server = logs_server("cd-chain");
    control(&mut server, "start");
    call(&mut server, "run.step_frames", json!({})).unwrap();
    let before = control(&mut server, "events");
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "cdl.clear", json!({})).unwrap();
    for action in ["enable", "clear", "disable"] {
        call(&mut server, "provenance.control", json!({"action":action})).unwrap();
    }
    assert_eq!(control(&mut server, "events"), before);
    check_chain(&mut server, 0xc0_0108, 3, 8);
}

#[test]
fn validation_and_state_load_preserve_the_probe_gate() {
    let mut server = logs_server("aes-chain");
    call(&mut server, "state.save", json!({})).unwrap();
    control(&mut server, "start");
    call(&mut server, "run.step_frames", json!({})).unwrap();
    let before = control(&mut server, "events");
    for args in [
        json!({"action":"clear","limit":1}),
        json!({"action":"start","epoch":1}),
        json!({"action":"writes","bank":2}),
        json!({"action":"events","command":256}),
        json!({"action":"writes","limit":513}),
        json!({"action":"adpcm","limit":513}),
        json!({"action":"events","limit":0}),
    ] {
        assert!(call(&mut server, TOOL, args).is_err());
    }
    assert_eq!(control(&mut server, "events"), before);
    call(&mut server, "state.load", json!({})).unwrap();
    assert_eq!(control(&mut server, "status")["available"], false);
    let mut claimed = logs_server("claimed");
    let mut other = super::super::open();
    for action in [
        "start", "events", "writes", "adpcm", "status", "clear", "stop",
    ] {
        for target in [&mut claimed, &mut other] {
            assert!(call(target, TOOL, json!({"action":action})).is_err());
        }
    }
}

fn check_adpcm_page(server: &mut Server, cd: bool) {
    let events = call(server, TOOL, json!({"action":"events","command":90})).unwrap();
    let post = &events["events"][0];
    assert_eq!(post["kind"], "command_post");
    let page = call(
        server,
        TOOL,
        json!({"action":"adpcm","epoch":post["sequence"],"limit":1}),
    )
    .unwrap();
    let key = &page["adpcm"][0];
    assert_eq!(key["engine"], "A");
    assert_eq!(key["producer_pc"], 0x7e);
    assert_eq!(key["physical_pc"], 0x7e);
    assert_eq!(key["command"], 90);
    assert_eq!(key["value"], 0x21);
    assert_eq!(key["voices"].as_array().unwrap().len(), 2);
    assert_eq!(key["voices"][0]["action"], "key_on");
    assert_eq!(key["voices"][1]["channel"], 5);
    let sample = &key["voices"][0]["requested"];
    assert_eq!(sample["spans"], json!([{"start":0x8_0000,"end":0x8_00ff}]));
    assert_eq!(page["next_offset"], 1);
    let rest = call(
        server,
        TOOL,
        json!({"action":"adpcm","command":90,"after":page["last_sequence"]}),
    )
    .unwrap();
    let rows = rest["adpcm"].as_array().unwrap();
    assert_eq!(rows[0]["voices"][1]["action"], "dump");
    assert_eq!(rest["more"], false);
    let filtered = call(
        server,
        TOOL,
        json!({"action":"adpcm","offset":1,"bank":1,"reg":0}),
    )
    .unwrap();
    assert_eq!(filtered["adpcm"], json!([rows[0]]));
    if cd {
        assert_eq!(rows.len(), 1);
        let history = call(server, "ngcd.overlays", json!({"store":6})).unwrap();
        let images = super::overlays_at(&history, 0x8_0000);
        assert_eq!(images.len(), 2);
        assert_ne!(images[0]["generation"], images[1]["generation"]);
        assert_eq!(sample["pcm_start"]["generation"], images[0]["generation"]);
        assert_eq!(sample["pcm_start"]["segment"], images[0]["segment"]);
        assert_eq!(key["producer_context"]["store"], 8);
    } else {
        assert!(sample["pcm_start"].is_null());
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[1]["voices"][0]["delta_n"], 0x34);
        assert_eq!(rows[2]["voices"][0]["delta_n"], 0x1234);
        let start = &rows[3];
        assert_eq!(start["engine"], "B");
        assert_eq!(start["producer_pc"], 0x9e);
        assert_eq!(start["epoch"], post["sequence"]);
        assert_eq!(start["voices"][0]["repeat"], true);
        let chip = call(server, "ym2610.inspect", json!({})).unwrap();
        assert_eq!(
            start["voices"][0]["nibble_hz"]["numerator"],
            chip["chip_hz"].as_u64().unwrap() * 0x1234
        );
        assert_eq!(start["voices"][0]["requested"]["end_addr"], 255);
        assert_eq!(rows[4]["voices"][0]["action"], "stop");
        assert_eq!(rows[5]["voices"][0]["action"], "reset");
    }
    for row in core::iter::once(key).chain(rows) {
        let source = events["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["sequence"] == row["sequence"])
            .unwrap();
        assert_eq!(source["kind"], "ym_write");
        for (field, value) in source.as_object().unwrap() {
            assert_eq!(row[field], *value);
        }
    }
}

#[test]
fn adpcm_requests_follow_committed_writes_without_changing_machine_state() {
    for board in ["aes-adpcm", "mvs-adpcm", "cd-adpcm"] {
        let mut observed = logs_server(board);
        let mut plain = logs_server(board);
        control(&mut observed, "start");
        let traced = call(&mut observed, "run.step_frames", json!({})).unwrap();
        let reference = call(&mut plain, "run.step_frames", json!({})).unwrap();
        assert!(traced["digests"]["aud1"].is_string());
        assert_eq!(traced["digests"], reference["digests"]);
        check_adpcm_page(&mut observed, board == "cd-adpcm");
        let before = control(&mut observed, "adpcm");
        control(&mut observed, "stop");
        assert_eq!(control(&mut observed, "adpcm")["adpcm"], before["adpcm"]);
        assert_same_state(
            &saved_state(&mut observed, "logs"),
            &saved_state(&mut plain, "logs"),
        );
    }
}

#[test]
fn cd_adpcm_keeps_the_upload_generation_across_capture_restarts() {
    for restart_cdl in [false, true] {
        let mut server = logs_server("cd-adpcm");
        control(&mut server, "start");
        call(
            &mut server,
            "provenance.control",
            json!({"action":"enable"}),
        )
        .unwrap();
        // Stop just after the PCM upload, before releasing the Z80.
        let step = call(
            &mut server,
            "run.step",
            json!({"cpu":"m68k","mode":"run_to","address":0xc0_0120,"max_frames":1}),
        )
        .unwrap();
        assert_eq!(step["completed"], true);
        call(&mut server, "provenance.control", json!({"action":"clear"})).unwrap();
        if restart_cdl {
            call(&mut server, "cdl.start", json!({})).unwrap();
            call(&mut server, "cdl.clear", json!({})).unwrap();
        }
        // The guest replaces the sample later in this same frame.
        call(&mut server, "run.step_frames", json!({})).unwrap();
        check_adpcm_page(&mut server, true);
    }
}

#[test]
fn adpcm_capture_between_setup_and_start_uses_programmed_blocks() {
    for pc in [0x7e, 0x9e] {
        let mut server = logs_server("aes-adpcm");
        let step = call(
            &mut server,
            "run.step",
            json!({"cpu":"z80","mode":"run_to","address":pc,"max_frames":1}),
        )
        .unwrap();
        assert_eq!(step["completed"], true);
        control(&mut server, "start");
        call(&mut server, "run.step_frames", json!({})).unwrap();
        let page = control(&mut server, "adpcm");
        assert_eq!(page["pre_capture"], true);
        let row = &page["adpcm"][0];
        assert!(row["epoch"].is_null());
        assert_eq!(row["producer_pc"], pc);
        let voice = &row["voices"][0];
        if pc == 0x7e {
            assert_eq!(voice["requested"]["start_addr"], 0x8_0000);
            assert_eq!(voice["requested"]["end_addr"], 0x8_00ff);
        } else {
            assert_eq!(voice["delta_n"], 0x1234);
            assert_eq!(voice["repeat"], true);
        }
    }
}

/// What each key-on asked for and what the chip read for it.
fn key_ons(server: &mut Server) -> Vec<(Value, Value)> {
    let page = control(server, "adpcm");
    let mut found = Vec::new();
    for row in page["adpcm"].as_array().unwrap() {
        for voice in row["voices"].as_array().unwrap() {
            if voice["action"] == "key_on" {
                found.push((voice["requested"].clone(), voice["observed"].clone()));
            } else {
                assert!(voice["observed"].is_null());
            }
        }
    }
    found
}

fn cdl(server: &mut Server, filter: &Value) -> Value {
    call(server, "cdl.get", json!({"version":2,"filter":filter})).unwrap()
}

fn record_fetches(server: &mut Server) {
    call(server, "cdl.start", json!({})).unwrap();
    control(server, "start");
}

#[test]
fn cartridge_coverage_holds_the_bytes_read_and_not_the_request() {
    for board in ["aes-fetch", "mvs-fetch"] {
        let mut direct = logs_server(board);
        let mut split = logs_server(board);
        let mut plain = logs_server(board);
        record_fetches(&mut direct);
        record_fetches(&mut split);
        // The cut falls in the first wait, while A0 plays.
        let step = call(
            &mut split,
            "run.step",
            json!({"cpu":"z80","mode":"run_to","address":0x94,"max_frames":1}),
        )
        .unwrap();
        assert_eq!(step["completed"], true);
        assert_ne!(control(&mut split, "status")["sample_reads"], 0);
        let traced = call(&mut direct, "run.step_frames", json!({})).unwrap();
        let reference = call(&mut plain, "run.step_frames", json!({})).unwrap();
        assert_eq!(traced["digests"], reference["digests"]);
        call(&mut split, "run.step_frames", json!({})).unwrap();

        let keys = key_ons(&mut direct);
        assert_eq!(keys, key_ons(&mut split));
        assert_eq!(keys.len(), 2);
        let mut total = 0;
        for (producer, (requested, observed)) in [2, 3].into_iter().zip(&keys) {
            assert_eq!(requested["spans"], json!([{"start":0x100,"end":0x2ff}]));
            let spans = observed["spans"].as_array().unwrap();
            assert_eq!(spans.len(), 1);
            assert_eq!(spans[0]["start"], 0x100);
            assert!(spans[0]["pcm"].is_null());
            let end = spans[0]["end"].as_u64().unwrap();
            assert!((0x102..0x2ff).contains(&end));
            let bytes = observed["bytes"].as_u64().unwrap();
            assert_eq!(bytes, end - 0xff);
            assert_eq!(observed["unbacked"], 0);
            assert_eq!(observed["omitted"], 0);
            let tick = |key: &str| observed[key].as_u64().unwrap();
            assert!(tick("first_tick") < tick("last_tick"));
            total += bytes;

            let page = cdl(&mut direct, &json!({"producer":producer}));
            let planes = page["snapshot"]["planes"].as_array().unwrap();
            let plane = planes.iter().find(|p| p["producer"] == producer).unwrap();
            assert_eq!(
                page["ranges"],
                json!([{"kind":"read","evidence":"observed","location":{
                    "producer":producer, "store":plane["store"], "generation":"1",
                    "start":"256", "end":(end + 1).to_string()}}])
            );
            assert_eq!(
                cdl(&mut split, &json!({"producer":producer}))["ranges"],
                page["ranges"]
            );
            let window = json!({"producer":producer,"store":plane["store"],
                "start":"257","end":"259"});
            let part = &cdl(&mut direct, &window)["ranges"];
            assert_eq!(part.as_array().unwrap().len(), 1);
            assert_eq!(part[0]["location"]["start"], "257");
            assert_eq!(part[0]["location"]["end"], "259");
        }
        let status = control(&mut direct, "status");
        assert_eq!(status["sample_reads"], total);
        assert_eq!(status["unattributed_reads"], 0);
        assert_eq!(status["lost_reads"], 0);
        for server in [&mut direct, &mut split] {
            assert_same_state(
                &saved_state(server, "logs"),
                &saved_state(&mut plain, "logs"),
            );
        }
    }
}

/// The V-ROM ends four bytes into both samples and serves both engines.
#[test]
fn a_shared_rom_names_both_engines_and_ends_where_its_bytes_do() {
    let mut server = logs_server("shared-fetch");
    record_fetches(&mut server);
    call(&mut server, "run.step_frames", json!({})).unwrap();
    let keys = key_ons(&mut server);
    assert_eq!(keys.len(), 2);
    let mut stores = Vec::new();
    for (producer, (requested, observed)) in [2, 3].into_iter().zip(&keys) {
        assert_eq!(requested["spans"], json!([{"start":0x100,"end":0x2ff}]));
        assert_eq!(
            observed["spans"],
            json!([{"start":0x100,"end":0x103,"pcm":null}])
        );
        let unbacked = observed["unbacked"].as_u64().unwrap();
        assert_ne!(unbacked, 0);
        assert_eq!(observed["bytes"], unbacked + 4);

        let page = cdl(&mut server, &json!({"producer":producer}));
        let ranges = page["ranges"].as_array().unwrap();
        assert_eq!(ranges.len(), 1);
        assert_eq!(ranges[0]["location"]["producer"], producer);
        assert_eq!(ranges[0]["location"]["start"], "256");
        assert_eq!(ranges[0]["location"]["end"], "260");
        let export = json!({"version":2,"filter":{"producer":producer}});
        let export = call(&mut server, "cdl.export", export).unwrap();
        assert_eq!(export["ranges"], page["ranges"]);
        stores.push(ranges[0]["location"]["store"].clone());
    }
    assert_eq!(stores[0], stores[1]);
    // The external file marks the four bytes once and reports both readers.
    let mesen = json!({"version":2,"format":"mesen","filter":{"store":stores[0]}});
    let report = call(&mut server, "cdl.export", mesen).unwrap();
    assert_eq!(report["totals"]["data_bytes"], "4");
    let shared = json!({"detail":"shared_producers","unit":"byte","count":"4"});
    assert!(report["losses"].as_array().unwrap().contains(&shared));
}

#[test]
fn stopped_coverage_is_frozen_and_a_new_capture_starts_empty() {
    let filter = json!({"producer":2});
    let mut server = logs_server("aes-fetch");
    record_fetches(&mut server);
    call(&mut server, "run.step_frames", json!({})).unwrap();
    call(&mut server, "cdl.stop", json!({})).unwrap();
    control(&mut server, "stop");
    let frozen = cdl(&mut server, &filter);
    let keys = key_ons(&mut server);
    assert_eq!(frozen["ranges"].as_array().unwrap().len(), 1);
    call(&mut server, "run.step_frames", json!({})).unwrap();
    assert_eq!(cdl(&mut server, &filter), frozen);
    assert_eq!(key_ons(&mut server), keys);

    record_fetches(&mut server);
    call(&mut server, "run.step_frames", json!({})).unwrap();
    assert_eq!(cdl(&mut server, &filter)["ranges"], json!([]));
    assert_eq!(control(&mut server, "status")["sample_reads"], 0);
    assert_eq!(control(&mut server, "clear")["available"], false);

    let mut claimed = logs_server("claimed");
    for (tool, args) in [
        ("cdl.start", json!({})),
        ("cdl.get", json!({"version":2,"filter":filter})),
        (TOOL, json!({"action":"start"})),
        (TOOL, json!({"action":"adpcm"})),
    ] {
        assert!(call(&mut claimed, tool, args).is_err());
    }
}

#[test]
fn cd_fetches_keep_an_installation_older_than_the_cdl_and_its_segment() {
    let mut server = logs_server("cd-fetch");
    control(&mut server, "start");
    let transfers = |server: &mut Server, action: &str| {
        call(server, "provenance.control", json!({"action":action})).unwrap();
    };
    transfers(&mut server, "enable");
    // Stop just after the PCM upload, before releasing the Z80.
    let step = call(
        &mut server,
        "run.step",
        json!({"cpu":"m68k","mode":"run_to","address":0xc0_0120,"max_frames":1}),
    )
    .unwrap();
    assert_eq!(step["completed"], true);
    transfers(&mut server, "clear");
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({})).unwrap();

    let history = call(&mut server, "ngcd.overlays", json!({"store":6})).unwrap();
    let images = super::overlays_at(&history, 0x8_0000);
    assert_eq!(images.len(), 2);
    assert_ne!(images[0]["segment"], images[1]["segment"]);
    let keys = key_ons(&mut server);
    assert_eq!(keys.len(), 2);
    for ((requested, observed), image) in keys.iter().zip(&images) {
        let pcm = &observed["spans"][0]["pcm"];
        assert_eq!(pcm, &requested["pcm_start"]);
        assert_eq!(pcm["generation"], image["generation"]);
        assert_eq!(pcm["segment"], image["segment"]);
    }
    let filter = json!({"producer":4});
    let before = cdl(&mut server, &filter);
    let ranges = before["ranges"].as_array().unwrap();
    assert_eq!(ranges.len(), 2);
    for (range, image) in ranges.iter().zip(&images) {
        assert_eq!(range["location"]["generation"], image["generation"]);
    }

    // Only the transfer ring restarts here. The coverage goes on.
    transfers(&mut server, "clear");
    assert_eq!(cdl(&mut server, &filter)["ranges"], before["ranges"]);
    // A new CDL starts empty, and the sound log keeps what it joined.
    call(&mut server, "cdl.clear", json!({})).unwrap();
    assert_eq!(cdl(&mut server, &filter)["ranges"], json!([]));
    assert_eq!(key_ons(&mut server), keys);
}

#[test]
fn cd_fetches_name_the_installation_they_read() {
    let mut server = logs_server("cd-fetch");
    let mut plain = logs_server("cd-fetch");
    record_fetches(&mut server);
    let traced = call(&mut server, "run.step_frames", json!({})).unwrap();
    let reference = call(&mut plain, "run.step_frames", json!({})).unwrap();
    assert_eq!(traced["digests"], reference["digests"]);

    let history = call(&mut server, "ngcd.overlays", json!({"store":6})).unwrap();
    let images = super::overlays_at(&history, 0x8_0000);
    assert_eq!(images.len(), 2);
    let keys = key_ons(&mut server);
    assert_eq!(keys.len(), 2);
    let mut last = 0;
    for ((requested, observed), image) in keys.iter().zip(&images) {
        assert_eq!(
            requested["spans"],
            json!([{"start":0x8_0000,"end":0x8_00ff}])
        );
        let spans = observed["spans"].as_array().unwrap();
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0]["start"], 0x8_0000);
        assert_eq!(spans[0]["end"], 0x8_0000);
        assert_eq!(spans[0]["pcm"], requested["pcm_start"]);
        assert_eq!(spans[0]["pcm"]["generation"], image["generation"]);
        assert_eq!(spans[0]["pcm"]["segment"], image["segment"]);
        // Nothing installed the next bytes during the capture.
        assert_eq!(spans[1]["start"], 0x8_0001);
        assert!(spans[1]["pcm"].is_null());
        let end = spans[1]["end"].as_u64().unwrap();
        assert!(end < 0x8_00ff);
        last = last.max(end);
    }

    let page = cdl(&mut server, &json!({"producer":4}));
    let ranges = page["ranges"].as_array().unwrap();
    assert_eq!(ranges.len(), 2);
    for (range, image) in ranges.iter().zip(&images) {
        assert_eq!(range["kind"], "read");
        assert_eq!(range["location"]["store"], 6);
        assert_eq!(range["location"]["start"], "524288");
        assert_eq!(range["location"]["end"], "524289");
        assert_eq!(range["location"]["generation"], image["generation"]);
    }
    let export = json!({"version":2,"filter":{"producer":4}});
    let export = call(&mut server, "cdl.export", export).unwrap();
    assert_eq!(export["ranges"], page["ranges"]);
    let losses = page["snapshot"]["losses"].as_array().unwrap();
    let count = (last - 0x8_0000).to_string();
    assert!(losses.contains(&json!({"reason":"unavailable","unit":"byte","count":count})));
    assert_same_state(
        &saved_state(&mut server, "logs"),
        &saved_state(&mut plain, "logs"),
    );
}
