// SPDX-License-Identifier: MPL-2.0
//! End-to-end MCP tests for bounded ordered transfer and writer provenance
//! (`provenance.control`, `provenance.query`, `provenance.chain`).

use std::num::NonZeroU8;

use serde_json::{Value, json};
use top_core::ngcd::NgcdTimebase;
use top_host_api::{
    AddressSpace, SourceId, Time,
    evidence::{
        EvidencePlane, EvidenceView, PhysicalSpan, ProducerDescriptor, ProducerId, ProducerKind,
        StoreDescriptor, StoreId,
    },
    provenance::{GenerationId, TransferContext, TransferInput, TransferKind, TransferRange},
};
use top_session::{ProvenanceRecorder, ProvenanceSlot};

use super::{Fake, LoadRequest, Machine, Opener, Result, Server, call, open};

const CPU: ProducerId = ProducerId(7);
const DMA: ProducerId = ProducerId(30);
const ROM: StoreId = StoreId(1);
const WRAM: StoreId = StoreId(2);
const VRAM: StoreId = StoreId(3);

const PRODUCERS: [ProducerDescriptor; 2] = [
    ProducerDescriptor {
        id: CPU,
        name: "main_cpu",
        kind: ProducerKind::Cpu { isa: "test16" },
        source: Some(SourceId(1)),
        space: AddressSpace(0),
        unit: NonZeroU8::MIN,
    },
    ProducerDescriptor {
        id: DMA,
        name: "dma0",
        kind: ProducerKind::Dma,
        source: None,
        space: AddressSpace(1),
        unit: NonZeroU8::new(2).unwrap(),
    },
];

const STORES: [StoreDescriptor; 3] = [
    StoreDescriptor {
        id: ROM,
        name: "rom",
        byte_len: u64::MAX,
    },
    StoreDescriptor {
        id: WRAM,
        name: "wram",
        byte_len: 4096,
    },
    StoreDescriptor {
        id: VRAM,
        name: "vram",
        byte_len: 1024,
    },
];

const PLANES: [EvidencePlane; 3] = [
    EvidencePlane {
        producer: CPU,
        store: WRAM,
    },
    EvidencePlane {
        producer: CPU,
        store: VRAM,
    },
    EvidencePlane {
        producer: DMA,
        store: WRAM,
    },
];

fn dictionary() -> EvidenceView<'static> {
    EvidenceView::new(&PRODUCERS, &STORES, &PLANES, &[], 0).unwrap()
}

struct ProvenanceOpener {
    refused: bool,
}

impl Opener for ProvenanceOpener {
    fn open(&mut self, _: &LoadRequest) -> Result<Box<dyn Machine>> {
        let mut fake = Fake::new();
        let mut slot = ProvenanceSlot::new(dictionary(), Time::ngcd(0)).unwrap();
        if self.refused {
            slot.set_refused(true);
        }
        fake.provenance = Some(slot);
        Ok(Box::new(fake))
    }
}

fn open_provenance(refused: bool) -> Server {
    let mut server = Server::new(Box::new(ProvenanceOpener { refused }));
    call(
        &mut server,
        "session.load_rom",
        json!({"path": "synthetic"}),
    )
    .unwrap();
    server
}

struct ScriptedMachine {
    fake: Fake,
    stage: u8,
}

impl ScriptedMachine {
    fn new() -> Self {
        let mut fake = Fake::new();
        fake.provenance = Some(ProvenanceSlot::new(dictionary(), Time::ngcd(0)).unwrap());
        Self { fake, stage: 0 }
    }
}

impl Machine for ScriptedMachine {
    fn info(&self) -> crate::MachineInfo {
        self.fake.info()
    }

    fn cut(&self) -> Time {
        self.fake
            .provenance
            .as_ref()
            .map_or_else(|| self.fake.cut(), ProvenanceSlot::cut)
    }

