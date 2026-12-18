// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 symbol and source importers, against sidecars that DASM,
//! batari Basic, ca65/ld65, cc65, ACME and 64tass wrote for original programs.
//! The fixtures are described in `fixtures/a2600/README.md`.
use top_probe::a2600::{A2600Symbols, Place, Sidecar, detect, image_offset};

const DASM_SYM: &str = include_str!("fixtures/a2600/dasm/game.sym");
const DASM_LST: &str = include_str!("fixtures/a2600/dasm/game.lst");
const BB_SYM: &str = include_str!("fixtures/a2600/bb/game.bas.sym");
const BB_LST: &str = include_str!("fixtures/a2600/bb/game.bas.lst");
const CA65_DBG: &str = include_str!("fixtures/a2600/ca65/game.dbg");
const CC65_DBG: &str = include_str!("fixtures/a2600/cc65/game.dbg");
const ACME_SYM: &str = include_str!("fixtures/a2600/acme/game.sym");
const ACME_VICE: &str = include_str!("fixtures/a2600/acme/game.vice");
const ACME_REP: &str = include_str!("fixtures/a2600/acme/game.rep");
const TASS_LBL: &str = include_str!("fixtures/a2600/tass/game.lbl");
const TASS_VICE: &str = include_str!("fixtures/a2600/tass/game.vice");
const TASS_LST: &str = include_str!("fixtures/a2600/tass/game.lst");

/// A place in the cartridge window at the given image offset.
fn rom(address: u32, image: u32) -> Place {
    Place::new(address, Some(image))
}

/// A place on the bus with no bank.
fn bus(address: u32) -> Place {
    Place::new(address, None)
}

fn dasm() -> A2600Symbols {
    let mut symbols = A2600Symbols::default();
    let warnings = symbols
        .add_dasm("game.sym", DASM_SYM, Some(("game.lst", DASM_LST)))
        .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    symbols
}

#[test]
fn dasm_labels_carry_the_bank_their_listing_puts_them_in() {
    let symbols = dasm();
    // Both banks are reached through the window at $F000.
    assert_eq!(symbols.lookup("Reset"), Some(rom(0xf000, 0)));
    assert_eq!(symbols.lookup("Bank1Entry"), Some(rom(0xf000, 0x1000)));
    assert_eq!(symbols.lookup("Reset").unwrap().bank(), Some(0));
    assert_eq!(symbols.lookup("Bank1Entry").unwrap().bank(), Some(1));
    assert_eq!(symbols.lookup("ClearLoop"), Some(rom(0xf007, 7)));
    assert_eq!(symbols.lookup("Bank0Sub"), Some(rom(0xf015, 0x15)));
    assert_eq!(symbols.lookup("Bank1Table"), Some(rom(0xf010, 0x1010)));
    // A local label keeps its source spelling.
    assert_eq!(symbols.lookup(".again"), Some(rom(0xf002, 0x1002)));
    assert_eq!(symbols.lookup("again"), None);
    // Registers, RAM and constants have no bank.
    assert_eq!(symbols.lookup("COLUBK"), Some(bus(0x09)));
    assert_eq!(symbols.lookup("FRAME"), Some(bus(0x80)));
    assert_eq!(symbols.lookup("SWCHA"), Some(bus(0x280)));
    assert_eq!(symbols.lookup("INCLUDED_FLAG"), Some(bus(0xfe)));
    assert_eq!(symbols.entries().count(), 15);
    assert!(symbols.entries().all(|symbol| symbol.origin == "game.sym"));
}

#[test]
fn addresses_are_the_six_five_oh_seven_s_thirteen_bits() {
    let symbols = dasm();
    assert_eq!(rom(0xf000, 0).address, 0x1000);
    assert_eq!(rom(0xd000, 0), rom(0x1000, 0));
    assert_eq!(symbols.lookup("Reset").unwrap().address, 0x1000);
}

