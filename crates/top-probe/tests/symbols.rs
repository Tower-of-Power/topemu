// SPDX-License-Identifier: MPL-2.0
use top_probe::{listing::Cpu, symbols::Symbols};

#[test]
fn map_lookup_is_cpu_scoped_and_errors_are_atomic() {
    let mut symbols = Symbols::default();
    symbols
        .add_map("game.sym", "# boot\nm68k 200 main\nz80 38 main # interrupt")
        .unwrap();
    assert_eq!(symbols.resolve(Cpu::M68k, 0x203), Some(("main", 3)));
    assert_eq!(symbols.lookup("main"), None);
    assert_eq!(symbols.lookup("z80:main"), Some((Cpu::Z80, 0x38)));
    for bad in [
        "z80 10000 far",
        "m68k +2 bad",
        "z80 0 main",
        "sh2 0 pc",
        "z80 0",
        "z80 0 a b",
    ] {
        let error = symbols
            .add_map("game.sym", &format!("z80 4 temp\n{bad}"))
            .unwrap_err();
        assert!(error.starts_with("game.sym:2:"), "{error}");
        assert_eq!(symbols.lookup("temp"), None);
    }
}

#[path = "support/elf.rs"]
mod elf;
use elf::{executable, linked};

#[test]
fn elf_and_dwarf_names_on_both_cpus() {
    let mut symbols = Symbols::default();
    for (big, cpu) in [(true, Cpu::M68k), (false, Cpu::Z80)] {
        let image = executable(big);
        symbols.add_elf("game.elf", &image).unwrap();
        assert_eq!(symbols.resolve(cpu, 0x202), Some(("entry", 2)));
        assert_eq!(symbols.resolve(cpu, 0x205), Some(("inner", 1)));
        for end in 0..image.len() {
            let mut truncated = Symbols::default();
            assert!(truncated.add_elf("game.elf", &image[..end]).is_err());
            assert_eq!(truncated.lookup("entry"), None);
        }
    }
    assert_eq!(symbols.lookup("inner"), None);
}

#[test]
fn m68k_link_addresses_use_the_24_bit_bus() {
    // Work RAM linked at $FFFF0000 for absolute short addressing.
    let mut symbols = Symbols::default();
    symbols
        .add_elf("game.elf", &linked(true, 0xffff_0200, 0xff_0204))
        .unwrap();
    assert_eq!(symbols.lookup("entry"), Some((Cpu::M68k, 0xff_0200)));
    assert_eq!(symbols.resolve(Cpu::M68k, 0xff_0205), Some(("inner", 1)));
    let error = Symbols::default()
        .add_elf("game.elf", &linked(false, 0x1_0000, 0x204))
        .unwrap_err();
    assert_eq!(error, "game.elf: entry: address outside z80 space");
}

#[test]
fn discarded_dwarf_code_is_not_a_label() {
    for (big, inner) in [
        (true, 0),
        (false, 0),
        (true, u32::MAX),
        (false, u32::MAX - 1),
    ] {
        let mut symbols = Symbols::default();
        symbols
            .add_elf("game.elf", &linked(big, 0x200, inner))
            .unwrap();
        assert_eq!(symbols.lookup("inner"), None);
        assert!(symbols.lookup("entry").is_some());
    }
}

#[test]
fn map_wins_without_hiding_unrelated_elf_names() {
    let mut symbols = Symbols::default();
    symbols
        .add_map("cart.sym", "# author map\nm68k 400 entry")
        .unwrap();
    let warnings = symbols.add_elf("linked.elf", &executable(true)).unwrap();
    assert_eq!(
        warnings,
        ["linked.elf: m68k:entry at $200 conflicts with cart.sym:2 at $400"]
    );
    assert_eq!(symbols.lookup("entry"), Some((Cpu::M68k, 0x400)));
    assert_eq!(symbols.lookup("inner"), Some((Cpu::M68k, 0x204)));
    assert!(
        symbols
            .add_map("late.sym", "z80 0 boot")
            .unwrap_err()
            .starts_with("late.sym:1:")
    );
}

#[test]
#[ignore = "tools/test-compressed-dwarf.sh supplies linked Binutils 2.44 fixtures"]
fn compressed_dwarf_preserves_symtab() {
    let dir = std::path::PathBuf::from(std::env::var_os("TOP_DWARF_FIXTURES").unwrap());
    for name in ["plain", "zlib", "zlib-gnu"] {
        let mut symbols = Symbols::default();
        let warnings = symbols
            .add_elf(name, &std::fs::read(dir.join(name)).unwrap())
            .unwrap();
        assert_eq!(symbols.lookup("entry"), Some((Cpu::M68k, 0x200)));
        if name == "plain" {
            assert!(warnings.is_empty());
        } else {
            assert_eq!(warnings.len(), 1, "{name}");
            assert!(
                warnings[0].starts_with(&format!("{name}: compressed DWARF")),
                "{warnings:?}"
            );
            assert!(warnings[0].contains("unsupported"));
        }
    }
}

