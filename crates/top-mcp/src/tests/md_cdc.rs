// SPDX-License-Identifier: MPL-2.0
//! `mcd.cdc_provenance` over a synthetic disc on both boards.

use std::{cell::RefCell, num::NonZeroU64};

use serde_json::{Value, json};
use top_core::S32xCdFirmware;
use top_session::{MdSettings, X32CD_PROFILE_KEY};

use super::{call, machine::TestMachine};
use crate::{LoadRequest, Machine, Opener, Result, Server};

#[path = "../../../top-session/tests/support/mcd_cdc.rs"]
mod disc;

pub(super) use disc::FIELDS;

const TOOL: &str = "mcd.cdc_provenance";

struct Discs;

impl Opener for Discs {
    fn open(&mut self, request: &LoadRequest) -> Result<Box<dyn Machine>> {
        let mut settings = MdSettings::default();
        let discs = vec![match request.path.to_str() {
            Some("mixed") => disc::mixed(),
            Some("unlisted") => disc::unlisted(),
            _ => disc::disc(),
        }];
        if request.system.as_deref() == Some("32xcd") {
            settings.add_x32cd_options();
            settings.select(X32CD_PROFILE_KEY, "exact").unwrap();
            let firmware = S32xCdFirmware {
                cd: disc::bios(),
                adapter: disc::adapter(),
            };
            let core = settings
                .load_x32cd_disc(firmware, discs, Some(0), NonZeroU64::MIN)
                .unwrap();
            return Ok(Box::new(TestMachine {
                system: "32X CD",
                core: RefCell::new(core),
                audio: Vec::new(),
                cut_of: |session| session.cut(),
                digests_of: |session| session.digests(),
            }));
        }
        let mut core = settings
            .load_disc_set(disc::bios(), false, NonZeroU64::MIN, discs, Some(0))
            .unwrap();
        if request.path == std::path::Path::new("integrity") {
            core.set_integrity_mode(true).unwrap();
        }
        Ok(Box::new(TestMachine {
            system: "Mega CD",
            core: RefCell::new(core),
            audio: Vec::new(),
            cut_of: |session| session.cut(),
            digests_of: |session| session.digests(),
        }))
    }
}

pub(super) fn open(path: &str, system: &str) -> Server {
    let mut server = Server::new(Box::new(Discs));
    call(
        &mut server,
        "session.load_rom",
        json!({"path":path, "system":system}),
    )
    .unwrap();
    server
}

