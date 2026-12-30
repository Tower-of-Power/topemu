// SPDX-License-Identifier: MPL-2.0
//! Synthetic 68000 worklist and byte-level VDP provenance through the YAML exporter.

use std::{num::NonZeroU8, sync::Arc};

use top_host_api::{
    AddressSpace, CdlFlags, DmaDestSpace, DmaKind, MdDmaLane, MdDmaProvenance, MdDmaRecord,
    MdVdpAsset, MdWorkRamStage, SourceId, Time,
    evidence::{
        ContinuitySegment, EvidenceImage, EvidencePlane, PhysicalSpan, ProducerDescriptor,
        ProducerId, ProducerKind, StoreDescriptor, StoreId,
    },
    provenance::{
        ProvenanceCounters, TransferContext, TransferKind, TransferRange, TransferRecord,
    },
};
use top_probe::{
    analyze::{
        AnalysisInput, AnalysisLimits, AnalysisResult, MappingWindow, Seed, SeedProvenance, analyze,
    },
    sega2asm::Project,
};

const MAIN: ProducerId = ProducerId(1);
const ROM: StoreId = StoreId(2);
const SIZE: usize = 0x300;

fn cartridge() -> EvidenceImage {
    let mut bytes = vec![0; SIZE];
    bytes[..4].copy_from_slice(&0x00ff_fff0_u32.to_be_bytes());
    bytes[4..8].copy_from_slice(&0x200_u32.to_be_bytes());
    bytes[0x78..0x7c].copy_from_slice(&0x220_u32.to_be_bytes());
    bytes[0x100..0x104].copy_from_slice(b"SEGA");
    bytes[0x150..0x15a].copy_from_slice(b"A\n---\n# \"B");
    bytes[0x1f0] = b'E';
    // BSR $220, mask D0 to 0 or 2, read a signed word from $214+D0,
    // jump to $214+D1. Two table entries lead to distinct RTS instructions.
    let words = [
        0x611e_u16, 0x0240, 2, 0x323b, 12, 0x4efb, 0x1008, 0, 0, 0, 4, 6, 0x4e75, 0x4e75,
    ];
    for (word, pair) in words.iter().zip(bytes[0x200..].chunks_exact_mut(2)) {
        pair.copy_from_slice(&word.to_be_bytes());
    }
    bytes[0x220..0x222].copy_from_slice(&0x4e75_u16.to_be_bytes());
    EvidenceImage {
        store: ROM,
        generation: 2,
        writable: false,
        bytes: bytes.into(),
        labels: Arc::from([
            (0x200, "Entry".into()),
            (
                0x220,
                "go: #\"\\\r\n---\nsegments:\0\u{85}\u{2028}\u{2029}🎮".into(),
            ),
        ]),
    }
}

fn graph(image: &EvidenceImage) -> AnalysisResult {
    let size = image.bytes.len() as u64;
    let window = MappingWindow {
        producer: MAIN,
        store: ROM,
        generation: 2,
        mapping_revision: Some(0),
        logical_start: 0,
        logical_end: size,
        physical_start: 0,
        unit: NonZeroU8::MIN,
    };
    analyze(&AnalysisInput {
        producers: &[ProducerDescriptor {
            id: MAIN,
            name: "Main",
            kind: ProducerKind::Cpu { isa: "m68000" },
            source: Some(SourceId(1)),
            space: AddressSpace(0),
            unit: NonZeroU8::MIN,
        }],
        stores: &[StoreDescriptor {
            id: ROM,
            name: "Cartridge",
            byte_len: size,
        }],
        planes: &[EvidencePlane {
            producer: MAIN,
            store: ROM,
        }],
        images: std::slice::from_ref(image),
        windows: &[window],
        observed_claims: &[],
        observed_edges: &[],
        seeds: &[Seed {
            producer: MAIN,
            store: ROM,
            generation: 2,
            offset: 0x200,
            logical: window.logical_alias(0x200),
            provenance: SeedProvenance::User,
        }],
        seed_filter: None,
        limits: AnalysisLimits::default(),
    })
}

