// SPDX-License-Identifier: MPL-2.0
use super::{call, machine::TestMachine};
use crate::{LoadRequest, Machine, Opener, Result, Server};
use serde_json::json;
use std::cell::RefCell;

#[path = "../../../top-session/tests/support/mars_cartridge.rs"]
mod fixture;
#[path = "../../../top-session/tests/support/mars_stops.rs"]
mod stops;

#[path = "../../../top-session/tests/support/mars_dma.rs"]
mod dma_fixture;

struct Cartridge;

impl Opener for Cartridge {
    fn open(&mut self, request: &LoadRequest) -> Result<Box<dyn Machine>> {
        let core = if request.path == std::path::Path::new("held") {
            // Loop at the reset entry. The video fixture's mode changes can
            // stop strict video before the Z80 step reaches its frame limit.
            let mut cart = fixture::cartridge();
            cart[0x200..0x202].copy_from_slice(&0x60fe_u16.to_be_bytes());
            stops::serial(&cart, fixture::firmware())
        } else if request.path == std::path::Path::new("dma") {
            stops::serial(
                &dma_fixture::cartridge(),
                dma_fixture::receiver(true, 0x2600_0100, 0x2400_0100, 0x5601),
            )
        } else {
            stops::serial(&stops::cartridge(), stops::firmware())
        };
        Ok(Box::new(TestMachine {
            system: "32X",
            core: RefCell::new(core),
            audio: Vec::new(),
            cut_of: |session| session.cut(),
            digests_of: |session| session.digests(),
        }))
    }
}

fn open(path: &str) -> Server {
    let mut server = Server::new(Box::new(Cartridge));
    call(
        &mut server,
        "session.load_rom",
        json!({"path":path, "system":"32x"}),
    )
    .unwrap();
    server
}

#[test]
fn cartridge_breakpoints_and_steps_select_each_real_cpu() {
    for (name, id, pc) in [
        ("main", "m68k", 0xff_0000),
        ("z80", "z80", 2),
        ("sh2_master", "sh2-master", 10),
        ("sh2_slave", "sh2-slave", 10),
    ] {
        let mut server = open("running");
        let point = call(
            &mut server,
            "breakpoint.create",
            json!({"cpu":name, "address":pc}),
        )
        .unwrap();
        let run = call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
        let hit = &run["breakpoint_hit"];
        assert_eq!(hit["handle"], point["handle"], "{run}");
        assert_eq!(hit["cpu"], id);
        assert_eq!(hit["pc"], pc);
        call(
            &mut server,
            "breakpoint.delete",
            json!({"handle":point["handle"]}),
        )
        .unwrap();
        let step = call(&mut server, "run.step", json!({"cpu":id, "max_frames":1})).unwrap();
        assert_eq!(step["cpu"], id);
        assert_eq!(step["completed"], true, "{step}");
        assert_eq!(step["steps"], 1);
    }
}

#[test]
fn cartridge_md_watches_and_bounded_z80_step_in_reset() {
    let mut server = open("held");
    let step = call(
        &mut server,
        "run.step",
        json!({"cpu":"z80", "max_frames":1}),
    )
    .unwrap();
    assert_eq!(step["completed"], false);
    assert!(step["breakpoint_hit"].is_null(), "{step}");
    assert_eq!(step["frames"], 1, "{step}");

    let mut server = open("running");
    for (cpu, address, value) in [("m68k", 0xff_0100, 0x5a67), ("z80", 0x1001, 0x5a)] {
        let watch = call(
            &mut server,
            "watchpoint.create",
            json!({"cpu":cpu, "access":"write", "address":address, "value":value}),
        )
        .unwrap();
        let run = call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
        let hit = &run["breakpoint_hit"];
        assert_eq!(hit["handle"], watch["handle"], "{run}");
        assert_eq!(hit["cpu"], cpu);
        assert_eq!(hit["address"], address);
        assert_eq!(hit["value"], value);
    }
}

