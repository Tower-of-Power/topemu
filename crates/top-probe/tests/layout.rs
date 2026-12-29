// SPDX-License-Identifier: MPL-2.0
//! Unit tests for immutable source layouts and deterministic placement
//! manifests (`RE-CORE-15`).

use top_host_api::evidence::{ProducerId, StoreId};
use top_probe::{
    layout::{
        AttachedComment, AttachedLabel, DataType, Digests, LayoutError, SCHEMA, SourceLayout,
        SpanKind, SpanSpec, StoreIdentity, crc32, crc32_hex, sha256_hex,
    },
    symbols::Provenance,
};

fn identity(name: &str, generation: u64, byte_len: u64) -> StoreIdentity {
    StoreIdentity {
        store: StoreId(6),
        name: name.to_owned(),
        generation,
        byte_len,
    }
}

fn full_spans() -> Vec<SpanSpec> {
    let mut code = SpanSpec::new(0, 4, SpanKind::Code, Provenance::Observed);
    code.producer = Some(ProducerId(7));
    code.logical_start = Some(0x20);
    code.align = Some(2);
    code.labels.push(AttachedLabel {
        offset: 0,
        name: "entry".to_owned(),
        provenance: Provenance::User,
        producer: Some(ProducerId(7)),
        logical_address: Some(0x20),
        origin: Some("demo.nm".to_owned()),
    });
    code.labels.push(AttachedLabel {
        offset: 2,
        name: "inner".to_owned(),
        provenance: Provenance::Inferred,
        producer: Some(ProducerId(7)),
        logical_address: Some(0x21),
        origin: None,
    });
    code.comments.push(AttachedComment {
        offset: 0,
        text: "line1\n\"quoted\"\\tail".to_owned(),
        provenance: Provenance::User,
    });

    let mut typed = SpanSpec::new(4, 8, SpanKind::TypedData, Provenance::Inferred);
    typed.data_type = Some(DataType::Word);
    typed.align = Some(4);

    let data = SpanSpec::new(8, 10, SpanKind::Data, Provenance::User);
    let fallback = SpanSpec::new(10, 14, SpanKind::RawFallback, Provenance::Unknown);
    let padding = SpanSpec::new(14, 16, SpanKind::Padding, Provenance::Unknown);

    vec![code, typed, data, fallback, padding]
}

#[test]
fn crc32_matches_standard_check_value() {
    assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    assert_eq!(crc32_hex(crc32(b"123456789")), "cbf43926");
    assert_eq!(crc32(b""), 0);
}

#[test]
fn gapless_partition_covers_image_and_is_byte_for_byte_deterministic() {
    let image: [u8; 16] = [
        0x4e, 0x71, 0x4e, 0x75, 0x00, 0x01, 0x00, 0x02, 0xaa, 0xbb, 0xde, 0xad, 0xbe, 0xef, 0xff,
        0xff,
    ];
    let first = SourceLayout::new(identity("rom", u64::MAX, 16), &image, full_spans()).unwrap();
    let mut reversed = full_spans();
    reversed.reverse();
    let second = SourceLayout::new(identity("rom", u64::MAX, 16), &image, reversed).unwrap();

    assert_eq!(first, second);
    let manifest_a = first.manifest_json().unwrap();
    let manifest_b = second.manifest_json().unwrap();
    assert_eq!(manifest_a, manifest_b);

    let totals = first.totals();
    assert_eq!(totals.span_count, 5);
    assert_eq!(totals.total_bytes, 16);
    assert_eq!(totals.code_bytes, 4);
    assert_eq!(totals.typed_data_bytes, 4);
    assert_eq!(totals.data_bytes, 2);
    assert_eq!(totals.raw_fallback_bytes, 4);
    assert_eq!(totals.padding_bytes, 2);
    assert_eq!(totals.observed_bytes, 4);
    assert_eq!(totals.inferred_bytes, 4);
    assert_eq!(totals.user_bytes, 2);
    assert_eq!(totals.unknown_bytes, 6);
    assert_eq!(totals.label_count, 2);
    assert_eq!(totals.comment_count, 1);

    let expected_digests = Digests::compute(&image);
    assert_eq!(first.digests(), expected_digests);
    assert!(manifest_a.contains(&format!("\"schema\":\"{SCHEMA}\"")));
    assert!(manifest_a.contains("\"generation\":\"18446744073709551615\""));
    assert!(manifest_a.contains(&sha256_hex(&expected_digests.sha256)));
    assert!(manifest_a.contains(&crc32_hex(expected_digests.crc32)));
    assert!(
        manifest_a
            .contains("\"kind\":\"typed_data\",\"provenance\":\"inferred\",\"data_type\":\"word\"")
    );
    assert!(manifest_a.contains("\"text\":\"line1\\n\\\"quoted\\\"\\\\tail\""));
    assert!(manifest_a.contains("\"name\":\"entry\",\"provenance\":\"user\",\"producer\":7,\"logical_address\":\"32\",\"origin\":\"demo.nm\""));

    assert_eq!(first.find_span(0).unwrap().kind(), SpanKind::Code);
    assert_eq!(
        first.find_span(5).unwrap().data_type(),
        Some(DataType::Word)
    );
    assert_eq!(first.find_span(9).unwrap().provenance(), Provenance::User);
    assert_eq!(first.find_span(11).unwrap().kind(), SpanKind::RawFallback);
    assert_eq!(first.find_span(15).unwrap().kind(), SpanKind::Padding);
    assert!(first.find_span(16).is_none());
}

