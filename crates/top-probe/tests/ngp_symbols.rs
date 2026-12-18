// SPDX-License-Identifier: MPL-2.0
//! The Neo Geo Pocket symbol importer: the text map, lookup and the sidecar
//! pipeline a host drives.
use std::fmt::Write;
use top_probe::ngp::{Cpu, MAX_DISTANCE, MAX_SYMBOLS, NgpSymbols, Sidecar, detect};

const MAP: &str = include_str!("fixtures/ngp/game.map");

fn loaded() -> NgpSymbols {
    let mut symbols = NgpSymbols::default();
    symbols.add_map("game.map", MAP).unwrap();
    symbols
}

fn error(text: &str) -> String {
    NgpSymbols::default()
        .add_map("game.map", text)
        .expect_err("the map is refused")
}

#[test]
fn the_fixture_names_both_cpus() {
    let symbols = loaded();
    assert!(!symbols.is_empty());
    assert_eq!(symbols.lookup(Cpu::Tlcs900, "Start"), Some(0x20_0040));
    assert_eq!(symbols.lookup(Cpu::Z80, "Start"), Some(0x100));
    assert_eq!(symbols.lookup(Cpu::Tlcs900, "SoundMailbox"), Some(0x7000));
    assert_eq!(symbols.lookup(Cpu::Z80, "SoundInit"), Some(0));
    assert_eq!(symbols.lookup(Cpu::Z80, "BiosVector"), None);
    assert_eq!(symbols.entries(Cpu::Tlcs900).count(), 7);
    assert_eq!(symbols.entries(Cpu::Z80).count(), 4);
    let first = symbols.entries(Cpu::Z80).next().unwrap();
    assert_eq!(first.origin, "game.map");
}

#[test]
fn an_address_is_named_by_the_nearest_name_at_or_before_it() {
    let symbols = loaded();
    assert_eq!(symbols.resolve(Cpu::Tlcs900, 0x20_0040), Some(("Start", 0)));
    assert_eq!(symbols.resolve(Cpu::Tlcs900, 0x20_0047), Some(("Start", 7)));
    assert_eq!(
        symbols.resolve(Cpu::Tlcs900, 0x20_0100),
        Some(("MainLoop", 0))
    );
    assert_eq!(
        symbols.resolve(Cpu::Tlcs900, 0xff_0021),
        Some(("BiosVector", 1))
    );
    assert_eq!(symbols.resolve(Cpu::Tlcs900, 0x4003), Some(("WorkBase", 3)));
    // Nothing is at or before the first name.
    assert_eq!(symbols.resolve(Cpu::Tlcs900, 0x100), None);
    assert_eq!(symbols.resolve(Cpu::Z80, 0x10), Some(("SoundTick", 0)));
    assert_eq!(symbols.resolve(Cpu::Z80, 0x17), Some(("SoundTick", 7)));
    assert_eq!(symbols.resolve(Cpu::Z80, 0x100), Some(("Start", 0)));
}

#[test]
fn the_two_cpus_have_separate_maps() {
    let symbols = loaded();
    // $0010 is a Z80 name, and a main-CPU address with no name before it.
    assert_eq!(symbols.resolve(Cpu::Z80, 0x10), Some(("SoundTick", 0)));
    assert_eq!(symbols.resolve(Cpu::Tlcs900, 0x10), None);
    // An address beyond a CPU's map has no name.
    assert_eq!(symbols.resolve(Cpu::Z80, 0x1_0000), None);
    assert_eq!(symbols.resolve(Cpu::Tlcs900, 0x100_0000), None);
}

#[test]
fn the_first_name_at_an_address_shows_and_the_alias_still_looks_up() {
    let symbols = loaded();
    assert_eq!(
        symbols.resolve(Cpu::Tlcs900, 0x20_0180),
        Some(("DrawFrame", 0))
    );
    assert_eq!(
        symbols.lookup(Cpu::Tlcs900, "DrawFrameAlias"),
        Some(0x20_0180)
    );
}

#[test]
fn a_name_never_reaches_farther_than_the_display_distance() {
    let mut symbols = NgpSymbols::default();
    symbols
        .add_map("far.map", "tlcs900 200000 Far\nz80 0000 Near\n")
        .unwrap();
    assert_eq!(
        symbols.resolve(Cpu::Tlcs900, 0x20_0000 + MAX_DISTANCE - 1),
        Some(("Far", MAX_DISTANCE - 1))
    );
    assert_eq!(
        symbols.resolve(Cpu::Tlcs900, 0x20_0000 + MAX_DISTANCE),
        None
    );
    assert_eq!(symbols.resolve(Cpu::Z80, 0xffff), Some(("Near", 0xffff)));
}

