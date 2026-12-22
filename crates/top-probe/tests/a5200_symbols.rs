// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 symbol and source importers. The cc65 fixture is described in
//! `fixtures/a5200/README.md`; the other samples are written by hand from the
//! assemblers' public documentation (U-1958).
use top_probe::a5200::{A5200Symbols, ErrorKind, Place, Sidecar, detect};

const CC65_DBG: &str = include_str!("fixtures/a5200/cc65/game.dbg");

const MADS_LAB: &str = "mads 2.1.0\n\
Label table:\n\
00\t2000\tMAIN\n\
01\t4000\tDRAW\n\
01\t4003\tDRAW.LOOP\n\
02\t4000\tSOUND\n\
00\t201C\tLOOP::1\n\
FFFF\t2040\tCLEAR\n\
FFFE\t0004\tPOINT\n";

const MADS_LST: &str = "mads 2.1.0\n\
Source: game.asm\n\
     1\t\t\t; a comment\n\
     2 = 00,D01A\tcolbk equ $d01a\n\
     3 2000-2002> A9 00\t\tlda #0\n\
     4 2002 8D 1A D0\t\tsta colbk\n\
     5 01,4000 EA\t\tnop\n\
     6 02,4000 60\t\trts\n";

const XASM_LST: &str = "xasm 3.2.0\n\
     1 2000 A9 00          \tlda #0\n\
     2 FFFF> 2002-2002> EA\tnop\n\
Label table:\n\
       2000 START\n\
n      2002 UNUSED\n";

const ATASM_LST: &str = "mads 1.0\n\
18 2000  00 00 .sin angle,256\n\
19 2002  60 rts\n";

const ATASM_SYM: &str = "Equates:\n\
 COLBK: D01A\n\
Symbol table:\n\
 START =$2000\n\
 HUGE = 12345\n";

const DASM_SYM: &str = "--- Symbol List (sorted by symbol)\n\
Bank1                    4000              (R )\n\
COLBK                    c01a\n\
Start                    4000              (R )\n\
--- End of Symbol List.\n";

const DASM_LST: &str = "------- FILE game.asm LEVEL 1 PASS 1\n\
      1  4000\t\t\t\t      org\t$4000\n\
      2  4000\t\t\t\t   Start\n\
      3  4000\t\t       ea\t      nop\n\
      4  5000\t\t\t\t      org\t$5000\n\
      5  5000\t\t\t\t      rorg\t$4000\n\
      6  5000\t\t\t\t   Bank1\n\
      7  5000\t\t       60\t      rts\n";

fn banked(bank: u16, address: u16) -> Place {
    Place::banked(bank, address)
}

#[test]
fn cc65_atari5200_debug_info_gives_symbols_and_c_lines() {
    assert_eq!(detect(CC65_DBG), Some(Sidecar::Ld65DebugInfo));
    let mut symbols = A5200Symbols::default();
    symbols.add_ld65("game.dbg", CC65_DBG).unwrap();
    // The image starts at $8000, so `_step` is byte 12 of it.
    assert_eq!(symbols.lookup("_step"), Some(Place::new(0x800c, Some(12))));
    assert_eq!(symbols.lookup("_main"), Some(Place::new(0x8010, Some(16))));
    // RAM has no image offset.
    assert_eq!(symbols.lookup("_ticks"), Some(Place::new(0x0245, None)));
    assert_eq!(symbols.resolve(0x800e, 0, Some(14)), Some(("_step", 2)));
    assert_eq!(symbols.line_for(0x800c, 0, Some(12)), Some(("game.c", 5)));
    assert_eq!(symbols.line_for(0x8013, 0, Some(19)), Some(("game.c", 12)));
    assert_eq!(
        symbols.places_for("game.c", 11),
        [Place::new(0x8010, Some(16))]
    );
}

