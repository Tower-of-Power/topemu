// SPDX-License-Identifier: MPL-2.0
//! Two CPUs with one ISA sharing writable storage, plus an empty plane.

use std::{
    num::NonZeroU8,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use serde_json::{Value, json};
use top_host_api::{
    AddressSpace, DebugError, SourceId, Time,
    evidence::{
        CycleKind, CycleRole, CycleStatus, EvidenceBacking, EvidenceCut, EvidenceImage,
        EvidenceKey, EvidenceKind, EvidenceOrigin, EvidencePart, EvidencePlane, EvidenceRecord,
        EvidenceView, PhysicalEvidence, PhysicalSpan, ProducerDescriptor, ProducerId, ProducerKind,
        Size, StoreDescriptor, StoreId,
    },
};

use super::{
    Fake, LoadRequest, Machine, Opener, Result, Server, call, interchange::validate, open,
};

const RAM: StoreId = StoreId(6);
const LEFT: ProducerDescriptor = ProducerDescriptor {
    id: ProducerId(7),
    name: "left",
    kind: ProducerKind::Cpu { isa: "test16" },
    source: Some(SourceId(1)),
    space: AddressSpace(12),
    unit: NonZeroU8::new(2).unwrap(),
};
const RIGHT: ProducerDescriptor = ProducerDescriptor {
    id: ProducerId(9),
    name: "right",
    source: Some(SourceId(2)),
    ..LEFT
};
const PRODUCERS: [ProducerDescriptor; 2] = [LEFT, RIGHT];
const STORES: [StoreDescriptor; 2] = [
    StoreDescriptor {
        id: RAM,
        name: "scratch",
        byte_len: 8192,
    },
    StoreDescriptor {
        id: StoreId(20),
        name: "empty",
        byte_len: u64::MAX,
    },
];
const PLANES: [EvidencePlane; 3] = [
    EvidencePlane {
        producer: LEFT.id,
        store: RAM,
    },
    EvidencePlane {
        producer: RIGHT.id,
        store: RAM,
    },
    EvidencePlane {
        producer: RIGHT.id,
        store: StoreId(20),
    },
];
const ORIGIN: EvidenceOrigin = EvidenceOrigin {
    generation: Some(u64::MAX),
    mapping_revision: Some(3),
};

struct Controls {
    probes: AtomicUsize,
    fail: AtomicBool,
    summary_error: Mutex<Option<DebugError>>,
    access: Mutex<Option<Arc<()>>>,
}

pub(super) struct Adapter {
    controls: Arc<Controls>,
    records: Vec<EvidenceRecord>,
    origins: Vec<EvidenceOrigin>,
    image: EvidenceImage,
    revision: u64,
}

impl Adapter {
    pub(super) fn logging(&mut self, enabled: bool) {
        self.records.clear();
        self.origins.clear();
        if !enabled {
            return;
        }
        let event = EvidenceKey {
            producer: LEFT.id,
            at: Time::md(20),
            ordinal: 1,
        };
        let instruction = EvidenceRecord {
            part: EvidencePart { event, byte: 0 },
            logical: 3,
            kind: EvidenceKind::Instruction {
                fetch: Some(EvidencePart {
                    event: EvidenceKey {
                        ordinal: 0,
                        ..event
                    },
                    byte: 0,
                }),
            },
            backing: EvidenceBacking::Physical(PhysicalSpan {
                store: RAM,
                start: 4095,
                end: 4097,
            }),
            size: Size::Word,
            data: 0x7152,
        };
        let write = EvidenceRecord {
            part: EvidencePart {
                event: EvidenceKey {
                    producer: RIGHT.id,
                    at: Time::md(21),
                    ordinal: 0,
                },
                byte: 0,
            },
            kind: EvidenceKind::Cycle {
                kind: CycleKind::Write,
                status: CycleStatus::Ok,
                role: CycleRole::Data,
            },
            logical: 4,
            ..instruction
        };
        let missing = EvidenceRecord {
            part: EvidencePart {
                event: EvidenceKey {
                    at: Time::md(22),
                    ..write.part.event
                },
                byte: 0,
            },
            ..write
        };
        self.records.extend([instruction, write, missing]);
        self.origins.extend([
            ORIGIN,
            ORIGIN,
            EvidenceOrigin {
                generation: Some(2),
                ..ORIGIN
            },
        ]);
    }

    pub(super) fn check_summary(&self) -> std::result::Result<(), DebugError> {
        match *self.controls.summary_error.lock().unwrap() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    pub(super) fn note_probe(&self) {
        self.controls.probes.fetch_add(1, Ordering::Relaxed);
    }

    pub(super) fn remap(&mut self, memory: &[u8]) {
        self.revision += 1;
        self.image.bytes = memory.into();
        self.image.labels = Arc::from([(4095, "new_label".to_owned())]);
    }
}

impl PhysicalEvidence for Adapter {
    fn read(&self) -> std::result::Result<EvidenceView<'_>, DebugError> {
        if self.records.is_empty() {
            return Err(DebugError::Unavailable);
        }
        EvidenceView::new(&PRODUCERS, &STORES, &PLANES, &self.records, u64::MAX)
    }

    fn freeze(&self) -> std::result::Result<EvidenceCut<'_>, DebugError> {
        let view = self.read()?;
        let access = self.controls.access.lock().unwrap();
        Ok(EvidenceCut {
            view,
            cut: Time::md(u64::MAX),
            mapping_revision: self.revision,
            symbol_revision: self.revision + 1,
            access: Arc::downgrade(access.as_ref().ok_or(DebugError::Refused)?),
            images: std::slice::from_ref(&self.image),
            origins: if self.controls.fail.load(Ordering::Relaxed) {
                &[]
            } else {
                &self.origins
            },
        })
    }
}

