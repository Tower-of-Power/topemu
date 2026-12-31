// SPDX-License-Identifier: MPL-2.0
//! Synthetic gate handshakes. All offsets are physical bytes in 2M order.

use super::*;
use crate::debug::md_evidence::{CDC, STAMP, WORD};
use alloc::format;
use top_host_api::{MdWordView, MdWordWriter, WriterOrigin};

fn writers(machine: &NativeSession<MdCd>, offset: u64) -> [Option<MdWordWriter>; 2] {
    machine.md_word_writers(WORD_RAM_SPACE, offset).unwrap()
}

#[test]
fn sub_installs_code_and_returns_both_banks_to_main() {
    let mut machine = with_programs(
        &[
            0x23fc, 0x7042, 0x4e75, 0x000a, 0x0100, // MOVEQ, RTS in upper half
            0x13fc, 1, 0x00ff, 0x8003, // RET
            0x11fc, 1, 0x800f, 0x4e72, 0x2700,
        ],
        &[
            0x13fc, 2, 0x00a1, 0x2003, // DMNA
            0x4a39, 0x00a1, 0x200f, 0x67f8, // wait for Sub
            0x4eb9, 0x0022, 0x0100, // JSR
            0x3039, 0x0026, 0x0100, // read through mirror
            0x4e72, 0x2700,
        ],
    );
    start(&mut machine);
    assert!(run(&mut machine).is_none());
    let base = 0x2_0100;
    assert_eq!(
        flags(&machine, MAIN, WORD, base),
        CdlFlags::CODE | CdlFlags::DATA_READ
    );
    assert_eq!(flags(&machine, MAIN, WORD, base + 2), CdlFlags::CODE);
    for i in 0..4 {
        assert_eq!(flags(&machine, SUB, WORD, base + i), CdlFlags::DATA_WRITE);
        let [Some(writer), other] = writers(&machine, base + i) else {
            panic!("missing Sub writer")
        };
        assert_eq!(Some(writer), other);
        assert_eq!(writer.view, MdWordView::Linear);
        assert_eq!(writer.bank, None);
        assert_eq!(writer.write.source, SUB_68K);
        assert_eq!(
            writer.write.origin,
            WriterOrigin::Instruction { pc: SUB_START }
        );
        assert_eq!(u64::from(writer.logical), 0xa_0100 + i);
        assert_eq!(u64::from(writer.offset), base + i);
    }
    let cut = machine.physical_evidence().unwrap().freeze().unwrap();
    let code = cut
        .view
        .records()
        .iter()
        .zip(cut.origins)
        .find(|(row, _)| {
            row.logical == 0x22_0100
                && row.part.byte == 0
                && matches!(row.kind, EvidenceKind::Instruction { fetch: Some(_) })
        })
        .unwrap();
    assert!(
        matches!(code.0.backing, EvidenceBacking::Physical(s) if s.store == WORD && s.start == base)
    );
    assert!(code.1.generation.is_some());
    assert!(code.1.mapping_revision.is_some());
}

#[test]
fn overlays_keep_executed_word_ram_after_a_mirrored_reload() {
    let mut machine = with_programs(
        &[0x4e72, 0x2700],
        &[
            0x23fc, 0x7042, 0x4e75, 0x0022, 0x0100, // MOVEQ, RTS
            0x4eb9, 0x0022, 0x0100, // JSR
            0x33fc, 0x7043, 0x0026, 0x0100, // replace through the mirror
            0x4eb9, 0x0022, 0x0100, 0x4e72, 0x2700,
        ],
    );
    start(&mut machine);
    assert!(run(&mut machine).is_none());
    let history = machine.md_overlays().unwrap();
    let images: Vec<_> = history
        .images
        .iter()
        .filter(|i| i.span.store == WORD && i.span.start == 0x2_0100)
        .collect();
    assert_eq!(images.len(), 2);
    assert_eq!(images[0].bytes, [0x70, 0x42]);
    assert_eq!(images[1].bytes, [0x70, 0x43]);
    let cut = machine.physical_evidence().unwrap().freeze().unwrap();
    let executed: Vec<_> = cut
        .view
        .records()
        .iter()
        .zip(cut.origins)
        .filter_map(|(row, origin)| {
            (row.logical == 0x22_0100
                && row.part.byte == 0
                && matches!(row.kind, EvidenceKind::Instruction { .. }))
            .then_some(origin.generation)
        })
        .collect();
    assert_eq!(
        executed,
        images
            .iter()
            .map(|i| Some(i.generation.occurrence.ordinal))
            .collect::<Vec<_>>()
    );
}

