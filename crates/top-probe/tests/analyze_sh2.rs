// SPDX-License-Identifier: MPL-2.0
//! SH-2 delay slots, literal constants and jump tables (RE-MD-17). Every
//! program is assembled here by hand. Offsets in comments are byte addresses.

use std::{num::NonZeroU8, sync::Arc};

use top_host_api::{
    AddressSpace, SourceId, Time,
    evidence::{
        ContinuitySegment, EdgeKey, EdgeKind, EvidenceImage, EvidencePlane, EvidenceView,
        ObservedEdge, OccurrenceId, PhysicalSpan, ProducerDescriptor, ProducerId, ProducerKind,
        StoreDescriptor, StoreId,
    },
};
use top_probe::analyze::{
    AnalysisInput, AnalysisLimits, AnalysisResult, Evidence, Isa, LogicalAlias, LossReason,
    LossUnit, MappingWindow, ObservedClaim, ObservedClaimKind, ObservedTransition, RegionKind,
    Seed, SeedProvenance, XrefKind, analyze,
};

const ROM: StoreId = StoreId(2);
const SH2: ProducerDescriptor = ProducerDescriptor {
    id: ProducerId(3),
    name: "sh2-master",
    kind: ProducerKind::Cpu { isa: "sh2" },
    source: Some(SourceId(3)),
    space: AddressSpace(2),
    unit: NonZeroU8::MIN,
};

const NOP: u16 = 0x0009;
const RTS: u16 = 0x000b;

#[derive(Default)]
struct Case<'a> {
    starts: &'a [u64],
    /// Observed instruction starts and complete data reads.
    opcodes: &'a [u64],
    reads: &'a [(u64, u64)],
    transfers: &'a [(u64, u64, EdgeKind)],
    /// Second logical base of the same bytes.
    mirror: Option<u64>,
    limits: AnalysisLimits,
}

fn alias(index: u64) -> LogicalAlias {
    LogicalAlias {
        mapping_revision: 1,
        index,
        lane: 0,
    }
}

fn transitions(case: &Case<'_>, view: &EvidenceView<'_>, len: u64) -> Vec<ObservedTransition> {
    let whole = PhysicalSpan {
        store: ROM,
        start: 0,
        end: len,
    };
    let occurrence = OccurrenceId {
        segment: ContinuitySegment(1),
        ordinal: 1,
    };
    let scope = view.location_scope(SH2.id, 0, whole, occurrence).unwrap();
    let transition = |&(from, to, kind): &(u64, u64, EdgeKind)| {
        let edge = ObservedEdge {
            key: EdgeKey {
                origin: scope.at(from).unwrap(),
                destination: scope.at(to).unwrap(),
                kind,
            },
            count: 7,
            saturated: false,
            first: Time::md(1),
            last: Time::md(7),
            read: None,
            delay_slot: None,
        };
        ObservedTransition::from_edge(edge, Some(1))
    };
    case.transfers.iter().map(transition).collect()
}

fn claims(case: &Case<'_>) -> Vec<ObservedClaim> {
    let claim = |start, end, kind| ObservedClaim {
        producer: SH2.id,
        store: ROM,
        generation: 1,
        start,
        end,
        logical: Some(alias(start)),
        kind,
        hits: None,
    };
    let opcodes = case.opcodes.iter().flat_map(|&at| {
        [
            claim(at, at + 1, ObservedClaimKind::Opcode),
            claim(at + 1, at + 2, ObservedClaimKind::Operand),
        ]
    });
    let reads = case
        .reads
        .iter()
        .map(|&(start, end)| claim(start, end, ObservedClaimKind::DataRead));
    opcodes.chain(reads).collect()
}

