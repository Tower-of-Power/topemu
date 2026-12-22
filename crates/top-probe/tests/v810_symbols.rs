// SPDX-License-Identifier: MPL-2.0
//! The V810 reader against ELF files written by hand, laid out as the
//! `testroms/pcfx` mailbox fixture is linked: `.text` at `0xFFF0_0000`, the
//! reset trampoline at `0xFFFF_FFF0` and DWARF 2 line sequences for both.
use top_probe::symbols::v810::{EM_PCFX_V810, V810Symbols, canonical};

const TEXT: u32 = 0xfff0_0000;
const RESET: u32 = 0xffff_fff0;

/// Name, type, flags, address, data, link and entry size.
type Section<'a> = (&'a str, u32, u32, u32, &'a [u8], u32, u32);

struct Fixture {
    machine: u16,
    class: u8,
    data: u8,
    kind: u16,
    text: u32,
    line_version: u16,
}

impl Default for Fixture {
    fn default() -> Self {
        Self {
            machine: EM_PCFX_V810,
            class: 1,
            data: 1,
            kind: 2,
            text: TEXT,
            line_version: 2,
        }
    }
}

fn debug_line(version: u16, text: u32) -> Vec<u8> {
    let mut header = vec![
        2,    // minimum_instruction_length
        1,    // default_is_stmt
        0xfb, // line_base
        14,   // line_range
        10,   // opcode_base
        0, 1, 1, 1, 1, 0, 0, 0, 1,
    ];
    header.push(0); // no include directories
    header.extend(b"mailbox.s\0");
    header.extend([0, 0, 0, 0]);
    let mut program = Vec::new();
    // One sequence: (line, address) rows of file 1, then the end. Advances are
    // in instructions of two bytes; operands stay single-byte LEB128.
    let mut sequence = |rows: &[(u8, u32)], end: u32| {
        // DW_LNE_set_address.
        program.extend([0, 5, 2]);
        program.extend(rows[0].1.to_le_bytes());
        let mut line = 1;
        let mut address = rows[0].1;
        for &(next_line, next_address) in rows {
            // DW_LNS_advance_pc, DW_LNS_advance_line, DW_LNS_copy.
            program.extend([2, u8::try_from((next_address - address) / 2).unwrap()]);
            program.extend([3, next_line - line, 1]);
            (line, address) = (next_line, next_address);
        }
        program.extend([2, u8::try_from((end - address) / 2).unwrap(), 0, 1, 1]);
    };
    sequence(&[(10, text), (11, text + 4), (14, text + 8)], text + 12);
    sequence(&[(30, RESET), (31, RESET + 4)], RESET + 10);
    let mut unit = version.to_le_bytes().to_vec();
    unit.extend(u32::try_from(header.len()).unwrap().to_le_bytes());
    unit.extend(header);
    unit.extend(program);
    let mut line = u32::try_from(unit.len()).unwrap().to_le_bytes().to_vec();
    line.extend(unit);
    line
}

/// A compile unit that owns the line table and names one label.
fn debug_info(text: u32) -> (Vec<u8>, Vec<u8>) {
    let abbrev = vec![
        1, 0x11, 1, 0x10, 0x06, 0x1b, 0x08, 0, 0, // CU: stmt_list data4, comp_dir string
        2, 0x0a, 0, 0x03, 0x08, 0x11, 0x01, 0, 0, // label: name string, low_pc addr
        0,
    ];
    let mut unit = 2u16.to_le_bytes().to_vec();
    unit.extend(0u32.to_le_bytes());
    unit.extend([4, 1]);
    unit.extend(0u32.to_le_bytes());
    unit.extend(b"testroms/pcfx\0");
    unit.push(2);
    unit.extend(b"dwarf_only\0");
    unit.extend((text + 8).to_le_bytes());
    unit.push(0);
    let mut info = u32::try_from(unit.len()).unwrap().to_le_bytes().to_vec();
    info.extend(unit);
    (abbrev, info)
}

