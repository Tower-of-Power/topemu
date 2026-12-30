// SPDX-License-Identifier: MPL-2.0
//! Whole-program symbol lists over synthetic windows and project-authored text.
use core::num::NonZeroU8;
use top_host_api::{
    AddressSpace,
    evidence::{
        ContinuitySegment, EvidencePlane, EvidenceView, LocationScope, OccurrenceId, PhysicalSpan,
        ProducerDescriptor, ProducerId, ProducerKind, StoreDescriptor, StoreId,
    },
};
use top_probe::symbols::{
    ProgramFormat::{self, AsListing, ConvSymLog},
    ProgramImport, QualifiedSymbols, SymbolFormat,
};

const PRODUCER: ProducerId = ProducerId(3);
const STORE: StoreId = StoreId(9);
const PRODUCERS: &[ProducerDescriptor] = &[ProducerDescriptor {
    id: PRODUCER,
    name: "cpu",
    kind: ProducerKind::Cpu { isa: "test" },
    source: None,
    space: AddressSpace(7),
    unit: NonZeroU8::MIN,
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

const M68K: u64 = 0xff_ffff;
const Z80: u64 = 0xffff;

/// 256 bytes from `first`.
fn window(first: u64) -> LocationScope {
    EvidenceView::new(PRODUCERS, STORES, PLANES, &[], 0)
        .unwrap()
        .location_scope(
            PRODUCER,
            first,
            PhysicalSpan {
                store: STORE,
                start: 0,
                end: 0x100,
            },
            OccurrenceId {
                segment: ContinuitySegment(1),
                ordinal: 1,
            },
        )
        .unwrap()
}

const LISTING: &str = concat!(
    " AS V1.42 Beta [Bld 318] - Source File demo.asm - Page 1 - 01/02/26 00:00:00\n",
    "\n\n",
    "   12/     200 : 4E71                   Decoy : 204 C |\n",
    "   13/     202 : =\"\u{1}\"  Text equ \"Symbol Table (* = unused):\"\n",
    "\x0c AS V1.42 Beta [Bld 318] - Source File demo.asm - Page 2 - 01/02/26 00:00:00\n",
    "\n\n",
    "  Symbol Table (* = unused):\n",
    "  --------------------------\n",
    "\n",
    "*ARCHITECTURE :                                      \"x86_64-unknown-linux\" - |\n",
    " Boot :                         200 C | *Boot.wait :                    202 C |\n",
    "*Inner[Sound] :                 210 C |  Inner[Video] :                 214 C |\n",
    // A narrow page also wraps its own header.
    "\x0c AS V1.42 Beta [Bld 318] - Source File demo.asm - Page 3 - 01/0\n",
    "2/26 00:00:00\n",
    "Title : 206 C |\n",
    "\n\n",
    "*Trap :             \"say \\\"x - | Ghost : 208 C |\\\" - |\" - |\n",
    " Letter :                     ' - |' - | *VDP :                      C00004 - |\n",
    "*Pi :                          3.25 - | *Minus :                        -1 - |\n",
    " Motorola :                    $220 C |  Intel :                      0A4h C |\n",
    " RamFlag :         FFFFFFFFFFFF8000 C |  RamWord :                FFFF8002 C |\n",
    "*__FORW1 :                      200 C | *__back0 :                     202 C |\n",
    " __FORWARD :                    230 C |  Port :                         10 P |\n",
    "\n",
    "     18 symbols\n",
    "     10 unused symbols\n",
    "\n",
    "  Defined Macros:\n",
    "  ---------------\n",
    "\n",
    "Macro : 240 C |\n",
);

fn labels(index: &QualifiedSymbols, scope: LocationScope) -> Vec<(u64, String)> {
    index
        .display_labels()
        .filter(|(at, _)| at.scope() == scope)
        .map(|(at, label)| (at.logical(), label.name.to_string()))
        .collect()
}

fn named(rows: &[(u64, &str)]) -> Vec<(u64, String)> {
    rows.iter()
        .map(|(at, name)| (*at, (*name).into()))
        .collect()
}

#[test]
fn as_listing_binds_only_the_code_labels_of_the_window() {
    let mut index = QualifiedSymbols::default();
    for (first, expected) in [
        (
            0x200,
            &[
                (0x200, "Boot"),
                (0x202, "Boot.wait"),
                (0x210, "Sound.Inner"),
                (0x214, "Video.Inner"),
                (0x220, "Motorola"),
                (0x230, "__FORWARD"),
            ][..],
        ),
        (0, &[(0xa4, "Intel")][..]),
        (
            0xff_8000,
            &[(0xff_8000, "RamFlag"), (0xff_8002, "RamWord")][..],
        ),
    ] {
        let scope = window(first);
        let result = index
            .load_program(scope, AsListing, M68K, "demo.lst", LISTING)
            .unwrap();
        let loaded = expected.len();
        assert_eq!(
            result,
            ProgramImport {
                loaded,
                skipped: 18 - loaded
            }
        );
        assert_eq!(labels(&index, scope), named(expected));
    }
    let scope = window(0x200);
    let label = &index.aliases(scope.at(0x200).unwrap())[0];
    assert_eq!(label.origin.as_ref(), "demo.lst");
    assert_eq!(index.lookup("Ghost", None), None);
}

#[test]
fn main_ram_addresses_never_wrap_into_a_sixteen_bit_bus() {
    let mut index = QualifiedSymbols::default();
    let error = index
        .load_program(window(0x8000), AsListing, Z80, "demo.lst", LISTING)
        .unwrap_err();
    assert_eq!(error, "demo.lst: no symbols in this mapping (18 skipped)");
    let log = "FF8000: MainRam\nFFFF8001: AlsoMain\n8002: Driver";
    let result = index.load_program(window(0x8000), ConvSymLog, Z80, "z.log", log);
    assert_eq!(
        result,
        Ok(ProgramImport {
            loaded: 1,
            skipped: 2
        })
    );
}

#[test]
fn only_a_sign_extended_address_loses_its_upper_bits() {
    let log = "200: Low\nFF000200: Not\n1000200: Above\nFFFFFFFFFF000200: Wide\n";
    let mut index = QualifiedSymbols::default();
    let scope = window(0x200);
    let result = index.load_program(scope, ConvSymLog, M68K, "a.log", log);
    assert_eq!(
        result,
        Ok(ProgramImport {
            loaded: 1,
            skipped: 3
        })
    );
    assert_eq!(labels(&index, scope), named(&[(0x200, "Low")]));
    let ram = window(0xff_0000);
    index
        .load_program(ram, ConvSymLog, M68K, "a.log", "FFFF0000: Ram")
        .unwrap();
    assert_eq!(labels(&index, ram), named(&[(0xff_0000, "Ram")]));
}

#[test]
fn as_listing_accepts_older_builds_and_a_table_without_the_program() {
    let text = "  symbol table (* = unused):\r\n  ------------------------\r\n\r\n\
                *DATE :  7/15/2017 - | *LETTERS :  A B C . - |\r\n\
                \x20START :  200 C |\r\n\r\n   3 symbols\r\n";
    let scope = window(0x200);
    let mut index = QualifiedSymbols::default();
    index
        .load_program(scope, AsListing, M68K, "old.lst", text)
        .unwrap();
    assert_eq!(labels(&index, scope), named(&[(0x200, "START")]));
}

#[test]
fn collisions_keep_table_order_and_stay_ambiguous() {
    let scope = window(0x200);
    let mut index = QualifiedSymbols::default();
    let log = "200: First\n200: Second\n200: First\n204: Second\n";
    let result = index
        .load_program(scope, ConvSymLog, M68K, "a.log", log)
        .unwrap();
    assert_eq!(result.loaded, 4);
    let names: Vec<_> = index
        .aliases(scope.at(0x200).unwrap())
        .iter()
        .map(|label| label.name.as_ref())
        .collect();
    assert_eq!(names, ["First", "Second"]);
    assert_eq!(index.lookup("First", Some(scope)), scope.at(0x200));
    assert_eq!(index.lookup("Second", Some(scope)), None);
    let table = "Symbol Table (* = unused):\n\
                 Mod.Go : 200 C | Go[Mod] : 204 C |\n2 symbols\n";
    index
        .load_program(scope, AsListing, M68K, "a.lst", table)
        .unwrap();
    assert_eq!(index.lookup("Mod.Go", Some(scope)), None);
    assert_eq!(index.lookup("First", None), None);
}

#[test]
fn convsym_log_ignores_layout_blank_lines_and_comments() {
    let text = "; demo\r\n200:Start\r\n\r\n\t 20A : \tStart.loop \r\n# note\n\
                0x20C: _under ; trailing\n$20E: $local\n210h: Tail\n\
                FFFFFFFF: EndOfRam\n1C: Early\n";
    let scope = window(0x200);
    let mut index = QualifiedSymbols::default();
    let result = index
        .load_program(scope, ConvSymLog, M68K, "demo.log", text)
        .unwrap();
    assert_eq!((result.loaded, result.skipped), (5, 2));
    assert_eq!(
        labels(&index, scope),
        named(&[
            (0x200, "Start"),
            (0x20a, "Start.loop"),
            (0x20c, "_under"),
            (0x20e, "$local"),
            (0x210, "Tail"),
        ])
    );
    let ram = window(0xff_ff00);
    index
        .load_program(ram, ConvSymLog, M68K, "demo.log", text)
        .unwrap();
    assert_eq!(labels(&index, ram), named(&[(0xff_ffff, "EndOfRam")]));
}

fn table(rows: &str, count: usize) -> String {
    format!("Symbol Table (* = unused):\n{rows}\n{count} symbols\n")
}

/// Load a good table first, then check that each bad input changes nothing.
fn refuse(format: ProgramFormat, cases: &[(String, &str)]) {
    let scope = window(0x200);
    let mut index = QualifiedSymbols::default();
    index
        .load(scope, SymbolFormat::Map, "good", "200 Keep")
        .unwrap();
    let before = format!("{index:?}");
    for (text, expected) in cases {
        let error = index
            .load_program(scope, format, M68K, "bad", text)
            .unwrap_err();
        assert_eq!(error, *expected);
        assert_eq!(format!("{index:?}"), before);
    }
}

#[test]
fn malformed_as_tables_change_nothing() {
    let good = "Good : 200 C |";
    let row = |bad: &str| table(&format!("{good}\n{bad}"), 2);
    refuse(
        AsListing,
        &[
            (String::new(), "bad: no AS symbol table"),
            (good.into(), "bad: no AS symbol table"),
            (
                format!("Symbol Table (* = unused):\n{good}\n"),
                "bad: the AS symbol table has no end",
            ),
            (
                table(good, 2),
                "bad:3: symbol count does not match the table",
            ),
            (row("A 200 C |"), "bad:3: expected a symbol entry"),
            (row("A : 200 C"), "bad:3: expected a value, segment and `|`"),
            (
                row("A : 200 c |"),
                "bad:3: expected a value, segment and `|`",
            ),
            (row("A : 20G C |"), "bad:3: invalid hex address"),
            (row("A : -1 C |"), "bad:3: invalid hex address"),
            (row("A : $ C |"), "bad:3: invalid hex address"),
            (
                row("A : 10000000000000000 C |"),
                "bad:3: invalid hex address",
            ),
            (
                row("A : \"oops - | Ghost : 200 C |"),
                "bad:3: unterminated text",
            ),
            (row("\u{b}"), "bad:3: invalid control character"),
            (row(" symbols"), "bad:3: expected a symbol entry"),
            (row("A\tB : 0 - |"), "bad:3: invalid label"),
            (row("1A : 0 - |"), "bad:3: invalid label"),
            (row("A[1B] : 0 - |"), "bad:3: invalid label"),
            (row("\u{e9}t\u{e9} : 10 P |"), "bad:3: invalid label"),
            (
                row(&format!("{} : 0 - |", "a".repeat(1025))),
                "bad:3: invalid label",
            ),
            (row("1A : 200 C |"), "bad:3: invalid label"),
            (row("A[] : 200 C |"), "bad:3: invalid label"),
            (row("A[B : 200 C |"), "bad:3: invalid label"),
            (
                row(&format!("{} : 200 C |", "a".repeat(1025))),
                "bad:3: invalid label",
            ),
            (
                row(&format!("{0}[{0}] : 200 C |", "a".repeat(600))),
                "bad:3: invalid label",
            ),
            (row("A\u{7} : 200 C |"), "bad:3: invalid control character"),
            (
                table("Far : 400 C |", 1),
                "bad: no symbols in this mapping (1 skipped)",
            ),
        ],
    );
}

#[test]
fn malformed_convsym_logs_change_nothing() {
    use core::fmt::Write;
    let row = |bad: &str| format!("200: Good\n{bad}\n");
    let mut aliases = String::new();
    for index in 0..257 {
        writeln!(aliases, "200: A{index}").unwrap();
    }
    refuse(
        ConvSymLog,
        &[
            (String::new(), "bad: no symbols in this mapping (0 skipped)"),
            (row("204 Name"), "bad:2: expected `offset: label`"),
            (row("204:"), "bad:2: invalid label"),
            (row("204: two words"), "bad:2: invalid label"),
            (row("204: a:b"), "bad:2: invalid label"),
            (row(": Name"), "bad:2: invalid hex address"),
            (row("zz: Name"), "bad:2: invalid hex address"),
            (row("204: a\0b"), "bad:2: invalid control character"),
            (
                row(&format!("204: {}", "a".repeat(1025))),
                "bad:2: invalid label",
            ),
            (aliases, "bad:257: too many aliases or symbols"),
        ],
    );
    let mut index = QualifiedSymbols::default();
    for origin in ["", "a\nb"] {
        let result = index.load_program(window(0x200), ConvSymLog, M68K, origin, "200: A");
        assert_eq!(result.unwrap_err(), "invalid symbol origin");
    }
}

#[test]
fn program_text_outside_the_window_does_not_use_the_shared_budget() {
    let body = "    1/     200 : 4E71                   nop\n".repeat(120_000);
    assert!(body.len() > 4 * 1024 * 1024);
    let text = body + &table("Start : 200 C | Ram : FFFF8000 C |", 2);
    let mut index = QualifiedSymbols::default();
    for first in [0x200, 0xff_8000] {
        let result = index.load_program(window(first), AsListing, M68K, "big.lst", &text);
        assert_eq!(result.unwrap().loaded, 1);
    }
}

#[test]
fn json_export_of_an_import_is_stable() {
    let scope = window(0x200);
    let mut index = QualifiedSymbols::default();
    index
        .load_program(scope, AsListing, M68K, "demo.lst", LISTING)
        .unwrap();
    let document = index.export_json(scope).unwrap();
    let mut copy = QualifiedSymbols::default();
    assert_eq!(copy.load_json(scope, &document), Ok(6));
    assert_eq!(copy.export_json(scope), Ok(document));
}
