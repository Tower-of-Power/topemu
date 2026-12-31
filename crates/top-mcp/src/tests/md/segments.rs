// SPDX-License-Identifier: MPL-2.0
//! `md.segments` on every board of the family, all from synthetic programs.

use std::{collections::BTreeSet, fs};

use serde_json::{Value, json};

use super::{assert_state_unchanged, open};
use crate::{
    Server, idc,
    tests::{call, controllers, mars, native::Scratch},
};

const TOOL: &str = "md.segments";

fn number(value: &Value) -> u64 {
    value.as_u64().unwrap()
}

/// Read both forms of one map twice and check what holds for all of them.
fn segments(server: &mut Server, cpu: &str) -> Value {
    let args = json!({"cpu":cpu});
    let map = call(server, TOOL, args.clone()).unwrap();
    assert_eq!(map, call(server, TOOL, args).unwrap());
    assert_eq!(map["schema"], "topemu.md.ghidra/1");
    let blocks = map["blocks"].as_array().unwrap();
    let mut names = BTreeSet::new();
    let mut defaults = Vec::new();
    for row in blocks {
        let name = row["name"].as_str().unwrap();
        assert!(names.insert(name), "{name}");
        let legal = |c: u8| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_';
        assert!(name.bytes().all(legal), "{name}");
        assert!(row.get("bytes").is_none());
        if row["overlay"] == false {
            let base = number(&row["base"]);
            defaults.push((base, base + number(&row["length"])));
        }
    }
    defaults.sort_unstable();
    assert!(!defaults.is_empty());
    assert!(defaults.windows(2).all(|pair| pair[0].1 <= pair[1].0));
    for kind in ["names", "code", "data"] {
        for mark in map["marks"][kind].as_array().unwrap() {
            let row = &blocks[usize::try_from(number(&mark[0])).unwrap()];
            let at = number(&mark[1]).checked_sub(number(&row["base"])).unwrap();
            let count = if kind == "data" { number(&mark[2]) } else { 1 };
            assert!(at + count <= number(&row["length"]), "{kind} {mark}");
        }
    }

    let script = script(server, cpu);
    let bare = idc::tests::code(&script);
    assert_eq!(bare.matches("if (!topemu_make(0x").count(), blocks.len());
    assert_eq!(bare.matches("static main()").count(), 1);
    let code = map["marks"]["code"].as_array().unwrap().len();
    assert_eq!(bare.matches("  topemu_code(0x").count(), code);
    map
}

fn script(server: &mut Server, cpu: &str) -> String {
    let args = json!({"cpu":cpu, "format":"idc"});
    let reply = call(server, TOOL, args.clone()).unwrap();
    assert_eq!(reply, call(server, TOOL, args).unwrap());
    assert_eq!(reply["schema"], "topemu.md.idc/1");
    reply["script"].as_str().unwrap().to_owned()
}

fn find<'a>(map: &'a Value, name: &str) -> &'a Value {
    let blocks = map["blocks"].as_array().unwrap();
    blocks
        .iter()
        .find(|row| row["name"] == name)
        .unwrap_or_else(|| {
            let names: Vec<_> = blocks.iter().map(|row| &row["name"]).collect();
            panic!("no {name} in {names:?}")
        })
}

/// Base, physical offset, length and access of one block.
fn assert_block(map: &Value, name: &str, extent: [u64; 3], access: &str) {
    let row = find(map, name);
    let found = ["base", "offset", "length"].map(|key| number(&row[key]));
    assert_eq!(found, extent, "{name}");
    assert_eq!(row["access"], access, "{name}");
}

/// Addresses of one kind of mark in one block.
fn marked(map: &Value, kind: &str, name: &str) -> Vec<u64> {
    let blocks = map["blocks"].as_array().unwrap();
    let marks = map["marks"][kind].as_array().unwrap().iter();
    marks
        .filter(|mark| blocks[usize::try_from(number(&mark[0])).unwrap()]["name"] == name)
        .map(|mark| number(&mark[1]))
        .collect()
}

fn capture(server: &mut Server) {
    call(server, "cdl.start", json!({})).unwrap();
    call(server, "run.step_frames", json!({"frames":1})).unwrap();
    call(server, "cdl.stop", json!({})).unwrap();
}

fn import(server: &mut Server, cpu: &str, address: u32, input: &str) {
    let args = json!({"cpu":cpu, "address":address});
    let found = call(server, "symbols.scope", args).unwrap();
    let load = json!({"cpu":cpu, "scope":found["scope"], "format":"map", "input":input});
    call(server, "symbols.load", load).unwrap();
}