struct Synthetic(Arc<Controls>);

impl Opener for Synthetic {
    fn open(&mut self, _: &LoadRequest) -> Result<Box<dyn Machine>> {
        let mut machine = Fake::new();
        machine.memory.resize(8192, 0);
        machine.memory[4095..4097].copy_from_slice(&[0x52, 0x71]);
        machine.physical = Some(Adapter {
            controls: self.0.clone(),
            records: Vec::new(),
            origins: Vec::new(),
            revision: 4,
            image: EvidenceImage {
                store: RAM,
                generation: u64::MAX,
                writable: true,
                bytes: machine.memory.as_slice().into(),
                labels: Arc::from([(4095, "entry".to_owned())]),
            },
        });
        Ok(Box::new(machine))
    }
}

fn capture() -> (Server, Arc<Controls>) {
    let controls = Arc::new(Controls {
        probes: AtomicUsize::new(0),
        fail: AtomicBool::new(false),
        summary_error: Mutex::new(None),
        access: Mutex::new(Some(Arc::new(()))),
    });
    let mut server = Server::new(Box::new(Synthetic(controls.clone())));
    call(&mut server, "session.load_rom", json!({"path":"synthetic"})).unwrap();
    call(&mut server, "cdl.start", json!({})).unwrap();
    (server, controls)
}

pub(super) fn page(server: &mut Server, tool: &str, args: &Value) -> (Value, Value) {
    let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
        "params":{"name":tool,"arguments":args}});
    let reply = server.message(&request.to_string()).unwrap();
    let result = &reply["result"];
    assert_eq!(result["isError"], false, "{reply}");
    (
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap(),
        result["_meta"].clone(),
    )
}

