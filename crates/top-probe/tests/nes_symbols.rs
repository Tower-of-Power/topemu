// SPDX-License-Identifier: MPL-2.0

use top_probe::symbols::nes::{NesLocation as At, NesSymbolLayout, NesSymbols, PRG_SOURCE_BASE};

const LAYOUT: NesSymbolLayout = NesSymbolLayout {
    prg_len: 0x8000,
    prg_file_offset: 16,
    elf_bank_size: 0x4000,
};

#[test]
fn ld65_prefers_c_lines_and_keeps_bank_and_scope_identity() {
    let mut symbols = NesSymbols::default();
    let warnings = symbols
        .add_dbg("game.dbg", include_str!("fixtures/nes/game.dbg"), LAYOUT)
        .unwrap();
    assert!(warnings.is_empty());
    assert_eq!(
        symbols.lookup("Reset").next().unwrap().location,
        At::PrgRom(0)
    );
    assert_eq!(
        symbols.lookup("Loop::Main").next().unwrap().location,
        At::PrgRom(0x4000)
    );
    assert_eq!(
        symbols.lookup("Loop::Main:@again").next().unwrap().location,
        At::PrgRom(0x4002)
    );
    assert_eq!(
        symbols.lookup("counter").next().unwrap().location,
        At::Cpu(0x20)
    );
    assert!(symbols.lookup("tiles").next().is_none());
    let source = symbols.source();
    assert_eq!(
        source.line_for(PRG_SOURCE_BASE + 1),
        Some(("asm/start.s", 3))
    );
    assert_eq!(
        source.line_for(PRG_SOURCE_BASE + 0x4003),
        Some(("main.c", 5))
    );
    assert_eq!(
        source.line_for(PRG_SOURCE_BASE + 0x4004),
        Some(("main.s", 10))
    );
    assert_eq!(source.line_for(PRG_SOURCE_BASE + 0x4005), None);
}

#[test]
fn mesen_does_not_conflate_memory_types_and_keeps_ranges_and_comments() {
    let mut symbols = NesSymbols::default();
    symbols
        .add_mlb("game.mlb", include_str!("fixtures/nes/game.mlb"))
        .unwrap();
    assert_eq!(
        symbols
            .at(At::Cpu(0x2002))
            .next()
            .unwrap()
            .comment
            .as_deref(),
        Some("VBlank: sprite hit")
    );
    assert_eq!(
        symbols
            .at(At::InternalRam(0x2fe))
            .next()
            .unwrap()
            .name
            .as_deref(),
        Some("ShadowOam")
    );
    assert!(symbols.at(At::InternalRam(0x300)).next().is_none());
    assert_eq!(
        symbols.lookup("Scratch").next().unwrap().location,
        At::WorkRam(0x10)
    );
    assert_eq!(
        symbols.lookup("Score").next().unwrap().location,
        At::SaveRam(0x10)
    );
    assert_eq!(
        symbols.lookup("SecondBank").next().unwrap().location,
        At::PrgRom(0x4000)
    );
    assert!(symbols.at(At::Cpu(0x4015)).next().unwrap().name.is_none());
}

#[test]
fn fceux_name_lists_key_prg_by_hex_page_and_keep_comments() {
    let mut symbols = NesSymbols::default();
    symbols
        .add_nl(
            "game.nes.A.nl",
            include_str!("fixtures/nes/game.nes.A.nl"),
            Some(0xa),
        )
        .unwrap();
    symbols
        .add_nl(
            "game.nes.ram.nl",
            include_str!("fixtures/nes/game.nes.ram.nl"),
            None,
        )
        .unwrap();
    let entry = symbols.lookup("BankAEntry").next().unwrap();
    assert_eq!(entry.location, At::PrgRom(0x28000));
    assert_eq!(
        entry.comment.as_deref(),
        Some("Switchable entry\nContinuation")
    );
    assert_eq!(
        symbols.lookup("Bytes[2]").next().unwrap().location,
        At::PrgRom(0x28012)
    );
    assert_eq!(
        symbols.lookup("STATUS").next().unwrap().location,
        At::Cpu(0x2002)
    );
    assert!(
        symbols
            .at(At::PrgRom(0x28002))
            .next()
            .unwrap()
            .name
            .is_none()
    );
    assert!(symbols.at(At::PrgRom(0)).next().is_none());
}

