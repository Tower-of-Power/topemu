// SPDX-License-Identifier: MPL-2.0
use super::{BUS, CPU, Fake, call, open};
use crate::{LoadRequest, Machine, Opener, Server};
use core::num::NonZeroU8;
use serde_json::{Value, json};
use top_host_api::{
    DebugError, SourceId,
    evidence::{
        ContinuitySegment, EvidencePlane, EvidenceView, LocationScope, OccurrenceId,
        PhysicalEvidence, PhysicalSpan, ProducerDescriptor, ProducerId, ProducerKind,
        StoreDescriptor, StoreId,
    },
};

const PRODUCER: ProducerId = ProducerId(12);
const STORE: StoreId = StoreId(6);

impl PhysicalEvidence for Fake {
    fn read(&self) -> Result<EvidenceView<'_>, DebugError> {
        const CPUS: &[ProducerDescriptor] = &[ProducerDescriptor {
            id: PRODUCER,
            kind: ProducerKind::Cpu { isa: "68000" },
            source: Some(CPU),
            space: BUS,
            unit: NonZeroU8::MIN,
            name: "main",
        }];
        const STORES: &[StoreDescriptor] = &[StoreDescriptor {
            id: STORE,
            name: "program",
            byte_len: 512,
        }];
        const PLANES: &[EvidencePlane] = &[EvidencePlane {
            producer: PRODUCER,
            store: STORE,
        }];
        EvidenceView::new(CPUS, STORES, PLANES, &[], 0)
    }

    fn mapped_scope(&self, source: SourceId, logical: u64) -> Result<LocationScope, DebugError> {
        if source != CPU || logical >= 256 {
            return Err(DebugError::InvalidTarget);
        }
        let start = (self.fields % 2) * 256;
        self.read()?.location_scope(
            PRODUCER,
            0,
            PhysicalSpan {
                store: STORE,
                start,
                end: start + 256,
            },
            OccurrenceId {
                segment: ContinuitySegment(1),
                ordinal: 1 + self.fields / 2,
            },
        )
    }
}

fn scope() -> Value {
    json!({"producer":12, "store":6, "logical_start":0, "physical_start":0,
        "physical_end":"0x100", "segment":"1", "ordinal":"1"})
}

#[test]
fn symbols_load_is_transactional_and_does_not_move_the_cut() {
    let mut server = mapped_session();
    let before = call(&mut server, "run.status", json!({})).unwrap();
    let mut load = json!({"cpu":"m68k", "format":"nm", "scope":scope(), "origin":"app.nm",
        "input":"0020 T Entry main.s:9\n0020 t .alias"});
    assert_eq!(
        call(&mut server, "symbols.load", load.clone()).unwrap()["loaded"],
        2
    );
    let list = json!({"cpu":"m68k","address":"sym:.alias","scope":scope(),"count":1});
    let original = call(&mut server, "cpu.disassemble", list.clone()).unwrap();
    assert_eq!(original["instructions"][0]["label"], "Entry");
    assert_eq!(
        original["instructions"][0]["source"],
        json!({"file":"main.s","line":9})
    );
    load["input"] = json!("0020 T replacement new.s:10\n0022 T invalid bad:0");
    assert!(
        call(&mut server, "symbols.load", load.clone())
            .unwrap_err()
            .contains("app.nm:2")
    );
    load["input"] = json!("0020 T replacement");
    for key in ["cpu", "scope", "input", "format"] {
        let mut missing = load.clone();
        missing.as_object_mut().unwrap().remove(key);
        assert!(call(&mut server, "symbols.load", missing).is_err());
    }
    for (field, value) in [
        ("ordinal", json!("2")),
        ("physical_end", json!(255)),
        ("bank", json!(1)),
    ] {
        let mut wrong = load.clone();
        wrong["scope"][field] = value;
        assert!(call(&mut server, "symbols.load", wrong).is_err());
    }
    assert_eq!(
        call(&mut server, "cpu.disassemble", list.clone()).unwrap(),
        original
    );
    assert!(
        call(
            &mut server,
            "breakpoint.create",
            json!({"address":"sym:Entry"})
        )
        .is_err()
    );
    assert!(
        call(
            &mut server,
            "breakpoint.create",
            json!({"address":32,"condition":"pc == sym:Entry"})
        )
        .is_err()
    );
    assert_eq!(call(&mut server, "run.status", json!({})).unwrap(), before);
    call(&mut server, "symbols.load", load).unwrap();
    assert!(call(&mut server, "cpu.disassemble", list).is_err());
}

#[test]
fn symbols_reject_wrong_processor_bank_and_reused_pc_after_reload() {
    let mut server = mapped_session();
    let mut load = json!({"cpu":"mcd-m68k", "format":"map", "scope":scope(), "input":"20 Entry"});
    assert!(
        call(&mut server, "symbols.load", load.clone())
            .unwrap_err()
            .contains("CPU")
    );
    load["cpu"] = json!("m68k");
    call(&mut server, "symbols.load", load.clone()).unwrap();
    let list = json!({"cpu":"m68k", "scope":scope(), "address":"sym:Entry", "count":1});
    for _ in 0..2 {
        call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
        assert!(
            call(&mut server, "symbols.load", load.clone())
                .unwrap_err()
                .contains("stale")
        );
        assert!(
            call(&mut server, "cpu.disassemble", list.clone())
                .unwrap_err()
                .contains("stale")
        );
    }
    call(&mut server, "session.reset", json!({})).unwrap();
    assert!(
        call(&mut server, "cpu.disassemble", list)
            .unwrap_err()
            .contains("Unknown")
    );
}