#[test]
fn dasm_names_resolve_through_the_image_offset() {
    let symbols = dasm();
    assert_eq!(symbols.resolve(0xf003, Some(3)), Some(("Reset", 3)));
    // The same bus address, one bank later.
    assert_eq!(symbols.resolve(0xf003, Some(0x1003)), Some((".again", 1)));
    assert_eq!(symbols.resolve(0xf012, Some(0x12)), Some(("MainLoop", 3)));
    // A cartridge address is not named without a bank, because no symbol
    // without one lives there.
    assert_eq!(symbols.resolve(0xf003, None), None);
    assert_eq!(symbols.resolve(0x0082, None), Some(("FRAME", 2)));
    assert_eq!(symbols.resolve(0x0009, None), Some(("COLUBK", 0)));
}

#[test]
fn dasm_rows_are_keyed_by_bank() {
    let symbols = dasm();
    let lines = symbols.source();
    assert!(lines.has_data());
    assert_eq!(lines.line_for(0xf000, Some(0)), Some(("game.asm", 20)));
    assert_eq!(lines.line_for(0xf000, Some(0x1000)), Some(("game.asm", 51)));
    assert_eq!(lines.line_for(0xf000, None), None);
    // A row covers the bytes it emitted and no more.
    assert_eq!(lines.line_for(0xf013, Some(0x13)), Some(("game.asm", 32)));
    assert_eq!(lines.line_for(0xf024, Some(0x24)), None);
    assert_eq!(lines.places_for("game.asm", 20), [rom(0xf000, 0)]);
    assert_eq!(lines.places_for("game.asm", 51), [rom(0xf000, 0x1000)]);
    // Source lines without code have no places; the next line with code does.
    assert!(lines.places_for("game.asm", 19).is_empty());
    let (line, places) = lines.code_at_or_after("game.asm", 18).unwrap();
    assert_eq!((line, places), (20, &[rom(0xf000, 0)][..]));
    assert_eq!(lines.code_at_or_after("game.asm", 65), None);
    // The vector rows were assembled at $1FFC with `RORG $FFFC`.
    assert_eq!(lines.places_for("game.asm", 44), [rom(0xfffc, 0xffc)]);
    assert_eq!(lines.places_for("game.asm", 63), [rom(0xfffc, 0x1ffc)]);
    // The included file only assigns, so it holds no code.
    assert_eq!(lines.files().collect::<Vec<_>>(), ["game.asm"]);
    assert_eq!(lines.resolve_file("game.asm"), Some("game.asm"));
}

#[test]
fn a_dasm_symbol_file_alone_names_a_bus_address_with_its_first_alias() {
    let mut symbols = A2600Symbols::default();
    assert!(
        symbols
            .add_dasm("game.sym", DASM_SYM, None)
            .unwrap()
            .is_empty()
    );
    assert_eq!(symbols.lookup("Reset"), Some(bus(0xf000)));
    assert_eq!(symbols.lookup("Bank1Entry"), Some(bus(0xf000)));
    // `Bank1Entry` comes before `Reset` in the file.
    assert_eq!(symbols.resolve(0xf001, None), Some(("Bank1Entry", 1)));
    assert_eq!(symbols.resolve(0xf001, Some(1)), Some(("Bank1Entry", 1)));
    assert!(!symbols.source().has_data());
}

#[test]
fn dasm_input_errors_leave_the_table_unchanged() {
    let mut symbols = A2600Symbols::default();
    let error = symbols
        .add_dasm("game.sym", "Reset f000\n", None)
        .unwrap_err();
    assert_eq!(error, "game.sym: not a DASM symbol file");
    let banner = "--- Symbol List (sorted by symbol)\n";
    let error = symbols
        .add_dasm("game.sym", &format!("{banner}Reset f000\nBroken\n"), None)
        .unwrap_err();
    assert!(error.starts_with("game.sym: line 3:"), "{error}");
    let error = symbols
        .add_dasm("game.sym", &format!("{banner}Reset zz\n"), None)
        .unwrap_err();
    assert!(error.starts_with("game.sym: line 2:"), "{error}");
    let error = symbols
        .add_dasm("game.sym", DASM_SYM, Some(("game.lst", "nonsense\n")))
        .unwrap_err();
    assert_eq!(error, "game.lst: not a DASM listing");
    assert_eq!(symbols.entries().count(), 0);
    assert!(!symbols.source().has_data());
}