fn run(words: &[u16], case: &Case<'_>) -> AnalysisResult {
    let bytes: Vec<_> = words.iter().flat_map(|w| w.to_be_bytes()).collect();
    let len = bytes.len() as u64;
    let producers = [SH2];
    let stores = [StoreDescriptor {
        id: ROM,
        name: "fixture",
        byte_len: len,
    }];
    let planes = [EvidencePlane {
        producer: SH2.id,
        store: ROM,
    }];
    let view = EvidenceView::new(&producers, &stores, &planes, &[], 0).unwrap();
    let edges = transitions(case, &view, len);
    let seeds: Vec<_> = case
        .starts
        .iter()
        .map(|&offset| Seed {
            producer: SH2.id,
            store: ROM,
            generation: 1,
            offset,
            logical: Some(alias(offset)),
            provenance: SeedProvenance::User,
        })
        .collect();
    let claims = claims(case);
    let window = |logical_start| MappingWindow {
        producer: SH2.id,
        store: ROM,
        generation: 1,
        mapping_revision: Some(1),
        logical_start,
        logical_end: logical_start + len,
        physical_start: 0,
        unit: NonZeroU8::MIN,
    };
    let windows: Vec<_> = [Some(0), case.mirror]
        .into_iter()
        .flatten()
        .map(window)
        .collect();
    let input = AnalysisInput {
        producers: &producers,
        stores: &stores,
        planes: &planes,
        images: &[EvidenceImage {
            store: ROM,
            generation: 1,
            writable: false,
            bytes: Arc::from(bytes),
            labels: Arc::from(Vec::new()),
        }],
        windows: &windows,
        observed_claims: &claims,
        observed_edges: &edges,
        seeds: &seeds,
        seed_filter: None,
        limits: case.limits,
    };
    let result = analyze(&input);
    assert_eq!(result, analyze(&input), "analysis must be deterministic");
    result
}

fn seeded(words: &[u16]) -> AnalysisResult {
    run(
        words,
        &Case {
            starts: &[0],
            ..Case::default()
        },
    )
}

/// Every reference as `(from, to, kind, evidence)`, by physical offset.
fn edges(result: &AnalysisResult) -> Vec<(u64, u64, XrefKind, Evidence)> {
    let at = |id| result.regions[usize::try_from(id).unwrap()].location.start;
    result
        .xrefs
        .iter()
        .map(|x| (at(x.from.region), at(x.to.region), x.kind, x.evidence))
        .collect()
}

fn has(result: &AnalysisResult, from: u64, to: u64, kind: XrefKind, evidence: Evidence) -> bool {
    edges(result).contains(&(from, to, kind, evidence))
}

fn linked(result: &AnalysisResult, from: u64, to: u64, kind: XrefKind) -> bool {
    has(result, from, to, kind, Evidence::StaticReachable)
}

fn starts(result: &AnalysisResult, kind: RegionKind) -> Vec<u64> {
    let mut all: Vec<_> = result
        .regions
        .iter()
        .filter(|r| r.kind == kind)
        .map(|r| r.location.start)
        .collect();
    all.sort_unstable();
    all.dedup();
    all
}

fn code(result: &AnalysisResult) -> Vec<u64> {
    starts(result, RegionKind::Code)
}

fn loss(result: &AnalysisResult, reason: LossReason, unit: LossUnit) -> u64 {
    result.losses.get(&(reason, unit)).copied().unwrap_or(0)
}

#[test]
fn isa_names_cover_the_descriptor_and_not_the_debugger_labels() {
    assert_eq!(Isa::from_name("sh2"), Some(Isa::Sh2));
    assert_eq!(Isa::from_name("SH7604"), Some(Isa::Sh2));
    assert_eq!(Isa::from_name("sh2-master"), None);
    assert_eq!(Isa::Sh2.as_str(), "sh2");
    assert_eq!(Isa::Sh2.alignment(), 2);
    assert_eq!(Isa::Sh2.bus_mask(), u32::MAX);
}

#[test]
fn unconditional_transfers_own_their_slot_and_never_fall_through() {
    // 0: transfer, 2: slot, 4: unreachable, 6: unreachable, 8: BRA target.
    for (word, target) in [
        (0xa002, Some(8)), // BRA 8
        (RTS, None),
        (0x002b, None), // RTE
    ] {
        let result = seeded(&[word, NOP, NOP, NOP, RTS, NOP]);
        let expected: &[u64] = if target.is_some() {
            &[0, 2, 8, 10]
        } else {
            &[0, 2]
        };
        assert_eq!(code(&result), expected, "{word:04x}");
        assert!(linked(&result, 0, 2, XrefKind::Fallthrough));
        assert!(!edges(&result).iter().any(|e| e.0 == 2), "{word:04x}");
        if let Some(to) = target {
            assert!(linked(&result, 0, to, XrefKind::Branch));
        }
        assert!(result.losses.is_empty(), "{:?}", result.losses);
    }
}