struct ListingFixture;

impl Opener for ListingFixture {
    fn open(&mut self, _: &LoadRequest) -> crate::Result<Box<dyn Machine>> {
        let mut machine = Fake::new();
        machine.symbol_fixture = true;
        // A second CPU sharing the same decoder and space still cannot
        // claim the first CPU's mapping.
        machine.cpus.push(top_host_api::DebugCpu {
            name: "Sub 68000",
            source: SourceId(8),
            ..machine.cpus[0]
        });
        Ok(Box::new(machine))
    }
}

fn mapped_session() -> Server {
    let mut server = Server::new(Box::new(ListingFixture));
    call(&mut server, "session.load_rom", json!({"path":"cart"})).unwrap();
    server
}

#[test]
fn scoped_listing_never_borrows_flat_names_or_targets() {
    let mut server = mapped_session();
    let load = json!({"cpu":"68000","format":"map","input":"fe End","scope":scope()});
    let result = call(&mut server, "symbols.load", load).unwrap();
    assert_eq!(result["cpu"], "m68k");
    let mut list = json!({"cpu":"m68k","address":252,"count":3});
    let flat = call(&mut server, "cpu.disassemble", list.clone()).unwrap();
    assert_eq!(flat["instructions"][0]["label"], "PreviousBank");
    assert_eq!(flat["instructions"][0]["target"], "OldTarget");
    list["scope"] = scope();
    let scoped = call(&mut server, "cpu.disassemble", list.clone()).unwrap();
    let rows = scoped["instructions"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows[0]["label"].is_null());
    assert_eq!(rows[1]["label"], "End");
    assert!(rows[2]["label"].is_null());
    assert!(rows.iter().all(|row| row["target"].is_null()));
    for address in [json!("PreviousBank"), json!(256)] {
        list["address"] = address;
        assert!(call(&mut server, "cpu.disassemble", list.clone()).is_err());
    }
    list["address"] = json!(" sym:End ");
    let named = call(&mut server, "cpu.disassemble", list.clone()).unwrap();
    assert_eq!(named["instructions"][0]["address"], 254);
    call(&mut server, "state.save", json!({})).unwrap();
    call(&mut server, "state.load", json!({})).unwrap();
    assert!(call(&mut server, "cpu.disassemble", list).is_err());
}

#[test]
fn symbols_require_a_probe_with_mapping_evidence() {
    let mut server = open();
    let load = json!({"cpu":"m68k","format":"map","input":"20 Entry","scope":scope()});
    assert!(
        call(&mut server, "symbols.load", load)
            .unwrap_err()
            .contains("cannot guard")
    );
}

#[test]
fn mlb_symbols_round_trip_without_moving_the_cut() {
    let mut server = mapped_session();
    let before = call(&mut server, "run.status", json!({})).unwrap();
    let text = "MdPrgRom:0020:Entry:Power-on: start\\nsecond\nMdPrgRom:0030-003F:Table\n";
    let mut load = json!({"cpu":"m68k", "format":"mlb", "space":"MdPrgRom", "scope":scope(),
        "origin":"app.mlb", "input":format!("MdRam:0:Other\n{text}")});
    let loaded = call(&mut server, "symbols.load", load.clone()).unwrap();
    assert_eq!(
        (&loaded["loaded"], &loaded["skipped"]),
        (&json!(2), &json!(1))
    );
    let list = json!({"cpu":"m68k","address":"sym:Entry","scope":scope(),"count":1});
    let listed = call(&mut server, "cpu.disassemble", list).unwrap();
    assert_eq!(listed["instructions"][0]["label"], "Entry");

    let export = json!({"cpu":"m68k", "format":"mlb", "space":"MdPrgRom", "scope":scope()});
    let output = call(&mut server, "symbols.export", export.clone()).unwrap();
    assert_eq!(output["text"], text);
    assert_eq!(
        (&output["rows"], &output["omitted"]),
        (&json!(2), &json!(0))
    );
    load["input"] = json!("MdPrgRom:0:New\nMdPrgRom:nope:Bad");
    assert!(
        call(&mut server, "symbols.load", load.clone())
            .unwrap_err()
            .contains("app.mlb:2")
    );
    assert_eq!(
        call(&mut server, "symbols.export", export.clone()).unwrap(),
        output
    );
    assert_eq!(call(&mut server, "run.status", json!({})).unwrap(), before);

    load.as_object_mut().unwrap().remove("space");
    assert!(call(&mut server, "symbols.load", load.clone()).is_err());
    load["space"] = json!("MdPrgRom");
    load["format"] = json!("nm");
    assert!(call(&mut server, "symbols.load", load).is_err());
    for (key, value) in [("format", json!("nm")), ("space", json!("a:b"))] {
        let mut wrong = export.clone();
        wrong[key] = value;
        assert!(call(&mut server, "symbols.export", wrong).is_err());
    }
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    assert!(
        call(&mut server, "symbols.export", export)
            .unwrap_err()
            .contains("stale")
    );
}
