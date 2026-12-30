// SPDX-License-Identifier: MPL-2.0
//! Tests for `disasm.analyze` (v1 and v2) and v2 analyzed `disasm.export` (RE-CORE-09).

use std::{
    num::NonZeroU8,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use serde_json::{Value, json};
use top_host_api::{
    AddressSpace, CdlConfig, DebugCpu, DebugError, HostEvent, Probe, SourceId, StopReason, Time,
    TraceCpuMask,
    evidence::{
        CycleKind, CycleRole, CycleStatus, EvidenceBacking, EvidenceCut, EvidenceImage,
        EvidenceKey, EvidenceKind, EvidenceOrigin, EvidencePart, EvidencePlane, EvidenceRecord,
        EvidenceView, PhysicalEvidence, PhysicalSpan, ProducerDescriptor, ProducerId, ProducerKind,
        Size, StoreDescriptor, StoreId,
    },
};

use super::{
    Fake, LoadRequest, Machine, MachineInfo, Opener, ProbeOperation, Result, Server, call,
    interchange::validate, open,
};

const M68K_STORE: StoreId = StoreId(1);
const Z80_STORE: StoreId = StoreId(2);
const M68K_CPU: ProducerDescriptor = ProducerDescriptor {
    id: ProducerId(7),
    name: "m68k",
    kind: ProducerKind::Cpu { isa: "m68000" },
    source: Some(SourceId(1)),
    space: AddressSpace(0),
    unit: NonZeroU8::MIN,
};
const Z80_CPU: ProducerDescriptor = ProducerDescriptor {
    id: ProducerId(9),
    name: "z80",
    kind: ProducerKind::Cpu { isa: "z80" },
    source: Some(SourceId(2)),
    space: AddressSpace(1),
    unit: NonZeroU8::MIN,
};
const PRODUCERS: [ProducerDescriptor; 2] = [M68K_CPU, Z80_CPU];
const STORES: [StoreDescriptor; 2] = [
    StoreDescriptor {
        id: M68K_STORE,
        name: "m68k_rom",
        byte_len: 32,
    },
    StoreDescriptor {
        id: Z80_STORE,
        name: "z80_ram",
        byte_len: 32,
    },
];
const PLANES: [EvidencePlane; 2] = [
    EvidencePlane {
        producer: M68K_CPU.id,
        store: M68K_STORE,
    },
    EvidencePlane {
        producer: Z80_CPU.id,
        store: Z80_STORE,
    },
];

struct DualControls {
    program: Vec<u16>,
    z80_program: Vec<u8>,
    probes: AtomicUsize,
    access: Mutex<Option<Arc<()>>>,
}

struct DualMachine {
    controls: Arc<DualControls>,
    cpus: Vec<DebugCpu>,
    spaces: Vec<(AddressSpace, &'static str)>,
    logging: bool,
    records: Vec<EvidenceRecord>,
    origins: Vec<EvidenceOrigin>,
    images: Vec<EvidenceImage>,
}

impl DualMachine {
    fn new(controls: Arc<DualControls>) -> Self {
        // 68000 program:
        // 0x00: 67 04       BEQ.S $000006 (observed executed!)
        // 0x02: 4E 75       RTS           (observed executed!)
        // 0x04: 00 00       padding
        // 0x06: 61 04       BSR.S $00000C (static_reachable via BEQ!)
        // 0x08: 4E 75       RTS           (static_reachable)
        // 0x0A: 00 00       unreachable
        // 0x0C: 30 38 00 18 MOVE.W $0018.W,D0 (static_reachable, reads observed data 0x18!)
        // 0x10: 4E 75       RTS           (static_reachable)
        // 0x18: 12 34       observed data bytes
        let mut m68k_bytes = vec![0u8; 32];
        m68k_bytes[0x00..0x02].copy_from_slice(&[0x67, 0x04]);
        m68k_bytes[0x02..0x04].copy_from_slice(&[0x4e, 0x75]);
        m68k_bytes[0x06..0x08].copy_from_slice(&[0x61, 0x04]);
        m68k_bytes[0x08..0x0a].copy_from_slice(&[0x4e, 0x75]);
        m68k_bytes[0x0c..0x10].copy_from_slice(&[0x30, 0x38, 0x00, 0x18]);
        m68k_bytes[0x10..0x12].copy_from_slice(&[0x4e, 0x75]);
        m68k_bytes[0x18..0x1a].copy_from_slice(&[0x12, 0x34]);

        for (pair, word) in m68k_bytes[6..].chunks_exact_mut(2).zip(&controls.program) {
            pair.copy_from_slice(&word.to_be_bytes());
        }

        // Z80 program:
        // 0x00: CD 06 00    CALL $0006    (observed executed!)
        // 0x03: 76          HALT          (static_reachable fallthrough)
        // 0x04: 00 00       unreachable after HALT
        // 0x06: 20 FE       JR NZ,$0006   (static_reachable self-loop + fallthrough)
        // 0x08: C9          RET           (static_reachable barrier)
        // 0x09: 00          unreachable after RET
        // 0x10: 00          NOP           (reachable only via explicit user entry point!)
        // 0x11: C9          RET
        let mut z80_bytes = vec![0u8; 32];
        z80_bytes[0x00..0x03].copy_from_slice(&[0xcd, 0x06, 0x00]);
        z80_bytes[0x03] = 0x76;
        z80_bytes[0x06..0x08].copy_from_slice(&[0x20, 0xfe]);
        z80_bytes[0x08] = 0xc9;
        z80_bytes[0x10] = 0x00;
        z80_bytes[0x11] = 0xc9;
        z80_bytes[6..6 + controls.z80_program.len()].copy_from_slice(&controls.z80_program);

        Self {
            controls,
            cpus: vec![
                DebugCpu {
                    source: SourceId(1),
                    name: "68000",
                    address_digits: 6,
                    space: AddressSpace(0),
                    ram_start: 0,
                },
                DebugCpu {
                    source: SourceId(2),
                    name: "Z80",
                    address_digits: 4,
                    space: AddressSpace(1),
                    ram_start: 0,
                },
            ],
            spaces: vec![(AddressSpace(0), "68000 bus"), (AddressSpace(1), "Z80 bus")],
            logging: false,
            records: Vec::new(),
            origins: Vec::new(),
            images: vec![
                EvidenceImage {
                    store: M68K_STORE,
                    generation: 1,
                    writable: true,
                    bytes: m68k_bytes.into(),
                    labels: Arc::from([
                        (0x00, "m68k_entry".to_owned()),
                        (0x0c, "m68k_sub".to_owned()),
                    ]),
                },
                EvidenceImage {
                    store: Z80_STORE,
                    generation: 1,
                    writable: true,
                    bytes: z80_bytes.into(),
                    labels: Arc::from([(0x00, "z80_entry".to_owned())]),
                },
            ],
        }
    }

    fn populate_observed(&mut self) {
        self.records.clear();
        self.origins.clear();
        let origin = EvidenceOrigin {
            generation: Some(1),
            mapping_revision: Some(2),
        };
        let push_insn = |records: &mut Vec<EvidenceRecord>,
                         origins: &mut Vec<EvidenceOrigin>,
                         producer: ProducerId,
                         store: StoreId,
                         edge: u64,
                         pc: u64,
                         bytes: &[u8]| {
            let event = EvidenceKey {
                producer,
                at: Time::md(edge),
                ordinal: 1,
            };
            let fetch = EvidenceKey {
                ordinal: 0,
                ..event
            };
            for (i, &b) in bytes.iter().enumerate() {
                let byte_pos = u32::try_from(i).unwrap();
                records.push(EvidenceRecord {
                    part: EvidencePart {
                        event,
                        byte: byte_pos,
                    },
                    logical: pc,
                    kind: EvidenceKind::Instruction {
                        fetch: Some(EvidencePart {
                            event: fetch,
                            byte: byte_pos,
                        }),
                    },
                    backing: EvidenceBacking::Physical(PhysicalSpan {
                        store,
                        start: pc + i as u64,
                        end: pc + i as u64 + 1,
                    }),
                    size: Size::Byte,
                    data: u32::from(b),
                });
                origins.push(origin);
            }
        };

        // Observed 68000 instructions at 0x00 (BEQ.S) and 0x02 (RTS).
        push_insn(
            &mut self.records,
            &mut self.origins,
            M68K_CPU.id,
            M68K_STORE,
            10,
            0x00,
            &[0x67, 0x04],
        );
        push_insn(
            &mut self.records,
            &mut self.origins,
            M68K_CPU.id,
            M68K_STORE,
            12,
            0x02,
            &[0x4e, 0x75],
        );
        // Observed 68000 data read at 0x18..0x1A.
        self.records.push(EvidenceRecord {
            part: EvidencePart {
                event: EvidenceKey {
                    producer: M68K_CPU.id,
                    at: Time::md(14),
                    ordinal: 0,
                },
                byte: 0,
            },
            logical: 0x18,
            kind: EvidenceKind::Cycle {
                kind: CycleKind::Read,
                status: CycleStatus::Ok,
                role: CycleRole::Data,
            },
            backing: EvidenceBacking::Physical(PhysicalSpan {
                store: M68K_STORE,
                start: 0x18,
                end: 0x1a,
            }),
            size: Size::Word,
            data: u32::from(u16::from_le_bytes(
                self.images[0].bytes[24..26].try_into().unwrap(),
            )),
        });
        self.origins.push(origin);

        // Observed Z80 instruction at 0x00 (CALL $0006).
        push_insn(
            &mut self.records,
            &mut self.origins,
            Z80_CPU.id,
            Z80_STORE,
            20,
            0x00,
            &[0xcd, 0x06, 0x00],
        );
    }
}

impl PhysicalEvidence for DualMachine {
    fn read(&self) -> std::result::Result<EvidenceView<'_>, DebugError> {
        if !self.logging {
            return Err(DebugError::Unavailable);
        }
        EvidenceView::new(&PRODUCERS, &STORES, &PLANES, &self.records, 0)
    }

    fn freeze(&self) -> std::result::Result<EvidenceCut<'_>, DebugError> {
        let view = self.read()?;
        let access = self.controls.access.lock().unwrap();
        Ok(EvidenceCut {
            view,
            cut: Time::md(100),
            mapping_revision: 2,
            symbol_revision: 3,
            origins: &self.origins,
            images: &self.images,
            access: Arc::downgrade(access.as_ref().ok_or(DebugError::Refused)?),
        })
    }
}

