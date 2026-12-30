// SPDX-License-Identifier: MPL-2.0
//! The SH-2 ELF reader and its scoped import, against files written by hand
//! and a small board map with a mirrored cache-through area.
use core::num::NonZeroU8;
use top_host_api::{
    AddressSpace, SourceId,
    evidence::{
        ContinuitySegment, EvidencePlane, EvidenceView, LocationScope, OccurrenceId, PhysicalSpan,
        ProducerDescriptor, ProducerId, ProducerKind, StoreDescriptor, StoreId,
    },
};
use top_probe::symbols::{
    ElfImport, QualifiedSymbols,
    sh2::{MAX_ELF_BYTES, Sh2Elf},
};

mod sh2_elf;
use sh2_elf::{Fixture, PATH, ROM, TEXT};

const THROUGH: u32 = 0x2000_0000;
const MASTER: ProducerId = ProducerId(3);
const SLAVE: ProducerId = ProducerId(4);
const PROGRAM: StoreId = StoreId(2);
const SDRAM: StoreId = StoreId(9);

const CPU: ProducerDescriptor = ProducerDescriptor {
    id: MASTER,
    name: "master",
    kind: ProducerKind::Cpu { isa: "sh2" },
    source: Some(SourceId(3)),
    space: AddressSpace(3),
    unit: NonZeroU8::MIN,
};
const PRODUCERS: &[ProducerDescriptor] = &[
    CPU,
    ProducerDescriptor {
        id: SLAVE,
        name: "slave",
        source: Some(SourceId(4)),
        space: AddressSpace(4),
        ..CPU
    },
];
const STORES: &[StoreDescriptor] = &[
    StoreDescriptor {
        id: PROGRAM,
        name: "program",
        byte_len: 0x40_0000,
    },
    StoreDescriptor {
        id: SDRAM,
        name: "sdram",
        byte_len: 0x4_0000,
    },
];

const fn plane(producer: ProducerId, store: StoreId) -> EvidencePlane {
    EvidencePlane { producer, store }
}

const PLANES: &[EvidencePlane] = &[
    plane(MASTER, PROGRAM),
    plane(MASTER, SDRAM),
    plane(SLAVE, PROGRAM),
    plane(SLAVE, SDRAM),
];

fn scope(producer: ProducerId, first: u32, store: StoreId, start: u32, len: u32) -> LocationScope {
    let span = PhysicalSpan {
        store,
        start: u64::from(start),
        end: u64::from(start + len),
    };
    let occurrence = OccurrenceId {
        segment: ContinuitySegment(1),
        ordinal: 1,
    };
    EvidenceView::new(PRODUCERS, STORES, PLANES, &[], 0)
        .unwrap()
        .location_scope(producer, u64::from(first), span, occurrence)
        .unwrap()
}

/// The 4 KiB window around an address, as the board map would report it.
fn window(producer: ProducerId, address: u32) -> Option<LocationScope> {
    let physical = address & !THROUGH;
    let (store, offset) = match physical {
        0x0200_0000..=0x023f_ffff => (PROGRAM, physical & 0x3f_ffff),
        0x0600_0000..=0x07ff_ffff => (SDRAM, physical & 0x3_ffff),
        _ => return None,
    };
    let first = address & !0xfff;
    Some(scope(producer, first, store, offset & !0xfff, 0x1000))
}

fn parse(fixture: &Fixture) -> Sh2Elf {
    Sh2Elf::parse(&fixture.build()).unwrap()
}

fn import(
    names: &mut QualifiedSymbols,
    cpu: ProducerId,
    elf: &Sh2Elf,
) -> Result<ElfImport, String> {
    let windows = elf.windows(None, |address| window(cpu, address))?;
    names.load_elf(&windows, "game.elf", elf)
}

fn labels(names: &QualifiedSymbols, cpu: ProducerId, address: u32) -> Vec<String> {
    let at = window(cpu, address)
        .and_then(|scope| scope.at(u64::from(address)))
        .unwrap();
    names
        .aliases(at)
        .iter()
        .map(|label| label.name.to_string())
        .collect()
}