    fn run_field(&mut self) -> Result<Option<top_host_api::StopReason>> {
        self.stage += 1;
        let clock = NgcdTimebase;
        if let Some(slot) = self.fake.provenance.as_mut() {
            let from = slot.cut();
            let until = Time::ngcd(from.edge + 100);
            let segment = slot.recorder().map(ProvenanceRecorder::segment);
            if let Some(mut pass) = slot.begin(from, &clock).unwrap() {
                let seg = segment.expect("active recorder has continuity segment");
                let occ = |ordinal| {
                    Some(GenerationId {
                        segment: seg,
                        ordinal,
                    })
                };
                match self.stage {
                    1 => {
                        // Wide u64 ROM source (> 2^53) -> WRAM [0x200, 0x210) gen 2
                        pass.observe(TransferInput {
                            at: Time::ngcd(from.edge + 10),
                            producer: DMA,
                            kind: TransferKind::DmaCopy,
                            source: Some(TransferRange {
                                span: PhysicalSpan {
                                    store: ROM,
                                    start: u64::MAX - 32,
                                    end: u64::MAX - 16,
                                },
                                generation: occ(1),
                                logical: Some(u64::MAX - 32),
                            }),
                            destination: TransferRange {
                                span: PhysicalSpan {
                                    store: WRAM,
                                    start: 0x200,
                                    end: 0x210,
                                },
                                generation: occ(2),
                                logical: Some(0x200),
                            },
                            context: TransferContext {
                                channel: Some(0),
                                ..TransferContext::default()
                            },
                        })
                        .unwrap();
                        // WRAM [0x204, 0x208) gen 2 -> VRAM [0x40, 0x44) gen 3
                        pass.observe(TransferInput {
                            at: Time::ngcd(from.edge + 20),
                            producer: CPU,
                            kind: TransferKind::CpuWrite,
                            source: Some(TransferRange {
                                span: PhysicalSpan {
                                    store: WRAM,
                                    start: 0x204,
                                    end: 0x208,
                                },
                                generation: occ(2),
                                logical: Some(0x204),
                            }),
                            destination: TransferRange {
                                span: PhysicalSpan {
                                    store: VRAM,
                                    start: 0x40,
                                    end: 0x44,
                                },
                                generation: occ(3),
                                logical: Some(0x40),
                            },
                            context: TransferContext {
                                pc: Some(0x8000),
                                ..TransferContext::default()
                            },
                        })
                        .unwrap();
                        // Overwrite VRAM [0x40, 0x42) with immediate CPU write gen 4
                        pass.observe(TransferInput {
                            at: Time::ngcd(from.edge + 30),
                            producer: CPU,
                            kind: TransferKind::CpuWrite,
                            source: None,
                            destination: TransferRange {
                                span: PhysicalSpan {
                                    store: VRAM,
                                    start: 0x40,
                                    end: 0x42,
                                },
                                generation: occ(4),
                                logical: Some(0x40),
                            },
                            context: TransferContext {
                                pc: Some(0x8004),
                                ..TransferContext::default()
                            },
                        })
                        .unwrap();
                    }
                    _ => {
                        pass.observe(TransferInput {
                            at: Time::ngcd(from.edge + 10),
                            producer: CPU,
                            kind: TransferKind::CpuWrite,
                            source: None,
                            destination: TransferRange {
                                span: PhysicalSpan {
                                    store: WRAM,
                                    start: 0x10,
                                    end: 0x14,
                                },
                                generation: occ(10 + u64::from(self.stage)),
                                logical: Some(0x10),
                            },
                            context: TransferContext {
                                pc: Some(0x9000 + u64::from(self.stage)),
                                ..TransferContext::default()
                            },
                        })
                        .unwrap();
                    }
                }
                pass.retain(until).unwrap();
            } else {
                slot.advance_disabled_cut(until);
            }
        }
        Ok(None)
    }

    fn input(&mut self, event: top_host_api::HostEvent) -> Result<()> {
        self.fake.input(event)
    }

    fn probe(&mut self, operation: crate::ProbeOperation) -> Result<()> {
        self.fake.probe(operation)
    }

    fn picture(&mut self) -> Result<crate::Picture> {
        self.fake.picture()
    }

    fn save_state(&mut self) -> Result<Vec<u8>> {
        self.fake.save_state()
    }

    fn load_state(&mut self, state: Vec<u8>) -> Result<()> {
        self.fake.load_state(state)
    }
}

struct ScriptedOpener;

impl Opener for ScriptedOpener {
    fn open(&mut self, _: &LoadRequest) -> Result<Box<dyn Machine>> {
        Ok(Box::new(ScriptedMachine::new()))
    }
}

fn open_scripted() -> Server {
    let mut server = Server::new(Box::new(ScriptedOpener));
    call(
        &mut server,
        "session.load_rom",
        json!({"path": "synthetic"}),
    )
    .unwrap();
    server
}