impl Probe for DualMachine {
    fn set_rule(&mut self, _: top_host_api::Rule) -> std::result::Result<u64, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn clear_rule(&mut self, _: u64) -> std::result::Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    fn rules(&self) -> Vec<(u64, top_host_api::Rule)> {
        Vec::new()
    }
    fn step(&mut self, _: top_host_api::StepUnit) -> std::result::Result<u64, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn pause(&mut self) -> std::result::Result<Time, DebugError> {
        Ok(Time::md(100))
    }
    fn cpus(&self) -> &[DebugCpu] {
        &self.cpus
    }
    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &self.spaces
    }
    fn location(&self, _: SourceId) -> std::result::Result<top_host_api::Location, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn listing(
        &self,
        _: SourceId,
        _: u32,
        _: usize,
    ) -> std::result::Result<Vec<top_host_api::ListingLine>, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn peek(&self, _: AddressSpace, _: u64, _: &mut [u8]) -> std::result::Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    fn write(
        &mut self,
        _: AddressSpace,
        _: u64,
        _: u8,
        _: u64,
        _: Time,
    ) -> std::result::Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    fn registers(
        &self,
        _: SourceId,
    ) -> std::result::Result<Vec<top_host_api::Register>, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn last_writer(
        &self,
        _: AddressSpace,
        _: u64,
    ) -> std::result::Result<top_host_api::LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn physical_evidence(&self) -> Option<&dyn PhysicalEvidence> {
        Some(self)
    }
    fn trace_cpus(&self) -> TraceCpuMask {
        TraceCpuMask::M68K | TraceCpuMask::Z80
    }
    fn set_cdl_logging(
        &mut self,
        config: Option<CdlConfig>,
    ) -> std::result::Result<(), DebugError> {
        self.logging = config.is_some();
        if self.logging {
            self.populate_observed();
        } else {
            self.records.clear();
            self.origins.clear();
        }
        Ok(())
    }
    fn cdl_summary(&self) -> std::result::Result<top_host_api::CdlSummary, DebugError> {
        Err(DebugError::Unsupported)
    }
}

