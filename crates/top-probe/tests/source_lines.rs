// SPDX-License-Identifier: MPL-2.0
use elf::{ElfBytes, endian::AnyEndian};
use top_probe::{listing::Cpu, symbols::Symbols};

const FILE: &str = "/build/source-lines/source.c";
const DWARF5: &[u8] = include_bytes!("fixtures/source-lines/dwarf5.elf");

#[test]
fn gcc_line_programs_v2_through_v5_end_at_sequence_boundaries() {
    for image in [
        include_bytes!("fixtures/source-lines/dwarf2.elf").as_slice(),
        include_bytes!("fixtures/source-lines/dwarf3.elf").as_slice(),
        include_bytes!("fixtures/source-lines/dwarf4.elf").as_slice(),
        DWARF5,
    ] {
        let mut symbols = Symbols::default();
        assert!(symbols.add_elf("source.elf", image).unwrap().is_empty());
        let source = symbols.source_lines();
        assert_eq!(source.line_for(0x1ff), None);
        assert_eq!(source.line_for(0x200), Some((FILE, 5)));
        assert_eq!(source.line_for(0x219), Some((FILE, 7)));
        assert_eq!(source.line_for(0x21a), None);
        assert_eq!(source.line_for(0x21e), None);
        assert_eq!(source.line_for(0x220), Some((FILE, 10)));
        assert_eq!(source.line_for(0x24b), Some((FILE, 15)));
        assert_eq!(source.line_for(0x24c), None);
        assert_eq!(source.pcs_for(FILE, 15), [0x23c, 0x24a]);
        assert!(source.pcs_for(FILE, 14).is_empty());
        assert_eq!(source.code_at_or_after(FILE, 14).unwrap().0, 15);
        assert_eq!(source.resolve_file("source.c"), Some(FILE));
        assert_eq!(source.resolve_file("e.c"), None);
    }
}

fn line_section(image: &[u8]) -> std::ops::Range<usize> {
    let elf = ElfBytes::<AnyEndian>::minimal_parse(image).unwrap();
    let line = elf.section_header_by_name(".debug_line").unwrap().unwrap();
    let offset = usize::try_from(line.sh_offset).unwrap();
    offset..offset + usize::try_from(line.sh_size).unwrap()
}

#[test]
fn sign_extended_link_addresses_use_the_24_bit_bus() {
    let mut image = DWARF5.to_vec();
    let line = line_section(&image);
    // GCC emits a DW_LNE_set_address with a four-byte address for each row.
    for index in line.start..line.end - 6 {
        if image[index..index + 5] == [0, 5, 2, 0, 0] {
            image[index + 3..index + 5].copy_from_slice(&[0xff, 0xff]);
        }
    }
    let mut symbols = Symbols::default();
    assert!(symbols.add_elf("ram.elf", &image).unwrap().is_empty());
    let source = symbols.source_lines();
    assert_eq!(source.line_for(0xffff_023e), Some((FILE, 15)));
    assert_eq!(source.line_for(0xff_021e), None);
    assert_eq!(source.line_for(0x23e), None);
    assert_eq!(source.pcs_for(FILE, 15), [0xff_023c, 0xff_024a]);
}

#[test]
fn malformed_line_headers_and_sequences_preserve_elf_symbols() {
    let line = line_section(DWARF5);
    for corrupt in [line.start + 5, line.end - 2] {
        let mut image = DWARF5.to_vec();
        image[corrupt] = 0xff;
        let mut symbols = Symbols::default();
        let warnings = symbols.add_elf("bad.elf", &image).unwrap();
        assert!(warnings[0].starts_with("bad.elf: DWARF source lines not loaded:"));
        assert_eq!(
            symbols.source_lines().diagnostic(),
            Some(warnings[0].as_str())
        );
        assert_eq!(symbols.source_lines().line_for(0x200), None);
        assert_eq!(symbols.lookup("entry"), Some((Cpu::M68k, 0x220)));
    }
}

#[test]
fn successful_elf_import_clears_an_earlier_source_diagnostic() {
    let line = line_section(DWARF5);
    let mut broken = DWARF5.to_vec();
    broken[line.start + 5] = 0xff;

    let mut symbols = Symbols::default();
    assert!(!symbols.add_elf("broken.elf", &broken).unwrap().is_empty());
    assert!(symbols.source_lines().diagnostic().is_some());

    assert!(symbols.add_elf("source.elf", DWARF5).unwrap().is_empty());
    assert_eq!(symbols.source_lines().diagnostic(), None);
    assert_eq!(symbols.source_lines().line_for(0x200), Some((FILE, 5)));
}

#[test]
fn source_loader_gets_recorded_and_compilation_paths_and_keeps_failures() {
    let mut symbols = Symbols::default();
    symbols.add_elf("source.elf", DWARF5).unwrap();
    symbols.load_sources(|file, comp_dir, limit| {
        assert_eq!(file, FILE);
        assert_eq!(comp_dir, Some("/build/source-lines"));
        assert!(limit > 0);
        Err("Missing source file.".into())
    });
    let source = symbols.source_lines();
    assert_eq!(source.text(FILE), Some(Err("Missing source file.")));
    assert_eq!(source.pcs_for(FILE, 15), [0x23c, 0x24a]);
}
