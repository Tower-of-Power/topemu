// SPDX-License-Identifier: MPL-2.0
//! Unit tests for the deterministic bounded control-flow worklist analyzer (RE-CORE-09).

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
    AnalysisInput, AnalysisLimits, Evidence, LogicalAlias, LossReason, LossUnit, MappingWindow,
    ObservedClaim, ObservedClaimKind, ObservedTransition, RegionKind, Seed, SeedProvenance,
    XrefKind, analyze,
};

const M68K_ID: ProducerId = ProducerId(1);
const Z80_ID: ProducerId = ProducerId(2);
const OTHER_ID: ProducerId = ProducerId(3);
const ROM_ID: StoreId = StoreId(10);
const RAM_ID: StoreId = StoreId(11);

const M68K: ProducerDescriptor = ProducerDescriptor {
    id: M68K_ID,
    name: "m68k",
    kind: ProducerKind::Cpu { isa: "m68000" },
    source: Some(SourceId(1)),
    space: AddressSpace(0),
    unit: NonZeroU8::MIN,
};

const Z80: ProducerDescriptor = ProducerDescriptor {
    id: Z80_ID,
    name: "z80",
    kind: ProducerKind::Cpu { isa: "z80" },
    source: Some(SourceId(2)),
    space: AddressSpace(1),
    unit: NonZeroU8::MIN,
};

const OTHER_CPU: ProducerDescriptor = ProducerDescriptor {
    id: OTHER_ID,
    name: "mystery",
    kind: ProducerKind::Cpu { isa: "test16" },
    source: Some(SourceId(3)),
    space: AddressSpace(2),
    unit: NonZeroU8::MIN,
};

fn image(store: StoreId, generation: u64, bytes: &[u8], labels: &[(u64, &str)]) -> EvidenceImage {
    EvidenceImage {
        store,
        generation,
        writable: false,
        bytes: Arc::from(bytes),
        labels: Arc::from(
            labels
                .iter()
                .map(|&(at, name)| (at, name.to_owned()))
                .collect::<Vec<_>>(),
        ),
    }
}