#[test]
fn calls_and_delayed_conditions_resume_after_the_slot() {
    for (word, kind) in [
        (0xb002, XrefKind::Call),   // BSR 8
        (0x8d02, XrefKind::Branch), // BT/S 8
        (0x8f02, XrefKind::Branch), // BF/S 8
    ] {
        let result = seeded(&[word, NOP, RTS, NOP, RTS, NOP]);
        assert_eq!(code(&result), [0, 2, 4, 6, 8, 10], "{word:04x}");
        assert!(linked(&result, 0, 8, kind));
        assert!(linked(&result, 0, 2, XrefKind::Fallthrough));
        assert!(linked(&result, 2, 4, XrefKind::Fallthrough));
        assert!(!linked(&result, 0, 4, XrefKind::Fallthrough));
        assert_eq!(result.stats.instructions_decoded, 6);
        assert!(result.losses.is_empty(), "{:?}", result.losses);
    }
}

#[test]
fn undelayed_conditions_fall_through_to_the_next_word() {
    for word in [0x8902, 0x8b02] {
        // 0: BT or BF 8. 2: a branch here is an ordinary instruction.
        let result = seeded(&[word, RTS, NOP, NOP, RTS, NOP]);
        assert_eq!(code(&result), [0, 2, 4, 8, 10], "{word:04x}");
        assert!(linked(&result, 0, 2, XrefKind::Fallthrough));
        assert!(linked(&result, 0, 8, XrefKind::Branch));
        assert!(result.losses.is_empty(), "{:?}", result.losses);
    }
}

#[test]
fn an_illegal_slot_stops_the_branch() {
    // A branch, TRAPA and an undefined word all raise the slot exception.
    for slot in [0xa000, RTS, 0x8900, 0xc320, 0xffff] {
        let result = seeded(&[0xa002, slot, NOP, NOP, RTS, NOP]);
        assert_eq!(code(&result), [0], "{slot:04x}");
        assert!(edges(&result).is_empty());
        assert_eq!(loss(&result, LossReason::Unsupported, LossUnit::Region), 1);
    }
    // The slot lies past the end of the image.
    let result = seeded(&[NOP, RTS]);
    assert_eq!(code(&result), [0, 2]);
    assert_eq!(loss(&result, LossReason::Unmapped, LossUnit::Region), 1);
}

#[test]
fn an_observed_slot_is_not_a_second_entry() {
    // 0: BRA 8 with an observed slot. Its own successor never executes.
    let words = [0xa002, NOP, NOP, NOP, RTS, NOP];
    let observed = Case {
        opcodes: &[0, 2, 8, 10],
        ..Case::default()
    };
    let result = run(&words, &observed);
    assert_eq!(code(&result), [0, 2, 8, 10]);
    assert!(!edges(&result).iter().any(|e| e.0 == 2));

    // An explicit entry makes the same word an ordinary instruction.
    let result = run(
        &words,
        &Case {
            starts: &[2],
            ..observed
        },
    );
    assert_eq!(code(&result), [0, 2, 4, 6, 8, 10]);
    assert!(linked(&result, 2, 4, XrefKind::Fallthrough));

    // So does a branch to it: 0: BT 4, 2: BRA 8, 4: slot, 6: NOP.
    let result = run(
        &[0x8900, 0xa001, NOP, NOP, RTS, NOP],
        &Case {
            opcodes: &[0, 2, 4, 8, 10],
            ..Case::default()
        },
    );
    assert!(linked(&result, 0, 4, XrefKind::Branch));
    assert!(linked(&result, 4, 6, XrefKind::Fallthrough));
}

