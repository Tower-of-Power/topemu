// SPDX-License-Identifier: MPL-2.0
//! Synthetic event-time windows and project-authored sidecars only.
use core::num::NonZeroU8;
use top_host_api::{
    AddressSpace, DebugError,
    evidence::{
        ContentDigest, ContinuitySegment, EvidencePlane, EvidenceView, ImageGeneration,
        LocationScope, OccurrenceId, PhysicalSpan, ProducerDescriptor, ProducerId, ProducerKind,
        StoreDescriptor, StoreId,
    },
};
use top_probe::{
    listing::Cpu,
    symbols::{LabelKind, QualifiedSourceLines, QualifiedSymbols, Symbols},
};

const LEFT: ProducerId = ProducerId(1);
const RIGHT: ProducerId = ProducerId(2);
const WORD: ProducerId = ProducerId(3);
const CPU: ProducerDescriptor = ProducerDescriptor {
    id: LEFT,
    name: "left",
    kind: ProducerKind::Cpu { isa: "test" },
    source: None,
    space: AddressSpace(7),
    unit: NonZeroU8::MIN,
};
const PRODUCERS: &[ProducerDescriptor] = &[
    CPU,
    ProducerDescriptor {
        id: RIGHT,
        name: "right",
        ..CPU
    },
    ProducerDescriptor {
        id: WORD,
        name: "word",
        unit: NonZeroU8::new(2).unwrap(),
        ..CPU
    },
];
const RAM: StoreId = StoreId(1);
const OTHER: StoreId = StoreId(2);
const STORES: &[StoreDescriptor] = &[
    StoreDescriptor {
        id: RAM,
        name: "ram",
        byte_len: 0x1000,
    },
    StoreDescriptor {
        id: OTHER,
        name: "other",
        byte_len: 0x1000,
    },
];
const fn plane(producer: ProducerId, store: StoreId) -> EvidencePlane {
    EvidencePlane { producer, store }
}
const PLANES: &[EvidencePlane] = &[
    plane(LEFT, RAM),
    plane(LEFT, OTHER),
    plane(RIGHT, RAM),
    plane(WORD, RAM),
];
const LOAD: OccurrenceId = OccurrenceId {
    segment: ContinuitySegment(1),
    ordinal: 1,
};
const BANK: PhysicalSpan = PhysicalSpan {
    store: RAM,
    start: 0,
    end: 0x100,
};

fn view() -> EvidenceView<'static> {
    EvidenceView::new(PRODUCERS, STORES, PLANES, &[], 0).unwrap()
}

fn window(first: u64, occurrence: OccurrenceId) -> LocationScope {
    view()
        .location_scope(LEFT, first, BANK, occurrence)
        .unwrap()
}

#[test]
fn same_name_and_pc_distinguish_bank_cpu_and_store_instance() {
    let base = window(0x200, LOAD);
    let bank = PhysicalSpan {
        start: 0x100,
        end: 0x200,
        ..BANK
    };
    for (producer, span) in [
        (LEFT, bank),
        (RIGHT, BANK),
        (
            LEFT,
            PhysicalSpan {
                store: OTHER,
                ..BANK
            },
        ),
    ] {
        let other = view().location_scope(producer, 0x200, span, LOAD).unwrap();
        let mut index = QualifiedSymbols::default();
        for scope in [base, other] {
            let at = scope.at(0x204).unwrap();
            assert!(index.resolve(at).is_none());
            index.insert(at, LabelKind::ScopedUser, "entry", "map");
            assert_eq!(index.lookup("entry", Some(scope)), Some(at));
        }
        assert_eq!(index.lookup("entry", None), None);
        let at = other.at(0x204).unwrap();
        assert_eq!(at.physical_offset(), span.start + 4);
        assert_eq!(other.space(), CPU.space);
        assert_eq!(other.plane(), plane(producer, span.store));
    }
}

#[test]
fn replacements_identical_reloads_and_timeline_breaks_keep_distinct_bindings() {
    let original = ImageGeneration {
        occurrence: LOAD,
        digest: Some(ContentDigest([1; 32])),
    };
    let replacement = ImageGeneration {
        occurrence: OccurrenceId { ordinal: 2, ..LOAD },
        digest: Some(ContentDigest([2; 32])),
    };
    let reload = ImageGeneration {
        occurrence: OccurrenceId { ordinal: 3, ..LOAD },
        ..original
    };
    let restart = ImageGeneration {
        occurrence: OccurrenceId {
            segment: ContinuitySegment(2),
            ..LOAD
        },
        ..original
    };
    assert_ne!(original.digest, replacement.digest);
    assert_eq!(original.digest, reload.digest);
    let mut index = QualifiedSymbols::default();
    for image in [original, replacement, reload, restart] {
        let scope = window(0x200, image.occurrence);
        let at = scope.at(0x200).unwrap();
        assert_eq!(scope.occurrence(), image.occurrence);
        assert!(index.resolve(at).is_none());
        index.insert(at, LabelKind::ScopedUser, "entry", "overlay");
        assert_eq!(index.lookup("entry", Some(scope)), Some(at));
        if image != original {
            assert_eq!(index.lookup("entry", None), None);
        }
    }
}