#[test]
fn v2_live_and_stopped_share_one_cut_across_ram_map_and_label_edits() {
    let (mut server, controls) = capture();
    let live = call(&mut server, "disasm.export", json!({"version":2})).unwrap();
    validate(std::slice::from_ref(&live)).unwrap();
    assert_eq!(live["regions"][0]["text"], "52");
    assert_eq!(live["regions"][0]["label"], "entry");
    assert_eq!(live["regions"][1]["location"]["logical"]["lane"], 1);
    assert_eq!(
        live["regions"][0]["location"]["logical"]["mapping_revision"],
        "3"
    );
    assert_eq!(live["snapshot"]["mapping_revision"], "4");
    assert_eq!(live["snapshot"]["symbol_revision"], "5");
    let before = controls.probes.load(Ordering::Relaxed);
    call(&mut server, "cdl.stop", json!({})).unwrap();
    call(&mut server, "cdl.stop", json!({})).unwrap();
    assert_eq!(controls.probes.load(Ordering::Relaxed), before + 1);
    call(
        &mut server,
        "memory.write",
        json!({"address":4095,"bytes":"ff"}),
    )
    .unwrap();
    let before = controls.probes.load(Ordering::Relaxed);
    let stopped = call(&mut server, "disasm.export", json!({"version":2})).unwrap();
    assert_eq!(stopped, live);
    assert_eq!(controls.probes.load(Ordering::Relaxed), before);
}

#[test]
fn v2_invalid_freeze_leaves_the_live_log_usable() {
    let (mut server, controls) = capture();
    controls.fail.store(true, Ordering::Relaxed);
    assert!(call(&mut server, "cdl.stop", json!({})).is_err());
    assert_eq!(
        call(&mut server, "cdl.status", json!({})).unwrap()["running"],
        true
    );
    controls.fail.store(false, Ordering::Relaxed);
    let live = call(&mut server, "cdl.get", json!({"version":2})).unwrap();
    call(&mut server, "cdl.stop", json!({})).unwrap();
    assert_eq!(
        live,
        call(&mut server, "cdl.export", json!({"version":2})).unwrap()
    );
}

#[test]
fn v2_owner_membership_counts_shared_bytes_once_and_keeps_region_ids() {
    let (mut server, _) = capture();
    let (all, meta) = page(&mut server, "cdl.get", &json!({"version":2}));
    validate(std::slice::from_ref(&all)).unwrap();
    assert_eq!(meta["topemu/totals"]["recorded_items"], "2");
    assert_eq!(all["page"]["total"], "6");
    assert_eq!(all["snapshot"]["complete"], false);
    assert_eq!(
        all["snapshot"]["losses"],
        json!([
        {"reason":"overflow","unit":"fragment"},
        {"reason":"unavailable","unit":"fragment","count":"1"},
        {"reason":"unavailable","unit":"image","count":"1"}])
    );
    let (right, meta) = page(
        &mut server,
        "disasm.export",
        &json!({"version":2,"cpu":"right"}),
    );
    assert_eq!(right["regions"][0]["id"], "2");
    assert_eq!(right["filter"]["producer"], 9);
    assert_eq!(meta["topemu/totals"]["data_bytes"], "2");
    validate(&[right]).unwrap();
    let empty = call(
        &mut server,
        "cdl.get",
        json!({"version":2,"filter":{"producer":9,"store":20}}),
    )
    .unwrap();
    assert_eq!(empty["ranges"], json!([]));
    assert_eq!(empty["snapshot"], all["snapshot"]);
    validate(&[empty]).unwrap();
}

#[test]
fn v2_full_files_equal_joined_pages_and_resume_without_a_probe() {
    let (mut server, controls) = capture();
    for (tool, section) in [("cdl.export", "ranges"), ("disasm.export", "regions")] {
        let path =
            std::env::temp_dir().join(format!("topemu-v2-{}-{section}.json", std::process::id()));
        let (first, mut meta) = page(
            &mut server,
            tool,
            &json!({"version":2,"limit":1,"path":path}),
        );
        let full: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        std::fs::remove_file(path).unwrap();
        validate(std::slice::from_ref(&full)).unwrap();
        let before = controls.probes.load(Ordering::Relaxed);
        let mut pages = vec![first];
        while let Some(cursor) = meta.get("topemu/cursor") {
            let (next, details) = page(
                &mut server,
                tool,
                &json!({"version":2,"limit":1,"cursor":cursor}),
            );
            pages.push(next);
            meta = details;
            assert!(pages.len() <= 6);
        }
        assert_eq!(controls.probes.load(Ordering::Relaxed), before);
        validate(&pages).unwrap();
        let joined: Vec<_> = pages.iter().map(|p| p[section][0].clone()).collect();
        assert_eq!(full[section], json!(joined));
        assert_eq!(full["snapshot"], pages[0]["snapshot"]);
    }
}

