// SPDX-License-Identifier: MPL-2.0
//! Neo Geo debugger symbols: the SDCC `.noi` and `.cdb` importers for the Z80 and
//! the 68000 ELF with DWARF from the project's own synthetic cartridge. The
//! fixtures are described in `fixtures/neo/README.md`.
use top_probe::{listing::Cpu, symbols::Symbols};

const NOI: &str = include_str!("fixtures/neo/sound.noi");
const CDB: &str = include_str!("fixtures/neo/sound.cdb");
const C_CDB: &str = include_str!("fixtures/neo/c-sample.cdb");
const ELF: &[u8] = include_bytes!("fixtures/neo/cart.elf");

#[test]
fn the_linker_files_are_recognised_by_their_text() {
    assert!(Symbols::is_sdcc_noi(NOI));
    assert!(!Symbols::is_sdcc_noi(CDB));
    assert!(Symbols::is_sdcc_cdb(CDB));
    assert!(Symbols::is_sdcc_cdb(C_CDB));
    assert!(!Symbols::is_sdcc_cdb(NOI));
    assert!(!Symbols::is_sdcc_noi("z80 0100 init\n"));
    assert!(!Symbols::is_sdcc_cdb("m68k 000200 start\n"));
    assert!(!Symbols::is_sdcc_noi(""));
}

#[test]
fn noi_keeps_program_names_and_drops_linker_bookkeeping() {
    let mut symbols = Symbols::neo_geo();
    assert!(symbols.add_sdcc_noi("sound.noi", NOI).unwrap().is_empty());
    let z80 = Cpu::Z80;
    for (name, address) in [
        ("init", 0x100),
        ("main", 0x109),
        ("nmi", 0x66),
        ("play", 0x125),
    ] {
        assert_eq!(symbols.lookup(&format!("z80:{name}")), Some((z80, address)));
    }
    // Constants cannot be told from labels in a NoICE file, so they are names too.
    assert_eq!(symbols.lookup("z80:PORT_CMD"), Some((z80, 0)));
    assert_eq!(symbols.lookup("z80:VAR_FLAG"), Some((z80, 0xf801)));
    for dropped in ["l_IRAM", "s__M1", "A$sound$47", "sound.47", ".__.$$$."] {
        assert_eq!(symbols.lookup(&format!("z80:{dropped}")), None, "{dropped}");
    }
    assert_eq!(symbols.entries(z80).count(), 13);
    assert_eq!(symbols.entries(Cpu::M68k).count(), 0);
    assert_eq!(symbols.resolve(z80, 0x103), Some(("init", 3)));
    assert_eq!(symbols.resolve(z80, 0x66), Some(("nmi", 0)));
    let first = symbols.entries(z80).next().unwrap();
    assert_eq!(first.origin, "sound.noi");
}

#[test]
fn the_neo_table_does_not_apply_the_mega_drive_z80_notes() {
    let mut neo = Symbols::neo_geo();
    let mut other = Symbols::default();
    for symbols in [&mut neo, &mut other] {
        symbols.add_sdcc_noi("sound.noi", NOI).unwrap();
    }
    let note = |symbols: &Symbols| {
        symbols
            .entries(Cpu::Z80)
            .find(|symbol| symbol.name == "VAR_CMD")
            .unwrap()
            .note
    };
    assert_eq!(note(&neo), None);
    assert!(note(&other).is_some());
}

#[test]
fn noi_values_above_the_z80_space_are_skipped_with_a_warning() {
    let mut symbols = Symbols::neo_geo();
    let warnings = symbols
        .add_sdcc_noi("big.noi", "DEF wide 0x12345\nDEF fits 0x10\nLOAD big.ihx\n")
        .unwrap();
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("1 values above $FFFF"), "{warnings:?}");
    assert_eq!(symbols.lookup("z80:wide"), None);
    assert_eq!(symbols.lookup("z80:fits"), Some((Cpu::Z80, 0x10)));
}

#[test]
fn a_bad_noi_record_names_the_file_and_line() {
    let mut symbols = Symbols::neo_geo();
    for (text, expected) in [
        ("DEF main 100\n", "line 1: expected a hexadecimal value"),
        ("DEF main\n", "line 1: expected DEF name value"),
        (
            "DEF a 0x1\nDEF b 0xZZ\n",
            "line 2: expected a hexadecimal value",
        ),
    ] {
        let error = symbols.add_sdcc_noi("bad.noi", text).unwrap_err();
        assert_eq!(error, format!("bad.noi: {expected}"));
    }
    assert_eq!(
        symbols.entries(Cpu::Z80).count(),
        0,
        "a failed file adds nothing"
    );
}