#[test]
fn cartridge_cdl_v2_freezes_the_four_cpu_cut_before_disable() {
    let mut server = open("running");
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let cdl = call(&mut server, "cdl.get", json!({"version":2})).unwrap();
    let graph = call(&mut server, "disasm.export", json!({"version":2})).unwrap();
    assert_eq!(cdl["snapshot"]["producers"].as_array().unwrap().len(), 4);
    assert!(!graph["regions"].as_array().unwrap().is_empty());
    call(&mut server, "cdl.stop", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    assert_eq!(
        call(&mut server, "cdl.export", json!({"version":2})).unwrap(),
        cdl
    );
    assert_eq!(
        call(&mut server, "disasm.export", json!({"version":2})).unwrap(),
        graph
    );
}

#[test]
fn mars_writer_and_drain_pages_share_the_retained_cut() {
    let mut server = open("dma");
    let tool = "md.mars_provenance";
    let control = "provenance.control";
    assert!(call(&mut server, tool, json!({})).is_err());
    call(&mut server, control, json!({"action":"enable"})).unwrap();
    assert_eq!(
        call(&mut server, tool, json!({})).unwrap()["records"],
        json!([])
    );
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let first = call(&mut server, tool, json!({"limit":4})).unwrap();
    let args = json!({"cursor":first["page"]["next"]});
    let next = call(&mut server, tool, args.clone()).unwrap();
    assert_eq!(next, call(&mut server, tool, args.clone()).unwrap());
    assert_eq!(first["records"][0]["destination"]["store"], 18);
    let read = &next["records"][0];
    assert_eq!(read["producer"], 6);
    assert_eq!(read["context"]["channel"], 0);
    assert_eq!(read["dmac"]["source_mode"], "fixed");
    assert_eq!(read["dmac"]["request"], "dreq");
    assert_eq!(next["records"][4]["dmac"]["request"], "auto");
    let drains = call(&mut server, tool, json!({"stream":"drains"})).unwrap();
    assert_eq!(drains["records"][0]["at"], read["sampled_at"]);
    assert_eq!(drains["records"][0]["word"], 0x1101);
    let chain = call(
        &mut server,
        "provenance.chain",
        json!({"store":11,"start":"256","end":"258"}),
    )
    .unwrap();
    assert_eq!(chain["cut"], next["cut"]);
    assert_eq!(chain["hops"][1]["record"]["seq"], read["seq"]);
    for bad in [
        json!({"stream":"raw"}),
        json!({"limit":129}),
        json!({"cursor":"abc"}),
    ] {
        assert!(call(&mut server, tool, bad).is_err());
    }
    call(&mut server, control, json!({"action":"clear"})).unwrap();
    assert!(call(&mut server, tool, args).is_err());
}

#[test]
fn shared_sdram_has_separate_master_and_slave_names() {
    let mut server = open("running");
    let cpus = [("sh2-master", "Produce"), ("sh2-slave", "Consume")];
    for (cpu, name) in cpus {
        let args = json!({"cpu":cpu,"address":0x0600_0000});
        let window = call(&mut server, "symbols.scope", args).unwrap();
        let load = json!({"cpu":cpu,"scope":window["scope"],"format":"map",
            "input":format!("06000000 {name}")});
        call(&mut server, "symbols.load", load).unwrap();
    }
    for (cpu, name) in cpus {
        let args = json!({"cpu":cpu,"address":0x0600_0000,"md_annotations":true});
        let shared = call(&mut server, "symbols.scope", args).unwrap();
        assert_eq!(shared["annotations"][0]["name"], name);
        let list =
            json!({"cpu":cpu,"scope":shared["scope"],"address":format!("sym:{name}"),"count":1});
        let result = call(&mut server, "cpu.disassemble", list).unwrap();
        assert_eq!(result["instructions"][0]["label"], name);
        let args = json!({"cpu":cpu,"address":0x2600_0000,"md_annotations":true});
        let alias = call(&mut server, "symbols.scope", args).unwrap();
        assert_eq!(shared["scope"]["store"], alias["scope"]["store"]);
        assert_eq!(alias["annotations"], json!([]));
        let args = json!({"cpu":cpu,"address":0x2000_4012,"md_annotations":true});
        let port = call(&mut server, "symbols.scope", args).unwrap();
        assert_eq!(port["annotations"][0]["name"], "MARS_DREQ_FIFO");
    }
}
