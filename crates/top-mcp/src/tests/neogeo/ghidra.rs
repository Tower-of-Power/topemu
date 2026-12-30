// SPDX-License-Identifier: MPL-2.0
//! Synthetic MCP recipes and symbol handoff between independent sessions.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::{
    NeoBoard, Server, assert_same_state, call, instruction, load_names, logs_server, open_cart,
    overlays_at, saved_state, synthetic_cartridge_session,
};

const TOOL: &str = "neogeo.ghidra";

fn recipe(server: &mut Server, cpu: &str) -> Value {
    let args = json!({"cpu":cpu});
    let map = call(server, TOOL, args.clone()).unwrap();
    assert_eq!(map, call(server, TOOL, args).unwrap());
    assert_eq!(map["schema"], "topemu.neogeo.ghidra/1");
    assert!(map.to_string().len() <= 256 * 1024);
    let blocks = map["blocks"].as_array().unwrap();
    assert!(blocks.len() <= 512);
    let mut names = BTreeSet::new();
    for row in blocks {
        let name = row["name"].as_str().unwrap();
        assert!(names.insert(name));
        assert!(
            name.bytes()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_')
        );
        assert!(row.get("bytes").is_none());
    }
    map
}

fn block<'a>(map: &'a Value, name: &str) -> &'a Value {
    map["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == name)
        .unwrap()
}

fn extent(row: &Value, base: u64, length: u64, offset: u64) {
    assert_eq!(row["base"], base);
    assert_eq!(row["length"], length);
    assert_eq!(row["offset"], offset);
}

#[test]
fn cartridge_maps_preserve_each_selector_and_cpu_geometry() {
    for board in [NeoBoard::Aes, NeoBoard::Mvs] {
        let mut server = open_cart(synthetic_cartridge_session(board, "symbols"));
        let before = saved_state(&mut server, "cart");
        let main = recipe(&mut server, "m68k");
        assert_eq!(main["language"], "68000:BE:32:default");
        extent(block(&main, "P_FIXED"), 0, 0x10_0000, 0);
        extent(block(&main, "BIOS"), 0xc0_0000, 0x2_0000, 0);
        extent(block(&main, "WORK_RAM"), 0x10_0000, 0x1_0000, 0);
        for bank in 0..2 {
            let row = block(&main, &format!("P_200000_B{bank:02X}"));
            extent(row, 0x20_0000, 0x10_0000, (bank + 1) * 0x10_0000);
            assert_eq!(row["bank"], bank.to_string());
            assert_eq!(row["overlay"], true);
        }
        let sound = recipe(&mut server, "z80");
        assert_eq!(sound["language"], "z80:LE:16:default");
        extent(block(&sound, "M1_FIXED_0000"), 0, 0x8000, 0);
        extent(block(&sound, "Z80_RAM"), 0xf800, 0x800, 0);
        if board == NeoBoard::Mvs {
            extent(block(&sound, "SM1"), 0, 0x8000, 0);
        }
        for (base, width) in [
            (0x8000, 0x4000),
            (0xc000, 0x2000),
            (0xe000, 0x1000),
            (0xf000, 0x800),
        ] {
            for bank in 0..0x4_0000 / width {
                let row = block(&sound, &format!("M1_{base:04X}_B{bank:02X}"));
                extent(row, base, width, bank * width);
                assert_eq!(row["bank"], bank.to_string());
                assert_eq!(row["overlay"], true);
                assert_eq!(row["store"], 257);
            }
        }
        assert_same_state(&before, &saved_state(&mut server, "cart"));
    }
}

fn captured() -> Server {
    let mut server = logs_server("ngcd-overlays");
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step", json!({"cpu":"m68k","count":80})).unwrap();
    server
}