fn swap() -> (NativeSession<MdCd>, u32) {
    // RET=0. Sub owns bank 1. Underwrite can touch only the low pixel,
    // overwrite only the high one. A same-value byte store still counts.
    let mut sub = vec![
        0x13fc, 4, 0x00ff, 0x8003, 0x33fc, 0xa000, 0x000c, 0x0100, 0x13fc, 12, 0x00ff, 0x8003,
        0x33fc, 0x0e0b, 0x0008, 0x0200, 0x13fc, 20, 0x00ff, 0x8003, 0x33fc, 0x0c00, 0x0008, 0x0200,
        0x13fc, 0xfb, 0x0008, 0x0201, 0x3039, 0x0008, 0x0200, // expanded $0C0B
        0x11fc, 1, 0x800f, 0x4a39, 0x00ff, 0x800e, 0x67f8, // wait for Main's cell store
    ];
    let switch = SUB_START + u32::try_from(sub.len() * 2).unwrap();
    sub.extend([
        0x13fc, 5, 0x00ff, 0x8003, // RET=1
        0x3039, 0x000c, 0x0100, // packed bank 0
        0x4e72, 0x2700,
    ]);
    let main = [
        0x4a39, 0x00a1, 0x200f, 0x67f8, 0x33fc, 0x1234, 0x0022, 4, // cell +4 -> packed +$100
        0x13fc, 1, 0x00a1, 0x200e, 0x0839, 0, 0x00a1, 0x2003, 0x67f6, // wait for RET=1
        0x3039, 0x0020, 0x0100, // packed bank 1
        0x4e72, 0x2700,
    ];
    (with_programs(&sub, &main), switch)
}

#[test]
fn symbol_windows_follow_the_split_and_keep_dot_aliases_distinct() {
    let (mut machine, _) = swap();
    let linear = machine.md_symbol_scope(M68K, 0x20_0100).unwrap();
    assert_eq!(linear.at(0x20_0100).unwrap().physical_offset(), 0x100);
    start(&mut machine);
    assert!(run(&mut machine).is_none());
    let main = machine.md_symbol_scope(M68K, 0x20_0100).unwrap();
    let sub = machine.md_symbol_scope(SUB_68K, 0xc_0100).unwrap();
    assert_ne!(main, linear);
    assert_eq!(main.logical(), 0x20_0100..0x20_0102);
    assert_eq!(main.physical_start(), 0x202);
    assert_eq!(sub.physical_start(), 0x200);
    let cell = machine.md_symbol_scope(M68K, 0x22_0004).unwrap();
    assert_eq!(cell.at(0x22_0004).unwrap().physical_offset(), 0x202);
    let high = machine.md_symbol_scope(SUB_68K, 0x8_0200).unwrap();
    let low = machine.md_symbol_scope(SUB_68K, 0x8_0201).unwrap();
    assert_eq!(high.physical_start(), sub.physical_start());
    assert_eq!(low.physical_start(), sub.physical_start());
    assert_ne!(high, low);
}

