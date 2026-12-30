// SPDX-License-Identifier: MPL-2.0
use super::*;
use alloc::sync::{Arc, Weak};
use core::num::NonZeroU8;
use top_host_api::{
    AddressSpace, Time,
    evidence::{
        CycleKind, CycleRole, CycleStatus, EvidenceImage, EvidenceKey, EvidenceOrigin,
        EvidencePart, EvidencePlane, EvidenceRecord, EvidenceView, PhysicalSpan,
        ProducerDescriptor, Size, StoreDescriptor,
    },
};

const MAIN: ProducerId = ProducerId(1);
const ROM: StoreId = StoreId(2);
const BASE: u32 = 0x08_0000;
const PRODUCERS: [ProducerDescriptor; 1] = [ProducerDescriptor {
    id: MAIN,
    name: "Main",
    kind: ProducerKind::Cpu { isa: "m68000" },
    source: None,
    space: AddressSpace(0),
    unit: NonZeroU8::MIN,
}];
const PLANES: [EvidencePlane; 1] = [EvidencePlane {
    producer: MAIN,
    store: ROM,
}];

const KOS: &[u16] = &[
    0x43f9, 0x00ff, 0x0200, // LEA $ff0200,A1
    0x3018, 0xe058, // MOVE.W (A0)+,D0 / ROR.W #8,D0
    0xe248, 0x6504, 0x51c9, 0xfffa, // LSR.W #1,D0 / BCS.S / DBF D1,shift
    0x1818, 0x4a04, 0x670e, // MOVE.B (A0)+,D4 / TST.B D4 / BEQ.S done
    0x0c04, 1, 0x67ec, // CMPI.B #1,D4 / BEQ.S shift
    0x12f1, 0x2000, 0x51cb, 0xfffa, // MOVE.B (A1,D2.W),(A1)+ / DBF D3,copy
    0x4e75,
];

const NEM: &[u16] = &[
    0x1598, 0x1000, 0x51c9, 0xfffa, // MOVE.B (A0)+,(A2,D1.W) / DBF D1,build
    0x3018, 0xe248, // MOVE.W (A0)+,D0 / LSR.W #1,D0
    0x1432, 0x0000, // MOVE.B (A2,D0.W),D2
    0x0202, 15,     // ANDI.B #15,D2
    0xe98b, // LSL.L #4,D3
    0x8682, 0x51cd, 0xfffa, // OR.L D2,D3 / DBF D5,pack
    0xb784, 0x23c4, 0x00c0, 0, // EOR.L D3,D4 / MOVE.L D4,$c00000
    0x4e75,
];

