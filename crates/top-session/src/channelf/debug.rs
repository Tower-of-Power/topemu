// SPDX-License-Identifier: MPL-2.0
//! Channel F session debugger. Keep history and stop policy on the host.
//! PC rules fire at an opcode fetch, after the previous instruction's
//! effects and before the new opcode does any work. A resumed run starts
//! past that event, even when the program branches back to the same PC.

use alloc::{
    boxed::Box,
    collections::{BTreeMap, VecDeque},
    string::{String, ToString},
    vec,
    vec::Vec,
};

use top_core::{
    Play, Slot, System, av,
    channelf::{
        ChannelF, ChannelFExt, Colour, Machine,
        debug::{self, BusCycle, Driver, Instruction, Op, Romc, Source, WriteLatches},
    },
};
use top_host_api::{
    AccessFilter, AccessKind, AccessPhase, AccessSpace, AddressSpace, CHANNELF_BUS as BUS,
    CHANNELF_CELLS as CELLS, CHANNELF_CPU as CPU, CHANNELF_PORTS as PORTS, CHANNELF_RAM as RAM,
    CHANNELF_ROMC as ROMC, CHANNELF_SCRATCH as SCRATCH, ChannelFCycle, ChannelFDevice,
    ChannelFDriver, ChannelFPorts, ChannelFProbeExt, ChannelFProcessor, ChannelFTrace,
    ChannelFVideo, DebugCpu, DebugError, DebugStop, LastWriter, ListingLine, Location, Probe,
    Register, RegisterFlag, Rule, RuleAction, RuleHit, RuleHitCategory, RuleId, RuleOptions,
    RuleSelector, RuleStatus, RuleTrigger, SourceId, StepUnit, StopDetail, StopReason, Time,
};

use super::{ChannelFSession, WINDOW_CELLS, WINDOW_LINES};
use crate::{debug::STEP_FIELDS, system::stopped};

const TRACE_LEN: usize = 256;
const HITS: usize = 128;
const SPACES: &[(AddressSpace, &str)] = &[
    (BUS, "F8"),
    (SCRATCH, "3850 RAM"),
    (CELLS, "VRAM"),
    (PORTS, "I/O"),
    (ROMC, "ROMC"),
    (RAM, "2102 / 3853 RAM"),
];

fn cpu(source: SourceId) -> Result<(), DebugError> {
    if source == CPU {
        Ok(())
    } else {
        Err(DebugError::InvalidTarget)
    }
}

fn address(pc: u32) -> Result<u16, DebugError> {
    u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)
}

const fn driver(device: Driver) -> ChannelFDriver {
    match device {
        Driver::Cpu => ChannelFDriver::Cpu,
        Driver::Psu(page) => ChannelFDriver::Psu(page),
        Driver::Smi => ChannelFDriver::Smi,
        Driver::Conflict => ChannelFDriver::Conflict,
        Driver::Undriven => ChannelFDriver::Undriven,
    }
}

fn location(machine: &Machine, fetch: Option<Source>) -> Option<Location> {
    let pc = fetch?.pc0?;
    let mut code = machine.instruction(pc);
    code.bytes[0] = machine.board().cpu().opcode()?;
    Some(Location {
        pc: pc.into(),
        bytes: code.bytes[..usize::from(code.length())].to_vec(),
        complete: true,
        label: None,
    })
}

enum Trigger {
    Pc(u16),
    Access(AccessFilter),
}