#[test]
fn values_beyond_the_address_space_are_skipped_with_a_warning() {
    let mut symbols = A2600Symbols::default();
    let text =
        "--- Symbol List (sorted by symbol)\nBig 10000\nSmall 1234\n--- End of Symbol List.\n";
    let warnings = symbols.add_dasm("game.sym", text, None).unwrap();
    assert_eq!(
        warnings,
        ["game.sym: 1 values above $FFFF are not addresses and were skipped"]
    );
    assert_eq!(symbols.lookup("Big"), None);
    assert_eq!(symbols.lookup("Small"), Some(bus(0x1234)));
}

fn basic() -> (A2600Symbols, Vec<String>) {
    let mut symbols = A2600Symbols::default();
    let warnings = symbols
        .add_dasm("game.bas.sym", BB_SYM, Some(("game.bas.lst", BB_LST)))
        .unwrap();
    (symbols, warnings)
}

#[test]
fn batari_basic_labels_and_statements_come_through_dasm() {
    let (symbols, warnings) = basic();
    // The excerpt leaves out two kernel labels the symbol file keeps.
    assert_eq!(
        warnings,
        ["game.bas.sym: 2 cartridge symbols are not in the listing and have no bank"]
    );
    assert_eq!(symbols.lookup("game"), Some(rom(0xf45d, 0x45d)));
    assert_eq!(symbols.lookup(".mainloop"), Some(rom(0xf479, 0x479)));
    assert_eq!(symbols.lookup(".moveup"), Some(rom(0xf498, 0x498)));
    assert_eq!(symbols.lookup("playerL03_0"), Some(rom(0xf4a2, 0x4a2)));
    assert_eq!(symbols.lookup("start"), Some(bus(0xf000)));
    assert_eq!(symbols.lookup("x"), Some(bus(0xeb)));
    // The numbered statement labels are not names: the source rows say it all.
    assert_eq!(symbols.lookup(".L07"), None);
    assert_eq!(symbols.resolve(0xf47b, Some(0x47b)), Some((".mainloop", 2)));
    assert_eq!(
        symbols.resolve(0xf4a2, Some(0x4a2)),
        Some(("playerL03_0", 0))
    );
}

#[test]
fn batari_basic_rows_report_lines_of_the_basic_source() {
    let (symbols, _) = basic();
    let lines = symbols.source();
    assert_eq!(lines.line_for(0xf469, Some(0x469)), Some(("game.bas", 10)));
    assert_eq!(lines.line_for(0xf481, Some(0x481)), Some(("game.bas", 15)));
    assert_eq!(lines.line_for(0xf4a1, Some(0x4a1)), Some(("game.bas", 22)));
    assert_eq!(lines.places_for("game.bas", 22), [rom(0xf4a1, 0x4a1)]);
    assert_eq!(lines.places_for("game.bas", 4).len(), 6);
    assert_eq!(lines.places_for("game.bas", 21).len(), 4);
    let (line, _) = lines.code_at_or_after("game.bas", 20).unwrap();
    assert_eq!(line, 21);
    // Data after the last statement belongs to no statement: it keeps the
    // lines of the generated file.
    assert_eq!(
        lines.line_for(0xf4a2, Some(0x4a2)),
        Some(("game.bas.asm", 1729))
    );
    assert_eq!(
        lines.files().collect::<Vec<_>>(),
        ["game.bas", "game.bas.asm"]
    );
}

fn ca65(file: &str, text: &str) -> A2600Symbols {
    let mut symbols = A2600Symbols::default();
    let warnings = symbols.add_ca65(file, text).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    symbols
}

