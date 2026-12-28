// SPDX-License-Identifier: MPL-2.0
//! Two in-memory loggers parked at different cuts in the same polling loop.

use super::{Fake, LoadRequest, Machine, Opener, Result, Server, call};
use serde_json::{Value, json};
use top_host_api::{DomainId, TraceConfig, TraceCpuMask, TraceEntry, TraceRegisters};

struct LoopPair(fn(&mut [TraceEntry]));

fn registers(d0: u32) -> TraceRegisters {
    let mut d = [0; 8];
    d[0] = d0;
    TraceRegisters::M68k {
        d,
        a: [0; 8],
        sr: 0,
    }
}

impl Opener for LoopPair {
    fn open(&mut self, request: &LoadRequest) -> Result<Box<dyn Machine>> {
        let mut machine = Fake::new();
        let second = request.path.as_os_str() == "right";
        machine.av = Some(crate::AvSummary {
            fps_num: 60,
            fps_den: 1,
            ..crate::AvSummary::default()
        });
        machine.trace.config = Some(TraceConfig {
            capacity: 6,
            cpus: TraceCpuMask::M68K,
            capture_registers: true,
        });
        machine.trace.epoch = if second { 8 } else { 3 };
        for _ in 0..6 {
            machine.log_instruction();
            machine.fields += 1;
            let row = machine.trace.entries.last_mut().unwrap();
            row.bank = Some(1);
            row.registers = Some(registers(0));
            if second {
                row.seq += 40;
                row.cut.edge += 700;
            }
        }
        if second {
            machine.fields += 7;
            (self.0)(&mut machine.trace.entries);
        }
        Ok(Box::new(machine))
    }
}

fn pair(edit: fn(&mut [TraceEntry])) -> Server {
    let mut server = Server::new(Box::new(LoopPair(edit)));
    for name in ["left", "right"] {
        call(
            &mut server,
            "session.open",
            json!({"path": name, "name": name}),
        )
        .unwrap();
    }
    server
}

fn args() -> Value {
    json!({"a":"left", "b":"session-2", "cpu_a":"m68k", "cpu_b":"68000", "seq_a":0, "seq_b":40})
}

#[test]
fn trace_diff_preserves_loops_offsets_cuts_and_active_session() {
    let mut server = pair(|_| {});
    let state = |server: &mut Server| {
        let mut values = vec![call(server, "session.list", json!({})).unwrap()];
        for session in ["left", "right"] {
            for tool in ["run.status", "trace.get"] {
                values.push(call(server, tool, json!({"session":session})).unwrap());
            }
        }
        values
    };
    let before = state(&mut server);
    assert_eq!(before[2]["epoch"], 3);
    assert_eq!(before[4]["epoch"], 8);
    let mut request = args();
    request["ticks"] = true.into();
    request["epoch_a"] = before[2]["epoch"].clone();
    request["epoch_b"] = before[4]["epoch"].clone();
    let result = call(&mut server, "trace.diff", request).unwrap();
    assert_eq!(result["status"], "equal_retained");
    assert_eq!(result["equal_prefix"], 6);
    assert_eq!(result["a"]["epoch"], 3);
    assert_eq!(result["b"]["epoch"], 8);
    assert!(result["first"].is_null());
    assert_eq!(state(&mut server), before);
}

#[test]
fn trace_diff_finds_register_only_changes_and_bounds_context() {
    let mut server = pair(|rows| rows[3].registers = Some(registers(7)));
    let mut request = args();
    for names in [json!([]), json!(["sr"])] {
        request["registers"] = names;
        let result = call(&mut server, "trace.diff", request.clone()).unwrap();
        assert_eq!(result["status"], "equal_retained");
    }
    request["before"] = 2.into();
    request["after"] = 1.into();
    for names in [json!(["D0"]), json!(["*"])] {
        request["registers"] = names;
        let result = call(&mut server, "trace.diff", request.clone()).unwrap();
        assert_eq!(result["status"], "mismatch");
        assert_eq!(result["equal_prefix"], 3);
        assert_eq!(result["different_fields"], json!(["registers.d0"]));
        assert_eq!(result["first"]["b"]["registers"]["d0"], 7);
        assert_eq!(result["first"]["a"]["seq"], 3);
        assert_eq!(result["first"]["b"]["seq"], 43);
        assert_eq!(result["before"].as_array().unwrap().len(), 2);
        assert_eq!(result["before"][0]["offset"], 1);
        assert_eq!(result["after"].as_array().unwrap().len(), 1);
        assert_eq!(result["after"][0]["offset"], 4);
    }
}

