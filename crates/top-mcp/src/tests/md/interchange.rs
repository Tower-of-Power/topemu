// SPDX-License-Identifier: MPL-2.0
use super::{Scratch, call, fs, json, open};

// Independent reader of the pinned, single-source BizHawk GEN layout.
fn gen_blocks(mut input: &[u8]) -> Vec<(&str, &[u8])> {
    fn number(input: &mut &[u8]) -> usize {
        let (bytes, tail) = input.split_at(4);
        *input = tail;
        usize::try_from(i32::from_le_bytes(bytes.try_into().unwrap())).unwrap()
    }
    fn text<'a>(input: &mut &'a [u8]) -> &'a str {
        let (s, tail) = input[1..].split_at(usize::from(input[0]));
        *input = tail;
        std::str::from_utf8(s).unwrap()
    }
    assert_eq!(text(&mut input), "BIZHAWK-CDL-2");
    assert_eq!(text(&mut input), "GEN            ");
    let mut blocks = Vec::new();
    for _ in 0..number(&mut input) {
        let name = text(&mut input);
        let len = number(&mut input);
        let (flags, rest) = input.split_at(len);
        assert!(flags.iter().all(|b| b & 0x82 == 0));
        blocks.push((name, flags));
        input = rest;
    }
    assert!(input.is_empty());
    blocks
}