#[test]
fn asm6_maps_listing_rows_and_labels() {
    let mut symbols = NesSymbols::default();
    let listing = include_str!("fixtures/nes/asm6.lst");
    symbols.add_listing("asm6.lst", listing, LAYOUT).unwrap();
    assert_eq!(
        symbols.lookup("Reset").next().unwrap().location,
        At::Cpu(0xc000)
    );
    assert_eq!(
        symbols.lookup("Reset@next").next().unwrap().location,
        At::Cpu(0xc002)
    );
    assert_eq!(symbols.source().line_for(0xc001), Some(("asm6.lst", 3)));
    assert_eq!(symbols.source().line_for(0xc004), Some(("asm6.lst", 5)));
    assert_eq!(symbols.source().text("asm6.lst"), Some(Ok(listing)));
    assert_eq!(symbols.source().line_for(0xc005), None);
}

#[test]
fn nesasm_maps_each_file_and_physical_eight_kib_page() {
    let mut symbols = NesSymbols::default();
    symbols
        .add_listing(
            "nesasm.lst",
            include_str!("fixtures/nes/nesasm.lst"),
            LAYOUT,
        )
        .unwrap();
    assert_eq!(
        symbols.lookup("Reset").next().unwrap().location,
        At::PrgRom(0)
    );
    assert_eq!(
        symbols.lookup("Subroutine").next().unwrap().location,
        At::PrgRom(0x2000)
    );
    assert_eq!(
        symbols.source().line_for(PRG_SOURCE_BASE + 1),
        Some(("src/start.asm", 2))
    );
    assert_eq!(
        symbols.source().line_for(PRG_SOURCE_BASE + 0x2000),
        Some(("src/other.asm", 2))
    );
    assert_eq!(symbols.source().line_for(0), None);
}

#[test]
fn llvm_mos_projects_elf_and_dwarf_to_the_load_bank() {
    let mut symbols = NesSymbols::default();
    let mut executable = mos_elf();
    assert!(
        symbols
            .add_elf("game.elf", &executable, LAYOUT)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        symbols.lookup("entry").next().unwrap().location,
        At::PrgRom(0x4000)
    );
    assert_eq!(
        symbols.lookup("inner").next().unwrap().location,
        At::PrgRom(0x4002)
    );
    assert_eq!(
        symbols.source().line_for(PRG_SOURCE_BASE + 0x4001),
        Some(("unit.c", 7))
    );
    assert_eq!(
        symbols.source().line_for(PRG_SOURCE_BASE + 0x4002),
        Some(("unit.c", 8))
    );
    assert_eq!(symbols.source().line_for(PRG_SOURCE_BASE + 0x4003), None);
    assert_eq!(symbols.source().line_for(0x8000), None);
    executable[18..20].copy_from_slice(&4_u16.to_le_bytes());
    assert!(symbols.add_elf("bad.elf", &executable, LAYOUT).is_err());
}

#[test]
fn malformed_text_does_not_import_partial_sidecars() {
    let mut symbols = NesSymbols::default();
    assert!(
        symbols
            .add_nl("game.nes.ram.nl", "$0200#Good#\n$9000#Bad#", None)
            .is_err()
    );
    assert!(
        symbols
            .add_mlb("game.mlb", "P:0:Good\nR:7FF-800:Bad")
            .is_err()
    );
    assert!(
        symbols
            .add_dbg("game.dbg", "version\tmajor=3", LAYOUT)
            .is_err()
    );
    assert!(
        symbols
            .add_listing("game.lst", "A listing without addresses", LAYOUT)
            .is_err()
    );
    assert_eq!(symbols.entries().count(), 0);
}