fn flat_window(
    producer: ProducerId,
    store: StoreId,
    generation: u64,
    rev: Option<u64>,
    logical_start: u64,
    len: u64,
    physical_start: u64,
) -> MappingWindow {
    MappingWindow {
        producer,
        store,
        generation,
        mapping_revision: rev,
        logical_start,
        logical_end: logical_start + len,
        physical_start,
        unit: NonZeroU8::MIN,
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn m68k_branches_calls_returns_barriers_and_data_xrefs() {
    // 0x00: 67 06       BEQ.S $000008     (cond branch -> 0x08, fallthrough -> 0x02)
    // 0x02: 61 0A       BSR.S $00000E     (call -> 0x0E, fallthrough -> 0x04)
    // 0x04: 30 38 00 18 MOVE.W $0018.W,D0 (read data at 0x18, fallthrough -> 0x08)
    // 0x08: 41 FA 00 10 LEA $001A(PC),A0  (pointer -> 0x1A, fallthrough -> 0x0C)
    // 0x0C: 4E 75       RTS               (unconditional return barrier)
    // 0x0E: 4E 71       NOP               (callee, fallthrough -> 0x10)
    // 0x10: 4E 75       RTS               (unconditional return barrier)
    // 0x12: 4E 71       NOP               (unreachable trailing bytes after RTS!)
    // 0x14: 4E D0       JMP (A0)          (unreachable unless seeded)
    // 0x16: 00 00       padding
    // 0x18: 12 34       word data read by MOVE.W
    // 0x1A: 56 78       anchor target of LEA
    let mut rom = vec![0u8; 0x20];
    rom[0x00..0x02].copy_from_slice(&[0x67, 0x06]);
    rom[0x02..0x04].copy_from_slice(&[0x61, 0x0a]);
    rom[0x04..0x08].copy_from_slice(&[0x30, 0x38, 0x00, 0x18]);
    rom[0x08..0x0c].copy_from_slice(&[0x41, 0xfa, 0x00, 0x10]);
    rom[0x0c..0x0e].copy_from_slice(&[0x4e, 0x75]);
    rom[0x0e..0x10].copy_from_slice(&[0x4e, 0x71]);
    rom[0x10..0x12].copy_from_slice(&[0x4e, 0x75]);
    rom[0x12..0x14].copy_from_slice(&[0x4e, 0x71]);
    rom[0x14..0x16].copy_from_slice(&[0x4e, 0xd0]);
    rom[0x18..0x1a].copy_from_slice(&[0x12, 0x34]);
    rom[0x1a..0x1c].copy_from_slice(&[0x56, 0x78]);

    let stores = [StoreDescriptor {
        id: ROM_ID,
        name: "rom",
        byte_len: rom.len() as u64,
    }];
    let planes = [EvidencePlane {
        producer: M68K_ID,
        store: ROM_ID,
    }];
    let images = [image(ROM_ID, 1, &rom, &[(0x00, "start"), (0x0e, "helper")])];
    let windows = [flat_window(
        M68K_ID,
        ROM_ID,
        1,
        Some(1),
        0,
        rom.len() as u64,
        0,
    )];
    let seeds = [Seed {
        producer: M68K_ID,
        store: ROM_ID,
        generation: 1,
        offset: 0,
        logical: Some(LogicalAlias {
            mapping_revision: 1,
            index: 0,
            lane: 0,
        }),
        provenance: SeedProvenance::User,
    }];

    let result = analyze(&AnalysisInput {
        producers: &[M68K],
        stores: &stores,
        planes: &planes,
        images: &images,
        windows: &windows,
        observed_claims: &[],
        observed_edges: &[],
        seeds: &seeds,
        seed_filter: None,
        limits: AnalysisLimits::default(),
    });

    assert!(!result.stats.truncated);
    assert_eq!(result.stats.instructions_decoded, 7);
    assert_eq!(result.stats.observed_regions, 0);
    assert_eq!(result.stats.user_regions, 1);
    // 6 static code instructions + 2 synthesized data/pointer targets (0x18, 0x1a)
    assert_eq!(result.stats.inferred_regions, 8);
    assert!(result.losses.is_empty(), "losses: {:?}", result.losses);

    // Unreachable 0x12 and 0x14 must not be decoded because RTS is a barrier.
    assert!(!result.regions.iter().any(|r| r.location.start == 0x12));
    assert!(!result.regions.iter().any(|r| r.location.start == 0x14));

    // Entry point is User with label "start"; callee is StaticReachable with label "helper".
    let start = result
        .regions
        .iter()
        .find(|r| r.location.start == 0x00)
        .unwrap();
    assert_eq!(start.evidence, Evidence::User);
    assert_eq!(start.label.as_deref(), Some("start"));

    let helper = result
        .regions
        .iter()
        .find(|r| r.location.start == 0x0e)
        .unwrap();
    assert_eq!(helper.evidence, Evidence::StaticReachable);
    assert_eq!(helper.label.as_deref(), Some("helper"));

    // Static Read target at 0x18 (Data) and Pointer target at 0x1a (Unknown).
    let data = result
        .regions
        .iter()
        .find(|r| r.location.start == 0x18)
        .unwrap();
    assert_eq!(data.kind, RegionKind::Data);
    assert_eq!(data.evidence, Evidence::StaticReachable);
    assert_eq!(data.location.end, 0x1a);

    let ptr = result
        .regions
        .iter()
        .find(|r| r.location.start == 0x1a)
        .unwrap();
    assert_eq!(ptr.kind, RegionKind::Unknown);
    assert_eq!(ptr.evidence, Evidence::StaticReachable);

    // Verify expected xrefs exist and NEVER carry hits or Observed evidence.
    let region_start = |id: u64| result.regions[usize::try_from(id).unwrap()].location.start;
    let edges: Vec<(u64, u64, XrefKind, Evidence)> = result
        .xrefs
        .iter()
        .map(|x| {
            assert_eq!(x.hits, None);
            (
                region_start(x.from.region),
                region_start(x.to.region),
                x.kind,
                x.evidence,
            )
        })
        .collect();
    assert!(edges.contains(&(0x00, 0x08, XrefKind::Branch, Evidence::StaticReachable)));
    assert!(edges.contains(&(0x00, 0x02, XrefKind::Fallthrough, Evidence::StaticReachable)));
    assert!(edges.contains(&(0x02, 0x0e, XrefKind::Call, Evidence::StaticReachable)));
    assert!(edges.contains(&(0x02, 0x04, XrefKind::Fallthrough, Evidence::StaticReachable)));
    assert!(edges.contains(&(0x04, 0x18, XrefKind::Read, Evidence::StaticReachable)));
    assert!(edges.contains(&(0x08, 0x1a, XrefKind::Pointer, Evidence::StaticReachable)));
}

#[test]
fn z80_control_flow_cycles_barriers_and_prefix_train_bounds() {
    // 0x00: CD 0A 00   CALL $000A    (call -> 0x0A, fallthrough -> 0x03)
    // 0x03: 20 FE      JR NZ,$0003   (self-loop cycle! + fallthrough -> 0x05)
    // 0x05: 2A 18 00   LD HL,($0018) (static word Read at 0x18, fallthrough -> 0x08)
    // 0x08: 76         HALT          (barrier!)
    // 0x09: 00         NOP           (unreachable after HALT)
    // 0x0A: C0         RET NZ        (conditional return -> falls through to 0x0B)
    // 0x0B: C9         RET           (unconditional return barrier)
    // 0x0C: 00         NOP           (unreachable after RET)
    // 0x10: E9         JP (HL)       (seeded separately -> indirect jump loss)
    // 0x18: 34 12      data word
    // 0x20..0x40:      32 bytes of 0xDD prefix train (must not hang!)
    let mut rom = vec![0u8; 0x40];
    rom[0x00..0x03].copy_from_slice(&[0xcd, 0x0a, 0x00]);
    rom[0x03..0x05].copy_from_slice(&[0x20, 0xfe]);
    rom[0x05..0x08].copy_from_slice(&[0x2a, 0x18, 0x00]);
    rom[0x08] = 0x76;
    rom[0x09] = 0x00;
    rom[0x0a] = 0xc0;
    rom[0x0b] = 0xc9;
    rom[0x0c] = 0x00;
    rom[0x10] = 0xe9;
    rom[0x18..0x1a].copy_from_slice(&[0x34, 0x12]);
    rom[0x20..0x40].fill(0xdd);

    let stores = [StoreDescriptor {
        id: ROM_ID,
        name: "zrom",
        byte_len: rom.len() as u64,
    }];
    let planes = [EvidencePlane {
        producer: Z80_ID,
        store: ROM_ID,
    }];
    let images = [image(ROM_ID, 1, &rom, &[])];
    let windows = [flat_window(
        Z80_ID,
        ROM_ID,
        1,
        Some(1),
        0,
        rom.len() as u64,
        0,
    )];
    let seeds = [
        Seed {
            producer: Z80_ID,
            store: ROM_ID,
            generation: 1,
            offset: 0x00,
            logical: None,
            provenance: SeedProvenance::User,
        },
        Seed {
            producer: Z80_ID,
            store: ROM_ID,
            generation: 1,
            offset: 0x10,
            logical: None,
            provenance: SeedProvenance::User,
        },
        Seed {
            producer: Z80_ID,
            store: ROM_ID,
            generation: 1,
            offset: 0x20,
            logical: None,
            provenance: SeedProvenance::User,
        },
    ];

    let result = analyze(&AnalysisInput {
        producers: &[Z80],
        stores: &stores,
        planes: &planes,
        images: &images,
        windows: &windows,
        observed_claims: &[],
        observed_edges: &[],
        seeds: &seeds,
        seed_filter: None,
        limits: AnalysisLimits::default(),
    });

    // Decoded: 0x00, 0x03, 0x05, 0x08, 0x0A, 0x0B, 0x10 = 7 instructions.
    // 0x20 (32x 0xDD) hits max_instruction_bytes=16 -> Truncated -> Unavailable loss.
    assert_eq!(result.stats.instructions_decoded, 7);
    assert!(!result.regions.iter().any(|r| r.location.start == 0x09));
    assert!(!result.regions.iter().any(|r| r.location.start == 0x0c));
    assert_eq!(
        result
            .losses
            .get(&(LossReason::Unsupported, LossUnit::Xref)),
        Some(&1),
        "JP (HL) indirect jump must report Unsupported xref loss"
    );
    assert_eq!(
        result
            .losses
            .get(&(LossReason::Unavailable, LossUnit::Region)),
        Some(&1),
        "0xDD prefix train must fail cleanly as truncated/unavailable"
    );

    // Self-loop back-edge 0x03 -> 0x03 is preserved without looping forever.
    let region_start = |id: u64| result.regions[usize::try_from(id).unwrap()].location.start;
    assert!(result.xrefs.iter().any(|x| {
        region_start(x.from.region) == 0x03
            && region_start(x.to.region) == 0x03
            && x.kind == XrefKind::Branch
            && x.evidence == Evidence::StaticReachable
    }));
}

#[test]
#[allow(clippy::too_many_lines)]
fn overlapping_and_unaligned_instructions_handled_deterministically() {
    // Z80 overlapping:
    // 0x00: 01 C9 00  LD BC,$00C9  (falls through to 0x03)
    // 0x03: C3 01 00  JP $0001     (jumps into byte 1 of LD BC -> 0x01 = C9 = RET!)
    let z80_rom = [0x01, 0xc9, 0x00, 0xc3, 0x01, 0x00];
    let z_stores = [StoreDescriptor {
        id: ROM_ID,
        name: "zrom",
        byte_len: z80_rom.len() as u64,
    }];
    let z_planes = [EvidencePlane {
        producer: Z80_ID,
        store: ROM_ID,
    }];
    let z_images = [image(ROM_ID, 1, &z80_rom, &[])];
    let z_windows = [flat_window(
        Z80_ID,
        ROM_ID,
        1,
        Some(1),
        0,
        z80_rom.len() as u64,
        0,
    )];
    let z_seeds = [Seed {
        producer: Z80_ID,
        store: ROM_ID,
        generation: 1,
        offset: 0,
        logical: None,
        provenance: SeedProvenance::User,
    }];
    let z_res = analyze(&AnalysisInput {
        producers: &[Z80],
        stores: &z_stores,
        planes: &z_planes,
        images: &z_images,
        windows: &z_windows,
        observed_claims: &[],
        observed_edges: &[],
        seeds: &z_seeds,
        seed_filter: None,
        limits: AnalysisLimits::default(),
    });
    assert_eq!(z_res.stats.instructions_decoded, 3);
    assert_eq!(z_res.stats.overlapping_instructions, 1);
    assert_eq!(
        z_res.losses.get(&(LossReason::Ambiguous, LossUnit::Region)),
        Some(&1)
    );
    assert!(
        z_res
            .regions
            .iter()
            .any(|r| r.location.start == 0 && r.location.end == 3)
    );
    assert!(
        z_res.regions.iter().any(|r| r.location.start == 1
            && r.location.end == 2
            && r.text.as_deref() == Some("RET"))
    );

    // 68000 overlapping + odd address error:
    // 0x00: 30 3C 4E 75  MOVE.W #$4E75,D0 (4 bytes; interior 0x02..0x04 is 4E 75 = RTS!)
    // 0x04: 67 FC        BEQ.S $000002    (branches to 0x02, falls through to 0x06)
    // 0x06: 60 01        BRA.S $000009    (odd target -> AddressError! must NOT enqueue)
    // 0x08: 4E 75        RTS
    let m68k_rom = [0x30, 0x3c, 0x4e, 0x75, 0x67, 0xfc, 0x60, 0x01, 0x4e, 0x75];
    let m_stores = [StoreDescriptor {
        id: ROM_ID,
        name: "mrom",
        byte_len: m68k_rom.len() as u64,
    }];
    let m_planes = [EvidencePlane {
        producer: M68K_ID,
        store: ROM_ID,
    }];
    let m_images = [image(ROM_ID, 1, &m68k_rom, &[])];
    let m_windows = [flat_window(
        M68K_ID,
        ROM_ID,
        1,
        Some(1),
        0,
        m68k_rom.len() as u64,
        0,
    )];
    let m_seeds = [
        Seed {
            producer: M68K_ID,
            store: ROM_ID,
            generation: 1,
            offset: 0,
            logical: None,
            provenance: SeedProvenance::User,
        },
        // Explicit odd seed on 68000 must be rejected!
        Seed {
            producer: M68K_ID,
            store: ROM_ID,
            generation: 1,
            offset: 1,
            logical: None,
            provenance: SeedProvenance::User,
        },
    ];
    let m_res = analyze(&AnalysisInput {
        producers: &[M68K],
        stores: &m_stores,
        planes: &m_planes,
        images: &m_images,
        windows: &m_windows,
        observed_claims: &[],
        observed_edges: &[],
        seeds: &m_seeds,
        seed_filter: None,
        limits: AnalysisLimits::default(),
    });
    assert_eq!(m_res.stats.seeds_accepted, 1);
    assert_eq!(m_res.stats.seeds_rejected, 1);
    assert_eq!(m_res.stats.overlapping_instructions, 1);
    assert!(
        m_res.regions.iter().any(|r| r.location.start == 2
            && r.location.end == 4
            && r.text.as_deref() == Some("RTS"))
    );
    assert!(!m_res.regions.iter().any(|r| r.location.start == 9));
    assert_eq!(
        m_res.losses.get(&(LossReason::Unsupported, LossUnit::Xref)),
        Some(&1),
        "odd 68000 branch target must emit Unsupported xref loss"
    );
    assert_eq!(
        m_res
            .losses
            .get(&(LossReason::Unsupported, LossUnit::Region)),
        Some(&1),
        "odd 68000 user seed must emit Unsupported region loss"
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn strict_observed_vs_inferred_separation_and_observed_edges() {
    // 0x00: 67 04  BEQ.S $000006 (observed executed; observed edge took fallthrough -> 0x02!)
    // 0x02: 4E 75  RTS           (observed executed)
    // 0x04: 00 00  (not reached)
    // 0x06: 30 38 00 0C MOVE.W $000C.W,D0 (NOT observed -> inferred StaticReachable via BEQ!)
    // 0x0A: 4E 75  RTS           (inferred StaticReachable)
    // 0x0C..0x10:  observed data bytes (0x0C read by inferred MOVE.W -> splits cleanly!)
    let mut rom = vec![0u8; 0x10];
    rom[0x00..0x02].copy_from_slice(&[0x67, 0x04]);
    rom[0x02..0x04].copy_from_slice(&[0x4e, 0x75]);
    rom[0x06..0x0a].copy_from_slice(&[0x30, 0x38, 0x00, 0x0c]);
    rom[0x0a..0x0c].copy_from_slice(&[0x4e, 0x75]);
    rom[0x0c..0x10].copy_from_slice(&[0xaa, 0xbb, 0xcc, 0xdd]);

    let stores = [StoreDescriptor {
        id: ROM_ID,
        name: "rom",
        byte_len: rom.len() as u64,
    }];
    let planes = [EvidencePlane {
        producer: M68K_ID,
        store: ROM_ID,
    }];
    let images = [image(ROM_ID, 7, &rom, &[(0x0e, "mid_data")])];
    let rev = Some(3);
    let alias = |pc: u64| {
        Some(LogicalAlias {
            mapping_revision: 3,
            index: pc,
            lane: 0,
        })
    };

    let observed_claims = [
        ObservedClaim {
            producer: M68K_ID,
            store: ROM_ID,
            generation: 7,
            start: 0x00,
            end: 0x01,
            logical: alias(0x00),
            kind: ObservedClaimKind::Opcode,
            hits: Some(5),
        },
        ObservedClaim {
            producer: M68K_ID,
            store: ROM_ID,
            generation: 7,
            start: 0x01,
            end: 0x02,
            logical: alias(0x01),
            kind: ObservedClaimKind::Operand,
            hits: Some(5),
        },
        ObservedClaim {
            producer: M68K_ID,
            store: ROM_ID,
            generation: 7,
            start: 0x02,
            end: 0x03,
            logical: alias(0x02),
            kind: ObservedClaimKind::Opcode,
            hits: Some(5),
        },
        ObservedClaim {
            producer: M68K_ID,
            store: ROM_ID,
            generation: 7,
            start: 0x03,
            end: 0x04,
            logical: alias(0x03),
            kind: ObservedClaimKind::Operand,
            hits: Some(5),
        },
        ObservedClaim {
            producer: M68K_ID,
            store: ROM_ID,
            generation: 7,
            start: 0x0c,
            end: 0x10,
            logical: alias(0x0c),
            kind: ObservedClaimKind::DataRead,
            hits: Some(2),
        },
    ];

    // Build an RE-CORE-07 ObservedEdge for the fallthrough 0x00 -> 0x02.
    let view = EvidenceView::new(&[M68K], &stores, &planes, &[], 0).unwrap();
    let scope = view
        .location_scope(
            M68K_ID,
            0,
            PhysicalSpan {
                store: ROM_ID,
                start: 0,
                end: rom.len() as u64,
            },
            OccurrenceId {
                segment: ContinuitySegment(1),
                ordinal: 7,
            },
        )
        .unwrap();
    let obs_edge = ObservedEdge {
        key: EdgeKey {
            origin: scope.at(0x00).unwrap(),
            destination: scope.at(0x02).unwrap(),
            kind: EdgeKind::Fallthrough,
        },
        count: 5,
        saturated: false,
        first: Time::md(10),
        last: Time::md(50),
        read: None,
        delay_slot: None,
    };
    let observed_edges = [ObservedTransition::from_edge(obs_edge, rev)];

    // Note: no explicit windows passed — the analyzer automatically derives the
    // window from ObservedEdge's LocationScope!
    let result = analyze(&AnalysisInput {
        producers: &[M68K],
        stores: &stores,
        planes: &planes,
        images: &images,
        windows: &[],
        observed_claims: &observed_claims,
        observed_edges: &observed_edges,
        seeds: &[],
        seed_filter: None,
        limits: AnalysisLimits::default(),
    });

    assert!(result.losses.is_empty(), "losses: {:?}", result.losses);
    // Observed regions: 0x00..0x02 (code), 0x02..0x04 (code), 0x0c..0x0e (data), 0x0e..0x10 (data split at label!)
    assert_eq!(result.stats.observed_regions, 4);
    // Inferred regions: 0x06..0x0a (code), 0x0a..0x0c (code)
    assert_eq!(result.stats.inferred_regions, 2);
    assert_eq!(result.stats.observed_xrefs, 1);
    assert_eq!(result.stats.inferred_xrefs, 3); // 0x00->0x06 branch, 0x06->0x0a fallthrough, 0x06->0x0c read

    // Check observed regions were never downgraded.
    for start in [0x00, 0x02, 0x0c, 0x0e] {
        let r = result
            .regions
            .iter()
            .find(|r| r.location.start == start)
            .unwrap();
        assert_eq!(r.evidence, Evidence::Observed);
    }
    // Check inferred code regions are strictly StaticReachable.
    for start in [0x06, 0x0a] {
        let r = result
            .regions
            .iter()
            .find(|r| r.location.start == start)
            .unwrap();
        assert_eq!(r.evidence, Evidence::StaticReachable);
    }

    // Observed edge 0x00 -> 0x02 stays Observed with hits = 5 and is NOT duplicated as StaticReachable.
    let region_start = |id: u64| result.regions[usize::try_from(id).unwrap()].location.start;
    let ft_edges: Vec<_> = result
        .xrefs
        .iter()
        .filter(|x| region_start(x.from.region) == 0x00 && region_start(x.to.region) == 0x02)
        .collect();
    assert_eq!(ft_edges.len(), 1);
    assert_eq!(ft_edges[0].evidence, Evidence::Observed);
    assert_eq!(ft_edges[0].hits, Some(5));

    // Inferred branch 0x00 -> 0x06 is StaticReachable with hits = None.
    let br = result
        .xrefs
        .iter()
        .find(|x| region_start(x.from.region) == 0x00 && region_start(x.to.region) == 0x06)
        .unwrap();
    assert_eq!(br.kind, XrefKind::Branch);
    assert_eq!(br.evidence, Evidence::StaticReachable);
    assert_eq!(br.hits, None);
}

#[test]
fn partial_observed_instruction_never_promotes_unobserved_bytes_to_observed() {
    // 2-byte BRA.S $000004 at 0x00..0x02, 2-byte RTS at 0x04..0x06.
    // Only byte 0x00 was observed (byte 0x01 was NOT observed).
    let rom = [0x60, 0x02, 0x00, 0x00, 0x4e, 0x75];
    let stores = [StoreDescriptor {
        id: ROM_ID,
        name: "rom",
        byte_len: rom.len() as u64,
    }];
    let planes = [EvidencePlane {
        producer: M68K_ID,
        store: ROM_ID,
    }];
    let images = [image(ROM_ID, 1, &rom, &[])];
    let windows = [flat_window(
        M68K_ID,
        ROM_ID,
        1,
        Some(1),
        0,
        rom.len() as u64,
        0,
    )];
    let observed_claims = [ObservedClaim {
        producer: M68K_ID,
        store: ROM_ID,
        generation: 1,
        start: 0x00,
        end: 0x01,
        logical: Some(LogicalAlias {
            mapping_revision: 1,
            index: 0,
            lane: 0,
        }),
        kind: ObservedClaimKind::Opcode,
        hits: Some(1),
    }];

    let result = analyze(&AnalysisInput {
        producers: &[M68K],
        stores: &stores,
        planes: &planes,
        images: &images,
        windows: &windows,
        observed_claims: &observed_claims,
        observed_edges: &[],
        seeds: &[],
        seed_filter: None,
        limits: AnalysisLimits::default(),
    });

    // The ONLY Observed region must cover strictly [0, 1), never [0, 2)!
    let obs: Vec<_> = result
        .regions
        .iter()
        .filter(|r| r.evidence == Evidence::Observed)
        .collect();
    assert_eq!(obs.len(), 1);
    assert_eq!((obs[0].location.start, obs[0].location.end), (0, 1));
    // And the decoded 2-byte instruction [0, 2) is StaticReachable!
    assert!(result.regions.iter().any(|r| {
        r.location.start == 0 && r.location.end == 2 && r.evidence == Evidence::StaticReachable
    }));
}

#[test]
fn budgets_truncate_deterministically_with_no_orphan_xrefs() {
    // Chain of 8 Z80 NOPs followed by RET (9 instructions total).
    let rom = [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc9];
    let stores = [StoreDescriptor {
        id: ROM_ID,
        name: "zrom",
        byte_len: rom.len() as u64,
    }];
    let planes = [EvidencePlane {
        producer: Z80_ID,
        store: ROM_ID,
    }];
    let images = [image(ROM_ID, 1, &rom, &[])];
    let windows = [flat_window(
        Z80_ID,
        ROM_ID,
        1,
        Some(1),
        0,
        rom.len() as u64,
        0,
    )];
    let seeds = [Seed {
        producer: Z80_ID,
        store: ROM_ID,
        generation: 1,
        offset: 0,
        logical: None,
        provenance: SeedProvenance::User,
    }];

    // Cap instructions at 3.
    let res = analyze(&AnalysisInput {
        producers: &[Z80],
        stores: &stores,
        planes: &planes,
        images: &images,
        windows: &windows,
        observed_claims: &[],
        observed_edges: &[],
        seeds: &seeds,
        seed_filter: None,
        limits: AnalysisLimits {
            max_instructions: 3,
            ..AnalysisLimits::default()
        },
    });
    assert!(res.stats.truncated);
    assert!(res.stats.hit_instruction_limit);
    assert_eq!(res.stats.instructions_decoded, 3);
    assert_eq!(res.regions.len(), 3);
    assert!(
        res.losses
            .contains_key(&(LossReason::Budget, LossUnit::Region))
    );
    assert!(
        res.losses
            .contains_key(&(LossReason::Budget, LossUnit::Xref))
    );
    // Zero orphan xrefs: every endpoint names an existing region ID.
    for x in &res.xrefs {
        assert!(usize::try_from(x.from.region).unwrap() < res.regions.len());
        assert!(usize::try_from(x.to.region).unwrap() < res.regions.len());
    }

    // Cap xrefs at 2.
    let res_x = analyze(&AnalysisInput {
        producers: &[Z80],
        stores: &stores,
        planes: &planes,
        images: &images,
        windows: &windows,
        observed_claims: &[],
        observed_edges: &[],
        seeds: &seeds,
        seed_filter: None,
        limits: AnalysisLimits {
            max_xrefs: 2,
            ..AnalysisLimits::default()
        },
    });
    assert!(res_x.stats.truncated);
    assert!(res_x.stats.hit_xref_limit);
    assert_eq!(res_x.xrefs.len(), 2);
    assert_eq!(
        res_x.losses.get(&(LossReason::Budget, LossUnit::Xref)),
        Some(&6)
    );
}

#[test]
fn deterministic_output_independent_of_seed_and_window_order() {
    let rom = [0xcd, 0x04, 0x00, 0xc9, 0x00, 0xc9, 0x00, 0xc9];
    let stores = [StoreDescriptor {
        id: ROM_ID,
        name: "zrom",
        byte_len: rom.len() as u64,
    }];
    let planes = [EvidencePlane {
        producer: Z80_ID,
        store: ROM_ID,
    }];
    let images = [image(ROM_ID, 1, &rom, &[])];
    let windows = [flat_window(
        Z80_ID,
        ROM_ID,
        1,
        Some(1),
        0,
        rom.len() as u64,
        0,
    )];
    let seeds_a = [
        Seed {
            producer: Z80_ID,
            store: ROM_ID,
            generation: 1,
            offset: 0,
            logical: None,
            provenance: SeedProvenance::User,
        },
        Seed {
            producer: Z80_ID,
            store: ROM_ID,
            generation: 1,
            offset: 6,
            logical: None,
            provenance: SeedProvenance::User,
        },
    ];
    let seeds_b = [seeds_a[1], seeds_a[0]];

    let a = analyze(&AnalysisInput {
        producers: &[Z80],
        stores: &stores,
        planes: &planes,
        images: &images,
        windows: &windows,
        observed_claims: &[],
        observed_edges: &[],
        seeds: &seeds_a,
        seed_filter: None,
        limits: AnalysisLimits::default(),
    });
    let b = analyze(&AnalysisInput {
        producers: &[Z80],
        stores: &stores,
        planes: &planes,
        images: &images,
        windows: &windows,
        observed_claims: &[],
        observed_edges: &[],
        seeds: &seeds_b,
        seed_filter: None,
        limits: AnalysisLimits::default(),
    });
    assert_eq!(a, b);
}

#[test]
fn window_boundaries_cross_window_calls_and_unsupported_isa() {
    // Store ROM_ID mapped at 0x0000..0x0004: CALL $8000; RET
    // Store RAM_ID mapped at 0x8000..0x8004: JP $F000 (unmapped!); NOP
    let rom = [0xcd, 0x00, 0x80, 0xc9];
    let ram = [0xc3, 0x00, 0xf0, 0x00];
    let stores = [
        StoreDescriptor {
            id: ROM_ID,
            name: "rom",
            byte_len: rom.len() as u64,
        },
        StoreDescriptor {
            id: RAM_ID,
            name: "ram",
            byte_len: ram.len() as u64,
        },
    ];
    let planes = [
        EvidencePlane {
            producer: Z80_ID,
            store: ROM_ID,
        },
        EvidencePlane {
            producer: Z80_ID,
            store: RAM_ID,
        },
        EvidencePlane {
            producer: OTHER_ID,
            store: ROM_ID,
        },
    ];
    let images = [image(ROM_ID, 1, &rom, &[]), image(RAM_ID, 2, &ram, &[])];
    let windows = [
        flat_window(Z80_ID, ROM_ID, 1, Some(5), 0x0000, 4, 0),
        flat_window(Z80_ID, RAM_ID, 2, Some(5), 0x8000, 4, 0),
    ];
    let observed_claims = [ObservedClaim {
        producer: OTHER_ID,
        store: ROM_ID,
        generation: 1,
        start: 0,
        end: 2,
        logical: None,
        kind: ObservedClaimKind::Opcode,
        hits: Some(1),
    }];
    let seeds = [Seed {
        producer: Z80_ID,
        store: ROM_ID,
        generation: 1,
        offset: 0,
        logical: None,
        provenance: SeedProvenance::User,
    }];

    let res = analyze(&AnalysisInput {
        producers: &[Z80, OTHER_CPU],
        stores: &stores,
        planes: &planes,
        images: &images,
        windows: &windows,
        observed_claims: &observed_claims,
        observed_edges: &[],
        seeds: &seeds,
        seed_filter: None,
        limits: AnalysisLimits::default(),
    });

    // Cross-window call from (ROM_ID, gen 1) -> (RAM_ID, gen 2) succeeded!
    let call = res
        .xrefs
        .iter()
        .find(|x| x.kind == XrefKind::Call)
        .expect("cross-window call xref");
    assert_eq!(call.from.generation, 1);
    assert_eq!(call.to.generation, 2);

    // JP $F000 outside any window produced an Unmapped xref loss.
    assert_eq!(
        res.losses.get(&(LossReason::Unmapped, LossUnit::Xref)),
        Some(&1)
    );
    // Unsupported ISA producer kept its Observed region intact and emitted Unsupported plane loss.
    assert_eq!(
        res.losses.get(&(LossReason::Unsupported, LossUnit::Plane)),
        Some(&1)
    );
    assert!(res.regions.iter().any(|r| {
        r.location.producer == OTHER_ID
            && r.evidence == Evidence::Observed
            && r.location.start == 0
            && r.location.end == 2
    }));
}

fn recover(
    words: &[u16],
    starts: &[u64],
    limits: AnalysisLimits,
    reads: &[(u64, u64)],
    transfers: &[(u64, u64, EdgeKind)],
) -> top_probe::analyze::AnalysisResult {
    let bytes: Vec<_> = words.iter().flat_map(|w| w.to_be_bytes()).collect();
    recover_bytes(M68K, &bytes, starts, limits, reads, transfers)
}

fn recover_bytes(
    cpu: ProducerDescriptor,
    bytes: &[u8],
    starts: &[u64],
    limits: AnalysisLimits,
    reads: &[(u64, u64)],
    transfers: &[(u64, u64, EdgeKind)],
) -> top_probe::analyze::AnalysisResult {
    let producers = [cpu];
    let len = bytes.len() as u64;
    let stores = [StoreDescriptor {
        id: ROM_ID,
        name: "fixture",
        byte_len: len,
    }];
    let planes = [EvidencePlane {
        producer: cpu.id,
        store: ROM_ID,
    }];
    let view = EvidenceView::new(&producers, &stores, &planes, &[], 0).unwrap();
    let scope = view
        .location_scope(
            cpu.id,
            0,
            PhysicalSpan {
                store: ROM_ID,
                start: 0,
                end: len,
            },
            OccurrenceId {
                segment: ContinuitySegment(1),
                ordinal: 1,
            },
        )
        .unwrap();
    let edges: Vec<_> = transfers
        .iter()
        .map(|&(from, to, kind)| {
            ObservedTransition::from_edge(
                ObservedEdge {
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
                },
                Some(1),
            )
        })
        .collect();
    let seeds: Vec<_> = starts
        .iter()
        .map(|&offset| Seed {
            producer: cpu.id,
            store: ROM_ID,
            generation: 1,
            offset,
            logical: None,
            provenance: SeedProvenance::User,
        })
        .collect();
    let claims: Vec<_> = reads
        .iter()
        .map(|&(start, end)| ObservedClaim {
            producer: cpu.id,
            store: ROM_ID,
            generation: 1,
            start,
            end,
            logical: Some(LogicalAlias {
                mapping_revision: 1,
                index: start,
                lane: 0,
            }),
            kind: ObservedClaimKind::DataRead,
            hits: Some(3),
        })
        .collect();
    let result = analyze(&AnalysisInput {
        producers: &producers,
        stores: &stores,
        planes: &planes,
        images: &[image(ROM_ID, 1, bytes, &[])],
        windows: &[flat_window(cpu.id, ROM_ID, 1, Some(1), 0, len, 0)],
        observed_claims: &claims,
        observed_edges: &edges,
        seeds: &seeds,
        seed_filter: None,
        limits,
    });
    for x in &result.xrefs {
        assert!(x.from.region < result.regions.len() as u64);
        assert!(x.to.region < result.regions.len() as u64);
        if x.evidence != Evidence::Observed {
            assert_eq!(x.hits, None);
        }
    }
    result
}

fn has_edge(
    result: &top_probe::analyze::AnalysisResult,
    from: u64,
    to: u64,
    kind: XrefKind,
    evidence: Evidence,
) -> bool {
    let at = |id| result.regions[usize::try_from(id).unwrap()].location.start;
    result.xrefs.iter().any(|x| {
        (at(x.from.region), at(x.to.region), x.kind, x.evidence) == (from, to, kind, evidence)
    })
}

#[test]
fn guarded_pc_word_offsets_signed_and_observed_edge_wins() {
    // CMPI.W #1,D0; BHI.S default; ADD.W D0,D0; MOVE.W (PC,D0.W),D1;
    // JMP (PC,D1.W). Table at 16, jump base 22, targets 20 and 24.
    let words = [
        0x0c40, 1, 0x6210, 0xd040, 0x323b, 0x0006, 0x4efb, 0x1008, 0xfffe, 2, 0x4e75, 0x4e75,
        0x4e75,
    ];
    let result = recover(
        &words,
        &[0],
        AnalysisLimits::default(),
        &[(16, 20)],
        &[(12, 20, EdgeKind::Jump)],
    );
    assert!(result.losses.is_empty(), "{result:#?}");
    for start in [16, 18] {
        assert!(result.regions.iter().any(|r| r.location.start == start
            && r.location.end == start + 2
            && r.kind == RegionKind::Table
            && r.evidence == Evidence::TableCandidate));
        assert!(result.regions.iter().any(|r| r.location.start == start
            && r.kind == RegionKind::Data
            && r.evidence == Evidence::Observed));
        assert!(has_edge(
            &result,
            8,
            start,
            XrefKind::Read,
            Evidence::TableCandidate
        ));
    }
    assert!(has_edge(
        &result,
        12,
        24,
        XrefKind::Branch,
        Evidence::TableCandidate
    ));
    assert!(has_edge(
        &result,
        12,
        20,
        XrefKind::Branch,
        Evidence::Observed
    ));
    assert!(!has_edge(
        &result,
        12,
        20,
        XrefKind::Branch,
        Evidence::TableCandidate
    ));
    assert!(
        result
            .xrefs
            .iter()
            .any(|x| x.evidence == Evidence::Observed && x.hits == Some(7))
    );
}

#[test]
fn an_long_offsets_and_pc_pointer_tables_have_different_bases() {
    // LEA 16(PC),A0; ANDI.W #4,D0; MOVE.L (A0,D0.W),D1; JMP (8,A0,D1.L)
    let words = [
        0x41fa, 14, 0x0240, 4, 0x2230, 0, 0x4ef0, 0x1808, 0, 0, 0, 2, 0x4e75, 0x4e75,
    ];
    let result = recover(&words, &[0], AnalysisLimits::default(), &[], &[]);
    assert!(result.losses.is_empty(), "{result:#?}");
    for target in [24, 26] {
        assert!(has_edge(
            &result,
            12,
            target,
            XrefKind::Branch,
            Evidence::TableCandidate
        ));
    }
    // ANDI.W #1,D0; LSL.W #2,D0; MOVEA.L (PC,D0.W),A1; JMP (A1)
    let pointers = [
        0x0240, 1, 0xe548, 0x227b, 4, 0x4ed1, 0, 20, 0, 22, 0x4e75, 0x4e75,
    ];
    let result = recover(&pointers, &[0], AnalysisLimits::default(), &[], &[]);
    assert!(result.losses.is_empty(), "{result:#?}");
    assert_eq!(
        result
            .regions
            .iter()
            .filter(|r| r.kind == RegionKind::Table && r.location.end - r.location.start == 4)
            .count(),
        2
    );
    for target in [20, 22] {
        assert!(has_edge(
            &result,
            10,
            target,
            XrefKind::Branch,
            Evidence::TableCandidate
        ));
    }
}

#[test]
fn table_evidence_requires_a_complete_read_and_matching_observed_transfer() {
    let words = [0x227b, 4, 0x4ed1, 0, 14, 0, 16, 0x4e75, 0x4e75];
    for reads in [&[][..], &[(6, 9)][..], &[(6, 14)][..]] {
        let result = recover(
            &words,
            &[0],
            AnalysisLimits::default(),
            reads,
            &[(4, 14, EdgeKind::Jump)],
        );
        assert!(
            result
                .losses
                .contains_key(&(LossReason::Ambiguous, LossUnit::Xref))
        );
        assert_eq!(
            result
                .regions
                .iter()
                .filter(|r| r.kind == RegionKind::Table)
                .count(),
            usize::from(reads == [(6, 14)])
        );
        assert!(
            !result
                .regions
                .iter()
                .any(|r| r.kind == RegionKind::Code && r.location.start == 16)
        );
    }
}

#[test]
fn bare_indexes_are_not_pointers_and_budget_cannot_expand_a_huge_mask() {
    let words = [0x4efb, 2, 0, 8, 0x4e75];
    let result = recover(&words, &[0], AnalysisLimits::default(), &[], &[]);
    assert_eq!(result.regions.len(), 1);
    assert!(
        result
            .losses
            .contains_key(&(LossReason::Ambiguous, LossUnit::Xref))
    );
    let words = [0x0240, 0x7ffe, 0x4efb, 2, 0x4e75, 0x4e75, 0x4e75];
    let limits = AnalysisLimits {
        max_xrefs: 2,
        ..AnalysisLimits::default()
    };
    let limited = recover(&words, &[0], limits, &[], &[]);
    assert!(limited.stats.hit_xref_limit && limited.stats.truncated);
    assert!(
        limited
            .losses
            .contains_key(&(LossReason::Budget, LossUnit::Xref))
    );
    assert!(limited.xrefs.len() <= 2);
    assert_eq!(limited, recover(&words, &[0], limits, &[], &[]));
}

#[test]
fn jsr_inline_arguments_skip_only_a_proven_return_adjustment() {
    let mut words = [0x4eb8, 10, 0x4e71, 0x4e71, 0x4e75, 0x5897, 0x4e75];
    let result = recover(&words, &[0], AnalysisLimits::default(), &[], &[]);
    assert!(result.losses.is_empty(), "{result:#?}");
    assert!(result.regions.iter().any(|r| r.kind == RegionKind::Data
        && r.evidence == Evidence::TableCandidate
        && r.location.start == 4
        && r.location.end == 8));
    assert!(
        !result
            .regions
            .iter()
            .any(|r| r.kind == RegionKind::Code && (4..8).contains(&r.location.start))
    );
    assert!(has_edge(
        &result,
        0,
        8,
        XrefKind::Fallthrough,
        Evidence::StaticReachable
    ));
    words[5] = 0x5896; // (A6), not (SP)
    let normal = recover(&words, &[0], AnalysisLimits::default(), &[(4, 8)], &[]);
    assert!(has_edge(
        &normal,
        0,
        4,
        XrefKind::Fallthrough,
        Evidence::StaticReachable
    ));
}

#[test]
fn object_callback_installations_match_slot_and_register_without_stale_values() {
    // MOVE.L #18,4(A0); MOVEA.L 4(A0),A1; JSR (A1); RTS
    let mut words = [0x217c, 0, 18, 4, 0x2268, 4, 0x4e91, 0x4e75, 0, 0x4e75];
    let result = recover(&words, &[0], AnalysisLimits::default(), &[], &[]);
    assert!(
        has_edge(
            &result,
            0,
            18,
            XrefKind::Pointer,
            Evidence::CallbackCandidate
        ),
        "{result:#?}"
    );
    assert!(has_edge(
        &result,
        12,
        18,
        XrefKind::Callback,
        Evidence::CallbackCandidate
    ));
    words[5] = 6;
    let mismatch = recover(&words, &[0], AnalysisLimits::default(), &[], &[]);
    assert!(!mismatch.xrefs.iter().any(|x| x.kind == XrefKind::Callback));
    assert!(
        mismatch
            .losses
            .contains_key(&(LossReason::Ambiguous, LossUnit::Xref))
    );
    // LEA 16(PC),A2; MOVE.L A2,-4(A0); MOVEA.L -4(A0),A1; JMP (A1)
    let mut words = [
        0x45fa, 14, 0x214a, 0xfffc, 0x2268, 0xfffc, 0x4ed1, 0, 0x4e75,
    ];
    let result = recover(&words, &[0], AnalysisLimits::default(), &[], &[]);
    assert!(has_edge(
        &result,
        4,
        16,
        XrefKind::Pointer,
        Evidence::CallbackCandidate
    ));
    assert!(has_edge(
        &result,
        12,
        16,
        XrefKind::Callback,
        Evidence::CallbackCandidate
    ));
    words[6] = 0x2240; // MOVEA.L D0,A1 overwrites the loaded pointer
    words[7] = 0x4ed1;
    let clobber = recover(&words, &[0], AnalysisLimits::default(), &[], &[]);
    assert!(!clobber.xrefs.iter().any(|x| x.kind == XrefKind::Callback));
}

#[test]
fn separate_callback_paths_require_an_observed_match_in_either_discovery_order() {
    let words = [0x2268, 4, 0x4ed1, 0x217c, 0, 16, 4, 0x4e75, 0x4e75];
    let run = |roots: &[u64], edges: &[(u64, u64, EdgeKind)]| {
        recover(&words, roots, AnalysisLimits::default(), &[], edges)
    };
    let edges = [(4, 16, EdgeKind::Jump)];
    let result = run(&[6, 0], &edges);
    assert_eq!(result, run(&[0, 6], &edges));
    assert!(has_edge(
        &result,
        6,
        16,
        XrefKind::Pointer,
        Evidence::CallbackCandidate
    ));
    assert!(has_edge(
        &result,
        4,
        16,
        XrefKind::Callback,
        Evidence::CallbackCandidate
    ));
    assert!(has_edge(
        &result,
        4,
        16,
        XrefKind::Branch,
        Evidence::Observed
    ));
    assert!(
        !run(&[0, 6], &[])
            .xrefs
            .iter()
            .any(|x| x.kind == XrefKind::Callback)
    );
}

#[test]
fn later_table_discovery_withdraws_speculative_fallthrough_and_descendants() {
    // The path from zero initially decodes the pointers as ORI instructions.
    // The higher root loads them with a negative PC displacement.
    let words = [
        0x4e71, 0, 24, 0, 26, 0x4e71, 0x4e75, 0x0240, 4, 0x227b, 0x00ee, 0x4ed1, 0x4e75, 0x4e75,
    ];
    let result = recover(&words, &[0, 14], AnalysisLimits::default(), &[], &[]);
    assert!(
        result
            .losses
            .contains_key(&(LossReason::Ambiguous, LossUnit::Region))
    );
    assert!(
        !result
            .regions
            .iter()
            .any(|r| r.kind == RegionKind::Code && (2..14).contains(&r.location.start))
    );
    assert!(has_edge(
        &result,
        18,
        2,
        XrefKind::Read,
        Evidence::TableCandidate
    ));
    assert!(has_edge(
        &result,
        22,
        26,
        XrefKind::Branch,
        Evidence::TableCandidate
    ));
}

#[test]
fn invalid_pointer_does_not_hide_valid_entries_or_escape_a_truncated_window() {
    let words = [0x0240, 4, 0x227b, 4, 0x4ed1, 0, 19, 0, 18, 0x4e75];
    let result = recover(&words, &[0], AnalysisLimits::default(), &[], &[]);
    assert!(
        result
            .losses
            .contains_key(&(LossReason::Ambiguous, LossUnit::Xref))
    );
    assert!(has_edge(
        &result,
        8,
        18,
        XrefKind::Branch,
        Evidence::TableCandidate
    ));
    assert_eq!(
        result
            .regions
            .iter()
            .filter(|r| r.kind == RegionKind::Table)
            .count(),
        2
    );
    let truncated = recover(&words[..8], &[0], AnalysisLimits::default(), &[], &[]);
    assert!(
        truncated
            .losses
            .contains_key(&(LossReason::Ambiguous, LossUnit::Xref))
    );
    assert!(
        !truncated
            .xrefs
            .iter()
            .any(|x| x.evidence == Evidence::TableCandidate)
    );
}

fn z80(bytes: &[u8], roots: &[u64]) -> top_probe::analyze::AnalysisResult {
    recover_bytes(Z80, bytes, roots, AnalysisLimits::default(), &[], &[])
}

fn tables(result: &top_probe::analyze::AnalysisResult) -> Vec<u64> {
    result
        .regions
        .iter()
        .filter(|r| r.kind == RegionKind::Table)
        .map(|r| {
            assert_eq!(r.evidence, Evidence::TableCandidate);
            r.location.start
        })
        .collect()
}

#[test]
fn z80_little_endian_pointer_loads_and_indirect_transfers() {
    for (tail, kind) in [
        (&[0x5e, 0x23, 0x56, 0xeb, 0xe9][..], XrefKind::Branch), // DE, EX DE,HL
        (&[0x7e, 0x23, 0x66, 0x6f, 0xe9], XrefKind::Branch),     // A, H, LD L,A
        (&[0x23, 0x7e, 0x2b, 0x6e, 0x67, 0xe9], XrefKind::Branch), // high first
        (&[0x7e, 0x23, 0x66, 0x6f, 0xe5, 0xc9], XrefKind::Return),
        (
            &[0x5e, 0x23, 0x56, 0xd5, 0xdd, 0xe1, 0xdd, 0xe9],
            XrefKind::Branch,
        ),
    ] {
        // CP 2; JR NC,31; ADD A,A; LD E,A; LD D,0; LD HL,32; ADD HL,DE
        let mut bytes = vec![0xfe, 2, 0x30, 27, 0x87, 0x5f, 0x16, 0, 0x21, 32, 0, 0x19];
        bytes.extend_from_slice(tail);
        let site = bytes.len() as u64 - if tail.ends_with(&[0xdd, 0xe9]) { 2 } else { 1 };
        bytes.resize(0x108, 0xc9);
        bytes[32..36].copy_from_slice(&[1, 1, 7, 1]);
        let result = z80(&bytes, &[0]);
        assert_eq!(tables(&result), [32, 34], "{tail:?}");
        assert!(result.losses.is_empty(), "{:?}", result.losses);
        for to in [0x101, 0x107] {
            assert!(has_edge(&result, site, to, kind, Evidence::TableCandidate));
        }
    }
}

#[test]
fn z80_index_prefixes_signed_displacements_and_mismatches() {
    for prefix in [0xdd, 0xfd] {
        // AND 2 selects byte offsets 0,2. Load L and H through IX/IY-1 and IX/IY.
        let mut bytes = [
            0xe6, 2, 0x5f, 0x16, 0, prefix, 0x21, 21, 0, prefix, 0x19, prefix, 0x6e, 0xff, prefix,
            0x66, 0, 0xe9, 0xc9, 0xc9, 18, 0, 19, 0,
        ];
        let result = z80(&bytes, &[0]);
        assert_eq!(tables(&result), [20, 22]);
        assert!(has_edge(
            &result,
            11,
            20,
            XrefKind::Read,
            Evidence::TableCandidate
        ));
        assert!(has_edge(
            &result,
            17,
            19,
            XrefKind::Branch,
            Evidence::TableCandidate
        ));
        bytes[16] = 1;
        assert!(tables(&z80(&bytes, &[0])).is_empty());
    }
}

#[test]
fn z80_executable_slots_require_the_scaled_address_and_a_fitting_opcode() {
    for (scale, slots, stride) in [
        (&[0x87][..], &[0x18, 6, 0x18, 5][..], 2), // JR from each slot
        (&[0x47, 0x87, 0x80], &[0xc3, 32, 0, 0xc3, 33, 0], 3), // B=A, A+=A, A+=B
        (&[0x87, 0x87], &[0xcd, 32, 0, 0xc9, 0xcd, 33, 0, 0xc9], 4), // CALL, RET
    ] {
        for prefix in [0xdd, 0xfd] {
            let mut bytes = vec![0xe6, 1];
            bytes.extend_from_slice(scale);
            bytes.extend_from_slice(&[
                0x5f, 0x16, 0, prefix, 0x21, 24, 0, prefix, 0x19, prefix, 0xe9,
            ]);
            let site = bytes.len() as u64 - 2;
            bytes.resize(24, 0x76);
            bytes.extend_from_slice(slots);
            bytes.resize(34, 0xc9);
            let result = z80(&bytes, &[0]);
            assert!(result.losses.is_empty());
            assert!(tables(&result).is_empty());
            for i in [0, 1] {
                let slot = 24 + i * stride;
                assert!(has_edge(
                    &result,
                    site,
                    slot,
                    XrefKind::Branch,
                    Evidence::TableCandidate
                ));
                let kind = if stride == 4 {
                    XrefKind::Call
                } else {
                    XrefKind::Branch
                };
                assert!(has_edge(
                    &result,
                    slot,
                    32 + i,
                    kind,
                    Evidence::StaticReachable
                ));
            }
            bytes[24] = if stride == 2 { 0xc3 } else { 0 };
            assert!(
                !z80(&bytes, &[0])
                    .xrefs
                    .iter()
                    .any(|x| x.evidence == Evidence::TableCandidate)
            );
        }
    }
}

#[test]
fn z80_call_and_rst_helpers_consume_distinct_inline_bases() {
    let mut bytes = [0xc9; 64];
    bytes[8..11].copy_from_slice(&[0xc3, 16, 0]); // RST 8 trampoline
    // POP HL; ADD A,A; LD E,A; LD D,0; ADD HL,DE; read pair; EX DE,HL; JP (HL)
    bytes[16..27].copy_from_slice(&[
        0xe1, 0x87, 0x5f, 0x16, 0, 0x19, 0x5e, 0x23, 0x56, 0xeb, 0xe9,
    ]);
    bytes[32..41].copy_from_slice(&[0xe6, 1, 0xcd, 16, 0, 60, 0, 61, 0]);
    bytes[48..55].copy_from_slice(&[0xe6, 1, 0xcf, 62, 0, 63, 0]);
    let result = z80(&bytes, &[48, 32, 8]);
    assert_eq!(result, z80(&bytes, &[8, 32, 48]));
    assert_eq!(tables(&result), [37, 39, 51, 53]);
    assert!(result.losses.is_empty(), "{:?}", result.losses);
    for to in 60..64 {
        assert!(has_edge(
            &result,
            26,
            to,
            XrefKind::Branch,
            Evidence::TableCandidate
        ));
    }
    assert!(!result.regions.iter().any(|r| r.kind == RegionKind::Code
        && ((37..41).contains(&r.location.start) || (51..55).contains(&r.location.start))));
    let capped = recover_bytes(
        Z80,
        &bytes,
        &[32],
        AnalysisLimits {
            max_worklist: 1,
            ..AnalysisLimits::default()
        },
        &[],
        &[],
    );
    assert!(capped.stats.hit_worklist_limit);
    assert!(has_edge(
        &capped,
        34,
        16,
        XrefKind::Call,
        Evidence::StaticReachable
    ));
    assert!(has_edge(
        &capped,
        26,
        60,
        XrefKind::Branch,
        Evidence::TableCandidate
    ));
    bytes[16] = 0xc9; // An ordinary returning helper has ordinary fallthrough.
    let plain = z80(&bytes, &[32]);
    assert!(tables(&plain).is_empty());
    assert!(has_edge(
        &plain,
        34,
        37,
        XrefKind::Fallthrough,
        Evidence::StaticReachable
    ));
}

#[test]
fn z80_no_guard_requires_both_observed_bytes_and_the_exact_transition() {
    let bytes = [
        0x87, 0x5f, 0x16, 0, 0x21, 14, 0, 0x19, 0x5e, 0x23, 0x56, 0xeb, 0xe9, 0, 16, 0, 0xc9, 0xc9,
    ];
    for (end, dest, expected) in [(15, 16, 0), (16, 17, 0), (16, 16, 1)] {
        let result = recover_bytes(
            Z80,
            &bytes,
            &[0, 16],
            AnalysisLimits::default(),
            &[(14, end)],
            &[(12, dest, EdgeKind::Jump)],
        );
        assert_eq!(tables(&result).len(), expected);
        assert!(
            result
                .losses
                .contains_key(&(LossReason::Ambiguous, LossUnit::Xref))
        );
        assert!(has_edge(
            &result,
            12,
            dest,
            XrefKind::Branch,
            Evidence::Observed
        ));
        assert!(result.xrefs.iter().any(|x| x.hits == Some(7)));
        assert!(!has_edge(
            &result,
            12,
            dest,
            XrefKind::Branch,
            Evidence::TableCandidate
        ));
    }
}

#[test]
fn unbounded_scans_report_exhaustion_even_when_all_entries_are_corroborated() {
    // Scale a zero-extended byte in HL, so even index 255 fits.
    let mut bytes = vec![
        0x6f, 0x26, 0, 0x29, 0x11, 16, 0, 0x19, 0x5e, 0x23, 0x56, 0xeb, 0xe9, 0, 0, 0,
    ];
    for _ in 0..256 {
        bytes.extend_from_slice(&528u16.to_le_bytes());
    }
    bytes.push(0xc9);
    let z = recover_bytes(
        Z80,
        &bytes,
        &[0],
        AnalysisLimits::default(),
        &[(16, 528)],
        &[(12, 528, EdgeKind::Jump)],
    );
    let mut words = vec![0x227b, 4, 0x4ed1];
    for _ in 0..256 {
        words.extend_from_slice(&[0, 1030]);
    }
    words.push(0x4e75);
    let m = recover(
        &words,
        &[0],
        AnalysisLimits::default(),
        &[(6, 1030)],
        &[(4, 1030, EdgeKind::Jump)],
    );
    for result in [z, m] {
        assert_eq!(tables(&result).len(), 256);
        assert!(result.stats.truncated && result.stats.hit_xref_limit);
        assert_eq!(
            result.losses.get(&(LossReason::Budget, LossUnit::Xref)),
            Some(&1)
        );
    }
}

#[test]
fn z80_table_protection_withdraws_earlier_code_but_preserves_roots() {
    // At 0, NOP falls into the table at 1 before the dispatch at 16 is seen.
    // The first entry decodes as JR NZ, reaching a bogus LD HL and its successor.
    let mut bytes = vec![0x76; 40];
    bytes[..6].copy_from_slice(&[0, 0x20, 0, 0x21, 0, 0x76]);
    bytes[16..30].copy_from_slice(&[
        0xe6, 2, 0x5f, 0x16, 0, 0x21, 1, 0, 0x19, 0x5e, 0x23, 0x56, 0xeb, 0xe9,
    ]);
    let result = z80(&bytes, &[0, 16]);
    assert_eq!(tables(&result), [1, 3]);
    assert!(
        !result
            .regions
            .iter()
            .any(|r| r.kind == RegionKind::Code && (1..=6).contains(&r.location.start))
    );
    let rooted = z80(&bytes, &[0, 1, 16]);
    assert_eq!(tables(&rooted), [1, 3]);
    assert!(
        rooted
            .regions
            .iter()
            .any(|r| r.location.start == 1 && r.evidence == Evidence::User)
    );
}

#[test]
fn z80_partial_ambiguous_and_different_revision_mappings_do_not_supply_entries() {
    let mut bytes = [0x76; 48];
    bytes[..14].copy_from_slice(&[
        0xe6, 2, 0x5f, 0x16, 0, 0x21, 16, 0, 0x19, 0x5e, 0x23, 0x56, 0xeb, 0xe9,
    ]);
    bytes[16..20].copy_from_slice(&[22, 0, 24, 0]);
    let window =
        |rev, start, len, physical| flat_window(Z80_ID, ROM_ID, 1, Some(rev), start, len, physical);
    let run = |windows: &[MappingWindow]| {
        analyze(&AnalysisInput {
            producers: &[Z80],
            stores: &[StoreDescriptor {
                id: ROM_ID,
                name: "fixture",
                byte_len: 48,
            }],
            planes: &[EvidencePlane {
                producer: Z80_ID,
                store: ROM_ID,
            }],
            images: &[image(ROM_ID, 1, &bytes, &[])],
            windows,
            observed_claims: &[],
            observed_edges: &[],
            seeds: &[Seed {
                producer: Z80_ID,
                store: ROM_ID,
                generation: 1,
                offset: 0,
                logical: None,
                provenance: SeedProvenance::User,
            }],
            seed_filter: None,
            limits: AnalysisLimits::default(),
        })
    };
    for windows in [
        vec![window(1, 0, 19, 0)],
        vec![window(1, 0, 16, 0), window(2, 16, 16, 16)],
        vec![window(1, 0, 32, 0), window(1, 17, 1, 40)],
    ] {
        let result = run(&windows);
        assert!(tables(&result).is_empty());
        assert!(!result.losses.is_empty());
    }
    let conflict = run(&[window(1, 0, 32, 0), window(1, 22, 1, 40)]);
    assert_eq!(tables(&conflict), [16, 18]);
    assert!(!has_edge(
        &conflict,
        13,
        22,
        XrefKind::Branch,
        Evidence::TableCandidate
    ));
    assert!(has_edge(
        &conflict,
        13,
        24,
        XrefKind::Branch,
        Evidence::TableCandidate
    ));
    let qualified = run(&[window(1, 0, 16, 0), window(1, 16, 16, 16)]);
    assert_eq!(tables(&qualified), [16, 18]);
    assert!(has_edge(
        &qualified,
        13,
        22,
        XrefKind::Branch,
        Evidence::TableCandidate
    ));
}

#[test]
fn z80_wrong_guards_clobbers_and_wrapping_scales_fail_closed() {
    for guard in [
        &[0xfe, 2, 0x38, 28][..], // JR C rejects the in-range indexes
        &[0xfe, 2, 0x3c, 0xd0],   // INC A between CP and RET NC
        &[0xfe, 129, 0xd0],       // doubling may overflow A
        &[0xe6, 5],               // sparse mask
        &[0xe6, 1, 0xd3, 0],      // OUT might switch banks
    ] {
        let mut bytes = guard.to_vec();
        bytes.extend_from_slice(&[
            0x87, 0x5f, 0x16, 0, 0x21, 24, 0, 0x19, 0x5e, 0x23, 0x56, 0xeb, 0xe9,
        ]);
        bytes.resize(24, 0x76);
        bytes.extend_from_slice(&[30, 0, 31, 0]);
        bytes.resize(320, 0xc9);
        let result = z80(&bytes, &[0]);
        assert!(tables(&result).is_empty(), "{guard:?}");
        assert!(!result.losses.is_empty());
    }
}

#[test]
fn z80_scaled_end_guard_and_caller_prepared_offset() {
    // ADD A,A; CP 4; RET NC; LD E,A; LD D,0; CALL 16. The helper
    // consumes the caller's offset and popped return PC.
    let bytes = [
        0x87, 0xfe, 4, 0xd0, 0x5f, 0x16, 0, 0xcd, 16, 0, 14, 0, 15, 0, 0xc9, 0xc9, 0xe1, 0x19,
        0x7e, 0x23, 0x66, 0x6f, 0xe9,
    ];
    let result = z80(&bytes, &[0]);
    assert!(result.losses.is_empty(), "{:?}", result.losses);
    assert_eq!(tables(&result), [10, 12]);
    assert!(has_edge(
        &result,
        22,
        14,
        XrefKind::Branch,
        Evidence::TableCandidate
    ));
    assert!(has_edge(
        &result,
        22,
        15,
        XrefKind::Branch,
        Evidence::TableCandidate
    ));
}

#[test]
fn sparse_decoding_needs_a_whole_window_inside_one_generation() {
    use top_probe::analyze::{ObservedExtents, analyze_with_extents};

    let pc = 0x1f_ff00;
    let pieces = ObservedExtents::from([
        ((RAM_ID, 1), (pc, &[0x4e, 0xf9][..])), // JMP missing its pointer
        ((RAM_ID, 2), (pc, &[0x70, 1, 0x4e, 0x75][..])), // MOVEQ, RTS
        ((RAM_ID, 3), (pc + 2, &[0, 0, 2, 0][..])), // never a continuation
    ]);
    let run = |generation, len| {
        let w = flat_window(M68K_ID, RAM_ID, generation, Some(1), pc, len, pc);
        analyze_with_extents(
            &AnalysisInput {
                producers: &[M68K],
                stores: &[StoreDescriptor {
                    id: RAM_ID,
                    name: "Program RAM",
                    byte_len: 0x20_0000,
                }],
                planes: &[EvidencePlane {
                    producer: M68K_ID,
                    store: RAM_ID,
                }],
                images: &[],
                windows: &[w],
                observed_claims: &[ObservedClaim {
                    producer: M68K_ID,
                    store: RAM_ID,
                    generation,
                    start: pc,
                    end: pc + 1,
                    logical: w.logical_alias(pc),
                    kind: ObservedClaimKind::Opcode,
                    hits: Some(1),
                }],
                seeds: &[],
                observed_edges: &[],
                seed_filter: None,
                limits: AnalysisLimits::default(),
            },
            &pieces,
            true,
        )
    };
    assert_eq!(run(1, 2).stats.instructions_decoded, 0);
    assert_eq!(run(1, 6).stats.instructions_decoded, 0);
    assert_eq!(run(2, 6).stats.instructions_decoded, 0);
    let full = run(2, 4);
    assert_eq!(full.stats.instructions_decoded, 2);
    assert!(
        full.regions
            .iter()
            .all(|r| r.location.generation == 2 && r.location.end <= pc + 4)
    );
    assert!(
        full.regions
            .iter()
            .any(|r| r.location.start == pc + 2 && r.evidence == Evidence::StaticReachable)
    );
}

#[test]
fn an_isolated_installation_keeps_its_branch_targets() {
    use top_probe::analyze::{ObservedExtents, analyze_with_extents};

    let pc = 0x1000;
    let pieces = ObservedExtents::from([
        ((RAM_ID, 1), (pc, &[0x60, 2][..])), // BRA.S pc+4
        ((RAM_ID, 2), (pc + 4, &[0x4e, 0x75][..])),
    ]);
    let windows = [
        flat_window(M68K_ID, RAM_ID, 1, Some(1), pc, 2, pc),
        flat_window(M68K_ID, RAM_ID, 2, Some(1), pc + 4, 2, pc + 4),
    ];
    let run = |isolated| {
        analyze_with_extents(
            &AnalysisInput {
                producers: &[M68K],
                stores: &[StoreDescriptor {
                    id: RAM_ID,
                    name: "Program RAM",
                    byte_len: 0x2000,
                }],
                planes: &[EvidencePlane {
                    producer: M68K_ID,
                    store: RAM_ID,
                }],
                images: &[],
                windows: &windows,
                observed_claims: &[ObservedClaim {
                    producer: M68K_ID,
                    store: RAM_ID,
                    generation: 1,
                    start: pc,
                    end: pc + 1,
                    logical: windows[0].logical_alias(pc),
                    kind: ObservedClaimKind::Opcode,
                    hits: Some(1),
                }],
                seeds: &[],
                observed_edges: &[],
                seed_filter: None,
                limits: AnalysisLimits::default(),
            },
            &pieces,
            isolated,
        )
    };
    let shared = run(false);
    assert_eq!(shared.stats.instructions_decoded, 2);
    assert_eq!(shared.xrefs.len(), 1);
    let isolated = run(true);
    assert_eq!(isolated.stats.instructions_decoded, 1);
    assert!(isolated.xrefs.is_empty());
    assert_eq!(isolated.losses[&(LossReason::Unmapped, LossUnit::Xref)], 1);
}
