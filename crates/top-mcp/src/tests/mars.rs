// SPDX-License-Identifier: MPL-2.0
use super::{call, machine::TestMachine};
use crate::{LoadRequest, Machine, Opener, Result, Server};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::cell::RefCell;

#[path = "../../../top-session/tests/support/mars_cartridge.rs"]
mod fixture;
#[path = "../../../top-session/tests/support/mars_stops.rs"]
mod stops;

#[path = "../../../top-session/tests/support/mars_dma.rs"]
mod dma_fixture;

#[path = "../../../top-session/tests/support/x32cd_cdl.rs"]
mod tower;

#[path = "../../../top-probe/tests/sh2_elf/mod.rs"]
mod sh2_elf;
use sh2_elf::{Fixture, PATH, ROM, TEXT};

/// Five routines of eight bytes: `mov #n,r3`, `rts`, `nop` and padding.
#[rustfmt::skip]
const ROUTINES: [u16; 20] = [
    0xe303, 0x000b, 9, 0, // The Master
    0xe304, 0x000b, 9, 0, // The Slave
    0xe305, 0x000b, 9, 0, // Both
    0xe306, 0x000b, 9, 0, // The Master, through both views
    0xe307, 0x000b, 9, 0, // The Slave, through both views
];

fn big_endian(words: &[u16]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_be_bytes()).collect()
}

/// Boot code that builds two routines in SDRAM, at $100 for the Master and at
/// $200 for the Slave, and runs them through the cache-through view:
///
/// 1. `mov #1,r0`, `rts`, `nop`. The first word then becomes `mov #2,r0` and
///    the routine runs again.
/// 2. `nop`, `rts`, `nop` 16 bytes later, which also runs through the cached
///    view.
///
/// Each CPU then runs its entries of [`ROUTINES`] at `rom`, a cached address,
/// and SLEEP ends the program. The boot ROMs hold a copy at $80 for the board
/// without a cartridge.
fn sdram_firmware(rom: u32) -> top_session::S32xFirmware {
    #[rustfmt::skip]
    const CODE: [u16; 38] = [
        0xd112, 0xe00b, 0x8111, 0x8119, // MOV.L own,R1 / RTS at +2 and +18
        0xe009, 0x8112, 0x8118, 0x811a, // NOP at +4, +16 and +20
        0x921a, 0x2121, 0x410b, 9, // MOV.W first,R2 / MOV.W R2,@R1 / JSR @R1
        0x9217, 0x2121, 0x410b, 9, // The same with the second word
        0x7110, 0x410b, 9, // ADD #16,R1 / JSR @R1
        0xd10a, 0x410b, 9, // MOV.L cached,R1 / JSR @R1
        0xd109, 0x410b, 9, // MOV.L rom,R1 / JSR @R1
        0xd109, 0x410b, 9, // MOV.L shared,R1 / JSR @R1
        0xd108, 0x410b, 9, // MOV.L alias,R1 / JSR @R1
        0xd108, 0x410b, 9, // MOV.L through,R1 / JSR @R1
        0x001b, 9, // SLEEP
        0xe001, 0xe002, // The two words
    ];
    let mut bios = fixture::firmware();
    for (image, own, routine) in [
        (&mut bios.master[..], 0x100_u32, rom),
        (&mut bios.slave[..], 0x200, rom + 8),
    ] {
        // PC and SP of both kinds of reset.
        for vectors in image[..16].chunks_exact_mut(8) {
            vectors.copy_from_slice(&0x10_0603_ff00_u64.to_be_bytes());
        }
        image[0x10..0x5c].copy_from_slice(&big_endian(&CODE));
        let literals = [
            0x2600_0000 + own,
            0x0600_0010 + own,
            routine,
            rom + 16,
            routine + 24,
            0x2000_0000 + routine + 24,
        ];
        for (long, value) in image[0x5c..].chunks_exact_mut(4).zip(literals) {
            long.copy_from_slice(&value.to_be_bytes());
        }
        image[0x80..0xa8].copy_from_slice(&big_endian(&ROUTINES));
    }
    bios
}

