// SPDX-License-Identifier: MPL-2.0
//! Synthetic physical images only. The optional assembler runs use the same
//! fixtures and verify the assembled bytes against the original manifest.

use std::{collections::BTreeSet, fs, io::ErrorKind, process::Command};
use top_host_api::evidence::StoreId;
use top_probe::{
    layout::{
        AttachedComment, AttachedLabel, DataType, SourceLayout, SpanKind, SpanSpec, StoreIdentity,
    },
    symbols::Provenance,
    vasm::{Dialect, Fallback, Row, Source},
};

fn label(offset: u64, name: &str) -> AttachedLabel {
    AttachedLabel {
        offset,
        name: name.into(),
        provenance: Provenance::User,
        producer: None,
        logical_address: None,
        origin: None,
    }
}

fn layout(bytes: &[u8], spans: Vec<SpanSpec>) -> SourceLayout {
    SourceLayout::build_with_fallback(
        StoreIdentity {
            store: StoreId(6),
            name: "test".into(),
            generation: u64::MAX,
            byte_len: bytes.len() as u64,
        },
        bytes,
        spans,
    )
    .unwrap()
}

fn code(start: u64, end: u64) -> SpanSpec {
    SpanSpec::new(start, end, SpanKind::Code, Provenance::Observed)
}

// Independently account for the emitted statements even without vasm on PATH.
fn emitted_len(dialect: Dialect, source: &str) -> u64 {
    let mut total = 0;
    for line in source.lines() {
        let line = line.split(';').next().unwrap().trim();
        if line.is_empty() || line.ends_with(':') || line.starts_with('.') || line == "org 0" {
            continue;
        }
        let count = line.matches(',').count() as u64 + 1;
        total += match line.split_whitespace().next().unwrap() {
            "dc.b" | "db" => count,
            "dc.w" => 2 * count,
            "dc.l" => 4 * count,
            "reset" | "nop" | "rte" | "rts" | "trapv" | "rtr" if dialect == Dialect::M68kMot => 2,
            "nop" | "halt" | "ret" | "di" | "ei" if dialect == Dialect::Z80Std => 1,
            _ => panic!("unexpected statement {line}"),
        };
    }
    total
}

fn render(dialect: Dialect, bytes: &[u8], layout: &SourceLayout) -> Vec<Row> {
    let source = Source::new(layout, bytes, dialect).unwrap();
    let rows: Vec<_> = source.rows_from(0).collect();
    assert!(source.rows_from(0).eq(rows.iter().cloned()));
    let mut next = 0;
    for row in &rows {
        assert_eq!(row.start, next);
        assert!(row.end > row.start);
        assert_eq!(emitted_len(dialect, &row.source), row.end - row.start);
        let span = &layout.spans()[row.span];
        assert!(span.start() <= next && row.end <= span.end());
        next = row.end;
    }
    assert_eq!(next, layout.totals().total_bytes);
    rows
}

#[test]
fn branches_displacements_and_ignored_immediate_bits_are_literal() {
    let bytes = [
        0x4e, 0x71, 0x60, 2, 0x60, 0, 0, 2, 0x30, 0x28, 0, 0, 0x10, 0x3c, 0xab, 1, 0x4e, 0x75,
        0x60, 0,
    ];
    let layout = layout(&bytes, vec![code(0, bytes.len() as u64)]);
    let rows = render(Dialect::M68kMot, &bytes, &layout);
    assert_eq!(rows[0].source, "    org 0\n    nop\n");
    for (row, literal) in rows[1..5].iter().zip([
        "$60,$02 ; BRA",
        "$60,$00,$00,$02 ; BRA",
        "$30,$28,$00,$00 ; MOVE",
        "$10,$3C,$AB,$01 ; MOVE",
    ]) {
        assert_eq!(row.fallback, Some(Fallback::UnverifiedEncoding));
        assert!(row.source.contains(literal), "{row:?}");
    }
    assert_eq!(rows[5].source, "    rts\n");
    assert_eq!(rows[6].fallback, Some(Fallback::Undecoded));
    assert_eq!(rows[6].source, "    dc.b $60,$00 ; undecoded\n");
    let mut changed = bytes;
    changed[0] ^= 1;
    assert!(Source::new(&layout, &changed, Dialect::M68kMot).is_err());
}

#[test]
fn z80_redundant_prefixes_aliases_and_truncation_cannot_be_normalized() {
    let bytes = [
        0xdd, 0xfd, 0, 0xed, 0x4c, 0x18, 0xfe, 0xc9, 0xfd, 0xcb, 0x44,
    ];
    let layout = layout(&bytes, vec![code(0, bytes.len() as u64)]);
    let rows = render(Dialect::Z80Std, &bytes, &layout);
    assert!(rows[0].source.contains("db 0xDD,0xFD,0x00 ; NOP"));
    assert!(rows[1].source.contains("db 0xED,0x4C ; NEG"));
    assert!(rows[2].source.contains("db 0x18,0xFE ; JR"));
    assert!(
        rows[..3]
            .iter()
            .all(|r| r.fallback == Some(Fallback::UnverifiedEncoding))
    );
    assert_eq!(rows[3].source, "    ret\n");
    assert_eq!(rows[4].fallback, Some(Fallback::Undecoded));
}