#[test]
fn aliases_keep_priority_origin_and_unique_reverse_targets() {
    let scope = window(0x200, LOAD);
    let at = scope.at(0x200).unwrap();
    let mut flat = Symbols::default();
    flat.add_map("a.map", "m68k 200 Zed\nm68k 200 Alpha\nz80 200 other")
        .unwrap();
    let mut index = QualifiedSymbols::default();
    index.insert(at, LabelKind::Generated, "auto", "analysis");
    index.insert(at, LabelKind::Documented, "port", "manual");
    index.bind_flat(scope, &flat, Cpu::M68k);
    assert_eq!(index.resolve(at).unwrap().0.name.as_ref(), "Zed");
    for name in ["main", "alias", "main"] {
        index.insert(at, LabelKind::ScopedUser, name, "user");
    }
    let names: Vec<_> = index
        .aliases(at)
        .iter()
        .map(|label| label.name.as_ref())
        .collect();
    assert_eq!(names, ["main", "alias", "Zed", "Alpha", "port", "auto"]);
    assert_eq!(index.aliases(at)[2].origin.as_ref(), "a.map");
    for name in names {
        assert_eq!(index.lookup(name, None), Some(at));
    }
    assert_eq!(index.lookup("other", None), None);
    index.insert(
        scope.at(0x201).unwrap(),
        LabelKind::ScopedUser,
        "alias",
        "user",
    );
    assert_eq!(index.lookup("alias", Some(scope)), None);
    assert_eq!(flat.resolve(Cpu::M68k, 0x200), Some(("Zed", 0)));
    assert_eq!(flat.lookup("main"), None);
}

#[test]
fn nearest_name_cannot_cross_even_physically_adjacent_windows() {
    let left = window(0x200, LOAD);
    let right = view()
        .location_scope(
            LEFT,
            0x300,
            PhysicalSpan {
                start: 0x100,
                end: 0x200,
                ..BANK
            },
            LOAD,
        )
        .unwrap();
    let mut flat = Symbols::default();
    flat.add_map("a.map", "m68k 2f0 previous").unwrap();
    let mut index = QualifiedSymbols::default();
    index.bind_flat(left, &flat, Cpu::M68k);
    index.bind_flat(right, &flat, Cpu::M68k);
    let (label, distance) = index.resolve(left.at(0x2ff).unwrap()).unwrap();
    assert_eq!((label.name.as_ref(), distance), ("previous", 15));
    assert!(left.at(0x300).is_none());
    assert!(index.resolve(right.at(0x300).unwrap()).is_none());
    assert_eq!(flat.resolve(Cpu::M68k, 0x300), Some(("previous", 16)));
}

#[test]
fn checked_windows_preserve_address_units_and_reject_invalid_spans() {
    let word = view().location_scope(WORD, 0x100, BANK, LOAD).unwrap();
    assert_eq!(word.logical(), 0x100..0x180);
    assert_eq!(word.at(0x17f).unwrap().physical_offset(), 0xfe);
    for (first, span) in [
        (u64::MAX, BANK),
        (0, PhysicalSpan { end: 0, ..BANK }),
        (
            0,
            PhysicalSpan {
                start: 0x200,
                ..BANK
            },
        ),
        (0, PhysicalSpan { end: 3, ..BANK }),
        (
            0,
            PhysicalSpan {
                end: 0x1002,
                ..BANK
            },
        ),
        (
            0,
            PhysicalSpan {
                store: OTHER,
                ..BANK
            },
        ),
    ] {
        assert_eq!(
            view().location_scope(WORD, first, span, LOAD),
            Err(DebugError::InvalidTarget)
        );
    }
}