fn dma(start: u64, asset: MdVdpAsset) -> MdDmaRecord {
    let (target, store) = match asset {
        MdVdpAsset::Palette { .. } => (DmaDestSpace::Cram, StoreId(6)),
        MdVdpAsset::VerticalScroll { .. } => (DmaDestSpace::Vsram, StoreId(7)),
        MdVdpAsset::Vram { .. } | MdVdpAsset::Unclassified => (DmaDestSpace::Vram, StoreId(5)),
    };
    let byte = |store, at| TransferRange {
        span: PhysicalSpan {
            store,
            start: at,
            end: at + 1,
        },
        generation: None,
        logical: None,
    };
    MdDmaRecord {
        transfer: TransferRecord {
            seq: start,
            segment: ContinuitySegment(1),
            at: Time::md(start),
            producer: ProducerId(3),
            kind: TransferKind::DmaCopy,
            source: Some(byte(ROM, start)),
            destination: byte(store, 0),
            context: TransferContext::default(),
        },
        kind: DmaKind::Bus,
        target,
        asset,
        staging: None,
        started_at: Time::md(1),
        source_start: None,
        destination_start: 0,
        increment: 2,
        length_beats: 1,
        beat: 0,
        source_address: None,
        bank: None,
        bus_time: Some(Time::md(2)),
        lane: MdDmaLane::High,
        lanes: 3,
        rollover_64k: false,
        rollover_128k: false,
    }
}

fn history() -> MdDmaProvenance {
    let palette = MdVdpAsset::Palette { entry: 0 };
    let tables = MdVdpAsset::Vram {
        plane_a: Some(0),
        plane_b: Some(0),
        window: Some(0),
        sprite: Some(0),
        hscroll_word: Some(0),
        tile: Some(0),
        tile_bytes: 32,
        wide: false,
        h40: false,
        planes_known: true,
    };
    let mut staged = dma(0x290, palette);
    staged.staging = Some(MdWorkRamStage {
        writer_seq: Some(8),
    });
    staged.transfer.source.as_mut().unwrap().span.store = StoreId(3);
    let mut other = dma(0x280, palette);
    other.transfer.source.as_mut().unwrap().span.store = StoreId(8);
    MdDmaProvenance {
        segment: ContinuitySegment(1),
        cut: Time::md(1000),
        counters: ProvenanceCounters {
            evicted: 1,
            ..ProvenanceCounters::default()
        },
        records: vec![
            dma(0x201, palette),
            dma(0x240, palette),
            dma(0x241, palette),
            dma(0x250, tables),
            dma(0x260, MdVdpAsset::VerticalScroll { word: 0 }),
            other,
            staged,
        ],
    }
}