impl Fixture {
    fn build(&self) -> Vec<u8> {
        let strings = b"\0_start\0fixture_done\0_reset\0.Ldone\0mailbox\0";
        let symbol = |name: u32, value: u32, info: u8, section: u16| {
            let mut entry = name.to_le_bytes().to_vec();
            entry.extend(value.to_le_bytes());
            entry.extend(0u32.to_le_bytes());
            entry.extend([info, 0]);
            entry.extend(section.to_le_bytes());
            entry
        };
        let mut symbols = vec![0; 16];
        symbols.extend(symbol(1, self.text, 0x12, 1));
        symbols.extend(symbol(8, self.text + 8, 0x10, 1));
        symbols.extend(symbol(21, RESET, 0x12, 2));
        symbols.extend(symbol(28, self.text + 8, 0x00, 1));
        symbols.extend(symbol(35, 0x1000, 0x10, 0xfff1)); // SHN_ABS
        let (abbrev, info) = debug_info(self.text);
        let lines = debug_line(self.line_version, self.text);
        let sections: [Section<'_>; 8] = [
            (".text", 1, 6, self.text, &[0; 12], 0, 0),
            (".reset", 1, 6, RESET, &[0; 10], 0, 0),
            (".symtab", 2, 0, 0, &symbols, 4, 16),
            (".strtab", 3, 0, 0, strings, 0, 0),
            (".debug_abbrev", 1, 0, 0, &abbrev, 0, 0),
            (".debug_info", 1, 0, 0, &info, 0, 0),
            (".debug_line", 1, 0, 0, &lines, 0, 0),
            (".shstrtab", 3, 0, 0, &[], 0, 0),
        ];
        let mut names = vec![0u8];
        let offsets: Vec<u32> = sections
            .iter()
            .map(|section| {
                let offset = u32::try_from(names.len()).unwrap();
                names.extend(section.0.as_bytes());
                names.push(0);
                offset
            })
            .collect();
        let mut file = vec![0; 52];
        file[..7].copy_from_slice(&[0x7f, b'E', b'L', b'F', self.class, self.data, 1]);
        file[16..18].copy_from_slice(&self.kind.to_le_bytes());
        file[18..20].copy_from_slice(&self.machine.to_le_bytes());
        file[20..24].copy_from_slice(&1u32.to_le_bytes());
        file[24..28].copy_from_slice(&RESET.to_le_bytes());
        file[40..42].copy_from_slice(&52u16.to_le_bytes());
        file[46..48].copy_from_slice(&40u16.to_le_bytes());
        file[48..50].copy_from_slice(&9u16.to_le_bytes());
        file[50..52].copy_from_slice(&8u16.to_le_bytes());
        let mut headers = vec![[0u32; 10]];
        for (index, &(name, kind, flags, address, data, link, entry)) in sections.iter().enumerate()
        {
            let data = if name == ".shstrtab" { &names } else { data };
            headers.push([
                offsets[index],
                kind,
                flags,
                address,
                u32::try_from(file.len()).unwrap(),
                u32::try_from(data.len()).unwrap(),
                link,
                0,
                1,
                entry,
            ]);
            file.extend_from_slice(data);
        }
        let section_offset = u32::try_from(file.len()).unwrap();
        file[32..36].copy_from_slice(&section_offset.to_le_bytes());
        for header in headers {
            for value in header {
                file.extend(value.to_le_bytes());
            }
        }
        file
    }
}

fn loaded(fixture: &Fixture) -> V810Symbols {
    let mut symbols = V810Symbols::default();
    let warnings = symbols.add_elf("mailbox.elf", &fixture.build()).unwrap();
    assert_eq!(warnings, Vec::<String>::new());
    symbols
}

#[test]
fn names_and_lines_at_full_addresses_in_both_directions() {
    let symbols = loaded(&Fixture::default());
    assert_eq!(symbols.lookup("_start"), Some(TEXT));
    assert_eq!(symbols.lookup("fixture_done"), Some(TEXT + 8));
    assert_eq!(symbols.lookup("dwarf_only"), Some(TEXT + 8));
    assert_eq!(symbols.lookup("_reset"), Some(RESET));
    assert_eq!(symbols.lookup(".Ldone"), None);
    assert_eq!(symbols.lookup("mailbox"), None);
    assert_eq!(symbols.resolve(TEXT + 10), Some(("fixture_done", 2)));
    assert_eq!(symbols.resolve(0x1000), None);

    let path = "testroms/pcfx/mailbox.s";
    assert_eq!(symbols.line_for(TEXT), Some((path, 10)));
    assert_eq!(symbols.line_for(TEXT + 6), Some((path, 11)));
    assert_eq!(symbols.line_for(RESET + 8), Some((path, 31)));
    assert_eq!(symbols.line_for(TEXT + 12), None);
    assert_eq!(
        symbols.line_addresses("mailbox.s", 11),
        Some((11, vec![TEXT + 4]))
    );
    assert_eq!(symbols.line_addresses(path, 12), Some((14, vec![TEXT + 8])));
    assert_eq!(
        symbols.line_addresses("mailbox.s", 30),
        Some((30, vec![RESET]))
    );
    assert_eq!(symbols.line_addresses("mailbox.s", 32), None);
    assert_eq!(symbols.line_addresses("other.s", 10), None);
}

