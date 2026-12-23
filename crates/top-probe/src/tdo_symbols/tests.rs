// SPDX-License-Identifier: MPL-2.0

use alloc::vec;
use core::{convert::Infallible, num::NonZeroU64};
use top_core::{
    System,
    tdo::{ROM_LEN, TdoConfig, TdoFirmware, TdoProfile, debug::Outcome, prelude::*},
};

use super::*;

const START: u32 = 0x0300_0040;
const CODE: [u32; 3] = [0xe3a0_0007, 0xe3a0_0009, 0xeaff_fffe];

#[test]
fn discovery_uses_the_cue_basename_and_continues_after_an_error() {
    let image = "/games/demo.v1.cue";
    let paths: Vec<_> = sidecar_paths(image).collect();
    assert_eq!(
        paths,
        [
            "/games/demo.v1.map",
            "/games/demo.v1.sym",
            "/games/demo.v1.elf",
            "/games/demo.v1.axf",
            "/games/demo.v1.aif",
            "/games/demo.v1.asd"
        ]
    );
    let (symbols, diagnostics) = TdoSymbols::discover(image, 0, |path| {
        let data = match path {
            "/games/demo.v1.map" => Some(b"arm 100000000 broken".to_vec()),
            "/games/demo.v1.sym" => Some(b"arm 03400000 RegisterBlock".to_vec()),
            _ => None,
        };
        Ok::<_, Infallible>(data)
    });
    assert_eq!(symbols.lookup("RegisterBlock"), Some(0x0340_0000));
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].path, paths[0]);
    assert!(symbols.lookup("broken").is_none());
}

#[test]
fn text_exports_keep_32_bit_addresses_and_skip_non_addresses() {
    let fixtures: &[(&str, &[u8], &str, u32)] = &[
        ("demo.map", b"arm FFFFFFFF Top # comment\n", "Top", u32::MAX),
        (
            "demo.map",
            b"Memory Configuration\n\nLinker script and memory map\n\n\
              .text 0x03000040 0xc\n    0x03000040 Boot\n  \
              0x03000400 . = ALIGN (4)\nCross Reference Table\n",
            "Boot",
            START,
        ),
        (
            "demo.sym",
            b"         U Unlinked\n03000040 T Entry\n03000044 A Constant\n",
            "Entry",
            START,
        ),
        (
            "demo.sym",
            b"#<SYMDEFS># ARM Linker\n; address type name\n0x03000040 A Routine\n\
              0x03000045 T Thumb\n0xffffffff N Constant\n",
            "Routine",
            START,
        ),
    ];
    for &(path, bytes, name, address) in fixtures {
        let mut symbols = TdoSymbols::default();
        assert_eq!(symbols.add_sidecar(path, bytes), Ok(None));
        assert_eq!(symbols.entries().collect::<Vec<_>>(), [(name, address)]);
    }
}

#[test]
fn failed_relocation_is_atomic_and_ambiguous_names_have_no_single_address() {
    let mut symbols = TdoSymbols::default();
    let map = b"arm 03000040 Entry\narm FFFFFFFF Top\n";
    assert!(symbols.add_sidecar_with_bias("demo.map", map, 1).is_err());
    assert_eq!(symbols.entries().count(), 0);
    symbols.add_sidecar("demo.map", map).unwrap();
    symbols
        .add_sidecar("extra.map", b"arm 03000100 Entry")
        .unwrap();
    assert_eq!(symbols.lookup("Entry"), None);
    assert_eq!(symbols.lookup("Top"), Some(u32::MAX));
}

#[test]
fn aif_and_bare_asd_import_names_and_source() {
    for version in [2, 3] {
        let mut symbols = TdoSymbols::default();
        let asd = asd_fixture(version);
        assert_eq!(symbols.add_sidecar("demo.sym", &asd), Ok(None));
        assert_eq!(symbols.lookup("Entry"), Some(START));
        assert_eq!(symbols.source_addresses("main.c:22").unwrap(), [START + 4]);
        assert_eq!(symbols.line_for(START + 7).unwrap().line, 22);
        assert!(symbols.line_for(START + 8).is_none());
        for executable in [true, false] {
            let aif = aif_fixture(&asd, executable);
            let mut relocated = TdoSymbols::default();
            assert_eq!(
                relocated.add_sidecar_with_bias("demo.aif", &aif, -0x0300_0000),
                Ok(None)
            );
            assert_eq!(relocated.lookup("Entry"), Some(0x40));
            assert_eq!(relocated.source_addresses("main.c:22").unwrap(), [0x44]);
            assert!(
                relocated
                    .add_sidecar("demo.aif", &aif[..aif.len() - 1])
                    .is_err()
            );
        }
    }
}