#[test]
fn ca65_symbols_take_their_bank_from_the_linked_offset() {
    let symbols = ca65("game.dbg", CA65_DBG);
    assert_eq!(symbols.lookup("Reset"), Some(rom(0xf000, 0)));
    assert_eq!(symbols.lookup("Bank1Entry"), Some(rom(0xf000, 4096)));
    assert_eq!(symbols.lookup("Bank1Entry").unwrap().bank(), Some(1));
    assert_eq!(symbols.lookup("MainLoop"), Some(rom(0xf00c, 12)));
    assert_eq!(symbols.lookup("SwitchToBank1"), Some(rom(0xf01b, 27)));
    assert_eq!(symbols.lookup("Bank1Table"), Some(rom(0xf010, 4112)));
    // A cheap local belongs to the label before it.
    assert_eq!(symbols.lookup("Reset:@clear"), Some(rom(0xf007, 7)));
    assert_eq!(symbols.lookup("Bank1Entry:@again"), Some(rom(0xf002, 4098)));
    assert_eq!(symbols.lookup("@clear"), None);
    assert_eq!(symbols.lookup("FRAME"), Some(bus(0x80)));
    assert_eq!(symbols.lookup("COLUBK"), Some(bus(0x09)));
    assert_eq!(symbols.entries().count(), 14);
    assert_eq!(symbols.resolve(0xf00f, Some(15)), Some(("MainLoop", 3)));
    assert_eq!(
        symbols.resolve(0xf003, Some(4099)),
        Some(("Bank1Entry:@again", 1))
    );
}

#[test]
fn ca65_lines_follow_the_spans_into_each_bank() {
    let symbols = ca65("game.dbg", CA65_DBG);
    let lines = symbols.source();
    assert_eq!(lines.line_for(0xf000, Some(0)), Some(("game.s", 14)));
    assert_eq!(lines.line_for(0xf000, Some(4096)), Some(("game.s", 40)));
    assert_eq!(lines.line_for(0xf00c, Some(12)), Some(("game.s", 23)));
    assert_eq!(lines.line_for(0xf00e, Some(14)), Some(("game.s", 23)));
    assert_eq!(lines.places_for("game.s", 19), [rom(0xf007, 7)]);
    assert_eq!(lines.places_for("game.s", 36), [rom(0xfffc, 4092)]);
    assert_eq!(lines.places_for("game.s", 51), [rom(0xfffc, 8188)]);
    assert_eq!(lines.files().collect::<Vec<_>>(), ["game.s"]);
}

#[test]
fn cc65_c_lines_win_over_the_assembly_generated_for_them() {
    let symbols = ca65("game.dbg", CC65_DBG);
    assert_eq!(symbols.lookup("reset"), Some(rom(0xf000, 0)));
    assert_eq!(symbols.lookup("_paint"), Some(rom(0xf008, 8)));
    assert_eq!(symbols.lookup("_kernel"), Some(rom(0xf012, 18)));
    // A label inside a procedure is qualified by it.
    assert_eq!(symbols.lookup("_kernel::L000C"), Some(rom(0xf012, 18)));
    assert_eq!(symbols.lookup("_frame"), Some(bus(0x80)));
    let lines = symbols.source();
    assert_eq!(lines.line_for(0xf008, Some(8)), Some(("main.c", 9)));
    // The second instruction of the C statement is not an assembly line.
    assert_eq!(lines.line_for(0xf00a, Some(10)), Some(("main.c", 9)));
    assert_eq!(lines.line_for(0xf012, Some(18)), Some(("main.c", 16)));
    assert_eq!(lines.line_for(0xf018, Some(24)), Some(("main.c", 18)));
    // Start-up code has no C source.
    assert_eq!(lines.line_for(0xf000, Some(0)), Some(("start.s", 4)));
    assert_eq!(lines.places_for("main.c", 10), [rom(0xf00d, 13)]);
    assert_eq!(lines.files().collect::<Vec<_>>(), ["main.c", "start.s"]);
    assert_eq!(lines.resolve_file("main.c"), Some("main.c"));
}