#[test]
fn provenance_tools_refuse_unsupported_and_disabled_sessions() {
    let mut legacy = open();
    for (tool, args) in [
        ("provenance.control", json!({})),
        ("provenance.query", json!({})),
        (
            "provenance.chain",
            json!({"store": 2, "start": "0", "end": "4"}),
        ),
    ] {
        assert!(call(&mut legacy, tool, args).is_err());
    }

    let mut server = open_provenance(false);
    let status = call(&mut server, "provenance.control", json!({})).unwrap();
    assert_eq!(status["enabled"], false);
    assert_eq!(status["retained"], "0");
    assert!(status["counters"].is_null());

    assert!(call(&mut server, "provenance.query", json!({})).is_err());
    assert!(
        call(
            &mut server,
            "provenance.chain",
            json!({"store": 2, "start": "0", "end": "4"})
        )
        .is_err()
    );
    assert!(
        call(
            &mut server,
            "provenance.control",
            json!({"action": "clear"})
        )
        .unwrap_err()
        .contains("disabled")
    );
    assert!(
        call(
            &mut server,
            "provenance.control",
            json!({"action": "status", "capacity": 8})
        )
        .is_err()
    );
    assert!(
        call(
            &mut server,
            "provenance.control",
            json!({"action": "bogus"})
        )
        .is_err()
    );
}

#[test]
fn provenance_query_pagination_filters_and_wide_decimal_strings() {
    let mut server = open_scripted();
    let enabled = call(
        &mut server,
        "provenance.control",
        json!({"action": "enable", "capacity": 8}),
    )
    .unwrap();
    assert_eq!(enabled["enabled"], true);
    assert_eq!(enabled["capacity"], "8");
    assert_eq!(enabled["segment"], "1");

    call(&mut server, "run.step_frames", json!({"frames": 1})).unwrap();

    // Full query checks wide u64 decimal strings (> 2^53) and dictionary projection.
    let all = call(&mut server, "provenance.query", json!({})).unwrap();
    assert_eq!(all["schema"], "topemu.provenance/1");
    assert_eq!(all["segment"], "1");
    assert_eq!(all["counters"]["retained"], "3");
    assert_eq!(all["counters"]["truncated"], false);
    assert_eq!(all["page"]["matched"], "3");
    assert_eq!(all["page"]["returned"], "3");
    assert!(all["page"].get("next").is_none());
    assert_eq!(
        all["records"][0]["source"]["start"],
        (u64::MAX - 32).to_string()
    );
    assert_eq!(
        all["records"][0]["source"]["end"],
        (u64::MAX - 16).to_string()
    );
    assert_eq!(all["records"][0]["kind"], "dma_copy");
    assert_eq!(all["records"][1]["context"]["pc"], "32768");

    // Paginate 1 record at a time using page.next.
    let mut collected = Vec::new();
    let mut from = Value::from(0);
    loop {
        let page = call(
            &mut server,
            "provenance.query",
            json!({"from": from, "limit": 1}),
        )
        .unwrap();
        collected.extend(page["records"].as_array().unwrap().iter().cloned());
        match page["page"].get("next") {
            Some(next) => from = next.clone(),
            None => break,
        }
    }
    assert_eq!(collected, *all["records"].as_array().unwrap());

    // Reverse order and filter by destination store, range, and generation.
    let newest = call(
        &mut server,
        "provenance.query",
        json!({"order": "newest_first", "filter": {"destination_store": 3}}),
    )
    .unwrap();
    assert_eq!(newest["records"][0]["seq"], "2");
    assert_eq!(newest["records"][1]["seq"], "1");

    let by_gen = call(
        &mut server,
        "provenance.query",
        json!({
            "filter": {
                "destination_store": 3,
                "destination_start": "64",
                "destination_end": "66",
                "destination_segment": "1",
                "destination_ordinal": "3"
            }
        }),
    )
    .unwrap();
    assert_eq!(by_gen["page"]["matched"], "1");
    assert_eq!(by_gen["records"][0]["seq"], "1");

    // Error paths: offset past matched, bad order, malformed filters.
    for bad_args in [
        json!({"from": 4}),
        json!({"order": "random"}),
        json!({"filter": {"unknown_key": 1}}),
        json!({"filter": {"destination_start": "0", "destination_end": "4"}}),
        json!({"filter": {"destination_store": 3, "destination_start": "4", "destination_end": "4"}}),
        json!({"filter": {"destination_store": 3, "destination_start": "01", "destination_end": "4"}}),
        json!({"filter": {"destination_segment": "1"}}),
        json!({"filter": {"min_seq": "5", "max_seq": "2"}}),
        json!({"filter": {"producer": 999}}),
        json!({"filter": {"kind": "bogus"}}),
    ] {
        assert!(call(&mut server, "provenance.query", bad_args).is_err());
    }
}