#[test]
fn every_line_version_gives_the_same_names_sizes_and_rows() {
    for line_version in 2..=5 {
        let elf = parse(&Fixture {
            line_version,
            ..Fixture::default()
        });
        assert!(elf.warnings().is_empty(), "v{line_version}");
        assert_eq!(
            elf.symbols().collect::<Vec<_>>(),
            [
                (ROM, "RomMain", None),
                (TEXT, "_start", Some(8)),
                (TEXT, "start_alias", None),
                (TEXT + 4, "dwarf_only", None),
                (TEXT + 8, "Shared", Some(4)),
            ]
        );
        assert_eq!(elf.skipped(), 1);
        for (address, line) in [
            (TEXT, Some(10)),
            (TEXT + 6, Some(11)),
            (TEXT + 8, Some(14)),
            (TEXT + 12, None),
            (ROM, Some(30)),
            (ROM + 6, Some(31)),
            (ROM + 8, None),
        ] {
            assert_eq!(
                elf.source().line_for(address),
                line.map(|line| (PATH, line)),
                "v{line_version} {address:#x}"
            );
        }
    }
}

#[test]
fn stripped_files_and_reordered_tables_read_the_same() {
    let expected = parse(&Fixture::default());
    for fixture in [
        Fixture {
            dynamic: true,
            ..Fixture::default()
        },
        Fixture {
            reverse: true,
            ..Fixture::default()
        },
    ] {
        assert!(parse(&fixture).symbols().eq(expected.symbols()));
    }
}

#[test]
fn foreign_and_oversized_files_are_refused() {
    let linked = "expected a linked big-endian ELF32 executable";
    for (fixture, expected) in [
        (
            Fixture {
                machine: 8,
                ..Fixture::default()
            },
            "unsupported ELF machine 8",
        ),
        (
            Fixture {
                kind: 1,
                ..Fixture::default()
            },
            linked,
        ),
        (
            Fixture {
                data: 1,
                ..Fixture::default()
            },
            linked,
        ),
    ] {
        assert_eq!(Sh2Elf::parse(&fixture.build()).unwrap_err(), expected);
    }
    let elf64 = Fixture {
        class: 2,
        ..Fixture::default()
    };
    assert!(Sh2Elf::parse(&elf64.build()).is_err());
    assert_eq!(
        Sh2Elf::parse(&vec![0; MAX_ELF_BYTES + 1]).unwrap_err(),
        "ELF exceeds the debugger's size limit"
    );
}

#[test]
fn truncated_and_corrupt_files_never_panic() {
    for line_version in [2, 5] {
        let image = Fixture {
            line_version,
            ..Fixture::default()
        }
        .build();
        for end in 0..image.len() {
            assert!(Sh2Elf::parse(&image[..end]).is_err(), "{end}");
        }
        for (index, &byte) in image.iter().enumerate() {
            for value in [0, 0x7f, 0xff, byte ^ 0x80] {
                let mut bad = image.clone();
                bad[index] = value;
                // Any answer will do, as long as it can also be bound.
                if let Ok(elf) = Sh2Elf::parse(&bad) {
                    let _ = import(&mut QualifiedSymbols::default(), MASTER, &elf);
                }
            }
        }
    }
}

#[test]
fn damaged_line_tables_keep_the_symbol_names() {
    let good = Fixture::default().debug_line();
    let mut damaged: Vec<Vec<u8>> = (0..good.len()).map(|end| good[..end].to_vec()).collect();
    damaged.push(vec![0xff; 64]);
    let unknown = Fixture {
        line_version: 9,
        ..Fixture::default()
    };
    damaged.push(unknown.debug_line());
    for lines in damaged {
        let elf = parse(&Fixture {
            lines: Some(lines),
            ..Fixture::default()
        });
        assert_eq!(elf.warnings().len(), 1);
        assert!(elf.symbols().any(|row| row == (TEXT, "_start", Some(8))));
        assert_eq!(elf.source().line_for(TEXT), None);
    }
}