#[test]
fn cartridge_banks_are_overlays_and_keep_their_own_code() {
    let mut server = open("banks");
    let idle = segments(&mut server, "m68k");
    assert_eq!(idle["board"], "md");
    assert_eq!(idle["language"], "68000:BE:32:default");
    assert!(idle["evidence"].is_null());
    assert_block(
        &idle,
        "ROM_080000_B02",
        [0x8_0000, 0x10_0000, 0x8_0000],
        "r-x",
    );
    assert_eq!(find(&idle, "ROM_080000_B02")["bank"], "2");
    assert_block(&idle, "ROM_380000_B00", [0x38_0000, 0, 0x8_0000], "r-x");
    assert_block(&idle, "WORK_RAM_FF0000", [0xff_0000, 0, 0x1_0000], "rwx");

    capture(&mut server);
    let map = segments(&mut server, "m68k");
    // Bank 3 is live in window 1. Bank 2 ran there before it.
    assert_block(&map, "ROM_080000", [0x8_0000, 0x18_0000, 0x8_0000], "r-x");
    assert_eq!(marked(&map, "code", "ROM_080000"), [0x8_0000, 0x8_0002]);
    assert_eq!(marked(&map, "code", "ROM_080000_B02"), [0x8_0000, 0x8_0002]);
    assert!(marked(&map, "code", "ROM_080000_B03").is_empty());
    assert_eq!(map["evidence"]["unplaced_bytes"], "0");
    assert!(find(&map, "ROM_080000").get("generation").is_some());

    let sound = segments(&mut server, "z80");
    assert_eq!(sound["language"], "z80:LE:16:default");
    assert_block(&sound, "SOUND_RAM_0000", [0, 0, 0x2000], "rwx");
    assert_block(&sound, "ROM_8000_B3F", [0x8000, 0x1f_8000, 0x8000], "r-x");
}

#[test]
fn mirrored_code_moves_to_one_address_and_replaced_code_is_left_out() {
    let mut server = open("mirrors");
    capture(&mut server);
    let map = segments(&mut server, "m68k");
    assert_eq!(marked(&map, "code", "WORK_RAM_FF0000"), [0xff_0200]);
    assert_eq!(map["evidence"]["unplaced_bytes"], "0");

    let mut server = open("overlays");
    capture(&mut server);
    let map = segments(&mut server, "m68k");
    assert_eq!(
        marked(&map, "code", "WORK_RAM_FF0000"),
        [0xff_0200, 0xff_0202]
    );
    assert_ne!(map["evidence"]["superseded_bytes"], "0");
}

#[test]
fn imported_names_reach_the_script_only_as_text() {
    let mut server = open("overlays");
    let input = "100 Start\n102 Evil.part\n104 .evil\n106 $evil\n108 a$b\n";
    import(&mut server, "m68k", 0x100, input);
    let map = segments(&mut server, "m68k");
    let names = map["marks"]["names"].as_array().unwrap();
    assert_eq!(names.len(), 5);
    assert_eq!(names[2][2], ".evil");
    let text = script(&mut server, "m68k");
    assert!(!idc::tests::code(&text).to_lowercase().contains("evil"));
    // IDA has no place for a leading `$` or a dot in a name.
    assert_eq!(text.matches("  topemu_name(0x").count(), 2);
    assert_eq!(text.matches("  topemu_note(0x").count(), 3);
    for line in [
        r#", "Start");"#,
        r#", "a$b");"#,
        r#", "TopEmu name: Evil.part");"#,
        r#", "TopEmu name: .evil");"#,
    ] {
        assert!(text.contains(line), "{line}");
    }
    // The importers refuse the rest. The writer has its own tests for it.
    let found = json!({"cpu":"m68k", "address":0x100});
    let scope = call(&mut server, "symbols.scope", found).unwrap()["scope"].clone();
    for bad in [
        "100 x\");evil();//",
        "100 evil\\",
        "100 */evil();/*",
        "100 évil",
    ] {
        let load = json!({"cpu":"m68k", "scope":scope, "format":"map", "input":bad});
        let _ = call(&mut server, "symbols.load", load);
        let text = script(&mut server, "m68k");
        assert!(!idc::tests::code(&text).to_lowercase().contains("evil"));
    }
    // The other CPU sees the same ROM but not these names.
    let sound = segments(&mut server, "z80");
    assert_eq!(sound["marks"]["names"], json!([]));
}

#[test]
fn files_admission_and_guest_state() {
    let mut server = open("overlays");
    let scratch = Scratch::new("md-segments");
    let path = scratch.0.join("map");
    for bad in [
        json!({"cpu":"m68k", "format":"py", "path":path}),
        json!({"cpu":"none", "path":path}),
    ] {
        assert!(call(&mut server, TOOL, bad).is_err());
    }
    for (name, args) in [
        ("integrity", json!({"cpu":"m68k", "path":path})),
        ("svp", json!({"cpu":"ssp1601", "path":path})),
    ] {
        assert!(call(&mut open(name), TOOL, args).is_err(), "{name}");
    }
    assert!(!path.exists());

    capture(&mut server);
    let before = server.session().unwrap().machine.save_state().unwrap();
    let map = segments(&mut server, "m68k");
    let text = script(&mut server, "m68k");
    for (format, document) in [("json", map.to_string()), ("idc", text)] {
        let args = json!({"cpu":"m68k", "format":format, "path":path});
        let written = call(&mut server, TOOL, args).unwrap();
        assert_eq!(written["bytes"], document.len());
        assert_eq!(fs::read_to_string(&path).unwrap(), document);
    }
    let after = server.session().unwrap().machine.save_state().unwrap();
    assert_state_unchanged(&before, &after);
}

