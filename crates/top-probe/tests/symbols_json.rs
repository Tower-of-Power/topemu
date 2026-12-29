// SPDX-License-Identifier: MPL-2.0
//! `topemu.symbols/1` round trips over synthetic windows.
use core::num::NonZeroU8;
use top_host_api::{
    AddressSpace,
    evidence::{
        ContinuitySegment, EvidencePlane, EvidenceView, LocationScope, OccurrenceId, PhysicalSpan,
        ProducerDescriptor, ProducerId, ProducerKind, StoreDescriptor, StoreId,
    },
};
use top_probe::symbols::{LabelKind, Provenance, QualifiedSymbols, SymbolFormat};

const PRODUCER: ProducerId = ProducerId(3);
const STORE: StoreId = StoreId(9);
const PRODUCERS: &[ProducerDescriptor] = &[ProducerDescriptor {
    id: PRODUCER,
    name: "word",
    kind: ProducerKind::Cpu { isa: "test" },
    source: None,
    space: AddressSpace(7),
    unit: NonZeroU8::new(2).unwrap(),
}];
const STORES: &[StoreDescriptor] = &[StoreDescriptor {
    id: STORE,
    name: "ram",
    byte_len: 0x1000,
}];
const PLANES: &[EvidencePlane] = &[EvidencePlane {
    producer: PRODUCER,
    store: STORE,
}];

fn window(physical: u64, ordinal: u64) -> LocationScope {
    EvidenceView::new(PRODUCERS, STORES, PLANES, &[], 0)
        .unwrap()
        .location_scope(
            PRODUCER,
            0x200,
            PhysicalSpan {
                store: STORE,
                start: physical,
                end: physical + 0x100,
            },
            OccurrenceId {
                segment: ContinuitySegment(u64::MAX),
                ordinal,
            },
        )
        .unwrap()
}

const DOCUMENT: &str = r#"{
  "schema": "topemu.symbols/1",
  "mapping": {"producer": 3, "store": 9, "space": 7, "bytes_per_unit": 2, "logical_start": "512", "physical_start": "256", "physical_end": "512", "segment": "18446744073709551615", "ordinal": "1"},
  "symbols": [
    {"address": "512", "name": "Zed", "origin": "a \"b\" \\ é", "provenance": "observed"},
    {"address": "512", "name": "Alpha", "origin": "scan", "provenance": "inferred"},
    {"address": "512", "name": "Alpha", "origin": "scan", "provenance": "unknown"},
    {"address": "639", "name": ".end", "origin": "me", "provenance": "user"}
  ],
  "sources": [
    {"address": "512", "file": "z.s", "line": 4294967295},
    {"address": "512", "file": "a.s", "line": 1},
    {"address": "600", "file": "a.s", "line": 1}
  ]
}
"#;

#[test]
fn a_document_round_trips_byte_for_byte() {
    let scope = window(0x100, 1);
    let mut index = QualifiedSymbols::default();
    assert_eq!(index.load_json(scope, DOCUMENT), Ok(4));
    assert_eq!(index.export_json(scope).as_deref(), Ok(DOCUMENT));
    let at = scope.at(0x200).unwrap();
    let claims: Vec<_> = index
        .aliases(at)
        .iter()
        .map(|label| (label.name.as_ref(), label.provenance))
        .collect();
    assert_eq!(
        claims,
        [
            ("Zed", Provenance::Observed),
            ("Alpha", Provenance::Inferred),
            ("Alpha", Provenance::Unknown),
        ]
    );
    assert_eq!(index.lookup("Alpha", Some(scope)), Some(at));
    let lines = index.source_lines(scope).unwrap();
    assert_eq!(lines.line_for(0x200), Some(("z.s", u32::MAX)));
    assert_eq!(lines.pcs_for("a.s", 1), [512, 600]);
}

#[test]
fn row_and_field_order_and_escapes_normalize() {
    let scope = window(0x100, 1);
    let mut index = QualifiedSymbols::default();
    let mapping = DOCUMENT
        .lines()
        .find_map(|line| line.trim().strip_prefix("\"mapping\": "))
        .unwrap();
    let text = format!(
        r#"{{"sources":[],"symbols":[
        {{"provenance":"user","origin":"\ud83d\ude00\u0041\/","name":"last","address":"600"}},
        {{"name":"b","address":"520","origin":"x","provenance":"user"}},
        {{"name":"a","address":"520","origin":"x","provenance":"user"}}
        ],"mapping":{mapping}"schema":"topemu.symbols/1"}}"#
    );
    assert_eq!(index.load_json(scope, &text), Ok(3));
    let out = index.export_json(scope).unwrap();
    let names: Vec<_> = out
        .lines()
        .filter_map(|line| line.split("\"name\": \"").nth(1)?.split('"').next())
        .collect();
    assert_eq!(names, ["b", "a", "last"]);
    assert!(out.contains("\"origin\": \"😀A/\""));
    assert!(out.ends_with("\"sources\": []\n}\n"));
    let mut again = QualifiedSymbols::default();
    again.load_json(scope, &out).unwrap();
    assert_eq!(again.export_json(scope), Ok(out));
}