#[test]
fn mads_label_table_keeps_banks_apart() {
    assert_eq!(detect(MADS_LAB), Some(Sidecar::LabelTable));
    let mut symbols = A5200Symbols::default();
    assert!(
        symbols
            .add_label_table("game.lab", MADS_LAB)
            .unwrap()
            .is_empty()
    );
    assert_eq!(symbols.lookup("DRAW"), Some(banked(1, 0x4000)));
    assert_eq!(symbols.lookup("SOUND"), Some(banked(2, 0x4000)));
    assert_eq!(symbols.lookup("CLEAR"), Some(banked(0, 0x2040)));
    assert_eq!(symbols.lookup("POINT"), None);
    assert_eq!(symbols.resolve(0x4001, 1, None), Some(("DRAW", 1)));
    assert_eq!(symbols.resolve(0x4001, 2, None), Some(("SOUND", 1)));
    // A bank without its own name there falls back to bank 0.
    assert_eq!(symbols.resolve(0x2001, 2, None), Some(("MAIN", 1)));
    assert_eq!(banked(1, 0x4000).to_string(), "01:4000");
    assert_eq!(banked(0, 0x2000).to_string(), "2000");
}

#[test]
fn mads_listing_gives_banked_lines_and_assignments() {
    assert_eq!(detect(MADS_LST), Some(Sidecar::Listing));
    let mut symbols = A5200Symbols::default();
    symbols.add_listing("game.lst", MADS_LST).unwrap();
    assert_eq!(symbols.lookup("colbk"), Some(banked(0, 0xd01a)));
    assert_eq!(symbols.line_for(0x2000, 0, None), Some(("game.asm", 3)));
    assert_eq!(symbols.line_for(0x2004, 0, None), Some(("game.asm", 4)));
    assert_eq!(symbols.line_for(0x4000, 1, None), Some(("game.asm", 5)));
    assert_eq!(symbols.line_for(0x4000, 2, None), Some(("game.asm", 6)));
    assert_eq!(symbols.places_for("game.asm", 6), [banked(2, 0x4000)]);
}

#[test]
fn xasm_listing_and_its_closing_label_table() {
    let mut symbols = A5200Symbols::default();
    symbols.add_listing("demo.lst", XASM_LST).unwrap();
    assert_eq!(symbols.lookup("START"), Some(banked(0, 0x2000)));
    assert_eq!(symbols.lookup("UNUSED"), Some(banked(0, 0x2002)));
    assert_eq!(symbols.line_for(0x2001, 0, None), Some(("demo.asm", 1)));
    assert_eq!(symbols.line_for(0x2002, 0, None), Some(("demo.asm", 2)));
}

#[test]
fn atasm_listing_and_symbol_export() {
    let mut symbols = A5200Symbols::default();
    symbols.add_listing("game.lst", ATASM_LST).unwrap();
    assert_eq!(symbols.line_for(0x2001, 0, None), Some(("game.asm", 18)));
    let warnings = symbols.add_atasm_symbols("game.sym", ATASM_SYM).unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(symbols.lookup("START"), Some(banked(0, 0x2000)));
    assert_eq!(symbols.lookup("COLBK"), Some(banked(0, 0xd01a)));
    assert_eq!(symbols.lookup("HUGE"), None);
}

#[test]
fn dasm_listing_separates_banks_by_image_offset() {
    assert_eq!(detect(DASM_SYM), Some(Sidecar::DasmSymbols));
    assert_eq!(detect(DASM_LST), Some(Sidecar::DasmListing));
    let mut symbols = A5200Symbols::default();
    let warnings = symbols
        .add_dasm("game.sym", DASM_SYM, Some(("game.lst", DASM_LST)))
        .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(symbols.lookup("Start"), Some(Place::new(0x4000, Some(0))));
    assert_eq!(
        symbols.lookup("Bank1"),
        Some(Place::new(0x4000, Some(0x1000)))
    );
    assert_eq!(symbols.lookup("COLBK"), Some(Place::new(0xc01a, None)));
    assert_eq!(symbols.line_for(0x4000, 0, Some(0)), Some(("game.asm", 3)));
    assert_eq!(
        symbols.line_for(0x4000, 0, Some(0x1000)),
        Some(("game.asm", 7))
    );
}