impl Machine for DualMachine {
    fn info(&self) -> MachineInfo {
        MachineInfo {
            system: "dual".into(),
            game: "dual-test".into(),
        }
    }
    fn cut(&self) -> Time {
        Time::md(100)
    }
    fn run_field(&mut self) -> Result<Option<StopReason>> {
        Ok(None)
    }
    fn input(&mut self, _: HostEvent) -> Result<()> {
        Ok(())
    }
    fn picture(&mut self) -> Result<super::Picture> {
        Err(super::ToolError::new("none"))
    }
    fn save_state(&mut self) -> Result<Vec<u8>> {
        Ok(Vec::new())
    }
    fn load_state(&mut self, _: Vec<u8>) -> Result<()> {
        Ok(())
    }
    fn probe(&mut self, operation: ProbeOperation) -> Result<()> {
        self.controls.probes.fetch_add(1, Ordering::Relaxed);
        operation(self);
        Ok(())
    }
}

struct DualOpener(Arc<DualControls>);

impl Opener for DualOpener {
    fn open(&mut self, _: &LoadRequest) -> Result<Box<dyn Machine>> {
        Ok(Box::new(DualMachine::new(self.0.clone())))
    }
}

fn dual_server() -> (Server, Arc<DualControls>) {
    dual_program(&[])
}

fn dual_program(program: &[u16]) -> (Server, Arc<DualControls>) {
    dual_programs(program, &[])
}

fn dual_programs(program: &[u16], z80_program: &[u8]) -> (Server, Arc<DualControls>) {
    assert!(program.len() <= 13 && z80_program.len() <= 26);
    let controls = Arc::new(DualControls {
        program: program.to_vec(),
        z80_program: z80_program.to_vec(),
        probes: AtomicUsize::new(0),
        access: Mutex::new(Some(Arc::new(()))),
    });
    let mut server = Server::new(Box::new(DualOpener(controls.clone())));
    call(&mut server, "session.load_rom", json!({"path": "dual"})).unwrap();
    call(&mut server, "cdl.start", json!({})).unwrap();
    (server, controls)
}

fn page(server: &mut Server, tool: &str, args: &Value) -> (Value, Value) {
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {"name": tool, "arguments": args}
    });
    let reply = server.message(&request.to_string()).unwrap();
    let result = &reply["result"];
    assert_eq!(result["isError"], false, "{reply}");
    (
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap(),
        result["_meta"].clone(),
    )
}

