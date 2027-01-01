// SPDX-License-Identifier: MPL-2.0
//! The server against a small made-up machine: one processor that moves two
//! bytes on per field and writes the field number to 0x10. Its debugger traces
//! that processor and logs its code and data.

use serde_json::{Value, json};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, CdlConfig, CdlFlags, CdlSpaceSummary,
    CdlSummary, DebugCpu, DebugError, DebugStop, DomainId, HostEvent, HostEventKind, LastWriter,
    ListingLine, Location, MAX_TRACE_BYTES, Probe, Register, Rule, RuleHit, RuleHitCategory,
    RuleId, RuleSelector, RuleStatus, RuleTrigger, SourceId, StepUnit, StopDetail, StopReason,
    Time, TraceConfig, TraceCpuMask, TraceEntry, TraceLogView,
};

use crate::{
    LoadRequest, Machine, MachineInfo, Opener, Picture, ProbeOperation, Result, Server, ToolError,
    serve,
};

const CPU: SourceId = SourceId(1);
const BUS: AddressSpace = AddressSpace(0);
const SIZE: usize = 0x100;
const NOP: [u8; 2] = [0x4e, 0x71];

struct Fake {
    symbol_fixture: bool,
    cpus: Vec<DebugCpu>,
    spaces: Vec<(AddressSpace, &'static str)>,
    storage: std::collections::BTreeMap<u32, Vec<u8>>,
    pc: u32,
    fields: u64,
    memory: Vec<u8>,
    rules: Vec<(RuleId, Rule)>,
    /// Failed evaluations. Every condition here fails.
    faults: Vec<RuleHit>,
    step: Option<RuleId>,
    next: RuleId,
    trace: TraceLogView,
    profiler_enabled: bool,
    av: Option<crate::AvSummary>,
    physical: Option<evidence::Adapter>,
    provenance: Option<top_session::ProvenanceSlot<'static>>,
    cdl_config: Option<CdlConfig>,
    /// One flag byte per memory byte, empty while the logger is off.
    cdl: Vec<CdlFlags>,
}

impl Fake {
    fn new() -> Self {
        Self {
            symbol_fixture: false,
            cpus: vec![DebugCpu {
                source: CPU,
                name: "68000",
                address_digits: 6,
                space: BUS,
                ram_start: 0,
            }],
            spaces: vec![(BUS, "68000 bus")],
            storage: std::collections::BTreeMap::new(),
            pc: 0x20,
            fields: 0,
            memory: vec![0; SIZE],
            rules: Vec::new(),
            faults: Vec::new(),
            step: None,
            next: 0,
            trace: TraceLogView::default(),
            profiler_enabled: false,
            av: None,
            physical: None,
            provenance: None,
            cdl_config: None,
            cdl: Vec::new(),
        }
    }

    fn time(&self) -> Time {
        Time {
            domain: DomainId::Md,
            edge: self.fields * 100,
        }
    }

    fn stop(&self, rule_id: RuleId, detail: StopDetail) -> DebugStop {
        DebugStop {
            source: CPU,
            at: self.time(),
            occurrence: 0,
            rule_id,
            pending: false,
            detail,
            location: None,
            activity: None,
        }
    }

    /// Log the instruction at the current address and its write to 0x10.
    fn log_instruction(&mut self) {
        if self.cdl_config.is_some() {
            let at = self.pc as usize;
            self.cdl[at] |= CdlFlags::CODE | CdlFlags::M68K;
            self.cdl[at + 1] |= CdlFlags::OPERAND | CdlFlags::M68K;
            self.cdl[0x10] |= CdlFlags::DATA_WRITE | CdlFlags::M68K;
        }
        if let Some(config) = self.trace.config {
            if self.trace.entries.len() == config.capacity {
                self.trace.entries.remove(0);
                self.trace.dropped += 1;
            }
            let mut bytes = [0; MAX_TRACE_BYTES];
            bytes[..NOP.len()].copy_from_slice(&NOP);
            self.trace.entries.push(TraceEntry {
                context: None,
                seq: self.trace.total_recorded,
                cut: self.time(),
                source: CPU,
                pc: self.pc,
                bank: None,
                bytes,
                len: 2,
                registers: None,
                snes: None,
            });
            self.trace.total_recorded += 1;
        }
    }
}

/// A condition whose rule stays on after a failure, as on some systems.
const STAYS_ON: &str = "value == 2";

impl Fake {
    fn stays_on(&self, id: RuleId) -> bool {
        self.rules.iter().any(|(other, rule)| {
            *other == id
                && matches!(&rule.selector, RuleSelector::Conditional { options, .. }
                    if options.condition.as_deref() == Some(STAYS_ON))
        })
    }
}

impl Probe for Fake {
    // A non-Neo debugger can still offer the shared profiler.
    fn md_profiler_enabled(&self) -> Option<bool> {
        Some(self.profiler_enabled)
    }
    fn set_md_profiler(&mut self, enabled: bool) -> std::result::Result<(), DebugError> {
        self.profiler_enabled = enabled;
        Ok(())
    }
    fn set_rule(&mut self, rule: Rule) -> std::result::Result<RuleId, DebugError> {
        match &rule.selector {
            RuleSelector::Instruction { .. }
            | RuleSelector::Conditional { .. }
            | RuleSelector::Access { lanes: 1, .. } => {}
            _ => return Err(DebugError::Unsupported),
        }
        self.next += 1;
        self.rules.push((self.next, rule));
        Ok(self.next)
    }
    fn clear_rule(&mut self, id: RuleId) -> std::result::Result<(), DebugError> {
        let count = self.rules.len();
        self.rules.retain(|(other, _)| *other != id);
        if self.rules.len() == count {
            return Err(DebugError::UnknownRule);
        }
        Ok(())
    }
    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.rules.clone()
    }
    fn rule_status(&self, id: RuleId) -> Option<RuleStatus> {
        self.rules.iter().find(|(other, _)| *other == id)?;
        let failed: Vec<&RuleHit> = self.faults.iter().filter(|hit| hit.rule_id == id).collect();
        // Without `last`, the reason comes from the retained hits.
        let last = failed
            .last()
            .map(|hit| **hit)
            .filter(|_| !self.stays_on(id));
        Some(RuleStatus {
            disabled: last.is_some(),
            unavailable: failed.len() as u64,
            last,
            ..RuleStatus::default()
        })
    }
    fn rule_hits(&self) -> Vec<RuleHit> {
        self.faults.clone()
    }
    fn step(&mut self, _: StepUnit) -> std::result::Result<RuleId, DebugError> {
        self.next += 1;
        self.step = Some(self.next);
        Ok(self.next)
    }
    fn pause(&mut self) -> std::result::Result<Time, DebugError> {
        Ok(self.time())
    }
    fn cpus(&self) -> &[DebugCpu] {
        &self.cpus
    }
    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &self.spaces
    }
    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        Some(self.storage.get(&space.0)?.len() as u64)
    }
    fn editable_spaces(&self) -> Vec<AddressSpace> {
        self.spaces
            .iter()
            .filter(|(_, name)| *name == "Sub 68000 PRG RAM")
            .map(|&(id, _)| id)
            .collect()
    }
    fn location(&self, _: SourceId) -> std::result::Result<Location, DebugError> {
        Ok(Location {
            pc: self.pc,
            bytes: NOP.to_vec(),
            complete: true,
            label: None,
        })
    }
    fn listing(
        &self,
        _: SourceId,
        pc: u32,
        rows: usize,
    ) -> std::result::Result<Vec<ListingLine>, DebugError> {
        Ok((0..rows)
            .map(|row| ListingLine {
                pc: pc + u32::try_from(row).unwrap() * 2,
                bytes: NOP.to_vec(),
                label: self.symbol_fixture.then(|| ("PreviousBank".into(), 0)),
                text: "nop".into(),
                target: self.symbol_fixture.then(|| ("OldTarget".into(), 0)),
            })
            .collect())
    }
    fn peek(
        &self,
        space: AddressSpace,
        address: u64,
        out: &mut [u8],
    ) -> std::result::Result<(), DebugError> {
        let start = usize::try_from(address).unwrap();
        let bytes = self
            .storage
            .get(&space.0)
            .unwrap_or(&self.memory)
            .get(start..start + out.len())
            .ok_or(DebugError::Unavailable)?;
        out.copy_from_slice(bytes);
        Ok(())
    }
    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> std::result::Result<(), DebugError> {
        let editable = self.editable_spaces().contains(&space);
        let memory = match self.storage.get_mut(&space.0) {
            Some(storage) if editable => storage,
            Some(_) => return Err(DebugError::Unsupported),
            None => &mut self.memory,
        };
        let start = usize::try_from(address).unwrap();
        memory
            .get_mut(start..start + bytes.len())
            .ok_or(DebugError::InvalidTarget)?
            .copy_from_slice(bytes);
        if let Some(adapter) = &mut self.physical {
            adapter.remap(&self.memory);
        }
        Ok(())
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
    fn registers(&self, _: SourceId) -> std::result::Result<Vec<Register>, DebugError> {
        Ok(vec![Register {
            name: "PC",
            value: self.pc.into(),
            bits: 32,
        }])
    }
    fn last_writer(&self, _: AddressSpace, _: u64) -> std::result::Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn trace_cpus(&self) -> TraceCpuMask {
        TraceCpuMask::M68K
    }
    fn trace_config(&self) -> Option<TraceConfig> {
        self.trace.config
    }
    fn set_trace_logging(
        &mut self,
        config: Option<TraceConfig>,
    ) -> std::result::Result<(), DebugError> {
        if config.is_some_and(|config| !config.is_valid_for(self.trace_cpus())) {
            return Err(DebugError::InvalidTarget);
        }
        self.trace = TraceLogView {
            config,
            epoch: self.trace.epoch + 1,
            ..TraceLogView::default()
        };
        Ok(())
    }
    fn trace_log(&self) -> std::result::Result<TraceLogView, DebugError> {
        Ok(self.trace.clone())
    }
    fn clear_trace_log(&mut self) -> std::result::Result<(), DebugError> {
        let config = self.trace.config.ok_or(DebugError::Unavailable)?;
        self.set_trace_logging(Some(config))
    }
    fn physical_evidence(&self) -> Option<&dyn top_host_api::evidence::PhysicalEvidence> {
        if let Some(adapter) = &self.physical {
            return Some(adapter);
        }
        self.symbol_fixture.then_some(self)
    }
    fn transfer_provenance(&self) -> Option<&dyn top_host_api::provenance::TransferProvenance> {
        self.provenance
            .as_ref()
            .map(|slot| slot as &dyn top_host_api::provenance::TransferProvenance)
    }
    fn transfer_provenance_mut(
        &mut self,
    ) -> Option<&mut dyn top_host_api::provenance::TransferProvenance> {
        self.provenance
            .as_mut()
            .map(|slot| slot as &mut dyn top_host_api::provenance::TransferProvenance)
    }
    fn cdl_config(&self) -> Option<CdlConfig> {
        self.cdl_config
    }
    fn set_cdl_logging(
        &mut self,
        config: Option<CdlConfig>,
    ) -> std::result::Result<(), DebugError> {
        if config.is_some_and(|config| !config.cpus.is_valid_for(self.trace_cpus())) {
            return Err(DebugError::InvalidTarget);
        }
        if let Some(adapter) = &mut self.physical {
            adapter.logging(config.is_some());
        }
        self.cdl_config = config;
        self.cdl = config.map_or_else(Vec::new, |_| vec![CdlFlags::NONE; SIZE]);
        Ok(())
    }
    fn cdl_read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> std::result::Result<Vec<CdlFlags>, DebugError> {
        if self.cdl_config.is_none() {
            return Err(DebugError::Unavailable);
        }
        let start = usize::try_from(offset).unwrap();
        self.cdl
            .get(start..start + len)
            .filter(|_| space == BUS)
            .map(<[CdlFlags]>::to_vec)
            .ok_or(DebugError::InvalidTarget)
    }
    fn cdl_summary(&self) -> std::result::Result<CdlSummary, DebugError> {
        if let Some(adapter) = &self.physical {
            adapter.check_summary()?;
        }
        let count = |wanted: CdlFlags| {
            let bytes = self.cdl.iter().filter(|flags| flags.contains(wanted));
            bytes.count() as u64
        };
        let space = CdlSpaceSummary {
            space: BUS,
            total_bytes: SIZE as u64,
            code_bytes: count(CdlFlags::CODE),
            operand_bytes: count(CdlFlags::OPERAND),
            data_read_bytes: count(CdlFlags::DATA_READ),
            data_write_bytes: count(CdlFlags::DATA_WRITE),
            modified_code_bytes: count(CdlFlags::MODIFIED_CODE),
            unclassified_bytes: self.cdl.iter().filter(|flags| flags.is_empty()).count() as u64,
        };
        Ok(CdlSummary {
            config: self.cdl_config,
            spaces: self.cdl_config.map(|_| space).into_iter().collect(),
            ..CdlSummary::default()
        })
    }
    fn clear_cdl(&mut self) -> std::result::Result<(), DebugError> {
        let config = self.cdl_config.ok_or(DebugError::Unavailable)?;
        self.set_cdl_logging(Some(config))
    }
}