fn assert_partition(yaml: &str) {
    let mut end = 0;
    let (_, body) = yaml.split_once("\nsegments:\n").unwrap();
    for segment in body.split("  - name: ").skip(1) {
        let mut lines = segment.lines();
        let name = lines.next().unwrap();
        assert!(name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
        let kind = lines.next().unwrap().strip_prefix("    type: ").unwrap();
        assert!(matches!(kind, "header" | "m68k" | "bin"));
        assert_eq!(kind == "header", end == 0);
        let mut read = |key| {
            usize::from_str_radix(lines.next().unwrap().strip_prefix(key).unwrap(), 16).unwrap()
        };
        let start = read("    start: 0x");
        assert_eq!(start, end);
        end = read("    end: 0x");
        assert!(end > start);
    }
    assert_eq!(end, SIZE);
}

#[test]
fn analyzed_cartridge_keeps_candidates_and_escapes_all_free_text() {
    let image = cartridge();
    let mut analysis = graph(&image);
    let mut dma_log = history();
    let flags = [(0x214, CdlFlags::DATA_READ), (0x270, CdlFlags::DATA_READ)];
    let render = |analysis: &AnalysisResult, history: &MdDmaProvenance, claims| {
        Project {
            image: &image,
            cpu: MAIN,
            analysis: Some(analysis),
            dma: Some(history),
        }
        .yaml(claims)
        .unwrap()
    };
    let yaml = render(&analysis, &dma_log, flags);
    assert_eq!(yaml, render(&analysis, &dma_log, flags));
    analysis.regions.reverse();
    analysis.xrefs.reverse();
    dma_log.records.reverse();
    assert_eq!(yaml, render(&analysis, &dma_log, [flags[1], flags[0]]));
    assert_partition(&yaml);
    assert!(yaml.starts_with("name: cartridge\noptions:\n  platform: genesis\n  region: pal\n"));
    assert_eq!(yaml.lines().filter(|line| *line == "segments:").count(), 1);
    assert!(yaml.is_ascii());
    assert!(!yaml.contains("\n---"));
    assert!(yaml.contains("# overseas: \"A\\n---\\n# \\\"B\""));
    assert!(
        yaml.contains("go: #\\\"\\\\\\r\\n---\\nsegments:\\u0000\\u0085\\u2028\\u2029\\U0001f3ae")
    );
    assert!(yaml.contains("initial_ssp: 0x00fffff0"));
    assert!(yaml.contains("reset_pc: 0x00000200"));
    assert!(yaml.contains("0x000078 vector: 0x00000220"));
    assert!(yaml.contains("function candidate 0x000220"));
    assert!(yaml.contains("label: loc_000220_go"));
    assert!(yaml.contains("inferred_code"));
    assert!(yaml.contains("overlap: data, jump_table_candidate"));
    assert!(yaml.contains("# DMA 0x000240 -> cram 0x000000"));
    assert!(yaml.contains("0x000240..0x000242 palette"));
    assert!(yaml.contains("overlap: hscroll, plane_a, plane_b, sprite, tile_candidate, window"));
    assert!(yaml.contains("0x000260..0x000261 vscroll"));
    assert!(yaml.contains("work_ram_staged=1 other=1"));
    assert!(yaml.contains("evicted=1"));
    assert!(!yaml.contains("0x000280") && !yaml.contains("0x000290"));
}

#[test]
fn cdl_only_preserves_the_header_and_does_not_split_code_on_data() {
    let image = cartridge();
    let project = Project {
        image: &image,
        cpu: MAIN,
        analysis: None,
        dma: None,
    };
    let yaml = project
        .yaml([
            (4, CdlFlags::CODE),
            (0x200, CdlFlags::CODE),
            (0x201, CdlFlags::OPERAND | CdlFlags::DATA_READ),
            (0x202, CdlFlags::CODE),
            (0x203, CdlFlags::OPERAND),
            (0x221, CdlFlags::OPERAND),
        ])
        .unwrap();
    assert_partition(&yaml);
    assert!(yaml.contains("type: header\n    start: 0x000000\n    end: 0x000200"));
    assert!(yaml.contains("type: m68k\n    start: 0x000200\n    end: 0x000204"));
    assert!(yaml.contains("overlap: code, data"));
    assert!(yaml.contains("Unaligned code"));
    assert!(yaml.contains("DMA history unavailable"));
    assert!(yaml.contains("label: loc_000200_Entry"));
    assert!(!yaml.contains("label: loc_000220"));
    assert!(project.yaml([(SIZE as u64, CdlFlags::CODE)]).is_err());
    let mut invalid = image;
    invalid.bytes = Arc::from([0; 511]);
    assert!(
        Project {
            image: &invalid,
            cpu: MAIN,
            analysis: None,
            dma: None
        }
        .yaml([])
        .is_err()
    );
}

#[test]
fn minimal_project_matches_the_yaml_schema_with_relative_hints() {
    let image = EvidenceImage {
        store: ROM,
        generation: 2,
        writable: false,
        bytes: Arc::from([0; 0x205]),
        labels: Arc::from([(0x202, "Second".into())]),
    };
    let project = Project {
        image: &image,
        cpu: MAIN,
        analysis: None,
        dma: None,
    };
    let yaml = project
        .yaml([
            (0x200, CdlFlags::CODE),
            (0x201, CdlFlags::OPERAND),
            (0x202, CdlFlags::CODE),
            (0x203, CdlFlags::OPERAND),
        ])
        .unwrap();
    let expected = r#"name: cartridge
options:
  platform: genesis
  region: ntsc  # Mixed or unknown territory. Check before splitting.
  basename: cartridge
  base_path: ./out
  target_path: ./cartridge.bin
  header_output: true

# system: ""
# domestic: ""
# overseas: ""
# product: ""
# territory: ""
# declared ROM: 0x00000000..=0x00000000, checksum: 0x0000
# Vector values are bus addresses, not physical file offsets.
# 0x000000 initial_ssp: 0x00000000
# 0x000004 reset_pc: 0x00000000
# DMA history unavailable at this cut.
# symbol 0x000202: "Second"
# Physical offsets. Header takes precedence, then code, then binary.
segments:
  # 0x000000..0x000200 header
  - name: header
    type: header
    start: 0x000000
    end: 0x000200
  # 0x000200..0x000204 code
  - name: code_000200
    type: m68k
    start: 0x000200
    end: 0x000204
    hints:
      - offset: 0x000002
        type: code
        length: 2
        label: loc_000202_Second
  - name: raw_000204
    type: bin
    start: 0x000204
    end: 0x000205
"#;
    assert_eq!(yaml, expected);
}
