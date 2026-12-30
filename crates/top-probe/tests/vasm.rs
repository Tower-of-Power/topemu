// SPDX-License-Identifier: MPL-2.0
//! Synthetic physical images only. The optional assembler runs use the same
//! fixtures and verify the assembled bytes against the original manifest.

use std::{collections::BTreeSet, fs, io::ErrorKind, path::Path, process::Command};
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

// Exact encodings, written in the syntax of Macro Assembler AS. AS 1.42 Beta
// (build 318) assembles every statement to these bytes.
#[rustfmt::skip]
const ASL_68000: [(&str, &str); 33] = [
    ("4E71", "NOP"),
    ("4E75", "RTS"),
    ("4E40", "TRAP #0"),
    ("4E722700", "STOP #$2700"),
    ("7001", "MOVEQ #1,D0"),
    ("303C1234", "MOVE.W #$1234,D0"),
    ("303C8000", "MOVE.W #$8000,D0"),
    ("13FC000100A11100", "MOVE.B #$01,$00A11100.L"),
    ("23FC12345678FFFF0000", "MOVE.L #$12345678,$FFFF0000.L"),
    ("41F900FF0200", "LEA $00FF0200.L,A0"),
    ("43F8FFFE", "LEA $FFFFFFFE.W,A1"),
    ("31C08000", "MOVE.W D0,$FFFF8000.W"),
    ("48E7FFFE", "MOVEM.L D0-D7/A0-A6,-(A7)"),
    ("4CDF7FFF", "MOVEM.L (A7)+,D0-D7/A0-A6"),
    ("4EB900000200", "JSR $00000200.L"),
    ("4EB80200", "JSR $0200.W"),
    ("0839000000A11100", "BTST.B #$00,$00A11100.L"),
    ("0C400010", "CMPI.W #$0010,D0"),
    ("0C40FFFF", "CMPI.W #$FFFF,D0"),
    ("32280004", "MOVE.W (4,A0),D1"),
    ("32300004", "MOVE.W (4,A0,D0.W),D1"),
    ("3230F804", "MOVE.W (4,A0,A7.L),D1"),
    ("30300000", "MOVE.W (0,A0,D0.W),D0"),
    ("31B028042010", "MOVE.W (4,A0,D2.L),(16,A0,D2.W)"),
    ("E548", "LSL.W #2,D0"),
    ("80C1", "DIVU.W D1,D0"),
    ("4E56FFF0", "LINK.W A6,#-16"),
    ("01C8FFFE", "MOVEP.L D0,(-2,A0)"),
    ("C342", "EXG D1,D2"),
    ("46FC2700", "MOVE.W #$2700,SR"),
    ("4E68", "MOVE.L USP,A0"),
    ("007C0700", "ORI.W #$0700,SR"),
    ("023C00FE", "ANDI.B #$FE,CCR"),
];
#[rustfmt::skip]
const ASL_Z80: [(&str, &str); 26] = [
    ("00", "NOP"),
    ("4E", "LD C,(HL)"),
    ("75", "LD (HL),L"),
    ("3E1F", "LD A,01Fh"),
    ("210080", "LD HL,08000h"),
    ("3A0040", "LD A,(04000h)"),
    ("CD3800", "CALL 00038h"),
    ("C7", "RST 000h"),
    ("08", "EX AF,AF'"),
    ("D3FF", "OUT (0FFh),A"),
    ("E9", "JP (HL)"),
    ("CB40", "BIT 0,B"),
    ("CBFE", "SET 7,(HL)"),
    ("CB3F", "SRL A"),
    ("DD7E05", "LD A,(IX+5)"),
    ("DD7EFE", "LD A,(IX-2)"),
    ("FD360080", "LD (IY+0),080h"),
    ("DDCB0546", "BIT 0,(IX+5)"),
    ("FDCBFE86", "RES 0,(IY-2)"),
    ("DD210080", "LD IX,08000h"),
    ("DDE9", "JP (IX)"),
    ("ED56", "IM 1"),
    ("ED5B0040", "LD DE, (04000h)"),
    ("ED4F", "LD R,A"),
    ("EDB0", "LDIR"),
    ("C9", "RET"),
];

