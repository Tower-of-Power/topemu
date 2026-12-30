// SPDX-License-Identifier: MPL-2.0
//! Whole-program symbol lists over synthetic windows and project-authored text.
use core::num::NonZeroU8;
use std::collections::BTreeMap;
use top_host_api::{
    AddressSpace,
    evidence::{
        ContinuitySegment, EvidencePlane, EvidenceView, LocationScope, OccurrenceId, PhysicalSpan,
        ProducerDescriptor, ProducerId, ProducerKind, StoreDescriptor, StoreId,
    },
};
use top_probe::symbols::{
    ProgramFormat::{self, AsListing, ConvSymDeb2, ConvSymLog},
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
            .load_program(scope, AsListing, M68K, "demo.lst", LISTING.as_bytes())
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
        .load_program(
            window(0x8000),
            AsListing,
            Z80,
            "demo.lst",
            LISTING.as_bytes(),
        )
        .unwrap_err();
    assert_eq!(error, "demo.lst: no symbols in this mapping (18 skipped)");
    let log = "FF8000: MainRam\nFFFF8001: AlsoMain\n8002: Driver";
    let result = index.load_program(window(0x8000), ConvSymLog, Z80, "z.log", log.as_bytes());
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
    let result = index.load_program(scope, ConvSymLog, M68K, "a.log", log.as_bytes());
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
        .load_program(ram, ConvSymLog, M68K, "a.log", b"FFFF0000: Ram")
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
        .load_program(scope, AsListing, M68K, "old.lst", text.as_bytes())
        .unwrap();
    assert_eq!(labels(&index, scope), named(&[(0x200, "START")]));
}

#[test]
fn collisions_keep_table_order_and_stay_ambiguous() {
    let scope = window(0x200);
    let mut index = QualifiedSymbols::default();
    let log = "200: First\n200: Second\n200: First\n204: Second\n";
    let result = index
        .load_program(scope, ConvSymLog, M68K, "a.log", log.as_bytes())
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
        .load_program(scope, AsListing, M68K, "a.lst", table.as_bytes())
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
        .load_program(scope, ConvSymLog, M68K, "demo.log", text.as_bytes())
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
        .load_program(ram, ConvSymLog, M68K, "demo.log", text.as_bytes())
        .unwrap();
    assert_eq!(labels(&index, ram), named(&[(0xff_ffff, "EndOfRam")]));
}

fn table(rows: &str, count: usize) -> String {
    format!("Symbol Table (* = unused):\n{rows}\n{count} symbols\n")
}

/// Load a good table first, then check that each bad input changes nothing.
fn refuse(format: ProgramFormat, cases: &[(impl AsRef<[u8]>, &str)]) {
    let scope = window(0x200);
    let mut index = QualifiedSymbols::default();
    index
        .load(scope, SymbolFormat::Map, "good", "200 Keep")
        .unwrap();
    let before = format!("{index:?}");
    for (input, expected) in cases {
        let error = index
            .load_program(scope, format, M68K, "bad", input.as_ref())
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
            (good.to_owned(), "bad: no AS symbol table"),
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
        let result = index.load_program(window(0x200), ConvSymLog, M68K, origin, b"200: A");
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
        let result = index.load_program(window(first), AsListing, M68K, "big.lst", text.as_bytes());
        assert_eq!(result.unwrap().loaded, 1);
    }
}

#[test]
fn json_export_of_an_import_is_stable() {
    let scope = window(0x200);
    let mut index = QualifiedSymbols::default();
    index
        .load_program(scope, AsListing, M68K, "demo.lst", LISTING.as_bytes())
        .unwrap();
    let document = index.export_json(scope).unwrap();
    let mut copy = QualifiedSymbols::default();
    assert_eq!(copy.load_json(scope, &document), Ok(6));
    assert_eq!(copy.export_json(scope), Ok(document));
}

/// `200 A`, `204 AB` and `FF8000 BA`, written by hand from the format notes.
/// Codes: `0` = A, `10` = end, `11` = B.
fn small_deb2() -> Vec<u8> {
    let mut table = vec![0xde, 0xb2, 0x04, 0x02];
    table.extend([0, 0, 0x04, 0x0e]); // block $00, at $412
    table.resize(4 + 4 * 0xff, 0);
    table.extend([0, 0, 0x04, 0x1a]); // block $FF, at $41E
    table.extend([0, 0, 1, b'A', 0, 2, 2, 0, 0, 3, 2, b'B', 0xff, 0xff]);
    table.extend([0, 10, 0x02, 0x00, 0, 0, 0x02, 0x04, 0, 1]);
    table.extend([0b0100_0000, 0b0111_0000]);
    table.extend([0, 6, 0x80, 0x00, 0, 0, 0b1101_0000]);
    table
}