#[test]
fn an_observed_faulting_slot_is_not_an_entry_either() {
    // 0: BRA 8 with BRA 10 in its slot. Both words were fetched.
    let words = [0xa002, 0xa002, NOP, NOP, RTS, NOP];
    let observed = Case {
        opcodes: &[0, 2],
        ..Case::default()
    };
    let result = run(&words, &observed);
    assert_eq!(code(&result), [0, 2]);
    assert!(edges(&result).is_empty(), "{:?}", edges(&result));

    // An explicit entry still runs it as an ordinary branch.
    let result = run(
        &words,
        &Case {
            starts: &[2],
            ..observed
        },
    );
    assert!(linked(&result, 2, 10, XrefKind::Branch));

    // So does a branch to it: 0: BT 4, 2: BRA 8, 4: BRA 10 in the slot.
    let result = run(
        &[0x8900, 0xa001, 0xa001, NOP, RTS, NOP],
        &Case {
            opcodes: &[0, 2, 4],
            ..Case::default()
        },
    );
    assert!(linked(&result, 0, 4, XrefKind::Branch));
    assert!(linked(&result, 4, 10, XrefKind::Branch));
}

#[test]
fn literal_pool_targets_resolve_through_register_copies() {
    // 0: MOV.L @(8,PC),R1  2: MOV R1,R3  4: JSR @R3  6: NOP  8: RTS  10: NOP
    // 12: 0x00000010  16: RTS  18: NOP
    let words = [0xd102, 0x6313, 0x430b, NOP, RTS, NOP, 0, 16, RTS, NOP];
    let result = seeded(&words);
    assert!(linked(&result, 4, 16, XrefKind::Call));
    assert!(linked(&result, 0, 12, XrefKind::Read));
    assert!(linked(&result, 6, 8, XrefKind::Fallthrough));
    assert_eq!(code(&result), [0, 2, 4, 6, 8, 10, 16, 18]);
    assert!(result.losses.is_empty(), "{:?}", result.losses);

    // JMP has the same target and no continuation.
    let mut jump = words;
    jump[2] = 0x432b;
    let result = seeded(&jump);
    assert!(linked(&result, 4, 16, XrefKind::Branch));
    assert_eq!(code(&result), [0, 2, 4, 6, 16, 18]);
}

#[test]
fn relative_register_branches_add_the_pc() {
    // 0: MOV.W @(8,PC),R1  2: BRAF or BSRF R1  4: NOP  6: RTS  8: NOP
    // 10: NOP  12: 0x000c  14, 16: NOP  18: RTS  20: NOP. 2 + 4 + 12 = 18.
    for (word, kind) in [(0x0123, XrefKind::Branch), (0x0103, XrefKind::Call)] {
        let words = [0x9104, word, NOP, RTS, NOP, NOP, 12, NOP, NOP, RTS, NOP];
        let result = seeded(&words);
        assert!(linked(&result, 2, 18, kind), "{:?}", edges(&result));
        assert!(linked(&result, 0, 12, XrefKind::Read));
        assert_eq!(code(&result).contains(&6), kind == XrefKind::Call);
        assert!(result.losses.is_empty(), "{:?}", result.losses);
    }
    // 0: MOVA @(4,PC),R0 gives 8. 2: BRAF R0 reaches 2 + 4 + 8 = 14.
    let result = seeded(&[0xc701, 0x0023, NOP, NOP, NOP, NOP, NOP, RTS, NOP]);
    assert!(linked(&result, 2, 14, XrefKind::Branch));
    assert!(linked(&result, 0, 8, XrefKind::Pointer));
}

#[test]
fn an_overwritten_target_register_stays_unresolved() {
    for overwrite in [
        0x6123, // MOV R2,R1
        0x6122, // MOV.L @R2,R1
        0x4115, // CMP/PL R1 writes no register
        0x310c, // ADD R0,R1
        0x2116, // MOV.L R1,@-R1
        0x6516, // MOV.L @R1+,R5
        0x011a, // STS MACL,R1
    ] {
        // 0: MOV.L @(8,PC),R1  2: overwrite  4: JSR @R1  6: NOP  8: RTS
        let result = seeded(&[0xd102, overwrite, 0x410b, NOP, RTS, NOP, 0, 16, RTS, NOP]);
        let resolved = linked(&result, 4, 16, XrefKind::Call);
        assert_eq!(resolved, overwrite == 0x4115, "{overwrite:04x}");
        assert_eq!(
            loss(&result, LossReason::Ambiguous, LossUnit::Xref),
            u64::from(!resolved)
        );
        assert!(code(&result).contains(&8));
    }
}