#[test]
fn text_imports_export_only_their_own_window_and_tier() {
    let scope = window(0x100, 1);
    let other = window(0x200, 1);
    let mut index = QualifiedSymbols::default();
    assert!(index.export_json(scope).is_err());
    index.insert(
        scope.at(0x210).unwrap(),
        LabelKind::Documented,
        "port",
        "manual",
    );
    let nm = "0208 t late b.s:2\n0200 T Boot a.s:7\n0200 T Alias a.s:7";
    index.load(scope, SymbolFormat::Nm, "demo.nm", nm).unwrap();
    index
        .load(other, SymbolFormat::Map, "other.map", "200 Other")
        .unwrap();
    let out = index.export_json(scope).unwrap();
    assert!(!out.contains("port") && !out.contains("Other"));
    // Both aliases carry one source start.
    assert_eq!(out.matches("\"file\": \"a.s\"").count(), 1);
    assert_eq!(out.matches("\"provenance\": \"user\"").count(), 3);
    assert_eq!(index.load_json(scope, &out), Ok(3));
    assert_eq!(index.export_json(scope), Ok(out));
    assert_eq!(index.lookup("Other", None), other.at(0x200));
    assert_eq!(index.lookup("port", None), scope.at(0x210));
}

#[test]
fn any_invalid_part_preserves_every_binding() {
    let scope = window(0x100, 1);
    let mut index = QualifiedSymbols::default();
    index.load_json(scope, DOCUMENT).unwrap();
    let before = format!("{index:?}");
    let last = r#""address": "639", "name": ".end""#;
    let row = r#"{"address": "512", "file": "a.s", "line": 1}"#;
    for (from, to, why) in [
        ("symbols/1", "symbols/2", "unsupported"),
        (r#""ordinal": "1""#, r#""ordinal": "2""#, "another mapping"),
        (r#""space": 7"#, r#""space": 8"#, "another mapping"),
        (r#""store": 9"#, r#""store": 09"#, "32-bit"),
        (r#""store": 9"#, r#""store": 9.0"#, "expected"),
        (last, r#""address": "640", "name": "x""#, "symbols[3]"),
        (last, r#""address": "+639", "name": "x""#, "decimal"),
        (last, r#""address": "0639", "name": "x""#, "decimal"),
        (
            last,
            r#""address": "18446744073709551616", "name": "x""#,
            "decimal",
        ),
        (last, r#""address": "639", "name": "9x""#, "symbols[3]"),
        (last, r#""address": "639", "name": "\ud800""#, "surrogate"),
        (last, r#""address": "639", "name": "\é""#, "escape"),
        (last, r#""address": "639""#, "missing field `name`"),
        (
            last,
            r#""address": "639", "address": "639", "name": "x""#,
            "duplicate field",
        ),
        (
            last,
            r#""address": "639", "size": 1, "name": "x""#,
            "unknown field",
        ),
        (r#""me""#, r#""""#, "symbols[3]"),
        (r#""user""#, r#""static_reachable""#, "provenance"),
        (r#""unknown""#, r#""inferred""#, "duplicate symbol"),
        (
            row,
            r#"{"address": "512", "file": "z.s", "line": 4294967295}"#,
            "sources[0]: duplicate",
        ),
        (
            row,
            r#"{"address": "512", "file": "", "line": 1}"#,
            "sources[1]",
        ),
        (
            row,
            r#"{"address": "512", "file": "a.s", "line": 0}"#,
            "sources[1]",
        ),
        (
            row,
            r#"{"address": "511", "file": "a.s", "line": 1}"#,
            "sources[1]",
        ),
        ("  ]\n}\n", "  ]\n} x", "unexpected text"),
        ("  ]\n}\n", "  ,]\n}\n", "expected"),
        ("  ]\n}\n", "", "expected"),
    ] {
        assert_eq!(DOCUMENT.matches(from).count(), 1, "{from}");
        let error = index
            .load_json(scope, &DOCUMENT.replace(from, to))
            .unwrap_err();
        assert!(error.contains(why), "{to}: {error}");
        assert_eq!(format!("{index:?}"), before);
    }
    assert!(index.load_json(window(0x100, 2), DOCUMENT).is_err());
    assert!(index.load_json(window(0x200, 1), DOCUMENT).is_err());
    for end in DOCUMENT.char_indices().map(|(end, _)| end) {
        if end < DOCUMENT.len() - 1 {
            assert!(index.load_json(scope, &DOCUMENT[..end]).is_err());
        }
    }
    assert_eq!(format!("{index:?}"), before);
}

#[test]
fn mesen_imports_export_as_user_claims_without_losing_names() {
    let scope = window(0x100, 1);
    let mut index = QualifiedSymbols::default();
    index
        .load_mlb(scope, "Rom", "a.mlb", "Rom:100::only a comment")
        .unwrap();
    assert_eq!(index.mlb_only_rows(scope), 1);
    assert!(index.export_json(scope).unwrap_err().contains("unnamed"));
    let text = "Rom:0100:@Main:note\nRom:0102:Next\nRom:0110-0113:Table\n";
    index.load_mlb(scope, "Rom", "a.mlb", text).unwrap();
    let label = &index.aliases(scope.at(0x200).unwrap())[0];
    assert_eq!(label.provenance, Provenance::User);
    assert_eq!(index.mlb_only_rows(scope), 2);
    let out = index.export_json(scope).unwrap();
    // A rejected document keeps the comments and ranges too.
    assert!(index.load_json(window(0x100, 2), &out).is_err());
    assert!(index.load_json(scope, &out.replace("Table", "9x")).is_err());
    assert_eq!(index.export_mlb(scope, "Rom").unwrap().text, text);
    assert_eq!(index.load_json(scope, &out), Ok(3));
    assert_eq!(index.mlb_only_rows(scope), 0);
    assert_eq!(index.export_json(scope), Ok(out));
    let flat = index.export_mlb(scope, "Rom").unwrap();
    assert_eq!(flat.text, "Rom:0100:@Main\nRom:0102:Next\nRom:0110:Table\n");
    assert_eq!((flat.rows, flat.omitted), (3, 0));
}