#[test]
fn verify_image_accepts_exact_match_and_rejects_changes() {
    let image = [1u8, 2, 3, 4, 5, 6, 7, 8];
    let layout = SourceLayout::new(
        identity("ram", 1, 8),
        &image,
        vec![
            SpanSpec::new(0, 4, SpanKind::Code, Provenance::Observed),
            SpanSpec::new(4, 8, SpanKind::RawFallback, Provenance::Unknown),
        ],
    )
    .unwrap();
    assert!(layout.verify_image(&image).is_ok());

    let mut flipped = image;
    flipped[6] ^= 0x01;
    assert!(matches!(
        layout.verify_image(&flipped),
        Err(LayoutError::VerificationFailed(_))
    ));
    assert!(matches!(
        layout.verify_image(&image[..7]),
        Err(LayoutError::VerificationFailed(_))
    ));
}

#[test]
fn strict_constructor_rejects_overlaps_gaps_bounds_and_mismatched_lengths() {
    let image = [0u8; 8];

    // Overlap
    assert!(matches!(
        SourceLayout::new(
            identity("rom", 0, 8),
            &image,
            vec![
                SpanSpec::new(0, 5, SpanKind::Code, Provenance::Observed),
                SpanSpec::new(4, 8, SpanKind::Data, Provenance::Observed),
            ],
        ),
        Err(LayoutError::OverlappingSpans { .. })
    ));

    // Leading gap
    assert_eq!(
        SourceLayout::new(
            identity("rom", 0, 8),
            &image,
            vec![SpanSpec::new(2, 8, SpanKind::Code, Provenance::Observed)],
        ),
        Err(LayoutError::Gap { start: 0, end: 2 })
    );

    // Middle gap
    assert_eq!(
        SourceLayout::new(
            identity("rom", 0, 8),
            &image,
            vec![
                SpanSpec::new(0, 3, SpanKind::Code, Provenance::Observed),
                SpanSpec::new(5, 8, SpanKind::Data, Provenance::Observed),
            ],
        ),
        Err(LayoutError::Gap { start: 3, end: 5 })
    );

    // Trailing gap
    assert_eq!(
        SourceLayout::new(
            identity("rom", 0, 8),
            &image,
            vec![SpanSpec::new(0, 6, SpanKind::Code, Provenance::Observed)],
        ),
        Err(LayoutError::Gap { start: 6, end: 8 })
    );

    // Empty spans
    assert_eq!(
        SourceLayout::new(identity("rom", 0, 8), &image, Vec::new()),
        Err(LayoutError::Gap { start: 0, end: 8 })
    );

    // Out of bounds
    assert_eq!(
        SourceLayout::new(
            identity("rom", 0, 8),
            &image,
            vec![SpanSpec::new(0, 9, SpanKind::Code, Provenance::Observed)],
        ),
        Err(LayoutError::OutOfBounds {
            start: 0,
            end: 9,
            image_len: 8,
        })
    );

    // Empty/inverted span
    assert_eq!(
        SourceLayout::new(
            identity("rom", 0, 8),
            &image,
            vec![SpanSpec::new(4, 4, SpanKind::Code, Provenance::Observed)],
        ),
        Err(LayoutError::EmptyOrInvertedSpan { start: 4, end: 4 })
    );

    // Mismatched image length
    assert!(matches!(
        SourceLayout::new(
            identity("rom", 0, 9),
            &image,
            vec![SpanSpec::new(0, 9, SpanKind::Code, Provenance::Observed)],
        ),
        Err(LayoutError::InvalidIdentity(_))
    ));

    // Zero-length store
    assert!(matches!(
        SourceLayout::new(identity("rom", 0, 0), &[], Vec::new()),
        Err(LayoutError::InvalidIdentity(_))
    ));
}

