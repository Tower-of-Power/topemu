// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::debug::cpu_profile::CpuProfile;
use core::num::NonZeroU8;
use top_host_api::{AddressSpace, evidence::ProducerKind};

const A: ProducerId = ProducerId(3);
const B: ProducerId = ProducerId(7);
const LEFT: StoreId = StoreId(1);
const RIGHT: StoreId = StoreId(2);
const CPU: ProducerDescriptor = ProducerDescriptor {
    id: A,
    name: "main",
    kind: ProducerKind::Cpu { isa: "test" },
    source: None,
    space: AddressSpace(0),
    unit: NonZeroU8::MIN,
};
const CPUS: [ProducerDescriptor; 2] = [
    CPU,
    ProducerDescriptor {
        id: B,
        name: "sub",
        ..CPU
    },
];
const STORES: [StoreDescriptor; 2] = [
    StoreDescriptor {
        id: LEFT,
        name: "left",
        byte_len: 256,
    },
    StoreDescriptor {
        id: RIGHT,
        name: "right",
        byte_len: 256,
    },
];
const PLANES: [EvidencePlane; 4] = [
    EvidencePlane {
        producer: A,
        store: LEFT,
    },
    EvidencePlane {
        producer: A,
        store: RIGHT,
    },
    EvidencePlane {
        producer: B,
        store: LEFT,
    },
    EvidencePlane {
        producer: B,
        store: RIGHT,
    },
];

fn stage(capacity: usize) -> Stage<'static> {
    Stage::new(&CPUS, &STORES, &PLANES, capacity).unwrap()
}

fn byte(store: StoreId, start: u64, data: u8) -> Fragment {
    Fragment {
        byte: 0,
        size: Size::Byte,
        data: u32::from(data),
        status: CycleStatus::Ok,
        backing: EvidenceBacking::Physical(PhysicalSpan {
            store,
            start,
            end: start + 1,
        }),
    }
}

fn word(store: StoreId, start: u64, data: u16) -> Fragment {
    Fragment {
        size: Size::Word,
        data: u32::from(data.swap_bytes()),
        backing: EvidenceBacking::Physical(PhysicalSpan {
            store,
            start,
            end: start + 2,
        }),
        ..byte(store, start, 0)
    }
}

fn start(source: &mut Source<'_>, at: u64, pc: u32) {
    source.probe(DomainId::Md, &ProbeEvent::Insn { master: 0, at, pc });
}

fn end(source: &mut Source<'_>, at: u64) {
    source.probe(DomainId::Md, &ProbeEvent::InsnEnd { master: 0, at });
}

fn fetch(source: &mut Source<'_>, at: u64, seq: u32, address: u64, parts: &[Fragment]) {
    source.cycle(
        Time::md(at),
        Sample {
            seq,
            logical: address,
            kind: CycleKind::Fetch,
            role: CycleRole::Opcode,
            fragments: parts,
        },
    );
}

fn program_byte(
    source: &mut Source<'_>,
    at: u64,
    seq: u32,
    address: u32,
    kind: CycleKind,
    part: Fragment,
) {
    let time = Time::md(at);
    source.decode(
        time,
        DecodeEvent::Z80Byte {
            seq,
            address,
            value: part.data.to_le_bytes()[0],
        },
    );
    source.cycle(
        time,
        Sample {
            seq,
            logical: u64::from(address),
            kind,
            role: CycleRole::Data,
            fragments: &[part],
        },
    );
}

fn instructions(stage: &Stage<'_>) -> Vec<EvidenceRecord> {
    stage
        .view()
        .unwrap()
        .records()
        .iter()
        .copied()
        .filter(|row| matches!(row.kind, EvidenceKind::Instruction { .. }))
        .collect()
}