#[test]
fn boot_rom_mirrors_fold_onto_the_linked_region() {
    assert_eq!(canonical(0xf000_0004), TEXT + 4);
    assert_eq!(canonical(0x001f_fffe), 0x001f_fffe);
    let symbols = loaded(&Fixture {
        text: 0xf000_0000,
        ..Fixture::default()
    });
    assert_eq!(symbols.lookup("_start"), Some(TEXT));
    assert_eq!(symbols.resolve(0xf020_0002), Some(("_start", 2)));
    assert_eq!(
        symbols.line_for(0xf010_0004).map(|(_, line)| line),
        Some(11)
    );
}

#[test]
fn code_linked_at_zero_keeps_its_lines() {
    let symbols = loaded(&Fixture {
        text: 0,
        ..Fixture::default()
    });
    assert_eq!(symbols.lookup("_start"), Some(0));
    assert_eq!(symbols.line_addresses("mailbox.s", 10), Some((10, vec![0])));
}

#[test]
fn registry_machine_is_accepted_and_others_are_refused() {
    let v800 = Fixture {
        machine: 36,
        ..Fixture::default()
    };
    assert_eq!(loaded(&v800).lookup("_start"), Some(TEXT));
    for (bad, expected) in [
        (
            Fixture {
                machine: 87,
                ..Fixture::default()
            },
            "mailbox.elf: unsupported ELF machine 87",
        ),
        (
            Fixture {
                kind: 1,
                ..Fixture::default()
            },
            "mailbox.elf: expected a linked little-endian ELF32 executable",
        ),
    ] {
        let mut symbols = V810Symbols::default();
        assert_eq!(
            symbols.add_elf("mailbox.elf", &bad.build()),
            Err(expected.into())
        );
        assert_eq!(symbols.entries().count(), 0);
    }
    for bad in [
        Fixture {
            data: 2,
            ..Fixture::default()
        },
        Fixture {
            class: 2,
            ..Fixture::default()
        },
    ] {
        assert!(
            V810Symbols::default()
                .add_elf("mailbox.elf", &bad.build())
                .is_err()
        );
    }
    let image = Fixture::default().build();
    for end in 0..image.len() {
        assert!(
            V810Symbols::default()
                .add_elf("mailbox.elf", &image[..end])
                .is_err()
        );
    }
}

#[test]
fn an_unreadable_line_table_keeps_the_names() {
    let mut symbols = V810Symbols::default();
    let warnings = symbols
        .add_elf(
            "mailbox.elf",
            &Fixture {
                line_version: 9,
                ..Fixture::default()
            }
            .build(),
        )
        .unwrap();
    assert_eq!(warnings.len(), 1);
    assert_eq!(symbols.lookup("_start"), Some(TEXT));
    assert_eq!(symbols.line_for(TEXT), None);
}

#[test]
fn text_maps_are_read_first_and_win() {
    let elf = Fixture::default().build();
    let map: &[u8] = b"# author\nv810 FFF00002 _start\nv810 00001000 mailbox\n";
    let mut symbols = V810Symbols::default();
    let messages = symbols.import([("mailbox.elf", &elf[..]), ("mailbox.map", map)]);
    assert_eq!(
        messages,
        ["mailbox.elf: v810:_start at $FFF00000 conflicts with mailbox.map:2 at $FFF00002"]
    );
    assert_eq!(symbols.lookup("_start"), Some(TEXT + 2));
    assert_eq!(symbols.lookup("mailbox"), Some(0x1000));
    assert_eq!(symbols.lookup("fixture_done"), Some(TEXT + 8));
    assert!(
        symbols
            .add_map("late.sym", "v810 0 boot")
            .unwrap_err()
            .starts_with("late.sym:1:")
    );
}

#[test]
fn bad_maps_are_atomic_and_foreign_files_are_reported() {
    let mut symbols = V810Symbols::default();
    for bad in [
        "m68k 0 x",
        "v810 100000000 x",
        "v810 +2 x",
        "v810 0",
        "v810 0 a b",
        "v810 4 temp",
    ] {
        let error = symbols
            .add_map("game.sym", &format!("v810 4 temp\n{bad}"))
            .unwrap_err();
        assert!(error.starts_with("game.sym:2:"), "{error}");
        assert_eq!(symbols.lookup("temp"), None);
    }
    assert_eq!(
        symbols.import([("game.map", &b"Memory Configuration\n"[..])]),
        ["symbols not loaded: game.map: not a TopEmu text map"]
    );
}