#[test]
fn ca65_input_errors_leave_the_table_unchanged() {
    let mut symbols = A2600Symbols::default();
    let error = symbols.add_ca65("game.dbg", "nonsense\n").unwrap_err();
    assert_eq!(error, "game.dbg: not an ld65 debug info file");
    let error = symbols
        .add_ca65("game.dbg", "version\tmajor=1,minor=0\n")
        .unwrap_err();
    assert_eq!(error, "game.dbg: line 1: unsupported debug info version");
    let broken = CA65_DBG.replace("name=\"Reset\"", "nam=\"Reset\"");
    let error = symbols.add_ca65("game.dbg", &broken).unwrap_err();
    assert!(error.starts_with("game.dbg: line "), "{error}");
    let lost = CA65_DBG.replace("line\tid=0,file=0", "line\tid=0,file=9");
    let error = symbols.add_ca65("game.dbg", &lost).unwrap_err();
    assert_eq!(error, "game.dbg: line record names unknown file 9");
    assert_eq!(symbols.entries().count(), 0);
    assert!(!symbols.source().has_data());
}

fn acme_with_report() -> A2600Symbols {
    let mut symbols = A2600Symbols::default();
    let warnings = symbols
        .add_labels("game.sym", ACME_SYM, Some(("game.rep", ACME_REP)))
        .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    symbols
}

#[test]
fn acme_labels_alone_have_a_bus_address_and_no_bank() {
    for (file, text) in [("game.sym", ACME_SYM), ("game.vice", ACME_VICE)] {
        let mut symbols = A2600Symbols::default();
        assert!(symbols.add_labels(file, text, None).unwrap().is_empty());
        assert_eq!(symbols.lookup("Reset"), Some(bus(0xf000)));
        assert_eq!(symbols.lookup("Bank1Table"), Some(bus(0xf010)));
        assert_eq!(symbols.lookup("INCLUDED_FLAG"), Some(bus(0xfe)));
        assert_eq!(symbols.entries().count(), 12);
        assert!(!symbols.source().has_data());
    }
}

#[test]
fn an_acme_report_gives_labels_their_bank_and_rows_their_lines() {
    let symbols = acme_with_report();
    assert_eq!(symbols.lookup("Reset"), Some(rom(0xf000, 0)));
    assert_eq!(symbols.lookup("Bank1Entry"), Some(rom(0xf000, 0x1000)));
    assert_eq!(symbols.lookup("MainLoop"), Some(rom(0xf00c, 0xc)));
    assert_eq!(symbols.lookup("Bank1Table"), Some(rom(0xf010, 0x1010)));
    assert_eq!(symbols.lookup("COLUBK"), Some(bus(0x09)));
    assert_eq!(symbols.resolve(0xf012, Some(0x12)), Some(("Bank0Sub", 0)));
    let lines = symbols.source();
    assert_eq!(lines.line_for(0xf000, Some(0)), Some(("game.asm", 16)));
    assert_eq!(lines.line_for(0xf000, Some(0x1000)), Some(("game.asm", 46)));
    assert_eq!(lines.places_for("game.asm", 54), [rom(0xf010, 0x1010)]);
    assert_eq!(lines.places_for("game.asm", 39), [rom(0xfffc, 0xffc)]);
    assert_eq!(lines.places_for("game.asm", 58), [rom(0xfffc, 0x1ffc)]);
    assert_eq!(lines.files().collect::<Vec<_>>(), ["game.asm"]);
}

#[test]
fn tass_labels_alone_have_a_bus_address_and_no_bank() {
    for (file, text, count) in [("game.lbl", TASS_LBL, 12), ("game.vice", TASS_VICE, 8)] {
        let mut symbols = A2600Symbols::default();
        assert!(symbols.add_labels(file, text, None).unwrap().is_empty());
        assert_eq!(symbols.lookup("Reset"), Some(bus(0xf000)));
        assert_eq!(symbols.lookup("Bank1Entry"), Some(bus(0xf000)));
        assert_eq!(symbols.entries().count(), count);
    }
}