#[test]
fn cdb_gives_assembly_lines_of_the_module_source() {
    let mut symbols = Symbols::neo_geo();
    assert!(symbols.add_sdcc_cdb("sound.cdb", CDB).unwrap().is_empty());
    let source = symbols.source_lines_for(Cpu::Z80);
    assert_eq!(source.line_for(0x100), Some(("sound.s", 47)));
    assert_eq!(source.line_for(0x109), Some(("sound.s", 52)));
    assert_eq!(source.line_for(0x66), Some(("sound.s", 37)));
    assert_eq!(source.pcs_for("sound.s", 47), [0x100]);
    assert_eq!(source.pcs_for("sound.s", 51), Vec::<u32>::new());
    assert_eq!(source.code_at_or_after("sound.s", 51).unwrap().0, 52);
    assert_eq!(source.resolve_file("sound.s"), Some("sound.s"));
    // A row covers the bytes up to the next row, at most 32 of them.
    assert_eq!(source.line_for(0x20), Some(("sound.s", 29)));
    assert_eq!(source.line_for(0x21), None);
    // The last row covers one byte.
    assert_eq!(source.line_for(0x138), Some(("sound.s", 83)));
    assert_eq!(source.line_for(0x139), None);
    assert!(
        symbols
            .source_lines_for(Cpu::M68k)
            .line_for(0x100)
            .is_none()
    );
}

#[test]
fn cdb_gives_c_lines_and_skips_function_markers() {
    let mut symbols = Symbols::neo_geo();
    assert!(symbols.add_sdcc_cdb("tick.cdb", C_CDB).unwrap().is_empty());
    let source = symbols.source_lines_for(Cpu::Z80);
    assert_eq!(source.line_for(0x100), Some(("tick.c", 4)));
    assert_eq!(source.line_for(0x102), Some(("tick.c", 4)));
    assert_eq!(source.line_for(0x110), Some(("tick.c", 6)));
    assert_eq!(source.line_for(0x111), Some(("tick.c", 10)));
    assert_eq!(source.pcs_for("tick.c", 13), [0x115]);
    assert_eq!(source.line_for(0x11b), None);
    assert_eq!(source.resolve_file("tick.c"), Some("tick.c"));
}

#[test]
fn the_later_line_record_of_one_address_wins() {
    let mut symbols = Symbols::neo_geo();
    symbols
        .add_sdcc_cdb(
            "dup.cdb",
            "L:C$a.c$3$1$1:10\nL:C$a.c$4$1$1:10\nL:C$a.c$5$1$1:14\n",
        )
        .unwrap();
    let source = symbols.source_lines_for(Cpu::Z80);
    assert_eq!(source.line_for(0x10), Some(("a.c", 4)));
    assert!(source.pcs_for("a.c", 3).is_empty());
}

#[test]
fn a_bad_cdb_record_names_the_file_and_line() {
    let mut symbols = Symbols::neo_geo();
    for (text, expected) in [
        ("L:A$sound$1:zz\n", "line 1: invalid address"),
        ("M:x\nL:A$sound$q:10\n", "line 2: invalid source line"),
        (
            "L:A$sound$1:10000\n",
            "line 1: address outside the Z80 space",
        ),
        ("L:nonsense\n", "line 1: expected L:id:address"),
    ] {
        let error = symbols.add_sdcc_cdb("bad.cdb", text).unwrap_err();
        assert_eq!(error, format!("bad.cdb: {expected}"));
    }
    assert!(!symbols.source_lines_for(Cpu::Z80).has_data());
}

#[test]
fn the_cartridge_elf_gives_68000_names_and_lines() {
    let mut symbols = Symbols::neo_geo();
    assert!(symbols.add_elf("cart.elf", ELF).unwrap().is_empty());
    assert_eq!(symbols.lookup("m68k:start"), Some((Cpu::M68k, 0x200)));
    assert_eq!(symbols.lookup("m68k:fail_stage1"), Some((Cpu::M68k, 0x28a)));
    assert_eq!(symbols.resolve(Cpu::M68k, 0x206), Some(("start", 6)));
    let source = symbols.source_lines_for(Cpu::M68k);
    let file = source.resolve_file("cart.s").unwrap();
    assert_eq!(file, "/neo/cart.s");
    assert_eq!(source.line_for(0x200), Some((file, 80)));
    assert_eq!(source.line_for(0x206), Some((file, 81)));
    assert_eq!(source.pcs_for(file, 81), [0x204]);
}

#[test]
fn z80_and_68000_sources_load_into_one_table() {
    let mut symbols = Symbols::neo_geo();
    symbols.add_elf("cart.elf", ELF).unwrap();
    symbols.add_sdcc_noi("sound.noi", NOI).unwrap();
    symbols.add_sdcc_cdb("sound.cdb", CDB).unwrap();
    assert_eq!(symbols.lookup("start"), Some((Cpu::M68k, 0x200)));
    assert_eq!(symbols.lookup("init"), Some((Cpu::Z80, 0x100)));
    assert!(
        symbols
            .source_lines_for(Cpu::M68k)
            .line_for(0x200)
            .is_some()
    );
    assert!(symbols.source_lines_for(Cpu::Z80).line_for(0x100).is_some());
}