#[test]
fn names_follow_the_storage_to_both_addresses_of_one_cpu() {
    let elf = parse(&Fixture::default());
    let mut names = QualifiedSymbols::default();
    assert_eq!(
        import(&mut names, MASTER, &elf),
        Ok(ElfImport {
            loaded: 5,
            skipped: 1,
            windows: 4,
            source_rows: 10,
        })
    );
    for base in [0, THROUGH] {
        assert_eq!(
            labels(&names, MASTER, base + TEXT),
            ["_start", "start_alias"]
        );
        assert_eq!(labels(&names, MASTER, base + ROM), ["RomMain"]);
        let scope = window(MASTER, base + TEXT).unwrap();
        let at = scope.at(u64::from(base + TEXT)).unwrap();
        assert_eq!(names.size(at, "_start"), Some(8));
        assert_eq!(names.size(at, "start_alias"), None);
        assert_eq!(names.lookup("_start", Some(scope)), Some(at));
        let lines = names.source_lines(scope).unwrap();
        assert_eq!(lines.line_for(base + TEXT + 4), Some((PATH, 11)));
        assert_eq!(lines.line_for(base + TEXT + 12), None);
    }
    // The other SH-2 and the next SDRAM mirror are different windows.
    assert!(labels(&names, SLAVE, TEXT).is_empty());
    assert!(labels(&names, MASTER, TEXT + 0x4_0000).is_empty());

    import(&mut names, SLAVE, &elf).unwrap();
    assert_eq!(
        labels(&names, SLAVE, TEXT | THROUGH),
        ["_start", "start_alias"]
    );
    // A second import replaces the first instead of adding to it.
    import(&mut names, MASTER, &elf).unwrap();
    assert_eq!(labels(&names, MASTER, TEXT), ["_start", "start_alias"]);
}

#[test]
fn an_explicit_window_is_the_only_target() {
    let elf = parse(&Fixture::default());
    let mut names = QualifiedSymbols::default();
    for target in [TEXT | THROUGH, TEXT + 0x4_0000] {
        let only = window(MASTER, target);
        let windows = elf
            .windows(only, |address| window(MASTER, address))
            .unwrap();
        assert_eq!(windows.len(), 1);
        assert_eq!(
            names.load_elf(&windows, "game.elf", &elf),
            Ok(ElfImport {
                loaded: 4,
                skipped: 2,
                windows: 1,
                source_rows: 3,
            })
        );
        assert_eq!(labels(&names, MASTER, target), ["_start", "start_alias"]);
        assert!(labels(&names, MASTER, TEXT).is_empty());
    }
}

#[test]
fn a_refused_import_keeps_the_previous_names() {
    let elf = parse(&Fixture::default());
    let mut names = QualifiedSymbols::default();
    import(&mut names, MASTER, &elf).unwrap();
    let unmapped = elf.windows(None, |_| None).unwrap();
    assert_eq!(
        names.load_elf(&unmapped, "game.elf", &elf).unwrap_err(),
        "nothing in this ELF lies in storage this CPU can see now"
    );
    let windows = elf
        .windows(None, |address| window(MASTER, address))
        .unwrap();
    assert!(names.load_elf(&windows, "", &elf).is_err());
    assert_eq!(labels(&names, MASTER, TEXT), ["_start", "start_alias"]);
    assert_eq!(labels(&names, MASTER, ROM), ["RomMain"]);
}

#[test]
fn display_order_ignores_which_view_a_name_was_linked_for() {
    let elf = parse(&Fixture {
        extra: vec![("through", TEXT | THROUGH | 4, 0x12)],
        ..Fixture::default()
    });
    let mut names = QualifiedSymbols::default();
    import(&mut names, MASTER, &elf).unwrap();
    for address in [TEXT + 4, TEXT | THROUGH | 4] {
        assert_eq!(labels(&names, MASTER, address), ["through", "dwarf_only"]);
    }
}

#[test]
fn a_name_on_a_lone_byte_lane_is_found() {
    let elf = parse(&Fixture {
        extra: vec![("Odd", 0x0220_0003, 0x11)],
        ..Fixture::default()
    });
    // Battery RAM on the odd lane: each byte is a window of its own.
    let lane = |address: u32| {
        let physical = address & !THROUGH;
        let odd = (0x0220_0000..0x0220_1000).contains(&physical) && physical % 2 == 1;
        odd.then(|| scope(MASTER, address, SDRAM, (physical & 0xfff) / 2, 1))
    };
    let mut names = QualifiedSymbols::default();
    let windows = elf.windows(None, lane).unwrap();
    let result = names.load_elf(&windows, "game.elf", &elf).unwrap();
    assert_eq!((result.loaded, result.windows), (1, 2));
    for address in [0x0220_0003, 0x2220_0003] {
        let at = lane(address).unwrap().at(u64::from(address)).unwrap();
        assert_eq!(names.aliases(at)[0].name.as_ref(), "Odd");
    }
}