impl Trigger {
    fn new(rule: &Rule) -> Result<(Self, bool), DebugError> {
        cpu(rule.source)?;
        let plain = RuleOptions::default();
        let (trigger, options) = match &rule.selector {
            RuleSelector::Instruction { pc } => (Self::Pc(address(*pc)?), &plain),
            RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(pc),
                options,
            } => (Self::Pc(address(*pc)?), options),
            RuleSelector::Access {
                space,
                addresses,
                kind,
                lanes,
                phase,
                value,
                status,
                action: RuleAction::Stop,
            } => (
                Self::Access(AccessFilter {
                    space: *space,
                    addresses: addresses.clone(),
                    kind: *kind,
                    lanes: *lanes,
                    phase: *phase,
                    value: *value,
                    status: *status,
                }),
                &plain,
            ),
            RuleSelector::ConditionalAccess { access, options } => {
                (Self::Access(access.clone()), options)
            }
            _ => return Err(DebugError::Unsupported),
        };
        if options.action != RuleAction::Stop
            || options.every.is_some()
            || options.condition.is_some()
        {
            return Err(DebugError::Unsupported);
        }
        if let Self::Access(filter) = &trigger {
            let AccessSpace::Architectural(space) = filter.space else {
                return Err(DebugError::Unsupported);
            };
            let limit = match (space, filter.kind) {
                (ROMC, AccessKind::Read) => 32,
                (SCRATCH, AccessKind::Write) => 64,
                (PORTS, AccessKind::Write) => 256,
                _ => return Err(DebugError::Unsupported),
            };
            if filter.phase != AccessPhase::Post || filter.status.is_some() {
                return Err(DebugError::Unsupported);
            }
            if filter.addresses.is_empty()
                || *filter.addresses.end() >= limit
                || filter.lanes > 1
                || filter.value.is_some_and(|v| v > 255)
            {
                return Err(DebugError::InvalidTarget);
            }
        }
        Ok((trigger, options.once))
    }

    fn detail(
        &self,
        machine: &Machine,
        event: BusCycle,
        fetched: Option<u16>,
    ) -> Option<StopDetail> {
        let filter = match self {
            Self::Pc(pc) => {
                return (Some(*pc) == fetched)
                    .then_some(StopDetail::Instruction { pc: u32::from(*pc) });
            }
            Self::Access(filter) => filter,
        };
        let (index, value) = match filter.space {
            AccessSpace::Architectural(ROMC) => (event.cycle.romc.bits(), event.data),
            AccessSpace::Architectural(PORTS) => event.port_write?,
            AccessSpace::Architectural(SCRATCH) => {
                let index = event.scratch_write?;
                (
                    index,
                    machine.board().cpu().registers().scratchpad[usize::from(index)],
                )
            }
            _ => return None,
        };
        let address = u64::from(index);
        let value = u64::from(value);
        (filter.addresses.contains(&address) && filter.value.is_none_or(|v| v == value)).then_some(
            StopDetail::Access {
                space: filter.space,
                address,
                kind: filter.kind,
                lanes: 1,
                phase: AccessPhase::Post,
                value: Some(value),
                status: None,
            },
        )
    }
}

struct Armed {
    rule: Rule,
    trigger: Trigger,
    once: bool,
    status: RuleStatus,
}

struct Walk {
    id: RuleId,
    unit: StepUnit,
    /// None means the next opcode. Over a call waits for the fall-through
    /// address, and Out for the return PC in the fetching device's PC1.
    goal: Option<u16>,
    fields: u8,
}

#[derive(Default)]
pub(super) struct Debugger {
    recording: bool,
    trace: VecDeque<ChannelFCycle>,
    fetch: Option<Source>,
    serial: RuleId,
    rules: BTreeMap<RuleId, Armed>,
    hits: VecDeque<RuleHit>,
    walk: Option<Walk>,
}

fn stop(id: RuleId, detail: StopDetail, at: Time) -> DebugStop {
    DebugStop {
        source: CPU,
        at,
        occurrence: 0,
        rule_id: id,
        pending: false,
        detail,
        location: None,
        activity: None,
    }
}

impl Debugger {
    pub(super) fn timeline_changed(&mut self) {
        self.fetch = None;
        self.walk = None;
        self.trace.clear();
        self.hits.clear();
        for rule in self.rules.values_mut() {
            rule.status = RuleStatus::default();
        }
    }

    fn next_id(&mut self) -> RuleId {
        self.serial += 1;
        self.serial
    }

    fn install(&mut self, rule: Rule, old: Option<RuleId>) -> Result<RuleId, DebugError> {
        let (trigger, once) = Trigger::new(&rule)?;
        if let Some(id) = old {
            self.rules.remove(&id).ok_or(DebugError::UnknownRule)?;
        }
        let id = self.next_id();
        self.rules.insert(
            id,
            Armed {
                rule,
                trigger,
                once,
                status: RuleStatus::default(),
            },
        );
        Ok(id)
    }

    fn armed(&self) -> bool {
        self.walk.is_some() || self.rules.values().any(|rule| !rule.status.disabled)
    }