#[test]
fn taken_branch_discards_fallthrough_even_when_target_reuses_address_and_value() {
    let mut log = stage(24);
    let mut s = log.source(A).unwrap();
    // BRA.W +2 targets PC+4. The selector changes between two equal reads.
    fetch(&mut s, 1, 0, 0, &[word(LEFT, 0, 0x6000)]);
    fetch(&mut s, 2, 1, 2, &[word(LEFT, 2, 2)]);
    start(&mut s, 2, 0);
    s.decode(
        Time::md(2),
        DecodeEvent::M68kWord {
            address: 0,
            word: 0x6000,
        },
    );
    s.decode(
        Time::md(3),
        DecodeEvent::M68kWord {
            address: 2,
            word: 2,
        },
    );
    fetch(&mut s, 4, 2, 4, &[word(LEFT, 4, 0x4e71)]);
    s.decode(
        Time::md(4),
        DecodeEvent::M68kWord {
            address: 4,
            word: 0x4e71,
        },
    );
    fetch(&mut s, 5, 3, 4, &[word(RIGHT, 0, 0x4e71)]);
    fetch(&mut s, 6, 4, 6, &[word(RIGHT, 2, 0x7000)]);
    end(&mut s, 6);
    start(&mut s, 6, 4);
    s.decode(
        Time::md(6),
        DecodeEvent::M68kWord {
            address: 4,
            word: 0x4e71,
        },
    );
    let rows = instructions(&log);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[1].part.byte, 2);
    assert_eq!(rows[2].backing, word(RIGHT, 0, 0).backing);
    let EvidenceKind::Instruction {
        fetch: Some(origin),
    } = rows[2].kind
    else {
        panic!()
    };
    assert_eq!(origin.event.at, Time::md(5));
    let view = log.view().unwrap();
    assert_eq!(view.records().len(), 8);
    let mut cdl = SparseCdl::new(&CPUS, &STORES, &PLANES, &[]).unwrap();
    cdl.retain(view.records()).unwrap();
    let mut flags = [CdlFlags::NONE; 2];
    cdl.read(LEFT, Some(A), 4, &mut flags).unwrap();
    assert_eq!(flags, [CdlFlags::NONE; 2]);
    cdl.read(RIGHT, Some(A), 0, &mut flags).unwrap();
    assert_eq!(flags, [CdlFlags::CODE, CdlFlags::OPERAND]);
}

#[test]
fn split_fetch_preserves_both_origins_across_remap_and_interleaved_sources() {
    let mut log = stage(24);
    let parts = [
        byte(LEFT, 255, 0x52),
        Fragment {
            byte: 1,
            ..byte(RIGHT, 0, 0x73)
        },
    ];
    fetch(&mut log.source(A).unwrap(), 40, 0, 255, &parts);
    fetch(
        &mut log.source(B).unwrap(),
        40,
        0,
        255,
        &[word(LEFT, 1, 0x5273)],
    );
    for id in [B, A] {
        let mut s = log.source(id).unwrap();
        fetch(&mut s, 40, 1, 257, &[word(RIGHT, 2, 0)]);
        start(&mut s, 41, 255);
        s.decode(
            Time::md(41),
            DecodeEvent::M68kWord {
                address: 255,
                word: 0x5273,
            },
        );
    }
    let rows = instructions(&log);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].part.event.producer, B);
    assert_eq!(rows[0].backing, word(LEFT, 1, 0).backing);
    for (row, part) in rows[1..].iter().zip(parts) {
        assert_eq!(row.part.event.producer, A);
        assert_eq!(row.part.byte, part.byte);
        assert_eq!(row.backing, part.backing);
        assert_eq!(row.data, part.data);
        assert_eq!(
            row.kind,
            EvidenceKind::Instruction {
                fetch: Some(EvidencePart {
                    event: EvidenceKey {
                        producer: A,
                        at: Time::md(40),
                        ordinal: 0
                    },
                    byte: part.byte,
                })
            }
        );
    }
}