#[test]
fn v2_cursors_bind_history_schema_analysis_and_filter() {
    for action in [
        "cdl.clear",
        "cdl.start",
        "session.load_rom",
        "session.reset",
        "state.load",
    ] {
        let (mut server, _) = capture();
        call(&mut server, "state.save", json!({})).unwrap();
        let (_, meta) = page(
            &mut server,
            "disasm.export",
            &json!({"version":2,"limit":1}),
        );
        let mut resume = json!({"version":2,"cursor":meta["topemu/cursor"]});
        assert!(call(&mut server, "cdl.export", resume.clone()).is_err());
        resume["cursor"]["analysis_revision"] = "1".into();
        assert!(call(&mut server, "disasm.export", resume.clone()).is_err());
        resume["cursor"]["analysis_revision"] = "0".into();
        resume["cpu"] = "right".into();
        assert!(call(&mut server, "disasm.export", resume.clone()).is_err());
        resume.as_object_mut().unwrap().remove("cpu");
        call(&mut server, "cdl.stop", json!({})).unwrap();
        call(&mut server, "disasm.export", resume.clone()).unwrap();
        let args = if action == "session.load_rom" {
            json!({"path":"new"})
        } else {
            json!({})
        };
        call(&mut server, action, args).unwrap();
        call(&mut server, "cdl.start", json!({})).unwrap();
        call(&mut server, "cdl.get", json!({"version":2})).unwrap();
        assert!(
            call(&mut server, "disasm.export", resume).is_err(),
            "{action}"
        );
    }
}

#[test]
fn v2_cached_exports_refuse_revoked_access_and_invalid_selections() {
    let (mut server, controls) = capture();
    let before = controls.probes.load(Ordering::Relaxed);
    for args in [
        json!({"version":2,"limit":1025}),
        json!({"version":2,"limit":0}),
        json!({"version":2,"filter":{"store":6,"start":"1"}}),
        json!({"version":2,"filter":{"store":6,"generation":"01"}}),
        json!({"version":2,"format":"asm"}),
        json!({"version":2,"memory":"ROM"}),
        json!({"version":2,"max_regions":1}),
        json!({"version":9}),
    ] {
        assert!(call(&mut server, "disasm.export", args).is_err());
    }
    assert_eq!(controls.probes.load(Ordering::Relaxed), before);
    call(&mut server, "cdl.stop", json!({})).unwrap();
    for filter in [
        json!({"producer":7,"store":20}),
        json!({"producer":10}),
        json!({"store":20,"generation":"1"}),
        json!({"store":6,"start":"1","end":"8193"}),
    ] {
        assert!(call(&mut server, "cdl.get", json!({"version":2,"filter":filter})).is_err());
    }
    controls.access.lock().unwrap().take();
    for tool in ["cdl.get", "cdl.export", "disasm.export"] {
        assert!(
            call(&mut server, tool, json!({"version":2}))
                .unwrap_err()
                .contains("refused")
        );
    }
}

#[test]
fn v2_never_downgrades_and_legacy_probes_keep_v1() {
    let mut server = open();
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    call(&mut server, "cdl.stop", json!({})).unwrap();
    for tool in ["cdl.get", "cdl.export", "disasm.export"] {
        let default = call(&mut server, tool, json!({})).unwrap();
        assert_eq!(
            default,
            call(&mut server, tool, json!({"version":1})).unwrap()
        );
        assert!(call(&mut server, tool, json!({"version":2})).is_err());
        assert!(call(&mut server, tool, json!({"version":3})).is_err());
    }
}