    fn observe(&mut self, machine: &Machine, event: BusCycle, stops: &mut Vec<DebugStop>) -> bool {
        if self.recording {
            if self.trace.len() == TRACE_LEN {
                self.trace.pop_front();
            }
            self.trace.push_back(ChannelFCycle {
                end_phi: event.end_phi,
                length: event.cycle.length.phi(),
                romc: event.cycle.romc.bits(),
                data: event.data,
                driver: driver(event.source.driver),
                pc0: event.source.pc0,
            });
        }
        let opcode = machine.board().cpu().opcode();
        let fetched = event.cycle.romc == Romc::FetchOpcode && opcode.is_some();
        if opcode.is_none() {
            self.fetch = None;
        } else if fetched {
            self.fetch = Some(event.source);
        }
        let pc = if fetched { event.source.pc0 } else { None };
        for (&id, rule) in &mut self.rules {
            if rule.status.disabled {
                continue;
            }
            if let Some(detail) = rule.trigger.detail(machine, event, pc) {
                let hit = RuleHit {
                    rule_id: id,
                    source: 0,
                    at: event.at,
                    occurrence: 0,
                    category: RuleHitCategory::Stop,
                };
                rule.status.matches += 1;
                rule.status.actions += 1;
                rule.status.last = Some(hit);
                rule.status.disabled = rule.once;
                if self.hits.len() == HITS {
                    self.hits.pop_front();
                }
                self.hits.push_back(hit);
                stops.push(stop(id, detail, event.at));
            }
        }
        if fetched
            && let Some(walk) = &self.walk
            && walk.unit != StepUnit::Field
            && (walk.goal.is_none() || walk.goal == pc)
        {
            stops.push(stop(walk.id, StopDetail::Step(walk.unit), event.at));
            self.walk = None;
        }
        !stops.is_empty()
    }

    fn field_end(&mut self, at: Time, stops: &mut Vec<DebugStop>) {
        if let Some(walk) = &mut self.walk {
            walk.fields += 1;
            let unit = walk.unit;
            let detail = if unit == StepUnit::Field {
                StopDetail::Step(unit)
            } else if walk.fields == STEP_FIELDS {
                StopDetail::StepLimit {
                    unit,
                    fields: walk.fields,
                }
            } else {
                return;
            };
            stops.push(stop(walk.id, detail, at));
            self.walk = None;
        }
    }

    pub(super) fn play(
        &mut self,
        system: &mut System<ChannelF>,
        target: Time,
        recovery: &mut Slot<Machine>,
        sink: &mut impl av::FrameSink,
    ) -> Result<Option<StopReason>, StopReason> {
        if !self.recording && !self.armed() {
            self.fetch = None;
            let outcome = system.run_channelf_with_output(&mut Play, target, recovery, sink);
            return if outcome == top_core::RunOutcome::Reached(target) {
                Ok(None)
            } else {
                Err(stopped(system.cut(), target))
            };
        }
        self.fetch = self.fetch.or_else(|| system.machine().current_fetch());
        let mut stops = Vec::new();
        debug::run(system, target, recovery, sink, |machine, event| {
            self.observe(machine, event, &mut stops)
        })
        .map_err(|_| stopped(system.cut(), target))?;
        let cut = system.cut();
        if cut == target {
            self.field_end(cut, &mut stops);
        }
        if stops.is_empty() {
            return Ok(None);
        }
        for item in &mut stops {
            item.location = location(system.machine(), self.fetch);
        }
        Ok(Some(StopReason {
            stops,
            step_pending: self.walk.is_some(),
            field_finalized: cut == target,
            ..stopped(cut, target)
        }))
    }
}

impl ChannelFSession {
    fn fetch(&self) -> Option<Source> {
        self.debugger
            .fetch
            .or_else(|| self.system.machine().current_fetch())
    }

    fn goal(&self, unit: StepUnit) -> Result<Option<u16>, DebugError> {
        match unit {
            StepUnit::Instruction { master }
            | StepUnit::Over { master }
            | StepUnit::Out { master }
            | StepUnit::RunTo { master, .. } => cpu(master)?,
            StepUnit::Field => return Ok(None),
            _ => return Err(DebugError::Unsupported),
        }
        let machine = self.system.machine();
        match unit {
            StepUnit::RunTo { pc, .. } => address(pc).map(Some),
            StepUnit::Out { .. } => {
                let fetch = self.fetch().ok_or(DebugError::Unavailable)?;
                let return_pc = machine
                    .address_devices()
                    .find(|&(d, _)| d == fetch.driver)
                    .map(|(_, r)| r.pc1)
                    .ok_or(DebugError::Unavailable)?;
                Ok(Some(return_pc))
            }
            StepUnit::Over { .. } => match machine.board().cpu().opcode().map(debug::decode) {
                Some(op @ (Op::Pi | Op::Pk)) => {
                    let pc = self
                        .fetch()
                        .and_then(|f| f.pc0)
                        .ok_or(DebugError::Unavailable)?;
                    Ok(Some(pc.wrapping_add(u16::from(op.length()))))
                }
                _ => Ok(None),
            },
            _ => Ok(None),
        }
    }
}