#[test]
fn malformed_input_is_a_typed_error_and_adds_nothing() {
    let mut symbols = A5200Symbols::default();
    let error = symbols
        .add_label_table("game.lab", "Label table:\n00\t2000\tA\n00\tZZZZ\tB\n")
        .unwrap_err();
    assert_eq!(error.line, Some(3));
    assert!(matches!(error.kind, ErrorKind::Malformed(_)));
    assert_eq!(error.to_string(), "game.lab: line 3: invalid value");
    let error = symbols
        .add_listing("game.lst", "     1 2000 EA\tnop\n     2 ZZ,4000 EA\tnop\n")
        .unwrap_err();
    assert_eq!(error.line, Some(2));
    for bad in ["", "not a sidecar\n", "\u{e9}\u{2014}\n"] {
        for result in [
            symbols.add_label_table("bad", bad),
            symbols.add_listing("bad", bad),
            symbols.add_atasm_symbols("bad", bad),
            symbols.add_ld65("bad", bad),
            symbols.add_dasm("bad", bad, None),
        ] {
            assert!(result.is_err(), "{bad:?}");
        }
    }
    assert!(matches!(
        symbols
            .add_ld65("v9.dbg", "version\tmajor=9,minor=0\n")
            .unwrap_err()
            .kind,
        ErrorKind::Parser(_)
    ));
    assert_eq!(symbols.entries().count(), 0);
    assert_eq!(symbols.files().count(), 0);
}

/// Cutting any sample anywhere gives a result, not a panic.
#[test]
fn truncated_input_never_panics() {
    for sample in [
        CC65_DBG, MADS_LAB, MADS_LST, XASM_LST, ATASM_LST, ATASM_SYM, DASM_SYM, DASM_LST,
    ] {
        for end in (0..sample.len().min(4096)).filter(|&end| sample.is_char_boundary(end)) {
            let cut = &sample[..end];
            let mut symbols = A5200Symbols::default();
            let _ = detect(cut);
            let _ = symbols.add_label_table("cut", cut);
            let _ = symbols.add_listing("cut", cut);
            let _ = symbols.add_atasm_symbols("cut", cut);
            let _ = symbols.add_ld65("cut", cut);
            let _ = symbols.add_dasm("cut", cut, Some(("cut", cut)));
            let _ = symbols.add_dasm("cut", DASM_SYM, Some(("cut", cut)));
        }
    }
}

#[test]
fn files_are_imported_by_content_and_a_bad_one_does_not_stop_the_rest() {
    let mut symbols = A5200Symbols::default();
    let messages = symbols.import_files(
        &[
            ("game.sym", DASM_SYM.as_bytes()),
            ("game.lst", DASM_LST.as_bytes()),
            ("junk.txt", b"nothing to see here\n"),
            ("game.elf", b"\x7fELF but nothing else"),
        ],
        0x8000,
    );
    assert!(symbols.lookup("Start").is_some());
    assert!(symbols.has_lines());
    for name in ["junk.txt", "game.elf"] {
        assert!(
            messages.iter().any(|message| message.contains(name)),
            "{messages:?}"
        );
    }
}

#[test]
fn source_lines_bind_by_base_name_and_move_to_the_next_line_with_code() {
    let mut symbols = A5200Symbols::default();
    symbols.add_ld65("game.dbg", CC65_DBG).unwrap();
    assert_eq!(symbols.resolve_file("game.c"), Some("game.c"));
    let (line, places) = symbols.code_at_or_after("game.c", 10).unwrap();
    assert_eq!((line, places), (11, &[Place::new(0x8010, Some(16))][..]));
    assert_eq!(
        symbols.line_key(0x800c, 0, Some(12)),
        symbols.line_key(0x800d, 0, Some(13))
    );
    assert_eq!(symbols.text("game.c"), None);
    symbols.set_text("game.c", Err("gone".into()));
    assert_eq!(symbols.text("game.c"), Some(Err("gone")));
}