#[test]
fn v2_only_probes_stop_and_report_status_without_masking_real_errors() {
    let (mut server, controls) = capture();
    *controls.summary_error.lock().unwrap() = Some(DebugError::Refused);
    assert!(
        call(&mut server, "cdl.stop", json!({}))
            .unwrap_err()
            .contains("refused")
    );
    *controls.summary_error.lock().unwrap() = Some(DebugError::Unsupported);
    let status = call(&mut server, "cdl.status", json!({})).unwrap();
    assert_eq!(status["running"], true);
    assert_eq!(status["code_bytes"], 2);
    let live = call(&mut server, "cdl.get", json!({"version":2})).unwrap();
    let before = controls.probes.load(Ordering::Relaxed);
    let stopped = call(&mut server, "cdl.stop", json!({})).unwrap();
    assert_eq!(stopped["running"], false);
    assert_eq!(stopped["memories"], status["memories"]);
    assert_eq!(
        call(&mut server, "cdl.get", json!({"version":2})).unwrap(),
        live
    );
    assert_eq!(call(&mut server, "cdl.stop", json!({})).unwrap(), stopped);
    assert_eq!(controls.probes.load(Ordering::Relaxed), before + 1);
    assert!(call(&mut server, "cdl.get", json!({})).is_err());
    controls.access.lock().unwrap().take();
    assert!(
        call(&mut server, "cdl.status", json!({}))
            .unwrap_err()
            .contains("refused")
    );
}

#[test]
fn v2_rejected_live_request_preserves_the_previous_cut_and_cursor() {
    let (mut server, _) = capture();
    let (first, meta) = page(
        &mut server,
        "disasm.export",
        &json!({"version":2,"limit":1}),
    );
    let resume = json!({"version":2,"cursor":meta["topemu/cursor"]});
    call(
        &mut server,
        "memory.write",
        json!({"address":4095,"bytes":"ff"}),
    )
    .unwrap();
    for invalid in [
        json!({"version":2,"cpu":"missing"}),
        json!({"version":2,"filter":{"producer":999}}),
        json!({"version":2,"filter":{"store":6,"generation":"2"}}),
        json!({"version":2,"filter":{"store":6,"start":"0","end":"9999"}}),
    ] {
        assert!(call(&mut server, "cdl.get", invalid).is_err());
        let next = call(&mut server, "disasm.export", resume.clone()).unwrap();
        assert_eq!(next["snapshot"], first["snapshot"]);
        assert_eq!(next["page"]["offset"], "1");
    }
    let fresh = call(&mut server, "disasm.export", json!({"version":2})).unwrap();
    assert_ne!(fresh["snapshot"]["id"], first["snapshot"]["id"]);
    assert_eq!(fresh["regions"][0]["text"], "ff");
    assert!(call(&mut server, "disasm.export", resume).is_err());
}

#[test]
fn bizhawk_gen_requires_an_md_profile_and_preserves_non_md_evidence() {
    let (mut server, _) = capture();
    let page = call(&mut server, "cdl.get", json!({"version":2})).unwrap();
    let args = json!({"version":2,"format":"bizhawk"});
    assert!(call(&mut server, "cdl.export", args.clone()).is_err());
    call(&mut server, "cdl.stop", json!({})).unwrap();
    assert!(call(&mut server, "cdl.export", args).is_err());
    assert_eq!(
        call(&mut server, "cdl.get", json!({"version":2})).unwrap(),
        page
    );
}