#[test]
fn a_call_drops_constants_and_a_slot_write_comes_too_late() {
    // 0: MOV.L @(12,PC),R1  2: JSR @R1  4: MOV #0,R1 in the slot
    // 6: JSR @R1  8: NOP  10: RTS  12: NOP  16: 0x00000014  20: RTS  22: NOP
    let result = seeded(&[
        0xd103, 0x410b, 0xe100, 0x410b, NOP, RTS, NOP, NOP, 0, 20, RTS, NOP,
    ]);
    assert!(linked(&result, 2, 20, XrefKind::Call));
    assert!(
        !edges(&result)
            .iter()
            .any(|e| e.0 == 6 && e.2 == XrefKind::Call)
    );
    assert_eq!(loss(&result, LossReason::Ambiguous, LossUnit::Xref), 1);
}

#[test]
fn slot_literals_use_the_destination_of_the_branch() {
    // 0: BRA 8  2: MOV.L @(4,PC),R1. The base is 8 + 2, aligned to 8.
    let result = seeded(&[0xa002, 0xd101, NOP, NOP, RTS, NOP, 0x1234, 0x5678]);
    assert!(linked(&result, 2, 12, XrefKind::Read));
    assert!(!linked(&result, 2, 8, XrefKind::Read));
    // The base is unknown when only the return address decides it.
    let result = seeded(&[RTS, 0xd101, NOP, NOP, NOP, NOP]);
    assert_eq!(code(&result), [0, 2]);
    assert_eq!(loss(&result, LossReason::Ambiguous, LossUnit::Xref), 1);
}

/// 0: MOV #2,R1  2: CMP/HI R1,R4  4: BT 28  6: MOV R4,R0  8: SHLL R0
/// 10: MOV R0,R1  12: MOVA 20,R0  14: MOV.W @(R0,R1),R1  16: BRAF R1
/// 18: NOP  20: table of three words  26: NOP  28, 32, 36: RTS with a slot.
/// The branch base is 20.
fn word_table() -> Vec<u16> {
    vec![
        0xe102, 0x3416, 0x890a, 0x6043, 0x4000, 0x6103, 0xc701, 0x011d, 0x0123, NOP, 8, 12, 16,
        NOP, RTS, NOP, RTS, NOP, RTS, NOP,
    ]
}

#[test]
fn guarded_word_offsets_reach_every_case() {
    let result = seeded(&word_table());
    assert_eq!(starts(&result, RegionKind::Table), [20, 22, 24]);
    for (entry, to) in [(20, 28), (22, 32), (24, 36)] {
        let table = Evidence::TableCandidate;
        assert!(has(&result, 14, entry, XrefKind::Read, table));
        assert!(has(&result, 16, to, XrefKind::Branch, table));
    }
    assert!(!code(&result).contains(&26));
    assert!(result.losses.is_empty(), "{:?}", result.losses);
}

/// 0: MOV #2,R1  2: CMP/GT R1,R4  4: BT 28  6: MOV R4,R1  8: MOVA 16,R0
/// 10: MOV.B @(R0,R1),R1  12: BRAF R1  14: NOP  16: table of three bytes
/// 20, 24, 28: RTS with a slot. The branch base is 16.
const BYTE_TABLE: [u16; 16] = [
    0xe102, 0x3417, 0x890a, 0x6143, 0xc701, 0x011c, 0x0123, NOP, 0x0408, 0x0c00, RTS, NOP, RTS,
    NOP, RTS, NOP,
];