fn asd_fixture(version: u8) -> Vec<u8> {
    let mut bytes = Vec::new();
    for word in [
        36 << 16 | 1,
        0,
        START,
        0,
        8,
        0,
        0,
        56,
        1,
        0x0200_0004,
        START,
        12,
    ] {
        bytes.extend(word.to_be_bytes());
    }
    bytes.extend(b"Entry\0\0\0");
    let increments: &[u8] = if version == 2 {
        &[0, 0, 0, 2, 0, 4, 4, 0]
    } else {
        &[0, 64, 0, 2, 0, 4, 0, 2, 4, 64, 0, 0]
    };
    let fragment_size = 20 + len32(increments);
    let file_size = 20 + fragment_size;
    let info_size = 8 + file_size;
    for word in [
        36 << 16 | 1,
        u32::from_be_bytes([1, 1, 0, version]),
        START,
        0,
        8,
        0,
        36,
        36 + info_size,
        0,
        info_size << 16 | 0xA,
        file_size,
        0,
    ] {
        bytes.extend(word.to_be_bytes());
    }
    bytes.extend(b"\x06main.c\0");
    for word in [1, fragment_size, 20, 22, START, 8] {
        bytes.extend(word.to_be_bytes());
    }
    bytes.extend(increments);
    bytes.extend([0; 4]);
    bytes
}

fn aif_fixture(debug: &[u8], executable: bool) -> Vec<u8> {
    const HEADER: u32 = 128;
    let mut bytes = vec![0; 140];
    let order = Order::Big;
    order.set_word(&mut bytes, 0, 0xe1a0_0000);
    order.set_word(&mut bytes, 0x0c, if executable { 0xeb00_001d } else { 0 });
    order.set_word(&mut bytes, 0x14, if executable { HEADER + 8 } else { 8 });
    order.set_word(&mut bytes, 0x18, 4);
    order.set_word(&mut bytes, 0x1c, len32(debug));
    order.set_word(&mut bytes, 0x24, 3);
    order.set_word(&mut bytes, 0x28, START);
    order.set_word(&mut bytes, 0x30, 32);
    bytes.extend(debug);
    bytes
}

#[test]
fn elf32_supports_both_byte_orders_and_dwarf_line_formats() {
    for order in [Order::Big, Order::Little] {
        for version in [4, 5] {
            let data = elf_fixture(order, version, false);
            let mut symbols = TdoSymbols::default();
            assert_eq!(symbols.add_sidecar("demo.elf", &data), Ok(None));
            assert_eq!(symbols.lookup("Entry"), Some(START));
            assert_eq!(symbols.entries().count(), 1);
            assert_eq!(
                symbols.source_addresses("src/main.c:11").unwrap(),
                [START + 4]
            );
            assert_eq!(symbols.line_for(START + 7).unwrap().line, 11);
            assert!(symbols.line_for(START + 12).is_none());
        }
    }
}

#[test]
fn broken_dwarf_keeps_symbols_and_reports_a_warning() {
    let mut symbols = TdoSymbols::default();
    let elf = elf_fixture(Order::Big, 4, true);
    let warning = symbols.add_sidecar("demo.axf", &elf).unwrap().unwrap();
    assert!(warning.detail.starts_with("DWARF lines skipped"));
    assert_eq!(symbols.lookup("Entry"), Some(START));
    assert!(symbols.line_for(START).is_none());
}