impl Probe for ChannelFSession {
    fn channelf_ext(&self) -> Option<&dyn ChannelFProbeExt> {
        Some(self)
    }

    fn channelf_ext_mut(&mut self) -> Option<&mut dyn ChannelFProbeExt> {
        Some(self)
    }

    fn cpus(&self) -> &[DebugCpu] {
        &[DebugCpu {
            source: CPU,
            name: "F8 3850",
            address_digits: 4,
            space: BUS,
            ram_start: 0,
        }]
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(CPU, "F8 3850")]
    }

    fn supports_navigation(&self, master: SourceId) -> bool {
        master == CPU
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        if self.system.machine().slot().ram().is_some() {
            SPACES
        } else {
            &SPACES[..SPACES.len() - 1]
        }
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        match space {
            BUS => Some(65536),
            SCRATCH => Some(64),
            CELLS => Some(128 * 64),
            RAM => Some(self.system.machine().slot().ram()?.len() as u64),
            _ => None,
        }
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        Vec::new()
    }

    fn searchable_spaces(&self) -> Vec<AddressSpace> {
        let mut spaces = vec![SCRATCH, CELLS];
        if self.system.machine().slot().ram().is_some() {
            spaces.push(RAM);
        }
        spaces
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.debugger.install(rule, None)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.debugger.install(rule, Some(id))
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        if self
            .debugger
            .walk
            .as_ref()
            .is_some_and(|walk| walk.id == id)
        {
            self.debugger.walk = None;
            return Ok(());
        }
        self.debugger
            .rules
            .remove(&id)
            .ok_or(DebugError::UnknownRule)?;
        Ok(())
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.debugger
            .rules
            .iter()
            .map(|(&id, rule)| (id, rule.rule.clone()))
            .collect()
    }

    fn rule_status(&self, id: RuleId) -> Option<RuleStatus> {
        self.debugger.rules.get(&id).map(|rule| rule.status)
    }

    fn rule_hits(&self) -> Vec<RuleHit> {
        self.debugger.hits.iter().copied().collect()
    }

    fn armed(&self) -> bool {
        self.debugger.armed()
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        let goal = self.goal(unit)?;
        let id = self.debugger.next_id();
        self.debugger.walk = Some(Walk {
            id,
            unit,
            goal,
            fields: 0,
        });
        Ok(id)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.debugger.walk = None;
        Ok(self.cut())
    }

    fn peek(&self, space: AddressSpace, at: u64, out: &mut [u8]) -> Result<(), DebugError> {
        let length = self.memory_len(space).ok_or(DebugError::InvalidTarget)?;
        if at > length || out.len() as u64 > length - at {
            return Err(DebugError::InvalidTarget);
        }
        let machine = self.system.machine();
        let start = usize::try_from(at).map_err(|_| DebugError::InvalidTarget)?;
        let bytes = match space {
            BUS => {
                for (offset, byte) in (0..=u16::MAX).skip(start).zip(out) {
                    *byte = machine.debug_byte(offset);
                }
                return Ok(());
            }
            SCRATCH => machine.board().cpu().registers().scratchpad.as_slice(),
            CELLS => machine.board().video().cells().bytes(),
            RAM => machine.slot().ram().ok_or(DebugError::Unavailable)?.bytes(),
            _ => return Err(DebugError::InvalidTarget),
        };
        out.copy_from_slice(&bytes[start..start + out.len()]);
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        cpu(master)?;
        let r = self.system.machine().board().cpu().registers();
        let byte = |name, value: u8, bits| Register {
            name,
            value: value.into(),
            bits,
        };
        let mut values = vec![
            byte("A", r.a, 8),
            byte("ISAR", r.isar, 6),
            byte("W", r.w, 5),
        ];
        if let Some(pc) = self.fetch().and_then(|source| source.pc0) {
            values.push(Register {
                name: "PC0",
                value: pc.into(),
                bits: 16,
            });
        }
        for (name, value) in ["J", "HU", "HL", "KU", "KL", "QU", "QL"]
            .into_iter()
            .zip(&r.scratchpad[9..])
        {
            values.push(byte(name, *value, 8));
        }
        for (name, pair) in ["H", "K", "Q"]
            .into_iter()
            .zip(r.scratchpad[10..].chunks_exact(2))
        {
            values.push(Register {
                name,
                value: u16::from_be_bytes([pair[0], pair[1]]).into(),
                bits: 16,
            });
        }
        Ok(values)
    }

    fn register_flags(&self, master: SourceId, name: &str) -> &'static [RegisterFlag] {
        if master != CPU || name != "W" {
            return &[];
        }
        &[
            RegisterFlag {
                name: "ICB",
                bit: 4,
            },
            RegisterFlag { name: "OV", bit: 3 },
            RegisterFlag { name: "Z", bit: 2 },
            RegisterFlag { name: "C", bit: 1 },
            RegisterFlag { name: "S", bit: 0 },
        ]
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        cpu(master)?;
        location(self.system.machine(), self.fetch()).ok_or(DebugError::Unavailable)
    }

    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        cpu(master)?;
        let mut at = address(pc)?;
        Ok((0..rows.min(65536))
            .map(|_| {
                let code = self.system.machine().instruction(at);
                at = at.wrapping_add(u16::from(code.length()));
                ListingLine {
                    pc: code.address.into(),
                    bytes: code.bytes[..usize::from(code.length())].to_vec(),
                    text: code.to_string(),
                    label: None,
                    target: None,
                }
            })
            .collect())
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        cpu(master).ok()?;
        let mut code = Instruction {
            address: address(pc).ok()?,
            bytes: [*bytes.first()?, 0, 0],
        };
        let len = usize::from(code.length());
        code.bytes[..len].copy_from_slice(bytes.get(..len)?);
        Some(code.to_string())
    }

    fn field(&self) -> Option<top_host_api::Field<'_>> {
        self.capture.field()
    }

    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}