impl Machine for Fake {
    fn av_info(&self) -> Option<crate::AvSummary> {
        self.av
    }
    fn info(&self) -> MachineInfo {
        MachineInfo {
            system: "Mega Drive".into(),
            game: "fake".into(),
        }
    }
    fn cut(&self) -> Time {
        self.time()
    }
    fn run_field(&mut self) -> Result<Option<StopReason>> {
        self.log_instruction();
        self.fields += 1;
        self.pc += 2;
        let value = u8::try_from(self.fields).unwrap();
        self.memory[0x10] = value;
        for (id, rule) in &self.rules {
            if let RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(pc),
                ..
            } = &rule.selector
                && *pc <= self.pc
                && (self.stays_on(*id) || self.faults.iter().all(|hit| hit.rule_id != *id))
            {
                self.faults.push(RuleHit {
                    rule_id: *id,
                    source: 1,
                    at: self.time(),
                    occurrence: 1,
                    category: RuleHitCategory::Unavailable {
                        offset: 7,
                        reason: "not captured",
                    },
                });
            }
        }
        let mut stops: Vec<DebugStop> = self
            .rules
            .iter()
            .filter_map(|(id, rule)| {
                let detail = match &rule.selector {
                    RuleSelector::Instruction { pc } if *pc == self.pc => {
                        StopDetail::Instruction { pc: *pc }
                    }
                    RuleSelector::Access {
                        addresses,
                        kind: AccessKind::Write,
                        ..
                    } if addresses.contains(&0x10) => StopDetail::Access {
                        space: AccessSpace::Architectural(BUS),
                        address: 0x10,
                        kind: AccessKind::Write,
                        lanes: 1,
                        phase: AccessPhase::Post,
                        value: Some(value.into()),
                        status: None,
                    },
                    _ => return None,
                };
                Some(self.stop(*id, detail))
            })
            .collect();
        if let Some(id) = self.step.take() {
            stops.push(self.stop(id, StopDetail::Step(StepUnit::Instruction { master: CPU })));
        }
        Ok((!stops.is_empty()).then(|| StopReason {
            cut: self.time(),
            stops,
            device_errors: Vec::new(),
            step_pending: false,
            field_target: self.time(),
            field_finalized: true,
        }))
    }
    fn input(&mut self, event: HostEvent) -> Result<()> {
        match event.kind {
            HostEventKind::Pad { .. } => {}
            HostEventKind::Reset(_) => {
                self.pc = 0x20;
                self.fields = 0;
                self.faults.clear();
            }
            _ => return Err(ToolError::new("not here")),
        }
        Ok(())
    }
    fn probe(&mut self, operation: ProbeOperation) -> Result<()> {
        if let Some(adapter) = &self.physical {
            adapter.note_probe();
        }
        operation(self);
        Ok(())
    }
    fn picture(&mut self) -> Result<Picture> {
        Ok(Picture {
            width: 2,
            height: 1,
            rgb: vec![0, 0, 0, 255, 255, 255],
        })
    }
    fn save_state(&mut self) -> Result<Vec<u8>> {
        Ok(vec![u8::try_from(self.pc).unwrap()])
    }
    fn load_state(&mut self, state: Vec<u8>) -> Result<()> {
        self.pc = state[0].into();
        self.faults.clear();
        Ok(())
    }
}

struct FakeOpener;

impl Opener for FakeOpener {
    fn open(&mut self, request: &LoadRequest) -> Result<Box<dyn Machine>> {
        if request.path.as_os_str() == "missing" {
            return Err(ToolError::new("There is no game at missing."));
        }
        Ok(Box::new(Fake::new()))
    }
}

// Model the catalog at the MCP boundary. The session tests exercise the
// matching hardware, including the contents of both physical RAMs.
struct TowerOpener;

impl Opener for TowerOpener {
    fn open(&mut self, request: &LoadRequest) -> Result<Box<dyn Machine>> {
        let mut machine = Fake::new();
        machine.cpus = [
            (1, "Main 68000", 0, 6, 0xff_0000),
            (2, "Z80", 1, 4, 0),
            (3, "SH-2 master", 3, 8, 0x0600_0000),
            (4, "SH-2 slave", 4, 8, 0x0600_0000),
            (8, "Sub 68000", 5, 6, 0),
        ]
        .map(|(id, name, bus, address_digits, ram_start)| DebugCpu {
            source: SourceId(id),
            name,
            space: AddressSpace(bus),
            address_digits,
            ram_start,
        })
        .into();
        if request.system.as_deref() == Some("32x") {
            machine.cpus.truncate(4);
            machine.cpus.rotate_left(2);
            machine.spaces.clear();
            for cpu in &machine.cpus {
                machine
                    .storage
                    .insert(cpu.space.0, vec![u8::try_from(cpu.source.0).unwrap()]);
            }
            return Ok(Box::new(machine));
        }
        machine.spaces.clear();
        for (id, name, size) in [
            (6, "Word RAM (physical)", 0x4_0000),
            (7, "68000 work RAM", 0x1_0000),
            (9, "SH-2 SDRAM", 0x4_0000),
            (10, "Sub 68000 PRG RAM", 0x8_0000),
            (16, "Cartridge ROM", 0x1000),
        ] {
            let space = AddressSpace(id);
            machine.spaces.push((space, name));
            machine
                .storage
                .insert(id, vec![u8::try_from(id).unwrap(); size]);
        }
        Ok(Box::new(machine))
    }
}

/// Call a tool and return its result, or its error text.
#[allow(clippy::needless_pass_by_value)] // Callers build the arguments in place.
fn call(server: &mut Server, tool: &str, arguments: Value) -> std::result::Result<Value, String> {
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {"name": tool, "arguments": arguments},
    });
    let reply = server.message(&request.to_string()).unwrap();
    let text = reply["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("no result: {reply}"));
    let value: Value = serde_json::from_str(text).unwrap();
    if reply["result"]["isError"] == true {
        Err(value["error"].as_str().unwrap().to_owned())
    } else {
        Ok(value)
    }
}

fn open() -> Server {
    let mut server = Server::new(Box::new(FakeOpener));
    let loaded = call(&mut server, "session.load_rom", json!({"path": "fake"})).unwrap();
    assert_eq!(loaded["session"], "session-1");
    assert_eq!(loaded["cpus"], json!(["m68k"]));
    server
}

#[test]
fn x32_cartridge_names_select_four_buses_and_default_to_master_sh2() {
    let mut server = Server::new(Box::new(TowerOpener));
    let loaded = call(
        &mut server,
        "session.load_rom",
        json!({"path":"cart", "system":"32x"}),
    )
    .unwrap();
    assert_eq!(
        loaded["cpus"],
        json!(["sh2-master", "sh2-slave", "m68k", "z80"])
    );
    assert_eq!(
        call(&mut server, "cpu.registers", json!({})).unwrap()["cpu"],
        "sh2-master"
    );
    for (name, id, byte) in [
        ("m68k", "m68k", 1),
        ("main", "m68k", 1),
        ("z80", "z80", 2),
        ("sh2_master", "sh2-master", 3),
        ("Master SH-2", "sh2-master", 3),
        ("sh2_slave", "sh2-slave", 4),
        ("Slave SH-2", "sh2-slave", 4),
    ] {
        let regs = call(&mut server, "cpu.registers", json!({"cpu": name})).unwrap();
        assert_eq!(regs["cpu"], id);
        let listing = call(
            &mut server,
            "cpu.disassemble",
            json!({"cpu": name, "count": 1}),
        )
        .unwrap();
        assert_eq!(listing["cpu"], id);
        let read = call(
            &mut server,
            "memory.read",
            json!({"cpu":name, "address":0, "length":1}),
        )
        .unwrap();
        assert_eq!(read["bytes"], json!([byte]));
    }
    assert!(call(&mut server, "cpu.registers", json!({"cpu":"mcd-m68k"})).is_err());
    assert_eq!(
        call(&mut server, "cpu.registers", json!({})).unwrap()["cpu"],
        "sh2-master"
    );
}