#[test]
fn a_tass_listing_gives_labels_their_bank() {
    let mut symbols = A2600Symbols::default();
    let warnings = symbols
        .add_labels("game.lbl", TASS_LBL, Some(("game.lst", TASS_LST)))
        .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(symbols.lookup("Reset"), Some(rom(0xf000, 0)));
    assert_eq!(symbols.lookup("Bank1Entry"), Some(rom(0xf000, 0x1000)));
    assert_eq!(symbols.lookup("MainLoop"), Some(rom(0xf00c, 0xc)));
    assert_eq!(symbols.lookup("Bank1Table"), Some(rom(0xf010, 0x1010)));
    assert_eq!(symbols.lookup("COLUBK"), Some(bus(0x09)));
    assert_eq!(
        symbols.resolve(0xf003, Some(0x1003)),
        Some(("Bank1Entry", 3))
    );
    // The listing has no line numbers.
    assert!(!symbols.source().has_data());
}

#[test]
fn tass_locals_in_vice_form_are_banked_by_exact_address() {
    let mut symbols = A2600Symbols::default();
    symbols
        .add_labels("game.vice", TASS_VICE, Some(("game.lst", TASS_LST)))
        .unwrap();
    assert_eq!(symbols.lookup("Reset:_clear"), Some(rom(0xf007, 7)));
    assert_eq!(
        symbols.lookup("Bank1Entry:_again"),
        Some(rom(0xf002, 0x1002))
    );
    assert_eq!(symbols.lookup("Reset"), Some(rom(0xf000, 0)));
}

#[test]
fn label_files_reject_what_is_not_theirs() {
    let mut symbols = A2600Symbols::default();
    let error = symbols.add_labels("game.sym", DASM_SYM, None).unwrap_err();
    assert_eq!(error, "game.sym: unknown label format");
    let error = symbols
        .add_labels("game.sym", "Reset = $f000\nOops = $zz\n", None)
        .unwrap_err();
    assert!(error.starts_with("game.sym: line 2:"), "{error}");
    let error = symbols
        .add_labels("game.vice", "al C:f000\n", None)
        .unwrap_err();
    assert!(error.starts_with("game.vice: line 1:"), "{error}");
    let error = symbols
        .add_labels("game.sym", ACME_SYM, Some(("game.lst", DASM_LST)))
        .unwrap_err();
    assert_eq!(error, "game.lst: not an ACME report or a 64tass listing");
    assert_eq!(symbols.entries().count(), 0);
}

#[test]
fn a_text_map_names_banks_and_wins_over_an_importer() {
    let mut symbols = A2600Symbols::default();
    symbols
        .add_map(
            "game.map",
            "# hand-made\na2600 1:F000 bank1_main\na2600 F800 Reset # entry\na2600 80 counter\n",
        )
        .unwrap();
    assert_eq!(symbols.lookup("bank1_main"), Some(rom(0xf000, 0x1000)));
    assert_eq!(symbols.lookup("Reset"), Some(bus(0xf800)));
    assert_eq!(symbols.lookup("counter"), Some(bus(0x80)));
    let warnings = symbols
        .add_dasm("game.sym", DASM_SYM, Some(("game.lst", DASM_LST)))
        .unwrap();
    assert_eq!(
        warnings,
        ["game.sym: Reset at $1000 conflicts with game.map at $1800"]
    );
    assert_eq!(symbols.lookup("Reset"), Some(bus(0xf800)));
    assert_eq!(symbols.lookup("Bank1Entry"), Some(rom(0xf000, 0x1000)));
}

#[test]
fn text_map_errors_are_atomic() {
    let mut symbols = A2600Symbols::default();
    for bad in [
        "m68k 100 main",
        "a2600 10000 far",
        "a2600 +2 bad",
        "a2600 1:80 ram",
        "a2600 1000:F000 far",
        "a2600 x:F000 bank",
        "a2600 F000",
        "a2600 F000 a b",
        "a2600 F001 temp",
    ] {
        let error = symbols
            .add_map("game.map", &format!("a2600 F000 temp\n{bad}"))
            .unwrap_err();
        assert!(error.starts_with("game.map:2:"), "{error}");
        assert_eq!(symbols.lookup("temp"), None);
    }
}