#[test]
fn cd_recipes_keep_replaced_extents_and_bios_requests() {
    let mut server = captured();
    for (cpu, store, pc) in [("m68k", 2, 0x400), ("z80", 8, 0)] {
        let map = recipe(&mut server, cpu);
        if store == 2 {
            extent(block(&map, "PROGRAM_RAM"), 0, 0x20_0000, 0);
            extent(block(&map, "BIOS"), 0xc0_0000, 0x8_0000, 0);
        } else {
            extent(block(&map, "Z80_RAM"), 0, 0x1_0000, 0);
        }
        let history = call(
            &mut server,
            "ngcd.overlays",
            json!({"store":store,"limit":64}),
        )
        .unwrap();
        let images = overlays_at(&history, pc);
        assert_eq!(images.len(), 2);
        for image in images {
            let segment = image["segment"].as_str().unwrap();
            let generation = image["generation"].as_str().unwrap();
            let row = block(&map, &format!("CD_{store}_S{segment}_G{generation}"));
            let end = image["end"].as_str().unwrap().parse::<u64>().unwrap();
            extent(row, pc.into(), end - u64::from(pc), pc.into());
            assert_eq!(row["overlay"], true);
            assert_eq!(row["writer"], image["origin"]["kind"]);
            assert_eq!(row["generation"], generation);
        }
    }
    let mut loader = logs_server("ngcd-load");
    call(&mut loader, "cdl.start", json!({})).unwrap();
    call(&mut loader, "run.step", json!({"cpu":"m68k","count":12})).unwrap();
    call(&mut loader, "cdl.stop", json!({})).unwrap();
    let map = recipe(&mut loader, "m68k");
    let uploads: Vec<_> = map["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|b| b["store"] == 5 && b["offset"] == 4)
        .collect();
    assert_eq!(uploads.len(), 2);
    assert_eq!(uploads[0]["request_label"], "ICON.SPR");
    assert!(uploads[1].get("request_label").is_none());
}

fn handoff(source: &mut Server, target: &mut Server, select: &Value, text: &str) -> Value {
    let mut load = select.clone();
    load["format"] = "map".into();
    load["input"] = text.into();
    load["origin"] = "test \"driver\" \\ λ".into();
    call(source, "symbols.load", load).unwrap();
    let export = call(source, "symbols.export", select.clone()).unwrap();
    let document: Value = serde_json::from_str(export["document"].as_str().unwrap()).unwrap();
    assert!(super::super::symbols::conforms(&document));
    let mut reload = select.clone();
    reload["format"] = "json".into();
    reload["input"] = export["document"].clone();
    call(target, "symbols.load", reload).unwrap();
    assert_eq!(
        call(target, "symbols.export", select.clone()).unwrap(),
        export
    );
    let mut list = select.clone();
    list["address"] = "sym:Entry".into();
    list["count"] = 1.into();
    let before = call(source, "cpu.disassemble", list.clone()).unwrap();
    assert_eq!(before["instructions"][0]["label"], "Entry");
    assert_eq!(before, call(target, "cpu.disassemble", list).unwrap());
    document
}

#[test]
fn fresh_cartridge_sessions_resolve_json_in_rom_and_ram() {
    let open = || open_cart(synthetic_cartridge_session(NeoBoard::Aes, "symbols"));
    let (mut source, mut target) = (open(), open());
    let before = saved_state(&mut target, "cart");
    for (cpu, scope, text, bank) in [
        (
            "m68k",
            "P:100000",
            "0:200002 Later\nP:100000 Entry\n0:200000 Alias",
            "0",
        ),
        ("z80", "2:8000", "M1:8000 Entry", "2"),
        ("z80", "M1:C000", "6:C000 Entry", "6"),
        ("z80", "E:E000", "M1:E000 Entry", "14"),
        ("z80", "1E:F000", "M1:F000 Entry", "30"),
    ] {
        let doc = handoff(
            &mut source,
            &mut target,
            &json!({"cpu":cpu,"scope":scope}),
            text,
        );
        assert_eq!(doc["mapping"]["bank"], bank);
        assert_eq!(doc["symbols"][0]["name"], "Entry");
        if cpu == "m68k" {
            assert_eq!(doc["symbols"][1]["name"], "Alias");
            assert_eq!(doc["symbols"][2]["name"], "Later");
        }
    }
    assert_same_state(&before, &saved_state(&mut target, "cart"));
    let mut first = logs_server("mvs-stores");
    let mut second = logs_server("mvs-stores");
    let map = recipe(&mut first, "m68k");
    extent(block(&map, "CART_RAM"), 0x20_0000, 0x2000, 0);
    extent(block(&map, "PVC_RAM"), 0x2f_e000, 0x2000, 0);
    for (cpu, scope, store) in [
        ("m68k", "BIOS:100", 1),
        ("m68k", "WORK:20", 2),
        ("z80", "SM1:0", 3),
        ("z80", "Z80RAM:0", 4),
        ("m68k", "CART:20", 258),
        ("m68k", "PVC:20", 259),
    ] {
        let doc = handoff(
            &mut first,
            &mut second,
            &json!({"cpu":cpu,"scope":scope}),
            &format!("{scope} Entry"),
        );
        assert_eq!(doc["mapping"]["store"], store);
        assert!(doc["mapping"].get("bank").is_none());
    }
}

#[test]
fn fresh_cd_session_requires_the_same_retained_generation() {
    let (mut source, mut target) = (captured(), captured());
    for (cpu, store, pc, scope) in [("m68k", 2, 0x400, "PRG:400"), ("z80", 8, 0, "Z80RAM:0")] {
        let history = call(
            &mut source,
            "ngcd.overlays",
            json!({"store":store,"limit":64}),
        )
        .unwrap();
        let images = overlays_at(&history, pc);
        assert_eq!(images.len(), 2);
        for (index, image) in images.iter().enumerate() {
            let select = json!({"cpu":cpu,"scope":scope,"segment":image["segment"],"generation":image["generation"]});
            let doc = handoff(&mut source, &mut target, &select, &format!("{scope} Entry"));
            assert_eq!(doc["mapping"]["ordinal"], image["generation"]);
            assert_eq!(doc["mapping"]["store"], store);
            assert_eq!(doc["mapping"]["physical_start"], pc.to_string());
            let mut wrong = select;
            wrong["format"] = "json".into();
            wrong["input"] = doc.to_string().into();
            wrong["generation"] = images[1 - index]["generation"].clone();
            assert!(call(&mut target, "symbols.load", wrong).is_err());
        }
    }
}

#[test]
fn mirrored_selector_and_invalid_json_cannot_replace_the_active_name() {
    let mut server = open_cart(synthetic_cartridge_session(NeoBoard::Aes, "mirror"));
    let map = recipe(&mut server, "z80");
    for name in ["M1_8000_B02", "M1_8000_B06"] {
        extent(block(&map, name), 0x8000, 0x4000, 0x8000);
    }
    load_names(&mut server, "z80", "2:8000", "2:8000 Old");
    let old = call(
        &mut server,
        "symbols.export",
        json!({"cpu":"z80","scope":"2:8000"}),
    )
    .unwrap();
    call(&mut server, "run.step", json!({"cpu":"m68k","count":40})).unwrap();
    load_names(&mut server, "z80", "6:8000", "6:8000 Active");
    let text = old["document"].as_str().unwrap();
    for bad in [
        text.to_owned(),
        text.replace(", \"bank\": \"2\"", ""),
        text.replace("\"2\"}", "\"6\"}")
            .replace("Old", "Bad\\nName"),
    ] {
        let args = json!({"cpu":"z80","scope":"M1:8000","format":"json","input":bad});
        assert!(call(&mut server, "symbols.load", args).is_err());
        assert_eq!(instruction(&mut server, "z80", "6:8000")["label"], "Active");
    }
}

#[test]
fn recipe_files_are_bounded_and_debugger_admission_precedes_writes() {
    let scratch = super::super::native::Scratch::new("neo-ghidra");
    let path = scratch.0.join("recipe.json");
    let mut claimed = logs_server("claimed");
    let args = json!({"cpu":"z80","path":path});
    assert!(call(&mut claimed, TOOL, args.clone()).is_err());
    assert!(!path.exists());
    assert!(
        call(
            &mut claimed,
            "symbols.export",
            json!({"cpu":"m68k","scope":"WORK:0"})
        )
        .is_err()
    );
    assert!(
        call(
            &mut claimed,
            "symbols.load",
            json!({
                "cpu":"m68k","scope":"WORK:0","format":"map","input":"WORK:0 Denied"
            })
        )
        .is_err()
    );
    let mut server = logs_server("neogeo");
    assert!(call(&mut server, TOOL, json!({"cpu":"other"})).is_err());
    let written = call(&mut server, TOOL, args).unwrap();
    let text = std::fs::read_to_string(path).unwrap();
    assert_eq!(text, recipe(&mut server, "z80").to_string());
    assert_eq!(written["bytes"], text.len());
}
