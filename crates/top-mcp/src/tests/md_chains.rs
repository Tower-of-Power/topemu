// SPDX-License-Identifier: MPL-2.0
//! `md.transfer_chains` over the synthetic 32X cartridges and Mega CD disc.

use serde_json::{Value, json};

use super::{call, mars, md_cdc};
use crate::Server;

const TOOL: &str = "md.transfer_chains";

fn rows(page: &Value) -> &[Value] {
    page["records"].as_array().unwrap()
}

/// One recorded field of the cartridge `path`.
fn captured(path: &str) -> Server {
    let mut server = mars::open(path);
    let missing = call(&mut server, TOOL, json!({})).unwrap_err();
    assert!(missing.contains("action=start"), "{missing}");
    let started = call(&mut server, TOOL, json!({"action":"start"})).unwrap();
    assert_eq!(started["schema"], "topemu.md.transfer-chains/1");
    assert_eq!(started["running"], true);
    assert_eq!(started["records"], json!([]));
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    server
}

fn span(store: &str, start: u32, end: u32) -> Value {
    json!({"store":store, "start":start, "end":end, "layout":"linear"})
}

#[test]
fn cartridge_bytes_list_every_hop_and_split_with_the_range() {
    let mut server = captured("copy");
    let page = call(&mut server, TOOL, json!({"store":"frame1"})).unwrap();
    assert_eq!(page["counters"]["dropped"], "0");
    assert_eq!(page["counters"]["gaps"], "0");
    let [chain] = rows(&page) else {
        panic!("{page}");
    };
    assert_eq!(chain["bytes"], 8);
    assert_eq!(chain["destination"], span("frame1", 0x100, 0x108));
    let hops = chain["hops"].as_array().unwrap();
    let wanted = [
        ("sh2_dma", "slave_sh2", json!(1), "sdram"),
        ("sh2_dma", "slave_sh2", json!(0), "dreq_fifo"),
        ("cpu_copy", "main_68k", Value::Null, "work_ram"),
        ("cpu_copy", "main_68k", Value::Null, "program"),
    ];
    assert_eq!(hops.len(), wanted.len(), "{page}");
    for (hop, (kind, cpu, channel, source)) in hops.iter().zip(wanted) {
        assert_eq!(hop["kind"], kind);
        assert_eq!(hop["cpu"], cpu);
        assert_eq!(hop["channel"], channel);
        assert_eq!(hop["source"]["store"], source);
        assert_eq!(hop["length"], 8);
    }
    let fifo = json!({"store":"dreq_fifo", "start":0, "end":null, "layout":"ring"});
    assert_eq!(hops[1]["source"], fifo);
    assert_eq!(chain["end"]["kind"], "origin");
    assert_eq!(chain["end"]["span"], span("program", 0x100, 0x108));

    let part = json!({"store":"frame1", "start":0x102, "end":0x105});
    let part = call(&mut server, TOOL, part).unwrap();
    let [clipped] = rows(&part) else {
        panic!("{part}");
    };
    assert_eq!(clipped["destination"], span("frame1", 0x102, 0x105));
    assert_eq!(clipped["hops"][0]["offset"], 2);
    assert_eq!(clipped["end"]["span"], span("program", 0x102, 0x105));

    let shallow = json!({"store":"frame1", "depth":1});
    let shallow = call(&mut server, TOOL, shallow).unwrap();
    assert_eq!(rows(&shallow)[0]["hops"].as_array().unwrap().len(), 1);
    assert_eq!(rows(&shallow)[0]["end"], json!({"kind":"depth"}));

    let long = call(&mut server, TOOL, json!({"min_hops":4})).unwrap();
    assert_eq!(rows(&long), rows(&page));
    let short = json!({"store":"frame1", "max_hops":3});
    let short = call(&mut server, TOOL, short).unwrap();
    assert_eq!(rows(&short).len(), 0);
}

#[test]
fn pages_continue_within_one_history_and_a_stop_freezes_it() {
    let mut server = captured("dma");
    let mut args = json!({"store":"frame1"});
    let all = call(&mut server, TOOL, args.clone()).unwrap();
    let pcs: Vec<_> = rows(&all).iter().map(|row| &row["end"]["pc"]).collect();
    assert_eq!(pcs, [0xff_002e, 0xff_0036, 0xff_003e, 0xff_0046], "{all}");
    for row in rows(&all) {
        assert_eq!(row["bytes"], 2);
        assert_eq!(row["hops"].as_array().unwrap().len(), 2);
        assert_eq!(row["end"]["kind"], "cpu_write");
        assert_eq!(row["end"]["cpu"], "main_68k");
    }

    args["limit"] = json!(3);
    let first = call(&mut server, TOOL, args.clone()).unwrap();
    assert_eq!(first["page"]["returned"], 3);
    args["cursor"] = first["page"]["next"].clone();
    let last = call(&mut server, TOOL, args.clone()).unwrap();
    assert!(last["page"]["next"].is_null(), "{last}");
    assert_eq!([rows(&first), rows(&last)].concat(), rows(&all));

    for action in ["start", "stop"] {
        let mut both = args.clone();
        both["action"] = json!(action);
        let refused = call(&mut server, TOOL, both).unwrap_err();
        assert!(refused.contains("Omit cursor"), "{refused}");
    }
    assert_eq!(call(&mut server, TOOL, args.clone()).unwrap(), last);

    let stop = json!({"action":"stop", "store":"frame1"});
    let frozen = call(&mut server, TOOL, stop).unwrap();
    assert_eq!(frozen["running"], false);
    assert_eq!(rows(&frozen), rows(&all));
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let view = json!({"store":"frame1"});
    assert_eq!(call(&mut server, TOOL, view).unwrap(), frozen);
    let resumed = call(&mut server, TOOL, args.clone()).unwrap();
    assert_eq!(rows(&resumed), rows(&last));

    let fresh = call(&mut server, TOOL, json!({"action":"start"})).unwrap();
    assert_ne!(fresh["segment"], frozen["segment"]);
    let stale = call(&mut server, TOOL, args).unwrap_err();
    assert!(stale.contains("Stale"), "{stale}");
}