#[test]
fn operand_and_subsequent_same_address_read_are_distinct_effects() {
    let mut log = stage(16);
    let mut s = log.source(A).unwrap();
    start(&mut s, 1, 0);
    program_byte(&mut s, 2, 0, 0, CycleKind::Fetch, byte(LEFT, 0, 0x3a));
    program_byte(&mut s, 3, 1, 1, CycleKind::Read, byte(LEFT, 1, 1));
    program_byte(&mut s, 4, 2, 2, CycleKind::Read, byte(LEFT, 2, 0));
    s.cycle(
        Time::md(5),
        Sample {
            seq: 3,
            logical: 1,
            kind: CycleKind::Read,
            role: CycleRole::Data,
            fragments: &[byte(RIGHT, 1, 9)],
        },
    );
    let view = log.view().unwrap();
    let rows = view.records();
    assert_eq!(rows.len(), 7);
    assert!(matches!(
        rows[2].kind,
        EvidenceKind::Cycle {
            role: CycleRole::Operand,
            ..
        }
    ));
    assert!(matches!(
        rows[6].kind,
        EvidenceKind::Cycle {
            role: CycleRole::Data,
            ..
        }
    ));
    assert_eq!(rows[2].logical, rows[6].logical);
    assert_eq!(instructions(&log).len(), 3);
    let mut cdl = SparseCdl::new(&CPUS, &STORES, &PLANES, &[]).unwrap();
    cdl.retain(rows).unwrap();
    let mut flags = [CdlFlags::NONE];
    cdl.read(LEFT, Some(A), 1, &mut flags).unwrap();
    assert_eq!(flags, [CdlFlags::OPERAND]);
    cdl.read(RIGHT, Some(A), 1, &mut flags).unwrap();
    assert_eq!(flags, [CdlFlags::DATA_READ]);
}

#[test]
fn repeated_prefixes_cross_windows_and_survive_a_split_call() {
    let mut log = stage(20);
    let mut s = log.source(A).unwrap();
    start(&mut s, 0, 254);
    program_byte(&mut s, 1, 0, 254, CycleKind::Fetch, byte(LEFT, 254, 0xdd));
    program_byte(&mut s, 2, 1, 255, CycleKind::Fetch, byte(LEFT, 255, 0xfd));
    s.finish(Time::md(3));
    let mut s = log.source(A).unwrap();
    program_byte(&mut s, 3, 2, 256, CycleKind::Fetch, byte(RIGHT, 0, 0xcb));
    program_byte(&mut s, 4, 3, 257, CycleKind::Read, byte(RIGHT, 1, 1));
    program_byte(&mut s, 5, 4, 258, CycleKind::Read, byte(RIGHT, 2, 0x46));
    end(&mut s, 6);
    s.finish(Time::md(7));
    let rows = instructions(&log);
    assert_eq!(
        rows.iter().map(|r| r.data).collect::<Vec<_>>(),
        [0xdd, 0xfd, 0xcb, 1, 0x46]
    );
    assert_eq!(rows[1].backing, byte(LEFT, 255, 0).backing);
    assert_eq!(rows[2].backing, byte(RIGHT, 0, 0).backing);
    assert_eq!(rows[4].part.byte, 4);
    assert!(matches!(
        log.boundaries()[1],
        Boundary::End { bytes: Some(5), .. }
    ));
}

#[test]
fn overwrite_cannot_rewrite_open_instruction_or_prefetched_extension() {
    let mut log = stage(16);
    let mut s = log.source(A).unwrap();
    fetch(&mut s, 1, 0, 0, &[word(LEFT, 0, 0x303c)]);
    fetch(&mut s, 2, 1, 2, &[word(LEFT, 2, 0x1234)]);
    start(&mut s, 3, 0);
    s.decode(
        Time::md(3),
        DecodeEvent::M68kWord {
            address: 0,
            word: 0x303c,
        },
    );
    s.cycle(
        Time::md(4),
        Sample {
            seq: 2,
            logical: 2,
            kind: CycleKind::Write,
            role: CycleRole::Data,
            fragments: &[word(LEFT, 2, 0xffff)],
        },
    );
    for edge in [5, 6] {
        s.decode(
            Time::md(edge),
            DecodeEvent::M68kWord {
                address: 2,
                word: 0x1234,
            },
        );
    }
    let rows = instructions(&log);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].data, 0x3412);
    assert_eq!(rows[1].backing, word(LEFT, 2, 0).backing);
}