#[test]
fn x32cd_mcp_resolves_five_cpus_and_reads_physical_ram_by_name_and_handle() {
    let mut server = Server::new(Box::new(TowerOpener));
    let loaded = call(
        &mut server,
        "session.load_rom",
        json!({"path":"tower", "system":"32xcd"}),
    )
    .unwrap();
    assert_eq!(loaded["debugger"], true);
    let ids = ["m68k", "z80", "sh2-master", "sh2-slave", "mcd-m68k"];
    assert_eq!(loaded["cpus"], json!(ids));
    let cpus = call(&mut server, "cpu.list", json!({})).unwrap();
    for (i, cpu) in [
        "Main 68000",
        "Z80",
        "Master SH-2",
        "Slave SH-2",
        "Sub 68000",
    ]
    .iter()
    .enumerate()
    {
        assert_eq!(cpus["cpus"][i]["id"], ids[i]);
        let regs = call(&mut server, "cpu.registers", json!({"cpu":cpu})).unwrap();
        assert_eq!(regs["cpu"], ids[i]);
    }
    let list = call(&mut server, "memory.list", json!({})).unwrap();
    let memories = list["memories"].as_array().unwrap();
    for (name, alias, value, size) in [
        ("SH-2 SDRAM", "sh2sdram", 9, 0x4_0000),
        ("68000 work RAM", "68000 Main RAM", 7, 0x1_0000),
        ("Sub 68000 PRG RAM", "Mega CD PRG RAM", 10, 0x8_0000),
        ("Word RAM (physical)", "Mega CD Word RAM", 6, 0x4_0000),
        ("Cartridge ROM", "32X ROM", 16, 0x1000),
    ] {
        let row = memories.iter().find(|row| row["name"] == name).unwrap();
        assert_eq!(row["size"], size);
        assert_eq!(row["writable"], name == "Sub 68000 PRG RAM");
        for memory in [name, alias, row["handle"].as_str().unwrap()] {
            let length = if memory == "SH-2 SDRAM" { 65536 } else { 2 };
            let read = call(
                &mut server,
                "memory.read",
                json!({"memory":memory,"address":0,"length":length}),
            )
            .unwrap();
            assert_eq!(read["memory"], name);
            let bytes = read["bytes"].as_array().unwrap();
            assert_eq!(bytes.len(), length);
            assert!(bytes.iter().all(|byte| byte == value));
        }
    }
}

#[test]
fn tower_prg_write_verifies_and_rom_refusal_has_one_reason() {
    let mut server = Server::new(Box::new(TowerOpener));
    call(
        &mut server,
        "session.load_rom",
        json!({"path":"tower", "system":"32xcd"}),
    )
    .unwrap();
    let write = call(
        &mut server,
        "memory.write",
        json!({
            "memory":"Sub 68000 PRG RAM", "address":0x1a668, "bytes":[43,192]
        }),
    )
    .unwrap();
    assert_eq!(write["verified"], true);
    let error = call(
        &mut server,
        "memory.write",
        json!({
            "memory":"Cartridge ROM", "address":0, "bytes":[1]
        }),
    )
    .unwrap_err();
    assert_eq!(
        error
            .matches("This system's debugger does not support that.")
            .count(),
        1
    );
    assert!(error.contains("Writable memories: Sub 68000 PRG RAM"));
}

#[test]
fn mode1_pairing_reaches_the_host_and_a_mismatch_keeps_the_active_session() {
    // The host owns disc import. MCP must carry the serialized pairing intact
    // and surface a failed re-open without replacing the mounted session.
    struct PairedHost {
        pairing: String,
        mounted: bool,
    }

    impl Opener for PairedHost {
        fn open(&mut self, request: &LoadRequest) -> Result<Box<dyn Machine>> {
            assert_eq!(request.system.as_deref(), Some("32xcd"));
            assert_eq!(request.path, std::path::Path::new("cart.32x"));
            assert_eq!(request.options["x32cd_mode1_v1"], self.pairing);
            if self.mounted {
                return Err(ToolError::new(
                    "IdentityMismatch: The disc content has changed.",
                ));
            }
            self.mounted = true;
            Ok(Box::new(Fake::new()))
        }
    }

    let pairing = json!({
        "cartridge": "cart.32x", "member": null,
        "discs": [
            {"path": "mixed.cue", "fingerprint": vec![1; 32]},
            {"path": "audio.cue", "fingerprint": vec![2; 32]},
        ],
    })
    .to_string();
    let args = json!({
        "path": "cart.32x", "system": "32xcd", "options": {"x32cd_mode1_v1": pairing},
    });
    let mut server = Server::new(Box::new(PairedHost {
        pairing,
        mounted: false,
    }));
    let opened = call(&mut server, "session.open", args.clone()).unwrap();
    let error = call(&mut server, "session.load_rom", args).unwrap_err();
    assert!(error.contains("IdentityMismatch"));
    let sessions = call(&mut server, "session.list", json!({})).unwrap();
    assert_eq!(sessions["count"], 1);
    assert_eq!(sessions["active"], opened["session"]);
}

#[test]
fn a_client_can_connect_and_list_the_tools() {
    let mut server = Server::new(Box::new(FakeOpener));
    let input = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        "\nnot json\n",
    );
    let mut output = Vec::new();
    serve(&mut server, input.as_bytes(), &mut output).unwrap();
    let replies: Vec<Value> = std::str::from_utf8(&output)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(replies.len(), 3);
    assert_eq!(replies[0]["result"]["protocolVersion"], "2025-03-26");
    let tools = replies[1]["result"]["tools"].as_array().unwrap();
    let mut names: Vec<_> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"breakpoint.create"));
    let count = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), count);
    assert_eq!(replies[2]["error"]["code"], -32700);
}

#[test]
fn calls_need_an_open_game_and_known_arguments() {
    let mut server = Server::new(Box::new(FakeOpener));
    assert!(
        call(&mut server, "run.step_frames", json!({}))
            .unwrap_err()
            .contains("session.load_rom")
    );
    assert!(
        call(&mut server, "session.load_rom", json!({"path": "missing"}))
            .unwrap_err()
            .contains("missing")
    );
    let mut server = open();
    assert!(
        call(&mut server, "run.step_frames", json!({"frame": 1}))
            .unwrap_err()
            .contains("`frames`")
    );
    assert!(
        call(&mut server, "run.status", json!({"session": "session-9"}))
            .unwrap_err()
            .contains("session-9")
    );
}

#[test]
fn a_breakpoint_ends_the_run_and_can_be_deleted() {
    let mut server = open();
    let point = call(&mut server, "breakpoint.create", json!({"address": "0x26"})).unwrap();
    let run = call(&mut server, "run.step_frames", json!({"frames": 10})).unwrap();
    assert_eq!(run["frames"], 3);
    assert_eq!(run["breakpoint_hit"]["handle"], point["handle"]);
    assert_eq!(run["breakpoint_hit"]["pc"], 0x26);
    let list = call(&mut server, "breakpoint.list", json!({})).unwrap();
    assert_eq!(list["breakpoints"][0]["armed"], true);
    call(
        &mut server,
        "breakpoint.delete",
        json!({"handle": point["handle"]}),
    )
    .unwrap();
    let run = call(&mut server, "run.step_frames", json!({"frames": 10})).unwrap();
    assert_eq!(run["frames"], 10);
    assert_eq!(run["breakpoint_hit"], Value::Null);
}

#[test]
fn a_watchpoint_skips_hits_and_a_watch_only_logs() {
    let mut server = open();
    call(
        &mut server,
        "watchpoint.create",
        json!({"address": 0x10, "on_write": true, "break_after_hits": 4}),
    )
    .unwrap();
    let run = call(&mut server, "run.step_frames", json!({"frames": 10})).unwrap();
    assert_eq!(run["frames"], 5);
    assert_eq!(run["breakpoint_hit"]["value"], 5);

    let mut server = open();
    call(&mut server, "watch.create", json!({"address": 0x10})).unwrap();
    let run = call(&mut server, "run.step_frames", json!({"frames": 10})).unwrap();
    assert_eq!(run["frames"], 10);
    let watches = call(&mut server, "watch.list", json!({})).unwrap();
    assert_eq!(watches["events"].as_array().unwrap().len(), 10);
}

#[test]
fn a_condition_that_cannot_be_evaluated_ends_the_run_once() {
    let mut server = open();
    let point = call(
        &mut server,
        "breakpoint.create",
        json!({"address": "0x26", "condition": "value == 1"}),
    )
    .unwrap();
    let run = call(&mut server, "run.step_frames", json!({"frames": 10})).unwrap();
    assert_eq!(run["frames"], 3);
    let report = &run["breakpoint_hit"];
    assert_eq!(report["hit"], false);
    assert_eq!(report["handle"], point["handle"]);
    assert!(report["error"].as_str().unwrap().contains("not captured"));
    let list = call(&mut server, "breakpoint.list", json!({})).unwrap();
    assert_eq!(list["breakpoints"][0]["armed"], false);
    assert_eq!(list["breakpoints"][0]["condition_error"], report["error"]);
    let run = call(&mut server, "run.step_frames", json!({"frames": 10})).unwrap();
    assert_eq!(run["frames"], 10);
    assert_eq!(run["breakpoint_hit"], Value::Null);
}