#[test]
fn compare_forms_set_the_entry_count() {
    let (scaled, plain) = (word_table(), BYTE_TABLE.to_vec());
    // The compare, the branch that leaves the range, and the entry count.
    // A signed range fits only an index that is used without scaling.
    for (table, compare, branch, count) in [
        (&scaled, 0x3416, 0x890a, 3), // CMP/HI R1,R4; BT
        (&scaled, 0x3412, 0x890a, 2), // CMP/HS R1,R4; BT
        (&scaled, 0x3142, 0x8b0a, 3), // CMP/HS R4,R1; BF
        (&scaled, 0x3146, 0x8b0a, 2), // CMP/HI R4,R1; BF
        (&plain, 0x3417, 0x890a, 3),  // CMP/GT R1,R4; BT
        (&plain, 0x3413, 0x890a, 2),  // CMP/GE R1,R4; BT
        (&plain, 0x3143, 0x8b0a, 3),  // CMP/GE R4,R1; BF
        (&plain, 0x3147, 0x8b0a, 2),  // CMP/GT R4,R1; BF
    ] {
        let mut words = table.clone();
        (words[1], words[2]) = (compare, branch);
        let result = seeded(&words);
        let entries = starts(&result, RegionKind::Table);
        assert_eq!(entries.len(), count, "{compare:04x}");
        assert!(result.losses.is_empty(), "{:?}", result.losses);
    }
    // The opposite condition leaves the range open, and so does TST R4,R4.
    for (at, word) in [(2, 0x8b0a), (1, 0x2448)] {
        let mut words = word_table();
        words[at] = word;
        let result = seeded(&words);
        assert!(starts(&result, RegionKind::Table).is_empty(), "{word:04x}");
        assert_eq!(loss(&result, LossReason::Ambiguous, LossUnit::Xref), 1);
    }
}

#[test]
fn a_scaled_index_keeps_only_an_unsigned_range() {
    let check = |words: &[u16], entries: usize| {
        let result = seeded(words);
        let found = starts(&result, RegionKind::Table).len();
        assert_eq!(found, entries, "{words:04x?}");
        assert_eq!(
            loss(&result, LossReason::Ambiguous, LossUnit::Xref),
            u64::from(entries == 0)
        );
    };
    // $80000000 is negative, and doubling it gives index 0.
    for (compare, branch, entries) in [
        (0x3416, 0x890a, 3), // CMP/HI R1,R4; BT
        (0x3417, 0x890a, 0), // CMP/GT R1,R4; BT
        (0x3413, 0x890a, 0), // CMP/GE R1,R4; BT
        (0x3143, 0x8b0a, 0), // CMP/GE R4,R1; BF
        (0x3147, 0x8b0a, 0), // CMP/GT R4,R1; BF
    ] {
        for scale in [0x4000, 0x4020, 0x300c] {
            // SHLL, SHAL or ADD R0,R0 at offset 8.
            let mut words = word_table();
            (words[1], words[2], words[4]) = (compare, branch, scale);
            check(&words, entries);
        }
        // The same copy and shift before the compare, whose branch is now at 8.
        let mut words = word_table();
        words[1..5].copy_from_slice(&[0x6043, 0x4000, compare, branch - 2]);
        check(&words, entries);
    }
}

#[test]
fn an_extension_keeps_only_an_unsigned_range() {
    // Offset 6 becomes an extension of R4 into R0. A negative index passes
    // the signed compare and lands anywhere in the low range.
    for extend in [0x604c, 0x604d, 0x604e, 0x604f] {
        for (compare, entries) in [(0x3416, 3), (0x3417, 0)] {
            let mut words = word_table();
            (words[1], words[3]) = (compare, extend);
            let result = seeded(&words);
            let found = starts(&result, RegionKind::Table).len();
            assert_eq!(found, entries, "{compare:04x} {extend:04x}");
            assert_eq!(
                loss(&result, LossReason::Ambiguous, LossUnit::Xref),
                u64::from(entries == 0)
            );
        }
    }
    // A mask is unsigned as well. 0: AND #1,R0  2: EXTU.B R0,R0.
    let mut words = LONG_TABLE;
    (words[0], words[1]) = (0xc901, 0x600c);
    let result = seeded(&words);
    assert_eq!(starts(&result, RegionKind::Table), [20, 24]);
    assert!(result.losses.is_empty(), "{:?}", result.losses);
}