#[test]
fn withdrawn_completion_replays_once_and_equality_probe_restores_the_cut() {
    let mut log = stage(6);
    let mut s = log.source(A).unwrap();
    start(&mut s, 1, 3);
    s.decode(
        Time::md(2),
        DecodeEvent::Z80Byte {
            seq: 9,
            address: 3,
            value: 0,
        },
    );
    let entry = log.mark();
    let replay = |log: &mut Stage<'_>| {
        let mut s = log.source(A).unwrap();
        s.cycle(
            Time::md(2),
            Sample {
                seq: 9,
                logical: 3,
                kind: CycleKind::Fetch,
                role: CycleRole::Data,
                fragments: &[byte(LEFT, 3, 0)],
            },
        );
        end(&mut s, 3);
        s.finish(Time::md(4));
    };
    replay(&mut log);
    let expected = log.view().unwrap().records().to_vec();
    let boundaries = log.boundaries().to_vec();
    log.rewind(&entry);
    assert_eq!(log.boundaries().len(), 1);
    assert!(log.view().unwrap().records().is_empty());
    replay(&mut log);
    let cut = log.mark();
    let mut s = log.source(A).unwrap();
    start(&mut s, 4, 4);
    program_byte(&mut s, 4, 10, 4, CycleKind::Fetch, byte(RIGHT, 4, 0));
    assert_eq!(log.view().unwrap().dropped, 1);
    log.rewind(&cut);
    assert_eq!(log.view().unwrap().dropped, 0);
    assert_eq!(log.view().unwrap().records(), expected);
    assert_eq!(log.boundaries(), boundaries);
    assert_eq!(expected[1].part.event.ordinal, 1);
    assert!(
        matches!(boundaries[..], [Boundary::Start { key, .. }, Boundary::End { start: Some(origin), bytes: Some(1), .. }] if key == origin)
    );
}

#[test]
fn mid_instruction_attach_keeps_unknown_extent_and_never_invents_a_start() {
    let mut log = stage(12);
    let mut s = log.source(A).unwrap();
    program_byte(&mut s, 7, 5, 12, CycleKind::Read, byte(LEFT, 12, 0));
    end(&mut s, 9);
    s.finish(Time::md(9));
    assert!(log.boundaries().is_empty());
    assert!(instructions(&log).is_empty());
    let mut s = log.source(A).unwrap();
    s.finish(Time::md(10));
    start(&mut s, 10, 14);
    s.decode(
        Time::md(10),
        DecodeEvent::M68kWord {
            address: 14,
            word: 0x4e71,
        },
    );
    assert!(matches!(
        log.boundaries()[0],
        Boundary::End {
            start: None,
            bytes: None,
            ..
        }
    ));
    let rows = instructions(&log);
    assert_eq!(rows[0].kind, EvidenceKind::Instruction { fetch: None });
    assert_eq!(rows[0].backing, EvidenceBacking::Unknown);
}

#[test]
fn profile_only_pairs_start_and_end_without_trace_or_a_byte_log() {
    let mut log = stage(8);
    let mut s = log.source(A).unwrap();
    start(&mut s, 2, 0x42);
    end(&mut s, 7);
    s.finish(Time::md(8));
    let [
        Boundary::Start { key, pc },
        Boundary::End {
            key: end,
            start: Some(origin),
            bytes: None,
        },
    ] = log.boundaries()
    else {
        panic!()
    };
    assert_eq!(key, origin);
    let mut profile = CpuProfile::default();
    profile.retire(Some((*pc, end.at.edge - key.at.edge)), []);
    assert_eq!(profile.view().total.ticks, 5);
    assert_eq!(profile.view().pcs[0].address.pc, 0x42);
    assert!(log.view().unwrap().records().is_empty());
}

#[test]
fn capacity_drops_the_whole_split_cycle_and_ordinals_never_wrap() {
    assert!(Stage::new(&CPUS, &STORES, &PLANES, Stage::MAX_ROWS + 1).is_err());
    let mut log = stage(1);
    let mut s = log.source(A).unwrap();
    let parts = [
        byte(LEFT, 255, 1),
        Fragment {
            byte: 1,
            ..byte(RIGHT, 0, 2)
        },
    ];
    fetch(&mut s, 1, 9, 255, &parts);
    assert!(s.shadow.irc.is_none());
    s.shadow.last.as_mut().unwrap().ordinal = u32::MAX;
    start(&mut s, 1, 255);
    assert!(log.view().unwrap().records().is_empty());
    assert!(log.boundaries().is_empty());
    assert_eq!(log.view().unwrap().dropped, 3);
}