#[test]
fn swap_preserves_cell_and_dot_writers_and_masked_lanes() {
    let (mut machine, _) = swap();
    start(&mut machine);
    assert!(run(&mut machine).is_none());
    assert_eq!(
        &machine.system.debug_word_ram()[0x200..0x204],
        &[0x12, 0x34, 0xcb, 0]
    );
    let read = CdlFlags::DATA_READ;
    let write = CdlFlags::DATA_WRITE;
    for (producer, offset, expected) in [
        (MAIN, 0x200, write),
        (MAIN, 0x201, write),
        (SUB, 0x200, read),
        (SUB, 0x201, read),
        (MAIN, 0x202, read),
        (MAIN, 0x203, read),
        (SUB, 0x202, read | write),
        (SUB, 0x203, write),
    ] {
        assert_eq!(flags(&machine, producer, WORD, offset), expected);
    }
    let cell = writers(&machine, 0x201)[0].unwrap();
    assert_eq!(cell.write.source, M68K);
    assert_eq!(
        (cell.view, cell.bank, cell.logical),
        (MdWordView::Cell, Some(0), 0x22_0005)
    );
    let [Some(high), Some(low)] = writers(&machine, 0x202) else {
        panic!("missing pixels")
    };
    for (pixel, mask, pc) in [(high, 0xf0, 0x128), (low, 0x0f, 0x130)] {
        assert_eq!(
            (pixel.view, pixel.bank, pixel.mask),
            (MdWordView::Dot, Some(1), mask)
        );
        assert_eq!(pixel.priority, 2);
        assert_eq!(pixel.write.origin, WriterOrigin::Instruction { pc });
        assert_eq!(pixel.write.value, 0xcb);
    }
    assert_eq!(
        writers(&machine, 0x203)[1].unwrap().view,
        MdWordView::Packed
    );
    let cut = machine.physical_evidence().unwrap().freeze().unwrap();
    let mut rejected = Vec::new();
    let mut samples = Vec::new();
    for (row, origin) in cut.view.records().iter().zip(cut.origins) {
        if matches!(row.backing, EvidenceBacking::Physical(span) if span.store == WORD) {
            assert_eq!(origin.mapping_revision, None);
        }
        if row.logical != 0x8_0200 {
            continue;
        }
        if row.backing == EvidenceBacking::IgnoredWrite {
            rejected.push(row.part.byte);
        } else {
            assert!(
                matches!(row.backing, EvidenceBacking::Physical(s) if s.store == WORD && s.start == 0x202)
            );
            if matches!(
                row.kind,
                EvidenceKind::Cycle {
                    kind: CycleKind::Read,
                    ..
                }
            ) {
                assert!(origin.generation.is_some());
                samples.push(row.data);
            }
        }
    }
    assert_eq!(rejected, [0, 1]);
    assert_eq!(samples, [12, 11]);
}

fn assert_prefix(direct: &NativeSession<MdCd>, split: &NativeSession<MdCd>, stop: &StopReason) {
    let rows = view(direct).records();
    let end = rows.partition_point(|row| {
        split
            .system
            .compare_cd_cuts(row.part.event.at, stop.cut)
            .unwrap()
            .is_lt()
    });
    assert_eq!(view(split).records(), &rows[..end]);
    for hit in &stop.stops {
        if matches!(hit.detail, StopDetail::Instruction { .. }) {
            let mut expected = hit.at;
            if !hit.pending {
                expected = split.system.debug_md_time(hit.at);
                if split
                    .system
                    .compare_cd_cuts(hit.at, expected)
                    .unwrap()
                    .is_eq()
                {
                    expected.edge += 1;
                }
            }
            assert_eq!(stop.cut, expected);
        }
    }
}

#[test]
fn discovery_and_step_across_ret_publish_only_the_exclusive_prefix() {
    let (mut direct, _) = swap();
    let (mut split, switch) = swap();
    start(&mut direct);
    start(&mut split);
    assert!(run(&mut direct).is_none());
    let id = split.set_rule(breakpoint(SUB_68K, switch)).unwrap();
    let stop = run(&mut split).expect("RET instruction");
    assert_prefix(&direct, &split, &stop);
    assert_eq!(flags(&split, MAIN, WORD, 0x202), CdlFlags::NONE);
    split.clear_rule(id).unwrap();
    split
        .step(StepUnit::Instruction { master: SUB_68K })
        .unwrap();
    let after_ret = run(&mut split).expect("step across RET");
    assert_prefix(&direct, &split, &after_ret);
    assert!(run(&mut split).is_none());
    assert_eq!(view(&direct).records(), view(&split).records());
    for offset in 0x200..0x204 {
        assert_eq!(writers(&direct, offset), writers(&split, offset));
    }
    assert_eq!(direct.cdl_summary().unwrap(), split.cdl_summary().unwrap());
    assert_eq!(digests(&mut direct), digests(&mut split));
}