#[test]
fn a_taken_branch_can_carry_the_range() {
    // 0: MOV #2,R1  2: CMP/HI R1,R4  4: BF 10  6: RTS  8: NOP, then the
    // dispatch of `word_table` from its offset 6, moved to 10.
    let mut words = vec![0xe102, 0x3416, 0x8b01, RTS, NOP];
    words.extend_from_slice(&word_table()[3..]);
    let result = seeded(&words);
    assert_eq!(starts(&result, RegionKind::Table), [24, 26, 28]);
    assert!(result.losses.is_empty(), "{:?}", result.losses);
}

/// 0: MOV R4,R0  2: AND #1,R0  4: SHLL2 R0  6: MOV.L @(8,PC),R1
/// 8: MOV.L @(R0,R1),R1  10: JMP @R1  12: NOP  16: 0x00000014
/// 20: table of two pointers  28, 32: RTS with a slot.
const LONG_TABLE: [u16; 18] = [
    0x6043, 0xc901, 0x4008, 0xd102, 0x011e, 0x412b, NOP, NOP, 0, 20, 0, 28, 0, 32, RTS, NOP, RTS,
    NOP,
];

#[test]
fn masked_long_pointers_reach_every_case() {
    let result = seeded(&LONG_TABLE);
    assert_eq!(starts(&result, RegionKind::Table), [20, 24]);
    for to in [28, 32] {
        let table = Evidence::TableCandidate;
        assert!(has(&result, 10, to, XrefKind::Branch, table));
    }
    assert!(result.losses.is_empty(), "{:?}", result.losses);

    // JSR through the same table also returns after its slot.
    let mut call = LONG_TABLE;
    (call[5], call[7]) = (0x410b, RTS);
    let result = seeded(&call);
    let table = Evidence::TableCandidate;
    assert!(has(&result, 10, 32, XrefKind::Call, table));
    assert!(linked(&result, 12, 14, XrefKind::Fallthrough));
}

#[test]
fn a_closed_table_needs_no_guard_but_reports_its_extent() {
    let mut words = LONG_TABLE;
    words[1] = NOP;
    let result = seeded(&words);
    assert_eq!(starts(&result, RegionKind::Table), [20, 24]);
    assert_eq!(loss(&result, LossReason::Ambiguous, LossUnit::Xref), 1);

    // One entry past the last case, or an odd pointer, closes nothing.
    for (at, value) in [(11, 32), (13, 33)] {
        let mut open = words;
        open[at] = value;
        let result = seeded(&open);
        assert!(starts(&result, RegionKind::Table).is_empty(), "{at}");
        assert_eq!(loss(&result, LossReason::Ambiguous, LossUnit::Xref), 1);
    }
}

#[test]
fn a_closed_table_may_fill_the_entry_limit() {
    // Every pointer names the RTS right after the table at 20.
    for (count, entries) in [(256_u16, 256), (257, 0)] {
        let mut words = LONG_TABLE[..10].to_vec();
        words[1] = NOP;
        for _ in 0..count {
            words.extend_from_slice(&[0, 20 + 4 * count]);
        }
        words.extend_from_slice(&[RTS, NOP]);
        let result = seeded(&words);
        assert_eq!(starts(&result, RegionKind::Table).len(), entries);
        assert_eq!(loss(&result, LossReason::Budget, LossUnit::Xref), 0);
        assert_eq!(loss(&result, LossReason::Ambiguous, LossUnit::Xref), 1);
    }
}