#[test]
fn names_too_long_for_the_debugger_are_skipped() {
    let longest: &'static str = "x".repeat(1024).leak();
    let longer: &'static str = "y".repeat(1025).leak();
    let elf = parse(&Fixture {
        extra: vec![(longest, TEXT + 2, 0x12), (longer, TEXT + 2, 0x12)],
        ..Fixture::default()
    });
    assert_eq!(elf.skipped(), 2);
    assert!(elf.symbols().any(|(_, name, _)| name == longest));
}

#[test]
fn overlong_section_names_leave_only_the_symbols() {
    let mut image = Fixture {
        lines: Some(vec![b'x'; 5000]),
        ..Fixture::default()
    }
    .build();
    image[50..52].copy_from_slice(&[0, 7]); // e_shstrndx: `.debug_line`
    let elf = Sh2Elf::parse(&image).unwrap();
    assert_eq!(elf.warnings(), ["DWARF not loaded: section name too long"]);
    assert!(elf.symbols().any(|row| row == (TEXT, "_start", Some(8))));
}

/// A program whose `.debug_line` holds only these sequences. Each is the opcodes
/// between the address of `TEXT` and the end of the sequence.
fn with_sequences(sequences: &[Vec<u8>]) -> Sh2Elf {
    let mut lines = Fixture::default().debug_line();
    let header = u32::from_be_bytes(lines[6..10].try_into().unwrap());
    lines.truncate(10 + usize::try_from(header).unwrap());
    for opcodes in sequences {
        lines.extend([0, 5, 2]); // DW_LNE_set_address
        lines.extend(TEXT.to_be_bytes());
        lines.extend(opcodes);
        lines.extend([2, 1, 0, 1, 1]); // DW_LNS_advance_pc, DW_LNE_end_sequence
    }
    let len = u32::try_from(lines.len() - 4).unwrap();
    lines[..4].copy_from_slice(&len.to_be_bytes());
    let elf = parse(&Fixture {
        lines: Some(lines),
        ..Fixture::default()
    });
    assert!(elf.warnings().is_empty());
    elf
}

#[test]
fn json_keeps_the_rows_that_share_an_address() {
    // DW_LNS_copy for line 1, then DW_LNS_advance_line and DW_LNS_copy for line
    // 2 at the same address.
    let elf = with_sequences(&[vec![1, 3, 1, 1]]);
    let mut names = QualifiedSymbols::default();
    import(&mut names, MASTER, &elf).unwrap();
    let scope = window(MASTER, TEXT).unwrap();
    let document = names.export_json(scope).unwrap();
    let mut copy = QualifiedSymbols::default();
    copy.load_json(scope, &document).unwrap();
    for table in [&names, &copy] {
        let lines = table.source_lines(scope).unwrap();
        assert_eq!(lines.pcs_for(PATH, 1), [TEXT]);
        assert_eq!(lines.pcs_for(PATH, 2), [TEXT]);
        assert_eq!(lines.line_for(TEXT), Some((PATH, 2)));
    }
    assert_eq!(copy.export_json(scope), Ok(document));
}

#[test]
fn source_rows_are_limited_over_all_windows() {
    // 64 sequences of 2048 rows, each over the whole 4 KiB window. Opcode 30
    // is the next line, one instruction later.
    let mut opcodes = vec![1];
    opcodes.extend([30; 2047]);
    let elf = with_sequences(&vec![opcodes; 64]);

    let mut names = QualifiedSymbols::default();
    let mut load = |mirror: u32| {
        let only = window(MASTER, TEXT + mirror * 0x4_0000);
        let windows = elf
            .windows(only, |address| window(MASTER, address))
            .unwrap();
        names
            .load_elf(&windows, "game.elf", &elf)
            .map(|import| import.source_rows)
    };
    for mirror in 0..4 {
        assert_eq!(load(mirror), Ok(131_072));
    }
    assert_eq!(load(4), Err("too many source rows".into()));
    // A replaced window gives its rows back.
    assert_eq!(load(0), Ok(131_072));
    assert_eq!(labels(&names, MASTER, TEXT), ["_start", "start_alias"]);
    assert!(labels(&names, MASTER, TEXT + 4 * 0x4_0000).is_empty());
}