/// Bits of each character in a Huffman code for these names.
fn huffman(symbols: &[(usize, String)]) -> BTreeMap<u8, String> {
    let mut counts = BTreeMap::new();
    for (_, name) in symbols {
        for byte in name.bytes().chain([0]) {
            *counts.entry(byte).or_insert(0) += 1;
        }
    }
    let mut trees: Vec<(usize, BTreeMap<u8, String>)> = counts
        .into_iter()
        .map(|(byte, count)| (count, BTreeMap::from([(byte, String::new())])))
        .collect();
    while trees.len() > 1 {
        trees.sort();
        let (right, ones) = trees.remove(1);
        let (left, zeros) = trees.remove(0);
        let joined = [("0", zeros), ("1", ones)]
            .into_iter()
            .flat_map(|(bit, tree)| {
                tree.into_iter()
                    .map(move |(byte, code)| (byte, format!("{bit}{code}")))
            })
            .collect();
        trees.push((left + right, joined));
    }
    trees.remove(0).1
}

fn be16(value: usize) -> [u8; 2] {
    u16::try_from(value).unwrap().to_be_bytes()
}

/// A `DEB2` table of symbols in address order.
fn deb2(symbols: &[(usize, String)]) -> Vec<u8> {
    let codes = huffman(symbols);
    let blocks = (symbols.last().unwrap().0 >> 16) + 1;
    let mut table = vec![0xde, 0xb2];
    table.extend(be16(2 + 4 * blocks));
    table.resize(4 + 4 * blocks, 0);
    let mut records: Vec<_> = codes
        .iter()
        .map(|(&byte, code)| (usize::from_str_radix(code, 2).unwrap(), code.len(), byte))
        .collect();
    records.sort_unstable();
    for (code, length, byte) in records {
        table.extend(be16(code));
        table.extend([u8::try_from(length).unwrap(), byte]);
    }
    table.extend([0xff, 0xff]);
    for block in 0..blocks {
        let (mut entries, mut heap) = (Vec::new(), Vec::new());
        for (address, name) in symbols.iter().filter(|(at, _)| at >> 16 == block) {
            entries.extend(be16(address & 0xffff));
            entries.extend(be16(heap.len()));
            let mut stream = String::new();
            for byte in name.bytes().chain([0]) {
                stream += &codes[&byte];
            }
            while stream.len() % 8 != 0 {
                stream.push('0');
            }
            heap.extend(
                (0..stream.len())
                    .step_by(8)
                    .map(|at| u8::from_str_radix(&stream[at..at + 8], 2).unwrap()),
            );
        }
        if entries.is_empty() {
            continue;
        }
        if table.len() % 2 != 0 {
            table.push(0);
        }
        let start = u32::try_from(table.len() - 4).unwrap().to_be_bytes();
        table[4 + 4 * block..8 + 4 * block].copy_from_slice(&start);
        table.extend(be16(2 + entries.len()));
        table.extend(entries);
        table.extend(heap);
    }
    table
}

fn owned(rows: &[(usize, &str)]) -> Vec<(usize, String)> {
    rows.iter()
        .map(|(at, name)| (*at, (*name).into()))
        .collect()
}

#[test]
fn deb2_reads_a_table_written_by_hand() {
    let table = small_deb2();
    let mut index = QualifiedSymbols::default();
    for (first, skipped, expected) in [
        (0x200, 1, &[(0x200, "A"), (0x204, "AB")][..]),
        (0xff_8000, 2, &[(0xff_8000, "BA")][..]),
    ] {
        let scope = window(first);
        let result = index.load_program(scope, ConvSymDeb2, M68K, "demo.deb2", &table);
        let loaded = expected.len();
        assert_eq!(result, Ok(ProgramImport { loaded, skipped }));
        assert_eq!(labels(&index, scope), named(expected));
    }
    let label = &index.aliases(window(0x200).at(0x200).unwrap())[0];
    assert_eq!(label.origin.as_ref(), "demo.deb2");
}

