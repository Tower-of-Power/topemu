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

#[test]
fn bizhawk_gen_does_not_confuse_sh2_master_with_vdp_dma() {
    let mut server = open("running");
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let args = json!({"version":2, "format":"bizhawk"});
    let report = call(&mut server, "cdl.export", args.clone()).unwrap();
    assert_eq!(report["subtype"], "GEN");
    assert!(
        report["losses"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["detail"] == "unsupported_store")
    );
    let mut filtered = args;
    filtered["filter"] = json!({"store":9});
    assert!(call(&mut server, "cdl.export", filtered.clone()).is_err());
    filtered["filter"] = json!({"producer":3});
    let master = call(&mut server, "cdl.export", filtered).unwrap();
    assert_eq!(master["totals"]["code_bytes"], "0");
    assert_eq!(master["totals"]["data_bytes"], "0");
    let store = json!({"format":"mlb","space":"MarsSdram","scope":{"store":9}});
    let mut load = store.clone();
    load["input"] = json!("MarsSdram:3FFFF:Last");
    call(&mut server, "symbols.load", load).unwrap();
    assert_eq!(
        call(&mut server, "symbols.export", store).unwrap()["text"],
        "MarsSdram:3FFFF:Last\n"
    );
}

struct DiscBoot;

impl Opener for DiscBoot {
    fn open(&mut self, request: &LoadRequest) -> Result<Box<dyn Machine>> {
        use std::num::NonZeroU64;
        use top_core::{CD_BIOS_LEN, CdBios, CdBiosStatus, CdModel, CdRegion, S32xCdFirmware};
        use top_session::{MdSettings, X32CD_PROFILE_KEY};

        let cd = CdBios::new(
            vec![0; CD_BIOS_LEN].into(),
            CdRegion::Usa,
            CdModel::Model1,
            CdBiosStatus::Candidate,
        )
        .unwrap();
        let mut settings = MdSettings::default();
        if request.system.as_deref() == Some("mcd") {
            let session = settings.load_no_disc(cd, true, NonZeroU64::MIN).unwrap();
            return Ok(Box::new(TestMachine {
                system: "Mega CD",
                core: RefCell::new(session),
                audio: Vec::new(),
                cut_of: |s| s.cut(),
                digests_of: |_| None,
            }));
        }
        settings.add_x32cd_options();
        settings.select(X32CD_PROFILE_KEY, "exact").unwrap();
        let session = settings
            .load_x32cd_disc(
                S32xCdFirmware {
                    cd,
                    adapter: fixture::firmware(),
                },
                Vec::new(),
                None,
                NonZeroU64::MIN,
            )
            .unwrap();
        Ok(Box::new(TestMachine {
            system: "32X CD",
            core: RefCell::new(session),
            audio: Vec::new(),
            cut_of: |s| s.cut(),
            digests_of: |_| None,
        }))
    }
}

#[test]
fn md_mlb_disc_boot_checks_the_installed_board_and_physical_word_ram() {
    for system in ["mcd", "32xcd"] {
        let mut server = Server::new(Box::new(DiscBoot));
        call(
            &mut server,
            "session.load_rom",
            json!({"path":"disc","system":system}),
        )
        .unwrap();
        for (store, space, last) in [
            (5, "MdVram", "FFFF"),
            (6, "MdCram", "007F"),
            (7, "MdVsram", "004F"),
            (18, "McdBios", "1FFFF"),
            (19, "McdPrgRam", "7FFFF"),
            (20, "McdWordRam", "3FFFF"),
            (21, "McdPcmRam", "FFFF"),
            (22, "McdBackupRam", "1FFF"),
        ] {
            let export = json!({"format":"mlb","space":space,"scope":{"store":store}});
            let mut load = export.clone();
            let text = format!("{space}:{last}:End\n");
            load["input"] = json!(text);
            call(&mut server, "symbols.load", load).unwrap();
            assert_eq!(
                call(&mut server, "symbols.export", export).unwrap()["text"],
                text
            );
        }
        for (store, space) in [
            (9, "MarsSdram"),
            (11, "MarsFramebuffer1"),
            (17, "MarsSlaveDataArray"),
        ] {
            let export = json!({"format":"mlb","space":space,"scope":{"store":store}});
            assert_eq!(
                call(&mut server, "symbols.export", export).is_ok(),
                system == "32xcd"
            );
        }
        assert!(
            call(
                &mut server,
                "symbols.export",
                json!({"format":"mlb","space":"MdPrgRom",
            "scope":{"store":2}})
            )
            .is_err()
        );
    }
}