/// The usual cartridge with [`ROUTINES`] after it, and their offset.
pub(super) fn sdram_cartridge() -> (Vec<u8>, u32) {
    let mut cart = stops::edge_cartridge();
    cart.resize(cart.len().next_multiple_of(16), 0);
    let routines = u32::try_from(cart.len()).unwrap();
    cart.extend(big_endian(&ROUTINES));
    (cart, routines)
}

struct Cartridge;

impl Opener for Cartridge {
    fn open(&mut self, request: &LoadRequest) -> Result<Box<dyn Machine>> {
        if request.system.as_deref() == Some("32xcd") {
            let mut settings = top_session::MdSettings::default();
            settings.add_x32cd_options();
            settings
                .select(top_session::X32CD_PROFILE_KEY, "exact")
                .unwrap();
            let mut firmware = tower::firmware();
            let sdram = request.path == std::path::Path::new("sdram");
            if sdram || request.path == std::path::Path::new("edges") {
                let mut bios = vec![0; top_core::CD_BIOS_LEN];
                bios[..8].copy_from_slice(&0xff_ff00_0000_0200_u64.to_be_bytes());
                for (pair, word) in bios[0x200..].chunks_exact_mut(2).zip(cd_edge_program(true)) {
                    pair.copy_from_slice(&word.to_be_bytes());
                }
                firmware.cd = top_core::CdBios::new(
                    bios.into(),
                    top_core::CdRegion::Usa,
                    top_core::CdModel::Model1,
                    top_core::CdBiosStatus::Candidate,
                )
                .unwrap();
                firmware.adapter = if sdram {
                    sdram_firmware(0x80)
                } else {
                    stops::edge_firmware()
                };
            } else if request.path == std::path::Path::new("vectors") {
                firmware.adapter = stops::vector_firmware(0x2000_0140);
            }
            let core = settings
                .load_x32cd_disc(firmware, Vec::new(), None, std::num::NonZeroU64::MIN)
                .unwrap();
            return Ok(Box::new(TestMachine {
                system: "32X CD",
                core: RefCell::new(core),
                audio: Vec::new(),
                cut_of: |session| session.cut(),
                digests_of: |session| session.digests(),
            }));
        }
        let mut core = if request.path == std::path::Path::new("held") {
            // Loop at the reset entry. The video fixture's mode changes can
            // stop strict video before the Z80 step reaches its frame limit.
            let mut cart = fixture::cartridge();
            cart[0x200..0x202].copy_from_slice(&0x60fe_u16.to_be_bytes());
            stops::serial(&cart, fixture::firmware())
        } else if request.path == std::path::Path::new("edges") {
            stops::serial(&stops::edge_cartridge(), stops::edge_firmware())
        } else if request.path == std::path::Path::new("vectors") {
            let (cart, vint) = stops::vector_cartridge();
            stops::serial(&cart, stops::vector_firmware(vint))
        } else if request.path == std::path::Path::new("sdram") {
            let (cart, routines) = sdram_cartridge();
            stops::serial(&cart, sdram_firmware(0x0200_0000 + routines))
        } else if request.path == std::path::Path::new("dma") {
            stops::serial(
                &dma_fixture::cartridge(),
                dma_fixture::receiver(true, 0x2600_0100, 0x2400_0100, 0x5601),
            )
        } else if request.path == std::path::Path::new("copy") {
            stops::serial(
                &dma_fixture::copying_cartridge(),
                dma_fixture::receiver(true, 0x2600_0100, 0x2400_0100, 0x5601),
            )
        } else {
            stops::serial(&stops::cartridge(), stops::firmware())
        };
        if request.path == std::path::Path::new("integrity") {
            core.set_integrity_mode(true)?;
        }
        Ok(Box::new(TestMachine {
            system: "32X",
            core: RefCell::new(core),
            audio: Vec::new(),
            cut_of: |session| session.cut(),
            digests_of: |session| session.digests(),
        }))
    }
}

pub(super) fn open(path: &str) -> Server {
    let mut server = Server::new(Box::new(Cartridge));
    call(
        &mut server,
        "session.load_rom",
        json!({"path":path, "system":"32x"}),
    )
    .unwrap();
    server
}