#[test]
fn rewind_restores_fetches_between_effect_and_decode() {
    let mut log = stage(16);
    let mut s = log.source(A).unwrap();
    fetch(&mut s, 1, 0, 0, &[word(LEFT, 0, 0x303c)]);
    s.cycle(
        Time::md(2),
        Sample {
            seq: 1,
            logical: 2,
            kind: CycleKind::Fetch,
            role: CycleRole::Opcode,
            fragments: &[word(LEFT, 2, 0x5678)],
        },
    );
    let entry = log.mark();
    let mut s = log.source(A).unwrap();
    s.probe(
        DomainId::Md,
        &ProbeEvent::Accept {
            master: 0,
            kind: InputKind::Reset,
            at: 3,
        },
    );
    start(&mut s, 4, 0);
    s.decode(
        Time::md(4),
        DecodeEvent::M68kWord {
            address: 0,
            word: 0x303c,
        },
    );
    assert_eq!(instructions(&log)[0].backing, EvidenceBacking::Unknown);
    log.rewind(&entry);
    let mut s = log.source(A).unwrap();
    start(&mut s, 4, 0);
    s.decode(
        Time::md(4),
        DecodeEvent::M68kWord {
            address: 0,
            word: 0x303c,
        },
    );
    s.decode(
        Time::md(4),
        DecodeEvent::M68kWord {
            address: 2,
            word: 0x5678,
        },
    );
    let rows = instructions(&log);
    assert_eq!(rows[0].backing, word(LEFT, 0, 0).backing);
    assert_eq!(rows[1].backing, word(LEFT, 2, 0).backing);
    assert_eq!(rows[1].part.event.ordinal, 2);
}

#[test]
fn a_mismatched_sequence_cannot_consume_a_same_address_read() {
    let mut log = stage(8);
    let mut s = log.source(A).unwrap();
    start(&mut s, 1, 0x10);
    s.decode(
        Time::md(2),
        DecodeEvent::Z80Byte {
            seq: 4,
            address: 0x10,
            value: 7,
        },
    );
    for seq in [5, 4] {
        s.cycle(
            Time::md(2),
            Sample {
                seq,
                logical: 0x10,
                kind: CycleKind::Read,
                role: CycleRole::Data,
                fragments: &[byte(LEFT, 0x10, 7)],
            },
        );
    }
    assert!(instructions(&log).is_empty());
    assert!(log.view().unwrap().records().iter().all(|row| matches!(
        row.kind,
        EvidenceKind::Cycle {
            role: CycleRole::Data,
            ..
        }
    )));
}

#[test]
fn z80_halt_keeps_its_announced_end_private_until_retained() {
    let mut log = stage(8);
    let mut s = log.source(A).unwrap();
    start(&mut s, 4, 0);
    program_byte(&mut s, 8, 0, 0, CycleKind::Fetch, byte(LEFT, 0, 0x76));
    // The sample at 10 announces both events for 12 (period = 2).
    end(&mut s, 12);
    s.probe(
        DomainId::Md,
        &ProbeEvent::Accept {
            master: 0,
            kind: InputKind::Halted,
            at: 12,
        },
    );
    for cut in [11, 12] {
        log.source(A).unwrap().finish(Time::md(cut));
        assert_eq!(log.boundaries().len(), 1);
        assert_eq!(log.source(A).unwrap().shadow.last.unwrap().at, Time::md(8));
    }

    let cut = log.mark();
    log.source(A).unwrap().finish(Time::md(13));
    let expected = log.boundaries().to_vec();
    let [
        Boundary::Start { key: start, .. },
        Boundary::End {
            key,
            start: Some(origin),
            bytes: Some(1),
        },
    ] = expected.as_slice()
    else {
        panic!()
    };
    assert_eq!(start, origin);
    assert_eq!(key.at, Time::md(12));
    assert_eq!(key.ordinal, 0);

    log.rewind(&cut);
    assert_eq!(log.boundaries().len(), 1);
    let mut s = log.source(A).unwrap();
    s.finish(Time::md(13));
    s.finish(Time::md(14));
    assert_eq!(log.boundaries(), expected);
    assert_eq!(log.view().unwrap().dropped, 0);
}
