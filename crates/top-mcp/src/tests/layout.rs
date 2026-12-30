// SPDX-License-Identifier: MPL-2.0
//! Hand-made projection tests for `topemu.layout/1` in `top-mcp`.

use std::sync::Arc;

use serde_json::{Value, json};
use top_host_api::{
    CdlFlags,
    evidence::{EvidenceImage, ProducerId, StoreDescriptor, StoreId},
};
use top_probe::layout::{crc32, crc32_hex, sha256_hex};

use crate::layout::{ByteClaim, SCHEMA, build, export_page};

const ROM: StoreDescriptor = StoreDescriptor {
    id: StoreId(3),
    name: "rom",
    byte_len: 12,
};

fn image(bytes: &[u8], labels: Vec<(u64, String)>) -> EvidenceImage {
    EvidenceImage {
        store: ROM.id,
        generation: 7,
        writable: false,
        bytes: bytes.into(),
        labels: Arc::from(labels),
    }
}

#[test]
fn probe_crc32_matches_crc32fast() {
    let samples: [&[u8]; 3] = [
        b"",
        b"123456789",
        b"topemu layout manifest verification bytes",
    ];
    for sample in samples {
        assert_eq!(crc32(sample), crc32fast::hash(sample));
    }
}

#[test]
fn empty_claims_yield_single_unknown_fallback_span() {
    let bytes = [0u8; 12];
    let img = image(&bytes, vec![(4, "mid".to_owned())]);
    let built = build(&ROM, &img, [], None).unwrap();
    assert_eq!(built.spans().len(), 1);
    let span = &built.spans()[0];
    assert_eq!((span.start(), span.end()), (0, 12));
    assert_eq!(span.kind().as_str(), "raw_fallback");
    assert_eq!(span.provenance(), top_probe::symbols::Provenance::Unknown);
    assert_eq!(span.labels().len(), 1);
    assert_eq!(span.labels()[0].offset, 4);
    assert_eq!(span.labels()[0].name, "mid");
    assert_eq!(
        span.labels()[0].provenance,
        top_probe::symbols::Provenance::Unknown
    );
    assert!(built.verify_image(&bytes).is_ok());
}

#[test]
fn claims_coalesce_code_over_data_and_clear_shared_producer() {
    let bytes = [
        0x4e, 0x71, 0x4e, 0x75, 0x01, 0x02, 0x03, 0x04, 0xaa, 0xbb, 0xcc, 0xdd,
    ];
    let img = image(&bytes, vec![(2, "entry".to_owned()), (6, "tbl".to_owned())]);
    let claims = [
        // Bytes 2..4 executed by producer 7, word 1 lanes 0 and 1.
        ByteClaim {
            producer: ProducerId(7),
            start: 2,
            logical: Some((1, 1, 0)),
            flags: CdlFlags::CODE,
        },
        ByteClaim {
            producer: ProducerId(7),
            start: 3,
            logical: Some((1, 1, 1)),
            flags: CdlFlags::OPERAND | CdlFlags::DATA_READ,
        },
        // Bytes 6..8 read by two different producers -> shared (producer cleared).
        ByteClaim {
            producer: ProducerId(7),
            start: 6,
            logical: Some((1, 3, 0)),
            flags: CdlFlags::DATA_READ,
        },
        ByteClaim {
            producer: ProducerId(9),
            start: 6,
            logical: Some((2, 9, 0)),
            flags: CdlFlags::DATA_WRITE,
        },
        ByteClaim {
            producer: ProducerId(9),
            start: 7,
            logical: Some((2, 9, 1)),
            flags: CdlFlags::DATA_READ,
        },
    ];
    let built = build(&ROM, &img, claims, None).unwrap();
    let manifest: Value = serde_json::from_str(&built.manifest_json().unwrap()).unwrap();
    assert_eq!(manifest["schema"], SCHEMA);
    assert_eq!(
        manifest["digests"],
        json!({
            "sha256": sha256_hex(&built.digests().sha256),
            "crc32": crc32_hex(built.digests().crc32),
        })
    );
    let spans = manifest["spans"].as_array().unwrap();
    assert_eq!(spans.len(), 6);
    assert_eq!(spans[0]["kind"], "raw_fallback");
    assert_eq!(spans[1]["start"], "2");
    assert_eq!(spans[1]["end"], "4");
    assert_eq!(spans[1]["kind"], "code");
    assert_eq!(spans[1]["provenance"], "observed");
    assert_eq!(spans[1]["producer"], 7);
    assert_eq!(spans[1]["logical_start"], "1");
    assert_eq!(spans[1]["labels"][0]["name"], "entry");
    assert_eq!(spans[3]["start"], "6");
    assert_eq!(spans[3]["end"], "7");
    assert_eq!(spans[3]["kind"], "data");
    assert!(spans[3].get("producer").is_none());
    assert!(spans[3].get("logical_start").is_none());
    assert_eq!(spans[4]["start"], "7");
    assert_eq!(spans[4]["end"], "8");
    assert_eq!(spans[4]["producer"], 9);

    // Paging matches the manifest spans byte-for-byte.
    let snapshot = json!({"id": "s-1"});
    let first = export_page(&built, &snapshot, &json!({}), None, 2).unwrap();
    let cursor = first.meta.as_ref().unwrap()["topemu/cursor"].clone();
    assert_eq!(first.value["page"]["next"], "2");
    assert_eq!(first.value["spans"].as_array().unwrap().len(), 2);

    let second = export_page(&built, &snapshot, &json!({}), Some(&cursor), 10).unwrap();
    assert!(second.value["page"].get("next").is_none());
    assert_eq!(second.value["spans"].as_array().unwrap().len(), 4);

    // Mismatched cursor is rejected.
    assert!(export_page(&built, &json!({"id": "s-2"}), &json!({}), Some(&cursor), 10).is_err());
}