#[test]
fn stamp_and_cdc_keep_distinct_writers_in_physical_order() {
    let mut sub = vec![
        0x33fc, 0xabcd, 0x0008, 0x1000, 0x33fc, 0x0800, 0x00ff,
        0x805a, // zero map -> transparent source
        0x33fc, 0x0400, 0x00ff, 0x805e, 0x33fc, 1, 0x00ff, 0x8062, 0x33fc, 1, 0x00ff, 0x8064,
        0x33fc, 0x0c00, 0x00ff, 0x8066, // one pixel, normal priority
        0x33fc, 0x0701, 0x00ff, 0x8004, // CDC to Word RAM
        0x33fc, 0x0220, 0x00ff, 0x800a, // destination $1100
    ];
    for byte in [0x42, 1, 0, 0, 0, 1] {
        sub.extend([0x33fc, byte, 0x00ff, 0x8006]);
    }
    sub.extend([0x4e72, 0x2700]);
    let mut machine = with_programs(&sub, &[0x13fc, 2, 0x00a1, 0x2003, 0x4e72, 0x2700]);
    start(&mut machine);
    assert!(run(&mut machine).is_none());
    let [Some(high), Some(low)] = writers(&machine, 0x1000) else {
        panic!("missing stamp")
    };
    assert_eq!(
        (high.view, high.mask, high.write.value),
        (MdWordView::Stamp, 0xf0, 0x0b)
    );
    assert_eq!(low.write.source, SUB_68K);
    assert_eq!(flags(&machine, STAMP, WORD, 0x1000), CdlFlags::DATA_WRITE);
    assert_eq!(flags(&machine, STAMP, WORD, 0x1001), CdlFlags::NONE);
    for offset in [0x1100, 0x1101] {
        assert_eq!(flags(&machine, CDC, WORD, offset), CdlFlags::DATA_WRITE);
        let writer = writers(&machine, offset)[0].unwrap();
        assert_eq!(writer.view, MdWordView::Dma);
        assert_eq!(writer.write.source, SourceId(9));
        assert!(matches!(writer.write.origin, WriterOrigin::Dma { .. }));
    }
}

#[test]
fn cell_and_packed_fetches_follow_their_interleaved_words() {
    let mut machine = with_programs(
        &[
            0x13fc, 4, 0x00ff, 0x8003, // split, Main=0
            0x23fc, 0x7042, 0x4e75, 0x000c, 0x0100, 0x11fc, 1, 0x800f, // signal Main
            0x4eb9, 0x000c, 0x0100, 0x4e72, 0x2700,
        ],
        &[
            0x4a39, 0x00a1, 0x200f, 0x67f8, 0x23fc, 0x7043, 0x4e75, 0x0020,
            0x0100, // packed bank 0
            0x4eb9, 0x0022, 4, // cell offsets 4 and 6
            0x4e72, 0x2700,
        ],
    );
    let config = TraceConfig::for_cpus(machine.trace_cpus());
    machine.set_trace_logging(Some(config)).unwrap();
    start(&mut machine);
    assert!(run(&mut machine).is_none());
    let trace = machine.trace_log().unwrap();
    for (pc, view, offset) in [
        (0x22_0004, MdWordView::Cell, 0x200),
        (0x0c_0100, MdWordView::Packed, 0x202),
    ] {
        let entry = trace.entries.iter().find(|row| row.pc == pc).unwrap();
        let byte = machine.md_trace_byte(entry.seq).unwrap();
        assert_eq!(
            (byte.store, byte.offset, byte.word_view),
            (WORD, offset, Some(view))
        );
    }
    let cut = machine.physical_evidence().unwrap().freeze().unwrap();
    let mut opcodes = Vec::new();
    for (row, origin) in cut.view.records().iter().zip(cut.origins) {
        if row.part.byte == 0
            && matches!(row.kind, EvidenceKind::Instruction { .. })
            && matches!(row.backing, EvidenceBacking::Physical(span) if span.store == WORD)
        {
            assert!(origin.generation.is_some());
            assert_eq!(origin.mapping_revision, None);
            opcodes.push(row.logical);
        }
    }
    opcodes.sort_unstable();
    assert_eq!(opcodes, [0x0c_0100, 0x0c_0102, 0x22_0004, 0x22_0006]);
    for (cpu, other, offset) in [(MAIN, SUB, 0x200), (SUB, MAIN, 0x202)] {
        for word in [offset, offset + 4] {
            assert_eq!(
                flags(&machine, cpu, WORD, word),
                CdlFlags::CODE | CdlFlags::DATA_WRITE
            );
            assert_eq!(flags(&machine, other, WORD, word), CdlFlags::NONE);
        }
    }
}