#[test]
fn a_cursor_only_continues_the_page_it_came_from() {
    let mut server = captured("dma");
    let args = json!({"store":"frame1", "limit":3});
    let first = call(&mut server, TOOL, args.clone()).unwrap();
    let cursor = first["page"]["next"].as_str().unwrap().to_owned();
    let (history, offset) = cursor.rsplit_once(':').unwrap();
    let inside = offset.parse::<u32>().unwrap() + 1;

    let mut filtered = args.clone();
    filtered["min_hops"] = json!(3);
    filtered["cursor"] = json!(cursor);
    let mut elsewhere = args.clone();
    elsewhere["store"] = json!("sdram");
    elsewhere["cursor"] = json!(cursor);
    let mut unrelated = args.clone();
    unrelated["cursor"] = json!(format!("{history}:{inside}"));
    for bad in [filtered, elsewhere, unrelated] {
        let refused = call(&mut server, TOOL, bad.clone()).unwrap_err();
        assert!(refused.contains("Stale"), "{bad}: {refused}");
    }

    let mut same = args;
    same["cursor"] = json!(cursor);
    let last = call(&mut server, TOOL, same).unwrap();
    assert_eq!(rows(&last).len(), 1);
}

#[test]
fn impossible_requests_are_refused() {
    let mut server = captured("dma");
    let before = call(&mut server, TOOL, json!({})).unwrap();
    for bad in [
        json!({"action":"clear"}),
        json!({"store":"disc"}),
        json!({"store":"program"}),
        json!({"action":"start", "store":"vram", "start":0}),
        json!({"action":"stop", "start":0, "end":4}),
        json!({"store":"cram", "start":0, "end":0x81}),
        json!({"store":"cram", "start":4, "end":4}),
        json!({"store":"vram", "start":0, "end":0x1_0001}),
        json!({"store":"vsram", "start":0, "end":0x51}),
        json!({"min_hops":3, "max_hops":2}),
        json!({"max_hops":65}),
        json!({"depth":0}),
        json!({"depth":65}),
        json!({"limit":0}),
        json!({"limit":257}),
        json!({"lba":16}),
    ] {
        assert!(call(&mut server, TOOL, bad.clone()).is_err(), "{bad}");
        let after = call(&mut server, TOOL, json!({})).unwrap();
        assert_eq!(after, before, "{bad}");
    }
    for bad in [
        "1:2:frame1",
        "1:2:program:0",
        "1:2:frame1:0:0",
        "1:02:frame1:0",
    ] {
        let refused = call(&mut server, TOOL, json!({"cursor":bad})).unwrap_err();
        assert!(refused.contains("Invalid chain cursor"), "{refused}");
    }
}

#[test]
fn disc_bytes_chain_through_word_ram_to_vram() {
    let mut server = md_cdc::open("disc", "megacd");
    call(&mut server, TOOL, json!({"action":"start"})).unwrap();
    let query = json!({"store":"vram", "min_hops":2});
    let page = (0..md_cdc::FIELDS).find_map(|_| {
        call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
        let page = call(&mut server, TOOL, query.clone()).unwrap();
        let done = rows(&page).first().is_some_and(|row| row["bytes"] == 16);
        done.then_some(page)
    });
    let page = page.expect("the disc bytes in VRAM");
    let [chain] = rows(&page) else {
        panic!("{page}");
    };
    let video = json!({"store":"vram", "start":0x103, "end":null, "layout":"swapped"});
    assert_eq!(chain["destination"], video);
    let hops = chain["hops"].as_array().unwrap();
    assert_eq!(hops.len(), 2, "{page}");
    assert_eq!(hops[0]["kind"], "vdp_dma");
    assert_eq!(hops[1]["kind"], "cdc_dma");
    let bank = json!({"store":"word_ram", "start":0x402, "end":0x420, "layout":"interleaved"});
    assert_eq!(hops[0]["source"], bank);
    assert_eq!(hops[1]["destination"], bank);
    let end = &chain["end"];
    assert_eq!(end["kind"], "disc");
    assert_eq!((&end["lba"], &end["offset"]), (&json!(22), &json!(32)));
    assert_eq!((&end["disc"], &end["user_data"]), (&json!(0), &json!(16)));
    assert_eq!(end["end"], 48);
}

#[test]
fn integrity_mode_refuses_the_tool() {
    let mut server = mars::open("integrity");
    for action in ["view", "start", "stop"] {
        let request = json!({"action":action});
        assert!(call(&mut server, TOOL, request).is_err(), "{action}");
    }
}