#[test]
fn trace_diff_compares_captured_bank_mapping_pc_and_bytes() {
    let mut server = pair(|rows| {
        rows[1].bank = Some(2);
        rows[2].pc += 2;
        rows[2].bytes[1] ^= 1;
    });
    let mut request = args();
    let bank = call(&mut server, "trace.diff", request.clone()).unwrap();
    assert_eq!(bank["equal_prefix"], 1);
    assert_eq!(bank["different_fields"], json!(["bank"]));
    request["seq_a"] = 2.into();
    request["seq_b"] = 42.into();
    let code = call(&mut server, "trace.diff", request).unwrap();
    assert_eq!(code["equal_prefix"], 0);
    assert_eq!(code["different_fields"], json!(["pc", "opcode"]));
    let mut request = args();
    request["mapping_a"] = json!({"0":"rom:0"});
    request["mapping_b"] = json!({"40":"ram:0"});
    let mapped = call(&mut server, "trace.diff", request).unwrap();
    assert_eq!(mapped["different_fields"], json!(["mapping"]));
}

#[test]
fn trace_diff_reports_missing_evidence_without_counting_it_as_equal() {
    let mut server = pair(|rows| {
        rows[1].registers = None;
        rows[1].bank = None;
        rows[1].len = 0;
    });
    let mut request = args();
    request["registers"] = json!(["d0"]);
    request["mapping_a"] = json!({"1":"rom:1"});
    let result = call(&mut server, "trace.diff", request).unwrap();
    assert_eq!(result["status"], "missing_fields");
    assert_eq!(result["equal_prefix"], 1);
    assert_eq!(
        result["missing_fields"],
        json!(["bank", "mapping", "opcode", "registers.d0"])
    );
    let mut request = args();
    request["registers"] = json!(["absent"]);
    let result = call(&mut server, "trace.diff", request).unwrap();
    assert_eq!(result["missing_fields"], json!(["registers.absent"]));
}

#[test]
fn trace_diff_uses_relative_ticks_only_in_compatible_domains() {
    let mut server = pair(|rows| rows[2].cut.edge += 1);
    let mut request = args();
    assert_eq!(
        call(&mut server, "trace.diff", request.clone()).unwrap()["status"],
        "equal_retained"
    );
    request["ticks"] = true.into();
    let result = call(&mut server, "trace.diff", request.clone()).unwrap();
    assert_eq!(result["equal_prefix"], 2);
    assert_eq!(result["different_fields"], json!(["elapsed_ticks"]));
    let mut other = pair(|rows| {
        for row in rows {
            row.cut.domain = DomainId::SnesApu;
        }
    });
    let result = call(&mut other, "trace.diff", request).unwrap();
    assert_eq!(result["status"], "missing_fields");
    assert_eq!(result["missing_fields"], json!(["elapsed_ticks"]));
}

#[test]
fn trace_diff_identifies_unpaired_instructions_without_resync() {
    let mut server = pair(|_| {});
    let mut request = args();
    request["seq_b"] = 42.into();
    request["before"] = 0.into();
    let result = call(&mut server, "trace.diff", request).unwrap();
    assert_eq!(result["status"], "unequal_tail");
    assert_eq!(result["equal_prefix"], 4);
    assert_eq!(result["tail"], json!({"a":2,"b":0}));
    assert_eq!(result["before"], json!([]));
    assert_eq!(result["first"]["a"]["seq"], 4);
    assert!(result["first"]["b"].is_null());
    assert_eq!(result["after"][0]["a"]["seq"], 5);
}

#[test]
fn trace_diff_refuses_lost_starts_stale_epochs_and_disabled_logs() {
    let mut server = pair(|_| {});
    for session in ["left", "right"] {
        call(
            &mut server,
            "trace.enable",
            json!({"session":session,"length":2}),
        )
        .unwrap();
        call(
            &mut server,
            "run.step_frames",
            json!({"session":session,"frames":3}),
        )
        .unwrap();
    }
    let mut request = args();
    request["seq_b"] = 1.into();
    let gap = call(&mut server, "trace.diff", request.clone()).unwrap();
    assert_eq!(gap["status"], "inconclusive_gap");
    assert!(gap["equal_prefix"].is_null());
    assert_eq!(gap["a"]["gap"], "start_unavailable");
    assert_eq!(gap["a"]["dropped"], 1);
    request["seq_a"] = 1.into();
    let suffix = call(&mut server, "trace.diff", request.clone()).unwrap();
    assert_eq!(suffix["status"], "equal_retained");
    assert_eq!(suffix["equal_prefix"], 2);
    request["epoch_b"] = 8.into();
    let stale = call(&mut server, "trace.diff", request.clone()).unwrap();
    assert_eq!(stale["b"]["gap"], "epoch_changed");
    call(&mut server, "trace.disable", json!({"session":"left"})).unwrap();
    let off = call(&mut server, "trace.diff", request).unwrap();
    assert_eq!(off["a"]["gap"], "disabled");
}

#[test]
fn trace_diff_requires_distinct_open_sessions_processors_and_exact_starts() {
    let mut server = pair(|_| {});
    for (name, value) in [
        ("a", json!("right")),
        ("b", json!("closed")),
        ("cpu_a", Value::Null),
        ("cpu_b", json!("z80")),
        ("seq_b", Value::Null),
        ("before", json!(17)),
        ("after", json!(17)),
        ("registers", json!(["*", "d0"])),
        ("mapping_b", json!({"bad":"rom"})),
    ] {
        let mut request = args();
        request[name] = value;
        assert!(call(&mut server, "trace.diff", request).is_err(), "{name}");
    }
}