impl ChannelFProbeExt for ChannelFSession {
    fn channelf_processor(&self) -> ChannelFProcessor {
        let machine = self.system.machine();
        let regs = machine.board().cpu().registers();
        ChannelFProcessor {
            a: regs.a,
            isar: regs.isar,
            w: regs.w,
            scratchpad: regs.scratchpad,
            fetch: self.fetch().and_then(|s| Some((driver(s.driver), s.pc0?))),
            devices: machine
                .address_devices()
                .map(|(device, r)| ChannelFDevice {
                    device: driver(device),
                    pc0: r.pc0,
                    pc1: r.pc1,
                    dc0: r.dc0,
                    dc1: r.has_dc1.then_some(r.dc1),
                })
                .collect(),
        }
    }

    fn channelf_trace(&self) -> ChannelFTrace {
        ChannelFTrace {
            recording: self.debugger.recording,
            cycles: self.debugger.trace.iter().copied().collect(),
        }
    }

    fn set_channelf_trace(&mut self, recording: bool) {
        self.debugger.recording = recording;
    }

    fn clear_channelf_trace(&mut self) {
        self.debugger.trace.clear();
    }

    fn channelf_video(&self) -> ChannelFVideo {
        let board = self.system.machine().board();
        let video = board.video();
        let [port4, port5] = board.firmware()[0].state().port;
        let latches = WriteLatches {
            port1: board.cpu().port_latch(1),
            port4,
            port5,
        };
        ChannelFVideo {
            cells: Box::from(video.cells().bytes()),
            rgb: (0..64)
                .filter_map(|row| video.row_colours(row))
                .flatten()
                .map(Colour::rgb)
                .collect(),
            palette: core::array::from_fn(|row| {
                video
                    .row_palette(row)
                    .map(|cell| (cell.unwrap_or(0) >> 1) & 1)
            }),
            columns: WINDOW_CELLS,
            rows: usize::from(WINDOW_LINES.start / 4)..usize::from(WINDOW_LINES.end / 4),
            line: video.state().line,
            row: video.row_counter(),
            phi: board.state().phi,
            cycle_phi: board.state().cycle_phi,
            strobe: video.state().strobe,
            pending: video.state().pending,
            write: (latches.column(), latches.row(), latches.colour()),
        }
    }

    fn channelf_ports(&self) -> ChannelFPorts {
        let machine = self.system.machine();
        let board = machine.board();
        let panel = machine.panel();
        let [p0, p1] = board.cpu().registers().port;
        let [p4, p5] = board.firmware()[0].state().port;
        ChannelFPorts {
            latches: [p0, p1, p4, p5],
            reads: [
                p0 | panel.port0(),
                p1 | panel.port1(p0),
                p4 | panel.port4(p0),
                p5,
            ],
            gated: p0 & debug::PORT0_CONTROLLER_DISABLE != 0,
            buttons: panel.buttons,
            right: panel.right,
            left: panel.left,
            select: board.envelope().select >> 6,
            level: board.tone_level(),
            charge: board.envelope().charge,
            output: board.sound(),
        }
    }
}