#[test]
fn deb2_blocks_cover_rom_and_work_ram() {
    let table = deb2(&owned(&[
        (0x200, "Start"),
        (0x208, "Start.loop"),
        (0x2ff, "$tail_9"),
        (0x300, "After"),
        (0x1_0200, "Bank1"),
        (0x3_0000, "Level.Data"),
        (0xff_8000, "v_Buffer"),
        (0xff_fffe, "v_End"),
    ]));
    let mut index = QualifiedSymbols::default();
    for (first, expected) in [
        (
            0x200,
            &[(0x200, "Start"), (0x208, "Start.loop"), (0x2ff, "$tail_9")][..],
        ),
        (0x1_0200, &[(0x1_0200, "Bank1")][..]),
        (0x3_0000, &[(0x3_0000, "Level.Data")][..]),
        (0xff_8000, &[(0xff_8000, "v_Buffer")][..]),
        (0xff_ff00, &[(0xff_fffe, "v_End")][..]),
    ] {
        let scope = window(first);
        let result = index.load_program(scope, ConvSymDeb2, M68K, "demo.deb2", &table);
        let loaded = expected.len();
        let skipped = 8 - loaded;
        assert_eq!(result, Ok(ProgramImport { loaded, skipped }));
        assert_eq!(labels(&index, scope), named(expected));
    }
    let error = index
        .load_program(window(0x8000), ConvSymDeb2, Z80, "z.deb2", &table)
        .unwrap_err();
    assert_eq!(error, "z.deb2: no symbols in this mapping (8 skipped)");
}

/// The end mark `$FFFF` is also a 16-bit code. Here one follows the other.
#[test]
fn deb2_tells_the_longest_code_from_the_end_mark() {
    let mut table = vec![0xde, 0xb2, 0, 6, 0, 0, 0, 0x4a];
    for length in 1..=16_u8 {
        table.extend(be16((1 << length) - 2));
        table.extend([length, if length == 1 { 0 } else { b'A' - 2 + length }]);
    }
    table.extend([0xff, 0xff, 16, b'P', 0xff, 0xff]);
    table.extend([0, 6, 2, 0, 0, 0, 0xff, 0xff, 0xff, 0xfe, 0]);
    let scope = window(0x200);
    let mut index = QualifiedSymbols::default();
    index
        .load_program(scope, ConvSymDeb2, M68K, "a.deb2", &table)
        .unwrap();
    assert_eq!(labels(&index, scope), named(&[(0x200, "PO")]));

    // A heap pointer of $1002 makes the end mark look like such a code.
    let rows: Vec<_> = (0..1024).map(|n| (2 * n, format!("L{n}"))).collect();
    let table = deb2(&rows);
    assert!(
        table
            .windows(4)
            .any(|bytes| *bytes == [0xff, 0xff, 0x10, 2])
    );
    let result = index.load_program(scope, ConvSymDeb2, M68K, "a.deb2", &table);
    assert_eq!(
        result,
        Ok(ProgramImport {
            loaded: 128,
            skipped: 896
        })
    );
    assert_eq!(labels(&index, scope)[0], (0x200, "L256".to_owned()));
}