#[test]
#[allow(clippy::too_many_lines)]
fn v2_disasm_analyze_runs_bounded_worklist_and_serves_validated_v2_export() {
    let (mut server, controls) = dual_server();

    // Before analysis: disasm.export v2 is analysis_revision 0 with no xrefs.
    let cdl_before = call(&mut server, "cdl.get", json!({"version": 2})).unwrap();
    let (rev0, rev0_meta) = page(
        &mut server,
        "disasm.export",
        &json!({"version": 2, "limit": 1}),
    );
    assert_eq!(rev0["analysis_revision"], "0");
    assert_eq!(rev0["xrefs"], json!([]));

    // Run bounded worklist analysis on frozen v2 evidence.
    let analysis = call(&mut server, "disasm.analyze", json!({"version": 2})).unwrap();
    assert_eq!(analysis["version"], 2);
    assert_eq!(analysis["analysis_revision"], "1");
    assert_eq!(analysis["truncated"], false);
    assert_eq!(analysis["losses"], json!([]));
    // 68000: 0x00, 0x02, 0x06, 0x08, 0x0C, 0x10 (6 insns); Z80: 0x00, 0x03, 0x06, 0x08 (4 insns).
    assert_eq!(analysis["stats"]["instructions_decoded"], 10);
    // Observed regions: 68k 0x00..0x02, 0x02..0x04, 0x18..0x1A; Z80 0x00..0x03 = 4 observed regions.
    // Inferred regions: 68k 0x06, 0x08, 0x0C, 0x10 (4) + Z80 0x03, 0x06, 0x08 (3) = 7 inferred regions.
    assert_eq!(analysis["stats"]["observed_regions"], 4);
    assert_eq!(analysis["stats"]["inferred_regions"], 7);

    // Cursor from analysis_revision 0 is now invalid!
    assert!(
        call(
            &mut server,
            "disasm.export",
            json!({"version": 2, "cursor": rev0_meta["topemu/cursor"]})
        )
        .is_err()
    );

    // CDL snapshot is untouched by analysis (ADR-0085 §2).
    assert_eq!(
        call(&mut server, "cdl.get", json!({"version": 2})).unwrap(),
        cdl_before
    );

    // Stop logging (same frozen data -> preserves analysis_revision 1!) and paginate without probing.
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let probes_before = controls.probes.load(Ordering::Relaxed);

    let path = std::env::temp_dir().join(format!("topemu-analyze-v2-{}.json", std::process::id()));
    let (first, mut meta) = page(
        &mut server,
        "disasm.export",
        &json!({"version": 2, "limit": 3, "path": path}),
    );
    let full: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    std::fs::remove_file(&path).unwrap();
    validate(std::slice::from_ref(&full)).unwrap();

    let mut pages = vec![first];
    while let Some(cursor) = meta.get("topemu/cursor") {
        let (next, next_meta) = page(
            &mut server,
            "disasm.export",
            &json!({"version": 2, "limit": 3, "cursor": cursor}),
        );
        pages.push(next);
        meta = next_meta;
        assert!(pages.len() <= 20);
    }
    assert_eq!(controls.probes.load(Ordering::Relaxed), probes_before);
    validate(&pages).unwrap();

    // Joined pages match the full exported file across both regions and xrefs!
    let joined_regions: Vec<Value> = pages
        .iter()
        .flat_map(|p| p["regions"].as_array().unwrap().iter().cloned())
        .collect();
    let joined_xrefs: Vec<Value> = pages
        .iter()
        .flat_map(|p| p["xrefs"].as_array().unwrap().iter().cloned())
        .collect();
    assert_eq!(full["regions"], json!(joined_regions));
    assert_eq!(full["xrefs"], json!(joined_xrefs));
    assert_eq!(full["analysis_revision"], "1");
    assert!(!joined_xrefs.is_empty());

    // Strict provenance check: inferred regions/xrefs are static_reachable and never have hits.
    for x in &joined_xrefs {
        assert_eq!(x["evidence"], "static_reachable");
        assert!(x.get("hits").is_none());
    }
    let obs_only = call(
        &mut server,
        "disasm.export",
        json!({"version": 2, "filter": {"evidence": "observed"}}),
    )
    .unwrap();
    validate(std::slice::from_ref(&obs_only)).unwrap();
    assert_eq!(obs_only["regions"].as_array().unwrap().len(), 4);
    assert_eq!(obs_only["xrefs"], json!([]));

    let z80_only = call(
        &mut server,
        "disasm.export",
        json!({"version": 2, "cpu": "z80"}),
    )
    .unwrap();
    validate(std::slice::from_ref(&z80_only)).unwrap();
    assert!(
        z80_only["regions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["location"]["producer"] == 9)
    );

    // Repeating disasm.analyze with identical settings advances analysis_revision to 2
    // and invalidates old cursors (ADR-0085 §2).
    let (_, rev1_meta) = page(
        &mut server,
        "disasm.export",
        &json!({"version": 2, "limit": 1}),
    );
    let second = call(&mut server, "disasm.analyze", json!({"version": 2})).unwrap();
    assert_eq!(second["analysis_revision"], "2");
    assert!(
        call(
            &mut server,
            "disasm.export",
            json!({"version": 2, "cursor": rev1_meta["topemu/cursor"]})
        )
        .is_err()
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn v2_disasm_analyze_explicit_entry_points_windows_and_budget_truncation() {
    let (mut server, controls) = dual_server();
    call(&mut server, "cdl.stop", json!({})).unwrap();

    // Add an explicit user entry point at Z80 offset 0x10 inside an explicit window.
    let res = call(
        &mut server,
        "disasm.analyze",
        json!({
            "version": 2,
            "cpu": "z80",
            "windows": [{
                "producer": 9,
                "store": 2,
                "generation": "1",
                "logical_start": "0",
                "logical_end": "32",
                "physical_start": "0",
                "mapping_revision": "2"
            }],
            "entry_points": [{
                "producer": 9,
                "store": 2,
                "generation": "1",
                "offset": "16"
            }]
        }),
    )
    .unwrap();
    assert_eq!(res["stats"]["seeds_accepted"], 1);
    assert_eq!(res["stats"]["user_regions"], 1);
    assert_eq!(res["truncated"], false);

    let exported = call(&mut server, "disasm.export", json!({"version": 2})).unwrap();
    validate(std::slice::from_ref(&exported)).unwrap();
    assert!(exported["regions"].as_array().unwrap().iter().any(|r| {
        r["location"]["producer"] == 9 && r["location"]["start"] == "16" && r["evidence"] == "user"
    }));
    assert!(exported["regions"].as_array().unwrap().iter().any(|r| {
        r["location"]["producer"] == 9
            && r["location"]["start"] == "17"
            && r["evidence"] == "static_reachable"
    }));

    // Enforce tight instruction cap: truncates cleanly with budget loss and valid graph.
    let capped = call(
        &mut server,
        "disasm.analyze",
        json!({"version": 2, "max_instructions": 2}),
    )
    .unwrap();
    assert_eq!(capped["truncated"], true);
    assert_eq!(capped["budget_exceeded"]["instructions"], true);
    assert_eq!(capped["stats"]["instructions_decoded"], 2);
    assert!(
        capped["losses"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["reason"] == "budget")
    );
    let capped_export = call(&mut server, "disasm.export", json!({"version": 2})).unwrap();
    validate(&[capped_export]).unwrap();

    // Error/refusal paths leave the previous valid analysis_revision intact.
    let current_rev = capped["analysis_revision"].clone();
    for bad in [
        json!({"version": 3}),
        json!({"version": 2, "memory": "ROM"}),
        json!({"version": 2, "start": 0, "end": 16}),
        json!({"version": 2, "max_instructions": 0}),
        json!({"version": 2, "windows": [{"producer": 9, "store": 2, "generation": "1", "logical_start": "0", "logical_end": "64", "physical_start": "0"}]}),
        json!({"version": 2, "entry_points": [{"producer": 9, "store": 2, "generation": "1", "offset": "0", "logical": "0"}]}),
    ] {
        assert!(
            call(&mut server, "disasm.analyze", bad.clone()).is_err(),
            "{bad}"
        );
    }
    let still_ok = call(&mut server, "disasm.export", json!({"version": 2})).unwrap();
    assert_eq!(still_ok["analysis_revision"], current_rev);

    // Revoking debugger access refuses analysis.
    controls.access.lock().unwrap().take();
    assert!(
        call(&mut server, "disasm.analyze", json!({"version": 2}))
            .unwrap_err()
            .contains("refused")
    );
}

#[test]
fn v1_disasm_analyze_runs_bounded_worklist_and_keeps_v1_compat() {
    let mut server = open();
    // Write a small 68000 program at 0x20 (where Fake executes) and at 0x40 (user entry):
    // 0x20: 67 04  BEQ.S $000026 (Fake runs 0x20, logs 0x20..0x22 as observed code)
    // 0x22: 4E 75  RTS           (static_reachable fallthrough barrier)
    // 0x24: 4E 71  NOP           (unreachable)
    // 0x26: 4E 71  NOP           (static_reachable branch target)
    // 0x28: 4E 75  RTS           (static_reachable barrier)
    // 0x40: 60 02  BRA.S $000044 (user entry point)
    // 0x44: 4E 75  RTS
    call(
        &mut server,
        "memory.write",
        json!({"address": 0x20, "bytes": "67044e754e714e714e75"}),
    )
    .unwrap();
    call(
        &mut server,
        "memory.write",
        json!({"address": 0x40, "bytes": "600200004e75"}),
    )
    .unwrap();

    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames": 1})).unwrap();
    call(&mut server, "cdl.stop", json!({})).unwrap();

    // v1 disasm.analyze preserves status fields while performing real bounded worklist analysis.
    let res = call(
        &mut server,
        "disasm.analyze",
        json!({"entry_points": ["0x40"]}),
    )
    .unwrap();
    assert_eq!(res["version"], 1);
    assert_eq!(res["running"], false);
    assert_eq!(res["analyzed"], true);
    assert_eq!(res["isa"], "m68000");
    assert!(res["code_bytes"].as_u64().unwrap() >= 2);
    assert!(res["memories"].is_array());
    assert_eq!(res["truncated"], false);

    let regions = res["regions"].as_array().unwrap();
    // 0x20..0x22 was observed executed by Fake -> strictly "observed".
    assert!(
        regions
            .iter()
            .any(|r| r["start"] == 0x20 && r["end"] == 0x22 && r["evidence"] == "observed")
    );
    // 0x26 was reached statically via BEQ.S -> strictly "static_reachable".
    assert!(
        regions
            .iter()
            .any(|r| r["start"] == 0x26 && r["evidence"] == "static_reachable")
    );
    // 0x24 lies after RTS -> must NOT be decoded.
    assert!(!regions.iter().any(|r| r["start"] == 0x24));
    // 0x40 is explicit user entry -> "user", its target 0x44 -> "static_reachable".
    assert!(
        regions
            .iter()
            .any(|r| r["start"] == 0x40 && r["evidence"] == "user")
    );
    assert!(
        regions
            .iter()
            .any(|r| r["start"] == 0x44 && r["evidence"] == "static_reachable")
    );

    // Budget cap works in v1 too.
    let capped = call(
        &mut server,
        "disasm.analyze",
        json!({"max_instructions": 1}),
    )
    .unwrap();
    assert_eq!(capped["truncated"], true);
    assert_eq!(capped["budget_exceeded"]["instructions"], true);

    // V2-only args refused on v1; v2 refused on legacy probe without physical evidence.
    assert!(call(&mut server, "disasm.analyze", json!({"filter": {}})).is_err());
    assert!(call(&mut server, "disasm.analyze", json!({"windows": []})).is_err());
    assert!(call(&mut server, "disasm.analyze", json!({"version": 2})).is_err());

    // V1 disasm.export remains untouched.
    let v1_export = call(&mut server, "disasm.export", json!({})).unwrap();
    assert_eq!(v1_export["schema"], "topemu.disassembly/1");
    assert_eq!(v1_export["analysis"]["counts"]["predicted_code"], 0);
}

#[test]
fn v1_disasm_analyze_reports_unsupported_isa_cleanly() {
    struct NesFake;
    impl Opener for NesFake {
        fn open(&mut self, _: &LoadRequest) -> Result<Box<dyn Machine>> {
            let mut m = Fake::new();
            m.cpus[0].name = "6502";
            Ok(Box::new(m))
        }
    }
    let mut server = Server::new(Box::new(NesFake));
    call(&mut server, "session.load_rom", json!({"path": "nes"})).unwrap();
    let res = call(&mut server, "disasm.analyze", json!({})).unwrap();
    assert_eq!(res["version"], 1);
    assert_eq!(res["analyzed"], false);
    assert_eq!(
        res["losses"],
        json!([{"reason": "unsupported", "unit": "plane", "count": "1"}])
    );
}

#[test]
fn v2_table_recovery_survives_paging_and_preserves_observed_data() {
    // At 6, mask D0 to {0,2}, load a word at 24+D0, jump to 24+D1.
    let (mut server, _) = dual_program(&[
        0x0240, 2, 0x323b, 12, 0x4efb, 0x1008, 0, 0, 0, 4, 6, 0x4e75, 0x4e75,
    ]);
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let analyze =
        |server: &mut Server| call(server, "disasm.analyze", json!({"version":2})).unwrap();
    let summary = analyze(&mut server);
    assert_eq!(summary["stats"]["table_entries"], 2, "{summary}");
    assert_eq!(summary["losses"], json!([]));
    let export = |server: &mut Server| call(server, "disasm.export", json!({"version":2})).unwrap();
    let graph = export(&mut server);
    let regions = graph["regions"].as_array().unwrap();
    assert!(regions.iter().any(|r| r["location"]["start"] == "24"
        && r["kind"] == "data"
        && r["evidence"] == "observed"));
    for offset in ["24", "26"] {
        assert!(regions.iter().any(|r| r["location"]["start"] == offset
            && r["kind"] == "table"
            && r["evidence"] == "table_candidate"));
        assert!(
            !regions
                .iter()
                .any(|r| r["location"]["start"] == offset && r["kind"] == "code")
        );
    }
    let xrefs = graph["xrefs"].as_array().unwrap();
    assert_eq!(
        xrefs
            .iter()
            .filter(|x| x["kind"] == "branch"
                && x["evidence"] == "table_candidate"
                && x.get("hits").is_none())
            .count(),
        2
    );
    let (first, meta) = page(
        &mut server,
        "disasm.export",
        &json!({"version":2,"limit":2}),
    );
    let cursor = meta["topemu/cursor"].clone();
    let mut pages = vec![first];
    let mut next = meta;
    while let Some(c) = next.get("topemu/cursor") {
        let (p, m) = page(
            &mut server,
            "disasm.export",
            &json!({"version":2,"limit":2,"cursor":c}),
        );
        pages.push(p);
        next = m;
        assert!(pages.len() < 32);
    }
    validate(&pages).unwrap();
    for field in ["regions", "xrefs"] {
        let joined: Vec<_> = pages
            .iter()
            .flat_map(|p| p[field].as_array().unwrap())
            .collect();
        assert_eq!(json!(joined), graph[field]);
    }
    assert_eq!(analyze(&mut server)["analysis_revision"], "2");
    assert!(
        call(
            &mut server,
            "disasm.export",
            json!({"version":2,"cursor":cursor})
        )
        .is_err()
    );
    let again = export(&mut server);
    assert_eq!(again["regions"], graph["regions"]);
    assert_eq!(again["xrefs"], graph["xrefs"]);
}

#[test]
fn v2_callback_and_inline_data_keep_code_and_candidates_separate() {
    // Install #30 in 4(A0), load A1 and call. JSR 28 skips a NOP argument.
    let (mut server, _) = dual_program(&[
        0x217c, 0, 30, 4, 0x2268, 4, 0x4e91, 0x4eb8, 28, 0x4e71, 0x4e75, 0x5497, 0x4e75,
    ]);
    let analysis = call(&mut server, "disasm.analyze", json!({"version":2})).unwrap();
    assert_eq!(analysis["stats"]["callback_dispatches"], 1, "{analysis}");
    assert_eq!(analysis["stats"]["inline_data_regions"], 1);
    let graph = call(&mut server, "disasm.export", json!({"version":2})).unwrap();
    validate(std::slice::from_ref(&graph)).unwrap();
    let regions = graph["regions"].as_array().unwrap();
    assert!(regions.iter().any(|r| r["location"]["start"] == "24"
        && r["evidence"] == "table_candidate"
        && r["kind"] == "data"));
    assert!(
        !regions
            .iter()
            .any(|r| r["location"]["start"] == "24" && r["kind"] == "code")
    );
    let at = |endpoint: &Value| {
        &regions[endpoint["region"]
            .as_str()
            .unwrap()
            .parse::<usize>()
            .unwrap()]["location"]["start"]
    };
    for (from, kind) in [("6", "pointer"), ("18", "callback")] {
        assert!(
            graph["xrefs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|x| x["evidence"] == "callback_candidate"
                    && x["kind"] == kind
                    && at(&x["from"]) == from
                    && at(&x["to"]) == "30"
                    && x.get("hits").is_none())
        );
    }
}

#[test]
fn v2_unbounded_and_budget_limited_indexes_report_losses() {
    for (program, reason) in [
        (&[0x4efb, 2, 0x4e75][..], "ambiguous"),
        (&[0x0240, 0x7ffe, 0x4efb, 2, 0x4e75, 0x4e75], "budget"),
    ] {
        let (mut server, _) = dual_program(program);
        let result = call(
            &mut server,
            "disasm.analyze",
            json!({"version":2,"max_xrefs":8}),
        )
        .unwrap();
        assert!(
            result["losses"]
                .as_array()
                .unwrap()
                .iter()
                .any(|l| l["reason"] == reason && l["unit"] == "xref")
        );
        assert_eq!(result["truncated"], reason == "budget");
        let graph = call(&mut server, "disasm.export", json!({"version":2})).unwrap();
        validate(std::slice::from_ref(&graph)).unwrap();
        assert_eq!(graph["losses"], result["losses"]);
        assert!(graph["xrefs"].as_array().unwrap().len() <= 8);
    }
}

#[test]
fn vasm_export_pages_reproduce_the_file_and_keep_manifest_placement() {
    let (mut server, controls) = dual_server();
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let before = controls.probes.load(Ordering::Relaxed);
    for (store, dialect, length, instruction) in [
        (1, "vasmm68k_mot", "2", "dc.b $67,$04 ; BEQ"),
        (2, "vasmz80_std", "3", "db 0xCD,0x06,0x00 ; CALL"),
    ] {
        let filter = json!({"store":store});
        let manifest = call(
            &mut server,
            "disasm.export",
            json!({"version":2,"format":"layout","filter":filter}),
        )
        .unwrap();
        let mut args = json!({"version":2,"format":"vasm","dialect":dialect,"filter":filter});
        let full = call(&mut server, "disasm.export", args.clone()).unwrap();
        assert_eq!(
            full,
            call(&mut server, "disasm.export", args.clone()).unwrap()
        );
        assert_eq!(full["schema"], "topemu.vasm/1");
        assert_eq!(full["dialect"], dialect);
        for key in ["store", "totals", "digests"] {
            assert_eq!(full[key], manifest[key]);
        }
        assert_eq!(
            full["losses"][0],
            json!({
                "span":"0","start":"0","end":length,"reason":"unverified_encoding"
            })
        );
        let source = full["source"].as_str().unwrap();
        assert!(source.contains(instruction), "{source}");
        if store == 1 {
            assert!(source.contains("L00000000_0_m68k_entry:"));
            assert!(source.contains("    rts\n"));
        }
        args["limit"] = 1.into();
        let (first, meta) = page(&mut server, "disasm.export", &args);
        assert_eq!(first["page"]["next"], length);
        let mut joined = first["source"].as_str().unwrap().to_owned();
        let mut losses = first["losses"].as_array().unwrap().clone();
        args["cursor"] = meta["topemu/cursor"].clone();
        let path = std::env::temp_dir().join(format!("topemu-{dialect}-{}.s", std::process::id()));
        args["path"] = json!(path);
        let (mut part, mut meta) = page(&mut server, "disasm.export", &args);
        let file = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(file, source);
        args.as_object_mut().unwrap().remove("path");
        let mut wrong = args.clone();
        wrong["dialect"] = if store == 1 {
            "vasmz80_std"
        } else {
            "vasmm68k_mot"
        }
        .into();
        assert!(call(&mut server, "disasm.export", wrong).is_err());
        loop {
            joined.push_str(part["source"].as_str().unwrap());
            losses.extend_from_slice(part["losses"].as_array().unwrap());
            let Some(cursor) = meta.get("topemu/cursor") else {
                break;
            };
            args["cursor"] = cursor.clone();
            (part, meta) = page(&mut server, "disasm.export", &args);
        }
        assert_eq!(joined, source);
        assert_eq!(Value::Array(losses), full["losses"]);
    }
    assert_eq!(controls.probes.load(Ordering::Relaxed), before);
}

#[test]
fn vasm_requires_explicit_v2_dialect_and_one_store() {
    let (mut server, _) = dual_server();
    for args in [
        json!({"format":"vasm","dialect":"vasmm68k_mot","filter":{"store":1}}),
        json!({"version":2,"format":"layout","dialect":"vasmm68k_mot","filter":{"store":1}}),
        json!({"version":2,"format":"vasm","filter":{"store":1}}),
        json!({"version":2,"format":"vasm","dialect":"other","filter":{"store":1}}),
        json!({"version":2,"format":"vasm","dialect":"vasmm68k_mot"}),
        json!({"version":2,"format":"vasm","dialect":"vasmm68k_mot","filter":{"store":1,"start":"0","end":"2"}}),
    ] {
        assert!(
            call(&mut server, "disasm.export", args.clone()).is_err(),
            "{args}"
        );
    }
    let args = json!({"version":2,"format":"vasm","dialect":"vasmz80_std","filter":{"store":1}});
    assert!(call(&mut server, "cdl.export", args.clone()).is_err());
    let wrong_isa = call(&mut server, "disasm.export", args).unwrap();
    assert_eq!(wrong_isa["losses"][0]["reason"], "unmatched_producer");
    assert!(
        wrong_isa["source"]
            .as_str()
            .unwrap()
            .contains("db 0x67,0x04,0x4E,0x75")
    );
}

#[test]
fn v2_z80_inline_dispatch_is_stable_and_respects_analysis_limits() {
    // At 6, AND 1; CALL 16; inline pointers to 30 and 31. The helper pops
    // the saved PC into HL, indexes the pair and jumps via DE exchanged into HL.
    let (mut server, controls) = dual_programs(
        &[],
        &[
            0xe6, 1, 0xcd, 16, 0, 30, 0, 31, 0, 0x76, 0xe1, 0x87, 0x5f, 0x16, 0, 0x19, 0x5e, 0x23,
            0x56, 0xeb, 0xe9, 0x76, 0x76, 0x76, 0xc9, 0xc9,
        ],
    );
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let before = controls.probes.load(Ordering::Relaxed);
    let args = json!({"version":2,"cpu":"z80"});
    let summary = call(&mut server, "disasm.analyze", args.clone()).unwrap();
    assert_eq!(summary["stats"]["table_entries"], 2, "{summary}");
    assert_eq!(summary["stats"]["table_dispatches"], 1);
    assert_eq!(summary["losses"], json!([]));
    let graph = call(&mut server, "disasm.export", args.clone()).unwrap();
    validate(std::slice::from_ref(&graph)).unwrap();
    let regions = graph["regions"].as_array().unwrap();
    for offset in ["11", "13"] {
        assert!(regions.iter().any(|r| r["location"]["start"] == offset
            && r["kind"] == "table"
            && r["evidence"] == "table_candidate"));
    }
    assert!(!regions.iter().any(|r| matches!(
        r["location"]["start"].as_str(),
        Some("11" | "12" | "13" | "14")
    ) && r["kind"] == "code"));
    let candidates: Vec<_> = graph["xrefs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x["evidence"] == "table_candidate")
        .collect();
    assert_eq!(candidates.len(), 4);
    assert!(candidates.iter().all(|x| x.get("hits").is_none()));
    call(&mut server, "disasm.analyze", args.clone()).unwrap();
    let again = call(&mut server, "disasm.export", args.clone()).unwrap();
    for field in ["regions", "xrefs"] {
        assert_eq!(graph[field], again[field]);
    }
    let capped = call(
        &mut server,
        "disasm.analyze",
        json!({"version":2,"cpu":"z80","max_xrefs":1}),
    )
    .unwrap();
    assert_eq!(capped["stats"]["table_entries"], 1);
    assert_eq!(capped["truncated"], true);
    assert_eq!(capped["budget_exceeded"]["xrefs"], true);
    let limited = call(&mut server, "disasm.export", args).unwrap();
    validate(std::slice::from_ref(&limited)).unwrap();
    assert_eq!(before, controls.probes.load(Ordering::Relaxed));
}

#[test]
fn v2_z80_stub_slots_are_code_and_unguarded_tables_stay_unknown() {
    for guard in [1, 0] {
        let (mut server, _) = dual_programs(
            &[],
            &[
                if guard == 1 { 0xe6 } else { 0 },
                guard,
                0x87,
                0x5f,
                0x16,
                0,
                0x21,
                17,
                0,
                0x19,
                0xe9,
                0x18,
                2,
                0x18,
                1,
                0xc9,
                0xc9,
            ],
        );
        call(&mut server, "cdl.stop", json!({})).unwrap();
        let summary = call(
            &mut server,
            "disasm.analyze",
            json!({"version":2,"cpu":"z80"}),
        )
        .unwrap();
        assert_eq!(summary["stats"]["table_entries"], 0);
        assert_eq!(summary["stats"]["table_dispatches"], guard, "{summary}");
        let graph = call(
            &mut server,
            "disasm.export",
            json!({"version":2,"cpu":"z80"}),
        )
        .unwrap();
        validate(std::slice::from_ref(&graph)).unwrap();
        let slots = graph["regions"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| {
                matches!(r["location"]["start"].as_str(), Some("17" | "19")) && r["kind"] == "code"
            })
            .count();
        assert_eq!(slots, usize::from(guard) * 2);
    }
}