#[test]
fn build_rejects_mismatched_length_and_out_of_bounds_claims() {
    let short = image(&[0u8; 4], vec![]);
    assert!(build(&ROM, &short, [], None).is_err());

    let bytes = [0u8; 12];
    let img = image(&bytes, vec![]);
    let oob = [ByteClaim {
        producer: ProducerId(7),
        start: 12,
        logical: None,
        flags: CdlFlags::CODE,
    }];
    assert!(build(&ROM, &img, oob, None).is_err());
}

#[test]
fn vasm_resume_within_a_large_span_respects_the_json_budget() {
    use top_probe::vasm::{Dialect, Source};
    let bytes = vec![0x80; 16 * 1024];
    let img = image(&bytes, vec![]);
    let store = StoreDescriptor {
        byte_len: bytes.len() as u64,
        ..ROM
    };
    let built = build(&store, &img, [], None).unwrap();
    let source = Source::new(&built, &bytes, Dialect::Z80Std).unwrap();
    let snapshot = json!({"id":"s-1", "metadata":"x".repeat(140_000)});
    let filter = json!({"store":3});
    let first = crate::layout::source_page(&source, &snapshot, &filter, None, 1024).unwrap();
    assert!(first.value.to_string().len() <= 256 * 1024);
    let meta = first.meta.unwrap();
    let cursor = meta.get("topemu/cursor").unwrap();
    assert_eq!(cursor["offset"], first.value["page"]["next"]);
    let second =
        crate::layout::source_page(&source, &snapshot, &filter, Some(cursor), 1024).unwrap();
    assert_eq!(second.value["page"]["offset"], cursor["offset"]);
    assert!(second.value["page"].get("next").is_none());
    let joined = [
        first.value["source"].as_str().unwrap(),
        second.value["source"].as_str().unwrap(),
    ]
    .concat();
    assert_eq!(
        joined.as_bytes(),
        crate::layout::source_file(&source).unwrap()
    );
    assert!(
        crate::layout::source_page(&source, &snapshot, &json!({}), Some(cursor), 1024).is_err()
    );
    assert!(export_page(&built, &snapshot, &filter, Some(cursor), 1024).is_err());
}