#[test]
fn provenance_chain_traces_multi_hop_eviction_clear_and_disable() {
    let mut server = open_scripted();
    call(
        &mut server,
        "provenance.control",
        json!({"action": "enable", "capacity": 8}),
    )
    .unwrap();
    call(&mut server, "run.step_frames", json!({"frames": 1})).unwrap();

    // Multi-hop chain for VRAM [0x42, 0x44) at generation (1, 3):
    // hop 0 = seq 1 (CPU WRAM->VRAM), hop 1 = seq 0 (DMA ROM->WRAM, narrowed to 0x206..0x208).
    let chain = call(
        &mut server,
        "provenance.chain",
        json!({
            "store": 3,
            "start": "66",
            "end": "68",
            "segment": "1",
            "ordinal": "3"
        }),
    )
    .unwrap();
    assert_eq!(chain["schema"], "topemu.provenance-chain/1");
    assert_eq!(chain["stop_reason"], "origin_not_written");
    assert_eq!(chain["complete"], true);
    assert_eq!(chain["hops"].as_array().unwrap().len(), 2);
    assert_eq!(chain["hops"][0]["record"]["seq"], "1");
    assert_eq!(chain["hops"][1]["record"]["seq"], "0");
    assert_eq!(chain["hops"][1]["exact_subrange"], true);
    assert_eq!(chain["hops"][1]["queried"]["start"], "518");
    assert_eq!(chain["hops"][1]["queried"]["end"], "520");

    // Depth-limited chain stops with depth_limit and complete = false.
    let capped = call(
        &mut server,
        "provenance.chain",
        json!({
            "store": 3,
            "start": "66",
            "end": "68",
            "segment": "1",
            "ordinal": "3",
            "max_depth": 1
        }),
    )
    .unwrap();
    assert_eq!(capped["stop_reason"], "depth_limit");
    assert_eq!(capped["complete"], false);

    // Invalid chain inputs rejected.
    for bad in [
        json!({"store": 3, "start": "66", "end": "66"}),
        json!({"store": 3, "start": "01", "end": "68"}),
        json!({"store": 3, "start": "66", "end": "68", "segment": "1"}),
        json!({"store": 3, "start": "66", "end": "68", "max_depth": 0}),
        json!({"store": 99, "start": "0", "end": "4"}),
    ] {
        assert!(call(&mut server, "provenance.chain", bad).is_err());
    }

    // Re-enable with tiny capacity 2 and step -> eviction triggers truncated_by_loss!
    let mut small = open_scripted();
    call(
        &mut small,
        "provenance.control",
        json!({"action": "enable", "capacity": 2}),
    )
    .unwrap();
    call(&mut small, "run.step_frames", json!({"frames": 1})).unwrap();
    let evicted_chain = call(
        &mut small,
        "provenance.chain",
        json!({"store": 3, "start": "66", "end": "68", "segment": "1", "ordinal": "3"}),
    )
    .unwrap();
    assert_eq!(evicted_chain["counters"]["evicted"], "1");
    assert_eq!(evicted_chain["counters"]["truncated"], true);
    assert_eq!(evicted_chain["hops"].as_array().unwrap().len(), 1);
    assert_eq!(evicted_chain["stop_reason"], "truncated_by_loss");
    assert_eq!(evicted_chain["complete"], false);

    // Clear advances continuity segment and resets counters.
    let cleared = call(&mut small, "provenance.control", json!({"action": "clear"})).unwrap();
    assert_eq!(cleared["enabled"], true);
    assert_eq!(cleared["segment"], "2");
    assert_eq!(cleared["retained"], "0");
    assert_eq!(cleared["counters"]["evicted"], "0");
    assert_eq!(cleared["counters"]["truncated"], false);

    // Disable drops collector and refuses queries.
    let disabled = call(
        &mut small,
        "provenance.control",
        json!({"action": "disable"}),
    )
    .unwrap();
    assert_eq!(disabled["enabled"], false);
    assert!(call(&mut small, "provenance.query", json!({})).is_err());
}

#[test]
fn provenance_refused_under_integrity_policy() {
    let mut server = open_provenance(true);
    for (tool, args) in [
        ("provenance.control", json!({})),
        ("provenance.control", json!({"action": "enable"})),
        ("provenance.query", json!({})),
        (
            "provenance.chain",
            json!({"store": 2, "start": "0", "end": "4"}),
        ),
    ] {
        assert!(
            call(&mut server, tool, args)
                .unwrap_err()
                .contains("refused")
        );
    }
}