#[test]
fn a_failed_condition_is_new_again_after_a_reset_or_a_loaded_state() {
    let mut server = open();
    call(
        &mut server,
        "breakpoint.create",
        json!({"address": "0x22", "condition": "value == 1"}),
    )
    .unwrap();
    call(&mut server, "state.save", json!({})).unwrap();
    for restart in [None, Some("session.reset"), Some("state.load")] {
        if let Some(tool) = restart {
            call(&mut server, tool, json!({})).unwrap();
        }
        let run = call(&mut server, "run.step_frames", json!({"frames": 10})).unwrap();
        assert_eq!(run["frames"], 1, "after {restart:?}");
        assert_eq!(run["breakpoint_hit"]["hit"], false, "after {restart:?}");
    }
}

#[test]
fn a_condition_that_keeps_failing_ends_every_run() {
    let mut server = open();
    for name in ["one", "two"] {
        call(
            &mut server,
            "breakpoint.create",
            json!({"address": "0x22", "condition": STAYS_ON, "name": name}),
        )
        .unwrap();
    }
    for _ in 0..2 {
        let run = call(&mut server, "run.step_frames", json!({"frames": 10})).unwrap();
        assert_eq!(run["frames"], 1);
        let report = &run["breakpoint_hit"];
        assert_eq!(report["name"], "one");
        assert!(report["error"].as_str().unwrap().contains("not captured"));
    }
    let list = call(&mut server, "breakpoint.list", json!({})).unwrap();
    for point in list["breakpoints"].as_array().unwrap() {
        assert_eq!(point["armed"], true);
        assert!(point["condition_error"].is_string());
    }
}

#[test]
fn a_step_reports_where_it_stopped() {
    let mut server = open();
    let step = call(&mut server, "run.step", json!({"count": 2})).unwrap();
    assert_eq!(step["completed"], true);
    assert_eq!(step["pc"], 0x24);
    assert_eq!(step["instruction"], "nop");
}

#[test]
fn memory_is_written_and_read_back() {
    let mut server = open();
    let write = call(
        &mut server,
        "memory.write",
        json!({"address": "0x40", "bytes": "de ad"}),
    )
    .unwrap();
    assert_eq!(write["verified"], true);
    let read = call(
        &mut server,
        "memory.read",
        json!({"address": 0x40, "length": 2}),
    )
    .unwrap();
    assert_eq!(read["bytes"], json!([0xde, 0xad]));
    assert!(
        call(
            &mut server,
            "memory.read",
            json!({"address": 0xff, "length": 2})
        )
        .unwrap_err()
        .contains("0x100")
    );
}

#[test]
fn the_log_survives_its_stop() {
    let mut server = open();
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames": 4})).unwrap();
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let export = call(&mut server, "disasm.export", json!({})).unwrap();
    let regions = export["regions"].as_array().unwrap();
    assert_eq!(regions.len(), 2);
    assert_eq!(regions[0]["kind"], "data");
    assert_eq!(regions[1]["kind"], "code");
    assert_eq!(regions[1]["start"], 0x20);
    assert_eq!(regions[1]["end"], 0x28);
    let listing = call(&mut server, "disasm.export", json!({"format": "asm"})).unwrap();
    assert_eq!(listing["dialect"], "listing");
    assert!(listing["listing"].as_str().unwrap().contains("nop"));
}

#[test]
fn the_trace_keeps_the_newest_instructions() {
    let mut server = open();
    call(
        &mut server,
        "trace.enable",
        json!({"cpu": "m68k", "length": 3}),
    )
    .unwrap();
    call(&mut server, "run.step_frames", json!({"frames": 4})).unwrap();
    let trace = call(&mut server, "trace.get", json!({})).unwrap();
    assert_eq!(trace["total_recorded"], 4);
    assert_eq!(trace["dropped"], 1);
    let entries = trace["entries"].as_array().unwrap();
    let addresses: Vec<_> = entries.iter().map(|entry| &entry["pc"]).collect();
    assert_eq!(addresses, [0x22, 0x24, 0x26]);
    assert_eq!(entries[0]["cpu"], "m68k");
    assert_eq!(entries[0]["mnemonic"], "NOP");
    call(&mut server, "trace.disable", json!({})).unwrap();
    assert!(
        call(&mut server, "trace.get", json!({}))
            .unwrap_err()
            .contains("trace.enable")
    );
}

#[test]
fn a_script_checks_results_and_stops_at_a_failure() {
    let mut server = Server::new(Box::new(FakeOpener));
    let steps = json!([
        {"tool": "session.load_rom", "arguments": {"path": "fake"}},
        {"tool": "breakpoint.create", "arguments": {"address": "0x24"}},
        {
            "tool": "run.step_frames",
            "arguments": {"frames": 9},
            "expect": {"breakpoint_hit": {"handle": "${1.handle}", "pc": 0x24}},
        },
        {"tool": "run.start", "expect_error": "run.step_frames"},
        {"tool": "cpu.registers", "expect": {"pc": 0}},
        {"tool": "run.status"},
    ]);
    let report = call(&mut server, "script.run", json!({"steps": steps})).unwrap();
    assert_eq!(report["ok"], false);
    assert_eq!(report["completed"], 4);
    assert!(
        report["results"][4]["error"]
            .as_str()
            .unwrap()
            .contains("result.pc")
    );
}

#[test]
fn a_recording_replays_without_its_session() {
    let mut server = open();
    call(&mut server, "script.record_start", json!({})).unwrap();
    call(
        &mut server,
        "run.step_frames",
        json!({"session": "session-1", "frames": 2}),
    )
    .unwrap();
    call(&mut server, "run.start", json!({})).unwrap_err();
    let recorded = call(&mut server, "script.record_stop", json!({})).unwrap();
    assert_eq!(
        recorded["script"]["steps"],
        json!([{"tool": "run.step_frames", "arguments": {"frames": 2}}])
    );
}

struct CompareFake {
    system: String,
    fps_num: u64,
    fps_den: u64,
    width: u32,
    height: u32,
    border_x: u32,
    shift_x: i32,
    tint_r: i16,
    tone_hz: f64,
    mono: bool,
    fields: u64,
    pending_audio: Vec<crate::AudioChunk>,
    actions: Vec<String>,
    pad_history: Vec<u16>,
    refuse_save: bool,
}

impl CompareFake {
    #[allow(clippy::too_many_arguments)]
    fn new(
        system: &str,
        fps_num: u64,
        fps_den: u64,
        border_x: u32,
        shift_x: i32,
        tint_r: i16,
        tone_hz: f64,
        mono: bool,
    ) -> Self {
        Self {
            system: system.to_owned(),
            fps_num,
            fps_den,
            width: 32,
            height: 16,
            border_x,
            shift_x,
            tint_r,
            tone_hz,
            mono,
            fields: 0,
            pending_audio: Vec::new(),
            actions: Vec::new(),
            pad_history: Vec::new(),
            refuse_save: false,
        }
    }
}

impl Machine for CompareFake {
    fn info(&self) -> MachineInfo {
        MachineInfo {
            system: self.system.clone(),
            game: "af2".into(),
        }
    }
    fn av_info(&self) -> Option<crate::AvSummary> {
        Some(crate::AvSummary {
            width: self.width,
            height: self.height,
            fps_num: self.fps_num,
            fps_den: self.fps_den,
            sample_rate_num: 48_000,
            sample_rate_den: 1,
            aspect_num: 4,
            aspect_den: 3,
        })
    }
    fn take_audio(&mut self) -> Vec<crate::AudioChunk> {
        std::mem::take(&mut self.pending_audio)
    }
    fn console_action(&mut self, action: &str) -> Result<()> {
        self.actions.push(action.to_owned());
        Ok(())
    }
    fn available_options(&self) -> Vec<crate::OptionSummary> {
        vec![crate::OptionSummary {
            key: "neogeo_dip_free_play".into(),
            label: "Free play".into(),
            default: "off".into(),
            current: Some("on".into()),
            values: vec!["off".into(), "on".into()],
            takes_effect_on_load: false,
        }]
    }
    fn cut(&self) -> Time {
        Time {
            domain: DomainId::Md,
            edge: self.fields * 100,
        }
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn run_field(&mut self) -> Result<Option<StopReason>> {
        let samples_per_field = 800usize;
        let base_sample = self.fields as usize * samples_per_field;
        let mut samples = Vec::with_capacity(samples_per_field);
        for i in 0..samples_per_field {
            let t = (base_sample + i) as f64 / 48_000.0;
            let l = ((2.0 * std::f64::consts::PI * self.tone_hz * t).sin() * 12_000.0) as i16;
            let r = if self.mono {
                l
            } else {
                ((2.0 * std::f64::consts::PI * (self.tone_hz * 1.5) * t).sin() * 9_000.0) as i16
            };
            samples.push([l, r]);
        }
        self.pending_audio.push(crate::AudioChunk {
            sample_rate: 48_000.0,
            samples,
        });
        self.fields += 1;
        Ok(None)
    }
    fn input(&mut self, event: HostEvent) -> Result<()> {
        if let HostEventKind::Pad { port, buttons } = event.kind {
            if port > 1 {
                return Err(ToolError::new("unsupported port"));
            }
            self.pad_history.push(buttons);
        }
        Ok(())
    }
    fn probe(&mut self, _: ProbeOperation) -> Result<()> {
        Err(ToolError::new("no debugger"))
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap
    )]
    fn picture(&mut self) -> Result<Picture> {
        let mut rgb = vec![0u8; (self.width as usize) * (self.height as usize) * 3];
        // Fields 1..=2 are solid black (tests run.step_until non_solid/change).
        if self.fields <= 2 {
            return Ok(Picture {
                width: self.width,
                height: self.height,
                rgb,
            });
        }
        for y in 0..self.height {
            for x in self.border_x..self.width - self.border_x {
                let gx = (x as i32 - self.shift_x).clamp(0, self.width as i32 - 1) as u32;
                let base_r = ((gx * 7 + y * 5) & 0xff) as i16;
                let r = (base_r + self.tint_r).clamp(0, 255) as u8;
                let g = ((y * 15) & 0xff) as u8;
                let b = ((gx * 4 + 40) & 0xff) as u8;
                let idx = (y as usize * self.width as usize + x as usize) * 3;
                rgb[idx] = r;
                rgb[idx + 1] = g;
                rgb[idx + 2] = b;
            }
        }
        Ok(Picture {
            width: self.width,
            height: self.height,
            rgb,
        })
    }
    fn save_state(&mut self) -> Result<Vec<u8>> {
        if self.refuse_save {
            return Err(ToolError::new("unavailable checkpoint"));
        }
        Ok(self.fields.to_le_bytes().to_vec())
    }
    fn load_state(&mut self, state: Vec<u8>) -> Result<()> {
        let bytes: [u8; 8] = state.try_into().map_err(|_| ToolError::new("bad state"))?;
        self.fields = u64::from_le_bytes(bytes);
        Ok(())
    }
}