// Place the logical code far from its physical offset. Emit a consumption
// record for each byte, including extensions, as in the MD journal.
fn with_cut<T>(
    words: &[u16],
    edit: impl FnOnce(&mut [EvidenceRecord]),
    read: impl FnOnce(&mut MdEdgeCut<'_>) -> T,
) -> T {
    let bytes: Vec<_> = words.iter().flat_map(|w| w.to_be_bytes()).collect();
    let mut records = Vec::new();
    let mut offset = 0;
    while offset < bytes.len() {
        let len = usize::from(crate::listing::m68k_bytes(words[offset / 2]));
        for pos in 0..len {
            let start = (offset + pos) as u64;
            let part = |at, byte| EvidencePart {
                event: EvidenceKey {
                    producer: MAIN,
                    at: Time::md(at),
                    ordinal: 0,
                },
                byte,
            };
            records.push(EvidenceRecord {
                part: part(2 * start + 1, u32::try_from(pos).unwrap()),
                logical: u64::from(BASE) + offset as u64,
                kind: EvidenceKind::Instruction {
                    fetch: Some(part(2 * start, 0)),
                },
                backing: EvidenceBacking::Physical(PhysicalSpan {
                    store: ROM,
                    start,
                    end: start + 1,
                }),
                size: Size::Byte,
                data: u32::from(bytes[offset + pos]),
            });
        }
        offset += len;
    }
    edit(&mut records);
    let stores = [StoreDescriptor {
        id: ROM,
        name: "Program",
        byte_len: bytes.len() as u64,
    }];
    let view = EvidenceView::new(&PRODUCERS, &stores, &PLANES, &records, 0).unwrap();
    let mut cut = MdEdgeCut {
        expansion_revision: None,
        view,
        cut: Time::md(2 * bytes.len() as u64),
        origins: vec![
            EvidenceOrigin {
                generation: Some(7),
                mapping_revision: Some(u64::from(BASE))
            };
            bytes.len()
        ],
        images: vec![EvidenceImage {
            store: ROM,
            generation: 7,
            writable: false,
            bytes: Arc::from(bytes),
            labels: Arc::from([]),
        }],
        edges: Vec::new(),
        evicted: 0,
        lost: 0,
        unavailable: 0,
        access: Weak::new(),
    };
    read(&mut cut)
}

fn capture(words: &[u16], edit: impl FnOnce(&mut [EvidenceRecord])) -> MdCompressionReport {
    with_cut(words, edit, |cut| detect(cut, MAIN, None))
}

fn inspect(words: &[u16]) -> MdCompressionReport {
    capture(words, |_| {})
}

#[test]
fn edge_loss_is_independent_of_byte_loss_and_analysis_limits() {
    let report = with_cut(
        KOS,
        |_| {},
        |cut| {
            cut.evicted = 3;
            cut.lost = 5;
            cut.unavailable = 7;
            detect(cut, MAIN, None)
        },
    );
    assert_eq!(report.edge_evictions, 3);
    assert_eq!(report.edge_losses, 5);
    assert_eq!(report.unavailable_edges, 7);
    assert_eq!(report.dropped, 0);
    assert!(!report.truncated);
    assert_eq!(report.candidates, inspect(KOS).candidates);
}

fn port_hint(changes: &[u16]) -> Option<&'static str> {
    let mut words = vec![0x43f9, 0x00c0, 0]; // LEA $C00000,A1
    words.extend_from_slice(changes);
    words.push(0x2284); // MOVE.L D4,(A1)
    with_cut(
        &words,
        |_| {},
        |cut| {
            let run = instructions(cut, MAIN);
            let (store, prefix) = run.split_last()?;
            output_target(prefix, store.dest()?)
        },
    )
}

#[test]
fn address_changes_invalidate_the_port_hint() {
    for opcode in [
        0x5889, // ADDQ.L #4,A1
        0x5949, // SUBQ.W #4,A1
        0xc34a, // EXG A1,A2
        0xc549, // EXG A2,A1
        0xc189, // EXG D0,A1
        0x3019, // MOVE.W (A1)+,D0
        0x3021, // MOVE.W -(A1),D0
        0x2240, // MOVEA.L D0,A1
        0xd3c0, // ADDA.L D0,A1
        0x4e59, // UNLK A1
        0x4e69, // MOVE USP,A1
    ] {
        assert_eq!(port_hint(&[opcode]), Some("indirect"), "{opcode:04x}");
    }
    assert_eq!(port_hint(&[0x4cd0, 0x0200]), Some("indirect")); // MOVEM.L (A0),A1
    assert_eq!(port_hint(&[0x588a, 0x4841]), Some("vdp_data")); // ADDQ.L #4,A2 / SWAP D1
    assert_eq!(port_hint(&[0x5889, 0x43f9, 0xff, 0]), Some("work_ram"));
}

#[test]
fn changed_nemesis_cursor_keeps_the_candidate_at_low_confidence() {
    let mut words = vec![0x43f9, 0x00c0, 0, 0x5889]; // LEA $C00000,A1 / ADDQ.L #4,A1
    words.extend_from_slice(&NEM[..15]);
    words.push(0x2284); // MOVE.L D4,(A1)
    let report = inspect(&words);
    let row = &report.candidates[0];
    assert_eq!(row.family, "nemesis");
    assert_eq!(row.output_target, "indirect");
    assert_eq!(row.confidence, "low");
}

#[test]
fn descriptor_history_and_marker_evidence() {
    let report = inspect(KOS);
    assert_eq!(report, inspect(KOS));
    assert_eq!(report.candidates.len(), 1);
    let row = &report.candidates[0];
    assert_eq!(
        (row.entry_pc, row.store, row.offset, row.generation),
        (BASE, ROM, 0, 7)
    );
    assert_eq!((row.family, row.confidence), ("kosinski", "medium"));
    assert_eq!(row.output_target, "work_ram");
    assert_eq!(row.output_pc, BASE + 30);
    assert!(row.staging.is_none());
    assert!(row.signals.contains(&Signal {
        name: "little_endian_swap",
        pc: BASE + 8
    }));
    assert!(row.signals.iter().any(|s| s.name == "one_resume_test"));
    let mut partial = KOS.to_vec();
    partial[13] = 2;
    let weaker = inspect(&partial);
    assert_eq!(weaker.candidates[0].confidence, "low");
    assert!(weaker.candidates[0].caveats.len() > row.caveats.len());
}

