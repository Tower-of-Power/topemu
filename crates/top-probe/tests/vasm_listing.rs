// SPDX-License-Identifier: MPL-2.0
use top_probe::{listing::Cpu, symbols::Symbols};

const FILE: &str = "game.lst";
const LISTING: &str = include_str!("fixtures/vasm/game.lst");

#[test]
fn absolute_and_scoped_labels_resolve_on_the_68000() {
    let mut symbols = Symbols::default();
    assert!(symbols.add_vasm_listing(FILE, LISTING).unwrap().is_empty());
    assert_eq!(symbols.lookup("Vector"), Some((Cpu::M68k, 0)));
    assert_eq!(symbols.lookup("Start"), Some((Cpu::M68k, 0x200)));
    assert_eq!(symbols.lookup("m68k:Start.loop"), Some((Cpu::M68k, 0x202)));
    assert_eq!(symbols.lookup("Helper.loop"), Some((Cpu::M68k, 0x208)));
    assert_eq!(symbols.resolve(Cpu::M68k, 0x209), Some(("Helper.loop", 1)));
    assert_eq!(symbols.lookup(".loop"), None);
    assert_eq!(symbols.lookup("Count"), None);
    assert_eq!(symbols.lookup("z80:Start"), None);
}

#[test]
fn line_ranges_cover_emitted_bytes_and_keep_the_original_paths() {
    let mut symbols = Symbols::default();
    symbols.add_vasm_listing(FILE, LISTING).unwrap();
    let lines = symbols.source_lines();
    assert_eq!(lines.line_for(0), Some(("game.s", 3)));
    assert_eq!(lines.line_for(7), Some(("game.s", 3)));
    assert_eq!(lines.line_for(8), None);
    assert_eq!(lines.pcs_for("game.s", 3), [0]);
    assert_eq!(lines.pcs_for("game.s", 8), [0x202]);
    assert_eq!(lines.resolve_file("helper part.s"), Some("helper part.s"));
    assert_eq!(lines.pcs_for("helper part.s", 3), [0x208]);
    assert_eq!(lines.line_for(0x209), Some(("helper part.s", 3)));
    assert_eq!(lines.line_for(0x20a), None);
    assert_eq!(lines.pcs_for("game.s", 13), [0x240]);
    assert_eq!(lines.line_for(0x245), Some(("game.s", 13)));
    assert_eq!(lines.pcs_for("game.s", 16), [0x248]);
    assert_eq!(lines.line_for(0x25e), Some(("game.s", 16)));
    assert_eq!(lines.line_for(0x25f), None);
}

#[test]
fn macro_expansions_keep_their_bytes_free_of_synthetic_source_paths() {
    let mut symbols = Symbols::default();
    symbols.add_vasm_listing(FILE, LISTING).unwrap();
    symbols.load_sources(|path, _, _| match path {
        "game.s" | "helper part.s" => Ok(String::new()),
        other => panic!("unexpected source request for {other}"),
    });
    let lines = symbols.source_lines();
    assert_eq!(lines.resolve_file("Emit"), None);
    assert_eq!(lines.line_for(0x260), None);
    assert_eq!(lines.line_for(0x263), None);
    assert_eq!(lines.line_for(0x264), Some(("game.s", 23)));
}

#[test]
fn trailing_padding_is_removed_from_source_declarations() {
    let mut symbols = Symbols::default();
    let padded = LISTING.replace("F01  helper part.s\n", "F01  helper part.s \t \n");
    symbols.add_vasm_listing(FILE, &padded).unwrap();
    assert_eq!(
        symbols.source_lines().line_for(0x208),
        Some(("helper part.s", 3))
    );
}

#[test]
fn sign_extended_rows_and_dollar_suffixed_locals_map_to_the_68000_bus() {
    let mut symbols = Symbols::default();
    symbols
        .add_vasm_listing("high.lst", include_str!("fixtures/vasm/high.lst"))
        .unwrap();
    assert_eq!(symbols.lookup("Work.again$"), Some((Cpu::M68k, 0xff_0102)));
    assert_eq!(symbols.lookup("again$"), None);
    let lines = symbols.source_lines();
    assert_eq!(lines.line_for(0xff_0103), Some(("high.s", 4)));
    assert_eq!(lines.pcs_for("high.s", 4), [0xff_0102]);
}

#[test]
fn malformed_listings_leave_existing_debugger_data_intact() {
    let mut symbols = Symbols::default();
    symbols.add_map("game.sym", "m68k 200 Reset").unwrap();
    for (from, to, reason) in [
        (
            "F01  helper part.s",
            "F03  helper part.s",
            "unknown source ID",
        ),
        ("S02:00000208:", "Sff:00000208:", "unknown section ID"),
        ("66 FC", "z6 FC", "invalid byte row"),
        ("576=0x240", "576=0xzz", "invalid symbol address"),
        (
            "There have been no errors.",
            "",
            "expected a successful vasm",
        ),
    ] {
        let broken = LISTING.replace(from, to);
        let error = symbols.add_vasm_listing(FILE, &broken).unwrap_err();
        assert!(error.starts_with("game.lst: "), "{error}");
        assert!(error.contains(reason), "{error}");
        assert_eq!(symbols.lookup("Reset"), Some((Cpu::M68k, 0x200)));
        assert_eq!(symbols.lookup("Start"), None);
        assert!(symbols.source_lines().line_for(0x200).is_none());
    }
}

#[test]
fn listing_symbol_conflicts_keep_the_author_map_binding() {
    let mut symbols = Symbols::default();
    symbols.add_map("game.sym", "m68k 100 Start").unwrap();
    let warnings = symbols.add_vasm_listing(FILE, LISTING).unwrap();
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("m68k:Start at $200 conflicts with game.sym:1"));
    assert_eq!(symbols.lookup("Start"), Some((Cpu::M68k, 0x100)));
    assert_eq!(symbols.source_lines().pcs_for("game.s", 7), [0x200]);
}
