// SPDX-License-Identifier: MPL-2.0
use super::{BUS, CPU, Fake, call, interchange::shape, open};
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

const CDL: &str = include_str!("../../../../docs/tools/cdl-v2.schema.json");
const SYMBOLS: &str = include_str!("../../../../docs/tools/symbols-v1.schema.json");

fn document() -> Value {
    json!({
        "schema": "topemu.symbols/1",
        "mapping": {"producer":12, "store":6, "space":BUS.0, "bytes_per_unit":1,
            "logical_start":"0", "physical_start":"0", "physical_end":"256",
            "segment":"1", "ordinal":"1"},
        "symbols": [
            {"address":"32", "name":"Entry", "origin":"app.nm", "provenance":"observed"},
            {"address":"32", "name":".alias", "origin":"notes \"é\"", "provenance":"user"},
            {"address":"34", "name":"guess", "origin":"scan", "provenance":"inferred"},
            {"address":"40", "name":"$blob", "origin":"scan", "provenance":"unknown"}
        ],
        "sources": [{"address":"32", "file":"src/main file.s", "line":9}]
    })
}

pub(super) fn conforms(document: &Value) -> bool {
    let cdl: Value = serde_json::from_str(CDL).unwrap();
    let symbols: Value = serde_json::from_str(SYMBOLS).unwrap();
    shape(&symbols, &cdl, &symbols, document).is_ok()
}

#[test]
fn symbols_json_round_trips_and_conforms_to_the_schema() {
    let mut server = mapped_session();
    let before = call(&mut server, "run.status", json!({})).unwrap();
    let export = json!({"cpu":"m68k", "scope":scope()});
    assert!(
        call(&mut server, "symbols.export", export.clone())
            .unwrap_err()
            .contains("no symbols loaded")
    );
    let doc = document();
    assert!(conforms(&doc));
    let mut load = json!({"cpu":"m68k", "format":"json", "scope":scope(),
        "input":doc.to_string()});
    let loaded = call(&mut server, "symbols.load", load.clone()).unwrap();
    assert_eq!(loaded["loaded"], 4);
    let first = call(&mut server, "symbols.export", export.clone()).unwrap();
    let text = first["document"].as_str().unwrap();
    assert_eq!(serde_json::from_str::<Value>(text).unwrap(), doc);
    load["input"] = text.into();
    call(&mut server, "symbols.load", load.clone()).unwrap();
    assert_eq!(
        call(&mut server, "symbols.export", export.clone()).unwrap(),
        first
    );
    load["origin"] = json!("other");
    assert!(call(&mut server, "symbols.load", load.clone()).is_err());

    // Text imports reach the same document.
    load["format"] = json!("nm");
    load["origin"] = json!("app.nm");
    load["input"] = json!("0022 T Later\n0020 T Entry main.s:9");
    call(&mut server, "symbols.load", load).unwrap();
    let exported = call(&mut server, "symbols.export", export.clone()).unwrap();
    let doc: Value = serde_json::from_str(exported["document"].as_str().unwrap()).unwrap();
    assert!(conforms(&doc));
    assert_eq!(
        doc["symbols"],
        json!([
            {"address":"32", "name":"Entry", "origin":"app.nm", "provenance":"user"},
            {"address":"34", "name":"Later", "origin":"app.nm", "provenance":"user"}
        ])
    );
    assert_eq!(
        doc["sources"],
        json!([{"address":"32", "file":"main.s", "line":9}])
    );
    assert_eq!(call(&mut server, "run.status", json!({})).unwrap(), before);

    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    assert!(
        call(&mut server, "symbols.export", export)
            .unwrap_err()
            .contains("stale")
    );
}