// Encodings that AS would shorten, clean up or reject, with their text.
const LITERAL_68000: [(&str, &str); 14] = [
    ("6702", "BEQ.B"),
    ("60000002", "BRA.W"),
    ("51C8FFFE", "DBF D0"),
    ("41FA0002", "LEA"),
    ("30280000", "MOVE.W (0,A0),D0"),
    ("103CAB01", "MOVE.B #$01,D0"),
    ("08010100", "BTST.L #$00,D1"),
    ("0C00FF10", "CMPI.B #$10,D0"),
    ("32300104", "MOVE.W (4,A0,D0.W),D1"),
    ("31B000042110", "MOVE.W (4,A0,D0.W),(16,A0,D2.W)"),
    ("42300204", "CLR.B (4,A0,D0.W)"),
    ("48900000", "MOVEM.W #0,(A0)"),
    ("4AFB", "DC.W $4AFB"),
    ("A123", "DC.W $A123"),
];
const LITERAL_Z80: [(&str, &str); 14] = [
    ("18FE", "JR"),
    ("10FE", "DJNZ"),
    ("CB37", "SLL A"),
    ("DD00", "NOP"),
    ("DD7C", "LD A,IXh"),
    ("DDFD210080", "LD IY,$8000"),
    ("DDCB0540", "BIT 0,(IX+5)"),
    ("DDCB0536", "SLL (IX+5)"),
    ("ED4C", "NEG"),
    ("ED6B0040", "LD HL,($4000)"),
    ("ED70", "IN (C)"),
    ("ED71", "OUT (C),0"),
    ("EDFF", "NOP"),
    ("DDED56", "IM 1"),
];

type Encodings = &'static [(&'static str, &'static str)];

fn asl_encodings(dialect: Dialect) -> (Encodings, Encodings) {
    match dialect {
        Dialect::AslM68k => (&ASL_68000, &LITERAL_68000),
        Dialect::AslZ80 => (&ASL_Z80, &LITERAL_Z80),
        _ => panic!("{} is not an AS dialect", dialect.name()),
    }
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect()
}

/// Assemble the statements that the AS fixtures may emit.
fn asl_bytes(dialect: Dialect, source: &str) -> Vec<u8> {
    let (exact, _) = asl_encodings(dialect);
    let mut out = Vec::new();
    for line in source.lines() {
        let line = line.split(';').next().unwrap().trim();
        if line.is_empty()
            || line.ends_with(':')
            || matches!(line, "org 0" | "padding off" | "supmode on")
            || line.starts_with("cpu ")
        {
            continue;
        }
        let (name, values) = line.split_once(' ').unwrap_or((line, ""));
        let width = match name {
            "db" | "dc.b" => 1,
            "dc.w" => 2,
            "dc.l" => 4,
            _ => {
                let known = exact.iter().find(|(_, text)| *text == line);
                out.extend(hex(known
                    .unwrap_or_else(|| panic!("unexpected statement {line}"))
                    .0));
                continue;
            }
        };
        for value in values.split(',') {
            let digits = value.trim_start_matches('$').trim_end_matches('h');
            let value = u32::from_str_radix(digits, 16).unwrap();
            out.extend(&value.to_be_bytes()[4 - width..]);
        }
    }
    out
}