#[test]
fn sidecars_are_classified_by_their_text() {
    for (text, expected) in [
        ("a2600 1:F000 name\n", Sidecar::Map),
        (DASM_SYM, Sidecar::DasmSymbols),
        (DASM_LST, Sidecar::DasmListing),
        (BB_SYM, Sidecar::DasmSymbols),
        (BB_LST, Sidecar::DasmListing),
        (CA65_DBG, Sidecar::Ca65DebugInfo),
        (CC65_DBG, Sidecar::Ca65DebugInfo),
        (ACME_SYM, Sidecar::Labels),
        (ACME_VICE, Sidecar::Labels),
        (ACME_REP, Sidecar::AcmeReport),
        (TASS_LBL, Sidecar::Labels),
        (TASS_VICE, Sidecar::Labels),
        (TASS_LST, Sidecar::TassListing),
    ] {
        assert_eq!(detect(text), Some(expected));
    }
    assert_eq!(detect("hello\nworld\n"), None);
    assert_eq!(detect(""), None);
}

#[test]
fn a_map_is_recognised_past_blank_and_hash_comment_lines_only() {
    // What `add_map` accepts is what `detect` calls a map.
    assert_eq!(
        detect("# generated\n\n  # more\na2600 1:F000 name\n"),
        Some(Sidecar::Map)
    );
    // A `;` line is not a map comment, so the map line after it is not found
    // and the file is not misrouted to the map importer.
    assert_eq!(detect("; note\na2600 1:F000 name\n"), None);
    // An ACME report still starts with its `;` banner.
    assert_eq!(detect(ACME_REP), Some(Sidecar::AcmeReport));
}

#[test]
fn a_line_key_names_the_line_a_byte_is_in_and_the_bank_keeps_them_apart() {
    let symbols = dasm();
    let lines = symbols.source();
    let key = |address, image| lines.line_key(address, image);
    // Two bytes of one row are one line, and the key agrees with `line_for`.
    assert!(key(0xf000, Some(0)).is_some());
    assert_eq!(key(0xf013, Some(0x13)), key(0xf014, Some(0x14)));
    // The same bus address in the other bank is another line.
    assert_ne!(key(0xf000, Some(0)), key(0xf000, Some(0x1000)));
    assert_eq!(key(0xf024, Some(0x24)), None);
    assert_eq!(key(0xf000, None), None);
}

#[test]
fn a_host_records_the_text_of_the_files_the_rows_name() {
    let mut symbols = dasm();
    let rows = symbols.source_mut();
    assert_eq!(rows.text("game.asm"), None);
    rows.set_text("game.asm", Ok("one\ntwo\n".to_string()));
    rows.set_text("equates.inc", Err("no such file".to_string()));
    assert_eq!(rows.text("game.asm"), Some(Ok("one\ntwo\n")));
    assert_eq!(rows.text("equates.inc"), Some(Err("no such file")));
    assert!(!symbols.is_empty());
    assert!(A2600Symbols::default().is_empty());
}

#[test]
fn the_image_offset_of_a_banked_byte_is_its_bank_and_its_place_in_the_bank() {
    // 4 KiB banks: the mirrors of the window are one byte.
    assert_eq!(image_offset(0, 4096, 0xf005), 5);
    assert_eq!(image_offset(1, 4096, 0xf010), 0x1010);
    assert_eq!(image_offset(1, 4096, 0x1010), 0x1010);
    // 1 KiB segments.
    assert_eq!(image_offset(3, 1024, 0xf123), 3 * 1024 + 0x123);
    // A board that reports no bank length is one byte, never a division by zero.
    assert_eq!(image_offset(0, 0, 0xf005), 0);
}