#[test]
fn mesen_export_reports_every_loss_and_leaves_the_lossless_export_alone() {
    let (mut server, controls) = capture();
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let lossless = call(&mut server, "cdl.export", json!({"version":2})).unwrap();
    let explicit = json!({"version":2,"format":"json"});
    assert_eq!(call(&mut server, "cdl.export", explicit).unwrap(), lossless);
    let before = controls.probes.load(Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("topemu-mesen-{}.cdl", std::process::id()));
    let args = json!({"version":2,"format":"mesen","path":path});
    let report = call(&mut server, "cdl.export", args.clone()).unwrap();
    let file = std::fs::read(&path).unwrap();
    assert_eq!(call(&mut server, "cdl.export", args).unwrap(), report);
    assert_eq!(std::fs::read(&path).unwrap(), file);
    std::fs::remove_file(path).unwrap();

    let mut memory = vec![0u8; 8192];
    memory[4095..4097].copy_from_slice(&[0x52, 0x71]);
    assert_eq!(&file[..5], b"CDLv2");
    assert_eq!(file[5..9], crc32fast::hash(&memory).to_le_bytes());
    let mut flags = vec![0u8; 8192];
    flags[4095..4097].copy_from_slice(&[1, 1]);
    assert_eq!(file[9..], flags);

    assert_eq!(report["schema"], "topemu.cdl-mesen/1");
    // The snapshot keeps the overflow and unavailable capture losses.
    assert_eq!(report["snapshot"], lossless["snapshot"]);
    assert_eq!(report["snapshot"]["complete"], false);
    assert_eq!(
        report["losses"],
        json!([
            {"detail":"logical","unit":"claim","count":"4"},
            {"detail":"modified_code","unit":"byte","count":"2"},
            {"detail":"observations","unit":"observation","count":"4"},
            {"detail":"operand","unit":"byte","count":"1"},
            {"detail":"producer","unit":"claim","count":"4"},
            {"detail":"shared_producers","unit":"byte","count":"2"},
            {"detail":"store","unit":"store","count":"1"},
            {"detail":"store_image","unit":"store","count":"1"},
            {"detail":"write","unit":"byte","count":"2"},
        ])
    );
    assert_eq!(
        call(&mut server, "cdl.export", json!({"version":2})).unwrap(),
        lossless
    );
    assert_eq!(controls.probes.load(Ordering::Relaxed), before);
}

#[test]
fn mesen_export_filters_claims_and_refuses_incompatible_arguments() {
    let (mut server, controls) = capture();
    let right = call(
        &mut server,
        "cdl.export",
        json!({"version":2,"format":"mesen","cpu":"right","filter":{"store":6}}),
    )
    .unwrap();
    assert_eq!(right["filter"], json!({"producer":9,"store":6}));
    assert_eq!(right["totals"]["code_bytes"], "0");
    assert_eq!(
        right["losses"],
        json!([
            {"detail":"logical","unit":"claim","count":"2"},
            {"detail":"modified_code","unit":"byte","count":"2"},
            {"detail":"observations","unit":"observation","count":"2"},
            {"detail":"producer","unit":"claim","count":"2"},
            {"detail":"store","unit":"store","count":"1"},
            {"detail":"unmarked","unit":"byte","count":"2"},
            {"detail":"write","unit":"byte","count":"2"},
        ])
    );
    let empty = call(
        &mut server,
        "cdl.export",
        json!({"version":2,"format":"mesen","filter":{"store":20}}),
    )
    .unwrap();
    assert_eq!(empty["file_bytes"], "9");
    assert_eq!(empty["layout"], json!([]));

    for (tool, args) in [
        ("cdl.export", json!({"format":"mesen"})),
        ("cdl.export", json!({"version":1,"format":"json"})),
        ("cdl.export", json!({"version":2,"format":"text"})),
        (
            "cdl.export",
            json!({"version":2,"format":"mesen","limit":1}),
        ),
        (
            "cdl.export",
            json!({"version":2,"format":"mesen","cursor":{}}),
        ),
        ("cdl.get", json!({"version":2,"format":"mesen"})),
        ("disasm.export", json!({"version":2,"format":"mesen"})),
    ] {
        assert!(
            call(&mut server, tool, args.clone()).is_err(),
            "{tool} {args}"
        );
    }
    controls.access.lock().unwrap().take();
    let refused = json!({"version":2,"format":"mesen"});
    assert!(
        call(&mut server, "cdl.export", refused)
            .unwrap_err()
            .contains("refused")
    );
}