pub(super) fn open_joint(path: &str) -> Server {
    let mut server = Server::new(Box::new(Cartridge));
    call(
        &mut server,
        "session.load_rom",
        json!({"path":path, "system":"32xcd"}),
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
fn md_mlb_fifo_and_comm_use_physical_byte_offsets() {
    let mut server = open("dma");
    for (store, space) in [(18, "MarsDreqFifo"), (19, "MarsComm")] {
        let export = json!({"format":"mlb","space":space,"scope":{"store":store}});
        let mut load = export.clone();
        let text = format!("{space}:000F:End\n");
        load["input"] = json!(text);
        call(&mut server, "symbols.load", load.clone()).unwrap();
        load["input"] = json!(format!("{space}:0010:Over"));
        assert!(call(&mut server, "symbols.load", load).is_err());
        assert_eq!(
            call(&mut server, "symbols.export", export).unwrap()["text"],
            text
        );
    }
}

#[test]
fn bizhawk_gen_does_not_confuse_sh2_master_with_vdp_dma() {
    let mut server = open("dma");
    call(
        &mut server,
        "provenance.control",
        json!({"action":"enable"}),
    )
    .unwrap();
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let args = json!({"version":2, "format":"bizhawk"});
    let report = call(&mut server, "cdl.export", args.clone()).unwrap();
    assert_eq!(report["subtype"], "GEN");
    let drains = call(
        &mut server,
        "md.mars_provenance",
        json!({"stream":"drains"}),
    )
    .unwrap();
    assert!(!drains["records"].as_array().unwrap().is_empty());
    assert!(
        report["losses"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["detail"] == "dma_unavailable")
    );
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

fn mode1(bios: top_core::CdBios) -> top_session::NativeSession<top_core::MdCd> {
    use std::num::NonZeroU64;
    let mut cart = vec![0; 0x1000];
    cart[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    cart[0x200..0x202].copy_from_slice(&0x60fe_u16.to_be_bytes());
    let system = top_core::System::power_on_mode1(
        top_core::Mode1Config {
            board: top_core::Board::EARLY_NTSC,
            options: top_core::MdOptions::default(),
            bios,
            toc: top_core::CdToc::default().with_fingerprint([7; 32]),
            phase: 0,
            drive_phase: 0,
            strict: false,
            word: top_core::WordRamProfile::default(),
        },
        top_core::cartridge::Image::from_raw(cart.into_boxed_slice()),
        Box::default(),
        &[],
        None,
        NonZeroU64::MIN,
    )
    .unwrap();
    top_session::NativeSession::new_cd(system).unwrap()
}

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
            let session = if request.path == std::path::Path::new("mode1") {
                mode1(cd)
            } else {
                settings.load_no_disc(cd, true, NonZeroU64::MIN).unwrap()
            };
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
fn bizhawk_gen_mega_cd_requires_a_cartridge_and_excludes_the_sub_cpu() {
    for path in ["disc", "mode1"] {
        let mut server = Server::new(Box::new(DiscBoot));
        call(
            &mut server,
            "session.load_rom",
            json!({"path":path,"system":"mcd"}),
        )
        .unwrap();
        call(&mut server, "cdl.start", json!({})).unwrap();
        if path == "mode1" {
            call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
        }
        let args = json!({"version":2,"format":"bizhawk"});
        let live = call(&mut server, "cdl.export", args.clone());
        if path == "disc" {
            assert!(live.unwrap_err().contains("MD CART"));
            continue;
        }
        let live = live.unwrap();
        assert_eq!(live["layout"][0]["byte_len"], "4096");
        assert_eq!(live["layout"].as_array().unwrap().len(), 3);
        assert_eq!(live["totals"]["code_bytes"], "2");
        call(&mut server, "cdl.stop", json!({})).unwrap();
        assert_eq!(call(&mut server, "cdl.export", args.clone()).unwrap(), live);
        let mut filter = args;
        filter["filter"] = json!({"producer":3});
        let sub = call(&mut server, "cdl.export", filter.clone()).unwrap();
        assert_eq!(sub["totals"]["code_bytes"], "0");
        assert_eq!(sub["totals"]["data_bytes"], "0");
        for store in [9, 14] {
            filter["filter"] = json!({"store":store});
            assert!(call(&mut server, "cdl.export", filter.clone()).is_err());
        }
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
            (9, "McdBios", "1FFFF"),
            (10, "McdPrgRam", "7FFFF"),
            (14, "McdWordRam", "3FFFF"),
            (12, "McdPcmRam", "FFFF"),
            (11, "McdBackupRam", "1FFF"),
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
            (20, "McdBios"),
            (22, "McdWordRam"),
            (9, "MarsSdram"),
            (14, "MarsMasterBootRom"),
        ] {
            let export = json!({"format":"mlb","space":space,"scope":{"store":store}});
            assert!(call(&mut server, "symbols.export", export).is_err());
        }
        for (store, space) in [
            (15, "MarsSdram"),
            (17, "MarsFramebuffer1"),
            (18, "MarsPalette"),
            (19, "MarsVectorRom"),
            (20, "MarsMasterBootRom"),
            (22, "MarsMasterDataArray"),
            (23, "MarsSlaveDataArray"),
            (24, "MarsDreqFifo"),
            (25, "MarsComm"),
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

#[test]
fn x32cd_cdl_freezes_all_five_cpus_and_keeps_split_code_non_linear() {
    let mut server = open_joint("tower");
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(
        &mut server,
        "breakpoint.create",
        json!({"cpu":"main","address":0xff_0002}),
    )
    .unwrap();
    let run = call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    assert_eq!(run["breakpoint_hit"]["pc"], 0xff_0002);
    let live = call(&mut server, "cdl.get", json!({"version":2})).unwrap();
    assert_eq!(live["snapshot"]["producers"].as_array().unwrap().len(), 7);
    for (producer, store) in [(1, 9), (2, 4), (3, 10), (6, 20), (7, 21)] {
        let page = call(
            &mut server,
            "cdl.get",
            json!({"version":2,"filter":{"producer":producer,"store":store}}),
        )
        .unwrap();
        assert!(
            page["ranges"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["kind"] == "opcode"),
            "{producer} {store}"
        );
    }
    let writer = call(
        &mut server,
        "memory.last_writer",
        json!({"memory":"Word RAM (physical)","address":"0x202"}),
    )
    .unwrap();
    assert_eq!(writer["source"], "Sub 68000");
    assert_eq!(writer["nibbles"][0]["view"], "packed");
    assert_eq!(writer["nibbles"][1]["view"], "dot");
    assert_eq!(writer["nibbles"][1]["mask"], 15);
    call(&mut server, "cdl.stop", json!({})).unwrap();
    call(&mut server, "run.step", json!({"cpu":"main"})).unwrap();
    assert_eq!(
        call(&mut server, "cdl.export", json!({"version":2})).unwrap(),
        live
    );
    let words = call(&mut server, "mcd.overlays", json!({"store":14})).unwrap();
    let pixel = words["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["start"] == "514" && row["bytes"] == "ab")
        .unwrap();
    assert_eq!(pixel["origin"]["clock_domain"], "Cd");
    let args = json!({"version":2,"filter":{"producer":1,"store":14}});
    let cdl = call(&mut server, "cdl.get", args.clone()).unwrap();
    assert!(
        cdl["ranges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["kind"] == "opcode"
                && r["location"]["start"] == "512"
                && r["location"].get("logical").is_none())
    );
    let summary = call(&mut server, "disasm.analyze", args).unwrap();
    assert_eq!(summary["stats"]["instructions_decoded"], 0);
    assert!(
        summary["losses"]
            .as_array()
            .unwrap()
            .iter()
            .any(|loss| loss["reason"] == "unsupported" && loss["unit"] == "region")
    );
}

fn elf_load(cpu: &str, fixture: &Fixture) -> Value {
    json!({"cpu":cpu, "format":"elf", "origin":"mars.elf",
        "input":STANDARD.encode(fixture.build())})
}

/// The `symbols.scope` answer with its annotations at one address.
fn annotated(server: &mut Server, cpu: &str, address: u32) -> Value {
    let args = json!({"cpu":cpu, "address":address, "md_annotations":true});
    call(server, "symbols.scope", args).unwrap()
}

#[test]
fn linked_sh2_elf_names_both_views_of_its_storage() {
    let mut server = open("running");
    let load = elf_load("sh2-master", &Fixture::default());
    let loaded = call(&mut server, "symbols.load", load).unwrap();
    for (key, value) in [
        ("loaded", 5),
        ("skipped", 1),
        ("windows", 4),
        ("source_rows", 10),
    ] {
        assert_eq!(loaded[key], value, "{key}: {loaded}");
    }
    assert_eq!(loaded["warnings"], json!([]));
    assert_eq!(loaded["cpu"], "sh2-master");

    for base in [TEXT, TEXT | 0x2000_0000] {
        let window = annotated(&mut server, "sh2-master", base);
        assert_eq!(window["annotations"][0]["name"], "_start");
        assert_eq!(window["annotations"][0]["size"], 8);
        assert_eq!(window["source"], json!({"file":PATH, "line":10}));

        let mut list = json!({"cpu":"sh2-master", "scope":window["scope"],
            "address":"sym:_start", "count":3});
        let listing = call(&mut server, "cpu.disassemble", list.clone()).unwrap();
        let rows = listing["instructions"].as_array().unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0]["address"], base);
        assert_eq!(rows[0]["label"], "_start");
        assert_eq!(rows[2]["label"], "dwarf_only");
        for (row, line) in rows.iter().zip([10, 10, 11]) {
            assert_eq!(row["source"], json!({"file":PATH, "line":line}));
        }
        list["format"] = json!("asm");
        let text = call(&mut server, "disasm.export", list).unwrap();
        let text = text["listing"].as_str().unwrap();
        assert!(text.contains(&format!("_start ; {PATH}:10")), "{text}");
    }
    let rom = annotated(&mut server, "sh2-master", ROM | 0x2000_0000);
    assert_eq!(rom["annotations"][0]["name"], "RomMain");
    assert_eq!(rom["source"]["line"], 30);
    let slave = annotated(&mut server, "sh2-slave", TEXT);
    assert_eq!(slave["annotations"], json!([]));
    assert!(slave.get("source").is_none());
}

#[test]
fn elf_import_takes_one_window_or_a_local_file() {
    let mut server = open("running");
    let through = annotated(&mut server, "sh2-slave", TEXT | 0x2000_0000);
    let mut load = elf_load("sh2-slave", &Fixture::default());
    load["scope"] = through["scope"].clone();
    let loaded = call(&mut server, "symbols.load", load).unwrap();
    assert_eq!(
        (&loaded["loaded"], &loaded["windows"]),
        (&json!(4), &json!(1))
    );
    let cached = annotated(&mut server, "sh2-slave", TEXT);
    assert_eq!(cached["annotations"], json!([]));

    let name = format!("topemu-sh2-{}.elf", std::process::id());
    let path = std::env::temp_dir().join(&name);
    std::fs::write(&path, Fixture::default().build()).unwrap();
    let load = json!({"cpu":"sh2-slave", "format":"elf", "path":path.to_str().unwrap()});
    let loaded = call(&mut server, "symbols.load", load);
    std::fs::remove_file(&path).unwrap();
    assert_eq!(loaded.unwrap()["windows"], 4);
    let export = json!({"cpu":"sh2-slave", "scope":cached["scope"]});
    let export = call(&mut server, "symbols.export", export).unwrap();
    assert!(export["document"].as_str().unwrap().contains(&name));
}

#[test]
fn refused_elf_imports_leave_the_names_alone() {
    let mut server = open("running");
    let good = elf_load("sh2-master", &Fixture::default());
    call(&mut server, "symbols.load", good.clone()).unwrap();
    let with = |key: &str, value: Value| {
        let mut load = good.clone();
        load[key] = value;
        load
    };
    let little = Fixture {
        data: 1,
        ..Fixture::default()
    };
    for (load, reason) in [
        (with("cpu", json!("m68k")), "SH-2 of a 32X"),
        (with("path", json!("mars.elf")), "either"),
        (with("format", json!("nm")), ""),
        (with("space", json!("NesPrgRom")), "mlb"),
        (with("input", json!("!")), "base64"),
        (elf_load("sh2-master", &little), "big-endian"),
        (
            json!({"cpu":"sh2-master", "format":"nm", "path":"mars.nm"}),
            "Only format elf",
        ),
    ] {
        let error = call(&mut server, "symbols.load", load).unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
    let window = annotated(&mut server, "sh2-master", TEXT);
    assert_eq!(window["annotations"][0]["name"], "_start");

    let damaged = Fixture {
        lines: Some(vec![0xff; 8]),
        ..Fixture::default()
    };
    let load = elf_load("sh2-master", &damaged);
    let loaded = call(&mut server, "symbols.load", load).unwrap();
    assert_eq!(loaded["source_rows"], 0);
    assert_eq!(loaded["warnings"].as_array().unwrap().len(), 1);

    let mut locked = open("integrity");
    assert!(call(&mut locked, "symbols.load", good).is_err());
}

#[test]
fn x32cd_elf_import_binds_sdram_without_a_cartridge() {
    let mut server = Server::new(Box::new(Cartridge));
    let rom = json!({"path":"tower", "system":"32xcd"});
    call(&mut server, "session.load_rom", rom).unwrap();
    for cpu in ["sh2-master", "sh2-slave"] {
        let load = elf_load(cpu, &Fixture::default());
        let loaded = call(&mut server, "symbols.load", load).unwrap();
        for (key, value) in [
            ("loaded", 4),
            ("skipped", 2),
            ("windows", 2),
            ("source_rows", 6),
        ] {
            assert_eq!(loaded[key], value, "{key}: {loaded}");
        }
        for base in [TEXT, TEXT | 0x2000_0000] {
            let window = annotated(&mut server, cpu, base + 8);
            assert_eq!(window["annotations"][0]["name"], "Shared");
            assert_eq!(window["source"], json!({"file":PATH, "line":14}));
        }
    }
}

// Both 68000s call the same physical Word RAM code through different windows.
pub(super) fn cd_edge_program(tower: bool) -> Vec<u16> {
    let mut main = vec![
        0x33fc, 0x100, 0xa1, 0x1100, 0x33fc, 0x100, 0xa1, 0x1200, 0x3039, 0xa1, 0x1100, 0x0800, 8,
        0x66f4,
    ];
    for (offset, byte) in (0u16..).zip([0x21, 6, 0, 0xe9, 0, 0, 0x76]) {
        main.extend([0x13fc, byte, 0xa0, offset]);
    }
    main.extend([0x33fc, 0, 0xa1, 0x1100, 0x13fc, 2, 0xa1, 0x2001]);
    let sub = [
        7, 0xfff0, 0, 8, 0x23fc, 0x7042, 0x4e75, 0xa, 0x100, // MOVEQ, RTS
        0x41f9, 0xa, 0x100, 0x4e90, // LEA / JSR (A0)
        0x13fc, 1, 0xff, 0x8003, 0x11fc, 1, 0x800f, // RET, acknowledge
        0x4e72, 0x2700,
    ];
    for (offset, word) in (0u16..).step_by(2).zip(sub) {
        main.extend([0x33fc, word, 2, offset]);
    }
    main.extend([
        0x13fc, 2, 0xa1, 0x2003, // grant Word RAM before releasing Sub
        0x13fc, 1, 0xa1, 0x2001, 0x4a39, 0xa1, 0x200f, 0x67f8, 0x41f9, 0x22, 0x100, 0x4e90,
    ]);
    if tower {
        main.extend([0x33fc, 1, 0xa1, 0x5100, 0x33fc, 3, 0xa1, 0x5100]);
    }
    main.extend([0x4e72, 0x2700]);
    main
}

#[test]
fn expansion_edges_reach_analysis_with_distinct_producers_and_stores() {
    for (mut server, cd, sh) in [
        (super::controllers::edge_server(), true, false),
        (open("edges"), false, true),
        (open_joint("edges"), true, true),
    ] {
        call(&mut server, "disasm.start", json!({"edges":true})).unwrap();
        call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
        call(&mut server, "disasm.stop", json!({})).unwrap();
        let summary = call(
            &mut server,
            "disasm.analyze",
            json!({"version":2,"max_instructions":1}),
        )
        .unwrap();
        assert!(summary["stats"]["observed_xrefs"].as_u64().unwrap() >= 3);
        let graph = call(
            &mut server,
            "disasm.export",
            json!({"version":2,"limit":1024,"filter":{"evidence":"observed"}}),
        )
        .unwrap();
        let location = |reference: &serde_json::Value| {
            let row = graph["regions"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["id"] == reference["region"])
                .unwrap();
            let loc = &row["location"];
            (
                loc["producer"].as_u64().unwrap(),
                loc["store"].as_u64().unwrap(),
                loc["start"].as_str().unwrap().parse::<u64>().unwrap(),
            )
        };
        let links = graph["xrefs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| {
                assert_eq!(x["evidence"], "observed");
                let from = location(&x["from"]);
                let to = location(&x["to"]);
                assert_eq!(from.0, to.0);
                (from, to)
            })
            .collect::<Vec<_>>();
        assert!(links.contains(&((2, 4, 3), (2, 4, 6))), "{links:?}");
        if cd {
            assert!(
                links.contains(&((3, 10, 0x18), (3, 14, 0x2_0100))),
                "{links:?}"
            );
            assert!(
                links
                    .iter()
                    .any(|&(from, to)| from.0 == 1 && from.1 == 9 && to == (1, 14, 0x2_0100))
            );
        } else {
            assert!(
                links
                    .iter()
                    .any(|&(from, to)| from.1 == 2 && to == (1, 3, 0))
            );
        }
        if sh {
            let pairs = if cd {
                [(6, 20), (7, 21)]
            } else {
                [(3, 14), (4, 15)]
            };
            for (cpu, store) in pairs {
                assert!(
                    links.contains(&((cpu, store, 10), (cpu, store, 0x20))),
                    "{links:?}"
                );
                assert!(
                    links.contains(&((cpu, store, 0x38), (cpu, store, 0x48))),
                    "{links:?}"
                );
            }
        }
    }
}

#[test]
fn sh2_entry_points_and_windows_may_omit_the_mapping() {
    let mut server = open("vectors");
    call(&mut server, "disasm.start", json!({"edges":true})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames":2})).unwrap();
    let names = |report: &serde_json::Value| -> Vec<String> {
        let roots = report["mars"]["roots"].as_array().unwrap();
        roots
            .iter()
            .map(|root| root["name"].as_str().unwrap().to_owned())
            .collect()
    };
    let filter = json!({"producer":3});
    let report = call(
        &mut server,
        "disasm.analyze",
        json!({"version":2,"filter":filter}),
    )
    .unwrap();
    let all = [
        "SH_POWER_PC",
        "SH_RESET_PC",
        "SH_VECTOR_ILLEGAL",
        "SH_VECTOR_VINT",
    ];
    assert_eq!(names(&report), all);
    let generation = &report["mars"]["roots"][0]["site"]["generation"];

    // The handler at 0x140 has a cached and a cache-through address.
    let entry = json!({"producer":3,"store":14,"generation":generation,"offset":"320"});
    call(
        &mut server,
        "disasm.analyze",
        json!({"version":2,"entry_points":[entry]}),
    )
    .unwrap();
    let graph = call(
        &mut server,
        "disasm.export",
        json!({"version":2,"limit":1024,"filter":{"evidence":"user"}}),
    )
    .unwrap();
    let found = graph["regions"].as_array().unwrap().iter().any(|region| {
        let at = &region["location"];
        region["kind"] == "code" && at["producer"] == 3 && at["store"] == 14 && at["start"] == "320"
    });
    assert!(found, "{:?}", graph["regions"]);

    // SDRAM over the boot ROM hides the reset vectors and the handler there.
    let mut window = json!({
        "producer":3, "store":9, "generation":generation,
        "logical_start":0, "logical_end":0x800, "physical_start":0,
    });
    let args = |window: &serde_json::Value| json!({"version":2,"filter":filter,"windows":[window]});
    let report = call(&mut server, "disasm.analyze", args(&window)).unwrap();
    assert_eq!(names(&report), ["SH_VECTOR_VINT"]);
    // A window of another revision replaces nothing.
    window["mapping_revision"] = json!(u32::MAX);
    let report = call(&mut server, "disasm.analyze", args(&window)).unwrap();
    assert_eq!(names(&report), all);
}

#[test]
#[allow(clippy::too_many_lines)] // One flow over both boards.
fn live_vector_tables_seed_both_sh2s_on_the_cartridge_and_cd_boards() {
    let (_, vint) = stops::vector_cartridge();
    let mut joint = Server::new(Box::new(Cartridge));
    call(
        &mut joint,
        "session.load_rom",
        json!({"path":"vectors","system":"32xcd"}),
    )
    .unwrap();
    // The CD handler is boot ROM code through the cache-through alias.
    for (mut server, cpus, handler) in [
        (
            open("vectors"),
            [(3, 14), (4, 15)],
            (vint, Some(2), vint - 0x0200_0000),
        ),
        (joint, [(6, 20), (7, 21)], (0x2000_0140, None, 0x140)),
    ] {
        call(&mut server, "disasm.start", json!({"edges":true})).unwrap();
        // The CD program first copies the Sub program and waits for it.
        call(&mut server, "run.step_frames", json!({"frames":2})).unwrap();
        let report = call(&mut server, "disasm.analyze", json!({"version":2})).unwrap();
        assert!(report.get("neogeo").is_none());
        let vectors = [0x0600_0000_u32, 0x0600_1000];
        let bases: Vec<_> = cpus
            .iter()
            .zip(vectors)
            .map(|(&(cpu, _), vbr)| json!({"producer":cpu,"vbr":vbr}))
            .collect();
        assert_eq!(report["mars"]["cpus"], json!(bases));
        let mut expected = Vec::new();
        for (&(cpu, boot), vbr) in cpus.iter().zip(vectors) {
            let (pc, store, offset) = handler;
            expected.extend([
                ("SH_POWER_PC", 0, cpu, 0x100, boot, 0x100),
                ("SH_RESET_PC", 8, cpu, 0x100, boot, 0x100),
                ("SH_VECTOR_ILLEGAL", vbr + 0x10, cpu, 0x140, boot, 0x140),
                (
                    "SH_VECTOR_VINT",
                    vbr + 0x118,
                    cpu,
                    pc,
                    store.unwrap_or(boot),
                    offset,
                ),
            ]);
        }
        let row = |root: &serde_json::Value| {
            let site = &root["site"];
            assert_eq!(root["evidence"], "static_candidate");
            (
                root["name"].as_str().unwrap().to_owned(),
                root["slot"].as_u64().unwrap(),
                site["producer"].as_u64().unwrap(),
                site["pc"].as_u64().unwrap(),
                site["store"].as_u64().unwrap(),
                site["offset"].as_str().unwrap().parse::<u64>().unwrap(),
            )
        };
        let roots = report["mars"]["roots"].as_array().unwrap();
        let expected: Vec<_> = expected
            .into_iter()
            .map(|(name, slot, cpu, pc, store, offset)| {
                (
                    name.to_owned(),
                    u64::from(slot),
                    cpu,
                    u64::from(pc),
                    store,
                    u64::from(offset),
                )
            })
            .collect();
        assert_eq!(roots.iter().map(row).collect::<Vec<_>>(), expected);

        // The handler never ran. Only its vector makes it code.
        let graph = call(
            &mut server,
            "disasm.export",
            json!({"version":2,"limit":1024,"filter":{"evidence":"static_reachable"}}),
        )
        .unwrap();
        let regions = graph["regions"].as_array().unwrap();
        for &(_, _, cpu, _, store, offset) in &expected {
            if offset == 0x100 {
                continue; // Observed code is never downgraded.
            }
            let start = offset.to_string();
            let found = regions.iter().any(|region| {
                let at = &region["location"];
                region["kind"] == "code"
                    && at["producer"] == cpu
                    && at["store"] == store
                    && at["start"] == start.as_str()
            });
            assert!(found, "{cpu} {store} {offset}: {regions:?}");
        }

        let slave = cpus[1].0;
        let filtered = call(
            &mut server,
            "disasm.analyze",
            json!({"version":2,"filter":{"producer":slave}}),
        )
        .unwrap();
        let roots = filtered["mars"]["roots"].as_array().unwrap();
        assert_eq!(roots.len(), 4);
        assert!(roots.iter().all(|root| root["site"]["producer"] == slave));
    }
}