#[test]
fn qualified_sources_stop_at_boundaries_and_keep_reload_breakpoints_separate() {
    let mut first = Symbols::neo_geo();
    first
        .add_sdcc_noi("sound.noi", include_str!("fixtures/neo/sound.noi"))
        .unwrap();
    first
        .add_sdcc_cdb("sound.cdb", include_str!("fixtures/neo/sound.cdb"))
        .unwrap();
    let mut second = Symbols::neo_geo();
    second
        .add_sdcc_cdb("tick.cdb", include_str!("fixtures/neo/c-sample.cdb"))
        .unwrap();
    let a = window(0x100, LOAD);
    let b = window(0x100, OccurrenceId { ordinal: 2, ..LOAD });
    let clipped = window(0x101, LOAD);
    let mut lines = QualifiedSourceLines::default();
    lines.bind(a, first.source_lines_for(Cpu::Z80));
    lines.bind(clipped, first.source_lines_for(Cpu::Z80));
    assert_eq!(lines.line_for(b.at(0x100).unwrap()), None);
    lines.bind(b, second.source_lines_for(Cpu::Z80));
    assert_eq!(lines.line_for(a.at(0x101).unwrap()), Some(("sound.s", 47)));
    assert_eq!(lines.line_for(b.at(0x101).unwrap()), Some(("tick.c", 4)));
    assert_eq!(lines.line_for(clipped.at(0x101).unwrap()), None);
    assert_eq!(lines.locations_for(a, "sound.s", 47).next(), a.at(0x100));
    assert_eq!(lines.locations_for(b, "sound.s", 47).next(), None);
    assert_eq!(lines.locations_for(clipped, "sound.s", 47).next(), None);
    assert_eq!(first.lookup("init"), Some((Cpu::Z80, 0x100)));
}

#[test]
fn source_breakpoints_keep_all_starts_without_masking_a_high_pc() {
    let mut flat = Symbols::default();
    flat.add_elf(
        "source.elf",
        include_bytes!("fixtures/source-lines/dwarf5.elf"),
    )
    .unwrap();
    let low = window(0x200, LOAD);
    let high = window(0x100_0200, LOAD);
    let mut lines = QualifiedSourceLines::default();
    for scope in [low, high] {
        lines.bind(scope, flat.source_lines());
    }
    let file = "/build/source-lines/source.c";
    let starts: Vec<_> = lines.locations_for(low, file, 15).collect();
    assert_eq!(starts, [low.at(0x23c).unwrap(), low.at(0x24a).unwrap()]);
    assert_eq!(lines.locations_for(high, file, 15).next(), None);
    assert_eq!(lines.line_for(high.at(0x100_023c).unwrap()), None);
    assert_eq!(flat.source_lines().line_for(0x100_023c), Some((file, 15)));
}

#[test]
fn elf_dwarf_vasm_and_asm68k_imports_keep_their_flat_results() {
    let mut elf = Symbols::neo_geo();
    elf.add_elf("cart.elf", include_bytes!("fixtures/neo/cart.elf"))
        .unwrap();
    let mut vasm = Symbols::default();
    vasm.add_listing("game.lst", include_str!("fixtures/vasm/game.lst"))
        .unwrap();
    let mut asm = Symbols::default();
    asm.add_listing("labels.lst", include_str!("fixtures/asm68k/labels.lst"))
        .unwrap();
    let scope = window(0x200, LOAD);
    let mut lines = QualifiedSourceLines::default();
    for (symbols, name, pc) in [
        (&elf, "start", 0x200),
        (&vasm, "Start", 0x200),
        (&asm, "Boot", 0x220),
    ] {
        let mut index = QualifiedSymbols::default();
        index.bind_flat(scope, symbols, Cpu::M68k);
        assert_eq!(index.lookup(name, None), scope.at(u64::from(pc)));
        assert_eq!(symbols.lookup(name), Some((Cpu::M68k, pc)));
        lines.bind(scope, symbols.source_lines());
        assert_eq!(
            lines.line_for(scope.at(u64::from(pc)).unwrap()),
            symbols.source_lines().line_for(pc)
        );
    }
    assert_eq!(
        elf.source_lines().line_for(0x200),
        Some(("/neo/cart.s", 80))
    );
    assert_eq!(vasm.source_lines().line_for(0x202), Some(("game.s", 8)));
    assert!(!asm.source_lines().has_data());
}