#[test]
fn sjasmplus_imports_symbols_and_exact_instruction_starts_for_z80() {
    let mut symbols = Symbols::default();
    let warnings = symbols
        .add_z80_symbols("sj-driver.sym", include_str!("fixtures/z80/sj-driver.sym"))
        .unwrap();
    assert_eq!(warnings.len(), 1);
    assert_eq!(symbols.lookup("z80:start"), Some((Cpu::Z80, 0x100)));
    assert_eq!(symbols.lookup("z80:banked"), Some((Cpu::Z80, 0x8100)));
    let banked = symbols.entries(Cpu::Z80).next().unwrap();
    assert_eq!(banked.name, "banked");
    assert_eq!(banked.origin, "sj-driver.sym");
    assert_eq!(banked.note, Some("Z80 bank window (current bank)"));

    let warnings = symbols
        .add_sjasmplus_sld("sj-driver.sld", include_str!("fixtures/z80/sj-driver.sld"))
        .unwrap();
    assert_eq!(warnings.len(), 1);
    let lines = symbols.source_lines_for(Cpu::Z80);
    assert_eq!(lines.line_for(0x100), Some(("sj-driver.asm", 5)));
    assert_eq!(lines.line_for(0x101), None);
    assert_eq!(lines.pcs_for("sj-helper.inc", 1), [0x102]);
    assert_eq!(lines.line_for(0x8100), None);
    assert_eq!(symbols.source_lines().line_for(0x100), None);
}

#[test]
fn sld_omits_ambiguous_pages_and_rejects_bad_traces_atomically() {
    let mut symbols = Symbols::default();
    let warnings = symbols
        .add_sjasmplus_sld(
            "pages.sld",
            concat!(
                "|SLD.data.version|1\r\n",
                "main.asm|3:2:5||0|0|0|T|\r\n",
                "main.asm|3||0|0|8192|T|\r\n",
                "main.asm|4||0|0|256|T|\r\n",
                "main.asm|5||0|1|256|T|\r\n",
            ),
        )
        .unwrap();
    assert_eq!(warnings.len(), 1);
    assert!(
        symbols
            .add_sjasmplus_sld(
                "broken.sld",
                concat!(
                    "|SLD.data.version|1\n",
                    "main.asm|1||0|0|512|T|\n",
                    "main.asm|2||0|0|65536|T|\n"
                )
            )
            .unwrap_err()
            .contains("broken.sld: line 3")
    );
    let lines = symbols.source_lines_for(Cpu::Z80);
    assert_eq!(lines.pcs_for("main.asm", 3), [0, 0x2000]);
    assert_eq!(lines.line_for(0x100), None);
    assert_eq!(lines.line_for(0x200), None);
}

#[test]
fn z88dk_imports_linked_map_and_relative_symbol_table() {
    for (name, text, base) in [
        (
            "driver.map",
            include_str!("fixtures/z80/z88-driver.map"),
            0x100,
        ),
        ("driver.sym", include_str!("fixtures/z80/z88-driver.sym"), 0),
    ] {
        let mut symbols = Symbols::default();
        symbols.add_z80_symbols(name, text).unwrap();
        assert_eq!(symbols.lookup("z80:entry"), Some((Cpu::Z80, base)));
        assert_eq!(symbols.lookup("z80:again"), Some((Cpu::Z80, base + 2)));
        assert_eq!(symbols.lookup("z80:__size"), None);
        let entry = symbols
            .entries(Cpu::Z80)
            .find(|entry| entry.name == "entry")
            .unwrap();
        assert_eq!(entry.origin, "z88-driver.asm");
    }
}

#[test]
fn assembler_values_above_the_z80_bus_remain_visible_without_truncating() {
    let mut symbols = Symbols::default();
    symbols
        .add_z80_symbols("driver.sym", "paged: EQU 0x00018000\n")
        .unwrap();
    let paged = symbols.entries(Cpu::Z80).next().unwrap();
    assert_eq!(paged.address, 0x18000);
    assert!(paged.note.is_some());
    assert_eq!(symbols.lookup("z80:paged"), None);
    assert_eq!(symbols.resolve(Cpu::Z80, 0x8000), None);
}

#[test]
fn asm68k_fixed_column_listing_imports_explicit_global_labels() {
    let mut symbols = Symbols::default();
    symbols
        .add_listing("labels.lst", include_str!("fixtures/asm68k/labels.lst"))
        .unwrap();
    assert_eq!(symbols.lookup("Boot"), Some((Cpu::M68k, 0x220)));
    assert_eq!(symbols.lookup("Return"), Some((Cpu::M68k, 0x222)));
    assert_eq!(symbols.lookup("Words"), Some((Cpu::M68k, 0x224)));
    assert_eq!(symbols.lookup("ColumnStart"), Some((Cpu::M68k, 0x22a)));
    assert_eq!(symbols.entries(Cpu::M68k).count(), 4);
    assert!(!symbols.source_lines().has_data());
}

#[test]
fn z88dk_skips_unknown_types_and_validates_constants() {
    let mut symbols = Symbols::default();
    let warnings = symbols
        .add_z80_symbols(
            "sound.map",
            concat!(
                "new_type = $0120 ; other, local, , , , sound.asm:1\n",
                "constant = $FFFFFFFFFFFFFFFF ; const, public, def, , , sound.asm:2\n",
                "entry = $0100 ; addr, public, , , , sound.asm:3\n",
            ),
        )
        .unwrap();
    assert_eq!(warnings, ["sound.map: line 1: unknown z88dk symbol type"]);
    assert_eq!(symbols.lookup("z80:entry"), Some((Cpu::Z80, 0x100)));
    assert_eq!(symbols.entries(Cpu::Z80).count(), 1);
    let error = symbols
        .add_z80_symbols(
            "bad.map",
            concat!(
                "other = $0102 ; addr, public, , , , sound.asm:4\n",
                "bad = $invalid ; const, public, def, , , sound.asm:5\n",
            ),
        )
        .unwrap_err();
    assert!(error.contains("bad.map: line 2: invalid hexadecimal value"));
    assert_eq!(symbols.lookup("z80:other"), None);
}