/// Capture the whole program. The CPU evidence starts just before the first
/// transfer, so that the seek does not fill it. It leaves the Sub out, whose
/// fetches would push the DMA out of the bounded overlay history.
fn captured(path: &str, system: &str) -> Server {
    let mut server = open(path, system);
    let refused = call(&mut server, TOOL, json!({})).unwrap_err();
    assert!(refused.contains("action=start"), "{refused}");
    let started = call(&mut server, TOOL, json!({"action":"start"})).unwrap();
    assert_eq!(started["schema"], "topemu.mcd.cdc-provenance/1");
    assert_eq!(started["running"], true);
    assert_eq!(started["records"], json!([]));
    call(
        &mut server,
        "breakpoint.create",
        json!({"cpu":"mcd-m68k", "address":disc::drain_pc()}),
    )
    .unwrap();
    let frames = json!({"frames":disc::FIELDS});
    let run = call(&mut server, "run.step_frames", frames).unwrap();
    assert_eq!(run["breakpoint_hit"]["pc"], disc::drain_pc(), "{run}");
    call(&mut server, "cdl.start", json!({"cpu":"m68k"})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames":3})).unwrap();
    server
}

fn rows(page: &Value) -> &[Value] {
    page["records"].as_array().unwrap()
}

/// The rows of every page of `args`.
fn pages(server: &mut Server, mut args: Value) -> Vec<Value> {
    let limit = usize::try_from(args["limit"].as_u64().unwrap()).unwrap();
    let mut all = Vec::new();
    loop {
        let page = call(server, TOOL, args.clone()).unwrap();
        assert!(rows(&page).len() <= limit);
        all.extend_from_slice(rows(&page));
        if page["page"]["next"].is_null() {
            return all;
        }
        args["cursor"] = page["page"]["next"].clone();
    }
}

/// Sequence numbers one filter selects.
fn select(server: &mut Server, args: Value) -> Vec<String> {
    let page = call(server, TOOL, args).unwrap();
    rows(&page)
        .iter()
        .map(|row| row["seq"].as_str().unwrap().to_owned())
        .collect()
}

/// The files of the disc and of each transfer.
fn check_files(all: &Value) {
    let discs = json!([{"disc":0, "status":"indexed", "files":2, "omitted":0}]);
    assert_eq!(all["discs"], discs, "{all}");
    for (row, file) in rows(all).iter().zip(disc::FILES) {
        assert_eq!(row["source"]["disc"], 0);
        assert_eq!(row["source"]["user_data"], 16);
        let files = &row["files"];
        assert_eq!(files["count"], u32::from(file.is_some()), "{row}");
        assert_eq!(files["truncated"], false);
        let Some((file_offset, bytes)) = file else {
            continue;
        };
        let (lba, size) = disc::STAGE_EXTENT;
        let span = json!({
            "path": disc::STAGE,
            "offset": 0,
            "file_offset": file_offset,
            "bytes": bytes,
            "size": size,
            "extent": {"lba": lba, "file_offset": 0, "bytes": size},
        });
        assert_eq!(files["spans"], json!([span]));
    }
}

#[test]
fn both_boards_page_filter_and_join_disc_transfers() {
    for system in ["megacd", "32xcd"] {
        let mut server = captured("disc", system);
        let all = call(&mut server, TOOL, json!({})).unwrap();
        assert_eq!(rows(&all).len(), disc::ROUTES.len(), "{all}");
        assert_eq!(all["counters"]["dropped"], "0");
        for (row, (kind, lba, offset, bytes)) in rows(&all).iter().zip(disc::ROUTES) {
            assert_eq!(row["kind"], kind.name());
            assert_eq!(row["bytes"], bytes);
            assert_eq!(row["source"]["lba"], lba);
            assert_eq!(row["source"]["offset"], offset);
        }
        let split = &rows(&all)[6]["destination"];
        assert_eq!(
            *split,
            json!({"store":14, "start":0x402, "end":0x420, "interleaved":true})
        );
        assert_eq!(rows(&all)[4]["destination"], Value::Null);

        assert_eq!(pages(&mut server, json!({"limit":3})), rows(&all));
        // A filter of files pages over the rows it leaves.
        let named = pages(&mut server, json!({"file":"DATA", "limit":2}));
        let kept = [0, 3, 4, 5, 6].map(|at: usize| rows(&all)[at].clone());
        assert_eq!(named, kept);

        for (filter, wanted) in [
            (json!({"kind":"pcm_dma"}), vec!["3"]),
            (json!({"store":14}), vec!["1", "2", "6"]),
            (json!({"store":14,"start":0x1010,"end":0x1011}), vec!["2"]),
            // The other bank of split Word RAM is between the bytes.
            (json!({"store":14,"start":0x404,"end":0x406}), vec![]),
            (
                json!({"lba_start":disc::LBA + 1,"lba_end":disc::LBA + 2}),
                vec!["2"],
            ),
            (json!({"lba_start":-150,"lba_end":0}), vec![]),
            (
                json!({"lba_start":"-1","lba_end":disc::LBA + 2, "store":14}),
                vec!["1", "2", "6"],
            ),
            (json!({"file":"DATA"}), vec!["0", "3", "4", "5", "6"]),
            (json!({"file":"DATA/STAGE.BIN", "store":14}), vec!["6"]),
            // Only the header of its sector was moved.
            (json!({"file":"MAIN.BIN;1"}), vec![]),
        ] {
            assert_eq!(select(&mut server, filter.clone()), wanted, "{filter}");
        }

        check_files(&all);
        let run = &rows(&all)[0]["generations"]["runs"][0];
        assert_eq!(run["offset"], 0, "{all}");
        let id = json!({"segment":run["segment"], "generation":run["first"]});
        assert_eq!(select(&mut server, id.clone()), ["0"]);
        let image = call(&mut server, "mcd.overlays", id).unwrap();
        assert_eq!(rows(&image)[0]["start"], "32768", "{image}");
        assert_eq!(all["overlays"], run["segment"]);
    }
}

#[test]
fn a_mode_2_sector_counts_its_files_from_its_own_user_data() {
    let mut server = captured("mixed", "megacd");
    let all = call(&mut server, TOOL, json!({})).unwrap();
    assert_eq!(all["discs"][0]["status"], "indexed", "{all}");
    // First byte in the row, offset in the file and length.
    let wanted: [Option<(u64, u64, u64)>; 7] = [
        Some((8, 4096, 40)),
        None,
        None,
        Some((8, 4096, 1)),
        None,
        Some((0, 4096, 4)),
        Some((0, 4104, 16)),
    ];
    assert_eq!(rows(&all).len(), wanted.len());
    let routes = disc::ROUTES.into_iter().zip(wanted);
    for (row, ((_, lba, offset, _), wanted)) in rows(&all).iter().zip(routes) {
        assert_eq!(row["source"]["lba"], lba, "{row}");
        assert_eq!(row["source"]["offset"], offset, "{row}");
        if lba != disc::LBA {
            assert_eq!(row["source"]["user_data"], Value::Null);
            assert_eq!(row["files"], Value::Null, "{row}");
            continue;
        }
        assert_eq!(row["source"]["user_data"], 24);
        let spans = row["files"]["spans"].as_array().unwrap();
        let spans: Vec<_> = spans
            .iter()
            .map(|span| {
                assert_eq!(span["path"], disc::STAGE);
                [&span["offset"], &span["file_offset"], &span["bytes"]]
                    .map(|value| value.as_u64().unwrap())
            })
            .collect();
        let wanted: Vec<_> = wanted
            .iter()
            .map(|&(at, file, len)| [at, file, len])
            .collect();
        assert_eq!(spans, wanted, "{row}");
    }

    let args = json!({"stream":"sectors", "lba_start":disc::LBA, "lba_end":disc::LBA + 2});
    let page = call(&mut server, TOOL, args).unwrap();
    let [form1, form2] = rows(&page) else {
        panic!("{page}");
    };
    assert_eq!(form1["block"]["format"], "mode2_form1");
    assert_eq!(form1["user_data"], 24);
    assert_eq!(form1["files"]["spans"][0]["offset"], 24);
    assert_eq!(form1["files"]["spans"][0]["bytes"], 40);
    // MAIN.BIN covers the sector, but not in blocks of a file.
    assert_eq!(form2["block"]["format"], "mode2_form2");
    assert_eq!(form2["user_data"], Value::Null);
    assert_eq!(form2["files"], Value::Null);
    let named = json!({"stream":"sectors", "file":"MAIN.BIN"});
    assert_eq!(select(&mut server, named), Vec::<String>::new());
}

#[test]
fn a_disc_without_an_index_still_lists_its_transfers() {
    let mut server = captured("unlisted", "megacd");
    let all = call(&mut server, TOOL, json!({})).unwrap();
    let discs = json!([{"disc":0, "status":"no_volume", "files":0, "omitted":0}]);
    assert_eq!(all["discs"], discs);
    assert_eq!(rows(&all).len(), disc::ROUTES.len());
    for row in rows(&all) {
        assert_eq!(row["source"]["user_data"], 16);
        assert_eq!(row["files"], Value::Null, "{row}");
    }
    let sectors = call(&mut server, TOOL, json!({"stream":"sectors"})).unwrap();
    assert!(rows(&sectors).iter().all(|row| row["files"].is_null()));
    for stream in ["transfers", "sectors"] {
        let args = json!({"stream":stream, "file":"DATA"});
        let page = call(&mut server, TOOL, args).unwrap();
        assert_eq!(page["records"], json!([]));
        assert_eq!(page["page"]["next"], Value::Null);
        assert_eq!(page["discs"], discs);
    }
}

#[test]
fn sectors_report_validity_and_a_stop_freezes_the_history() {
    let mut server = captured("disc", "megacd");
    let args = json!({"stream":"sectors", "lba_start":disc::LBA, "lba_end":disc::LBA + 2});
    let page = call(&mut server, TOOL, args.clone()).unwrap();
    assert_eq!(rows(&page).len(), 2, "{page}");
    for (row, valid) in rows(&page).iter().zip([true, false]) {
        assert_eq!(row["block"]["format"], "mode1");
        assert_eq!(row["block"]["error_free"], valid, "{page}");
        assert_eq!(row["ring"]["bytes"], 2352);
    }
    assert_eq!(rows(&page)[0]["block"]["header"], "00022201");

    assert_eq!(rows(&page)[1]["files"]["spans"][0]["path"], disc::MAIN);
    let named = json!({"stream":"sectors", "file":"MAIN.BIN"});
    let named = call(&mut server, TOOL, named).unwrap();
    assert_eq!(rows(&named), &rows(&page)[1..]);

    let first = call(&mut server, TOOL, json!({"limit":1})).unwrap();
    for bad in [
        json!({"action":"start", "cursor":first["page"]["next"]}),
        json!({"action":"start", "segment":"1", "generation":"1"}),
        json!({"action":"stop", "cursor":"0:1"}),
        json!({"action":"stop", "segment":"99", "generation":"1"}),
        json!({"action":"stop", "limit":0}),
    ] {
        assert!(call(&mut server, TOOL, bad.clone()).is_err(), "{bad}");
        let after = call(&mut server, TOOL, json!({"limit":1})).unwrap();
        assert_eq!(after, first, "{bad}");
    }
    let cursor = first["page"]["next"].clone();
    let frozen = call(&mut server, TOOL, json!({"action":"stop"})).unwrap();
    assert_eq!(frozen["running"], false);
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let later = call(&mut server, TOOL, json!({})).unwrap();
    assert_eq!(later["cut"], frozen["cut"]);
    assert_eq!(rows(&later).len(), rows(&frozen).len());

    for bad in [
        json!({"action":"clear"}),
        json!({"stream":"files"}),
        json!({"kind":"dma"}),
        json!({"start":0, "end":4}),
        json!({"store":14, "start":4}),
        json!({"lba_start":4, "lba_end":4}),
        json!({"lba_start":-1, "lba_end":-2}),
        json!({"generation":"1"}),
        json!({"stream":"sectors", "store":14}),
        json!({"file":""}),
        json!({"limit":0}),
        json!({"limit":129}),
    ] {
        assert!(call(&mut server, TOOL, bad.clone()).is_err(), "{bad}");
    }
    for bad in ["nowhere", "1:x"] {
        let refused = call(&mut server, TOOL, json!({"cursor":bad})).unwrap_err();
        assert!(refused.contains("Invalid CDC cursor"), "{refused}");
    }

    let fresh = call(&mut server, TOOL, json!({"action":"start"})).unwrap();
    assert_ne!(fresh["segment"], frozen["segment"]);
    assert_eq!(rows(&fresh).len(), 0);
    assert!(call(&mut server, TOOL, json!({"cursor":cursor})).is_err());
}

#[test]
fn integrity_mode_refuses_the_tool() {
    let mut server = open("integrity", "megacd");
    for action in ["view", "start", "stop"] {
        assert!(call(&mut server, TOOL, json!({"action":action})).is_err());
    }
}