#[test]
fn basename_ambiguity_depends_on_files_and_full_path_resolves() {
    let mut symbols = TdoSymbols::default();
    symbols
        .add_sidecar("demo.elf", &elf_fixture(Order::Big, 4, false))
        .unwrap();
    symbols.add_sidecar("demo.asd", &asd_fixture(3)).unwrap();
    assert!(matches!(
        symbols.source_addresses("main.c:11"),
        Err(BreakpointError::AmbiguousFile)
    ));
    assert_eq!(
        symbols.source_addresses("src/main.c:11").unwrap(),
        [START + 4]
    );
    assert_eq!(
        symbols.source_addresses("./main.c:22").unwrap(),
        [START + 4]
    );
}

#[test]
fn elf_source_breakpoint_stops_the_3do_session_before_the_statement() {
    let elf = elf_fixture(Order::Big, 4, false);
    let (symbols, diagnostics) = TdoSymbols::discover("demo.cue", 0, |path| {
        Ok::<_, Infallible>((path == "demo.elf").then(|| elf.clone()))
    });
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let mut memory = vec![0; ROM_LEN].into_boxed_slice();
    Order::Big.set_word(&mut memory, 0, 0xe59f_f010); // ldr pc, [pc, #16]
    Order::Big.set_word(&mut memory, 0x18, START);
    for (index, word) in CODE.into_iter().enumerate() {
        Order::Big.set_word(&mut memory, 0x40 + index * 4, word);
    }
    let firmware = TdoFirmware::synthetic(memory, None).unwrap();
    let system = System::tdo_power_on(
        TdoConfig::stock(TdoProfile::Fz1Usa),
        firmware,
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut debugger = Debugger::new(system, false);
    let ids = symbols.break_at_source(&mut debugger, "main.c:11").unwrap();
    let horizon = debugger.next_field_cut();
    let Outcome::Stopped { cut, stops } = debugger.run_until(horizon).unwrap() else {
        panic!("source breakpoint did not stop the 3DO session");
    };
    let [hit] = stops.as_slice() else {
        panic!("expected exactly one ARM stop")
    };
    assert_eq!(ids, [hit.rule]);
    assert_eq!(
        (hit.event.address, hit.event.at, hit.pending),
        (START + 4, cut, true)
    );
    let registers = debugger.arm_registers().unwrap().0;
    assert_eq!((registers[15], registers[0]), (START + 4, 7));
    assert_eq!(symbols.line_for(registers[15]).unwrap().line, 11);
}

#[derive(Clone, Copy)]
enum Order {
    Big,
    Little,
}

impl Order {
    fn half(self, value: u16) -> [u8; 2] {
        match self {
            Self::Big => value.to_be_bytes(),
            Self::Little => value.to_le_bytes(),
        }
    }

    fn word(self, value: u32) -> [u8; 4] {
        match self {
            Self::Big => value.to_be_bytes(),
            Self::Little => value.to_le_bytes(),
        }
    }

    fn set_word(self, bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&self.word(value));
    }
}

fn len32(bytes: &[u8]) -> u32 {
    u32::try_from(bytes.len()).unwrap()
}

fn line_table(order: Order, version: u16, broken: bool) -> Vec<u8> {
    // DWARF line header, then directory and file records for this version.
    let mut prologue = vec![1, 1, 1, 251, 14, 13, 0, 1, 1, 1, 1, 0, 0, 0, 1, 0, 0, 1];
    if version == 5 {
        prologue.extend(b"\x01\x01\x08\x01src\0\x02\x01\x08\x02\x0f\x01main.c\0\x00");
    } else {
        prologue.extend(b"src\0\0main.c\0\x01\0\0\0");
    }
    let mut lines = vec![0; 4];
    lines.extend(order.half(version));
    if version == 5 {
        lines.extend([4, 0]); // address size, segment selector size
    }
    lines.extend(order.word(len32(&prologue)));
    lines.extend(prologue);
    lines.extend([0, 5, 2]); // DW_LNE_set_address
    lines.extend(order.word(START));
    if version == 5 {
        lines.extend([4, 0]); // DW_LNS_set_file
    }
    lines.extend([3, 9, 1, 2, 4, 3, 1, 1, 2, 4, 3, 1, 1]); // Lines 10, 11, 12
    if !broken {
        lines.extend([2, 4, 0, 1, 1]); // Advance past code, DW_LNE_end_sequence
    }
    let length = len32(&lines) - 4;
    order.set_word(&mut lines, 0, length);
    lines
}

