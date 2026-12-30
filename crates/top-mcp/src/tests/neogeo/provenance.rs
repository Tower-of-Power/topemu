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

pub(super) fn driver() -> Vec<u8> {
    let mut code = vec![0; 0x1_0000];
    code[..7].copy_from_slice(&[0x31, 0xfe, 0xff, 0xd3, 8, 0x18, 0xfe]); // SP, enable, spin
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
        .edit_memory(top_host_api::AddressSpace(8), 0, &driver()[..0x7e])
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
        json!({"action":"events","limit":0}),
    ] {
        assert!(call(&mut server, TOOL, args).is_err());
    }
    assert_eq!(control(&mut server, "events"), before);
    call(&mut server, "state.load", json!({})).unwrap();
    assert_eq!(control(&mut server, "status")["available"], false);
    let mut claimed = logs_server("claimed");
    let mut other = super::super::open();
    for action in ["start", "events", "writes", "status", "clear", "stop"] {
        for target in [&mut claimed, &mut other] {
            assert!(call(target, TOOL, json!({"action":action})).is_err());
        }
    }
}