#[test]
fn validation_rejects_bad_alignment_data_type_and_out_of_span_annotations() {
    let image = [0u8; 8];

    let mut bad_align = SpanSpec::new(1, 8, SpanKind::Code, Provenance::Observed);
    bad_align.align = Some(2);
    assert_eq!(
        SourceLayout::new(
            identity("rom", 0, 8),
            &image,
            vec![
                SpanSpec::new(0, 1, SpanKind::Padding, Provenance::Unknown),
                bad_align,
            ],
        ),
        Err(LayoutError::InvalidAlignment { start: 1, align: 2 })
    );

    let mut non_pow2 = SpanSpec::new(0, 8, SpanKind::Code, Provenance::Observed);
    non_pow2.align = Some(3);
    assert_eq!(
        SourceLayout::new(identity("rom", 0, 8), &image, vec![non_pow2]),
        Err(LayoutError::InvalidAlignment { start: 0, align: 3 })
    );

    let mut bad_type = SpanSpec::new(0, 8, SpanKind::Code, Provenance::Observed);
    bad_type.data_type = Some(DataType::Long);
    assert_eq!(
        SourceLayout::new(identity("rom", 0, 8), &image, vec![bad_type]),
        Err(LayoutError::InvalidDataType { start: 0, end: 8 })
    );

    let mut bad_label = SpanSpec::new(0, 4, SpanKind::Code, Provenance::Observed);
    bad_label.labels.push(AttachedLabel {
        offset: 4,
        name: "past_end".to_owned(),
        provenance: Provenance::User,
        producer: None,
        logical_address: None,
        origin: None,
    });
    assert!(matches!(
        SourceLayout::new(
            identity("rom", 0, 8),
            &image,
            vec![
                bad_label,
                SpanSpec::new(4, 8, SpanKind::RawFallback, Provenance::Unknown),
            ],
        ),
        Err(LayoutError::InvalidLabel { offset: 4, .. })
    ));

    let mut bad_comment = SpanSpec::new(0, 8, SpanKind::Data, Provenance::Observed);
    bad_comment.comments.push(AttachedComment {
        offset: 0,
        text: "nul\0byte".to_owned(),
        provenance: Provenance::User,
    });
    assert!(matches!(
        SourceLayout::new(identity("rom", 0, 8), &image, vec![bad_comment]),
        Err(LayoutError::InvalidComment { offset: 0, .. })
    ));
}

#[test]
fn build_with_fallback_fills_holes_and_preserves_overlap_rejection() {
    let image = [0x11u8, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
    let layout = SourceLayout::build_with_fallback(
        identity("rom", 2, 8),
        &image,
        vec![
            SpanSpec::new(2, 4, SpanKind::Code, Provenance::Observed),
            SpanSpec::new(6, 7, SpanKind::Data, Provenance::Inferred),
        ],
    )
    .unwrap();
    let kinds: Vec<_> = layout
        .spans()
        .iter()
        .map(|s| (s.start(), s.end(), s.kind(), s.provenance()))
        .collect();
    assert_eq!(
        kinds,
        vec![
            (0, 2, SpanKind::RawFallback, Provenance::Unknown),
            (2, 4, SpanKind::Code, Provenance::Observed),
            (4, 6, SpanKind::RawFallback, Provenance::Unknown),
            (6, 7, SpanKind::Data, Provenance::Inferred),
            (7, 8, SpanKind::RawFallback, Provenance::Unknown),
        ]
    );
    assert!(layout.verify_image(&image).is_ok());

    assert!(matches!(
        SourceLayout::build_with_fallback(
            identity("rom", 2, 8),
            &image,
            vec![
                SpanSpec::new(1, 4, SpanKind::Code, Provenance::Observed),
                SpanSpec::new(3, 5, SpanKind::Data, Provenance::Observed),
            ],
        ),
        Err(LayoutError::OverlappingSpans { .. })
    ));
}

#[test]
fn duplicate_labels_dedup_while_preserving_display_order() {
    let image = [0x4e, 0x71, 0x4e, 0x75];
    let mut span = SpanSpec::new(0, 4, SpanKind::Code, Provenance::Observed);
    let first_label = AttachedLabel {
        offset: 0,
        name: "Primary".to_owned(),
        provenance: Provenance::User,
        producer: None,
        logical_address: None,
        origin: None,
    };
    let alias = AttachedLabel {
        offset: 0,
        name: "Alias".to_owned(),
        provenance: Provenance::Inferred,
        producer: None,
        logical_address: None,
        origin: None,
    };
    span.labels = vec![alias.clone(), first_label, alias];
    let layout = SourceLayout::new(identity("rom", 0, 4), &image, vec![span]).unwrap();
    let names: Vec<_> = layout.spans()[0]
        .labels()
        .iter()
        .map(|label| label.name.as_str())
        .collect();
    assert_eq!(names, vec!["Alias", "Primary"]);
    assert_eq!(layout.totals().label_count, 2);
}