// A linked ELF32 with VMA $8000 and a bank-qualified PT_LOAD LMA $01:8000.
// The ELF symbol table names entry; only the DWARF CU names inner.
fn mos_elf() -> Vec<u8> {
    let mut elf = vec![0; 84];
    elf[..7].copy_from_slice(b"\x7fELF\x01\x01\x01");
    for (offset, value) in [
        (16, 2_u16),
        (18, 0x1966),
        (40, 52),
        (42, 32),
        (44, 1),
        (46, 40),
        (48, 8),
        (50, 1),
    ] {
        elf[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }
    for (offset, value) in [(20, 1_u32), (24, 0x8000), (28, 52)] {
        elf[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    let sections = [
        ".shstrtab",
        ".text",
        ".strtab",
        ".symtab",
        ".debug_abbrev",
        ".debug_info",
        ".debug_line",
    ];
    let mut names = vec![0];
    let mut offsets = Vec::new();
    for section in sections {
        offsets.push(u32::try_from(names.len()).unwrap());
        names.extend(section.as_bytes());
        names.push(0);
    }
    let text_offset = u32::try_from(elf.len() + names.len()).unwrap();
    for (offset, value) in [1, text_offset, 0x8000, 0x1_8000, 3, 3, 5, 1]
        .into_iter()
        .enumerate()
    {
        let start = 52 + 4 * offset;
        elf[start..start + 4].copy_from_slice(&value.to_le_bytes());
    }
    let mut headers = vec![[0u32; 10]];
    let mut section = |kind, flags, address, link, stride, data: &[u8]| {
        headers.push([
            offsets[headers.len() - 1],
            kind,
            flags,
            address,
            u32::try_from(elf.len()).unwrap(),
            u32::try_from(data.len()).unwrap(),
            link,
            0,
            1,
            stride,
        ]);
        elf.extend(data);
    };
    section(3, 0, 0, 0, 0, &names);
    section(1, 6, 0x8000, 0, 0, &[0xea; 3]);
    section(3, 0, 0, 0, 0, b"\0entry\0");
    let mut symtab = vec![0; 16];
    symtab.extend(1_u32.to_le_bytes());
    symtab.extend(0x8000_u32.to_le_bytes());
    symtab.extend(2_u32.to_le_bytes());
    symtab.extend([0x12, 0, 2, 0]);
    section(2, 0, 0, 3, 16, &symtab);
    section(
        1,
        0,
        0,
        0,
        0,
        &[
            1, 0x11, 1, 0x10, 0x17, 0, 0, 2, 0x2e, 0, 3, 8, 0x11, 1, 0, 0, 0,
        ],
    );
    let mut cu = vec![4, 0, 0, 0, 0, 0, 4, 1, 0, 0, 0, 0, 2];
    cu.extend(b"inner\0");
    cu.extend(0x8002_u32.to_le_bytes());
    cu.push(0);
    section(1, 0, 0, 0, 0, &length_prefix(&cu));
    section(1, 0, 0, 0, 0, &line_program());
    let table = u32::try_from(elf.len()).unwrap();
    elf[32..36].copy_from_slice(&table.to_le_bytes());
    for bytes in headers.into_iter().flatten() {
        elf.extend(bytes.to_le_bytes());
    }
    elf
}

fn length_prefix(data: &[u8]) -> Vec<u8> {
    let mut result = Vec::from(u32::try_from(data.len()).unwrap().to_le_bytes());
    result.extend(data);
    result
}

fn line_program() -> Vec<u8> {
    let mut prologue = vec![1, 1, 1, 251, 14, 13, 0, 1, 1, 1, 1, 0, 0, 0, 1, 0, 0, 1, 0];
    prologue.extend(b"unit.c\0\0\0\0\0");
    let mut program = vec![4, 0];
    program.extend(length_prefix(&prologue));
    program.extend([
        0, 5, 2, 0, 0x80, 0, 0, 3, 6, 1, 2, 2, 3, 1, 1, 2, 1, 0, 1, 1,
    ]);
    length_prefix(&program)
}