#[test]
fn bizhawk_gen_preserves_live_and_stopped_edge_snapshots() {
    let mut server = open("gen");
    call(&mut server, "disasm.start", json!({"edges":true})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let v2 = json!({"version":2});
    let graph = call(&mut server, "disasm.export", v2.clone()).unwrap();
    let page = call(&mut server, "cdl.get", v2.clone()).unwrap();
    let args = json!({"version":2,"format":"bizhawk","filter":{"store":4}});
    let live = call(&mut server, "cdl.export", args.clone()).unwrap();
    assert_eq!(live["totals"]["code_bytes"], "4");
    assert_ne!(live["snapshot"]["id"], page["snapshot"]["id"]);
    assert_eq!(
        call(&mut server, "disasm.export", v2.clone()).unwrap(),
        graph
    );
    call(&mut server, "cdl.stop", json!({})).unwrap();
    assert_eq!(call(&mut server, "cdl.export", args).unwrap(), live);
    assert_eq!(call(&mut server, "cdl.get", v2.clone()).unwrap(), page);
    assert_eq!(call(&mut server, "disasm.export", v2).unwrap(), graph);
}

#[test]
fn bizhawk_gen_reports_cartridge_history_lost_during_a_live_ram_edit() {
    let mut server = open("gen");
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let cart =
        json!({"version":2,"format":"bizhawk","filter":{"store":2,"start":"512","end":"520"}});
    let ram = json!({"version":2,"format":"bizhawk","filter":{"store":4}});
    let before = call(&mut server, "cdl.export", cart.clone()).unwrap();
    assert_eq!(before["totals"]["code_bytes"], "8");
    let loss = json!({"reason":"cartridge_discontinuity","unit":"event","count":"1"});
    let reported = |report: &serde_json::Value| {
        report["snapshot"]["losses"]
            .as_array()
            .unwrap()
            .contains(&loss)
    };
    assert!(!reported(&before));
    let edit = call(
        &mut server,
        "memory.write",
        json!({"memory":"Z80 RAM","address":0,"bytes":[0]}),
    )
    .unwrap();
    assert_eq!(edit["verified"], true);
    let after = call(&mut server, "cdl.export", cart).unwrap();
    assert_eq!(after["totals"]["code_bytes"], "0");
    assert_eq!(after["snapshot"]["complete"], false);
    assert!(reported(&after));
    let retained = call(&mut server, "cdl.export", ram.clone()).unwrap();
    assert_eq!(retained["totals"]["code_bytes"], "4");
    assert_eq!(retained["snapshot"], after["snapshot"]);
    call(&mut server, "cdl.clear", json!({})).unwrap();
    let cleared = call(&mut server, "cdl.export", ram).unwrap();
    assert_eq!(cleared["totals"]["code_bytes"], "0");
    assert!(!reported(&cleared));
}

#[test]
fn bizhawk_gen_and_json_survive_a_ram_edit_after_stop() {
    let mut server = open("gen");
    call(&mut server, "disasm.start", json!({"edges":true})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let json = json!({"version":2});
    let bizhawk = json!({"version":2,"format":"bizhawk"});
    let page = call(&mut server, "cdl.export", json.clone()).unwrap();
    let report = call(&mut server, "cdl.export", bizhawk.clone()).unwrap();
    let edit = call(
        &mut server,
        "memory.write",
        json!({"memory":"Z80 RAM","address":0,"bytes":[0]}),
    )
    .unwrap();
    assert_eq!(edit["verified"], true);
    assert_eq!(call(&mut server, "cdl.export", json).unwrap(), page);
    assert_eq!(call(&mut server, "cdl.export", bizhawk).unwrap(), report);
}

#[test]
fn bizhawk_gen_separates_upload_from_execution_and_preserves_wire_offsets() {
    let mut server = open("gen");
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let dir = Scratch::new("gen");
    let path = dir.0.join("log.cdl");
    let args = json!({"version":2,"format":"bizhawk","path":path});
    let live = call(&mut server, "cdl.export", args.clone()).unwrap();
    let bytes = fs::read(&path).unwrap();
    let blocks = gen_blocks(&bytes);
    assert_eq!(
        blocks
            .iter()
            .map(|(name, data)| (*name, data.len()))
            .collect::<Vec<_>>(),
        [
            ("MD CART", 1024),
            ("68K RAM", 65536),
            ("Z80 RAM", 8192),
            ("SRAM", 8192)
        ]
    );
    assert_eq!(&blocks[0].1[0x200..0x208], &[1; 8]);
    assert_eq!(&blocks[1].1[65534..], &[4, 4]);
    assert_eq!(&blocks[2].1[..4], &[8, 16, 16, 8]);
    assert_eq!(blocks[2].1[8191], 32);
    assert_eq!(&blocks[3].1[..4], &[0, 0, 4, 0]);
    assert_eq!(live["schema"], "topemu.cdl-bizhawk/1");
    assert_eq!(live["layout"][3]["stride"], 2);
    assert!(
        live["losses"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["detail"] == "write")
    );
    assert!(
        live["snapshot"]["losses"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["reason"] == "dma_unavailable")
    );
    call(&mut server, "cdl.stop", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    assert_eq!(call(&mut server, "cdl.export", args.clone()).unwrap(), live);
    assert_eq!(fs::read(&path).unwrap(), bytes);
    let mut filtered = args.clone();
    filtered["cpu"] = json!("z80");
    filtered["filter"] = json!({"store":4,"start":"1","end":"3"});
    call(&mut server, "cdl.export", filtered).unwrap();
    let selected = fs::read(&path).unwrap();
    let filtered = gen_blocks(&selected);
    assert_eq!(&filtered[2].1[..4], &[0, 16, 16, 0]);
    assert_eq!(
        filtered
            .iter()
            .flat_map(|(_, b)| b.iter())
            .filter(|&&b| b != 0)
            .count(),
        2
    );
    for extra in [
        json!({"limit":1}),
        json!({"cursor":{}}),
        json!({"version":1}),
        json!({"filter":{"store":4,"start":"0","end":"8193"}}),
        json!({"filter":{"store":4,"generation":"0"}}),
    ] {
        let mut bad = args.clone();
        bad.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        assert!(call(&mut server, "cdl.export", bad).is_err());
    }
    assert_eq!(fs::read(&path).unwrap(), selected);
    call(&mut server, "cdl.clear", json!({})).unwrap();
    assert!(call(&mut server, "cdl.export", args).is_err());
}

#[test]
fn bizhawk_gen_dma_uses_only_retained_physical_source_lanes_since_start() {
    let mut server = open("dma");
    call(
        &mut server,
        "provenance.control",
        json!({"action":"enable","capacity":8}),
    )
    .unwrap();
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let dir = Scratch::new("gen-dma");
    let path = dir.0.join("dma.cdl");
    let args = json!({"version":2,"format":"bizhawk","path":path,"filter":{"producer":3}});
    call(&mut server, "cdl.export", args.clone()).unwrap();
    let bytes = fs::read(&path).unwrap();
    let blocks = gen_blocks(&bytes);
    assert_eq!(blocks.len(), 3);
    assert_eq!(&blocks[0].1[0x3ff..], &[0, 64, 64, 64, 64, 64, 64, 64, 64]);
    call(&mut server, "cdl.clear", json!({})).unwrap();
    call(&mut server, "cdl.stop", json!({})).unwrap();
    call(&mut server, "cdl.export", args).unwrap();
    assert!(
        gen_blocks(&fs::read(path).unwrap())[0]
            .1
            .iter()
            .all(|&b| b == 0)
    );
}

#[test]
fn md_mlb_bus_addresses_require_a_verified_cpu_window() {
    let mut server = open("dma");
    let query = json!({"cpu":"m68k","address":0xff_8000});
    let window = call(&mut server, "symbols.scope", query).unwrap();
    let mut export =
        json!({"cpu":"m68k","scope":window["scope"],"format":"mlb","space":"MdMemory"});
    let mut load = export.clone();
    let text = "MdMemory:FF8000:Buffer\n";
    load["input"] = text.into();
    call(&mut server, "symbols.load", load.clone()).unwrap();
    assert_eq!(
        call(&mut server, "symbols.export", export.clone()).unwrap()["text"],
        text
    );
    export["space"] = "MdWorkRam".into();
    assert_eq!(
        call(&mut server, "symbols.export", export.clone()).unwrap()["text"],
        "MdWorkRam:8000:Buffer\n"
    );
    export["space"] = "MdPrgRom".into();
    assert!(call(&mut server, "symbols.export", export).is_err());
    load["scope"]["physical_start"] = 0.into();
    assert!(call(&mut server, "symbols.load", load).is_err());
    let physical = json!({"scope":{"store":3},"format":"mlb","space":"MdMemory"});
    assert!(call(&mut server, "symbols.export", physical).is_err());
}

#[test]
fn md_mlb_store_only_rejects_generation_selectors_before_replacing_labels() {
    let mut server = open("dma");
    let export = json!({"scope":{"store":3},"format":"mlb","space":"MdWorkRam"});
    let mut load = export.clone();
    let text = "MdWorkRam:0000:Original\n";
    load["input"] = text.into();
    call(&mut server, "symbols.load", load).unwrap();
    for selectors in [
        json!({"segment":"1"}),
        json!({"generation":"2"}),
        json!({"segment":"1","generation":"2"}),
    ] {
        let mut bad = export.clone();
        bad.as_object_mut()
            .unwrap()
            .extend(selectors.as_object().unwrap().clone());
        assert!(call(&mut server, "symbols.export", bad.clone()).is_err());
        bad["input"] = "MdWorkRam:0000:Replacement".into();
        assert!(call(&mut server, "symbols.load", bad).is_err());
    }
    assert_eq!(
        call(&mut server, "symbols.export", export).unwrap()["text"],
        text
    );
}

#[test]
fn md_mlb_scoped_svp_labels_require_the_matching_program_window() {
    let mut server = open("svp-irom");
    for (address, store, space) in [(0, 20, "SvpIram"), (0xfc00, 21, "SvpIrom")] {
        let query = json!({"cpu":"ssp1601","address":address});
        let window = call(&mut server, "symbols.scope", query).unwrap();
        assert_eq!(window["scope"]["store"], store);
        let mut export =
            json!({"cpu":"ssp1601","scope":window["scope"],"format":"mlb","space":space});
        let mut load = export.clone();
        let text = format!("{space}:0002:SecondWord\n");
        load["input"] = json!(text);
        call(&mut server, "symbols.load", load).unwrap();
        assert_eq!(
            call(&mut server, "symbols.export", export.clone()).unwrap()["text"],
            text
        );
        export["space"] = json!("MdPrgRom");
        assert!(call(&mut server, "symbols.export", export).is_err());
    }
}

#[test]
fn md_mlb_physical_round_trip_is_bounded_and_transactional() {
    let mut server = open("svp-irom");
    let mut export = json!({"format":"mlb","space":"SvpIrom","scope":{"store":21}});
    let mut load = export.clone();
    load["input"] = json!("MdPrgRom:0000:Header\nSvpIrom:07FE-07FF:Last:note\n");
    let info = call(&mut server, "symbols.load", load.clone()).unwrap();
    assert_eq!(info["loaded"], 1);
    assert_eq!(info["skipped"], 1);
    let saved = call(&mut server, "symbols.export", export.clone()).unwrap();
    assert_eq!(saved["text"], "SvpIrom:07FE-07FF:Last:note\n");
    for bad in [
        "SvpIrom:07FF-0800:Over",
        "SvpIrom:0:Good\nUnknown:0:Bad",
        "SvpIram:0:Other",
    ] {
        load["input"] = json!(bad);
        assert!(call(&mut server, "symbols.load", load.clone()).is_err());
    }
    assert_eq!(
        call(&mut server, "symbols.export", export.clone()).unwrap(),
        saved
    );
    assert!(call(&mut open("svp"), "symbols.export", export.clone()).is_err());
    assert!(call(&mut open("svp-locked"), "symbols.export", export.clone()).is_err());
    export["space"] = json!("MdPrgRom");
    assert!(call(&mut server, "symbols.export", export.clone()).is_err());
    export["scope"] = json!({"store":2});
    assert_eq!(
        call(&mut server, "symbols.export", export.clone()).unwrap()["rows"],
        0
    );
    export["cpu"] = json!("m68k");
    assert!(call(&mut server, "symbols.export", export).is_err());
}