#[test]
fn materialized_history_cursor_must_derive_from_output() {
    let mut code = KOS[..15].to_vec();
    code.extend([
        0x45f1, 0x2000, // LEA (A1,D2.W),A2
        0x12da, 0x51cb, 0xfffc, // MOVE.B (A2)+,(A1)+ / DBF D3,copy
        0x4e75,
    ]);
    code[11] = 0x6710; // exit to the relocated RTS
    let report = inspect(&code);
    assert_eq!(report.candidates[0].output_pc, BASE + 34);
    code[15] = 0x45f0; // unrelated A0
    assert!(inspect(&code).candidates.is_empty());
}

#[test]
fn limits_are_explicit_and_runs_keep_physical_order() {
    let report = inspect(&KOS.repeat(MAX_CANDIDATES + 1));
    assert!(report.truncated);
    assert_eq!(report.candidates.len(), MAX_CANDIDATES);
    assert_eq!(report.candidates[1].offset, 40);
    let mut long = vec![0x4e71; MAX_RUN];
    long.extend_from_slice(NEM);
    let report = inspect(&long);
    assert!(report.truncated);
    assert!(report.candidates.is_empty());
}

#[test]
fn indexed_table_nibble_runs_and_xor_output() {
    let result = inspect(NEM);
    assert_eq!(result.candidates.len(), 1);
    let row = &result.candidates[0];
    assert_eq!((row.family, row.output_target), ("nemesis", "vdp_data"));
    assert_eq!(row.output_pc, BASE + 30);
    assert!(row.signals.iter().any(|s| s.name == "xor_row"));
    let mut staged = NEM[..14].to_vec();
    staged.extend([0x23c3, 0x00ff, 0x0100, 0x4e75]); // no XOR, MOVE.L D3,$ff0100
    let result = inspect(&staged);
    assert_eq!(result.candidates[0].output_target, "work_ram");
    assert!(
        !result.candidates[0]
            .signals
            .iter()
            .any(|s| s.name == "xor_row")
    );
}

#[test]
fn ordinary_loops_and_near_misses_are_not_candidates() {
    for words in [
        &[0x12d8, 0x51c8, 0xfffc, 0x4e75][..],             // memcpy
        &[0x33d8, 0x00c0, 4, 0x51c8, 0xfff8, 0x4e75],      // VDP commands
        &[0xe248, 0xe98b, 0x8682, 0x51c8, 0xfff8, 0x4e75], // shifts and OR
    ] {
        assert!(inspect(words).candidates.is_empty());
    }
    for (words, index, replacement) in [
        (KOS, 4, 0x4e71),  // no byte swap
        (KOS, 6, 0x4e71),  // no carry decision
        (KOS, 15, 0x12f2), // indexed source unrelated to output
        (KOS, 18, 2),      // forward DBF
        (KOS, 9, 0x4e75),  // return splits the two loops
        (NEM, 4, 0x4e71),  // no bitstream input
        (NEM, 6, 0x1433),  // different lookup table
        (NEM, 9, 31),      // not a nibble
        (NEM, 17, 4),      // VDP control port
    ] {
        let mut changed = words.to_vec();
        changed[index] = replacement;
        assert!(inspect(&changed).candidates.is_empty(), "word {index}");
    }
}

#[test]
fn data_prefetch_and_missing_or_stale_extensions_never_supply_code() {
    for (kind, role) in [
        (CycleKind::Fetch, CycleRole::Opcode),
        (CycleKind::Read, CycleRole::Data),
    ] {
        let result = capture(NEM, |records| {
            for row in records {
                row.kind = EvidenceKind::Cycle {
                    kind,
                    role,
                    status: CycleStatus::Ok,
                };
            }
        });
        assert_eq!(result.instructions, 0);
        assert!(result.candidates.is_empty());
    }
    assert!(
        capture(KOS, |r| r[33].backing = EvidenceBacking::Unknown)
            .candidates
            .is_empty()
    );
    assert!(capture(NEM, |r| r[35].data ^= 1).candidates.is_empty());
}