#[test]
fn invalid_symbol_documents_fail_the_schema_and_change_nothing() {
    let mut server = mapped_session();
    let mut load = json!({"cpu":"m68k", "format":"json", "scope":scope(),
        "input":document().to_string()});
    call(&mut server, "symbols.load", load.clone()).unwrap();
    let export = json!({"cpu":"m68k", "scope":scope()});
    let before = call(&mut server, "symbols.export", export.clone()).unwrap();
    for (pointer, value) in [
        ("/schema", json!("topemu.symbols/2")),
        ("/mapping/ordinal", json!(1)),
        ("/mapping/producer", json!(65536)),
        ("/symbols", json!([])),
        ("/symbols/3/address", json!("040")),
        ("/symbols/3/name", json!(".")),
        ("/symbols/3/name", json!("two words")),
        ("/symbols/3/origin", json!("")),
        ("/symbols/3/provenance", json!("static_reachable")),
        ("/sources/0/file", json!("a\nb")),
        ("/sources/0/line", json!(0)),
        ("/sources/0", json!({"address":"32", "file":"main.s"})),
    ] {
        let mut doc = document();
        *doc.pointer_mut(pointer).unwrap() = value;
        assert!(!conforms(&doc), "{pointer}");
        load["input"] = doc.to_string().into();
        assert!(
            call(&mut server, "symbols.load", load.clone()).is_err(),
            "{pointer}"
        );
        assert_eq!(
            call(&mut server, "symbols.export", export.clone()).unwrap(),
            before
        );
    }
}

#[test]
fn json_and_mlb_exports_share_one_import() {
    let mut server = mapped_session();
    let mut load = json!({"cpu":"m68k", "format":"mlb", "space":"MdPrgRom", "scope":scope(),
        "input":"MdPrgRom:0020:@Entry:note\nMdPrgRom:0030-003F:Table\nMdPrgRom:0040:Plain\n"});
    call(&mut server, "symbols.load", load.clone()).unwrap();
    let json_export = json!({"cpu":"m68k", "scope":scope()});
    let exported = call(&mut server, "symbols.export", json_export.clone()).unwrap();
    // JSON holds neither the comment nor the range.
    assert_eq!(exported["omitted"], 2);
    let doc: Value = serde_json::from_str(exported["document"].as_str().unwrap()).unwrap();
    assert!(conforms(&doc));
    assert_eq!(
        doc["symbols"][0],
        json!({"address":"32", "name":"@Entry", "origin":"inline", "provenance":"user"})
    );
    let mlb_export = json!({"cpu":"m68k", "format":"mlb", "space":"MdPrgRom", "scope":scope()});
    for (export, key, value) in [
        (&json_export, "space", "MdPrgRom"),
        (&mlb_export, "path", "unused.mlb"),
    ] {
        let mut wrong = export.clone();
        wrong[key] = value.into();
        assert!(call(&mut server, "symbols.export", wrong).is_err());
    }

    load["format"] = json!("json");
    load["input"] = exported["document"].clone();
    assert!(call(&mut server, "symbols.load", load.clone()).is_err());
    load.as_object_mut().unwrap().remove("space");
    assert_eq!(
        call(&mut server, "symbols.load", load).unwrap()["loaded"],
        3
    );
    let again = call(&mut server, "symbols.export", json_export).unwrap();
    assert_eq!(again["document"], exported["document"]);
    assert_eq!(again["omitted"], 0);
    let output = call(&mut server, "symbols.export", mlb_export).unwrap();
    assert_eq!(
        output["text"],
        "MdPrgRom:0020:@Entry\nMdPrgRom:0030:Table\nMdPrgRom:0040:Plain\n"
    );
}

#[test]
fn neo_annotations_preserve_scoped_provenance_separately_from_base_inference() {
    use top_probe::{
        neogeo::{Reference, Site},
        symbols::QualifiedSymbols,
    };

    let mapping = Fake::new().mapped_scope(CPU, 0).unwrap();
    let mut symbols = QualifiedSymbols::default();
    symbols.load_json(mapping, &document().to_string()).unwrap();
    let operand = |address| {
        (
            Reference {
                site: Site::Memory,
                address,
                base: Some(5),
                builtin: Some("Default"),
            },
            Some("Unscoped".into()),
        )
    };
    let rows = crate::neo_annotations::json_rows(
        &[operand(32), operand(34), operand(35), operand(256)],
        |_| Some(mapping),
        &symbols,
    );
    assert_eq!(rows[0]["name"], "Entry");
    assert_eq!(rows[0]["symbol_provenance"], "observed");
    assert_eq!(rows[0]["resolution"], "inferred");
    assert_eq!(rows[1]["symbol_provenance"], "inferred");
    assert_eq!(rows[2]["origin"], "builtin");
    assert_eq!(rows[3]["origin"], "builtin");
}