#[test]
fn long_prefix_runs_keep_the_terminal_opcode_in_a_fallback() {
    for count in 16..=48 {
        let mut bytes = vec![0xdd; count];
        bytes.extend([0x00, 0xc9]);
        let layout = layout(&bytes, vec![code(0, bytes.len() as u64)]);
        let rows = render(Dialect::Z80Std, &bytes, &layout);
        let (last, prefixed) = rows.split_last().unwrap();
        assert_eq!(last.source, "    ret\n");
        assert!(prefixed.iter().all(|row| row.fallback.is_some()));
        assert!(prefixed.last().unwrap().source.contains("0xDD,0x00 ; NOP"));
    }
}

fn fixture(dialect: Dialect) -> (Vec<u8>, SourceLayout) {
    let mut bytes = match dialect {
        Dialect::M68kMot => vec![
            0x4e, 0x71, 0x4e, 0x70, 0x4e, 0x71, 0x4e, 0x73, 0x4e, 0x75, 0x4e, 0x76, 0x4e, 0x77,
            0x60, 0, 0xff, 0xfe, 0x30, 0x39, 0, 0, 0, 2,
        ],
        Dialect::Z80Std => vec![
            0, 0x76, 0xc9, 0xf3, 0xfb, 0x08, 0xdd, 0, 0xfd, 0xcb, 0xf8, 0x46, 0xed, 0x4c, 0x18,
            0xfe,
        ],
    };
    let end = bytes.len() as u64;
    let mut program = code(0, end);
    for name in [
        "org", "db", "D0", "IX", "rts", "NOP", "nop", "1 + a", "1___a", "Ω;:",
    ] {
        program.labels.push(label(0, name));
    }
    program.labels.push(label(1, "inside"));
    program.comments.push(AttachedComment {
        offset: 0,
        text: "note\\\n dc.b $FF /*".into(),
        provenance: Provenance::User,
    });
    let mut word = SpanSpec::new(end, end + 4, SpanKind::TypedData, Provenance::User);
    word.data_type = Some(DataType::Word);
    let mut long = SpanSpec::new(end + 4, end + 8, SpanKind::TypedData, Provenance::User);
    long.data_type = Some(DataType::Long);
    let padding = SpanSpec::new(end + 8, end + 9, SpanKind::Padding, Provenance::Unknown);
    let odd = code(end + 9, end + 11);
    bytes.extend([0, 1, 0xff, 0xfe, 0xfe, 0xdc, 0xba, 0x98, 0, 0x4e, 0x75]);
    bytes.extend(0..=255);
    let layout = layout(&bytes, vec![odd, program, long, padding, word]);
    (bytes, layout)
}

#[test]
fn labels_and_comments_are_inert_and_anchored_without_alignment_fill() {
    let (bytes, layout) = fixture(Dialect::M68kMot);
    let rows = render(Dialect::M68kMot, &bytes, &layout);
    assert_eq!(rows[0].fallback, Some(Fallback::InteriorAnnotation));
    let source: String = rows.iter().map(|r| r.source.as_str()).collect();
    let names: BTreeSet<_> = source
        .lines()
        .filter_map(|s| s.strip_suffix(':'))
        .map(str::to_ascii_lowercase)
        .collect();
    assert_eq!(names.len(), 11);
    assert!(names.iter().all(|s| s.starts_with('l') && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')));
    assert!(source.contains("dc.b $4E ; NOP\nL00000001_0_inside:\n    dc.b $71"));
    assert!(source.contains("; note_\n;  dc.b $FF _*\n"));
    assert!(source.contains("dc.w $0001,$FFFE\n    dc.l $FEDCBA98"));
    assert!(
        rows.iter()
            .any(|r| r.fallback == Some(Fallback::OddAddress) && r.source.contains("dc.b $4E,$75"))
    );
    assert_eq!(rows.last().unwrap().fallback, Some(Fallback::Unclassified));
}

#[test]
fn round_trip_each_installed_assembler() {
    for dialect in [Dialect::M68kMot, Dialect::Z80Std] {
        let (bytes, layout) = fixture(dialect);
        let source: String = render(dialect, &bytes, &layout)
            .into_iter()
            .map(|r| r.source)
            .collect();
        let dir =
            std::env::temp_dir().join(format!("topemu-{}-{}", dialect.name(), std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("test.s"), &source).unwrap();
        let mut cmd = Command::new(dialect.name());
        if dialect == Dialect::M68kMot {
            cmd.arg("-m68000");
        }
        let result = cmd
            .current_dir(&dir)
            .args(["-Fbin", "-o", "test.bin", "test.s"])
            .output();
        let binary = fs::read(dir.join("test.bin"));
        fs::remove_dir_all(&dir).unwrap();
        match result {
            Err(e) if e.kind() == ErrorKind::NotFound => {
                eprintln!("Skipping absent {}", dialect.name());
            }
            Err(e) => panic!("{e}"),
            Ok(output) => {
                assert!(
                    output.status.success(),
                    "{}\n{source}",
                    String::from_utf8_lossy(&output.stderr)
                );
                let assembled = binary.unwrap();
                assert_eq!(assembled, bytes);
                layout.verify_image(&assembled).unwrap();
            }
        }
    }
}
