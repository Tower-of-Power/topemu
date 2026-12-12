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