fn debug_info(order: Order, version: u16) -> Vec<u8> {
    let mut unit = vec![0; 4];
    unit.extend(order.half(version));
    if version == 5 {
        unit.extend([1, 4]); // DW_UT_compile, address size
        unit.extend(order.word(0));
    } else {
        unit.extend(order.word(0));
        unit.push(4);
    }
    unit.push(1); // Compile unit abbreviation
    unit.extend(order.word(0)); // DW_AT_stmt_list
    unit.extend(b".\0main.c\0"); // DW_AT_comp_dir, DW_AT_name
    let size = len32(&unit) - 4;
    order.set_word(&mut unit, 0, size);
    unit
}

struct Section<'a> {
    name: &'a str,
    bytes: &'a [u8],
    kind: u32,
    flags: u32,
    address: u32,
}

fn elf_fixture(order: Order, version: u16, broken: bool) -> Vec<u8> {
    let code: Vec<_> = CODE.into_iter().flat_map(|word| order.word(word)).collect();
    let mut symbol_table = vec![0; 16];
    for (name, value, kind) in [(7, START, 0), (1, START, 0x12), (12, START | 1, 0x12)] {
        for word in [name, value, 0] {
            symbol_table.extend(order.word(word));
        }
        symbol_table.extend([kind, 0]);
        symbol_table.extend(order.half(1));
    }
    let descriptors: &[(&str, &[u8], u32, u32, u32)] = &[
        (".text", &code, 1, 6, START),
        (".strtab", b"\0Entry\0$a.0\0Thumb\0", 3, 0, 0),
        (".symtab", &symbol_table, 2, 0, 0),
        (
            ".debug_abbrev",
            &[1, 0x11, 0, 0x10, 0x17, 0x1b, 8, 3, 8, 0, 0, 0],
            1,
            0,
            0,
        ),
        (".debug_info", &debug_info(order, version), 1, 0, 0),
        (".debug_line", &line_table(order, version, broken), 1, 0, 0),
    ];
    let mut names = vec![0];
    for &(name, ..) in descriptors {
        names.extend(name.bytes().chain([0]));
    }
    names.extend(b".shstrtab\0");
    let sections = descriptors
        .iter()
        .map(|&(name, bytes, kind, flags, address)| Section {
            name,
            bytes,
            kind,
            flags,
            address,
        })
        .chain([Section {
            name: ".shstrtab",
            bytes: &names,
            kind: 3,
            flags: 0,
            address: 0,
        }]);
    elf_bytes(order, sections)
}

fn elf_bytes<'a>(order: Order, sections: impl Iterator<Item = Section<'a>>) -> Vec<u8> {
    let mut image = vec![0; 52];
    image[..7].copy_from_slice(&[
        0x7f,
        b'E',
        b'L',
        b'F',
        1,
        if matches!(order, Order::Big) { 2 } else { 1 },
        1,
    ]);
    image[16..18].copy_from_slice(&order.half(2)); // ET_EXEC
    image[18..20].copy_from_slice(&order.half(40)); // EM_ARM
    order.set_word(&mut image, 20, 1);
    order.set_word(&mut image, 24, START);
    image[40..42].copy_from_slice(&order.half(52));
    image[46..48].copy_from_slice(&order.half(40));
    let mut headers = vec![0; 40];
    let mut name = 1;
    let mut count = 1;
    for section in sections {
        let offset = image.len().next_multiple_of(4);
        image.resize(offset, 0);
        let link = if section.kind == 2 {
            [2, 2, 4, 16]
        } else {
            [0, 0, 1, 0]
        };
        for word in [
            name,
            section.kind,
            section.flags,
            section.address,
            len32(&image),
            len32(section.bytes),
            link[0],
            link[1],
            link[2],
            link[3],
        ] {
            headers.extend(order.word(word));
        }
        image.extend(section.bytes);
        name += u32::try_from(section.name.len() + 1).unwrap();
        count += 1;
    }
    image.resize(image.len().next_multiple_of(4), 0);
    let offset = len32(&image);
    order.set_word(&mut image, 32, offset);
    image[48..50].copy_from_slice(&order.half(count));
    image[50..52].copy_from_slice(&order.half(count - 1));
    image.extend(headers);
    image
}