struct CompareOpener;

impl Opener for CompareOpener {
    fn open(&mut self, request: &LoadRequest) -> Result<Box<dyn Machine>> {
        match request.path.to_str() {
            Some("no-state") => {
                let mut fake = CompareFake::new("Fixture", 60, 1, 0, 0, 0, 440.0, false);
                fake.refuse_save = true;
                Ok(Box::new(fake))
            }
            Some("ng") => Ok(Box::new(CompareFake::new(
                "Neo Geo", 24_000_000, 405_504, 4, 0, 0, 440.0, false,
            ))),
            Some("32x") => Ok(Box::new(CompareFake::new(
                "32X", 53_693_175, 896_040, 0, 2, 40, 440.0, true,
            ))),
            _ => Err(ToolError::new("unknown test rom")),
        }
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn multi_session_compare_video_audio_and_controls_work() {
    let mut server = Server::new(Box::new(CompareOpener));

    let ng = call(
        &mut server,
        "session.load_rom",
        json!({"path": "ng", "name": "neogeo", "options": {"neogeo_dip_free_play": "on"}}),
    )
    .unwrap();
    assert_eq!(ng["name"], "neogeo");
    assert_eq!(ng["av"]["width"], 32);

    let s32x = call(
        &mut server,
        "session.load_rom",
        json!({"path": "32x", "name": "32x"}),
    )
    .unwrap();
    assert_eq!(s32x["name"], "32x");

    let list = call(&mut server, "session.list", json!({})).unwrap();
    assert_eq!(list["count"], 2);

    // Target neogeo explicitly without switching active session.
    let opts = call(&mut server, "session.options", json!({"session": "neogeo"})).unwrap();
    assert_eq!(opts["options"][0]["key"], "neogeo_dip_free_play");
    let coin = call(
        &mut server,
        "input.console",
        json!({"session": "neogeo", "action": "coin1", "step_frames": 1}),
    )
    .unwrap();
    assert_eq!(coin["accepted"], true);
    assert_eq!(coin["frames"], 1);

    // Neo Geo button mapping: A=bit8, B=bit0, C=bit1, D=bit9.
    let tap = call(
        &mut server,
        "input.tap",
        json!({"session": "neogeo", "neogeo_buttons": ["a", "c"], "hold_frames": 2, "wait_frames": 1}),
    )
    .unwrap();
    assert_eq!(tap["tapped"]["mask"], (1 << 8) | (1 << 1));
    assert_eq!(tap["frames"], 3);

    // Step 32X until non_solid (fields 1..=2 are black, field 3 is textured).
    let until = call(
        &mut server,
        "run.step_until",
        json!({"session": "32x", "mode": "non_solid", "max_frames": 10}),
    )
    .unwrap();
    assert_eq!(until["matched"], true);
    assert_eq!(until["frame"], 3);

    // Synchronized duration_ms step accounts for different native refresh rates.
    let step = call(
        &mut server,
        "compare.step",
        json!({"a": "neogeo", "b": "32x", "duration_ms": 1000, "clear_audio": true}),
    )
    .unwrap();
    // Neo Geo ~59.1856 Hz -> 59 frames; 32X ~59.9227 Hz -> 59 frames first second.
    assert_eq!(step["a"]["frames"], 59);
    assert_eq!(step["b"]["frames"], 59);
    let step2 = call(
        &mut server,
        "compare.step",
        json!({"a": "neogeo", "b": "32x", "duration_ms": 1000}),
    )
    .unwrap();
    // Fractional remainder catches up on 32X (~59.92 * 2 = 119.84 -> 60 frames).
    assert_eq!(step2["a"]["frames"], 59);
    assert_eq!(step2["b"]["frames"], 60);

    // Visual analysis spots Neo Geo's 4px left/right border.
    let analysis = call(&mut server, "video.analyze", json!({"session": "neogeo"})).unwrap();
    assert_eq!(analysis["borders"]["left"], 4);
    assert_eq!(analysis["borders"]["right"], 4);

    // Side-by-side frame compare detects positive red bias and reports hotspots.
    let cmp = call(
        &mut server,
        "compare.frames",
        json!({"a": "neogeo", "b": "32x", "trim_borders": true, "auto_align": true, "inline": false}),
    )
    .unwrap();
    assert!(
        cmp["metrics"]["channel_bias_b_minus_a"]["r"]
            .as_f64()
            .unwrap()
            > 10.0
    );
    assert!(cmp["metrics"]["mae_rgb"].as_f64().unwrap() > 0.0);

    // Screenshot with crop + scale + grid works cleanly.
    let shot = call(
        &mut server,
        "video.screenshot",
        json!({"session": "32x", "crop": {"x": 4, "y": 2, "width": 16, "height": 8}, "scale": 2, "grid": 8, "inline": false}),
    )
    .unwrap();
    assert_eq!(shot["width"], 16);
    assert_eq!(shot["height"], 8);
    assert_eq!(shot["output_width"], 24 + 32);
    assert_eq!(shot["output_height"], 12 + 16);

    // Audio analysis & comparison detect stereo vs mono and dominant 440 Hz tone.
    let aud = call(
        &mut server,
        "compare.audio",
        json!({"a": "neogeo", "b": "32x"}),
    )
    .unwrap();
    assert_eq!(aud["comparison"]["a"]["channel_mode"], "stereo");
    assert_eq!(aud["comparison"]["b"]["channel_mode"], "mono");
    assert_eq!(aud["comparison"]["delta"]["channel_mode_match"], false);
    let dom = aud["comparison"]["b"]["dominant_hz"].as_f64().unwrap();
    assert!((dom - 440.0).abs() < 60.0, "expected ~440 Hz, got {dom}");

    // Filmstrip produces 3 synchronized steps.
    let strip = call(
        &mut server,
        "compare.filmstrip",
        json!({"a": "neogeo", "b": "32x", "count": 3, "every_frames": 2, "inline": false}),
    )
    .unwrap();
    assert_eq!(strip["count"], 3);
    assert_eq!(strip["steps"].as_array().unwrap().len(), 3);

    // Shutting down one session keeps the other open.
    call(
        &mut server,
        "session.shutdown",
        json!({"session": "neogeo"}),
    )
    .unwrap();
    let list2 = call(&mut server, "session.list", json!({})).unwrap();
    assert_eq!(list2["count"], 1);
    call(&mut server, "session.shutdown", json!({"all": true})).unwrap();
    let list3 = call(&mut server, "session.list", json!({})).unwrap();
    assert_eq!(list3["count"], 0);
}

#[test]
#[allow(clippy::too_many_lines)]
fn compare_guardrails_checkpoints_and_find_frame_hold() {
    let mut server = Server::new(Box::new(CompareOpener));
    call(
        &mut server,
        "session.load_rom",
        json!({"path": "ng", "name": "neogeo"}),
    )
    .unwrap();
    call(
        &mut server,
        "session.load_rom",
        json!({"path": "32x", "name": "32x"}),
    )
    .unwrap();

    // Explicit blank name is refused and must not destroy the active session.
    assert!(
        call(
            &mut server,
            "session.load_rom",
            json!({"path": "ng", "name": "   "})
        )
        .unwrap_err()
        .contains("empty")
    );
    assert_eq!(
        call(&mut server, "session.list", json!({})).unwrap()["count"],
        2
    );

    // Unknown nested keys in input_a / crop are strictly rejected.
    assert!(
        call(
            &mut server,
            "compare.step",
            json!({"a": "neogeo", "b": "32x", "frames": 2, "input_b": {"md_buttons": ["a"], "hold_frame": 1}})
        )
        .unwrap_err()
        .contains("Unknown key")
    );
    assert!(
        call(
            &mut server,
            "compare.frames",
            json!({"a": "neogeo", "b": "32x", "crop_a": {"x": 0, "y": 0, "width": 8, "height": 8, "extra": 1}})
        )
        .unwrap_err()
        .contains("Unknown rectangle key")
    );

    // Step 4 frames so both sessions have audio and textured frames.
    call(
        &mut server,
        "compare.step",
        json!({"a": "neogeo", "b": "32x", "frames": 4}),
    )
    .unwrap();

    // Transactional compare.step: invalid port on B must not advance A or clear audio.
    let err = call(
        &mut server,
        "compare.step",
        json!({
            "a": "neogeo",
            "b": "32x",
            "frames": 2,
            "clear_audio": true,
            "input_a": {"neogeo_buttons": ["a"]},
            "input_b": {"port": 99, "md_buttons": ["a"]},
        }),
    )
    .unwrap_err();
    assert!(err.contains("unsupported port"));
    assert_eq!(
        call(&mut server, "run.status", json!({"session": "neogeo"})).unwrap()["frame"],
        4
    );
    assert_eq!(
        call(&mut server, "run.status", json!({"session": "32x"})).unwrap()["frame"],
        4
    );
    assert!(
        call(&mut server, "audio.status", json!({"session": "neogeo"})).unwrap()["retained_frames"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert_eq!(
        call(&mut server, "input.get", json!({"session": "neogeo"})).unwrap()["pads"],
        json!([])
    );

    // Checkpoints restore fractional step remainder, pad state, and clear future audio.
    call(
        &mut server,
        "state.save",
        json!({"session": "neogeo", "slot": "cp"}),
    )
    .unwrap();
    call(
        &mut server,
        "state.save",
        json!({"session": "32x", "slot": "cp"}),
    )
    .unwrap();
    assert_eq!(
        call(&mut server, "state.list", json!({"session": "neogeo"})).unwrap()["count"],
        1
    );
    let r1 = call(
        &mut server,
        "compare.step",
        json!({"a": "neogeo", "b": "32x", "duration_ms": 100}),
    )
    .unwrap();
    call(
        &mut server,
        "state.load",
        json!({"session": "neogeo", "slot": "cp"}),
    )
    .unwrap();
    call(
        &mut server,
        "state.load",
        json!({"session": "32x", "slot": "cp"}),
    )
    .unwrap();
    assert_eq!(
        call(&mut server, "audio.status", json!({"session": "neogeo"})).unwrap()["retained_frames"],
        0
    );
    let r2 = call(
        &mut server,
        "compare.step",
        json!({"a": "neogeo", "b": "32x", "duration_ms": 100}),
    )
    .unwrap();
    assert_eq!(r1["a"]["frames"], r2["a"]["frames"]);
    assert_eq!(r1["b"]["frames"], r2["b"]["frames"]);

    // compare.audio refuses when either session has empty audio.
    call(&mut server, "audio.clear", json!({"session": "neogeo"})).unwrap();
    assert!(
        call(
            &mut server,
            "compare.audio",
            json!({"a": "neogeo", "b": "32x"})
        )
        .unwrap_err()
        .contains("no captured audio")
    );

    // Zero-overlap offset is rejected; small crop auto_align keeps >= 50% overlap.
    assert!(
        call(
            &mut server,
            "compare.frames",
            json!({"a": "neogeo", "b": "32x", "crop_a": {"x": 0, "y": 0, "width": 8, "height": 8}, "crop_b": {"x": 0, "y": 0, "width": 8, "height": 8}, "offset_x": 16, "inline": false})
        )
        .unwrap_err()
        .contains("zero overlapping")
    );
    let aligned = call(
        &mut server,
        "compare.frames",
        json!({"a": "neogeo", "b": "32x", "crop_a": {"x": 0, "y": 0, "width": 8, "height": 8}, "crop_b": {"x": 0, "y": 0, "width": 8, "height": 8}, "auto_align": true, "inline": false}),
    )
    .unwrap();
    assert!(aligned["metrics"]["overlap_pct"].as_f64().unwrap() >= 50.0);

    // compare.find_frame scans forward, respects exclude_regions and restores best frame
    // while keeping native (uncropped) restored picture dimensions and fractional remainder.
    // Note: `r2` above ran 100ms on Neo Geo (~59.1856 Hz -> 5 frames, leaving ~0.92 remainder).
    assert_eq!(r2["a"]["frames"], 5);
    let found = call(
        &mut server,
        "compare.find_frame",
        json!({
            "a": "neogeo",
            "b": "32x",
            "search": "a",
            "max_frames": 5,
            "crop_a": {"x": 4, "y": 0, "width": 24, "height": 16},
            "exclude_regions": [{"x": 0, "y": 0, "width": 4, "height": 16}],
            "restore_best": true,
        }),
    )
    .unwrap();
    assert!(found["restored_frame"].as_u64().is_some());
    assert!(!found["top_matches"].as_array().unwrap().is_empty());
    // Restored picture must keep native 32x16 dimensions, not the 24x16 search crop.
    let shot_after = call(
        &mut server,
        "video.screenshot",
        json!({"session": "neogeo", "inline": false}),
    )
    .unwrap();
    assert_eq!(shot_after["width"], 32);
    assert_eq!(shot_after["height"], 16);
    // Preserved fractional remainder (~0.92 + 5.92 = 6.84 -> 6 frames, not 5).
    let after_rem = call(
        &mut server,
        "compare.step",
        json!({"a": "neogeo", "b": "32x", "duration_ms": 100}),
    )
    .unwrap();
    assert_eq!(after_rem["a"]["frames"], 6);
}

#[test]
fn audio_capture_ignores_non_finite_sample_rates() {
    let mut cap = crate::audio::AudioBuffer::default();
    cap.push_chunk(&crate::AudioChunk {
        sample_rate: f64::NAN,
        samples: vec![[1000, -1000]; 32],
    });
    cap.push_chunk(&crate::AudioChunk {
        sample_rate: f64::INFINITY,
        samples: vec![[1000, -1000]; 32],
    });
    assert_eq!(cap.len(), 0);
    assert!(cap.native_rate_hz.is_none());

    cap.push_chunk(&crate::AudioChunk {
        sample_rate: 48_000.0,
        samples: vec![[1234, -1234]; 16],
    });
    assert_eq!(cap.len(), 16);
    assert_eq!(cap.native_rate_hz, Some(48_000.0));
}

fn assert_close(actual: f64, expected: f64, tol: f64, label: &str) {
    assert!(
        (actual - expected).abs() <= tol,
        "{label}: expected {expected} +/- {tol}, got {actual}"
    );
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn stereo_sine_frames(
    frames: usize,
    freq_hz: f64,
    amp_l: f64,
    amp_r: f64,
    dc_l: i16,
    dc_r: i16,
) -> Vec<[i16; 2]> {
    let rate = f64::from(crate::audio::CAPTURE_RATE);
    (0..frames)
        .map(|i| {
            let phase = 2.0 * std::f64::consts::PI * freq_hz * (i as f64) / rate;
            let s = phase.sin();
            let l = ((amp_l * s).round() as i32 + i32::from(dc_l))
                .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
            let r = ((amp_r * s).round() as i32 + i32::from(dc_r))
                .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
            [l, r]
        })
        .collect()
}

#[test]
fn audio_analyze_pure_dc_offset_reports_ac_silence_and_preserves_raw() {
    // Mega Drive YM2612/PSG silent-screen hardware DAC DC bias (~0.0154 full scale).
    let genesis_dc = vec![[505i16, 505i16]; 48_000];
    let stats = crate::audio::analyze_pcm(&genesis_dc);
    let out = stats.to_json(Some(53_267.0), true);

    // Raw metrics remain 100% backward-compatible and preserve the DC bias.
    assert_close(out["dc_offset_l"].as_f64().unwrap(), 0.0154, 1e-4, "dc_l");
    assert_close(out["dc_offset_r"].as_f64().unwrap(), 0.0154, 1e-4, "dc_r");
    assert_close(out["rms_l_db"].as_f64().unwrap(), -36.24, 0.02, "rms_l_db");
    assert_close(out["rms_r_db"].as_f64().unwrap(), -36.24, 0.02, "rms_r_db");
    assert_close(
        out["rms_mono_db"].as_f64().unwrap(),
        -36.24,
        0.02,
        "rms_mono_db",
    );
    assert_eq!(out["peak_l"], 505);
    assert_eq!(out["peak_r"], 505);
    assert_close(out["peak_db"].as_f64().unwrap(), -36.24, 0.02, "peak_db");
    assert_close(
        out["silence_ratio"].as_f64().unwrap(),
        0.0,
        1e-6,
        "silence_ratio",
    );
    assert_eq!(out["channel_mode"], "mono");
    assert_close(
        out["zero_crossing_hz_l"].as_f64().unwrap(),
        0.0,
        1e-6,
        "zcr_l",
    );
    assert_close(
        out["zero_crossing_hz_r"].as_f64().unwrap(),
        0.0,
        1e-6,
        "zcr_r",
    );
    let raw_env = out["envelope_db"].as_array().unwrap();
    assert_eq!(raw_env.len(), 40);
    for v in raw_env {
        assert_close(v.as_f64().unwrap(), -36.24, 0.02, "raw envelope_db");
    }

    // DC-blocked (AC) metrics report silence matching the -120.0 dBFS floor convention.
    assert_close(
        out["ac_rms_l_db"].as_f64().unwrap(),
        -120.0,
        1e-6,
        "ac_rms_l_db",
    );
    assert_close(
        out["ac_rms_r_db"].as_f64().unwrap(),
        -120.0,
        1e-6,
        "ac_rms_r_db",
    );
    assert_close(
        out["ac_rms_mono_db"].as_f64().unwrap(),
        -120.0,
        1e-6,
        "ac_rms_mono_db",
    );
    assert_eq!(out["ac_peak_l"], 0);
    assert_eq!(out["ac_peak_r"], 0);
    assert_close(
        out["ac_peak_db"].as_f64().unwrap(),
        -120.0,
        1e-6,
        "ac_peak_db",
    );
    assert_close(
        out["ac_silence_ratio"].as_f64().unwrap(),
        1.0,
        1e-6,
        "ac_silence_ratio",
    );
    assert_eq!(out["ac_channel_mode"], "silent");
    let ac_env = out["ac_envelope_db"].as_array().unwrap();
    assert_eq!(ac_env.len(), 40);
    for v in ac_env {
        assert_close(v.as_f64().unwrap(), -120.0, 1e-6, "ac_envelope_db");
    }
}

#[test]
fn audio_analyze_asymmetric_dc_and_empty_pcm_report_ac_silence() {
    // Asymmetric L/R DC bias over a prime sample count stays silent in AC.
    let asym_dc = vec![[505i16, -300i16]; 997];
    let asym_out = crate::audio::analyze_pcm(&asym_dc).to_json(None, true);
    assert_close(
        asym_out["dc_offset_l"].as_f64().unwrap(),
        0.0154,
        1e-4,
        "asym dc_l",
    );
    assert_close(
        asym_out["dc_offset_r"].as_f64().unwrap(),
        -0.0092,
        1e-4,
        "asym dc_r",
    );
    assert_close(
        asym_out["ac_rms_l_db"].as_f64().unwrap(),
        -120.0,
        1e-6,
        "asym ac_rms_l_db",
    );
    assert_close(
        asym_out["ac_rms_r_db"].as_f64().unwrap(),
        -120.0,
        1e-6,
        "asym ac_rms_r_db",
    );
    assert_close(
        asym_out["ac_rms_mono_db"].as_f64().unwrap(),
        -120.0,
        1e-6,
        "asym ac_rms_mono_db",
    );
    assert_eq!(asym_out["ac_peak_l"], 0);
    assert_eq!(asym_out["ac_peak_r"], 0);
    assert_eq!(asym_out["ac_channel_mode"], "silent");
    assert_close(
        asym_out["ac_silence_ratio"].as_f64().unwrap(),
        1.0,
        1e-6,
        "asym ac_silence_ratio",
    );

    // Empty PCM initializes all AC fields to silence defaults.
    let empty_out = crate::audio::analyze_pcm(&[]).to_json(None, true);
    assert_close(
        empty_out["ac_rms_mono_db"].as_f64().unwrap(),
        -120.0,
        1e-6,
        "empty ac_rms_mono_db",
    );
    assert_eq!(empty_out["ac_peak_l"], 0);
    assert_eq!(empty_out["ac_peak_r"], 0);
    assert_close(
        empty_out["ac_peak_db"].as_f64().unwrap(),
        -120.0,
        1e-6,
        "empty ac_peak_db",
    );
    assert_close(
        empty_out["ac_silence_ratio"].as_f64().unwrap(),
        1.0,
        1e-6,
        "empty ac_silence_ratio",
    );
    assert_eq!(empty_out["ac_channel_mode"], "silent");
    assert!(empty_out["ac_envelope_db"].as_array().unwrap().is_empty());
}

#[test]
fn audio_analyze_single_frame_and_extreme_asymmetric_ac_peaks() {
    // A single frame has zero AC variance regardless of DC bias.
    let single_frame = [[505i16, -300i16]];
    let single_out = crate::audio::analyze_pcm(&single_frame).to_json(None, true);
    assert_close(
        single_out["ac_rms_mono_db"].as_f64().unwrap(),
        -120.0,
        1e-6,
        "single ac_rms_mono_db",
    );
    assert_eq!(single_out["ac_peak_l"], 0);
    assert_eq!(single_out["ac_peak_r"], 0);
    assert_close(
        single_out["ac_silence_ratio"].as_f64().unwrap(),
        1.0,
        1e-6,
        "single ac_silence_ratio",
    );
    assert_eq!(single_out["ac_channel_mode"], "silent");
    assert_eq!(single_out["ac_envelope_db"], json!([-120.0]));

    // Extreme asymmetric [MIN, MAX, MAX]: mean = 10,922, peak deviation = 43,690 (+2.50 dBFS).
    let extreme = [
        [i16::MIN, i16::MIN],
        [i16::MAX, i16::MAX],
        [i16::MAX, i16::MAX],
    ];
    let extreme_out = crate::audio::analyze_pcm(&extreme).to_json(None, false);
    assert_eq!(extreme_out["peak_l"], 32_768);
    assert_eq!(extreme_out["peak_r"], 32_768);
    assert_eq!(extreme_out["clipping_samples"], 6);
    assert_eq!(extreme_out["ac_peak_l"], 43_690);
    assert_eq!(extreme_out["ac_peak_r"], 43_690);
    assert_close(
        extreme_out["ac_peak_db"].as_f64().unwrap(),
        2.50,
        0.01,
        "extreme ac_peak_db",
    );
}

#[test]
fn audio_compare_dc_biased_ac_sine_matches_centered_ac_sine() {
    // 0.5 s at 48 kHz = 24,000 frames = 220 exact cycles of 440 Hz.
    let centered = stereo_sine_frames(24_000, 440.0, 8_000.0, 4_000.0, 0, 0);
    let dc_biased = stereo_sine_frames(24_000, 440.0, 8_000.0, 4_000.0, 505, 505);
    let cmp = crate::audio::compare_pcm(&dc_biased, Some(53_267.0), &centered, Some(48_000.0));

    // Raw metrics reflect the DC bias on session A.
    assert_close(
        cmp["a"]["dc_offset_l"].as_f64().unwrap(),
        0.0154,
        1e-4,
        "a dc_offset_l",
    );
    assert_close(
        cmp["a"]["dc_offset_r"].as_f64().unwrap(),
        0.0154,
        1e-4,
        "a dc_offset_r",
    );
    assert_close(
        cmp["b"]["dc_offset_l"].as_f64().unwrap(),
        0.0,
        1e-4,
        "b dc_offset_l",
    );
    assert_eq!(cmp["a"]["peak_l"], 8_505);
    assert_eq!(cmp["b"]["peak_l"], 8_000);
    assert_eq!(cmp["a"]["peak_r"], 4_505);
    assert_eq!(cmp["b"]["peak_r"], 4_000);
    assert!(
        cmp["delta"]["rms_mono_db"].as_f64().unwrap() < -0.01,
        "raw rms_mono_db delta should reflect DC inflation on A"
    );
    assert!(
        cmp["delta"]["rms_r_db"].as_f64().unwrap() < -0.1,
        "raw rms_r_db delta should reflect DC inflation on A"
    );

    // DC-blocked AC metrics match identically between DC-biased and centered PCM.
    assert_eq!(cmp["a"]["ac_peak_l"], 8_000);
    assert_eq!(cmp["b"]["ac_peak_l"], 8_000);
    assert_eq!(cmp["a"]["ac_peak_r"], 4_000);
    assert_eq!(cmp["b"]["ac_peak_r"], 4_000);
    assert_close(
        cmp["a"]["ac_rms_mono_db"].as_f64().unwrap(),
        cmp["b"]["rms_mono_db"].as_f64().unwrap(),
        1e-6,
        "a ac_rms_mono_db vs b raw rms_mono_db",
    );
    assert_close(
        cmp["delta"]["ac_rms_mono_db"].as_f64().unwrap(),
        0.0,
        1e-6,
        "delta ac_rms_mono_db",
    );
    assert_close(
        cmp["delta"]["ac_rms_l_db"].as_f64().unwrap(),
        0.0,
        1e-6,
        "delta ac_rms_l_db",
    );
    assert_close(
        cmp["delta"]["ac_rms_r_db"].as_f64().unwrap(),
        0.0,
        1e-6,
        "delta ac_rms_r_db",
    );
    assert_close(
        cmp["delta"]["ac_peak_db"].as_f64().unwrap(),
        0.0,
        1e-6,
        "delta ac_peak_db",
    );
    assert_close(
        cmp["delta"]["ac_silence_ratio"].as_f64().unwrap(),
        0.0,
        1e-6,
        "delta ac_silence_ratio",
    );
    assert_eq!(cmp["a"]["ac_channel_mode"], "stereo");
    assert_eq!(cmp["b"]["ac_channel_mode"], "stereo");
    assert_eq!(cmp["delta"]["ac_channel_mode_match"], true);

    // Left-only AC tone on top of symmetric DC bias classifies as left_only in AC.
    let left_only_dc = stereo_sine_frames(24_000, 440.0, 4_000.0, 0.0, 505, 505);
    let left_stats = crate::audio::analyze_pcm(&left_only_dc);
    assert_eq!(left_stats.channel_mode, "stereo");
    assert_eq!(left_stats.ac_channel_mode, "left_only");
}

#[test]
fn audio_compare_dc_biased_envelope_and_lag_parity() {
    // Five 200 ms segments (9,600 frames each = 88 exact cycles of 440 Hz):
    // silent, quiet (400), medium (900), quiet (400), silent.
    let segment_amps = [0.0, 400.0, 900.0, 400.0, 0.0];
    let mut centered = Vec::with_capacity(48_000);
    let mut dc_biased = Vec::with_capacity(48_000);
    for amp in segment_amps {
        centered.extend(stereo_sine_frames(9_600, 440.0, amp, amp, 0, 0));
        dc_biased.extend(stereo_sine_frames(9_600, 440.0, amp, amp, 505, 505));
    }

    let cmp = crate::audio::compare_pcm(&dc_biased, Some(53_267.0), &centered, Some(48_000.0));
    assert_close(
        cmp["a"]["silence_ratio"].as_f64().unwrap(),
        0.0,
        1e-6,
        "raw a silence_ratio",
    );
    assert_close(
        cmp["b"]["silence_ratio"].as_f64().unwrap(),
        0.4,
        1e-6,
        "raw b silence_ratio",
    );
    assert_close(
        cmp["delta"]["silence_ratio"].as_f64().unwrap(),
        0.4,
        1e-6,
        "raw delta silence_ratio",
    );
    assert_close(
        cmp["a"]["ac_silence_ratio"].as_f64().unwrap(),
        0.4,
        1e-6,
        "ac a silence_ratio",
    );
    assert_close(
        cmp["b"]["ac_silence_ratio"].as_f64().unwrap(),
        0.4,
        1e-6,
        "ac b silence_ratio",
    );
    assert_close(
        cmp["delta"]["ac_silence_ratio"].as_f64().unwrap(),
        0.0,
        1e-6,
        "ac delta silence_ratio",
    );
    assert_close(
        cmp["delta"]["ac_rms_mono_db"].as_f64().unwrap(),
        0.0,
        1e-6,
        "ac delta rms_mono_db",
    );
    assert_close(
        cmp["delta"]["ac_peak_db"].as_f64().unwrap(),
        0.0,
        1e-6,
        "ac delta peak_db",
    );
    assert_close(
        cmp["delta"]["ac_envelope_correlation"].as_f64().unwrap(),
        1.0,
        1e-4,
        "ac_envelope_correlation",
    );
    assert_close(
        cmp["delta"]["ac_envelope_best_lag_ms"].as_f64().unwrap(),
        0.0,
        1e-6,
        "ac_envelope_best_lag_ms",
    );
    // Raw envelope correlation is degraded by sqrt(E^2 + DC^2) warping.
    let raw_corr = cmp["delta"]["envelope_correlation"].as_f64().unwrap();
    assert!(
        raw_corr < 0.99,
        "expected DC bias to warp raw envelope correlation below 0.99, got {raw_corr}"
    );

    // A 40 ms (1,920 frames) delayed centered burst still recovers exact +40 ms lag in AC.
    let mut delayed = vec![[0i16, 0i16]; 1_920];
    delayed.extend_from_slice(&centered[..centered.len() - 1_920]);
    let cmp_lag = crate::audio::compare_pcm(&dc_biased, Some(53_267.0), &delayed, Some(48_000.0));
    assert!(
        cmp_lag["delta"]["ac_envelope_correlation"]
            .as_f64()
            .unwrap()
            > 0.999
    );
    assert_close(
        cmp_lag["delta"]["ac_envelope_best_lag_ms"]
            .as_f64()
            .unwrap(),
        40.0,
        1e-6,
        "delayed ac_envelope_best_lag_ms",
    );
}

#[test]
fn audio_analyze_dc_biased_envelope_buckets_match_centered_raw() {
    let segment_amps = [0.0, 400.0, 900.0, 400.0, 0.0];
    let mut centered = Vec::with_capacity(48_000);
    let mut dc_biased = Vec::with_capacity(48_000);
    for amp in segment_amps {
        centered.extend(stereo_sine_frames(9_600, 440.0, amp, amp, 0, 0));
        dc_biased.extend(stereo_sine_frames(9_600, 440.0, amp, amp, 505, 505));
    }

    let centered_stats = crate::audio::analyze_pcm(&centered);
    let biased_stats = crate::audio::analyze_pcm(&dc_biased);
    assert_eq!(centered_stats.envelope_db.len(), 40);
    assert_eq!(biased_stats.ac_envelope_db.len(), 40);
    assert!(
        biased_stats
            .ac_envelope_db
            .iter()
            .any(|&db| db > -40.0 && db < -30.0)
    );
    assert!(
        biased_stats
            .ac_envelope_db
            .iter()
            .any(|&db| (db + 120.0).abs() <= 1e-6)
    );
    for (ac_db, raw_db) in biased_stats
        .ac_envelope_db
        .iter()
        .zip(&centered_stats.envelope_db)
    {
        assert_close(*ac_db, *raw_db, 1e-4, "40-bucket ac_envelope_db parity");
    }
}

#[test]
fn audio_compare_pure_dc_silence_matches_centered_silence_in_ac() {
    // Pure Genesis silent DC bias vs centered PC silence matches completely in AC.
    let genesis_silent_dc = vec![[505i16, 505i16]; 48_000];
    let centered_silence = vec![[0i16, 0i16]; 48_000];
    let cmp_silent = crate::audio::compare_pcm(
        &genesis_silent_dc,
        Some(53_267.0),
        &centered_silence,
        Some(48_000.0),
    );
    assert_eq!(cmp_silent["delta"]["channel_mode_match"], false);
    assert_eq!(cmp_silent["delta"]["ac_channel_mode_match"], true);
    assert_close(
        cmp_silent["delta"]["rms_mono_db"].as_f64().unwrap(),
        -83.76,
        0.02,
        "silent raw rms_mono_db delta",
    );
    assert_close(
        cmp_silent["delta"]["ac_rms_mono_db"].as_f64().unwrap(),
        0.0,
        1e-6,
        "silent ac_rms_mono_db delta",
    );
    assert_close(
        cmp_silent["delta"]["ac_peak_db"].as_f64().unwrap(),
        0.0,
        1e-6,
        "silent ac_peak_db delta",
    );
    assert_close(
        cmp_silent["delta"]["ac_silence_ratio"].as_f64().unwrap(),
        0.0,
        1e-6,
        "silent ac_silence_ratio delta",
    );
    assert!(cmp_silent["delta"]["envelope_correlation"].is_null());
    assert!(cmp_silent["delta"]["ac_envelope_correlation"].is_null());
    assert!(cmp_silent["delta"]["ac_envelope_best_lag_ms"].is_null());
}

const AUDIO_STATS_KEYS: &[&str] = &[
    "frames",
    "sample_rate",
    "native_sample_rate",
    "duration_ms",
    "rms_l_db",
    "rms_r_db",
    "rms_mono_db",
    "ac_rms_l_db",
    "ac_rms_r_db",
    "ac_rms_mono_db",
    "peak_l",
    "peak_r",
    "peak_db",
    "ac_peak_l",
    "ac_peak_r",
    "ac_peak_db",
    "dc_offset_l",
    "dc_offset_r",
    "silence_ratio",
    "ac_silence_ratio",
    "clipping_samples",
    "channel_mode",
    "ac_channel_mode",
    "stereo_correlation",
    "zero_crossing_hz_l",
    "zero_crossing_hz_r",
    "dominant_hz",
    "bands_db",
];

const COMPARE_AUDIO_DELTA_KEYS: &[&str] = &[
    "duration_ms",
    "rms_mono_db",
    "rms_l_db",
    "rms_r_db",
    "ac_rms_mono_db",
    "ac_rms_l_db",
    "ac_rms_r_db",
    "peak_db",
    "ac_peak_db",
    "silence_ratio",
    "ac_silence_ratio",
    "channel_mode_match",
    "ac_channel_mode_match",
    "bands_db",
    "envelope_correlation",
    "envelope_best_lag_ms",
    "ac_envelope_correlation",
    "ac_envelope_best_lag_ms",
];

const BAND_KEYS: &[&str] = &["sub_bass", "bass", "low_mid", "mid", "high_mid", "treble"];

fn assert_keys_present(obj: &Value, keys: &[&str], label: &str) {
    for &key in keys {
        assert!(
            obj.get(key).is_some(),
            "{label} missing expected key `{key}`"
        );
    }
}

fn assert_bands_numeric(bands: &Value, label: &str) {
    for &key in BAND_KEYS {
        assert!(
            bands.get(key).and_then(Value::as_f64).is_some(),
            "{label}.bands_db missing numeric key `{key}`"
        );
    }
}

#[test]
fn audio_analyze_and_compare_mcp_json_backward_compatibility() {
    let mut server = Server::new(Box::new(CompareOpener));
    call(
        &mut server,
        "session.load_rom",
        json!({"path": "ng", "name": "neogeo"}),
    )
    .unwrap();
    call(
        &mut server,
        "session.load_rom",
        json!({"path": "32x", "name": "32x"}),
    )
    .unwrap();
    call(
        &mut server,
        "compare.step",
        json!({"a": "neogeo", "b": "32x", "frames": 6}),
    )
    .unwrap();

    let analysis = call(&mut server, "audio.analyze", json!({"session": "32x"})).unwrap();
    assert_keys_present(&analysis, AUDIO_STATS_KEYS, "audio.analyze");
    assert_keys_present(
        &analysis,
        &["envelope_db", "ac_envelope_db"],
        "audio.analyze",
    );
    assert_bands_numeric(&analysis["bands_db"], "audio.analyze");
    assert!(analysis["rms_mono_db"].is_f64());
    assert!(analysis["ac_rms_mono_db"].is_f64());
    assert!(analysis["ac_peak_l"].is_u64());
    assert!(analysis["ac_peak_r"].is_u64());
    assert!(analysis["ac_channel_mode"].is_string());
    assert_eq!(
        analysis["envelope_db"].as_array().unwrap().len(),
        analysis["ac_envelope_db"].as_array().unwrap().len()
    );

    let compared = call(
        &mut server,
        "compare.audio",
        json!({"a": "neogeo", "b": "32x"}),
    )
    .unwrap();
    for side in ["a", "b"] {
        let stats = &compared["comparison"][side];
        let label = format!("compare.audio {side}");
        assert_keys_present(stats, AUDIO_STATS_KEYS, &label);
        assert_bands_numeric(&stats["bands_db"], &label);
        assert!(stats["ac_rms_mono_db"].is_f64());
        assert!(stats["ac_channel_mode"].is_string());
        assert!(stats.get("envelope_db").is_none());
        assert!(stats.get("ac_envelope_db").is_none());
    }
    let delta = &compared["comparison"]["delta"];
    assert_keys_present(delta, COMPARE_AUDIO_DELTA_KEYS, "compare.audio delta");
    assert_bands_numeric(&delta["bands_db"], "compare.audio delta");
    assert!(delta["ac_rms_mono_db"].is_f64());
    assert!(delta["ac_peak_db"].is_f64());
    assert!(delta["ac_silence_ratio"].is_f64());
    assert!(delta["channel_mode_match"].is_boolean());
    assert!(delta["ac_channel_mode_match"].is_boolean());
}

mod cabinet;
mod cdl_mesen;
mod controllers;
mod disasm_analyze;
mod driving;
mod evidence;
mod interchange;
mod layout;
mod machine;
#[cfg(all(unix, target_endian = "little"))]
mod mame;
mod mars;
mod md;
mod md_cdc;
mod md_chains;
mod movie;
pub(crate) mod native;
mod neogeo;
mod provenance;
mod sms;
mod symbols;
mod trace_diff;

#[test]
fn libretro_requires_explicit_session_open_and_host_support() {
    let mut server = open();
    for args in [
        json!({"rom":"game","system":"libretro"}),
        json!({"rom":"game","system":"libretro","core":" "}),
        json!({"rom":"game","system":"libretro","core":"demo","args":[]}),
        json!({"rom":"game","system":"libretro","core":"demo","a8":{}}),
        json!({"rom":"game","system":"md","core":"demo"}),
        json!({"rom":"game","path":"other","system":"libretro","core":"demo"}),
    ] {
        assert!(call(&mut server, "session.open", args).is_err());
    }
    let args = json!({"rom":"game","system":"libretro","core":"demo"});
    assert!(call(&mut server, "session.load_rom", args.clone()).is_err());
    assert!(
        call(&mut server, "session.open", args)
            .unwrap_err()
            .contains("unavailable")
    );
    assert!(call(&mut server, "libretro.cores", json!({})).is_err());
    assert_eq!(
        call(&mut server, "session.list", json!({})).unwrap()["count"],
        1
    );
}

#[test]
#[allow(clippy::cast_possible_truncation)]
fn ac_coupling_removes_an_offset_and_keeps_a_tone() {
    let mut idle = vec![[505, -505]; 4800];
    crate::audio::ac_couple(&mut idle);
    assert!(idle.iter().all(|&frame| frame == [0; 2]));

    let mut step = vec![[505, 0]; 24_001];
    step[0] = [0; 2];
    crate::audio::ac_couple(&mut step);
    assert_eq!((step[1], step[24_000]), ([505, 0], [0; 2]));
    assert!(step[1..].windows(2).all(|pair| pair[1][0] <= pair[0][0]));

    let rate = f64::from(crate::audio::CAPTURE_RATE);
    for hz in [100.0, 1000.0] {
        let mut tone: Vec<_> = (0..48_000)
            .map(|n| {
                let sine = (std::f64::consts::TAU * hz * f64::from(n) / rate).sin();
                [(505.0 + 10_000.0 * sine).round() as i16; 2]
            })
            .collect();
        crate::audio::ac_couple(&mut tone);
        let tail = tone[24_000..].iter().map(|frame| frame[0]);
        let (low, high) = (tail.clone().min().unwrap(), tail.max().unwrap());
        assert!((9_950..=10_050).contains(&high), "{hz}: {high}");
        assert!((-10_050..=-9_950).contains(&low), "{hz}: {low}");
    }

    let mut swing = [[i16::MIN, i16::MAX], [i16::MAX, i16::MIN]];
    crate::audio::ac_couple(&mut swing);
    assert_eq!(swing, [[0; 2], [i16::MAX, i16::MIN]]);
    crate::audio::ac_couple(&mut []);
}