struct MappedPair;

impl Opener for MappedPair {
    fn open(&mut self, request: &LoadRequest) -> Result<Box<dyn Machine>> {
        use top_host_api::evidence::{
            ContinuitySegment, EvidencePlane, EvidenceView, InstructionMapping,
            MAX_INSTRUCTION_CONTEXTS, OccurrenceId, PhysicalSpan, ProducerDescriptor, ProducerId,
            ProducerKind, StoreDescriptor, StoreId,
        };

        let mut machine = Fake::new();
        machine.trace.config = Some(TraceConfig::default());
        let right = request.path.as_os_str() == "right";
        let producer = ProducerId(1);
        let store = StoreId(2);
        let producers = [ProducerDescriptor {
            id: producer,
            name: "test",
            source: Some(super::CPU),
            kind: ProducerKind::Cpu { isa: "test16" },
            space: super::BUS,
            unit: std::num::NonZeroU8::MIN,
        }];
        let stores = [StoreDescriptor {
            id: store,
            name: "code",
            byte_len: u64::MAX,
        }];
        let planes = [EvidencePlane { producer, store }];
        let view = EvidenceView::new(&producers, &stores, &planes, &[], 0).unwrap();
        let base = 1_u64 << 55;
        let scope = |first| {
            view.location_scope(
                producer,
                first,
                PhysicalSpan {
                    store,
                    start: base,
                    end: base + 256,
                },
                OccurrenceId {
                    segment: ContinuitySegment(8),
                    ordinal: 5,
                },
            )
            .unwrap()
        };
        let mapping = |slot| InstructionMapping {
            scope: scope(0),
            slot: Some(slot),
            bank: Some(0x1_0001),
        };
        let contexts = &mut machine.trace.contexts;
        if right {
            let _ = contexts.project_mapping(0x20, mapping(3));
        }
        let same = contexts.project_mapping(0x20, mapping(u64::MAX));
        let other = contexts.project_mapping(0x20, mapping(if right { 3 } else { u64::MAX }));
        let banked = InstructionMapping {
            scope: scope(if right { 256 } else { 0 }),
            bank: Some(if right { 6 } else { 5 }),
            slot: None,
        };
        let outside = contexts.project_mapping(256, banked);
        if !right {
            for slot in 0..MAX_INSTRUCTION_CONTEXTS - 1 {
                let _ = contexts.project_mapping(0x20, mapping(slot as u64));
            }
        }
        let saturated = contexts.project_mapping(
            0x20,
            InstructionMapping {
                scope: scope(0),
                ..banked
            },
        );
        for address in [same, other, outside, saturated] {
            machine.log_instruction();
            let row = machine.trace.entries.last_mut().unwrap();
            row.pc = address.pc;
            row.context = address.context;
            row.bank = address.bank;
        }
        machine.log_instruction();
        if right {
            for row in &mut machine.trace.entries {
                row.seq += 40;
            }
        }
        Ok(Box::new(machine))
    }
}

#[test]
fn trace_diff_resolves_local_ids_and_preserves_wide_mapping_fields() {
    let mut server = Server::new(Box::new(MappedPair));
    for name in ["left", "right"] {
        call(
            &mut server,
            "session.open",
            json!({"path":name,"name":name}),
        )
        .unwrap();
    }
    let trace = call(&mut server, "trace.get", json!({"session":"left"})).unwrap();
    let rows = &trace["entries"];
    assert_eq!(rows[0]["context"]["cpu_source"], super::CPU.0);
    assert_eq!(
        rows[0]["context"]["physical_start"],
        (1_u64 << 55).to_string()
    );
    assert_eq!(rows[0]["context"]["slot"], u64::MAX.to_string());
    assert_eq!(rows[0]["context"]["bank"], "65537");
    assert!(rows[0]["bank"].is_null());
    assert_eq!(trace["contexts_dropped"], "2");
    for index in [2, 3] {
        assert_eq!(rows[index]["context_lost"], true);
        assert!(rows[index]["bank"].is_null());
    }
    assert!(rows[4].get("context_id").is_none());
    assert!(rows[4].get("context").is_none());
    let result = call(&mut server, "trace.diff", args()).unwrap();
    assert_eq!(result["equal_prefix"], 1);
    assert_eq!(result["different_fields"], json!(["context"]));
    assert_eq!(
        result["first"]["a"]["context_id"],
        result["first"]["b"]["context_id"]
    );
    for seq in [2, 3] {
        let mut request = args();
        request["seq_a"] = seq.into();
        request["seq_b"] = (40 + seq).into();
        let lost = call(&mut server, "trace.diff", request).unwrap();
        assert_eq!(lost["status"], "missing_fields");
        assert_eq!(lost["first"]["b"]["bank"], 6);
        assert_eq!(lost["different_fields"], json!([]));
        assert_eq!(lost["missing_fields"], json!(["bank", "context"]));
    }
}