#[test]
fn layout_export_is_deterministic_paginated_and_validates_filters() {
    let (mut server, controls) = capture();
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let before = controls.probes.load(Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("topemu-layout-{}.json", std::process::id()));
    let args = json!({"version":2,"format":"layout","path":path});
    let full = call(&mut server, "disasm.export", args.clone()).unwrap();
    let file_a = std::fs::read(&path).unwrap();
    assert_eq!(call(&mut server, "disasm.export", args).unwrap(), full);
    let file_b = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();

    assert_eq!(file_a, file_b);
    let manifest: Value = serde_json::from_slice(&file_a).unwrap();
    assert_eq!(manifest["schema"], "topemu.layout/1");
    assert_eq!(manifest["store"]["id"], 6);
    assert_eq!(manifest["store"]["byte_len"], "8192");
    assert_eq!(manifest["totals"]["total_bytes"], "8192");
    assert_eq!(manifest["totals"]["code_bytes"], "2");
    assert_eq!(manifest["totals"]["raw_fallback_bytes"], "8190");
    assert_eq!(manifest["totals"]["observed_bytes"], "2");
    assert_eq!(manifest["totals"]["unknown_bytes"], "8190");
    assert_eq!(manifest["totals"]["label_count"], "1");
    assert_eq!(manifest["spans"], full["spans"]);

    // Verify pagination yields the same complete span list.
    let (p1, meta1) = page(
        &mut server,
        "disasm.export",
        &json!({"version":2,"format":"layout","limit":1}),
    );
    let cursor1 = meta1["topemu/cursor"].clone();
    assert_eq!(p1["page"]["next"], "1");
    let (p2, meta2) = page(
        &mut server,
        "disasm.export",
        &json!({"version":2,"format":"layout","limit":1,"cursor":cursor1}),
    );
    let cursor2 = meta2["topemu/cursor"].clone();
    let (p3, meta3) = page(
        &mut server,
        "disasm.export",
        &json!({"version":2,"format":"layout","limit":1,"cursor":cursor2}),
    );
    assert!(meta3.get("topemu/cursor").is_none());
    let joined = json!([p1["spans"][0], p2["spans"][0], p3["spans"][0]]);
    assert_eq!(joined, manifest["spans"]);
    assert_eq!(controls.probes.load(Ordering::Relaxed), before);

    // Filtering by CPU keeps only that producer's observations.
    let right = call(
        &mut server,
        "disasm.export",
        json!({"version":2,"format":"layout","cpu":"right"}),
    )
    .unwrap();
    assert_eq!(right["totals"]["code_bytes"], "0");
    assert_eq!(right["totals"]["data_bytes"], "2");

    // Reject invalid combinations and revoked access.
    for (tool, args) in [
        ("disasm.export", json!({"format":"layout"})),
        ("disasm.export", json!({"version":1,"format":"layout"})),
        ("cdl.export", json!({"version":2,"format":"layout"})),
        ("cdl.get", json!({"version":2,"format":"layout"})),
        (
            "disasm.export",
            json!({"version":2,"format":"layout","filter":{"store":6,"start":"0","end":"4"}}),
        ),
        (
            "disasm.export",
            json!({"version":2,"format":"layout","filter":{"evidence":"observed"}}),
        ),
    ] {
        assert!(
            call(&mut server, tool, args.clone()).is_err(),
            "{tool} {args}"
        );
    }
    controls.access.lock().unwrap().take();
    assert!(
        call(
            &mut server,
            "disasm.export",
            json!({"version":2,"format":"layout"})
        )
        .unwrap_err()
        .contains("refused")
    );
}