// Independently account for the emitted statements even without vasm on PATH.
fn emitted_len(dialect: Dialect, source: &str) -> u64 {
    if dialect.format() == "asl" {
        return asl_bytes(dialect, source).len() as u64;
    }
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
        Dialect::AslM68k | Dialect::AslZ80 => {
            let (exact, literal) = asl_encodings(dialect);
            exact
                .iter()
                .chain(literal)
                .flat_map(|(bytes, _)| hex(bytes))
                .collect()
        }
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
fn asl_uses_exact_statements_and_keeps_every_other_encoding_literal() {
    for (dialect, header, data) in [
        (
            Dialect::AslM68k,
            "    cpu 68000\n    supmode on\n    padding off\n    org 0\n",
            "    dc.w $",
        ),
        (Dialect::AslZ80, "    cpu z80\n    org 0\n", "    db 0"),
    ] {
        let (exact, literal) = asl_encodings(dialect);
        for (encoding, text) in exact {
            let bytes = hex(encoding);
            let layout = layout(&bytes, vec![code(0, bytes.len() as u64)]);
            let rows = render(dialect, &bytes, &layout);
            assert_eq!(rows.len(), 1, "{rows:?}");
            assert_eq!(rows[0].fallback, None, "{rows:?}");
            assert_eq!(rows[0].source, format!("{header}    {text}\n"));
        }
        for (encoding, text) in literal {
            let bytes = hex(encoding);
            let layout = layout(&bytes, vec![code(0, bytes.len() as u64)]);
            let rows = render(dialect, &bytes, &layout);
            assert_eq!(rows.len(), 1, "{rows:?}");
            assert_eq!(rows[0].fallback, Some(Fallback::UnverifiedEncoding));
            let source = rows[0].source.strip_prefix(header).unwrap();
            assert!(source.starts_with(data), "{source}");
            assert!(source.contains(&format!(" ; {text}")), "{source}");
            assert_eq!(asl_bytes(dialect, source), bytes);
        }
    }
}

#[test]
fn asl_units_keep_every_byte_with_typed_odd_and_annotated_spans() {
    for dialect in [Dialect::AslM68k, Dialect::AslZ80] {
        let (bytes, layout) = fixture(dialect);
        let source: String = render(dialect, &bytes, &layout)
            .into_iter()
            .map(|row| row.source)
            .collect();
        assert_eq!(asl_bytes(dialect, &source), bytes);
        assert!(source.contains("_inside:\n"));
        assert!(source.contains("; note_\n;  dc.b $FF _*\n"));
        let data = if dialect == Dialect::AslM68k {
            "    dc.w $0001,$FFFE\n    dc.l $FEDCBA98\n    dc.b $00\n"
        } else {
            "    db 000h,001h,0FFh,0FEh\n    db 0FEh,0DCh,0BAh,098h\n    db 000h\n"
        };
        assert!(source.contains(data), "{source}");
    }
}

#[test]
fn asl_z80_units_end_with_the_address_space() {
    let bytes = vec![0; 0x1_0001];
    let full = layout(&bytes[..0x1_0000], Vec::new());
    assert!(Source::new(&full, &bytes[..0x1_0000], Dialect::AslZ80).is_ok());
    let long = layout(&bytes, Vec::new());
    let error = Source::new(&long, &bytes, Dialect::AslZ80).err().unwrap();
    assert_eq!(
        error.to_string(),
        "asl_z80 units hold at most 65536 bytes, not 65537"
    );
    for dialect in [Dialect::AslM68k, Dialect::Z80Std] {
        assert!(Source::new(&long, &bytes, dialect).is_ok());
    }
}

/// Run one assembler step. `None` means that the program is not installed.
fn run(dir: &Path, program: &str, args: &[&str], source: &str) -> Option<()> {
    match Command::new(program).current_dir(dir).args(args).output() {
        Err(error) if error.kind() == ErrorKind::NotFound => {
            eprintln!("Skipping the {program} round trip: not on PATH");
            None
        }
        Err(error) => panic!("{program}: {error}"),
        Ok(output) => {
            assert!(
                output.status.success(),
                "{program}: {}{}\n{source}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            Some(())
        }
    }
}

#[test]
fn round_trip_each_installed_assembler() {
    for dialect in Dialect::ALL {
        let (bytes, layout) = fixture(dialect);
        let source: String = render(dialect, &bytes, &layout)
            .into_iter()
            .map(|r| r.source)
            .collect();
        let dir =
            std::env::temp_dir().join(format!("topemu-{}-{}", dialect.name(), std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("test.s"), &source).unwrap();
        let assembled = match dialect {
            Dialect::M68kMot => {
                let args = ["-m68000", "-Fbin", "-o", "test.bin", "test.s"];
                run(&dir, dialect.name(), &args, &source)
            }
            Dialect::Z80Std => {
                let args = ["-Fbin", "-o", "test.bin", "test.s"];
                run(&dir, dialect.name(), &args, &source)
            }
            Dialect::AslM68k | Dialect::AslZ80 => {
                run(&dir, "asl", &["-q", "-o", "test.p", "test.s"], &source).map(|()| {
                    // Both programs come in one package, so this one must exist.
                    run(&dir, "p2bin", &["-q", "test.p", "test.bin"], &source)
                        .expect("asl is installed without p2bin");
                })
            }
        };
        let binary = fs::read(dir.join("test.bin"));
        fs::remove_dir_all(&dir).unwrap();
        if assembled.is_some() {
            let binary = binary.unwrap();
            assert!(binary == bytes, "{} changed the unit", dialect.name());
            layout.verify_image(&binary).unwrap();
        }
    }
}