#[test]
fn scoped_maps_keep_local_aliases_and_replace_only_the_selected_window() {
    use top_probe::symbols::SymbolFormat::Map;
    let a = window(0x200, LOAD);
    let b = view()
        .location_scope(
            LEFT,
            0x200,
            PhysicalSpan {
                start: 0x100,
                end: 0x200,
                ..BANK
            },
            LOAD,
        )
        .unwrap();
    let mut index = QualifiedSymbols::default();
    let start = a.at(0x200).unwrap();
    index.insert(start, LabelKind::Documented, "entry", "manual");
    for scope in [a, b] {
        assert_eq!(
            index.load(
                scope,
                Map,
                "demo",
                "200 entry # main\n200 .local\n204 .local\n200 alias"
            ),
            Ok(4)
        );
        assert_eq!(index.lookup(".local", Some(scope)), None);
        assert_eq!(index.lookup("alias", Some(scope)), scope.at(0x200));
    }
    assert_eq!(index.lookup("entry", None), None);
    assert_eq!(index.resolve(start).unwrap().0.origin.as_ref(), "demo");
    index.load(a, Map, "second", "204 other").unwrap();
    assert_eq!(index.lookup("alias", None), b.at(0x200));
    assert_eq!(index.lookup("entry", Some(a)), Some(start));
    assert_eq!(index.resolve(start).unwrap().0.kind, LabelKind::Documented);
    assert_eq!(index.lookup("other", None), a.at(0x204));
}

#[test]
fn nm_lines_are_exact_and_late_errors_preserve_all_bindings() {
    use top_probe::symbols::SymbolFormat::{Ld, Map, Nm};
    let scope = window(0x200, LOAD);
    let mut index = QualifiedSymbols::default();
    index
        .load(
            scope,
            Nm,
            "demo.nm",
            "0208 t .L1\tsrc/start.s:7\n0200 T Boot src/start.s:7\n0200 T Alias",
        )
        .unwrap();
    let before = format!("{index:?}");
    for (format, text) in [
        (Map, "200 new\n300 outside"),
        (Map, "200 new\n202 bad extra"),
        (Nm, "0210 D score\n0200 t other file:0"),
        (Nm, "0200 T main\n U missing"),
        (Nm, "0200 T main\n0200 X bad"),
        (Nm, "0200 T main\n0201 T bad source.s:7 extra"),
        (Ld, ".text 0x200 0x20\n0x200 new\n0x220 past"),
        (Ld, ".text 0x200 0x20 load address\n0x200 new"),
        (Ld, "0x200 orphan"),
        (Map, "# empty"),
    ] {
        assert!(index.load(scope, format, "bad", text).is_err(), "{text}");
        assert_eq!(format!("{index:?}"), before);
    }
    let lines = index.source_lines(scope).unwrap();
    assert_eq!(lines.line_for(0x200), Some(("src/start.s", 7)));
    assert_eq!(lines.line_for(0x201), None);
    assert_eq!(lines.pcs_for("src/start.s", 7), [0x200, 0x208]);
    index.load(scope, Map, "new", "200 other").unwrap();
    assert_eq!(index.lookup("Boot", None), None);
    assert!(!index.source_lines(scope).unwrap().has_data());
}

#[test]
fn linked_map_uses_section_vma_and_never_rebases_load_addresses() {
    use top_probe::symbols::SymbolFormat::Ld;
    let scope = window(0x200, LOAD);
    let mut index = QualifiedSymbols::default();
    let header = "Linker script and memory map\n.text 0x00000200 0x20 load address 0x00000280";
    index
        .load(
            scope,
            Ld,
            "linked",
            &format!("{header}\n   0x204 Boot\n.data 0x240 0x4\n 0x240 score"),
        )
        .unwrap();
    assert_eq!(index.lookup("Boot", None), scope.at(0x204));
    assert_eq!(index.lookup("score", None), scope.at(0x240));
    for tail in [
        "0x284 Boot",
        "0x200 . = ALIGN (4)",
        "0x200 name = .",
        ".data 0x200 0xffffffffffffffff",
    ] {
        assert!(
            index
                .load(scope, Ld, "bad", &format!("{header}\n0x200 other\n{tail}"))
                .is_err()
        );
        assert_eq!(index.lookup("Boot", None), scope.at(0x204));
    }
}