#[test]
fn malformed_lines_are_refused_with_their_file_and_line() {
    assert_eq!(error("m68k 1000 Name\n"), "game.map:1: unknown CPU");
    assert_eq!(error("TLCS900 1000 Name\n"), "game.map:1: unknown CPU");
    assert_eq!(error("\nz80\n"), "game.map:2: missing address");
    assert_eq!(error("z80 10\n"), "game.map:1: missing label");
    assert_eq!(
        error("z80 10 a b\n"),
        "game.map:1: unexpected text after label"
    );
    assert_eq!(error("z80 0x10 a\n"), "game.map:1: invalid address");
    assert_eq!(error("z80 $10 a\n"), "game.map:1: invalid address");
    assert_eq!(error("z80 -1 a\n"), "game.map:1: invalid address");
    assert_eq!(error("z80 10000 a\n"), "game.map:1: invalid address");
    assert_eq!(error("tlcs900 1000000 a\n"), "game.map:1: invalid address");
    assert_eq!(error("tlcs900 00000000 a\n"), "game.map:1: invalid address");
    assert_eq!(
        error("tlcs900 1 a\ntlcs900 2 a\n"),
        "game.map:2: duplicate name"
    );
}

#[test]
fn the_same_name_under_both_cpus_is_not_a_duplicate() {
    let mut symbols = NgpSymbols::default();
    symbols
        .add_map("a.map", "tlcs900 200000 Main\nz80 0 Main\n")
        .unwrap();
    assert_eq!(symbols.lookup(Cpu::Tlcs900, "Main"), Some(0x20_0000));
    assert_eq!(symbols.lookup(Cpu::Z80, "Main"), Some(0));
}

#[test]
fn a_file_imports_whole_or_not_at_all() {
    let mut symbols = NgpSymbols::default();
    let result = symbols.add_map("bad.map", "tlcs900 200000 Good\nz80 zz Bad\n");
    assert!(result.is_err());
    assert!(symbols.is_empty());
    assert_eq!(symbols.lookup(Cpu::Tlcs900, "Good"), None);
}

#[test]
fn a_name_already_imported_is_a_duplicate_in_the_next_file() {
    let mut symbols = loaded();
    let result = symbols.add_map("more.map", "tlcs900 200200 Start\n");
    assert_eq!(result.unwrap_err(), "more.map:1: duplicate name");
    assert_eq!(symbols.lookup(Cpu::Tlcs900, "Start"), Some(0x20_0040));
}

#[test]
fn a_second_file_cannot_redefine_a_name() {
    let mut symbols = NgpSymbols::default();
    symbols.add_map("a.map", "tlcs900 200000 Name\n").unwrap();
    // The first file stays the only meaning.
    assert!(symbols.add_map("b.map", "tlcs900 300000 Name\n").is_err());
    assert_eq!(symbols.lookup(Cpu::Tlcs900, "Name"), Some(0x20_0000));
}

#[test]
fn the_symbol_count_is_limited() {
    let mut text = String::new();
    for index in 0..=MAX_SYMBOLS {
        writeln!(text, "tlcs900 {:06X} n{index}", index % 0x100_0000).unwrap();
    }
    assert_eq!(error(&text), "game.map: too many symbols");
    let mut symbols = NgpSymbols::default();
    text.truncate(text.rfind("tlcs900").unwrap());
    symbols.add_map("game.map", &text).unwrap();
    assert_eq!(symbols.entries(Cpu::Tlcs900).count(), MAX_SYMBOLS);
    assert!(symbols.add_map("one.map", "z80 0 One\n").is_err());
}

#[test]
fn a_text_map_is_recognised_by_its_text_not_its_name() {
    assert_eq!(detect(MAP), Some(Sidecar::Map));
    assert_eq!(detect("\n# note\n\nz80 10 Name\n"), Some(Sidecar::Map));
    assert_eq!(detect("tlcs900 200000 Name\n"), Some(Sidecar::Map));
    assert_eq!(detect(""), None);
    assert_eq!(detect("# only a comment\n"), None);
    assert_eq!(detect("m68k 1000 Name\n"), None);
    // The shape of one linker row, as a community reference shows it. It is no text map.
    assert_eq!(detect("      _main          200040 f_code\n"), None);
    assert_eq!(detect("name: EQU 0x0010\n"), None);
}

#[test]
fn the_host_pipeline_loads_what_it_can_and_reports_the_rest() {
    let mut symbols = NgpSymbols::default();
    let messages = symbols.import([
        ("game.map", MAP),
        ("game.sym", "name: EQU 0x0010\n"),
        ("odd.map", "      _main          200040 f_code\n"),
    ]);
    assert_eq!(symbols.lookup(Cpu::Tlcs900, "Start"), Some(0x20_0040));
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert!(messages[0].starts_with("symbols not loaded: game.sym: not a TopEmu text map"));
    assert!(messages[1].starts_with("symbols not loaded: odd.map:"));
}

#[test]
fn a_map_that_fails_is_reported_and_the_others_still_load() {
    let mut symbols = NgpSymbols::default();
    let messages = symbols.import([("a.map", "tlcs900 zz Name\n"), ("b.map", "z80 0 Name\n")]);
    assert_eq!(messages, ["symbols not loaded: a.map:1: invalid address"]);
    assert_eq!(symbols.lookup(Cpu::Z80, "Name"), Some(0));
}

#[test]
fn a_host_looks_for_the_map_and_symbol_extensions() {
    assert_eq!(top_probe::ngp::SIDECAR_EXTENSIONS, ["map", "sym"]);
}