#[test]
fn mega_cd_maps_both_68000s_and_each_word_ram_view() {
    let mut plain = controllers::edge_server();
    capture(&mut plain);
    for (mut server, board) in [(plain, "mcd"), (mars::open_joint("edges"), "32xcd")] {
        let map = segments(&mut server, "m68k");
        assert_eq!(map["board"], board);
        // The level 4 vector is a latch of the gate array, not BIOS.
        assert_block(&map, "BIOS_000000", [0, 0, 0x72], "r-x");
        assert_block(&map, "BIOS_000074", [0x74, 0x74, 0x1_ff8c], "r-x");
        assert_block(
            &map,
            "PRG_RAM_020000_B03",
            [0x2_0000, 0x6_0000, 0x2_0000],
            "rwx",
        );
        assert_block(&map, "WORD_RAM_200000_2M", [0x20_0000, 0, 0x4_0000], "rwx");
        assert_block(&map, "SOUND_RAM_A00000_BUS", [0xa0_0000, 0, 0x2000], "rw-");
        for (name, base, offset) in [
            ("WORD_RAM_200000_1M0", 0x20_0000, 0),
            ("WORD_RAM_200000_1M1", 0x20_0000, 2),
            ("WORD_RAM_220000_CELL0", 0x22_0000, 0),
            ("WORD_RAM_220000_CELL1", 0x22_0000, 2),
        ] {
            assert_block(&map, name, [base, offset, 0x2_0000], "rwx");
            assert_eq!(find(&map, name)["linear"], false);
        }
        let sub = segments(&mut server, "mcd-m68k");
        assert_block(&sub, "PRG_RAM_000000", [0, 0, 0x8_0000], "rwx");
        assert_block(&sub, "WORD_RAM_080000_2M", [0x8_0000, 0, 0x4_0000], "rwx");
        for name in ["WORD_RAM_080000_DOT1", "WORD_RAM_0C0000_1M1"] {
            assert_eq!(find(&sub, name)["linear"], false);
        }
        if board == "mcd" {
            // Each CPU ran the same Word RAM routine at its own address.
            let has = |map: &Value, at: u64| {
                let code = map["marks"]["code"].as_array().unwrap();
                code.iter().any(|mark| mark[1] == at)
            };
            assert!(has(&map, 0x22_0100) && !has(&map, 0xa_0100));
            assert!(has(&sub, 0xa_0100) && !has(&sub, 0x22_0100));
            assert_eq!(map["evidence"]["unplaced_bytes"], "0");
        }
    }
}

#[test]
fn both_sh2s_get_their_own_boot_rom_and_the_shared_windows() {
    let mut cartridge = mars::open("sdram");
    call(&mut cartridge, "cdl.start", json!({})).unwrap();
    let step = json!({"cpu":"m68k", "count":300});
    call(&mut cartridge, "run.step", step).unwrap();
    call(&mut cartridge, "cdl.stop", json!({})).unwrap();
    for (mut server, joint) in [(cartridge, false), (mars::open_joint("sdram"), true)] {
        let mut boots = Vec::new();
        for (cpu, own) in [("sh2-master", 0x100), ("sh2-slave", 0x200)] {
            let map = segments(&mut server, cpu);
            assert_eq!(map["board"], if joint { "32xcd" } else { "32x" });
            assert_eq!(map["language"], "SuperH:BE:32:SH-2");
            boots.push(find(&map, "BOOT_00000000")["store"].clone());
            assert_eq!(find(&map, "BOOT_00000000")["access"], "r-x");
            for base in [0x0600_0000_u64, 0x2600_0000] {
                let name = format!("SDRAM_{base:08X}");
                assert_block(&map, &name, [base, 0, 0x4_0000], "rwx");
            }
            for page in 0..2 {
                let name = format!("FRAME_04000000_P{page}");
                assert_block(&map, &name, [0x0400_0000, 0, 0x2_0000], "rw-");
            }
            if !joint {
                assert!(!marked(&map, "code", "BOOT_00000000").is_empty());
                let through = marked(&map, "code", "SDRAM_26000000");
                assert!(through.contains(&(0x2600_0000 + own)), "{through:x?}");
                let cached = marked(&map, "code", "SDRAM_06000000");
                assert!(cached.contains(&(0x0600_0010 + own)), "{cached:x?}");
            }
        }
        assert_ne!(boots[0], boots[1]);
        let main = segments(&mut server, "m68k");
        assert_block(&main, "FRAME_840000_P1", [0x84_0000, 0, 0x2_0000], "rw-");
        segments(&mut server, "z80");
    }
}