#[test]
#[allow(clippy::too_many_lines)] // Keep the cases of one table together.
fn malformed_deb2_tables_change_nothing() {
    let patch = |changes: &[(usize, &[u8])]| {
        let mut table = small_deb2();
        for (at, bytes) in changes {
            table[*at..at + bytes.len()].copy_from_slice(bytes);
        }
        table
    };
    let one = |at: usize, bytes: &[u8]| patch(&[(at, bytes)]);
    let good = small_deb2();
    refuse(
        ConvSymDeb2,
        &[
            (Vec::new(), "bad: unexpected end of data at byte 0x0"),
            (
                good[..3].to_vec(),
                "bad: unexpected end of data at byte 0x2",
            ),
            (one(1, &[0xb1]), "bad: no DEB2 header at byte 0x0"),
            // Code table pointer: no block, misaligned, more than 256 blocks.
            (
                one(2, &[0, 2]),
                "bad: invalid code table pointer at byte 0x2",
            ),
            (
                one(2, &[0, 7]),
                "bad: invalid code table pointer at byte 0x2",
            ),
            (
                one(2, &[4, 6]),
                "bad: invalid code table pointer at byte 0x2",
            ),
            // Code table.
            (
                good[..0x40e].to_vec(),
                "bad: unexpected end of data at byte 0x40e",
            ),
            (
                one(0x406, &[0]),
                "bad: invalid code or incomplete code table at byte 0x404",
            ),
            (
                one(0x40a, &[17]),
                "bad: invalid code or incomplete code table at byte 0x408",
            ),
            (
                one(0x408, &[0, 4]),
                "bad: invalid code or incomplete code table at byte 0x408",
            ),
            (
                one(0x40c, &[0xff, 0xff]),
                "bad: invalid code or incomplete code table at byte 0x40c",
            ),
            (one(0x40e, &[3]), "bad: overlapping codes at byte 0x40c"),
            (
                one(0x404, &[0, 2, 2, 0, 0, 0, 1, b'A']),
                "bad: codes out of order at byte 0x408",
            ),
            (
                one(0x410, &[0xff, 0xfe]),
                "bad: no end mark after the code table at byte 0x410",
            ),
            // Block pointers: far away, backwards, shared, missing.
            (one(4, &[0xff; 4]), "bad: invalid pointer at byte 0x4"),
            (one(4, &[0, 0, 0, 4]), "bad: invalid pointer at byte 0x4"),
            (
                one(0x400, &[0, 0, 4, 0x0e]),
                "bad: invalid pointer at byte 0x400",
            ),
            (one(4, &[0; 4]), "bad: unexpected data at byte 0x413"),
            // Heap pointers.
            (
                one(0x412, &[0, 2]),
                "bad: invalid heap pointer at byte 0x412",
            ),
            (
                one(0x412, &[0, 11]),
                "bad: invalid heap pointer at byte 0x412",
            ),
            (
                one(0x412, &[0xff, 0xfe]),
                "bad: invalid pointer at byte 0x416",
            ),
            // Entries: repeated address, shared name, name past the end.
            (
                one(0x418, &[2, 0]),
                "bad: symbol offsets out of order at byte 0x418",
            ),
            (one(0x41a, &[0, 0]), "bad: invalid pointer at byte 0x41a"),
            (
                one(0x41a, &[0xff, 0xff]),
                "bad: invalid pointer at byte 0x41a",
            ),
            // Names: without an end, into the next block, empty.
            (one(0x424, &[0xff]), "bad: unterminated name at byte 0x424"),
            (one(0x41d, &[0]), "bad: invalid pointer at byte 0x400"),
            (one(0x424, &[0x80]), "bad: invalid label at byte 0x424"),
            // Characters, the last one only in a name outside the window.
            (one(0x407, &[7]), "bad: invalid label at byte 0x41c"),
            (one(0x407, &[0xe9]), "bad: invalid label at byte 0x41c"),
            (
                patch(&[(0x40f, &[7]), (0x41d, &[0x40])]),
                "bad: invalid label at byte 0x424",
            ),
            (
                deb2(&[(0x200, "a".repeat(1025))]),
                "bad: name too long at byte 0x18",
            ),
            (
                [&good[..], &[0, 0, 1]].concat(),
                "bad: unexpected data at byte 0x427",
            ),
            (
                deb2(&owned(&[(0x400, "Far")])),
                "bad: no symbols in this mapping (1 skipped)",
            ),
        ],
    );
    refuse(ConvSymLog, &[([0xff_u8], "bad: invalid UTF-8")]);
    refuse(AsListing, &[([0xff_u8], "bad: invalid UTF-8")]);
}

#[test]
fn deb2_accepts_the_longest_name_and_zero_padding() {
    let name = "a".repeat(1024);
    let mut table = deb2(&[(0x200, name.clone())]);
    table.extend([0, 0]);
    let scope = window(0x200);
    let mut index = QualifiedSymbols::default();
    index
        .load_program(scope, ConvSymDeb2, M68K, "a.deb2", &table)
        .unwrap();
    assert_eq!(labels(&index, scope), [(0x200, name)]);
}

#[test]
fn damaged_deb2_tables_never_panic() {
    let good = small_deb2();
    let mut index = QualifiedSymbols::default();
    let mut load =
        |table: &[u8]| index.load_program(window(0x200), ConvSymDeb2, M68K, "a.deb2", table);
    for end in 0..good.len() {
        assert!(load(&good[..end]).is_err(), "{end}");
    }
    for at in (0..8).chain(0x400..good.len()) {
        for bit in 0..8 {
            let mut table = good.clone();
            table[at] ^= 1 << bit;
            // Some flips only change a name or an address.
            if let Ok(result) = load(&table) {
                assert_eq!(result.loaded + result.skipped, 3);
            }
        }
    }
}
