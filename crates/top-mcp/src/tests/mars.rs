// SPDX-License-Identifier: MPL-2.0
use super::{call, machine::TestMachine};
use crate::{LoadRequest, Machine, Opener, Result, Server};
use serde_json::json;
use std::cell::RefCell;

#[path = "../../../top-session/tests/support/mars_cartridge.rs"]
mod fixture;
#[path = "../../../top-session/tests/support/mars_stops.rs"]
mod stops;

struct Cartridge;

impl Opener for Cartridge {
    fn open(&mut self, request: &LoadRequest) -> Result<Box<dyn Machine>> {
        let core = if request.path == std::path::Path::new("held") {
            // Loop at the reset entry. The video fixture's mode changes can
            // stop strict video before the Z80 step reaches its frame limit.
            let mut cart = fixture::cartridge();
            cart[0x200..0x202].copy_from_slice(&0x60fe_u16.to_be_bytes());
            stops::serial(&cart, fixture::firmware())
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