#[test]
fn dot_word_writes_install_one_packed_byte_per_beat() {
    let mut machine = with_programs(
        &[
            0x13fc, 4, 0x00ff, 0x8003, // split, Sub bank 1
            0x33fc, 0x0a0b, 0x0008, 0, // dots A and B
            0x33fc, 0x0c0d, 0x0008, 0, // replace both dots
            0x4e72, 0x2700,
        ],
        &[0x4e72, 0x2700],
    );
    start(&mut machine);
    assert!(run(&mut machine).is_none());
    let history = machine.md_overlays().unwrap();
    let images: Vec<_> = history
        .images
        .iter()
        .filter(|i| i.span.store == WORD)
        .collect();
    assert_eq!(images.len(), 2);
    assert!(images[0].active.is_empty());
    assert_eq!(images[1].active, [images[1].span]);
    assert_ne!(
        images[0].generation.occurrence,
        images[1].generation.occurrence
    );
    let cut = machine.physical_evidence().unwrap().freeze().unwrap();
    for (image, byte) in images.into_iter().zip([0xab, 0xcd]) {
        assert_eq!((image.span.start, image.span.end), (2, 3));
        assert_eq!(image.bytes, [byte]);
        let lanes: Vec<_> = cut
            .view
            .records()
            .iter()
            .zip(cut.origins)
            .filter(|(row, _)| row.part.event == image.event)
            .map(|(_, origin)| origin.generation)
            .collect();
        assert_eq!(lanes, [Some(image.generation.occurrence.ordinal); 2]);
    }
}

#[test]
fn dot_fetch_and_extension_each_consume_two_halves_of_one_byte() {
    let mut machine = with_programs(
        &[
            0x13fc, 4, 0x00ff, 0x8003, 0x33fc, 1, 0x000c, 0, // packed $0001 -> ORI.B #1,D0
            0x4ef9, 0x0008, 0,
        ],
        &[0x4e72, 0x2700],
    );
    start(&mut machine);
    machine.set_rule(breakpoint(SUB_68K, 0x8_0004)).unwrap();
    let stop = run(&mut machine).expect("after ORI");
    assert_eq!(stop.stops[0].source, SUB_68K);
    let cut = machine.physical_evidence().unwrap().freeze().unwrap();
    let mut bytes = Vec::new();
    for (row, origin) in cut.view.records().iter().zip(cut.origins) {
        if row.logical != 0x8_0000 {
            continue;
        }
        let EvidenceKind::Instruction { fetch: Some(fetch) } = row.kind else {
            continue;
        };
        let EvidenceBacking::Physical(span) = row.backing else {
            panic!("missing dot fetch")
        };
        assert_eq!(span.store, WORD);
        assert!(origin.generation.is_some());
        assert_eq!(origin.mapping_revision, None);
        assert_eq!(fetch.byte, row.part.byte & 1);
        bytes.push((span.start, row.data));
    }
    assert_eq!(bytes, [(2, 0), (2, 0), (3, 0), (3, 1)]);
}

#[test]
fn non_owner_cannot_replace_the_writer_even_without_cdl() {
    let mut machine = with_programs(
        &[0x4e72, 0x2700],
        &[
            0x13fc, 0x57, 0x0020, 1, 0x13fc, 2, 0x00a1, 0x2003, 0x13fc, 0x92, 0x0020, 1, 0x4e72,
            0x2700,
        ],
    );
    machine.set_rule(breakpoint(SUB_68K, 0x4000)).unwrap();
    assert!(run(&mut machine).is_none());
    assert_eq!(writers(&machine, 0), [None; 2]);
    assert_eq!(writers(&machine, 1)[0].unwrap().write.value, 0x57);
    assert_eq!(machine.system.debug_word_byte(1), Some(0x57));
    assert_eq!(
        machine.md_word_writers(WORD_RAM_SPACE, 0x4_0000),
        Err(DebugError::InvalidTarget)
    );
}

/// The live window of each CPU is one of the views the map lists for it.
#[test]
fn segment_views_agree_with_the_live_word_ram_decode() {
    let (mut machine, _) = swap();
    let check = |machine: &NativeSession<MdCd>, views: [(SourceId, u32, &str); 4]| {
        for (cpu, base, view) in views {
            let map = machine.md_segments(cpu).unwrap();
            let live: Vec<_> = map
                .segments
                .iter()
                .filter(|s| !s.overlay && s.store == WORD)
                .collect();
            let name = format!("WORD_RAM_{base:06X}_{view}");
            let overlay = map.segments.iter().find(|s| s.name == name).unwrap();
            assert!(overlay.overlay);
            for address in base..base + overlay.len {
                let live = live.iter().find_map(|s| s.physical(address));
                assert_eq!(live, overlay.physical(address), "{name} {address:x}");
            }
        }
    };
    start(&mut machine);
    assert!(run(&mut machine).is_none());
    // RET=1: Main has bank 1 and Sub has bank 0.
    check(
        &machine,
        [
            (M68K, 0x20_0000, "1M1"),
            (M68K, 0x22_0000, "CELL1"),
            (SUB_68K, 0x8_0000, "DOT0"),
            (SUB_68K, 0xc_0000, "1M0"),
        ],
    );
}