#[test]
fn an_alias_of_the_table_is_not_a_destination() {
    // The first pointer reaches the table itself through a second window.
    let run_aliased = |words: &[u16]| {
        run(
            words,
            &Case {
                starts: &[0],
                mirror: Some(0x2000_0000),
                ..Case::default()
            },
        )
    };
    let mut words = LONG_TABLE;
    (words[10], words[11]) = (0x2000, 20);
    let result = run_aliased(&words);
    let table = Evidence::TableCandidate;
    assert_eq!(starts(&result, RegionKind::Table), [20, 24]);
    assert!(has(&result, 10, 32, XrefKind::Branch, table));
    assert!(!code(&result).contains(&20));
    assert_eq!(loss(&result, LossReason::Ambiguous, LossUnit::Xref), 1);

    // Without the mask, the same pointer does not close the table at 28.
    (words[1], words[13]) = (NOP, 28);
    let result = run_aliased(&words);
    assert!(starts(&result, RegionKind::Table).is_empty());
    assert!(!code(&result).contains(&20));

    // The same alias of real code is a destination.
    let mut words = LONG_TABLE;
    (words[12], words[13]) = (0x2000, 32);
    let result = run_aliased(&words);
    assert!(has(&result, 10, 32, XrefKind::Branch, table));
    assert!(result.losses.is_empty(), "{:?}", result.losses);
}

#[test]
fn an_open_table_keeps_only_witnessed_entries() {
    // Both pointers lead past a gap, so the table does not close.
    let mut words = LONG_TABLE.to_vec();
    words[1] = NOP;
    words[11] = 32;
    words[13] = 36;
    words.extend_from_slice(&[RTS, NOP]);
    let jump = EdgeKind::Jump;
    let result = run(
        &words,
        &Case {
            starts: &[0],
            reads: &[(20, 28)],
            transfers: &[(10, 32, jump)],
            ..Case::default()
        },
    );
    assert_eq!(starts(&result, RegionKind::Table), [20]);
    assert!(has(&result, 10, 32, XrefKind::Branch, Evidence::Observed));
    assert!(!edges(&result).iter().any(|e| (e.0, e.1) == (10, 36)));

    // Without the read, the observed edge stands on its own.
    let result = run(
        &words,
        &Case {
            starts: &[0],
            transfers: &[(10, 32, jump)],
            ..Case::default()
        },
    );
    assert!(starts(&result, RegionKind::Table).is_empty());
    assert!(has(&result, 10, 32, XrefKind::Branch, Evidence::Observed));
}

#[test]
fn an_observed_transfer_is_never_downgraded_by_its_table() {
    let result = run(
        &word_table(),
        &Case {
            starts: &[0],
            transfers: &[(16, 32, EdgeKind::Jump)],
            ..Case::default()
        },
    );
    let table = Evidence::TableCandidate;
    assert!(has(&result, 16, 32, XrefKind::Branch, Evidence::Observed));
    assert!(!has(&result, 16, 32, XrefKind::Branch, table));
    assert!(has(&result, 16, 28, XrefKind::Branch, table));
    assert!(has(&result, 16, 36, XrefKind::Branch, table));
}

#[test]
fn invalid_entries_are_losses_and_never_targets() {
    // An odd offset, one back into the table and one past the image.
    for bad in [9, 2, 0x7000] {
        let mut words = word_table();
        words[11] = bad;
        let result = seeded(&words);
        assert_eq!(starts(&result, RegionKind::Table), [20, 22, 24]);
        assert_eq!(result.losses.values().sum::<u64>(), 1, "{bad:04x}");
        for to in [28, 36] {
            let table = Evidence::TableCandidate;
            assert!(has(&result, 16, to, XrefKind::Branch, table));
        }
    }
}

#[test]
fn budgets_cover_slots_and_table_entries() {
    let limits = AnalysisLimits {
        max_instructions: 1,
        ..AnalysisLimits::default()
    };
    let result = run(
        &word_table()[8..],
        &Case {
            starts: &[0],
            limits,
            ..Case::default()
        },
    );
    assert_eq!(result.stats.instructions_decoded, 1);
    assert!(result.stats.truncated && result.stats.hit_instruction_limit);

    let limits = AnalysisLimits {
        max_xrefs: 2,
        ..AnalysisLimits::default()
    };
    let result = run(
        &word_table(),
        &Case {
            starts: &[0],
            limits,
            ..Case::default()
        },
    );
    assert!(result.stats.truncated && result.stats.hit_xref_limit);
}

#[test]
fn every_word_is_handled_in_and_out_of_a_slot() {
    for word in 0..=u16::MAX {
        let _ = seeded(&[word, NOP, NOP]);
        if word % 7 == 0 {
            let _ = seeded(&[0x8d00, word, word]);
        }
    }
}