#[test]
fn mlb_rows_bind_physical_offsets_and_export_the_same_text() {
    let scope = view()
        .location_scope(
            LEFT,
            0x8000,
            PhysicalSpan {
                start: 0x100,
                end: 0x200,
                ..BANK
            },
            LOAD,
        )
        .unwrap();
    let mut index = QualifiedSymbols::default();
    let text = "R:0:Elsewhere\nP:20:PreviousBank\nP:0110:Main:one\\ntwo: three\n\
                P:0110:Alias\nP:0120-013F:Table\nP:0130::inside\nP:200:NextBank\n";
    let result = index.load_mlb(scope, "P", "game.mlb", text).unwrap();
    assert_eq!((result.loaded, result.skipped), (4, 3));
    assert_eq!(index.lookup("Main", Some(scope)), scope.at(0x8010));
    assert_eq!(index.lookup("PreviousBank", None), None);
    let first = &index.aliases(scope.at(0x8010).unwrap())[0];
    assert_eq!(
        (first.name.as_ref(), first.origin.as_ref()),
        ("Main", "game.mlb")
    );
    let output = index.export_mlb(scope, "NesPrgRom").unwrap();
    assert_eq!(
        output.text,
        "NesPrgRom:0110:Alias\nNesPrgRom:0110:Main:one\\ntwo: three\n\
         NesPrgRom:0120-013F:Table\nNesPrgRom:0130::inside\n"
    );
    assert_eq!((output.rows, output.omitted), (4, 0));
    index
        .load_mlb(scope, "NesPrgRom", "again", &output.text)
        .unwrap();
    assert_eq!(index.export_mlb(scope, "P").unwrap(), output);
    // The bus view of the same bindings uses the CPU window.
    let bus = index.export_mlb(scope, "NesMemory").unwrap().text;
    assert!(bus.contains("NesMemory:8020-803F:Table\n"));
    index.load_mlb(scope, "G", "bus", &bus).unwrap();
    assert_eq!(index.export_mlb(scope, "P").unwrap(), output);
}

#[test]
fn mlb_errors_keep_bindings_and_other_formats_export_without_stale_notes() {
    use top_probe::symbols::SymbolFormat::Map;
    let scope = window(0x200, LOAD);
    let mut index = QualifiedSymbols::default();
    index
        .load_mlb(scope, "P", "a.mlb", "P:4:entry:note")
        .unwrap();
    let before = format!("{index:?}");
    let error = index
        .load_mlb(scope, "P", "b.mlb", "P:0:new\nP:zz:bad")
        .unwrap_err();
    assert_eq!(error, "b.mlb:2: invalid address");
    for (space, text) in [
        ("P", ""),
        ("P", "W:0:other"),
        ("P", "P:100:past"),
        ("a:b", "P:0:x"),
    ] {
        assert!(index.load_mlb(scope, space, "b.mlb", text).is_err());
    }
    assert_eq!(format!("{index:?}"), before);
    index
        .load(scope, Map, "a.map", "204 entry\n204 .local\n200 start")
        .unwrap();
    index.insert(
        scope.at(0x208).unwrap(),
        LabelKind::Generated,
        "auto",
        "analysis",
    );
    let output = index.export_mlb(scope, "P").unwrap();
    assert_eq!(output.text, "NesPrgRom:0000:start\nNesPrgRom:0004:entry\n");
    assert_eq!(output.omitted, 1);
}

#[test]
fn mlb_offsets_respect_the_producer_address_unit() {
    let scope = view().location_scope(WORD, 0x100, BANK, LOAD).unwrap();
    let mut index = QualifiedSymbols::default();
    let result = index
        .load_mlb(scope, "Rom", "w.mlb", "Rom:4-7:pair\nRom:5:odd")
        .unwrap();
    assert_eq!((result.loaded, result.skipped), (1, 1));
    assert_eq!(index.lookup("pair", None), scope.at(0x102));
    assert_eq!(
        index.export_mlb(scope, "Rom").unwrap().text,
        "Rom:0004-0007:pair\n"
    );
    assert_eq!(
        index.export_mlb(scope, "WordMemory").unwrap().text,
        "WordMemory:0102-0103:pair\n"
    );
}

#[test]
fn neo_map_uses_the_verified_span_after_a_mirror_or_partial_last_bank() {
    use top_probe::{neogeo::SymbolStore, symbols::SymbolFormat};

    let scope = view()
        .location_scope(
            LEFT,
            0xf000,
            PhysicalSpan {
                store: RAM,
                start: 0x800,
                end: 0x850,
            },
            LOAD,
        )
        .unwrap();
    let mut symbols = QualifiedSymbols::default();
    let format = SymbolFormat::NeoMap {
        store: SymbolStore::M1,
        bank: Some(0x21),
    };
    symbols
        .load(scope, format, "driver", "21:F000 Entry\nM1:084F Last")
        .unwrap();
    for invalid in [
        "20:F000",
        "21:F050",
        "M1:7ff",
        "M1:850",
        "P:800",
        "PRG:800",
        "Z80RAM:800",
    ] {
        assert!(
            symbols
                .load(scope, format, "driver", &format!("{invalid} Wrong"))
                .is_err()
        );
    }
    assert_eq!(symbols.lookup("Entry", Some(scope)), scope.at(0xf000));
    assert_eq!(symbols.lookup("Last", Some(scope)), scope.at(0xf04f));
    assert_eq!(SymbolStore::M1.address(scope, None, "21:F000"), None);
    assert_eq!(
        SymbolStore::ProgramRam.address(scope, None, "PRG:800"),
        Some(0xf000)
    );
}
